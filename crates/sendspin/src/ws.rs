// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The WebSocket under Sendspin (RFC 6455), as functions over bytes: the upgrade as a server
//! ([`upgrade`]), frames in ([`Decoder`]) and out ([`encode`]). No extensions, no TLS (the
//! specification wants plain `ws://`: the encryption is inside).
//!
//! An upgrade with an `Origin` is refused: only a browser sends one, and a page open anywhere in the
//! house must not reach the player (`connection.md`, "Server-initiated connections").
//!
//! The shape follows the C player of hassmic (MIT, Julian Imhof), `src/hassmic/ws.c`; no code is taken
//! from it.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

/// The request line and the headers of an upgrade, at most.
pub const MAX_HEAD: usize = 4096;
const MAX_HEADERS: usize = 32;

const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// SHA-1 (RFC 3174), only for `Sec-WebSocket-Accept`: there it is a checksum, not a protection.
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&(data.len() as u64 * 8).to_be_bytes());
    for block in padded.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (word, b) in w.iter_mut().zip(block.chunks_exact(4)) {
            *word = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..20 => ((b & c) | (!b & d), 0x5A82_7999),
                20..40 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..60 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (sum, v) in h.iter_mut().zip([a, b, c, d, e]) {
            *sum = sum.wrapping_add(v);
        }
    }
    let mut out = [0; 20];
    for (o, v) in out.chunks_exact_mut(4).zip(h) {
        o.copy_from_slice(&v.to_be_bytes());
    }
    out
}

/// `Sec-WebSocket-Accept` for a `Sec-WebSocket-Key`.
pub fn accept_key(key: &str) -> String {
    STANDARD.encode(sha1(format!("{key}{GUID}").as_bytes()))
}

/// What to do with the first bytes of a connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Upgrade {
    /// The head is not complete yet.
    More,
    /// Send `answer`; the frames start after `used` bytes.
    Accept { answer: String, used: usize },
    /// Send `answer` and close.
    Refuse { answer: String, why: &'static str },
}

fn refuse(status: &str, why: &'static str) -> Upgrade {
    // 426 has to name the version that would do (RFC 6455, 4.4); elsewhere the header is harmless.
    Upgrade::Refuse {
        answer: format!(
            "HTTP/1.1 {status}\r\nSec-WebSocket-Version: 13\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        ),
        why,
    }
}

/// Whether a comma separated header has this token, in any case.
fn has_token(value: &str, token: &str) -> bool {
    value
        .split(',')
        .any(|t| t.trim().eq_ignore_ascii_case(token))
}

/// Reads a client's upgrade request for `path` from the start of `buf`.
pub fn upgrade(buf: &[u8], path: &str) -> Upgrade {
    let window = &buf[..buf.len().min(MAX_HEAD)];
    let Some(end) = window.windows(4).position(|w| w == b"\r\n\r\n") else {
        if buf.len() >= MAX_HEAD {
            return refuse("431 Request Header Fields Too Large", "head too long");
        }
        return Upgrade::More;
    };
    let Ok(head) = std::str::from_utf8(&buf[..end]) else {
        return refuse("400 Bad Request", "head is not text");
    };
    let mut lines = head.split("\r\n");
    let mut request = lines.next().unwrap_or_default().split(' ');
    let (method, target, version) = (request.next(), request.next(), request.next());
    if method != Some("GET") || version != Some("HTTP/1.1") || request.next().is_some() {
        return refuse("400 Bad Request", "not a GET of HTTP/1.1");
    }
    let target = target.unwrap_or_default();
    if target.split_once('?').map_or(target, |(p, _)| p) != path {
        return refuse("404 Not Found", "another path");
    }

    let (mut upgrade, mut connection) = (false, false);
    let (mut key, mut version) = (None, None);
    for (n, line) in lines.enumerate() {
        if n >= MAX_HEADERS {
            return refuse("431 Request Header Fields Too Large", "too many headers");
        }
        let Some((name, value)) = line.split_once(':') else {
            return refuse("400 Bad Request", "a header without a colon");
        };
        // An empty name or one with a space is a folded line or a trick between two parsers.
        if name.is_empty() || name.contains([' ', '\t']) {
            return refuse("400 Bad Request", "a malformed header name");
        }
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "origin" => return refuse("403 Forbidden", "a browser (Origin)"),
            "upgrade" => upgrade |= has_token(value, "websocket"),
            "connection" => connection |= has_token(value, "upgrade"),
            "sec-websocket-key" if key.replace(value).is_some() => {
                return refuse("400 Bad Request", "two keys");
            }
            "sec-websocket-version" if version.replace(value).is_some() => {
                return refuse("400 Bad Request", "two versions");
            }
            _ => {}
        }
    }
    if !upgrade || !connection {
        return refuse("400 Bad Request", "not a WebSocket upgrade");
    }
    if version != Some("13") {
        return refuse("426 Upgrade Required", "another WebSocket version");
    }
    let key = key.unwrap_or_default();
    if STANDARD.decode(key).map_or(0, |k| k.len()) != 16 {
        return refuse("400 Bad Request", "a malformed key");
    }
    Upgrade::Accept {
        answer: format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
            accept_key(key)
        ),
        used: end + 4,
    }
}

/// What a frame carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Op {
    Continuation = 0,
    Text = 1,
    Binary = 2,
    Close = 8,
    Ping = 9,
    Pong = 10,
}

impl Op {
    fn from_nibble(n: u8) -> Option<Op> {
        Some(match n {
            0 => Op::Continuation,
            1 => Op::Text,
            2 => Op::Binary,
            8 => Op::Close,
            9 => Op::Ping,
            10 => Op::Pong,
            _ => return None,
        })
    }

    fn is_control(self) -> bool {
        self as u8 >= 8
    }
}

/// One whole frame. A server sends without a mask, a client (the fake one) with one.
pub fn encode(op: Op, payload: &[u8], mask: Option<[u8; 4]>) -> Vec<u8> {
    let mut f = Vec::with_capacity(payload.len() + 14);
    f.push(0x80 | op as u8);
    let masked = if mask.is_some() { 0x80 } else { 0 };
    match payload.len() {
        n if n < 126 => f.push(masked | n as u8),
        n if n <= 0xFFFF => {
            f.push(masked | 126);
            f.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            f.push(masked | 127);
            f.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    match mask {
        Some(m) => {
            f.extend_from_slice(&m);
            f.extend(payload.iter().zip(m.iter().cycle()).map(|(b, m)| b ^ m));
        }
        None => f.extend_from_slice(payload),
    }
    f
}

/// A whole message, its frames joined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    Text(String),
    Binary(Vec<u8>),
    Ping(Vec<u8>),
    Pong,
    Close,
}

/// Why the bytes are not a WebSocket, or not one we want: the connection is to be closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Malformed(pub &'static str);

/// Frames in, messages out.
#[derive(Debug)]
pub struct Decoder {
    buf: Vec<u8>,
    /// The bytes of `buf` already taken.
    at: usize,
    /// A message of several frames: what it is and what came so far.
    partial: Option<(Op, Vec<u8>)>,
    /// Whether the peer must mask (a client must, a server must not).
    masked: bool,
    max: usize,
}

struct Header {
    fin: bool,
    op: Op,
    mask: Option<[u8; 4]>,
    /// Header bytes, payload bytes.
    head: usize,
    len: usize,
}

impl Decoder {
    /// `from_client`: the peer is a WebSocket client. `max`: the longest message taken.
    pub fn new(from_client: bool, max: usize) -> Decoder {
        Decoder {
            buf: Vec::new(),
            at: 0,
            partial: None,
            masked: from_client,
            max,
        }
    }

    /// The longest message taken from now on.
    pub fn set_max(&mut self, max: usize) {
        self.max = max;
    }

    /// Bytes as they came from the socket. Call [`Decoder::next`] until it has nothing more before
    /// the next push: what stays here is then never longer than one frame.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.drain(..self.at);
        self.at = 0;
        self.buf.extend_from_slice(bytes);
    }

    /// The header at the start of what is left; None = not whole yet.
    fn header(&self) -> Result<Option<Header>, Malformed> {
        let b = &self.buf[self.at..];
        let (Some(&first), Some(&second)) = (b.first(), b.get(1)) else {
            return Ok(None);
        };
        if first & 0x70 != 0 {
            return Err(Malformed("reserved bits without an extension"));
        }
        let op = Op::from_nibble(first & 0x0F).ok_or(Malformed("an unknown opcode"))?;
        let fin = first & 0x80 != 0;
        if (second & 0x80 != 0) != self.masked {
            return Err(Malformed("the mask is not as the peer's side wants"));
        }
        let short = second & 0x7F;
        if op.is_control() && (!fin || short > 125) {
            return Err(Malformed("a long or split control frame"));
        }
        let (len, mut head) = match short {
            126 => match b.get(2..4) {
                Some(l) => (u64::from(u16::from_be_bytes([l[0], l[1]])), 4),
                None => return Ok(None),
            },
            127 => match b.get(2..10).and_then(|l| <[u8; 8]>::try_from(l).ok()) {
                Some(l) => (u64::from_be_bytes(l), 10),
                None => return Ok(None),
            },
            n => (u64::from(n), 2),
        };
        if (short == 126 && len < 126) || (short == 127 && len <= 0xFFFF) {
            return Err(Malformed("a length not in its shortest form"));
        }
        let so_far = match &self.partial {
            Some((_, p)) if !op.is_control() => p.len(),
            _ => 0,
        };
        // Refused on the header: nothing of a message too long is ever kept.
        let len = usize::try_from(len).unwrap_or(usize::MAX);
        if !op.is_control() && len > self.max.saturating_sub(so_far) {
            return Err(Malformed("a message too long"));
        }
        let mut mask = None;
        if self.masked {
            match b.get(head..head + 4) {
                Some(m) => mask = Some([m[0], m[1], m[2], m[3]]),
                None => return Ok(None),
            }
            head += 4;
        }
        Ok(Some(Header {
            fin,
            op,
            mask,
            head,
            len,
        }))
    }

    /// The next whole message; None = more bytes needed.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Option<Message>, Malformed> {
        while let Some(h) = self.header()? {
            let start = self.at + h.head;
            let Some(payload) = self.buf.get(start..start + h.len) else {
                return Ok(None);
            };
            let payload: Vec<u8> = match h.mask {
                Some(m) => payload
                    .iter()
                    .zip(m.iter().cycle())
                    .map(|(b, m)| b ^ m)
                    .collect(),
                None => payload.to_vec(),
            };
            self.at = start + h.len;

            let (op, whole) = match (h.op, self.partial.take()) {
                (Op::Close, _) => return Ok(Some(Message::Close)),
                (Op::Ping, partial) => {
                    self.partial = partial;
                    return Ok(Some(Message::Ping(payload)));
                }
                (Op::Pong, partial) => {
                    self.partial = partial;
                    return Ok(Some(Message::Pong));
                }
                (Op::Continuation, Some((op, mut whole))) => {
                    whole.extend_from_slice(&payload);
                    (op, whole)
                }
                (Op::Continuation, None) => {
                    return Err(Malformed("a continuation of nothing"));
                }
                (_, Some(_)) => return Err(Malformed("a message inside another")),
                (op, None) => (op, payload),
            };
            if !h.fin {
                self.partial = Some((op, whole));
                continue;
            }
            return Ok(Some(if op == Op::Text {
                Message::Text(
                    String::from_utf8(whole).map_err(|_| Malformed("text that is not UTF-8"))?,
                )
            } else {
                Message::Binary(whole)
            }));
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests;
