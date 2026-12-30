// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! A player without a loudspeaker: it does all that the protocol asks and prints what happens, one
//! JSON object a line. It is what tools/sendspin/against-aiosendspin.sh puts in front of the real
//! server library. It listens on this machine only.
//!
//! `log-player <port> <state file> <pcm file>`; every audio block is appended to the pcm file. It says
//! yes to every server. From its standard input, one a line: `volume <0-100>`, `mute <0|1>`,
//! `play`, `pause`, `next`, `previous`, `leave`. It ends when the input does.

use std::fs::File;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::path::Path;
use std::time::{Duration, Instant};

use sendspin::admit::{Room, make_room};
use sendspin::conn::Conn;
use sendspin::msg::{Format, Goodbye, Hello, Remote};
use sendspin::noise::Wire;
use sendspin::session::{Config, Context, Event};
use sendspin::store::Store;
use serde_json::{Value, json};

fn now() -> i64 {
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: the pointer is to a timespec of ours; this clock always exists on Linux.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC_RAW, &mut t) };
    t.tv_sec * 1_000_000 + t.tv_nsec / 1000
}

fn config() -> Config {
    Config {
        wire: Wire::default(),
        hello: Hello {
            name: "Log player".into(),
            product: "log-player".into(),
            manufacturer: "home-companion".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            formats: vec![Format::MONO, Format::STEREO],
            buffer_capacity: 512 * 1024,
            unpaired: true,
        },
        lead_ms: 300,
        min_buffer_ms: 300,
    }
}

fn say(connection: usize, what: &str, mut rest: Value) {
    rest["event"] = what.into();
    rest["connection"] = connection.into();
    rest["now"] = now().into();
    println!("{rest}");
}

struct Open {
    number: usize,
    socket: TcpStream,
    conn: Conn,
}

struct Player {
    store: Store,
    pcm: File,
    volume: (u8, bool),
    open: Vec<Open>,
}

impl Player {
    /// What the body would do with an event. True when this connection was given the player.
    fn on_event(&mut self, i: usize, e: Event) -> io::Result<bool> {
        let n = self.open[i].number;
        match e {
            Event::Admitted {
                name,
                paired,
                lost_pairing,
                ..
            } => {
                let rest = json!({"name": name, "paired": paired, "lost_pairing": lost_pairing});
                say(n, "admitted", rest);
                return Ok(true);
            }
            Event::Consent { server_id, name } => {
                say(n, "consent", json!({ "name": name }));
                self.store.approve(&server_id, &name)?;
                self.open[i].conn.with(|s| s.approve(&server_id));
            }
            Event::LastServer(id) => self.store.set_last_server(&id)?,
            Event::Unpaired(id) => {
                self.store.unpair(&id)?;
                say(n, "unpaired", json!({}));
            }
            Event::Start(f) => {
                let rest = json!({"channels": f.channels, "rate": f.sample_rate});
                say(n, "start", rest);
            }
            Event::Audio { at, pcm } => {
                self.pcm.write_all(&pcm)?;
                let rest = json!({"server_us": at.server_us, "local_us": at.local_us,
                    "bytes": pcm.len()});
                say(n, "audio", rest);
            }
            Event::Clear(from) => {
                say(n, "clear", json!({"from": from.map(|m| m.server_us)}));
            }
            Event::End => say(n, "end", json!({})),
            Event::Volume(v) => {
                self.volume.0 = v;
                say(n, "volume", json!({ "volume": v }));
            }
            Event::Mute(on) => {
                self.volume.1 = on;
                say(n, "mute", json!({ "mute": on }));
            }
            Event::OutputDelay(ms) => {
                self.store.set_output_delay(ms)?;
                say(n, "delay", json!({ "ms": ms }));
            }
            Event::Track(t) => {
                let rest = json!({"title": t.title, "artist": t.artist, "album": t.album});
                say(n, "track", rest);
            }
            Event::Controls(c) => {
                let rest = json!({"play": c.play, "pause": c.pause, "next": c.next,
                    "previous": c.previous});
                say(n, "controls", rest);
            }
            Event::Group(g) => say(n, "group", json!({"playing": g.playing, "name": g.name})),
        }
        Ok(false)
    }

    fn command(&mut self, line: &str) {
        let (word, value) = line.split_once(' ').unwrap_or((line, ""));
        let now = now();
        match word {
            "volume" => self.volume.0 = value.parse().unwrap_or(self.volume.0),
            "mute" => self.volume.1 = value == "1",
            _ => {}
        }
        let (volume, muted) = self.volume;
        for o in &mut self.open {
            let sent = o.conn.with(|s| {
                let remote = match word {
                    "play" => Remote::Play,
                    "pause" => Remote::Pause,
                    "next" => Remote::Next,
                    "previous" => Remote::Previous,
                    "leave" => return s.leave(),
                    _ => return s.set_volume(volume, muted, now),
                };
                if !s.remote(remote) {
                    log(&format!("{word}: not taken by the server"));
                }
            });
            if sent.is_none() {
                log("no session yet");
            }
        }
    }

    /// Reads what there is on a connection and does what follows.
    fn serve(&mut self, i: usize, buffer: &mut [u8]) -> io::Result<()> {
        let holder = self.open.iter().enumerate().filter(|(n, _)| *n != i);
        let holder = holder.filter_map(|(_, o)| o.conn.session()?.holds()).next();
        let o = &mut self.open[i];
        match o.socket.read(buffer) {
            Ok(0) => o.conn.on_closed(),
            Ok(n) => {
                let context = Context {
                    now: now(),
                    vault: self.store.vault(),
                    holder: holder.as_ref(),
                };
                o.conn.on_bytes(&buffer[..n], &context);
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(_) => o.conn.on_closed(),
        }
        if o.conn.next_tick().is_some_and(|t| t <= now()) {
            o.conn.tick(now());
        }
        // An answer to an event may make others.
        loop {
            let events = self.open[i].conn.take_events();
            if events.is_empty() {
                return Ok(());
            }
            for e in events {
                if self.on_event(i, e)? {
                    for (n, other) in self.open.iter_mut().enumerate() {
                        if n != i && other.conn.session().is_some_and(|s| s.holds().is_some()) {
                            other.conn.with(|s| s.goodbye(Goodbye::AnotherServer));
                        }
                    }
                }
            }
        }
    }

    /// Writes what there is; what is over is closed.
    fn write(&mut self) {
        self.open.retain_mut(|o| {
            while !o.conn.pending().is_empty() {
                match o.socket.write(o.conn.pending()) {
                    Ok(n) => o.conn.written(n),
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(_) => o.conn.on_closed(),
                }
            }
            let end = o.conn.ended().filter(|_| o.conn.pending().is_empty());
            if let Some(why) = end {
                hang_up(&o.socket);
                say(o.number, "closed", json!({"why": format!("{why:?}")}));
            }
            end.is_none()
        });
    }
}

/// Lets the server close first, for a moment, as [`Conn::ended`] says.
fn hang_up(mut socket: &TcpStream) {
    let _ = socket.set_nonblocking(false);
    let _ = socket.set_read_timeout(Some(Duration::from_millis(200)));
    let mut rest = [0; 4096];
    let end = Instant::now() + Duration::from_millis(500);
    while Instant::now() < end && matches!(socket.read(&mut rest), Ok(1..)) {}
}

fn log(what: &str) {
    eprintln!("log-player: {what}");
}

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [port, state, pcm] = &args[..] else {
        return Err(io::Error::other(
            "usage: log-player <port> <state file> <pcm file>",
        ));
    };
    let port: u16 = port.parse().map_err(io::Error::other)?;
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    listener.set_nonblocking(true)?;
    let mut player = Player {
        store: Store::open(Path::new(state))?,
        pcm: File::options().append(true).create(true).open(pcm)?,
        volume: (40, false),
        open: Vec::new(),
    };
    say(
        0,
        "ready",
        json!({"id": player.store.vault().identity.id()}),
    );

    let mut number = 0;
    let mut typed = Vec::new();
    let mut buffer = vec![0; 16 * 1024];
    loop {
        let input = |fd, out: bool| libc::pollfd {
            fd,
            events: libc::POLLIN | if out { libc::POLLOUT } else { 0 },
            revents: 0,
        };
        let mut fds = vec![input(0, false), input(listener.as_raw_fd(), false)];
        for o in &player.open {
            fds.push(input(o.socket.as_raw_fd(), !o.conn.pending().is_empty()));
        }
        let next = player.open.iter().filter_map(|o| o.conn.next_tick()).min();
        // Rounded up: a millisecond late is better than a turn for nothing.
        let wait = next.map_or(-1, |t| (t - now()).clamp(0, 60_000_000) / 1000 + 1) as i32;
        // SAFETY: the pointer and the length are those of the vector.
        unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, wait) };

        if fds[0].revents != 0 {
            let n = io::stdin().read(&mut buffer)?;
            if n == 0 {
                for o in &mut player.open {
                    o.conn.with(|s| s.goodbye(Goodbye::Shutdown));
                }
                player.write();
                return Ok(());
            }
            typed.extend_from_slice(&buffer[..n]);
            while let Some(end) = typed.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = typed.drain(..=end).collect();
                player.command(String::from_utf8_lossy(&line).trim());
            }
        }
        if let Ok((socket, _)) = listener.accept() {
            let vault = player.store.vault();
            let seats: Vec<_> = player.open.iter().map(|o| o.conn.seat(vault)).collect();
            let room = make_room(&seats);
            if let Room::Close(i) = room {
                let gone = player.open.remove(i);
                say(gone.number, "closed", json!({"why": "no room"}));
            }
            if room != Room::None {
                socket.set_nonblocking(true)?;
                socket.set_nodelay(true)?;
                let (volume, muted) = player.volume;
                let conn = Conn::new(config(), volume, muted, now());
                player.open.push(Open {
                    number,
                    socket,
                    conn,
                });
            }
            number += 1;
        }
        for i in 0..player.open.len() {
            player.serve(i, &mut buffer)?;
        }
        player.write();
    }
}
