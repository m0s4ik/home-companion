// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What a station sends besides the sound: the response heads curl writes before the body
//! (`-D -`, one per redirect), and SHOUTcast/Icecast metadata ("ICY"): with `Icy-MetaData: 1`
//! the server puts a metadata block after every `icy-metaint` bytes of audio, one length byte
//! (× 16) and that many bytes of `StreamTitle='…';StreamUrl='…';`. All pure.

/// The response heads together may not be longer than this.
pub const MAX_HEAD: usize = 64 * 1024;
/// An `icy-metaint` larger than this is not believed (servers use 8 KiB to 64 KiB).
pub const MAX_METAINT: usize = 1 << 20;
/// A title longer than this (in characters) is cut.
pub const MAX_TITLE: usize = 200;
/// Below this `icy-metaint` the blocks are still taken out of the audio but their titles are
/// not believed: real servers use 8 KiB and up, and a metadata block every few bytes is a
/// flood of titles, not a station.
pub const MIN_METAINT: usize = 1024;
/// A changed title is reported at most this often (the last one wins).
pub const TITLE_EVERY: std::time::Duration = std::time::Duration::from_secs(1);

/// At most one title a [`TITLE_EVERY`]: the first at once, later ones held until the time has
/// passed, the newest held one replacing an older; one equal to the last reported is dropped.
#[derive(Debug, Clone, Default)]
pub struct TitleGate {
    reported: Option<String>,
    at: Option<std::time::Instant>,
    held: Option<String>,
}

impl TitleGate {
    /// A title just read: what to report now, if anything.
    pub fn offer(&mut self, t: String, now: std::time::Instant) -> Option<String> {
        self.held = (self.reported.as_deref() != Some(t.as_str())).then_some(t);
        self.due(now)
    }

    /// The held title, once its time has come.
    pub fn due(&mut self, now: std::time::Instant) -> Option<String> {
        if self.held.is_none() || self.at.is_some_and(|a| now < a + TITLE_EVERY) {
            return None;
        }
        let t = self.held.take()?;
        self.at = Some(now);
        self.reported = Some(t.clone());
        Some(t)
    }
}

/// One response head.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Head {
    pub status: u16,
    /// `content-type`, lower case, without parameters ("audio/mpeg").
    pub content_type: String,
    /// Audio bytes between two metadata blocks (`icy-metaint`).
    pub metaint: Option<usize>,
    /// `content-length`: a file, not a live stream (it ends).
    pub length: Option<u64>,
    /// The station's own name (`icy-name`), cleaned.
    pub name: String,
}

impl Head {
    pub fn redirect(&self) -> bool {
        matches!(self.status, 301 | 302 | 303 | 307 | 308)
    }
}

/// One head's text: "HTTP/1.1 200 OK" or SHOUTcast's "ICY 200 OK", then `name: value` lines.
pub fn parse_head(text: &str) -> Option<Head> {
    let mut lines = text.split("\r\n").flat_map(|l| l.split('\n'));
    let first = lines.next()?.trim();
    let mut parts = first.split_whitespace();
    let proto = parts.next()?;
    if !(proto.starts_with("HTTP/") || proto == "ICY") {
        return None;
    }
    let status: u16 = parts.next()?.parse().ok()?;
    let mut h = Head {
        status,
        ..Head::default()
    };
    for line in lines {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let v = v.trim();
        match k.trim().to_ascii_lowercase().as_str() {
            "content-type" => {
                h.content_type = v
                    .split(';')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase()
            }
            "icy-metaint" => {
                h.metaint = v
                    .parse::<usize>()
                    .ok()
                    .filter(|n| *n > 0 && *n <= MAX_METAINT)
            }
            "icy-name" => h.name = clean_text(v.as_bytes()),
            "content-length" => h.length = v.parse::<u64>().ok().filter(|n| *n > 0),
            _ => {}
        }
    }
    Some(h)
}

/// What curl's output starts with so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeadScan {
    /// No final head yet: read more.
    NeedMore,
    /// The last (non-redirect) head and where the body starts in the buffer.
    Final(Head, usize),
    /// Not a head, or heads past [`MAX_HEAD`].
    Bad,
}

/// curl with `-D - -L` writes every response's head (the redirects' too), then the body.
pub fn scan_heads(buf: &[u8]) -> HeadScan {
    let mut at = 0;
    loop {
        let rest = &buf[at..];
        let Some(end) = find_blank_line(rest) else {
            return if buf.len() > MAX_HEAD {
                HeadScan::Bad
            } else {
                HeadScan::NeedMore
            };
        };
        if at + end.0 > MAX_HEAD {
            return HeadScan::Bad;
        }
        let Some(h) = parse_head(&String::from_utf8_lossy(&rest[..end.0])) else {
            return HeadScan::Bad;
        };
        at += end.0 + end.1;
        // 1xx and redirects: another head follows.
        if h.redirect() || (100..200).contains(&h.status) {
            continue;
        }
        return HeadScan::Final(h, at);
    }
}

/// The end of a head: its length and the separator's ("\r\n\r\n" or "\n\n").
fn find_blank_line(b: &[u8]) -> Option<(usize, usize)> {
    let crlf = b.windows(4).position(|w| w == b"\r\n\r\n");
    let lf = b.windows(2).position(|w| w == b"\n\n");
    match (crlf, lf) {
        (Some(c), Some(l)) if l < c => Some((l, 2)),
        (Some(c), _) => Some((c, 4)),
        (None, Some(l)) => Some((l, 2)),
        (None, None) => None,
    }
}

/// Splits the metadata blocks out of the audio, across reads of any size.
#[derive(Debug, Clone)]
pub struct IcyDemux {
    metaint: Option<usize>,
    state: DemuxState,
    meta: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DemuxState {
    /// This many audio bytes until the next length byte.
    Audio(usize),
    Length,
    /// This many metadata bytes still to come.
    Meta(usize),
}

impl IcyDemux {
    /// `metaint` None: everything is audio.
    pub fn new(metaint: Option<usize>) -> IcyDemux {
        IcyDemux {
            metaint,
            state: DemuxState::Audio(metaint.unwrap_or(0)),
            meta: Vec::new(),
        }
    }

    /// The audio of `input` appended to `audio`; the complete, non-empty metadata blocks.
    pub fn feed(&mut self, mut input: &[u8], audio: &mut Vec<u8>) -> Vec<Vec<u8>> {
        let mut blocks = Vec::new();
        let Some(metaint) = self.metaint else {
            audio.extend_from_slice(input);
            return blocks;
        };
        while !input.is_empty() {
            match self.state {
                DemuxState::Audio(n) => {
                    let take = n.min(input.len());
                    audio.extend_from_slice(&input[..take]);
                    input = &input[take..];
                    self.state = if take == n {
                        DemuxState::Length
                    } else {
                        DemuxState::Audio(n - take)
                    };
                }
                DemuxState::Length => {
                    let len = input[0] as usize * 16;
                    input = &input[1..];
                    self.state = if len == 0 {
                        DemuxState::Audio(metaint)
                    } else {
                        self.meta.clear();
                        DemuxState::Meta(len)
                    };
                }
                DemuxState::Meta(n) => {
                    let take = n.min(input.len());
                    self.meta.extend_from_slice(&input[..take]);
                    input = &input[take..];
                    if take == n {
                        blocks.push(std::mem::take(&mut self.meta));
                        self.state = DemuxState::Audio(metaint);
                    } else {
                        self.state = DemuxState::Meta(n - take);
                    }
                }
            }
        }
        blocks
    }
}

/// `StreamTitle='…';` of a metadata block (None: the block has none; Some("") = cleared).
/// The title may itself hold quotes: it ends at the first `';`, else at the last quote.
pub fn stream_title(block: &[u8]) -> Option<String> {
    const KEY: &[u8] = b"StreamTitle='";
    let start = block.windows(KEY.len()).position(|w| w == KEY)? + KEY.len();
    let rest = &block[start..];
    let end = rest
        .windows(2)
        .position(|w| w == b"';")
        .or_else(|| rest.iter().rposition(|b| *b == b'\''))
        .unwrap_or(rest.len());
    Some(clean_text(&rest[..end]))
}

/// Text from a station: UTF-8 when it is, else Latin-1 (what old servers send); controls,
/// NULs and bidirectional overrides out, spaces collapsed, at most [`MAX_TITLE`] characters.
pub fn clean_text(b: &[u8]) -> String {
    let text: String = match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| c as char).collect(),
    };
    // The widget's names are cleaned the same way (bidirectional overrides out too).
    crate::feeds::clean_text(&text, MAX_TITLE)
}

/// "Artist - Title" → ("Artist", "Title"); without the separator all of it is the title.
pub fn artist_title(s: &str) -> (String, String) {
    match s.split_once(" - ") {
        Some((a, t)) if !a.trim().is_empty() && !t.trim().is_empty() => {
            (a.trim().to_string(), t.trim().to_string())
        }
        _ => (String::new(), s.trim().trim_matches('-').trim().to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heads_with_redirects_and_shoutcast() {
        let out = b"HTTP/1.1 302 Found\r\nLocation: https://radio.example/live\r\n\r\nHTTP/1.1 200 OK\r\nContent-Type: audio/mpeg; charset=x\r\nicy-metaint: 16000\r\nicy-name: Radio\x01 Example\r\n\r\nAUDIO";
        let HeadScan::Final(h, at) = scan_heads(out) else {
            panic!()
        };
        assert_eq!(h.status, 200);
        assert_eq!(h.content_type, "audio/mpeg");
        assert_eq!(h.metaint, Some(16000));
        assert_eq!(h.name, "Radio Example");
        assert_eq!(&out[at..], b"AUDIO");
        let icy = b"ICY 200 OK\r\nicy-metaint:8192\r\ncontent-type:audio/aacp\r\n\r\n";
        let HeadScan::Final(h, at) = scan_heads(icy) else {
            panic!()
        };
        assert_eq!((h.status, h.metaint, at), (200, Some(8192), icy.len()));
        assert_eq!(h.content_type, "audio/aacp");
        assert_eq!(
            scan_heads(b"HTTP/1.1 200 OK\r\nContent-Ty"),
            HeadScan::NeedMore
        );
        assert_eq!(
            scan_heads(b"HTTP/1.1 302 Found\r\n\r\n"),
            HeadScan::NeedMore,
            "a redirect's head alone: the next one is coming"
        );
        assert_eq!(
            scan_heads(b"\xff\xfb\x90\x00garbage\r\n\r\n"),
            HeadScan::Bad
        );
        let huge = vec![b'x'; MAX_HEAD + 10];
        assert_eq!(scan_heads(&huge), HeadScan::Bad);
        let h = parse_head("HTTP/1.0 404 Not Found\nX: y").unwrap();
        assert_eq!((h.status, h.metaint), (404, None));
        assert_eq!(
            parse_head("HTTP/1.1 200 OK\r\nicy-metaint: 0")
                .unwrap()
                .metaint,
            None
        );
        assert_eq!(
            parse_head("HTTP/1.1 200 OK\r\nicy-metaint: 99999999")
                .unwrap()
                .metaint,
            None
        );
    }

    /// A stream cut at every possible point gives the same audio and the same titles.
    #[test]
    fn metadata_split_across_reads() {
        let metaint = 5;
        let block = b"StreamTitle='A - B';\0\0\0\0\0\0\0\0\0\0\0\0";
        assert_eq!(block.len(), 32);
        let mut s = Vec::new();
        s.extend_from_slice(b"aaaaa");
        s.push(2);
        s.extend_from_slice(block);
        s.extend_from_slice(b"bbbbb");
        s.push(0); // an empty block: nothing changed
        s.extend_from_slice(b"ccc");
        for cut in 0..=s.len() {
            for step in [1, 2, 3, 7, 64] {
                let mut d = IcyDemux::new(Some(metaint));
                let mut audio = Vec::new();
                let mut blocks = d.feed(&s[..cut], &mut audio);
                for chunk in s[cut..].chunks(step) {
                    blocks.extend(d.feed(chunk, &mut audio));
                }
                assert_eq!(audio, b"aaaaabbbbbccc", "cut {cut} step {step}");
                assert_eq!(blocks.len(), 1);
                assert_eq!(stream_title(&blocks[0]).as_deref(), Some("A - B"));
            }
        }
        let mut d = IcyDemux::new(None);
        let mut audio = Vec::new();
        assert!(d.feed(&s, &mut audio).is_empty());
        assert_eq!(audio, s, "no metaint: all audio");
    }

    /// A station that changes its title in every block: one report a second, the newest.
    #[test]
    fn titles_at_most_once_a_second() {
        use std::time::{Duration, Instant};
        let t0 = Instant::now();
        let mut g = TitleGate::default();
        let mut got = Vec::new();
        for i in 0..10_000u32 {
            // 10 000 titles in 2.5 s.
            let now = t0 + Duration::from_micros(i as u64 * 250);
            got.extend(g.offer(format!("T{}", i % 2), now));
        }
        assert!(got.len() <= 4, "{got:?}");
        assert_eq!(got[0], "T0");
        // Quiet now: the held one comes once its second has passed, the newest of them.
        assert_eq!(
            g.offer("New".into(), t0 + Duration::from_millis(2600)),
            None
        );
        assert_eq!(
            g.offer("Newer".into(), t0 + Duration::from_millis(2700)),
            None
        );
        assert_eq!(g.due(t0 + Duration::from_secs(4)).as_deref(), Some("Newer"));
        assert_eq!(g.due(t0 + Duration::from_secs(6)), None);
        // The same title again is not a change.
        assert_eq!(g.offer("Newer".into(), t0 + Duration::from_secs(8)), None);
        assert_eq!(
            g.offer("Other".into(), t0 + Duration::from_secs(9))
                .as_deref(),
            Some("Other")
        );
        let h = parse_head("HTTP/1.1 200 OK\r\nContent-Length: 4096").unwrap();
        assert_eq!(h.length, Some(4096));
    }

    #[test]
    fn titles() {
        assert_eq!(
            stream_title(b"StreamTitle='Rock 'n' Roll - Live';StreamUrl='';").as_deref(),
            Some("Rock 'n' Roll - Live")
        );
        assert_eq!(stream_title(b"StreamTitle='';").as_deref(), Some(""));
        assert_eq!(stream_title(b"StreamUrl='x';"), None);
        assert_eq!(
            stream_title(b"StreamTitle='no end").as_deref(),
            Some("no end"),
            "a block without its end"
        );
        // Latin-1 from an old server, UTF-8 from a new one.
        assert_eq!(
            stream_title(b"StreamTitle='Caf\xe9 - Cr\xe8me';").as_deref(),
            Some("Café - Crème")
        );
        assert_eq!(
            stream_title("StreamTitle='Città - Perché';".as_bytes()).as_deref(),
            Some("Città - Perché")
        );
        assert_eq!(clean_text(b"  a\r\n\tb\0 "), "a b");
        assert_eq!(clean_text(&[b'x'; 500]).chars().count(), MAX_TITLE);
    }

    #[test]
    fn artist_and_title() {
        assert_eq!(
            artist_title("Band - Song - Remix"),
            ("Band".into(), "Song - Remix".into())
        );
        assert_eq!(
            artist_title("Just a title"),
            ("".into(), "Just a title".into())
        );
        assert_eq!(artist_title(" - Song"), ("".into(), "Song".into()));
        assert_eq!(artist_title("Band - "), ("".into(), "Band".into()));
        assert_eq!(artist_title(""), ("".into(), "".into()));
    }
}
