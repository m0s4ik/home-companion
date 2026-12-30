// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! A whole connection as bytes: the upgrade, the frames and the [`Session`] inside them. Who owns
//! the socket gives it what arrived, writes what is [`Conn::pending`] and does what the events say;
//! it never waits here.

use std::mem;

use crate::admit::Seat;
use crate::session::{Action, Config, Context, Event, OPENING_TIMEOUT, Session, Why};
use crate::store::Vault;
use crate::ws::{self, Decoder, Message, Op, Upgrade};

/// The path to announce, the one the specification recommends.
pub const PATH: &str = "/sendspin";
/// The port, likewise.
pub const PORT: u16 = 8928;

/// Without a byte for this long the server is asked for a sign (Music Assistant sends one every 30 s
/// by itself)…
const QUIET: i64 = 45_000_000;
/// …and after this long it is gone, also if the socket does not know it.
const GONE: i64 = 90_000_000;
/// What a server that does not read may leave here. Everything we send is small.
const MAX_PENDING: usize = 256 * 1024;

/// Why there is no connection any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// It was not a Sendspin server: a browser, a scanner.
    Refused(&'static str),
    /// The session closed it.
    Session(Why),
    /// Broken frames.
    Frames(&'static str),
    /// The server closed it.
    Peer,
    /// The server is not there, or does not read.
    Gone,
}

pub struct Conn {
    config: Config,
    volume: (u8, bool),
    /// The request, until it is whole.
    head: Vec<u8>,
    frames: Decoder,
    session: Option<Session>,
    /// When the connection was opened, when the last byte came, whether a sign was asked since.
    opened: i64,
    heard: i64,
    pinged: bool,
    out: Vec<u8>,
    events: Vec<Event>,
    ended: Option<Ended>,
}

impl Conn {
    /// A socket just accepted; the volume is the one the body has now.
    pub fn new(config: Config, volume: u8, muted: bool, now: i64) -> Conn {
        Conn {
            config,
            volume: (volume, muted),
            head: Vec::new(),
            frames: Decoder::new(true, 0),
            session: None,
            opened: now,
            heard: now,
            pinged: false,
            out: Vec::new(),
            events: Vec::new(),
            ended: None,
        }
    }

    /// Bytes from the socket. `context.now`: when they were read.
    pub fn on_bytes(&mut self, mut bytes: &[u8], context: &Context) {
        if self.ended.is_some() {
            return;
        }
        self.heard = context.now;
        self.pinged = false;
        if self.session.is_none() {
            // Never more than the longest request, however much came.
            let room = ws::MAX_HEAD.saturating_sub(self.head.len());
            let (now, later) = bytes.split_at(bytes.len().min(room));
            let before = self.head.len();
            self.head.extend_from_slice(now);
            match ws::upgrade(&self.head, PATH) {
                Upgrade::More => return,
                Upgrade::Refuse { answer, why } => {
                    self.out.extend_from_slice(answer.as_bytes());
                    self.end(Ended::Refused(why));
                    return;
                }
                Upgrade::Accept { answer, used } => {
                    self.out.extend_from_slice(answer.as_bytes());
                    let (volume, muted) = self.volume;
                    let config = self.config.clone();
                    self.session = Some(Session::new(config, context, volume, muted));
                    self.head = Vec::new();
                    // What came after the request, from both pieces.
                    self.frames.push(&now[used - before..]);
                    bytes = later;
                    self.carry_out();
                }
            }
        }
        self.frames.push(bytes);
        self.read_frames(context);
    }

    fn read_frames(&mut self, context: &Context) {
        while let (None, Some(session)) = (self.ended, &mut self.session) {
            // It changes with the handshake, also between two frames that came together.
            self.frames.set_max(session.max_message());
            match self.frames.next() {
                Ok(None) => return,
                Ok(Some(Message::Text(t))) => session.on_text(&t, context),
                Ok(Some(Message::Binary(b))) => session.on_binary(b, context),
                Ok(Some(Message::Ping(p))) => {
                    self.out.extend(ws::encode(Op::Pong, &p, None));
                }
                Ok(Some(Message::Pong)) => {}
                Ok(Some(Message::Close)) => {
                    self.out.extend(ws::encode(Op::Close, &[], None));
                    self.end(Ended::Peer);
                }
                Err(e) => self.end(Ended::Frames(e.0)),
            }
            self.carry_out();
        }
    }

    /// Does what the session says.
    fn carry_out(&mut self) {
        let actions = self
            .session
            .as_mut()
            .map(Session::take_actions)
            .unwrap_or_default();
        for a in actions {
            match a {
                Action::Text(t) => self.out.extend(ws::encode(Op::Text, t.as_bytes(), None)),
                Action::Binary(b) => self.out.extend(ws::encode(Op::Binary, &b, None)),
                Action::Event(e) => self.events.push(e),
                Action::Close(why) => {
                    if matches!(why, Why::Goodbye(_)) {
                        // "Normal closure": without a code the server's log has a warning.
                        self.out
                            .extend(ws::encode(Op::Close, &1000u16.to_be_bytes(), None));
                    }
                    self.ended.get_or_insert(Ended::Session(why));
                }
            }
        }
        if self.out.len() > MAX_PENDING {
            self.out = Vec::new();
            self.end(Ended::Gone);
        }
    }

    /// Time passes.
    pub fn tick(&mut self, now: i64) {
        if self.ended.is_some() {
            return;
        }
        let Some(session) = &mut self.session else {
            if now.saturating_sub(self.opened) >= OPENING_TIMEOUT {
                self.end(Ended::Session(Why::TooSlow));
            }
            return;
        };
        session.tick(now);
        let quiet = now.saturating_sub(self.heard);
        if quiet >= GONE {
            self.end(Ended::Gone);
        } else if quiet >= QUIET && !self.pinged {
            self.pinged = true;
            self.out.extend(ws::encode(Op::Ping, &[], None));
        }
        self.carry_out();
    }

    /// When [`Conn::tick`] has something to do.
    pub fn next_tick(&self) -> Option<i64> {
        if self.ended.is_some() {
            return None;
        }
        let Some(session) = &self.session else {
            return Some(self.opened.saturating_add(OPENING_TIMEOUT));
        };
        let quiet = if self.pinged { GONE } else { QUIET };
        let quiet = self.heard.saturating_add(quiet);
        Some(session.next_tick().map_or(quiet, |t| t.min(quiet)))
    }

    /// Asks something of the session, if there is one.
    pub fn with<T>(&mut self, f: impl FnOnce(&mut Session) -> T) -> Option<T> {
        let answer = self.session.as_mut().map(f);
        self.carry_out();
        answer
    }

    pub fn session(&self) -> Option<&Session> {
        self.session.as_ref()
    }

    /// This connection for [`make_room`](crate::admit::make_room).
    pub fn seat(&self, vault: &Vault) -> Seat {
        let session = self.session.as_ref();
        Seat {
            since: self.opened,
            admitted: session.is_some_and(|s| s.holds().is_some()),
            known: session.is_some_and(|s| s.is_known(vault)),
        }
    }

    /// The socket was closed or broke.
    pub fn on_closed(&mut self) {
        self.out = Vec::new();
        self.end(Ended::Peer);
    }

    /// The end from outside the session, which is told so that the body hears the stream end.
    fn end(&mut self, why: Ended) {
        if self.ended.is_some() {
            return;
        }
        self.ended = Some(why);
        if let Some(s) = &mut self.session {
            s.abandon();
        }
        self.carry_out();
    }

    /// The bytes to write.
    pub fn pending(&self) -> &[u8] {
        &self.out
    }

    /// So many of them were written.
    pub fn written(&mut self, n: usize) {
        self.out.drain(..n.min(self.out.len()));
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        mem::take(&mut self.events)
    }

    /// Why it is over. Once nothing is pending the socket is to be read, and what comes thrown away,
    /// until the server closes it, for a moment at most: closed at once, the server takes it for a
    /// broken connection, and with something unread the system throws away what was written, a
    /// goodbye too. A server that does not take what is pending is closed as it is.
    pub fn ended(&self) -> Option<Ended> {
        self.ended
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::msg::{Format, Hello};
    use crate::noise::Wire;

    fn conn() -> (Conn, Vault) {
        let config = Config {
            wire: Wire::default(),
            hello: Hello {
                name: String::new(),
                product: String::new(),
                manufacturer: String::new(),
                version: String::new(),
                formats: vec![Format::MONO],
                buffer_capacity: 1,
                unpaired: true,
            },
            lead_ms: 0,
            min_buffer_ms: 0,
        };
        (Conn::new(config, 1, false, 0), Vault::generate().unwrap())
    }

    fn context(vault: &Vault, now: i64) -> Context<'_> {
        Context {
            now,
            vault,
            holder: None,
        }
    }

    const REQUEST: &str = "GET /sendspin HTTP/1.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
        Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n";
    const MASK: Option<[u8; 4]> = Some([1, 2, 3, 4]);

    #[test]
    fn the_request_and_the_first_frame_in_any_pieces() {
        let bytes = [
            REQUEST.as_bytes(),
            &ws::encode(Op::Ping, b"hey", MASK),
            &ws::encode(Op::Close, b"", MASK),
        ]
        .concat();
        for piece in [1, 7, REQUEST.len() - 1, REQUEST.len(), bytes.len()] {
            let (mut c, v) = conn();
            for b in bytes.chunks(piece) {
                c.on_bytes(b, &context(&v, 1));
            }
            let sent = String::from_utf8_lossy(c.pending()).into_owned();
            assert!(sent.starts_with("HTTP/1.1 101 "), "{piece}");
            assert!(sent.contains(r#"{"type":"client/init""#));
            assert!(sent.ends_with("\u{fffd}\x03hey\u{fffd}\0"), "{sent:?}");
            assert_eq!(c.ended(), Some(Ended::Peer));
        }
    }

    #[test]
    fn who_is_not_a_server_is_answered_and_left() {
        let (mut c, v) = conn();
        let browser = REQUEST.replace("Upgrade: w", "Origin: null\r\nUpgrade: w");
        c.on_bytes(browser.as_bytes(), &context(&v, 1));
        assert!(c.pending().starts_with(b"HTTP/1.1 403 "));
        assert!(matches!(c.ended(), Some(Ended::Refused(_))));
        c.on_bytes(REQUEST.as_bytes(), &context(&v, 1));
        assert!(c.session().is_none());
        // One that never finishes its request, a letter now and then.
        let (mut c, v) = conn();
        c.on_bytes(b"GET", &context(&v, OPENING_TIMEOUT - 2));
        c.tick(OPENING_TIMEOUT - 1);
        assert_eq!(c.next_tick(), Some(OPENING_TIMEOUT));
        c.tick(OPENING_TIMEOUT);
        assert_eq!(c.ended(), Some(Ended::Session(Why::TooSlow)));
        // A request without an end, all at once.
        let (mut c, v) = conn();
        c.on_bytes(&vec![b'a'; 1 << 20], &context(&v, 1));
        assert!(c.head.len() <= ws::MAX_HEAD);
        assert!(matches!(c.ended(), Some(Ended::Refused(_))));
    }

    #[test]
    fn before_the_handshake_only_small_messages() {
        let (mut c, v) = conn();
        c.on_bytes(REQUEST.as_bytes(), &context(&v, 1));
        // Refused on the length, before the rest is here.
        c.on_bytes(&[0x81, 0xFE, 0x10, 0x01], &context(&v, 1));
        assert!(matches!(c.ended(), Some(Ended::Frames(_))));
    }

    #[test]
    fn a_goodbye_ends_with_a_normal_closure() {
        let (mut c, v) = conn();
        c.on_bytes(REQUEST.as_bytes(), &context(&v, 1));
        c.with(|s| s.goodbye(crate::msg::Goodbye::Shutdown));
        assert!(c.pending().ends_with(&[0x88, 2, 0x03, 0xE8]));
    }

    #[test]
    fn a_server_that_does_not_read_is_left() {
        let (mut c, v) = conn();
        c.on_bytes(REQUEST.as_bytes(), &context(&v, 1));
        let pings = ws::encode(Op::Ping, &[0; 125], MASK).repeat(100);
        for _ in 0..30 {
            c.on_bytes(&pings, &context(&v, 1));
        }
        assert_eq!(c.ended(), Some(Ended::Gone));
        assert!(c.pending().len() <= MAX_PENDING);
    }
}
