//! Choosing the transcriber: Cloud or Local, as Settings say (ADR-0007).

use std::sync::Arc;

#[cfg(target_os = "linux")]
use tiro_core::local::transcriber::LocalTranscriber;
use tiro_core::openrouter::{OpenRouterTranscriber, DEFAULT_BASE_URL};
use tiro_core::transcriber::Transcriber;

#[cfg(target_os = "linux")]
use crate::local;
use crate::settings::{Settings, Transcription};

/// The transcriber the settings choose: OpenRouter with the API key, or the local model on the best device it fits.
/// Nothing silently falls back to the cloud: a Local setting without its model is an error, and so is a Local
/// setting on the phone, which is cloud-only.
pub fn transcriber(settings: &Settings) -> Result<Arc<dyn Transcriber>, String> {
    match settings.transcription {
        Transcription::Cloud => {
            let key = crate::platform::read_key().map_err(|e| e.to_string())?;
            Ok(Arc::new(OpenRouterTranscriber::new(DEFAULT_BASE_URL.into(), key, settings.stt_model.clone())))
        }
        #[cfg(target_os = "linux")]
        Transcription::Local => {
            let model = settings.local_model;
            let path = local::ready_model(model)?;
            Ok(Arc::new(LocalTranscriber::new(model, path)))
        }
        #[cfg(not(target_os = "linux"))]
        Transcription::Local => Err("Local transcription isn't available on this device: choose Cloud in Settings.".into()),
    }
}
