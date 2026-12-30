// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Music Assistant's player (Sendspin, crates/sendspin): the loudspeaker as one of its players, in time
//! with the others.
//!
//! One thread, `sendspin` ([`worker`]), owns the port, the connections and the stream ([`output`]);
//! a child, `avahi-publish-service` ([`announce`]), tells the network. Off (`[sendspin] enabled`), as
//! it is by default, there is none of that: no port, no thread, no child, no file.
//!
//! **What it is to the core**: a handle ([`Sendspin`]) that takes commands and returns at once, and a
//! function that gets [`Event`]s and says whether somebody took them. When nobody does, an unknown
//! server that asks to play gets a no, and the volume stays as it was. It is started and stopped by the
//! switch in the settings ([`FromScreen::On`]); the configuration's `enabled` counts until that is touched.
//!
//! **Who gets in**: it listens only on the device's address on the home network, the one that leads to
//! Home Assistant, and only a private address may call. A server nobody said yes to on the screen
//! is connected but not heard.

pub mod announce;
mod output;
mod worker;

use std::io::Write;
use std::net::SocketAddr;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub use ::sendspin::msg::{Controls, Remote, Track};
pub use ::sendspin::store::Approved;

/// The identity and the servers with a yes, in the state directory.
pub const STATE_FILE: &str = "sendspin.json";
/// How long a server's question waits on the screen; then it is a no.
pub const CONSENT_FOR: Duration = Duration::from_secs(60);
/// The goodbyes take less than this.
const LEAVE_FOR: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SendspinCfg {
    /// Off: no port is opened and nothing is announced.
    pub enabled: bool,
    /// The TCP port the server calls (packaging/home-companion.nft has to let the home network in).
    pub port: u16,
    /// The name among Music Assistant's players ("" = the satellite's name).
    pub name: String,
    /// Music level while the character listens, thinks, speaks or rings (0..1).
    pub duck: f32,
    /// What the sound card does not say of its own delay (its DSP, the amplifier), in milliseconds:
    /// the music goes out this much earlier.
    pub output_latency_ms: u16,
}

impl Default for SendspinCfg {
    fn default() -> Self {
        SendspinCfg {
            enabled: false,
            port: ::sendspin::conn::PORT,
            name: String::new(),
            duck: 0.15,
            output_latency_ms: 0,
        }
    }
}

impl SendspinCfg {
    /// `taken`: the body's other ports.
    pub fn validate(&self, taken: &[u16]) -> Result<(), String> {
        if !(0.0..=1.0).contains(&self.duck) {
            return Err(format!("sendspin.duck = {}: 0.0 to 1.0", self.duck));
        }
        if self.output_latency_ms > 1000 {
            return Err(format!(
                "sendspin.output_latency_ms = {}: 0 to 1000",
                self.output_latency_ms
            ));
        }
        if self.enabled && (self.port == 0 || taken.contains(&self.port)) {
            return Err(format!(
                "sendspin.port = {}: a free TCP port, {} by default",
                self.port,
                ::sendspin::conn::PORT
            ));
        }
        Ok(())
    }
}

/// What the rest of the body gives it.
#[derive(Debug, Clone)]
pub struct Setup {
    /// The satellite's name.
    pub name: String,
    pub state_dir: PathBuf,
    /// Home Assistant's host and port: the way there is the home network.
    pub home: (String, u16),
    /// The volume now, in percent.
    pub volume: u8,
}

/// What is playing, or paused.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Now {
    /// The server's name.
    pub server: String,
    pub track: Track,
    /// What the server takes from [`Sendspin::remote`].
    pub controls: Controls,
    pub playing: bool,
}

/// What the core hears.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A server nobody knows wants to play here. It waits, unheard, until the question can be on the
    /// screen ([`Sendspin::shown`]); then for [`Sendspin::answer`], within [`CONSENT_FOR`].
    Consent { server_id: String, name: String },
    /// That question is over without an answer: the time passed, or the server left.
    ConsentOver { server_id: String },
    /// Something changed.
    Now(Now),
    /// Nothing to show any more.
    Gone,
    /// As [`Event::Gone`], and the answer to [`Sendspin::yield_to_other`]: what was said before it is
    /// of the music that left. There is one for each, whatever was playing.
    Left,
    /// The server set the volume, in percent. The one that comes out of it, if another, goes to
    /// [`Sendspin::set_volume_state`].
    Volume(u8),
    /// What the settings show of it changed.
    Status(Status),
    /// It stopped for an error, and starts again by itself: no question waits any more.
    Down,
}

/// What the settings show.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// The port is open: a server can call.
    pub listening: bool,
    /// The name among Music Assistant's players.
    pub name: String,
    /// Who may play here, the oldest yes first.
    pub servers: Vec<Approved>,
}

/// What the screen asks: always a finger on the device, never a voice nor the browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FromScreen {
    /// The switch in the settings, which keep it.
    On(bool),
    /// [`Sendspin::shown`].
    Shown(String, bool),
    /// [`Sendspin::answer`].
    Answer(String, bool),
    /// [`Sendspin::forget`].
    Forget(String),
}

/// Starts it when it is switched on after the body started, with the volume of then; None: it cannot.
pub type Starter = Box<dyn Fn(u8) -> Option<Sendspin> + Send>;

/// Gets the events, on the `sendspin` thread. False: nobody took it.
pub type Events = Box<dyn Fn(Event) -> bool + Send>;

#[derive(Debug)]
enum Command {
    Remote(Remote),
    Pause,
    Yield,
    Volume { percent: u8, by_hand: bool },
    Shown(String, bool),
    Answer(String, bool),
    Enabled(bool),
    Forget(String),
    Stop,
}

/// What the thread shows of itself.
struct Shown {
    /// Not only shown: the handle sets it too.
    level: Arc<output::Level>,
    playing: AtomicBool,
    address: Mutex<Option<SocketAddr>>,
}

impl Shown {
    fn new(duck: f32) -> Shown {
        Shown {
            level: Arc::new(output::Level::new(duck)),
            playing: AtomicBool::new(false),
            address: Mutex::new(None),
        }
    }
}

struct Inner {
    commands: Sender<Command>,
    /// A byte here wakes the thread.
    wake: UnixStream,
    shown: Arc<Shown>,
    /// Disconnected when the thread is over.
    over: Mutex<Receiver<()>>,
}

/// The handle. Cheap to clone; the last one dropped ends the thread, with the goodbyes.
#[derive(Clone)]
pub struct Sendspin(Arc<Inner>);

impl Sendspin {
    /// Starts the thread; None when it is off, or cannot start.
    pub fn start(
        cfg: &SendspinCfg,
        setup: Setup,
        player: audio::Player,
        events: Events,
    ) -> Option<Sendspin> {
        if !cfg.enabled {
            return None;
        }
        let started = Sendspin::spawn(cfg.clone(), setup, player, events);
        started
            .map_err(|e| log::warn!(event = "sendspin_error"; "Music Assistant: {e}: off"))
            .ok()
    }

    fn spawn(
        cfg: SendspinCfg,
        setup: Setup,
        player: audio::Player,
        events: Events,
    ) -> std::io::Result<Sendspin> {
        let (wake, woken) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        woken.set_nonblocking(true)?;
        let (commands, taken) = mpsc::channel();
        let (alive, over) = mpsc::channel();
        let shown = Arc::new(Shown::new(cfg.duck));
        let world = worker::World {
            cfg,
            setup,
            player,
            events,
            commands: taken,
            woken,
            shown: shown.clone(),
        };
        std::thread::Builder::new()
            .name("sendspin".into())
            .spawn(move || {
                let _alive: Sender<()> = alive;
                worker::run(world);
            })?;
        Ok(Sendspin(Arc::new(Inner {
            commands,
            wake,
            shown,
            over: Mutex::new(over),
        })))
    }

    /// Lower the music under the character (or bring it back), at once.
    pub fn duck(&self, on: bool) {
        self.0.shown.level.set(output::Why::Ducked, on);
    }

    /// Music is coming out of the speaker now.
    pub fn playing(&self) -> bool {
        self.0.shown.playing.load(Ordering::Relaxed) && !self.0.shown.level.is(output::Why::Held)
    }

    /// Where it listens, while it does.
    pub fn address(&self) -> Option<SocketAddr> {
        *lock(&self.0.shown.address)
    }

    /// Asks the server; what it does not take now ([`Now::controls`]) is let go.
    pub fn remote(&self, r: Remote) {
        self.0.send(Command::Remote(r));
    }

    /// Silence at once, whatever the server does or the network lets through; the server is asked to
    /// pause. It lasts until the server starts again after that, or [`Remote::Play`].
    pub fn pause(&self) {
        if self.playing() {
            self.0.shown.level.set(output::Why::Held, true);
        }
        self.0.send(Command::Pause);
    }

    /// Another music starts here: out of the group, which goes on without us. [`Event::Left`] follows.
    pub fn yield_to_other(&self) {
        self.0.send(Command::Yield);
    }

    /// The volume here: the server is told. `by_hand`: somebody here changed it, and wants to hear it: the
    /// server's mute is over.
    pub fn set_volume_state(&self, percent: u8, by_hand: bool) {
        self.0.send(Command::Volume { percent, by_hand });
    }

    /// The question of [`Event::Consent`] is on the screen now, and its time runs; or it had to leave it
    /// (something is ringing) and waits again. One that never was there is not a no.
    pub fn shown(&self, server_id: &str, on: bool) {
        self.0.send(Command::Shown(server_id.into(), on));
    }

    /// The answer to [`Event::Consent`]. It counts only for a question still open.
    pub fn answer(&self, server_id: &str, yes: bool) {
        self.0.send(Command::Answer(server_id.into(), yes));
    }

    /// Off, the port is closed and nothing is announced (the switch, or before a suspension).
    pub fn set_enabled(&self, on: bool) {
        self.0.send(Command::Enabled(on));
    }

    /// Takes back the yes to a server, which is sent away. It is as a no: calling again it does not ask
    /// at once.
    pub fn forget(&self, server_id: &str) {
        self.0.send(Command::Forget(server_id.into()));
    }

    /// Says goodbye and ends the thread; waits for it, a second and a half at most.
    pub fn shutdown(&self) {
        self.0.shutdown();
    }
}

impl Inner {
    fn send(&self, c: Command) {
        let _ = self.commands.send(c);
        // Full: it is waking up already.
        let _ = (&self.wake).write(&[1]);
    }

    fn shutdown(&self) {
        self.send(Command::Stop);
        let _ = lock(&self.over).recv_timeout(LEAVE_FOR);
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_unless_asked_and_its_values_have_limits() {
        let cfg = SendspinCfg::default();
        assert!(!cfg.enabled);
        assert_eq!(cfg.validate(&[cfg.port]), Ok(()), "off, any port will do");
        let on = SendspinCfg {
            enabled: true,
            ..cfg
        };
        assert_eq!(on.validate(&[10700]), Ok(()));
        assert!(on.validate(&[on.port]).is_err());
        let wrong = |f: fn(&mut SendspinCfg)| {
            let mut c = on.clone();
            f(&mut c);
            c.validate(&[]).is_err()
        };
        assert!(wrong(|c| c.port = 0));
        assert!(wrong(|c| c.duck = 1.5));
        assert!(wrong(|c| c.duck = f32::NAN));
        assert!(wrong(|c| c.output_latency_ms = 1001));
    }

    /// Whatever the thread is doing: here it is held in an event, as by a slow disk.
    #[test]
    fn the_music_goes_down_at_once() {
        let dir = std::env::temp_dir().join(format!("home-companion-duck-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let audio = audio::Audio::start(
            &audio::AudioConfig {
                backend: audio::Backend::Null,
                realtime: false,
                ..Default::default()
            },
            Box::new(|_| {}),
        )
        .unwrap();
        let (held, is_held) = mpsc::channel();
        let (free, freed) = mpsc::channel::<()>();
        let setup = Setup {
            name: "Player".into(),
            state_dir: dir.clone(),
            home: ("127.0.0.1".into(), 8123),
            volume: 40,
        };
        let cfg = SendspinCfg {
            enabled: true,
            port: 0,
            duck: 0.25,
            ..Default::default()
        };
        let hold = move |_| {
            let _ = held.send(());
            let _ = freed.recv();
            true
        };
        let s = Sendspin::start(&cfg, setup, audio.player(), Box::new(hold)).unwrap();
        is_held.recv_timeout(Duration::from_secs(10)).unwrap();
        s.duck(true);
        assert_eq!(s.0.shown.level.gain(), 0.25);
        s.duck(false);
        assert_eq!(s.0.shown.level.gain(), 1.0);
        drop(free);
        s.shutdown();
        audio.stop();
        let _ = std::fs::remove_dir_all(dir);
    }
}
