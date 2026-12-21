// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! White and pink noise, made here (no file): a xorshift generator, and Paul Kellet's filter
//! for pink. Both at about [`RMS`] (the level the recordings were brought to), deterministic
//! from their seed.

use super::mix::Source;

/// The noises' level: -26 dBFS RMS, as the recordings in `sounds/ambient`.
pub const RMS: f32 = 0.0501;

/// xorshift32: four instructions a sample, period 2^32 - 1.
#[derive(Debug, Clone)]
pub struct XorShift(u32);

impl XorShift {
    pub fn new(seed: u32) -> XorShift {
        XorShift(if seed == 0 { 0x9e37_79b9 } else { seed })
    }

    /// Uniform in [-1, 1).
    pub fn next_sample(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as i32) as f32 / 2_147_483_648.0
    }
}

/// White noise: uniform samples (RMS of a uniform in [-a, a) is a/sqrt 3).
pub struct White {
    rng: XorShift,
    amp: f32,
}

impl White {
    pub fn new(seed: u32) -> White {
        White {
            rng: XorShift::new(seed),
            amp: RMS * 3f32.sqrt(),
        }
    }
}

impl Source for White {
    fn fill(&mut self, out: &mut [f32]) {
        for s in out {
            *s = self.rng.next_sample() * self.amp;
        }
    }
}

/// Pink noise: Paul Kellet's "refined" filter of white noise (-3 dB per octave within
/// ±0.05 dB from 9 Hz up, at 44.1-48 kHz).
pub struct Pink {
    rng: XorShift,
    b: [f32; 7],
}

/// Kellet's filter on uniform [-1, 1) input has an RMS of 1.757 (measured): scaled to [`RMS`].
const PINK_SCALE: f32 = RMS / 1.757;

impl Pink {
    pub fn new(seed: u32) -> Pink {
        let mut p = Pink {
            rng: XorShift::new(seed),
            b: [0.0; 7],
        };
        // The slowest pole needs a few thousand samples to settle: none of them is heard.
        let mut warm = [0.0f32; 4096];
        p.fill(&mut warm);
        p
    }
}

impl Source for Pink {
    fn fill(&mut self, out: &mut [f32]) {
        let b = &mut self.b;
        for s in out {
            let w = self.rng.next_sample();
            b[0] = 0.99886 * b[0] + w * 0.055_517_9;
            b[1] = 0.99332 * b[1] + w * 0.075_075_9;
            b[2] = 0.96900 * b[2] + w * 0.153_852;
            b[3] = 0.86650 * b[3] + w * 0.310_485_6;
            b[4] = 0.55000 * b[4] + w * 0.532_952_2;
            b[5] = -0.7616 * b[5] - w * 0.016_898;
            let pink = b[0] + b[1] + b[2] + b[3] + b[4] + b[5] + b[6] + w * 0.5362;
            b[6] = w * 0.115_926;
            *s = pink * PINK_SCALE;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn db(x: f32) -> f32 {
        20.0 * x.log10()
    }

    /// Mean power at `f` Hz over 64 blocks of 4096 samples (Goertzel, Hann window), averaged
    /// over the bins f-2..f+2: a smooth estimate of the spectrum's density there.
    fn power_at(x: &[f32], rate: f32, f: f32) -> f32 {
        let n = 4096;
        let mut total = 0.0f64;
        let mut count = 0;
        for block in x.chunks_exact(n).take(64) {
            let bin0 = (f / rate * n as f32).round() as i32;
            for bin in bin0 - 2..=bin0 + 2 {
                let w = 2.0 * std::f64::consts::PI * bin as f64 / n as f64;
                let c = 2.0 * w.cos();
                let (mut s1, mut s2) = (0.0f64, 0.0f64);
                for (i, &v) in block.iter().enumerate() {
                    let hann = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos();
                    let s = v as f64 * hann + c * s1 - s2;
                    s2 = s1;
                    s1 = s;
                }
                total += s1 * s1 + s2 * s2 - c * s1 * s2;
                count += 1;
            }
        }
        (total / count as f64) as f32
    }

    #[test]
    fn white_noise_is_at_its_level_and_flat() {
        let mut w = White::new(1);
        let mut x = vec![0.0; 48_000 * 6];
        w.fill(&mut x);
        assert!((db(rms(&x)) - db(RMS)).abs() < 0.3, "{} dB", db(rms(&x)));
        assert!(x.iter().all(|s| s.abs() <= RMS * 3f32.sqrt()));
        let low = power_at(&x, 48_000.0, 500.0);
        let high = power_at(&x, 48_000.0, 8_000.0);
        let tilt = 10.0 * (high / low).log10() / 4.0;
        assert!(tilt.abs() < 0.5, "white: {tilt} dB per octave");
    }

    /// Pink: -3 dB per octave between 250 Hz and 8 kHz (five octaves), at the same level.
    #[test]
    fn pink_noise_falls_three_db_an_octave() {
        let mut p = Pink::new(7);
        let mut x = vec![0.0; 48_000 * 6];
        p.fill(&mut x);
        assert!((db(rms(&x)) - db(RMS)).abs() < 1.0, "{} dB", db(rms(&x)));
        let f = [250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0];
        let p: Vec<f32> = f.iter().map(|&f| power_at(&x, 48_000.0, f)).collect();
        let tilt = 10.0 * (p[5] / p[0]).log10() / 5.0;
        assert!(
            (-3.6..-2.4).contains(&tilt),
            "pink: {tilt} dB per octave, {p:?}"
        );
        for w in p.windows(2) {
            let step = 10.0 * (w[1] / w[0]).log10();
            assert!((-4.5..-1.5).contains(&step), "an octave: {step} dB, {p:?}");
        }
    }

    #[test]
    fn the_same_seed_makes_the_same_noise() {
        let (mut a, mut b) = (Pink::new(3), Pink::new(3));
        let (mut x, mut y) = (vec![0.0; 1000], vec![0.0; 1000]);
        a.fill(&mut x);
        b.fill(&mut y);
        assert_eq!(x, y);
        assert_ne!(XorShift::new(0).next_sample(), 0.0, "seed 0 is not stuck");
    }
}
