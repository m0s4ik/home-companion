// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Station addresses: which ones are allowed (http and https only), what may be logged of
//! them, and the playlists (`.m3u`, `.pls`) some stations give instead of the stream, resolved
//! to their first http(s) entry. HLS (`.m3u8` with `#EXT-X-` lines) is not played. All pure.

/// The longest address taken.
pub const MAX_URL: usize = 2048;
/// The longest playlist read.
pub const MAX_PLAYLIST: usize = 64 * 1024;

/// An address we may hand to curl: `http://` or `https://`, a host, no spaces or controls.
pub fn http_url(s: &str) -> bool {
    let lower = s.get(..8).unwrap_or(s).to_ascii_lowercase();
    let rest = if lower.starts_with("https://") {
        &s[8..]
    } else if lower.starts_with("http://") {
        &s[7..]
    } else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    s.len() <= MAX_URL
        && !host.is_empty()
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// What the log may show of an address: scheme, host and path, never the user, the password,
/// the query or the fragment (tokens travel there).
pub fn for_log(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let host = host.rsplit('@').next().unwrap_or(host);
    let path: String = path.chars().take(80).collect();
    format!("{scheme}://{host}{path}")
}

/// The host of an address (a name for a station played from a bare address).
pub fn host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let h = rest.split(['/', '?', '#']).next().unwrap_or("");
    let h = h.rsplit('@').next().unwrap_or(h);
    let h = match h.rfind(':') {
        Some(i) if !h.ends_with(']') => &h[..i],
        _ => h,
    };
    h.to_ascii_lowercase()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    M3u,
    Pls,
    /// HTTP Live Streaming: not played.
    Hls,
}

/// A playlist by its content type, else by the path's extension; None = a stream.
pub fn kind(url: &str, content_type: &str) -> Option<Kind> {
    match content_type {
        "application/vnd.apple.mpegurl" | "application/x-mpegurl" => return Some(Kind::Hls),
        "audio/x-mpegurl" | "audio/mpegurl" => return Some(Kind::M3u),
        "audio/x-scpls" | "application/pls+xml" => return Some(Kind::Pls),
        _ => {}
    }
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if path.ends_with(".m3u8") {
        Some(Kind::Hls)
    } else if path.ends_with(".m3u") {
        Some(Kind::M3u)
    } else if path.ends_with(".pls") {
        Some(Kind::Pls)
    } else {
        None
    }
}

/// The first http(s) entry of a playlist. An `.m3u` that turns out to be HLS gives None.
pub fn first_entry(kind: Kind, body: &str) -> Option<String> {
    match kind {
        Kind::Hls => None,
        Kind::M3u => {
            if body.contains("#EXT-X-") {
                return None;
            }
            body.lines()
                .map(|l| l.trim().trim_start_matches('\u{feff}'))
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .find(|l| http_url(l))
                .map(String::from)
        }
        Kind::Pls => {
            let mut best: Option<(u32, String)> = None;
            for line in body.lines() {
                let Some((k, v)) = line.trim().split_once('=') else {
                    continue;
                };
                let k = k.trim().to_ascii_lowercase();
                let Some(n) = k.strip_prefix("file").and_then(|n| n.parse::<u32>().ok()) else {
                    continue;
                };
                let v = v.trim();
                if http_url(v) && best.as_ref().is_none_or(|(b, _)| n < *b) {
                    best = Some((n, v.to_string()));
                }
            }
            best.map(|(_, u)| u)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_http_and_https() {
        assert!(http_url("http://radio.example/live"));
        assert!(http_url("HTTPS://radio.example:8000/live.mp3?x=1"));
        assert!(!http_url("file:///etc/passwd"));
        assert!(!http_url("ftp://radio.example/a"));
        assert!(!http_url("http://"));
        assert!(!http_url("http:///path"));
        assert!(!http_url("http://radio.example/a b"));
        assert!(!http_url("http://radio.example/\n-o"));
        assert!(!http_url("-o /tmp/x"));
        assert!(!http_url(&format!(
            "http://radio.example/{}",
            "a".repeat(MAX_URL)
        )));
    }

    #[test]
    fn the_log_never_sees_tokens() {
        assert_eq!(
            for_log("https://user:secret@radio.example:8443/live?token=abc#x"),
            "https://radio.example:8443/live"
        );
        assert_eq!(for_log("http://radio.example"), "http://radio.example");
        assert_eq!(host("https://user@Radio.Example:8000/x"), "radio.example");
        assert_eq!(host("http://radio.example"), "radio.example");
    }

    #[test]
    fn playlists() {
        assert_eq!(kind("http://radio.example/a.m3u", ""), Some(Kind::M3u));
        assert_eq!(kind("http://radio.example/a.PLS?x", ""), Some(Kind::Pls));
        assert_eq!(kind("http://radio.example/a.m3u8", ""), Some(Kind::Hls));
        assert_eq!(
            kind("http://radio.example/live", "audio/x-scpls"),
            Some(Kind::Pls)
        );
        assert_eq!(
            kind("http://radio.example/live", "application/vnd.apple.mpegurl"),
            Some(Kind::Hls)
        );
        assert_eq!(kind("http://radio.example/live.mp3", "audio/mpeg"), None);

        let m3u = "\u{feff}#EXTM3U\r\n#EXTINF:-1,Radio\r\nrtsp://radio.example/x\r\n\r\nhttp://radio.example/stream\r\nhttp://radio.example/second\r\n";
        assert_eq!(
            first_entry(Kind::M3u, m3u).as_deref(),
            Some("http://radio.example/stream")
        );
        let hls = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nhttp://radio.example/a.m3u8\n";
        assert_eq!(first_entry(Kind::M3u, hls), None);
        let pls = "[playlist]\nNumberOfEntries=2\nFile2=http://radio.example/two\nTitle1=x\nfile1 = https://radio.example/one\nFile3=file:///etc/passwd\n";
        assert_eq!(
            first_entry(Kind::Pls, pls).as_deref(),
            Some("https://radio.example/one")
        );
        assert_eq!(
            first_entry(Kind::Pls, "[playlist]\nFile1=javascript:x\n"),
            None
        );
        assert_eq!(first_entry(Kind::Hls, "http://radio.example/x"), None);
    }
}
