// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The control center, the settings' lines and what a changed setting does.

use super::*;

impl<S: Screen> Ui<S> {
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
        let shown = night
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
        if let Some((a, _)) = alarms.next_within(now, NIGHT_ALARM_MINUTES) {
            self.screen.set_night(true, &a.time(), true);
        } else if let Some(t) = d.timers.iter().find(|t| !t.paused) {
            self.screen
                .set_night(true, &format!("{} {}", t.name, t.left), false);
        } else {
            self.screen.set_night(true, "", false);
        }
    }

    /// A setting written (settings_model): what it changes, at once, on the screen and in the
    /// core. The screen's own switches and the browser panel both end here.
    pub(super) fn apply_setting(&self, change: Change) {
        match change {
            Change::Widgets(on, every) => {
                *self.widget_on.borrow_mut() = on;
                self.send_widget_want();
                self.widget_every
                    .set((every > 0).then(|| Duration::from_secs(every as u64)));
                self.refresh_widget_settings();
                self.refresh_home();
            }
            Change::WidgetOrder(order) => {
                // The pages on follow the new order.
                let on: Vec<WidgetPage> = {
                    let now = self.widget_on.borrow();
                    order.iter().copied().filter(|k| now.contains(k)).collect()
                };
                *self.widget_order.borrow_mut() = order;
                *self.widget_on.borrow_mut() = on;
                log::info!(event = "widget_settings"; "widget: the pages' order changed");
                self.refresh_widget_settings();
                self.refresh_home();
            }
            Change::WidgetAdded(p, at, on) => {
                {
                    let mut order = self.widget_order.borrow_mut();
                    if !order.contains(&p) {
                        let shown = self.widget_on.borrow();
                        let at = at.unwrap_or_else(|| {
                            shown
                                .last()
                                .and_then(|l| order.iter().position(|x| x == l))
                                .map_or(0, |i| i + 1)
                        });
                        let at = at.min(order.len());
                        order.insert(at, p);
                    }
                    if on {
                        drop(order);
                        let order = self.widget_order.borrow();
                        let mut shown = self.widget_on.borrow_mut();
                        shown.push(p);
                        let now: Vec<WidgetPage> = order
                            .iter()
                            .copied()
                            .filter(|x| shown.contains(x))
                            .collect();
                        *shown = now;
                    }
                }
                self.clear_page_list(p);
                let key = p.key();
                log::info!(event = "widget_settings", page = key.as_str(); "widget: page {key} added");
                self.refresh_widget_settings();
                self.refresh_home();
            }
            Change::WidgetRemoved(p) => {
                if p.n > 1 {
                    self.widget_order.borrow_mut().retain(|x| *x != p);
                    self.widget_on.borrow_mut().retain(|x| *x != p);
                    self.widget_names.borrow_mut().retain(|(x, _)| *x != p);
                    match p.kind {
                        WidgetKind::Quotes => self.widget_quotes.borrow_mut().remove(p.n),
                        WidgetKind::Cities => self.widget_cities.borrow_mut().remove(p.n),
                        WidgetKind::Sensors => self.widget_sensors.borrow_mut().remove(p.n),
                        // A custom widget's tiles are the board's (board.json).
                        _ => {}
                    }
                    let key = p.key();
                    log::info!(event = "widget_settings", page = key.as_str(); "widget: page {key} removed");
                    self.lists_changed();
                }
            }
            Change::WidgetName(p, name) => {
                let name = crate::settings::clean_page_name(&name);
                let mut names = self.widget_names.borrow_mut();
                names.retain(|(x, _)| *x != p);
                if !name.is_empty() {
                    names.push((p, name));
                }
                drop(names);
                self.refresh_widget_settings();
                self.refresh_home();
            }
            Change::Sensors(n, ids) => {
                log::info!(event = "widget_settings", sensors = ids.len(); "widget: {} sensors chosen", ids.len());
                self.widget_sensors.borrow_mut().set(n, ids);
                self.lists_changed();
            }
            Change::WidgetHa(w) => {
                log::info!(event = "widget_settings"; "widget: Home Assistant's entities chosen");
                let sensors = self.widget_sensors.borrow().union(|s| s.clone());
                *self.widget_ha.borrow_mut() = crate::ha::widgets::Want { sensors, ..w };
                self.send_widget_want();
                self.refresh_widget_settings();
            }
            Change::WidgetCurrency(c) => {
                *self.widget_currency.borrow_mut() = c;
                self.configure_feeds();
            }
            Change::Quotes(n, q) => {
                log::info!(event = "widget_settings", quotes = q.len(); "widget: {} markets chosen", q.len());
                self.widget_quotes.borrow_mut().set(n, q);
                self.lists_changed();
            }
            Change::Cities(n, c) => {
                log::info!(event = "widget_settings", cities = c.len(); "widget: {} cities chosen", c.len());
                self.widget_cities.borrow_mut().set(n, c);
                self.lists_changed();
            }
            Change::Night(on, start, end) => {
                self.desk.borrow_mut().night = (on, start, end);
                self.refresh_desk();
                self.tick_clock();
            }
            Change::HomeCompact(on) => {
                self.home_compact.set(on);
                self.screen.set_home_compact(on);
                log::info!(event = "home_compact", on = on; "home: {}", if on { "compact" } else { "normal" });
                self.refresh_desk();
            }
            Change::Language(code) => self.apply_language(&code),
            Change::Volume(p) => {
                self.volume.set(p);
                let r = crate::volume::VolumeRequest::Set(p);
                let _ = self.core.send(CoreEvent::Volume(r));
            }
            Change::WakeSensitivity(s) => {
                self.screen.set_wake_step(s.step());
                // The core saves it too and has the wake word thread apply it.
                self.send(UiEvent::WakeSensitivity(s));
            }
            Change::KeepConversations(keep) => {
                self.history.borrow_mut().set_keep(keep);
                self.refresh_desk();
            }
            Change::ConversationMode(on) => {
                self.screen.set_conversation_mode(on);
                // The core opens the windows: from the next answer on.
                self.send(UiEvent::ConversationMode(on));
            }
            Change::ConversationMax(times) => {
                self.screen.set_conversation_max(times);
                self.send(UiEvent::ConversationMax(times));
            }
            Change::Lists(lists) => {
                self.choice.borrow_mut().lists = lists.clone();
                if let Some(tx) = self.hub_tx.borrow().as_ref() {
                    let _ = tx.send(HubCmd::SetLists(lists));
                }
                self.render_choices();
            }
            Change::Calendars(calendars) => {
                self.choice.borrow_mut().calendars = calendars;
                self.render_choices();
            }
            Change::Panel(on) => self.panel_switched(on),
            Change::PanelScreen(on) => self.remote_switched(on),
            Change::PanelScreenConfirm(on) => self.remote_confirm_switched(on),
            Change::UpdatePrerelease(on) => {
                if let Some(u) = &self.updater {
                    log::info!(event = "update", prerelease = on; "update: release candidates {}", if on { "offered" } else { "not offered" });
                    u.set_prerelease(on);
                }
                self.refresh_update();
            }
        }
    }

    /// Everything that depends on the language, in `code`'s words; the core told.
    fn apply_language(&self, code: &str) {
        let app = &self.screen;
        match set_language(app, &self.character, &self.opts.locales, code) {
            Ok(l) => {
                *self.locale.borrow_mut() = l;
                self.render_weather();
                app.set_clock("");
                self.tick_clock();
                self.refresh_desk();
                // The brain's texts ("6 memories", the reminders' tile) are written when its
                // answers come: asked again so they come in the new language.
                self.refresh_memories();
                self.show_later();
                self.show(self.phase.get());
                self.send(UiEvent::Language(code.to_string()));
                if app.get_page() == "welcome" {
                    self.language_pending.set(false);
                    let next = self.first_page().unwrap_or("home");
                    app.set_page(next);
                    if let Some(me) = self.this.borrow().upgrade() {
                        me.on_page(next);
                    }
                }
            }
            Err(e) => log::warn!("language {code}: {e}"),
        }
    }

    pub(super) fn refresh_settings(&self) {
        self.refresh_widget_settings();
        self.refresh_panel();
        let l = self.locale.borrow();
        let (on, start, end) = self.desk.borrow().night;
        let ha = if !self.ha_linked.get() {
            l.text("ha_not_linked")
        } else if self.link_state.get() == ha_ui::Link::Away {
            l.text("ha_not_answering")
        } else {
            l.text("ha_connected")
        };
        let screen = if on {
            l.text("night_on")
                .replace("{from}", &format!("{start:02}"))
                .replace("{to}", &format!("{end:02}"))
        } else {
            l.text("night_off").to_string()
        };
        self.screen
            .set_ha_linked(self.ha_linked.get() && self.ha_setup.borrow().is_some());
        let ha = if self.ha_page.borrow().attention && self.ha_linked.get() {
            l.text("ha_attention")
        } else {
            ha
        };
        self.screen.set_settings_values(&SettingsView {
            language_name: l.name.clone(),
            brains: BRAIN.into(),
            ha_status: ha.into(),
            version: match self.updater.as_ref().and_then(|u| u.state().latest) {
                Some(r) => l
                    .text("update_available_short")
                    .replace("{v}", env!("CARGO_PKG_VERSION"))
                    .replace("{new}", &r.version),
                // The demos' own, always the same: the golden screenshots outlive a release.
                None if self.opts.demo.is_some() => "home-companion 1.2.3".into(),
                None => format!("home-companion {}", env!("CARGO_PKG_VERSION")),
            },
            screen_status: screen,
            save_chat: self.history.borrow().keeps(),
            night_on: on,
            night_start: start,
            night_end: end,
        });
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
