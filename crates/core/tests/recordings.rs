//! Kept recordings: which kept Chunk plays a Segment, and from where.

use chrono::DateTime;
use tiro_core::platform::DataFolder;
use tiro_core::recordings::SegmentAudio;
use tiro_core::store::{Meeting, MeetingStore};
use tiro_core::transcript::{Segment, Track};

fn segment(track: Track, start: f64) -> Segment {
    Segment { track, start, end: start + 2.0, text: "words".into(), speaker: None }
}

fn audio(file: &str, offset: f64) -> Option<SegmentAudio> {
    Some(SegmentAudio { file: file.into(), offset })
}

/// A Meeting in a temp data folder, with these files kept in its `recordings/`.
fn meeting_with(kept: &[&str]) -> (tempfile::TempDir, MeetingStore, Meeting) {
    let dir = tempfile::tempdir().unwrap();
    let store = DataFolder::new(dir.path().to_owned()).open_store().unwrap();
    let meeting = store.create("In person", DateTime::parse_from_rfc3339("2026-12-03T10:00:00-05:00").unwrap()).unwrap();
    for name in kept {
        let recordings = meeting.dir.join("recordings");
        std::fs::create_dir_all(&recordings).unwrap();
        std::fs::write(recordings.join(name), b"OggS").unwrap();
    }
    (dir, store, meeting)
}

#[test]
fn a_segment_plays_from_its_offset_in_the_kept_chunk_that_covers_it() {
    let (_dir, store, meeting) = meeting_with(&["room-0-0-30000.ogg", "room-1-28000-58000.ogg"]);
    let shown = [segment(Track::Room, 4.5), segment(Track::Room, 40.25)];

    let found = store.segment_audio(&meeting.id, &shown).unwrap();

    assert_eq!(found, vec![audio("room-0-0-30000.ogg", 4.5), audio("room-1-28000-58000.ogg", 12.25)]);
}

#[test]
fn a_segment_in_the_two_second_overlap_plays_from_the_later_chunk_which_has_more_of_it() {
    let (_dir, store, meeting) = meeting_with(&["room-0-0-30000.ogg", "room-1-28000-58000.ogg"]);
    let shown = [segment(Track::Room, 27.5), segment(Track::Room, 29.0)];

    let found = store.segment_audio(&meeting.id, &shown).unwrap();

    assert_eq!(found, vec![audio("room-0-0-30000.ogg", 27.5), audio("room-1-28000-58000.ogg", 1.0)]);
}

#[test]
fn a_segment_with_no_kept_audio_has_none() {
    // The second Chunk was transcribed before "keep recordings" was on, so only the first and third are kept.
    let (_dir, store, meeting) = meeting_with(&["room-0-0-30000.ogg", "room-2-56000-86000.ogg"]);
    let shown = [segment(Track::Room, 40.0), segment(Track::You, 5.0), segment(Track::Room, 60.0)];

    let found = store.segment_audio(&meeting.id, &shown).unwrap();

    assert_eq!(found, vec![None, None, audio("room-2-56000-86000.ogg", 4.0)]);
}

#[test]
fn a_meeting_without_kept_recordings_has_no_audio_for_any_segment() {
    let (_dir, store, meeting) = meeting_with(&[]);
    let shown = [segment(Track::You, 1.0), segment(Track::Others, 3.0)];

    assert_eq!(store.segment_audio(&meeting.id, &shown).unwrap(), vec![None, None]);
}

#[test]
fn only_a_kept_recording_of_the_meeting_is_read() {
    let (_dir, store, meeting) = meeting_with(&["room-0-0-30000.ogg"]);
    std::fs::write(meeting.dir.join("recordings").join("notes.txt"), b"not audio").unwrap();

    assert_eq!(store.recording(&meeting.id, "room-0-0-30000.ogg").unwrap().unwrap(), b"OggS");
    assert_eq!(store.recording(&meeting.id, "notes.txt").unwrap(), None);
    assert_eq!(store.recording(&meeting.id, "../meta.json").unwrap(), None);
    assert!(store.recording("../elsewhere", "room-0-0-30000.ogg").is_err());
}
