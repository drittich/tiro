//! Starting and stopping a manual recording: key check, Meeting folder, capture processes and the pipeline.

use std::collections::HashSet;
#[cfg(target_os = "linux")]
use std::io::Read;
#[cfg(target_os = "linux")]
use std::process::Child;
use std::sync::{Arc, Mutex};
#[cfg(target_os = "linux")]
use std::time::Instant;

use chrono::Local;
use tiro_core::acks::Acks;
#[cfg(target_os = "linux")]
use tiro_core::detection::MeetingApp;
use tiro_core::embeddings::MeaningIndex;
use tiro_core::pipeline::{Pipeline, PipelineEvent};
use tiro_core::search::IndexProgress;
use tiro_core::spend::SpendLedger;
use tiro_core::store::{Meeting, MeetingStatus, MeetingStore};
use tiro_core::transcript;
#[cfg(target_os = "linux")]
use tiro_core::transcript::Track;
use tauri::{AppHandle, Emitter, Manager};

use crate::embedding::EmbeddingQueue;
use crate::jobs;
// The desktop's PipeWire capture, Screenshots and tray.
#[cfg(target_os = "linux")]
use crate::screenshots::Capture;
#[cfg(target_os = "linux")]
use crate::{capture, tray};
// The phone's capture plugin and foreground service.
#[cfg(target_os = "android")]
use crate::android;
#[cfg(any(target_os = "linux", target_os = "android"))]
use crate::{settings, transcription};

/// The rate every Track is captured at: raw 16 kHz mono s16le.
pub const SAMPLE_RATE: u32 = 16_000;

/// The Meeting being recorded right now.
pub struct ActiveMeeting {
    pub meeting: Meeting,
    /// The desktop's `pw-record` and echo-cancel processes.
    #[cfg(target_os = "linux")]
    capture: Vec<Child>,
    pipeline: Pipeline,
    /// Running only when Meeting screenshots are turned on in Settings.
    #[cfg(target_os = "linux")]
    screenshots: Option<Capture>,
}

pub struct AppState {
    pub store: Arc<MeetingStore>,
    /// Every OpenRouter request's cost (`spend.jsonl`).
    pub spend: Arc<SpendLedger>,
    pub active: Mutex<Option<ActiveMeeting>>,
    /// Meetings with a retry or summary running (see `jobs`).
    pub jobs: Mutex<HashSet<String>>,
    /// Requests waiting on the UI (see `notes::flush`).
    pub acks: Acks,
    /// How far the startup indexing for Search has got (see `search`).
    pub indexing: Mutex<IndexProgress>,
    /// Every embedded Passage, for meaning search (see `embedding`).
    pub meaning: Arc<MeaningIndex>,
    /// The Meetings waiting to be embedded.
    pub embedding: EmbeddingQueue,
    /// The Ask conversation, until a new one is started or Tiro quits.
    pub conversation: crate::asking::AskConversation,
}

pub const PIPELINE_EVENT: &str = "pipeline";
pub const ACTIVE_MEETING_EVENT: &str = "active-meeting";
/// The microphone's level in dBFS, a few times a second while the phone records. Matches `EVENTS.inputLevel` in
/// src/lib/api.ts.
#[cfg(target_os = "android")]
pub const INPUT_LEVEL_EVENT: &str = "input-level";
/// The phone's recording paused or resumed, or free storage ran low or recovered: a `CaptureStatus`. Matches
/// `EVENTS.captureStatus` in src/lib/api.ts.
#[cfg(target_os = "android")]
pub const CAPTURE_STATUS_EVENT: &str = "capture-status";
/// Why the phone records with its own microphones rather than the chosen headset mic. Matches
/// `EVENTS.captureNotice` in src/lib/api.ts.
#[cfg(target_os = "android")]
pub const CAPTURE_NOTICE_EVENT: &str = "capture-notice";

/// The app name in the default title of a Meeting recorded without a Detection prompt.
#[cfg(target_os = "linux")]
const MANUAL: &str = "Manual";

/// Must run on the async runtime: the pipeline spawns tokio tasks. `detected` is the meeting app a Detection
/// prompt was accepted for, `None` for a manual start; its name goes into the default Meeting title.
#[cfg(target_os = "linux")]
pub fn start(app: &AppHandle, state: &AppState, detected: Option<MeetingApp>) -> Result<Meeting, String> {
    let mut active = state.active.lock().unwrap();
    if let Some(current) = active.as_ref() {
        return Ok(current.meeting.clone());
    }
    let settings = settings::load();
    // Cloud needs the API key; Local needs its model downloaded. Either way, refuse before capture starts.
    let transcriber = transcription::transcriber(&settings)?;

    // Echo-cancel helps without headphones; if it is unavailable the You Track records the plain mic.
    let echo_cancel = capture::start_echo_cancel(settings.mic.as_deref());
    let mic = echo_cancel.as_ref().map_or(settings.mic.as_deref(), |ec| Some(ec.source.as_str()));
    let mut capture = Vec::new();
    let mut inputs: Vec<(Track, Box<dyn Read + Send>)> = Vec::new();
    // The desktop records the two Tracks of ADR-0002; the Room Track is the phone's.
    for track in [Track::You, Track::Others] {
        match capture::spawn(track, mic) {
            Ok((child, stdout)) => {
                capture.push(child);
                inputs.push((track, Box::new(stdout)));
            }
            Err(e) => {
                capture.extend(echo_cancel.map(|ec| ec.process));
                kill_all(&mut capture);
                return Err(e.to_string());
            }
        }
    }
    // Last, so stopping kills pw-record before its echo-cancelled source goes away.
    capture.extend(echo_cancel.map(|ec| ec.process));
    let meeting = match state.store.create(detected.map_or(MANUAL, MeetingApp::name), Local::now().fixed_offset()) {
        Ok(meeting) => meeting,
        Err(e) => {
            kill_all(&mut capture);
            return Err(format!("could not create the Meeting folder: {e}"));
        }
    };

    let handle = app.clone();
    // The Meeting's time zero for screenshots: Segment times count from when the pipeline starts reading audio.
    let zero = Instant::now();
    let pipeline = Pipeline::start(
        state.store.clone(),
        meeting.clone(),
        transcriber,
        state.spend.clone(),
        settings.pipeline(),
        inputs,
        move |event: PipelineEvent| on_pipeline_event(&handle, event),
    );
    let screenshots = settings
        .meeting_screenshots
        .then(|| Capture::start(app.clone(), meeting.id.clone(), &meeting.dir, detected, zero));
    *active = Some(ActiveMeeting { meeting: meeting.clone(), capture, pipeline, screenshots });
    drop(active);

    tray::set_recording(app, true);
    let _ = app.emit(ACTIVE_MEETING_EVENT, Some(&meeting));
    Ok(meeting)
}

/// Stops capture. Transcription of the remaining Chunks carries on until the pipeline reports `Finished`.
pub fn stop(app: &AppHandle, state: &AppState) {
    // Marked transcribing while capture still runs: once it ends, a pipeline with nothing left to transcribe can
    // finish at once, and its final status must not be overwritten.
    let Some(id) = state.active.lock().unwrap().as_ref().map(|a| a.meeting.id.clone()) else { return };
    let _ = state.store.set_status(&id, MeetingStatus::Transcribing, Some(Local::now().fixed_offset()));
    let Some(active) = end_capture(app, state) else { return };
    // Joining waits for the capture threads to queue their last Chunks; keep that off the UI thread.
    std::thread::spawn(move || active.pipeline.join());
}

/// Kills the capture processes and returns the tray and UI to idle.
fn end_capture(app: &AppHandle, state: &AppState) -> Option<ActiveMeeting> {
    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut active = state.active.lock().unwrap().take()?;
    #[cfg(target_os = "linux")]
    {
        kill_all(&mut active.capture);
        if let Some(screenshots) = &active.screenshots {
            screenshots.stop();
        }
        tray::set_recording(app, false);
    }
    // Ends the room audio, so the Pipeline queues its last Chunk.
    #[cfg(target_os = "android")]
    android::stop_capture(app);
    let _ = app.emit(ACTIVE_MEETING_EVENT, None::<Meeting>);
    Some(active)
}

fn on_pipeline_event(app: &AppHandle, mut event: PipelineEvent) {
    match &mut event {
        // The live Transcript is shown without fillers and audio-event tags, like the stored one.
        PipelineEvent::Segments { segments, .. } => {
            *segments = transcript::cleaned(segments);
            if segments.is_empty() {
                return;
            }
        }
        PipelineEvent::Error { message, .. } => tracing::warn!("{message}"),
        PipelineEvent::Finished { meeting_id } => {
            // Finishing while still marked active means capture ended without Stop (pw-record died). The
            // pipeline has already written the final status, so only capture and the UI need resetting.
            let state = app.state::<AppState>();
            let still_active = state.active.lock().unwrap().as_ref().is_some_and(|a| &a.meeting.id == meeting_id);
            if still_active {
                end_capture(app, &state);
                let _ = app.emit(
                    PIPELINE_EVENT,
                    PipelineEvent::Error { meeting_id: meeting_id.clone(), message: "Audio capture stopped unexpectedly.".into() },
                );
            }
            // The Transcript is final: retry anything left over, then summarize.
            tauri::async_runtime::spawn(jobs::after_recording(app.clone(), meeting_id.clone()));
        }
        _ => {}
    }
    let _ = app.emit(PIPELINE_EVENT, event);
}

#[cfg(target_os = "linux")]
fn kill_all(capture: &mut Vec<Child>) {
    for child in capture.iter_mut() {
        let _ = child.kill();
        let _ = child.wait();
    }
    capture.clear();
}

/// How often the phone reports the microphone's level: every 0.2 s of audio.
#[cfg(target_os = "android")]
const LEVEL_WINDOW: usize = SAMPLE_RATE as usize / 5;

/// Starts an in-person Meeting on the phone: the room as one Room Track, recorded by the Kotlin foreground service.
/// Asks for the microphone and notifications first, the first time.
#[cfg(target_os = "android")]
pub async fn start_in_person(app: &AppHandle) -> Result<Meeting, String> {
    use std::sync::OnceLock;
    use tiro_core::capture_watch::CaptureWatch;
    use tiro_core::in_person::{self, StartError};
    use tiro_core::level::LevelMeter;

    use crate::phone_mic::CaptureEvent;

    let state = app.state::<AppState>();
    let refusal = |active: &Option<ActiveMeeting>| {
        active.as_ref().map(|a| StartError::AlreadyRecording(a.meeting.title.clone()).to_string())
    };
    if let Some(refused) = refusal(&state.active.lock().unwrap()) {
        return Err(refused);
    }
    let settings = settings::load();
    // Without the key nothing could be transcribed: refuse before asking for the microphone.
    let transcriber = transcription::transcriber(&settings)?;
    android::ensure_recording_permissions(app).await?;

    let mut active = state.active.lock().unwrap();
    if let Some(refused) = refusal(&active) {
        return Err(refused);
    }
    let handle = app.clone();
    // Paused and resumed by the recording service, warned about low storage by `watch_storage`.
    let watch = Arc::new(Mutex::new(CaptureWatch::default()));
    let silencing = watch.clone();
    let room = android::start_capture(app, settings.phone_mic.as_deref(), move |event| {
        if let Some(notice) = event.notice() {
            tracing::info!("{notice}");
            let _ = handle.emit(CAPTURE_NOTICE_EVENT, notice);
        }
        let silenced = match event {
            CaptureEvent::Paused => true,
            CaptureEvent::Resumed => false,
            CaptureEvent::FellBack { .. } => return,
        };
        if let Some(status) = silencing.lock().unwrap().silenced(silenced) {
            tracing::info!("recording: {status:?}");
            let _ = handle.emit(CAPTURE_STATUS_EVENT, status);
        }
    })?;
    let handle = app.clone();
    let room = LevelMeter::new(room, LEVEL_WINDOW, move |db| {
        let _ = handle.emit(INPUT_LEVEL_EVENT, db);
    });
    // Known once the Meeting exists. Audio that ends before then failed at once, and the Pipeline's `Finished`
    // reports that.
    let started: Arc<OnceLock<String>> = Arc::default();
    let handle = app.clone();
    let meeting_id = started.clone();
    let room = EndOfCapture::new(room, move || {
        if let Some(id) = meeting_id.get() {
            capture_ended(&handle, id);
        }
    });
    let handle = app.clone();
    let recording = in_person::start(
        state.store.clone(),
        transcriber,
        state.spend.clone(),
        settings.pipeline(),
        Box::new(room),
        Local::now().fixed_offset(),
        move |event: PipelineEvent| on_pipeline_event(&handle, event),
    );
    let recording = match recording {
        Ok(recording) => recording,
        Err(e) => {
            android::stop_capture(app);
            return Err(e.to_string());
        }
    };
    let meeting = recording.meeting.clone();
    let _ = started.set(meeting.id.clone());
    *active = Some(ActiveMeeting { meeting: meeting.clone(), pipeline: recording.pipeline });
    drop(active);
    watch_storage(app.clone(), meeting.id.clone(), watch);
    let _ = app.emit(ACTIVE_MEETING_EVENT, Some(&meeting));
    Ok(meeting)
}

/// Reads the free storage every few seconds while Meeting `meeting_id` records, and tells the Live view when it runs
/// low or recovers.
#[cfg(target_os = "android")]
fn watch_storage(app: AppHandle, meeting_id: String, watch: Arc<Mutex<tiro_core::capture_watch::CaptureWatch>>) {
    std::thread::spawn(move || loop {
        let state = app.state::<AppState>();
        if !state.active.lock().unwrap().as_ref().is_some_and(|a| a.meeting.id == meeting_id) {
            return;
        }
        if let Some(status) = android::free_bytes(&app).and_then(|free| watch.lock().unwrap().free_bytes(free)) {
            tracing::info!("recording: {status:?}");
            let _ = app.emit(CAPTURE_STATUS_EVENT, status);
        }
        std::thread::sleep(std::time::Duration::from_secs(5));
    });
}

/// The room audio ended while the Meeting was still recording: Stop was tapped in the notification, or the
/// microphone failed. Either way the Meeting stops as if Stop were tapped in the app, and a failure is reported.
#[cfg(target_os = "android")]
fn capture_ended(app: &AppHandle, meeting_id: &str) {
    let state = app.state::<AppState>();
    let recording = state.active.lock().unwrap().as_ref().is_some_and(|a| a.meeting.id == meeting_id);
    if !recording {
        // Stopped from the app.
        return;
    }
    if let Some(problem) = android::capture_problem(app) {
        let message = format!("Recording stopped: {problem}");
        let _ = app.emit(PIPELINE_EVENT, PipelineEvent::Error { meeting_id: meeting_id.to_owned(), message });
    }
    stop(app, &state);
}

/// Calls `on_end` once when the reader ends or fails, before the Pipeline sees it end.
#[cfg(target_os = "android")]
struct EndOfCapture<R> {
    inner: R,
    on_end: Option<Box<dyn FnOnce() + Send>>,
}

#[cfg(target_os = "android")]
impl<R> EndOfCapture<R> {
    fn new(inner: R, on_end: impl FnOnce() + Send + 'static) -> Self {
        Self { inner, on_end: Some(Box::new(on_end)) }
    }
}

#[cfg(target_os = "android")]
impl<R: std::io::Read> std::io::Read for EndOfCapture<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let result = self.inner.read(buf);
        let ended = match &result {
            Ok(n) => *n == 0 && !buf.is_empty(),
            Err(e) => e.kind() != std::io::ErrorKind::Interrupted,
        };
        if ended {
            if let Some(on_end) = self.on_end.take() {
                on_end();
            }
        }
        result
    }
}
