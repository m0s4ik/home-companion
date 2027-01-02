// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The sunrise before an alarm (Timers and alarms → "Light before the alarm"): on the night's
//! layout, the character asleep, the screen turns slowly from the night to a warm morning and the
//! backlight goes from dim to bright. It is worked out again every second from the list of the
//! alarms, so one deleted, moved or switched off meanwhile takes its sunrise with it; what is
//! drawn changes every [`STEP`] seconds at most.
//!
//! What it looks like is a landscape behind everything, the character cut out in front of it
//! (ui/dawn.rs). It stays while the alarm rings, and goes with it: any other page and the
//! conversation have the plain ground their pictures are painted on.

use super::super::dawn::{Cutout, Landscape, Place};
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
#[derive(Default)]
pub(super) struct Sunrise {
    /// How far it is (None: no sunrise).
    at: Cell<Option<f32>>,
    /// Alarms up to this time (seconds since the epoch) have none any more: somebody is up.
    done_to: Cell<i64>,
    /// The landscape, made when it is first seen and let go with the sunrise.
    land: RefCell<Option<Landscape>>,
    /// What the screen shows of it: how far, and whether the character is cut out.
    drawn: Cell<Option<(f32, bool)>>,
    /// The window's size it was drawn for.
    drawn_size: Cell<(u32, u32)>,
    /// The character's cut-out, loaded with the sunrise.
    cut: RefCell<Cut>,
}

#[derive(Default)]
enum Cut {
    #[default]
    None,
    Loading(Receiver<Result<Cutout, String>>),
    Ready(Cutout),
    /// It could not be read.
    Broken,
}

impl Sunrise {
    pub(super) fn at(&self) -> Option<f32> {
        self.at.get()
    }

    /// Drawn as it is at `at` (the demos).
    pub(super) fn hold(&self, at: f32) {
        self.at.set(Some(at));
    }

    #[cfg(test)]
    pub(super) fn empty(&self) -> bool {
        self.land.borrow().is_none() && matches!(*self.cut.borrow(), Cut::None)
    }

    /// As before the first one.
    #[cfg(test)]
    pub(super) fn forget(&self) {
        self.done_to.set(0);
    }

    /// The landscape is on the screen.
    pub(super) fn seen(&self) -> bool {
        self.drawn.get().is_some()
    }

    /// On the screen with the character cut out: how far it is.
    pub(super) fn cut_out(&self) -> Option<f32> {
        self.drawn.get().filter(|d| d.1).map(|d| d.0)
    }

    /// The frame `index` of the clip's sheet for the landscape on the screen.
    pub(super) fn figure(
        &self,
        clip: &Clip,
        index: u32,
        pixels: &[u8],
        plate: Rgb,
    ) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
        let t = self.cut_out()?;
        let cut = self.cut.borrow();
        let Cut::Ready(cut) = &*cut else { return None };
        // The night's clips are drawn at 60 %, but for the way there and back.
        let into = (index as f32 / 79.0).min(1.0);
        let own = match clip.anim.name.as_str() {
            "fall_asleep" => 1.0 - 0.4 * into,
            "wake_from_sleep" => 0.6 + 0.4 * into,
            _ => 0.6,
        };
        (cut.width == clip.width()).then(|| cut.lit(clip.anim.first + index, pixels, plate, own, t))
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
            // Its sheet now, not at the next minute.
            self.sunrise.at.set(at);
            self.night_sheets();
            log::info!(event = "sunrise", minutes = minutes; "sunrise: the light before the alarm begins");
            // Also with the screen put to sleep in the evening.
            self.motion.borrow_mut().awake.end_sleep();
        } else if at.is_none() {
            log::info!(event = "sunrise_over"; "sunrise: over");
        }
        self.sunrise.at.set(at);
        self.screen.set_sunrise(at.unwrap_or(0.0));
        // Not yet asked for if other sheets were being read.
        self.night_sheets();
        true
    }

    /// The character's cut-out: read in the background when there is a sunrise, let go after it.
    /// True when it has just come.
    pub(super) fn sunrise_cut(&self) -> bool {
        let mut cut = self.sunrise.cut.borrow_mut();
        if self.sunrise.at.get().is_none() {
            // The last picture of it stays until the next page is drawn.
            if !self.sunrise.seen() && !matches!(*cut, Cut::None) {
                *cut = Cut::None;
                self.sunrise.land.take();
                give_back_memory();
            }
            return false;
        }
        match &*cut {
            Cut::None => {
                if !self.opts.screen.animations && self.opts.demo.is_none() {
                    return false;
                }
                let a = self.character.animation("sleeping");
                let Some((a, file)) = a.and_then(|a| Some((a, a.cut.clone()?))) else {
                    return false;
                };
                let (size, shown) = (a.size, self.reduced_size(a));
                let (tx, rx) = std::sync::mpsc::channel();
                let _ = std::thread::Builder::new()
                    .name("cut-out".into())
                    .spawn(move || tx.send(Cutout::load(&file, size, shown)));
                *cut = Cut::Loading(rx);
                false
            }
            Cut::Loading(rx) => {
                let got = if self.opts.demo.is_some() {
                    rx.recv()
                        .map_err(|_| std::sync::mpsc::TryRecvError::Disconnected)
                } else {
                    rx.try_recv()
                };
                *cut = match got {
                    Ok(Ok(c)) => {
                        log::info!(event = "cut_out", bytes = c.bytes(); "sunrise: the character cut out");
                        Cut::Ready(c)
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => return false,
                    Ok(Err(e)) => {
                        log::warn!("sunrise: {e}");
                        Cut::Broken
                    }
                    Err(_) => Cut::Broken,
                };
                true
            }
            Cut::Ready(_) | Cut::Broken => false,
        }
    }

    /// The landscape as it is to be seen now: behind the night's clock and the alarm that rings
    /// over it; painted again only when it has changed. Before the character in every picture:
    /// both change together.
    pub(super) fn draw_dawn(&self, show: Show) {
        let was = self.sunrise.drawn.get();
        let ringing = self.view.get() == Phase::Ringing;
        let demo = self.opts.demo.is_some();
        let (on, cut) = if ringing && !demo {
            // As the alarm found it.
            (was.is_some(), was.is_some_and(|w| w.1))
        } else {
            let m = self.motion.borrow();
            let (coming, cut) = match &*self.sunrise.cut.borrow() {
                Cut::Loading(_) => (true, false),
                Cut::Ready(_) if m.clips.contains_key("sleeping") => (false, true),
                Cut::Ready(_) => (true, false),
                _ => (false, false),
            };
            // In the deck chair he is not cut out.
            let cut = cut && self.view.get() != Phase::Offline;
            // The home's clip under way ends on the plain ground it is painted on.
            let ends = match show {
                Show::Frame { clip, .. } => cut && !NIGHT_CLIPS.contains(&clip),
                Show::Fade { .. } => cut,
                Show::Pose => false,
            };
            let night = self.desk.borrow().night_shown || demo;
            (night && !coming && !ends, cut)
        };
        let want = self
            .sunrise
            .at
            .get()
            .filter(|t| on && *t > 0.0)
            .map(|t| (t, cut));
        let size = self.screen.window().size();
        if want.is_some() && (size.width == 0 || size.height == 0) {
            // The window has no size yet, at the start: with the next picture of the character.
            return;
        }
        let same_size =
            self.sunrise.drawn_size.replace((size.width, size.height)) == (size.width, size.height);
        self.sunrise.drawn.set(want);
        if was == want && (same_size || want.is_none()) {
            return;
        }
        let Some((t, cut)) = want else {
            self.screen.set_dawn(Image::default());
            return;
        };
        let panel = self.screen.window().scale_factor();
        // No finer than the layout: a larger panel shows it larger.
        let scale = panel.min(1.0);
        let on_it = |pixels: u32| ((pixels as f32 / panel * scale).round() as u32).max(16);
        let (column, middle) = self.screen.get_column();
        let place = Place {
            width: on_it(size.width),
            height: on_it(size.height),
            scale,
            figure: self.screen.get_character_cx(),
            sun: middle,
            plate: (!cut).then_some(column + 16.0),
        };
        let mut land = self.sunrise.land.borrow_mut();
        if land.as_ref().is_none_or(|l| l.place() != place) {
            *land = Some(Landscape::new(place, self.character.background));
        }
        if let Some(l) = &*land {
            self.screen.set_dawn(Image::from_rgb8(l.paint(t)));
        }
    }

    /// The landscape in another layout's scale.
    pub(super) fn sunrise_again(&self) {
        if self.sunrise.seen() {
            self.sunrise.drawn_size.set((0, 0));
            let shown = self.motion.borrow().shown;
            self.draw_dawn(shown);
        }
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
