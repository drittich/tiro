mod common;

use std::io::{Cursor, Read};
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::DateTime;
use tiro_core::pipeline::{Chunking, Pipeline, PipelineConfig, PipelineEvent};
use tiro_core::retry::retry_failed_chunks;
use tiro_core::spend::{Billed, SpendKind, SpendLedger, Usage};
use tiro_core::store::{Meeting, MeetingStatus, MeetingStore};
use tiro_core::transcriber::{ChunkAudio, TranscribeError, Transcriber};
use tiro_core::transcript::{Track, Word};

/// Transcribes every Chunk, but write-protects `chunks/` first, so the transcribed file cannot be deleted.
struct UndeletableChunks;

#[async_trait]
impl Transcriber for UndeletableChunks {
    async fn transcribe(&self, audio: &ChunkAudio) -> Billed<Vec<Word>, TranscribeError> {
        let dir = audio.path.parent().unwrap();
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        Ok(vec![Word { text: "hello".into(), start: 0.2, end: 0.6 }]).into()
    }
}

#[tokio::test]
async fn a_meeting_with_chunks_left_on_disk_finishes_incomplete() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(MeetingStore::open(&dir.path().join("meetings"), &dir.path().join("index.sqlite")).unwrap());
    let meeting = store.create("Manual", DateTime::parse_from_rfc3339("2026-10-17T14:05:00-04:00").unwrap()).unwrap();
    let config = PipelineConfig { chunking: Chunking::Fixed(1.0), overlap_secs: 0.0, ..PipelineConfig::default() };
    let silence: Box<dyn Read + Send> = Box::new(Cursor::new(vec![0u8; 16_000 * 2]));

    let (events, mut finished) = tokio::sync::mpsc::unbounded_channel();
    let spend = Arc::new(SpendLedger::new(dir.path().join("spend.jsonl")));
    let inputs = vec![(Track::Others, silence)];
    let pipeline = Pipeline::start(store.clone(), meeting.clone(), Arc::new(UndeletableChunks), spend, config, inputs, move |e| {
        if matches!(e, PipelineEvent::Finished { .. }) {
            let _ = events.send(());
        }
    });
    tokio::task::spawn_blocking(move || pipeline.join()).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), finished.recv()).await.expect("finished");
    std::fs::set_permissions(meeting.chunks_dir(), std::fs::Permissions::from_mode(0o755)).unwrap();

    assert_eq!(std::fs::read_dir(meeting.chunks_dir()).unwrap().count(), 1, "the transcribed Chunk could not be deleted");
    assert_eq!(store.get(&meeting.id).unwrap().status, MeetingStatus::Incomplete, "so the retry after stop picks it up");
}

/// Transcribes every Chunk as one word, charging for each.
struct Charging;

#[async_trait]
impl Transcriber for Charging {
    async fn transcribe(&self, audio: &ChunkAudio) -> Billed<Vec<Word>, TranscribeError> {
        let usage = Usage {
            model: "elevenlabs/scribe-v2".into(),
            cost: 0.0002,
            estimated: false,
            prompt_tokens: None,
            completion_tokens: None,
            seconds: Some(audio.duration),
            generation_id: None,
        };
        Billed { result: Ok(vec![Word { text: "hello".into(), start: 0.2, end: 0.6 }]), usage: Some(usage) }
    }
}

#[tokio::test]
async fn each_chunk_transcribed_while_recording_is_recorded_against_the_meeting() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(MeetingStore::open(&dir.path().join("meetings"), &dir.path().join("index.sqlite")).unwrap());
    let meeting = store.create("Manual", DateTime::parse_from_rfc3339("2026-10-17T14:05:00-04:00").unwrap()).unwrap();
    let config = PipelineConfig { chunking: Chunking::Fixed(1.0), overlap_secs: 0.0, ..PipelineConfig::default() };
    let two_seconds: Box<dyn Read + Send> = Box::new(Cursor::new(vec![0u8; 16_000 * 2 * 2]));
    let spend = Arc::new(SpendLedger::new(dir.path().join("spend.jsonl")));

    let (events, mut finished) = tokio::sync::mpsc::unbounded_channel();
    let inputs = vec![(Track::Others, two_seconds)];
    let pipeline = Pipeline::start(store.clone(), meeting.clone(), Arc::new(Charging), spend.clone(), config, inputs, move |e| {
        if matches!(e, PipelineEvent::Finished { .. }) {
            let _ = events.send(());
        }
    });
    tokio::task::spawn_blocking(move || pipeline.join()).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), finished.recv()).await.expect("finished");

    let entries = spend.entries();
    assert_eq!(entries.len(), 2, "one per Chunk");
    assert!(entries.iter().all(|e| e.kind == SpendKind::Transcription && e.meeting_id.as_deref() == Some(meeting.id.as_str())));
}

/// Hears one word in the middle of each Chunk, named after the Chunk's index; rejects the Chunks in `reject`.
#[derive(Default)]
struct OneWordPerChunk {
    reject: Vec<u32>,
    heard: std::sync::Mutex<Vec<String>>,
}

#[async_trait]
impl Transcriber for OneWordPerChunk {
    async fn transcribe(&self, audio: &ChunkAudio) -> Billed<Vec<Word>, TranscribeError> {
        let name = audio.path.file_name().unwrap().to_string_lossy().into_owned();
        let (_, span) = tiro_core::retry::parse_chunk_file_name(&name).unwrap();
        if self.reject.contains(&span.index) {
            return Err(TranscribeError::Rejected("bad audio".into())).into();
        }
        let word = format!("chunk{}.", span.index);
        self.heard.lock().unwrap().push(word.clone());
        let mid = audio.duration / 2.0;
        Ok(vec![Word { text: word, start: mid - 0.2, end: mid + 0.2 }]).into()
    }
}

fn room_reader() -> Box<dyn Read + Send> {
    let samples = common::fixture_samples("others-62s.wav");
    Box::new(Cursor::new(samples.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>()))
}

/// Records one Meeting from a single Room Track and waits until it has finished.
async fn record_room(store: &Arc<MeetingStore>, spend: &Arc<SpendLedger>, transcriber: Arc<OneWordPerChunk>) -> Meeting {
    let meeting = store.create("Manual", DateTime::parse_from_rfc3339("2026-10-17T14:05:00-04:00").unwrap()).unwrap();
    let (events, mut finished) = tokio::sync::mpsc::unbounded_channel();
    let inputs = vec![(Track::Room, room_reader())];
    let pipeline =
        Pipeline::start(store.clone(), meeting.clone(), transcriber, spend.clone(), PipelineConfig::default(), inputs, move |e| {
            if matches!(e, PipelineEvent::Finished { .. }) {
                let _ = events.send(());
            }
        });
    tokio::task::spawn_blocking(move || pipeline.join()).await.unwrap();
    tokio::time::timeout(Duration::from_secs(60), finished.recv()).await.expect("finished");
    meeting
}

#[tokio::test]
async fn a_room_only_meeting_finishes_complete_with_only_room_segments_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(MeetingStore::open(&dir.path().join("meetings"), &dir.path().join("index.sqlite")).unwrap());
    let spend = Arc::new(SpendLedger::new(dir.path().join("spend.jsonl")));
    let transcriber = Arc::new(OneWordPerChunk::default());

    let meeting = record_room(&store, &spend, transcriber.clone()).await;

    let transcript = store.transcript(&meeting).unwrap();
    let heard = transcriber.heard.lock().unwrap().clone();
    assert!(heard.len() > 1, "the fixture is cut into several Chunks");
    assert!(transcript.iter().all(|s| s.track == Track::Room));
    assert_eq!(transcript.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" "), heard.join(" "), "every word kept, in order");
    assert!(transcript.windows(2).all(|p| p[0].start <= p[1].start));
    assert_eq!(store.get(&meeting.id).unwrap().status, MeetingStatus::Complete);
}

#[tokio::test]
async fn a_room_only_meeting_with_chunks_left_on_disk_finishes_incomplete_and_retry_completes_it() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(MeetingStore::open(&dir.path().join("meetings"), &dir.path().join("index.sqlite")).unwrap());
    let spend = Arc::new(SpendLedger::new(dir.path().join("spend.jsonl")));

    let meeting = record_room(&store, &spend, Arc::new(OneWordPerChunk { reject: vec![1], ..Default::default() })).await;
    assert_eq!(store.get(&meeting.id).unwrap().status, MeetingStatus::Incomplete);
    assert!(!store.transcript(&meeting).unwrap().iter().any(|s| s.text == "chunk1."));

    let report = retry_failed_chunks(&store, &meeting.id, &OneWordPerChunk::default(), &PipelineConfig::default(), &spend).await;

    assert_eq!((report.recovered, report.remaining), (1, 0));
    assert_eq!(store.get(&meeting.id).unwrap().status, MeetingStatus::Complete);
    let transcript = store.transcript(&meeting).unwrap();
    assert!(transcript.iter().all(|s| s.track == Track::Room));
    let texts: Vec<&str> = transcript.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(&texts[..3], ["chunk0.", "chunk1.", "chunk2."], "the recovered Chunk is placed on the timeline");
}
