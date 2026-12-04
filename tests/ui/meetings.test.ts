import { test } from "node:test";
import assert from "node:assert/strict";
import { canDelete, meetingLength, trackJob, type Job } from "../../src/lib/meetings.ts";

const at = (start: string, end: string | null) => ({ started_at: start, ended_at: end });

test("a Meeting's length is in minutes, and hours past the hour", () => {
  assert.equal(meetingLength(at("2026-12-03T14:05:00Z", "2026-12-03T14:36:10Z")), "31 min");
  assert.equal(meetingLength(at("2026-12-03T14:00:00Z", "2026-12-03T15:05:00Z")), "1 h 5 min");
  assert.equal(meetingLength(at("2026-12-03T14:00:00Z", "2026-12-03T14:00:20Z")), "< 1 min");
});

test("a Meeting that hasn't ended, or ends before it starts, has no length", () => {
  assert.equal(meetingLength(at("2026-12-03T14:00:00Z", null)), null);
  assert.equal(meetingLength(at("2026-12-03T14:00:00Z", "2026-12-03T13:00:00Z")), null);
});

test("a stopped Meeting with no job running can be deleted", () => {
  assert.equal(canDelete("complete", undefined), true);
  assert.equal(canDelete("incomplete", undefined), true);
});

test("a Meeting can't be deleted while it records, transcribes, retries or summarises", () => {
  assert.equal(canDelete("recording", undefined), false);
  assert.equal(canDelete("transcribing", undefined), false);
  assert.equal(canDelete("incomplete", "retrying"), false);
  assert.equal(canDelete("complete", "summarizing"), false);
});

test("a Meeting's job follows its job events, and ends when one finishes or fails", () => {
  const jobs = new Map<string, Job>();
  trackJob(jobs, { kind: "summarizing", meetingId: "a" });
  trackJob(jobs, { kind: "retrying", meetingId: "b" });
  assert.equal(jobs.get("a"), "summarizing");
  assert.equal(jobs.get("b"), "retrying");
  trackJob(jobs, { kind: "summarized", meetingId: "a", summary: { suggestedTitle: null, markdown: "" }, title: "T" });
  trackJob(jobs, { kind: "failed", meetingId: "b", message: "no key" });
  assert.equal(jobs.get("a"), undefined);
  assert.equal(jobs.get("b"), undefined);
  trackJob(jobs, { kind: "retrying", meetingId: "c" });
  trackJob(jobs, { kind: "retried", meetingId: "c", report: { recovered: 1, remaining: 0, error: null } });
  assert.equal(jobs.get("c"), undefined);
});

test("Tags arriving don't end a Summary still being written", () => {
  const jobs = new Map<string, Job>();
  trackJob(jobs, { kind: "summarizing", meetingId: "a" });
  trackJob(jobs, { kind: "tagged", meetingId: "a", tags: ["Hiring"] });
  assert.equal(jobs.get("a"), "summarizing");
});
