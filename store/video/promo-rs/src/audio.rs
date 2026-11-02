//! Synthesised soundtrack: beat, bass, plucks and sound effects. Nothing here
//! comes from a third party, so the video has no music licence to worry about.

use std::f32::consts::PI;

use crate::scenes::{Config, Kind};

pub const SR: usize = 44_100;
const BPM: f64 = 120.0;

struct Rng(u64);

impl Rng {
    fn uniform(&mut self) -> f32 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let v = self.0.wrapping_mul(0x2545_F491_4F6C_DD1D);
        ((v >> 40) as f32) / (1u64 << 24) as f32
    }

    fn gauss(&mut self) -> f32 {
        let (a, b) = (self.uniform().max(1e-7), self.uniform());
        (-2.0 * a.ln()).sqrt() * (2.0 * PI * b).cos()
    }

    fn noise(&mut self, n: usize) -> Vec<f32> {
        (0..n).map(|_| self.gauss()).collect()
    }
}

fn env(i: usize, attack: f32, decay: f32) -> f32 {
    let t = i as f32 / SR as f32;
    (t / attack.max(1e-4)).min(1.0) * (-t / decay).exp()
}

#[derive(Copy, Clone)]
enum Wave {
    Sine,
    Saw,
    Square,
}

fn tone(freq: f32, dur: f32, decay: f32, wave: Wave) -> Vec<f32> {
    (0..(dur * SR as f32) as usize)
        .map(|i| {
            let t = i as f32 / SR as f32;
            let w = match wave {
                Wave::Sine => (2.0 * PI * freq * t).sin(),
                Wave::Saw => 2.0 * ((t * freq) % 1.0) - 1.0,
                Wave::Square => (2.0 * PI * freq * t).sin().signum(),
            };
            w * env(i, 0.003, decay)
        })
        .collect()
}

fn place(buf: &mut [f32], sig: &[f32], at: f64, gain: f32) {
    let start = (at * SR as f64) as usize;
    if start >= buf.len() {
        return;
    }
    for (b, s) in buf[start..].iter_mut().zip(sig) {
        *b += s * gain;
    }
}

fn mix(a: &[f32], b: &[f32], gain_b: f32) -> Vec<f32> {
    (0..a.len().max(b.len())).map(|i| a.get(i).copied().unwrap_or(0.0) + b.get(i).copied().unwrap_or(0.0) * gain_b).collect()
}

/// 16-bit mono PCM for the whole video.
pub fn soundtrack(cfg: &Config) -> Vec<i16> {
    let total = cfg.total();
    let cuts = cfg.cuts();
    let mut buf = vec![0.0_f32; (total * SR as f64) as usize + SR];
    let mut rng = Rng(7);
    let beat = 60.0 / BPM;
    let music_end = total - 1.0;
    let bass_notes = [55.0_f32, 55.0, 65.41, 49.0];

    let (mut k, mut t) = (0_usize, 0.0_f64);
    while t < music_end {
        // kick on every beat
        let n = (0.25 * SR as f32) as usize;
        let kick: Vec<f32> = (0..n)
            .map(|i| {
                let tt = i as f32 / SR as f32;
                (2.0 * PI * (50.0 + 120.0 * (-tt * 30.0).exp()) * tt).sin() * (-tt * 9.0).exp()
            })
            .collect();
        place(&mut buf, &kick, t, 0.9);
        // clap on 2 and 4
        if k % 2 == 1 {
            let n = (0.15 * SR as f32) as usize;
            let clap: Vec<f32> = rng.noise(n).iter().enumerate().map(|(i, x)| x * env(i, 0.001, 0.04)).collect();
            place(&mut buf, &clap, t, 0.35);
        }
        // hats on the off-beat
        let n = (0.05 * SR as f32) as usize;
        let hat: Vec<f32> = rng.noise(n).iter().enumerate().map(|(i, x)| x * env(i, 0.001, 0.012)).collect();
        place(&mut buf, &hat, t + beat / 2.0, 0.18);
        // bass pulse on eighths
        let note = bass_notes[(k / 4) % 4];
        for e in [0.0, beat / 2.0] {
            place(&mut buf, &tone(note, (beat / 2.0) as f32, 0.12, Wave::Saw), t + e, 0.22);
        }
        // pluck arpeggio from the second scene on
        if t >= cuts.get(1).copied().unwrap_or(0.0) {
            let arp = [note * 4.0, note * 5.0, note * 6.0, note * 8.0];
            place(&mut buf, &tone(arp[k % 4], 0.3, 0.09, Wave::Square), t + beat / 4.0, 0.05);
        }
        t += beat;
        k += 1;
    }

    // gentle fade over the end card
    let fade_from = (cuts.last().copied().unwrap_or(total) * SR as f64) as usize;
    let len = buf.len();
    let tail = len.saturating_sub(fade_from).max(1);
    for (j, b) in buf[fade_from.min(len)..].iter_mut().enumerate() {
        *b *= 1.0 - 0.65 * j as f32 / tail as f32;
    }

    // whoosh at every cut
    for c in cuts.iter().skip(1) {
        let n = (0.25 * SR as f32) as usize;
        let noise = rng.noise(n);
        let smooth: Vec<f32> = (0..n)
            .map(|i| {
                let (lo, hi) = (i.saturating_sub(6), (i + 6).min(n));
                noise[lo..hi].iter().sum::<f32>() / 12.0
            })
            .collect();
        let whoosh: Vec<f32> = smooth
            .iter()
            .enumerate()
            .map(|(i, x)| x * (0.5 - 0.5 * (2.0 * PI * i as f32 / (n - 1) as f32).cos()))
            .collect();
        place(&mut buf, &whoosh, c - 0.12, 0.25);
    }

    // per-scene effects
    for (sc, start) in cfg.scene.iter().zip(&cuts) {
        if sc.ticks {
            for i in 0..3 {
                place(&mut buf, &tone(1500.0, 0.08, 0.02, Wave::Sine), start + f64::from(i) * 0.7, 0.35);
            }
        }
        if let Some(at) = sc.ding {
            let ding = mix(&tone(1318.5, 0.5, 0.18, Wave::Sine), &tone(1975.5, 0.5, 0.14, Wave::Sine), 0.6);
            place(&mut buf, &ding, start + at, 0.35);
        }
        if let Some(at) = sc.buzz {
            place(&mut buf, &tone(110.0, 0.45, 0.25, Wave::Square), start + at, 0.25);
        }
        if sc.kind == Kind::End {
            for (i, f) in [1046.5_f32, 1318.5, 1568.0, 2093.0].into_iter().enumerate() {
                place(&mut buf, &tone(f, 0.6, 0.25, Wave::Sine), start + 0.3 + i as f64 * 0.09, 0.22);
            }
        }
    }

    buf.truncate((total * SR as f64) as usize);
    let peak = buf.iter().fold(1e-6_f32, |m, x| m.max(x.abs()));
    buf.iter().map(|x| (x / peak * 0.89 * 32767.0) as i16).collect()
}
