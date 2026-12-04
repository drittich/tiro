/**
 * Pure rules about Meetings that the views share. No imports beyond types, so `node --test` runs them as they are
 * (tests/ui).
 */
import type { JobEvent, Meeting, MeetingStatus } from "./api";

/** Work the backend is doing on a stopped Meeting, as its job events tell it. */
export type Job = "retrying" | "summarizing";

/** Records what `event` says about its Meeting's job in `jobs`, by Meeting id. */
export function trackJob(jobs: Map<string, Job>, event: JobEvent): void {
  switch (event.kind) {
    case "retrying":
    case "summarizing":
      jobs.set(event.meetingId, event.kind);
      break;
    case "retried":
    case "summarized":
    case "failed":
      jobs.delete(event.meetingId);
      break;
  }
}

/** The desktop's rule, which `delete_meeting` enforces too: not while recording, transcribing, retrying or summarising. */
export const canDelete = (status: MeetingStatus, job: Job | undefined) =>
  (status === "complete" || status === "incomplete") && !job;

/** "31 min", "1 h 5 min", from the start and end times; null until the Meeting has ended. */
export function meetingLength(meeting: Pick<Meeting, "started_at" | "ended_at">): string | null {
  if (!meeting.ended_at) return null;
  const minutes = Math.round((new Date(meeting.ended_at).getTime() - new Date(meeting.started_at).getTime()) / 60000);
  if (!(minutes >= 0)) return null;
  if (minutes < 1) return "< 1 min";
  const h = Math.floor(minutes / 60);
  return h ? `${h} h ${minutes % 60} min` : `${minutes} min`;
}
