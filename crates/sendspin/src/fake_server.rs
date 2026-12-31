// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! A small Music Assistant for the tests and for `fake-ma`: it calls a player, does the server's half
//! of the opening and then sends what it is told to. It blocks, and has no limits against a hostile
//! player: it is not for anything else.
//!
//! It uses the same encryption and the same frames as the player, so it proves that the two halves
//! agree with each other and not that Music Assistant agrees with them. The idea of driving a
//! player from a script is that of hassmic's `tests/fake_ma_sendspin.py` (MIT, Julian Imhof), which does
//! it with the real library.

use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::conn::PATH;
use crate::keys::{Bytes32, Identity, Secret, from_base64, psk_id, random, sentinel, to_base64};
use crate::msg::{CONTROLLER, Format, METADATA, PLAYER, json_value, kind};
use crate::noise::{Initiator, MAX_NOISE, TAG, Transport, Wire};
use crate::ws::{self, Decoder, Message, Op};

/// How long it waits for an answer.
const PATIENCE: Duration = Duration::from_secs(10);

/// Every role the player has.
pub const ROLES: [&str; 3] = [PLAYER, CONTROLLER, METADATA];

/// Who calls and how.
#[derive(Debug, Clone)]
pub struct Caller {
    pub identity: Identity,
    pub name: String,
    /// The key it uses and what it says it is (`lt`, `pr`, `sn`).
    pub psk: (Secret, &'static str),
    /// Its clock is ahead of this machine's by this, in microseconds.
    pub ahead: i64,
}

impl Caller {
    /// A server that was never paired. The same name is always the same server.
    pub fn named(name: &str) -> Caller {
        let key = Sha256::digest(format!("fake-ma {name}"));
        Caller {
            identity: Identity::new(Secret::new(key.into())),
            name: name.to_string(),
            psk: (sentinel(), "sn"),
            ahead: 1_000_000_000,
        }
    }
}

fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

fn is_timeout(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

/// A connection to a player.
pub struct FakeMa {
    socket: TcpStream,
    frames: Decoder,
    caller: Caller,
    player: Bytes32,
    /// None only during the opening.
    transport: Option<Transport>,
    epoch: Instant,
    /// The payload of `client/hello`.
    pub hello: Value,
}

impl FakeMa {
    /// Calls a player and goes as far as its `client/hello`.
    pub fn call(address: impl ToSocketAddrs, caller: Caller) -> io::Result<FakeMa> {
        let mut socket = TcpStream::connect(address)?;
        socket.set_nodelay(true)?;
        let host = socket.peer_addr()?;
        let nonce: [u8; 16] = random().map_err(|_| io::Error::other("no random numbers"))?;
        let key = STANDARD.encode(nonce);
        write!(
            socket,
            "GET {PATH} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )?;
        socket.set_read_timeout(Some(PATIENCE))?;
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut b = [0];
            socket.read_exact(&mut b)?;
            head.push(b[0]);
        }
        let head = String::from_utf8_lossy(&head).into_owned();
        let accept = format!("Sec-WebSocket-Accept: {}\r\n", ws::accept_key(&key));
        if !head.starts_with("HTTP/1.1 101 ") || !head.contains(&accept) {
            return Err(invalid(format!("the player answered {head:?}")));
        }
        let mut ma = FakeMa {
            socket,
            frames: Decoder::new(false, MAX_NOISE),
            caller,
            player: [0; 32],
            transport: None,
            epoch: Instant::now(),
            hello: Value::Null,
        };
        ma.open()?;
        Ok(ma)
    }

    fn open(&mut self) -> io::Result<()> {
        let init = self.clear_text()?;
        let payload = json_value(init.as_bytes()).map_err(|e| invalid(e.0))?["payload"].take();
        let wire = Wire::default();
        if payload["suite"] != wire.suite() || payload["version"] != wire.version() {
            return Err(invalid("the player speaks another version"));
        }
        self.player = payload["client_id"]
            .as_str()
            .and_then(|id| wire.public_key(id))
            .ok_or(invalid("a malformed client_id"))?;
        let answer = json!({
            "payload": {"server_id": self.caller.identity.id(), "version": wire.version()},
            "type": "server/init",
        })
        .to_string();
        let psk = self.caller.psk.clone();
        let (one, initiator) = self.start_noise(&psk, &[init.as_bytes(), answer.as_bytes()])?;
        self.frame(Op::Text, answer.as_bytes())?;
        self.frame(Op::Text, crate::noise::handshake_json(&one).as_bytes())?;
        let two = self.clear_text()?;
        let two = json_value(two.as_bytes()).map_err(|e| invalid(e.0))?;
        self.finish_noise(&initiator, &psk.0, &two["payload"])?;

        self.send("server/hello", json!({"name": self.caller.name}))?;
        self.hello = self.expect("client/hello")?;
        Ok(())
    }

    fn start_noise(
        &self,
        psk: &(Secret, &'static str),
        prologue: &[&[u8]],
    ) -> io::Result<(Vec<u8>, Initiator)> {
        let meant = json!({"psk_id": to_base64(&psk_id(&psk.0)), "psk_category": psk.1});
        Initiator::start(
            Wire::default(),
            &self.caller.identity,
            &self.player,
            prologue,
            meant.to_string().as_bytes(),
        )
        .map_err(|e| invalid(format!("{e:?}")))
    }

    /// Reads the player's half; with the published key if it does not have the one we meant.
    fn finish_noise(&mut self, i: &Initiator, psk: &Secret, answer: &Value) -> io::Result<()> {
        let data = answer["data"]
            .as_str()
            .and_then(from_base64)
            .ok_or(invalid("not a Noise message"))?;
        let done = i
            .finish(psk, &data)
            .or_else(|_| i.finish(&sentinel(), &data));
        self.transport = Some(done.map_err(|e| invalid(format!("{e:?}")))?.1);
        Ok(())
    }

    /// New keys, inside the channel. A `server/activate` has to follow.
    pub fn change_keys(&mut self, psk: Secret, category: &'static str) -> io::Result<()> {
        let hash = *self.channel()?.hash();
        let psk = (psk, category);
        let (one, initiator) = self.start_noise(&psk, &[&hash])?;
        self.send("noise/handshake", json!({"data": to_base64(&one)}))?;
        // What the player had sent before it knew is let go.
        let answer = self.expect("noise/handshake")?;
        self.finish_noise(&initiator, &psk.0, &answer)
    }

    fn channel(&mut self) -> io::Result<&mut Transport> {
        self.transport
            .as_mut()
            .ok_or(invalid("before the handshake"))
    }

    /// The server's clock, in microseconds.
    pub fn now(&self) -> i64 {
        self.epoch.elapsed().as_micros() as i64 + self.caller.ahead
    }

    // --- Out ---

    /// Any frame, also a wrong one.
    pub fn frame(&mut self, op: Op, payload: &[u8]) -> io::Result<()> {
        let mask = random().map_err(|_| io::Error::other("no random numbers"))?;
        self.socket.write_all(&ws::encode(op, payload, Some(mask)))
    }

    /// Any message, encrypted: its type and the rest. A long one goes in pieces.
    pub fn plain(&mut self, text: &[u8]) -> io::Result<()> {
        let max = MAX_NOISE - TAG;
        if text.len() <= max {
            let sealed = self.channel()?.encrypt(text.to_vec());
            let sealed = sealed.map_err(|e| invalid(format!("{e:?}")))?;
            return self.frame(Op::Binary, &sealed);
        }
        let pieces: Vec<&[u8]> = text[1..].chunks(max - 3).collect();
        for (n, data) in pieces.iter().enumerate() {
            let last = u8::from(n + 1 == pieces.len());
            let head = if n == 0 {
                vec![kind::FRAGMENT, 2 | last, text[0]]
            } else {
                vec![kind::FRAGMENT, last]
            };
            self.plain(&[&head, *data].concat())?;
        }
        Ok(())
    }

    pub fn send(&mut self, kind: &str, payload: Value) -> io::Result<()> {
        // The payload first, as Music Assistant writes it.
        let text = format!(r#"{{"payload":{payload},"type":{}}}"#, Value::from(kind));
        self.plain(&[&[kind::JSON], text.as_bytes()].concat())
    }

    /// `server/activate`; without roles they stay as they were.
    pub fn activate(&mut self, activities: &[&str], roles: Option<&[&str]>) -> io::Result<()> {
        let mut payload = json!({"activities": activities});
        if let Some(r) = roles {
            payload["active_roles"] = json!(r);
        }
        self.send("server/activate", payload)
    }

    pub fn group(&mut self, playing: bool) -> io::Result<()> {
        let id = self.caller.identity.id();
        let state = if playing { "playing" } else { "stopped" };
        self.send(
            "group/update",
            json!({"playback_state": state, "group_id": id, "group_name": "Fake"}),
        )
    }

    pub fn start_stream(&mut self, f: &Format) -> io::Result<()> {
        let now = self.now();
        self.send(
            "stream/start",
            json!({
                "server_transmitted": now,
                "player": {"codec": "pcm", "sample_rate": f.sample_rate,
                    "channels": f.channels, "bit_depth": f.bit_depth},
            }),
        )
    }

    pub fn clear_stream(&mut self, from: Option<i64>) -> io::Result<()> {
        let mut payload = json!({"server_transmitted": self.now(), "roles": ["player"]});
        if let Some(t) = from {
            payload["from_timestamp"] = t.into();
        }
        self.send("stream/clear", payload)
    }

    pub fn end_stream(&mut self) -> io::Result<()> {
        self.send("stream/end", json!({"roles": ["player"]}))
    }

    /// An audio chunk whose first sample is to be heard at `at`, on the server's clock.
    pub fn audio(&mut self, at: i64, pcm: &[u8]) -> io::Result<()> {
        let ahead = (at - self.now()).clamp(0, u32::MAX.into()) as u32;
        let mut m = vec![kind::AUDIO];
        m.extend_from_slice(&at.to_be_bytes());
        m.extend_from_slice(&ahead.to_be_bytes());
        m.extend_from_slice(pcm);
        self.plain(&m)
    }

    pub fn volume(&mut self, percent: u8) -> io::Result<()> {
        self.send(
            "server/command",
            json!({"player": {"command": "volume", "volume": percent}}),
        )
    }

    /// A title that holds from `at`, on the server's clock.
    pub fn title(&mut self, at: i64, title: &str, artist: &str) -> io::Result<()> {
        self.send(
            "server/state",
            json!({"metadata": {"timestamp": at, "title": title, "artist": artist}}),
        )
    }

    pub fn controls(&mut self, commands: &[&str]) -> io::Result<()> {
        self.send(
            "server/state",
            json!({"controller": {"supported_commands": commands, "volume": 50,
                "muted": false, "repeat": "off", "shuffle": false}}),
        )
    }

    // --- In ---

    /// The next message, or None when `wait` is over. An error when the player closed.
    fn message(&mut self, wait: Duration) -> io::Result<Option<Message>> {
        let end = Instant::now() + wait;
        loop {
            if let Some(m) = self.frames.next().map_err(|e| invalid(e.0))? {
                match m {
                    Message::Ping(p) => self.frame(Op::Pong, &p)?,
                    Message::Pong => {}
                    Message::Close => return Err(io::ErrorKind::ConnectionAborted.into()),
                    m => return Ok(Some(m)),
                }
                continue;
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            self.socket.set_read_timeout(Some(left))?;
            let mut b = [0; 4096];
            match self.socket.read(&mut b) {
                Ok(0) => return Err(io::ErrorKind::ConnectionAborted.into()),
                Ok(n) => self.frames.push(&b[..n]),
                Err(e) if is_timeout(&e) => return Ok(None),
                Err(e) => return Err(e),
            }
        }
    }

    fn clear_text(&mut self) -> io::Result<String> {
        match self.message(PATIENCE)? {
            Some(Message::Text(t)) => Ok(t),
            other => Err(invalid(format!("not a text message: {other:?}"))),
        }
    }

    /// The next message of the player, its type and its payload. Its questions about the time are
    /// answered here and not given back.
    pub fn receive(&mut self, wait: Duration) -> io::Result<Option<(String, Value)>> {
        let end = Instant::now() + wait;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let sealed = match self.message(left)? {
                None => return Ok(None),
                Some(Message::Binary(b)) => b,
                Some(other) => return Err(invalid(format!("in clear: {other:?}"))),
            };
            let received = self.now();
            let text = self.channel()?.decrypt(sealed);
            let text = text.map_err(|e| invalid(format!("{e:?}")))?;
            let Some((&kind::JSON, json)) = text.split_first() else {
                return Err(invalid("not a JSON message"));
            };
            let mut m = json_value(json).map_err(|e| invalid(e.0))?;
            let payload = m["payload"].take();
            let kind = m["type"].as_str().unwrap_or_default().to_string();
            if kind != "client/time" {
                return Ok(Some((kind, payload)));
            }
            let transmitted = self.now();
            self.send(
                "server/time",
                json!({
                    "client_transmitted": payload["client_transmitted"],
                    "server_received": received,
                    "server_transmitted": transmitted,
                }),
            )?;
        }
    }

    /// The payload of the next message of this kind; the others are let go.
    pub fn expect(&mut self, kind: &str) -> io::Result<Value> {
        let end = Instant::now() + PATIENCE;
        while let Some((k, payload)) =
            self.receive(end.saturating_duration_since(Instant::now()))?
        {
            if k == kind {
                return Ok(payload);
            }
        }
        Err(invalid(format!("the player sent no {kind}")))
    }

    /// Lets time pass, answering what the player asks. Gives back what it sent.
    pub fn idle(&mut self, time: Duration) -> io::Result<Vec<(String, Value)>> {
        let end = Instant::now() + time;
        let mut all = Vec::new();
        while let Some(m) = self.receive(end.saturating_duration_since(Instant::now()))? {
            all.push(m);
        }
        Ok(all)
    }
}

/// A sine, 16 bits, the same in every channel: `frames` of it from frame `from`, at a tenth of the
/// full scale.
pub fn sine(f: &Format, hertz: f64, from: u64, frames: usize) -> Vec<u8> {
    let mut pcm = Vec::with_capacity(frames * f.frame_bytes());
    for n in from..from + frames as u64 {
        let turns = n as f64 * hertz / f64::from(f.sample_rate);
        let sample = ((turns * std::f64::consts::TAU).sin() * 3276.0).round() as i16;
        for _ in 0..f.channels {
            pcm.extend_from_slice(&sample.to_le_bytes());
        }
    }
    pcm
}
