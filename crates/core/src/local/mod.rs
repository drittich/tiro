//! Local transcription (ADR-0007): whisper.cpp on this machine's GPU or CPU, as an alternative to the cloud.

pub mod devices;
pub mod words;
pub mod audio;
pub mod models;
pub mod transcriber;
