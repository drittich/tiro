package app.tiro

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioRecordingConfiguration
import android.media.MediaRecorder
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.os.PowerManager
import android.os.StatFs
import android.system.Os
import android.util.Log

/**
 * Records the room while a Meeting runs: `AudioRecord` at 16 kHz mono 16-bit, in a `microphone` foreground service
 * holding a partial wake lock, so it carries on with the screen off. The samples go unchanged into a pipe whose read
 * end Rust hands to the core Pipeline as the Room Track; chunking, VAD and encoding all happen there. The
 * notification shows the elapsed time and a Stop button. Stopping, from the app or the notification, ends the pipe.
 *
 * When the OS silences the microphone (an incoming phone call takes it), silence is still written, so the Meeting's
 * timeline stays true, and the notification says recording is paused until the microphone comes back. Rust reads
 * [silenced] and [freeBytes] to tell the Live view.
 */
class RecordingService : Service() {
  companion object {
    /**
     * The microphone setting. `VOICE_RECOGNITION` is the only source the CDD guarantees has no AGC or noise
     * suppression; ticket 15 compares the sources on the phone and may change it.
     */
    const val AUDIO_SOURCE = MediaRecorder.AudioSource.VOICE_RECOGNITION
    const val SAMPLE_RATE = 16_000

    private const val TAG = "Tiro"
    private const val ACTION_START = "app.tiro.action.START_RECORDING"
    private const val ACTION_STOP = "app.tiro.action.STOP_RECORDING"
    /** IMPORTANCE_DEFAULT, so the lock screen shows the notification and its Stop. A channel keeps the importance
     * it was created with, so a new importance needs a new ID. */
    private const val CHANNEL = "recording-lock-screen"
    /** The first channel, IMPORTANCE_LOW: the lock screen hid it. */
    private const val OLD_CHANNEL = "recording"
    private const val NOTIFICATION = 1
    /** Linux's F_SETPIPE_SZ, which `OsConstants` doesn't name. */
    private const val F_SETPIPE_SZ = 1031
    /** Ten seconds of audio, so a busy moment on the Rust side never makes `AudioRecord` drop samples. */
    private const val PIPE_BYTES = SAMPLE_RATE * 2 * 10
    private const val WAKE_LOCK_MS = 12L * 60 * 60 * 1000

    private val lock = Any()
    /** The pipe's write end, from [start] until the service picks it up. */
    private var pending: ParcelFileDescriptor? = null
    @Volatile private var recording = false
    /** From [start] until the recording has ended; the Quick Settings tile shows it. */
    val isRecording get() = recording
    /** The service is in the foreground, so recording carries on with Tiro in the background. */
    @Volatile var inForeground = false
      private set
    @Volatile private var stopRequested = false
    /** The OS gives Tiro silence instead of the room, for example during a phone call. */
    @Volatile var silenced = false
      private set
    /** Why the last recording ended on its own; null when it was stopped. */
    @Volatile var problem: String? = null
      private set

    /**
     * Starts recording and returns the read end of the pipe the audio arrives on, detached: the caller owns it.
     * Must be called while Tiro's activity is in the foreground, as Android requires for a microphone service.
     */
    fun start(context: Context): Int = synchronized(lock) {
      check(!recording) { "Tiro is already recording." }
      val (read, write) = ParcelFileDescriptor.createPipe()
      try {
        Os.fcntlInt(write.fileDescriptor, F_SETPIPE_SZ, PIPE_BYTES)
      } catch (e: Exception) {
        Log.w(TAG, "could not enlarge the audio pipe: $e")
      }
      pending = write
      problem = null
      silenced = false
      stopRequested = false
      recording = true
      try {
        context.startForegroundService(Intent(context, RecordingService::class.java).setAction(ACTION_START))
      } catch (e: Exception) {
        recording = false
        pending = null
        write.close()
        read.close()
        throw e
      }
      read.detachFd()
    }

    /** Stops recording. The pipe ends once what was recorded is written. */
    fun stop() {
      stopRequested = true
    }

    /** The bytes free where Meetings are saved. */
    fun freeBytes(context: Context): Long = StatFs(context.filesDir.absolutePath).availableBytes

    private fun takePending(): ParcelFileDescriptor? = synchronized(lock) { pending.also { pending = null } }
  }

  private val main = Handler(Looper.getMainLooper())
  private var wakeLock: PowerManager.WakeLock? = null
  private var worker: Thread? = null
  private var startedAt = 0L

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    if (intent?.action == ACTION_STOP) {
      stop()
      return START_NOT_STICKY
    }
    val out = takePending()
    if (intent?.action != ACTION_START || out == null || worker != null) {
      return START_NOT_STICKY
    }
    try {
      createChannel()
      startedAt = System.currentTimeMillis()
      startForeground(NOTIFICATION, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
      inForeground = true
    } catch (e: Exception) {
      // Without the microphone permission, or started from the background.
      Log.w(TAG, "could not start the recording service: $e")
      problem = e.message ?: e.toString()
      out.close()
      recording = false
      stopSelf()
      RecordingTile.refresh(this)
      return START_NOT_STICKY
    }
    wakeLock = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "tiro:recording").apply {
      acquire(WAKE_LOCK_MS)
    }
    worker = Thread({
      try {
        record(out)
      } finally {
        main.post { finish() }
      }
    }, "tiro-recording").apply { start() }
    return START_NOT_STICKY
  }

  @SuppressLint("MissingPermission") // asked for by TiroPlugin before recording starts
  private fun record(out: ParcelFileDescriptor) {
    var audio: AudioRecord? = null
    try {
      ParcelFileDescriptor.AutoCloseOutputStream(out).use { stream ->
        val format = AudioFormat.Builder()
          .setSampleRate(SAMPLE_RATE)
          .setChannelMask(AudioFormat.CHANNEL_IN_MONO)
          .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
          .build()
        val min = AudioRecord.getMinBufferSize(SAMPLE_RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
        val record = AudioRecord.Builder()
          .setContext(this)
          .setAudioSource(AUDIO_SOURCE)
          .setAudioFormat(format)
          .setBufferSizeInBytes(maxOf(min * 4, SAMPLE_RATE * 2 * 2))
          // So the camera or another app recording doesn't silence the Meeting.
          .setPrivacySensitive(true)
          .build()
        audio = record
        check(record.state == AudioRecord.STATE_INITIALIZED) { "the microphone couldn't be opened" }
        // Registered before recording starts, so a call already in progress is reported too.
        record.registerAudioRecordingCallback(mainExecutor, object : AudioManager.AudioRecordingCallback() {
          override fun onRecordingConfigChanged(configs: List<AudioRecordingConfiguration>) {
            val mine = configs.firstOrNull { it.clientAudioSessionId == record.audioSessionId } ?: return
            setSilenced(mine.isClientSilenced)
          }
        })
        record.startRecording()
        check(record.recordingState == AudioRecord.RECORDSTATE_RECORDING) { "the microphone didn't start" }
        Log.i(TAG, "recording the room")
        // 0.1 s of little-endian 16-bit samples, as the Pipeline reads them.
        val buffer = ByteArray(SAMPLE_RATE / 10 * 2)
        while (!stopRequested) {
          val n = record.read(buffer, 0, buffer.size)
          check(n >= 0) { "the microphone stopped (AudioRecord error $n)" }
          if (silenced) {
            // Whatever the OS hands over while silenced is written as true silence, and if it hands over nothing,
            // 0.1 s of silence keeps the timeline moving.
            buffer.fill(0)
            if (n == 0) {
              Thread.sleep(100)
              stream.write(buffer)
              continue
            }
          }
          stream.write(buffer, 0, n)
        }
      }
    } catch (e: Exception) {
      if (!stopRequested) {
        Log.w(TAG, "recording failed: $e")
        problem = e.message ?: e.toString()
      }
    } finally {
      audio?.let {
        try {
          it.stop()
        } catch (_: Exception) {
        }
        it.release()
      }
      Log.i(TAG, "stopped recording the room")
    }
  }

  /** On the main thread. */
  private fun setSilenced(now: Boolean) {
    if (now == silenced) return
    silenced = now
    Log.i(TAG, if (now) "the microphone is silenced: recording is paused" else "the microphone is back: recording resumed")
    if (worker != null) getSystemService(NotificationManager::class.java).notify(NOTIFICATION, notification())
  }

  private fun finish() {
    silenced = false
    wakeLock?.let { if (it.isHeld) it.release() }
    wakeLock = null
    worker = null
    recording = false
    inForeground = false
    stopForeground(STOP_FOREGROUND_REMOVE)
    stopSelf()
    RecordingTile.refresh(this)
  }

  /** Shown on the lock screen, with no sound or vibration. */
  private fun createChannel() {
    val manager = getSystemService(NotificationManager::class.java)
    manager.deleteNotificationChannel(OLD_CHANNEL)
    manager.createNotificationChannel(
      NotificationChannel(CHANNEL, "Recording", NotificationManager.IMPORTANCE_DEFAULT).apply {
        setSound(null, null)
        enableVibration(false)
        enableLights(false)
        setShowBadge(false)
        lockscreenVisibility = Notification.VISIBILITY_PUBLIC
      }
    )
  }

  private fun notification(): Notification {
    val stop = PendingIntent.getService(
      this, 0, Intent(this, RecordingService::class.java).setAction(ACTION_STOP), PendingIntent.FLAG_IMMUTABLE
    )
    val open = PendingIntent.getActivity(
      this, 0, Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP), PendingIntent.FLAG_IMMUTABLE
    )
    return Notification.Builder(this, CHANNEL)
      .setSmallIcon(R.drawable.ic_recording)
      .setContentTitle("Recording a Meeting")
      .setContentText(
        if (silenced) "Paused: another app has the microphone, perhaps a call. Tiro carries on when it's free."
        else "Tiro is recording the room."
      )
      .setWhen(startedAt)
      .setShowWhen(true)
      .setUsesChronometer(true)
      .setOngoing(true)
      .setOnlyAlertOnce(true)
      .setCategory(Notification.CATEGORY_SERVICE)
      .setVisibility(Notification.VISIBILITY_PUBLIC)
      .setContentIntent(open)
      .setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
      // Stop works from the lock screen without unlocking.
      .addAction(Notification.Action.Builder(null, "Stop", stop).setAuthenticationRequired(false).build())
      .build()
  }
}
