// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The sunrise before an alarm (Timers and alarms → "Light before the alarm"): on the night's
//! layout, the character asleep, the screen turns slowly from the night to a warm morning and the
//! backlight goes from dim to bright. It is worked out again every second from the list of the
//! alarms, so one deleted, moved or switched off meanwhile takes its sunrise with it; what is
//! drawn changes every [`STEP`] seconds at most.

use super::*;

/// The light goes up this often, in seconds.
const STEP: f64 = 5.0;
/// The full light waits this long for the alarm to come on the screen.
const GRACE: i64 = 15;
/// A device woken this close to the start of a sunrise was woken for it (seconds).
const JUST_BEFORE: i64 = 30;

/// How far the sunrise of `minutes` before `ring` is at `now`: 0 at its start, 1 when it rings;
/// None outside it.
fn risen(now: f64, ring: i64, minutes: u32) -> Option<f32> {
    let length = minutes as f64 * 60.0;
    let gone = ((now - (ring as f64 - length)) / STEP).floor() * STEP;
    (length > 0.0 && gone >= 0.0).then(|| (gone / length).min(1.0) as f32)
}

/// The backlight at `t` (0 to 1) between two levels, even to the eye.
fn light(from: u32, to: u32, t: f32) -> u32 {
    let (a, b) = ((from.max(1) as f32).ln(), (to.max(1) as f32).ln());
    (a + (b - a) * t).exp().round() as u32
}

/// The sunrise as it is now.
#[derive(Debug, Default)]
pub(super) struct Sunrise {
    /// How far it is (None: no sunrise).
    at: Cell<Option<f32>>,
    /// Alarms up to this time (seconds since the epoch) have none any more: somebody is up.
    done_to: Cell<i64>,
}

impl Sunrise {
    pub(super) fn at(&self) -> Option<f32> {
        self.at.get()
    }
}

impl<S: Screen> Ui<S> {
    /// The next alarm with a sunrise to come or under way.
    fn sunrise_ring(&self, now: f64) -> Option<i64> {
        let after = (now as i64 - GRACE).max(self.sunrise.done_to.get());
        crate::alarms::Alarms::from_list(self.desk.borrow().alarms.clone()).next_ring(after)
    }

    /// Once a second; true if the light has changed.
    pub(super) fn tick_sunrise(&self) -> bool {
        if self.opts.demo.is_some() {
            return false;
        }
        let minutes = self.screen.get_alarm_manner().sunrise;
        let was = self.sunrise.at.get();
        if self.phase.get() == Phase::Ringing {
            // It has done its work; its light stays until the ringing is over.
            self.sunrise_over("ringing");
            return false;
        }
        let covered = super::super::webview::visible() || self.mirror_shown();
        let now = self.now();
        let at = (minutes > 0 && !covered && self.screen.get_page() == "home")
            .then(|| risen(now, self.sunrise_ring(now)?, minutes))
            .flatten()
            // A clock that is not right yet lights no bedroom at midnight.
            .filter(|_| self.time_for_tests.get().is_some() || crate::clock::settled());
        if at == was {
            return false;
        }
        if was.is_none() {
            log::info!(event = "sunrise", minutes = minutes; "sunrise: the light before the alarm begins");
            // Also with the screen put to sleep in the evening.
            self.motion.borrow_mut().awake.end_sleep();
        } else if at.is_none() {
            log::info!(event = "sunrise_over"; "sunrise: over");
        }
        self.sunrise.at.set(at);
        self.screen.set_sunrise(at.unwrap_or(0.0));
        true
    }

    /// Somebody is up (a touch, a key, the screen put to sleep) or the alarm rings: no light for
    /// the alarms whose sunrise has begun.
    pub(super) fn sunrise_over(&self, by: &str) {
        if self.sunrise.at.get().is_none() {
            return;
        }
        let minutes = self.screen.get_alarm_manner().sunrise as i64;
        let to = self.now() as i64 + minutes * 60;
        if self.sunrise.done_to.replace(to) < to - minutes * 60 {
            log::info!(event = "sunrise_done", by; "sunrise: no more of it ({by})");
        }
        if self.phase.get() != Phase::Ringing {
            self.sunrise.at.set(None);
            self.screen.set_sunrise(0.0);
        }
    }

    /// The backlight of the sunrise: from the dim level it would have (`dim`) to the full one.
    /// Small steps are set at once, a jump (the screen was bright a moment ago) fades.
    pub(super) fn sunrise_light(&self, dim: u32, full: u32, at: f32) {
        let level = light(dim, full.max(dim), at);
        let now = self.motion.borrow().backlight.current().unwrap_or(0);
        let near = now > 0 && (level as f32 / now as f32).ln().abs() < 0.1;
        if near && self.fade.get().is_none() {
            self.motion.borrow_mut().backlight.set_quiet(level);
        } else {
            self.backlight_to(level);
        }
    }

    /// The device woke by itself for a sunrise about to begin: no bright screen before it.
    pub(super) fn woken_for_sunrise(&self) -> bool {
        let minutes = self.screen.get_alarm_manner().sunrise as i64;
        let now = self.now();
        minutes > 0
            && self
                .sunrise_ring(now)
                .is_some_and(|r| (r - minutes * 60 - now as i64).abs() <= JUST_BEFORE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_the_minutes_before_to_the_alarm() {
        let at = |s: f64| risen(s, 10_000, 15);
        assert_eq!(at(9_099.0), None);
        assert_eq!(at(9_100.0), Some(0.0));
        assert_eq!(at(9_550.0), Some(0.5));
        // Every five seconds, not at each look.
        assert_eq!(at(9_550.0), at(9_554.9));
        assert!(at(9_555.0) > at(9_554.9));
        assert_eq!((at(10_000.0), at(10_014.0)), (Some(1.0), Some(1.0)));
        assert_eq!(risen(9_999.0, 10_000, 0), None);
    }

    #[test]
    fn the_light_grows_evenly_to_the_eye() {
        assert_eq!((light(40, 4000, 0.0), light(40, 4000, 0.5)), (40, 400));
        assert_eq!(light(40, 4000, 1.0), 4000);
        // The longest way in a quarter of an hour: no step anybody sees.
        let step = |n: i32| light(40, 4095, n as f32 / 180.0) as f32;
        assert!((40..180).all(|n| step(n + 1) / step(n) < 1.05));
    }
}
