/**
 * The phone's Quick Settings tile. Tapping it while nothing records opens Tiro (Android only lets a visible app
 * start the microphone), which then starts the Meeting exactly as the Live view's Start does: asking for the
 * permissions it lacks, refusing without a key. Once it records, Tiro steps back to wherever the user was.
 */
export interface Tile {
  /** Whether a tile tap is waiting to start a Meeting; asking takes it, so each tap starts at most once. */
  take: () => Promise<boolean>;
  /** Starts a Meeting as Start does; the error shown in the Live view, or null once it records. */
  start: () => Promise<string | null>;
  /** The Meeting the tile asked for is recording: Tiro goes back to the background if the tap opened it. */
  started: () => Promise<void>;
}

/** Starts the Meeting a tile tap asked for, if one did. A failure stays on screen in the Live view. */
export async function answerTile(tile: Tile): Promise<void> {
  if (!(await tile.take())) return;
  if ((await tile.start()) === null) await tile.started();
}
