import { Channel, invoke } from "@tauri-apps/api/core";
import { asBytes } from "./bytes";

/** The phone records one Room Track; the desktop records You and Others. */
export type Track = "you" | "others" | "room";

/** One line of transcript.jsonl (ADR-0005). Times are seconds from the start of the Meeting. */
export interface Segment {
  track: Track;
  start: number;
  end: number;
  text: string;
  speaker?: number;
}

export type MeetingStatus = "recording" | "transcribing" | "complete" | "incomplete";

export interface Meeting {
  id: string;
  dir: string;
  title: string;
  app: string;
  started_at: string;
  ended_at: string | null;
  status: MeetingStatus;
  /** Its Tags; null until it has been tagged, empty when nothing fit. */
  tags: string[] | null;
}

/** Matches `MeetingListing` in src-tauri/src/commands.rs: a Meeting as the Meetings list shows it. */
export interface MeetingListing extends Meeting {
  /** The file name of the Screenshot its card shows, if it has any. */
  thumbnail: string | null;
  screenshotCount: number;
}

/** Matches `PipelineEvent` in crates/core/src/pipeline.rs. */
export type PipelineEvent =
  | { kind: "segments"; meetingId: string; segments: Segment[] }
  | { kind: "retrying"; meetingId: string; track: Track; message: string; delaySecs: number }
  | { kind: "error"; meetingId: string | null; message: string }
  | { kind: "waiting"; meetingId: string; chunks: number }
  | { kind: "finished"; meetingId: string };

/** Matches `JobEvent` in src-tauri/src/jobs.rs. */
export type JobEvent =
  | { kind: "retrying"; meetingId: string }
  | { kind: "retried"; meetingId: string; report: RetryReport }
  | { kind: "summarizing"; meetingId: string }
  /** `title` is the Meeting's title now, which the Summary may have set. */
  | { kind: "summarized"; meetingId: string; summary: Summary; title: string }
  | { kind: "tagged"; meetingId: string; tags: string[] }
  | { kind: "failed"; meetingId: string; message: string };

/** Matches `ScreenshotsEvent` in src-tauri/src/screenshots.rs. */
export interface ScreenshotsEvent {
  meetingId: string;
  /** Why no screenshots are being taken; null once they are. */
  problem: string | null;
}

/** Matches `ScreenshotView` in src-tauri/src/commands.rs. */
export interface ScreenshotView {
  file: string;
  /** Meeting time in ms; `ms / 1000` is on the Segments' timeline. */
  ms: number;
  /** The index of the shown Segment it goes before (the Segment count when it goes last). */
  position: number;
}

/** Matches `SegmentAudio` in crates/core/src/recordings.rs: the kept recording that plays a Segment. */
export interface SegmentAudio {
  /** The file name in the Meeting's `recordings/`, read with `api.recording`. */
  file: string;
  /** Where in that file the Segment starts, in seconds. */
  offset: number;
}

/** Matches `ScreenshotsMode` in crates/core/src/export.rs. */
export type ScreenshotsMode = "none" | "folder" | "embedded";

export interface Summary {
  /** The title the Summary gave, already applied unless the user had renamed the Meeting; null once stored. */
  suggestedTitle: string | null;
  /** The contents of summary.md. */
  markdown: string;
}

export interface RetryReport {
  recovered: number;
  remaining: number;
  error: string | null;
}

/** Matches `SpendKind` in crates/core/src/spend.rs; "other" is a kind written by a later version. */
export type SpendKind = "transcription" | "summary" | "tags" | "embedding" | "answer" | "other";

/** Matches `MeetingSpend` in crates/core/src/spend.rs. Amounts are USD. */
export interface MeetingSpend {
  total: number;
  /** Only the kinds with spend, in a fixed order. */
  byKind: { kind: SpendKind; cost: number }[];
}

/** Matches `SpendSummary` in crates/core/src/spend.rs. Amounts are USD. */
export interface SpendSummary {
  /** Every month with spend, in local time, newest first. */
  months: { year: number; month: number; total: number }[];
  total: number;
}

export const SPEND_KIND_LABEL: Record<SpendKind, string> = {
  transcription: "Transcription",
  summary: "Summary",
  tags: "Tags",
  embedding: "Embedding",
  answer: "Ask",
  other: "Other",
};

/** USD with two decimals, or four when under a cent and not zero. */
export function formatUsd(amount: number): string {
  return `$${amount.toFixed(amount !== 0 && Math.abs(amount) < 0.01 ? 4 : 2)}`;
}

/** Matches `Place` in crates/core/src/search.rs: where in its Meeting a Passage is. */
export type Place =
  | { source: "title" }
  /** Section 0 is the text before the first heading; section n starts at the n-th heading. */
  | { source: "summary"; section: number; heading: string | null }
  /** The paragraph starting at this line of notes.md, from 0. */
  | { source: "notes"; line: number }
  /** Meeting time in ms: the start of the window's first Segment. */
  | { source: "transcript"; ms: number };

/** Matches `Fragment` in crates/core/src/search.rs: a piece of a snippet; matched text is highlighted. */
export interface Fragment {
  text: string;
  matched: boolean;
}

/** Matches `Hit` in crates/core/src/search.rs: a Passage that matched, with its snippet. */
export interface Hit {
  meetingId: string;
  place: Place;
  snippet: Fragment[];
  /** Higher is a better match. */
  score: number;
}

/** Matches `MeetingResult` in crates/core/src/search.rs: a Meeting in the results, with its best Hits. */
export interface MeetingResult {
  meetingId: string;
  score: number;
  hits: Hit[];
}

/** Matches `SearchResults` in crates/core/src/search.rs. */
export interface SearchResults {
  /** The Tag filters in the query: a Meeting must have all of them. */
  tags: string[];
  /** Best first; null when the query has no keywords or phrases, so the list shows the Tagged Meetings in its own order. */
  meetings: MeetingResult[] | null;
  /** Whether keyword matches were merged with matches by meaning: "off" without a key or an Embedding model,
   * "unavailable" when the query couldn't be embedded. */
  meaning: "on" | "off" | "unavailable";
}

/** Matches `IndexProgress` in crates/core/src/search.rs; done equals total once indexing has finished. */
export interface IndexProgress {
  done: number;
  total: number;
}

/** Matches `EmbeddingProgress` in src-tauri/src/embedding.rs; done equals total once embedding has finished. */
export interface EmbeddingProgress {
  done: number;
  total: number;
  /** Why embedding stopped, until a Meeting is embedded again. */
  problem: string | null;
}

/** Where a search result's snippet came from: "Summary · Decisions", "Notes", "Transcript at 12:34". */
export function placeLabel(place: Place): string {
  switch (place.source) {
    case "title":
      return "Title";
    case "summary":
      return place.heading ? `Summary · ${place.heading}` : "Summary";
    case "notes":
      return "Notes";
    case "transcript":
      return `Transcript at ${clock(place.ms / 1000)}`;
  }
}

/** Matches `Source` in crates/core/src/ask.rs: a Passage an answer was written from, numbered for citing. */
export interface Source {
  /** Unique in its conversation, from 1. */
  number: number;
  meetingId: string;
  title: string;
  startedAt: string;
  place: Place;
}

/** Matches `Answer` in crates/core/src/ask.rs. */
export interface Answer {
  /** Markdown, each citation marked as CITE_OPEN, the Passage number, CITE_CLOSE. */
  text: string;
  /** The Passages it cites, in the order first cited. */
  sources: Source[];
}

/** Matches `AskEvent` in crates/core/src/ask.rs: what an answer being written streams. */
export type AskEvent =
  /** Before any text: every Passage the answer may cite. */
  | { kind: "passages"; sources: Source[] }
  /** The whole answer so far, its citations marked. */
  | { kind: "text"; text: string };

/** Match `CITE_OPEN` and `CITE_CLOSE` in crates/core/src/ask.rs. */
export const CITE_OPEN = "\uE000";
export const CITE_CLOSE = "\uE001";

const sourceDay = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short" });

/** A Passage as citations label it, the way Search results do: "Weekly sync, 14 Oct: Transcript at 12:34". */
export function sourceLabel(source: Source): string {
  return `${source.title}, ${sourceDay.format(new Date(source.startedAt))}: ${placeLabel(source.place)}`;
}

/** The query text for a Tag filter, quoted when it has spaces. */
export const tagTerm = (tag: string) => (/[\s"]/.test(tag) ? `tag:"${tag.replace(/"/g, "")}"` : `tag:${tag}`);

/** Matches `Transcription` in src-tauri/src/settings.rs: where Chunks are transcribed. */
export type Transcription = "cloud" | "local";

/** Matches `LocalModel` in crates/core/src/local/models.rs. */
export type LocalModelId = "large-v3-turbo" | "large-v3";

/** A GPU local transcription can use. Sizes in bytes. */
export interface Gpu {
  name: string;
  total: number;
  free: number;
}

/** Matches `ModelView` in src-tauri/src/local.rs. */
export interface LocalModelView {
  id: LocalModelId;
  /** Bytes. */
  size: number;
  state: "missing" | "partial" | "downloading" | "ready";
  /** Bytes on disk, or downloaded so far. */
  downloaded: number;
  /** Why the last download failed. */
  problem: string | null;
  /** The GPU it would run on now; null is the CPU. */
  device: Gpu | null;
}

/** Matches `LocalStatus` in src-tauri/src/local.rs. */
export interface LocalStatus {
  models: LocalModelView[];
  /** Every GPU found, with room for a model or not. */
  gpus: Gpu[];
}

/** A download size in GB with one decimal, as `ls -h` and Hugging Face show it. */
export const formatGb = (bytes: number) => `${(bytes / 1e9).toFixed(1)} GB`;

/** GPU memory in GiB, labelled GB as vendors do: 12 GB for an RTX 3060, with one decimal below 10. */
export const formatMemory = (bytes: number) => {
  const gib = bytes / 2 ** 30;
  return `${gib < 10 ? gib.toFixed(1) : Math.round(gib)} GB`;
};

export interface SettingsView {
  transcription: Transcription;
  /** The OpenRouter model Cloud transcription uses. */
  sttModel: string;
  /** The model Local transcription uses. */
  localModel: LocalModelId;
  /** PipeWire node name; null follows the system default input. */
  mic: string | null;
  /** The phone's headset mic for the Room Track, as `InputDevice.key`; null records with the phone's microphones. */
  phoneMic: string | null;
  summaryModel: string;
  /** The model Passages and queries are embedded with for meaning search; blank turns it off. */
  embeddingModel: string;
  /** The model that answers questions asked of the Meetings; blank turns asking off. */
  askModel: string;
  /** null uses the built-in template. */
  summaryPrompt: string | null;
  /** The built-in template: the two-Track one on the desktop, the Room one on the phone. */
  defaultSummaryPrompt: string;
  displayName: string;
  keyPath: string;
  keyProblem: string | null;
  /** Whether ~/.config/autostart/tiro.desktop exists. */
  autostart: boolean;
  /** Font family and px size of the app's text, including Summaries and the Transcript. */
  textFont: string;
  textSize: number;
  /** Font family and px size of the Notes editor. */
  notesFont: string;
  notesSize: number;
  /** Light or dark colours, or whichever the system prefers. */
  theme: Theme;
  /** Whether a recording Meeting captures screenshots of the meeting app's window; off until consented to. */
  meetingScreenshots: boolean;
  /** Whether each Chunk's audio is kept in the Meeting's `recordings/` folder once transcribed. */
  keepRecordings: boolean;
  /** How the last export with Screenshots included them; preselected next time. */
  exportScreenshots: ScreenshotsMode;
  /** Whether Tiro asks GitHub for newer releases; when off it makes no requests there. */
  checkForUpdates: boolean;
  /** The last release the user was notified about. */
  announcedVersion: string | null;
  /** Which settings apply on this platform; Settings leaves out the rest. */
  applicable: Applicable;
}

/**
 * Matches `Applicable` in src-tauri/src/settings.rs. The first four apply only on the desktop, and `removeKey`,
 * `keepRecordings` and `phoneMic` only on the phone.
 */
export interface Applicable {
  /** The microphone for the You Track, login autostart and Meeting screenshots. */
  desktopRecording: boolean;
  /** Local transcription and its models; the phone is cloud-only. */
  localTranscription: boolean;
  /** Checking GitHub for a newer RPM. */
  updates: boolean;
  /** Fonts and the theme; the phone follows the system theme. */
  appearance: boolean;
  /** A Remove button for the API key; the desktop's key file is deleted by hand. */
  removeKey: boolean;
  /** "Keep recordings"; only the phone offers it so far. */
  keepRecordings: boolean;
  /** Choosing a headset mic for the Room Track; the phone's. */
  phoneMic: boolean;
}

/** Matches `UpdateStatus` in src-tauri/src/updates.rs. */
export interface UpdateStatus {
  /** The running version. */
  current: string;
  /** A newer release's version, if one is available. */
  available: string | null;
  /** Downloading or installing it. */
  busy: boolean;
  /** The command to install it from a terminal, once the system's privilege prompt couldn't. */
  manualCommand: string | null;
}

/** Matches `Theme` in src-tauri/src/settings.rs. */
export type Theme = "system" | "light" | "dark";

/** The fonts and the theme, saved and applied together. */
export type Appearance = Pick<SettingsView, "textFont" | "textSize" | "notesFont" | "notesSize" | "theme">;

export interface Microphone {
  name: string;
  description: string;
}

/** Matches `CaptureStatus` in crates/core/src/capture_watch.rs. */
export interface CaptureStatus {
  /** The OS silences the microphone (a phone call, say); silence is recorded meanwhile. */
  paused: boolean;
  /** The warning while free storage is low. */
  lowStorage: string | null;
}

/** A headset mic connected to the phone. Matches `InputDevice` in src-tauri/src/phone_mic.rs. */
export interface InputDevice {
  /** Its kind and product name (`bluetooth:Jabra Evolve2`), saved as `phoneMic`. */
  key: string;
  name: string;
}

export const api = {
  startRecording: () => invoke<Meeting>("start_recording"),
  /** Why Start is about to ask for permissions, until the microphone is allowed; always null on the desktop. */
  recordingPermissionReason: () => invoke<string | null>("recording_permission_reason"),
  /** Phone only: whether the microphone was refused, so only Android Settings can allow it. */
  microphoneDenied: () => invoke<boolean>("microphone_denied"),
  /** Phone only: opens Tiro's page in Android Settings. */
  openAppSettings: () => invoke<void>("open_app_settings"),
  /** Phone only: whether Android exempts Tiro from battery optimisation. */
  batteryExempt: () => invoke<boolean>("battery_exempt"),
  /** Phone only: asks Android to exempt Tiro from battery optimisation; whether it now is. */
  requestBatteryExemption: () => invoke<boolean>("request_battery_exemption"),
  /** Whether a Quick Settings tile tap is waiting to start a Meeting (phone only); asking takes it. */
  takeTileStart: () => invoke<boolean>("take_tile_start"),
  /** The Meeting the tile asked for records: Tiro goes back to the background if the tap opened it. */
  tileStarted: () => invoke<void>("tile_started"),
  stopRecording: () => invoke<void>("stop_recording"),
  activeMeeting: () => invoke<Meeting | null>("active_meeting"),
  listMeetings: () => invoke<MeetingListing[]>("list_meetings"),
  transcript: (meetingId: string) => invoke<Segment[]>("transcript", { meetingId }),
  /** The Meeting's Screenshots by time, placed in the Transcript `transcript` returns. */
  screenshots: (meetingId: string) => invoke<ScreenshotView[]>("meeting_screenshots", { meetingId }),
  /** For each Segment `transcript` returns, the kept recording that plays it; all null when none were kept. */
  segmentAudio: (meetingId: string) => invoke<(SegmentAudio | null)[]>("segment_audio", { meetingId }),
  /** A kept recording's OGG/Opus bytes. */
  recording: (meetingId: string, file: string) =>
    invoke<ArrayBuffer | number[]>("recording", { meetingId, file }).then(asBytes),
  /** Deletes one Screenshot's file for good; refused until the Meeting has stopped. */
  deleteScreenshot: (meetingId: string, file: string) => invoke<void>("delete_screenshot", { meetingId, file }),
  getSettings: () => invoke<SettingsView>("get_settings"),
  saveSettings: (transcription: Transcription, sttModel: string, localModel: LocalModelId, mic: string | null, apiKey: string | null) =>
    invoke<SettingsView>("save_settings", { transcription, sttModel, localModel, mic, apiKey }),
  /** The local models' download state, and the device each would run on now. */
  localStatus: () => invoke<LocalStatus>("local_status"),
  /** Starts or resumes a download in the background; progress arrives as `EVENTS.localModels`. */
  downloadLocalModel: (model: LocalModelId) => invoke<void>("download_local_model", { model }),
  /** Stops a download, keeping what arrived so the next one resumes. */
  cancelLocalDownload: (model: LocalModelId) => invoke<void>("cancel_local_download", { model }),
  deleteLocalModel: (model: LocalModelId) => invoke<void>("delete_local_model", { model }),
  listMicrophones: () => invoke<Microphone[]>("list_microphones"),
  saveSummarySettings: (
    summaryModel: string,
    summaryPrompt: string,
    displayName: string,
    embeddingModel: string,
    askModel: string,
  ) => invoke<SettingsView>("save_summary_settings", { summaryModel, summaryPrompt, displayName, embeddingModel, askModel }),
  removeApiKey: () => invoke<SettingsView>("remove_api_key"),
  setAutostart: (enabled: boolean) => invoke<SettingsView>("set_autostart", { enabled }),
  setMeetingScreenshots: (enabled: boolean) => invoke<SettingsView>("set_meeting_screenshots", { enabled }),
  setKeepRecordings: (keep: boolean) => invoke<SettingsView>("set_keep_recordings", { keep }),
  /** The headset mics connected to the phone (phone only). */
  listInputDevices: () => invoke<InputDevice[]>("list_input_devices"),
  /** Chooses the phone's mic for Meetings recorded from now on; null is the phone's own microphones. */
  setPhoneMic: (mic: string | null) => invoke<SettingsView>("set_phone_mic", { mic }),
  updateStatus: () => invoke<UpdateStatus>("update_status"),
  /** Off stops all requests to GitHub; on checks now. */
  setCheckForUpdates: (enabled: boolean) => invoke<SettingsView>("set_check_for_updates", { enabled }),
  /** Downloads the available release and offers to install it; nothing happens while a Meeting records. */
  installUpdate: () => invoke<void>("install_update"),
  /** Installed font families, sorted. */
  listFonts: () => invoke<string[]>("list_fonts"),
  saveAppearance: (appearance: Appearance) => invoke<SettingsView>("save_appearance", { ...appearance }),
  summary: (meetingId: string) => invoke<Summary | null>("meeting_summary", { meetingId }),
  summarize: (meetingId: string) => invoke<Summary>("summarize", { meetingId }),
  /** What the Meeting's OpenRouter requests have cost. */
  meetingSpend: (meetingId: string) => invoke<MeetingSpend>("meeting_spend", { meetingId }),
  /** Spend per month and to date, deleted Meetings included. */
  spendSummary: () => invoke<SpendSummary>("spend_summary"),
  retryFailedChunks: (meetingId: string) => invoke<RetryReport>("retry_failed_chunks", { meetingId }),
  setTitle: (meetingId: string, title: string) => invoke<Meeting>("set_title", { meetingId, title }),
  /** Deletes the Meeting's folder; refused while it is recording, transcribing, or being retried or summarized. */
  deleteMeeting: (meetingId: string) => invoke<void>("delete_meeting", { meetingId }),
  /** Where the export's Save dialog starts: `<title>.md` in the last export's folder, or in Downloads. */
  exportDefaultPath: (meetingId: string) => invoke<string>("export_default_path", { meetingId }),
  /**
   * Writes the Markdown export to `path`, remembers its folder for next time, and returns the path. `screenshots`
   * is the choice offered when the Meeting has Screenshots (remembered too); null exports without them.
   * `summaryOnly` leaves out the Transcript and its Screenshots.
   */
  exportMeeting: (meetingId: string, path: string, screenshots: ScreenshotsMode | null, summaryOnly = false) =>
    invoke<string>("export_meeting", { meetingId, path, screenshots, summaryOnly }),
  /** Phone only: sends the Markdown export, as `<title>.md` without Screenshots, through Android's share sheet. */
  shareExport: (meetingId: string, summaryOnly = false) => invoke<void>("share_export", { meetingId, summaryOnly }),
  /**
   * Phone only: saves the Markdown export through the system "save as" picker. Returns the saved file's name, or
   * null when the user cancelled.
   */
  saveExport: (meetingId: string, summaryOnly = false) => invoke<string | null>("save_export", { meetingId, summaryOnly }),
  /** The contents of notes.md; empty when there are none. */
  notes: (meetingId: string) => invoke<string>("notes", { meetingId }),
  saveNotes: (meetingId: string, notes: string) => invoke<void>("save_notes", { meetingId, notes }),
  /** Answers a `flushNotes` event once pending Notes are saved. */
  notesFlushed: (request: number) => invoke<void>("notes_flushed", { request }),
  /** Keywords, quoted phrases and `tag:` filters, matched by keywords and by meaning; malformed input finds less, never fails. */
  search: (query: string) => invoke<SearchResults>("search", { query }),
  /** Indexes the Meeting for Search again, once Notes editing stops; not on every autosave. */
  indexMeeting: (meetingId: string) => invoke<void>("index_meeting", { meetingId }),
  /** How far the startup indexing for Search has got. */
  indexingProgress: () => invoke<IndexProgress>("indexing_progress"),
  /** How far embedding Meetings for meaning search has got. */
  embeddingProgress: () => invoke<EmbeddingProgress>("embedding_progress"),
  /** Why asking questions of the Meetings is off (no key or no Ask model); null when it is on. */
  askOff: () => invoke<string | null>("ask_off"),
  /** Answers a question as the next turn of the conversation; `onEvent` gets the Passages it may cite, then the
   * whole answer so far each time more of it comes. */
  ask: (question: string, onEvent: (event: AskEvent) => void) => {
    const channel = new Channel<AskEvent>();
    channel.onmessage = onEvent;
    return invoke<Answer>("ask", { question, onEvent: channel });
  },
  /** Forgets the conversation, so the next question starts a new one. */
  newConversation: () => invoke<void>("new_conversation"),
};

/** Event names emitted by src-tauri/src/main.rs, recorder.rs, jobs.rs, tray.rs, notes.rs, search.rs and embedding.rs. */
export const EVENTS = {
  pipeline: "pipeline",
  activeMeeting: "active-meeting",
  navigate: "navigate",
  job: "meeting-job",
  screenshots: "screenshots",
  /** Payload: the request id to pass to `api.notesFlushed`. */
  flushNotes: "flush-notes",
  /** Payload: the id of the Meeting whose spend grew, or null for spend on no Meeting. */
  spend: "spend",
  /** Payload: an `IndexProgress`. */
  indexing: "indexing",
  /** Payload: an `EmbeddingProgress`. */
  embedding: "embedding",
  /** The update status changed; reload it with `api.updateStatus`. */
  update: "update",
  /** A local model's download state changed; reload it with `api.localStatus`. */
  localModels: "local-models",
  /** Payload: the microphone's level in dBFS, a few times a second while the phone records. */
  inputLevel: "input-level",
  /** Payload: `CaptureStatus`, when the phone's recording pauses or resumes, or free storage runs low or recovers. */
  captureStatus: "capture-status",
  /** The Quick Settings tile was tapped to start a Meeting; take it with `api.takeTileStart`. */
  tileStart: "tile-start",
  /** Payload: why the phone is recording with its own microphones rather than the chosen headset mic. */
  captureNotice: "capture-notice",
} as const;

/** Served by src-tauri/src/screenshot_protocol.rs. */
export const screenshotUrl = (meetingId: string, shot: Pick<ScreenshotView, "file">) =>
  `screenshot://localhost/${encodeURIComponent(meetingId)}/${encodeURIComponent(shot.file)}`;

const TRACK_LABEL: Record<Track, string> = { you: "You", others: "Others", room: "Room" };

export const trackLabel = (track: Track) => TRACK_LABEL[track];

/** A Meeting status's label and `.chip` class (app.css). */
export const STATUS_CHIP: Record<MeetingStatus, { label: string; chip: string }> = {
  complete: { label: "Complete", chip: "ok" },
  recording: { label: "Recording", chip: "rec" },
  transcribing: { label: "Transcribing", chip: "" },
  incomplete: { label: "Incomplete", chip: "warn" },
};

export function clock(seconds: number): string {
  const s = Math.floor(seconds);
  const h = Math.floor(s / 3600);
  const mm = String(Math.floor((s % 3600) / 60)).padStart(2, "0");
  const ss = String(s % 60).padStart(2, "0");
  return h > 0 ? `${h}:${mm}:${ss}` : `${mm}:${ss}`;
}
