// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The home's widget: one panel under the cards that takes the slots the cards leave free and
//! turns, page after page, through what is around the house (what comes next, the weather, the
//! shopping). Pure, the twin of `cards.rs`: [`pages`] builds the pages that have something to
//! say, [`fit`] cuts one to the free slots, [`Band`] decides when the screen changes.
//!
//! The rules (docs/ui.md, "Widget"):
//! - slots: 3 free (4 on the compact home) = a header and 4 rows (6), 2 = a header and 2 rows,
//!   1 = one row as tall as a card, without header; 0 = no widget. Rows that do not fit are cut,
//!   never shrunk;
//! - a page with nothing to say is not in the turn; at most [`MAX_PAGES`];
//! - the page on screen is a photograph: new data shows when the page comes back (or once a
//!   minute, [`Band::tick`] with `minute`), so a sensor that changes every second does not redraw
//!   the home every second;
//! - the turn is driven by the body's one-second tick, never by an animation of the screen, and
//!   it stands still while the home is not on screen; after a swipe or a tap it waits
//!   [`HOLD`] before turning again.

mod band;
mod numbers;
mod pages;

pub use band::{Band, FULL_SLOTS, Shown, Why, fit, rows_for, size, windows};
use numbers::trend_page;
pub use numbers::{
    Trend, TrendCard, change_text, curve_path, curve_path_in, downsample, format_number,
    format_number_sep, normalise, trend_cards, trend_row, unit_sign, value_text,
};
pub use pages::{RADIO_INVITE, check_lists, invites, page};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::lists::{self, ShopList};
use super::next::NextItem;

/// Pages in the turn at most.
pub const MAX_PAGES: usize = 10;
/// Pages of one kind at most (the kinds that [`Kind::repeats`]): a second markets' page holds
/// more markets, each page with its own list.
pub const MAX_SAME: u8 = 4;
/// A page's name (given from the browser) at most, in characters: it is a title.
pub const MAX_PAGE_NAME: usize = 24;
/// After a swipe or a tap the turn waits this long (who chose a page wants to read it).
pub const HOLD: Duration = Duration::from_secs(60);
/// The turn's default interval.
pub const DEFAULT_EVERY: Duration = Duration::from_secs(20);
/// The choices of Settings → Widgets, "Change every": seconds, 0 = by hand only.
pub const EVERY_CHOICES: [u32; 4] = [20, 30, 60, 0];
/// Points of a row's curve at most.
pub const CURVE_POINTS: usize = 32;

/// What a page is about. [`Kind::ALL`] is the default order of the turn; the user's order is
/// `[widgets] order` in settings.toml.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Reminders and calendar events of today and tomorrow.
    Next,
    /// Stocks, indices, currencies and coins chosen from the browser (feeds/).
    Quotes,
    /// The next hours (or days) of the weather.
    Weather,
    /// The weather of other cities chosen from the browser (feeds/).
    Cities,
    /// The shopping list.
    Shopping,
    /// The notes on the board (the brain).
    Notes,
    /// Home Assistant's sensors chosen from the browser: value and the last 24 hours.
    Sensors,
    /// Home Assistant: doors and windows open, batteries low; only when there is something.
    Check,
    /// Home Assistant: what a chosen media player plays; only while it plays.
    Playing,
    /// Home Assistant: who is home. Off by default (anyone in the room reads it).
    Home,
    /// The board's custom widgets (ui/board.rs): their tiles drawn in the slot. Each widget canvas
    /// is a page of its own ("custom" is the canvas `w1`, "custom-2" `w2`…: [`Page::n`]), with its
    /// own place in the turn and its own switch; one with no tiles has nothing to show.
    Custom,
    /// The internet radio (crate::radio): the favourites, and what plays with its controls.
    /// With no favourite and nothing on, one line that invites to choose a station; while one
    /// plays (or connects) the turn holds on it ([`Band::pin`]).
    Radio,
    /// The background sounds (crate::sounds): six of them as pads (a tap
    /// turns one on or off), how many are on and the sleep timer, All off.
    Sounds,
    /// The intercom (crate::intercom): the other rooms, each to call or to leave a message to,
    /// all of them at once, and the last message received.
    Intercom,
}

impl Kind {
    /// The default order: the less a page needs before it has something to say, the earlier it
    /// comes. Today first (what is coming up, the weather), then what works on a device just
    /// installed (the radio, the sounds, the intercom), the lists filled by voice, what Home Assistant tells
    /// by itself, and last what stays empty until someone chooses its content; who is home (off
    /// by default) and the board's own widgets close it. Only pages without a place in
    /// settings.toml take it: a saved order is never touched (`Settings::widget_order`).
    pub const ALL: [Kind; 14] = [
        Kind::Next,
        Kind::Weather,
        Kind::Radio,
        Kind::Sounds,
        Kind::Intercom,
        Kind::Shopping,
        Kind::Notes,
        Kind::Check,
        Kind::Playing,
        Kind::Sensors,
        Kind::Quotes,
        Kind::Cities,
        Kind::Home,
        Kind::Custom,
    ];

    /// The pages the first version knew: a `[widgets]` section without `seen` was written by it.
    pub const FIRST: [Kind; 3] = [Kind::Next, Kind::Weather, Kind::Shopping];

    /// The key in settings.toml and the screen's `widget-kind`.
    pub fn key(self) -> &'static str {
        match self {
            Kind::Next => "next",
            Kind::Quotes => "quotes",
            Kind::Weather => "weather",
            Kind::Cities => "cities",
            Kind::Shopping => "shopping",
            Kind::Notes => "notes",
            Kind::Sensors => "sensors",
            Kind::Check => "check",
            Kind::Playing => "playing",
            Kind::Home => "home",
            Kind::Custom => "custom",
            Kind::Radio => "radio",
            Kind::Sounds => "sounds",
            Kind::Intercom => "intercom",
        }
    }

    pub fn from_key(key: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.key() == key)
    }

    /// On unless the user turned it off: every page but who is home.
    pub fn default_on(self) -> bool {
        self != Kind::Home
    }

    /// A tap on the page opens a page of its own (now playing and who is home have none: the
    /// widget's window already goes through every row).
    /// The custom widget's tiles take their own taps; so do the intercom's buttons, and its full
    /// size is all there is to see: only its one line opens the page.
    pub fn tappable(self, slots: usize) -> bool {
        match self {
            Kind::Playing | Kind::Home | Kind::Custom => false,
            Kind::Intercom => slots <= 1,
            _ => true,
        }
    }

    /// Its content is a list the user chooses: it can be on the home more than once, each page
    /// with its own list ([`Page`]).
    pub fn repeats(self) -> bool {
        matches!(self, Kind::Quotes | Kind::Cities | Kind::Sensors)
    }

    /// It can have more than one page in the turn ("custom-2"): the kinds whose list repeats,
    /// and the custom widgets (one page per widget canvas of the board, added and removed with
    /// the canvas).
    pub fn numbered(self) -> bool {
        self.repeats() || self == Kind::Custom
    }

    /// Its rows can be more than the slots: the page shows a window that moves on each time
    /// the page comes back.
    pub fn windowed(self) -> bool {
        matches!(
            self,
            Kind::Quotes
                | Kind::Sensors
                | Kind::Notes
                | Kind::Check
                | Kind::Cities
                | Kind::Home
                | Kind::Radio
                | Kind::Intercom
        )
    }

    /// What it shows is alive (what plays, its buttons): the page on screen takes new data at
    /// once instead of waiting for its next turn.
    pub fn live(self) -> bool {
        matches!(self, Kind::Radio | Kind::Sounds | Kind::Intercom)
    }
}

/// A page of the turn: its kind and, for the kinds that repeat, which one of them (1 the first,
/// up to [`MAX_SAME`]). Its key is the key in settings.toml of its place in the turn (`order`,
/// `on`) and of its list: "quotes" for the first, "quotes-2" for the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Page {
    pub kind: Kind,
    pub n: u8,
}

/// A kind is its first page.
impl PartialEq<Kind> for Page {
    fn eq(&self, k: &Kind) -> bool {
        self.kind == *k && self.n == 1
    }
}

impl From<Kind> for Page {
    fn from(kind: Kind) -> Page {
        Page { kind, n: 1 }
    }
}

impl Page {
    pub fn new(kind: Kind, n: u8) -> Page {
        Page { kind, n }
    }

    /// The first page of every kind, in the default order.
    pub fn all() -> Vec<Page> {
        Kind::ALL.into_iter().map(Page::from).collect()
    }

    pub fn key(self) -> String {
        if self.n <= 1 {
            self.kind.key().to_string()
        } else {
            format!("{}-{}", self.kind.key(), self.n)
        }
    }

    /// "quotes", "quotes-2"... ("next-2", "quotes-9", "quotes-1": None).
    pub fn from_key(key: &str) -> Option<Page> {
        if let Some(kind) = Kind::from_key(key) {
            return Some(kind.into());
        }
        let (k, n) = key.rsplit_once('-')?;
        let kind = Kind::from_key(k).filter(|k| k.numbered())?;
        let n: u8 = n.parse().ok().filter(|n| (2..=MAX_SAME).contains(n))?;
        (n.to_string() == key[k.len() + 1..]).then_some(Page { kind, n })
    }

    /// Its name for people: the one given, else the kind's word, with its number from the
    /// second on ("Markets", "Markets 2").
    pub fn label(self, word: &str, name: &str) -> String {
        if !name.trim().is_empty() {
            name.trim().to_string()
        } else if self.n <= 1 {
            word.to_string()
        } else {
            format!("{word} {}", self.n)
        }
    }

    /// The first number from 2 that no page of `kind` in `order` has (None: [`MAX_SAME`] there).
    pub fn next_free(kind: Kind, order: &[Page]) -> Option<Page> {
        (2..=MAX_SAME)
            .map(|n| Page { kind, n })
            .find(|p| !order.contains(p))
    }
}

/// The lists of the pages of a kind: page number → its items, in order. The first page's is
/// there even when empty.
#[derive(Debug, Clone, PartialEq)]
pub struct Lists<T>(pub Vec<(u8, Vec<T>)>);

impl<T> Default for Lists<T> {
    fn default() -> Self {
        Lists(vec![(1, Vec::new())])
    }
}

impl<T: Clone> Lists<T> {
    /// One list: the first page's.
    pub fn one(items: Vec<T>) -> Lists<T> {
        Lists(vec![(1, items)])
    }

    pub fn get(&self, n: u8) -> &[T] {
        self.0
            .iter()
            .find(|(m, _)| *m == n)
            .map_or(&[], |(_, v)| v.as_slice())
    }

    pub fn set(&mut self, n: u8, items: Vec<T>) {
        match self.0.iter_mut().find(|(m, _)| *m == n) {
            Some((_, v)) => *v = items,
            None => {
                self.0.push((n, items));
                self.0.sort_by_key(|(m, _)| *m);
            }
        }
    }

    /// A page gone (the first stays, emptied never: it is only turned off).
    pub fn remove(&mut self, n: u8) {
        if n > 1 {
            self.0.retain(|(m, _)| *m != n);
        }
    }

    /// Every page's items once, in the pages' order then the lists' (what the feeds fetch).
    pub fn union<K: PartialEq>(&self, key: impl Fn(&T) -> K) -> Vec<T> {
        let mut out: Vec<T> = Vec::new();
        for x in self.0.iter().flat_map(|(_, v)| v) {
            if !out.iter().any(|o| key(o) == key(x)) {
                out.push(x.clone());
            }
        }
        out
    }

    /// No page has an item.
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|(_, v)| v.is_empty())
    }
}

/// The lists of every page of the kinds that repeat, as settings.toml holds them.
pub struct AllLists<'a> {
    pub quotes: &'a Lists<crate::feeds::QuoteChoice>,
    pub cities: &'a Lists<crate::feeds::CityChoice>,
    pub sensors: &'a Lists<String>,
    /// The names given to pages.
    pub names: &'a [(Page, String)],
}

/// What each page of `order` of the kinds that repeat shows: its items (`sensor_name` names an
/// entity) and its title (`word` gives the kinds' words: `widget_quotes`...).
pub fn picks_of(
    order: &[Page],
    lists: &AllLists,
    sensor_name: &dyn Fn(&str) -> String,
    word: &dyn Fn(&str) -> String,
) -> Vec<Picks> {
    order
        .iter()
        .filter(|p| p.kind.repeats())
        .map(|&p| {
            let pick = |key: String, name: String| Pick { key, name };
            let items: Vec<Pick> = match p.kind {
                Kind::Quotes => lists
                    .quotes
                    .get(p.n)
                    .iter()
                    .map(|q| pick(q.key(), q.name.clone()))
                    .collect(),
                Kind::Cities => lists
                    .cities
                    .get(p.n)
                    .iter()
                    .map(|c| pick(c.key(), c.name.clone()))
                    .collect(),
                _ => lists
                    .sensors
                    .get(p.n)
                    .iter()
                    .map(|id| pick(id.clone(), sensor_name(id)))
                    .collect(),
            };
            let name = lists
                .names
                .iter()
                .find(|(x, _)| *x == p)
                .map_or("", |(_, n)| n.as_str());
            Picks {
                page: p,
                title: p.label(&word(&format!("widget_{}", p.kind.key())), name),
                items,
            }
        })
        .collect()
}

/// What a page of a kind that repeats shows: its items' keys (and names, for the rows still
/// waiting for their data), in order, and its title.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pick {
    pub key: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Picks {
    pub page: Page,
    pub title: String,
    pub items: Vec<Pick>,
}

/// A row of a page. For the weather's columns (`WidgetView::columns`): `left` is the hour (or
/// the day), `note` the condition (the icon), `text` the temperature.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WidgetRow {
    /// The left column (a time, "tomorrow"), tabular, gold.
    pub left: String,
    pub text: String,
    /// The right column (a time, a count, a value), tabular.
    pub right: String,
    /// A word for the screen that is not text: a weather condition (its icon).
    pub note: String,
    /// After the value: "▲ 1.2%" (empty: none).
    pub change: String,
    /// -1, 0, +1: the change's direction (its colour, on the markets' page only).
    pub trend: i8,
    /// The last hours, normalised 0-1, at most [`CURVE_POINTS`] (empty: no curve).
    pub curve: Vec<f32>,
    /// Chosen but its data not here yet (the browser panel draws "…"; never on the screen).
    pub wait: bool,
    /// What a tap on the row acts on (the radio: the station's key); "" none.
    pub key: String,
}

/// A page of the widget.
#[derive(Debug, Clone, PartialEq)]
pub struct WidgetView {
    pub kind: Kind,
    /// Which page of its kind (1 the first; see [`Page`]).
    pub n: u8,
    pub title: String,
    /// The header's right side: a count, or the time of data that is old ("" none).
    pub aside: String,
    pub rows: Vec<WidgetRow>,
    /// The rows are columns side by side (the weather).
    pub columns: bool,
    /// The one row shown when only one slot is free (None: the first row).
    pub line: Option<WidgetRow>,
    /// With more rows than fit, the words of the window shown ("{a}-{b} of {n}"); "" = cut.
    pub window: String,
    /// The weather's big block (now or tomorrow) above its columns; None on other pages.
    pub hero: Option<super::weather::WeatherHero>,
    /// The radio's station on: initials (`left`), name, subtitle (`right`), state (`note`);
    /// None on other pages and while the radio is off.
    pub live: Option<WidgetRow>,
}

impl WidgetView {
    pub fn page(&self) -> Page {
        Page::new(self.kind, self.n)
    }
}

/// The words of the pages.
pub struct Words<'a> {
    pub next: &'a str,
    pub weather: &'a str,
    pub shopping: &'a str,
    pub quotes: &'a str,
    pub cities: &'a str,
    pub notes: &'a str,
    pub sensors: &'a str,
    pub check: &'a str,
    pub playing: &'a str,
    pub home: &'a str,
    /// "today" and "tomorrow", for all-day events and tomorrow's rows.
    pub today: &'a str,
    pub tomorrow: &'a str,
    /// "{n} to buy".
    pub to_buy: &'a str,
    /// "data from {t}": the header of a page whose data is old.
    pub data_from: &'a str,
    /// "{a}-{b} of {n}": the rows shown of more.
    pub window: &'a str,
    /// To check: "open" and "battery {p} %" after a name; what the numbers count ("Doors and
    /// windows open", "Low batteries"), on the one-line card and over the page's groups.
    pub open: &'a str,
    pub battery: &'a str,
    pub openings: &'a str,
    pub batteries: &'a str,
    /// "home", "away" (who is home; a zone is said by its name).
    pub at_home: &'a str,
    pub away: &'a str,
    /// The radio's page title.
    pub radio: &'a str,
    /// The radio's page with no favourite yet: "Choose a station", "From here or from the
    /// browser".
    pub radio_invite: &'a str,
    pub radio_invite_text: &'a str,
    /// The decimal separator and the thousands' one ("." and "," in English).
    pub decimal: char,
    pub group: char,
}

/// Another city's weather, already in the screen's words.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CityRow {
    /// What it is chosen by (the city's id).
    pub key: String,
    pub name: String,
    /// The time there now ("15:02").
    pub time: String,
    /// The temperature now ("14°").
    pub temp: String,
    /// The condition (Home Assistant's word, the icon).
    pub cond: String,
    pub at: i64,
    pub fresh: i64,
    pub max_age: i64,
}

/// Something to check in the house.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckRow {
    pub name: String,
    /// An opening that is open (None: a battery, with its percent).
    pub battery: Option<u8>,
}

/// What a media player plays.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Playing {
    pub title: String,
    pub artist: String,
    pub player: String,
}

/// Where a person is.
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    Home,
    Away,
    /// A zone, by its name.
    Zone(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Person {
    pub name: String,
    pub place: Place,
}

/// The data of the pages that come from the browser's choices and Home Assistant, as the screen
/// holds it between two refreshes.
#[derive(Debug, Clone, Default)]
pub struct Data {
    pub quotes: Vec<Trend>,
    pub cities: Vec<CityRow>,
    pub notes: Vec<String>,
    pub sensors: Vec<Trend>,
    pub check: Vec<CheckRow>,
    pub playing: Option<Playing>,
    pub people: Vec<Person>,
}

/// A custom widget of the board (its tiles are drawn by the screen from the board, not from
/// here): its name, and a row per tile (its name, its value or state) for the browser panel's
/// preview and the turn's log.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CustomPage {
    /// Its page's number ([`Page::n`]: the canvas `w<n>`).
    pub n: u8,
    pub title: String,
    pub rows: Vec<WidgetRow>,
}

/// What may become a page, already in the screen's words where the body formats them.
#[derive(Debug, Default)]
pub struct Sources<'a> {
    /// Reminders and events still to come, soonest first (`next::merge`).
    pub next: &'a [NextItem],
    /// The weather's columns (hour or day, condition, temperature), soonest first.
    pub weather: Vec<WidgetRow>,
    /// The weather's big block (now, or tomorrow in the evening).
    pub weather_hero: Option<super::weather::WeatherHero>,
    pub shopping: Option<&'a [ShopList]>,
    pub quotes: &'a [Trend],
    pub cities: &'a [CityRow],
    pub notes: &'a [String],
    pub sensors: &'a [Trend],
    pub check: &'a [CheckRow],
    pub playing: Option<&'a Playing>,
    pub people: &'a [Person],
    /// The board's custom widgets that have tiles (each with its page's number).
    pub custom: &'a [CustomPage],
    /// The radio: what plays and the favourites (None: no radio).
    pub radio: Option<&'a super::radio_view::RadioSource>,
    /// The background sounds (None: off, or no status yet).
    pub sounds: Option<&'a super::sounds_view::SoundsSource>,
    /// The intercom (None: the other rooms are not known yet).
    pub intercom: Option<&'a super::intercom_view::IntercomSource>,
    /// What each page of the kinds that repeat shows (`quotes`, `cities` and `sensors` hold
    /// every page's items); a page without its picks shows every item of its kind.
    pub picks: &'a [Picks],
}

impl Sources<'_> {
    fn picks(&self, page: Page) -> Option<&Picks> {
        self.picks.iter().find(|p| p.page == page)
    }
}

/// The pages that have something to say, in the order of `enabled` (the user's).
/// `now` and `local` (unix seconds → ("15:30", local day number)) date the rows of Next and
/// the time of data that is old.
pub fn pages<P: Into<Page> + Copy>(
    s: &Sources,
    enabled: &[P],
    w: &Words,
    now: i64,
    local: &dyn Fn(i64) -> (String, i64),
) -> Vec<WidgetView> {
    let mut out = Vec::new();
    let mut seen: Vec<Page> = Vec::new();
    for p in enabled.iter().map(|&p| p.into()) {
        if seen.contains(&p) {
            continue;
        }
        seen.push(p);
        out.extend(page(s, p, w, now, local));
    }
    out.truncate(MAX_PAGES);
    out
}

/// What the browser panel shows of the choices that are not lists (the lists are the sources'
/// picks).
#[derive(Debug, Default)]
pub struct Chosen<'a> {
    /// What to check has at least one kind on.
    pub check: bool,
    /// The media player chosen ("" none).
    pub player: &'a str,
}

/// Every page of `order` for the browser panel: the page as the screen would draw it now
/// (`real`), with a "…" row for each chosen item whose data has not come yet (the picks of
/// `real`); the pages that show only at times (what to check, now playing) and the weather fall
/// back to an example (`sample`, drawn at `sample_now`) and say so. None: nothing to show.
#[allow(clippy::too_many_arguments)]
pub fn panel_pages(
    real: &Sources,
    sample: &Sources,
    chosen: &Chosen,
    order: &[Page],
    w: &Words,
    now: i64,
    sample_now: i64,
    local: &dyn Fn(i64) -> (String, i64),
) -> Vec<(Page, Option<WidgetView>, bool)> {
    order
        .iter()
        .map(|&p| {
            let kind = p.kind;
            // The radio's invitation is the screen's: the panel says it in its own words.
            let real_page = page(real, p, w, now, local).filter(|v| !invites(v));
            if let Some(picks) = real.picks(p).filter(|x| !x.items.is_empty()) {
                return (p, Some(waiting(p, real_page, picks, w)), false);
            }
            let fallback = match kind {
                Kind::Check => chosen.check,
                Kind::Playing => !chosen.player.is_empty(),
                Kind::Weather => true,
                _ => false,
            };
            match real_page {
                Some(v) => (p, Some(v), false),
                None if fallback => {
                    let mut v = page(sample, p, w, sample_now, local);
                    if kind == Kind::Playing
                        && let Some(v) = v.as_mut()
                    {
                        v.aside = chosen.player.to_string();
                    }
                    let sample = v.is_some();
                    (p, v, sample)
                }
                None => (p, None, false),
            }
        })
        .collect()
}

/// The page with its rows in the order of its picks, a waiting row for each item without data.
pub fn waiting(p: Page, page: Option<WidgetView>, picks: &Picks, w: &Words) -> WidgetView {
    let names: Vec<&String> = picks.items.iter().map(|i| &i.name).collect();
    let mut v = page.unwrap_or_else(|| WidgetView {
        kind: p.kind,
        n: p.n,
        title: if picks.title.is_empty() {
            match p.kind {
                Kind::Quotes => w.quotes,
                Kind::Cities => w.cities,
                _ => w.sensors,
            }
            .to_string()
        } else {
            picks.title.clone()
        },
        aside: String::new(),
        rows: Vec::new(),
        columns: false,
        line: None,
        window: w.window.to_string(),
        hero: None,
        live: None,
    });
    let mut have = std::mem::take(&mut v.rows);
    for n in names {
        match have.iter().position(|r| r.text == **n) {
            Some(i) => v.rows.push(have.remove(i)),
            None => v.rows.push(WidgetRow {
                text: n.clone(),
                right: "…".into(),
                wait: true,
                ..Default::default()
            }),
        }
    }
    v.rows.extend(have);
    v
}

/// "data from 14:02" when the oldest of `ats` shown is older than its `fresh`.
fn data_from(
    old: impl Iterator<Item = (i64, i64)>,
    w: &Words,
    now: i64,
    local: &dyn Fn(i64) -> (String, i64),
) -> String {
    old.filter(|(at, fresh)| now - at > *fresh)
        .map(|(at, _)| at)
        .min()
        .map(|at| w.data_from.replace("{t}", &local(at).0))
        .unwrap_or_default()
}

/// A page in Settings → Widgets.
#[derive(Debug, Clone, PartialEq)]
pub struct PageSetting {
    pub page: Page,
    pub label: String,
    pub on: bool,
    /// What it shows, chosen from the browser ("3 quotes · chosen from the browser"); "" none.
    pub hint: String,
}

#[cfg(test)]
mod tests;
