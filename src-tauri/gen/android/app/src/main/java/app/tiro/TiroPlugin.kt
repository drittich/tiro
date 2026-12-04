package app.tiro

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.webkit.WebView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import android.util.Log
import app.tauri.annotation.Command
import app.tauri.PermissionState
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

@InvokeArg
class NewKey {
  lateinit var key: String
}

/**
 * The phone's half of the platform (src-tauri/src/android.rs): the app's internal files folder, the OpenRouter key,
 * and recording. The key is encrypted with AES-GCM under a key that never leaves the Android Keystore; only the
 * ciphertext is saved, in private SharedPreferences. The plain key goes to Rust in memory only. Recording runs in
 * [RecordingService], and the Quick Settings tile ([RecordingTile]) asks the UI to start a Meeting through here.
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
      invoke.reject("Tiro can't record without the microphone. Allow it in Android Settings › Apps › Tiro › Permissions.")
    }
  }

  private fun allowed(alias: String) = getPermissionState(alias) == PermissionState.GRANTED

  /** Starts the recording service and hands Rust the read end of the pipe the room audio arrives on. */
  @Command
  fun startCapture(invoke: Invoke) {
    try {
      invoke.resolve(JSObject().put("fd", RecordingService.start(activity)))
    } catch (e: Exception) {
      invoke.reject(e.message ?: e.toString())
    }
  }

  @Command
  fun stopCapture(invoke: Invoke) {
    RecordingService.stop()
    invoke.resolve()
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
    if (intent?.action != RecordingTile.ACTION_START) return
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
}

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
      // The Keystore key was replaced or invalidated: the ciphertext can never be read again, so forget it.
      Log.w("Tiro", "the stored key can't be decrypted, so it is forgotten: $e")
      remove()
      null
    }
  }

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
