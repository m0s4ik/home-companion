// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The brain's radio tool on the body's side: the brain sends a `radio` event (play a station
//! by name, play the last one, the news, stop, what is on) on a subscription of its own
//! (`{"cmd":"subscribe","only":["radio"]}`, crates/brain/src/control.rs), the body does it and
//! answers with `radio.result` (the results' shapes: crates/brain/src/radio.rs). A name is
//! looked for among the favourites first ([`match_favourite`]), then in the directory (the most
//! voted playable station whose name has the words, played but not added to the favourites).
//! Commands go to the core like the screen's (one music at a time stays the core's).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Command, PlayState, Query, Radio, Refusal, Station};

/// The directory's answer is waited for this long; later, nothing plays (the brain gives up
/// after 13 s: crates/brain/src/radio.rs).
pub const SEARCH_WAIT: Duration = Duration::from_secs(8);
/// After a station is asked to play, how long to wait for it to sound (or fail).
pub const START_WAIT: Duration = Duration::from_secs(3);
/// The news: past the time they have to sound, so that the answer is always whether they do.
/// The brain waits 18 s (crates/brain/src/radio.rs).
const NEWS_WAIT: Duration = Duration::from_secs(super::NEWS_LIMIT.as_secs() + 1);
/// Stations asked of the directory for a name.
const SEARCH_LIMIT: usize = 10;

/// What the brain asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    Play(Option<String>),
    /// The newest bulletin of the news' source.
    News,
    Stop,
    Status,
    /// The music off after so many minutes; 0: it stays on.
    Timer(u32),
}

/// A `radio` event: its id and what it asks (None: not one, or malformed).
pub fn parse(v: &Value) -> Option<(i64, Ask)> {
    if v.get("event").and_then(Value::as_str) != Some("radio") {
        return None;
    }
    let id = v.get("id").and_then(Value::as_i64)?;
    let name = v
        .get("name")
        .and_then(Value::as_str)
        .map(|n| crate::feeds::clean_text(n, 100))
        .filter(|n| !n.is_empty());
    let ask = match v.get("action").and_then(Value::as_str)? {
        "play" => Ask::Play(name),
        "news" => Ask::News,
        "stop" => Ask::Stop,
        "status" => Ask::Status,
        "timer" => {
            let m = v.get("minutes").and_then(Value::as_u64)?;
            Ask::Timer(m.min(crate::core::MAX_MUSIC_TIMER as u64) as u32)
        }
        _ => return None,
    };
    Some((id, ask))
}

/// The answer to the brain.
pub fn result_request(id: i64, result: Value) -> Value {
    json!({"cmd": "radio.result", "id": id, "result": result})
}

// ---- names, pure ---------------------------------------------------------------------------

/// A name's words for matching: lower case, accents and punctuation gone, and a leading or
/// trailing "radio" (or "the") left out ("Radio Example" and "Example Radio" are "example");
/// a name of only such words keeps them.
pub fn name_words(s: &str) -> Vec<String> {
    let mut all = Vec::new();
    for w in reflex::text::words(s) {
        // "Radio24", as speech-to-text may write it.
        match w.strip_prefix("radio") {
            Some(n) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => {
                all.extend(["radio".to_string(), n.to_string()]);
            }
            _ => all.push(w),
        }
    }
    let filler = |w: &str| matches!(w, "radio" | "the");
    let mut w: &[String] = &all;
    while w.first().is_some_and(|x| filler(x)) {
        w = &w[1..];
    }
    while w.last().is_some_and(|x| filler(x)) {
        w = &w[..w.len() - 1];
    }
    if w.is_empty() { all } else { w.to_vec() }
}

/// Words in many stations' names that say nothing of which one ("Radio FM" names no station
/// in "Jazz FM").
const GENERIC: [&str; 8] = [
    "radio", "fm", "am", "the", "web", "live", "online", "station",
];

/// How well a station's name answers what was asked (lower is better; None: not at all):
/// the same words (0), the same letters without spaces ("dee jay" = "deejay", 1), a name that
/// begins so ("radio 24" for "Radio 24 News", "lo-fi" for "Lofi Example", 2), every word asked
/// somewhere in the name ("24" in "Jazz 24", 3), every word of the name in what was asked
/// ("example fm tonight" for "Example FM", 3; the longer name first among those; only for a
/// name with a word of its own, not one of [`GENERIC`] only).
fn rank(asked: &[String], name: &[String]) -> Option<u16> {
    if asked.is_empty() || name.is_empty() {
        return None;
    }
    if asked == name {
        Some(0)
    } else if asked.concat() == name.concat() {
        Some(1)
    } else if (1..name.len()).any(|n| name[..n].concat() == asked.concat()) {
        Some(2)
    } else if asked.iter().all(|w| name.contains(w)) {
        Some(3)
    } else if name.iter().all(|w| asked.contains(w))
        && name.iter().any(|w| !GENERIC.contains(&w.as_str()))
    {
        Some(300 + 99 - name.len().min(99) as u16)
    } else {
        None
    }
}

/// The favourite a spoken name means: the best [`rank`], ties to the favourites' order.
pub fn match_favourite<'a>(favourites: &'a [Station], name: &str) -> Option<&'a Station> {
    best_match(favourites, name, true)
}

/// The best [`rank`], ties to the list's order; `begins`: a name that begins with what was asked
/// comes before one that has it somewhere.
fn best_match<'a>(list: &'a [Station], name: &str, begins: bool) -> Option<&'a Station> {
    let asked = name_words(name);
    let mut best: Option<(u16, &Station)> = None;
    for s in list {
        if let Some(r) =
            rank(&asked, &name_words(&s.name)).map(|r| if r == 2 && !begins { 3 } else { r })
            && best.is_none_or(|(b, _)| r < b)
        {
            best = Some((r, s));
        }
    }
    best.map(|(_, s)| s)
}

/// The station to play from the directory's answer (most voted first): the best match of the
/// name, ties to the directory's order ("radio 1": the most voted that has it, wherever in its
/// name); a list without any match: the first one (the directory
/// found it by the name already).
pub fn pick_found<'a>(found: &'a [Station], name: &str) -> Option<&'a Station> {
    best_match(found, name, false).or_else(|| found.first())
}

// ---- doing it ------------------------------------------------------------------------------

fn state_name(s: &PlayState) -> &'static str {
    match s {
        PlayState::Playing => "playing",
        PlayState::Connecting { .. } => "connecting",
        PlayState::Paused => "paused",
        PlayState::Failed(_) => "failed",
    }
}

/// What the radio has now (`status`).
pub fn status_result(radio: &Radio) -> Value {
    let favourites: Vec<String> = radio.favourites().into_iter().map(|s| s.name).collect();
    match radio.status() {
        Some(s) => json!({"state": state_name(&s.state), "station": s.station.name,
                          "artist": s.artist, "title": s.title, "favourites": favourites}),
        None => json!({"state": "off", "station": "", "artist": "", "title": "",
                       "favourites": favourites}),
    }
}

/// Waits for `station` to sound (or fail) after it was asked to play. `asked_at` is the
/// radio's [`Radio::changes`] before the command went to the core: a failure older than that
/// (the same station failed an hour ago) is not this start's.
fn started(radio: &Radio, station: &Station, from: &str, wait: Duration, asked_at: u64) -> Value {
    let until = Instant::now() + wait;
    loop {
        // Read together: a start between two reads would make the old failure look new.
        let (s, changes) = radio.status_and_changes();
        let s = s.filter(|s| s.station.key() == station.key());
        let fresh = changes > asked_at;
        match s.as_ref().map(|s| &s.state) {
            Some(PlayState::Playing) if fresh => break,
            Some(PlayState::Failed(f)) if fresh => {
                let reason = match f {
                    super::Failure::Unsupported(_) | super::Failure::NotAudio => "unsupported",
                    super::Failure::Network(_) | super::Failure::Http(_) => "network",
                    _ => "address",
                };
                return json!({"error": "failed", "station": station.name, "reason": reason});
            }
            _ if Instant::now() >= until => {
                return json!({"playing": station.name, "from": from, "state": "connecting",
                              "already": false});
            }
            _ => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    json!({"playing": station.name, "from": from, "state": "playing", "already": false})
}

/// The same for the news, which end on their own when they cannot be had.
fn news_started(radio: &Radio, wait: Duration, asked_at: u64, failures: u64) -> Value {
    let until = Instant::now() + wait;
    loop {
        if radio.news_failures() > failures {
            return json!({"error": match radio.news_refusal() {
                Some(Refusal::OldNews) => "no_recent_news",
                _ => "no_news",
            }});
        }
        let (s, changes) = radio.status_and_changes();
        let plays = s.filter(|s| s.news && s.state == PlayState::Playing && changes > asked_at);
        // By the name the feed gives itself, known by now.
        if let Some(s) = &plays {
            let mut v = json!({"playing": s.station.name, "from": "news", "state": "playing",
                               "already": false});
            if let Some(at) = s.from {
                let (day, time) = (
                    crate::usage::local_day(at),
                    crate::ui::screen::local_hm(at).0,
                );
                v["published"] = json!(format!("{day} {time}"));
            }
            return v;
        }
        if Instant::now() >= until {
            // Never "it is starting" of something that may not start: given up, and said.
            radio.give_up_news();
            return json!({"error": "no_news"});
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Does what the brain asked and returns the result (blocks for the directory and the start,
/// [`SEARCH_WAIT`] and [`START_WAIT`] at most, [`NEWS_WAIT`] for the news: run it on a thread of its own). `act` hands a
/// command to the core, `timer` the music's timer (false: nothing plays).
pub fn answer(
    radio: &Radio,
    ask: &Ask,
    act: &dyn Fn(Command),
    timer: &dyn Fn(Option<u32>) -> bool,
    waits: (Duration, Duration),
) -> Value {
    let (search_wait, start_wait) = waits;
    let (asked_at, failures) = (radio.changes(), radio.news_failures());
    // The news are no station: "play the radio" during them is not "already playing".
    let sounding = radio
        .status()
        .filter(|s| s.sounding() && !s.news)
        .map(|s| s.station);
    let already = |st: &Station| {
        json!({"playing": st.name, "from": "current", "state": "playing",
                                         "already": true})
    };
    match ask {
        Ask::Status => status_result(radio),
        Ask::Timer(m) => match timer((*m > 0).then_some(*m)) {
            true => json!({"timer_minutes": m}),
            false => json!({"error": "nothing_plays"}),
        },
        Ask::News => {
            if radio.news_source().is_none() {
                return json!({"error": "no_news_source"});
            }
            act(Command::News);
            news_started(radio, NEWS_WAIT, asked_at, failures)
        }
        Ask::Stop => {
            let on = radio.is_on();
            if on {
                act(Command::Stop);
            }
            json!({"stopped": on})
        }
        Ask::Play(None) => match (radio.resume_target(), sounding) {
            (None, _) => json!({"error": "no_station"}),
            (Some(_), Some(p)) => already(&p),
            (Some(t), None) => {
                act(Command::Resume);
                started(radio, &t, "favourites", start_wait, asked_at)
            }
        },
        Ask::Play(Some(name)) => {
            let favourites = radio.favourites();
            if let Some(f) = match_favourite(&favourites, name) {
                if sounding.as_ref().is_some_and(|p| p.key() == f.key()) {
                    return already(f);
                }
                act(Command::PlayStation(f.clone()));
                return started(radio, f, "favourites", start_wait, asked_at);
            }
            let found = radio
                .lookup(Query::Name(name.clone()), SEARCH_LIMIT)
                .recv_timeout(search_wait);
            match found {
                Ok(Ok(list)) => match pick_found(&list, name) {
                    Some(st) => {
                        if sounding.as_ref().is_some_and(|p| p.key() == st.key()) {
                            return already(st);
                        }
                        act(Command::PlayStation(st.clone()));
                        started(radio, st, "directory", start_wait, asked_at)
                    }
                    None => json!({"error": "not_found"}),
                },
                Ok(Err(super::DirError::Busy)) => json!({"error": "busy"}),
                Ok(Err(super::DirError::BadQuery)) => json!({"error": "not_found"}),
                Ok(Err(_)) | Err(_) => json!({"error": "offline"}),
            }
        }
    }
}

/// The body's radio subscription to the brain, on threads of its own: every `radio` event is
/// answered on a short thread (a search takes a second or two), with `radio.result`.
pub fn start(
    radio: Radio,
    act: impl Fn(Command) + Send + Sync + 'static,
    timer: impl Fn(Option<u32>) -> bool + Send + Sync + 'static,
    path: PathBuf,
) {
    let act = std::sync::Arc::new((act, timer));
    let p = path.clone();
    crate::brain_link::subscribe_only(path, &["radio"], move |v| {
        let Some((id, ask)) = parse(&v) else { return };
        let (radio, act, p) = (radio.clone(), act.clone(), p.clone());
        let _ = std::thread::Builder::new()
            .name("radio-ask".into())
            .spawn(move || {
                log::info!(event = "radio_ask", id = id; "radio: the brain asks {ask:?}");
                let r = answer(&radio, &ask, &|c| act.0(c), &|m| act.1(m), (SEARCH_WAIT, START_WAIT));
                log::info!(event = "radio_ask_done", id = id; "radio: answered {r}");
                let req = result_request(id, r);
                if crate::brain_link::request_within(&p, &req, Duration::from_secs(2)).is_none() {
                    log::info!(event = "radio_ask_done", id = id; "radio: the brain did not take the answer");
                }
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(name: &str) -> Station {
        Station {
            uuid: String::new(),
            name: name.into(),
            url: format!("https://radio.example/{}", name.replace(' ', "-")),
            ..Station::default()
        }
    }

    #[test]
    fn names_match_forgivingly() {
        let favs = [
            st("Radio Example"),
            st("Jazz Example 24"),
            st("Città FM"),
            st("Dee Jay Example"),
            st("Example Jazz"),
        ];
        let m = |n: &str| match_favourite(&favs, n).map(|s| s.name.as_str());
        // Case, accents, punctuation.
        assert_eq!(m("radio example"), Some("Radio Example"));
        assert_eq!(m("RADIO EXAMPLE!"), Some("Radio Example"));
        assert_eq!(m("citta fm"), Some("Città FM"));
        assert_eq!(m("Città F.M."), Some("Città FM"), "the same letters");
        // "radio" before or after the name.
        assert_eq!(m("example"), Some("Radio Example"));
        assert_eq!(m("Example Radio"), Some("Radio Example"));
        assert_eq!(m("radio città fm"), Some("Città FM"));
        // The same letters without spaces.
        assert_eq!(m("deejay example"), Some("Dee Jay Example"));
        // Some words of the name; ties to the favourites' order ("jazz" is in two).
        assert_eq!(m("jazz"), Some("Jazz Example 24"));
        assert_eq!(
            m("example jazz"),
            Some("Example Jazz"),
            "the exact one wins"
        );
        // More words than the name.
        assert_eq!(m("jazz example 24 please"), Some("Jazz Example 24"));
        assert_eq!(m("rock"), None);
        assert_eq!(m(""), None);
        assert_eq!(match_favourite(&[], "jazz"), None);
        // The one that begins with what was said, not the first that has it somewhere.
        let numbers = [st("Lofi 24/7"), st("Radio 24 News"), st("Example 24")];
        let n = |n: &str| match_favourite(&numbers, n).map(|s| s.name.as_str());
        assert_eq!(n("Radio 24"), Some("Radio 24 News"));
        assert_eq!(n("Radio24"), Some("Radio 24 News"));
        assert_eq!(n("lo-fi"), Some("Lofi 24/7"));
        assert_eq!(n("7"), Some("Lofi 24/7"));
        assert_eq!(n("lo"), None, "not half a word");
        // A name of generic words only does not take a request that names others (m11).
        let generic = [st("Radio FM"), st("Example FM")];
        let g = |n: &str| match_favourite(&generic, n).map(|s| s.name.as_str());
        assert_eq!(g("Jazz FM"), None, "the directory is asked");
        assert_eq!(g("radio fm"), Some("Radio FM"));
        assert_eq!(g("fm"), Some("Radio FM"));
        assert_eq!(g("example fm tonight"), Some("Example FM"));
        // "radio" alone keeps its word: only a station named so.
        assert_eq!(name_words("Radio"), ["radio"]);
        assert_eq!(name_words("The Radio"), ["the", "radio"]);
        assert_eq!(name_words(" Radio  Radio Example "), ["example"]);
    }

    #[test]
    fn the_found_station_is_the_best_match_or_the_most_voted() {
        let found = [st("Example Rock"), st("Jazz Example"), st("Jazz")];
        assert_eq!(pick_found(&found, "jazz").unwrap().name, "Jazz");
        assert_eq!(pick_found(&found, "rock").unwrap().name, "Example Rock");
        assert_eq!(
            pick_found(&found, "something else").unwrap().name,
            "Example Rock"
        );
        assert_eq!(pick_found(&[], "jazz"), None);
        let voted = [st("Example Radio 1"), st("Radio 1 Rock")];
        assert_eq!(
            pick_found(&voted, "radio 1").unwrap().name,
            "Example Radio 1"
        );
    }

    /// A radio with a fake curl: the directory answers a search for "jazz" with one Ogg
    /// station (and nothing for anything else), every stream is the Ogg tone; one favourite.
    fn radio_with(
        tag: &str,
        favourites: &[Station],
        search: &str,
    ) -> (Radio, audio::Audio, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("hc-radio-asks-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tone = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/radio/tone.ogg");
        let prog = dir.join("curl");
        std::fs::write(
            &prog,
            format!(
                "#!/bin/sh\ncase \"$*\" in\n*stations/search*) {search} ;;\n*json/*) printf '[]\\n200 ' ;;\n\
                 *) [ -e '{d}/fail' ] && {{ printf 'HTTP/1.1 404 Not Found\\r\\n\\r\\n'; exit 0; }}\n\
                 printf 'HTTP/1.1 200 OK\\r\\nContent-Type: audio/ogg\\r\\n\\r\\n'; cat '{t}' '{t}' '{t}'; exec sleep 30 ;;\nesac\n",
                t = tone.display(),
                d = dir.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&prog, std::fs::Permissions::from_mode(0o755)).unwrap();
        let prog = prog.to_str().unwrap().to_string();
        let settings = crate::settings::Settings::in_dir(&dir);
        settings.save_radio_favourites(favourites);
        let a = audio::Audio::start(
            &audio::AudioConfig {
                backend: audio::Backend::Null,
                realtime: false,
                ..Default::default()
            },
            Box::new(|_| {}),
        )
        .unwrap();
        let r = Radio::with_parts(
            &super::super::RadioCfg::default(),
            a.player(),
            Some(settings),
            super::super::player::Opts {
                program: prog.clone(),
                ..Default::default()
            },
            crate::feeds::http::Curl::with_program(&prog),
            |_| {},
        );
        (r, a, dir)
    }

    const JAZZ: &str = r#"case "$*" in *[Jj]azz*) printf '[{"stationuuid":"0a1b2c3d-0000-4000-8000-000000000024","name":"Jazz Example","url":"https://radio.example/jazz","url_resolved":"","codec":"OGG","bitrate":128,"tags":"jazz","countrycode":"IT","hls":0,"lastcheckok":1}]\n200 ' ;; *) printf '[]\n200 ' ;; esac"#;

    /// The brain's asks against a radio with a fake curl: a favourite by its name, the same
    /// again (no restart), a station from the directory (not kept), what is on, stop.
    #[test]
    fn the_brain_s_asks() {
        let fav = Station {
            name: "Radio Example FM".into(),
            url: "https://radio.example/fm".into(),
            codec: "OGG".into(),
            ..Station::default()
        };
        let (r, _audio, dir) = radio_with("asks", std::slice::from_ref(&fav), JAZZ);
        let rc = r.clone();
        let act = move |c| rc.command(c);
        let waits = (Duration::from_secs(5), Duration::from_secs(8));
        let ask = |a: Ask| answer(&r, &a, &act, &|m| m != Some(30), waits);
        // The music's timer is the core's: it says whether anything plays.
        assert_eq!(ask(Ask::Timer(60)), json!({"timer_minutes": 60}));
        assert_eq!(ask(Ask::Timer(0)), json!({"timer_minutes": 0}));
        assert_eq!(ask(Ask::Timer(30)), json!({"error": "nothing_plays"}));
        let st = ask(Ask::Status);
        assert_eq!(
            (st["state"].clone(), st["favourites"].clone()),
            (json!("off"), json!(["Radio Example FM"]))
        );
        assert_eq!(ask(Ask::Stop), json!({"stopped": false}));
        assert_eq!(
            ask(Ask::Play(Some("example fm".into()))),
            json!({"playing": "Radio Example FM", "from": "favourites", "state": "playing", "already": false})
        );
        assert_eq!(ask(Ask::Play(None))["already"], true);
        assert_eq!(
            ask(Ask::Play(Some("Example FM radio".into())))["already"],
            true
        );
        let st = ask(Ask::Status);
        assert_eq!(
            (st["state"].clone(), st["station"].clone()),
            (json!("playing"), json!("Radio Example FM"))
        );
        assert_eq!(
            ask(Ask::Play(Some("jazz".into()))),
            json!({"playing": "Jazz Example", "from": "directory", "state": "playing", "already": false})
        );
        assert_eq!(r.favourites().len(), 1, "not added to the favourites");
        assert_eq!(
            ask(Ask::Play(Some("rock example".into()))),
            json!({"error": "not_found"})
        );
        assert_eq!(ask(Ask::Stop), json!({"stopped": true}));
        assert!(!r.is_on());
        // Off: "play" with no name plays the last one heard.
        assert_eq!(ask(Ask::Play(None))["playing"], "Jazz Example");
        r.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The favourite failed a while ago (its status stays Failed); now it works: "play the
    /// radio" through the agent answers playing, not the old failure (m1 of the review).
    #[test]
    fn an_old_failure_is_not_this_start_s() {
        let fav = Station {
            name: "Radio Example FM".into(),
            url: "https://radio.example/fm".into(),
            codec: "OGG".into(),
            ..Station::default()
        };
        let (r, _audio, dir) = radio_with("stale", std::slice::from_ref(&fav), JAZZ);
        std::fs::write(dir.join("fail"), "").unwrap();
        r.command(Command::PlayStation(fav.clone()));
        let t0 = Instant::now();
        while !r
            .status()
            .is_some_and(|s| matches!(s.state, PlayState::Failed(_)))
        {
            assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", r.status());
            std::thread::sleep(Duration::from_millis(20));
        }
        std::fs::remove_file(dir.join("fail")).unwrap();
        // It never played: it is not the last one heard.
        let last = || crate::settings::Settings::in_dir(&dir).radio_last();
        assert_eq!(last(), None);
        // The command reaches the core later than the brain looks.
        let rc = r.clone();
        let act = move |c| {
            let rc = rc.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                rc.command(c)
            });
        };
        let waits = (Duration::from_secs(5), Duration::from_secs(5));
        for ask in [Ask::Play(None), Ask::Play(Some("example fm".into()))] {
            let a = answer(&r, &ask, &act, &|_| false, waits);
            assert_eq!(a["playing"], "Radio Example FM", "{ask:?}: {a}");
            // Written just after "playing" is told.
            let t0 = Instant::now();
            while last().is_none() && t0.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(last().as_ref(), Some(&fav));
            std::fs::write(dir.join("fail"), "").unwrap();
            r.command(Command::Stop);
            r.command(Command::PlayStation(fav.clone()));
            while !r
                .status()
                .is_some_and(|s| matches!(s.state, PlayState::Failed(_)))
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            std::fs::remove_file(dir.join("fail")).unwrap();
        }
        r.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// No station at all; a directory that does not answer in time: nothing plays, even later.
    #[test]
    fn nothing_to_play_and_a_slow_directory() {
        let (r, _audio, dir) = radio_with("slow", &[], "sleep 1; printf '[]\\n200 '");
        let rc = r.clone();
        let act = move |c| rc.command(c);
        let waits = (Duration::from_millis(200), Duration::from_secs(2));
        assert_eq!(
            answer(&r, &Ask::Play(None), &act, &|_| false, waits),
            json!({"error": "no_station"})
        );
        let (r2, _a2, dir2) = radio_with("slow2", &[], &format!("sleep 1; {JAZZ}"));
        let rc2 = r2.clone();
        let act2 = move |c| rc2.command(c);
        assert_eq!(
            answer(
                &r2,
                &Ask::Play(Some("jazz".into())),
                &act2,
                &|_| false,
                waits
            ),
            json!({"error": "offline"})
        );
        std::thread::sleep(Duration::from_millis(1500));
        assert!(!r2.is_on(), "a late answer plays nothing");
        r.shutdown();
        r2.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    /// The news asked by the agent: told when they play; no source, and news that do not come.
    #[test]
    fn the_brain_asks_the_news() {
        // The fake curl answers this address with its second script: the feed.
        let feed = r#"echo '<item><title>Nine</title><enclosure url="https://news.example/9.ogg"/></item>'"#;
        let source = super::super::news::Source::of("https://news.example/stations/search", "N");
        let waits = (Duration::from_secs(5), Duration::from_secs(5));
        let ask = |r: &Radio| {
            let rc = r.clone();
            answer(r, &Ask::News, &move |c| rc.command(c), &|_| false, waits)
        };
        let (r, _audio, dir) = radio_with("news", &[], feed);
        r.set_language("fr");
        assert_eq!(ask(&r), json!({"error": "no_news_source"}));
        r.command(Command::NewsSource(source.clone().unwrap()));
        assert_eq!(
            ask(&r),
            json!({"playing": "N", "from": "news", "state": "playing", "already": false})
        );
        assert!(r.news_on());
        let (r2, _a2, dir2) = radio_with("news-gone", &[], "exit 22");
        r2.command(Command::NewsSource(source.unwrap()));
        assert_eq!(ask(&r2), json!({"error": "no_news"}));
        assert!(!r2.is_on());
        // A feed that hangs: given up, never "it is starting".
        let (r3, _a3, dir3) = radio_with("news-slow", &[], "exec sleep 30");
        r3.command(Command::NewsSource(r2.news_source().unwrap()));
        r3.command(Command::News);
        assert_eq!(
            news_started(&r3, Duration::from_millis(200), 0, 0),
            json!({"error": "no_news"})
        );
        assert!(!r3.is_on());
        r3.shutdown();
        let _ = std::fs::remove_dir_all(&dir3);
        r.shutdown();
        r2.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[test]
    fn the_contract_s_events_and_requests() {
        let events: Vec<Value> = include_str!("../../../brain/contract/events.jsonl")
            .lines()
            .filter(|l| l.contains("\"radio\""))
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let asks: Vec<(i64, Ask)> = events.iter().map(|v| parse(v).unwrap()).collect();
        assert_eq!(
            asks,
            [
                (7, Ask::Play(Some("Jazz Example".into()))),
                (8, Ask::Play(None)),
                (9, Ask::Stop),
                (10, Ask::Status),
                (21, Ask::Timer(45)),
                (46, Ask::News),
            ]
        );
        assert_eq!(
            parse(&json!({"event": "radio", "id": 1, "action": "record"})),
            None
        );
        assert_eq!(
            parse(&json!({"event": "timer", "id": 1, "action": "stop"})),
            None
        );
        let req: Vec<Value> = include_str!("../../../brain/contract/requests.jsonl")
            .lines()
            .filter(|l| l.contains("radio.result"))
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(
            result_request(
                7,
                json!({"playing": "Jazz Example", "from": "favourites", "state": "playing",
                       "already": false})
            ),
            req[0]
        );
        assert_eq!(req.len(), 2);
    }
}
