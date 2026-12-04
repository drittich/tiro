import { test } from "node:test";
import assert from "node:assert/strict";
import { phoneMicChoices } from "../../src/lib/phoneMic.ts";

const lapel = { key: "wired:Lapel", name: "Lapel" };
const jabra = { key: "bluetooth:Jabra Evolve2", name: "Jabra Evolve2" };

test("the phone's microphones come first, as the default, then each connected headset mic", () => {
  assert.deepEqual(phoneMicChoices([lapel, jabra], null), [
    { value: "", label: "Phone's microphones" },
    { value: "wired:Lapel", label: "Lapel" },
    { value: "bluetooth:Jabra Evolve2", label: "Jabra Evolve2" },
  ]);
});

test("a chosen mic stays selectable, marked not connected, while it is unplugged", () => {
  assert.deepEqual(phoneMicChoices([lapel], "bluetooth:Jabra Evolve2"), [
    { value: "", label: "Phone's microphones" },
    { value: "wired:Lapel", label: "Lapel" },
    { value: "bluetooth:Jabra Evolve2", label: "Jabra Evolve2 (not connected)" },
  ]);
});
