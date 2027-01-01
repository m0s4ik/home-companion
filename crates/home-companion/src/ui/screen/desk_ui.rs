// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The home's cards, the timers and alarms, the conversations, and the tiles of the other page.

use super::*;

impl<S: Screen> Ui<S> {
    /// Timers and alarms by touch, and the conversations.
    pub(super) fn wire_desk(self: &Rc<Self>) {
        let ui = Rc::downgrade(self);
        self.screen.on_timer_start(move |minutes| {
            if let Some(ui) = ui.upgrade() {
                ui.send(UiEvent::TimerStart(minutes as u64 * 60, None));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_timer_pause(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.send(UiEvent::TimerPause(id));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_timer_cancel(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.remove_later(Undo::Timer(id));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_alarm_delete(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.remove_later(Undo::Alarm(id));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_undo_clicked(move || {
            if let Some(ui) = ui.upgrade() {
                ui.undo_timer.stop();
                let undo = ui.desk.borrow_mut().undo.take();
                match undo {
                    Some(Undo::Quiet(u)) => ui.send(UiEvent::AlarmsBack(u)),
                    Some(Undo::Recipe(r)) => ui.recipe_reopen(*r),
                    _ => {}
                }
                ui.refresh_desk();
                ui.refresh_notes();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_alarm_save(move |h, m, days, sound| {
            if let Some(ui) = ui.upgrade() {
                // One taken off the favourites meanwhile: the bell.
                let favourites = ui.radio.borrow().favourites.clone();
                let station = favourites.into_iter().find(|s| s.key() == sound);
                let sound = station.map_or(AlarmSound::Bell, |s| AlarmSound::Station(Box::new(s)));
                ui.send(UiEvent::AlarmSave(h, m, days, sound));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_alarm_toggled(move |id, on| {
            if let Some(ui) = ui.upgrade() {
                ui.send(UiEvent::AlarmToggle(id, on));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_alarm_unskip(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.send(UiEvent::AlarmsBack(crate::alarms::Undo {
                    skipped: vec![id],
                    ..Default::default()
                }));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_snoozed(move || {
            if let Some(ui) = ui.upgrade() {
                ui.send(UiEvent::Snooze);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_snooze_step(move |by| {
            if let Some(ui) = ui.upgrade() {
                let mut m = ui.screen.get_alarm_manner();
                m.snooze = crate::alarms::step(&crate::alarms::SNOOZES, m.snooze, by);
                model::commit(&*ui, Change::Alarms(m));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_sunrise_step(move |by| {
            if let Some(ui) = ui.upgrade() {
                let mut m = ui.screen.get_alarm_manner();
                m.sunrise = crate::alarms::step(&crate::alarms::SUNRISES, m.sunrise, by);
                model::commit(&*ui, Change::Alarms(m));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_rising_toggled(move |rising| {
            if let Some(ui) = ui.upgrade() {
                let m = Manner {
                    rising,
                    ..ui.screen.get_alarm_manner()
                };
                model::commit(&*ui, Change::Alarms(m));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_morning_toggled(move |morning| {
            if let Some(ui) = ui.upgrade() {
                let m = Manner {
                    morning,
                    ..ui.screen.get_alarm_manner()
                };
                model::commit(&*ui, Change::Alarms(m));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_chat_new(move || {
            if let Some(ui) = ui.upgrade() {
                ui.history.borrow_mut().start_over();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_chat_clear(move || {
            if let Some(ui) = ui.upgrade() {
                ui.history.borrow_mut().clear();
                ui.desk.borrow_mut().last_answer = None;
                log::info!(event = "conversations_cleared"; "conversations cleared");
                ui.refresh_desk();
            }
        });
    }

    /// Everything on the desk (start, language, a setting).
    pub(super) fn refresh_desk(&self) {
        self.refresh_home();
        self.refresh_radio();
        self.refresh_sounds();
        self.refresh_intercom_page();
        self.refresh_timers();
        self.refresh_chat();
        self.refresh_settings();
        self.refresh_tiles();
        self.show_alarm_manner(self.screen.get_alarm_manner());
        self.refresh_ringing();
        self.render_usage();
        let l = self.locale.borrow();
        let wifi = std::fs::read_to_string("/sys/class/net/wlan0/operstate")
            .map(|s| s.trim() == "up")
            .unwrap_or(false);
        if self.opts.demo.is_none() {
            let ha = self
                .opts
                .ha_host
                .as_deref()
                .map_or(String::new(), |h| l.text("setup_ha").replace("{host}", h));
            let wifi = match (wifi, self.wifi_name.borrow().as_deref()) {
                (true, Some(name)) => l.text("wifi_named").replace("{ssid}", name),
                (true, None) => l.text("wifi_on").to_string(),
                (false, _) => l.text("wifi_off").to_string(),
            };
            self.screen.set_setup(&wifi, &ha);
        }
    }

    /// Timers without the one waiting for its undo chip.
    pub(super) fn visible_timers(&self) -> Vec<TimerView> {
        let d = self.desk.borrow();
        d.timers
            .iter()
            .filter(|t| !matches!(&d.undo, Some(Undo::Timer(id)) if *id == t.id))
            .cloned()
            .collect()
    }

    /// A page's list emptied (a page just added).
    pub(super) fn clear_page_list(&self, p: WidgetPage) {
        match p.kind {
            WidgetKind::Quotes => self.widget_quotes.borrow_mut().set(p.n, Vec::new()),
            WidgetKind::Cities => self.widget_cities.borrow_mut().set(p.n, Vec::new()),
            WidgetKind::Sensors => self.widget_sensors.borrow_mut().set(p.n, Vec::new()),
            _ => {}
        }
    }

    pub(super) fn refresh_ringing(&self) {
        let d = self.desk.borrow();
        let l = self.locale.borrow();
        let (name, kind) = d
            .ringing
            .first()
            .cloned()
            .unwrap_or_else(|| ("Timer".into(), "timer".into()));
        // A picture says the same however long its sheets took to read.
        let since = match self.opts.demo {
            Some(_) => 12,
            None => d.ringing_since.map_or(0, |t| t.elapsed().as_secs()),
        };
        let since = l
            .text("ready_since")
            .replace("{t}", &format!("{}:{:02}", since / 60, since % 60));
        let alarm = kind == "alarm";
        let snooze = if alarm {
            let n = self.screen.get_alarm_manner().snooze.to_string();
            l.text("snooze_for").replace("{n}", &n)
        } else {
            l.text("plus_minute").to_string()
        };
        self.screen.set_ringing(&name, &since, alarm, &snooze);
        let radio = d
            .wakes_with
            .as_ref()
            .map_or_else(String::new, |w| match w.bell {
                true => l
                    .text("alarm_radio_failed")
                    .replace("{station}", &w.station),
                false => w.station.clone(),
            });
        let plays = d.wakes_with.as_ref().is_some_and(|w| !w.bell);
        self.screen.set_ringing_radio(&radio, plays);
    }

    pub(super) fn refresh_timers(&self) {
        let l = self.locale.borrow();
        let timers = self.visible_timers();
        let rows: Vec<TimerLineView> = timers
            .iter()
            .map(|t| TimerLineView {
                id: t.id.clone(),
                name: t.name.clone(),
                detail: if t.paused {
                    l.text("paused").to_string()
                } else {
                    l.text("ends_at")
                        .replace("{t}", &local_hm(t.due_unix as i64).0)
                },
                left: t.left.clone(),
                remaining: t.fraction,
                paused: t.paused,
            })
            .collect();
        self.screen.set_timer_rows(&rows);
        let d = self.desk.borrow();
        // First those that rang and ring again, then the alarms by time of day.
        let again = (d.snoozed.iter())
            .filter(|s| !matches!(&d.undo, Some(Undo::Timer(id)) if *id == s.id))
            .map(|s| AlarmLineView {
                id: 0,
                time: s.time.clone(),
                days: snoozed_until(&l, s),
                on: true,
                snoozed: s.id.clone(),
                skipped: String::new(),
            });
        let now = self.now() as i64;
        let alarms = (d.alarms.iter())
            .filter(|a| !matches!(d.undo, Some(Undo::Alarm(id)) if id == a.id))
            .map(|a| AlarmLineView {
                id: a.id,
                time: a.time(),
                days: {
                    let days = crate::alarms::days_text(a.days, &l.days, |k| l.text(k).to_string());
                    match &a.station {
                        Some(s) => format!("{days} · {}", s.name),
                        None => days,
                    }
                },
                on: a.on,
                snoozed: String::new(),
                skipped: a.skipped(now).map_or_else(String::new, |at| {
                    let day = crate::alarms::day_text(&l, now, at);
                    l.text("alarm_skipped").replace("{d}", &day)
                }),
            });
        self.screen
            .set_alarm_rows(&again.chain(alarms).collect::<Vec<_>>());
        let undo = match &d.undo {
            Some(Undo::Timer(id)) if d.snoozed.iter().any(|s| s.id == *id) => {
                l.text("alarm_deleted")
            }
            Some(Undo::Timer(_)) => l.text("timer_cancelled"),
            Some(Undo::Alarm(_)) => l.text("alarm_deleted"),
            Some(Undo::Quiet(u)) if u.gone.is_empty() => l.text("alarm_quiet"),
            Some(Undo::Quiet(_)) => l.text("alarm_deleted"),
            Some(Undo::Note(_)) => l.text("note_removed"),
            Some(Undo::Recipe(_)) => l.text("recipe_closed"),
            None => "",
        };
        self.screen.set_undo(undo);
        drop(d);
        drop(l);
        self.refresh_tiles();
    }

    pub(super) fn refresh_chat(&self) {
        let l = self.locale.borrow();
        let today = local_hm(self.now() as i64).1;
        let lines = self.history.borrow().lines(|t| {
            let (hm, day) = local_hm(t);
            match today - day {
                0 => format!("{} · {hm}", l.text("today")),
                1 => format!("{} · {hm}", l.text("yesterday")),
                _ => {
                    // SAFETY: localtime_r only writes into the struct we pass.
                    let tm = unsafe {
                        let mut tm: libc::tm = std::mem::zeroed();
                        let tt = t as libc::time_t;
                        libc::localtime_r(&tt, &mut tm);
                        tm
                    };
                    format!(
                        "{} · {hm}",
                        l.day_month(tm.tm_mday as u32, tm.tm_mon.clamp(0, 11) as usize)
                    )
                }
            }
        });
        self.screen.set_chat(&lines);
    }

    pub(super) fn refresh_tiles(&self) {
        let l = self.locale.borrow();
        let chat = self
            .history
            .borrow()
            .exchanges()
            .last()
            .map_or(String::new(), |e| {
                let (hm, day) = local_hm(e.at);
                if day == local_hm(self.now() as i64).1 {
                    l.text("tile_chat_today").replace("{t}", &hm)
                } else {
                    String::new()
                }
            });
        let d = self.desk.borrow();
        let mut parts = Vec::new();
        if !d.timers.is_empty() {
            let n = d.timers.len();
            parts.push(
                l.text(if n == 1 { "tile_timer" } else { "tile_timers" })
                    .replace("{n}", &n.to_string()),
            );
        }
        let alarms = crate::alarms::Alarms::from_list(d.alarms.clone());
        if let Some((a, _)) = alarms.next_within(self.now() as i64, 24 * 60) {
            parts.push(l.text("tile_alarm").replace("{t}", &a.time()));
        }
        // What is inside; Home Assistant's state instead when it is not fine. A device that never
        // had it (the first start's "Later") is fine without.
        let settings = match self.ha_line() {
            "ha_connected" => l.text("tile_settings").to_string(),
            "ha_not_linked" if !self.ha_configured() => l.text("tile_settings").to_string(),
            key => format!("{} · {}", l.text("ha_short"), l.text(key)),
        };
        self.screen.set_tiles(&chat, &parts.join(" · "), &settings);
        let line = super::super::radio_view::tile_line(
            self.widget_on.borrow().len(),
            self.radio.borrow().status.as_ref(),
            &|k| l.text(k).to_string(),
        );
        self.screen.set_tile_widgets(&line);
    }
}

/// "Snoozed, again at 07:10".
pub(super) fn snoozed_until(l: &Locale, s: &crate::timers::Snoozed) -> String {
    l.text("snoozed_until")
        .replace("{t}", &local_hm(s.due_unix as i64).0)
}
