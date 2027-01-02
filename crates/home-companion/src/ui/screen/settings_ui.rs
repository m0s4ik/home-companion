// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The settings as the screen keeps them: read, changed and written a moment later.

use super::*;

/// Settings changed within this are written together.
const SETTINGS_WRITE_AFTER: Duration = Duration::from_secs(1);

/// The night's limit when it is switched on.
const NIGHT_CAP_FIRST: u8 = 30;

impl<S: Screen> Ui<S> {
    /// What the settings show now, and what a change of them does.
    pub(super) fn wire_settings(self: &Rc<Self>) {
        let sensitivity = self
            .settings
            .as_ref()
            .map(Settings::wake_sensitivity)
            .unwrap_or_default();
        self.screen.set_wake_step(sensitivity.step());
        let sound = (self.settings.as_ref())
            .map(Settings::listen_sound)
            .unwrap_or_default();
        self.screen.set_listen_step(sound.step());
        self.screen.set_conversation_mode(
            self.settings
                .as_ref()
                .is_some_and(Settings::conversation_mode),
        );
        self.screen.set_conversation_max(
            self.settings
                .as_ref()
                .map_or(CONVERSATION_MAX_DEFAULT, Settings::conversation_max),
        );
        self.show_alarm_manner(
            self.settings
                .as_ref()
                .map(Settings::alarms)
                .unwrap_or_default(),
        );
        let ui = Rc::downgrade(self);
        self.screen.on_language_chosen(move |_app, code| {
            if let Some(ui) = ui.upgrade() {
                model::commit(&*ui, Change::Language(code.to_string()));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_save_chat_toggled(move |keep| {
            if let Some(ui) = ui.upgrade() {
                model::commit(&*ui, Change::KeepConversations(keep));
            }
        });
        self.screen.set_memory_on(self.memory.get());
        let ui = Rc::downgrade(self);
        self.screen.on_memory_toggled(move |on| {
            if let Some(ui) = ui.upgrade() {
                model::commit(&*ui, Change::Memory(on));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_wake_step_changed(move |step| {
            if let Some(ui) = ui.upgrade() {
                model::commit(
                    &*ui,
                    Change::WakeSensitivity(WakeSensitivity::from_step(step)),
                );
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_listen_step_changed(move |step| {
            if let Some(ui) = ui.upgrade() {
                model::commit(&*ui, Change::ListenSound(ListenSound::from_step(step)));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_volume_voice_step(move |d| {
            if let Some(ui) = ui.upgrade() {
                let most = crate::volume::VOICE_STEPS as i32;
                let steps = (ui.voice_offset.get() as i32 + d).clamp(-most, most);
                model::commit(&*ui, Change::VoiceOffset(steps as i8));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_volume_voice_test(move || {
            if let Some(ui) = ui.upgrade() {
                let said = ui.locale.borrow().text("volume_test_say").to_string();
                ui.send(UiEvent::SayAnyway(said));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_volume_cap_on(move |on| {
            if let Some(ui) = ui.upgrade() {
                model::commit(&*ui, Change::NightCap(if on { NIGHT_CAP_FIRST } else { 0 }));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_volume_cap_step(move |d| {
            if let Some(ui) = ui.upgrade() {
                // The first one is "no limit": the switch's.
                let caps = &crate::volume::NIGHT_CAPS[1..];
                let at = caps.iter().position(|c| *c == ui.night_cap.get());
                let to = (at.unwrap_or(0) as i32 + d).clamp(0, caps.len() as i32 - 1);
                model::commit(&*ui, Change::NightCap(caps[to as usize]));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_conversation_mode_changed(move |on| {
            if let Some(ui) = ui.upgrade() {
                model::commit(&*ui, Change::ConversationMode(on));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_conversation_max_changed(move |times| {
            if let Some(ui) = ui.upgrade() {
                // The stepper stops at its ends.
                let times = times.clamp(CONVERSATION_MAX_MIN as i32, CONVERSATION_MAX_MAX as i32);
                model::commit(&*ui, Change::ConversationMax(times as u32));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_night_changed(move |on, start, end| {
            if let Some(ui) = ui.upgrade() {
                model::commit(&*ui, Change::Night(on, start, end));
            }
        });
    }

    /// Settings → Volume: his voice and the night's limit, their words on the row of Settings, and when
    /// the limit holds.
    pub(super) fn refresh_volume_more(&self) {
        let l = self.locale.borrow();
        let (steps, cap) = (self.voice_offset.get(), self.night_cap.get());
        let voice = match steps {
            0 => "0".to_string(),
            n => format!("{n:+}").replace('-', "−"),
        };
        let mut summary = String::new();
        if steps != 0 {
            summary += &l.text("volume_summary_voice").replace("{n}", &voice);
        }
        if cap > 0 {
            let p = cap.to_string();
            summary += &l.text("volume_summary_cap").replace("{percent}", &p);
        }
        // Under the limit, when it holds; then what the voice's steps are.
        let (night, start, end) = self.desk.borrow().night;
        let cap_note = match () {
            _ if cap == 0 => String::new(),
            _ if !night => l.text("volume_cap_no_night").to_string(),
            _ if self.cap_lifted.get() => l.text("volume_cap_lifted").to_string(),
            _ => (l.text("volume_cap_when"))
                .replace("{from}", &format!("{start:02}"))
                .replace("{to}", &format!("{end:02}")),
        };
        let help = l.text("volume_voice_help");
        let name = &self.character.name;
        self.screen.set_volume_more(&VolumeMoreView {
            voice_label: word(&l, "volume_voice", name),
            voice,
            test_label: word(&l, "volume_test_label", name),
            test: l.text("volume_test").into(),
            cap_label: l.text("volume_night_cap").into(),
            cap_to: l.text("volume_night_cap_to").into(),
            cap,
            note: format!("{cap_note}\n{help}").trim().into(),
            summary,
        });
    }

    pub(super) fn show_alarm_manner(&self, m: Manner) {
        let l = self.locale.borrow();
        let minutes = |n: u32| l.text("n_minutes").replace("{n}", &n.to_string());
        let sunrise = match m.sunrise {
            0 => l.text("sunrise_off").to_string(),
            n => minutes(n),
        };
        (self.screen).set_alarm_manner(m, &minutes(m.snooze), &sunrise);
    }

    /// The settings changed since the last write, written now.
    pub fn flush_settings(&self) {
        let pending = std::mem::take(&mut *self.settings_pending.borrow_mut());
        if let Some(s) = &self.settings {
            for c in &pending {
                model::save(s, c);
            }
        }
        self.settings_timer.stop();
    }

    /// A value still waiting to be written, for the keys the screen does not hold.
    fn pending_value(&self, key: &str) -> Option<serde_json::Value> {
        self.settings_pending
            .borrow()
            .iter()
            .rev()
            .find_map(|c| match (key, c) {
                ("update_prerelease", Change::UpdatePrerelease(on)) => Some(json!(on)),
                ("lists", Change::Lists(l)) => Some(json!(l)),
                ("calendars", Change::Calendars(l)) => Some(json!(l)),
                _ => None,
            })
    }
}

impl<S: Screen> model::Host for Ui<S> {
    fn settings(&self) -> Option<&Settings> {
        self.settings.as_ref()
    }

    /// What the screen holds now: every change is applied at once and written a second later.
    fn live(&self, key: &str) -> Option<serde_json::Value> {
        let (on, start, end) = self.desk.borrow().night;
        let hub = self.hub_tx.borrow().is_some();
        Some(match key {
            "volume" => json!(self.volume.get()),
            "voice_offset" => json!(self.voice_offset.get()),
            "night_cap" => json!(model::cap_key(self.night_cap.get())),
            "language" => json!(self.locale.borrow().code),
            "widgets" => json!(
                self.widget_on
                    .borrow()
                    .iter()
                    .map(|k| k.key())
                    .collect::<Vec<_>>()
            ),
            "widgets_every" => json!(self.widget_every_secs().to_string()),
            "widgets_currency" => json!(self.widget_currency.borrow().clone()),
            "check_openings" => json!(self.widget_ha.borrow().openings),
            "check_batteries" => json!(self.widget_ha.borrow().batteries),
            "widget_order" => json!(
                self.widget_order
                    .borrow()
                    .iter()
                    .map(|k| k.key())
                    .collect::<Vec<_>>()
            ),
            "night_on" => json!(on),
            "night_start" => json!(start),
            "night_end" => json!(end),
            "home_compact" => json!(self.home_compact.get()),
            "home_bare" => json!(self.home_bare.get()),
            "wake_sensitivity" => {
                json!(WakeSensitivity::from_step(self.screen.get_wake_step()).key())
            }
            "listen_sound" => {
                json!(ListenSound::from_step(self.screen.get_listen_step()).key())
            }
            "keep_conversations" => json!(self.history.borrow().keeps()),
            "memory" => json!(self.memory.get()),
            "conversation_mode" => json!(self.screen.get_conversation_mode()),
            "conversation_max" => json!(self.screen.get_conversation_max()),
            "lists" if hub => json!(self.choice.borrow().lists),
            "calendars" if hub => json!(self.choice.borrow().calendars),
            "agenda_notice" => json!(crate::ui::agenda::lead_key(self.agenda.borrow().lead)),
            "music_assistant" => json!(self.player.borrow().on),
            "panel" => json!(self.panel.borrow().on),
            // Not held by the screen: the file (or a change still to write, below).
            _ => return self.pending_value(key),
        })
    }

    fn save(&self, change: &Change) {
        if self.settings.is_none() {
            return;
        }
        {
            let mut p = self.settings_pending.borrow_mut();
            // The latest of each kind (of each page for a page's list): Night and Widgets
            // carry their whole section; a page added or removed is never dropped.
            p.retain(|c| !c.replaced_by(change));
            p.push(change.clone());
        }
        if let Some(me) = self.this.borrow().upgrade() {
            let w = Rc::downgrade(&me);
            self.settings_timer
                .start(TimerMode::SingleShot, SETTINGS_WRITE_AFTER, move || {
                    if let Some(ui) = w.upgrade() {
                        ui.flush_settings();
                    }
                });
        } else {
            self.flush_settings();
        }
    }

    fn dynamic_options(&self, key: &str) -> Vec<(String, String)> {
        match key {
            "language" => self
                .character
                .languages()
                .map(|code| {
                    let name = locale::load(&self.opts.locales, code)
                        .map_or_else(|_| code.to_uppercase(), |l| l.name);
                    (code.to_string(), name)
                })
                .collect(),
            "lists" => self.choice.borrow().known.todo.clone(),
            "calendars" => self.choice.borrow().known.calendar.clone(),
            _ => Vec::new(),
        }
    }

    fn apply(&self, change: Change) {
        self.apply_setting(change);
        // A change from the panel shows on the open page; the screen's own as well.
        self.refresh_settings();
    }
}

/// Everything that depends on the language; returns the locale in use (English if `lang`
/// has none).
pub fn set_language<S: Screen>(
    app: &S,
    c: &Character,
    locales: &Path,
    lang: &str,
) -> Result<Locale, String> {
    let text = locale::load_or_english(locales, lang).map_err(|e| e.join("; "))?;
    set_character(app, c, lang);
    set_body_text(app, &text, &c.name);
    let rows: Vec<(String, String, bool)> = c
        .languages()
        .map(|code| {
            let name = locale::load(locales, code).map_or_else(|_| code.to_uppercase(), |l| l.name);
            (code.to_string(), name, code == lang)
        })
        .collect();
    app.set_languages(&rows);
    Ok(text)
}

impl<S: Screen> Ui<S> {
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
                self.refresh_volume_more();
                self.tick_clock();
            }
            Change::HomeBare(on) => {
                self.home_bare.set(on);
                self.screen.set_home_bare(on);
                log::info!(event = "home_bare", on = on; "home: {}", if on { "without buttons" } else { "with buttons" });
                self.refresh_desk();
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
            Change::VoiceOffset(steps) => {
                self.voice_offset.set(steps);
                self.send(UiEvent::VoiceOffset(steps));
                self.refresh_volume_more();
            }
            Change::NightCap(percent) => {
                self.night_cap.set(percent);
                self.send(UiEvent::NightCap(percent));
                self.refresh_volume_more();
            }
            Change::WakeSensitivity(s) => {
                self.screen.set_wake_step(s.step());
                // The core saves it too and has the wake word thread apply it.
                self.send(UiEvent::WakeSensitivity(s));
            }
            Change::ListenSound(s) => {
                self.screen.set_listen_step(s.step());
                // The core plays it: from the next time he listens on.
                self.send(UiEvent::ListenSound(s));
            }
            Change::KeepConversations(keep) => {
                self.history.borrow_mut().set_keep(keep);
                self.refresh_desk();
            }
            Change::Memory(on) => {
                self.memory.set(on);
                self.screen.set_memory_on(on);
                log::info!(event = "memory", on = on; "memory: {}", if on { "on" } else { "off" });
                // At once in the file: the thread that tells the brain reads it there, and the
                // setup then has Home Assistant read the tools again.
                self.flush_settings();
                if let Some(s) = self.ha_setup.borrow().as_ref() {
                    let _ = s.tx.send(crate::ha::setup::SetupCmd::Tools);
                }
                self.show_memories();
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
            Change::Alarms(m) => {
                self.show_alarm_manner(m);
                self.send(UiEvent::Alarms(m));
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
            Change::AgendaNotice(minutes) => self.agenda_notice_set(minutes),
            Change::Panel(on) => self.panel_switched(on),
            Change::MusicAssistant(on) => self.player_switched(on),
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
                self.show_agenda_notice();
                self.refresh_agenda();
                self.render_recipe();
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
        self.refresh_player();
        let l = self.locale.borrow();
        let (on, start, end) = self.desk.borrow().night;
        let screen = if on {
            l.text("night_on")
                .replace("{from}", &format!("{start:02}"))
                .replace("{to}", &format!("{end:02}"))
        } else {
            l.text("night_off").to_string()
        };
        self.screen
            .set_ha_linked(self.ha_linked.get() && self.ha_setup.borrow().is_some());
        let wake = match self.screen.get_wake_step() {
            ..0 => "wake_less",
            0 => "wake_normal",
            1.. => "wake_more",
        };
        self.refresh_volume_more();
        self.screen.set_settings_values(&SettingsView {
            language_name: l.name.clone(),
            voice_summary: l
                .text("settings_voice_value")
                .replace("{language}", &l.name)
                .replace("{wake}", &l.text(wake).to_lowercase()),
            brains: BRAIN.into(),
            ha_status: l.text(self.ha_line()).into(),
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
        drop(l);
        // More's Settings tile says how Home Assistant is.
        self.refresh_tiles();
    }

    /// How Home Assistant is, in a word or two (a key of the locales; "ha_connected": all fine):
    /// its Settings row and More's tile. What needs fixing is on its page.
    pub(super) fn ha_line(&self) -> &'static str {
        if !self.ha_linked.get() {
            "ha_not_linked"
        } else if self.ha_page.borrow().attention {
            "cc_check"
        } else if self.link_state.get() == ha_ui::Link::Away {
            "ha_not_answering"
        } else {
            "ha_connected"
        }
    }
}
