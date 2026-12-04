//! Commands the Svelte UI invokes.

use std::path::PathBuf;

use tiro_core::ask::{Answer, AskEvent};
#[cfg(target_os = "linux")]
use tiro_core::autostart::{self, default_autostart_path};
use tiro_core::export::{self, ScreenshotsMode};
use tiro_core::local::models::LocalModel;
use tiro_core::keyfile::KeyError;
use tiro_core::recordings::SegmentAudio;
use tiro_core::retry::RetryReport;
use tiro_core::search::{self, IndexProgress, Meaning, SearchResults};
use tiro_core::spend::{self, MeetingSpend, SpendSummary};
use tiro_core::store::{Meeting, MeetingStatus};
use tiro_core::summary::{Summary, TWO_TRACK_PROMPT_TEMPLATE};
use tiro_core::transcript::{self, Segment};
use serde::Serialize;
use tauri::ipc::{Channel, Response};
use tauri::{AppHandle, State};

use crate::asking;
#[cfg(target_os = "linux")]
use crate::capture::{self, Microphone};
use crate::embedding::{self, EmbeddingProgress};
use crate::recorder::{self, AppState};
use crate::settings::{self, Applicable, Settings, Theme, Transcription};
use crate::jobs;
#[cfg(target_os = "linux")]
use crate::local::{self, LocalStatus};
#[cfg(target_os = "linux")]
use crate::updates::{self, UpdateStatus};

/// The Meeting `meeting_id`, with the error as the UI shows it.
fn meeting(state: &AppState, meeting_id: &str) -> Result<Meeting, String> {
    state.store.get(meeting_id).map_err(|e| e.to_string())
}

#[cfg(target_os = "linux")]
#[tauri::command]
pub async fn start_recording(app: AppHandle, state: State<'_, AppState>) -> Result<Meeting, String> {
    recorder::start(&app, &state, None)
}

/// The phone records an in-person Meeting: the room as one Room Track.
#[cfg(target_os = "android")]
#[tauri::command]
pub async fn start_recording(app: AppHandle) -> Result<Meeting, String> {
    recorder::start_in_person(&app).await
}

/// Why Start is about to ask for permissions, shown beside it until the microphone is allowed. Always `None` on
/// the desktop, which asks for none.
#[tauri::command]
pub fn recording_permission_reason(#[allow(unused_variables)] app: AppHandle) -> Option<String> {
    #[cfg(target_os = "android")]
    return crate::android::recording_permission_reason(&app);
    #[cfg(not(target_os = "android"))]
    None
}

/// Whether the microphone was refused, so only Android Settings can allow it.
#[cfg(target_os = "android")]
#[tauri::command]
pub fn microphone_denied(app: AppHandle) -> bool {
    crate::android::microphone_denied(&app)
}

/// Opens Tiro's page in Android Settings.
#[cfg(target_os = "android")]
#[tauri::command]
pub fn open_app_settings(app: AppHandle) -> Result<(), String> {
    crate::android::open_app_settings(&app)
}

/// Whether Android exempts Tiro from battery optimisation.
#[cfg(target_os = "android")]
#[tauri::command]
pub fn battery_exempt(app: AppHandle) -> Result<bool, String> {
    crate::android::battery_exempt(&app)
}

/// Asks Android to exempt Tiro from battery optimisation; whether it now is.
#[cfg(target_os = "android")]
#[tauri::command]
pub async fn request_battery_exemption(app: AppHandle) -> Result<bool, String> {
    crate::android::request_battery_exemption(&app).await
}

/// Whether a Quick Settings tile tap is waiting to start a Meeting; asking takes it, and shows the Live view.
/// Always `false` on the desktop, which has no tile.
#[tauri::command]
pub fn take_tile_start(#[allow(unused_variables)] app: AppHandle) -> bool {
    #[cfg(target_os = "android")]
    return crate::android::take_tile_start(&app);
    #[cfg(not(target_os = "android"))]
    false
}

/// The Meeting the tile asked for records: Tiro goes back to the background if the tap opened it.
#[tauri::command]
pub fn tile_started(#[allow(unused_variables)] app: AppHandle) {
    #[cfg(target_os = "android")]
    crate::android::tile_started(&app);
}

#[tauri::command]
pub fn stop_recording(app: AppHandle, state: State<'_, AppState>) {
    recorder::stop(&app, &state);
}

#[tauri::command]
pub fn active_meeting(state: State<'_, AppState>) -> Option<Meeting> {
    state.active.lock().unwrap().as_ref().map(|a| a.meeting.clone())
}

/// A Meeting as the Meetings list shows it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingListing {
    #[serde(flatten)]
    meeting: Meeting,
    /// The file name of the Screenshot its card shows, if it has any.
    thumbnail: Option<String>,
    screenshot_count: usize,
}

/// Every Meeting, newest first, with its card's Screenshot. A Meeting whose Screenshots can't be listed shows none.
#[tauri::command]
pub fn list_meetings(state: State<'_, AppState>) -> Result<Vec<MeetingListing>, String> {
    let meetings = state.store.list().map_err(|e| e.to_string())?;
    Ok(meetings
        .into_iter()
        .map(|meeting| {
            let screenshots = state.store.screenshots(&meeting).unwrap_or_default();
            let thumbnail = tiro_core::screenshots::card_screenshot(&screenshots).map(|s| s.file_name());
            MeetingListing { meeting, thumbnail, screenshot_count: screenshots.len() }
        })
        .collect())
}

#[tauri::command]
pub fn transcript(state: State<'_, AppState>, meeting_id: String) -> Result<Vec<Segment>, String> {
    let meeting = meeting(&state, &meeting_id)?;
    // Shown without fillers and audio-event tags; transcript.jsonl keeps them (ADR-0005).
    state.store.transcript(&meeting).map(|s| transcript::cleaned(&s)).map_err(|e| e.to_string())
}

/// A Screenshot as the Transcript view places it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotView {
    /// Served at `screenshot://localhost/<meeting id>/<file>`.
    file: String,
    /// Meeting time in ms.
    ms: u64,
    /// The index of the shown Segment it goes before (the Segment count when it goes last).
    position: usize,
}

/// The Meeting's Screenshots by time, each placed in the Transcript the `transcript` command returns.
#[tauri::command]
pub fn meeting_screenshots(state: State<'_, AppState>, meeting_id: String) -> Result<Vec<ScreenshotView>, String> {
    let meeting = meeting(&state, &meeting_id)?;
    let shown = state.store.transcript(&meeting).map(|s| transcript::cleaned(&s)).map_err(|e| e.to_string())?;
    let screenshots = state.store.screenshots(&meeting).map_err(|e| e.to_string())?;
    Ok(screenshots
        .iter()
        .map(|s| ScreenshotView { file: s.file_name(), ms: s.ms, position: tiro_core::screenshots::position(&shown, s.ms) })
        .collect())
}

/// For each Segment the `transcript` command returns, in order, the kept recording that plays it, or null. All
/// null when "keep recordings" kept nothing, as on the desktop.
#[tauri::command]
pub fn segment_audio(state: State<'_, AppState>, meeting_id: String) -> Result<Vec<Option<SegmentAudio>>, String> {
    let meeting = meeting(&state, &meeting_id)?;
    let shown = state.store.transcript(&meeting).map(|s| transcript::cleaned(&s)).map_err(|e| e.to_string())?;
    state.store.segment_audio(&meeting_id, &shown).map_err(|e| e.to_string())
}

/// A kept recording's OGG/Opus bytes, sent raw (an ArrayBuffer in the UI) for the Transcript view to play from a
/// Blob. A command rather than a URI scheme, so the phone's WebView, which fetches media outside Tauri's request
/// interception, plays it as the desktop's does.
#[tauri::command]
pub fn recording(state: State<'_, AppState>, meeting_id: String, file: String) -> Result<Response, String> {
    match state.store.recording(&meeting_id, &file) {
        Ok(Some(bytes)) => Ok(Response::new(bytes)),
        Ok(None) => Err("That recording is no longer there.".into()),
        Err(e) => Err(e.to_string()),
    }
}

/// Deletes one of the Meeting's Screenshots for good. Refused until the Meeting has stopped, since capture may still
/// be writing to `screenshots/`.
#[tauri::command]
pub fn delete_screenshot(state: State<'_, AppState>, meeting_id: String, file: String) -> Result<(), String> {
    let recording = state.active.lock().unwrap().as_ref().is_some_and(|a| a.meeting.id == meeting_id);
    let status = meeting(&state, &meeting_id)?.status;
    if recording || matches!(status, MeetingStatus::Recording | MeetingStatus::Transcribing) {
        return Err("Wait until the Meeting has stopped and its Transcript is finished.".into());
    }
    match state.store.delete_screenshot(&meeting_id, &file) {
        Ok(true) => Ok(()),
        Ok(false) => Err("That Screenshot is no longer there.".into()),
        Err(e) => Err(format!("could not delete the Screenshot: {e}")),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    #[serde(flatten)]
    settings: Settings,
    key_path: String,
    /// `None` when a usable key is present; otherwise why it is not.
    key_problem: Option<String>,
    /// The built-in summary prompt, for "Reset to default".
    default_summary_prompt: &'static str,
    /// Whether the login autostart entry exists; the entry itself is the setting.
    autostart: bool,
    /// Which settings apply on this platform; Settings leaves out the rest.
    applicable: Applicable,
}

#[tauri::command]
pub fn get_settings() -> SettingsView {
    let key_problem = match crate::platform::read_key() {
        Ok(_) => None,
        Err(KeyError::Missing(_)) => Some("No API key set yet.".into()),
        Err(e) => Some(e.to_string()),
    };
    SettingsView {
        settings: settings::load(),
        key_path: crate::platform::get().secrets.location(),
        key_problem,
        default_summary_prompt: TWO_TRACK_PROMPT_TEMPLATE,
        #[cfg(target_os = "linux")]
        autostart: autostart::is_enabled(&default_autostart_path()),
        // The phone has no login autostart.
        #[cfg(not(target_os = "linux"))]
        autostart: false,
        applicable: Applicable::HERE,
    }
}

#[cfg(target_os = "linux")]
#[tauri::command]
pub fn list_microphones() -> Result<Vec<Microphone>, String> {
    capture::list_microphones().map_err(|e| e.to_string())
}

/// Saves where Chunks are transcribed, the Cloud and Local models, the microphone (`None` for the system default)
/// and, when one is given, a new API key (written with mode 0600).
#[tauri::command]
pub fn save_settings(
    app: AppHandle,
    transcription: Transcription,
    stt_model: String,
    local_model: LocalModel,
    mic: Option<String>,
    api_key: Option<String>,
) -> Result<SettingsView, String> {
    let stt_model = stt_model.trim();
    if stt_model.is_empty() {
        return Err("Choose an STT model.".into());
    }
    if let Some(key) = api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        crate::platform::get().secrets.write_key(key).map_err(|e| e.to_string())?;
        // A first key, or one replacing a rejected key, lets the Meetings be embedded.
        embedding::reload_in_background(app);
    }
    let mic = mic.filter(|m| !m.is_empty());
    settings::save(&Settings { transcription, stt_model: stt_model.into(), local_model, mic, ..settings::load() })
        .map_err(|e| format!("could not save settings: {e}"))?;
    Ok(get_settings())
}

/// Forgets the API key, so nothing that needs OpenRouter runs until a new one is set.
#[tauri::command]
pub fn remove_api_key() -> Result<SettingsView, String> {
    crate::platform::get().secrets.remove_key().map_err(|e| e.to_string())?;
    Ok(get_settings())
}

/// Saves the summary model, prompt template (blank or unchanged from the built-in one follows the built-in
/// one), display name, Embedding model (blank turns meaning search off) and Ask model (blank turns asking off). A
/// new Embedding model embeds every Meeting again, in the background.
#[tauri::command]
pub fn save_summary_settings(
    app: AppHandle,
    summary_model: String,
    summary_prompt: String,
    display_name: String,
    embedding_model: String,
    ask_model: String,
) -> Result<SettingsView, String> {
    let summary_model = summary_model.trim();
    if summary_model.is_empty() {
        return Err("Choose a summary model.".into());
    }
    let prompt = summary_prompt.trim();
    let summary_prompt = (!prompt.is_empty() && prompt != TWO_TRACK_PROMPT_TEMPLATE.trim()).then(|| summary_prompt.clone());
    let previous = settings::load();
    let embedding_model = embedding_model.trim().to_owned();
    let model_changed = embedding_model != previous.embedding_model;
    let settings = Settings {
        summary_model: summary_model.into(),
        summary_prompt,
        display_name: display_name.trim().into(),
        embedding_model,
        ask_model: ask_model.trim().into(),
        ..previous
    };
    settings::save(&settings).map_err(|e| format!("could not save settings: {e}"))?;
    if model_changed {
        embedding::reload_in_background(app);
    }
    Ok(get_settings())
}

/// Installed font families for the font pickers.
#[tauri::command]
pub fn list_fonts() -> Vec<String> {
    settings::installed_fonts()
}

/// Saves the fonts and sizes of the app's text and the Notes editor, and the theme; a blank font restores the default
/// one.
#[tauri::command]
pub fn save_appearance(
    text_font: String,
    text_size: u32,
    notes_font: String,
    notes_size: u32,
    theme: Theme,
) -> Result<SettingsView, String> {
    for size in [text_size, notes_size] {
        if !settings::FONT_SIZES.contains(&size) {
            return Err(format!(
                "Choose a font size from {} to {} px.",
                settings::FONT_SIZES.start(),
                settings::FONT_SIZES.end()
            ));
        }
    }
    let font = |name: &str, default: &str| if name.trim().is_empty() { default.to_string() } else { name.trim().to_string() };
    let settings = Settings {
        text_font: font(&text_font, settings::DEFAULT_TEXT_FONT),
        text_size,
        notes_font: font(&notes_font, settings::DEFAULT_NOTES_FONT),
        notes_size,
        theme,
        ..settings::load()
    };
    settings::save(&settings).map_err(|e| format!("could not save settings: {e}"))?;
    Ok(get_settings())
}

/// Turns Meeting screenshots on or off. The Settings view asks for consent before turning them on.
#[cfg(target_os = "linux")]
#[tauri::command]
pub fn set_meeting_screenshots(enabled: bool) -> Result<SettingsView, String> {
    settings::save(&Settings { meeting_screenshots: enabled, ..settings::load() })
        .map_err(|e| format!("could not save settings: {e}"))?;
    Ok(get_settings())
}

/// The headset mics connected to the phone, which can record the Room Track instead of its own microphones.
#[cfg(target_os = "android")]
#[tauri::command]
pub fn list_input_devices(app: AppHandle) -> Result<Vec<crate::phone_mic::InputDevice>, String> {
    crate::android::list_input_devices(&app)
}

/// Chooses the phone's microphone for Meetings recorded from now on: a headset mic's key, or `None` for the phone's
/// own microphones.
#[cfg(target_os = "android")]
#[tauri::command]
pub fn set_phone_mic(mic: Option<String>) -> Result<SettingsView, String> {
    let phone_mic = mic.filter(|m| !m.is_empty());
    settings::save(&Settings { phone_mic, ..settings::load() }).map_err(|e| format!("could not save settings: {e}"))?;
    Ok(get_settings())
}

/// Turns "keep recordings" on or off, for Meetings recorded from now on.
#[tauri::command]
pub fn set_keep_recordings(keep: bool) -> Result<SettingsView, String> {
    settings::save(&Settings { keep_recordings: keep, ..settings::load() }).map_err(|e| format!("could not save settings: {e}"))?;
    Ok(get_settings())
}

/// The running version, any newer release, and the command to install it by hand if the privilege prompt could not.
#[cfg(target_os = "linux")]
#[tauri::command]
pub fn update_status(app: AppHandle) -> UpdateStatus {
    updates::status(&app)
}

/// Turns the update check on (checking now) or off (no more requests to GitHub).
#[cfg(target_os = "linux")]
#[tauri::command]
pub fn set_check_for_updates(app: AppHandle, enabled: bool) -> Result<SettingsView, String> {
    updates::set_enabled(&app, enabled).map_err(|e| format!("could not save settings: {e}"))?;
    Ok(get_settings())
}

/// Downloads the newer release and offers to install it, as the tray's "Update to …" does.
#[cfg(target_os = "linux")]
#[tauri::command]
pub fn install_update(app: AppHandle) {
    updates::install(&app);
}

/// Writes or removes `~/.config/autostart/tiro.desktop`.
#[cfg(target_os = "linux")]
#[tauri::command]
pub fn set_autostart(enabled: bool) -> Result<SettingsView, String> {
    let path = default_autostart_path();
    autostart::set_enabled(&path, enabled).map_err(|e| format!("could not update {}: {e}", path.display()))?;
    Ok(get_settings())
}

/// The Meeting's last Summary, if it has one.
#[tauri::command]
pub fn meeting_summary(state: State<'_, AppState>, meeting_id: String) -> Result<Option<Summary>, String> {
    let meeting = meeting(&state, &meeting_id)?;
    state.store.summary(&meeting).map_err(|e| e.to_string())
}

/// What the Meeting has cost, from the spend ledger.
#[tauri::command]
pub fn meeting_spend(state: State<'_, AppState>, meeting_id: String) -> MeetingSpend {
    spend::meeting_spend(&state.spend.entries(), &meeting_id)
}

/// Spend per month in local time and to date, deleted Meetings included.
#[tauri::command]
pub fn spend_summary(state: State<'_, AppState>) -> SpendSummary {
    spend::spend_summary(&state.spend.entries(), &chrono::Local)
}

/// Re-summarize.
#[tauri::command]
pub async fn summarize(app: AppHandle, meeting_id: String) -> Result<Summary, String> {
    jobs::resummarize(&app, &meeting_id).await
}

#[tauri::command]
pub async fn retry_failed_chunks(app: AppHandle, meeting_id: String) -> Result<RetryReport, String> {
    jobs::retry_failed(&app, &meeting_id).await
}

#[tauri::command]
pub fn set_title(state: State<'_, AppState>, meeting_id: String, title: String) -> Result<Meeting, String> {
    state.store.set_title(&meeting_id, &title).map_err(|e| e.to_string())?;
    meeting(&state, &meeting_id)
}

/// Deletes the Meeting's folder. Refused while it is recording, transcribing, or being retried or summarized.
#[tauri::command]
pub fn delete_meeting(state: State<'_, AppState>, meeting_id: String) -> Result<(), String> {
    // Held throughout, so no retry or summary can start on the Meeting while it is deleted.
    let jobs = state.jobs.lock().unwrap();
    let recording = state.active.lock().unwrap().as_ref().is_some_and(|a| a.meeting.id == meeting_id);
    let status = meeting(&state, &meeting_id)?.status;
    if recording || matches!(status, MeetingStatus::Recording | MeetingStatus::Transcribing) {
        return Err("Wait until the Meeting has stopped and its Transcript is finished.".into());
    }
    if jobs.contains(&meeting_id) {
        return Err("Wait until the Meeting has finished being retried or summarized.".into());
    }
    state.store.delete(&meeting_id).map_err(|e| format!("could not delete the Meeting: {e}"))?;
    state.meaning.remove(&meeting_id);
    Ok(())
}

/// The Meeting's Notes (`notes.md`); empty when there are none.
#[tauri::command]
pub fn notes(state: State<'_, AppState>, meeting_id: String) -> Result<String, String> {
    let meeting = meeting(&state, &meeting_id)?;
    state.store.notes(&meeting).map_err(|e| e.to_string())
}

/// Autosave for the Notes editor.
#[tauri::command]
pub fn save_notes(state: State<'_, AppState>, meeting_id: String, notes: String) -> Result<(), String> {
    let meeting = meeting(&state, &meeting_id)?;
    state.store.write_notes(&meeting, &notes).map_err(|e| format!("could not save Notes: {e}"))
}

/// Indexes the Meeting's Passages again; the Notes editor asks once editing stops or the Meeting is closed, not on
/// every autosave.
#[tauri::command]
pub fn index_meeting(state: State<'_, AppState>, meeting_id: String) -> Result<(), String> {
    state.store.index_passages(&meeting_id).map_err(|e| format!("could not index the Meeting for Search: {e}"))
}

/// What the search box finds, by keywords and, when there is a key and an Embedding model, by meaning. Malformed
/// input finds less, never fails.
#[tauri::command]
pub async fn search(state: State<'_, AppState>, query: String) -> Result<SearchResults, String> {
    let results = match embedding::embedder() {
        Some(embedder) => {
            let meaning = Meaning { index: &state.meaning, embedder: &embedder, spend: &state.spend };
            search::search_by_meaning(&state.store, &query, &meaning).await
        }
        None => search::search(&state.store, &query),
    };
    results.map_err(|e| format!("could not search: {e}"))
}

/// Why asking questions of the Meetings is off, or `None` when it is on.
#[tauri::command]
pub fn ask_off() -> Option<String> {
    asking::answerer().err()
}

/// Answers a question as the next turn of the conversation, streaming the Passages it may cite and then the answer
/// so far to `on_event`.
#[tauri::command]
pub async fn ask(state: State<'_, AppState>, question: String, on_event: Channel<AskEvent>) -> Result<Answer, String> {
    asking::ask(&state, &question, &on_event).await
}

/// Forgets the conversation, so the next question starts a new one.
#[tauri::command]
pub fn new_conversation(state: State<'_, AppState>) {
    state.conversation.clear();
}

/// How far the startup indexing has got; done equals total when it has finished.
#[tauri::command]
pub fn indexing_progress(state: State<'_, AppState>) -> IndexProgress {
    *state.indexing.lock().unwrap()
}

/// How far embedding Meetings for meaning search has got, and why it stopped if it did.
#[tauri::command]
pub fn embedding_progress(state: State<'_, AppState>) -> EmbeddingProgress {
    state.embedding.progress()
}

/// The UI has saved the Notes that were pending when `notes::flush` asked.
#[tauri::command]
pub fn notes_flushed(state: State<'_, AppState>, request: u64) {
    state.acks.ack(request);
}

/// Where the export's Save dialog starts: `<title>.md` in the last export's folder, or in Downloads.
#[tauri::command]
pub fn export_default_path(state: State<'_, AppState>, meeting_id: String) -> Result<String, String> {
    let title = meeting(&state, &meeting_id)?.title;
    let last_dir = settings::load().last_export_dir;
    Ok(export::default_path(&title, last_dir.as_deref(), &settings::downloads_dir()).display().to_string())
}

/// Renders the Markdown export, writes it to `path` (chosen in the Save dialog) and remembers its folder; returns the path.
/// `screenshots` is the choice offered when the Meeting has Screenshots, remembered for next time; `None` when
/// none was offered, which exports without them. `summary_only` leaves out the Transcript and its Screenshots.
#[tauri::command]
pub fn export_meeting(
    state: State<'_, AppState>,
    meeting_id: String,
    path: String,
    screenshots: Option<ScreenshotsMode>,
    summary_only: bool,
) -> Result<String, String> {
    let mut settings = settings::load();
    let path = export::markdown_path(&PathBuf::from(path));
    let mode = screenshots.unwrap_or(ScreenshotsMode::None);
    if summary_only {
        export::export_summary(&state.store, &meeting_id, &settings.display_name, &path)
    } else {
        export::export_meeting(&state.store, &meeting_id, &settings.display_name, mode, &path)
    }
    .map_err(|e| format!("could not export to {}: {e}", path.display()))?;
    settings.remember_export(&path);
    if let Some(mode) = screenshots {
        settings.export_screenshots = mode;
    }
    if let Err(e) = settings::save(&settings) {
        tracing::warn!("could not remember the export folder: {e}");
    }
    Ok(path.display().to_string())
}

/// The phone's export, as the desktop renders it without Screenshots: `<title>.md` and its Markdown.
#[cfg(target_os = "android")]
fn rendered_export(state: &AppState, meeting_id: &str, summary_only: bool) -> Result<(String, String), String> {
    let title = meeting(state, meeting_id)?.title;
    let markdown = export::render_stored(&state.store, meeting_id, &settings::load().display_name, summary_only)
        .map_err(|e| format!("could not export: {e}"))?;
    Ok((export::file_name(&title), markdown))
}

/// Sends the Meeting's Markdown export to another app through Android's share sheet, as a `.md` file.
#[cfg(target_os = "android")]
#[tauri::command]
pub async fn share_export(app: AppHandle, state: State<'_, AppState>, meeting_id: String, summary_only: bool) -> Result<(), String> {
    let (name, markdown) = rendered_export(&state, &meeting_id, summary_only)?;
    crate::android::share_markdown(&app, &name, &markdown).await
}

/// Saves the Meeting's Markdown export wherever the user picks in the system "save as" picker; returns the saved
/// file's name, or `None` when they cancelled.
#[cfg(target_os = "android")]
#[tauri::command]
pub async fn save_export(
    app: AppHandle,
    state: State<'_, AppState>,
    meeting_id: String,
    summary_only: bool,
) -> Result<Option<String>, String> {
    let (name, markdown) = rendered_export(&state, &meeting_id, summary_only)?;
    crate::android::save_markdown(&app, &name, &markdown).await
}

/// The local models, their download state and the device each would run on. Lists the GPUs again, so it is off the
/// UI thread.
#[cfg(target_os = "linux")]
#[tauri::command]
pub async fn local_status(app: AppHandle) -> LocalStatus {
    local::status(&app)
}

/// Downloads the local model in the background, resuming a partial download. Progress arrives as `local-models`
/// events.
#[cfg(target_os = "linux")]
#[tauri::command]
pub fn download_local_model(app: AppHandle, model: LocalModel) {
    local::download(&app, model);
}

/// Stops the model's download, keeping what has arrived.
#[cfg(target_os = "linux")]
#[tauri::command]
pub fn cancel_local_download(app: AppHandle, model: LocalModel) {
    local::cancel(&app, model);
}

/// Deletes a downloaded model, or a partial download, to free disk space.
#[cfg(target_os = "linux")]
#[tauri::command]
pub fn delete_local_model(app: AppHandle, model: LocalModel) -> Result<(), String> {
    local::delete(&app, model)
}
