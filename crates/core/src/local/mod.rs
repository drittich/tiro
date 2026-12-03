//! Local transcription (ADR-0007): whisper.cpp on this machine's GPU or CPU, as an alternative to the cloud.

pub mod devices;
pub mod words;
pub mod audio;
pub mod models;
// whisper.cpp is desktop-only: the phone is cloud-only, so it isn't built for Android.
#[cfg(not(target_os = "android"))]
pub mod transcriber;
