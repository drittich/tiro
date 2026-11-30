//! Turning whisper.cpp's tokens into the Transcript's words.

use crate::transcript::Word;

/// A text token of a Chunk's transcription, special tokens left out. Times are seconds from the Chunk's start.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub text: String,
    /// When the token is spoken, by DTW alignment. A good start for a word.
    pub aligned: f64,
    /// Where whisper.cpp's timestamp heuristic ends the token. A good end for a word, but its start times snap
    /// to segment boundaries.
    pub end: f64,
}

/// The words the tokens spell, in a Chunk `duration` seconds long. A token starting with a space starts a word,
/// and punctuation stays on the word before it. A word starts when its first token is aligned and ends where
/// its last token ends, but no later than the next word starts, so the pauses that split Segments survive.
/// Every time falls within the Chunk, and starts never go backwards.
pub fn words_from_tokens(tokens: &[Token], duration: f64) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    for token in tokens {
        let text = token.text.trim();
        if text.is_empty() {
            continue;
        }
        let continues = !token.text.starts_with(' ') || !text.chars().any(char::is_alphanumeric);
        match words.last_mut() {
            Some(word) if continues => {
                word.text.push_str(text);
                word.end = token.end;
            }
            // Punctuation alone, such as the " ." whisper hears in silence, is no word.
            None if !text.chars().any(char::is_alphanumeric) => {}
            previous => {
                let floor = previous.map_or(0.0, |w| w.start);
                let start = token.aligned.clamp(floor, duration.max(floor));
                words.push(Word { text: text.to_owned(), start, end: token.end });
            }
        }
    }
    let starts: Vec<f64> = words.iter().skip(1).map(|w| w.start).chain([duration]).collect();
    for (word, next) in words.iter_mut().zip(starts) {
        word.end = word.end.min(next).min(duration).max(word.start);
    }
    words
}
