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
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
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
import app.tauri.plugin.JSObject
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Records the room while a Meeting runs: `AudioRecord` at 16 kHz mono 16-bit, in a `microphone` foreground service
 * holding a partial wake lock, so it carries on with the screen off. The samples go unchanged into a pipe whose read
 * end Rust hands to the core Pipeline as the Room Track; chunking, VAD and encoding all happen there. The
 * notification shows the elapsed time and a Stop button. Stopping, from the app or the notification, ends the pipe.
 *
 * It records from the headset mic chosen in Settings while that is connected ([InputDevices]). When the chosen mic
 * isn't connected at Start, or disconnects mid-Meeting, it carries on with the phone's own microphones and reports
 * a `fellBack` event, so the Live view can say so.
 *
 * When the OS silences the microphone (an incoming phone call takes it), silence is still written, so the Meeting's
 * timeline stays true; the notification says recording is paused until the microphone comes back, and `paused` and
 * `resumed` events tell the Live view.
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
    /** The chosen headset mic's key, from [start]; null records with the phone's microphones. */
    @Volatile private var wanted: String? = null
    /** Hears what happens while recording: `{kind: "fellBack", device, cause}`, `{kind: "paused"}` and
     * `{kind: "resumed"}`. */
    @Volatile private var onEvent: ((JSObject) -> Unit)? = null
    @Volatile private var recording = false
    /** From [start] until the recording has ended; the Quick Settings tile shows it. */
    val isRecording get() = recording
    /** The service is in the foreground, so recording carries on with Tiro in the background. */
    @Volatile var inForeground = false
      private set
    @Volatile private var stopRequested = false
    /** The OS gives Tiro silence instead of the room, for example during a phone call. */
    @Volatile private var silenced = false
    /** Why the last recording ended on its own; null when it was stopped. */
    @Volatile var problem: String? = null
      private set

    /**
     * Starts recording and returns the read end of the pipe the audio arrives on, detached: the caller owns it.
     * Must be called while Tiro's activity is in the foreground, as Android requires for a microphone service.
     */
    fun start(context: Context, device: String?, events: (JSObject) -> Unit): Int = synchronized(lock) {
      check(!recording) { "Tiro is already recording." }
      val (read, write) = ParcelFileDescriptor.createPipe()
      try {
        Os.fcntlInt(write.fileDescriptor, F_SETPIPE_SZ, PIPE_BYTES)
      } catch (e: Exception) {
        Log.w(TAG, "could not enlarge the audio pipe: $e")
      }
      pending = write
      wanted = device
      onEvent = events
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
  private val audioManager by lazy { getSystemService(AudioManager::class.java) }
  /** The headset mic being recorded from; null once recording is on the phone's microphones. */
  @Volatile private var chosen: InputDevices.Choice? = null
  /** Set when [chosen] disconnects, so the recording loop moves to the phone's microphones. */
  private val lost = AtomicBoolean(false)
  /** Whether a Bluetooth mic was made the communication device, to be cleared when recording leaves it. */
  private var communicating = false
  private val devices = object : AudioDeviceCallback() {
    override fun onAudioDevicesRemoved(removed: Array<out AudioDeviceInfo>) {
      val mic = chosen ?: return
      if (removed.any { it.id == mic.device.id }) lost.set(true)
    }
  }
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

  private fun record(out: ParcelFileDescriptor) {
    var audio: AudioRecord? = null
    val want = wanted
    chosen = want?.let { InputDevices.find(audioManager, it) }
    if (want != null && chosen == null) report(CaptureEvent.fellBack(want.substringAfter(':'), CaptureEvent.NOT_CONNECTED))
    audioManager.registerAudioDeviceCallback(devices, main)
    try {
      ParcelFileDescriptor.AutoCloseOutputStream(out).use { stream ->
        var record = open(chosen?.device).also { audio = it }
        Log.i(TAG, "recording the room from ${chosen?.name ?: "the phone's microphones"}")
        // 0.1 s of little-endian 16-bit samples, as the Pipeline reads them.
        val buffer = ByteArray(SAMPLE_RATE / 10 * 2)
        while (!stopRequested) {
          if (lost.getAndSet(false)) {
            chosen?.let { mic ->
              Log.i(TAG, "${mic.name} disconnected; recording with the phone's microphones")
              chosen = null
              close(record)
              audio = null
              record = open(null).also { audio = it }
              report(CaptureEvent.fellBack(mic.name, CaptureEvent.DISCONNECTED))
            }
          }
          val n = record.read(buffer, 0, buffer.size)
          if (n < 0 && chosen != null) {
            // A headset going away can end its stream before the device callback says so.
            lost.set(true)
            continue
          }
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
      audioManager.unregisterAudioDeviceCallback(devices)
      audio?.let { close(it) }
      Log.i(TAG, "stopped recording the room")
    }
  }

  /** Calls [setSilenced] when the OS silences `record` or gives it back. */
  private val silencing = { record: AudioRecord ->
    object : AudioManager.AudioRecordingCallback() {
      override fun onRecordingConfigChanged(configs: List<AudioRecordingConfiguration>) {
        val mine = configs.firstOrNull { it.clientAudioSessionId == record.audioSessionId } ?: return
        setSilenced(mine.isClientSilenced)
      }
    }
  }

  /** On the main thread. */
  private fun setSilenced(now: Boolean) {
    if (now == silenced) return
    silenced = now
    Log.i(TAG, if (now) "the microphone is silenced: recording is paused" else "the microphone is back: recording resumed")
    if (worker != null) getSystemService(NotificationManager::class.java).notify(NOTIFICATION, notification())
    report(if (now) CaptureEvent.paused() else CaptureEvent.resumed())
  }

  /**
   * Opens and starts `AudioRecord` on `mic`, or on the phone's microphones when it is null. A Bluetooth mic is made
   * the communication device first, as Android 12 and later require for SCO and LE audio input, and is recorded as
   * a voice-communication source, the one Android routes to the communication device.
   */
  @SuppressLint("MissingPermission") // asked for by TiroPlugin before recording starts
  private fun open(mic: AudioDeviceInfo?): AudioRecord {
    val bluetooth = mic != null && InputDevices.isBluetooth(mic)
    if (bluetooth) {
      val route = InputDevices.communicationDevice(audioManager, mic!!)
      communicating = route != null && audioManager.setCommunicationDevice(route)
      if (!communicating) Log.w(TAG, "could not route Bluetooth audio to ${mic.productName}")
    }
    val format = AudioFormat.Builder()
      .setSampleRate(SAMPLE_RATE)
      .setChannelMask(AudioFormat.CHANNEL_IN_MONO)
      .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
      .build()
    val min = AudioRecord.getMinBufferSize(SAMPLE_RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
    val record = AudioRecord.Builder()
      .setContext(this)
      .setAudioSource(if (bluetooth) MediaRecorder.AudioSource.VOICE_COMMUNICATION else AUDIO_SOURCE)
      .setAudioFormat(format)
      .setBufferSizeInBytes(maxOf(min * 4, SAMPLE_RATE * 2 * 2))
      // So the camera or another app recording doesn't silence the Meeting.
      .setPrivacySensitive(true)
      .build()
    try {
      check(record.state == AudioRecord.STATE_INITIALIZED) { "the microphone couldn't be opened" }
      if (mic != null && !record.setPreferredDevice(mic)) Log.w(TAG, "could not prefer ${mic.productName}")
      // Registered before recording starts, so a call already in progress is reported too.
      record.registerAudioRecordingCallback(mainExecutor, silencing(record))
      record.startRecording()
      check(record.recordingState == AudioRecord.RECORDSTATE_RECORDING) { "the microphone didn't start" }
    } catch (e: Exception) {
      close(record)
      throw e
    }
    return record
  }

  /** Stops and releases `record`, and gives up the Bluetooth route it used. */
  private fun close(record: AudioRecord) {
    try {
      record.stop()
    } catch (_: Exception) {
    }
    record.release()
    if (communicating) {
      audioManager.clearCommunicationDevice()
      communicating = false
    }
  }

  private fun report(event: JSObject) {
    try {
      onEvent?.invoke(event)
    } catch (e: Exception) {
      Log.w(TAG, "could not report $event: $e")
    }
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

/**
 * What [RecordingService] reports while it records, as Rust reads it (`CaptureEvent` in src-tauri/src/phone_mic.rs):
 * a JSON object whose `kind` names the event.
 */
object CaptureEvent {
  const val FELL_BACK = "fellBack"
  const val PAUSED = "paused"
  const val RESUMED = "resumed"

  /** Why it [FELL_BACK]: the chosen mic wasn't connected at Start, or it disconnected mid-Meeting. */
  const val NOT_CONNECTED = "notConnected"
  const val DISCONNECTED = "disconnected"

  /** Recording moved to the phone's own microphones instead of `device`, for `cause`. */
  fun fellBack(device: String, cause: String): JSObject =
    JSObject().put("kind", FELL_BACK).put("device", device).put("cause", cause)

  /** The OS silenced the microphone. */
  fun paused(): JSObject = JSObject().put("kind", PAUSED)

  /** The OS gave the microphone back. */
  fun resumed(): JSObject = JSObject().put("kind", RESUMED)
}
