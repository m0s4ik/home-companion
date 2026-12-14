// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Radio Browser (https://api.radio-browser.info), the open directory of stations, through
//! the widget's curl ([`crate::feeds::http`]): its servers are listed by
//! `all.api.radio-browser.info/json/servers`, taken in a random order, the next one tried when
//! one fails (as its documentation asks); a click (`/json/url/<uuid>`) is counted when a station
//! starts playing. Every list asks only for working stations (`hidebroken`) and keeps only what
//! this body plays: no HLS, MP3, AAC (LC), Ogg Vorbis and FLAC (crate::radio::player).
//!
//! What leaves the house: the search text, a country code or a genre, the uuid of a station that
//! starts playing; Radio Browser sees the device's address.

use super::Station;
use crate::feeds::http::{Fetch, Host, Outcome, Url};

/// The most stations a list holds.
pub const MAX_LIST: usize = 100;
/// The servers' list is asked again after this long.
const SERVERS_FOR: std::time::Duration = std::time::Duration::from_secs(6 * 3600);

/// A list to ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Query {
    /// Stations whose name contains the text (most voted first).
    Name(String),
    /// A country's stations, ISO 3166-1 alpha-2 ("IT"), most voted first.
    Country(String),
    /// A genre's stations ("jazz"), exactly that tag, most voted first.
    Tag(String),
    /// One station by its Radio Browser uuid.
    Uuid(String),
    /// The most voted stations of every country (where the device's country is not known).
    Top,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirError {
    /// The query itself is not acceptable (an empty text, a country code that is not one).
    BadQuery,
    /// No server answered (no network, all down): the last reason.
    Unreachable(String),
    /// A server answered something that is not a list of stations.
    BadAnswer,
    /// Another list is being fetched and more wait already: ask again later.
    Busy,
}

impl std::fmt::Display for DirError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DirError::BadQuery => write!(f, "not a valid query"),
            DirError::Unreachable(e) => write!(f, "directory unreachable: {e}"),
            DirError::BadAnswer => write!(f, "the directory's answer is not a list"),
            DirError::Busy => write!(f, "busy"),
        }
    }
}

/// A request's query string, name by value.
pub type Params = Vec<(&'static str, String)>;

/// The path and query of a list.
pub fn request(q: &Query, limit: usize) -> Result<(String, Params), DirError> {
    // More than asked: some are left out here (codecs, HLS).
    let limit = (limit.clamp(1, MAX_LIST) * 2).min(MAX_LIST * 2).to_string();
    let common = |mut v: Params| {
        v.extend([
            ("hidebroken", "true".to_string()),
            ("order", "votes".to_string()),
            ("reverse", "true".to_string()),
            ("limit", limit.clone()),
        ]);
        v
    };
    match q {
        Query::Name(text) => {
            let t = crate::feeds::clean_text(text, 200);
            if t.is_empty() || t.chars().count() > 100 {
                return Err(DirError::BadQuery);
            }
            Ok(("json/stations/search".into(), common(vec![("name", t)])))
        }
        Query::Country(cc) => {
            let cc = cc.trim().to_ascii_uppercase();
            if cc.len() != 2 || !cc.bytes().all(|b| b.is_ascii_uppercase()) {
                return Err(DirError::BadQuery);
            }
            Ok((
                "json/stations/search".into(),
                common(vec![("countrycode", cc)]),
            ))
        }
        Query::Tag(tag) => {
            let t = crate::feeds::clean_text(tag, 100).to_lowercase();
            if t.is_empty() || t.chars().count() > 60 {
                return Err(DirError::BadQuery);
            }
            Ok((
                "json/stations/search".into(),
                common(vec![("tag", t), ("tagExact", "true".into())]),
            ))
        }
        Query::Uuid(u) if valid_uuid(u) => Ok((
            "json/stations/byuuid".into(),
            vec![("uuids", u.to_ascii_lowercase())],
        )),
        Query::Uuid(_) => Err(DirError::BadQuery),
        Query::Top => Ok(("json/stations/search".into(), common(Vec::new()))),
    }
}

/// Radio Browser's station uuid: 8-4-4-4-12 hexadecimal digits.
pub fn valid_uuid(u: &str) -> bool {
    let parts: Vec<&str> = u.split('-').collect();
    parts.len() == 5
        && parts
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(p, n)| p.len() == n && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The codecs this body plays, as Radio Browser names them. AAC+ (HE-AAC) is out: the decoder
/// has no SBR and would play only its half-rate core; "OGG" may be Opus, which it cannot decode.
pub fn playable(codec: &str, url: &str) -> bool {
    match codec.trim().to_ascii_uppercase().as_str() {
        "MP3" | "AAC" | "FLAC" => true,
        "OGG" => !url.to_ascii_lowercase().contains("opus"),
        _ => false,
    }
}

/// A list of stations from Radio Browser's JSON: unplayable, broken, HLS and repeated ones left
/// out, names cleaned, at most `limit`.
pub fn parse_stations(json: &[u8], limit: usize) -> Result<Vec<Station>, DirError> {
    let v: serde_json::Value = serde_json::from_slice(json).map_err(|_| DirError::BadAnswer)?;
    let arr = v.as_array().ok_or(DirError::BadAnswer)?;
    let mut out: Vec<Station> = Vec::new();
    for s in arr {
        let str_of = |k: &str| s.get(k).and_then(|x| x.as_str()).unwrap_or("").trim();
        let num_of = |k: &str| s.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
        if num_of("hls") != 0 || s.get("lastcheckok").and_then(|x| x.as_u64()) == Some(0) {
            continue;
        }
        let url = match str_of("url_resolved") {
            "" => str_of("url"),
            u => u,
        };
        let codec = str_of("codec").to_ascii_uppercase();
        let st = Station {
            uuid: str_of("stationuuid").to_ascii_lowercase(),
            name: crate::feeds::clean_text(str_of("name"), super::MAX_NAME),
            url: url.to_string(),
            codec,
            bitrate: u32::try_from(num_of("bitrate")).unwrap_or(0),
            tags: tags_of(str_of("tags")),
            country: str_of("countrycode").to_ascii_uppercase(),
        };
        if !valid_uuid(&st.uuid) || !st.valid() || !playable(&st.codec, &st.url) {
            continue;
        }
        if out.iter().any(|o| o.uuid == st.uuid || o.url == st.url) {
            continue;
        }
        out.push(st);
        if out.len() >= limit.min(MAX_LIST) {
            break;
        }
    }
    Ok(out)
}

/// Radio Browser's tags ("jazz,smooth jazz, ,Jazz") → at most 8, lower case, no repeats.
pub fn tags_of(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in s.split(',') {
        let t = crate::feeds::clean_text(t, 100).to_lowercase();
        if !t.is_empty() && t.chars().count() <= 40 && !out.contains(&t) {
            out.push(t);
        }
        if out.len() == 8 {
            break;
        }
    }
    out
}

/// The genres: `/json/tags` sorted by station count → their names.
pub fn parse_tags(json: &[u8], limit: usize) -> Result<Vec<String>, DirError> {
    let v: serde_json::Value = serde_json::from_slice(json).map_err(|_| DirError::BadAnswer)?;
    let arr = v.as_array().ok_or(DirError::BadAnswer)?;
    let mut out: Vec<String> = Vec::new();
    for t in arr {
        let name = t.get("name").and_then(|n| n.as_str()).unwrap_or("");
        let name = crate::feeds::clean_text(name, 100).to_lowercase();
        if !name.is_empty() && name.chars().count() <= 40 && !out.contains(&name) {
            out.push(name);
        }
        if out.len() >= limit.min(MAX_LIST) {
            break;
        }
    }
    Ok(out)
}

/// `/json/servers` → the servers' names, checked ([`crate::feeds::http::radio_browser_server`]).
pub fn parse_servers(json: &[u8]) -> Vec<String> {
    let Ok(serde_json::Value::Array(arr)) = serde_json::from_slice::<serde_json::Value>(json)
    else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for s in arr {
        if let Some(n) = s.get("name").and_then(|n| n.as_str()) {
            let n = n.trim().to_ascii_lowercase();
            if crate::feeds::http::radio_browser_server(&n) && !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out
}

/// A cheap shuffle (the order only spreads the load): xorshift seeded by the clock.
fn shuffle<T>(v: &mut [T], mut seed: u64) {
    seed |= 1;
    for i in (1..v.len()).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        v.swap(i, (seed % (i as u64 + 1)) as usize);
    }
}

/// The client: one request at a time, from whatever thread owns it (never the screen's).
pub struct Directory<F: Fetch> {
    fetch: F,
    /// The servers in the order they are tried; the list's own name last.
    servers: Vec<String>,
    listed_at: Option<std::time::Instant>,
}

impl<F: Fetch> Directory<F> {
    pub fn new(fetch: F) -> Self {
        Directory {
            fetch,
            servers: Vec::new(),
            listed_at: None,
        }
    }

    /// The servers, listed again when old; on failure `all.api.radio-browser.info` alone (its
    /// DNS has every server).
    fn servers(&mut self) -> Vec<String> {
        let fresh = self.listed_at.is_some_and(|t| t.elapsed() < SERVERS_FOR);
        if !fresh || self.servers.is_empty() {
            let mut list = match self
                .fetch
                .get(&Url::new(Host::RadioBrowser, "json/servers", &[]))
            {
                Outcome::Ok(body) => parse_servers(&body),
                _ => Vec::new(),
            };
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_nanos() as u64);
            shuffle(&mut list, seed);
            if !list.is_empty() {
                self.listed_at = Some(std::time::Instant::now());
            }
            self.servers = list;
        }
        let mut s = self.servers.clone();
        s.push(Host::RadioBrowser.name().to_string());
        s
    }

    /// One GET on the first server that answers; a server that failed goes to the end.
    fn get(&mut self, path: &str, query: &[(&str, &str)]) -> Result<Vec<u8>, DirError> {
        let mut last = String::from("no server");
        for server in self.servers() {
            let Some(url) =
                Url::on_server(Host::RadioBrowser, &server, path, query).or_else(|| {
                    (server == Host::RadioBrowser.name())
                        .then(|| Url::new(Host::RadioBrowser, path, query))
                })
            else {
                continue;
            };
            match self.fetch.get(&url) {
                Outcome::Ok(body) => return Ok(body),
                Outcome::Http(s, _) if (400..500).contains(&s) && s != 429 => {
                    return Err(DirError::BadAnswer);
                }
                o => {
                    last = format!("{server}: {o:?}").chars().take(160).collect();
                    log::info!(event = "radio_directory", server = server.as_str(); "radio: {last}");
                    if let Some(i) = self.servers.iter().position(|s| *s == server) {
                        let s = self.servers.remove(i);
                        self.servers.push(s);
                    }
                }
            }
        }
        Err(DirError::Unreachable(last))
    }

    /// A list of stations.
    pub fn stations(&mut self, q: &Query, limit: usize) -> Result<Vec<Station>, DirError> {
        let (path, query) = request(q, limit)?;
        let query: Vec<(&str, &str)> = query.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let body = self.get(&path, &query)?;
        parse_stations(&body, limit)
    }

    /// The most used genres.
    pub fn tags(&mut self, limit: usize) -> Result<Vec<String>, DirError> {
        let limit_s = limit.clamp(1, MAX_LIST).to_string();
        let body = self.get(
            "json/tags",
            &[
                ("order", "stationcount"),
                ("reverse", "true"),
                ("hidebroken", "true"),
                ("limit", &limit_s),
            ],
        )?;
        parse_tags(&body, limit)
    }

    /// The click Radio Browser counts when a station starts playing (its popularity).
    pub fn click(&mut self, uuid: &str) -> Result<(), DirError> {
        if !valid_uuid(uuid) {
            return Err(DirError::BadQuery);
        }
        self.get(&format!("json/url/{}", uuid.to_ascii_lowercase()), &[])
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Invented stations, in Radio Browser's shape.
    const SAMPLE: &str = r#"[
      {"stationuuid":"0a1b2c3d-0000-4000-8000-000000000001","name":"  Example\u202e Jazz  ","url":"http://radio.example/jazz.pls","url_resolved":"https://radio.example/jazz","codec":"MP3","bitrate":128,"tags":"jazz,Smooth Jazz, ,jazz","countrycode":"it","hls":0,"lastcheckok":1,"votes":10},
      {"stationuuid":"0a1b2c3d-0000-4000-8000-000000000002","name":"Example HE","url_resolved":"https://radio.example/he","codec":"AAC+","bitrate":48,"tags":"","countrycode":"IT","hls":0,"lastcheckok":1},
      {"stationuuid":"0a1b2c3d-0000-4000-8000-000000000003","name":"Example HLS","url_resolved":"https://radio.example/a.m3u8","codec":"AAC","bitrate":0,"tags":"","countrycode":"IT","hls":1,"lastcheckok":1},
      {"stationuuid":"0a1b2c3d-0000-4000-8000-000000000004","name":"Example Opus","url_resolved":"https://radio.example/live_opus","codec":"OGG","bitrate":96,"tags":"","countrycode":"IT","hls":0,"lastcheckok":1},
      {"stationuuid":"0a1b2c3d-0000-4000-8000-000000000005","name":"Example Vorbis","url_resolved":"https://radio.example/live.ogg","codec":"OGG","bitrate":160,"tags":"rock","countrycode":"DE","hls":0,"lastcheckok":1},
      {"stationuuid":"0a1b2c3d-0000-4000-8000-000000000006","name":"Example Broken","url_resolved":"https://radio.example/b","codec":"MP3","bitrate":128,"tags":"","countrycode":"IT","hls":0,"lastcheckok":0},
      {"stationuuid":"0a1b2c3d-0000-4000-8000-000000000007","name":"Example File","url_resolved":"file:///etc/passwd","codec":"MP3","bitrate":128,"tags":"","countrycode":"IT","hls":0,"lastcheckok":1},
      {"stationuuid":"not-a-uuid","name":"Example Bad Id","url_resolved":"https://radio.example/c","codec":"MP3","hls":0},
      {"stationuuid":"0A1B2C3D-0000-4000-8000-000000000001","name":"Example Jazz again","url_resolved":"https://radio.example/jazz2","codec":"MP3","hls":0},
      {"stationuuid":"0a1b2c3d-0000-4000-8000-000000000008","name":"","url_resolved":"https://radio.example/d","codec":"MP3","hls":0},
      {"stationuuid":"0a1b2c3d-0000-4000-8000-000000000009","name":"Example AAC","url_resolved":"http://radio.example:8000/aac","codec":"aac","bitrate":"x","countrycode":"FR","hls":0},
      "not an object"
    ]"#;

    #[test]
    fn a_list_keeps_what_plays() {
        let l = parse_stations(SAMPLE.as_bytes(), 50).unwrap();
        let names: Vec<&str> = l.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Example Jazz", "Example Vorbis", "Example AAC"]);
        let j = &l[0];
        assert_eq!(j.uuid, "0a1b2c3d-0000-4000-8000-000000000001");
        assert_eq!(j.url, "https://radio.example/jazz", "the resolved address");
        assert_eq!((j.codec.as_str(), j.bitrate), ("MP3", 128));
        assert_eq!(j.tags, ["jazz", "smooth jazz"]);
        assert_eq!(j.country, "IT");
        assert_eq!(l[2].codec, "AAC");
        assert_eq!(l[2].bitrate, 0);
        assert_eq!(parse_stations(SAMPLE.as_bytes(), 1).unwrap().len(), 1);
        assert_eq!(parse_stations(b"{}", 5), Err(DirError::BadAnswer));
        assert_eq!(parse_stations(b"<html>", 5), Err(DirError::BadAnswer));
        assert_eq!(parse_stations(b"[]", 5), Ok(vec![]));
    }

    #[test]
    fn queries() {
        let (p, q) = request(&Query::Country(" it ".into()), 20).unwrap();
        assert_eq!(p, "json/stations/search");
        assert!(q.contains(&("countrycode", "IT".into())));
        assert!(q.contains(&("hidebroken", "true".into())));
        assert!(q.contains(&("order", "votes".into())));
        assert!(q.contains(&("limit", "40".into())));
        let (_, q) = request(&Query::Tag("Jazz".into()), 500).unwrap();
        assert!(q.contains(&("tag", "jazz".into())) && q.contains(&("tagExact", "true".into())));
        assert!(q.contains(&("limit", "200".into())));
        let (p, q) = request(
            &Query::Uuid("0A1B2C3D-0000-4000-8000-000000000001".into()),
            1,
        )
        .unwrap();
        assert_eq!(p, "json/stations/byuuid");
        let (p, top) = request(&Query::Top, 10).unwrap();
        assert_eq!(p, "json/stations/search");
        assert!(
            top.contains(&("order", "votes".into()))
                && top.contains(&("hidebroken", "true".into()))
        );
        assert!(
            !top.iter()
                .any(|(k, _)| *k == "countrycode" || *k == "tag" || *k == "name")
        );
        assert_eq!(
            q,
            [("uuids", "0a1b2c3d-0000-4000-8000-000000000001".to_string())]
        );
        for bad in [
            Query::Name("   ".into()),
            Query::Country("ITA".into()),
            Query::Country("1T".into()),
            Query::Tag("".into()),
            Query::Uuid("../../etc".into()),
        ] {
            assert_eq!(request(&bad, 10), Err(DirError::BadQuery), "{bad:?}");
        }
    }

    #[test]
    fn servers_and_tags() {
        let s = parse_servers(
            br#"[{"ip":"192.0.2.1","name":"de1.api.radio-browser.info"},{"ip":"2001:db8::1","name":"de1.api.radio-browser.info"},{"name":"evil.example"},{"name":"NL1.api.radio-browser.info"}]"#,
        );
        assert_eq!(
            s,
            ["de1.api.radio-browser.info", "nl1.api.radio-browser.info"]
        );
        assert!(parse_servers(b"garbage").is_empty());
        let t = parse_tags(
            br#"[{"name":"pop","stationcount":9},{"name":"Pop","stationcount":3},{"name":"","stationcount":2},{"name":"rock"}]"#,
            10,
        )
        .unwrap();
        assert_eq!(t, ["pop", "rock"]);
        let mut v: Vec<u32> = (0..20).collect();
        shuffle(&mut v, 42);
        let mut w = v.clone();
        w.sort();
        assert_eq!(w, (0..20).collect::<Vec<_>>(), "a permutation");
    }

    /// A fake network: answers by URL prefix, records what was asked.
    struct Fake {
        asked: Vec<String>,
        answer: Box<dyn Fn(&str) -> Outcome + Send>,
    }

    impl Fetch for Fake {
        fn get(&mut self, url: &Url) -> Outcome {
            self.asked.push(url.as_str().to_string());
            (self.answer)(url.as_str())
        }
    }

    #[test]
    fn the_next_server_when_one_fails() {
        let fake = Fake {
            asked: Vec::new(),
            answer: Box::new(|u| {
                if u.ends_with("/json/servers") {
                    Outcome::Ok(br#"[{"name":"de1.api.radio-browser.info"},{"name":"fi1.api.radio-browser.info"}]"#.to_vec())
                } else if u.starts_with("https://de1.") {
                    Outcome::Timeout
                } else if u.starts_with("https://fi1.") {
                    Outcome::Ok(SAMPLE.as_bytes().to_vec())
                } else {
                    Outcome::Failed("no".into())
                }
            }),
        };
        let mut d = Directory::new(fake);
        let l = d.stations(&Query::Name("example".into()), 10).unwrap();
        assert_eq!(l.len(), 3);
        // Again: the server that failed is tried last now.
        d.stations(&Query::Name("example".into()), 10).unwrap();
        let asked = &d.fetch.asked;
        assert_eq!(asked[0], "https://all.api.radio-browser.info/json/servers");
        let second: Vec<&String> = asked
            .iter()
            .skip_while(|u| !u.starts_with("https://fi1."))
            .skip(1)
            .collect();
        assert!(second[0].starts_with("https://fi1."), "{asked:?}");
        assert!(asked.iter().all(|u| !u.contains("evil")));
        assert!(d.click("0a1b2c3d-0000-4000-8000-000000000001").is_ok());
        assert!(
            d.fetch
                .asked
                .last()
                .unwrap()
                .ends_with("/json/url/0a1b2c3d-0000-4000-8000-000000000001")
        );
        assert_eq!(d.click("x/../y"), Err(DirError::BadQuery));
    }

    #[test]
    fn nothing_answers() {
        let fake = Fake {
            asked: Vec::new(),
            answer: Box::new(|_| Outcome::Failed("could not resolve".into())),
        };
        let mut d = Directory::new(fake);
        assert!(matches!(d.tags(10), Err(DirError::Unreachable(_))));
        // Without a server list, the list's own name answers for all.
        assert_eq!(
            d.fetch.asked.last().unwrap(),
            "https://all.api.radio-browser.info/json/tags?order=stationcount&reverse=true&hidebroken=true&limit=10"
        );
    }
}
