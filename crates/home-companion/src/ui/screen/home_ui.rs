// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The home and its widget: clock, weather, markets, cities, notes, trends, and their settings.

use super::*;
use crate::ha::events::NotFired;

/// The words of the widget's pages.
pub(super) fn widget_words(l: &Locale) -> widgets::Words<'_> {
    let ch = |k: &str, d: char| l.text(k).chars().next().unwrap_or(d);
    widgets::Words {
        next: l.text("widget_next"),
        weather: l.text("widget_weather"),
        shopping: l.text("widget_shopping"),
        quotes: l.text("widget_quotes"),
        cities: l.text("widget_cities"),
        notes: l.text("widget_notes"),
        sensors: l.text("widget_sensors"),
        check: l.text("widget_check"),
        playing: l.text("widget_playing"),
        home: l.text("widget_home"),
        today: l.text("calendar_today"),
        tomorrow: l.text("calendar_tomorrow"),
        to_buy: l.text("tile_shopping"),
        data_from: l.text("widget_data_from"),
        window: l.text("widget_window"),
        open: l.text("widget_open"),
        battery: l.text("widget_battery"),
        openings: l.text("check_page_openings"),
        batteries: l.text("check_page_batteries"),
        at_home: l.text("widget_at_home"),
        away: l.text("widget_away"),
        radio: l.text("widget_radio"),
        radio_invite: l.text("widget_radio_invite"),
        radio_invite_text: l.text("widget_radio_invite_text"),
        decimal: ch("number_decimal", '.'),
        group: ch("number_group", ','),
    }
}

/// A card of the home as it was drawn.
#[derive(Debug, Clone, Copy)]
pub(super) struct Spot {
    /// Which of Home Assistant's cards it is ([`cards::HaCards::serials`]); None: another's.
    serial: Option<u64>,
    /// How many places down it starts, and how many it takes.
    at: (usize, usize),
    /// It is there, as it is, since then.
    since: Instant,
}

/// A card that has just come, or moved, does not answer: the finger was for what was there before.
const MOVED_FOR: Duration = Duration::from_millis(500);

impl<S: Screen> Ui<S> {
    /// Card `i` of the home has just come where it is.
    pub(super) fn card_moved(&self, i: usize) -> bool {
        let spots = self.card_spots.borrow();
        spots.get(i).is_none_or(|s| s.since.elapsed() < MOVED_FOR)
    }

    /// Which of Home Assistant's cards card `i` of the home is, as it was drawn, if it is one and is
    /// still there.
    pub(super) fn ha_card_nth(&self, i: usize) -> Option<usize> {
        let serial = self.card_spots.borrow().get(i)?.serial?;
        let now = self.desk.borrow().ha_cards.serials();
        now.iter().position(|s| *s == serial)
    }

    /// The cards that are drawn now.
    fn note_spots(&self, picked: &[super::super::CardView], serials: Vec<u64>) {
        let mut serials = serials.into_iter();
        let mut spots = self.card_spots.borrow_mut();
        let mut start = 0;
        let new = (picked.iter().enumerate())
            .map(|(i, c)| {
                let ha = cards::HA_KINDS.contains(&c.kind);
                let serial = if ha { serials.next() } else { None };
                let at = (start, c.slots());
                start += c.slots();
                let same = |s: &&Spot| (s.serial, s.at) == (serial, at);
                let since = spots.get(i).filter(same).map(|s| s.since);
                Spot {
                    serial,
                    at,
                    since: since.unwrap_or_else(Instant::now),
                }
            })
            .collect();
        *spots = new;
    }

    /// As if the cards had been there for long.
    #[cfg(test)]
    pub(super) fn cards_settled(&self) {
        for s in self.card_spots.borrow_mut().iter_mut() {
            s.since -= MOVED_FOR;
        }
    }

    /// What a touch on the home, its cards and its widget does.
    pub(super) fn wire_home(self: &Rc<Self>) {
        self.screen.set_home_compact(self.home_compact.get());
        self.screen.set_home_bare(self.home_bare.get());
        let ui = Rc::downgrade(self);
        self.screen.on_state_changed(move |app, s| {
            let Some(ui) = ui.upgrade() else { return };
            let (screen, pose) = view(ui.view.get());
            // The core's view, or a debug key (1-5 in the simulator).
            let state = if s == screen {
                pose
            } else {
                character_state(&s)
            };
            ui.set_pose(app, state);
        });
        let tx = self.core.clone();
        let ui = Rc::downgrade(self);
        self.screen.on_message_ok(move |i| {
            // A card from Home Assistant: its own OK.
            if let Some(ui) = ui.upgrade()
                && ui.ha_card_nth(i).is_some()
            {
                if !ui.card_moved(i) {
                    ui.ha_card_ok(i);
                }
                return;
            }
            // The message card on the home is the first reminder while there is one.
            if let Some(ui) = ui.upgrade()
                && ui.ack_reminder()
            {
                return;
            }
            let _ = tx.send(CoreEvent::Ui(UiEvent::MessageOk(i)));
        });
        let ui = Rc::downgrade(self);
        self.screen.on_card_action(move |i, n| {
            if let Some(ui) = ui.upgrade() {
                ui.ha_card_action(i, n);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_ready_dismissed(move || {
            if let Some(ui) = ui.upgrade() {
                ui.desk.borrow_mut().setup_ready = false;
                ui.refresh_home();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_widget_tapped(move || {
            if let Some(ui) = ui.upgrade()
                && let Some(page) = ui.widget.borrow_mut().tap(Instant::now())
            {
                // Before the screen opens its page (the markets', the cities'): that page's.
                ui.widget_opened.set(Some(page));
                let key = page.key();
                log::info!(event = "widget", page = key.as_str(), why = "tap"; "widget: {key} opened");
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_widget_toggled(move |key, on| {
            if let Some(ui) = ui.upgrade() {
                ui.widget_toggled(&key, on);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_widget_every_stepped(move |d| {
            if let Some(ui) = ui.upgrade() {
                ui.widget_every_stepped(d);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_city_chosen(move |_| {
            if let Some(ui) = ui.upgrade() {
                ui.refresh_city();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_widget_swiped(move |dir| {
            if let Some(ui) = ui.upgrade() {
                let shown = ui.widget.borrow_mut().swipe(dir, Instant::now());
                if let Some(s) = shown {
                    ui.show_widget(&s);
                }
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_widget_peeked(move |dir| {
            if let Some(ui) = ui.upgrade() {
                let beside = ui.widget.borrow_mut().peek(dir, Instant::now());
                ui.show_widget_beside(beside.as_ref());
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_home_compact_changed(move |on| {
            if let Some(ui) = ui.upgrade() {
                model::commit(&*ui, Change::HomeCompact(on));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_home_bare_changed(move |on| {
            if let Some(ui) = ui.upgrade() {
                model::commit(&*ui, Change::HomeBare(on));
            }
        });
    }

    pub(super) fn refresh_home(&self) {
        self.render_card_pose();
        if self.opts.demo.as_ref().is_some_and(|d| d.cards) {
            return;
        }
        let l = self.locale.borrow();
        let w = |k: &str| l.text(k).to_string();
        let timers = self.visible_timers();
        let on = self.widget_on.borrow().clone();
        let d = self.desk.borrow();
        let offline =
            self.view.get() == Phase::Offline && self.motion.borrow().loading_until.is_none();
        let of = |i: usize, n: usize| {
            w("of")
                .replace("{i}", &i.to_string())
                .replace("{n}", &n.to_string())
        };
        let more = |n: usize| w("more_timers").replace("{n}", &n.to_string());
        let cw = CardWords {
            of: &of,
            more_timers: &more,
            paused: l.text("paused"),
        };
        let reminders: Vec<(String, String)> = d
            .reminders
            .iter()
            .map(|(_, t, x)| (t.clone(), x.clone()))
            .collect();
        let shopping = d
            .shopping
            .as_ref()
            .filter(|v| lists::count(v) > 0)
            .map(|v| {
                let n = lists::count(v);
                let more = if n > 3 { " …" } else { "" };
                (
                    w("shopping_card").replace("{n}", &n.to_string()),
                    format!("{}{more}", lists::first_texts(v, 3).join(" · ")),
                )
            });
        let now = self.now() as i64; // the demo clock in screenshots
        // The next reminder or calendar event, whichever comes first.
        let mut next = next::merge(&d.upcoming, &d.events, now);
        // An appointment with its notice on is on that card already.
        next.retain(|n| {
            !n.event
                || !d
                    .ha_cards
                    .has(&crate::ui::agenda::card_id(n.at, &n.text, &n.calendar))
        });
        let upcoming = next.first().map(|n| {
            let (hm, day) = local_hm(n.at);
            let today = local_hm(now).1;
            let when = match (day - today, n.all_day) {
                (0, true) => w("when_allday_today"),
                (1, true) => w("when_allday_tomorrow"),
                (_, true) => short_date(&l, n.at),
                (0, false) => w("when_today").replace("{t}", &hm),
                (1, false) => w("when_tomorrow").replace("{t}", &hm),
                _ => w("when_day")
                    .replace("{d}", &short_date(&l, n.at))
                    .replace("{t}", &hm),
            };
            let more = if next.len() > 1 {
                format!(" (+{})", next.len() - 1)
            } else {
                String::new()
            };
            let key = if n.event {
                "next_event"
            } else {
                "next_reminder"
            };
            (
                format!("{}{more}", w(key).replace("{when}", &when)),
                n.text.clone(),
            )
        });
        let upcoming_event = next.first().is_some_and(|n| n.event);
        let mut ha_cards = d.ha_cards.views(l.text("ha_card_title"));
        for (c, why) in ha_cards.iter_mut().zip(d.ha_cards.failed()) {
            match why {
                Some(NotFired::Away) => c.1 = l.text("card_no_ha").to_string(),
                Some(NotFired::Refused) => c.1 = l.text("card_not_admin").to_string(),
                None => (),
            }
        }
        let ha_buttons = match self.card_buttons_shown() {
            true => d.ha_cards.buttons(),
            false => Vec::new(),
        };
        let snoozed = (d.snoozed.first()).map(|s| {
            let when = w("when_today").replace("{t}", &s.time);
            let title = w("next_alarm").replace("{when}", &when);
            (title, desk_ui::snoozed_until(&l, s))
        });
        let next = crate::alarms::Alarms::from_list(d.alarms.clone())
            .next_within(now, 24 * 60)
            .map(|(a, at)| {
                let when = crate::alarms::when_text(&l, now, at);
                // "Una volta" says nothing on a card: only repeating alarms show their days.
                let days = if a.days == 0 {
                    String::new()
                } else {
                    crate::alarms::days_text(a.days, &l.days, |k| l.text(k).to_string())
                };
                (w("next_alarm").replace("{when}", &when), days)
            });
        let alarm = snoozed.or(next);
        // The setup in Home Assistant needs the user (found by the check by itself): "Complete"
        // when an AI appeared since, otherwise something to fix. Not while Home Assistant is away
        // or cannot find the satellite: that card leads to the same page.
        let link = self.link_state.get();
        let setup = {
            let p = self.ha_page.borrow();
            (p.attention && self.ha_linked.get() && link != ha_ui::Link::Lost && !offline).then(
                || {
                    let complete = p.rows.iter().any(|r| r.key == "ha_agent_missing");
                    let k = if complete {
                        "setup_card_complete"
                    } else {
                        "setup_card_fix"
                    };
                    let name = &self.character.name;
                    (
                        word(&l, &format!("{k}_title"), name),
                        word(&l, &format!("{k}_text"), name),
                    )
                },
            )
        };
        // The way back to a mirrored screen, while the user is elsewhere.
        let mirror = d
            .mirror
            .as_ref()
            .filter(|_| self.screen.get_page() != super::super::mirror::PAGE)
            .map(|i| super::super::mirror::card(l.text("mirror"), l.text("mirror_back"), i));
        let ready = d.setup_ready.then(|| (w("ready_title"), w("ready_text")));
        // A house command that went through, after its pop-up: the first card.
        let done = {
            let h = self.house.borrow();
            h.done.as_ref().filter(|_| !h.popup()).map(|c| {
                let (line, _, _) = c.texts(l.text("house_and_more"), l.text("house_others"));
                let (name, state) = house::split_line(&line);
                (name.to_string(), state.to_string(), c.undo)
            })
        };
        let alive = Alive {
            done,
            status: if self.audio_down.get() {
                Some((w("audio_down_title"), w("audio_down_text")))
            } else {
                None
            },
            link: if offline {
                Some((w("offline_title"), w("offline_text")))
            } else {
                (link == ha_ui::Link::Lost).then(|| self.lost_words(&l))
            },
            setup,
            panel: self.panel_card(),
            ready,
            mirror,
            alarm,
            upcoming,
            upcoming_event,
            shopping,
            messages: &reminders,
            ha: &ha_cards,
            cameras: &d.ha_cards.cameras(),
            buttons: &ha_buttons,
            asked: &d.ha_cards.asked(),
            recipe: self.recipe_card(),
            timers: &timers,
            // The sound of a mirrored screen is not music: no card for it.
            music: d.music.as_ref().filter(|_| d.mirror.is_none()).map(|m| {
                (
                    m.title.clone(),
                    if m.artist.is_empty() {
                        m.source.clone()
                    } else {
                        format!("{} · {}", m.artist, m.source)
                    },
                    !d.music_paused,
                )
            }),
            answer: d
                .last_answer
                .as_ref()
                // The good morning just said has its own card, with the same words.
                .filter(|(a, _)| d.reminders.first().is_none_or(|r| r.2 != *a))
                .map(|(a, _)| (w("last_answer"), a.clone())),
            next_in_widget: on.contains(&WidgetKind::Next.into()),
            shopping_in_widget: on.contains(&WidgetKind::Shopping.into()),
            music_in_widget: self.radio.borrow().on() && on.contains(&WidgetKind::Radio.into()),
        };
        let mut picked = cards::pick_n(&alive, &cw, self.max_cards());
        // The good morning is longer than a line: its card opens.
        let title = l.text("briefing_title");
        if let Some((_, _, text)) = d.reminders.first().filter(|r| r.1 == title)
            && let Some(c) = picked.iter_mut().find(|c| c.kind == "reminder")
        {
            c.kind = "briefing";
            self.screen.set_briefing(title, text);
        }
        *self.card_kinds.borrow_mut() = picked.iter().map(|c| c.kind).collect();
        self.note_spots(&picked, d.ha_cards.serials());
        self.cards_slots.set(picked.iter().map(|c| c.slots()).sum());
        self.screen.set_cards(&picked);
        self.house_camera.borrow_mut().on_home = picked
            .iter()
            .position(|c| c.picture)
            .and_then(|i| self.ha_card_at(i))
            .and_then(|c| c.camera);
        drop(d);
        drop(l);
        self.refresh_widget();
    }

    /// The widget's pages from the data as it is now, offered to the turn with the slots the
    /// cards leave free (the page on screen keeps its data until it comes back: widgets::Band).
    pub(super) fn refresh_widget(&self) {
        let on = self.widget_on.borrow().clone();
        // Full or one line, never between (widgets::size).
        let slots = if on.is_empty() {
            0
        } else {
            widgets::size(self.max_cards().saturating_sub(self.cards_slots.get()))
        };
        let l = self.locale.borrow();
        let d = self.desk.borrow();
        let now = self.now() as i64;
        let next = next::merge(&d.upcoming, &d.events, now);
        let today = if self.opts.demo.is_some() {
            DEMO_DATE.to_string()
        } else {
            crate::ha::local_date()
        };
        let (columns, hero) = self
            .weather
            .borrow()
            .as_ref()
            .map(|w| {
                (
                    super::super::weather::widget_columns(w, &l, &today, now, &|t| local_hm(t).0),
                    Some(super::super::weather::hero(w, &l, &today, now, &local_hm)),
                )
            })
            .unwrap_or_default();
        let words = widget_words(&l);
        if !self.city_weather.borrow().is_empty() {
            self.widget_data.borrow_mut().cities = self.city_rows(now);
        }
        let picks = self.widget_picks(&l, &|id: &str| id.to_string());
        let custom = self.custom_pages();
        let radio = self.radio_source();
        let sounds = self.sounds_source();
        let intercom = self.intercom_source();
        let data = self.widget_data.borrow();
        let sources = widgets::Sources {
            next: &next,
            weather: columns,
            weather_hero: hero,
            shopping: d.shopping.as_deref(),
            quotes: &data.quotes,
            cities: &data.cities,
            notes: &data.notes,
            sensors: &data.sensors,
            check: &data.check,
            playing: data.playing.as_ref(),
            people: &data.people,
            custom: &custom,
            picks: &picks,
            radio: self.opts.radio.then_some(&radio),
            sounds: sounds.as_ref(),
            intercom: intercom.as_ref(),
        };
        let mut pages = widgets::pages(&sources, &on, &words, now, &local_hm);
        // The markets in the order chosen, every one of them: one whose price has not come yet
        // (after a start, the sources answer one at a time) waits with "…" instead of missing.
        for p in pages.iter_mut().filter(|p| p.kind == WidgetKind::Quotes) {
            if let Some(pk) = picks.iter().find(|x| x.page == p.page()) {
                *p = widgets::waiting(p.page(), Some(p.clone()), pk, &words);
            }
        }
        drop(data);
        drop(d);
        drop(l);
        let shown = self.widget.borrow_mut().offer(pages, slots, Instant::now());
        if let Some(s) = shown {
            self.show_widget(&s);
        }
        self.radio_pin();
    }

    /// What each page of the kinds that repeat shows, in `l`'s words: its items (keys and
    /// names; `sensor_name` names an entity) and its title.
    pub(super) fn widget_picks(
        &self,
        l: &Locale,
        sensor_name: &dyn Fn(&str) -> String,
    ) -> Vec<widgets::Picks> {
        // The demos draw their sample data as it is, chosen by nobody.
        if self.opts.demo.is_some() {
            return Vec::new();
        }
        widgets::picks_of(
            &self.widget_order.borrow(),
            &widgets::AllLists {
                quotes: &self.widget_quotes.borrow(),
                cities: &self.widget_cities.borrow(),
                sensors: &self.widget_sensors.borrow(),
                names: &self.widget_names.borrow(),
            },
            sensor_name,
            &|k| l.text(k).to_string(),
        )
    }

    /// Settings → Widgets as they are.
    pub(super) fn refresh_widget_settings(&self) {
        let l = self.locale.borrow();
        let on = self.widget_on.borrow();
        let summary = if on.is_empty() {
            l.text("widgets_off").to_string()
        } else {
            l.text("widgets_on").replace("{n}", &on.len().to_string())
        };
        let names = self.widget_names.borrow();
        let pages: Vec<widgets::PageSetting> = self
            .widget_order
            .borrow()
            .iter()
            // The radio (or the sounds) turned off in the configuration: no row for it.
            .filter(|k| self.opts.radio || k.kind != WidgetKind::Radio)
            .filter(|k| self.opts.sounds || k.kind != WidgetKind::Sounds)
            .map(|k| widgets::PageSetting {
                page: *k,
                label: self
                    .custom_name(*k)
                    .unwrap_or_else(|| model::page_label(*k, &names, &|w| l.text(w).to_string())),
                on: on.contains(k),
                hint: self.widget_hint(*k, &l),
            })
            .collect();
        let every = self.widget_every.get().map_or(0, |d| d.as_secs() as u32);
        self.screen.set_widget_settings(&pages, every, &summary);
    }

    /// The line under a page in Settings → Widgets: what it shows is chosen from the
    /// browser (and how many are chosen).
    fn widget_hint(&self, page: WidgetPage, l: &Locale) -> String {
        let kind = page.kind;
        let count = match kind {
            WidgetKind::Quotes | WidgetKind::Cities | WidgetKind::Sensors => {
                self.widget_chosen(page)
            }
            WidgetKind::Notes => return l.text("widgets_hint_notes").to_string(),
            WidgetKind::Radio => {
                return super::super::radio_view::favourites_hint(
                    &self.radio.borrow().favourites,
                    &|k| l.text(k).to_string(),
                );
            }
            _ => return String::new(),
        };
        // Where they are chosen, how many or none yet.
        format!(
            "{} · {}",
            l.text(&format!("widgets_hint_{}", kind.key()))
                .replace("{n}", &count.to_string()),
            l.text("widgets_hint_browser")
        )
    }

    /// How many items of a page are chosen from the browser (markets, cities, sensors).
    fn widget_chosen(&self, page: WidgetPage) -> usize {
        match page.kind {
            WidgetKind::Quotes => self.widget_quotes.borrow().get(page.n).len(),
            WidgetKind::Cities => self.widget_cities.borrow().get(page.n).len(),
            WidgetKind::Sensors => self.widget_sensors.borrow().get(page.n).len(),
            _ => 0,
        }
    }

    /// A switch of Settings → Widgets: the page joins or leaves the turn (and Next and
    /// Shopping go back to being cards when theirs is off); saved.
    pub(super) fn widget_toggled(&self, key: &str, on: bool) {
        let Some(kind) = WidgetPage::from_key(key) else {
            return;
        };
        let list: Vec<WidgetPage> = {
            let now = self.widget_on.borrow();
            self.widget_order
                .borrow()
                .iter()
                .copied()
                .filter(|k| if *k == kind { on } else { now.contains(k) })
                .collect()
        };
        log::info!(event = "widget_settings", page = key, on = on; "widget: {key} {}", if on { "on" } else { "off" });
        model::commit(self, Change::Widgets(list, self.widget_every_secs()));
    }

    /// "Change every": one step along 20 s, 30 s, 1 min, by hand.
    pub(super) fn widget_every_stepped(&self, d: i32) {
        let now = self.widget_every_secs();
        let choices = widgets::EVERY_CHOICES;
        let i = choices.iter().position(|c| *c == now).unwrap_or(0) as i32;
        let next = choices[(i + d.signum()).clamp(0, choices.len() as i32 - 1) as usize];
        log::info!(event = "widget_settings", every = next; "widget: every {next} s (0 = by hand)");
        let on = self.widget_on.borrow().clone();
        model::commit(self, Change::Widgets(on, next));
    }

    pub(super) fn widget_every_secs(&self) -> u32 {
        self.widget_every.get().map_or(0, |d| d.as_secs() as u32)
    }

    /// The home is not on screen, or not to be looked at: the widget's turn stands still.
    pub(super) fn widget_paused(&self) -> bool {
        let d = self.desk.borrow();
        self.screen.get_page() != "home"
            || super::super::webview::visible()
            || d.mirror.is_some() && self.screen.get_page() == super::super::mirror::PAGE
            || !matches!(self.view.get(), Phase::Home | Phase::Offline)
            || d.night_shown
            || d.notice.is_some()
            || super::super::backlight::screen_off()
            || self.screen.get_control_open()
            || !self.screen.get_dialog().is_empty()
    }

    /// What the feeds fetch: the choices as they are now.
    pub(super) fn configure_feeds(&self) {
        let config = crate::feeds::FeedsConfig {
            quotes: self.widget_quotes.borrow().union(|q| q.key()),
            currency: self.widget_currency.borrow().clone(),
            cities: self.widget_cities.borrow().union(|c| c.id),
            fahrenheit: self.fahrenheit.get(),
        };
        self.feeds.borrow_mut().configure(config);
    }

    /// The feeds' second: whether they may ask the internet now (their page on, not the night,
    /// the screen on), and their new data into the widget (shown when its page comes back).
    fn tick_feeds(&self) {
        let (night, off) = (
            self.desk.borrow().night_now,
            super::super::backlight::screen_off(),
        );
        // Home Assistant's curves wait too.
        if self.ha_quiet.get() != Some(night || off)
            && let Some(tx) = self.hub_tx.borrow().as_ref()
        {
            self.ha_quiet.set(Some(night || off));
            let _ = tx.send(HubCmd::Quiet(night || off));
        }
        let on = |k: WidgetKind| self.widget_on.borrow().iter().any(|p| p.kind == k);
        let active = crate::feeds::Active {
            quotes: crate::feeds::plan::active(
                on(WidgetKind::Quotes),
                !self.widget_quotes.borrow().is_empty(),
                night,
                !off,
            ),
            cities: crate::feeds::plan::active(
                on(WidgetKind::Cities),
                !self.widget_cities.borrow().is_empty(),
                night,
                !off,
            ),
        };
        let rev = {
            let mut f = self.feeds.borrow_mut();
            f.set_active(active);
            f.rev()
        };
        if rev != self.feeds_rev.get() {
            self.feeds_rev.set(rev);
            self.apply_feeds();
        }
    }

    /// The feeds' data in the screen's terms, for the chosen items in their order.
    pub(super) fn apply_feeds(&self) {
        let snap = self.feeds.borrow().snapshot();
        let quotes: Vec<widgets::Trend> = self
            .widget_quotes
            .borrow()
            .union(|q| q.key())
            .iter()
            .filter_map(|c| {
                let q = snap.quote(&c.key())?;
                use crate::feeds::{Source, plan};
                let interval = match (c.source, q.market_open) {
                    (Source::Coingecko, _) => plan::COINGECKO,
                    (_, true) => plan::YAHOO_OPEN,
                    (_, false) => plan::YAHOO_CLOSED,
                };
                Some(widgets::Trend {
                    key: c.key(),
                    name: c.name.clone(),
                    value: q.price,
                    decimals: q.decimals,
                    unit: q.unit.clone(),
                    prev: q.prev,
                    pct: true,
                    points: q.points.clone(),
                    low: q.low,
                    high: q.high,
                    at: q.at,
                    fresh: 2 * interval as i64,
                    max_age: 48 * 3600,
                })
            })
            .collect();
        self.widget_data.borrow_mut().quotes = quotes;
        *self.city_weather.borrow_mut() = self
            .widget_cities
            .borrow()
            .union(|c| c.id)
            .iter()
            .filter_map(|c| snap.city(c.id).cloned())
            .collect();
        self.refresh_widget();
    }

    /// The board: the widget's page and the notes' page, without the one waiting for Undo.
    pub(super) fn refresh_notes(&self) {
        let hidden = match self.desk.borrow().undo {
            Some(Undo::Note(id)) => Some(id),
            _ => None,
        };
        let board: Vec<brain_link::Note> = self
            .board
            .borrow()
            .iter()
            .filter(|n| Some(n.id) != hidden)
            .cloned()
            .collect();
        self.widget_data.borrow_mut().notes = board.iter().map(|n| n.text.clone()).collect();
        let l = self.locale.borrow();
        let rows: Vec<(i64, String, String)> = board
            .iter()
            .map(|n| (n.id, n.text.clone(), short_date(&l, n.created)))
            .collect();
        self.screen.set_notes(
            &rows,
            [
                l.text("widget_notes"),
                l.text("notes_hint"),
                l.text("notes_empty"),
            ],
        );
        drop(l);
        self.refresh_widget();
    }

    /// The page of what to check: which doors and windows are open, which batteries are low.
    pub(super) fn refresh_to_check(&self) {
        let l = self.locale.borrow();
        let (openings, batteries) =
            widgets::check_lists(&self.widget_data.borrow().check, l.text("widget_open"));
        self.screen.set_to_check(&openings, &batteries);
    }

    /// The markets' or the sensors' page, as the data is now.
    pub(super) fn refresh_trends(&self) {
        let l = self.locale.borrow();
        let w = widget_words(&l);
        let kind = self.screen.get_trends_kind();
        let quotes = kind != "sensors";
        let page = self.opened(if quotes {
            WidgetKind::Quotes
        } else {
            WidgetKind::Sensors
        });
        let title = model::page_label(page, &self.widget_names.borrow(), &|k| {
            l.text(k).to_string()
        });
        let data = self.widget_data.borrow();
        let all = if quotes { &data.quotes } else { &data.sensors };
        // That page's items, in its order.
        let keys: Vec<String> = if quotes {
            self.widget_quotes
                .borrow()
                .get(page.n)
                .iter()
                .map(|q| q.key())
                .collect()
        } else {
            self.widget_sensors.borrow().get(page.n).to_vec()
        };
        let items: Vec<widgets::Trend> = keys
            .iter()
            .filter_map(|k| all.iter().find(|t| t.key == *k).cloned())
            .collect();
        let items = if keys.is_empty() && self.opts.demo.is_some() {
            all.clone()
        } else {
            items
        };
        let symbols: Vec<(String, String)> = self
            .widget_quotes
            .borrow()
            .union(|q| q.key())
            .iter()
            .map(|c| (c.key(), c.id.to_ascii_uppercase()))
            .collect();
        let details = |t: &widgets::Trend| -> String {
            if quotes {
                symbols
                    .iter()
                    .find(|(k, _)| *k == t.key)
                    .map(|(_, id)| id.clone())
                    .unwrap_or_default()
            } else {
                t.unit.clone()
            }
        };
        let cards = widgets::trend_cards(
            &items,
            &details,
            &w,
            l.text("trends_high"),
            l.text("trends_low"),
            self.now() as i64,
            &local_hm,
        );
        let footer = if quotes {
            l.text("trends_credit_markets")
        } else {
            ""
        };
        self.screen.set_trends(&title, &cards, footer);
    }

    /// The page of `kind` a tap on the widget opened (else its first).
    pub(super) fn opened(&self, kind: WidgetKind) -> WidgetPage {
        self.widget_opened
            .get()
            .filter(|p| p.kind == kind && self.widget_order.borrow().contains(p))
            .unwrap_or_else(|| kind.into())
    }

    /// The other cities' page: the one chosen on its chips (the first at first), its weather as
    /// the home's weather page shows it, in its own time.
    pub(super) fn refresh_city(&self) {
        let l = self.locale.borrow();
        let page = self.opened(WidgetKind::Cities);
        let lists = self.widget_cities.borrow();
        let choices = lists.get(page.n);
        let weather = self.city_weather.borrow();
        let shown: Vec<(
            &crate::feeds::CityChoice,
            &crate::feeds::openmeteo::CityWeather,
        )> = choices
            .iter()
            .filter_map(|c| Some((c, weather.iter().find(|w| w.id == c.id)?)))
            .collect();
        let names: Vec<String> = shown.iter().map(|(c, _)| c.name.clone()).collect();
        let index =
            (self.screen.get_city_index().max(0) as usize).min(names.len().saturating_sub(1));
        let Some((c, cw)) = shown.get(index) else {
            return;
        };
        let now = self.now() as i64;
        let (w, today) = city_as_weather(cw, now);
        let text = super::super::weather::text(&w, &l);
        let there = (now + cw.utc_offset as i64).rem_euclid(86400);
        let condition = format!(
            "{} · {}",
            text.condition,
            l.text("city_local_time").replace(
                "{t}",
                &format!("{:02}:{:02}", there / 3600, there % 3600 / 60)
            )
        );
        let rows = super::super::weather::forecast_rows(&w, &l, &today, 5);
        self.screen.set_city(&super::super::weather::CityView {
            title: &c.name,
            names: &names,
            index,
            text: &text,
            condition: &condition,
            rows: &rows,
            footer: l.text("city_credit"),
        });
    }

    /// The other cities as the widget's rows: the time there now, the name, the sky, the
    /// temperature.
    pub(super) fn city_rows(&self, now: i64) -> Vec<widgets::CityRow> {
        samples::city_rows_of(
            &self.widget_cities.borrow().union(|c| c.id),
            &self.city_weather.borrow(),
            now,
        )
    }

    /// The widget's second: its turn, and at a new minute the page on screen with fresh data
    /// (what is over leaves Next).
    pub(super) fn tick_widget(&self, now: Instant, minute: bool) {
        self.tick_feeds();
        self.board_seen_again();
        if self.widget_on.borrow().is_empty() {
            return;
        }
        if minute {
            self.refresh_widget();
        }
        let paused = self.widget_paused();
        let shown = self
            .widget
            .borrow_mut()
            .tick(now, paused, self.widget_every.get(), minute);
        if let Some(s) = shown {
            self.show_widget(&s);
        }
    }

    /// The weather from Home Assistant (`None`: no real data, it goes away). Ignored in demo
    /// mode (`--state`: the sample).
    pub fn set_weather(&self, w: Option<Weather>) {
        if self.opts.demo.is_some() {
            return;
        }
        // The other cities in the home's unit: the last one known (a weather gone for a while
        // does not turn them back to °C).
        if let Some(f) = w.as_ref().map(|w| w.unit.contains('F'))
            && f != self.fahrenheit.get()
        {
            self.fahrenheit.set(f);
            self.configure_feeds();
        }
        *self.weather.borrow_mut() = w;
        self.render_weather();
        // The widget's weather page: new hours show when the page comes back.
        self.refresh_widget();
    }

    pub(super) fn render_weather(&self) {
        if self.opts.demo.is_some() {
            return;
        }
        let w = self.weather.borrow();
        let sample = Weather::sample();
        let shown = w.as_ref().or(self.opts.sample_weather.then_some(&sample));
        let l = self.locale.borrow();
        let text = shown.map(|w| (w.condition.clone(), super::super::weather::text(w, &l)));
        self.screen.set_weather(
            text.as_ref()
                .map(|(c, t)| (c.as_str(), t.condition.as_str(), t.rounded.as_str())),
        );
        if let (Some(w), Some((_, t))) = (shown, &text) {
            let rows = super::super::weather::forecast_rows(w, &l, &crate::ha::local_date(), 7);
            self.screen.set_weather_page(t.icon, &t.high, &t.low, &rows);
        }
    }

    /// Clock and date (every second; only a change redraws); the backlight when nothing moves;
    /// the night; a page left alone; the ringing time; the undo chip.
    pub fn tick_clock(&self) {
        if let Some(demo) = &self.opts.demo {
            // The window has its size by now: the landscape waits for it.
            if demo.sunrise.is_some() {
                self.step();
            }
            return;
        }
        self.tick_panel();
        self.tick_remote();
        self.tick_player();
        self.refresh_home_pose();
        self.feed_light();
        let now = Instant::now();
        self.board_home_tick(now);
        self.sheet_tick(now);
        let (gone, late) = {
            let cards = &mut self.desk.borrow_mut().ha_cards;
            (cards.expire(now), cards.give_up(now))
        };
        if late {
            self.ha_cards_changed();
        } else if gone {
            self.refresh_home();
        }
        let lighter = self.tick_sunrise();
        if self.update_night(now) {
            self.show(self.phase.get());
        } else if lighter || !self.frame_timer.running() {
            self.step();
        }
        let (wday, day, month, hour, minute) = local_now();
        let clock = format!("{hour:02}:{minute:02}");
        let new_minute = self.screen.get_clock() != clock;
        if new_minute {
            // Once a minute: the reminders still to come (set by voice through Home Assistant,
            // the brain does not tell), for the home's "next reminder" card.
            if let Some(b) = &self.brain {
                b.ask("jobs.list");
            }
            self.screen.set_clock(&clock);
            self.night_sheets();
            if self.motion.borrow().loading_until.is_none() && !self.trimmed.replace(true) {
                give_back_memory();
            }
            self.screen
                .set_date(&self.locale.borrow().date(wday, day as u32, month));
            self.refresh_night_line();
            self.refresh_tiles();
            self.agenda_look();
            self.refresh_agenda();
            self.refresh_agenda_tile();
        }
        self.tick_recipe();
        self.tick_room_lock(now, new_minute);
        // A page left alone goes home (not the setup page, not with a question open, not the
        // music page while there is music, not the board: like Home Assistant's view, it is
        // what the screen is for then).
        let page = self.screen.get_page();
        let touched = self.desk.borrow().touched;
        let music_on = self.desk.borrow().music.is_some();
        if page != "home"
            && !(matches!(page.as_str(), "music" | "radio" | "stations" | "news") && music_on)
            && page != "setup"
            && page != "welcome"
            && page != "find-ha"
            && page != super::super::mirror::PAGE
            && page != "board"
            && !self.recipe_lit(now)
            && !(page == "update" && self.update_going())
            && page != UPDATING
            && !(matches!(page.as_str(), "ha" | "ha-pick") && self.ha_page_waits(touched, now))
            && self.screen.get_dialog().is_empty()
            && touched.is_none_or(|t| now.duration_since(t) >= PAGE_IDLE)
        {
            if page == "ha-pick" {
                self.room_left();
            }
            self.screen.set_page("home");
        }
        self.tick_link(now);
        self.tick_widget(now, new_minute);
        if self.view.get() == Phase::Ringing {
            self.refresh_ringing();
        }
        // The full-screen reminder until OK: it sounds again every NOTICE_AGAIN (not at night,
        // not over a conversation), bright for a while each time.
        let again = {
            let mut d = self.desk.borrow_mut();
            let night = d.night_now;
            match d.notice.as_mut() {
                Some(n)
                    if !night
                        && now.duration_since(n.sounded)
                            >= if now.duration_since(n.since) < NOTICE_AGAIN_FOR {
                                NOTICE_AGAIN
                            } else {
                                NOTICE_AGAIN_LATER
                            } =>
                {
                    n.sounded = now;
                    Some(now.duration_since(n.since))
                }
                _ => None,
            }
        };
        if let Some(age) = again
            && !self.view.get().in_conversation()
        {
            log::info!(event = "reminder_notice"; "reminder: sounding again after {} s", age.as_secs());
            self.wake(WakeSource::Conversation);
            self.send(UiEvent::Reminder);
        }
        let bright = self
            .desk
            .borrow()
            .notice
            .as_ref()
            .is_some_and(|n| now.duration_since(n.sounded) < NOTICE_BRIGHT);
        if bright {
            self.motion.borrow_mut().awake.wake(now);
        }
        let expired = self
            .desk
            .borrow()
            .last_answer
            .as_ref()
            .is_some_and(|(_, t)| now.duration_since(*t) >= ANSWER_CARD);
        if expired {
            self.desk.borrow_mut().last_answer = None;
            self.refresh_home();
        }
    }
}

/// The last long answer stays as a card this long.
pub const ANSWER_CARD: Duration = Duration::from_secs(5 * 60);

/// A desk page left alone goes back home after this.
pub const PAGE_IDLE: Duration = Duration::from_secs(60);

/// A reminder full screen: its id, since when, the time it was for ("15:00").
pub(super) struct Notice {
    pub(super) id: i64,
    pub(super) since: Instant,
    pub(super) when: String,
    /// The last time it sounded.
    pub(super) sounded: Instant,
}

/// The screen stays bright this long for it, and again after each reminding sound (then it
/// dims like the home, the words stay until OK or "in 10 min").
pub const NOTICE_BRIGHT: Duration = Duration::from_secs(60);

/// Until OK (or "stop"), the reminder sounds again this often for its first minutes, then
/// every NOTICE_AGAIN_LATER (nobody home: not every 20 s for hours). By day only; the brain
/// also says it once after two minutes through Home Assistant.
pub const NOTICE_AGAIN: Duration = Duration::from_secs(15);

pub const NOTICE_AGAIN_FOR: Duration = Duration::from_secs(5 * 60);

pub const NOTICE_AGAIN_LATER: Duration = Duration::from_secs(3 * 60);

pub(super) fn event_rows(events: &[Upcoming], l: &Locale, now: i64) -> Vec<(String, String)> {
    let day_of = |t: i64| local_hm(t).1;
    next::today_tomorrow(events, now, &day_of)
        .into_iter()
        .map(|(offset, e)| {
            let day = l.text(if offset == 0 {
                "calendar_today"
            } else {
                "calendar_tomorrow"
            });
            let at = if e.all_day {
                l.text("calendar_all_day").to_string()
            } else {
                local_hm(e.start).0
            };
            (format!("{day} {at}"), e.title.clone())
        })
        .collect()
}

pub(crate) fn short_date(l: &Locale, ts: i64) -> String {
    let t = ts as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: localtime_r writes into `tm` only.
    if ts <= 0 || unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return String::new();
    }
    let month: String = l
        .months
        .get(tm.tm_mon as usize)
        .map(|m| m.chars().take(3).collect())
        .unwrap_or_default();
    // "13 nov", "13. Nov." (the locale's `short_date`).
    l.text("short_date")
        .replace("{d}", &tm.tm_mday.to_string())
        .replace("{m}", &month)
}

/// A city's weather as Home Assistant's (`ha::weather::Weather`), so the weather page's code
/// draws it; and its date today there ("2026-11-03").
pub(super) fn city_as_weather(
    w: &crate::feeds::openmeteo::CityWeather,
    now: i64,
) -> (Weather, String) {
    use crate::ha::weather::{ForecastDay, ForecastHour};
    let date = |t: i64| {
        let days = (t + w.utc_offset as i64).div_euclid(86400);
        let (y, m, d) = crate::logger::civil_from_days(days);
        format!("{y:04}-{m:02}-{d:02}")
    };
    let mut days = w.days.iter().map(|d| ForecastDay {
        // Noon of that day, so a time zone's midnight never falls on the day before.
        date: date(d.at + 12 * 3600 - w.utc_offset as i64),
        condition: d.cond.clone(),
        high: Some(d.high as f64),
        low: Some(d.low as f64),
        ..Default::default()
    });
    let today = date(now);
    let first = days.next();
    let (today_fc, mut next): (Option<ForecastDay>, Vec<ForecastDay>) = match first {
        Some(f) if f.date == today => (Some(f), Vec::new()),
        Some(f) => (None, vec![f]),
        None => (None, Vec::new()),
    };
    next.extend(days);
    (
        Weather {
            condition: w.cond.clone(),
            temperature: w.temp as f64,
            unit: w.unit.clone(),
            today: today_fc,
            next_days: next,
            hours: w
                .hours
                .iter()
                .map(|h| ForecastHour {
                    at: h.at,
                    condition: h.cond.clone(),
                    temperature: Some(h.temp as f64),
                })
                .collect(),
            ..Default::default()
        },
        today,
    )
}
