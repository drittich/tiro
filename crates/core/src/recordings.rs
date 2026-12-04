//! Kept recordings: the transcribed Chunks "keep recordings" moved to a Meeting's `recordings/` folder, under the
//! names they had in `chunks/`, and which of them plays a Segment.

use std::io::ErrorKind;
use std::path::Path;

use serde::Serialize;

use crate::retry::{parse_chunk_file_name, RECORDINGS_DIR};
use crate::transcript::{Segment, Track};

/// A kept Chunk: its Track, where it runs in Meeting time (seconds), and its file name in `recordings/`.
#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    pub track: Track,
    pub start: f64,
    pub end: f64,
    pub file: String,
}

/// Where a Segment's audio is: the kept Chunk's file name, and how far into it (seconds) the Segment starts.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SegmentAudio {
    pub file: String,
    pub offset: f64,
}

/// The Meeting's kept Chunks, by file name; none when it has no `recordings/`. Files not named like a Chunk are
/// left out.
pub fn list(meeting_dir: &Path) -> std::io::Result<Vec<Recording>> {
    let entries = match std::fs::read_dir(meeting_dir.join(RECORDINGS_DIR)) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    for entry in entries {
        let Ok(file) = entry?.file_name().into_string() else { continue };
        if let Some((track, span)) = parse_chunk_file_name(&file) {
            out.push(Recording { track, start: span.start, end: span.end, file });
        }
    }
    out.sort_by(|a, b| a.file.cmp(&b.file));
    Ok(out)
}

/// The kept Chunk of the Segment's Track that covers its start, and the offset into it. Chunks overlap (2 s), so
/// a start in the overlap is in two: the later one is chosen, which has more of what follows.
pub fn for_segment(recordings: &[Recording], segment: &Segment) -> Option<SegmentAudio> {
    recordings
        .iter()
        .filter(|r| r.track == segment.track && r.start <= segment.start && segment.start < r.end)
        .max_by(|a, b| a.start.total_cmp(&b.start))
        .map(|r| SegmentAudio { file: r.file.clone(), offset: segment.start - r.start })
}
