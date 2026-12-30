// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! From the blocks of a server to the loudspeaker: each at the frame of the output its time asks for.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use ::sendspin::msg::Format;
use ::sendspin::session::Moment;
use ::sendspin::sync::{Adjust, Block, SyncPlan};
use audio::{Gain, Player, TimedStream, raw_micros};

/// The audio a server may keep here, in bytes as it sends them: 5.4 s in mono.
pub const BUFFER: usize = 512 * 1024;
/// The stream holds a little more: what is on its way, the output's own delay.
const SPARE: Duration = Duration::from_millis(500);
/// What a block that waits costs besides its samples.
const BLOCK_COST: usize = 64;
/// How soon a block may be written, in fractions of a second: the period being mixed ends meanwhile.
const MARGIN: u32 = 200;

/// Why the music is lower, or silent.
#[derive(Debug, Clone, Copy)]
#[repr(u8)]
pub enum Why {
    /// The character listens or speaks, something rings.
    Ducked = 1,
    /// The server says so.
    Muted = 2,
    /// Somebody here asked for silence, whatever the server does.
    Held = 4,
}

/// How loud the music is. The handle sets it as well as the thread: whoever speaks over the music does
/// not wait for a thread that may be looking up a name or writing to the disk.
pub struct Level {
    gain: Gain,
    /// The gain under the character.
    duck: f32,
    /// The [`Why`]s in force.
    now: AtomicU8,
}

impl Level {
    pub fn new(duck: f32) -> Level {
        Level {
            gain: Gain::default(),
            duck,
            now: AtomicU8::new(0),
        }
    }

    pub fn set(&self, why: Why, on: bool) {
        let why = why as u8;
        if on {
            self.now.fetch_or(why, Ordering::SeqCst);
        } else {
            self.now.fetch_and(!why, Ordering::SeqCst);
        }
        // Two threads may be here: the last to leave has seen what the other set.
        loop {
            let now = self.now.load(Ordering::SeqCst);
            let has = |w: Why| now & w as u8 != 0;
            self.gain.set(if has(Why::Muted) || has(Why::Held) {
                0.0
            } else if has(Why::Ducked) {
                self.duck
            } else {
                1.0
            });
            if self.now.load(Ordering::SeqCst) == now {
                return;
            }
        }
    }

    pub fn is(&self, why: Why) -> bool {
        self.now.load(Ordering::SeqCst) & why as u8 != 0
    }

    #[cfg(test)]
    pub fn gain(&self) -> f32 {
        self.gain.get()
    }
}

pub struct Output {
    player: Player,
    latency_us: i64,
    level: Arc<Level>,
    live: Option<Live>,
    /// When the last audio came.
    heard_at: i64,
}

/// So long after its last audio, with nothing queued, a stream is silent, in microseconds.
const QUIET: i64 = 1_000_000;

struct Live {
    stream: TimedStream,
    plan: SyncPlan,
    channels: usize,
    /// Blocks that came before the output's clock was known (the pcm was closed), and what they weigh.
    waiting: VecDeque<(Moment, Vec<i16>)>,
    weight: usize,
    scratch: Vec<i16>,
    counts: Counts,
}

/// For the journal, at the end of a stream.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub blocks: u64,
    /// Frames thrown away: late, too far ahead or too many.
    pub lost: u64,
    /// Breaks in the line, the start included.
    pub jumps: u64,
    /// Frames left out or doubled to stay in time.
    pub adjusted: u64,
}

/// 16 bits, little endian, to mono.
fn mono(pcm: &[u8], channels: usize) -> Vec<i16> {
    let sample = |b: &[u8]| i32::from(i16::from_le_bytes([b[0], b[1]]));
    pcm.chunks_exact(2 * channels)
        .map(|f| (f.chunks_exact(2).map(sample).sum::<i32>() / channels as i32) as i16)
        .collect()
}

fn weight(samples: &[i16]) -> usize {
    size_of_val(samples) + BLOCK_COST
}

impl Output {
    pub fn new(player: Player, latency_ms: u16, level: Arc<Level>) -> Output {
        Output {
            player,
            latency_us: i64::from(latency_ms) * 1000,
            level,
            live: None,
            heard_at: i64::MIN,
        }
    }

    /// Until when there is music, as far as is known now; None: there is none. An open stream is not
    /// enough: a server may leave it open and send nothing.
    pub fn until(&self, now: i64) -> Option<i64> {
        let l = self.live.as_ref().filter(|_| !self.level.is(Why::Held))?;
        let queued = now + l.stream.queued().as_micros() as i64;
        let end = queued.max(self.heard_at.saturating_add(QUIET));
        (end > now).then_some(end)
    }

    /// Something is to be heard.
    pub fn sounds(&self, now: i64) -> bool {
        self.until(now).is_some() && !self.level.is(Why::Muted)
    }

    /// Audio of this format comes; what is queued stays.
    pub fn start(&mut self, f: &Format) {
        let channels = usize::from(f.channels.max(1));
        if let Some(l) = &mut self.live {
            l.channels = channels;
            return;
        }
        let mono = BUFFER as f64 / 2.0 / f64::from(f.sample_rate.max(1));
        let capacity = Duration::from_secs_f64(mono) + SPARE;
        let stream = self.player.open_timed_stream(capacity, &self.level.gain);
        if stream.rate() != f.sample_rate {
            // Only a simulator's sound card: the offer is for the device's 48 kHz.
            log::warn!(event = "sendspin_rate"; "Music Assistant: the output is at {} Hz, the music at {}", stream.rate(), f.sample_rate);
        }
        self.heard_at = i64::MIN;
        self.live = Some(Live {
            plan: SyncPlan::new(stream.rate()),
            stream,
            channels,
            waiting: VecDeque::new(),
            weight: 0,
            scratch: Vec::new(),
            counts: Counts::default(),
        });
    }

    pub fn audio(&mut self, at: Moment, pcm: &[u8]) {
        let Some(l) = &mut self.live else {
            return;
        };
        let samples = mono(pcm, l.channels);
        l.weight += weight(&samples);
        l.waiting.push_back((at, samples));
        l.counts.blocks += 1;
        self.heard_at = raw_micros();
        self.pump();
        // The oldest is the one that will be late.
        let Some(l) = &mut self.live else {
            return;
        };
        while l.weight > BUFFER {
            let Some((_, old)) = l.waiting.pop_front() else {
                break;
            };
            l.weight -= weight(&old);
            l.counts.lost += old.len() as u64;
        }
    }

    /// Blocks wait for the output's clock: [`Output::pump`] has to be called again soon.
    pub fn waits(&self) -> bool {
        self.live.as_ref().is_some_and(|l| !l.waiting.is_empty())
    }

    /// Puts in line what waits, once the output's clock is known. True: something still waits.
    pub fn pump(&mut self) -> bool {
        let Some(l) = &mut self.live else {
            return false;
        };
        while let Some((at, samples)) = l.waiting.front() {
            // Asked again for each: a turn may have many, but usually has one.
            let Some(clock) = self.player.output_clock() else {
                return true;
            };
            let floor = l.stream.floor() + u64::from(l.stream.rate() / MARGIN);
            let step = l.plan.place(&Block {
                due: clock.frame_at(at.local_us.saturating_sub(self.latency_us)),
                server_us: at.server_us,
                frames: samples.len(),
                floor: i64::try_from(floor).unwrap_or(i64::MAX),
            });
            l.scratch.clear();
            step.render(samples, 1, &mut l.scratch);
            let frame = u64::try_from(step.at).unwrap_or(0);
            let taken = l.stream.push_at(frame, &l.scratch);
            l.counts.lost += (step.skip + l.scratch.len() - taken) as u64;
            l.counts.jumps += u64::from(step.jump);
            l.counts.adjusted += match step.adjust {
                Adjust::Keep => 0,
                Adjust::Drop(n) | Adjust::Repeat(n) => n as u64,
            };
            l.weight -= weight(samples);
            l.waiting.pop_front();
        }
        false
    }

    /// Throws away what is queued, all or from a moment on.
    pub fn clear(&mut self, from: Option<Moment>) {
        let Some(l) = &mut self.live else {
            return;
        };
        let clock = self.player.output_clock();
        match from.zip(clock) {
            Some((m, clock)) => {
                let frame = clock.frame_at(m.local_us.saturating_sub(self.latency_us));
                l.stream.clear_from(u64::try_from(frame).unwrap_or(0));
                l.plan.clear(Some(frame));
            }
            None => {
                l.stream.clear();
                l.plan.clear(None);
            }
        }
        l.waiting
            .retain(|(at, _)| from.is_some_and(|m| at.server_us < m.server_us));
        l.weight = l.waiting.iter().map(|(_, s)| weight(s)).sum();
    }

    /// The stream is over: silence in some milliseconds.
    pub fn end(&mut self) {
        if let Some(l) = self.live.take() {
            let c = l.counts;
            log::info!(event = "sendspin_audio", blocks = c.blocks, lost = c.lost, jumps = c.jumps, adjusted = c.adjusted; "Music Assistant: end of the audio: {} blocks, {} frames lost, {} jumps, {} frames adjusted", c.blocks, c.lost, c.jumps, c.adjusted);
            l.stream.abort();
        }
    }
}

/// After a panic too: what is queued does not play on.
impl Drop for Output {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio::{Audio, AudioConfig, Backend};

    /// An output whose pcm is closed until something plays, so its clock is not known at first.
    fn closed() -> (Audio, Output) {
        let a = Audio::start(
            &AudioConfig {
                backend: Backend::Null,
                realtime: false,
                keep_open: false,
                idle_close: Duration::from_millis(20),
                ..AudioConfig::default()
            },
            Box::new(|_| {}),
        )
        .unwrap();
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while a.stats().pcm_open {
            assert!(std::time::Instant::now() < end);
            std::thread::sleep(Duration::from_millis(5));
        }
        let o = Output::new(a.player(), 0, Arc::new(Level::new(0.2)));
        (a, o)
    }

    fn at(us: i64) -> Moment {
        Moment {
            server_us: us,
            local_us: us,
        }
    }

    #[test]
    fn two_channels_become_one() {
        let pcm: Vec<u8> = [100i16, 300, i16::MIN, i16::MIN, -5, 5]
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        assert_eq!(mono(&pcm, 2), [200, i16::MIN, 0]);
        assert_eq!(mono(&pcm[..5], 1), [100, 300]);
    }

    #[test]
    fn what_comes_before_the_clock_waits_and_has_a_limit() {
        let (a, mut o) = closed();
        o.audio(at(0), &[0; 100]);
        let now = raw_micros();
        assert!(!o.sounds(now) && !o.pump(), "no stream");
        o.start(&Format::MONO);
        assert!(!o.sounds(now), "no audio");
        // Faster than the card opens: a hundred seconds of it, then blocks of one sample.
        for n in 0..4000 {
            o.audio(at(now + 500_000 + n * 25_000), &[0; 2400]);
        }
        let later = raw_micros();
        assert!(o.sounds(later));
        // Never longer than what it may keep, whether the card has opened meanwhile or not.
        assert!(o.until(later).unwrap() < later + 7_000_000);
        let l = o.live.as_ref().unwrap();
        assert!(l.weight <= BUFFER && l.waiting.len() <= BUFFER / 2400);
        for n in 0..20_000 {
            o.audio(at(now + n * 21), &[0; 2]);
        }
        let l = o.live.as_ref().unwrap();
        assert!(l.weight <= BUFFER && l.waiting.len() <= BUFFER / BLOCK_COST);
        o.clear(None);
        let l = o.live.as_ref().unwrap();
        assert_eq!((l.weight, l.waiting.len()), (0, 0));

        let end = std::time::Instant::now() + Duration::from_secs(5);
        while !o.live.as_ref().unwrap().stream.queued().is_zero() {
            assert!(std::time::Instant::now() < end, "still queued");
            std::thread::sleep(Duration::from_millis(5));
        }
        // Open, with nothing queued and nothing more coming: silent after a moment.
        let now = raw_micros();
        assert!(o.sounds(now) && !o.sounds(now + QUIET));
        o.audio(at(raw_micros() + 400_000), &[0; 2400]);
        while o.pump() {
            assert!(std::time::Instant::now() < end, "no clock");
            std::thread::sleep(Duration::from_millis(5));
        }
        let l = o.live.as_ref().unwrap();
        assert!(l.weight == 0 && l.stream.queued() > Duration::from_millis(100));
        o.end();
        assert!(!o.sounds(raw_micros()));
        a.stop();
    }

    #[test]
    fn dropped_it_is_silent() {
        let (a, mut o) = closed();
        o.start(&Format::MONO);
        o.audio(at(raw_micros() + 5_000_000), &[1; 2400]);
        let end = std::time::Instant::now() + Duration::from_secs(4);
        while o.pump() {
            assert!(std::time::Instant::now() < end, "no clock");
            std::thread::sleep(Duration::from_millis(5));
        }
        let id = o.live.as_ref().unwrap().stream.id();
        drop(o);
        while a.player().is_active(id) {
            assert!(std::time::Instant::now() < end, "it plays on");
            std::thread::sleep(Duration::from_millis(5));
        }
        a.stop();
    }

    #[test]
    fn the_gain_is_the_least_that_is_asked() {
        let l = Level::new(0.2);
        assert_eq!(l.gain(), 1.0);
        l.set(Why::Ducked, true);
        assert_eq!(l.gain(), 0.2);
        l.set(Why::Muted, true);
        assert_eq!(l.gain(), 0.0);
        l.set(Why::Muted, false);
        assert_eq!(l.gain(), 0.2);
        l.set(Why::Ducked, false);
        assert_eq!(l.gain(), 1.0);
    }
}
