// No console window on Windows release builds; harmless elsewhere.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// The desktop app. The phone doesn't start Tiro from a binary: its activity loads the library, which has its own
/// entry point.
fn main() {
    #[cfg(target_os = "linux")]
    tiro_lib::desktop_main();
}
