// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The control center, the settings' lines and what a changed setting does.

use super::*;

impl<S: Screen> Ui<S> {
    /// The control center and the volume keys.
    pub(super) fn wire_control(self: &Rc<Self>) {
        let (ui, tx) = (Rc::downgrade(self), self.core.clone());
        self.screen.on_volume_key(move |dir| {
            if let Some(ui) = ui.upgrade() {
                ui.wake(WakeSource::Key(if dir > 0 {
                    super::super::sensors::KEY_VOLUMEUP
                } else {
                    super::super::sensors::KEY_VOLUMEDOWN
                }));
            }
            let r = crate::volume::VolumeRequest::Step { dir, repeat: false };
            let _ = tx.send(CoreEvent::Volume(r));
        });
        let (ui, tx) = (Rc::downgrade(self), self.core.clone());
        self.screen.on_control_tile(move |key| {
            let Some(ui) = ui.upgrade() else { return };
            ui.wake(WakeSource::Touch);
            match key.as_str() {
                // The install under way keeps its page.
                "camera" | "ha" if ui.update_holds() => {}
                "airplay" | "mic" => {
                    let _ = tx.send(CoreEvent::Ui(UiEvent::ControlTile(key)));
                }
                "night" => ui.toggle_night(),
                "dnd" => ui.toggle_dnd(),
                "camera" => ui.open_camera(false),
                "ha" => {
                    ui.screen.set_control_open(false);
                    ui.screen
                        .set_page(if ui.ha_linked.get() { "ha" } else { "setup" });
                    ui.on_page(&ui.screen.get_page());
                }
                _ => {}
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_control_opened(move || {
            if let Some(ui) = ui.upgrade() {
                ui.open_control();
            }
        });
        let tx = self.core.clone();
        self.screen.on_control_volume(move |v| {
            let r = crate::volume::VolumeRequest::Set(v.clamp(0, 100) as u8);
            let _ = tx.send(CoreEvent::Volume(r));
        });
        let ui = Rc::downgrade(self);
        self.screen.on_control_brightness(move |v| {
            if let Some(ui) = ui.upgrade() {
                ui.desk.borrow_mut().brightness_manual = Some(v.clamp(5, 100) as u8);
                ui.refresh_control();
                ui.step();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_control_brightness_auto(move || {
            if let Some(ui) = ui.upgrade() {
                let now = ui.brightness_percent();
                {
                    let mut d = ui.desk.borrow_mut();
                    d.brightness_manual = if d.brightness_manual.is_some() {
                        None
                    } else {
                        Some(now)
                    };
                }
                ui.refresh_control();
                ui.step();
            }
        });
    }

    /// The control center comes down (the pull from the top, here or over "Casa").
    pub fn open_control(&self) {
        *self.wifi_name.borrow_mut() = wifi_ssid("wlan0");
        self.wake(WakeSource::Touch);
        self.screen.set_control_open(true);
        self.refresh_control();
    }

    /// The control center's tiles from what is true now.
    pub(super) fn refresh_control(&self) {
        if self.opts.demo.is_some() {
            return;
        }
        let st = {
            let d = self.desk.borrow();
            super::super::control::ControlState {
                wifi: self.wifi_name.borrow().clone(),
                bluetooth: None,
                airplay: d.control_airplay.clone().map(|s| s.unwrap_or_default()),
                airplay_audio_only: d.airplay_audio_only,
                mic_on: d.mic_on,
                mic_switch_off: d.mic_switch_off,
                night_now: d.night_now,
                night_from: format!("{:02}:00", d.night.1),
                dnd: self.dnd_until_hm(),
                ha: self.ha_linked.get().then_some(true),
                camera: self.camera.then(|| {
                    use super::super::control::Camera;
                    if self.photo_rx.borrow().is_some() {
                        Camera::Busy
                    } else if super::super::camera::lens_covered() == Some(true) {
                        Camera::Covered
                    } else {
                        Camera::Ready
                    }
                }),
            }
        };
        let (auto, pct) = {
            let d = self.desk.borrow();
            (d.brightness_manual.is_none(), d.brightness_manual)
        };
        let pct = pct.unwrap_or_else(|| self.brightness_percent());
        let l = self.locale.borrow();
        let w = |k: &str| l.text(k).to_string();
        let tiles = super::super::control::tiles(&st, &w);
        self.screen.set_control(
            self.screen.get_control_open(),
            &tiles,
            pct,
            auto,
            &w("cc_auto"),
        );
    }

    /// The backlight now, as a percentage of the configured full level.
    pub(super) fn brightness_percent(&self) -> u8 {
        let full = self.opts.screen.levels.active.max(1);
        let now = self.motion.borrow().backlight.current().unwrap_or(full);
        ((now as u64 * 100 / full as u64).clamp(5, 100)) as u8
    }

    /// The control center's Notte: the other one now, until the schedule agrees.
    pub(super) fn toggle_night(&self) {
        {
            let mut d = self.desk.borrow_mut();
            let now = d.night_now;
            d.night_override = Some(!now);
            log::info!(event = "night", on = !now, by = "control"; "night mode {} (control center)", if now { "off" } else { "on" });
        }
        self.update_night(Instant::now());
        self.refresh_control();
        self.step();
    }

    pub(super) fn update_night(&self, now: Instant) -> bool {
        let (on, start, end) = self.desk.borrow().night;
        let hour = self
            .hour_for_tests
            .get()
            .unwrap_or_else(|| local_now().3 as u32);
        let scheduled = self.opts.demo.is_none() && is_night(hour, on, start, end);
        let night = {
            let mut d = self.desk.borrow_mut();
            // The control center's choice lasts until the schedule says the same.
            if d.night_override == Some(scheduled) {
                d.night_override = None;
            }
            d.night_override.unwrap_or(scheduled)
        };
        let awake = {
            let m = self.motion.borrow();
            m.awake.is_awake(now) || m.loading_until.is_some()
        };
        let shown = (night || self.sunrise.at().is_some())
            && !awake
            && matches!(self.view.get(), Phase::Home | Phase::Offline)
            && self.screen.get_page() == "home";
        let mut d = self.desk.borrow_mut();
        if self.opts.demo.is_some() {
            return false;
        }
        let changed = d.night_shown != shown;
        if d.night_now != night {
            log::info!(event = "night", on = night; "night mode {}", if night { "on" } else { "off" });
        }
        d.night_now = night;
        d.night_shown = shown;
        drop(d);
        if changed {
            self.refresh_night_line();
        }
        changed
    }

    pub(super) fn refresh_night_line(&self) {
        let d = self.desk.borrow();
        if !d.night_shown {
            self.screen.set_night(false, "", false);
            return;
        }
        let now = crate::alarms::Now::at(self.now() as i64);
        let alarms = crate::alarms::Alarms::from_list(d.alarms.clone());
        if let Some(s) = d.snoozed.first() {
            self.screen
                .set_night(true, &local_hm(s.due_unix as i64).0, true);
        } else if let Some((a, _)) = alarms.next_within(now, NIGHT_ALARM_MINUTES) {
            self.screen.set_night(true, &a.time(), true);
        } else if let Some(t) = d.timers.iter().find(|t| !t.paused) {
            self.screen
                .set_night(true, &format!("{} {}", t.name, t.left), false);
        } else {
            self.screen.set_night(true, "", false);
        }
    }

    /// The cloud services' use: the core's estimate came in (it changes after each
    /// conversation).
    pub(super) fn show_usage(&self, v: &crate::usage::View) {
        *self.usage_estimate.borrow_mut() = Some(v.clone());
        self.render_usage();
    }

    /// Its row on the Home Assistant page and its page (the chart): the integration's numbers
    /// when it counts them, else the estimate; nothing before either is known.
    pub(super) fn render_usage(&self) {
        let estimate = self.usage_estimate.borrow().clone();
        let precise = self.usage_precise.borrow().clone();
        if estimate.is_none() && precise.is_none() {
            return;
        }
        let v = crate::usage::View::choose(&estimate.unwrap_or_default(), precise.as_ref());
        let l = self.locale.borrow();
        let name = &self.character.name;
        self.screen
            .set_usage(&usage_view(&v, |k| word(&l, k, name)));
    }

    /// The precise use asked of Home Assistant once at start, then every minute while its row
    /// or its page is on screen (and at once when they open).
    pub(super) fn tick_usage(&self, opened: bool) {
        const EVERY: Duration = Duration::from_secs(60);
        let last = self.usage_asked.get();
        if last.is_some_and(|t| t.elapsed() < if opened { EVERY / 4 } else { EVERY }) {
            return;
        }
        if last.is_some() && !matches!(self.screen.get_page().as_str(), "ha" | "usage") {
            return;
        }
        if let Some(s) = self.ha_setup.borrow().as_ref() {
            self.usage_asked.set(Some(Instant::now()));
            let _ = s.tx.send(crate::ha::setup::SetupCmd::Usage);
        }
    }
}

/// The use of the AI in words: the Home Assistant page's row (today only) and the use page
/// (today large, this month, one quiet line, the last days' bars, where the numbers come from).
/// An estimate says so ("~", "estimated") and tells where precise numbers come from.
pub(super) fn usage_view(
    v: &crate::usage::View,
    text: impl Fn(&str) -> String,
) -> super::super::UsageView {
    use crate::usage::{Source, amount};
    let sep = match text("decimal_separator") {
        s if s == "decimal_separator" => ".".to_string(),
        s => s,
    };
    let precise = v.is_precise();
    let money = |x: f64| amount(x, precise, &sep);
    let key = |estimate: &str, exact: &str| text(if precise { exact } else { estimate });
    let detail = match v.source {
        Source::Estimate if v.today.questions > 0 => text("usage_detail")
            .replace("{q}", &v.today.questions.to_string())
            .replace(
                "{stt}",
                &format!("{:.1}", v.today.stt_seconds / 60.0).replace('.', &sep),
            )
            .replace(
                "{tts}",
                &format!("{:.1}", v.today.tts_seconds / 60.0).replace('.', &sep),
            ),
        Source::Estimate => String::new(),
        Source::Precise { requests, tokens } => [
            requests.map(|n| text("usage_requests").replace("{n}", &n.to_string())),
            tokens.map(|n| text("usage_tokens").replace("{n}", &n.to_string())),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · "),
    };
    let max = v.days.iter().map(|d| d.1).fold(0.0f64, f64::max);
    let n = v.days.len();
    let bars = v
        .days
        .iter()
        .enumerate()
        .map(|(i, (day, cost))| {
            // Today and every week before it.
            let label = if (n - 1 - i) % 7 == 0 {
                day.to_string()
            } else {
                String::new()
            };
            let h = if max > 0.0 { (cost / max) as f32 } else { 0.0 };
            (label, h, money(*cost))
        })
        .collect();
    super::super::UsageView {
        label: text("usage_label"),
        line: key("usage_line_estimate", "usage_line_precise")
            .replace("{today}", &money(v.today_cost)),
        today_label: key("usage_today_estimate", "usage_today"),
        today: format!("{} $", money(v.today_cost)),
        month: text("usage_month_line").replace("{month}", &money(v.month_cost)),
        detail,
        chart_label: text("usage_days"),
        max: if max > 0.0 {
            format!("{} $", money(max))
        } else {
            String::new()
        },
        bars,
        // Where to get the integration on a line of its own (a link is not broken across lines).
        note: if precise {
            text("usage_source")
        } else {
            format!("{}\n{}", text("usage_hint"), crate::ha::usage::WHERE)
        },
        precise,
    }
}

/// The next alarm shows at night if it rings within this many minutes.
pub const NIGHT_ALARM_MINUTES: u32 = 12 * 60;

/// Whether `hour` is in the night hours `start..end` (they may cross midnight).
pub fn is_night(hour: u32, on: bool, start: u32, end: u32) -> bool {
    on && if start <= end {
        hour >= start && hour < end
    } else {
        hour >= start || hour < end
    }
}
