use std::io::{Cursor, Read};
use std::sync::{Arc, Mutex};

use tiro_core::level::{LevelMeter, SILENCE_DBFS};

/// Raw s16le of `n` samples, all `value`.
fn constant(value: i16, n: usize) -> Vec<u8> {
    std::iter::repeat_n(value.to_le_bytes(), n).flatten().collect()
}

/// Reads all of `audio` through a meter measuring every `window` samples, in reads of `read_size` bytes.
fn meter(audio: Vec<u8>, window: usize, read_size: usize) -> (Vec<u8>, Vec<f32>) {
    let levels = Arc::new(Mutex::new(Vec::new()));
    let heard = levels.clone();
    let mut reader = LevelMeter::new(Cursor::new(audio), window, move |db| heard.lock().unwrap().push(db));
    let mut out = Vec::new();
    let mut buf = vec![0u8; read_size];
    loop {
        let n = reader.read(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    let levels = levels.lock().unwrap().clone();
    (out, levels)
}

#[test]
fn the_audio_passes_through_unchanged() {
    let audio: Vec<u8> = (0..10_000u32).map(|i| (i * 7 % 251) as u8).collect();
    assert_eq!(meter(audio.clone(), 1600, 333).0, audio);
}

#[test]
fn each_window_reports_its_rms_level_in_dbfs() {
    let mut audio = constant(0, 1600);
    audio.extend(constant(16384, 1600));
    audio.extend(constant(-32768, 1600));

    // Odd-sized reads split samples across reads.
    let (_, levels) = meter(audio, 1600, 999);

    assert_eq!(levels.len(), 3);
    assert_eq!(levels[0], SILENCE_DBFS, "digital silence is the floor");
    assert!((levels[1] - -6.02).abs() < 0.01, "half scale is -6 dBFS: {}", levels[1]);
    assert!(levels[2].abs() < 0.01, "full scale is 0 dBFS: {}", levels[2]);
}

#[test]
fn a_partial_window_at_the_end_is_not_reported() {
    let (_, levels) = meter(constant(1000, 2500), 1600, 4096);
    assert_eq!(levels.len(), 1);
}
