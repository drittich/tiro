import { test } from "node:test";
import assert from "node:assert/strict";
import { BackStack } from "../../src/lib/back.ts";

test("Back runs the latest handler registered", () => {
  const ran: string[] = [];
  const stack = new BackStack();
  stack.push(() => ran.push("tab"));
  stack.push(() => ran.push("meeting"));
  assert.equal(stack.back(), true);
  assert.deepEqual(ran, ["meeting"]);
});

test("an unregistered handler no longer runs, and an empty stack leaves Back to Android", () => {
  const ran: string[] = [];
  const stack = new BackStack();
  const offTab = stack.push(() => ran.push("tab"));
  const offMeeting = stack.push(() => ran.push("meeting"));
  offMeeting();
  stack.back();
  offTab();
  assert.equal(stack.back(), false);
  assert.deepEqual(ran, ["tab"]);
});

test("the change hook hears only the moves between empty and not", () => {
  const heard: boolean[] = [];
  const stack = new BackStack((active) => heard.push(active));
  const a = stack.push(() => {});
  const b = stack.push(() => {});
  a();
  b();
  b();
  assert.deepEqual(heard, [true, false]);
});

test("the same handler registered twice is unregistered once per registration", () => {
  const stack = new BackStack();
  const handler = () => {};
  const first = stack.push(handler);
  stack.push(handler);
  first();
  assert.equal(stack.active, true);
});
