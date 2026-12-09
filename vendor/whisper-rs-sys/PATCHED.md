# Patched whisper-rs-sys 0.15.0

A copy of [whisper-rs-sys](https://crates.io/crates/whisper-rs-sys), which bundles whisper.cpp. Tiro uses it
through `[patch.crates-io]` in the workspace `Cargo.toml`.

With DTW token timestamps on, whisper.cpp runs a width-7 median filter over each decode window's audio positions,
and asserts that there are more than 7 of them. A window of 14 mel frames or fewer (0.14 s or less) that still
decodes text fails that assertion. The failed assertion calls `abort()` and kills Tiro mid-Meeting. This can
happen at the end of any Chunk longer than 30 s (ticket 47).

The patch is in `whisper.cpp/src/whisper.cpp`; search for "tiro patch". It makes
`whisper_exp_compute_token_level_timestamps_dtw` skip such windows. Their tokens keep `t_dtw = -1`, and Tiro then
uses whisper's own `t0` for them.

When whisper-rs moves to a newer whisper-rs-sys, copy the new version here, apply the same change and update the
version in this file. Drop the patch if upstream whisper.cpp guards the median filter itself. The ignored test
`a_chunk_ending_in_a_sliver_of_a_window_is_transcribed_instead_of_aborting` in
`crates/core/tests/local_transcriber.rs` shows whether it's still needed.
