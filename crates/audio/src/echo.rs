// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Takes what the device itself is playing out of what its microphone hears, for the wake word.
//!
//! The device knows its own output, so the way from the loudspeaker to the microphone can be learned
//! ([`EchoFilter`], a linear adaptive filter in the frequency domain) and the sound that came that way
//! subtracted. Nothing else is done to the signal: no suppression, no gain, so a voice in the room
//! passes as it is. What is not linear (a loudspeaker that distorts) stays.
//!
//! [`Reference`] carries the output from the playback thread to the capture thread without a lock, and
//! [`EchoCanceller`] finds which part of it a captured frame goes with.

use crate::clock::{ClockFit, raw_micros};
use crate::mixer::MixBus;
use crate::{CAPTURE_RATE, FRAME_SAMPLES};
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;
use std::sync::atomic::{AtomicI16, AtomicU64, Ordering};

/// Samples of a block: one capture frame, so nothing is delayed.
const N: usize = FRAME_SAMPLES;
const BINS: usize = N + 1;
/// Blocks of echo the filter knows: 160 ms.
const PARTS: usize = 8;
/// How fast it learns: most of the echo is gone after three to six seconds of a talk radio. Alone it would
/// not hold on music; what goes astray stays in the copy that learns.
const STEP: f32 = 0.35;
/// The smallest part of the step left while somebody speaks.
const STEP_MIN: f32 = 0.1;
/// Blocks learned at full step at the start.
const WARM_UP: u32 = 100;
/// Blocks after which the output is better than the microphone.
const SETTLED: u32 = 50;
/// Added to the power of each bin: a reference this quiet teaches nothing.
const QUIET: f32 = 1e6;

/// The adaptive filter. Two copies of the path: one learns all the time, the other is used. What was
/// learned is taken over only while it does better, so a voice in the room, or music that leads the
/// learning astray, does not reach the output.
pub struct EchoFilter {
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
    /// The reference of the last blocks, newest at `head`.
    x: Vec<Vec<Complex32>>,
    head: usize,
    last: [f32; N],
    used: Vec<Vec<Complex32>>,
    learning: Vec<Vec<Complex32>>,
    power: Vec<f32>,
    now: Vec<f32>,
    /// The mean power of the microphone and of what each copy leaves of it.
    mic: f32,
    left_used: f32,
    left_learning: f32,
    blocks: u32,
    better: u32,
    worse: u32,
    /// The part constrained at the next block.
    turn: usize,
    time: Vec<f32>,
    freq: Vec<Complex32>,
    scratch_f: Vec<Complex32>,
    scratch_i: Vec<Complex32>,
}

fn energy(v: &[f32]) -> f32 {
    v.iter().map(|s| s * s).sum::<f32>() / v.len() as f32
}

fn zeros() -> Vec<Vec<Complex32>> {
    vec![vec![Complex32::ZERO; BINS]; PARTS]
}

impl Default for EchoFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl EchoFilter {
    pub fn new() -> Self {
        let mut plan = RealFftPlanner::<f32>::new();
        let (fwd, inv) = (plan.plan_fft_forward(2 * N), plan.plan_fft_inverse(2 * N));
        Self {
            x: zeros(),
            head: 0,
            last: [0.0; N],
            used: zeros(),
            learning: zeros(),
            power: vec![0.0; BINS],
            now: vec![0.0; BINS],
            mic: 0.0,
            left_used: 0.0,
            left_learning: 0.0,
            blocks: 0,
            better: 0,
            worse: 0,
            turn: 0,
            time: vec![0.0; 2 * N],
            freq: vec![Complex32::ZERO; BINS],
            scratch_f: fwd.make_scratch_vec(),
            scratch_i: inv.make_scratch_vec(),
            fwd,
            inv,
        }
    }

    /// Forgets the path: the output is the microphone until it is learned again.
    pub fn forget(&mut self) {
        for w in self.used.iter_mut().chain(&mut self.learning) {
            w.fill(Complex32::ZERO);
        }
        self.blocks = 0;
        self.better = 0;
        self.worse = 0;
        self.left_used = self.mic;
        self.left_learning = self.mic;
    }

    /// Enough was heard for the output to be of use.
    pub fn settled(&self) -> bool {
        self.blocks >= SETTLED
    }

    /// `time` to `freq`.
    fn forward(&mut self) {
        // The lengths are those of the plan: it cannot fail.
        let _ = self
            .fwd
            .process_with_scratch(&mut self.time, &mut self.freq, &mut self.scratch_f);
    }

    /// `freq` to `time`, scaled.
    fn inverse(&mut self) {
        // A real signal has no imaginary part there; rounding may leave some.
        self.freq[0].im = 0.0;
        self.freq[N].im = 0.0;
        let _ = self
            .inv
            .process_with_scratch(&mut self.freq, &mut self.time, &mut self.scratch_i);
        let k = 1.0 / (2 * N) as f32;
        self.time.iter_mut().for_each(|s| *s *= k);
    }

    /// The echo one copy expects, in the second half of `time`.
    fn expect(&mut self, learning: bool) {
        self.freq.fill(Complex32::ZERO);
        let w = if learning { &self.learning } else { &self.used };
        for (p, w) in w.iter().enumerate() {
            let x = &self.x[(self.head + PARTS - p) % PARTS];
            for ((f, w), x) in self.freq.iter_mut().zip(w).zip(x) {
                *f += w * x;
            }
        }
        self.inverse();
    }

    /// One block: `mic` without what came from `reference`, which is what was played at the same time.
    pub fn process(&mut self, mic: &[f32; N], reference: &[f32; N], out: &mut [f32; N]) {
        self.head = (self.head + 1) % PARTS;
        self.time[..N].copy_from_slice(&self.last);
        self.time[N..].copy_from_slice(reference);
        self.last = *reference;
        self.forward();
        self.x[self.head].copy_from_slice(&self.freq);
        self.now.fill(0.0);
        for x in &self.x {
            for (n, x) in self.now.iter_mut().zip(x) {
                *n += x.norm_sqr();
            }
        }
        for (p, n) in self.power.iter_mut().zip(&self.now) {
            // Never less than what is there now: a sound that begins would make a huge step.
            *p = (0.9 * *p + 0.1 * n).max(*n);
        }

        self.expect(false);
        for ((o, m), y) in out.iter_mut().zip(mic).zip(&self.time[N..]) {
            *o = m - y;
        }
        self.expect(true);
        let echo = energy(&self.time[N..]);
        let mut error = [0.0; N];
        for ((e, m), y) in error.iter_mut().zip(mic).zip(&self.time[N..]) {
            *e = m - y;
        }
        let (e_mic, e_used, e_learning) = (energy(mic), energy(out), energy(&error));
        self.learn(&error, echo, e_learning);

        self.mic += 0.1 * (e_mic - self.mic);
        self.left_used += 0.1 * (e_used - self.left_used);
        self.left_learning += 0.1 * (e_learning - self.left_learning);
        self.choose();
        // At once in a block that came out louder than it was: the path has just changed.
        if self.left_used > self.mic || e_used > 1.5 * e_mic || !e_used.is_finite() {
            out.copy_from_slice(mic);
        }
    }

    fn learn(&mut self, error: &[f32; N], echo: f32, left: f32) {
        // Somebody speaks when much more is left than the echo that was expected.
        let step = if self.blocks < WARM_UP {
            STEP
        } else {
            STEP * (echo / (left + 1.0)).clamp(STEP_MIN, 1.0)
        };
        self.blocks = self.blocks.saturating_add(1);
        self.time[..N].fill(0.0);
        self.time[N..].copy_from_slice(error);
        self.forward();
        for (f, p) in self.freq.iter_mut().zip(&self.power) {
            *f *= step / (p + QUIET);
        }
        for (p, w) in self.learning.iter_mut().enumerate() {
            let x = &self.x[(self.head + PARTS - p) % PARTS];
            for ((w, x), e) in w.iter_mut().zip(x).zip(&self.freq) {
                *w += x.conj() * e;
            }
        }
        // A part is a block long: what goes over it is cut, one part at a time (all of them at each
        // block would cost more than the rest of the filter).
        let p = self.turn;
        self.turn = (p + 1) % PARTS;
        self.freq.copy_from_slice(&self.learning[p]);
        self.inverse();
        self.time[N..].fill(0.0);
        self.forward();
        self.learning[p].copy_from_slice(&self.freq);
    }

    fn choose(&mut self) {
        let (used, learning) = (self.left_used, self.left_learning);
        if !learning.is_finite() || !used.is_finite() {
            self.mic = 0.0;
            self.power.fill(0.0);
            return self.forget();
        }
        self.better = if learning < 0.9 * used {
            self.better + 1
        } else {
            0
        };
        self.worse = if learning > 2.0 * used.min(self.mic) {
            self.worse + 1
        } else {
            0
        };
        if self.better >= 5 {
            for (u, l) in self.used.iter_mut().zip(&self.learning) {
                u.copy_from_slice(l);
            }
            self.left_used = learning;
            self.better = 0;
        } else if self.worse >= 10 {
            for (u, l) in self.used.iter().zip(&mut self.learning) {
                l.copy_from_slice(u);
            }
            self.left_learning = used;
            self.worse = 0;
        }
        // The path changed so much (the device was moved, the volume went down) that the filter adds
        // sound instead of taking it away.
        if self.left_used > 1.5 * self.mic {
            self.forget();
        }
    }
}

/// Output frames kept: two thirds of a second at 48 kHz, more than is ever queued.
const KEPT: usize = 1 << 15;

/// What the playback thread wrote, by frame of the output, for the capture thread. Neither waits for
/// the other; a reader overtaken by the writer reads a wrong sound, which the filter stands.
pub(crate) struct Reference {
    ring: Vec<AtomicI16>,
    /// The frame after the last one written.
    end: AtomicU64,
}

impl Reference {
    pub fn new() -> Self {
        Self {
            ring: (0..KEPT).map(|_| AtomicI16::new(0)).collect(),
            end: AtomicU64::new(0),
        }
    }

    /// From the playback thread only: a period of `channels` interleaved, at this frame.
    pub fn write(&self, at: u64, interleaved: &[i16], channels: usize) {
        let end = self.end.load(Ordering::Relaxed);
        // Frames that were never written (the pcm was closed) are silence.
        for f in end.max(at.saturating_sub(KEPT as u64))..at {
            self.ring[f as usize % KEPT].store(0, Ordering::Relaxed);
        }
        let mut f = at;
        for s in interleaved.chunks_exact(channels.max(1)) {
            self.ring[f as usize % KEPT].store(s[0], Ordering::Relaxed);
            f += 1;
        }
        self.end.store(f, Ordering::Release);
    }

    /// The frames from `from` on; silence where there are none.
    fn read(&self, from: i64, out: &mut [f32]) {
        let end = self.end.load(Ordering::Acquire) as i64;
        for (f, o) in (from..).zip(out) {
            let there = f >= 0 && f < end && f >= end - KEPT as i64;
            *o = if there {
                f32::from(self.ring[f as usize % KEPT].load(Ordering::Relaxed))
            } else {
                0.0
            };
        }
    }
}

/// Taps each side of the low-pass before the reference goes down to the microphone's rate.
const TAPS: usize = 24;
/// The reference runs this much ahead of the moment reckoned, which is not exact: an echo that came
/// before its own sound could not be learned.
const AHEAD_MS: i64 = 8;
/// Frames over which the moment is reckoned, and the first time.
const WINDOW: u32 = 50;
const FIRST_WINDOW: u32 = 10;
/// The reckoned moment may move this much before the filter starts again from there.
const SLACK_MS: i64 = 6;
/// The line of the output's clock is drawn again after this many frames.
const REDRAW: u32 = 10;

/// Which frame of the output was heard with which sample of the microphone. Where the two sides count
/// the same crystal, as on one sound card, it is reckoned once and kept; it moves when one of them lost
/// some sound. With two crystals it moves now and then, and the filter learns again.
struct Alignment {
    slack: i64,
    /// The output frame that goes with sample 0 of the microphone.
    offset: Option<i64>,
    /// The least one reckoned in this window: a thread is late, never early.
    least: i64,
    seen: u32,
}

impl Alignment {
    fn new(slack: i64) -> Self {
        Self {
            slack,
            offset: None,
            least: i64::MAX,
            seen: 0,
        }
    }

    /// One side started again: what was known does not hold.
    fn lost(&mut self) {
        *self = Self::new(self.slack);
    }

    /// One more reckoning. True = the offset is a new one.
    fn note(&mut self, found: i64) -> bool {
        self.least = self.least.min(found);
        self.seen += 1;
        let window = self.offset.map_or(FIRST_WINDOW, |_| WINDOW);
        if self.seen < window {
            return false;
        }
        let found = self.least;
        self.seen = 0;
        self.least = i64::MAX;
        if self.offset.is_some_and(|o| (o - found).abs() <= self.slack) {
            return false;
        }
        self.offset = Some(found);
        true
    }
}

/// The filter on the running device.
pub(crate) struct EchoCanceller {
    filter: EchoFilter,
    reference: Arc<Reference>,
    mixer: Arc<MixBus>,
    /// Output frames for one sample of the microphone.
    ratio: usize,
    taps: Vec<f32>,
    fit: Option<ClockFit>,
    /// Frames until the line is drawn again.
    redraw: u32,
    /// Samples captured so far.
    captured: i64,
    alignment: Alignment,
    wide: Vec<f32>,
    silent: usize,
}

impl EchoCanceller {
    /// None where the output's rate is not a multiple of the microphone's (cpal on some machines).
    pub fn new(mixer: Arc<MixBus>, reference: Arc<Reference>) -> Option<Self> {
        let rate = mixer.rate();
        if rate % CAPTURE_RATE != 0 {
            return None;
        }
        let ratio = (rate / CAPTURE_RATE) as usize;
        Some(Self {
            filter: EchoFilter::new(),
            reference,
            mixer,
            ratio,
            taps: low_pass(ratio),
            fit: None,
            redraw: 0,
            captured: 0,
            alignment: Alignment::new(SLACK_MS * i64::from(CAPTURE_RATE) / 1000 * ratio as i64),
            wide: vec![0.0; N * ratio + 2 * TAPS],
            silent: PARTS,
        })
    }

    /// A frame just read from the microphone: the same without the device's own sound, or None when
    /// there is none to take away or the way it comes is not known yet.
    pub fn process(&mut self, samples: &[i16]) -> Option<Vec<i16>> {
        let first = self.captured;
        self.captured += N as i64;
        self.reckon();
        let offset = self.alignment.offset?;
        let ratio = self.ratio as i64;
        let ahead = AHEAD_MS * i64::from(CAPTURE_RATE) / 1000 * ratio;
        self.reference
            .read(offset + first * ratio + ahead - TAPS as i64, &mut self.wide);
        if self.wide.iter().any(|s| *s != 0.0) {
            self.silent = 0;
        } else if self.silent >= PARTS {
            return None;
        } else {
            self.silent += 1;
        }
        let mut reference = [0.0; N];
        for (i, r) in reference.iter_mut().enumerate() {
            let at = i * self.ratio;
            *r = self
                .taps
                .iter()
                .zip(&self.wide[at..])
                .map(|(t, s)| t * s)
                .sum();
        }
        let mut mic = [0.0; N];
        for (m, s) in mic.iter_mut().zip(samples) {
            *m = f32::from(*s);
        }
        let mut out = [0.0; N];
        self.filter.process(&mic, &reference, &mut out);
        // `as` keeps within the range of an i16.
        self.filter
            .settled()
            .then(|| out.iter().map(|s| s.round() as i16).collect())
    }

    /// The microphone lost some sound: its samples go with other frames from now on.
    pub fn lost(&mut self) {
        self.alignment.lost();
    }

    fn reckon(&mut self) {
        if self.redraw == 0 {
            self.redraw = REDRAW;
            self.fit = self.mixer.clock.fit();
            if self.fit.is_none() {
                // The pcm is closed, or lost some sound.
                self.alignment.lost();
            }
        }
        self.redraw -= 1;
        let Some(fit) = self.fit else {
            return;
        };
        let found = fit.frame_at(raw_micros()) - self.captured * self.ratio as i64;
        if self.alignment.note(found) {
            log::debug!(
                "echo: the microphone's first sample goes with output frame {:?}",
                self.alignment.offset
            );
            self.filter.forget();
        }
    }
}

/// A windowed sinc (Hann) of 2 * TAPS + 1, flat to about 6 kHz, for one sample of `ratio`.
fn low_pass(ratio: usize) -> Vec<f32> {
    if ratio == 1 {
        let mut one = vec![0.0; 2 * TAPS + 1];
        one[TAPS] = 1.0;
        return one;
    }
    use std::f32::consts::PI;
    let cut = 0.9 / ratio as f32;
    let mut h: Vec<f32> = (0..=2 * TAPS)
        .map(|i| {
            let t = i as f32 - TAPS as f32;
            let sinc = if t == 0.0 {
                cut
            } else {
                (PI * cut * t).sin() / (PI * t)
            };
            sinc * (0.5 + 0.5 * (PI * t / (TAPS + 1) as f32).cos())
        })
        .collect();
    let sum: f32 = h.iter().sum();
    h.iter_mut().for_each(|x| *x /= sum);
    h
}

/// A whole recording through the filter, for trials on a computer: `reference` at 16 kHz, already in
/// time with `mic`.
pub fn filter_recording(mic: &[i16], reference: &[i16]) -> Vec<i16> {
    let mut filter = EchoFilter::new();
    let mut all = Vec::with_capacity(mic.len());
    for (m, r) in mic.chunks_exact(N).zip(reference.chunks_exact(N)) {
        let (mut a, mut b, mut out) = ([0.0; N], [0.0; N], [0.0; N]);
        for i in 0..N {
            (a[i], b[i]) = (f32::from(m[i]), f32::from(r[i]));
        }
        filter.process(&a, &b, &mut out);
        all.extend(out.iter().map(|s| s.round() as i16));
    }
    all
}

#[cfg(test)]
mod tests;
