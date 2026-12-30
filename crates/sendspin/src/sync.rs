// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Where each block of audio goes. The caller knows at which frame of its output a block should
//! start; [`SyncPlan`] compares it with where the line of what is already queued ends, and says
//! whether to put it in line, to make it a few frames shorter or longer, or to jump.
//!
//! The crystals of the server and of the loudspeaker differ by some tens of parts per million, so
//! the line slides slowly: one frame dropped or doubled now and then holds it, and nobody hears it.
//! The specification (`roles/player/v1.md`) allows up to 0.5 % this way and wants a jump only where
//! that would not do in ten seconds. A jump is heard, so it is for the start, for a hole and for
//! when the server itself moves its time.
//!
//! Everything is in frames of the output, whose rate is that of the stream.

/// Off by this many microseconds it is left alone: it is the noise of the clocks.
const DEAD_BAND_US: i64 = 100;
/// One frame in this many may be dropped or doubled: 0.5 %.
const ONE_IN: i64 = 200;
/// Over how many seconds an error is spread, within that 0.5 %. What stays when the crystals differ
/// is their drift in this time: at 300 parts per million, 0.3 ms.
const SPREAD_S: i64 = 1;
/// What 0.5 % does in ten seconds: beyond it, a jump.
const JUMP_US: i64 = 50_000;
/// Two blocks that follow each other may be this far from it in the server's time.
const SAME_LINE_US: i64 = 1_000;
/// Nothing is queued that is further ahead than this: such a time is a mistake.
const MAX_AHEAD_S: i64 = 60;

/// A block that arrived.
#[derive(Debug, Clone, Copy)]
pub struct Block {
    /// The frame of the output at which it should start.
    pub due: i64,
    /// Its time on the server's clock, in microseconds.
    pub server_us: i64,
    pub frames: usize,
    /// The first frame of the output that can still be written.
    pub floor: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adjust {
    Keep,
    /// Leave out so many frames.
    Drop(usize),
    /// Double so many frames.
    Repeat(usize),
}

/// What to do with a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    /// The frame of the output where what is left of it starts.
    pub at: i64,
    /// Frames to throw away at its beginning: their time is past, or taken. As many as the block has
    /// when there is nothing to write.
    pub skip: usize,
    pub adjust: Adjust,
    /// It does not follow what was there: a short fade avoids the click.
    pub jump: bool,
}

/// The line of one stream.
#[derive(Debug, Clone)]
pub struct SyncPlan {
    rate: i64,
    /// The first frame after what is queued.
    next: Option<i64>,
    /// The server's time that follows the last block.
    next_us: Option<i64>,
    /// Frames passed since the last correction, up to where they allow another.
    credit: i64,
}

impl SyncPlan {
    /// For a stream that starts, at this many frames a second.
    pub fn new(rate: u32) -> SyncPlan {
        SyncPlan {
            rate: i64::from(rate.max(1)),
            next: None,
            next_us: None,
            credit: 0,
        }
    }

    fn frames(&self, micros: i64) -> i64 {
        micros * self.rate / 1_000_000
    }

    /// What was queued is thrown away: all of it, or from this frame of the output on.
    pub fn clear(&mut self, from: Option<i64>) {
        self.next = match (self.next, from) {
            (Some(next), Some(from)) => Some(next.min(from)),
            _ => None,
        };
        self.next_us = None;
    }

    /// Where this block goes. The caller does what the answer says: the line counts on it.
    pub fn place(&mut self, b: &Block) -> Step {
        let frames = i64::try_from(b.frames).unwrap_or(i64::MAX);
        let nothing = Step {
            at: b.floor,
            skip: b.frames,
            adjust: Adjust::Keep,
            jump: true,
        };
        if b.due.saturating_sub(b.floor) > MAX_AHEAD_S * self.rate {
            return nothing;
        }
        let follows = self
            .next_us
            .is_some_and(|t| t.abs_diff(b.server_us) <= SAME_LINE_US as u64);
        let length = frames.saturating_mul(1_000_000) / self.rate;
        self.next_us = Some(b.server_us.saturating_add(length));

        if let Some(next) = self.next.filter(|n| follows && *n >= b.floor) {
            // Positive: the line is early, it has to grow.
            let error = b.due.saturating_sub(next);
            if error.saturating_abs() <= self.frames(JUMP_US) {
                let adjust = self.correct(error, frames);
                let change = match adjust {
                    Adjust::Keep => 0,
                    Adjust::Drop(n) => -(n as i64),
                    Adjust::Repeat(n) => n as i64,
                };
                self.next = Some(next.saturating_add(frames).saturating_add(change));
                return Step {
                    at: next,
                    skip: 0,
                    adjust,
                    jump: false,
                };
            }
        }

        // At its time, but not over what is past or what is already queued.
        self.credit = 0;
        let floor = self.next.map_or(b.floor, |n| n.max(b.floor));
        let at = b.due.max(floor);
        let skip = at.saturating_sub(b.due);
        if skip >= frames {
            // A hole: the next one goes at its own time.
            self.next_us = None;
            return nothing;
        }
        self.next = Some(at.saturating_add(frames - skip));
        Step {
            at,
            skip: skip as usize,
            adjust: Adjust::Keep,
            jump: true,
        }
    }

    fn correct(&mut self, error: i64, frames: i64) -> Adjust {
        // Short blocks put their share together; it is not saved up beyond one block.
        self.credit = self.credit.saturating_add(frames).min(frames.max(ONE_IN));
        let off = error.abs();
        if off <= self.frames(DEAD_BAND_US) {
            return Adjust::Keep;
        }
        let share = off.saturating_mul(frames) / (SPREAD_S * self.rate);
        let n = share.max(1).min(self.credit / ONE_IN);
        self.credit -= n * ONE_IN;
        match (n as usize, error > 0) {
            (0, _) => Adjust::Keep,
            (n, true) => Adjust::Repeat(n),
            (n, false) => Adjust::Drop(n),
        }
    }
}

impl Step {
    /// The samples to write from [`Step::at`] on, appended to `out`. The frames left out or doubled
    /// are spread over the block.
    pub fn render(&self, pcm: &[i16], channels: usize, out: &mut Vec<i16>) {
        let channels = channels.max(1);
        let all = pcm.len() / channels;
        let first = self.skip.min(all);
        let pcm = &pcm[first * channels..all * channels];
        let frames = all - first;
        let (n, copies) = match self.adjust {
            Adjust::Keep => (0, 1),
            Adjust::Drop(n) => (n.min(frames), 0),
            Adjust::Repeat(n) => (n.min(frames), 2),
        };
        out.reserve(pcm.len() + n * channels);
        let mut from = 0;
        for k in 0..n {
            // The middle of each of n equal parts.
            let odd = (2 * k + 1) * frames / (2 * n);
            out.extend_from_slice(&pcm[from * channels..odd * channels]);
            for _ in 0..copies {
                out.extend_from_slice(&pcm[odd * channels..(odd + 1) * channels]);
            }
            from = odd + 1;
        }
        out.extend_from_slice(&pcm[from * channels..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;
    /// 25 ms, as Music Assistant makes them.
    const FRAMES: usize = 1200;

    fn block(n: i64, due: i64) -> Block {
        Block {
            due,
            server_us: n * 25_000,
            frames: FRAMES,
            floor: 0,
        }
    }

    /// A plan with one block queued, from frame 10 000 to 11 200.
    fn started() -> SyncPlan {
        let mut p = SyncPlan::new(RATE);
        let first = p.place(&block(0, 10_000));
        assert_eq!((first.at, first.skip, first.jump), (10_000, 0, true));
        p
    }

    #[test]
    fn the_second_block_in_every_case() {
        let next = block(1, 11_200);
        let with = |due| Block { due, ..next };
        let step = |at, skip, adjust, jump| Step {
            at,
            skip,
            adjust,
            jump,
        };
        use Adjust::*;
        for (what, b, expected) in [
            ("in time", next, step(11_200, 0, Keep, false)),
            ("noise", with(11_204), step(11_200, 0, Keep, false)),
            (
                "a little early",
                with(11_210),
                step(11_200, 0, Repeat(1), false),
            ),
            (
                "a little late",
                with(11_190),
                step(11_200, 0, Drop(1), false),
            ),
            (
                "3 ms early",
                with(11_344),
                step(11_200, 0, Repeat(3), false),
            ),
            ("40 ms late", with(9_280), step(11_200, 0, Drop(6), false)),
            ("a second later", with(59_200), step(59_200, 0, Keep, true)),
            // Over what is queued it does not go.
            ("too far back", with(8_000), step(11_200, 1200, Keep, true)),
            (
                "the server skips 5 ms",
                Block {
                    server_us: 30_000,
                    ..with(11_440)
                },
                step(11_440, 0, Keep, true),
            ),
            (
                "the server goes back 5 ms",
                Block {
                    server_us: 20_000,
                    ..with(10_960)
                },
                step(11_200, 240, Keep, true),
            ),
            (
                "the queue ran dry",
                Block {
                    floor: 11_500,
                    ..next
                },
                step(11_500, 300, Keep, true),
            ),
            (
                "all of it past",
                Block {
                    floor: 12_400,
                    ..next
                },
                step(12_400, 1200, Keep, true),
            ),
        ] {
            let got = started().place(&b);
            if expected.skip == FRAMES {
                // Nothing to write: where does not matter.
                assert_eq!(got.skip, FRAMES, "{what}");
            } else {
                assert_eq!(got, expected, "{what}");
            }
        }
    }

    #[test]
    fn after_a_clear_it_starts_from_the_new_time() {
        let mut p = started();
        p.clear(None);
        let s = p.place(&block(70, 10_300));
        assert_eq!((s.at, s.skip, s.jump), (10_300, 0, true));
        // From a frame on: what is before it stays.
        let mut p = started();
        p.clear(Some(10_600));
        let s = p.place(&block(70, 10_500));
        assert_eq!((s.at, s.skip, s.jump), (10_600, 100, true));
        // Of a frame after the end nothing is lost.
        let mut p = started();
        p.clear(Some(50_000));
        assert_eq!(p.place(&block(1, 11_200)).at, 11_200);
        let mut p = SyncPlan::new(RATE);
        p.clear(Some(5));
        assert_eq!(p.place(&block(1, 11_200)).at, 11_200);
    }

    #[test]
    fn late_blocks_do_not_stop_those_that_follow() {
        let mut p = SyncPlan::new(RATE);
        for n in 0..10 {
            let b = Block {
                floor: 12_000,
                ..block(n, 1200 * n)
            };
            assert_eq!(p.place(&b).skip, FRAMES);
        }
        let b = Block {
            floor: 12_000,
            ..block(10, 12_000)
        };
        assert_eq!(
            (p.place(&b).at, p.place(&block(11, 13_200)).jump),
            (12_000, false)
        );
    }

    #[test]
    fn a_time_of_another_world_is_not_queued() {
        for due in [i64::MIN, i64::MAX, 48_000 * 61] {
            let mut p = started();
            assert_eq!(p.place(&block(1, due)).skip, FRAMES, "{due}");
            // The next good one goes in its place.
            assert_eq!(p.place(&block(2, 12_400)).at, 12_400, "{due}");
        }
        let odd = Block {
            due: i64::MIN,
            server_us: i64::MAX,
            frames: usize::MAX,
            floor: i64::MAX,
        };
        for rate in [0, 1, u32::MAX] {
            let mut p = SyncPlan::new(rate);
            for b in [
                odd,
                Block {
                    due: i64::MAX,
                    ..odd
                },
                Block { frames: 0, ..odd },
                odd,
            ] {
                p.place(&b);
            }
        }
    }

    /// Plays for a while on an output whose crystal is off, with noise on the measure, and gives the
    /// worst error once settled (frames) and the most frames changed in a second.
    fn play(ppm: f64, frames: usize, begin_off: i64) -> (i64, i64) {
        let mut p = SyncPlan::new(RATE);
        let (mut worst, mut changed, mut most) = (0, 0, 0);
        let mut noise = 1u32;
        let per_second = i64::from(RATE) / frames as i64;
        for n in 0..per_second * 600 {
            let ideal = (n * frames as i64) as f64 * (1.0 + ppm / 1e6);
            let ideal = ideal as i64 + if n > 0 { begin_off } else { 0 };
            noise = noise.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let b = Block {
                due: ideal + i64::from(noise >> 16) % 5 - 2,
                server_us: n * frames as i64 * 1_000_000 / i64::from(RATE),
                frames,
                floor: ideal - 10_000,
            };
            let s = p.place(&b);
            assert_eq!(s.jump, n == 0, "block {n}");
            if n > per_second * 30 {
                worst = worst.max((s.at - ideal).abs());
            }
            if let Adjust::Drop(c) | Adjust::Repeat(c) = s.adjust {
                changed += c as i64;
            }
            if n % per_second == per_second - 1 {
                most = most.max(changed);
                changed = 0;
            }
        }
        (worst, most)
    }

    #[test]
    fn ten_minutes_with_crystals_that_differ() {
        for frames in [96, 480, 960, 1200, 4800] {
            for ppm in [0.0, 30.0, -30.0, 300.0, -300.0] {
                for begin_off in [0, 2000, -2000] {
                    let (worst, most) = play(ppm, frames, begin_off);
                    let what = format!("{ppm} ppm, {frames} frames, {begin_off}: {worst}, {most}");
                    // Half of the millisecond the specification asks for; never more than 0.5 %.
                    assert!(worst <= 24, "{what}");
                    assert!(most <= 240, "{what}");
                }
            }
        }
        // Good crystals: only what is needed.
        assert_eq!(play(0.0, FRAMES, 0).1, 0);
        assert!(play(30.0, FRAMES, 0).1 <= 3);
    }

    #[test]
    fn the_samples_of_a_step() {
        let render = |skip, adjust, pcm: &[i16], channels| {
            let step = Step {
                at: 0,
                skip,
                adjust,
                jump: false,
            };
            let mut out = Vec::new();
            step.render(pcm, channels, &mut out);
            out
        };
        let pcm: Vec<i16> = (0..8).collect();
        assert_eq!(render(0, Adjust::Keep, &pcm, 1), pcm);
        assert_eq!(render(3, Adjust::Keep, &pcm, 1), [3, 4, 5, 6, 7]);
        assert_eq!(render(0, Adjust::Drop(2), &pcm, 1), [0, 1, 3, 4, 5, 7]);
        assert_eq!(
            render(0, Adjust::Repeat(2), &pcm, 1),
            [0, 1, 2, 2, 3, 4, 5, 6, 6, 7]
        );
        // Whole frames, both channels together.
        assert_eq!(render(0, Adjust::Drop(1), &pcm, 2), [0, 1, 2, 3, 6, 7]);
        assert_eq!(render(1, Adjust::Repeat(1), &pcm[..5], 2), [2, 3, 2, 3]);
        assert_eq!(render(9, Adjust::Repeat(1), &pcm, 1), [0i16; 0]);
        assert_eq!(render(0, Adjust::Drop(99), &pcm, 1), [0i16; 0]);
        // As many as the plan counts on.
        let long = vec![0; FRAMES * 2];
        for n in 1..=6 {
            assert_eq!(render(0, Adjust::Drop(n), &long, 2).len(), (FRAMES - n) * 2);
            assert_eq!(
                render(0, Adjust::Repeat(n), &long, 2).len(),
                (FRAMES + n) * 2
            );
        }
    }
}
