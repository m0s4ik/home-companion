// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The way to the other devices, through the brain.

use super::*;

/// The rooms are asked again when something says that they changed ([`Link::ask_rooms`]), this
/// often all the same (one switched off tells nobody), and while the brain does not know them
/// yet.
pub(super) const ROOMS_EVERY: Duration = Duration::from_secs(600);

pub(super) const ROOMS_RETRY: Duration = Duration::from_secs(20);

/// Once more this long after a change: a Home Assistant that has just started (the power came
/// back) has the other satellites a while after itself.
pub(super) const ROOMS_AGAIN: Duration = Duration::from_secs(60);

/// Changes come in a row (an integration added: its device, its entities, its area): the rooms
/// are asked this long after one.
const ROOMS_SETTLE: Duration = Duration::from_secs(2);

/// The brain's `intercom.rooms` answer.
pub fn parse_rooms(v: &Value) -> Option<Vec<Peer>> {
    Some(
        v.get("rooms")?
            .as_array()?
            .iter()
            .filter_map(|r| {
                let name = crate::feeds::clean_text(r.get("name")?.as_str()?, 60);
                let entities: Vec<String> = r
                    .get("entities")?
                    .as_array()?
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|e| e.starts_with("assist_satellite.") && e.len() <= 255)
                    .map(String::from)
                    .collect();
                (!name.is_empty() && !entities.is_empty()).then_some(Peer { entities, name })
            })
            .take(32)
            .collect(),
    )
}

/// How the core reaches the other rooms (the brain; a recorder in tests).
pub trait Link: Send {
    /// This device's own satellite in Home Assistant ("" = not known yet).
    fn me(&self) -> String;
    /// A signal, in order with the others.
    fn signal(&self, req: Value);
    /// A recording; [`Cmd::Sent`] once it was played there, with the request's `call` and `id`.
    fn send(&self, req: Value, pcm: Vec<i16>);
    /// The other rooms again, `now` or once the changes are over: [`Cmd::Rooms`] when they are
    /// known.
    fn ask_rooms(&self, now: bool);
}

/// Through home-companion-brain's control socket.
pub struct BrainWay {
    socket: PathBuf,
    /// The setup's state, where the satellite's entity is.
    setup: PathBuf,
    signals: std::sync::mpsc::Sender<Value>,
    rooms: std::sync::mpsc::Sender<bool>,
    on: Arc<dyn Fn(Cmd) + Send + Sync>,
}

impl BrainWay {
    /// Also listens to the brain's `intercom` events. `on`: to the core.
    pub fn start(
        socket: PathBuf,
        setup: PathBuf,
        on: impl Fn(Cmd) + Send + Sync + 'static,
    ) -> BrainWay {
        let on: Arc<dyn Fn(Cmd) + Send + Sync> = Arc::new(on);
        let asks = on.clone();
        let (ask_rooms, rooms_asked) = std::sync::mpsc::channel::<bool>();
        let changed = ask_rooms.clone();
        crate::brain_link::subscribe_only(socket.clone(), &["intercom", "timer"], move |v| {
            if let Some((id, action, to)) = parse_ask(&v) {
                asks(Cmd::Ask { id, action, to });
            } else if let Some(timer) = parse_far_timer(&v) {
                asks(timer);
            } else if rooms_changed(&v) {
                let _ = changed.send(true);
            }
        });
        let (path, rooms) = (socket.clone(), on.clone());
        let _ = std::thread::Builder::new()
            .name("intercom-rooms".into())
            .spawn(move || {
                let mut told = String::new();
                let mut again = true;
                loop {
                    let r = ask_brain(
                        &path,
                        &json!({"cmd": "intercom.rooms"}),
                        &[],
                        Duration::from_secs(15),
                    );
                    let why = match r.map(|v| parse_rooms(&v)) {
                        Ok(Some(l)) => {
                            rooms(Cmd::Rooms(l));
                            String::new()
                        }
                        Ok(None) => "no rooms in the answer".into(),
                        Err(e) => e,
                    };
                    if why != told && !why.is_empty() {
                        log::info!(event = "intercom_rooms"; "intercom: the other rooms are not known: {why}");
                    }
                    let wait = rooms_wait(why.is_empty(), &mut again);
                    told = why;
                    match wait_to_ask(&rooms_asked, wait, ROOMS_SETTLE) {
                        Some(asked) => again |= asked,
                        None => return,
                    }
                }
            });
        let (tx, rx) = std::sync::mpsc::channel::<Value>();
        let path = socket.clone();
        let _ = std::thread::Builder::new()
            .name("intercom-signals".into())
            .spawn(move || {
                for req in rx {
                    let kind = req["kind"].as_str().unwrap_or("");
                    match send_to_brain(&path, &req, &[], Duration::from_secs(12)) {
                        Ok(()) => {
                            log::info!(event = "intercom_signal", sent = kind; "intercom: {kind} sent")
                        }
                        Err(e) => {
                            log::warn!(event = "intercom_signal", sent = kind; "intercom: {kind} not sent: {e}")
                        }
                    }
                }
            });
        BrainWay {
            socket,
            setup,
            signals: tx,
            rooms: ask_rooms,
            on,
        }
    }
}

impl Link for BrainWay {
    fn me(&self) -> String {
        crate::ha::setup::State::load(&self.setup).satellite
    }

    fn signal(&self, req: Value) {
        let _ = self.signals.send(req);
    }

    fn ask_rooms(&self, now: bool) {
        let _ = self.rooms.send(now);
    }

    fn send(&self, mut req: Value, pcm: Vec<i16>) {
        let (path, on) = (self.socket.clone(), self.on.clone());
        let call = req["call"].as_str().unwrap_or("").to_string();
        // Ours: the brain has no use for it.
        let id = req.as_object_mut().and_then(|r| r.remove("id"));
        let id = id.and_then(|v| v.as_u64()).unwrap_or(0);
        let r = std::thread::Builder::new()
            .name("intercom-send".into())
            .spawn(move || {
                let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
                req["cmd"] = json!("intercom.send");
                req["bytes"] = json!(bytes.len());
                let seconds = pcm.len() as f64 / 16_000.0;
                let t = Instant::now();
                // The brain tries again while Home Assistant plays something else there.
                let tries = if call.is_empty() { 200.0 } else { 30.0 };
                let within = Duration::from_secs_f64(seconds + 30.0 + tries);
                let r = send_to_brain(&path, &req, &bytes, within);
                match &r {
                    Ok(()) => log::info!(event = "intercom_sent", ok = true, seconds = seconds, took_s = t.elapsed().as_secs_f64(); "intercom: {seconds:.1} s of voice played there, after {:.1} s", t.elapsed().as_secs_f64()),
                    Err(e) => log::warn!(event = "intercom_sent", ok = false; "intercom: the voice was not played: {e}"),
                }
                on(Cmd::Sent {
                    call,
                    id,
                    ok: r.is_ok(),
                });
            });
        if let Err(e) = r {
            log::warn!("intercom thread: {e}");
        }
    }
}

/// How long until the rooms are asked by themselves; `again`: they changed, so once more soon
/// after they are known.
pub(super) fn rooms_wait(known: bool, again: &mut bool) -> Duration {
    if !known {
        ROOMS_RETRY
    } else if std::mem::take(again) {
        ROOMS_AGAIN
    } else {
        ROOMS_EVERY
    }
}

/// Until the rooms are to be asked again: `wait` from now (false), or at a request (true): at
/// once for one that says now, else `settle` after the first (the ones that come meanwhile are
/// the same one). None: nobody can ask any more.
pub(super) fn wait_to_ask(
    asked: &std::sync::mpsc::Receiver<bool>,
    wait: Duration,
    settle: Duration,
) -> Option<bool> {
    use std::sync::mpsc::RecvTimeoutError::{Disconnected, Timeout};
    match asked.recv_timeout(wait) {
        Ok(mut now) => {
            let until = Instant::now() + settle;
            while !now {
                match asked.recv_timeout(until.saturating_duration_since(Instant::now())) {
                    Ok(n) => now = n,
                    Err(_) => break,
                }
            }
            while asked.try_recv().is_ok() {}
            Some(true)
        }
        Err(Timeout) => Some(false),
        Err(Disconnected) => None,
    }
}

/// One request on a connection of its own, the samples after it.
fn send_to_brain(
    path: &std::path::Path,
    req: &Value,
    bytes: &[u8],
    within: Duration,
) -> Result<(), String> {
    ask_brain(path, req, bytes, within).map(|_| ())
}

/// The same, with the answer.
fn ask_brain(
    path: &std::path::Path,
    req: &Value,
    bytes: &[u8],
    within: Duration,
) -> Result<Value, String> {
    use std::io::{BufRead, Write};
    let io = |e: std::io::Error| e.to_string();
    let mut s = std::os::unix::net::UnixStream::connect(path).map_err(io)?;
    s.set_read_timeout(Some(within)).map_err(io)?;
    s.set_write_timeout(Some(Duration::from_secs(10)))
        .map_err(io)?;
    writeln!(s, "{req}").map_err(io)?;
    s.write_all(bytes).map_err(io)?;
    let mut line = String::new();
    std::io::BufReader::new(s)
        .read_line(&mut line)
        .map_err(io)?;
    let a: Value = serde_json::from_str(line.trim()).map_err(|_| "no answer".to_string())?;
    if a["ok"] == true {
        Ok(a)
    } else {
        Err(a["error"].as_str().unwrap_or("refused").to_string())
    }
}
