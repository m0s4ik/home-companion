// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The spoken news: the newest bulletin of a podcast feed (RSS), played by the radio as a file.
//! Which feed is [`source`]: the one chosen (`[news] source` in settings.toml: `builtin:<id>` or
//! an http(s) address), else the first of [`BUILT_IN`] in the device's language. Nothing is
//! asked of anyone until the news are. A feed is read only as far as its newest bulletin
//! ([`first_bulletin`]): some are megabytes long, and the newest comes first.

use super::playlist;
use crate::feeds::clean_text;
use crate::feeds::http::Curl;

/// The most of a feed that is read.
pub const MAX_FEED: usize = 1024 * 1024;
/// A bulletin's title, and a feed's own name, are cut at this many characters.
const MAX_TITLE: usize = 120;
/// What a built-in source is saved as: `builtin:<id>`.
const PREFIX: &str = "builtin:";

/// A feed this body knows.
#[derive(Debug, PartialEq, Eq)]
pub struct BuiltIn {
    pub id: &'static str,
    pub language: &'static str,
    pub name: &'static str,
    pub url: &'static str,
    /// How long its bulletins usually are.
    pub minutes: u32,
}

/// The feeds to choose from; the first of a language is its default. Each was read on 1 January
/// 2027: the newest bulletin comes first, its sound is MP3, and the publisher offers the feed to
/// podcast apps. Short bulletins first.
pub const BUILT_IN: &[BuiltIn] = &[
    BuiltIn {
        id: "npr",
        language: "en",
        name: "NPR News Now",
        url: "https://feeds.npr.org/500005/podcast.xml",
        minutes: 5,
    },
    BuiltIn {
        id: "rnz",
        language: "en",
        name: "RNZ News",
        url: "https://www.rnz.co.nz/feeds/apple/bulletin.xml",
        minutes: 6,
    },
    BuiltIn {
        id: "bbc-global",
        language: "en",
        name: "BBC Global News Podcast",
        url: "https://podcasts.files.bbci.co.uk/p02nq0gn.rss",
        minutes: 30,
    },
    BuiltIn {
        id: "sky-tg24",
        language: "it",
        name: "Sky TG24",
        url: "https://feeds.megaphone.fm/SIS6177785836",
        minutes: 3,
    },
    BuiltIn {
        id: "rds",
        language: "it",
        name: "Giornale radio RDS",
        url: "https://www.spreaker.com/show/4999693/episodes/feed",
        minutes: 2,
    },
    BuiltIn {
        id: "dlf",
        language: "de",
        name: "Deutschlandfunk",
        url: "https://www.deutschlandfunk.de/nachrichten-108.xml",
        minutes: 5,
    },
    BuiltIn {
        id: "tagesschau-100",
        language: "de",
        name: "tagesschau in 100 Sekunden",
        url: "https://www.tagesschau.de/multimedia/sendung/tagesschau_in_100_sekunden/podcast-ts100-audio-100~podcast.xml",
        minutes: 2,
    },
    BuiltIn {
        id: "nu-nl",
        language: "nl",
        name: "NU.nl",
        url: "https://www.omnycontent.com/d/playlist/33dbd2dc-d464-471d-9feb-abae00330078/ee9849b1-8c70-4dfc-9993-ad900076308f/bd51fb91-7e5d-42d9-9ab0-ad9000771e7e/podcast.rss",
        minutes: 2,
    },
    BuiltIn {
        id: "nhk",
        language: "ja",
        name: "NHKラジオニュース",
        url: "https://www.nhk.or.jp/s-media/news/podcast/list/v1/all.xml",
        minutes: 5,
    },
];

impl BuiltIn {
    /// As the settings keep it.
    pub fn key(&self) -> String {
        format!("{PREFIX}{}", self.id)
    }
}

/// Where the news come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// As the settings keep it: `builtin:<id>` or the address.
    pub key: String,
    pub name: String,
    pub url: String,
}

impl Source {
    fn built_in(b: &BuiltIn) -> Source {
        Source {
            key: b.key(),
            name: b.name.into(),
            url: b.url.into(),
        }
    }

    /// An address typed by hand, called `name` (its host when that is empty).
    pub fn by_hand(url: &str, name: &str) -> Option<Source> {
        let url = url.trim();
        let name = clean_text(name, super::MAX_NAME);
        playlist::http_url(url).then(|| Source {
            key: url.into(),
            name: if name.is_empty() {
                playlist::host(url)
            } else {
                name
            },
            url: url.into(),
        })
    }

    /// The source a saved key means; None for an id this body does not know (one of another
    /// version) and for what is no http(s) address.
    pub fn of(key: &str, name: &str) -> Option<Source> {
        match key.strip_prefix(PREFIX) {
            Some(id) => BUILT_IN.iter().find(|b| b.id == id).map(Source::built_in),
            None => Source::by_hand(key, name),
        }
    }

    pub fn is_built_in(&self) -> bool {
        self.key.starts_with(PREFIX)
    }
}

/// The source in use: the one saved, else the first built-in of `language` ("it", "en-GB"…);
/// None where there is none: the user chooses.
pub fn source(saved: Option<Source>, language: &str) -> Option<Source> {
    let language = language.split(['-', '_']).next().unwrap_or("");
    saved.or_else(|| {
        BUILT_IN
            .iter()
            .find(|b| b.language == language)
            .map(Source::built_in)
    })
}

/// The built-in feeds, those of `language` first.
pub fn offered(language: &str) -> Vec<&'static BuiltIn> {
    let language = language.split(['-', '_']).next().unwrap_or("");
    let (mine, others): (Vec<_>, Vec<_>) = BUILT_IN.iter().partition(|b| b.language == language);
    mine.into_iter().chain(others).collect()
}

/// The newest bulletin of a feed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bulletin {
    pub url: String,
    /// "" when the feed gives none.
    pub title: String,
    /// The feed's own name.
    pub feed: String,
}

/// curl's arguments for a feed: fixed options, the address last after `--url` and only there.
/// An HTTP error is an error (`-f`), not a page to read.
fn args(ua: &str, url: &str) -> Vec<String> {
    let fixed = [
        "-q",
        "-sSf",
        "-g",
        "-L",
        "--max-redirs",
        "5",
        "--proto",
        "=http,https",
        "--proto-redir",
        "=http,https",
        "--connect-timeout",
        "5",
        "--max-time",
        "10",
        "--compressed",
        "-A",
    ];
    let mut a: Vec<String> = fixed.iter().map(|s| s.to_string()).collect();
    a.extend([ua.to_string(), "--url".into(), url.to_string()]);
    a
}

/// Reads the feed up to its newest bulletin. Err: why there is none, for the log.
pub fn fetch(curl: &Curl, url: &str) -> Result<Bulletin, String> {
    if !playlist::http_url(url) {
        return Err("not an http(s) address".into());
    }
    // Looked for again only as the answer grows: reading stays linear in practice, the newest
    // bulletin is in the first kilobytes.
    let mut looked = 0;
    let body = curl.read_until(&args(curl.user_agent(), url), MAX_FEED, &mut |got| {
        if got.len() < looked + looked / 2 {
            return false;
        }
        looked = got.len();
        scan(got).1
    })?;
    first_bulletin(&body).ok_or_else(|| "no bulletin in the feed".into())
}

/// The first bulletin with a sound this body may play, in the order of the feed. A feed cut off
/// after it is enough; None when there is none.
pub fn first_bulletin(xml: &[u8]) -> Option<Bulletin> {
    scan(xml).0
}

/// The bulletin so far, and whether more of the feed would add nothing to it.
fn scan(xml: &[u8]) -> (Option<Bulletin>, bool) {
    let text = String::from_utf8_lossy(xml);
    let mut rest: &str = &text;
    let (mut feed, mut title) = (String::new(), String::new());
    let mut in_item = false;
    let mut found: Option<String> = None;
    let bulletin = |url: &Option<String>, title: &str, feed: &str| {
        url.clone().map(|url| Bulletin {
            url,
            title: title.into(),
            feed: feed.into(),
        })
    };
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        // What a comment or a CDATA section holds is no markup.
        if let Some((_, after)) = skipped(rest) {
            let Some(after) = after else { break };
            rest = after;
            continue;
        }
        let Some(end) = tag_end(rest) else { break };
        let (tag, after) = (&rest[1..end], &rest[end + 1..]);
        rest = after;
        match tag.split([' ', '\t', '\r', '\n', '/']).next().unwrap_or("") {
            "item" => {
                in_item = true;
                title.clear();
            }
            "" if tag.trim_end() == "/item" => {
                if found.is_some() {
                    return (bulletin(&found, &title, &feed), true);
                }
                in_item = false;
            }
            "title" if !tag.ends_with('/') => {
                let to = if in_item { &mut title } else { &mut feed };
                if to.is_empty() {
                    let Some(t) = element_text(rest) else { break };
                    *to = clean_text(&t, MAX_TITLE);
                }
            }
            "enclosure" if in_item && found.is_none() => found = sound(tag),
            _ => {}
        }
        if found.is_some() && !title.is_empty() {
            return (bulletin(&found, &title, &feed), true);
        }
    }
    (bulletin(&found, &title, &feed), false)
}

/// A comment or a CDATA section at the start of `s`: what it holds, and what follows it (None: it
/// is cut off).
fn skipped(s: &str) -> Option<(&str, Option<&str>)> {
    for (open, close) in [("<!--", "-->"), ("<![CDATA[", "]]>")] {
        if let Some(inside) = s.strip_prefix(open) {
            return Some(match inside.find(close) {
                Some(n) => (&inside[..n], Some(&inside[n + close.len()..])),
                None => (inside, None),
            });
        }
    }
    None
}

/// Where the tag at the start of `s` ends: its `>`, not one inside quotes.
fn tag_end(s: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (None, '>') => return Some(i),
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if q == c => quote = None,
            _ => {}
        }
    }
    None
}

/// An element's text from after its opening tag; None when it is cut off.
fn element_text(mut s: &str) -> Option<String> {
    let mut out = String::new();
    loop {
        let at = s.find('<')?;
        out.push_str(&unescape(&s[..at]));
        s = &s[at..];
        match skipped(s) {
            Some((inside, after)) => {
                if s.starts_with("<![") {
                    out.push_str(inside);
                }
                s = after?;
            }
            None => return Some(out),
        }
    }
}

/// The address of an `<enclosure …>` that is a sound the player may decode: not a film, not the
/// MP4 family (`.m4a`), which it cannot.
fn sound(tag: &str) -> Option<String> {
    let url = attribute(tag, "url").filter(|u| playlist::http_url(u))?;
    let kind = attribute(tag, "type")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let path = url.split(['?', '#']).next().unwrap_or("").to_lowercase();
    let mp4 = [".m4a", ".mp4", ".m4v"].iter().any(|e| path.ends_with(e));
    let sounds = match kind.as_str() {
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" => false,
        "" | "application/octet-stream" => !mp4,
        k => k.starts_with("audio/") || k == "application/ogg",
    };
    sounds.then_some(url)
}

/// An attribute's value in a tag, unescaped.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = &tag[tag.find(char::is_whitespace)?..];
    while let Some(eq) = rest.find('=') {
        let key = rest[..eq].trim();
        let value = rest[eq + 1..].trim_start();
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let value = &value[1..];
        let end = value.find(quote)?;
        if key == name {
            return Some(unescape(&value[..end]).trim().to_string());
        }
        rest = &value[end + 1..];
    }
    None
}

/// XML's five entities and the numbered characters; anything else stays as it is.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // The longest is "&#x10FFFF;".
        let end = rest.bytes().take(10).position(|b| b == b';');
        let c = end.and_then(|end| match &rest[1..end] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            n => {
                let n = n.strip_prefix('#')?;
                let code = match n.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                    None => n.parse().ok()?,
                };
                char::from_u32(code)
            }
        });
        match (c, end) {
            (Some(c), Some(end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(xml: &str) -> Option<(String, String, String)> {
        first_bulletin(xml.as_bytes()).map(|b| (b.url, b.title, b.feed))
    }

    fn is(url: &str, title: &str, feed: &str) -> Option<(String, String, String)> {
        Some((url.into(), title.into(), feed.into()))
    }

    /// As the publishers write them: the newest first, attributes in any order, `&amp;` in the
    /// address, a title in CDATA, the feed's own title before its picture's.
    #[test]
    fn the_newest_bulletin_of_a_feed() {
        let xml = r#"<?xml version="1.0"?><rss><channel><title>Example News</title>
            <image><title>Cover</title><url>https://news.example/c.png</url></image>
            <item><title><![CDATA[Nine o'clock & more]]></title><itunes:title>x</itunes:title>
            <enclosure length="4586729" type="audio/mpeg" url="https://news.example/9.mp3?a=1&amp;b=2"/></item>
            <item><title>Eight</title><enclosure url="https://news.example/8.mp3" type="audio/mpeg"/></item>
            </channel></rss>"#;
        assert_eq!(
            found(xml),
            is(
                "https://news.example/9.mp3?a=1&b=2",
                "Nine o'clock & more",
                "Example News"
            )
        );
        // Single quotes, a tag not closed by itself, a title after the sound, numbered characters.
        let xml = "<rss><channel><title>A &amp; B</title><item >\n<enclosure\n type='audio/mp3' \
                   url = 'http://news.example/a.mp3' length='1'></enclosure>\
                   <title>L&#39;edizione &#xE8; qui &nbsp;</title></item>";
        assert_eq!(
            found(xml),
            is(
                "http://news.example/a.mp3",
                "L'edizione è qui &nbsp;",
                "A & B"
            )
        );
    }

    #[test]
    fn what_is_no_sound_is_left_out() {
        // A film and an .m4a first, then the sound of the same bulletin.
        let xml = r#"<item><title>T</title><enclosure url="https://n.example/a.mp4" type="video/mp4"/>
            <enclosure url="https://n.example/a.m4a" type="audio/x-m4a"/>
            <enclosure url="https://n.example/a.mp3" type="audio/mpeg"/></item>"#;
        assert_eq!(found(xml), is("https://n.example/a.mp3", "T", ""));
        // No type: the address says it.
        let untyped = |u: &str| found(&format!(r#"<item><enclosure url="{u}"/></item>"#));
        assert_eq!(
            untyped("https://n.example/a"),
            is("https://n.example/a", "", "")
        );
        assert_eq!(untyped("https://n.example/a.m4a?x=1"), None);
        // Never a file of the device, nor anything but http(s).
        assert_eq!(untyped("file:///etc/passwd"), None);
        // Written in a description or a comment, or out of any bulletin: not the feed's.
        let fake = r#"<enclosure url="https://n.example/no.mp3" type="audio/mpeg"/>"#;
        let xml = format!(
            r#"<channel>{fake}<item><!-- {fake} --><description><![CDATA[{fake}]]></description>
               <enclosure url="https://n.example/yes.mp3" type="audio/mpeg"/></item>"#
        );
        assert_eq!(found(&xml), is("https://n.example/yes.mp3", "", ""));
        assert_eq!(found("<html><title>404</title></html>"), None);
        assert_eq!(found(""), None);
    }

    /// Cut anywhere, a feed gives the whole bulletin or none: never half an address.
    #[test]
    fn a_feed_cut_off_anywhere() {
        let xml = r#"<rss><title>Notizie è</title><item><title>Alle 9</title>
            <enclosure url="https://n.example/9.mp3?a=1&amp;b=2" type="audio/mpeg"/></item>"#;
        for n in 0..=xml.len() {
            let (b, enough) = scan(&xml.as_bytes()[..n]);
            if let Some(b) = b {
                assert_eq!(b.url, "https://n.example/9.mp3?a=1&b=2", "{n}");
                assert!(enough && b.title == "Alle 9");
            } else {
                assert!(!enough, "{n}");
            }
        }
        // Without its title, more of the feed may still bring it.
        let (b, enough) = scan(br#"<item><enclosure url="https://n.example/9.mp3"/>"#);
        assert!(b.is_some() && !enough);
    }

    #[test]
    fn the_source_in_use() {
        let of = |saved: Option<Source>, l: &str| source(saved, l).map(|s| s.key);
        assert_eq!(of(None, "it").as_deref(), Some("builtin:sky-tg24"));
        assert_eq!(of(None, "en-GB").as_deref(), Some("builtin:npr"));
        assert_eq!(of(None, "fr"), None, "the user chooses");
        let rds = Source::of("builtin:rds", "");
        assert_eq!(of(rds.clone(), "en").as_deref(), Some("builtin:rds"));
        assert_eq!(rds.unwrap().name, "Giornale radio RDS");
        assert_eq!(Source::of("builtin:gone", ""), None);
        assert_eq!(Source::of("ftp://n.example/x", ""), None);
        let mine = Source::of("https://n.example/feed.xml", "").unwrap();
        assert_eq!(
            (mine.name.as_str(), mine.is_built_in()),
            ("n.example", false)
        );
        assert_eq!(
            Source::of("https://n.example/feed.xml", " My\u{202e} news ")
                .unwrap()
                .name,
            "My news"
        );
    }

    #[test]
    fn the_built_in_feeds() {
        for (i, b) in BUILT_IN.iter().enumerate() {
            assert!(b.url.starts_with("https://") && b.minutes > 0, "{}", b.id);
            assert!(BUILT_IN[..i].iter().all(|o| o.id != b.id), "{}", b.id);
        }
        let it = offered("it");
        assert_eq!((it[0].id, it.len()), ("sky-tg24", BUILT_IN.len()));
        assert_eq!(offered("fr")[0].id, BUILT_IN[0].id);
    }

    #[test]
    fn the_address_is_only_an_address() {
        let a = args("ua", "https://n.example/-o");
        assert_eq!(a[a.len() - 2..], ["--url", "https://n.example/-o"]);
        assert!(a.iter().any(|x| x == "=http,https"));
    }

    /// The built-in feeds as they are today, on the internet: run by hand before a release.
    #[test]
    #[ignore = "asks the internet"]
    fn the_built_in_feeds_answer() {
        let curl = Curl::with_program("curl");
        let mut bad = Vec::new();
        for b in BUILT_IN {
            let t0 = std::time::Instant::now();
            let body = curl.read_until(&args("podcast-client/1.0", b.url), MAX_FEED, &mut |got| {
                scan(got).1
            });
            let read = body.as_ref().map_or(0, Vec::len);
            let found = body.and_then(|x| first_bulletin(&x).ok_or("none".into()));
            println!("{} {read} bytes {:?}: {found:?}", b.id, t0.elapsed());
            if !found.is_ok_and(|f| !f.title.is_empty()) {
                bad.push(b.id);
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
    }
}
