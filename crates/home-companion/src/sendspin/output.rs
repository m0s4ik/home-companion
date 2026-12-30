// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! From the blocks of a server to the loudspeaker: each at the frame of the output its time asks for.

use std::collections::VecDeque;
use std::time::Duration;

use ::sendspin::msg::Format;
use ::sendspin::session::Moment;
use ::sendspin::sync::{Adjust, Block, SyncPlan};
use audio::{Player, TimedStream};

/// The audio a server may keep here, in bytes as it sends them: 5.4 s in mono.
pub const BUFFER: usize = 512 * 1024;
/// The stream holds a little more: what is on its way, the output's own delay.
const SPARE: Duration = Duration::from_millis(500);
/// What a block that waits costs besides its samples.
const BLOCK_COST: usize = 64;
/// How soon a block may be written, in fractions of a second: the period being mixed ends meanwhile.
const MARGIN: u32 = 200;

pub struct Output {
    player: Player,
    latency_us: i64,
    duck: f32,
    ducked: bool,
    muted: bool,
    live: Option<Live>,
}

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
    pub fn new(player: Player, latency_ms: u16, duck: f32) -> Output {
        Output {
            player,
            latency_us: i64::from(latency_ms) * 1000,
            duck,
            ducked: false,
            muted: false,
            live: None,
        }
    }

    fn gain(&self) -> f32 {
        match (self.muted, self.ducked) {
            (true, _) => 0.0,
            (_, true) => self.duck,
            _ => 1.0,
        }
    }

    pub fn duck(&mut self, on: bool) {
        self.ducked = on;
        self.set_gain();
    }

    pub fn mute(&mut self, on: bool) {
        self.muted = on;
        self.set_gain();
    }

    fn set_gain(&self) {
        if let Some(l) = &self.live {
            l.stream.set_gain(self.gain());
        }
    }

    /// Something is to be heard.
    pub fn sounds(&self) -> bool {
        self.live.is_some() && !self.muted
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
        let stream = self.player.open_timed_stream(capacity);
        stream.set_gain(self.gain());
        if stream.rate() != f.sample_rate {
            // Only a simulator's sound card: the offer is for the device's 48 kHz.
            log::warn!(event = "sendspin_rate"; "Music Assistant: the output is at {} Hz, the music at {}", stream.rate(), f.sample_rate);
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use audio::{Audio, AudioConfig, Backend, raw_micros};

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
        let o = Output::new(a.player(), 0, 0.2);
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
        assert!(!o.sounds() && !o.pump(), "no stream");
        o.start(&Format::MONO);
        assert!(o.sounds());
        let now = raw_micros();
        // Faster than the card opens: a hundred seconds of it, then blocks of one sample.
        for n in 0..4000 {
            o.audio(at(now + 500_000 + n * 25_000), &[0; 2400]);
        }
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
        o.audio(at(raw_micros() + 400_000), &[0; 2400]);
        while o.pump() {
            assert!(std::time::Instant::now() < end, "no clock");
            std::thread::sleep(Duration::from_millis(5));
        }
        let l = o.live.as_ref().unwrap();
        assert!(l.weight == 0 && l.stream.queued() > Duration::from_millis(100));
        o.end();
        assert!(!o.sounds());
        a.stop();
    }

    #[test]
    fn the_gain_is_the_least_that_is_asked() {
        let (a, mut o) = closed();
        assert_eq!(o.gain(), 1.0);
        o.duck(true);
        assert_eq!(o.gain(), 0.2);
        o.mute(true);
        o.start(&Format::STEREO);
        assert_eq!((o.gain(), o.sounds()), (0.0, false));
        o.duck(false);
        o.mute(false);
        assert_eq!((o.gain(), o.sounds()), (1.0, true));
        a.stop();
    }
}
