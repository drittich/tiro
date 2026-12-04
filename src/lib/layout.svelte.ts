import { MediaQuery } from "svelte/reactivity";

/**
 * Below the desktop window's minimum width (480 px, tauri.conf.json), so a desktop window never gets the phone layout,
 * and above a phone held upright (412 px on the Nothing Phone (3)).
 */
const narrow = new MediaQuery("(max-width: 479px)");

/** The Android app keeps the phone layout when the phone is turned sideways, too wide for the breakpoint. */
const android = typeof navigator !== "undefined" && /\bAndroid\b/.test(navigator.userAgent);

/**
 * The phone layout: a bottom tab bar instead of the sidebar, and a Meeting's Transcript, Summary and Notes as swipeable
 * tabs instead of side-by-side panes. Everything wider keeps the desktop layout.
 */
export const layout = {
  get phone() {
    return android || narrow.current;
  },
};
