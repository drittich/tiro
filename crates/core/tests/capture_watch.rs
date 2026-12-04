//! What the phone says about a recording besides its Transcript: paused while the OS silences the microphone, and
//! a warning while free storage is low.

use tiro_core::capture_watch::{CaptureStatus, CaptureWatch, LOW_STORAGE_BYTES};

const PLENTY: u64 = 20_000_000_000;
const MB: u64 = 1_000_000;

#[test]
fn a_silenced_microphone_pauses_the_recording_once_and_resumes_it_once() {
    let mut watch = CaptureWatch::default();

    assert_eq!(watch.observe(false, PLENTY), None, "nothing to say while recording normally");
    let paused = watch.observe(true, PLENTY).expect("paused");
    assert!(paused.paused);
    assert_eq!(watch.observe(true, PLENTY), None, "said once");
    let resumed = watch.observe(false, PLENTY).expect("resumed");
    assert!(!resumed.paused);
    assert_eq!(watch.observe(false, PLENTY), None);
}

#[test]
fn low_storage_is_warned_about_once_with_what_is_left() {
    let mut watch = CaptureWatch::default();

    assert_eq!(watch.observe(false, LOW_STORAGE_BYTES + MB), None);
    let low = watch.observe(false, 300 * MB).expect("warned");
    assert_eq!(
        low.low_storage.as_deref(),
        Some("The phone has only 300 MB of storage left. Free some up, or recording stops when it runs out.")
    );
    assert_eq!(watch.observe(false, 290 * MB), None, "warned once");
}

#[test]
fn the_storage_warning_clears_only_once_space_is_comfortably_free_again() {
    let mut watch = CaptureWatch::default();
    watch.observe(false, 300 * MB).expect("warned");

    assert_eq!(watch.observe(false, LOW_STORAGE_BYTES + MB), None, "a little freed doesn't flicker the warning");
    let cleared = watch.observe(false, PLENTY).expect("cleared");
    assert_eq!(cleared, CaptureStatus::default());
}

#[test]
fn pausing_keeps_the_storage_warning() {
    let mut watch = CaptureWatch::default();
    watch.observe(false, 300 * MB);

    let paused = watch.observe(true, 300 * MB).expect("paused");

    assert!(paused.paused);
    assert!(paused.low_storage.is_some());
}
