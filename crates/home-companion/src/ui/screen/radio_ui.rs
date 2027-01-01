// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The screen's side of the radio (crate::radio, drawn through ui/radio_view.rs): the widget's
//! radio page, the Radio page, the Stations page, Settings' row Widgets.
//!
//! - **What it knows** comes as `UiCommand::Radio` events: the status, the favourites after a
//!   change (at the start they are read from the settings), the Stations page's lists (each
//!   with the request number it answers: older ones are dropped, radio_view::StationList).
//! - **What it asks** goes to the core as `UiEvent::Radio` commands: a tap plays a station (the
//!   screen holds it whole: `PlayStation`), the transport is `Toggle`/`Next`/`Previous`, the
//!   heart adds or removes a favourite, a chip asks for a list; the Radio page's stop key turns
//!   the radio off (`Stop`; the toggle only pauses, and a paused radio turns itself off after
//!   five minutes, crate::radio::IDLE_OFF). Nothing waits here: the screen
//!   draws what comes.
//! - **The widget** holds on the radio while it plays or connects (widgets::Band::pin).

use std::rc::Rc;

use std::time::{Duration, Instant};

use slint::Timer;

use super::{Screen, Ui};
use crate::core::UiEvent;
use crate::radio::{Command, Event, PlayState, Refusal, Station, Status, news};
use crate::ui::radio_view::{self, RadioSource, StationList};
use crate::ui::widgets::{Kind as WidgetKind, Page};

/// How long the Stations page's short line stays.
const NOTICE_FOR: Duration = Duration::from_secs(4);
/// How long the panel hears of a refusal (it asks what plays every 3 s).
const REFUSED_FOR: Duration = Duration::from_secs(10);

/// What the screen holds of the radio.
#[derive(Default)]
pub(in crate::ui::screen) struct RadioUi {
    pub status: Option<Status>,
    pub favourites: Vec<Station>,
    /// Where the news come from, when it was chosen (else the language's: [`Ui::news_source`]).
    pub news: Option<news::Source>,
    /// The station played last (the Radio page's, when nothing is on).
    pub last: Option<Station>,
    /// The Stations page's list (made at its first open: the device's country is read then).
    pub list: Option<StationList>,
    pub notice_timer: Timer,
    /// The browser panel's searches by name (panel/radio_ops.rs).
    pub panel: crate::panel::radio_ops::Searches,
    /// The last change the radio refused and when, for the panel.
    pub refused: Option<(&'static str, Instant)>,
}

impl RadioUi {
    /// The Stations page's list, made when it is first needed (the device's country is read
    /// then; the `demo`'s screenshots never depend on the machine they are taken on).
    fn list(&mut self, demo: bool) -> &mut StationList {
        self.list.get_or_insert_with(|| {
            let country = if demo {
                Some("IT".to_string())
            } else {
                radio_view::device_country()
            };
            StationList::new(radio_view::cats(country.as_deref()))
        })
    }

    /// The radio is on (paused too): the music's ways open the Radio page.
    pub fn on(&self) -> bool {
        self.status.is_some()
    }

    /// The widget's page while sound comes (or is about to).
    pub fn pinned(&self) -> Option<Page> {
        self.status
            .as_ref()
            .is_some_and(Status::sounding)
            .then(|| WidgetKind::Radio.into())
    }

    /// What the radio refused a moment ago, in the panel's words.
    pub fn refused(&self, now: Instant) -> Option<&'static str> {
        self.refused
            .filter(|(_, at)| now.duration_since(*at) < REFUSED_FOR)
            .map(|(why, _)| why)
    }

    /// The station a key names, among those the screen knows.
    pub fn station(&self, key: &str) -> Option<Station> {
        self.favourites
            .iter()
            .chain(self.status.iter().filter(|s| !s.news).map(|s| &s.station))
            .chain(self.last.as_ref())
            .chain(self.list.iter().flat_map(|l| l.rows.iter()))
            .find(|s| s.key() == key)
            .cloned()
    }
}

/// A refusal in the panel's words (what the panel can ask for).
fn panel_word(r: &Refusal) -> Option<&'static str> {
    match r {
        Refusal::FavouritesFull => Some("list_full"),
        Refusal::BadAddress => Some("bad_address"),
        Refusal::NotSaved => Some("not_saved"),
        Refusal::NoNews => Some("no_news"),
        Refusal::OldNews => Some("no_recent_news"),
        Refusal::NoNewsSource => Some("no_news_source"),
        Refusal::NoStation | Refusal::NotFound => None,
    }
}

impl<S: Screen> Ui<S> {
    /// The radio by touch.
    pub(super) fn wire_radio(self: &Rc<Self>) {
        let ui = Rc::downgrade(self);
        self.screen.on_radio_action(move |a, k| {
            if let Some(ui) = ui.upgrade() {
                ui.radio_action(&a, &k);
            }
        });
    }

    /// At the start: the favourites and the last station from the settings.
    pub(super) fn radio_init(&self) {
        if !self.opts.radio {
            return;
        }
        let Some(s) = &self.settings else { return };
        let mut r = self.radio.borrow_mut();
        r.favourites = s.radio_favourites();
        r.last = s.radio_last();
        r.news = s.news_source();
    }

    pub(super) fn radio_source(&self) -> RadioSource {
        let l = self.locale.borrow();
        let r = self.radio.borrow();
        radio_view::source(r.status.as_ref(), &r.favourites, &|k| l.text(k).to_string())
    }

    /// An event of the radio.
    pub(super) fn on_radio_event(&self, e: Event) {
        // The panel hears of a refusal (its answer came before the radio did the change).
        if let Event::Refused(why) = &e
            && let Some(w) = panel_word(why)
        {
            self.radio.borrow_mut().refused = Some((w, Instant::now()));
        }
        match e {
            Event::Status(s) => {
                {
                    let mut r = self.radio.borrow_mut();
                    // As the radio keeps it: the last one heard, not one that never opened.
                    if let Some(s) = s
                        .as_ref()
                        .filter(|s| s.state == PlayState::Playing && !s.news)
                    {
                        r.last = Some(s.station.clone());
                    }
                    r.status = s;
                }
                self.refresh_radio();
                self.refresh_widget();
                self.refresh_tiles();
            }
            Event::Favourites(v) => {
                self.radio.borrow_mut().favourites = v;
                self.refresh_radio();
                self.refresh_widget();
                self.refresh_widget_settings();
            }
            Event::List {
                request, result, ..
            } if crate::panel::radio_ops::Searches::is_panels(request) => {
                self.radio.borrow_mut().panel.answer(request, &result);
            }
            Event::List {
                request, result, ..
            } => {
                let came = self
                    .radio
                    .borrow_mut()
                    .list
                    .as_mut()
                    .is_some_and(|l| l.answer(request, &result, Instant::now()));
                if came {
                    self.refresh_stations();
                }
            }
            Event::NewsSource(s) => {
                self.radio.borrow_mut().news = s;
                self.refresh_radio();
            }
            Event::Refused(
                r @ (Refusal::FavouritesFull
                | Refusal::NotSaved
                | Refusal::NoNews
                | Refusal::OldNews),
            ) => {
                let key = match r {
                    Refusal::NotSaved => "radio_not_saved",
                    Refusal::NoNews => "reflex_news_failed",
                    Refusal::OldNews => "reflex_news_old",
                    _ => "radio_full",
                };
                let line = self.locale.borrow().text(key).to_string();
                self.screen.set_radio_notice(&line);
                let w = self.this.borrow().clone();
                self.radio.borrow().notice_timer.start(
                    slint::TimerMode::SingleShot,
                    NOTICE_FOR,
                    move || {
                        if let Some(ui) = w.upgrade() {
                            ui.screen.set_radio_notice("");
                        }
                    },
                );
            }
            Event::Refused(why) => {
                log::info!(event = "radio_ui"; "radio: refused {why:?}");
            }
        }
    }

    /// A control of the widget, the Radio page or the Stations page.
    pub(super) fn radio_action(&self, action: &str, arg: &str) {
        let cmd = {
            let mut r = self.radio.borrow_mut();
            let index = arg.parse::<usize>().ok();
            let favourites = r.favourites.clone();
            let row = |r: &RadioUi| {
                index.and_then(|i| r.list.as_ref().and_then(|l| l.station(i, &favourites)))
            };
            match action {
                "play" => r.station(arg).map(Command::PlayStation),
                "toggle" => Some(Command::Toggle),
                "stop" => Some(Command::Stop),
                "next" => Some(Command::Next),
                "news" => Some(Command::News),
                "news-source" => news::Source::of(arg, "")
                    .filter(news::Source::is_built_in)
                    .map(Command::NewsSource),
                "previous" => Some(Command::Previous),
                "row" => row(&r).map(Command::PlayStation),
                "heart" => row(&r).map(|st| {
                    if favourites.iter().any(|f| f.key() == st.key()) {
                        Command::RemoveFavourite(st.key().to_string())
                    } else {
                        Command::AddFavourite(st)
                    }
                }),
                "chip" => {
                    let now = Instant::now();
                    index.and_then(|i| r.list.as_mut().and_then(|l| l.choose(i, now)))
                }
                "retry" => r.list.as_mut().and_then(StationList::retry),
                // The place for one more station, just before the Stations page opens: on a list
                // to choose from, not on the favourites already there.
                "add" => {
                    let list = r.list(self.opts.demo.is_some());
                    if list.chosen == 0 {
                        list.choose(1, Instant::now())
                    } else {
                        None
                    }
                }
                _ => None,
            }
        };
        log::info!(event = "radio_ui"; "radio: {action} {arg}");
        if matches!(action, "chip" | "retry") {
            self.refresh_stations();
        }
        if let Some(c) = cmd {
            self.send(UiEvent::Radio(c));
        }
    }

    /// A command from the browser panel: a change of the favourites or of the news' source shows at once (the radio's
    /// own `Favourites` event brings the same list a moment later), then the core does it.
    pub(super) fn radio_from_panel(&self, c: Command) {
        let after = {
            let r = self.radio.borrow();
            crate::panel::radio_ops::favourites_after(&r.favourites, &c)
        };
        if let Some(v) = after {
            self.on_radio_event(Event::Favourites(v));
        }
        if let Command::NewsSource(s) = &c {
            self.on_radio_event(Event::NewsSource(Some(s.clone())));
        }
        self.send(UiEvent::Radio(c));
    }

    /// The Stations page opened: its list made at the first open (the device's country read
    /// then), on the favourites (on the country's when there are none); later on the chip it
    /// was left on, its list again (from the cache while fresh, else asked).
    pub(super) fn radio_stations_opened(&self) {
        let ask = {
            let mut r = self.radio.borrow_mut();
            let demo = self.opts.demo.is_some();
            let first = r.list.is_none();
            let none = r.favourites.is_empty();
            let list = r.list(demo);
            let now = Instant::now();
            if first {
                if none { list.choose(1, now) } else { None }
            } else if list.chosen != 0 && list.state != radio_view::ListState::Loading {
                list.choose(list.chosen, now)
            } else {
                None
            }
        };
        self.refresh_stations();
        if let Some(c) = ask {
            self.send(UiEvent::Radio(c));
        }
    }

    /// The Radio page, More's tile and Settings' row Widgets.
    pub(super) fn refresh_radio(&self) {
        let l = self.locale.borrow();
        let t = |k: &str| l.text(k).to_string();
        let r = self.radio.borrow();
        let page = radio_view::radio_page(r.status.as_ref(), r.last.as_ref(), &r.favourites, &t);
        self.screen.set_radio(r.on(), &page);
        let sounds: Vec<_> = (r.favourites.iter())
            .map(|s| (s.key().to_string(), s.name.clone()))
            .collect();
        self.screen.set_alarm_sounds(&sounds);
        let line = radio_view::tile_line(self.widget_on.borrow().len(), r.status.as_ref(), &t);
        self.screen.set_tile_widgets(&line);
        let line = radio_view::silent_line(r.favourites.len(), &t);
        (self.screen).set_radio_offered(self.opts.radio, self.opts.sounds, &line);
        drop(r);
        drop(l);
        self.refresh_news();
        if self.screen.get_page() == "stations" {
            self.refresh_stations();
        }
    }

    /// Where the news come from, as the radio decides it ([`news::source`]).
    pub(super) fn news_source(&self) -> Option<news::Source> {
        news::source(self.radio.borrow().news.clone(), &self.locale.borrow().code)
    }

    /// The Stations page's row of the news and the News page.
    fn refresh_news(&self) {
        let source = self.news_source();
        let l = self.locale.borrow();
        let t = |k: &str| l.text(k).to_string();
        let rows = radio_view::news_rows(source.as_ref(), &l.code, &t);
        let name = source.map(|s| s.name).unwrap_or_default();
        let r = self.radio.borrow();
        let on = r.status.as_ref().filter(|s| s.news);
        let line = on.map(|s| radio_view::subtitle(s, &t)).unwrap_or_default();
        self.screen.set_news(&name, &rows, on.is_some(), &line);
    }

    pub(super) fn refresh_stations(&self) {
        let l = self.locale.borrow();
        let r = self.radio.borrow();
        if let Some(list) = &r.list {
            let p = list.page(r.status.as_ref(), &r.favourites, &|k| l.text(k).to_string());
            self.screen.set_stations(&p);
        }
    }

    /// The widget holds on the radio while it sounds; without it, on the background sounds
    /// while one is on (the radio first: its controls are the ones wanted at hand). Only a page
    /// in the turn holds it: with the radio's page turned off, the sounds' page does.
    pub(super) fn radio_pin(&self) {
        let radio = self.radio.borrow().pinned();
        let sounds = (self.sounds.borrow().status.on > 0).then(|| WidgetKind::Sounds.into());
        let pinned = {
            let w = self.widget.borrow();
            [radio, sounds]
                .into_iter()
                .flatten()
                .find(|&p| w.in_turn(p))
        };
        let shown = self.widget.borrow_mut().pin(pinned, Instant::now());
        if let Some(s) = shown {
            self.show_widget(&s);
        }
    }
}
