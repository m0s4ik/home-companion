// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The `sendspin` thread: it waits in `poll` for the port, the connections, the announcement's child and
//! the handle's commands, and does what the sessions say. The playback thread never waits for it.
//!
//! It must not bring the body down with it: a panic ends its connections, and it starts afresh.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use ::sendspin::admit::{Refusals, Room, make_room};
use ::sendspin::conn::{Conn, Ended};
use ::sendspin::msg::{Controls, Format, Goodbye, Hello, MAX_NAME, Track, clip};
use ::sendspin::noise::Wire;
use ::sendspin::session::{Config, Context, Event as Heard, Why};
use ::sendspin::store::Store;
use audio::raw_micros;

use super::announce::{Announcer, PROGRAM};
use super::output::{BUFFER, Output, Why as Quiet};
use super::{
    CONSENT_FOR, Command, Event, Events, Now, Remote, STATE_FILE, SendspinCfg, Setup, Shown,
    Status, lock,
};

/// How long before its time the first audio must be here: the pcm may have to open first.
const LEAD_MS: u16 = 500;
/// How far ahead the server should keep us, for a Wi-Fi that stops for a moment.
const MIN_BUFFER_MS: u16 = 500;

/// How often the way home is looked at, in microseconds: the device's address may change.
const LOOK: i64 = 30_000_000;
/// The first wait after the port could not be opened, and the longest.
const RETRY: i64 = 5_000_000;
const MAX_RETRY: i64 = 300_000_000;
/// After our goodbye the server has this long to close.
const LINGER: i64 = 500_000;
/// Connections that are over and wait for that, at most.
const MAX_LINGERING: usize = 8;
/// Blocks wait for the output's clock: how often it is asked.
const PUMP: i64 = 10_000;
/// After a pause asked here the server has this long to stop, or it is left.
const OBEY: i64 = 3_000_000;
/// The port could not give a connection (no more file descriptors): it is left alone this long.
const DEAF: i64 = 1_000_000;

/// All that the thread is given.
pub(super) struct World {
    pub cfg: SendspinCfg,
    pub setup: Setup,
    pub player: audio::Player,
    pub events: Events,
    pub commands: Receiver<Command>,
    pub woken: UnixStream,
    pub shown: Arc<Shown>,
}

/// What the body wants: it outlives a panic.
struct Wanted {
    on: bool,
    volume: u8,
}

pub(super) fn run(world: World) {
    let mut wanted = Wanted {
        on: true,
        volume: world.setup.volume.min(100),
    };
    let mut wait = RETRY;
    loop {
        let started = raw_micros();
        let done = catch_unwind(AssertUnwindSafe(|| {
            Worker::new(&world, &mut wanted)?.work();
            io::Result::Ok(())
        }));
        world.shown.playing.store(false, Ordering::Relaxed);
        *lock(&world.shown.address) = None;
        let why = match done {
            Ok(Ok(())) => return,
            Ok(Err(e)) => format!("{STATE_FILE}: {e}"),
            Err(_) => "a bug (the panic above)".into(),
        };
        // Not only `Gone`: the panic may have taken a `Yield` with it.
        (world.events)(Event::Left);
        (world.events)(Event::Down);
        if raw_micros() - started > MAX_RETRY {
            wait = RETRY;
        }
        log::error!(event = "sendspin_error"; "Music Assistant: {why}; again in {} s", wait / 1_000_000);
        if !pause(&world, &mut wanted, wait) {
            return;
        }
        wait = (wait * 2).min(MAX_RETRY);
    }
}

/// Lets the time pass, minding the commands. False: to stop.
fn pause(world: &World, wanted: &mut Wanted, micros: i64) -> bool {
    let end = Instant::now() + Duration::from_micros(micros.unsigned_abs());
    loop {
        let left = end.saturating_duration_since(Instant::now());
        match world.commands.recv_timeout(left) {
            Ok(Command::Volume { percent, .. }) => wanted.volume = percent.min(100),
            Ok(Command::Yield) => {
                (world.events)(Event::Left);
            }
            Ok(Command::Enabled(on)) => wanted.on = on,
            Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => return false,
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => return true,
        }
    }
}

/// The way to Home Assistant, which is the home network.
struct Home {
    place: (String, u16),
    /// Its addresses, once found: IPv4 first, which every server speaks.
    found: Vec<SocketAddr>,
}

impl Home {
    /// The device's address there. Nothing is sent: connecting a UDP socket only picks the route.
    /// The name is looked up only while it is not known.
    fn address(&mut self) -> io::Result<SocketAddr> {
        if self.found.is_empty() {
            let (host, port) = &self.place;
            self.found = (host.as_str(), *port).to_socket_addrs()?.collect();
            self.found.sort_by_key(SocketAddr::is_ipv6);
        }
        let mut why = io::Error::from(ErrorKind::NotFound);
        for target in &self.found {
            let any: SocketAddr = if target.is_ipv4() {
                ([0, 0, 0, 0], 0).into()
            } else {
                ([0u16; 8], 0).into()
            };
            let way = UdpSocket::bind(any).and_then(|s| {
                s.connect(target)?;
                s.local_addr()
            });
            match way {
                Ok(a) => return Ok(a),
                Err(e) => why = e,
            }
        }
        self.found.clear();
        Err(why)
    }
}

/// A question to who is in front of the screen.
struct Question {
    server_id: String,
    name: String,
    /// While it is on the screen: until when it waits. What nobody could see is not a no.
    until: Option<i64>,
}

struct Peer {
    number: u64,
    socket: TcpStream,
    conn: Conn,
    /// Once it has the player.
    name: String,
    track: Track,
    controls: Controls,
    asked: Option<Question>,
    /// It is over; until when the server may take to close.
    until: Option<i64>,
    /// The socket is of no use any more.
    gone: bool,
}

/// Silence was asked here. What still comes is thrown away until the server, having stopped, starts
/// again, or Play is asked here too.
struct Hold {
    /// The server did stop: the next start is a new one.
    stopped: bool,
    /// Until when it may still not have.
    until: i64,
    /// When its last audio came.
    heard_at: i64,
}

struct Worker<'a> {
    world: &'a World,
    wanted: &'a mut Wanted,
    config: Config,
    store: Store,
    refusals: Refusals,
    home: Home,
    listener: Option<TcpListener>,
    /// The device's address the listener is on.
    listening: Option<SocketAddr>,
    look_at: i64,
    retry: i64,
    deaf_until: i64,
    announcer: Option<Announcer>,
    peers: Vec<Peer>,
    accepted: u64,
    output: Output,
    /// The connection whose stream is in the output.
    sounding: Option<u64>,
    hold: Option<Hold>,
    muted: bool,
    /// What the core knows.
    told: Option<Now>,
    told_status: Option<Status>,
    said_incompatible: bool,
    stopping: Option<i64>,
}

/// What `poll` waits for, in its order; then the peers.
struct Ready {
    woken: bool,
    calls: bool,
    announcer: bool,
    peers: Vec<bool>,
}

impl<'a> Worker<'a> {
    fn new(world: &'a World, wanted: &'a mut Wanted) -> io::Result<Worker<'a>> {
        let (cfg, setup) = (&world.cfg, &world.setup);
        let name = if cfg.name.is_empty() {
            &setup.name
        } else {
            &cfg.name
        };
        let config = Config {
            wire: Wire::default(),
            hello: Hello {
                name: clip(name, MAX_NAME).into(),
                product: "home-companion".into(),
                manufacturer: "home-companion".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                formats: vec![Format::MONO, Format::STEREO],
                buffer_capacity: BUFFER as u32,
                unpaired: true,
            },
            lead_ms: LEAD_MS,
            min_buffer_ms: MIN_BUFFER_MS,
        };
        let level = world.shown.level.clone();
        level.set(Quiet::Muted, false);
        level.set(Quiet::Held, false);
        let output = Output::new(world.player.clone(), cfg.output_latency_ms, level);
        Ok(Worker {
            world,
            wanted,
            config,
            store: Store::open(&setup.state_dir.join(STATE_FILE))?,
            refusals: Refusals::default(),
            home: Home {
                place: setup.home.clone(),
                found: Vec::new(),
            },
            listener: None,
            listening: None,
            look_at: i64::MIN,
            retry: RETRY,
            deaf_until: i64::MIN,
            announcer: None,
            peers: Vec::new(),
            accepted: 0,
            output,
            sounding: None,
            hold: None,
            muted: false,
            told: None,
            told_status: None,
            said_incompatible: false,
            stopping: None,
        })
    }

    /// Until it is told to stop.
    fn work(&mut self) {
        let mut buffer = vec![0; 16 * 1024];
        loop {
            let now = raw_micros();
            if self
                .stopping
                .is_some_and(|end| now >= end || self.peers.is_empty())
            {
                self.output.end();
                return;
            }
            if self.wanted.on && now >= self.look_at {
                self.look(now);
            }
            if let Some(a) = &mut self.announcer {
                a.tick(now);
            }
            // Before the wait: the port may just have opened, and nobody calls yet.
            self.tell();
            let ready = self.wait();
            if ready.woken {
                self.commands();
            }
            if ready.announcer
                && let Some(a) = &mut self.announcer
            {
                a.on_ready(raw_micros());
            }
            for (i, readable) in ready.peers.into_iter().enumerate() {
                self.serve(i, readable, &mut buffer);
            }
            if ready.calls {
                self.accept();
            }
            self.settle();
            self.end_questions();
            self.end_hold();
            self.write();
            // What the end of a connection brought.
            self.settle();
            self.output.pump();
        }
    }

    // --- Waiting ---

    fn wait(&mut self) -> Ready {
        let now = raw_micros();
        let poll = |fd: RawFd, events| libc::pollfd {
            fd,
            events,
            revents: 0,
        };
        // A negative descriptor is skipped.
        let deaf = now < self.deaf_until;
        let port = self.listener.as_ref().filter(|_| !deaf);
        let port = port.map_or(-1, |l| l.as_raw_fd());
        let child = self.announcer.as_ref().and_then(Announcer::fd);
        let mut fds = vec![
            poll(self.world.woken.as_raw_fd(), libc::POLLIN),
            poll(port, libc::POLLIN),
            poll(child.unwrap_or(-1), libc::POLLIN),
        ];
        fds.extend(self.peers.iter().map(|p| {
            let out = if p.conn.pending().is_empty() {
                0
            } else {
                libc::POLLOUT
            };
            poll(p.socket.as_raw_fd(), libc::POLLIN | out)
        }));

        let next = [
            self.wanted.on.then_some(self.look_at),
            deaf.then_some(self.deaf_until),
            self.announcer.as_ref().and_then(Announcer::next_tick),
            self.stopping,
            self.output.waits().then_some(now + PUMP),
            // The music may be over without a word: `tell` says so.
            self.output.until(now),
            self.hold.as_ref().filter(|h| !h.stopped).map(|h| h.until),
        ];
        let peers = self.peers.iter().flat_map(|p| {
            let asked = p.asked.as_ref().and_then(|q| q.until);
            [p.conn.next_tick(), asked, p.until]
        });
        let next = next.into_iter().chain(peers).flatten().min();
        // Rounded up: a millisecond late is better than a turn for nothing.
        let wait = next.map_or(-1, |t| {
            (t.saturating_sub(now).clamp(0, 60_000_000) / 1000 + 1) as i32
        });
        // SAFETY: the pointer and the length are those of the vector.
        unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, wait) };
        let ready = |f: &libc::pollfd| f.revents != 0;
        Ready {
            woken: ready(&fds[0]),
            calls: ready(&fds[1]),
            announcer: ready(&fds[2]),
            peers: fds[3..].iter().map(ready).collect(),
        }
    }

    // --- The port ---

    /// Listens where the home network is, there only; again elsewhere when the address changes.
    fn look(&mut self, now: i64) {
        let done = self.home.address().and_then(|mut a| {
            if self.listening.is_some_and(|l| l.ip() == a.ip()) {
                return Ok(());
            }
            if !httpd::is_private(a.ip()) {
                return Err(io::Error::other(
                    "the way to Home Assistant is not a home network",
                ));
            }
            a.set_port(self.world.cfg.port);
            // The old one first: it has the port.
            self.close_port();
            let listener = TcpListener::bind(a)?;
            listener.set_nonblocking(true)?;
            let a = listener.local_addr()?;
            log::info!(event = "sendspin", addr = a.to_string().as_str(); "Music Assistant: \"{}\" listens on {a}", self.config.hello.name);
            // On the loopback (a test, a simulator beside its Home Assistant) nobody could follow it.
            if !a.ip().is_loopback() {
                let name = &self.config.hello.name;
                self.announcer = Some(Announcer::new(Path::new(PROGRAM), name, a.port()));
            }
            self.listener = Some(listener);
            self.listening = Some(a);
            *lock(&self.world.shown.address) = self.listening;
            Ok(())
        });
        match done {
            Ok(()) => {
                self.retry = RETRY;
                self.look_at = now + LOOK;
            }
            // The network is away for a moment: the port stays for when it is back.
            Err(e) if self.listening.is_some() => {
                log::debug!("Music Assistant: the home network: {e}");
                self.look_at = now + LOOK;
            }
            Err(e) => {
                log::warn!(event = "sendspin_error"; "Music Assistant: not listening: {e}; again in {} s", self.retry / 1_000_000);
                self.look_at = now + self.retry;
                self.retry = (self.retry * 2).min(MAX_RETRY);
            }
        }
    }

    fn close_port(&mut self) {
        self.announcer = None;
        self.listener = None;
        self.listening = None;
        *lock(&self.world.shown.address) = None;
    }

    fn accept(&mut self) {
        let Some(listener) = &self.listener else {
            return;
        };
        let (socket, from) = match listener.accept() {
            Ok(a) => a,
            Err(e) if e.kind() == ErrorKind::WouldBlock => return,
            Err(e) => {
                log::debug!("Music Assistant: accept: {e}");
                self.deaf_until = raw_micros() + DEAF;
                return;
            }
        };
        if !httpd::is_private(from.ip()) {
            log::debug!("Music Assistant: a call from outside the home network: closed");
            return;
        }
        if socket.set_nonblocking(true).is_err() || socket.set_nodelay(true).is_err() {
            return;
        }
        let vault = self.store.vault();
        let open = self.peers.iter().enumerate();
        let open = open.filter(|(_, p)| p.until.is_none());
        let (places, seats): (Vec<_>, Vec<_>) = open.map(|(i, p)| (i, p.conn.seat(vault))).unzip();
        match make_room(&seats) {
            Room::Free => {}
            Room::Close(n) => {
                self.peers.remove(places[n]);
            }
            Room::None => return,
        }
        let (volume, now) = (self.wanted.volume, raw_micros());
        self.peers.push(Peer {
            number: self.accepted,
            socket,
            conn: Conn::new(self.config.clone(), volume, self.muted, now),
            name: String::new(),
            track: Track::default(),
            controls: Controls::default(),
            asked: None,
            until: None,
            gone: false,
        });
        self.accepted += 1;
    }

    // --- The connections ---

    fn serve(&mut self, i: usize, readable: bool, buffer: &mut [u8]) {
        let others = self.peers.iter().enumerate().filter(|(n, _)| *n != i);
        let holder = others.filter_map(|(_, p)| p.conn.session()?.holds()).next();
        let p = &mut self.peers[i];
        if readable {
            match p.socket.read(buffer) {
                Ok(n) if n > 0 => {
                    let context = Context {
                        now: raw_micros(),
                        vault: self.store.vault(),
                        holder: holder.as_ref(),
                    };
                    // After the end it throws them away.
                    p.conn.on_bytes(&buffer[..n], &context);
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                _ => {
                    p.conn.on_closed();
                    p.gone = true;
                }
            }
        }
        let now = raw_micros();
        if p.conn.next_tick().is_some_and(|t| t <= now) {
            p.conn.tick(now);
        }
    }

    /// Does what the sessions say, and what that brings.
    fn settle(&mut self) {
        loop {
            let mut quiet = true;
            for i in 0..self.peers.len() {
                for e in self.peers[i].conn.take_events() {
                    quiet = false;
                    self.on_event(i, e);
                }
            }
            if quiet {
                return;
            }
        }
    }

    fn on_event(&mut self, i: usize, e: Heard) {
        let number = self.peers[i].number;
        let mine = self.sounding == Some(number);
        match e {
            Heard::Admitted {
                name,
                paired,
                lost_pairing,
                ..
            } => {
                log::info!(event = "sendspin_server", state = "connected", paired = paired; "Music Assistant: \"{name}\" is here{}", if lost_pairing { " (its pairing is not known here any more)" } else { "" });
                self.peers[i].name = name;
                if !mine {
                    self.stop_audio();
                }
                for (n, other) in self.peers.iter_mut().enumerate() {
                    if n != i && other.conn.session().is_some_and(|s| s.holds().is_some()) {
                        other.conn.with(|s| s.goodbye(Goodbye::AnotherServer));
                    }
                }
            }
            Heard::Consent { server_id, name } => self.ask(i, server_id, name),
            Heard::LastServer(id) => kept(self.store.set_last_server(&id)),
            Heard::Unpaired(id) => kept(self.store.unpair(&id)),
            Heard::Start(f) => {
                if !mine {
                    self.stop_audio();
                }
                // Of the same stream, only if it had stopped.
                if self.hold.as_ref().is_some_and(|h| h.stopped) {
                    self.release();
                }
                self.sounding = Some(number);
                self.output.start(&f);
            }
            Heard::Audio { at, pcm } if mine => match &mut self.hold {
                Some(h) => h.heard_at = raw_micros(),
                None => self.output.audio(at, &pcm),
            },
            Heard::Clear(from) if mine => self.output.clear(from),
            Heard::End if mine => self.stop_audio(),
            Heard::Audio { .. } | Heard::Clear(_) | Heard::End => {}
            // The volume is the whole device's, the alarms' too: a server has a say in it only while its
            // music is what is heard.
            Heard::Volume(_) | Heard::Mute(_) if !(mine && self.music()) => self.tell_volume(),
            Heard::Volume(v) => {
                if (self.world.events)(Event::Volume(v)) {
                    self.wanted.volume = v;
                } else {
                    // It did not change: the server is told so.
                    self.tell_volume();
                }
            }
            Heard::Mute(on) => {
                self.muted = on;
                self.world.shown.level.set(Quiet::Muted, on);
            }
            Heard::OutputDelay(ms) => kept(self.store.set_output_delay(ms)),
            Heard::Track(t) => self.peers[i].track = t,
            Heard::Controls(c) => self.peers[i].controls = c,
            // Whether it plays is seen from its stream, which a pause may leave open.
            Heard::Group(g) if mine => match &mut self.hold {
                Some(h) if !g.playing => h.stopped = true,
                Some(h) if h.stopped => self.release(),
                _ => {}
            },
            Heard::Group(_) => {}
        }
    }

    /// Silence at once, and a pause for the server.
    fn hold(&mut self) {
        let sent = self.ask_server(Remote::Pause);
        if self.sounding.is_none() {
            // Nothing to hold back; the next music is not this one.
            self.release();
            return;
        }
        self.world.shown.level.set(Quiet::Held, true);
        self.output.clear(None);
        let now = raw_micros();
        self.hold.get_or_insert(Hold {
            stopped: false,
            until: if sent { now + OBEY } else { now },
            heard_at: now,
        });
    }

    fn release(&mut self) {
        self.hold = None;
        self.world.shown.level.set(Quiet::Held, false);
    }

    /// A server that goes on after a pause is left: the others of its group keep the music.
    fn end_hold(&mut self) {
        let now = raw_micros();
        let late = |h: &&mut Hold| !h.stopped && now >= h.until;
        let Some(h) = self.hold.as_mut().filter(late) else {
            return;
        };
        if h.until > h.heard_at + OBEY / 3 {
            // It sends nothing: it did stop, or it cannot be reached.
            h.stopped = true;
            return;
        }
        log::info!(event = "sendspin_leave", by = "pause"; "Music Assistant: it does not pause: out of the group");
        if let Some(p) = self.holder() {
            p.conn.with(|s| s.leave());
        }
        self.stop_audio();
    }

    /// Asks the server, if it takes it now.
    fn ask_server(&mut self, r: Remote) -> bool {
        let sent = self.holder().and_then(|p| p.conn.with(|s| s.remote(r)));
        if sent != Some(true) {
            log::info!(event = "sendspin_remote"; "Music Assistant: {r:?} is not taken now");
        }
        sent == Some(true)
    }

    fn stop_audio(&mut self) {
        self.sounding = None;
        self.release();
        self.output.end();
        // Before any event says so.
        self.world.shown.playing.store(false, Ordering::Relaxed);
    }

    /// There is music now, muted or not.
    fn music(&self) -> bool {
        self.output.until(raw_micros()).is_some()
    }

    fn tell_volume(&mut self) {
        let (volume, muted, now) = (self.wanted.volume, self.muted, raw_micros());
        for p in &mut self.peers {
            p.conn.with(|s| s.set_volume(volume, muted, now));
        }
    }

    /// Writes what there is and takes away the connections that are over.
    fn write(&mut self) {
        for p in &mut self.peers {
            while !p.gone && !p.conn.pending().is_empty() {
                match p.socket.write(p.conn.pending()) {
                    Ok(n) if n > 0 => p.conn.written(n),
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    _ => {
                        p.conn.on_closed();
                        p.gone = true;
                    }
                }
            }
        }
        let now = raw_micros();
        for i in 0..self.peers.len() {
            let p = &mut self.peers[i];
            if let (Some(why), None) = (p.conn.ended(), p.until) {
                p.until = Some(now + LINGER);
                self.on_end(i, why);
            }
        }
        // The others wait for the server to close, as `Conn::ended` says.
        self.peers.retain(|p| {
            let left = matches!(p.conn.ended(), Some(Ended::Peer | Ended::Gone))
                && p.conn.pending().is_empty();
            !p.gone && !left && p.until.is_none_or(|t| now < t)
        });
        let lingering = |p: &Peer| p.until.is_some();
        while self.peers.iter().filter(|p| lingering(p)).count() > MAX_LINGERING {
            let oldest = self.peers.iter().position(lingering);
            self.peers.remove(oldest.unwrap_or(0));
        }
        // An error seen only while writing takes the connection away with the end it had to tell.
        let here = |n: u64| self.peers.iter().any(|p| p.number == n);
        if self.sounding.is_some_and(|n| !here(n)) {
            self.stop_audio();
        }
    }

    fn on_end(&mut self, i: usize, why: Ended) {
        let name = &self.peers[i].name;
        if let Ended::Session(Why::Incompatible(what)) = why {
            // It calls again and again: once is enough.
            if !std::mem::replace(&mut self.said_incompatible, true) {
                log::warn!(event = "sendspin_incompatible"; "Music Assistant: a server of another version: {what}");
            }
        } else if name.is_empty() {
            log::debug!("Music Assistant: a connection is over: {why:?}");
        } else {
            log::info!(event = "sendspin_server", state = "gone"; "Music Assistant: \"{name}\" is gone: {why:?}");
        }
    }

    // --- The questions ---

    fn ask(&mut self, i: usize, server_id: String, name: String) {
        let now = raw_micros();
        if let Some(q) = self.asking(&server_id).and_then(|p| p.asked.take()) {
            // It called again, and its older connection goes: the question is the same.
            self.peers[i].asked = Some(q);
            return;
        }
        let refused = self.refusals.holds(&server_id, now);
        let question = Event::Consent {
            server_id: server_id.clone(),
            name: name.clone(),
        };
        if !refused && (self.world.events)(question) {
            self.peers[i].asked = Some(Question {
                server_id,
                name,
                until: None,
            });
            return;
        }
        if !refused {
            log::info!(event = "sendspin_consent", answer = "no"; "Music Assistant: \"{name}\" wants to play and nobody can say yes: no");
            self.refusals.add(&server_id, now);
        }
        self.peers[i].conn.with(|s| s.refuse(&server_id));
    }

    /// A question nobody answered in time is a no; so is one whose server went away with it on the
    /// screen, or calling again and again it would bring the question back each time.
    fn end_questions(&mut self) {
        let now = raw_micros();
        for p in &mut self.peers {
            let ended = p.conn.ended().is_some();
            let late = |q: &mut Question| ended || q.until.is_some_and(|t| now >= t);
            let Some(q) = p.asked.take_if(late) else {
                continue;
            };
            let server_id = q.server_id;
            if q.until.is_some() {
                log::info!(event = "sendspin_consent", answer = "none"; "Music Assistant: no answer about \"{}\": no", q.name);
                self.refusals.add(&server_id, now);
                p.conn.with(|s| s.refuse(&server_id));
            }
            (self.world.events)(Event::ConsentOver { server_id });
        }
    }

    /// The connection whose question is about this server.
    fn asking(&mut self, server_id: &str) -> Option<&mut Peer> {
        let asked = |p: &&mut Peer| p.asked.as_ref().is_some_and(|q| q.server_id == server_id);
        self.peers.iter_mut().find(asked)
    }

    fn answer(&mut self, server_id: &str, yes: bool) {
        let asking = self.asking(server_id);
        let Some(q) = asking.and_then(|p| p.asked.take()) else {
            return;
        };
        log::info!(event = "sendspin_consent", answer = if yes { "yes" } else { "no" }; "Music Assistant: \"{}\" {}", q.name, if yes { "may play here" } else { "may not play here" });
        if yes {
            kept(self.store.approve(server_id, &q.name));
        } else {
            self.refusals.add(server_id, raw_micros());
        }
        // Each does nothing to the connection of another server.
        for p in &mut self.peers {
            p.conn.with(|s| {
                if yes {
                    s.approve(server_id);
                } else {
                    s.refuse(server_id);
                }
            });
        }
    }

    fn forget(&mut self, server_id: &str) {
        let known = &self.store.vault().approved;
        let name = known.iter().find(|s| s.server_id == server_id);
        let name = name.map_or("", |s| &s.name);
        log::info!(event = "sendspin_consent", answer = "forgotten"; "Music Assistant: \"{name}\" may not play here any more");
        kept(self.store.forget(server_id));
        self.refusals.add(server_id, raw_micros());
        for p in &mut self.peers {
            p.conn.with(|s| {
                if s.holds().is_some_and(|h| h.server_id == server_id) {
                    s.goodbye(Goodbye::UserRequest);
                }
            });
        }
    }

    // --- The body ---

    fn commands(&mut self) {
        let mut bytes = [0; 64];
        while matches!((&self.world.woken).read(&mut bytes), Ok(64)) {}
        while let Ok(c) = self.world.commands.try_recv() {
            match c {
                Command::Remote(r) => {
                    if self.ask_server(r) && r == Remote::Play {
                        self.release();
                    }
                }
                Command::Pause => self.hold(),
                Command::Yield => {
                    if let Some(p) = self.holder() {
                        p.conn.with(|s| s.leave());
                    }
                    // The end of the stream, if there was one, comes with the next `settle`.
                    self.stop_audio();
                    self.told = None;
                    (self.world.events)(Event::Left);
                }
                Command::Volume { percent, by_hand } => {
                    self.wanted.volume = percent.min(100);
                    if by_hand && self.muted {
                        self.muted = false;
                        self.world.shown.level.set(Quiet::Muted, false);
                    }
                    self.tell_volume();
                }
                Command::Shown(id, on) => {
                    let until = on.then(|| raw_micros() + CONSENT_FOR.as_micros() as i64);
                    if let Some(q) = self.asking(&id).and_then(|p| p.asked.as_mut()) {
                        q.until = until;
                    }
                }
                Command::Answer(id, yes) => self.answer(&id, yes),
                Command::Enabled(on) => self.set_enabled(on),
                Command::Forget(id) => self.forget(&id),
                Command::Stop => {
                    self.wanted.on = false;
                    self.close_port();
                    self.dismiss(Goodbye::Shutdown);
                    self.stopping = Some(raw_micros() + LINGER);
                }
            }
        }
    }

    fn holder(&mut self) -> Option<&mut Peer> {
        let holds = |p: &&mut Peer| p.conn.session().is_some_and(|s| s.holds().is_some());
        self.peers.iter_mut().find(holds)
    }

    /// Everybody out.
    fn dismiss(&mut self, why: Goodbye) {
        for p in &mut self.peers {
            if p.conn.with(|s| s.goodbye(why)).is_none() {
                // Not even a request yet.
                p.gone = true;
            }
        }
    }

    fn set_enabled(&mut self, on: bool) {
        if self.wanted.on == on || self.stopping.is_some() {
            return;
        }
        self.wanted.on = on;
        log::info!(event = "sendspin_switch", on = on; "Music Assistant: {}", if on { "on" } else { "off" });
        if on {
            self.look_at = i64::MIN;
            self.retry = RETRY;
            // Somebody is at the switch: a server may ask again.
            self.refusals.clear();
        } else {
            self.close_port();
            self.dismiss(Goodbye::Shutdown);
        }
    }

    /// Tells the core what is playing, if it changed.
    fn tell(&mut self) {
        let sounds = self.output.sounds(raw_micros());
        self.world.shown.playing.store(sounds, Ordering::Relaxed);
        let next = self.now();
        if next != self.told {
            let e = next.clone().map_or(Event::Gone, Event::Now);
            (self.world.events)(e);
            self.told = next;
        }
        let listening = self.listening.is_some();
        let known = &self.store.vault().approved;
        let same = |t: &Status| t.listening == listening && t.servers == *known;
        if !self.told_status.as_ref().is_some_and(same) {
            let status = Status {
                listening,
                name: self.config.hello.name.clone(),
                servers: known.clone(),
            };
            (self.world.events)(Event::Status(status.clone()));
            self.told_status = Some(status);
        }
    }

    /// From the first audio of a server until it goes, or has nothing in its hands any more.
    fn now(&self) -> Option<Now> {
        let holds = |p: &&Peer| {
            let holds = p.conn.session().and_then(|s| s.holds());
            holds.is_some_and(|h| h.trusted)
        };
        let p = self.peers.iter().find(holds)?;
        let playing = self.sounding == Some(p.number) && self.hold.is_none();
        let paused = self.told.as_ref().is_some_and(|t| t.server == p.name);
        let paused = paused && p.track != Track::default();
        (playing || paused).then(|| Now {
            server: p.name.clone(),
            track: p.track.clone(),
            controls: p.controls,
            playing,
        })
    }
}

/// The disk may be full or read-only: the music goes on, and it is asked again after a restart.
fn kept(done: io::Result<()>) {
    if let Err(e) = done {
        log::warn!(event = "sendspin_store"; "Music Assistant: {STATE_FILE}: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(host: &str) -> Home {
        Home {
            place: (host.into(), 8123),
            found: Vec::new(),
        }
    }

    /// The server is gone and nobody could say it: its music does not go on.
    #[test]
    fn no_music_without_its_connection() {
        let dir = std::env::temp_dir().join(format!("home-companion-peer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = audio::AudioConfig {
            backend: audio::Backend::Null,
            realtime: false,
            ..Default::default()
        };
        let audio = audio::Audio::start(&cfg, Box::new(|_| {})).unwrap();
        let (_commands, taken) = std::sync::mpsc::channel();
        let cfg = SendspinCfg::default();
        let world = World {
            shown: Arc::new(Shown::new(cfg.duck)),
            cfg,
            setup: Setup {
                name: "Player".into(),
                state_dir: dir.clone(),
                home: ("127.0.0.1".into(), 8123),
                volume: 40,
            },
            player: audio.player(),
            events: Box::new(|_| true),
            commands: taken,
            woken: UnixStream::pair().unwrap().0,
        };
        let mut wanted = Wanted {
            on: true,
            volume: 40,
        };
        let mut w = Worker::new(&world, &mut wanted).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let socket = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let conn = Conn::new(w.config.clone(), 40, false, raw_micros());
        w.peers.push(Peer {
            number: 7,
            socket,
            conn,
            name: "Music".into(),
            track: Track::default(),
            controls: Controls::default(),
            asked: None,
            until: None,
            gone: true, // As `write` leaves it after an error.
        });
        w.sounding = Some(7);
        w.output.start(&Format::MONO);
        w.write();
        assert!(w.peers.is_empty() && w.sounding.is_none());
        assert_eq!(w.output.until(raw_micros()), None);
        audio.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_home_network_is_where_home_assistant_is() {
        let mut h = home("127.0.0.1");
        assert!(h.address().unwrap().ip().is_loopback());
        assert_eq!(h.found.len(), 1);
        // IPv4 first, whatever the order of the answer.
        h.found = vec![
            "[::1]:8123".parse().unwrap(),
            "127.0.0.1:8123".parse().unwrap(),
        ];
        h.found.sort_by_key(SocketAddr::is_ipv6);
        assert!(h.address().unwrap().is_ipv4());
        // No way there: the name is looked up again the next time.
        h.found = vec!["255.255.255.255:1".parse().unwrap()];
        assert!(h.address().is_err() && h.found.is_empty());
    }
}
