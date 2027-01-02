// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! A state of the pictures put on the screen.

use super::*;

impl<S: Screen> Ui<S> {
    /// v0.2's Home Assistant screens on sample data (`Demo::v02`): the home with a card from
    /// Home Assistant, a calendar event and two shopping lists; the weather page; Lists and
    /// calendars.
    fn show_demo_v02(&self, d: &Demo, l: &Locale) {
        let names = |k: &str| -> Vec<String> { l.sample(k).split('|').map(String::from).collect() };
        match d.v02 {
            "home" | "next" => {
                let mut desk = self.desk.borrow_mut();
                if d.v02 == "next" {
                    // The next event and the lists need room: no timer, no card.
                    desk.timers.clear();
                } else {
                    desk.ha_cards.apply(
                        crate::ha::events::CardEvent::Show(crate::ha::events::HaCard {
                            id: Some("washing".into()),
                            title: Some(l.sample("ha_card_title_sample").into()),
                            text: l.sample("ha_card_text").into(),
                            icon: Some("mdi:washing-machine".into()),
                            // Shown only if a pose "laundry" was downloaded (none in the
                            // screenshots); `card-pose`: the character's own "satisfied".
                            pose: Some(if d.card_pose { "satisfied" } else { "laundry" }.into()),
                            ..Default::default()
                        }),
                        Instant::now(),
                    );
                }
                desk.events = demo_events(l);
                let items = |v: &[&str]| -> Vec<(String, String)> {
                    v.iter().map(|t| (t.to_string(), t.to_string())).collect()
                };
                let n = names("list_names");
                desk.shopping = Some(vec![
                    ShopList {
                        entity: "todo.groceries".into(),
                        name: n[0].clone(),
                        items: items(&["Bread", "Milk"]),
                    },
                    ShopList {
                        entity: "todo.hardware".into(),
                        name: n[1].clone(),
                        items: items(&["Screws"]),
                    },
                ]);
            }
            what if what.starts_with("home-card-") => {
                use crate::ha::events::{CardButton, CardEvent, HaCard, NotFired};
                let urgent = what == "home-card-urgent";
                let words = l.sample("card_buttons").split('|');
                let card = HaCard {
                    id: Some("demo".into()),
                    title: Some(
                        l.sample(if urgent {
                            "card_urgent_title"
                        } else {
                            "ha_card_title_sample"
                        })
                        .into(),
                    ),
                    text: l
                        .sample(if urgent {
                            "card_urgent_text"
                        } else {
                            "ha_card_text"
                        })
                        .into(),
                    icon: Some("mdi:washing-machine".into()),
                    urgent,
                    buttons: words
                        .filter(|_| !urgent)
                        .enumerate()
                        .map(|(i, w)| CardButton {
                            id: i.to_string(),
                            label: w.into(),
                        })
                        .collect(),
                    ..Default::default()
                };
                let (now, cards) = (Instant::now(), &mut self.desk.borrow_mut().ha_cards);
                cards.apply(CardEvent::Show(card), now);
                if matches!(what, "home-card-asked" | "home-card-failed")
                    && let Some(ask) = cards.ask(0, 1, now)
                    && what == "home-card-failed"
                {
                    cards.answered(ask, Err(NotFired::Refused));
                }
            }
            // The agenda's page is drawn once it is open ([`Ui::show_demo`]).
            what if what.starts_with("agenda") => {
                let mut a = self.agenda.borrow_mut();
                a.lead = 10;
                a.brain(true, DEMO_NOW as i64);
                a.link(true, DEMO_NOW as i64);
                a.more = what == "agenda-end";
                a.items = Some(match what {
                    "agenda-empty" => Vec::new(),
                    _ => demo_agenda(l),
                });
                if what == "agenda-offline" {
                    // Since 13:40.
                    a.link(false, DEMO_NOW as i64 - 45 * 60);
                }
                drop(a);
                self.show_agenda_notice();
                self.show_agenda_tile(1);
                self.screen.set_agenda_at_end(what == "agenda-end");
                if what == "agenda-notice" {
                    let start = DEMO_NOW as i64 + 35 * 60;
                    let title = l.text("agenda_notice_card");
                    let mut desk = self.desk.borrow_mut();
                    desk.timers.clear();
                    desk.ha_cards.apply(
                        crate::ha::events::CardEvent::Show(crate::ha::events::HaCard {
                            title: Some(title.replace("{t}", &local_hm(start).0)),
                            text: l.sample("event_dentist").into(),
                            icon: Some("mdi:calendar-clock".into()),
                            ..Default::default()
                        }),
                        Instant::now(),
                    );
                }
            }
            what if what.starts_with("camera-card") || what.starts_with("camera-page") => {
                let title = l.sample(if what.ends_with("-long") {
                    "camera_title_long"
                } else {
                    "camera_title"
                });
                let text = l.sample("camera_text");
                self.desk.borrow_mut().ha_cards.apply(
                    crate::ha::events::CardEvent::Show(crate::ha::events::HaCard {
                        title: Some(title.into()),
                        text: text.into(),
                        camera: Some("camera.front_door".into()),
                        id: Some("door".into()),
                        buttons: (l.sample("card_buttons").split('|'))
                            .filter(|_| what.ends_with("-buttons"))
                            .map(|w| crate::ha::events::CardButton {
                                id: "demo".into(),
                                label: w.into(),
                            })
                            .collect(),
                        ..Default::default()
                    }),
                    Instant::now(),
                );
                self.screen.set_house_camera_page(title, true);
                if what.ends_with("-away") {
                    self.screen
                        .set_house_camera(None, l.text("house_camera_away"));
                } else {
                    let (w, h) = self
                        .screen
                        .house_camera_frame(what.starts_with("camera-page"));
                    let px = super::super::fit::pixels;
                    let picture = samples::doorstep(px(w), px(h));
                    self.screen
                        .set_house_camera(Some(Image::from_rgba8(picture)), "");
                }
            }
            "weather" => {
                let w = Weather::sample_week("2026-11-03");
                let t = super::super::weather::text(&w, l);
                self.screen.set_weather(Some((
                    &w.condition,
                    t.condition.as_str(),
                    t.rounded.as_str(),
                )));
                let rows = super::super::weather::forecast_rows(&w, l, "2026-11-03", 7);
                self.screen.set_weather_page(t.icon, &t.high, &t.low, &rows);
            }
            "lists" => {
                let (lists, cals) = (names("list_names"), names("calendar_names"));
                let named = |p: &str, v: &[String]| -> Vec<(String, String)> {
                    v.iter()
                        .enumerate()
                        .map(|(i, n)| (format!("{p}.demo{i}"), n.clone()))
                        .collect()
                };
                let mut c = self.choice.borrow_mut();
                c.known = crate::ha::hub::Entities {
                    todo: named("todo", &lists),
                    calendar: named("calendar", &cals),
                };
                c.calendars = vec!["calendar.demo0".into()];
                drop(c);
                self.render_choices();
            }
            _ => {}
        }
    }

    /// `--state widget*`: today's dentist and dinner, a reminder, tomorrow's holiday and car
    /// service; the shopping list; the week's weather; no card, a timer, or a timer and a card
    /// from Home Assistant.
    fn show_demo_widget(&self, d: &Demo, l: &Locale) {
        if d.widget.is_none() {
            return;
        }
        let midnight = DEMO_NOW as i64 - DEMO_NOW as i64 % 86400;
        let mut desk = self.desk.borrow_mut();
        let mut events = demo_events(l);
        let ev = |start: i64, title: &str| Upcoming {
            start,
            end: start + 3600,
            all_day: false,
            title: title.into(),
            calendar: "calendar.demo0".into(),
        };
        events.push(ev(midnight + 19 * 3600 + 1800, l.sample("event_dinner")));
        events.push(ev(midnight + 86400 + 9 * 3600, l.sample("event_car")));
        desk.events = events;
        desk.upcoming = vec![(midnight + 18 * 3600, l.sample("reminder_text").to_string())];
        let items: Vec<(String, String)> = l
            .sample("shop_items")
            .split('|')
            .enumerate()
            .map(|(i, t)| (i.to_string(), t.to_string()))
            .collect();
        desk.shopping = Some(vec![ShopList {
            entity: "todo.groceries".into(),
            name: l
                .sample("list_names")
                .split('|')
                .next()
                .unwrap_or("")
                .into(),
            items,
        }]);
        if d.widget == Some(WidgetKind::Quotes) {
            self.widget_data.borrow_mut().quotes = demo_quotes();
        }
        if d.widget == Some(WidgetKind::Notes) {
            let midnight = DEMO_NOW as i64 - DEMO_NOW as i64 % 86400;
            *self.board.borrow_mut() = l
                .sample("notes_board")
                .split('|')
                .enumerate()
                .map(|(i, t)| brain_link::Note {
                    id: i as i64 + 1,
                    text: t.into(),
                    created: midnight - (3 - i as i64) * 86400 + 9 * 3600,
                })
                .collect();
        }
        if matches!(
            d.widget,
            Some(WidgetKind::Sensors | WidgetKind::Check | WidgetKind::Playing | WidgetKind::Home)
        ) {
            let (data, curves) = demo_ha(l);
            *self.ha_widgets.borrow_mut() = data;
            *self.ha_curves.borrow_mut() = curves;
            self.widget_on.borrow_mut().push(WidgetKind::Home.into());
        }
        if d.widget == Some(WidgetKind::Cities) {
            let (choices, weather) = demo_cities();
            *self.widget_cities.borrow_mut() = Lists::one(choices);
            *self.city_weather.borrow_mut() = weather;
        }
        desk.timers.truncate(d.widget_cards.min(1));
        // The next alarm would be a card too: not in these.
        desk.alarms.clear();
        if d.widget_cards > 1 {
            desk.ha_cards.apply(
                crate::ha::events::CardEvent::Show(crate::ha::events::HaCard {
                    id: Some("washing".into()),
                    title: Some(l.sample("ha_card_title_sample").into()),
                    text: l.sample("ha_card_text").into(),
                    icon: Some("mdi:washing-machine".into()),
                    ..Default::default()
                }),
                Instant::now(),
            );
        }
        drop(desk);
        if d.widget == Some(WidgetKind::Notes) {
            self.refresh_notes();
        }
        if !self.ha_widgets.borrow().sensors.is_empty() {
            self.apply_ha_widgets();
        }
        // The afternoon (or the evening) hour by hour, from the hour going on (14:00), and the
        // day's sun.
        let now = self.now() as i64;
        let hour = now - now % 3600;
        *self.weather.borrow_mut() = Some(
            Weather::sample_week(DEMO_DATE)
                .with_sample_hours(hour)
                .with_sample_sun(DEMO_NOW as i64 / 86400, now),
        );
    }

    /// The music's timer, a while after it was set.
    fn show_demo_music_off(&self, d: &Demo) {
        if d.music_off {
            self.show_music_timer(Some(crate::core::MusicOff {
                minutes: 30,
                left: 24,
            }));
        }
    }

    /// The radio's sample: the favourites, the first on air with a title (as the music too).
    fn show_demo_radio(&self, d: &Demo, l: &Locale) {
        if d.radio == 0 {
            return;
        }
        let mut r = self.radio.borrow_mut();
        if d.radio == 3 {
            r.status = samples::news_status(l);
        }
        r.favourites = samples::radio_favourites(l);
        let mut st = samples::radio_status(l);
        if d.radio_long {
            samples::lengthen(&mut r.favourites);
            st.station = r.favourites[0].clone();
        }
        r.favourites.truncate(d.radio_count.unwrap_or(usize::MAX));
        if d.radio == 1 {
            r.last = Some(st.station.clone());
            self.desk.borrow_mut().music = Some(MusicView {
                title: st.title.clone(),
                artist: st.artist.clone(),
                album: String::new(),
                source: format!("{} · {}", l.text("radio"), st.station.name),
                ..Default::default()
            });
            r.status = Some(st);
        }
        drop(r);
        self.screen.set_music(self.desk.borrow().music.as_ref());
        self.refresh_radio();
    }

    /// The Stations page on the jazz chip, its list come.
    fn demo_stations(&self, l: &Locale) {
        self.radio_stations_opened();
        let now = Instant::now();
        let request = {
            let mut r = self.radio.borrow_mut();
            let list = r.list.as_mut().expect("made at the page's open");
            let jazz = list
                .cats
                .iter()
                .position(|c| *c == super::super::radio_view::Cat::Genre("jazz"))
                .unwrap_or(0);
            match list.choose(jazz, now) {
                Some(crate::radio::Command::Search { request, .. }) => request,
                _ => 0,
            }
        };
        self.on_radio_event(crate::radio::Event::List {
            request,
            query: crate::radio::Query::Tag("jazz".into()),
            result: Ok(samples::radio_list(l)),
        });
    }

    pub(super) fn show_demo(&self, d: Demo) {
        self.audio_down.set(d.audio_down);
        let l = self.locale.borrow().clone();
        if let Some(shown) = d.intercom {
            let v = crate::intercom::View {
                shown,
                name: l.sample("intercom_room").into(),
                what: match shown {
                    crate::intercom::Shown::FarBell { asked: false, .. } => String::new(),
                    _ => l.sample("timer_name").into(),
                },
            };
            let w = super::super::IntercomWindow::of(&v, &l, &self.character_name());
            self.screen.set_intercom(Some(&w));
        }
        let w = |k: &str| l.text(k).to_string();
        let minutes = 30 + (d.sunrise.unwrap_or(0.0) * 30.0 + 0.01) as u32;
        let dawn = format!("{:02}:{:02}", 6 + minutes / 60, minutes % 60);
        self.screen.set_sunrise(d.sunrise.unwrap_or(0.0));
        self.screen.set_clock(if d.sunrise.is_some() {
            &dawn
        } else if d.night {
            "23:48"
        } else if d.evening {
            "19:10"
        } else {
            "14:25"
        });
        self.screen.set_date(&l.date(2, 3, 10));
        // Home Assistant unreachable: no weather either.
        self.screen.set_weather(
            (d.phase != Phase::Offline)
                .then(|| ("partlycloudy", l.text("weather_partlycloudy"), "14°")),
        );
        self.screen.set_heard(l.sample("heard"));
        // While thinking the answer is not in yet, unless the demo is about the written answer
        // coming before its voice.
        if d.phase != Phase::Thinking || d.answer_early {
            self.screen.set_answer(l.sample("answer"));
        } else {
            self.screen.set_answer("");
        }
        let demo_wave: Vec<f32> = (0..72)
            .map(|i| {
                let k = (i as f32 - 35.5).abs() / 36.0;
                let a = match d.phase {
                    Phase::Listening => 0.55,
                    Phase::Speaking => 0.8,
                    Phase::Thinking => 0.15,
                    _ => 0.0,
                };
                a * (1.0 - k).powf(1.5) * (0.6 + 0.4 * ((i as f32) * 0.9).sin().abs())
            })
            .collect();
        self.screen.set_wave(&demo_wave);
        let timer = |id: &str, name: &str, left: &str, fraction: f32, paused: bool| TimerView {
            id: id.into(),
            name: name.into(),
            left: left.into(),
            fraction,
            paused,
            due_unix: DEMO_NOW + 462.0,
        };
        let mut eggs = l.sample("timer_name").to_string();
        if d.from_room {
            let t = l.text("timer_from").replace("{name}", &eggs);
            eggs = t.replace("{room}", l.sample("intercom_room"));
        }
        {
            let mut desk = self.desk.borrow_mut();
            desk.timers = vec![timer("a", &eggs, "07:42", 0.77, false)];
            if matches!(d.page, "timers" | "altro") {
                desk.timers.push(timer("b", "Pasta", "11:05", 0.55, true));
            }
            desk.alarms = vec![
                Alarm {
                    id: 1,
                    hour: 7,
                    minute: 0,
                    days: crate::alarms::WEEKDAYS,
                    on: true,
                    rung_minute: 0,
                    since: 0,
                    skip: 0,
                    station: None,
                },
                Alarm {
                    id: 2,
                    hour: 9,
                    minute: 30,
                    days: crate::alarms::WEEKEND,
                    on: false,
                    rung_minute: 0,
                    since: 0,
                    skip: 0,
                    station: None,
                },
            ];
            if d.alarm == "skipped" {
                let mut all = crate::alarms::Alarms::from_list(std::mem::take(&mut desk.alarms));
                all.quiet(1, DEMO_NOW as i64);
                desk.alarms = all.list().to_vec();
            }
            desk.ringing = vec![(eggs.clone(), "timer".into())];
            if d.alarm == "radio" {
                let l = self.locale.borrow();
                desk.alarms[0].station = samples::radio_favourites(&l).into_iter().next();
            }
            if d.alarm == "rings-radio" {
                let l = self.locale.borrow();
                desk.wakes_with = Some(crate::core::WakesWith {
                    station: samples::radio_favourites(&l).remove(0).name,
                    bell: false,
                });
            }
            if d.alarm.starts_with("rings") {
                desk.ringing = vec![("07:00".into(), "alarm".into())];
            }
            if d.alarm == "snoozed" {
                desk.timers.pop();
                desk.snoozed = vec![crate::timers::Snoozed {
                    id: "c".into(),
                    time: "14:20".into(),
                    due_unix: DEMO_NOW + 300.0,
                }];
            }
            desk.ringing_since = Some(Instant::now() - Duration::from_secs(12));
            if d.cards {
                desk.music = Some(MusicView {
                    title: "Clair de lune".into(),
                    artist: "Claude Debussy".into(),
                    album: "Suite bergamasque".into(),
                    source: "AirPlay".into(),
                    ..Default::default()
                });
            }
            if d.page == "music" {
                // A still of the spectrum: a song's bass, a voice, the cymbals.
                const BANDS: [f32; 16] = [
                    0.62, 0.70, 0.86, 0.95, 0.74, 0.58, 0.66, 0.80, 0.52, 0.47, 0.55, 0.40, 0.33,
                    0.26, 0.20, 0.12,
                ];
                const PEAKS: [f32; 16] = [
                    0.72, 0.80, 0.93, 1.0, 0.84, 0.66, 0.74, 0.93, 0.60, 0.57, 0.62, 0.50, 0.40,
                    0.33, 0.27, 0.20,
                ];
                self.screen.set_music_spectrum(&BANDS, &PEAKS);
                let design = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/design");
                if d.music_wide {
                    self.screen
                        .set_music_cover(load_cover(&design.join("cover-sample-wide.png")), false);
                }
                let layout = if d.music_layout > 0 {
                    d.music_layout
                } else {
                    2
                };
                self.screen.set_music_layout(layout);
                desk.music = Some(MusicView {
                    title: "Clair de lune".into(),
                    artist: "Claude Debussy".into(),
                    album: "Suite bergamasque".into(),
                    source: if d.player.is_empty() {
                        "AirPlay · iPhone".into()
                    } else {
                        "Music Assistant".into()
                    },
                    ..Default::default()
                });
            }
        }
        {
            // Yesterday evening, then today.
            let t = DEMO_NOW as i64 - SESSION_DEMO;
            let mut h = self.history.borrow_mut();
            h.push(t, BRAIN, l.sample("chat_q1"), l.sample("chat_a1"));
            h.push(
                t + SESSION_DEMO - 600,
                BRAIN,
                l.sample("heard"),
                l.sample("answer"),
            );
            h.push(
                t + SESSION_DEMO - 540,
                BRAIN,
                l.sample("chat_q2"),
                l.sample("chat_a2"),
            );
        }
        self.screen.set_music(self.desk.borrow().music.as_ref());
        self.show_demo_v02(&d, &l);
        self.show_demo_board(d.board);
        self.show_demo_widget(&d, &l);
        if d.conversation_mode {
            self.screen.set_conversation_mode(true);
        }
        if d.panel > 0 {
            self.demo_panel(d.panel == 2);
            if d.panel == 3 {
                self.panel.borrow_mut().blocked = true;
                self.refresh_home();
            }
            if d.panel >= 4 {
                self.demo_remote(d.panel);
            }
        }
        if !d.player.is_empty() {
            self.demo_player(d.player);
        }
        if d.night_cap {
            self.voice_offset.set(1);
            self.night_cap.set(30);
            self.cap_lifted.set(true);
            self.refresh_volume_more();
        }
        if !d.room_lock.is_empty() {
            self.demo_room_lock(d.room_lock);
        }
        if let Some((w, h)) = d.mirror {
            let info = MirrorInfo {
                source: l.sample("mirror_source").to_string(),
                width: w,
                height: h,
            };
            self.screen.set_mirror(true, &info.source, w, h);
            self.screen
                .set_mirror_frame(super::super::mirror::placeholder(w, h));
            self.screen.set_face(self.face());
            self.screen.set_mirror_freeze(d.mirror_at.unwrap_or(-1.0));
            // The bar over a landscape sender as it is in its first seconds; the tablet clean.
            self.screen.set_mirror_chrome(w == 1280);
            self.desk.borrow_mut().mirror = Some(info);
        }
        if d.control {
            let st = crate::ui::control::ControlState {
                wifi: Some("Home".into()),
                bluetooth: None,
                airplay: Some(if d.cards {
                    "iPhone".into()
                } else {
                    String::new()
                }),
                airplay_audio_only: false,
                mic_on: !d.mic_switch_off,
                mic_switch_off: d.mic_switch_off,
                night_now: false,
                night_from: "23:00".into(),
                dnd: d.dnd.then(|| "07:00".into()),
                ha: Some(true),
                camera: Some(crate::ui::control::Camera::Ready),
            };
            let tiles = crate::ui::control::tiles(&st, &w);
            self.screen
                .set_control(true, &tiles, 62, true, &w("cc_auto"));
        }
        self.screen.set_setup(
            &w("wifi_named").replace("{ssid}", "Home"),
            &w("setup_ha").replace("{host}", "ha.example.org"),
        );
        // A real code of the link, to a sample address (screenshots, docs).
        let sample = crate::ha::link::authorize_url(
            "http://ha.example.org:8123",
            "http://192.0.2.20:8124/",
            "0123456789abcdef0123456789abcdef",
        );
        self.screen.set_setup_link(qr_image(&sample), "", false);
        self.show_demo_radio(&d, &l);
        self.show_demo_music_off(&d);
        if d.alarm == "end" {
            self.screen.set_memories(&MemoriesView {
                present: true,
                ..Default::default()
            });
        }
        if d.alarm == "morning" {
            self.morning_card(l.sample("morning_text").to_string(), true);
        }
        if let Some((rooms, last)) = d.intercom_home {
            *self.intercom.borrow_mut() = samples::intercom_home(&l, rooms, last);
        }
        if d.sounds {
            {
                use super::super::sounds_view;
                let mut s = self.sounds.borrow_mut();
                s.status = samples::sounds_status(true);
                s.order = sounds_view::PadOrder::fresh(&s.status, sounds_view::places());
            }
            self.refresh_sounds();
        }
        self.screen.set_timers_at_end(d.alarm == "end");
        if d.no_suspend {
            self.screen.set_suspend_shown(false);
        }
        if d.ha == 7 {
            self.ha_linked.set(true);
            self.ha_page.borrow_mut().attention = true;
        }
        if !d.recipe.is_empty() {
            let s = |k: &str| l.sample(k).to_string();
            let mut r = super::super::recipe::sample(
                &s("recipe_title"),
                &s("recipe_servings"),
                &s("recipe_items"),
                &s("recipe_steps"),
            );
            let step = match d.recipe {
                "recipe-ingredients" => 0,
                "recipe-step" => 2,
                "recipe-step-timer" => 4,
                "recipe-last" => r.steps.len(),
                "recipe-finished" => r.steps.len() + 1,
                _ => 3,
            };
            if matches!(d.recipe, "recipe-step-long" | "recipe-step-scroll") {
                r.steps[2].text = s("recipe_long");
            }
            if d.recipe == "recipe-step-scroll" {
                // As many characters, wider: more than the page has room for.
                r.steps[2].text = r.steps[2].text.to_uppercase();
            }
            if d.recipe == "recipe-step-timer" {
                let name = l.text("recipe_timer_name").replace("{i}", "4");
                let mut desk = self.desk.borrow_mut();
                desk.timers = vec![TimerView {
                    id: "local-1".into(),
                    name: name.replace("{title}", &r.title),
                    left: "09:32".into(),
                    fraction: 0.6,
                    paused: false,
                    due_unix: DEMO_NOW + 572.0,
                }];
            }
            if d.recipe == "recipe-ingredients" {
                let names = l.sample("list_names").split('|').take(2);
                let lists = names.map(|n| ShopList {
                    entity: "todo.groceries".into(),
                    name: n.trim().into(),
                    items: Vec::new(),
                });
                self.desk.borrow_mut().shopping = Some(lists.collect());
            }
            let timer = (d.recipe == "recipe-step-timer").then_some("local-1");
            self.recipe_demo(r, step, timer);
        }
        self.refresh_desk();
        // The widget on the demo's page (as if swiped there).
        if let Some(kind) = d.widget {
            for _ in 0..WidgetKind::ALL.len() {
                if self.widget.borrow().kind() == Some(kind) {
                    break;
                }
                let shown = self.widget.borrow_mut().swipe(1, Instant::now());
                if let Some(s) = shown {
                    self.show_widget(&s);
                }
            }
        }
        if d.cards {
            let msgs = vec![(
                l.sample("message_title").to_string(),
                l.sample("message_text").to_string(),
            )];
            let timers = self.desk.borrow().timers.clone();
            let m = self.desk.borrow().music.clone().unwrap_or_default();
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
            let name = &self.character.name;
            // house-done-card(s): the "done" card first in the band, after its pop-up.
            let done = (d.house == 1 && d.house_card_only).then(|| {
                if d.later {
                    let (name, when) = later_sample(&l);
                    return (name, when, true);
                }
                let first = if d.house_group {
                    // The first of the sample lights, in the screen's language.
                    let lights = l.sample("house_lights");
                    let first_light = lights.split(", ").next().unwrap_or(lights);
                    l.text("house_and_more")
                        .replace("{name}", first_light)
                        .replace("{n}", "3")
                } else {
                    l.sample("house_light").to_string()
                };
                (first, l.text("house_state_off").to_string(), true)
            });
            // A command for later that did not run.
            let missed: Vec<(String, String)> = (d.later && d.house == 0)
                .then(|| {
                    let now = DEMO_NOW as i64;
                    // Yesterday at eight: the longest of the words for a day.
                    let eight = now - now % 86_400 - 16 * 3600;
                    (
                        l.sample("later_blind").to_string(),
                        later::not_run(&l, eight, false, now),
                    )
                })
                .into_iter()
                .collect();
            let alive = Alive {
                done,
                setup: d.setup_card.then(|| {
                    (
                        word(&l, "setup_card_complete_title", name),
                        word(&l, "setup_card_complete_text", name),
                    )
                }),
                messages: if missed.is_empty() { &msgs } else { &missed },
                timers: &timers,
                music: Some((
                    m.title.clone(),
                    format!("{} · {}", m.artist, m.source),
                    true,
                )),
                // The band full (four cards): the next alarm too.
                alarm: ((d.dnd && d.mic_switch_off) || d.cards_n.is_some()).then(|| {
                    (
                        l.text("next_alarm").replace("{when}", "07:00"),
                        l.text("weekdays").to_string(),
                    )
                }),
                ..Default::default()
            };
            let mut shown = cards::pick_n(&alive, &cw, self.max_cards());
            if let Some(n) = d.cards_n {
                shown.truncate(n);
            }
            self.screen.set_cards(&shown);
            if d.cards_n == Some(0) && !d.compact {
                self.widget_on.borrow_mut().clear();
            }
            // The widget in the slots these cards leave (refresh_home is skipped for them).
            *self.card_kinds.borrow_mut() = shown.iter().map(|c| c.kind).collect();
            self.cards_slots.set(shown.iter().map(|c| c.slots()).sum());
            self.refresh_widget();
        }
        if d.notice {
            {
                let mut desk = self.desk.borrow_mut();
                desk.reminders = vec![(
                    1,
                    l.text("reminder_title").to_string(),
                    l.sample("reminder_text").to_string(),
                )];
                desk.notice = Some(Notice {
                    id: 1,
                    since: Instant::now(),
                    when: "14:25".into(),
                    sounded: Instant::now(),
                });
            }
            self.refresh_notice();
        }
        if d.night {
            let mut desk = self.desk.borrow_mut();
            desk.night_now = true;
            desk.night_shown = true;
        }
        if d.night {
            self.screen.set_night(true, "07:00", true);
        }
        self.screen.set_still(true);
        if let Some((clip, _)) = d.frame {
            self.demo_clip(clip);
        }
        if let Some(at) = d.sunrise {
            self.demo_clip("sleeping");
            self.sunrise.hold(at);
            self.sunrise_cut();
        }
        if d.starting {
            // The start-up screen: as `show` draws it while the loading animation plays.
            self.motion.borrow_mut().loading_until =
                Some(Instant::now() + Duration::from_secs(3600));
        }
        self.show(d.phase);
        if d.night {
            self.screen.set_night(true, "07:00", true);
        }
        if matches!(d.page, "memories" | "reminders" | "shopping" | "altro") {
            let n = 2.to_string();
            self.screen.set_memories(&MemoriesView {
                present: true,
                tile: l.text("tile_memories").replace("{n}", &n),
                tile_known: l.text("tile_memories").replace("{n}", &n),
                reminders_tile: l.text("tile_reminders").replace("{n}", "1"),
                status: format!(
                    "{} · {}",
                    l.text("brain_status")
                        .replace("{facts}", &l.text("tile_memories").replace("{n}", &n))
                        .replace("{model}", "gpt-5-mini"),
                    l.text("tidy_line")
                        .replace("{t}", "03:30")
                        .replace("{merged}", "2")
                        .replace("{updated}", "1")
                        .replace("{retired}", "1")
                ),
                sent: word(&l, "memories_sent", &self.character.name),
                more: more_line(&l, 1),
                off: if d.memory_off {
                    l.text("memories_off").into()
                } else {
                    String::new()
                },
                facts: vec![
                    MemoryLine {
                        id: 2,
                        text: l.sample("memory_fact2").into(),
                        date: "4 nov".into(),
                        dim: false,
                    },
                    MemoryLine {
                        id: 1,
                        text: l.sample("memory_fact1").into(),
                        date: "2 nov".into(),
                        dim: true,
                    },
                ],
                confirm: vec![MemoryLine {
                    id: 3,
                    text: l.sample("memory_fact3").into(),
                    date: "13 nov".into(),
                    dim: false,
                }],
                jobs: if d.scheduled == "empty" {
                    Vec::new()
                } else {
                    vec![(
                        3,
                        format!("{} 18:00", w("today")),
                        l.sample("reminder_text").into(),
                    )]
                },
                events: if d.v02 == "events" {
                    event_rows(&demo_events(&l), &l, DEMO_NOW as i64)
                } else {
                    Vec::new()
                },
            });
            let items: Vec<(String, String, bool)> = l
                .sample("shop_items")
                .split('|')
                .enumerate()
                .map(|(i, t)| (i.to_string(), t.to_string(), false))
                .collect();
            self.screen.set_shopping(
                true,
                &items,
                &l.text("tile_shopping")
                    .replace("{n}", &items.len().to_string()),
            );
        }
        if !d.scheduled.is_empty() {
            let s = later::demo(&l, d.scheduled, DEMO_NOW as i64);
            let v = s.view(&l, &self.character.name, DEMO_NOW as i64);
            self.screen.set_later(&v);
            self.screen.set_scheduled_at_end(d.scheduled == "end");
        }
        if matches!(d.page, "poses" | "advanced") {
            self.render_poses_demo();
        }
        if d.page == "ha" || d.page == "ha-pick" {
            use crate::ha::setup::{Level, Row};
            let row = |id: &str, level, what: &str, args: &[(&str, &str)], repair| Row {
                id: id.into(),
                level,
                key: format!("ha_{id}_{what}"),
                args: args
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
                repair,
            };
            let mut p = self.ha_page.borrow_mut();
            p.demo_configured = true;
            p.rows = vec![
                row("link", Level::Ok, "ok", &[], false),
                row(
                    "wyoming",
                    Level::Ok,
                    "ok",
                    &[("satellite", "assist_satellite.alfred")],
                    false,
                ),
                row("mcp", Level::Ok, "ok", &[("time", "14:02")], false),
                row("ai", Level::Ok, "ok", &[("ai", "OpenAI")], false),
                row(
                    "agent",
                    Level::Ok,
                    "ok",
                    &[("agent", "conversation.alfred"), ("ai", "OpenAI")],
                    false,
                ),
                row(
                    "pipeline",
                    Level::Ok,
                    "ok",
                    &[("stt", "OpenAI STT"), ("tts", "OpenAI TTS")],
                    false,
                ),
                row("satellite", Level::Warn, "changed_preferred", &[], true),
                row("vad", Level::Ok, "ok", &[], false),
                row("ai_task", Level::Skipped, "none", &[], false),
            ];
            // Three AIs, the speech-to-text and the voices Home Assistant has (sample data).
            let picks = |v: &[(&str, &str)]| -> Vec<crate::ha::setup::Pick> {
                v.iter()
                    .map(|(id, name)| crate::ha::setup::Pick {
                        id: id.to_string(),
                        name: name.to_string(),
                    })
                    .collect()
            };
            p.choices = crate::ha::setup::Choices {
                assistant: picks(&[("", ""), ("home", "Home Assistant"), ("jarvis", "Jarvis")]),
                ai: picks(&[
                    ("gemini", "Google Gemini"),
                    ("openai", "OpenAI"),
                    ("claude", "Claude"),
                ]),
                stt: picks(&[
                    ("stt.google_ai_stt", "Google AI STT"),
                    ("stt.home_assistant_cloud", "Home Assistant Cloud"),
                    ("stt.openai_stt", "OpenAI STT"),
                ]),
                tts: picks(&[
                    ("tts.google_ai_tts", "Google AI TTS"),
                    ("tts.home_assistant_cloud", "Home Assistant Cloud"),
                    ("tts.openai_tts", "OpenAI TTS"),
                ]),
                voice: picks(&[
                    ("marin", "Marin"),
                    ("cedar", "Cedar"),
                    ("alloy", "Alloy"),
                    ("ash", "Ash"),
                    ("echo", "Echo"),
                    ("onyx", "Onyx"),
                ]),
                // Sample names: no list of an AI's is in the program.
                model: Some(Box::new(crate::ha::setup::model::Model {
                    now: "example-small".into(),
                    recommended: Some("example-large".into()),
                    offered: if d.pick == "model-free" {
                        Vec::new()
                    } else {
                        picks(&[
                            ("example-large", "Example Large"),
                            ("example-medium", "Example Medium"),
                            ("example-small", "Example Small"),
                            ("example-small-fast", "Example Small Fast"),
                            (
                                "example-long",
                                "Example with a long name, preview of December 2026",
                            ),
                        ])
                    },
                    ..Default::default()
                })),
                current: crate::ha::setup::Choice {
                    ai: "openai".into(),
                    stt: "stt.openai_stt".into(),
                    tts: "tts.openai_tts".into(),
                    voice: "cedar".into(),
                    ..Default::default()
                },
                ..Default::default()
            };
            if d.page == "ha-pick" {
                p.picking = d.pick.trim_end_matches("-free").into();
            }
            if d.ha == 6 {
                p.status = word(&l, "ha_failed_model", &self.character.name)
                    .replace("{error}", "model_not_supported");
            }
            if d.ha == 1 {
                p.busy = true;
                p.asked = true;
            }
            if d.ha == 2 {
                p.done = true;
                p.rows[6] = row("satellite", Level::Ok, "ok", &[], false);
            }
            if d.ha == 8 {
                let who = ("assistant", "Jarvis");
                let voice = [who, ("stt", "OpenAI STT"), ("tts", "OpenAI TTS")];
                p.rows[4] = row("agent", Level::Warn, "other_no_tools", &[who], true);
                p.rows[5] = row("pipeline", Level::Ok, "other_ok", &voice, false);
                p.rows[6] = row("satellite", Level::Ok, "other_ok", &[who], false);
                p.choices.current.assistant = "jarvis".into();
                p.choices.assistant_name = "Jarvis".into();
            }
            if d.ha == 5 {
                self.show_restart(&Why::Room("Alfred Kitchen".into()));
                self.screen.set_restart_left(3, 0.5);
            }
            if matches!(d.ha, 3 | 4) {
                let old = [("address", "http://192.0.2.10:10701/mcp")];
                let what = if d.ha == 3 { "elsewhere" } else { "refused" };
                p.rows[2] = row("mcp", Level::Bad, what, &old, false);
                p.rows[6] = row("satellite", Level::Ok, "ok", &[], false);
                p.tried = d.ha == 4;
                if d.ha == 3 {
                    let old = [("address", "192.0.2.10")];
                    p.rows[1] = row("wyoming", Level::Bad, "elsewhere", &old, false);
                }
            }
            drop(p);
            self.render_ha();
            self.screen.set_ha_linked(true);
        }
        if d.page == "find-ha" {
            let rows = vec![
                ("Home".to_string(), "http://ha.example:8123".to_string()),
                (
                    l.sample("find_second").to_string(),
                    "http://192.0.2.20:8123".to_string(),
                ),
            ];
            match d.find {
                "found" => self.screen.set_find("found", &rows, ""),
                "https" => {
                    let mut rows = rows;
                    rows[1].1 = "https://192.0.2.20:8123".to_string();
                    let why = word(&l, "setup_https", &self.character.name);
                    self.screen.set_find("found", &rows, &why);
                }
                "saving" => {
                    self.screen.set_find("saving", &[], "");
                    self.show_restart(&Why::HomeAssistant);
                    self.screen.set_restart_left(3, 0.5);
                }
                "none" => self.screen.set_find(
                    "none",
                    &[],
                    &word(&l, "find_none_text", &self.character.name),
                ),
                _ => self.screen.set_find("searching", &[], ""),
            }
        }
        self.screen.set_page(d.page);
        match d.page {
            "trends" => {
                if d.widget == Some(WidgetKind::Sensors) {
                    self.screen.set_trends_kind("sensors");
                }
                self.refresh_trends()
            }
            "city" => self.refresh_city(),
            "notes" | "reminders" => self.refresh_notes(),
            agenda_ui::PAGE => {
                self.refresh_notes();
                self.refresh_agenda();
            }
            "to-check" => self.refresh_to_check(),
            "intercom" => self.refresh_intercom_page(),
            "radio" => self.refresh_radio(),
            "stations" => self.demo_stations(&l),
            "sounds" => self.refresh_sounds(),
            _ => {}
        }
        if !d.dialog.is_empty() {
            self.screen.set_dialog(d.dialog);
        }
        if let Some(v) = d.volume {
            self.screen.set_volume(v, true);
        }
        // Settings → Info: a newer release out (sample hash).
        if d.page == "update" {
            let sha = "d4ede2782c0b31223b00e62a56b95c3620b20992f419a1ae8001bf075bafc61f";
            let repo = crate::update::DEFAULT_REPO;
            self.screen.set_update(&UpdateView {
                facts: l
                    .text("update_facts")
                    .replace("{v}", env!("CARGO_PKG_VERSION"))
                    .replace("{repo}", repo)
                    .replace("{when}", &l.text("update_today").replace("{t}", "14:25")),
                state: l.text("update_available").replace("{v}", "0.3.1"),
                notes: crate::update::notes_text(
                    "A small release: **the camera's colours** and two fixes.\n\n## New\n\n- The camera tuned for the S5KC505A: natural colours, brighter in a dim room.\n\n## Fixed\n\n- The swipe from the edge of the Home Assistant view works every time.\n- German: the last lines of the Memories page are no longer hidden.",
                ),
                sha: crate::update::sha_groups(sha),
                attention: true,
                install: l.text("update_install").replace("{v}", "0.3.1"),
                busy: false,
                question: l.text("update_question").replace("{v}", "0.3.1"),
                confirm: l.text("update_confirm").into(),
                steps: Vec::new(),
                progress: -1.0,
                prerelease: Some(false),
            });
        }
        // Back from the restart, held to its room: the check that the new version stays up.
        if d.page == UPDATING {
            let now = crate::update::Status {
                phase: "waiting".into(),
                version: "1.2.3".into(),
                left: 38,
                ..Default::default()
            };
            let (steps, progress) = self.update_steps(&l, Some(&now), &now.version);
            self.screen.set_update(&UpdateView {
                facts: l
                    .text("update_facts")
                    .replace("{v}", &now.version)
                    .replace("{repo}", crate::update::DEFAULT_REPO)
                    .replace("{when}", &l.text("update_today").replace("{t}", "14:25")),
                state: l.text("update_progress").replace("{v}", &now.version),
                busy: true,
                steps,
                progress,
                prerelease: Some(false),
                ..Default::default()
            });
            self.screen.set_update_held(true);
        }
        // Sample use for the Home Assistant page's row and the use page.
        if matches!(d.page, "ha" | "usage") {
            let mut u = crate::usage::Usage::default();
            let now = DEMO_NOW as i64;
            for k in 0..30i64 {
                let q = [3u32, 8, 12, 5, 0, 9, 14, 6, 11, 7][(k % 10) as usize];
                let day = crate::usage::local_day(now - k * 86_400);
                for _ in 0..q {
                    u.add(&day, 4.0, 6.0, "");
                }
            }
            let est = u.view(now, &crate::usage::Prices::default());
            if d.usage_precise {
                // The integration's numbers: a little under the estimate, to the tenth of a cent.
                let days: Vec<(u32, f64)> = est.days.iter().map(|&(n, c)| (n, c * 0.83)).collect();
                *self.usage_precise.borrow_mut() = Some(crate::usage::Precise {
                    today_cost: days.last().map_or(0.0, |d| d.1),
                    month_cost: est.month_cost * 0.83,
                    requests: Some(est.today.questions as u64 * 2),
                    tokens: Some(est.today.questions as u64 * 3_150),
                    days,
                });
            }
            self.show_usage(&est);
        }
        if d.page == "what" {
            self.refresh_what();
        }
        if d.dnd {
            self.screen.set_dnd(
                true,
                &format!("{} · {}", w("dnd"), w("cc_until").replace("{t}", "07:00")),
            );
        }
        if d.mic_switch_off {
            self.screen.set_mic_off(true, &w("mic_off_line"));
        }
        // In the frames of the cord before the pull the lamp is still as it was; from it, its light
        // is at that frame's step.
        let pull = self.character.lamp.as_ref().map_or(0, |l| l.pull);
        let step = match d.frame {
            Some((anim::CORD, i)) => Some(i.checked_sub(pull)),
            _ => None,
        };
        let before = step == Some(None);
        self.motion.borrow_mut().seq.hold_lamp(step.flatten());
        self.light_lamp(d.mic_switch_off != before);
        if let Some(on) = d.mic_hud {
            self.screen
                .set_mic_hud(true, on, &w(if on { "mic_hud_on" } else { "mic_hud_off" }));
        }
        match d.house {
            1 => {
                let word = |k: &str| {
                    let x = l.text(k);
                    (x != k).then(|| x.to_string())
                };
                // One light, or (house-done-group) four switched off by one sentence.
                let names: Vec<String> = if d.house_from_ask {
                    vec![l.sample("house_blind").to_string()]
                } else if d.house_group {
                    l.sample("house_lights")
                        .split(", ")
                        .map(str::to_string)
                        .collect()
                } else {
                    vec![l.sample("house_light").to_string()]
                };
                let mut cards = house::HouseCards::default();
                let t0 = Instant::now();
                if d.later {
                    let (name, when) = later_sample(&l);
                    cards.scheduled(String::new(), format!("{name}: {when}"), false, t0);
                }
                for (i, n) in names.iter().enumerate().filter(|_| !d.later) {
                    let line = if d.house_from_ask {
                        house::done_line(n, Some("closed"), "close_cover", &word)
                    } else {
                        house::done_line(n, Some("off"), "turn_off", &word)
                    };
                    cards.changed(i as i64, line, true, t0);
                }
                let card = cards.done.expect("a card");
                let (line, name, state) =
                    card.texts(l.text("house_and_more"), l.text("house_others"));
                self.screen.set_done(true, &line, true);
                self.screen.set_done_later(d.later);
                self.screen.set_done_parts(&name, &state);
                self.screen.set_done_popup(!d.house_card_only, 0.62);
                self.screen.set_done_from_ask(d.house_from_ask);
            }
            2 => {
                let question = match (d.v02, d.room_lock) {
                    ("agenda-confirm", _) => "agenda_question",
                    (_, "") => "house_question",
                    _ => "house_pin_question",
                };
                self.screen.set_ask(true, l.sample(question), "", 0.62);
                self.screen
                    .set_ask_working(d.house_pending, l.sample("house_blind"), false);
            }
            _ => {}
        }
    }
}
