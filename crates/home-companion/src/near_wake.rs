// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! A wake word almost heard under the device's own music: the music goes down for a moment, so
//! saying it again is heard.
//!
//! Without echo cancelling the microphones hear the radio much louder than a person across the
//! room, and "Okay Alfred" said over it often scores just under the cutoff (a near miss, see
//! `wakeword::Detector::take_near`). Lowering the cutoff would let the radio's own voices wake the
//! device; lowering the music for a few seconds lets the person's second try through at the
//! cutoff as it is. The idea is TECHO5's (github.com/HuskerMinion/techo5, MIT,
//! `echod/internal/feature/detect/nearmiss.go`); the numbers below start from theirs.
//!
//! A talk station makes near misses by itself. So a duck that no wake word followed makes the
//! next one wait twice as long (6 s, 12 s, ... up to 5 minutes), and a wake word puts the wait
//! back to the first value: music is not pumped up and down by a voice on the radio.

use std::time::{Duration, Instant};

/// How long the music stays down after a near miss.
pub const DUCK: Duration = Duration::from_secs(4);
/// The shortest time from one duck to the next.
pub const EVERY: Duration = Duration::from_secs(6);
/// The longest, after ducks that nothing followed.
pub const EVERY_MAX: Duration = Duration::from_secs(300);

#[derive(Debug)]
pub struct NearWake {
    until: Option<Instant>,
    /// When the last duck began.
    last: Option<Instant>,
    every: Duration,
}

impl Default for NearWake {
    fn default() -> Self {
        Self {
            until: None,
            last: None,
            every: EVERY,
        }
    }
}

impl NearWake {
    /// A near miss at `now`. True = the music goes down now (until `deadline`). Only when
    /// something `sounds` and the device is `idle` (no conversation, nothing ringing: music is
    /// down then anyway).
    pub fn near(&mut self, now: Instant, sounds: bool, idle: bool) -> bool {
        if !sounds || !idle || self.until.is_some() {
            return false;
        }
        if let Some(last) = self.last {
            if now < last + self.every {
                return false;
            }
            // The duck before this one brought no wake word.
            self.every = (self.every * 2).min(EVERY_MAX);
        }
        self.last = Some(now);
        self.until = Some(now + DUCK);
        true
    }

    /// A wake word was heard: the duck did its job (or was not needed); it ends here, the
    /// conversation keeps the music down by itself.
    pub fn woke(&mut self) {
        self.until = None;
        self.last = None;
        self.every = EVERY;
    }

    /// The music is down for a near miss.
    pub fn active(&self) -> bool {
        self.until.is_some()
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.until
    }

    /// True once, when the duck's time is over: the music comes back.
    pub fn expire(&mut self, now: Instant) -> bool {
        if self.until.is_some_and(|t| now >= t) {
            self.until = None;
            return true;
        }
        false
    }

    /// The wait in force before the next duck.
    pub fn every(&self) -> Duration {
        self.every
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn a_near_miss_under_music_ducks_for_four_seconds() {
        let (mut n, t) = (NearWake::default(), Instant::now());
        assert!(n.near(t, true, true));
        assert!(n.active());
        assert!(!n.expire(t + s(3)));
        assert!(n.expire(t + s(4)));
        assert!(!n.active());
        assert!(!n.expire(t + s(5)), "once");
    }

    #[test]
    fn nothing_without_music_or_in_a_conversation() {
        let (mut n, t) = (NearWake::default(), Instant::now());
        assert!(!n.near(t, false, true));
        assert!(!n.near(t, true, false));
        assert!(!n.active());
        // Neither counted as a duck: the next one is not made to wait.
        assert!(n.near(t + s(1), true, true));
    }

    #[test]
    fn a_talk_station_does_not_pump_the_music() {
        let (mut n, t) = (NearWake::default(), Instant::now());
        assert!(n.near(t, true, true));
        n.expire(t + s(4));
        assert!(
            !n.near(t + s(5), true, true),
            "inside the first six seconds"
        );
        // Each duck that no wake word followed doubles the wait: 12 s, 24 s, ...
        assert!(n.near(t + s(6), true, true));
        assert_eq!(n.every(), s(12));
        n.expire(t + s(10));
        assert!(!n.near(t + s(17), true, true));
        assert!(n.near(t + s(18), true, true));
        assert_eq!(n.every(), s(24));
        // ... and never past five minutes.
        let mut at = t + s(18);
        for _ in 0..12 {
            n.expire(at + DUCK);
            at += n.every();
            assert!(n.near(at, true, true));
        }
        assert_eq!(n.every(), EVERY_MAX);
    }

    #[test]
    fn a_wake_word_ends_the_duck_and_the_waiting() {
        let (mut n, t) = (NearWake::default(), Instant::now());
        assert!(n.near(t, true, true));
        n.expire(t + s(4));
        assert!(n.near(t + s(6), true, true));
        n.woke();
        assert!(!n.active());
        assert_eq!(n.every(), EVERY);
        assert!(n.near(t + s(7), true, true), "right away after a wake word");
    }
}
