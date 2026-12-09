mod common;

use std::path::PathBuf;

use tiro_core::encoder::write_ogg_opus;
use tiro_core::local::devices::{choose_device, list_gpus};
use tiro_core::local::models::LocalModel;
use tiro_core::local::transcriber::LocalTranscriber;
use tiro_core::transcriber::{ChunkAudio, TranscribeError, Transcriber};

fn chunk(dir: &std::path::Path, wav: &str, from: f64, to: f64) -> ChunkAudio {
    let samples = common::fixture_samples(wav);
    let path = dir.join("others-00000-000000000-000020000.ogg");
    write_ogg_opus(&path, 16_000, &samples[(from * 16_000.0) as usize..(to * 16_000.0) as usize]).unwrap();
    ChunkAudio { path, duration: to - from }
}

#[tokio::test]
async fn without_its_model_local_transcription_is_unavailable_and_costs_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("ggml-large-v3-turbo-q8_0.bin");
    let transcriber = LocalTranscriber::new(LocalModel::LargeV3Turbo, missing);

    let billed = transcriber.transcribe(&chunk(dir.path(), "others-62s.wav", 0.0, 2.0)).await;

    assert!(matches!(billed.result, Err(TranscribeError::Unavailable(_))), "{:?}", billed.result);
    assert_eq!(billed.usage, None);
}

/// Needs the model: TIRO_TEST_MODEL=~/.local/share/tiro/models/ggml-large-v3-turbo-q8_0.bin cargo test --release
/// --features vulkan --test local_transcriber -- --ignored
#[tokio::test]
#[ignore = "needs a downloaded model; slow without a GPU"]
async fn a_chunk_is_transcribed_into_timed_words_on_the_best_device() {
    let model_path = PathBuf::from(std::env::var("TIRO_TEST_MODEL").expect("TIRO_TEST_MODEL names a model file"));
    let model = if model_path.to_string_lossy().contains("turbo") { LocalModel::LargeV3Turbo } else { LocalModel::LargeV3 };
    eprintln!("device: {:?}", choose_device(&list_gpus(), model.memory_needed()));
    let dir = tempfile::tempdir().unwrap();
    // "I redid the layout. It's, uh, it's a cleaner design." then a pause from 3.94 s to 5.00 s.
    let audio = chunk(dir.path(), "others-62s.wav", 0.0, 20.0);
    let transcriber = LocalTranscriber::new(model, model_path);

    let billed = transcriber.transcribe(&audio).await;

    let words = billed.result.unwrap();
    let text: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
    eprintln!("{}", text.join(" "));
    let design = words.iter().position(|w| w.text == "design.").expect("design.");
    assert!(words[design].end < 4.3, "{:?}", words[design]);
    assert!(words[design + 1].start > 4.8, "the pause survives: {:?}", words[design + 1]);
    assert!(words.windows(2).all(|w| w[0].start <= w[1].start && w[0].end <= w[1].start + 1e-9));
    assert!(words.iter().all(|w| (0.0..=20.0).contains(&w.start) && w.end <= 20.0));
    let usage = billed.usage.unwrap();
    assert_eq!((usage.model.as_str(), usage.cost, usage.seconds), (model.spend_model().as_str(), 0.0, Some(20.0)));

    // The model stays loaded: a second Chunk on the same transcriber works too.
    let again = transcriber.transcribe(&chunk(dir.path(), "you-62s.wav", 40.0, 50.0)).await;
    assert!(!again.result.unwrap().is_empty());
}

/// whisper.cpp's last decode window of this Chunk is too short for DTW's median filter; unpatched, it asserts and
/// aborts the whole app (ticket 47). Same model setup as above.
#[tokio::test]
#[ignore = "needs a downloaded model; slow without a GPU"]
async fn a_chunk_ending_in_a_sliver_of_a_window_is_transcribed_instead_of_aborting() {
    let model_path = PathBuf::from(std::env::var("TIRO_TEST_MODEL").expect("TIRO_TEST_MODEL names a model file"));
    let model = if model_path.to_string_lossy().contains("turbo") { LocalModel::LargeV3Turbo } else { LocalModel::LargeV3 };
    let dir = tempfile::tempdir().unwrap();
    let audio = chunk(dir.path(), "others-62s.wav", 4.0, 34.12);

    let words = LocalTranscriber::new(model, model_path).transcribe(&audio).await.result.unwrap();

    assert!(!words.is_empty());
    assert!(words.iter().all(|w| w.start >= 0.0 && w.start <= w.end && w.end <= audio.duration + 1e-6), "{words:?}");
}
