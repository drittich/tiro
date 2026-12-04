//! What the phone says about a recording besides its Transcript: paused while the OS silences the microphone, and
//! a warning while free storage is low.

use tiro_core::capture_watch::{CaptureStatus, CaptureWatch, LOW_STORAGE_BYTES};

const PLENTY: u64 = 20_000_000_000;
const MB: u64 = 1_000_000;

#[test]
fn a_silenced_microphone_pauses_the_recording_once_and_resumes_it_once() {
    let mut watch = CaptureWatch::default();

    assert_eq!(watch.silenced(false), None, "nothing to say while recording normally");
    let paused = watch.silenced(true).expect("paused");
    assert!(paused.paused);
    assert_eq!(watch.silenced(true), None, "said once");
    let resumed = watch.silenced(false).expect("resumed");
    assert!(!resumed.paused);
    assert_eq!(watch.silenced(false), None);
}

#[test]
fn low_storage_is_warned_about_once_with_what_is_left() {
    let mut watch = CaptureWatch::default();

    assert_eq!(watch.free_bytes(LOW_STORAGE_BYTES + MB), None);
    let low = watch.free_bytes(300 * MB).expect("warned");
    assert_eq!(
        low.low_storage.as_deref(),
        Some("The phone has only 300 MB of storage left. Free some up, or recording stops when it runs out.")
    );
    assert_eq!(watch.free_bytes(290 * MB), None, "warned once");
}

#[test]
fn the_storage_warning_clears_only_once_space_is_comfortably_free_again() {
    let mut watch = CaptureWatch::default();
    watch.free_bytes(300 * MB).expect("warned");

    assert_eq!(watch.free_bytes(LOW_STORAGE_BYTES + MB), None, "a little freed doesn't flicker the warning");
    let cleared = watch.free_bytes(PLENTY).expect("cleared");
    assert_eq!(cleared, CaptureStatus::default());
}

#[test]
fn pausing_keeps_the_storage_warning_and_a_storage_warning_keeps_the_pause() {
    let mut watch = CaptureWatch::default();
    watch.free_bytes(300 * MB);

    let paused = watch.silenced(true).expect("paused");
    assert!(paused.paused);
    assert!(paused.low_storage.is_some());

    let freed = watch.free_bytes(PLENTY).expect("cleared");
    assert!(freed.paused, "still paused");
    assert!(freed.low_storage.is_none());
}
