//! The phone's platform: the app's internal files folder as the data folder, and the OpenRouter key kept by the
//! Kotlin side (`TiroPlugin`), encrypted with an AES key that never leaves the Android Keystore. The plain key is
//! handed to Rust in memory and held there; it is never written to a plain file. Tested by hand (the phone's manual
//! checklist).
//!
//! Recording is Kotlin's too (`RecordingService`): `AudioRecord` in a `microphone` foreground service writes the
//! room's raw PCM into a pipe whose read end is handed to Rust, and the core Pipeline does the rest.
//!
//! The Markdown export is rendered by the core and handed to Kotlin to share or save as it is.

use std::error::Error;
use std::ffi::CString;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{AppHandle, Manager, Wry};
use tiro_core::keyfile::KeyError;
use tiro_core::platform::{CachedSecrets, DataFolder, Platform, SecretStore};

/// Where Settings says the key is kept.
const KEY_LOCATION: &str = "Tiro's app storage, encrypted with a key held in the Android Keystore";

/// The Kotlin half, `app.tiro.TiroPlugin` in `gen/android`.
struct Kotlin(PluginHandle<Wry>);

/// Loads the Kotlin half. It must be added to the builder, since [`platform`] asks it for the folders.
pub fn plugin() -> TauriPlugin<Wry> {
    Builder::new("tiro")
        .setup(|app, api| {
            app.manage(Kotlin(api.register_android_plugin("app.tiro", "TiroPlugin")?));
            Ok(())
        })
        .build()
}

#[derive(Deserialize)]
struct Folder {
    path: PathBuf,
}

/// The data folder is the app's internal files folder, laid out as on the desktop (ADR-0005); the config folder is
/// `config/` inside it.
pub fn platform(app: &AppHandle) -> Result<Platform, Box<dyn Error>> {
    let kotlin = app.state::<Kotlin>().0.clone();
    let files: Folder = kotlin.run_mobile_plugin("filesDir", ())?;
    tracing::info!("data folder: {}", files.path.display());
    Ok(Platform {
        data: DataFolder::new(files.path.clone()),
        config: files.path.join("config"),
        secrets: Arc::new(CachedSecrets::new(Keystore(kotlin))),
    })
}

/// The key as the Kotlin side keeps it.
struct Keystore(PluginHandle<Wry>);

#[derive(Deserialize)]
struct StoredKey {
    #[serde(default)]
    key: Option<String>,
}

#[derive(Serialize)]
struct NewKey<'a> {
    key: &'a str,
}

impl Keystore {
    fn call<T: serde::de::DeserializeOwned>(&self, command: &str, payload: impl Serialize) -> Result<T, KeyError> {
        self.0.run_mobile_plugin(command, payload).map_err(|e| KeyError::Io(e.to_string()))
    }
}

impl SecretStore for Keystore {
    fn read_key(&self) -> Result<String, KeyError> {
        let stored: StoredKey = self.call("readKey", ())?;
        stored.key.map(|k| k.trim().to_owned()).filter(|k| !k.is_empty()).ok_or_else(|| KeyError::Missing(KEY_LOCATION.into()))
    }

    fn write_key(&self, key: &str) -> Result<(), KeyError> {
        self.call::<serde_json::Value>("writeKey", NewKey { key: key.trim() }).map(drop)
    }

    fn remove_key(&self) -> Result<(), KeyError> {
        self.call::<serde_json::Value>("removeKey", ()).map(drop)
    }

    fn location(&self) -> String {
        KEY_LOCATION.into()
    }
}

#[derive(Deserialize)]
struct Capture {
    fd: i32,
}

#[derive(Deserialize)]
struct CaptureProblem {
    #[serde(default)]
    problem: Option<String>,
}

#[derive(Deserialize)]
struct Permissions {
    #[serde(default)]
    microphone: Option<String>,
}

/// Why Tiro is about to ask for permissions, while the microphone isn't allowed yet; `None` once it is.
pub fn recording_permission_reason(app: &AppHandle) -> Option<String> {
    let permissions: Permissions = app.state::<Kotlin>().0.run_mobile_plugin("checkPermissions", ()).ok()?;
    (permissions.microphone.as_deref() != Some("granted")).then(|| {
        "Start asks for the microphone, to record the room, and for notifications, to show that Tiro is recording and a Stop button."
            .into()
    })
}

/// Whether the microphone was asked for and refused, so Start can't ask again and only Android Settings can allow
/// it. A microphone never asked for isn't denied.
pub fn microphone_denied(app: &AppHandle) -> bool {
    let permissions: Option<Permissions> = app.state::<Kotlin>().0.run_mobile_plugin("checkPermissions", ()).ok();
    permissions.and_then(|p| p.microphone).is_some_and(|state| matches!(state.as_str(), "denied" | "prompt-with-rationale"))
}

/// Opens Tiro's page in Android Settings, where the microphone can be allowed.
pub fn open_app_settings(app: &AppHandle) -> Result<(), String> {
    app.state::<Kotlin>().0.run_mobile_plugin::<serde_json::Value>("openAppSettings", ()).map(drop).map_err(|e| e.to_string())
}

#[derive(Deserialize)]
struct BatteryExemption {
    exempt: bool,
}

/// Whether Android exempts Tiro from battery optimisation.
pub fn battery_exempt(app: &AppHandle) -> Result<bool, String> {
    let answer: BatteryExemption = app.state::<Kotlin>().0.run_mobile_plugin("batteryExemption", ()).map_err(|e| e.to_string())?;
    Ok(answer.exempt)
}

/// Shows Android's dialog asking to exempt Tiro from battery optimisation, and returns whether it now is.
pub async fn request_battery_exemption(app: &AppHandle) -> Result<bool, String> {
    let kotlin = app.state::<Kotlin>().0.clone();
    let answer: BatteryExemption = kotlin.run_mobile_plugin_async("requestBatteryExemption", ()).await.map_err(|e| e.to_string())?;
    Ok(answer.exempt)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CaptureReading {
    silenced: bool,
    free_bytes: u64,
}

/// While recording, whether the OS silences the microphone and the bytes free where Meetings are saved.
pub fn capture_reading(app: &AppHandle) -> Option<(bool, u64)> {
    let reading: CaptureReading = app.state::<Kotlin>().0.run_mobile_plugin("captureStatus", ()).ok()?;
    Some((reading.silenced, reading.free_bytes))
}

/// Asks for the microphone and notification permissions unless they were given. Refuses without the microphone;
/// without notifications Tiro still records.
pub async fn ensure_recording_permissions(app: &AppHandle) -> Result<(), String> {
    let kotlin = app.state::<Kotlin>().0.clone();
    kotlin.run_mobile_plugin_async::<serde_json::Value>("ensureRecordingPermissions", ()).await.map(drop).map_err(|e| e.to_string())
}

/// Starts the `microphone` foreground service, and returns the room audio it records: raw 16 kHz mono s16le, until
/// [`stop_capture`] or the notification's Stop ends it.
pub fn start_capture(app: &AppHandle) -> Result<std::fs::File, String> {
    use std::os::fd::FromRawFd;
    let capture: Capture =
        app.state::<Kotlin>().0.run_mobile_plugin("startCapture", ()).map_err(|e| format!("could not start recording: {e}"))?;
    // SAFETY: the Kotlin side detached this pipe's read end and handed it over; nothing else owns it.
    Ok(unsafe { std::fs::File::from_raw_fd(capture.fd) })
}

/// Stops recording: the room audio ends once the service has written what it has. Does nothing when not recording.
pub fn stop_capture(app: &AppHandle) {
    if let Err(e) = app.state::<Kotlin>().0.run_mobile_plugin::<serde_json::Value>("stopCapture", ()) {
        tracing::warn!("could not stop recording: {e}");
    }
}

/// Why the last recording ended on its own, when it failed rather than being stopped.
pub fn capture_problem(app: &AppHandle) -> Option<String> {
    let problem: CaptureProblem = app.state::<Kotlin>().0.run_mobile_plugin("captureProblem", ()).ok()?;
    problem.problem
}

/// A Markdown export handed to Kotlin to share or save.
#[derive(Serialize)]
struct Markdown<'a> {
    name: &'a str,
    text: &'a str,
}

#[derive(Deserialize)]
struct Saved {
    #[serde(default)]
    name: Option<String>,
}

/// Opens Android's share sheet with the export as the `.md` file `name`, shared from the app's cache through its
/// FileProvider.
pub async fn share_markdown(app: &AppHandle, name: &str, text: &str) -> Result<(), String> {
    let kotlin = app.state::<Kotlin>().0.clone();
    kotlin
        .run_mobile_plugin_async::<serde_json::Value>("shareMarkdown", Markdown { name, text })
        .await
        .map(drop)
        .map_err(|e| format!("could not share: {e}"))
}

/// Writes the export through the system "save as" picker, which starts at `name`. Returns the name the user saved
/// it under, or `None` when they cancelled.
pub async fn save_markdown(app: &AppHandle, name: &str, text: &str) -> Result<Option<String>, String> {
    let kotlin = app.state::<Kotlin>().0.clone();
    let saved: Saved =
        kotlin.run_mobile_plugin_async("saveMarkdown", Markdown { name, text }).await.map_err(|e| format!("could not save: {e}"))?;
    Ok(saved.name)
}

/// Sends the shell's log to logcat, tagged `Tiro`: a phone has no terminal to print to.
pub fn init_logging() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new("info"))
        .with_ansi(false)
        .without_time()
        .with_writer(|| Logcat(Vec::new()))
        .init();
}

/// One log line, written to logcat when the formatter is done with it.
struct Logcat(Vec<u8>);

impl std::io::Write for Logcat {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for Logcat {
    fn drop(&mut self) {
        const ANDROID_LOG_INFO: i32 = 4;
        #[link(name = "log")]
        extern "C" {
            fn __android_log_write(priority: i32, tag: *const std::ffi::c_char, text: *const std::ffi::c_char) -> i32;
        }
        let text = String::from_utf8_lossy(&self.0).trim_end().replace('\0', " ");
        if let Ok(text) = CString::new(text) {
            // SAFETY: both are NUL-terminated strings that outlive the call.
            unsafe { __android_log_write(ANDROID_LOG_INFO, c"Tiro".as_ptr(), text.as_ptr()) };
        }
    }
}
