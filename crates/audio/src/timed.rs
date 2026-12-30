// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! A stream whose samples have a place on the timeline of the output: each is played at its frame or
//! not at all. For music that several loudspeakers play together.
//!
//! The samples are in a ring with one slot a frame, and with a sample goes the round of the ring it
//! is meant for. So a frame nobody wrote is silence, one written too late is not played in the
//! next round, and the playback thread and the one that writes need no lock between them.

use crate::SourceId;
use crate::mixer::MixBus;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

/// The longest a stream may hold.
const MAX_CAPACITY: Duration = Duration::from_secs(30);
/// After the last sample before a hole the wave goes to zero by this at every frame: in 5 ms it is
/// under a hundredth. Cut dry it would click.
const TAIL: f32 = 0.98;
/// From here (-60 dB) it does not click any more.
const SILENT: f32 = 32.0;

pub(crate) struct TimedShared {
    /// Round (16 bits, never 0) and sample (16 bits); 0: nothing.
    slots: Box<[AtomicU32]>,
    /// The period being mixed, or the last: from its first frame…
    from: AtomicU64,
    /// …to just after its last, which is the first that can still be written.
    floor: AtomicU64,
    /// Just after the last frame written.
    end: AtomicU64,
    finished: AtomicBool,
    /// As that of `StreamShared`.
    pub gain: Arc<AtomicU32>,
}

impl TimedShared {
    fn new(capacity: usize, gain: &Gain) -> TimedShared {
        TimedShared {
            slots: (0..capacity.max(1)).map(|_| AtomicU32::new(0)).collect(),
            from: AtomicU64::new(0),
            floor: AtomicU64::new(0),
            end: AtomicU64::new(0),
            finished: AtomicBool::new(false),
            gain: gain.0.clone(),
        }
    }

    fn slot(&self, frame: u64) -> &AtomicU32 {
        &self.slots[(frame % self.slots.len() as u64) as usize]
    }

    fn round(&self, frame: u64) -> u32 {
        (frame / self.slots.len() as u64 % 0xFFFF) as u32 + 1
    }

    /// The output is at this frame.
    pub fn start(&self, frame: u64) {
        self.from.store(frame, Ordering::Release);
        self.floor.store(frame, Ordering::Release);
    }

    /// From the playback thread: the frames from `at` on. `tail`: the wave after the last sample.
    /// Returns whether the stream is over, and whether there was any sample.
    pub fn read(&self, at: u64, out: &mut [f32], tail: &mut f32) -> (bool, bool) {
        self.from.store(at, Ordering::Release);
        let end = at + out.len() as u64;
        self.floor.store(end, Ordering::Release);
        let mut any = false;
        for (frame, o) in (at..end).zip(out.iter_mut()) {
            let slot = self.slot(frame);
            let v = slot.load(Ordering::Relaxed);
            if v != 0 {
                // Read once: in the next round it is free again.
                slot.store(0, Ordering::Relaxed);
            }
            if v >> 16 == self.round(frame) {
                *tail = f32::from(v as u16 as i16);
                *o = *tail;
                any = true;
            } else {
                *tail = if tail.abs() < SILENT {
                    0.0
                } else {
                    *tail * TAIL
                };
                *o = *tail;
            }
        }
        let over = self.finished.load(Ordering::Acquire)
            && self.end.load(Ordering::Acquire) <= end
            && *tail == 0.0;
        (over, any)
    }
}

/// How loud a [`TimedStream`] is, 0 to 1. It may be set before the stream is there, and from any thread:
/// the playback one reads it at every period, with no lock.
#[derive(Clone)]
pub struct Gain(Arc<AtomicU32>);

impl Default for Gain {
    fn default() -> Gain {
        Gain(Arc::new(AtomicU32::new(1f32.to_bits())))
    }
}

impl Gain {
    /// As [`Stream::set_gain`](crate::Stream::set_gain).
    pub fn set(&self, gain: f32) {
        let g = if gain.is_finite() {
            gain.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.0.store(g.to_bits(), Ordering::Relaxed);
    }

    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

/// What [`Player::open_timed_stream`](crate::Player::open_timed_stream) gives. While it is open the pcm
/// stays open too, silent or not, so that its clock is known. Dropped, it finishes: what is
/// queued plays out, then `Finished` follows.
pub struct TimedStream {
    id: SourceId,
    shared: Arc<TimedShared>,
    mixer: Arc<MixBus>,
}

impl TimedStream {
    pub(crate) fn open(mixer: Arc<MixBus>, capacity: Duration, gain: &Gain) -> TimedStream {
        let frames = capacity.min(MAX_CAPACITY).as_secs_f64() * f64::from(mixer.rate());
        let shared = Arc::new(TimedShared::new(frames as usize, gain));
        let id = mixer.next_id();
        mixer.add_timed(id, shared.clone());
        TimedStream { id, shared, mixer }
    }

    pub fn id(&self) -> SourceId {
        self.id
    }

    /// The rate of the samples to give: the output's.
    pub fn rate(&self) -> u32 {
        self.mixer.rate()
    }

    /// The first frame that can still be written. Some milliseconds of margin are wise: it moves by
    /// one period at a time.
    pub fn floor(&self) -> u64 {
        self.shared.floor.load(Ordering::Acquire)
    }

    /// Mono samples to be played from this frame of the output on, over what was there. Those that
    /// are too late, or too far ahead for the capacity, are left out; returns how many were taken. It
    /// never waits.
    pub fn push_at(&mut self, frame: u64, samples: &[i16]) -> usize {
        let s = &*self.shared;
        // A slot is free once the period that read it is over, which is when the next one starts.
        let room = s.from.load(Ordering::Acquire) + s.slots.len() as u64;
        let late = self.floor().saturating_sub(frame);
        let late = usize::try_from(late).unwrap_or(usize::MAX);
        let mut end = 0;
        let mut taken = 0;
        for (n, &sample) in samples.iter().enumerate().skip(late) {
            let Some(f) = frame.checked_add(n as u64).filter(|f| *f < room) else {
                break;
            };
            let v = s.round(f) << 16 | u32::from(sample as u16);
            s.slot(f).store(v, Ordering::Relaxed);
            end = f + 1;
            taken += 1;
        }
        s.end.fetch_max(end, Ordering::Release);
        taken
    }

    /// Throws away what is queued. The wave that is being played goes to zero in some milliseconds.
    pub fn clear(&mut self) {
        self.clear_from(0);
    }

    /// Throws away what is queued from this frame on.
    pub fn clear_from(&mut self, frame: u64) {
        let s = &*self.shared;
        let end = s.end.load(Ordering::Relaxed);
        for f in frame.max(self.floor())..end {
            s.slot(f).store(0, Ordering::Relaxed);
        }
        s.end.store(end.min(frame), Ordering::Release);
    }

    /// From the next frame to be mixed to the last one written, holes included.
    pub fn queued(&self) -> Duration {
        let end = self.shared.end.load(Ordering::Relaxed);
        let frames = end.saturating_sub(self.floor());
        Duration::from_secs_f64(frames as f64 / f64::from(self.rate()))
    }

    /// 10 ms fade, then `Stopped`; nothing is played after it.
    pub fn abort(self) {
        self.mixer.stop(self.id);
    }
}

impl Drop for TimedStream {
    fn drop(&mut self) {
        self.shared.finished.store(true, Ordering::Release);
        self.mixer.wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering::Relaxed;

    /// A bus at 48 kHz and a stream that holds 4800 frames.
    fn stream() -> (Arc<MixBus>, TimedStream) {
        let m = Arc::new(MixBus::new(48_000, 1.0));
        let s = TimedStream::open(m.clone(), Duration::from_millis(100), &Gain::default());
        (m, s)
    }

    fn render(m: &MixBus, periods: usize) -> Vec<i16> {
        let mut out = Vec::new();
        for _ in 0..periods {
            let mut buf = vec![0; 960];
            m.render(&mut buf, 1);
            out.extend(buf);
        }
        out
    }

    #[test]
    fn a_sample_comes_out_at_its_frame() {
        let (m, mut s) = stream();
        for frame in [0, 959, 960, 961, 3000, 4799] {
            assert_eq!(s.push_at(frame, &[1]), 1);
        }
        let out = render(&m, 5);
        let on: Vec<usize> = (0..out.len()).filter(|i| out[*i] != 0).collect();
        assert_eq!(on, [0, 959, 960, 961, 3000, 4799]);
        // And only once: a round later there is nothing.
        assert!(render(&m, 10).iter().all(|&s| s == 0));
        // Not from the first period either, when the output has been going for a while.
        let mut s = TimedStream::open(m.clone(), Duration::from_millis(100), &Gain::default());
        assert_eq!(s.floor(), 15 * 960);
        assert_eq!(s.push_at(15 * 960 + 7, &[5]), 1);
        assert_eq!(render(&m, 1).iter().position(|&s| s != 0), Some(7));
    }

    #[test]
    fn what_is_late_or_too_far_ahead_is_left_out() {
        let (m, mut s) = stream();
        render(&m, 2);
        assert_eq!(s.floor(), 1920);
        assert_eq!(s.push_at(1900, &[1; 100]), 80);
        assert_eq!(s.push_at(0, &[2; 1920]), 0);
        // A slot is not written while the last period may still be reading it.
        assert_eq!(s.push_at(5700, &[3; 100]), 60);
        assert_eq!(s.push_at(u64::MAX - 1, &[4; 100]), 0);
        assert_eq!(s.queued(), Duration::from_millis(80));
        let out = render(&m, 6);
        assert_eq!(out.iter().filter(|&&s| s == 1).count(), 80);
        assert_eq!(out.iter().filter(|&&s| s == 3).count(), 60);
        assert_eq!(out.iter().rposition(|&s| s != 0), Some(5760 - 1920 - 1));
        assert_eq!(s.queued(), Duration::ZERO);
    }

    #[test]
    fn clear_takes_away_from_a_frame_on() {
        let (m, mut s) = stream();
        s.push_at(0, &[1; 4000]);
        s.clear_from(1000);
        s.push_at(1500, &[1; 10]);
        let out = render(&m, 5);
        assert!(out[..1000].iter().all(|&s| s == 1));
        assert_eq!(out[1000..].iter().filter(|&&s| s != 0).count(), 10);
        assert!(out[1500..1510].iter().all(|&s| s == 1));
        s.push_at(5000, &[1; 1000]);
        s.clear();
        assert_eq!(s.queued(), Duration::ZERO);
        assert!(render(&m, 5).iter().all(|&s| s == 0));
    }

    #[test]
    fn a_cut_does_not_click() {
        let (m, mut s) = stream();
        s.push_at(0, &[10_000; 4000]);
        render(&m, 1);
        s.clear();
        let out = render(&m, 1);
        assert!((9_700..10_000).contains(&out[0]), "{}", out[0]);
        assert!(out.windows(2).all(|w| w[0] >= w[1] && w[0] - w[1] <= 200));
        assert!(out[240] < 100);
        assert!(out[600..].iter().all(|&s| s == 0));
    }

    #[test]
    fn it_ends_after_its_last_sample_and_only_once() {
        let (m, mut s) = stream();
        let id = s.id();
        s.push_at(1000, &[1; 1000]);
        drop(s);
        let mut buf = vec![0; 960];
        for end in [false, false, true, false] {
            let r = m.render(&mut buf, 1);
            assert_eq!(r.ended.len(), usize::from(end));
        }
        assert_eq!(m.retire(4 * 960), [id]);
        assert!(!m.busy());
        // Nothing was ever written.
        let (m, s) = stream();
        drop(s);
        assert_eq!(m.render(&mut buf, 1).ended.len(), 1);
        // Given up in the middle.
        let (m, mut s) = stream();
        s.push_at(0, &[10_000; 4800]);
        m.render(&mut buf, 1);
        s.abort();
        let r = m.render(&mut buf, 1);
        assert_eq!((r.stopped.len(), r.ended.len()), (1, 0));
        assert!(buf[480..].iter().all(|&s| s == 0));
    }

    #[test]
    fn its_gain_moves_smoothly() {
        let m = Arc::new(MixBus::new(48_000, 1.0));
        let gain = Gain::default();
        let mut s = TimedStream::open(m.clone(), Duration::from_millis(100), &gain);
        s.push_at(0, &[1000; 4000]);
        gain.set(0.2);
        let out = render(&m, 2);
        assert!(out[..960].windows(2).all(|w| (w[0] - w[1]).abs() <= 2));
        assert!(out[960..].iter().all(|&s| s == 200));
        gain.set(f32::NAN);
        assert_eq!(gain.get(), 0.0);
    }

    #[test]
    fn the_playback_thread_does_not_free_it() {
        let (m, s) = stream();
        let ring = Arc::downgrade(&s.shared);
        drop(s);
        render(&m, 2);
        assert!(!m.is_active(SourceId(1)) || ring.upgrade().is_some());
        assert!(
            ring.upgrade().is_some(),
            "left to the next that adds a sound"
        );
        TimedStream::open(m.clone(), Duration::from_millis(1), &Gain::default());
        assert!(ring.upgrade().is_none());
    }

    #[test]
    fn it_can_be_written_while_it_is_played() {
        let (m, mut s) = stream();
        // Every frame has its own value, so a sample out of its place is seen.
        let value = |f: u64| (f % 30_000) as i16 + 1;
        let done = AtomicBool::new(false);
        std::thread::scope(|t| {
            t.spawn(|| {
                let mut next = 0;
                while !done.load(Relaxed) {
                    let block: Vec<i16> = (next..next + 480).map(value).collect();
                    // Late, or no room yet: from there on again.
                    next = if s.floor() > next {
                        s.floor() + 960
                    } else {
                        next + s.push_at(next, &block) as u64
                    };
                }
            });
            let mut played = 0;
            for period in 0..20_000u64 {
                let mut buf = vec![0; 960];
                m.render(&mut buf, 1);
                let first = period * 960;
                let mut hole = true;
                for (f, &v) in (first..).zip(&buf) {
                    if v == value(f) {
                        played += 1;
                        hole = false;
                    } else {
                        // A hole: silence or the end of the wave, never louder than it was.
                        assert!(
                            v >= 0 && (hole || i32::from(v) <= i32::from(value(f - 1))),
                            "{f}: {v}"
                        );
                        hole = true;
                    }
                }
                if period % 4 == 0 {
                    std::thread::yield_now();
                }
            }
            done.store(true, Relaxed);
            assert!(played > 1_000_000, "{played}");
        });
    }
}
