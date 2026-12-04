import { test } from "node:test";
import assert from "node:assert/strict";
import { answerTile } from "../../src/lib/tile.ts";

/** What answering the tile did, in order. */
function phone(requested: boolean, startFails?: string) {
  const done: string[] = [];
  return {
    done,
    tile: {
      take: async () => {
        done.push("take");
        return requested;
      },
      start: async () => {
        done.push("start");
        return startFails ?? null;
      },
      started: async () => {
        done.push("started");
      },
    },
  };
}

test("with no tile tap waiting, nothing starts", async () => {
  const { done, tile } = phone(false);
  await answerTile(tile);
  assert.deepEqual(done, ["take"]);
});

test("a tile tap starts a Meeting as Start does, then tells the phone it started", async () => {
  const { done, tile } = phone(true);
  await answerTile(tile);
  assert.deepEqual(done, ["take", "start", "started"]);
});

test("a tile tap whose start fails leaves Tiro open on the error", async () => {
  const { done, tile } = phone(true, "Tiro can't record without the microphone.");
  await answerTile(tile);
  assert.deepEqual(done, ["take", "start"]);
});
