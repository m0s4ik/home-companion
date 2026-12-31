// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! How clearly a device heard the wake word, as a number two devices can compare.
//!
//! How loud the word was says little: every microphone has its own gain. The word **over the
//! room's noise** says more, for the gain is in both and goes away. It is not the distance: next
//! to a television a device hears worse, also from close by, and it would hear the sentence worse
//! too.
//!
//! The device's own music is not the room's noise, so [`RoomFloor`] stands still while it plays,
//! and what it was just before the word is taken away from the word. What is left errs, mostly down
//! (the table is in the tests): a device that plays hears worse anyway.

use std::collections::VecDeque;

/// [`Score::flags`]: the microphone's gain is automatic: it presses the word and the noise
/// differently, and the score is worth less.
pub const AGC: u8 = 1;
/// The device was playing: its own music was taken out of the score (for the journal).
pub const PLAYING: u8 = 2;
/// The device was already answering ([`super::Nearest`]).
pub const BUSY: u8 = 4;

/// The highest score, in tenths of a dB.
pub const SCORE_MAX: i16 = 600;

const FRAME: usize = audio::FRAME_SAMPLES;
/// The word is in the last 1.2 s before a detection.
const WORD_FRAMES: usize = 60;
/// Its loudest 0.2 s are its level.
const LOUDEST: usize = 10;
/// 32768², the power of 0 dBFS as [`audio::Level`] has it.
const FULL: f64 = 32768.0 * 32768.0;

/// A kind of microphone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MicCal {
    /// Its own noise, in dBFS. In a silent room what is heard is the microphone, not the room, and
    /// that is not to be compared: the room is never taken as quieter than this.
    pub floor_dbfs: f32,
    /// Added to the score, for microphones that hear the same word more or less clearly.
    pub offset_db: f32,
    pub agc: bool,
}

impl Default for MicCal {
    fn default() -> MicCal {
        MicCal {
            floor_dbfs: -75.0,
            offset_db: 0.0,
            agc: false,
        }
    }
}

/// A score, and what it was made of (dBFS, for the journal).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Score {
    /// Tenths of a dB, 0 to [`SCORE_MAX`].
    pub db10: i16,
    pub flags: u8,
    /// The word's loudest moments.
    pub word: f32,
    /// What was taken away from it: the quiet moments, or the device's own music before the word.
    pub now: f32,
    /// The room without the device's own music, as used.
    pub room: f32,
}

impl Score {
    pub fn db(&self) -> f32 {
        self.db10 as f32 / 10.0
    }

    /// For the recordings' json.
    pub fn json(&self) -> serde_json::Value {
        let r = |x: f32| (x as f64 * 10.0).round() / 10.0;
        serde_json::json!({
            "db": r(self.db()), "word_dbfs": r(self.word), "now_dbfs": r(self.now),
            "room_dbfs": r(self.room), "flags": self.flags,
        })
    }
}

fn db(power: f64) -> f32 {
    (10.0 * (power / FULL).max(1e-12).log10()) as f32
}

fn power(dbfs: f32) -> f64 {
    FULL * 10f64.powf(dbfs as f64 / 10.0)
}

/// A frame's mean power, without its constant part.
fn frame_power(f: &[i16]) -> f64 {
    let n = f.len() as f64;
    let (sum, sq) = f.iter().fold((0i64, 0i64), |(s, q), &x| {
        (s + x as i64, q + x as i64 * x as i64)
    });
    (sq as f64 / n - (sum as f64 / n).powi(2)).max(0.0)
}

/// The mean of the loudest sixth of the frames ([`LOUDEST`] of the word's).
fn loudest(frames: &[f64]) -> f64 {
    let mut f = frames.to_vec();
    f.sort_by(|a, b| b.total_cmp(a));
    f.truncate((f.len() * LOUDEST).div_ceil(WORD_FRAMES));
    f.iter().sum::<f64>() / f.len().max(1) as f64
}

/// The score of the audio that ends with a detection (2 s, 16 kHz mono). `room`: the room's level
/// ([`RoomFloor::dbfs`]), None when not known: then what is under the word.
pub fn score(samples: &[i16], room: Option<f32>, playing: bool, cal: &MicCal) -> Score {
    // The whole frames that end with the audio.
    let mut p: Vec<f64> = samples.rchunks_exact(FRAME).map(frame_power).collect();
    let mut flags = 0;
    if cal.agc {
        flags |= AGC;
    }
    if playing {
        flags |= PLAYING;
    }
    // The last frames first.
    let (word, before) = p.split_at(p.len().min(WORD_FRAMES));
    let (loudest, before) = (loudest(word), (!before.is_empty()).then(|| loudest(before)));
    p.sort_by(f64::total_cmp);
    let quiet = p.get(p.len() / 5).copied().unwrap_or(0.0);
    // The device's own music is as loud under the word as it was before it: the same measure of
    // both. The room's noise is steady, and before the word somebody may have spoken.
    let now = before.filter(|_| playing).unwrap_or(quiet);
    let floor = power(cal.floor_dbfs);
    let room = room.map_or(quiet, power).max(floor);
    // Never less than a little of what is under it: a word that woke the device was there.
    let word = (loudest - now).max(0.05 * now).max(1e-6);
    let s = 10.0 * (word / room).log10() + cal.offset_db as f64;
    Score {
        // A NaN (an absurd calibration) becomes 0.
        db10: (s * 10.0).round().clamp(0.0, SCORE_MAX as f64) as i16,
        flags,
        word: db(loudest),
        now: db(now),
        room: db(room),
    }
}

/// The room's level without the device's own sounds: the quietest frame of every second, the
/// median of the last 30 such seconds. A second in which the device played does not count.
///
/// It runs in the wake word thread, all day: a comparison a frame, the rest once a second or only
/// at a detection.
#[derive(Debug)]
pub struct RoomFloor {
    seconds: VecDeque<f32>,
    quietest: f32,
    frames: u32,
    played: bool,
}

const SECOND: u32 = 1000 / audio::FRAME_MS;
const SECONDS: usize = 30;
/// Under this it is no room but a microphone switched off, which gives zeros.
const OFF_DBFS: f32 = -110.0;

impl Default for RoomFloor {
    fn default() -> RoomFloor {
        RoomFloor {
            seconds: VecDeque::with_capacity(SECONDS),
            quietest: f32::INFINITY,
            frames: 0,
            played: false,
        }
    }
}

impl RoomFloor {
    /// A frame's level (dBFS), and whether the device plays.
    pub fn push(&mut self, level: f32, playing: bool) {
        self.quietest = self.quietest.min(level);
        self.played |= playing;
        self.frames += 1;
        if self.frames < SECOND {
            return;
        }
        if !self.played && self.quietest > OFF_DBFS {
            if self.seconds.len() == SECONDS {
                self.seconds.pop_front();
            }
            self.seconds.push_back(self.quietest);
        }
        (self.quietest, self.frames, self.played) = (f32::INFINITY, 0, false);
    }

    /// None: no second heard yet.
    pub fn dbfs(&self) -> Option<f32> {
        let mut s: Vec<f32> = self.seconds.iter().copied().collect();
        s.sort_by(f32::total_cmp);
        s.get(s.len() / 2).copied()
    }
}

#[cfg(test)]
mod tests;
