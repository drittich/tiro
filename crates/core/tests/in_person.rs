//! Recording an in-person Meeting on the phone: one Room Track, from Start to its Summary.

mod common;

use std::io::{Cursor, Read};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::DateTime;
use tiro_core::in_person::{self, StartError};
use tiro_core::pipeline::{PipelineConfig, PipelineEvent};
use tiro_core::retry::retry_failed_chunks;
use tiro_core::spend::{Billed, SpendLedger};
use tiro_core::store::{Meeting, MeetingStatus, MeetingStore};
use tiro_core::summary::{summarize_meeting, SummarizeError, Summarizer, SummarySettings, ROOM_PROMPT_TEMPLATE};
use tiro_core::tags::tag_meeting;
use tiro_core::transcriber::{ChunkAudio, TranscribeError, Transcriber};
use tiro_core::transcript::{Track, Word};

/// Hears one word in the middle of each Chunk.
struct OneWordPerChunk;

#[async_trait]
impl Transcriber for OneWordPerChunk {
    async fn transcribe(&self, audio: &ChunkAudio) -> Billed<Vec<Word>, TranscribeError> {
        let mid = audio.duration / 2.0;
        Ok(vec![Word { text: "hello.".into(), start: mid - 0.2, end: mid + 0.2 }]).into()
    }
}

struct Data {
    _dir: tempfile::TempDir,
    store: Arc<MeetingStore>,
    spend: Arc<SpendLedger>,
}

fn data() -> Data {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(MeetingStore::open(&dir.path().join("meetings"), &dir.path().join("index.sqlite")).unwrap());
    let spend = Arc::new(SpendLedger::new(dir.path().join("spend.jsonl")));
    Data { _dir: dir, store, spend }
}

fn room_audio() -> Box<dyn Read + Send> {
    let samples = common::fixture_samples("others-62s.wav");
    Box::new(Cursor::new(samples.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>()))
}

/// Audio that never ends, as the phone's microphone does until Stop.
struct EndlessSilence;

impl Read for EndlessSilence {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        std::thread::sleep(Duration::from_millis(5));
        buf.fill(0);
        Ok(buf.len())
    }
}

const STARTED: &str = "2026-12-03T14:05:00-05:00";

/// Records the room audio as an in-person Meeting and waits until its Transcript is final.
async fn record(data: &Data, config: PipelineConfig) -> (Meeting, Vec<PipelineEvent>) {
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let recording = in_person::start(
        data.store.clone(),
        Arc::new(OneWordPerChunk),
        data.spend.clone(),
        config,
        room_audio(),
        DateTime::parse_from_rfc3339(STARTED).unwrap(),
        move |e| {
            let _ = sender.send(e);
        },
    )
    .unwrap();
    let meeting = recording.meeting.clone();
    tokio::task::spawn_blocking(move || recording.pipeline.join()).await.unwrap();
    let mut events = Vec::new();
    tokio::time::timeout(Duration::from_secs(60), async {
        while let Some(event) = receiver.recv().await {
            let finished = matches!(event, PipelineEvent::Finished { .. });
            events.push(event);
            if finished {
                break;
            }
        }
    })
    .await
    .expect("finished");
    (meeting, events)
}

#[tokio::test]
async fn an_in_person_meeting_is_titled_in_person_with_its_start_time_and_records_only_the_room() {
    let data = data();

    let (meeting, _) = record(&data, PipelineConfig::default()).await;

    let meeting = data.store.get(&meeting.id).unwrap();
    assert_eq!(meeting.title, "In person — 2026-12-03 14:05");
    assert_eq!(meeting.status, MeetingStatus::Complete);
    let transcript = data.store.transcript(&meeting).unwrap();
    assert!(!transcript.is_empty());
    assert!(transcript.iter().all(|s| s.track == Track::Room));
}

#[tokio::test]
async fn a_second_meeting_cannot_start_while_one_records() {
    let data = data();
    let started_at = DateTime::parse_from_rfc3339(STARTED).unwrap();
    let start = |room: Box<dyn Read + Send>| {
        in_person::start(data.store.clone(), Arc::new(OneWordPerChunk), data.spend.clone(), PipelineConfig::default(), room, started_at, |_| {})
    };
    let first = start(Box::new(EndlessSilence)).unwrap();

    let second = start(room_audio());

    assert!(matches!(second, Err(StartError::AlreadyRecording(ref title)) if title == "In person — 2026-12-03 14:05"));
    assert_eq!(data.store.list().unwrap().len(), 1, "no second Meeting folder");
    drop(first);
}

/// Replies to the Summary prompt with a titled Summary, and to the tagging prompt with one Tag.
#[derive(Default)]
struct FakeSummarizer {
    prompts: Mutex<Vec<String>>,
}

#[async_trait]
impl Summarizer for FakeSummarizer {
    async fn summarize(&self, prompt: &str) -> Billed<String, SummarizeError> {
        self.prompts.lock().unwrap().push(prompt.to_owned());
        let reply = if prompt.starts_with("Tag this meeting") {
            r#"{"tags": [], "suggested_new_tags": ["Budget"]}"#
        } else {
            "Title: Budget review\n\n## TL;DR\nThe room agreed the budget.\n"
        };
        Ok(reply.to_owned()).into()
    }
}

fn settings() -> SummarySettings {
    SummarySettings { template: None, display_name: "Darcy".into() }
}

#[tokio::test]
async fn after_stop_an_in_person_meeting_gets_the_room_summary_its_title_and_tags() {
    let data = data();
    let (meeting, _) = record(&data, PipelineConfig::default()).await;
    let summarizer = FakeSummarizer::default();

    summarize_meeting(&data.store, &meeting.id, &summarizer, &settings(), &data.spend).await.unwrap();
    let tags = tag_meeting(&data.store, &meeting.id, &summarizer, &data.spend).await.unwrap();

    let prompt = summarizer.prompts.lock().unwrap()[0].clone();
    let room_rule = "comes from one microphone in a room";
    assert!(ROOM_PROMPT_TEMPLATE.contains(room_rule));
    assert!(prompt.contains(room_rule), "the Room-only prompt is used");
    assert!(prompt.contains("Darcy, the user, is one of the speakers"));
    assert!(!prompt.contains("Others"));
    let meeting = data.store.get(&meeting.id).unwrap();
    assert_eq!(meeting.title, "Budget review", "the Summary's title replaces the default");
    assert_eq!(tags, ["Budget"]);
}

#[tokio::test]
async fn a_meeting_renamed_while_recording_keeps_its_name_after_the_summary() {
    let data = data();
    let (sender, mut finished) = tokio::sync::mpsc::unbounded_channel();
    let recording = in_person::start(
        data.store.clone(),
        Arc::new(OneWordPerChunk),
        data.spend.clone(),
        PipelineConfig::default(),
        room_audio(),
        DateTime::parse_from_rfc3339(STARTED).unwrap(),
        move |e| {
            if matches!(e, PipelineEvent::Finished { .. }) {
                let _ = sender.send(());
            }
        },
    )
    .unwrap();
    let id = recording.meeting.id.clone();

    data.store.set_title(&id, "Client kickoff").unwrap();
    tokio::task::spawn_blocking(move || recording.pipeline.join()).await.unwrap();
    tokio::time::timeout(Duration::from_secs(60), finished.recv()).await.expect("finished");
    summarize_meeting(&data.store, &id, &FakeSummarizer::default(), &settings(), &data.spend).await.unwrap();

    assert_eq!(data.store.get(&id).unwrap().title, "Client kickoff");
}

#[tokio::test]
async fn the_live_view_hears_how_many_chunks_are_waiting_until_none_are() {
    let data = data();

    let (_, events) = record(&data, PipelineConfig::default()).await;

    let waiting: Vec<usize> =
        events.iter().filter_map(|e| if let PipelineEvent::Waiting { chunks, .. } = e { Some(*chunks) } else { None }).collect();
    assert!(waiting.iter().any(|&n| n >= 1), "a Chunk is reported waiting once it is queued: {waiting:?}");
    assert_eq!(waiting.last(), Some(&0), "none waiting once all are transcribed: {waiting:?}");
}

/// The audio files kept in the Meeting's `recordings/` folder.
fn recordings(meeting: &Meeting) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(meeting.dir.join("recordings"))
        .into_iter()
        .flatten()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn with_keep_recordings_on_each_transcribed_chunk_is_kept_and_the_meeting_still_completes() {
    let data = data();

    let (meeting, _) = record(&data, PipelineConfig { keep_recordings: true, ..PipelineConfig::default() }).await;

    let kept = recordings(&meeting);
    assert!(!kept.is_empty());
    assert!(kept.iter().all(|name| name.starts_with("room-") && name.ends_with(".ogg")), "{kept:?}");
    assert_eq!(std::fs::read_dir(meeting.chunks_dir()).unwrap().count(), 0, "nothing left to retry");
    assert_eq!(data.store.get(&meeting.id).unwrap().status, MeetingStatus::Complete);
}

#[tokio::test]
async fn with_keep_recordings_off_no_audio_is_kept() {
    let data = data();

    let (meeting, _) = record(&data, PipelineConfig::default()).await;

    assert!(recordings(&meeting).is_empty());
}

/// Never answers, as when Android kills Tiro while a Chunk is out for transcription.
struct NeverAnswers;

#[async_trait]
impl Transcriber for NeverAnswers {
    async fn transcribe(&self, _: &ChunkAudio) -> Billed<Vec<Word>, TranscribeError> {
        std::future::pending().await
    }
}

#[test]
fn a_meeting_cut_short_by_the_os_is_finished_incomplete_at_the_next_launch_and_retry_completes_it() {
    let data = data();
    let meeting = {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let recording = in_person::start(
                data.store.clone(),
                Arc::new(NeverAnswers),
                data.spend.clone(),
                PipelineConfig::default(),
                room_audio(),
                DateTime::parse_from_rfc3339(STARTED).unwrap(),
                |_| {},
            )
            .unwrap();
            let meeting = recording.meeting.clone();
            tokio::task::spawn_blocking(move || recording.pipeline.join()).await.unwrap();
            meeting
        })
        // The process dies: the runtime goes, with every Chunk still waiting on its transcription.
    };
    let on_disk = std::fs::read_dir(meeting.chunks_dir()).unwrap().count();
    assert!(on_disk > 0, "the recorded Chunks are on disk");

    // The next launch opens the store afresh, as the shell does at startup.
    let store = MeetingStore::open(&data._dir.path().join("meetings"), &data._dir.path().join("index.sqlite")).unwrap();
    store.rebuild_index().unwrap();
    store.mark_interrupted().unwrap();

    assert_eq!(store.get(&meeting.id).unwrap().status, MeetingStatus::Incomplete);
    assert_eq!(std::fs::read_dir(meeting.chunks_dir()).unwrap().count(), on_disk, "no Chunk is lost");

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let report = runtime.block_on(retry_failed_chunks(&store, &meeting.id, &OneWordPerChunk, &PipelineConfig::default(), &data.spend));

    assert_eq!((report.recovered, report.remaining), (on_disk, 0));
    let meeting = store.get(&meeting.id).unwrap();
    assert_eq!(meeting.status, MeetingStatus::Complete);
    let transcript = store.transcript(&meeting).unwrap();
    assert!(!transcript.is_empty());
    assert!(transcript.iter().all(|s| s.track == Track::Room));
}
