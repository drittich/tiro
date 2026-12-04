package app.tiro

import android.Manifest
import android.app.Activity
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.provider.OpenableColumns
import android.provider.Settings
import android.webkit.WebView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.Base64
import android.util.Log
import androidx.activity.result.ActivityResult
import androidx.core.content.FileProvider
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.PermissionState
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import android.media.AudioManager
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.security.KeyStore
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

@InvokeArg
class NewKey {
  lateinit var key: String
}

@InvokeArg
class StartCapture {
  /** The chosen headset mic's key ([InputDevices]); null records with the phone's microphones. */
  var device: String? = null
  lateinit var onEvent: Channel
}

/** A Meeting's Markdown export, rendered by the core: its file name and contents. */
@InvokeArg
class MarkdownFile {
  lateinit var name: String
  lateinit var text: String
}

/**
 * The phone's half of the platform (src-tauri/src/android.rs): the app's internal files folder, the OpenRouter key,
 * and recording. The key is encrypted with AES-GCM under a key that never leaves the Android Keystore; only the
 * ciphertext is saved, in private SharedPreferences. The plain key goes to Rust in memory only. Recording runs in
 * [RecordingService], and the Quick Settings tile ([RecordingTile]) asks the UI to start a Meeting through here.
 * Exports arrive already rendered by the core, to share or save as they are.
 */
@TauriPlugin(
  permissions = [
    Permission(strings = [Manifest.permission.RECORD_AUDIO], alias = "microphone"),
    Permission(strings = [Manifest.permission.POST_NOTIFICATIONS], alias = "notifications"),
  ]
)
class TiroPlugin(private val activity: Activity) : Plugin(activity) {
  private val vault by lazy { KeyVault(activity) }

  @Command
  fun filesDir(invoke: Invoke) {
    invoke.resolve(JSObject().put("path", activity.filesDir.absolutePath))
  }

  @Command
  fun readKey(invoke: Invoke) {
    try {
      val result = JSObject()
      vault.read()?.let { result.put("key", it) }
      invoke.resolve(result)
    } catch (e: Exception) {
      invoke.reject("could not read the key: ${e.message}")
    }
  }

  @Command
  fun writeKey(invoke: Invoke) {
    try {
      vault.write(invoke.parseArgs(NewKey::class.java).key)
      invoke.resolve()
    } catch (e: Exception) {
      invoke.reject("could not store the key: ${e.message}")
    }
  }

  @Command
  fun removeKey(invoke: Invoke) {
    vault.remove()
    invoke.resolve()
  }

  /** Asks for the microphone and notifications unless both are allowed. Rejects without the microphone. */
  @Command
  fun ensureRecordingPermissions(invoke: Invoke) {
    if (allowed("microphone") && allowed("notifications")) {
      invoke.resolve()
    } else {
      requestPermissionForAliases(arrayOf("microphone", "notifications"), invoke, "recordingPermissionsAnswered")
    }
  }

  @PermissionCallback
  private fun recordingPermissionsAnswered(invoke: Invoke) {
    if (allowed("microphone")) {
      invoke.resolve()
    } else {
      invoke.reject(MICROPHONE_DENIED)
    }
  }

  private fun allowed(alias: String) = getPermissionState(alias) == PermissionState.GRANTED

  /** The connected headset mics that can record instead of the phone's own, as `{devices: [{key, name}]}`. */
  @Command
  fun listInputDevices(invoke: Invoke) {
    val devices = JSArray()
    InputDevices.list(activity.getSystemService(AudioManager::class.java)).forEach {
      devices.put(JSObject().put("key", it.key).put("name", it.name))
    }
    invoke.resolve(JSObject().put("devices", devices))
  }

  /**
   * Starts the recording service on the chosen mic and hands Rust the read end of the pipe the room audio arrives
   * on. What happens while it records, such as falling back to the phone's microphones, goes to `onEvent`.
   */
  @Command
  fun startCapture(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(StartCapture::class.java)
      val events = args.onEvent
      invoke.resolve(JSObject().put("fd", RecordingService.start(activity, args.device) { events.send(it) }))
    } catch (e: Exception) {
      invoke.reject(e.message ?: e.toString())
    }
  }

  @Command
  fun stopCapture(invoke: Invoke) {
    RecordingService.stop()
    invoke.resolve()
  }

  /** Opens this app's page in Android's Settings, where a denied permission can be allowed. */
  @Command
  fun openAppSettings(invoke: Invoke) {
    try {
      activity.startActivity(
        Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", activity.packageName, null))
      )
      invoke.resolve()
    } catch (e: Exception) {
      invoke.reject("could not open Android Settings: ${e.message}")
    }
  }

  /** Whether Android exempts Tiro from battery optimisation. */
  @Command
  fun batteryExemption(invoke: Invoke) {
    invoke.resolve(JSObject().put("exempt", batteryExempt()))
  }

  /** Shows Android's one-tap dialog asking to exempt Tiro from battery optimisation; resolves with the answer. */
  @Command
  fun requestBatteryExemption(invoke: Invoke) {
    if (batteryExempt()) {
      invoke.resolve(JSObject().put("exempt", true))
      return
    }
    try {
      // Tiro is sideloaded, so Play's limits on this request don't apply, and a long Meeting must not be stopped.
      @Suppress("BatteryLife")
      val intent = Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.fromParts("package", activity.packageName, null))
      startActivityForResult(invoke, intent, "batteryExemptionAnswered")
    } catch (e: Exception) {
      invoke.reject("could not ask Android: ${e.message}")
    }
  }

  @ActivityCallback
  fun batteryExemptionAnswered(invoke: Invoke, @Suppress("UNUSED_PARAMETER") result: ActivityResult) {
    invoke.resolve(JSObject().put("exempt", batteryExempt()))
  }

  private fun batteryExempt() =
    activity.getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(activity.packageName)

  /** The bytes free where Meetings are saved, read every few seconds while recording. */
  @Command
  fun freeBytes(invoke: Invoke) {
    invoke.resolve(JSObject().put("bytes", RecordingService.freeBytes(activity)))
  }

  // A Quick Settings tile tap (RecordingTile) that opened Tiro to start a Meeting. It is offered to Rust only once
  // Tiro is resumed, since Android lets only a visible app start the microphone service.
  @Volatile private var tileStart = false
  /** Tiro was off screen when the tile was tapped, so it steps back once the Meeting records. */
  @Volatile private var tileOpenedTiro = false
  @Volatile private var resumed = false
  @Volatile private var stopped = true

  override fun load(webView: WebView) {
    val state = (activity as? LifecycleOwner)?.lifecycle?.currentState
    resumed = state?.isAtLeast(Lifecycle.State.RESUMED) == true
    stopped = state?.isAtLeast(Lifecycle.State.STARTED) != true
    noteTileStart(activity.intent, hidden = true)
    Thread { pruneExports() }.start()
  }

  override fun onNewIntent(intent: Intent) {
    noteTileStart(intent, hidden = stopped)
  }

  override fun onResume() {
    resumed = true
    stopped = false
    offerTileStart()
  }

  override fun onPause() {
    resumed = false
  }

  override fun onStop() {
    stopped = true
  }

  private fun noteTileStart(intent: Intent?, hidden: Boolean) {
    // Any app can send the exported MainActivity this action; only Tiro's own tile reaches it through the alias.
    if (intent == null || !RecordingTile.isStart(intent)) return
    // So the activity, if recreated, doesn't start a second Meeting.
    intent.action = Intent.ACTION_MAIN
    tileStart = true
    tileOpenedTiro = hidden
    offerTileStart()
  }

  private fun offerTileStart() {
    if (tileStart && resumed) trigger("tileStart", JSObject())
  }

  /** Whether a tile tap is waiting to start a Meeting; taking it clears it, so each tap starts at most once. */
  @Command
  fun takeTileStart(invoke: Invoke) {
    val requested = tileStart && resumed
    if (requested) tileStart = false
    invoke.resolve(JSObject().put("requested", requested))
  }

  /**
   * The Meeting the tile asked for records. If the tap opened Tiro, Tiro goes back to the background, once the
   * recording service is in the foreground so it keeps the microphone.
   */
  @Command
  fun tileStarted(invoke: Invoke) {
    if (tileOpenedTiro) {
      tileOpenedTiro = false
      val main = Handler(Looper.getMainLooper())
      val deadline = SystemClock.uptimeMillis() + 5_000
      lateinit var whenRecording: Runnable
      whenRecording = Runnable {
        when {
          RecordingService.inForeground -> activity.moveTaskToBack(true)
          RecordingService.isRecording && SystemClock.uptimeMillis() < deadline -> main.postDelayed(whenRecording, 100)
        }
      }
      main.post(whenRecording)
    }
    invoke.resolve()
  }

  /** Why the last recording ended on its own, if it failed. */
  @Command
  fun captureProblem(invoke: Invoke) {
    val result = JSObject()
    RecordingService.problem?.let { result.put("problem", it) }
    invoke.resolve(result)
  }

  /**
   * Opens the share sheet with a Markdown export as a `.md` file in the cache's `exports/`, the one folder the
   * FileProvider serves. Earlier exports stay there a day, for apps that read them late ([pruneExports]).
   */
  @Command
  fun shareMarkdown(invoke: Invoke) {
    try {
      val export = invoke.parseArgs(MarkdownFile::class.java)
      pruneExports()
      val file = File(exportsDir().apply { mkdirs() }, export.name)
      file.writeText(export.text)
      val uri = FileProvider.getUriForFile(activity, "${activity.packageName}.fileprovider", file)
      val send = Intent(Intent.ACTION_SEND).apply {
        type = MARKDOWN
        putExtra(Intent.EXTRA_STREAM, uri)
        putExtra(Intent.EXTRA_SUBJECT, export.name.removeSuffix(".md"))
        clipData = ClipData.newRawUri(export.name, uri)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
      }
      activity.startActivity(Intent.createChooser(send, null))
      invoke.resolve()
    } catch (e: Exception) {
      invoke.reject(e.message ?: e.toString())
    }
  }

  /** Asks where to save a Markdown export with the system "save as" picker; [markdownSaveAnswered] writes it. */
  @Command
  fun saveMarkdown(invoke: Invoke) {
    val export = invoke.parseArgs(MarkdownFile::class.java)
    val pick = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
      addCategory(Intent.CATEGORY_OPENABLE)
      type = MARKDOWN
      putExtra(Intent.EXTRA_TITLE, export.name)
    }
    startActivityForResult(invoke, pick, "markdownSaveAnswered")
  }

  /** Writes the export to the document the user picked and resolves with its name; resolves empty if they cancelled. */
  @ActivityCallback
  fun markdownSaveAnswered(invoke: Invoke, result: ActivityResult) {
    val uri = result.data?.data
    if (result.resultCode != Activity.RESULT_OK || uri == null) {
      invoke.resolve()
      return
    }
    try {
      val export = invoke.parseArgs(MarkdownFile::class.java)
      val out = activity.contentResolver.openOutputStream(uri, "wt") ?: throw IllegalStateException("the folder refused the file")
      out.use { it.write(export.text.toByteArray(Charsets.UTF_8)) }
      invoke.resolve(JSObject().put("name", displayName(uri) ?: export.name))
    } catch (e: Exception) {
      invoke.reject(e.message ?: e.toString())
    }
  }

  private fun displayName(uri: Uri): String? =
    activity.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
      if (cursor.moveToFirst()) cursor.getString(0) else null
    }

  private fun exportsDir() = File(activity.cacheDir, "exports")

  /**
   * Deletes shared exports older than a day, at app start and before each share: by then the receiving app has read
   * its copy, and the file is a Meeting in plain text.
   */
  private fun pruneExports() {
    val cutoff = System.currentTimeMillis() - EXPORT_LIFETIME_MS
    exportsDir().listFiles()?.filter { it.isFile && it.lastModified() < cutoff }?.forEach {
      if (!it.delete()) Log.w("Tiro", "could not delete the old export ${it.name}")
    }
  }

  private companion object {
    const val MARKDOWN = "text/markdown"
    const val EXPORT_LIFETIME_MS = 24 * 60 * 60 * 1000L
  }
}

/** Start refused: the Live view then offers Android Settings (`openAppSettings`). */
const val MICROPHONE_DENIED =
  "Tiro can't record without the microphone, and it isn't allowed. Open Android Settings, choose Permissions › Microphone, and allow it."

/** The OpenRouter key, encrypted at rest by a Keystore key. */
class KeyVault(context: Context) {
  private val prefs = context.getSharedPreferences("secrets", Context.MODE_PRIVATE)

  fun read(): String? {
    val iv = prefs.getString(IV, null) ?: return null
    val sealed = prefs.getString(SEALED, null) ?: return null
    val key = keystoreKey(create = false) ?: return null
    return try {
      val cipher = Cipher.getInstance(TRANSFORMATION)
      cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(TAG_BITS, decode(iv)))
      String(cipher.doFinal(decode(sealed)), Charsets.UTF_8)
    } catch (e: Exception) {
      if (!unreadableForever(e)) throw e
      Log.w("Tiro", "the stored key can't be decrypted, so it is forgotten: $e")
      remove()
      null
    }
  }

  /**
   * Whether decrypting failed because the ciphertext can never be read again: the Keystore key was invalidated, or
   * replaced so the tag no longer matches. Anything else, such as a busy Keystore, may pass, so the stored key is
   * kept and the error goes to the caller.
   */
  private fun unreadableForever(e: Exception) = e is KeyPermanentlyInvalidatedException || e is AEADBadTagException

  fun write(plain: String) {
    val cipher = Cipher.getInstance(TRANSFORMATION)
    cipher.init(Cipher.ENCRYPT_MODE, keystoreKey(create = true))
    val sealed = cipher.doFinal(plain.toByteArray(Charsets.UTF_8))
    val saved = prefs.edit().putString(IV, encode(cipher.iv)).putString(SEALED, encode(sealed)).commit()
    if (!saved) throw IllegalStateException("the app's storage refused the write")
  }

  fun remove() {
    prefs.edit().remove(IV).remove(SEALED).commit()
  }

  private fun keystoreKey(create: Boolean): SecretKey? {
    val store = KeyStore.getInstance(KEYSTORE).apply { load(null) }
    (store.getKey(ALIAS, null) as? SecretKey)?.let { return it }
    if (!create) return null
    val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
    generator.init(
      KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
        .setKeySize(256)
        .build()
    )
    return generator.generateKey()
  }

  private fun encode(bytes: ByteArray) = Base64.encodeToString(bytes, Base64.NO_WRAP)

  private fun decode(text: String) = Base64.decode(text, Base64.NO_WRAP)

  private companion object {
    const val KEYSTORE = "AndroidKeyStore"
    const val ALIAS = "tiro-openrouter-key"
    const val TRANSFORMATION = "AES/GCM/NoPadding"
    const val TAG_BITS = 128
    const val IV = "openrouter.iv"
    const val SEALED = "openrouter.sealed"
  }
}
