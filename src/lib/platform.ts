/** Whether `userAgent` is Android's WebView, as on the phone, rather than the desktop's WebKitGTK. */
export function isAndroid(userAgent: string): boolean {
  return /\bAndroid\b/.test(userAgent);
}

/**
 * Tiro runs on the phone (Android): it records in-person Meetings as one Room Track, and keeps the phone layout
 * even when turned sideways.
 */
export const onPhone = typeof navigator !== "undefined" && isAndroid(navigator.userAgent);
