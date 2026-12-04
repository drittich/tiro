import { test } from "node:test";
import assert from "node:assert/strict";
import { keepInside } from "../../src/lib/popover.ts";

test("a popover that fits stays where it is", () => {
  assert.equal(keepInside(100, 200, 500), 0);
});

test("a popover running off the right edge moves left to fit", () => {
  // The phone's Spend breakdown: anchored at the chip's left, 303 px in, 198 px wide, in a 501 px viewport.
  assert.equal(keepInside(303, 198, 501), -8);
});

test("a popover wider than the room left of it moves only as far as the left margin", () => {
  assert.equal(keepInside(50, 600, 500), -42);
});

test("a popover off the left edge moves right", () => {
  assert.equal(keepInside(-20, 100, 500), 28);
});
