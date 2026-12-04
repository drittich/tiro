//! The phone's platform: the app's internal files folder as the data folder, and the OpenRouter key kept by the
//! Kotlin side (`TiroPlugin`), encrypted with an AES key that never leaves the Android Keystore. The plain key is
//! handed to Rust in memory and held there; it is never written to a plain file. Tested by hand (the phone's manual
//! checklist).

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
