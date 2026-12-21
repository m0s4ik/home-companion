// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The radio on the screen (docs/ui.md, "Radio"): what the widget, the Radio page and the
//! Stations page show of `crate::radio`, pure. The screen holds the radio's last status and the
//! favourites (they come as `UiCommand::Radio` events) and draws them through these functions;
//! the Stations page's lists come as events too, with a request number to drop stale answers
//! ([`StationList`]).
//!
//! Station "logos" are initials in a rounded tile ([`initials`]): nothing is fetched.

use std::time::{Duration, Instant};

use crate::radio::{DirError, Failure, PlayState, Query, Station, Status};

use super::widgets::WidgetRow;

/// The favourites the full widget shows as chips while the radio plays (the volume keys take
/// the fourth place).
pub const CHIPS: usize = 3;
/// The favourites the Radio page shows (two columns of three).
pub const PAGE_FAVOURITES: usize = 6;
/// The stations a list of the Stations page asks for.
pub const LIST_LIMIT: usize = 40;
/// A list fetched for a chip is shown again without asking for this long.
pub const LIST_FRESH: Duration = Duration::from_secs(10 * 60);
/// The Stations page's genres: Radio Browser's tags (exact), most used ones first among those
/// that say what the music is; their labels are the locale's `radio_genre_<tag>`.
pub const GENRES: [&str; 8] = [
    "jazz",
    "lofi",
    "classical",
    "news",
    "rock",
    "pop",
    "electronic",
    "chillout",
];

/// A station's tile: the first letters of its first two words, a short number kept after a
/// single word ("News 24" → "N24"), one sign for a script without capitals (a CJK name). At most
/// three characters; "" when there is nothing to write or the screen's fonts cannot draw it
/// (the tile then shows the radio's icon).
pub fn initials(name: &str) -> String {
    let i = initials_of(name);
    if i.chars().all(character::printable) {
        i
    } else {
        String::new()
    }
}

fn initials_of(name: &str) -> String {
    let words: Vec<&str> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let first = |w: &str| w.chars().next().map(upper).unwrap_or_default();
    let lettered: Vec<&str> = words
        .iter()
        .copied()
        .filter(|w| w.chars().next().is_some_and(char::is_alphabetic))
        .collect();
    let out = match lettered.first() {
        None => words
            .first()
            .map(|w| w.chars().take(3).collect())
            .unwrap_or_default(),
        // A script without capitals (Chinese, Japanese): its first sign says enough.
        Some(w) if !cased(w.chars().next().unwrap_or(' ')) => first(w),
        Some(_) if lettered.len() >= 2 => format!("{}{}", first(lettered[0]), first(lettered[1])),
        Some(w) => {
            // One word: with a number after it, the number; else its first two letters.
            let pos = words.iter().position(|x| x == w).unwrap_or(0);
            match words[pos + 1..]
                .iter()
                .find(|x| x.chars().all(|c| c.is_ascii_digit()))
            {
                Some(d) if d.len() <= 2 => format!("{}{d}", first(w)),
                _ => w.chars().take(2).map(upper).collect(),
            }
        }
    };
    out.chars().take(3).collect()
}

fn upper(c: char) -> String {
    c.to_uppercase().collect()
}

/// A letter with an upper and a lower case.
fn cased(c: char) -> bool {
    c.to_uppercase().ne(c.to_lowercase())
}

/// What a station plays, in words: its first two tags (the first capitalised), a known genre in
/// the locale's word (`radio_genre_<tag>`); "" without tags.
pub fn genre_text(st: &Station, t: &dyn Fn(&str) -> String) -> String {
    let word = |tag: &str| -> String {
        let key = tag.replace([' ', '-'], "");
        if GENRES.contains(&key.as_str()) {
            t(&format!("radio_genre_{key}"))
        } else {
            tag.to_string()
        }
    };
    let mut parts: Vec<String> = Vec::new();
    for tag in st.tags.iter().map(|x| x.trim()).filter(|x| !x.is_empty()) {
        let w = word(tag);
        if !parts.iter().any(|p| p.eq_ignore_ascii_case(&w)) {
            parts.push(w);
        }
        if parts.len() == 2 {
            break;
        }
    }
    if let Some(f) = parts.first_mut() {
        let mut c = f.chars();
        *f = c.next().map(|x| upper(x) + c.as_str()).unwrap_or_default();
    }
    parts.join(", ")
}

/// The Stations page's second line: "Jazz, lounge · 192 kbps" (what is known of it).
pub fn row_line(st: &Station, t: &dyn Fn(&str) -> String) -> String {
    let rate = (st.bitrate > 0).then(|| t("radio_kbps").replace("{n}", &st.bitrate.to_string()));
    join_dot([genre_text(st, t), rate.unwrap_or_default()])
}

/// The Radio page's small line: "Jazz · MP3 128 kbps".
pub fn detail_line(st: &Station, t: &dyn Fn(&str) -> String) -> String {
    let rate = (st.bitrate > 0).then(|| t("radio_kbps").replace("{n}", &st.bitrate.to_string()));
    let format = [st.codec.clone(), rate.unwrap_or_default()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    join_dot([genre_text(st, t), format])
}

fn join_dot<const N: usize>(parts: [String; N]) -> String {
    parts
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// What plays, as the screen says it: "playing", "paused", "connecting" or "failed".
pub fn state_key(s: &Status) -> &'static str {
    match s.state {
        PlayState::Playing => "playing",
        PlayState::Paused => "paused",
        PlayState::Connecting { .. } => "connecting",
        PlayState::Failed(_) => "failed",
    }
}

/// The line under the station's name: the StreamTitle ("Blue in Green · Miles Davis"), or what
/// is going on when there is nothing to say of the music (connecting, a failure).
pub fn subtitle(s: &Status, t: &dyn Fn(&str) -> String) -> String {
    let track = join_dot([s.title.clone(), s.artist.clone()]);
    match &s.state {
        PlayState::Connecting { attempt: 0 } => t("radio_connecting"),
        PlayState::Connecting { .. } => t("radio_reconnecting"),
        PlayState::Failed(Failure::Unsupported(_)) => t("radio_unsupported"),
        PlayState::Failed(_) => t("radio_unreachable"),
        PlayState::Paused if track.is_empty() => t("radio_paused"),
        _ => track,
    }
}

/// The widget's header, at the right: "On air", "Paused", "Connecting…", "Not reachable".
pub fn aside(s: &Status, t: &dyn Fn(&str) -> String) -> String {
    match &s.state {
        PlayState::Playing => t("radio_on_air"),
        PlayState::Paused => t("radio_paused"),
        PlayState::Connecting { attempt: 0 } => t("radio_connecting"),
        PlayState::Connecting { .. } => t("radio_reconnecting"),
        PlayState::Failed(_) => t("radio_unreachable"),
    }
}

/// A station as a row of the widget: its initials on the left, the name, what it plays on the
/// right, its key (what a tap plays).
pub fn station_row(st: &Station, t: &dyn Fn(&str) -> String) -> WidgetRow {
    WidgetRow {
        left: initials(&st.name),
        text: st.name.clone(),
        right: genre_text(st, t),
        key: st.key().to_string(),
        ..Default::default()
    }
}

/// What the widget's radio page is made of (widgets::Sources::radio).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RadioSource {
    /// What plays (None: the radio is off): initials, name, the subtitle (`right`), the state
    /// (`note`: [`state_key`]), its key.
    pub live: Option<WidgetRow>,
    /// The header's right side while it plays ([`aside`]).
    pub aside: String,
    /// The favourites as rows; `trend` 1 on the one that plays.
    pub favourites: Vec<WidgetRow>,
}

/// The widget's radio page from the radio's status and the favourites.
pub fn source(
    status: Option<&Status>,
    favourites: &[Station],
    t: &dyn Fn(&str) -> String,
) -> RadioSource {
    let current = status.map(|s| s.station.key().to_string());
    RadioSource {
        live: status.map(|s| WidgetRow {
            left: initials(&s.station.name),
            text: s.station.name.clone(),
            right: subtitle(s, t),
            note: state_key(s).to_string(),
            key: s.station.key().to_string(),
            ..Default::default()
        }),
        aside: status.map(|s| aside(s, t)).unwrap_or_default(),
        favourites: favourites
            .iter()
            .map(|st| WidgetRow {
                trend: i8::from(current.as_deref() == Some(st.key())),
                ..station_row(st, t)
            })
            .collect(),
    }
}

/// More's Widgets tile: "5 on the home · Radio on air" (the pages on, and the radio while it
/// is on: "Radio paused", …).
pub fn tile_line(on: usize, status: Option<&Status>, t: &dyn Fn(&str) -> String) -> String {
    let pages = if on == 0 {
        t("widgets_tile_off")
    } else {
        t("widgets_tile").replace("{n}", &on.to_string())
    };
    let radio = status.map(|s| match s.state {
        PlayState::Playing | PlayState::Connecting { .. } => t("radio_tile_on_air"),
        PlayState::Paused => t("radio_tile_paused"),
        PlayState::Failed(_) => t("radio_tile_failed"),
    });
    join_dot([pages, radio.unwrap_or_default()])
}

/// The Widgets page's line under Radio: "Jazz 24 and 5 more", or the widget's invitation
/// ("Choose a station · From here or from the browser").
pub fn favourites_hint(favourites: &[Station], t: &dyn Fn(&str) -> String) -> String {
    match favourites {
        [] => format!(
            "{} · {}",
            t("widget_radio_invite"),
            t("widget_radio_invite_text")
        ),
        [one] => one.name.clone(),
        [first, rest @ ..] => t("radio_and_more")
            .replace("{name}", &first.name)
            .replace("{n}", &rest.len().to_string()),
    }
}

// ---- the Radio and Stations pages -----------------------------------------------------------

/// A station as the Radio and the Stations pages draw it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StationView {
    /// What a tap plays, a heart adds or removes ([`Station::key`]).
    pub key: String,
    pub initials: String,
    pub name: String,
    /// The Radio page's tiles: what it plays; the Stations page's rows: [`row_line`].
    pub detail: String,
    /// The one on (the accent look).
    pub playing: bool,
    pub favourite: bool,
}

/// The Radio page: the station on (or the one the play button would start), its lines, the
/// first favourites, the bottom bar.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RadioPage {
    /// Nothing to show: no station on, no last one, no favourite.
    pub empty: bool,
    pub now: StationView,
    /// The StreamTitle, or what goes on ([`subtitle`]); "" when off.
    pub subtitle: String,
    /// "Jazz · MP3 128 kbps".
    pub detail: String,
    /// [`state_key`], or "off".
    pub state: String,
    /// It plays or connects: the bar's button is a pause.
    pub sounding: bool,
    pub favourites: Vec<StationView>,
    /// "Radio · Jazz 24".
    pub bar: String,
}

fn station_view(st: &Station, playing: Option<&str>, favourites: &[Station]) -> StationView {
    StationView {
        key: st.key().to_string(),
        initials: initials(&st.name),
        name: st.name.clone(),
        detail: String::new(),
        playing: playing == Some(st.key()),
        favourite: favourites.iter().any(|f| f.key() == st.key()),
    }
}

/// The Radio page from the status, the station played last and the favourites.
pub fn radio_page(
    status: Option<&Status>,
    last: Option<&Station>,
    favourites: &[Station],
    t: &dyn Fn(&str) -> String,
) -> RadioPage {
    let playing = status.map(|s| s.station.key());
    let shown = status.map(|s| &s.station).or(last).or(favourites.first());
    let favs = favourites
        .iter()
        .take(PAGE_FAVOURITES)
        .map(|st| StationView {
            detail: genre_text(st, t),
            ..station_view(st, playing, favourites)
        })
        .collect();
    let Some(st) = shown else {
        return RadioPage {
            empty: true,
            state: "off".into(),
            favourites: favs,
            bar: t("radio"),
            ..Default::default()
        };
    };
    RadioPage {
        empty: false,
        now: station_view(st, playing, favourites),
        subtitle: status.map(|s| subtitle(s, t)).unwrap_or_default(),
        detail: detail_line(st, t),
        state: status.map_or("off", state_key).to_string(),
        sounding: status.is_some_and(Status::sounding),
        favourites: favs,
        bar: format!("{} · {}", t("radio"), st.name),
    }
}

/// The Stations page as drawn: the chips, the one chosen, the list's state, the rows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StationsPage {
    pub chips: Vec<String>,
    pub chosen: usize,
    /// [`ListState::key`]; the favourites' chip without favourites: "empty-favourites".
    pub state: String,
    pub rows: Vec<StationView>,
}

impl StationList {
    /// The page: the favourites' chip lists the favourites, the others what came.
    pub fn page(
        &self,
        status: Option<&Status>,
        favourites: &[Station],
        t: &dyn Fn(&str) -> String,
    ) -> StationsPage {
        let playing = status.map(|s| s.station.key());
        let on_favourites = self.chosen_cat() == Some(&Cat::Favourites);
        let list: &[Station] = if on_favourites {
            favourites
        } else {
            &self.rows
        };
        let state = if on_favourites && favourites.is_empty() {
            "empty-favourites"
        } else {
            self.state.key()
        };
        StationsPage {
            chips: self.cats.iter().map(|c| c.label(t)).collect(),
            chosen: self.chosen,
            state: state.into(),
            rows: list
                .iter()
                .map(|st| StationView {
                    detail: row_line(st, t),
                    ..station_view(st, playing, favourites)
                })
                .collect(),
        }
    }

    /// The station of row `i` as drawn (to play it, or to add it to the favourites).
    pub fn station(&self, i: usize, favourites: &[Station]) -> Option<Station> {
        if self.chosen_cat() == Some(&Cat::Favourites) {
            favourites.get(i).cloned()
        } else {
            self.rows.get(i).cloned()
        }
    }
}

// ---- the device's country ------------------------------------------------------------------

/// The device's country (ISO 3166-1 alpha-2): its time zone's country in tzdata's `zone.tab`
/// ("Europe/Rome" → IT: where the device is, whatever language the system was set up in), else
/// the region of its locale ("de_AT.UTF-8" → AT); None when neither says (the Stations page then
/// lists the most voted of every country).
pub fn country_of(locale: Option<&str>, tz: Option<&str>, zone_tab: &str) -> Option<String> {
    let zone = tz.and_then(|tz| {
        let tz = tz.trim().trim_start_matches(':');
        zone_tab
            .lines()
            .filter(|l| !l.starts_with('#'))
            .find_map(|l| {
                let mut f = l.split('\t');
                let cc = f.next()?;
                let _coords = f.next()?;
                (f.next()? == tz && cc.len() == 2).then(|| cc.to_ascii_uppercase())
            })
    });
    zone.or_else(|| {
        let l = locale?.split(['.', '@']).next()?;
        let (_, r) = l.split_once(['_', '-'])?;
        (r.len() == 2 && r.bytes().all(|b| b.is_ascii_alphabetic())).then(|| r.to_ascii_uppercase())
    })
}

/// The time zone's name from `/etc/localtime`'s link ("…/zoneinfo/Europe/Rome").
pub fn zone_of_link(target: &str) -> Option<String> {
    let (_, z) = target.split_once("zoneinfo/")?;
    (!z.is_empty()).then(|| z.to_string())
}

/// [`country_of`] on this device: `TZ`, `/etc/timezone`, `/etc/localtime` and
/// `/usr/share/zoneinfo/zone.tab`; `LC_ALL`, `LC_MESSAGES`, `LANG`. Read once, at the first open of the page.
pub fn device_country() -> Option<String> {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()));
    let tz = std::env::var("TZ")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| {
            std::fs::read_to_string("/etc/timezone")
                .ok()
                .map(|s| s.trim().to_string())
        })
        .filter(|v| !v.is_empty())
        .or_else(|| {
            std::fs::read_link("/etc/localtime")
                .ok()
                .and_then(|p| zone_of_link(&p.to_string_lossy()))
        });
    let tab = std::fs::read_to_string("/usr/share/zoneinfo/zone.tab").unwrap_or_default();
    country_of(locale.as_deref(), tz.as_deref(), &tab)
}

// ---- the Stations page ---------------------------------------------------------------------

/// A chip of the Stations page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cat {
    Favourites,
    /// The device's country (its code).
    Country(String),
    /// The most voted everywhere: the device's country is not known.
    Popular,
    Genre(&'static str),
}

impl Cat {
    /// What to ask Radio Browser (None: the favourites, held here).
    pub fn query(&self) -> Option<Query> {
        match self {
            Cat::Favourites => None,
            Cat::Country(cc) => Some(Query::Country(cc.clone())),
            Cat::Popular => Some(Query::Top),
            Cat::Genre(g) => Some(Query::Tag(g.to_string())),
        }
    }

    pub fn label(&self, t: &dyn Fn(&str) -> String) -> String {
        match self {
            Cat::Favourites => t("radio_favourites"),
            Cat::Country(_) => t("radio_your_country"),
            Cat::Popular => t("radio_popular"),
            Cat::Genre(g) => t(&format!("radio_genre_{g}")),
        }
    }
}

/// The chips: the favourites, the device's country (or what is popular everywhere), the genres.
pub fn cats(country: Option<&str>) -> Vec<Cat> {
    let mut v = vec![
        Cat::Favourites,
        match country {
            Some(cc) => Cat::Country(cc.to_string()),
            None => Cat::Popular,
        },
    ];
    v.extend(GENRES.iter().map(|g| Cat::Genre(g)));
    v
}

/// What the list says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListState {
    /// The favourites' chip (the rows are the favourites) or a list that came.
    Ready,
    Loading,
    /// The list came empty.
    Empty,
    /// No server answered (no network): "offline" with Try again.
    Offline,
    /// Something else went wrong (an answer that is not a list, too many lists waiting).
    Failed,
}

impl ListState {
    pub fn key(self) -> &'static str {
        match self {
            ListState::Ready => "ready",
            ListState::Loading => "loading",
            ListState::Empty => "empty",
            ListState::Offline => "offline",
            ListState::Failed => "failed",
        }
    }
}

/// The Stations page's list: the chip chosen, the request in flight, what came. Answers to an
/// older request (another chip since, or the same chip asked again) are dropped.
#[derive(Debug)]
pub struct StationList {
    pub cats: Vec<Cat>,
    pub chosen: usize,
    pub state: ListState,
    /// What a chip of Radio Browser showed (not the favourites': they are the screen's).
    pub rows: Vec<Station>,
    /// The request in flight (0: none).
    pub waiting: u64,
    last: u64,
    /// The lists that came, by chip: shown again at once while fresh.
    cache: Vec<(usize, Instant, Vec<Station>)>,
}

impl StationList {
    pub fn new(cats: Vec<Cat>) -> StationList {
        StationList {
            cats,
            chosen: 0,
            state: ListState::Ready,
            rows: Vec::new(),
            waiting: 0,
            last: 0,
            cache: Vec::new(),
        }
    }

    /// The chip `i` chosen: what to ask for (None: nothing, the favourites or a fresh list).
    pub fn choose(&mut self, i: usize, now: Instant) -> Option<crate::radio::Command> {
        let cat = self.cats.get(i)?.clone();
        self.chosen = i;
        self.rows.clear();
        let Some(query) = cat.query() else {
            self.waiting = 0;
            self.state = ListState::Ready;
            return None;
        };
        if let Some((_, _, rows)) = self
            .cache
            .iter()
            .find(|(c, at, _)| *c == i && now.duration_since(*at) < LIST_FRESH)
        {
            self.rows = rows.clone();
            self.waiting = 0;
            self.state = if self.rows.is_empty() {
                ListState::Empty
            } else {
                ListState::Ready
            };
            return None;
        }
        self.ask(query)
    }

    /// The same chip again (Try again): asked whatever the cache holds.
    pub fn retry(&mut self) -> Option<crate::radio::Command> {
        let query = self.cats.get(self.chosen)?.query()?;
        self.cache.retain(|(c, _, _)| *c != self.chosen);
        self.ask(query)
    }

    fn ask(&mut self, query: Query) -> Option<crate::radio::Command> {
        self.last += 1;
        self.waiting = self.last;
        self.state = ListState::Loading;
        Some(crate::radio::Command::Search {
            request: self.waiting,
            query,
            limit: LIST_LIMIT,
        })
    }

    /// A list came: true when it was the one waited for (the screen redraws).
    pub fn answer(
        &mut self,
        request: u64,
        result: &Result<Vec<Station>, DirError>,
        now: Instant,
    ) -> bool {
        if request == 0 || request != self.waiting {
            return false;
        }
        self.waiting = 0;
        match result {
            Ok(rows) => {
                self.rows = rows.clone();
                self.state = if rows.is_empty() {
                    ListState::Empty
                } else {
                    ListState::Ready
                };
                self.cache.retain(|(c, _, _)| *c != self.chosen);
                self.cache.push((self.chosen, now, rows.clone()));
            }
            Err(DirError::Unreachable(_)) => self.state = ListState::Offline,
            Err(_) => self.state = ListState::Failed,
        }
        true
    }

    pub fn chosen_cat(&self) -> Option<&Cat> {
        self.cats.get(self.chosen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(k: &str) -> String {
        match k {
            "radio_kbps" => "{n} kbps",
            "radio_genre_jazz" => "Jazz",
            "radio_genre_lofi" => "Lo-fi",
            "radio_genre_classical" => "Classical",
            "radio_on_air" => "On air",
            "radio_paused" => "Paused",
            "radio_connecting" => "Connecting…",
            "radio_reconnecting" => "Reconnecting…",
            "radio_unreachable" => "Not reachable",
            "radio_unsupported" => "Format not supported",
            "widgets_tile" => "{n} on the home",
            "widgets_tile_off" => "None on the home",
            "radio_tile_on_air" => "Radio on air",
            "radio_tile_paused" => "Radio paused",
            "radio_tile_failed" => "Radio not reachable",
            "radio_and_more" => "{name} and {n} more",
            "widget_radio_invite" => "Choose a station",
            "widget_radio_invite_text" => "From here or from the browser",
            "radio_favourites" => "Favourites",
            "radio_your_country" => "Your country",
            "radio_popular" => "Popular",
            _ => k,
        }
        .to_string()
    }

    fn st(name: &str, tags: &[&str], codec: &str, bitrate: u32) -> Station {
        Station {
            uuid: String::new(),
            name: name.into(),
            url: format!("https://radio.example/{}", name.len()),
            codec: codec.into(),
            bitrate,
            tags: tags.iter().map(|s| s.to_string()).collect(),
            country: String::new(),
        }
    }

    fn status(state: PlayState, title: &str, artist: &str) -> Status {
        Status {
            station: st("Jazz 24", &["jazz"], "MP3", 128),
            state,
            artist: artist.into(),
            title: title.into(),
        }
    }

    #[test]
    fn initials_of_names() {
        for (name, want) in [
            ("Lofi Beats", "LB"),
            ("Rock Tower", "RT"),
            ("sala classica", "SC"),
            ("Jazz 24", "J24"),
            ("Notizie 24", "N24"),
            ("Radio 1000", "RA"),
            ("Jazz", "JA"),
            ("  ", ""),
            ("101.5", "101"),
            ("Öko-Welle", "ÖW"),
            ("straße", "ST"),
            // Not in the screen's fonts: the icon instead.
            ("Радио Рекорд", ""),
        ] {
            assert_eq!(initials(name), want, "{name}");
        }
        // What they would be with fonts for them.
        for (name, want) in [
            ("Радио Рекорд", "РР"),
            ("Ελληνικό Ράδιο", "ΕΡ"),
            ("爵士电台", "爵"),
            ("ラジオ 日本", "ラ"),
        ] {
            assert_eq!(initials_of(name), want, "{name}");
        }
        // Never more than three characters ("ß" upper-cases to "SS").
        assert!(initials("ßa ßb").chars().count() <= 3);
    }

    #[test]
    fn genres_and_lines() {
        let s = st("Smooth Corner", &["jazz", "lounge", "bar"], "MP3", 192);
        assert_eq!(genre_text(&s, &t), "Jazz, lounge");
        assert_eq!(row_line(&s, &t), "Jazz, lounge · 192 kbps");
        assert_eq!(detail_line(&s, &t), "Jazz, lounge · MP3 192 kbps");
        let lofi = st("Lofi Beats", &["lo-fi", "chillhop"], "AAC", 0);
        assert_eq!(genre_text(&lofi, &t), "Lo-fi, chillhop");
        assert_eq!(row_line(&lofi, &t), "Lo-fi, chillhop");
        assert_eq!(detail_line(&lofi, &t), "Lo-fi, chillhop · AAC");
        let bare = st("Bare", &[], "", 0);
        assert_eq!(row_line(&bare, &t), "");
        assert_eq!(detail_line(&bare, &t), "");
        // A tag twice (once as the known genre's word) is said once.
        assert_eq!(genre_text(&st("x", &["jazz", "Jazz"], "", 0), &t), "Jazz");
    }

    #[test]
    fn what_the_state_says() {
        let s = status(PlayState::Playing, "Blue in Green", "Miles Davis");
        assert_eq!(subtitle(&s, &t), "Blue in Green · Miles Davis");
        assert_eq!(aside(&s, &t), "On air");
        assert_eq!(state_key(&s), "playing");
        assert_eq!(subtitle(&status(PlayState::Playing, "", ""), &t), "");
        let c = status(PlayState::Connecting { attempt: 0 }, "x", "y");
        assert_eq!(subtitle(&c, &t), "Connecting…");
        assert_eq!(state_key(&c), "connecting");
        let r = status(PlayState::Connecting { attempt: 2 }, "", "");
        assert_eq!(subtitle(&r, &t), "Reconnecting…");
        let p = status(PlayState::Paused, "", "");
        assert_eq!(subtitle(&p, &t), "Paused");
        assert_eq!(aside(&p, &t), "Paused");
        let f = status(PlayState::Failed(Failure::Http(404)), "", "");
        assert_eq!(subtitle(&f, &t), "Not reachable");
        assert_eq!(state_key(&f), "failed");
        let u = status(
            PlayState::Failed(Failure::Unsupported("HE-AAC".into())),
            "",
            "",
        );
        assert_eq!(subtitle(&u, &t), "Format not supported");
    }

    #[test]
    fn the_widgets_source_marks_what_plays() {
        let favs = vec![
            st("Jazz 24", &["jazz"], "MP3", 128),
            st("Lofi Beats", &[], "", 0),
        ];
        let s = status(PlayState::Playing, "Blue in Green", "");
        let src = source(Some(&s), &favs, &t);
        let live = src.live.unwrap();
        assert_eq!((live.left.as_str(), live.text.as_str()), ("J24", "Jazz 24"));
        assert_eq!(
            (live.right.as_str(), live.note.as_str()),
            ("Blue in Green", "playing")
        );
        assert_eq!(src.aside, "On air");
        assert_eq!(
            src.favourites.iter().map(|r| r.trend).collect::<Vec<_>>(),
            [1, 0]
        );
        assert_eq!(src.favourites[1].key, favs[1].key());
        let off = source(None, &favs, &t);
        assert!(off.live.is_none() && off.aside.is_empty());
        assert!(off.favourites.iter().all(|r| r.trend == 0));
    }

    #[test]
    fn the_tile_and_the_hint() {
        let s = status(PlayState::Playing, "", "");
        assert_eq!(tile_line(5, Some(&s), &t), "5 on the home · Radio on air");
        assert_eq!(tile_line(5, None, &t), "5 on the home");
        assert_eq!(tile_line(0, None, &t), "None on the home");
        let p = status(PlayState::Paused, "", "");
        assert_eq!(tile_line(2, Some(&p), &t), "2 on the home · Radio paused");
        let favs: Vec<Station> = (0..6).map(|i| st(&format!("S{i}"), &[], "", 0)).collect();
        assert_eq!(favourites_hint(&favs, &t), "S0 and 5 more");
        assert_eq!(favourites_hint(&favs[..1], &t), "S0");
        assert_eq!(
            favourites_hint(&[], &t),
            "Choose a station · From here or from the browser"
        );
    }

    #[test]
    fn the_country_from_the_locale_or_the_zone() {
        let tab = "# comment\nIT\t+4154+01229\tEurope/Rome\nAT\t+4813+01620\tEurope/Vienna\n\
                   US\t+404251-0740023\tAmerica/New_York\tEastern (most areas)\n";
        // The zone first: an image built with en_US.UTF-8 in Italy is in Italy.
        assert_eq!(
            country_of(Some("en_US.UTF-8"), Some("Europe/Rome"), tab).as_deref(),
            Some("IT")
        );
        // No zone, or one with no country (UTC): the locale's region.
        assert_eq!(
            country_of(Some("de_AT.UTF-8"), Some("Etc/UTC"), tab).as_deref(),
            Some("AT")
        );
        assert_eq!(country_of(Some("pt-br"), None, tab).as_deref(), Some("BR"));
        // C.UTF-8 and a bare language say nothing: the zone does.
        assert_eq!(
            country_of(Some("C.UTF-8"), Some("Europe/Rome"), tab).as_deref(),
            Some("IT")
        );
        assert_eq!(
            country_of(Some("it"), Some(":America/New_York"), tab).as_deref(),
            Some("US")
        );
        assert_eq!(country_of(None, Some("Etc/UTC"), tab), None);
        assert_eq!(country_of(None, None, tab), None);
        assert_eq!(country_of(None, Some("Europe/Rome"), ""), None);
        assert_eq!(
            zone_of_link("/usr/share/zoneinfo/Europe/Rome").as_deref(),
            Some("Europe/Rome")
        );
        assert_eq!(zone_of_link("/etc/foo"), None);
    }

    #[test]
    fn the_chips() {
        let c = cats(Some("IT"));
        assert_eq!(c[0], Cat::Favourites);
        assert_eq!(c[1], Cat::Country("IT".into()));
        assert_eq!(c.len(), 2 + GENRES.len());
        assert_eq!(c[1].query(), Some(Query::Country("IT".into())));
        assert_eq!(c[2].query(), Some(Query::Tag("jazz".into())));
        assert_eq!(c[0].query(), None);
        let none = cats(None);
        assert_eq!(none[1], Cat::Popular);
        assert_eq!(none[1].query(), Some(Query::Top));
        assert_eq!(none[1].label(&t), "Popular");
        assert_eq!(c[1].label(&t), "Your country");
        assert_eq!(c[3].label(&t), "Lo-fi");
    }

    #[test]
    fn stale_answers_are_dropped() {
        let t0 = Instant::now();
        let mut l = StationList::new(cats(Some("IT")));
        assert_eq!(l.choose(0, t0), None);
        assert_eq!(l.state, ListState::Ready);
        let Some(crate::radio::Command::Search {
            request: r1,
            query,
            limit,
        }) = l.choose(2, t0)
        else {
            panic!("no request");
        };
        assert_eq!((query, limit), (Query::Tag("jazz".into()), LIST_LIMIT));
        assert_eq!(l.state, ListState::Loading);
        let Some(crate::radio::Command::Search { request: r2, .. }) = l.choose(3, t0) else {
            panic!("no request");
        };
        assert!(r2 > r1);
        // The jazz list comes late: dropped, the lo-fi one is still awaited.
        assert!(!l.answer(r1, &Ok(vec![st("Late", &[], "", 0)]), t0));
        assert_eq!(l.state, ListState::Loading);
        assert!(l.answer(r2, &Ok(vec![st("Lofi Beats", &[], "", 0)]), t0));
        assert_eq!((l.state, l.rows.len()), (ListState::Ready, 1));
        // Twice the same answer: the second is stale.
        assert!(!l.answer(r2, &Ok(vec![]), t0));
        // Back to lo-fi within the freshness: the list at once, nothing asked.
        assert!(l.choose(3, t0 + Duration::from_secs(60)).is_none());
        assert_eq!(l.rows[0].name, "Lofi Beats");
        // Later: asked again.
        assert!(l.choose(3, t0 + LIST_FRESH).is_some());
    }

    #[test]
    fn offline_empty_and_retry() {
        let t0 = Instant::now();
        let mut l = StationList::new(cats(None));
        let Some(crate::radio::Command::Search { request, query, .. }) = l.choose(1, t0) else {
            panic!();
        };
        assert_eq!(query, Query::Top);
        assert!(l.answer(request, &Err(DirError::Unreachable("no route".into())), t0));
        assert_eq!(l.state, ListState::Offline);
        let Some(crate::radio::Command::Search { request, .. }) = l.retry() else {
            panic!();
        };
        assert_eq!(l.state, ListState::Loading);
        assert!(l.answer(request, &Ok(vec![]), t0));
        assert_eq!(l.state, ListState::Empty);
        let Some(crate::radio::Command::Search { request, .. }) = l.retry() else {
            panic!();
        };
        assert!(l.answer(request, &Err(DirError::Busy), t0));
        assert_eq!(l.state, ListState::Failed);
        // The favourites' chip has nothing to retry.
        l.choose(0, t0);
        assert!(l.retry().is_none());
    }

    #[test]
    fn the_radio_page() {
        let favs = vec![
            st("Jazz 24", &["jazz"], "MP3", 128),
            st("Lofi Beats", &["lofi"], "AAC", 96),
        ];
        let on = status(PlayState::Playing, "Blue in Green", "Miles Davis");
        let p = radio_page(Some(&on), None, &favs, &t);
        assert!(!p.empty && p.sounding);
        assert_eq!(p.now.name, "Jazz 24");
        assert!(p.now.playing && p.now.favourite);
        assert_eq!(p.subtitle, "Blue in Green · Miles Davis");
        assert_eq!(p.detail, "Jazz · MP3 128 kbps");
        assert_eq!(p.bar, "radio · Jazz 24");
        assert_eq!(p.state, "playing");
        assert!(p.favourites[0].playing && !p.favourites[1].playing);
        assert_eq!(p.favourites[1].detail, "Lo-fi");
        // Off: the last station (else the first favourite), ready to play.
        let last = st("Swing Avenue", &["swing"], "MP3", 64);
        let p = radio_page(None, Some(&last), &favs, &t);
        assert_eq!(
            (p.now.name.as_str(), p.state.as_str(), p.sounding),
            ("Swing Avenue", "off", false)
        );
        assert!(!p.now.favourite && p.subtitle.is_empty());
        assert_eq!(radio_page(None, None, &favs, &t).now.name, "Jazz 24");
        let p = radio_page(None, None, &[], &t);
        assert!(p.empty && p.favourites.is_empty());
        // Six favourites at most.
        let many: Vec<Station> = (0..9).map(|i| st(&format!("S{i}"), &[], "", 0)).collect();
        assert_eq!(
            radio_page(None, None, &many, &t).favourites.len(),
            PAGE_FAVOURITES
        );
    }

    #[test]
    fn the_stations_page() {
        let favs = vec![st("Jazz 24", &["jazz"], "MP3", 128)];
        let mut l = StationList::new(cats(Some("IT")));
        let now = Instant::now();
        let p = l.page(None, &favs, &t);
        assert_eq!(p.chips[0], "Favourites");
        assert_eq!(p.chips[1], "Your country");
        assert_eq!((p.state.as_str(), p.rows.len()), ("ready", 1));
        assert!(p.rows[0].favourite);
        assert_eq!(l.page(None, &[], &t).state, "empty-favourites");
        let Some(crate::radio::Command::Search { request, .. }) = l.choose(2, now) else {
            panic!()
        };
        assert_eq!(l.page(None, &favs, &t).state, "loading");
        let came = vec![
            st("Smooth Corner", &["jazz", "lounge"], "MP3", 192),
            favs[0].clone(),
        ];
        assert!(l.answer(request, &Ok(came), now));
        let on = status(PlayState::Playing, "", "");
        let p = l.page(Some(&on), &favs, &t);
        assert_eq!(p.rows[0].detail, "Jazz, lounge · 192 kbps");
        assert!(!p.rows[0].favourite && p.rows[1].favourite && p.rows[1].playing);
        assert_eq!(l.station(0, &favs).unwrap().name, "Smooth Corner");
        l.choose(0, now);
        assert_eq!(l.station(0, &favs).unwrap().name, "Jazz 24");
    }
}
