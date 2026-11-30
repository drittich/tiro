//! Local transcription: whisper.cpp behind the `Transcriber` trait.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, Once};

use async_trait::async_trait;
use whisper_rs::{DtwMode, DtwModelPreset, DtwParameters, FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState};

use super::audio::{read_ogg_opus, WHISPER_RATE};
use super::devices::{choose_device, list_gpus, ComputeDevice};
use super::models::LocalModel;
use super::words::{words_from_tokens, Token};
use crate::spend::{Billed, Usage};
use crate::transcriber::{ChunkAudio, TranscribeError, Transcriber};
use crate::transcript::Word;

/// Transcribes Chunks with a Local model. The model loads on the first Chunk, on the device chosen right then
/// (free GPU memory changes as other apps run), and stays loaded until the transcriber is dropped, when its
/// Meeting's transcription or retry ends. Both Tracks share it and their Chunks run one at a time, so only one
/// copy is ever in memory.
pub struct LocalTranscriber {
    model: LocalModel,
    path: PathBuf,
    loaded: Arc<Mutex<Option<LoadedModel>>>,
}

struct LoadedModel {
    context: WhisperContext,
    state: WhisperState,
    device: ComputeDevice,
}

impl LocalTranscriber {
    pub fn new(model: LocalModel, path: PathBuf) -> Self {
        Self { model, path, loaded: Arc::default() }
    }
}

#[async_trait]
impl Transcriber for LocalTranscriber {
    async fn transcribe(&self, audio: &ChunkAudio) -> Billed<Vec<Word>, TranscribeError> {
        let path = audio.path.clone();
        let samples = match tokio::task::spawn_blocking(move || read_ogg_opus(&path)).await {
            Ok(Ok(samples)) => samples,
            Ok(Err(e)) => return Err(TranscribeError::Rejected(e.to_string())).into(),
            Err(e) => return Err(TranscribeError::Rejected(e.to_string())).into(),
        };
        let duration = samples.len() as f64 / WHISPER_RATE as f64;
        let (loaded, model, path) = (self.loaded.clone(), self.model, self.path.clone());
        let result = tokio::task::spawn_blocking(move || {
            let mut loaded = loaded.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if loaded.is_none() {
                *loaded = Some(load(model, &path)?);
            }
            run(loaded.as_mut().expect("loaded above"), &samples, duration)
        })
        .await
        .unwrap_or_else(|e| Err(TranscribeError::Rejected(format!("local transcription stopped: {e}"))));
        // Free, but recorded, so a Meeting's audio minutes still add up.
        let usage = result.is_ok().then(|| Usage {
            model: model.spend_model(),
            cost: 0.0,
            estimated: false,
            prompt_tokens: None,
            completion_tokens: None,
            seconds: Some(duration),
            generation_id: None,
        });
        Billed { result, usage }
    }
}

fn load(model: LocalModel, path: &std::path::Path) -> Result<LoadedModel, TranscribeError> {
    static LOGGING: Once = Once::new();
    LOGGING.call_once(whisper_rs::install_logging_hooks);
    let unavailable = |e: String| TranscribeError::Unavailable(format!("could not load the local model {}: {e}", model.name()));
    if !path.is_file() {
        return Err(TranscribeError::Unavailable(format!(
            "the local model {} isn't downloaded; download it in Settings → Transcription",
            model.name()
        )));
    }
    let preset = match model {
        LocalModel::LargeV3Turbo => DtwModelPreset::LargeV3Turbo,
        LocalModel::LargeV3 => DtwModelPreset::LargeV3,
    };
    let mut params = WhisperContextParameters::default();
    // Word starts come from DTW, which flash attention would turn off.
    params.flash_attn(false).dtw_parameters(DtwParameters { mode: DtwMode::ModelPreset { model_preset: preset }, ..Default::default() });
    // Chosen just before loading: a GPU without room would abort the process (see `choose_device`).
    let device = choose_device(&list_gpus(), model.memory_needed());
    match &device {
        ComputeDevice::Gpu(gpu) => params.use_gpu(true).gpu_device(gpu.ordinal),
        ComputeDevice::Cpu => params.use_gpu(false),
    };
    let path = path.to_str().ok_or_else(|| unavailable("its path isn't UTF-8".into()))?;
    let context = WhisperContext::new_with_params(path, params).map_err(|e| unavailable(e.to_string()))?;
    let state = context.create_state().map_err(|e| unavailable(e.to_string()))?;
    tracing::info!("loaded local model {} on {:?}", model.name(), device);
    Ok(LoadedModel { context, state, device })
}

fn run(loaded: &mut LoadedModel, samples: &[f32], duration: f64) -> Result<Vec<Word>, TranscribeError> {
    if samples.is_empty() {
        return Ok(Vec::new());
    }
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_language(Some("en"));
    // Hallucination guards: each Chunk stands alone, so a phrase can't echo on from the last one, and
    // non-speech tokens ("[Music]", "(laughs)") are never produced.
    params.set_no_context(true);
    params.set_suppress_nst(true);
    params.set_token_timestamps(true);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_special(false);
    params.set_print_timestamps(false);
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    // On a GPU the CPU only prepares the audio; on the CPU, about one thread per physical core.
    let threads = match loaded.device {
        ComputeDevice::Gpu(_) => 4,
        ComputeDevice::Cpu => (cores / 2).max(1),
    };
    params.set_n_threads(threads.min(cores) as i32);
    loaded.state.full(params, samples).map_err(|e| TranscribeError::Rejected(format!("local transcription failed: {e}")))?;

    let eot = loaded.context.token_eot();
    let seconds = |centiseconds: i64| centiseconds as f64 / 100.0;
    let mut tokens = Vec::new();
    for segment in loaded.state.as_iter() {
        for i in 0..segment.n_tokens() {
            let Some(token) = segment.get_token(i) else { continue };
            if token.token_id() >= eot {
                continue;
            }
            let data = token.token_data();
            let Ok(text) = token.to_str_lossy() else { continue };
            let aligned = if data.t_dtw >= 0 { data.t_dtw } else { data.t0 };
            tokens.push(Token { text: text.into_owned(), aligned: seconds(aligned), end: seconds(data.t1) });
        }
    }
    Ok(words_from_tokens(&tokens, duration))
}
