// Live spectrum of whatever the default output plays, in Wallpaper Engine's layout:
// 64 bands for the left channel followed by 64 for the right, low to high, about 0 to 1.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError};
use std::time::Duration;

const RATE: usize = 44100;
const FPS: usize = 30;
const WINDOW: usize = 4096;
const BANDS: usize = 64;
const LOW_HZ: f32 = 40.0;
const HIGH_HZ: f32 = 16000.0;
const FLOOR_DB: f32 = 70.0;
const DECAY: f32 = 0.8;

type Chunk = Vec<[f32; 2]>;

struct Recorder {
    child: Child,
    chunks: Receiver<Chunk>,
}

impl Recorder {
    fn start() -> Result<Recorder, String> {
        // Plasma shows its microphone indicator for recordings that are not marked virtual.
        let mut child = Command::new("parec")
            .args(["--device=@DEFAULT_MONITOR@", "--property=node.virtual=true", "--latency-msec=20", "--format=s16le"])
            .arg(format!("--rate={RATE}"))
            .arg("--channels=2")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("parec: {e}"))?;
        let mut out = child.stdout.take().ok_or("parec has no output")?;
        let (tx, chunks) = sync_channel(4);
        std::thread::spawn(move || {
            let mut bytes = vec![0u8; RATE / FPS * 4];
            while out.read_exact(&mut bytes).is_ok() {
                let sample = |b: &[u8]| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0;
                let chunk = bytes.chunks_exact(4).map(|f| [sample(&f[..2]), sample(&f[2..])]).collect();
                if tx.send(chunk).is_err() {
                    break;
                }
            }
        });
        Ok(Recorder { child, chunks })
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Calls `send` with 128 little-endian floats per frame until it fails.
pub fn stream(mut send: impl FnMut(&[u8]) -> Result<(), String>) -> Result<(), String> {
    let recorder = Recorder::start()?;
    let mut history = vec![[0f32; 2]; WINDOW];
    let mut levels = [0f32; BANDS * 2];
    loop {
        match recorder.chunks.recv_timeout(Duration::from_secs(1)) {
            Ok(chunk) => {
                history.drain(..chunk.len());
                history.extend(chunk);
                for (channel, out) in levels.chunks_exact_mut(BANDS).enumerate() {
                    let samples: Vec<f32> = history.iter().map(|s| s[channel]).collect();
                    for (level, new) in out.iter_mut().zip(bands(&samples)) {
                        *level = new.max(*level * DECAY);
                    }
                }
            }
            // A suspended output delivers nothing. Sending silence also notices closed clients.
            Err(RecvTimeoutError::Timeout) => levels.fill(0.0),
            Err(RecvTimeoutError::Disconnected) => return Err("audio capture ended".into()),
        }
        let bytes: Vec<u8> = levels.iter().flat_map(|v| v.to_le_bytes()).collect();
        send(&bytes)?;
    }
}

fn bands(samples: &[f32]) -> Vec<f32> {
    let n = samples.len();
    let mut re: Vec<f32> = samples
        .iter()
        .enumerate()
        .map(|(i, s)| s * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()))
        .collect();
    let mut im = vec![0f32; n];
    fft(&mut re, &mut im);
    // The Hann window halves the amplitude, and half of it sits in the mirrored bins.
    let amplitude = |bin: usize| (re[bin].hypot(im[bin])) * 4.0 / n as f32;
    let edge = |i: usize| LOW_HZ * (HIGH_HZ / LOW_HZ).powf(i as f32 / BANDS as f32) * n as f32 / RATE as f32;
    (0..BANDS)
        .map(|i| {
            let (from, to) = (edge(i), edge(i + 1));
            let peak = if to - from < 1.0 {
                let mid = (from + to) / 2.0;
                let (bin, t) = (mid as usize, mid.fract());
                amplitude(bin) * (1.0 - t) + amplitude(bin + 1) * t
            } else {
                (from as usize..=to as usize).map(amplitude).fold(0.0, f32::max)
            };
            let db = 20.0 * peak.max(1e-9).log10();
            ((db + FLOOR_DB) / FLOOR_DB).clamp(0.0, 1.0).powi(2)
        })
        .collect()
}

/// In-place radix-2 FFT; the length must be a power of two.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let half = len / 2;
        for k in 0..half {
            let (s, c) = (-std::f32::consts::TAU * k as f32 / len as f32).sin_cos();
            for a in (k..n).step_by(len) {
                let b = a + half;
                let (tr, ti) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tone_lands_in_its_band() {
        let hz = 1000.0;
        let tone: Vec<f32> =
            (0..WINDOW).map(|i| 0.5 * (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin()).collect();
        let levels = bands(&tone);
        let loudest = (0..BANDS).max_by(|a, b| levels[*a].total_cmp(&levels[*b])).unwrap();
        let expected = ((hz / LOW_HZ).ln() / (HIGH_HZ / LOW_HZ).ln() * BANDS as f32) as usize;
        assert!(loudest.abs_diff(expected) <= 1, "{loudest} vs {expected}");
        assert!((0.5..=1.0).contains(&levels[loudest]));
        assert!(levels[5] < 0.05);
    }
}
