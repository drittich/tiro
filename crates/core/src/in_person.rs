//! An in-person Meeting: the phone records the room as one Room Track (ADR-0008) through the same Pipeline as the
//! desktop. Only one Meeting records at a time.

use std::io::Read;
use std::sync::Arc;

use chrono::{DateTime, FixedOffset};

use crate::pipeline::{Pipeline, PipelineConfig, PipelineEvent};
use crate::spend::SpendLedger;
use crate::store::{Meeting, MeetingStatus, MeetingStore, StoreError};
use crate::transcriber::Transcriber;
use crate::transcript::Track;

/// Names an in-person Meeting where the desktop names the meeting app: its default title is
/// `In person — YYYY-MM-DD HH:MM`, and its folder ends `-in-person`.
pub const IN_PERSON: &str = "In person";

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// Another Meeting is still recording; its title.
    #[error("“{0}” is still recording. Stop it before starting another Meeting.")]
    AlreadyRecording(String),
    #[error("could not create the Meeting folder: {0}")]
    Store(#[from] StoreError),
}

/// A Meeting recording the room. Ending the room reader stops it; `pipeline.join()` then waits for its last Chunks
/// to be queued, and the Pipeline reports `Finished` once they are transcribed.
pub struct InPersonRecording {
    pub meeting: Meeting,
    pub pipeline: Pipeline,
}

/// Creates the Meeting and starts transcribing `room`, raw 16 kHz mono s16le, as its Room Track. Refused while any
/// Meeting in the store is still recording. Must be called inside a tokio runtime.
pub fn start(
    store: Arc<MeetingStore>,
    transcriber: Arc<dyn Transcriber>,
    spend: Arc<SpendLedger>,
    config: PipelineConfig,
    room: Box<dyn Read + Send>,
    started_at: DateTime<FixedOffset>,
    on_event: impl Fn(PipelineEvent) + Send + 'static,
) -> Result<InPersonRecording, StartError> {
    if let Some(recording) = store.list()?.into_iter().find(|m| m.status == MeetingStatus::Recording) {
        return Err(StartError::AlreadyRecording(recording.title));
    }
    let meeting = store.create(IN_PERSON, started_at)?;
    let pipeline = Pipeline::start(store, meeting.clone(), transcriber, spend, config, vec![(Track::Room, room)], on_event);
    Ok(InPersonRecording { meeting, pipeline })
}
