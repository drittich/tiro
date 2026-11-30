//! Reading a Chunk back from disk for whisper.cpp.

use std::fs::File;
use std::io::{self, BufReader};
use std::path::Path;

use ogg::reading::PacketReader;

/// The rate whisper.cpp takes, and the rate Chunks are captured and encoded at.
pub const WHISPER_RATE: u32 = 16_000;
/// Ogg Opus granule positions and the pre-skip always count 48 kHz samples (RFC 7845).
const GRANULE_RATE: u64 = 48_000;
/// The longest Opus packet: 120 ms.
const MAX_PACKET_SAMPLES: usize = WHISPER_RATE as usize * 120 / 1000;

/// Decodes an Ogg Opus file (as `encoder::write_ogg_opus` writes Chunks) to mono samples in -1..1 at 16 kHz,
/// without the encoder's pre-skip or end padding.
pub fn read_ogg_opus(path: &Path) -> io::Result<Vec<f32>> {
    let invalid = |message: String| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {message}", path.display()));
    let mut reader = PacketReader::new(BufReader::new(File::open(path)?));
    let head = reader.read_packet().map_err(|e| invalid(e.to_string()))?.ok_or_else(|| invalid("empty file".into()))?;
    if head.data.len() < 19 || !head.data.starts_with(b"OpusHead") {
        return Err(invalid("not an Ogg Opus file".into()));
    }
    let scale = GRANULE_RATE / WHISPER_RATE as u64;
    let pre_skip = u16::from_le_bytes([head.data[10], head.data[11]]) as u64;

    let mut decoder = opus::Decoder::new(WHISPER_RATE, opus::Channels::Mono).map_err(|e| invalid(e.to_string()))?;
    let mut samples = Vec::new();
    let mut buffer = vec![0f32; MAX_PACKET_SAMPLES];
    let mut final_granule = None;
    let mut packets = 0;
    while let Some(packet) = reader.read_packet().map_err(|e| invalid(e.to_string()))? {
        packets += 1;
        // The second packet is OpusTags.
        if packets == 1 {
            continue;
        }
        let n = decoder.decode_float(&packet.data, &mut buffer, false).map_err(|e| invalid(e.to_string()))?;
        samples.extend_from_slice(&buffer[..n]);
        final_granule = Some(packet.absgp_page());
    }
    let skip = ((pre_skip / scale) as usize).min(samples.len());
    samples.drain(..skip);
    if let Some(granule) = final_granule {
        samples.truncate((granule.saturating_sub(pre_skip) / scale) as usize);
    }
    Ok(samples)
}
