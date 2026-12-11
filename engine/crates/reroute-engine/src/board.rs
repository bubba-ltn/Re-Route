//! Soundboard: decode audio files and play them as overlapping "voices" into a mixer input.

use std::fs::File;
use std::path::Path;
use std::sync::Arc;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

pub const RATE: u32 = 48_000;
pub const MAX_VOICES: usize = 16;

/// Decode any common audio file (wav, mp3, flac, ogg, aac/m4a) to interleaved stereo f32 at 48 kHz.
/// Files longer than `max_secs` are refused (they live in memory while loaded).
pub fn decode_file(path: &Path, max_secs: f64) -> Result<Vec<f32>, String> {
    let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) { hint.with_extension(ext); }
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| format!("can't read {} as audio: {e}", path.display()))?;
    let mut format = probed.format;
    let track = format.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL).ok_or("no audio in that file")?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()).map_err(|e| format!("unsupported audio format: {e}"))?;

    let mut out: Vec<f32> = Vec::new();
    let mut rate = track.codec_params.sample_rate.unwrap_or(RATE);
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(Error::ResetRequired) => break,
            Err(e) => return Err(format!("reading {}: {e}", path.display())),
        };
        if packet.track_id() != track_id { continue; }
        match decoder.decode(&packet) {
            Ok(buf) => {
                let spec = *buf.spec();
                rate = spec.rate;
                let ch = spec.channels.count().max(1);
                let mut sb = SampleBuffer::<f32>::new(buf.capacity() as u64, spec);
                sb.copy_interleaved_ref(buf);
                for frame in sb.samples().chunks_exact(ch) {
                    let (l, r) = if ch == 1 { (frame[0], frame[0]) } else { (frame[0], frame[1]) };
                    out.push(l);
                    out.push(r);
                }
                if out.len() as f64 / 2.0 / rate as f64 > max_secs { return Err(format!("that sound is longer than {} minutes", (max_secs / 60.0).round())); }
            }
            Err(Error::DecodeError(_)) => continue, // a corrupt packet: skip it
            Err(e) => return Err(format!("decoding {}: {e}", path.display())),
        }
    }
    if out.is_empty() { return Err("that file has no audio".into()); }
    Ok(if rate == RATE { out } else { resample(&out, rate) })
}

/// Linear-interpolation resample of interleaved stereo to 48 kHz (fine for sound effects).
fn resample(input: &[f32], from: u32) -> Vec<f32> {
    let frames = input.len() / 2;
    let n_out = (frames as f64 * RATE as f64 / from as f64) as usize;
    let mut out = Vec::with_capacity(n_out * 2);
    for i in 0..n_out {
        let pos = i as f64 * from as f64 / RATE as f64;
        let k = pos as usize;
        let f = (pos - k as f64) as f32;
        let k1 = (k + 1).min(frames - 1);
        for c in 0..2 { out.push(input[k * 2 + c] * (1.0 - f) + input[k1 * 2 + c] * f); }
    }
    out
}

struct Voice { id: u32, data: Arc<Vec<f32>>, pos: usize, gain: f32, looped: bool }

/// The sounds playing right now. Rendered by the mixer thread, one block at a time.
#[derive(Default)]
pub struct Board { voices: Vec<Voice> }

impl Board {
    pub fn new() -> Self { Self { voices: Vec::with_capacity(MAX_VOICES) } }

    /// Start a sound. If too many are playing, the oldest is cut off.
    pub fn play(&mut self, id: u32, data: Arc<Vec<f32>>, gain: f32, looped: bool) {
        if self.voices.len() >= MAX_VOICES { self.voices.remove(0); }
        self.voices.push(Voice { id, data, pos: 0, gain, looped });
    }
    pub fn stop(&mut self, id: u32) { self.voices.retain(|v| v.id != id); }
    pub fn stop_all(&mut self) { self.voices.clear(); }
    pub fn playing(&self) -> Vec<u32> { self.voices.iter().map(|v| v.id).collect() }

    /// Mix every voice into `out` (interleaved stereo; it is overwritten). Finished voices are dropped.
    pub fn render(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        self.voices.retain_mut(|v| {
            let len = v.data.len();
            if len == 0 { return false; }
            let mut o = 0;
            while o < out.len() {
                if v.pos >= len { if v.looped { v.pos = 0; } else { return false; } }
                let n = (len - v.pos).min(out.len() - o);
                for (d, s) in out[o..o + n].iter_mut().zip(&v.data[v.pos..v.pos + n]) { *d += *s * v.gain; }
                v.pos += n;
                o += n;
            }
            if !v.looped && v.pos >= len { return false; }
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav16(path: &Path, rate: u32, channels: u16, frames: usize, f: impl Fn(usize) -> i16) {
        let data_len = frames * channels as usize * 2;
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF"); b.extend_from_slice(&((36 + data_len) as u32).to_le_bytes()); b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes()); b.extend_from_slice(&1u16.to_le_bytes()); b.extend_from_slice(&channels.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes()); b.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
        b.extend_from_slice(&(channels * 2).to_le_bytes()); b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data"); b.extend_from_slice(&(data_len as u32).to_le_bytes());
        for i in 0..frames { for _ in 0..channels { b.extend_from_slice(&f(i).to_le_bytes()); } }
        std::fs::write(path, b).unwrap();
    }
    fn tmp(name: &str) -> std::path::PathBuf { std::env::temp_dir().join(format!("rr-board-{}-{name}", std::process::id())) }

    #[test]
    fn decodes_stereo_wav_exactly() {
        let p = tmp("st.wav");
        wav16(&p, 48_000, 2, 1000, |i| (i as i16) * 10);
        let d = decode_file(&p, 60.0).unwrap();
        assert_eq!(d.len(), 2000);
        assert!((d[20] - 10.0 * 10.0 / 32768.0).abs() < 1e-6, "{}", d[20]);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn mono_is_made_stereo_and_other_rates_are_converted_to_48k() {
        let p = tmp("mono.wav");
        wav16(&p, 24_000, 1, 2400, |_| 16384); // 0.1 s of a constant 0.5 at 24 kHz
        let d = decode_file(&p, 60.0).unwrap();
        assert!((d.len() as i64 - 9600).abs() <= 4, "0.1 s at 48 kHz stereo, got {}", d.len());
        assert!(d.chunks_exact(2).all(|f| f[0] == f[1]), "both channels equal");
        assert!(d[100..4000].iter().all(|x| (x - 0.5).abs() < 1e-3), "level kept through resampling");
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn long_and_unreadable_files_are_refused_with_a_message() {
        let p = tmp("long.wav");
        wav16(&p, 48_000, 2, 48_000 * 3, |_| 100);
        assert!(decode_file(&p, 2.0).unwrap_err().contains("longer than"));
        let _ = std::fs::remove_file(&p);
        let junk = tmp("junk.mp3");
        std::fs::write(&junk, b"this is not audio at all").unwrap();
        assert!(decode_file(&junk, 60.0).is_err());
        let _ = std::fs::remove_file(&junk);
        assert!(decode_file(&tmp("missing.wav"), 60.0).is_err());
    }

    #[test]
    fn voices_overlap_loop_stop_and_finish() {
        let mut b = Board::new();
        let one = Arc::new(vec![0.25f32; 8]); // 4 frames
        let mut out = vec![0.0f32; 16];
        b.play(1, one.clone(), 1.0, false);
        b.play(2, one.clone(), 2.0, false);
        b.render(&mut out);
        assert!((out[0] - 0.75).abs() < 1e-6, "two voices add: 0.25 + 0.5");
        assert_eq!(out[8], 0.0, "both ended after 4 frames");
        assert!(b.playing().is_empty());
        b.play(3, one.clone(), 1.0, true);
        b.render(&mut out);
        assert!(out.iter().all(|x| (x - 0.25).abs() < 1e-6), "a looping voice fills the block");
        assert_eq!(b.playing(), vec![3]);
        b.stop(3);
        b.render(&mut out);
        assert!(out.iter().all(|x| *x == 0.0));
        for i in 0..40 { b.play(i, one.clone(), 1.0, true); }
        assert_eq!(b.playing().len(), MAX_VOICES, "the oldest are cut off");
    }
}
