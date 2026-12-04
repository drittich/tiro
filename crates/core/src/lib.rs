//! Pure core of Tiro: everything that can be tested without PipeWire, Tauri or the network.

pub mod acks;
pub mod ask;
pub mod assembler;
pub mod capture_watch;
// Desktop-only (the phone has no login autostart or Meeting detection): not built for Android. `update` is built
// for its `Version`, which Settings stores, but only the desktop checks for updates.
#[cfg(not(target_os = "android"))]
pub mod autostart;
pub mod chunker;
#[cfg(not(target_os = "android"))]
pub mod detection;
pub mod echo;
pub mod embeddings;
pub mod encoder;
pub mod export;
pub mod in_person;
pub mod interleaver;
pub mod keyfile;
pub mod level;
pub mod local;
pub mod openrouter;
pub mod pipeline;
pub mod platform;
pub mod queue;
pub mod recordings;
pub mod retry;
pub mod screenshots;
pub mod search;
pub mod spend;
pub mod store;
pub mod summary;
pub mod tags;
pub mod transcriber;
pub mod transcript;
pub mod transcript_builder;
pub mod update;
pub mod vad;
pub mod xdg;
