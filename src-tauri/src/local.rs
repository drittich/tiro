//! Local transcription in the app (ticket 46, ADR-0007): the models folder, downloads with progress, and which
//! device a model would run on. The decisions are tested in `tiro_core::local`; this glue is tested by hand.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tiro_core::local::devices::{choose_device, list_gpus, ComputeDevice, GpuDevice};
use tiro_core::local::models::{HttpFetcher, LocalModel, ModelState, ModelStore};

use crate::settings;

/// A model's download state changed; the UI reloads `local_status`. Matches `EVENTS.localModels` in src/lib/api.ts.
pub const LOCAL_MODELS_EVENT: &str = "local-models";
/// How often a running download reports progress.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// Downloads in progress, and the last one's problem, per model.
#[derive(Default)]
pub struct Downloads {
    running: Mutex<HashMap<LocalModel, Running>>,
    problems: Mutex<HashMap<LocalModel, String>>,
}

struct Running {
    done: u64,
    cancel: Arc<AtomicBool>,
}

fn store() -> ModelStore {
    ModelStore::new(settings::data_dir().join("models"))
}

/// What Settings shows about local transcription. Matches `LocalStatus` in src/lib/api.ts.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalStatus {
    models: Vec<ModelView>,
    /// Every GPU found, whether or not it has room now.
    gpus: Vec<GpuView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelView {
    id: LocalModel,
    /// Bytes.
    size: u64,
    state: DownloadState,
    /// Bytes on disk, or downloaded so far.
    downloaded: u64,
    /// The last download's problem, until the next one starts.
    problem: Option<String>,
    /// Where it would run now; `None` is the CPU.
    device: Option<GpuView>,
}

/// `ModelState`, plus a download in progress. Matches `LocalModelView.state` in src/lib/api.ts.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum DownloadState {
    Missing,
    Partial,
    Downloading,
    Ready,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct GpuView {
    name: String,
    /// Bytes.
    total: u64,
    free: u64,
}

impl From<&GpuDevice> for GpuView {
    fn from(gpu: &GpuDevice) -> Self {
        Self { name: gpu.name.clone(), total: gpu.total, free: gpu.free }
    }
}

pub fn status(app: &AppHandle) -> LocalStatus {
    let downloads = app.state::<Downloads>();
    let running = downloads.running.lock().unwrap();
    let problems = downloads.problems.lock().unwrap();
    let store = store();
    let gpus = list_gpus();
    let models = LocalModel::ALL
        .into_iter()
        .map(|id| {
            let file = id.file();
            let (state, downloaded) = match (running.get(&id), store.state(&file)) {
                (Some(r), _) => (DownloadState::Downloading, r.done),
                (None, ModelState::Ready) => (DownloadState::Ready, file.size),
                (None, ModelState::Partial { downloaded }) => (DownloadState::Partial, downloaded),
                (None, ModelState::Missing) => (DownloadState::Missing, 0),
            };
            let device = match choose_device(&gpus, id.memory_needed()) {
                ComputeDevice::Gpu(gpu) => Some(GpuView::from(&gpu)),
                ComputeDevice::Cpu => None,
            };
            ModelView { id, size: file.size, state, downloaded, problem: problems.get(&id).cloned(), device }
        })
        .collect();
    LocalStatus { models, gpus: gpus.iter().map(GpuView::from).collect() }
}

/// Starts downloading the model in the background, or resumes it; does nothing if it is already downloading.
pub fn download(app: &AppHandle, model: LocalModel) {
    let downloads = app.state::<Downloads>();
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut running = downloads.running.lock().unwrap();
        if running.contains_key(&model) {
            return;
        }
        let done = match store().state(&model.file()) {
            ModelState::Partial { downloaded } => downloaded,
            _ => 0,
        };
        running.insert(model, Running { done, cancel: cancel.clone() });
    }
    downloads.problems.lock().unwrap().remove(&model);
    let _ = app.emit(LOCAL_MODELS_EVENT, ());

    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let last = Mutex::new(Instant::now());
        let progress = |done: u64| {
            if let Some(r) = app.state::<Downloads>().running.lock().unwrap().get_mut(&model) {
                r.done = done;
            }
            let mut last = last.lock().unwrap();
            if last.elapsed() >= PROGRESS_EVERY {
                *last = Instant::now();
                let _ = app.emit(LOCAL_MODELS_EVENT, ());
            }
        };
        let result = store().download(&model.file(), &HttpFetcher::default(), &cancel, &progress).await;
        let downloads = app.state::<Downloads>();
        downloads.running.lock().unwrap().remove(&model);
        match result {
            Ok(()) => tracing::info!("downloaded local model {}", model.name()),
            Err(tiro_core::local::models::DownloadError::Cancelled) => {}
            Err(e) => {
                tracing::warn!("could not download local model {}: {e}", model.name());
                downloads.problems.lock().unwrap().insert(model, capitalized(&e.to_string()));
            }
        }
        let _ = app.emit(LOCAL_MODELS_EVENT, ());
    });
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// Stops the model's download, keeping what has arrived so the next one resumes.
pub fn cancel(app: &AppHandle, model: LocalModel) {
    if let Some(r) = app.state::<Downloads>().running.lock().unwrap().get(&model) {
        r.cancel.store(true, Ordering::SeqCst);
    }
}

/// Deletes the model, or what has been downloaded of it. Refused while it downloads.
pub fn delete(app: &AppHandle, model: LocalModel) -> Result<(), String> {
    if app.state::<Downloads>().running.lock().unwrap().contains_key(&model) {
        return Err("Cancel the download first.".into());
    }
    app.state::<Downloads>().problems.lock().unwrap().remove(&model);
    store().delete(&model.file()).map_err(|e| format!("could not delete the model: {e}"))?;
    let _ = app.emit(LOCAL_MODELS_EVENT, ());
    Ok(())
}

/// The model's file once it is downloaded.
pub fn ready_model(model: LocalModel) -> Result<PathBuf, String> {
    let store = store();
    let file = model.file();
    match store.state(&file) {
        ModelState::Ready => Ok(store.path(&file)),
        _ => Err(format!("The local model {} isn't downloaded yet. Download it in Settings → Transcription.", model.name())),
    }
}

/// Logs the GPUs local transcription could use, at startup, so a missing driver shows in the log.
pub fn log_devices_in_background() {
    std::thread::spawn(|| {
        let gpus = list_gpus();
        if gpus.is_empty() {
            tracing::info!("local transcription: no GPU found; it would run on the CPU");
        }
        for gpu in gpus {
            tracing::info!("local transcription: {} ({:?}, {} MiB free of {} MiB)", gpu.name, gpu.kind, gpu.free >> 20, gpu.total >> 20);
        }
    });
}
