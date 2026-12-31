// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The panel's light: how bright, faded, off by itself, on again.

use super::*;

impl<S: Screen> Ui<S> {
    /// The backlight towards `level`: a fade (backlight.rs, [`FADE`]), at once to and from 0.
    pub(super) fn backlight_to(&self, level: u32) {
        let now = Instant::now();
        let current = self.motion.borrow().backlight.current();
        let target = self.fade.get().map_or(current, |f| Some(f.to));
        if target == Some(level) {
            return;
        }
        match current {
            Some(c) if c != 0 && level != 0 && self.backlight_known() => {
                let from = self.fade.get().map_or(c, |f| f.at(now).0);
                self.fade.set(Some(Fade {
                    from,
                    to: level,
                    start: now,
                }));
                if !self.fade_timer.running() {
                    let ui = self.this.borrow().clone();
                    self.fade_timer.start(
                        TimerMode::Repeated,
                        Duration::from_millis(40),
                        move || {
                            if let Some(ui) = ui.upgrade() {
                                ui.fade_step();
                            }
                        },
                    );
                }
            }
            _ => {
                self.fade.set(None);
                self.fade_timer.stop();
                self.motion.borrow_mut().backlight.set(level);
            }
        }
    }

    /// A real backlight (a fade on a missing one would only fill the log).
    fn backlight_known(&self) -> bool {
        !self.opts.screen.backlight.is_empty()
    }

    fn fade_step(&self) {
        let Some(f) = self.fade.get() else {
            self.fade_timer.stop();
            return;
        };
        let (level, done) = f.at(Instant::now());
        let mut m = self.motion.borrow_mut();
        m.backlight.set_quiet(level);
        drop(m);
        if done {
            // The end of the fade is the one logged.
            log::info!(event = "backlight", level = level as u64, from = f.from as u64; "backlight {level} (faded from {})", f.from);
        }
        if done {
            self.fade.set(None);
            self.fade_timer.stop();
        }
    }

    /// A new reading of the light sensor, if any (every 2 s): the levels follow it.
    pub(super) fn feed_light(&self) {
        let Some((seq, lux)) = super::super::light::lux() else {
            return;
        };
        if seq == self.lux_seq.replace(seq) {
            return;
        }
        let changed = self.auto.borrow_mut().as_mut().and_then(|a| a.feed(lux));
        if let Some(l) = changed {
            log::info!(
                event = "auto_brightness", lux = lux as f64, idle = l.idle, active = l.active;
                "auto brightness: {lux:.1} lux → idle {}, active {}", l.idle, l.active
            );
            self.step();
        }
    }

    /// The backlight level written last (for the stats line and the tests).
    pub fn backlight_level(&self) -> Option<u32> {
        self.motion.borrow().backlight.current()
    }

    /// "Spegni lo schermo": the backlight off until a touch, a key or the wake word (the
    /// panel stays on: only the backlight goes, as Vol+ and Vol− together do). Over Home
    /// Assistant's view the view closes first.
    pub(super) fn screen_off(&self) {
        self.screen_off_by("voice");
    }

    pub(super) fn screen_off_by(&self, by: &str) {
        if self.opts.demo.is_some() {
            return;
        }
        if super::super::webview::visible() {
            super::super::webview::request_home();
        }
        self.screen.set_control_open(false);
        self.lock_away("screen off");
        log::info!(event = "screen_sleep", by; "screen: off (asked by {by})");
        self.sunrise_over("screen off");
        self.motion.borrow_mut().awake.sleep(Instant::now());
        self.step();
    }
}

/// Freed sheets are many small blocks: glibc keeps them for later unless asked (`malloc_trim`).
pub(in crate::ui) fn give_back_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim only releases free heap memory; no pointer is involved.
    unsafe {
        libc::malloc_trim(0);
    }
}

impl<S: Screen> Ui<S> {
    /// Something woke the screen up (touch, key, movement, SIGUSR1).
    pub fn wake(&self, why: WakeSource) {
        if self.opts.demo.is_some() {
            return;
        }
        self.panel.borrow_mut().keys_asleep = false;
        let now = Instant::now();
        if matches!(why, WakeSource::Touch | WakeSource::Key(_)) {
            self.sunrise_over("touch or key");
        }
        if why == WakeSource::Touch {
            self.desk.borrow_mut().touched = Some(now);
            if self.screen.get_page() == "board" {
                self.board_home_show();
            }
        }
        {
            let mut m = self.motion.borrow_mut();
            if !m.awake.accepts(why, now) {
                return;
            }
            if m.awake.is_asleep() {
                log::info!(event = "screen_wake", source = format!("{why:?}"); "screen: awake again ({why:?})");
            } else if !m.awake.is_awake(now) {
                log::debug!("wake: {why:?}");
            }
            m.awake.wake(now);
        }
        if self.update_night(now) {
            self.show(self.phase.get());
            return;
        }
        self.step();
    }

    /// Vol+ and Vol− together outside "Casa": the screen to sleep now (backlight 0), until
    /// the next wake. home-companion keeps listening.
    pub fn sleep(&self) {
        if self.opts.demo.is_some() || super::super::webview::visible() {
            return;
        }
        log::info!(event = "screen_sleep"; "screen: to sleep (Vol+ and Vol- together)");
        self.sunrise_over("screen off");
        // Put to sleep on purpose: no access dialog lights it up (the browser waits).
        self.panel.borrow_mut().keys_asleep = true;
        self.lock_away("to sleep");
        self.motion.borrow_mut().awake.sleep(Instant::now());
        self.step();
    }
}
