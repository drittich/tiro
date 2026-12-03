//! Merging every Track's Segments onto one timeline.

use std::collections::HashMap;

use crate::transcript::{Segment, Track};

/// Holds Segments back until no Track can still produce an earlier one, then releases them in start order.
///
/// Each Track reports a watermark with its Segments: every Segment it emits later starts at or after it
/// (see `TrackAssembler::watermark`). A finished Track reports `f64::INFINITY`. Only the Tracks being recorded
/// hold the others back.
pub struct Interleaver {
    held: Vec<Segment>,
    watermarks: HashMap<Track, f64>,
}

impl Interleaver {
    /// `tracks` are the Tracks being recorded: any subset of You, Others and Room.
    pub fn new(tracks: &[Track]) -> Self {
        Self { held: Vec::new(), watermarks: tracks.iter().map(|&t| (t, 0.0)).collect() }
    }

    pub fn push(&mut self, track: Track, segments: Vec<Segment>, watermark: f64) -> Vec<Segment> {
        self.watermarks.insert(track, watermark);
        self.held.extend(segments);
        self.held.sort_by(|a, b| a.start.total_cmp(&b.start));

        let safe = self.watermarks.values().copied().fold(f64::INFINITY, f64::min);
        let ready = self.held.partition_point(|s| s.start <= safe);
        self.held.drain(..ready).collect()
    }
}
