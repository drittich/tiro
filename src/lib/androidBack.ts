import { onBackButtonPress } from "@tauri-apps/api/app";
import type { PluginListener } from "@tauri-apps/api/core";
import { BackStack } from "./back";
import { onPhone } from "./platform";

let listener: Promise<PluginListener | null> | null = null;

/**
 * Android's Back inside Tiro (see `BackStack`). Tauri hands Back to the UI only while a listener is registered, so
 * one is registered only while something is open to go back from; otherwise Back leaves Tiro as usual.
 */
export const backStack = new BackStack((active) => {
  if (!onPhone) return;
  if (active && !listener) {
    listener = onBackButtonPress(() => backStack.back()).catch(() => null);
  } else if (!active && listener) {
    const registered = listener;
    listener = null;
    void registered.then((l) => l?.unregister());
  }
});
