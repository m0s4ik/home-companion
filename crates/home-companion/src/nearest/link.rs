// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The way to the other devices: events on Home Assistant's bus, on a WebSocket of their own.
//!
//! The hub's connection is not used: it looks at what it has to send only every 100 ms, and what
//! it hears goes through the screen's thread. Here one thread reads and gives every message
//! straight to the core, and one writes as soon as the core asks.
//!
//! What cannot be sent at once is dropped, never kept for later: a claim is about a word just
//! heard, and without it this device answers by itself.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::wire::{EVENT, Msg, parse};
use crate::ha::ws::{self, Message, WebSocket};
use crate::ha::{Backoff, Endpoint, endpoint};

/// What comes from the link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Messages go and come from now on.
    Up,
    Down,
    Msg(Msg),
}

/// How the core reaches the other devices (Home Assistant's bus; a recorder in tests).
pub trait Link: Send {
    fn send(&self, m: Msg);
}

/// A ping this often, so that a connection that died without a word is noticed.
const PING_EVERY: Duration = Duration::from_secs(20);
/// Nothing heard for so long, not even the answer to a ping: it is dead.
const DEAD: Duration = Duration::from_secs(50);
/// A message that waited longer than this to be written is not worth sending.
const TOO_LATE: Duration = Duration::from_millis(300);
const TIMEOUT: Duration = Duration::from_secs(10);
/// The threads look this often whether they must stop.
const STOP_EVERY: Duration = Duration::from_millis(500);

/// The connection's writing half: whole frames only, from either thread (the reader answers the
/// server's pings).
type Pen = Arc<Mutex<TcpStream>>;

/// Where the writer writes now, and the id of its next message (None: no connection).
type Desk = Arc<Mutex<Option<(Pen, u64)>>>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The reader's stream.
struct Halves {
    from: TcpStream,
    to: Pen,
}

impl Read for Halves {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.from.read(buf)
    }
}

impl Write for Halves {
    /// All of it at once: a frame of the other thread cannot come in the middle.
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        lock(&self.to).write_all(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Through Home Assistant's bus.
pub struct HaWay {
    out: Sender<(Instant, Msg)>,
    stop: Arc<AtomicBool>,
}

impl Drop for HaWay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Link for HaWay {
    fn send(&self, m: Msg) {
        let _ = self.out.send((Instant::now(), m));
    }
}

impl HaWay {
    /// `url`: `[home_assistant] url`; `token` for it, asked at every connection. `on`: what comes,
    /// and when it came.
    pub fn start(
        url: &str,
        token: impl Fn() -> Result<String, String> + Send + 'static,
        on: impl Fn(Event, Instant) + Send + 'static,
    ) -> Result<HaWay, String> {
        HaWay::start_with(url, token, on, Duration::from_secs(2))
    }

    /// `first`: the first pause after a connection lost.
    fn start_with(
        url: &str,
        token: impl Fn() -> Result<String, String> + Send + 'static,
        on: impl Fn(Event, Instant) + Send + 'static,
        first: Duration,
    ) -> Result<HaWay, String> {
        let ep = endpoint(url)?;
        let (out, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let desk: Desk = Arc::new(Mutex::new(None));
        let spawn = |name: &str, f: Box<dyn FnOnce() + Send>| {
            std::thread::Builder::new()
                .name(name.into())
                .spawn(f)
                .map_err(|e| format!("{name}: {e}"))
        };
        let writes = desk.clone();
        spawn("nearest-write", Box::new(move || write_loop(rx, writes)))?;
        let stopped = stop.clone();
        let reads = move || read_loop(&ep, token, on, &desk, &stopped, first);
        spawn("nearest-read", Box::new(reads))?;
        Ok(HaWay { out, stop })
    }
}

/// Writes what the core sends, and the pings; ends with the [`HaWay`].
fn write_loop(rx: Receiver<(Instant, Msg)>, desk: Desk) {
    let mut pinged = Instant::now();
    loop {
        let next = rx.recv_timeout(PING_EVERY.saturating_sub(pinged.elapsed()));
        let frame = match next {
            Ok((at, _)) if at.elapsed() > TOO_LATE => {
                log::info!(event = "nearest_late"; "a message to the other devices waited too long: not sent");
                continue;
            }
            Ok((_, m)) => {
                json!({"type": "fire_event", "event_type": EVENT, "event_data": m.to_json()})
            }
            Err(RecvTimeoutError::Timeout) => {
                pinged = Instant::now();
                json!({"type": "ping"})
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let mut d = lock(&desk);
        let Some((pen, id)) = d.as_mut() else {
            continue;
        };
        let mut frame = frame;
        frame["id"] = (*id).into();
        *id += 1;
        let mask = (ws::random_u64() as u32).to_le_bytes();
        let frame = ws::encode_frame(0x1, frame.to_string().as_bytes(), mask);
        let mut pen = lock(pen);
        if pen.write_all(&frame).is_err() {
            // Perhaps half a frame went: the reader sees the end, says so and connects again.
            let _ = pen.shutdown(std::net::Shutdown::Both);
        }
    }
}

/// Why there is no link; what was already said of it is not said again.
#[derive(Debug, PartialEq, Eq, Clone)]
enum Lost {
    /// The linked user is no administrator: said once, however often it is tried again.
    Refused,
    Failed(String),
}

#[derive(Default)]
struct Told {
    refused: bool,
    last: Option<Lost>,
}

impl Told {
    /// To say now.
    fn news(&mut self, why: &Lost) -> bool {
        let known = match why {
            Lost::Refused => std::mem::replace(&mut self.refused, true),
            Lost::Failed(_) => self.last.as_ref() == Some(why),
        };
        self.last = Some(why.clone());
        !known
    }
}

fn read_loop(
    ep: &Endpoint,
    token: impl Fn() -> Result<String, String>,
    on: impl Fn(Event, Instant),
    desk: &Desk,
    stop: &AtomicBool,
    first: Duration,
) {
    let mut backoff = Backoff::new(first, Duration::from_secs(60));
    let mut told = Told::default();
    while !stop.load(Ordering::Relaxed) {
        let started = Instant::now();
        let r = token()
            .map_err(Lost::Failed)
            .and_then(|t| session(ep, &t, &on, desk, stop));
        if lock(desk).take().is_some() {
            on(Event::Down, Instant::now());
        }
        match r {
            Ok(()) => return,
            Err(why) if told.news(&why) => match why {
                Lost::Refused => {
                    log::warn!(event = "nearest_link", up = false, refused = true; "the other devices: Home Assistant refused; the linked user must be an administrator. This device answers by itself")
                }
                Lost::Failed(why) => {
                    log::info!(event = "nearest_link", up = false; "the other devices: {why}, retrying")
                }
            },
            Err(_) => {}
        }
        if started.elapsed() >= Duration::from_secs(60) {
            backoff.reset();
            told.last = None;
        }
        let until = Instant::now() + backoff.next_delay();
        while Instant::now() < until && !stop.load(Ordering::Relaxed) {
            let left = until.saturating_duration_since(Instant::now());
            std::thread::sleep(left.min(STOP_EVERY));
        }
    }
}

/// One connection; Ok: told to stop, Err: lost, or refused.
fn session(
    ep: &Endpoint,
    token: &str,
    on: &impl Fn(Event, Instant),
    desk: &Desk,
    stop: &AtomicBool,
) -> Result<(), Lost> {
    let lost = |e: io::Error| Lost::Failed(format!("{}:{}: {e}", ep.host, ep.port));
    let tcp = ws::dial(&ep.host, ep.port, TIMEOUT).map_err(lost)?;
    let pen: Pen = Arc::new(Mutex::new(tcp.try_clone().map_err(lost)?));
    let halves = Halves {
        from: tcp.try_clone().map_err(lost)?,
        to: pen.clone(),
    };
    let host = ws::host_header(&ep.host, ep.port);
    let mut ws = WebSocket::handshake(halves, &host, &ep.path).map_err(lost)?;
    ws.log_in(token, TIMEOUT).map_err(Lost::Failed)?;
    tcp.set_read_timeout(Some(STOP_EVERY)).map_err(lost)?;
    tcp.set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(lost)?;
    let subscribe = json!({"id": 1, "type": "subscribe_events", "event_type": EVENT});
    ws.send_text(&subscribe.to_string()).map_err(lost)?;
    let mut heard = Instant::now();
    let mut up = false;
    while !stop.load(Ordering::Relaxed) {
        let msg = ws.read().map_err(lost)?;
        let now = Instant::now();
        let text = match msg {
            Some(Message::Text(t)) => t,
            Some(Message::Close) => return Err(Lost::Failed("closed by Home Assistant".into())),
            None if now.duration_since(heard) > if up { DEAD } else { TIMEOUT } => {
                return Err(Lost::Failed("Home Assistant does not answer".into()));
            }
            None => continue,
        };
        heard = now;
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if let Some(m) = parse(&v) {
            on(Event::Msg(m), now);
        } else if !up && v["id"] == 1 && v["type"] == "result" {
            if v["success"] != true {
                return Err(Lost::Refused);
            }
            up = true;
            *lock(desk) = Some((pen.clone(), 2));
            log::info!(event = "nearest_link", up = true; "the other devices: connected to Home Assistant");
            on(Event::Up, now);
        }
    }
    ws.close();
    Ok(())
}

#[cfg(test)]
mod tests;
