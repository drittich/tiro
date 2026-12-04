/**
 * A command's raw (`tauri::ipc::Response`) reply as bytes. Tauri hands it over as an ArrayBuffer when its IPC
 * protocol can be fetched, but as a plain array of numbers when it falls back to postMessage (the phone's WebView
 * always posts commands, and fetches only large replies), so a Blob made straight from the reply would hold the
 * numbers' text instead of the bytes.
 */
export function asBytes(raw: ArrayBuffer | ArrayLike<number>): Uint8Array<ArrayBuffer> {
  return raw instanceof ArrayBuffer ? new Uint8Array(raw) : Uint8Array.from(raw);
}
