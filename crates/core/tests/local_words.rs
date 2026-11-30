use tiro_core::local::words::{words_from_tokens, Token};
use tiro_core::transcript::Word;

/// A token as whisper.cpp reports it: `aligned` is its DTW time, `end` its timestamp-heuristic end (seconds).
fn token(text: &str, aligned: f64, end: f64) -> Token {
    Token { text: text.into(), aligned, end }
}

fn texts(words: &[Word]) -> Vec<&str> {
    words.iter().map(|w| w.text.as_str()).collect()
}

#[test]
fn subword_tokens_join_into_words_that_keep_their_punctuation() {
    // From the spike: whisper large-v3-turbo on others-62s.wav.
    let tokens = [
        token(" I", 0.59, 0.30),
        token(" red", 0.77, 0.58),
        token("id", 0.91, 0.77),
        token(" the", 1.07, 1.05),
        token(" layout", 1.43, 1.49),
        token(".", 1.89, 1.89),
        token(" It", 2.05, 1.98),
        token("'s", 2.21, 2.18),
        token(",", 2.25, 2.37),
    ];

    assert_eq!(texts(&words_from_tokens(&tokens, 20.0)), ["I", "redid", "the", "layout.", "It's,"]);
}

#[test]
fn a_word_starts_at_its_aligned_time_and_ends_at_its_end_so_a_pause_between_words_is_kept() {
    // "design." ends at 3.92 s; the next sentence starts at 5.13 s after a pause. whisper's own start for "It" is
    // the segment boundary, 4.21 s, which would hide the pause.
    let tokens = [token(" design", 3.77, 3.92), token(".", 4.33, 4.21), token(" It", 5.13, 4.37), token("'s", 5.23, 4.53)];

    let words = words_from_tokens(&tokens, 20.0);

    assert_eq!(words[0], Word { text: "design.".into(), start: 3.77, end: 4.21 });
    assert_eq!(words[1].start, 5.13);
    assert!(words[1].end >= words[1].start, "{:?}", words[1]);
}

#[test]
fn a_word_ends_no_later_than_the_next_one_starts() {
    let tokens = [token(" picture", 7.01, 7.40), token(" the", 7.21, 7.50)];

    let words = words_from_tokens(&tokens, 20.0);

    assert_eq!(words[0].end, 7.21);
}

#[test]
fn silence_transcribed_as_a_lone_full_stop_gives_no_words() {
    assert_eq!(words_from_tokens(&[token(" .", 0.5, 1.0)], 2.0), []);
}

#[test]
fn times_past_the_end_of_the_chunk_are_brought_back_inside_it() {
    let tokens = [token(" Please", 0.2, 0.5), token(" check", 12.0, 13.0)];

    let words = words_from_tokens(&tokens, 1.0);

    assert_eq!(words[1], Word { text: "check".into(), start: 1.0, end: 1.0 });
}
