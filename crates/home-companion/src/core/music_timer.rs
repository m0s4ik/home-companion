// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! "Turn off the radio in half an hour": one timer for the music that plays, whichever it is (the
//! radio, AirPlay, Music Assistant). The background sounds have their own (crate::sounds). It ends
//! with the music; another station keeps it; a restart does not.

use super::*;

/// The timer that runs.
#[derive(Debug, Clone, Copy)]
pub(super) struct MusicTimer {
    at: Instant,
    minutes: u32,
}

/// The timer as the screen shows it, in minutes: as it was set, and what is left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MusicOff {
    pub minutes: u32,
    pub left: u32,
}

/// The longest, in minutes.
pub const MAX_MUSIC_TIMER: u32 = 180;

/// How often the radio gets softer as it fades out.
const FADE_STEP: Duration = Duration::from_millis(200);

/// How loud the radio is with `left` to go, fading over the last `fade`.
fn faded(left: Duration, fade: Duration) -> f32 {
    if left >= fade {
        return 1.0;
    }
    left.as_secs_f32() / fade.as_secs_f32()
}

impl Core {
    /// Music sounds: not the background sounds.
    pub(super) fn music_plays(&self) -> bool {
        self.d.radio.as_ref().is_some_and(|r| r.sounding())
            || self.d.music.as_ref().is_some_and(|m| m.playing())
            || self.sendspin_sounds()
    }

    /// The last this much of the timer the radio fades.
    fn music_fade(&self) -> Duration {
        self.cfg.music_minute / 6
    }

    /// The music goes off after so many minutes; None (or none): it stays on. False: nothing plays.
    pub(super) fn set_music_timer(&mut self, minutes: Option<u32>) -> bool {
        let minutes = minutes.filter(|m| *m > 0).map(|m| m.min(MAX_MUSIC_TIMER));
        let plays = self.music_plays();
        if minutes.is_some() && !plays {
            return false;
        }
        let had = self.music_timer.is_some();
        self.music_timer = minutes.map(|minutes| MusicTimer {
            at: Instant::now() + self.cfg.music_minute * minutes,
            minutes,
        });
        log::info!(event = "music_timer", minutes = minutes.unwrap_or(0); "music: off in {minutes:?} minutes");
        self.fade_radio();
        self.show_music_timer();
        plays || had
    }

    /// The timer to the screen, when it changed.
    fn show_music_timer(&mut self) {
        let shown = self.music_timer.map(|t| {
            let left = t.at.saturating_duration_since(Instant::now());
            let left = left.as_secs_f64() / self.cfg.music_minute.as_secs_f64();
            MusicOff {
                minutes: t.minutes,
                left: (left.ceil() as u32).clamp(1, t.minutes),
            }
        });
        if shown != self.music_off_shown {
            self.music_off_shown = shown;
            self.ui(UiCommand::MusicTimer(shown));
        }
    }

    /// The radio as loud as the timer wants it now.
    fn fade_radio(&self) {
        if let Some(r) = &self.d.radio {
            let left = |t: MusicTimer| t.at.saturating_duration_since(Instant::now());
            r.fade((self.music_timer).map_or(1.0, |t| faded(left(t), self.music_fade())));
        }
    }

    /// When the timer has something to do.
    pub(super) fn music_timer_deadline(&self) -> Option<Instant> {
        let at = self.music_timer?.at;
        let now = Instant::now();
        let radio = self.d.radio.as_ref().is_some_and(|r| r.sounding());
        Some(match at.checked_sub(self.music_fade()) {
            Some(fades) if radio && now >= fades => at.min(now + FADE_STEP),
            Some(fades) if radio => fades,
            _ => at,
        })
    }

    pub(super) fn music_timer_step(&mut self) {
        let Some(t) = self.music_timer else { return };
        if Instant::now() < t.at {
            self.fade_radio();
            return;
        }
        log::info!(event = "music_timer", over = true; "music: its time is up");
        self.music_timer = None;
        if self.radio_is_music() {
            self.radio_command(crate::radio::Command::Stop);
        }
        self.quiet_music();
        self.fade_radio();
        self.show_music_timer();
    }

    /// The timer ends with the music it was for; what is left on the screen (once a second).
    pub(super) fn music_timer_ends(&mut self) {
        let current = self.shown_music().is_some();
        if self.music_timer.is_some() && !current {
            log::info!(event = "music_timer", over = true; "music: it is off already");
            self.music_timer = None;
            self.fade_radio();
        }
        self.show_music_timer();
    }

    /// AirPlay's music, or Music Assistant's, silent as with Stop at home. False: neither plays.
    pub(super) fn quiet_music(&mut self) -> bool {
        if let Some(m) = self.d.music.as_ref().filter(|m| m.playing()) {
            m.mute();
        } else if self.sendspin_sounds() {
            self.sendspin_remote(crate::airplay::Remote::Pause);
        } else {
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_radio_fades_over_its_last_seconds() {
        let at = |s| faded(Duration::from_secs(s), Duration::from_secs(10));
        assert_eq!((at(1800), at(10), at(5), at(0)), (1.0, 1.0, 0.5, 0.0));
    }
}
