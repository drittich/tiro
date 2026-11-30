//! Choosing the transcriber: Cloud or Local, as Settings say (ADR-0007).

use std::sync::Arc;

use tiro_core::keyfile::{default_key_path, read_key};
use tiro_core::local::transcriber::LocalTranscriber;
use tiro_core::openrouter::{OpenRouterTranscriber, DEFAULT_BASE_URL};
use tiro_core::transcriber::Transcriber;

use crate::local;
use crate::settings::{Settings, Transcription};

/// The transcriber the settings choose: OpenRouter with the API key, or the local model on the best device it fits.
/// Nothing silently falls back to the cloud: a Local setting without its model is an error.
pub fn transcriber(settings: &Settings) -> Result<Arc<dyn Transcriber>, String> {
    match settings.transcription {
        Transcription::Cloud => {
            let key = read_key(&default_key_path()).map_err(|e| e.to_string())?;
            Ok(Arc::new(OpenRouterTranscriber::new(DEFAULT_BASE_URL.into(), key, settings.stt_model.clone())))
        }
        Transcription::Local => {
            let model = settings.local_model;
            let path = local::ready_model(model)?;
            Ok(Arc::new(LocalTranscriber::new(model, path)))
        }
    }
}
