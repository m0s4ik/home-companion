// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! When each frame of the output is heard, or rather leaves the pcm: for sounds that have to be at
//! a given moment, together with other loudspeakers.
//!
//! After every period the playback thread notes which frame is leaving the pcm and when. A line
//! through the last ten seconds of that ([`ClockFit`]) says it for the frames to come, and how fast the
//! crystal of the card is.
//!
//! The time is that of [`raw_micros`]. `Instant` is `CLOCK_MONOTONIC`, which NTP speeds up and
//! slows down: two machines that measure each other's clock must not use it.

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

/// `CLOCK_MONOTONIC_RAW`, in microseconds.
pub fn raw_micros() -> i64 {
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: clock_gettime only writes into the struct we pass.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC_RAW, &mut t) };
    #[allow(clippy::unnecessary_cast)] // Not 64 bits everywhere.
    let micros = t.tv_sec as i64 * 1_000_000 + t.tv_nsec as i64 / 1000;
    micros
}

/// Points kept: ten seconds of 20 ms periods.
const KEPT: usize = 500;
/// The ring has some more, so that the oldest can be read while new ones come.
const RING: usize = 512;
/// Fewer points than this say nothing: a card starts to move only after some periods.
const ENOUGH: usize = 8;
/// Below this span the crystal is taken as perfect: the noise would count more than the drift.
const SPAN_FOR_DRIFT: f64 = 2e6;
/// No crystal is further off than this.
const MAX_DRIFT: f64 = 1e-3;

/// A frame of the output and when it left the pcm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Point {
    pub micros: i64,
    pub frame: i64,
}

/// The points, written by the playback thread and read by anybody, without a lock: the writer never
/// waits, and a reader that was overtaken reads again.
pub(crate) struct OutputClock {
    rate: u32,
    ring: Box<[(AtomicI64, AtomicI64)]>,
    /// Points written since the start.
    count: AtomicU64,
    /// The first that is on the present line: a card that was closed, or ran dry, starts another.
    since: AtomicU64,
}

impl OutputClock {
    pub fn new(rate: u32) -> OutputClock {
        OutputClock {
            rate,
            ring: (0..RING).map(|_| Default::default()).collect(),
            count: AtomicU64::new(0),
            since: AtomicU64::new(0),
        }
    }

    /// From the playback thread only.
    pub fn note(&self, p: Point) {
        let n = self.count.load(Ordering::Relaxed);
        let slot = &self.ring[(n % RING as u64) as usize];
        slot.0.store(p.micros, Ordering::Release);
        slot.1.store(p.frame, Ordering::Release);
        self.count.store(n + 1, Ordering::Release);
    }

    /// From the playback thread only: what was noted does not hold any more.
    pub fn restart(&self) {
        let n = self.count.load(Ordering::Relaxed);
        self.since.store(n, Ordering::Release);
    }

    pub fn fit(&self) -> Option<ClockFit> {
        let mut points = Vec::with_capacity(KEPT);
        // The writer needs a quarter of a second to overtake: once is already rare.
        for _ in 0..3 {
            points.clear();
            let end = self.count.load(Ordering::Acquire);
            let since = self.since.load(Ordering::Acquire);
            let start = end.saturating_sub(KEPT as u64).max(since);
            points.extend((start..end).map(|n| {
                let slot = &self.ring[(n % RING as u64) as usize];
                Point {
                    micros: slot.0.load(Ordering::Acquire),
                    frame: slot.1.load(Ordering::Acquire),
                }
            }));
            if self.count.load(Ordering::Acquire) - start < RING as u64 {
                return ClockFit::new(&points, self.rate);
            }
        }
        None
    }
}

/// The line between the time and the frames of the output.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockFit {
    /// A point on it, near the last ones.
    micros: i64,
    frame: f64,
    /// Frames a microsecond.
    speed: f64,
    nominal: f64,
}

impl ClockFit {
    /// The least squares through the points, without those far from the others: the playback thread
    /// was late, or the card counts by whole periods for a moment.
    pub(crate) fn new(points: &[Point], rate: u32) -> Option<ClockFit> {
        if points.len() < ENOUGH {
            return None;
        }
        let nominal = f64::from(rate) / 1e6;
        let first = line(points, nominal, |_| true)?;
        let mut off: Vec<f64> = points.iter().map(|p| first.off(p)).collect();
        off.sort_by(f64::total_cmp);
        let middle = off[off.len() / 2];
        // The distance from the median, not from a line that the far points have moved; half of the
        // points are within `usual`.
        let mut spread: Vec<f64> = off.iter().map(|o| (o - middle).abs()).collect();
        spread.sort_by(f64::total_cmp);
        let usual = spread[spread.len() / 2].max(1.0);
        line(points, nominal, |p| {
            (first.off(p) - middle).abs() <= 4.0 * usual
        })
    }

    /// Frames between a point and the line.
    fn off(&self, p: &Point) -> f64 {
        p.frame as f64 - self.frame - (p.micros - self.micros) as f64 * self.speed
    }

    /// The frame that leaves the pcm at this time ([`raw_micros`]).
    pub fn frame_at(&self, micros: i64) -> i64 {
        let since = micros.saturating_sub(self.micros) as f64;
        (self.frame + since * self.speed).round() as i64
    }

    /// When this frame leaves the pcm.
    pub fn micros_at(&self, frame: i64) -> i64 {
        let since = (frame as f64 - self.frame) / self.speed;
        self.micros.saturating_add(since.round() as i64)
    }

    /// How much faster than its name the card runs, in parts per million.
    pub fn ppm(&self) -> f64 {
        (self.speed / self.nominal - 1.0) * 1e6
    }
}

/// The least squares through the points that `keep` wants.
fn line(points: &[Point], nominal: f64, keep: impl Fn(&Point) -> bool) -> Option<ClockFit> {
    let origin = *points.last()?;
    let kept = || {
        points.iter().filter(|p| keep(p)).map(|p| {
            let x = (p.micros - origin.micros) as f64;
            (x, (p.frame - origin.frame) as f64)
        })
    };
    let n = kept().count() as f64;
    if n == 0.0 {
        return None;
    }
    let (sx, sy) = kept().fold((0.0, 0.0), |s, (x, y)| (s.0 + x, s.1 + y));
    let (mx, my) = (sx / n, sy / n);
    let (sxx, sxy) = kept().fold((0.0, 0.0), |s, (x, y)| {
        (s.0 + (x - mx) * (x - mx), s.1 + (x - mx) * (y - my))
    });
    let from = kept().map(|(x, _)| x).fold(0.0, f64::min);
    let speed = if -from >= SPAN_FOR_DRIFT && sxx > 0.0 {
        (sxy / sxx).clamp(nominal * (1.0 - MAX_DRIFT), nominal * (1.0 + MAX_DRIFT))
    } else {
        nominal
    };
    Some(ClockFit {
        micros: origin.micros,
        frame: origin.frame as f64 + my - mx * speed,
        speed,
        nominal,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: i64 = 7_000_000_000;

    /// `n` periods of 20 ms on a card that is `ppm` fast, with up to `noise` frames on each point.
    fn card(n: usize, ppm: f64, noise: i64) -> (Vec<Point>, impl Fn(i64) -> f64) {
        let frame = move |t: i64| (t - START) as f64 * 0.048 * (1.0 + ppm * 1e-6) + 5000.0;
        let mut seed = 1u32;
        let points = (0..n as i64).map(|i| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let micros = START + i * 20_000;
            Point {
                micros,
                frame: frame(micros) as i64 + i64::from(seed >> 16) % (2 * noise + 1) - noise,
            }
        });
        (points.collect(), frame)
    }

    #[test]
    fn it_follows_the_crystal_of_the_card() {
        for ppm in [-300.0, -40.0, 0.0, 40.0, 300.0] {
            let (points, truth) = card(500, ppm, 48);
            let fit = ClockFit::new(&points, 48_000).unwrap();
            assert!((fit.ppm() - ppm).abs() < 25.0, "{ppm}: {}", fit.ppm());
            // Five seconds ahead, as much as is ever queued: within a quarter of a millisecond.
            let t = points[499].micros + 5_000_000;
            let off = fit.frame_at(t) as f64 - truth(t);
            assert!(off.abs() < 12.0, "{ppm}: {off}");
            assert!((fit.micros_at(fit.frame_at(t)) - t).abs() <= 11);
        }
    }

    #[test]
    fn at_the_start_the_card_is_taken_at_its_word() {
        let (points, truth) = card(20, 0.0, 48);
        assert_eq!(ClockFit::new(&points[..ENOUGH - 1], 48_000), None);
        for n in [ENOUGH, 20] {
            let fit = ClockFit::new(&points[..n], 48_000).unwrap();
            assert_eq!(fit.ppm(), 0.0);
            let t = START + 1_000_000;
            assert!((fit.frame_at(t) as f64 - truth(t)).abs() < 48.0);
        }
    }

    #[test]
    fn points_far_from_the_others_do_not_count() {
        let (mut points, truth) = card(300, 20.0, 5);
        // The first two before the card moved, and a thread that was late three times.
        for i in [0, 1, 100, 101, 250] {
            points[i].frame -= 1500;
        }
        let fit = ClockFit::new(&points, 48_000).unwrap();
        let t = points[299].micros + 3_000_000;
        assert!((fit.frame_at(t) as f64 - truth(t)).abs() < 10.0);
        // All in one place, or absurd: a line or none, never a panic.
        let same = [Point {
            micros: 5,
            frame: 5,
        }; 20];
        assert!(ClockFit::new(&same, 48_000).is_some());
        assert_eq!(ClockFit::new(&same, 48_000).unwrap().frame_at(5), 5);
        ClockFit::new(&points, 48_000).unwrap().frame_at(i64::MIN);
        ClockFit::new(&points, 48_000).unwrap().micros_at(i64::MAX);
    }

    #[test]
    fn a_card_that_starts_again_has_a_line_of_its_own() {
        let clock = OutputClock::new(48_000);
        let (points, _) = card(1300, 0.0, 0);
        for p in &points {
            clock.note(*p);
        }
        let t = points[1299].micros;
        assert!((clock.fit().unwrap().frame_at(t) - points[1299].frame).abs() <= 1);
        clock.restart();
        assert_eq!(clock.fit(), None);
        for p in &points[..50] {
            clock.note(Point {
                micros: p.micros + 60_000_000,
                frame: p.frame + 777,
            });
        }
        let fit = clock.fit().unwrap();
        assert!((fit.frame_at(points[49].micros + 60_000_000) - points[49].frame - 777).abs() <= 1);
    }

    #[test]
    fn it_can_be_read_while_it_is_written() {
        let clock = OutputClock::new(48_000);
        std::thread::scope(|s| {
            s.spawn(|| {
                for i in 0..300_000 {
                    clock.note(Point {
                        micros: i * 20_000,
                        frame: i * 960,
                    });
                }
            });
            for _ in 0..200 {
                if let Some(fit) = clock.fit() {
                    // Whatever was read, it is on the line.
                    assert!((fit.frame_at(1_000_000) - 48_000).abs() <= 48, "{fit:?}");
                }
            }
        });
    }
}
