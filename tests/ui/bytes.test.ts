import { test } from "node:test";
import assert from "node:assert/strict";
import { asBytes } from "../../src/lib/bytes.ts";

// "OggS", the first bytes of every kept recording.
const OGG = [79, 103, 103, 83];

test("an ArrayBuffer reply is its bytes", () => {
  assert.deepEqual([...asBytes(new Uint8Array(OGG).buffer)], OGG);
});

test("a reply posted back as an array of numbers is the same bytes, not their text", () => {
  const bytes = asBytes(OGG);
  assert.deepEqual([...bytes], OGG);
  assert.equal(new Blob([bytes]).size, OGG.length);
});
