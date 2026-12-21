// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The sounds' own sum: every sound on is a [`Source`] (an endless mono signal at
//! [`super::RATE`]) with a gain that moves to its target over [`super::FADE`], all of it
//! under a master gain (the sleep timer's fade). Pure: the sounds' thread renders it into the
//! one mixer stream the sounds have.

use super::FADE;

/// An endless mono signal at the sounds' rate.
pub trait Source: Send {
    /// Fills all of `out` (a source never ends: silence if it cannot play).
    fn fill(&mut self, out: &mut [f32]);
    /// It cannot play any more (a recording that broke while playing): only silence comes.
    fn failed(&self) -> bool {
        false
    }
}

struct Voice {
    key: &'static str,
    src: Box<dyn Source>,
    gain: f32,
    target: f32,
    /// Asked for by the last [`Mix::set`] (on, if at level 0): kept open, not opened again.
    wanted: bool,
}

pub struct Mix {
    voices: Vec<Voice>,
    master: f32,
    master_target: f32,
    /// The most a gain moves in one sample: 0 to 1 in [`FADE`].
    step: f32,
    tmp: Vec<f32>,
    /// The master's ramp over the period being rendered.
    ramp: Vec<f32>,
    /// Sounds whose source failed while playing, not yet taken.
    failed: Vec<&'static str>,
}

impl Mix {
    pub fn new(rate: u32) -> Mix {
        Mix {
            voices: Vec::new(),
            master: 1.0,
            master_target: 1.0,
            step: 1.0 / (FADE.as_secs_f32() * rate as f32).max(1.0),
            tmp: Vec::new(),
            ramp: Vec::new(),
            failed: Vec::new(),
        }
    }

    /// What should sound and how loud (a sound not in `targets` fades out and goes); a sound new
    /// to the mix is opened with `open` and fades in from silence. Returns the sounds that
    /// could not be opened.
    pub fn set(
        &mut self,
        targets: &[(&'static str, f32)],
        master: f32,
        open: &mut dyn FnMut(&'static str) -> Option<Box<dyn Source>>,
    ) -> Vec<&'static str> {
        let mut failed = Vec::new();
        for v in &mut self.voices {
            let t = targets.iter().find(|(k, _)| *k == v.key);
            v.wanted = t.is_some();
            v.target = t.map_or(0.0, |(_, g)| g.clamp(0.0, 1.0));
        }
        if targets.is_empty() {
            // Nothing asked for: the voices fade out and the master goes down with them. Raising
            // it now (the sleep timer ends with the master near 0 and no target) would swell
            // them up again on their way out.
            self.master_target = 0.0;
            return failed;
        }
        if self.voices.is_empty() {
            // Nothing sounds: the new voices start from silence anyway, no master to ramp.
            self.master = master.clamp(0.0, 1.0);
        }
        for &(key, g) in targets {
            if self.voices.iter().any(|v| v.key == key) {
                continue;
            }
            match open(key) {
                Some(src) => self.voices.push(Voice {
                    key,
                    src,
                    gain: 0.0,
                    target: g.clamp(0.0, 1.0),
                    wanted: true,
                }),
                None => failed.push(key),
            }
        }
        self.master_target = master.clamp(0.0, 1.0);
        failed
    }

    /// The sounds whose source failed while playing since last asked (gone from the mix).
    pub fn take_failed(&mut self) -> Vec<&'static str> {
        std::mem::take(&mut self.failed)
    }

    /// No sound in the mix (every one faded out).
    pub fn idle(&self) -> bool {
        self.voices.is_empty()
    }

    /// The sounds in the mix, fading out ones included.
    #[cfg(test)]
    pub fn keys(&self) -> Vec<&'static str> {
        self.voices.iter().map(|v| v.key).collect()
    }

    /// The next `out.len()` samples of the sum (not clipped: the caller saturates).
    pub fn render(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        let n = out.len();
        self.tmp.resize(n, 0.0);
        // The master's ramp, sample by sample, shared by every voice.
        self.ramp.clear();
        for _ in 0..n {
            self.master = toward(self.master, self.master_target, self.step);
            self.ramp.push(self.master);
        }
        for v in &mut self.voices {
            if v.gain == 0.0 && v.target == 0.0 {
                continue;
            }
            v.src.fill(&mut self.tmp);
            for ((o, &s), &m) in out.iter_mut().zip(&self.tmp).zip(&self.ramp) {
                v.gain = toward(v.gain, v.target, self.step);
                *o += s * v.gain * m;
            }
        }
        // A source that broke leaves the mix and is told ([`Mix::take_failed`]).
        for v in self.voices.iter().filter(|v| v.src.failed()) {
            self.failed.push(v.key);
        }
        self.voices.retain(|v| !v.src.failed());
        // A voice on at level 0 stays (silent, not decoded): opening it again for every chunk
        // would read its file twenty times a second.
        self.voices
            .retain(|v| v.gain > 0.0 || v.target > 0.0 || v.wanted);
    }
}

fn toward(from: f32, to: f32, step: f32) -> f32 {
    if from < to {
        (from + step).min(to)
    } else {
        (from - step).max(to)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::sounds::RATE;

    /// A constant signal: what reaches the output is the gain itself.
    pub struct Dc(pub f32);
    impl Source for Dc {
        fn fill(&mut self, out: &mut [f32]) {
            out.fill(self.0);
        }
    }

    fn open_dc(_: &'static str) -> Option<Box<dyn Source>> {
        Some(Box::new(Dc(1.0)))
    }

    fn render(m: &mut Mix, ms: usize) -> Vec<f32> {
        let mut out = vec![0.0; RATE as usize * ms / 1000];
        m.render(&mut out);
        out
    }

    /// A sound starts from silence and reaches its level in the fade, never in a jump; off,
    /// it goes the same way and leaves the mix.
    #[test]
    fn sounds_fade_in_and_out() {
        let mut m = Mix::new(RATE);
        assert!(m.set(&[("rain", 0.5)], 1.0, &mut open_dc).is_empty());
        let x = render(&mut m, 400);
        let max_step = x
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(max_step <= 1.0 / (FADE.as_secs_f32() * RATE as f32) + 1e-6);
        let at = |ms: usize| x[RATE as usize * ms / 1000];
        assert!(at(1) < 0.01, "{}", at(1));
        assert!((at(140) - 140.0 / 300.0).abs() < 0.01, "{}", at(140));
        assert!(
            (at(160) - 0.5).abs() < 1e-6,
            "at its level after 150 ms of 300"
        );
        // A level change is a fade too.
        m.set(&[("rain", 1.0)], 1.0, &mut open_dc);
        let x = render(&mut m, 400);
        assert!((x[0] - 0.5).abs() < 0.01 && (x[x.len() - 1] - 1.0).abs() < 1e-6);
        m.set(&[], 1.0, &mut open_dc);
        assert!(!m.idle(), "fading out");
        let x = render(&mut m, 400);
        assert!(x[0] > 0.99 && x[x.len() - 1] == 0.0);
        assert!(m.idle());
    }

    #[test]
    fn the_master_fades_everything_and_a_failed_open_is_told() {
        let mut m = Mix::new(RATE);
        let mut open =
            |k: &'static str| (k != "missing").then(|| Box::new(Dc(1.0)) as Box<dyn Source>);
        let failed = m.set(
            &[("rain", 0.5), ("wind", 0.25), ("missing", 1.0)],
            1.0,
            &mut open,
        );
        assert_eq!(failed, ["missing"]);
        let x = render(&mut m, 400);
        assert!(
            (x[x.len() - 1] - 0.75).abs() < 1e-5,
            "a sum: {}",
            x[x.len() - 1]
        );
        m.set(&[("rain", 0.5), ("wind", 0.25)], 0.0, &mut open);
        let x = render(&mut m, 400);
        assert_eq!(x[x.len() - 1], 0.0);
        assert_eq!(m.keys(), ["rain", "wind"], "on, under a master at 0");
    }

    /// A sound on at level 0 is opened once and kept, silent; raised, it fades in from there.
    #[test]
    fn a_sound_at_level_zero_is_opened_once() {
        let mut m = Mix::new(RATE);
        let mut opens = 0;
        let mut open = |_: &'static str| {
            opens += 1;
            Some(Box::new(Dc(1.0)) as Box<dyn Source>)
        };
        for _ in 0..20 {
            assert!(m.set(&[("rain", 0.0)], 1.0, &mut open).is_empty());
            let x = render(&mut m, 50);
            assert!(x.iter().all(|&s| s == 0.0));
        }
        assert!(!m.idle(), "on, at 0");
        m.set(&[("rain", 1.0)], 1.0, &mut open);
        let x = render(&mut m, 400);
        assert_eq!(x[x.len() - 1], 1.0);
        drop(open);
        assert_eq!(opens, 1);
        // Off, it goes.
        m.set(&[], 1.0, &mut open_dc);
        render(&mut m, 400);
        assert!(m.idle());
    }

    /// The sleep timer's end, rendered the way the sounds' thread does (expire, gains, set,
    /// render per chunk): the fade reaches silence and silence it stays, no swell after it.
    #[test]
    fn silence_after_the_sleep_timer() {
        use crate::sounds::state::Board;
        use crate::sounds::{CHUNK, Command};
        use std::collections::HashMap;
        use std::time::{Duration, Instant};
        let mut b = Board::new(&[("rain", 100), ("wind", 70)], &[], &HashMap::new());
        let t0 = Instant::now();
        b.apply(&Command::On("rain".into()), t0).unwrap();
        b.apply(&Command::On("wind".into()), t0).unwrap();
        b.apply(&Command::Timer(Some(1)), t0).unwrap();
        let mut m = Mix::new(RATE);
        let end = t0 + Duration::from_secs(60);
        let mut at = end - Duration::from_secs(12);
        let mut before = Vec::new();
        let mut after = Vec::new();
        while at < end + Duration::from_secs(2) {
            b.expire(at);
            let (targets, master) = b.gains(at);
            m.set(&targets, master, &mut open_dc);
            let x = render(&mut m, CHUNK.as_millis() as usize);
            if at < end {
                before.extend(x);
            } else {
                after.extend(x);
            }
            at += CHUNK;
        }
        let full = before[RATE as usize];
        assert!(full > 1.0, "playing before the fade: {full}");
        let last = before[before.len() - 1];
        assert!(last < 0.02, "faded by the end: {last}");
        let loudest = after.iter().fold(0.0f32, |a, &s| a.max(s));
        assert!(
            loudest <= last,
            "no swell after the end: {loudest} > {last}"
        );
        let fade = RATE as usize * FADE.as_millis() as usize / 1000;
        assert!(after[fade..].iter().all(|&s| s == 0.0), "silence after it");
        assert!(m.idle() && !b.any_on());
    }

    /// A source that breaks while playing leaves the mix and is told once; the others play on.
    #[test]
    fn a_source_that_breaks_is_told() {
        struct Breaks(usize);
        impl Source for Breaks {
            fn fill(&mut self, out: &mut [f32]) {
                let n = self.0.min(out.len());
                out[..n].fill(1.0);
                out[n..].fill(0.0);
                self.0 -= n;
            }
            fn failed(&self) -> bool {
                self.0 == 0
            }
        }
        let mut m = Mix::new(RATE);
        let mut open = |k: &'static str| {
            Some(if k == "rain" {
                Box::new(Breaks(RATE as usize)) as Box<dyn Source>
            } else {
                Box::new(Dc(1.0))
            })
        };
        m.set(&[("rain", 1.0), ("wind", 1.0)], 1.0, &mut open);
        render(&mut m, 500);
        assert!(m.take_failed().is_empty());
        render(&mut m, 600);
        assert_eq!(m.take_failed(), ["rain"]);
        assert!(m.take_failed().is_empty(), "told once");
        assert_eq!(m.keys(), ["wind"]);
    }
}
