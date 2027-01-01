// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The browser panel's requests about the radio (crate::radio), all with a device let in: its
//! favourites, a station played on the device, what plays. The search by name is
//! `search.start` with `what: "radio"` and `search.status` (widget_ops.rs), answered by the
//! radio's directory thread through the core: the screen's thread only keeps the answer
//! ([`Searches`]), so a request never waits for the network.
//!
//! | `op` | parameters | answer |
//! |---|---|---|
//! | `search.start` | `what: "radio"`, `q` (1-40 characters) | `{id}`; `search_busy` (another one still waits), `search_wait` |
//! | `search.status` | `id` | `{status:"waiting"\|"done"\|"failed", hits:[{ref,name,detail}], why}`: `why` `offline`, `busy`, `bad_query`, `bad_answer` |
//! | `radio.add` | `search`+`ref` (a hit), or `url` (http/https, at most [`MAX_ADDRESS`]) and `name` (optional, at most [`MAX_NAME`]) | as `widgets.get` with `added: ref`; `list_full`, `exists`, `invalid`, `bad_address` |
//! | `radio.remove` | `ref` (a favourite) | as `widgets.get`, `undo: true` |
//! | `radio.move` | `ref`, `to` | as `widgets.get` |
//! | `radio.play` | `search`+`ref` (a hit), or `ref` (a favourite, the station on), or `url` (+ `name`) | `{radio}`: plays on the device, never in the browser; `slow_down` (one a second) |
//! | `radio.news` | — | `{radio}`: the newest news bulletin plays on the device; `no_news_source`, `slow_down` |
//! | `radio.news_set` | `source` (a `key` of `radio.news.list`) or `url` (a podcast feed, http/https) | `{radio}`; `invalid`, `bad_address` |
//! | `radio.stop` | — | `{radio}` |
//! | `radio.status` | — | `{radio}` (asked every few seconds while the editor is open) |
//!
//! With `[radio] enabled = false` every op here (and `search.start` with `what: "radio"`) is
//! refused at once with `radio_off`, and `radio.enabled` is false.
//!
//! `radio` (also in every answer "as `widgets.get`") is `{enabled, status,
//! favourites:[{ref,name,detail}], limits, news:{source,on,list:[{key,name,detail,on}]}, refused}` (`refused`: what the radio refused a
//! moment ago, `list_full`, `bad_address`, `not_saved` or `no_news`: the answers come before the radio
//! has done a change, and the favourites are then as really saved); `status` null when the radio is off, else `{ref, name, state, aside, line}` in the
//! screen's words (ui/radio_view.rs). A station's `ref` is its key (Radio Browser's uuid, or its
//! address when typed by hand): the panel sends refs, never a station's name or address, except
//! for an address typed by hand, which the body checks here.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::protocol::PanelHost;
use super::widget_ops::{Caller, Removed, SearchBook};
use crate::feeds::What;
use crate::radio::{self, Command, DirError, MAX_FAVOURITES, MAX_NAME, Station, Status, news};
use crate::ui::radio_view;

/// The ops of this file.
pub const OPS: &[&str] = &[
    "radio.add",
    "radio.remove",
    "radio.move",
    "radio.play",
    "radio.news",
    "radio.news_set",
    "radio.stop",
    "radio.status",
];

/// The longest address typed by hand.
pub const MAX_ADDRESS: usize = 512;
/// The stations a search by name brings.
pub const HITS: usize = 8;
/// A search with no answer after this long has failed (the radio off, a directory stuck).
pub const SEARCH_FOR: Duration = Duration::from_secs(25);
/// A search's stations are kept this long (the panel adds or plays one meanwhile).
pub const KEPT: Duration = crate::feeds::SEARCH_KEPT;
/// Searches kept at most.
const MAX_KEPT: usize = 16;
/// Per device: a station played from the panel at most this often.
pub const PLAY_EVERY: Duration = Duration::from_secs(1);
/// The panel's searches are numbered from here (the screen's Stations page counts from 1:
/// an answer is never taken for the other's).
pub const FIRST_REQUEST: u64 = 1 << 48;

/// A search of the directory from the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Search {
    Waiting,
    Done(Vec<Station>),
    Failed(DirError),
    Unknown,
}

/// The panel's searches by name, as the screen's thread keeps them: started with a request
/// number, answered when the radio's list comes, given up after [`SEARCH_FOR`].
#[derive(Debug, Default)]
pub struct Searches {
    last: u64,
    /// id → (request, when, what came).
    kept: Vec<(String, u64, Instant, Option<Answer>)>,
}

/// What the directory answered a search.
type Answer = Result<Vec<Station>, DirError>;

impl Searches {
    /// A new search `id`: its request number for `Command::Search`; None while another one
    /// still waits (one at a time for everyone, as the markets' searches).
    pub fn start(&mut self, id: &str, now: Instant) -> Option<u64> {
        self.kept
            .retain(|(_, _, at, _)| now.duration_since(*at) < KEPT);
        if self
            .kept
            .iter()
            .any(|(_, _, at, r)| r.is_none() && now.duration_since(*at) < SEARCH_FOR)
        {
            return None;
        }
        if self.kept.len() >= MAX_KEPT {
            self.kept.remove(0);
        }
        self.last += 1;
        let request = FIRST_REQUEST + self.last;
        self.kept.push((id.to_string(), request, now, None));
        Some(request)
    }

    /// A list came: true when it answers one of these searches.
    pub fn answer(&mut self, request: u64, result: &Result<Vec<Station>, DirError>) -> bool {
        match self
            .kept
            .iter_mut()
            .find(|(_, r, _, got)| *r == request && got.is_none())
        {
            Some(s) => {
                s.3 = Some(result.clone());
                true
            }
            None => false,
        }
    }

    pub fn state(&self, id: &str, now: Instant) -> Search {
        match self.kept.iter().find(|(i, _, _, _)| i == id) {
            None => Search::Unknown,
            Some((_, _, at, _)) if now.duration_since(*at) >= KEPT => Search::Unknown,
            Some((_, _, _, Some(Ok(v)))) => Search::Done(v.clone()),
            Some((_, _, _, Some(Err(e)))) => Search::Failed(e.clone()),
            Some((_, _, at, None)) if now.duration_since(*at) >= SEARCH_FOR => {
                Search::Failed(DirError::Unreachable("no answer".into()))
            }
            Some(_) => Search::Waiting,
        }
    }

    /// Whether a request number is one of the panel's (not the screen's).
    pub fn is_panels(request: u64) -> bool {
        request > FIRST_REQUEST
    }
}

fn err(code: &str) -> Value {
    json!({"ok": false, "error": code})
}

fn str_of<'a>(req: &'a Value, k: &str) -> &'a str {
    req.get(k).and_then(Value::as_str).unwrap_or("")
}

/// The words of a failed search, for the panel.
pub fn why(e: &DirError) -> &'static str {
    match e {
        DirError::BadQuery => "bad_query",
        DirError::Unreachable(_) => "offline",
        DirError::BadAnswer => "bad_answer",
        DirError::Busy => "busy",
    }
}

/// A search's station as the panel lists it: "Jazz, lounge · MP3 192 kbps".
pub fn hit_json(st: &Station, t: &dyn Fn(&str) -> String) -> Value {
    json!({"ref": st.key(), "name": st.name, "detail": radio_view::detail_line(st, t)})
}

/// An address typed by hand: trimmed, http or https, at most [`MAX_ADDRESS`], one word.
pub fn clean_address(url: &str) -> Option<String> {
    let u = url.trim();
    (u.chars().count() <= MAX_ADDRESS && radio::playlist::http_url(u)).then(|| u.to_string())
}

/// A station from an address typed by hand and its name (optional: none, the host's).
/// Err: the error code.
pub fn by_hand(url: &str, name: &str) -> Result<Station, &'static str> {
    if url.chars().count() > MAX_ADDRESS + 8 || name.chars().count() > MAX_NAME + 8 {
        return Err("invalid");
    }
    let Some(url) = clean_address(url) else {
        return Err("bad_address");
    };
    let mut st = Station::from_url(&url).ok_or("bad_address")?;
    let name = crate::feeds::clean_text(name, MAX_NAME);
    if !name.is_empty() {
        st.name = name;
    }
    st.cleaned().ok_or("bad_address")
}

fn status_json(s: &Status, t: &dyn Fn(&str) -> String) -> Value {
    json!({"ref": s.station.key(), "name": s.station.name, "state": radio_view::state_key(s),
           "aside": radio_view::aside(s, t), "line": radio_view::subtitle(s, t)})
}

/// `radio` of the answers: what plays, the favourites, the limits.
pub fn radio_json(host: &dyn PanelHost, lang: &str) -> Value {
    let word = host.words(lang);
    let t = |k: &str| word(k);
    let favourites: Vec<Value> = host
        .radio_favourites()
        .iter()
        .map(|s| json!({"ref": s.key(), "name": s.name, "detail": radio_view::genre_text(s, &t)}))
        .collect();
    let source = host.news_source();
    let rows: Vec<Value> = radio_view::news_rows(source.as_ref(), lang, &t)
        .into_iter()
        .map(|r| json!({"key": r.key, "name": r.name, "detail": r.detail, "on": r.on}))
        .collect();
    let on = host.radio_status().is_some_and(|s| s.news);
    json!({"enabled": host.radio_enabled(),
           "news": {"source": source.map(|s| s.name), "on": on, "list": rows},
           "status": host.radio_status().map(|s| status_json(&s, &t)), "favourites": favourites,
           "limits": {"favourites": MAX_FAVOURITES, "url": MAX_ADDRESS, "name": MAX_NAME},
           "refused": host.radio_refused()})
}

/// The station hit `key` of this device's radio search `search`.
fn hit(
    host: &dyn PanelHost,
    book: &SearchBook,
    me: &str,
    search: &str,
    key: &str,
    now: Instant,
) -> Option<Station> {
    if !book.owned(search, me, Some(What::Radio), now) {
        return None;
    }
    match host.radio_search_state(search) {
        Search::Done(v) => v.into_iter().find(|s| s.key() == key),
        _ => None,
    }
}

/// One of this file's requests → its answer.
pub fn handle(
    host: &dyn PanelHost,
    book: &mut SearchBook,
    who: &Caller,
    op: &str,
    req: &Value,
) -> Value {
    let (me, lang, t) = (who.me, who.lang, who.now.mono);
    if !host.radio_enabled() {
        return err("radio_off");
    }
    let favourites = host.radio_favourites();
    let position = |key: &str| favourites.iter().position(|s| s.key() == key);
    let state = |extra: Value| {
        let mut a = super::widget_ops::state(host, lang);
        if let Value::Object(m) = extra {
            for (k, v) in m {
                a[k] = v;
            }
        }
        a
    };
    let search = str_of(req, "search");
    let key = str_of(req, "ref");
    match op {
        "radio.status" => json!({"ok": true, "radio": radio_json(host, lang)}),
        "radio.add" => {
            let st = if search.is_empty() {
                match by_hand(str_of(req, "url"), str_of(req, "name")) {
                    Ok(st) => st,
                    Err(e) => return err(e),
                }
            } else {
                match hit(host, book, me, search, key, t) {
                    Some(st) => st,
                    None => return err("invalid"),
                }
            };
            if position(st.key()).is_some() {
                return err("exists");
            }
            if favourites.len() >= MAX_FAVOURITES {
                return err("list_full");
            }
            log::info!(event = "panel_radio", action = "add", station = st.name.as_str(),
                       url = radio::playlist::for_log(&st.url).as_str();
                       "radio: {} added from the browser", st.name);
            let added = st.key().to_string();
            host.radio_do(Command::AddFavourite(st));
            state(json!({"added": added}))
        }
        "radio.remove" => {
            let Some(i) = position(key) else {
                return err("invalid");
            };
            let st = favourites[i].clone();
            log::info!(event = "panel_radio", action = "remove", station = st.name.as_str();
                       "radio: {} removed from the browser", st.name);
            book.remember(me, Removed::Station(st), i, t);
            host.radio_do(Command::RemoveFavourite(key.to_string()));
            state(json!({"undo": true}))
        }
        "radio.move" => {
            let Some(_) = position(key) else {
                return err("invalid");
            };
            match req.get("to").and_then(Value::as_u64) {
                Some(to) if (to as usize) < favourites.len() => {
                    host.radio_do(Command::MoveFavourite {
                        key: key.to_string(),
                        to: to as usize,
                    });
                    state(json!({}))
                }
                _ => err("invalid"),
            }
        }
        "radio.play" => {
            let st = if !search.is_empty() {
                hit(host, book, me, search, key, t).ok_or("invalid")
            } else if !key.is_empty() {
                favourites
                    .iter()
                    .cloned()
                    // The news' bulletin is no station.
                    .chain(host.radio_status().filter(|s| !s.news).map(|s| s.station))
                    .find(|s| s.key() == key)
                    .ok_or("invalid")
            } else {
                by_hand(str_of(req, "url"), str_of(req, "name"))
            };
            let st = match st {
                Ok(st) => st,
                Err(e) => return err(e),
            };
            if let Err(e) = book.allow_play(me, t) {
                return err(e);
            }
            log::info!(event = "panel_radio", action = "play", station = st.name.as_str(),
                       url = radio::playlist::for_log(&st.url).as_str();
                       "radio: {} played from the browser", st.name);
            host.radio_do(Command::PlayStation(st));
            json!({"ok": true, "radio": radio_json(host, lang)})
        }
        "radio.news" => {
            let Some(source) = host.news_source() else {
                return err("no_news_source");
            };
            if let Err(e) = book.allow_play(me, t) {
                return err(e);
            }
            log::info!(event = "panel_radio", action = "news", source = source.name.as_str();
                       "radio: the news asked from the browser");
            host.radio_do(Command::News);
            json!({"ok": true, "radio": radio_json(host, lang)})
        }
        "radio.news_set" => {
            let (key, url) = (str_of(req, "source"), str_of(req, "url"));
            let source = if key.is_empty() {
                match clean_address(url) {
                    Some(u) => news::Source::by_hand(&u, ""),
                    None => return err("bad_address"),
                }
            } else {
                // One of the list's: a built-in, or the address in use.
                news::Source::of(key, "")
                    .filter(news::Source::is_built_in)
                    .or_else(|| host.news_source().filter(|s| s.key == key))
            };
            let Some(source) = source else {
                return err("invalid");
            };
            log::info!(event = "panel_radio", action = "news_set", source = source.name.as_str(),
                       url = radio::playlist::for_log(&source.url).as_str();
                       "radio: the news from {}, chosen in the browser", source.name);
            host.radio_do(Command::NewsSource(source));
            json!({"ok": true, "radio": radio_json(host, lang)})
        }
        "radio.stop" => {
            log::info!(event = "panel_radio", action = "stop"; "radio: stopped from the browser");
            host.radio_do(Command::Stop);
            json!({"ok": true, "radio": radio_json(host, lang)})
        }
        _ => err("unknown_op"),
    }
}

/// The favourites after a command, as the radio will save them (the screen shows them at
/// once; the radio's own `Favourites` event follows with the same list).
pub fn favourites_after(list: &[Station], c: &Command) -> Option<Vec<Station>> {
    match c {
        Command::AddFavourite(st) => radio::add_favourite(list, st.clone()).ok(),
        Command::RemoveFavourite(k) => Some(radio::remove_favourite(list, k)),
        Command::MoveFavourite { key, to } => Some(radio::move_favourite(list, key, *to)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(n: u32) -> Station {
        Station {
            uuid: format!("0a1b2c3d-0000-4000-8000-{n:012}"),
            name: format!("Station {n}"),
            url: format!("https://radio.example/{n}"),
            codec: "MP3".into(),
            bitrate: 128,
            tags: vec!["jazz".into()],
            country: String::new(),
        }
    }

    #[test]
    fn addresses_by_hand() {
        let s = by_hand("  https://radio.example/live.mp3 ", "").unwrap();
        assert_eq!(s.url, "https://radio.example/live.mp3");
        assert_eq!(s.name, "radio.example");
        assert_eq!(s.uuid, "");
        assert_eq!(s.key(), s.url);
        let s = by_hand("http://radio.example:8000/x", " My\u{202e} station\n").unwrap();
        assert_eq!(s.name, "My station");
        for bad in [
            "",
            "radio.example/x",
            "ftp://radio.example/x",
            "file:///etc/passwd",
            "https://",
            "https://radio.example/a b",
            "javascript:alert(1)",
            "gopher://radio.example",
        ] {
            assert_eq!(by_hand(bad, ""), Err("bad_address"), "{bad}");
        }
        let long = format!("https://radio.example/{}", "a".repeat(MAX_ADDRESS));
        assert_eq!(by_hand(&long, ""), Err("invalid"));
        let edge = format!("https://radio.example/{}", "a".repeat(MAX_ADDRESS - 22));
        assert!(by_hand(&edge, "").is_ok());
        let over = format!("https://radio.example/{}", "a".repeat(MAX_ADDRESS - 21));
        assert_eq!(by_hand(&over, ""), Err("bad_address"));
        assert_eq!(
            by_hand("https://radio.example/x", &"n".repeat(MAX_NAME + 9)),
            Err("invalid")
        );
        let cut = by_hand("https://radio.example/x", &"n".repeat(MAX_NAME + 3)).unwrap();
        assert_eq!(cut.name.chars().count(), MAX_NAME);
    }

    #[test]
    fn searches_wait_answer_and_give_up() {
        let mut s = Searches::default();
        let t0 = Instant::now();
        let r1 = s.start("a", t0).unwrap();
        assert!(Searches::is_panels(r1));
        assert!(!Searches::is_panels(1), "the screen's own lists");
        assert_eq!(s.start("b", t0), None, "one at a time");
        assert_eq!(s.state("a", t0), Search::Waiting);
        assert!(!s.answer(r1 + 1, &Ok(vec![])));
        assert!(s.answer(r1, &Ok(vec![st(1)])));
        assert!(!s.answer(r1, &Ok(vec![])), "answered once");
        assert_eq!(s.state("a", t0), Search::Done(vec![st(1)]));
        let r2 = s.start("b", t0).unwrap();
        assert_ne!(r1, r2);
        assert!(s.answer(r2, &Err(DirError::Busy)));
        assert_eq!(s.state("b", t0), Search::Failed(DirError::Busy));
        // No answer at all (the radio off): failed after SEARCH_FOR, and the next may start.
        s.start("c", t0).unwrap();
        assert_eq!(s.start("d", t0 + SEARCH_FOR / 2), None);
        let late = t0 + SEARCH_FOR;
        assert!(matches!(
            s.state("c", late),
            Search::Failed(DirError::Unreachable(_))
        ));
        assert!(s.start("d", late).is_some());
        assert_eq!(s.state("a", t0 + KEPT), Search::Unknown);
        assert_eq!(s.state("zz", t0), Search::Unknown);
        // Never more than a few kept.
        let mut t = late;
        for i in 0..40 {
            t += SEARCH_FOR;
            let r = s.start(&format!("x{i}"), t).unwrap();
            s.answer(r, &Ok(vec![]));
        }
        assert!(s.kept.len() <= MAX_KEPT);
    }

    #[test]
    fn the_favourites_as_the_radio_will_save_them() {
        let l = vec![st(1), st(2), st(3)];
        let k = |v: &[Station]| v.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
        let moved = favourites_after(
            &l,
            &Command::MoveFavourite {
                key: st(3).key().into(),
                to: 0,
            },
        )
        .unwrap();
        assert_eq!(k(&moved), ["Station 3", "Station 1", "Station 2"]);
        let gone = favourites_after(&l, &Command::RemoveFavourite(st(2).key().into())).unwrap();
        assert_eq!(k(&gone), ["Station 1", "Station 3"]);
        let more = favourites_after(&l, &Command::AddFavourite(st(4))).unwrap();
        assert_eq!(more.len(), 4);
        assert!(favourites_after(&l, &Command::Stop).is_none());
        let full: Vec<Station> = (0..MAX_FAVOURITES as u32).map(st).collect();
        assert!(favourites_after(&full, &Command::AddFavourite(st(99))).is_none());
    }
}
