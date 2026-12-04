# Tauri (Rust) with a Svelte frontend

tiro is a Tauri app: a Rust backend handles audio capture, chunking and API calls, and a Svelte + TypeScript UI provides the tray menu and main window. We chose this over PySide6 (Qt-native on KDE, quicker to iterate) and Electron (heavy) for a small binary and solid Rust crates for PipeWire, Opus and D-Bus. The app is for personal use and ships as an RPM rather than a Flatpak, because Flatpak's sandbox gets in the way of PipeWire monitor capture and KWin window inspection.

## The phone app is a sideloaded APK

The same Tauri app also builds for Android (ADR-0008), from `src-tauri/gen/android` with the same `tiro-core` crate, and ships as an APK signed with the user's own key and sideloaded onto their phone, alongside the RPM. There is no Play Store listing: Tiro is for personal use, and a store listing would bring review and policy limits (such as on asking to be exempt from battery optimisation) for nothing. Each APK is signed with the same key and has a version code derived from the workspace version, so a newer one installs over the last and keeps its Meetings and settings.
