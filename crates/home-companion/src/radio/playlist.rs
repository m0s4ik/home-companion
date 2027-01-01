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

/// An https address whose host is a name of the internet, or a public IP address: not written as
/// one of this device or of its network (`localhost`, `.local`, 192.168…), however it is spelled.
/// What a name leads to is not looked up: over https whoever answers there must prove that name.
pub fn outside(url: &str) -> bool {
    use std::net::{IpAddr, Ipv6Addr};
    let https = url
        .get(..8)
        .is_some_and(|s| s.eq_ignore_ascii_case("https://"));
    let host = host(url);
    let host = host.strip_suffix('.').unwrap_or(&host);
    // curl decodes `%31` and maps other alphabets' digits: no honest feed writes a host so.
    if !https || host.is_empty() || !host.is_ascii() || host.contains(['%', '\\']) {
        return false;
    }
    if let Some(v6) = host.strip_prefix('[') {
        let Some(ip) = (v6.strip_suffix(']')).and_then(|s| s.parse::<Ipv6Addr>().ok()) else {
            return false;
        };
        return match ip.to_canonical() {
            IpAddr::V4(ip) => public_v4(ip),
            // The old form of an IPv4 address in IPv6 (`::127.0.0.1`), `::` and `::1` with it.
            IpAddr::V6(ip) => {
                ip.segments()[..6] != [0; 6] && !ip.is_unique_local() && !ip.is_unicast_link_local()
            }
        };
    }
    if let Ok(ip) = host.parse() {
        return public_v4(ip);
    }
    // `127.1`, `2130706433`, `0x7f.1`: IPv4 too, for curl; a name's last part is never a number.
    let last = host.rsplit('.').next().unwrap_or("");
    let number = last.starts_with("0x") || last.bytes().all(|b| b.is_ascii_digit());
    !number && last != "localhost" && last != "local"
}

fn public_v4(ip: std::net::Ipv4Addr) -> bool {
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.octets()[0] == 0)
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
    fn addresses_of_the_internet() {
        for u in [
            "https://news.example/9.mp3?x=http://127.0.0.1",
            "HTTPS://user@News.Example.:8443/9.mp3",
            "https://9.9.9.9/a",
            "https://3.local.example/a", // check-private: allow
            "https://[2001:db8::1]:8443/a",
        ] {
            assert!(outside(u), "{u}");
        }
        for u in [
            "http://news.example/9.mp3",
            "https://localhost/a",
            "https://LOCALHOST.:443/a",
            "https://nas.local/a", // check-private: allow
            "https://a.localhost/a",
            "https://192.168.1.2/a",   // check-private: allow
            "https://10.0.0.1:8123/a", // check-private: allow
            "https://172.16.0.1/a",    // check-private: allow
            "https://127.0.0.1/a",
            "https://169.254.1.1/a", // check-private: allow
            "https://0.0.0.0/a",
            "https://news.example@192.168.1.2/a", // check-private: allow
            // The same address as curl reads it.
            "https://127.1/a",
            "https://2130706433/a",
            "https://0x7f.1/a",
            "https://0x7f000001/a",
            "https://192.168.1.2./a", // check-private: allow
            "https://127%2e0.0.1/a",
            "https://１２７.0.0.1/a",
            "https://[::1]/a",
            "https://[::]/a",
            "https://[::127.0.0.1]/a",
            "https://[::ffff:192.168.1.2]/a", // check-private: allow
            "https://[fe80::1%25eth0]/a",
            "https://[fe80::1]/a",
            "https://[fd00::1]:443/a",
            "https://",
        ] {
            assert!(!outside(u), "{u}");
        }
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
