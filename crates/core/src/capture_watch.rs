//! What the phone says about a recording besides its Transcript: that it is paused while the OS silences the
//! microphone (an incoming phone call takes it, for example), and that free storage is running low. The shell reads
//! the free space every few seconds and hears from the recording service when the microphone is silenced; this
//! decides when the Live view hears about it.

use serde::Serialize;

/// Below this much free storage a recording Meeting warns. A Meeting's Chunks take a few megabytes an hour, so this
/// is hours of room; it is what the rest of the phone needs that runs out first.
pub const LOW_STORAGE_BYTES: u64 = 500_000_000;
/// The warning clears only above this, so a little freed or used doesn't flicker it.
const STORAGE_OK_BYTES: u64 = 1_000_000_000;

/// What the Live view shows about the recording. Matches `CaptureStatus` in src/lib/api.ts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureStatus {
    /// The OS silences the microphone. Silence is still recorded, so the timeline stays true.
    pub paused: bool,
    /// The low-storage warning, while free storage is low.
    pub low_storage: Option<String>,
}

/// Turns readings of the microphone and free storage into changes of [`CaptureStatus`].
#[derive(Debug, Default)]
pub struct CaptureWatch {
    status: CaptureStatus,
}

impl CaptureWatch {
    /// The OS silenced the microphone, or gave it back. Returns the new status when it changed.
    pub fn silenced(&mut self, silenced: bool) -> Option<CaptureStatus> {
        self.update(CaptureStatus { paused: silenced, ..self.status.clone() })
    }

    /// A reading of the bytes free where the Meeting is saved. Returns the new status when it changed.
    pub fn free_bytes(&mut self, free_bytes: u64) -> Option<CaptureStatus> {
        let low_storage = match &self.status.low_storage {
            Some(warning) if free_bytes < STORAGE_OK_BYTES => Some(warning.clone()),
            _ if free_bytes < LOW_STORAGE_BYTES => Some(format!(
                "The phone has only {} MB of storage left. Free some up, or recording stops when it runs out.",
                free_bytes / 1_000_000
            )),
            _ => None,
        };
        self.update(CaptureStatus { low_storage, ..self.status.clone() })
    }

    fn update(&mut self, status: CaptureStatus) -> Option<CaptureStatus> {
        (status != self.status).then(|| {
            self.status = status.clone();
            status
        })
    }
}
