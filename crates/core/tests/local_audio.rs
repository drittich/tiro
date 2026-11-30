mod common;

use tiro_core::encoder::write_ogg_opus;
use tiro_core::local::audio::read_ogg_opus;

#[test]
fn a_chunk_decodes_to_as_many_samples_as_were_encoded_and_sounds_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("others-00000-000000000-000005000.ogg");
    let samples = &common::fixture_samples("others-62s.wav")[..5 * 16_000];
    write_ogg_opus(&path, 16_000, samples).unwrap();

    let decoded = read_ogg_opus(&path).unwrap();

    assert_eq!(decoded.len(), samples.len());
    // Lossy, but the same signal: the error is small next to the signal.
    let original: Vec<f32> = samples.iter().map(|&s| s as f32 / 32768.0).collect();
    let power = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
    let error: Vec<f32> = original.iter().zip(&decoded).map(|(a, b)| a - b).collect();
    let snr_db = 10.0 * (power(&original) / power(&error)).log10();
    assert!(snr_db > 10.0, "SNR {snr_db:.1} dB");
}

#[test]
fn a_file_that_is_not_ogg_opus_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.ogg");
    std::fs::write(&path, b"not audio").unwrap();

    assert!(read_ogg_opus(&path).is_err());
}
