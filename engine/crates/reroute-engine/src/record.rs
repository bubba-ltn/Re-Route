//! Recording: copy what an output plays (or a channel produces) into a 24-bit stereo WAV file.
//!
//! The mixer thread only pushes samples into a ring (never touches the disk); a writer thread drains the ring.
//! If the disk can't keep up the ring fills and blocks are dropped and counted, rather than stalling audio.

use crate::ring::{push_slice, RingStats};
use rtrb::{Consumer, Producer, RingBuffer};
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const RATE: u32 = 48_000;
const CHANNELS: u16 = 2;
const BYTES: u16 = 3; // 24-bit
const RING_SECS: usize = 10;

/// The mixer-thread side of a recording.
pub struct RecTap { pub prod: Producer<f32>, pub stats: Arc<RingStats> }

impl RecTap {
    #[inline]
    pub fn push(&mut self, block: &[f32]) { push_slice(&mut self.prod, block, &self.stats); }
}

/// What a finished recording produced.
#[derive(Debug, Clone)]
pub struct RecSummary { pub path: PathBuf, pub frames: u64, pub dropped_blocks: u32 }

/// A running recording.
pub struct Recording {
    pub path: PathBuf,
    started: Instant,
    stop: Arc<AtomicBool>,
    frames: Arc<AtomicU64>,
    stats: Arc<RingStats>,
    join: Option<JoinHandle<Result<(), String>>>,
}

fn header(data_bytes: u32) -> [u8; 44] {
    let mut h = [0u8; 44];
    let byte_rate = RATE * CHANNELS as u32 * BYTES as u32;
    let align = CHANNELS * BYTES;
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(36 + data_bytes).to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes()); // PCM
    h[22..24].copy_from_slice(&CHANNELS.to_le_bytes());
    h[24..28].copy_from_slice(&RATE.to_le_bytes());
    h[28..32].copy_from_slice(&byte_rate.to_le_bytes());
    h[32..34].copy_from_slice(&align.to_le_bytes());
    h[34..36].copy_from_slice(&(BYTES * 8).to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data_bytes.to_le_bytes());
    h
}

fn writer(mut cons: Consumer<f32>, path: PathBuf, stop: Arc<AtomicBool>, frames: Arc<AtomicU64>, mut out: BufWriter<File>) -> Result<(), String> {
    let e = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut bytes: Vec<u8> = Vec::with_capacity(48_000 * 6);
    let mut data_bytes: u64 = 0;
    let mut patched = Instant::now();
    loop {
        // Keep the header's sizes current, so a file is still playable if the process is killed or power is lost.
        if patched.elapsed() >= Duration::from_secs(1) {
            patch_header(&mut out, data_bytes).map_err(e)?;
            patched = Instant::now();
        }
        let stopping = stop.load(Ordering::Acquire);
        let n = cons.slots();
        if n > 0 {
            let n = n - n % 2; // whole stereo frames only
            if let Ok(chunk) = cons.read_chunk(n) {
                bytes.clear();
                let (a, b) = chunk.as_slices();
                for &x in a.iter().chain(b.iter()) {
                    let v = (x.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
                    bytes.extend_from_slice(&v.to_le_bytes()[..3]);
                }
                chunk.commit_all();
                out.write_all(&bytes).map_err(e)?;
                data_bytes += bytes.len() as u64;
                frames.store(data_bytes / (CHANNELS as u64 * BYTES as u64), Ordering::Relaxed);
            }
        } else if stopping {
            break;
        } else {
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    patch_header(&mut out, data_bytes).map_err(e)?;
    out.get_mut().sync_all().map_err(e)
}

/// Write the sizes into the header (WAV stores 32-bit sizes: ~6 hours at this format; clamp rather than wrap),
/// leaving the file positioned at its end.
fn patch_header(out: &mut BufWriter<File>, data_bytes: u64) -> std::io::Result<()> {
    let size = data_bytes.min(u32::MAX as u64 - 64) as u32;
    out.flush()?;
    let f = out.get_mut();
    f.seek(SeekFrom::Start(0))?;
    f.write_all(&header(size))?;
    f.seek(SeekFrom::End(0))?;
    Ok(())
}

/// Create the file and start the writer thread. Give the returned tap to the mixer.
pub fn start(path: PathBuf) -> Result<(RecTap, Recording), String> {
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?; }
    let file = File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out = BufWriter::with_capacity(1 << 20, file);
    out.write_all(&header(0)).map_err(|e| format!("{}: {e}", path.display()))?;
    let (prod, cons) = RingBuffer::<f32>::new(RATE as usize * CHANNELS as usize * RING_SECS);
    let stats = Arc::new(RingStats::default());
    let stop = Arc::new(AtomicBool::new(false));
    let frames = Arc::new(AtomicU64::new(0));
    let (p2, s2, f2) = (path.clone(), stop.clone(), frames.clone());
    let join = std::thread::Builder::new().name("recorder".into()).spawn(move || writer(cons, p2, s2, f2, out)).map_err(|e| e.to_string())?;
    Ok((RecTap { prod, stats: stats.clone() }, Recording { path, started: Instant::now(), stop, frames, stats, join: Some(join) }))
}

impl Recording {
    pub fn seconds(&self) -> f64 { self.started.elapsed().as_secs_f64() }
    pub fn dropped_blocks(&self) -> u32 { self.stats.drops.load(Ordering::Relaxed) }
    /// Stop writing and finish the file. The tap must already be detached from the mixer.
    pub fn finish(mut self) -> Result<RecSummary, String> {
        self.stop.store(true, Ordering::Release);
        let r = self.join.take().map(|j| j.join().unwrap_or_else(|_| Err("recorder thread panicked".into()))).unwrap_or(Ok(()));
        r?;
        Ok(RecSummary { path: self.path.clone(), frames: self.frames.load(Ordering::Relaxed), dropped_blocks: self.dropped_blocks() })
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(j) = self.join.take() { let _ = j.join(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_valid_24_bit_wav_with_the_right_length_and_samples() {
        let path = std::env::temp_dir().join(format!("rr-rec-test-{}.wav", std::process::id()));
        let (mut tap, rec) = start(path.clone()).unwrap();
        let block: Vec<f32> = (0..240).flat_map(|i| { let v = 0.5 * (i as f32 / 240.0 * std::f32::consts::TAU).sin(); [v, -v] }).collect();
        for _ in 0..200 { tap.push(&block); std::thread::sleep(Duration::from_millis(1)); } // 200 blocks = 1 s
        std::thread::sleep(Duration::from_millis(50));
        let sum = rec.finish().unwrap();
        assert_eq!(sum.frames, 48_000);
        assert_eq!(sum.dropped_blocks, 0);
        let b = std::fs::read(&path).unwrap();
        assert_eq!(&b[0..4], b"RIFF");
        assert_eq!(&b[8..12], b"WAVE");
        assert_eq!(u32::from_le_bytes(b[24..28].try_into().unwrap()), 48_000);
        assert_eq!(u16::from_le_bytes(b[34..36].try_into().unwrap()), 24);
        let data = u32::from_le_bytes(b[40..44].try_into().unwrap()) as usize;
        assert_eq!(data, 48_000 * 2 * 3);
        assert_eq!(b.len(), 44 + data);
        assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize, 36 + data);
        // sample 60 of the block is the +0.5 peak of the sine on the left, -0.5 on the right
        let s = |i: usize| { let o = 44 + i * 3; let v = i32::from_le_bytes([0, b[o], b[o + 1], b[o + 2]]) >> 8; v as f32 / 8_388_608.0 };
        assert!((s(60 * 2) - 0.5).abs() < 1e-3 && (s(60 * 2 + 1) + 0.5).abs() < 1e-3);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_header_is_kept_current_while_recording() {
        let path = std::env::temp_dir().join(format!("rr-rec-live-{}.wav", std::process::id()));
        let (mut tap, rec) = start(path.clone()).unwrap();
        tap.push(&[0.25f32; 480]);
        std::thread::sleep(Duration::from_millis(1300));
        let b = std::fs::read(&path).unwrap(); // not finished: as if the process had been killed here
        assert_eq!(u32::from_le_bytes(b[40..44].try_into().unwrap()), 240 * 2 * 3);
        tap.push(&[0.25f32; 480]);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(rec.finish().unwrap().frames, 480, "appending carries on after a header update");
        assert_eq!(std::fs::read(&path).unwrap().len(), 44 + 480 * 2 * 3);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_stalled_writer_drops_blocks_instead_of_blocking_the_mixer() {
        let path = std::env::temp_dir().join(format!("rr-rec-drop-{}.wav", std::process::id()));
        let (mut tap, rec) = start(path.clone()).unwrap();
        let block = vec![0.1f32; 480];
        let t0 = Instant::now();
        for _ in 0..200_000 { tap.push(&block); } // far more than the ring holds, with no pause
        assert!(t0.elapsed() < Duration::from_secs(5), "pushing never blocks");
        let sum = rec.finish().unwrap();
        assert!(sum.frames > 0);
        let _ = std::fs::remove_file(&path);
    }
}
