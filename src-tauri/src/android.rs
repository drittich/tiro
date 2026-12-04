//! The phone's platform: the app's internal files folder as the data folder, and the OpenRouter key kept by the
//! Kotlin side (`TiroPlugin`), encrypted with an AES key that never leaves the Android Keystore. The plain key is
//! handed to Rust in memory and held there; it is never written to a plain file. Tested by hand (the phone's manual
//! checklist).
//!
//! Recording is Kotlin's too (`RecordingService`): `AudioRecord` in a `microphone` foreground service writes the
//! room's raw PCM into a pipe whose read end is handed to Rust, and the core Pipeline does the rest.
//!
//! The Markdown export is rendered by the core and handed to Kotlin to share or save as it is.
//!
//! The Quick Settings tile (`RecordingTile`) stops a Meeting itself, and starts one by opening Tiro: Kotlin passes
//! the tap on here as an event, and the UI starts the Meeting through the same `start_recording` as its Start.

use std::error::Error;
use std::ffi::CString;
use std::path::PathBuf;
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{AppHandle, Emitter, Manager, Wry};
use tiro_core::keyfile::KeyError;
use tiro_core::platform::{CachedSecrets, DataFolder, Platform, SecretStore};

use crate::phone_mic::{CaptureEvent, InputDevice};

/// Where Settings says the key is kept.
const KEY_LOCATION: &str = "Tiro's app storage, encrypted with a key held in the Android Keystore";

/// The Kotlin half, `app.tiro.TiroPlugin` in `gen/android`.
#[derive(Clone)]
struct Kotlin(PluginHandle<Wry>);

impl Kotlin {
    /// The Kotlin half that [`plugin`] loaded.
    fn of(app: &AppHandle) -> Self {
        app.state::<Kotlin>().inner().clone()
    }

    /// Runs a `@Command` of `TiroPlugin` and reads its answer.
    fn call<T: DeserializeOwned>(&self, command: &str, payload: impl Serialize) -> Result<T, String> {
        self.0.run_mobile_plugin(command, payload).map_err(|e| e.to_string())
    }

    /// Runs a `@Command` of `TiroPlugin` that waits on the user, such as a permission or a picker.
    async fn call_async<T: DeserializeOwned>(&self, command: &str, payload: impl Serialize) -> Result<T, String> {
        self.0.run_mobile_plugin_async(command, payload).await.map_err(|e| e.to_string())
    }
}

/// Loads the Kotlin half. It must be added to the builder, since [`platform`] asks it for the folders.
pub fn plugin() -> TauriPlugin<Wry> {
    Builder::new("tiro")
        .setup(|app, api| {
            let kotlin = Kotlin(api.register_android_plugin("app.tiro", "TiroPlugin")?);
            // A Quick Settings tile tap reaches Rust through the Kotlin plugin's event, and the UI through this one.
            let handle = app.clone();
            let tile_tapped = Channel::new(move |_| {
                let _ = handle.emit(TILE_START_EVENT, ());
                Ok(())
            });
            kotlin.call::<serde_json::Value>("registerListener", Listener { event: "tileStart", handler: tile_tapped })?;
            app.manage(kotlin);
            Ok(())
        })
        .build()
}

/// A Quick Settings tile tap is waiting to start a Meeting. Matches `EVENTS.tileStart` in src/lib/api.ts.
const TILE_START_EVENT: &str = "tile-start";
/// Shows a view by name. Matches `EVENTS.navigate` in src/lib/api.ts.
const NAVIGATE_EVENT: &str = "navigate";

/// Subscribes Rust to an event of the Kotlin plugin, as `addPluginListener` does in JavaScript.
#[derive(Serialize)]
struct Listener {
    event: &'static str,
    handler: Channel,
}

#[derive(Deserialize)]
struct TileStart {
    requested: bool,
}

/// Whether a tile tap is waiting to start a Meeting (`RecordingTile` in `gen/android`). Taking it clears it, so
/// each tap starts at most once, and brings the Live view forward, where the start's progress or error shows.
pub fn take_tile_start(app: &AppHandle) -> bool {
    let taken = Kotlin::of(app).call::<TileStart>("takeTileStart", ());
    let requested = taken.map(|t| t.requested).unwrap_or_else(|e| {
        tracing::warn!("could not ask about the Quick Settings tile: {e}");
        false
    });
    if requested {
        let _ = app.emit(NAVIGATE_EVENT, "live");
    }
    requested
}

/// The Meeting a tile tap asked for records: if the tap opened Tiro, it goes back to the background once the
/// recording service is in the foreground.
pub fn tile_started(app: &AppHandle) {
    if let Err(e) = Kotlin::of(app).call::<serde_json::Value>("tileStarted", ()) {
        tracing::warn!("could not send Tiro back after the tile started a Meeting: {e}");
    }
}

#[derive(Deserialize)]
struct Folder {
    path: PathBuf,
}

/// The data folder is the app's internal files folder, laid out as on the desktop (ADR-0005); the config folder is
/// `config/` inside it.
pub fn platform(app: &AppHandle) -> Result<Platform, Box<dyn Error>> {
    let kotlin = Kotlin::of(app);
    let files: Folder = kotlin.call("filesDir", ())?;
    tracing::info!("data folder: {}", files.path.display());
    Ok(Platform {
        data: DataFolder::new(files.path.clone()),
        config: files.path.join("config"),
        secrets: Arc::new(CachedSecrets::new(Keystore(kotlin))),
    })
}

/// The key as the Kotlin side keeps it.
struct Keystore(Kotlin);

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
        self.0.call(command, payload).map_err(KeyError::Io)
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StartCapture {
    /// The chosen headset mic's key; `None` records with the phone's own microphones.
    device: Option<String>,
    /// Where the service reports what happens while it records.
    on_event: tauri::ipc::Channel<serde_json::Value>,
}

#[derive(Deserialize)]
struct InputDevices {
    devices: Vec<InputDevice>,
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
    let permissions: Permissions = Kotlin::of(app).call("checkPermissions", ()).ok()?;
    (permissions.microphone.as_deref() != Some("granted")).then(|| {
        "Start asks for the microphone, to record the room, and for notifications, to show that Tiro is recording and a Stop button."
            .into()
    })
}

/// Whether the microphone was asked for and refused, so Start can't ask again and only Android Settings can allow
/// it. A microphone never asked for isn't denied.
pub fn microphone_denied(app: &AppHandle) -> bool {
    let permissions: Option<Permissions> = Kotlin::of(app).call("checkPermissions", ()).ok();
    permissions.and_then(|p| p.microphone).is_some_and(|state| matches!(state.as_str(), "denied" | "prompt-with-rationale"))
}

/// Opens Tiro's page in Android Settings, where the microphone can be allowed.
pub fn open_app_settings(app: &AppHandle) -> Result<(), String> {
    Kotlin::of(app).call::<serde_json::Value>("openAppSettings", ()).map(drop)
}

#[derive(Deserialize)]
struct BatteryExemption {
    exempt: bool,
}

/// Whether Android exempts Tiro from battery optimisation.
pub fn battery_exempt(app: &AppHandle) -> Result<bool, String> {
    let answer: BatteryExemption = Kotlin::of(app).call("batteryExemption", ())?;
    Ok(answer.exempt)
}

/// Shows Android's dialog asking to exempt Tiro from battery optimisation, and returns whether it now is.
pub async fn request_battery_exemption(app: &AppHandle) -> Result<bool, String> {
    let answer: BatteryExemption = Kotlin::of(app).call_async("requestBatteryExemption", ()).await?;
    Ok(answer.exempt)
}

#[derive(Deserialize)]
struct FreeBytes {
    bytes: u64,
}

/// The bytes free where Meetings are saved.
pub fn free_bytes(app: &AppHandle) -> Option<u64> {
    let free: FreeBytes = Kotlin::of(app).call("freeBytes", ()).ok()?;
    Some(free.bytes)
}

/// Asks for the microphone and notification permissions unless they were given. Refuses without the microphone;
/// without notifications Tiro still records.
pub async fn ensure_recording_permissions(app: &AppHandle) -> Result<(), String> {
    Kotlin::of(app).call_async::<serde_json::Value>("ensureRecordingPermissions", ()).await.map(drop)
}

/// The connected headset mics, wired, Bluetooth or USB, that can record the Room Track instead of the phone's own.
pub fn list_input_devices(app: &AppHandle) -> Result<Vec<InputDevice>, String> {
    let listed: InputDevices = Kotlin::of(app).call("listInputDevices", ())?;
    Ok(listed.devices)
}

/// Starts the `microphone` foreground service, and returns the room audio it records: raw 16 kHz mono s16le, until
/// [`stop_capture`] or the notification's Stop ends it. It records from `device`, the chosen headset mic, while that
/// is connected, and from the phone's microphones otherwise; `on_event` hears when it falls back.
pub fn start_capture(
    app: &AppHandle,
    device: Option<&str>,
    on_event: impl Fn(CaptureEvent) + Send + Sync + 'static,
) -> Result<std::fs::File, String> {
    use std::os::fd::FromRawFd;
    use tauri::ipc::{Channel, InvokeResponseBody};
    let on_event = Channel::new(move |body| {
        let parsed = match body {
            InvokeResponseBody::Json(json) => serde_json::from_str::<CaptureEvent>(&json).map_err(|e| e.to_string()),
            InvokeResponseBody::Raw(_) => Err("raw bytes".to_owned()),
        };
        match parsed {
            Ok(event) => on_event(event),
            Err(e) => tracing::warn!("ignoring an unreadable event from the recording service: {e}"),
        }
        Ok(())
    });
    let start = StartCapture { device: device.map(str::to_owned), on_event };
    let capture: Capture = Kotlin::of(app).call("startCapture", start).map_err(|e| format!("could not start recording: {e}"))?;
    // SAFETY: the Kotlin side detached this pipe's read end and handed it over; nothing else owns it.
    Ok(unsafe { std::fs::File::from_raw_fd(capture.fd) })
}

/// Stops recording: the room audio ends once the service has written what it has. Does nothing when not recording.
pub fn stop_capture(app: &AppHandle) {
    if let Err(e) = Kotlin::of(app).call::<serde_json::Value>("stopCapture", ()) {
        tracing::warn!("could not stop recording: {e}");
    }
}

/// Why the last recording ended on its own, when it failed rather than being stopped.
pub fn capture_problem(app: &AppHandle) -> Option<String> {
    let problem: CaptureProblem = Kotlin::of(app).call("captureProblem", ()).ok()?;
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
    Kotlin::of(app)
        .call_async::<serde_json::Value>("shareMarkdown", Markdown { name, text })
        .await
        .map(drop)
        .map_err(|e| format!("could not share: {e}"))
}

/// Writes the export through the system "save as" picker, which starts at `name`. Returns the name the user saved
/// it under, or `None` when they cancelled.
pub async fn save_markdown(app: &AppHandle, name: &str, text: &str) -> Result<Option<String>, String> {
    // A cancelled picker resolves with nothing, which arrives as null.
    let saved: Option<Saved> =
        Kotlin::of(app).call_async("saveMarkdown", Markdown { name, text }).await.map_err(|e| format!("could not save: {e}"))?;
    Ok(saved.and_then(|s| s.name))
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
