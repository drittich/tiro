import { listen } from "@tauri-apps/api/event";
import {
  api,
  EVENTS,
  type CaptureStatus,
  type JobEvent,
  type Meeting,
  type PipelineEvent,
  type ScreenshotsEvent,
  type Segment,
} from "./api";
import { answerTile } from "./tile";

/** Tiro runs on the phone (Android), which records in-person Meetings as one Room Track. */
export const onPhone = /Android/i.test(navigator.userAgent);

const RECORDING_NORMALLY: CaptureStatus = { paused: false, lowStorage: null };

/** The Meeting shown in the Live view and its Transcript so far. */
class LiveState {
  meeting = $state<Meeting | null>(null);
  recording = $state(false);
  segments = $state<Segment[]>([]);
  error = $state<string | null>(null);
  notice = $state<string | null>(null);
  busy = $state(false);
  /** The stopped Meeting's Summary is ready to open. */
  summaryReady = $state(false);
  /** Chunks recorded and not yet transcribed (reported on the phone). */
  waiting = $state(0);
  /** The microphone's level in dBFS while the phone records; null until the first reading. */
  level = $state<number | null>(null);
  /** Why the phone records with its own microphones instead of the chosen headset mic, while it records. */
  inputNotice = $state<string | null>(null);
  /** Why Start will ask for permissions, until the microphone is allowed (phone only). */
  permissionReason = $state<string | null>(null);
  /** The microphone was refused, so only Android Settings can allow it (phone only). */
  microphoneDenied = $state(false);
  /** Paused while the OS silences the microphone, and the low-storage warning (phone only). */
  capture = $state<CaptureStatus>(RECORDING_NORMALLY);
  /** Android may stop a long Meeting to save battery, and the user hasn't said not now since Tiro started (phone
   * only). */
  askBattery = $state(false);
  private batteryDeclined = false;
  /** The last word from screenshot capture. It can arrive before the Meeting it is about is shown here. */
  private screenshots = $state<ScreenshotsEvent | null>(null);

  /** Why the Meeting shown gets no screenshots, when they are turned on. */
  get screenshotsProblem(): string | null {
    return this.screenshots && this.screenshots.meetingId === this.meeting?.id ? this.screenshots.problem : null;
  }

  async init() {
    await listen<PipelineEvent>(EVENTS.pipeline, (e) => this.onPipeline(e.payload));
    await listen<Meeting | null>(EVENTS.activeMeeting, (e) => this.onActiveMeeting(e.payload));
    await listen<JobEvent>(EVENTS.job, (e) => this.onJob(e.payload));
    await listen<ScreenshotsEvent>(EVENTS.screenshots, (e) => (this.screenshots = e.payload));
    if (onPhone) {
      await listen<number>(EVENTS.inputLevel, (e) => {
        if (this.recording) this.level = e.payload;
      });
      await listen<CaptureStatus>(EVENTS.captureStatus, (e) => {
        if (this.recording) this.capture = e.payload;
      });
      await this.checkPhone();
      // Back from Android Settings or the battery dialog, what was allowed there shows at once.
      document.addEventListener("visibilitychange", () => {
        if (document.visibilityState === "visible") this.checkPhone();
      });
      // Can arrive before the Meeting it is about is shown, so it is cleared on Start and Stop rather than by `show`.
      await listen<string>(EVENTS.captureNotice, (e) => (this.inputNotice = e.payload));
      await listen(EVENTS.tileStart, () => this.answerTile());
    }
    const current = await api.activeMeeting();
    if (current) await this.show(current, true);
    // A tile tap that opened Tiro was waiting for the Live view to be ready.
    if (onPhone) await this.answerTile();
  }

  /** Starts the Meeting a Quick Settings tile tap asked for, as Start does. */
  private async answerTile() {
    await answerTile({
      take: () => api.takeTileStart().catch(() => false),
      start: async () => {
        await this.start();
        return this.error;
      },
      started: () => api.tileStarted().catch(() => {}),
    });
  }

  async start() {
    this.busy = true;
    this.error = null;
    this.inputNotice = null;
    try {
      await api.startRecording();
    } catch (e) {
      this.error = String(e);
    } finally {
      this.busy = false;
      if (onPhone) {
        await this.checkPhone();
        // The refusal is shown with a way to Android Settings instead.
        if (this.microphoneDenied) this.error = null;
      }
    }
  }

  /** Rereads what the phone allows: the microphone, and running without battery optimisation. */
  private async checkPhone() {
    this.permissionReason = await api.recordingPermissionReason().catch(() => null);
    this.microphoneDenied = await api.microphoneDenied().catch(() => false);
    const exempt = await api.batteryExempt().catch(() => true);
    this.askBattery = !exempt && !this.batteryDeclined;
  }

  async openAppSettings() {
    try {
      await api.openAppSettings();
    } catch (e) {
      this.error = String(e);
    }
  }

  async requestBatteryExemption() {
    try {
      this.askBattery = !(await api.requestBatteryExemption());
    } catch (e) {
      this.error = String(e);
    }
  }

  /** Not asked again until Tiro next starts. */
  batteryNotNow() {
    this.batteryDeclined = true;
    this.askBattery = false;
  }

  /** Renames the Meeting shown, so its Summary keeps the name. Blank keeps the current title. */
  async rename(title: string) {
    const meeting = this.meeting;
    if (!meeting || !title.trim() || title.trim() === meeting.title) return;
    try {
      const renamed = await api.setTitle(meeting.id, title);
      if (this.meeting?.id === renamed.id) this.meeting = renamed;
    } catch (e) {
      this.error = String(e);
    }
  }

  async stop() {
    this.busy = true;
    try {
      await api.stopRecording();
    } finally {
      this.busy = false;
    }
  }

  private async show(meeting: Meeting, recording: boolean) {
    this.meeting = meeting;
    this.recording = recording;
    this.notice = null;
    this.summaryReady = false;
    this.waiting = 0;
    this.level = null;
    this.capture = RECORDING_NORMALLY;
    this.segments = await api.transcript(meeting.id);
  }

  private async onActiveMeeting(meeting: Meeting | null) {
    if (meeting) {
      this.error = null;
      await this.show(meeting, true);
    } else {
      this.recording = false;
      this.level = null;
      this.capture = RECORDING_NORMALLY;
      this.inputNotice = null;
      if (this.meeting) this.notice = "Stopped. Transcribing the last Chunks…";
    }
  }

  private onPipeline(event: PipelineEvent) {
    if (event.meetingId && event.meetingId !== this.meeting?.id) return;
    switch (event.kind) {
      case "segments":
        this.segments.push(...event.segments);
        if (this.recording) this.notice = null;
        break;
      case "retrying":
        this.notice = `Transcription is retrying in ${event.delaySecs}s (${event.message}). Recording continues.`;
        break;
      case "error":
        this.error = event.message;
        break;
      case "waiting":
        this.waiting = event.chunks;
        break;
      case "finished":
        this.notice = this.recording ? null : "Transcript complete.";
        break;
    }
  }

  private onJob(event: JobEvent) {
    if (event.meetingId !== this.meeting?.id || this.recording) return;
    switch (event.kind) {
      case "retrying":
        this.notice = "Retrying failed Chunks…";
        break;
      case "retried":
        api.transcript(event.meetingId).then((s) => (this.segments = s));
        this.notice = event.report.remaining
          ? `${event.report.remaining} Chunk(s) still failed; you can retry them from Meetings.`
          : null;
        break;
      case "summarizing":
        this.notice = "Transcript complete. Summarizing…";
        break;
      case "summarized":
        // The Summary's title replaces the default one.
        if (this.meeting) this.meeting = { ...this.meeting, title: event.title };
        this.notice = "Summary ready.";
        this.summaryReady = true;
        break;
      case "failed":
        this.notice = null;
        this.error = `Summary failed: ${event.message} You can re-summarize from Meetings.`;
        break;
    }
  }
}

export const live = new LiveState();
