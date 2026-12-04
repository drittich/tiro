//! The input level meter: how loud the microphone is, for the Live view, measured on the way into the Pipeline.

use std::io::Read;

/// The level reported for digital silence, and the floor for anything quieter.
pub const SILENCE_DBFS: f32 = -90.0;

/// Passes raw s16le mono audio through unchanged, calling `on_level` with the RMS level in dBFS of every `window`
/// samples read.
pub struct LevelMeter<R> {
    inner: R,
    window: usize,
    on_level: Box<dyn FnMut(f32) + Send>,
    sum_squares: f64,
    samples: usize,
    /// The first byte of a sample split across reads.
    carry: Option<u8>,
}

impl<R: Read> LevelMeter<R> {
    pub fn new(inner: R, window: usize, on_level: impl FnMut(f32) + Send + 'static) -> Self {
        Self { inner, window: window.max(1), on_level: Box::new(on_level), sum_squares: 0.0, samples: 0, carry: None }
    }

    fn measure(&mut self, mut bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if let Some(lo) = self.carry.take() {
            self.add(i16::from_le_bytes([lo, bytes[0]]));
            bytes = &bytes[1..];
        }
        let (pairs, rest) = bytes.as_chunks::<2>();
        for &pair in pairs {
            self.add(i16::from_le_bytes(pair));
        }
        self.carry = rest.first().copied();
    }

    fn add(&mut self, sample: i16) {
        let s = f64::from(sample) / 32768.0;
        self.sum_squares += s * s;
        self.samples += 1;
        if self.samples == self.window {
            let rms = (self.sum_squares / self.samples as f64).sqrt();
            let db = if rms > 0.0 { (20.0 * rms.log10()) as f32 } else { SILENCE_DBFS };
            (self.on_level)(db.max(SILENCE_DBFS));
            self.sum_squares = 0.0;
            self.samples = 0;
        }
    }
}

impl<R: Read> Read for LevelMeter<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.measure(&buf[..n]);
        Ok(n)
    }
}
