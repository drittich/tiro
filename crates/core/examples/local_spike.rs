//! Ticket 46 spike: transcribes a 16 kHz mono WAV with whisper.cpp, whole and as the VAD Chunker's Chunks, and
//! prints the timing and every word with its token times.
//!
//! cargo run --release -p tiro-core --features vulkan --example local_spike -- MODEL WAV [cpu]

use std::time::Instant;

use tiro_core::chunker::{Chunker, VadChunker, VadConfig};
use tiro_core::vad::SileroVad;
use whisper_rs::{DtwMode, DtwModelPreset, DtwParameters, FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (model, wav) = (&args[1], &args[2]);
    let cpu = args.get(3).is_some_and(|a| a == "cpu");
    let preset = if model.contains("turbo") { DtwModelPreset::LargeV3Turbo } else { DtwModelPreset::LargeV3 };
    let samples: Vec<i16> = hound::WavReader::open(wav).unwrap().into_samples::<i16>().map(Result::unwrap).collect();

    let mut params = WhisperContextParameters::default();
    params.use_gpu(!cpu).dtw_parameters(DtwParameters { mode: DtwMode::ModelPreset { model_preset: preset }, ..Default::default() });
    let started = Instant::now();
    let ctx = WhisperContext::new_with_params(model, params).unwrap();
    eprintln!("load {:.2}s", started.elapsed().as_secs_f64());
    let mut state = ctx.create_state().unwrap();

    let run = |state: &mut whisper_rs::WhisperState, pcm: &[i16], label: &str, offset: f64| {
        let audio: Vec<f32> = pcm.iter().map(|&s| s as f32 / 32768.0).collect();
        let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        p.set_language(Some("en"));
        p.set_no_context(true);
        p.set_token_timestamps(true);
        p.set_suppress_nst(true);
        p.set_print_progress(false);
        p.set_print_realtime(false);
        p.set_print_special(false);
        p.set_print_timestamps(false);
        p.set_n_threads(8);
        if std::env::var_os("SHRINK").is_some() {
            // 1500 encoder positions cover 30 s; keep a margin and a floor.
            let ctx = ((pcm.len() as f64 / 16_000.0 * 50.0) as i32 + 128).clamp(384, 1500);
            p.set_audio_ctx(ctx);
        }
        let t = Instant::now();
        state.full(p, &audio).unwrap();
        let secs = t.elapsed().as_secs_f64();
        let dur = pcm.len() as f64 / 16_000.0;
        println!("## {label} {dur:.1}s audio in {secs:.2}s ({:.0}%)", 100.0 * secs / dur);
        for seg in state.as_iter() {
            println!(
                "  seg {:.2}-{:.2} nsp={:.2} {:?}",
                offset + seg.start_timestamp() as f64 / 100.0,
                offset + seg.end_timestamp() as f64 / 100.0,
                seg.no_speech_probability(),
                seg.to_str_lossy().unwrap()
            );
            if std::env::var_os("TOKENS").is_some() {
                for i in 0..seg.n_tokens() {
                    let tok = seg.get_token(i).unwrap();
                    let d = tok.token_data();
                    println!(
                        "    {:>6} {:?} p={:.2} t0={:.2} t1={:.2} dtw={:.2}",
                        d.id,
                        tok.to_str_lossy().unwrap(),
                        d.p,
                        offset + d.t0 as f64 / 100.0,
                        offset + d.t1 as f64 / 100.0,
                        offset + d.t_dtw as f64 / 100.0
                    );
                }
            }
        }
    };

    if let Ok(snippets) = std::env::var("SNIPPETS") {
        for span in snippets.split(',') {
            let (a, b) = span.split_once('-').unwrap();
            let (a, b): (f64, f64) = (a.parse().unwrap(), b.parse().unwrap());
            let pcm = &samples[(a * 16_000.0) as usize..((b * 16_000.0) as usize).min(samples.len())];
            run(&mut state, pcm, &format!("snippet {span}"), a);
        }
        return;
    }
    run(&mut state, &samples, "whole", 0.0);
    let mut chunker = VadChunker::new(SileroVad::new().unwrap(), 16_000, 2.0, VadConfig::default());
    let mut chunks = chunker.push(&samples);
    chunks.extend(chunker.finish());
    for c in chunks {
        run(&mut state, &c.samples, &format!("chunk {} @{:.1}", c.index, c.start), c.start);
    }
}
