// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Background sounds (as GNOME's Blanket): rain, a fireplace, waves... looped and mixed, up to
//! four at once, each at its own level, with a sleep timer.
//!
//! # The contract (for the screen, the browser panel and the voice)
//!
//! **The sounds.** Twelve keys, in this default order: `rain`, `fireplace`, `storm`, `wind`,
//! `waves`, `stream`, `birds`, `summer-night`, `coffee-shop`, `train` (recordings,
//! `sounds/ambient/<key>.ogg`, credits in `sounds/ambient/CREDITS.md`), `white-noise`,
//! `pink-noise` (made here). A recording whose file is missing is not there at all: not in
//! the status, its key [`Refusal::Unknown`]. The screen's words for them are its own (locale).
//!
//! **Commands in, events out.** Everything goes to the core as
//! `CoreEvent::Ui(UiEvent::Sounds(sounds::Command))` (the screen, the panel and the voice send
//! the same thing); the core hands it to [`Sounds::command`], which returns at once. What comes
//! back is a [`sounds::Event`](Event), delivered to the core as `CoreEvent::Sounds(event)` and
//! forwarded to the screen as `UiCommand::Sounds(event)`:
//!
//! - `Event::Status(Status)`: every sound in the user's order (`key`, `on`, `level` 0-100), how
//!   many are `on`, `timer`, the sleep timer's time left (None: no timer), and `timer_minutes`,
//!   the minutes it was set to. Sent once at the
//!   start, after every command (even one that changed nothing, so a screen that drew a change
//!   ahead is put right), when a sound could not play, when the timer turns everything off, and
//!   while the timer counts each time its whole minutes left (rounded up) change: never more
//!   than once a second, the screen counts by minutes.
//! - `Event::Refused(Refusal)`, always followed by a `Status`: `TooMany` (a fifth sound:
//!   at most [`MAX_ON`]), `Unknown(key)`, `Unavailable(key)` (its file would not play, or broke
//!   while playing: it is off again), `NothingOn` (a timer with no sound on), `Disabled` (`[sounds] enabled = false`:
//!   then the core answers every command with it at once, and the screen's options say
//!   `sounds: false`), `NotSaved` (the levels or the order could not be written).
//!
//! Commands: `Toggle(key)`, `On(key)`, `Off(key)`, `Level { key, level }` (0-100, more is 100;
//! of a sound on or off: kept), `AllOff`, `Timer(Some(minutes))` (1 to [`state::MAX_TIMER_MINUTES`],
//! from now: started or started again; the screen offers 30/60/90), `Timer(None)` (cancelled),
//! `Order(keys)` (the new order; unknown keys left out, the ones not named keep their order
//! after). The timer fades everything out over its last [`TIMER_FADE`] and then turns it all
//! off; turning the last sound off ends it.
//!
//! **By voice.** The reflexes ("metti la pioggia", "togli il camino", "spegni i suoni fra
//! mezz'ora": core/reflexes.rs, `sounds_plan`) and the brain's `sounds` tool ([`asks`], a subscription
//! of its own to the brain) send the same commands; with the sounds off neither is offered.
//!
//! **What they are not.** Not the music: they never take it or let it go, never show as what
//! plays, and the radio and AirPlay play with them. They go down (the radio's way) while the
//! character listens, thinks, speaks (announcements too) or a timer or alarm rings
//! ([`Sounds::duck`]). Night and do not disturb leave them on. Stop in a conversation does not
//! touch them (nor the radio); Stop at home, where it pauses the music, turns them off when no
//! music sounds (core/talking.rs, `on_stop`), and so does a bare "stop" / "ferma" said to the device
//! (the music's pause reflex).
//!
//! **Where things live.** `settings.toml`, `[sounds]`: `order = [...]` and `[sounds.levels]`
//! (`rain = 70`...), written by the sounds a second after a change (unknown keys kept). What
//! is on is never saved: after a restart there is silence. `[sounds]` of home-companion.toml:
//! `enabled`, `duck`, `dir` (the recordings; "" = `sounds/ambient` beside the locales).
//!
//! # How it plays
//!
//! One thread and one mixer stream for all the sounds: the thread decodes each sound on
//! ([`looper`]: Ogg Vorbis, mono, 48 kHz, looped with a crossfade at the seam) or makes it
//! ([`noise`]), sums them ([`mix`]: every gain fades over [`FADE`]) and pushes the sum into
//! the stream, keeping [`QUEUE_LOW`] to [`QUEUE_LOW`] + [`CHUNK`] queued: the mixer paces it,
//! nothing grows. Why one stream: the cost is the decoding, the same either way; one thread
//! instead of four, one wake-up every [`TICK`], one buffer, sample-exact fades in our own
//! code, and one gain to duck. With nothing on the stream is closed and the thread sleeps
//! until a command (or the next save).

pub mod asks;
pub mod catalogue;
pub mod looper;
pub mod mix;
pub mod noise;
pub mod state;

use serde::{Deserialize, Serialize};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

pub use catalogue::Catalogue;
use state::Board;

/// The most sounds on at once.
pub const MAX_ON: usize = 4;
/// A sound's start, stop or level change.
pub const FADE: Duration = Duration::from_millis(300);
/// The sleep timer's fade at its end.
pub const TIMER_FADE: Duration = Duration::from_secs(10);
/// The sounds' rate: the mixer's own (the files are made at it).
pub const RATE: u32 = audio::OUTPUT_RATE;
/// Audio rendered at a time.
pub const CHUNK: Duration = Duration::from_millis(50);
/// The stream is topped up when it holds less than this (a change is heard this late at most,
/// plus a chunk).
pub const QUEUE_LOW: Duration = Duration::from_millis(400);
/// How often the thread looks while something sounds.
pub const TICK: Duration = Duration::from_millis(100);
/// A change of the levels or the order is written this long after (a slider moves a lot).
const SAVE_AFTER: Duration = Duration::from_secs(1);

/// `[sounds]` of home-companion.toml.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SoundsCfg {
    /// Off: no sounds (no thread, every command refused).
    pub enabled: bool,
    /// Their level while the character listens, thinks, speaks or rings (0..1).
    pub duck: f32,
    /// The recordings' directory; "" = `sounds/ambient` beside the locales (the repository's
    /// when run from the build tree).
    pub dir: String,
}

impl Default for SoundsCfg {
    fn default() -> Self {
        SoundsCfg {
            enabled: true,
            duck: 0.15,
            dir: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Toggle(String),
    On(String),
    Off(String),
    Level {
        key: String,
        level: u8,
    },
    AllOff,
    /// Minutes from now (Some), or cancelled (None).
    Timer(Option<u32>),
    Order(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    TooMany,
    Unknown(String),
    Unavailable(String),
    NothingOn,
    Disabled,
    NotSaved,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundStatus {
    pub key: String,
    pub on: bool,
    pub level: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    /// Every sound, in the user's order.
    pub sounds: Vec<SoundStatus>,
    /// How many are on.
    pub on: usize,
    /// The sleep timer's time left, in whole seconds rounded up.
    pub timer: Option<Duration>,
    /// The minutes the running sleep timer was set to (the screen lights that choice), by
    /// whoever set it: the screen, the voice or the brain. None with no timer.
    pub timer_minutes: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Status(Status),
    Refused(Refusal),
}

enum Msg {
    Changed,
    Save,
    Duck(bool),
    Stop,
}

struct Inner {
    board: Mutex<Board>,
    catalogue: Catalogue,
    settings: Option<crate::settings::Settings>,
    events: Box<dyn Fn(Event) + Send + Sync>,
    tx: Mutex<Option<Sender<Msg>>>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Inner {
    fn emit_status(&self) {
        let s = lock(&self.board).status(Instant::now());
        (self.events)(Event::Status(s));
    }

    fn send(&self, m: Msg) {
        if let Some(tx) = lock(&self.tx).as_ref() {
            let _ = tx.send(m);
        }
    }

    fn save(&self) {
        let Some(s) = &self.settings else { return };
        let (order, levels) = {
            let b = lock(&self.board);
            (b.order().to_vec(), b.levels().clone())
        };
        if !s.save_sounds(&order, &levels) {
            (self.events)(Event::Refused(Refusal::NotSaved));
            self.emit_status();
        }
    }

    /// Sounds that cannot play (would not open, or broke while playing): off again, each
    /// refused as unavailable, then the status.
    fn unavailable(&self, failed: Vec<&'static str>) {
        if failed.is_empty() {
            return;
        }
        {
            let mut b = lock(&self.board);
            for k in &failed {
                b.off(k);
            }
        }
        for k in failed {
            (self.events)(Event::Refused(Refusal::Unavailable(k.to_string())));
        }
        self.emit_status();
    }

    fn open(&self, key: &'static str) -> Option<Box<dyn mix::Source>> {
        let e = self.catalogue.get(key)?;
        // A seed of its own per sound (two noises on are not the same noise).
        let seed = key.bytes().fold(0x811c_9dc5u32, |h, b| {
            (h ^ b as u32).wrapping_mul(16_777_619)
        });
        match &e.kind {
            catalogue::Kind::White => Some(Box::new(noise::White::new(seed))),
            catalogue::Kind::Pink => Some(Box::new(noise::Pink::new(seed))),
            catalogue::Kind::File(p) => match looper::FileDecoder::open(p, RATE) {
                Ok(d) => Some(Box::new(looper::Looper::new(d, RATE))),
                Err(err) => {
                    log::warn!(event = "sounds_error", sound = key; "sounds: {err}");
                    None
                }
            },
        }
    }
}

/// The sounds: cheap to clone, every method returns at once.
#[derive(Clone)]
pub struct Sounds(Arc<Inner>);

impl Sounds {
    /// The sounds and their thread; `dir` holds the recordings, `events` gets what to show
    /// (from any thread). One `Status` comes at once.
    pub fn start(
        cfg: &SoundsCfg,
        dir: &std::path::Path,
        player: audio::Player,
        settings: Option<crate::settings::Settings>,
        events: impl Fn(Event) + Send + Sync + 'static,
    ) -> Sounds {
        let catalogue = Catalogue::load(dir);
        let keys: Vec<(&'static str, u8)> = catalogue
            .entries()
            .iter()
            .map(|e| (e.key, e.level))
            .collect();
        let (order, levels) = settings
            .as_ref()
            .map(|s| (s.sounds_order(), s.sounds_levels()))
            .unwrap_or_default();
        let (tx, rx) = std::sync::mpsc::channel();
        let inner = Arc::new(Inner {
            board: Mutex::new(Board::new(&keys, &order, &levels)),
            catalogue,
            settings,
            events: Box::new(events),
            tx: Mutex::new(Some(tx)),
            thread: Mutex::new(None),
        });
        let weak = Arc::downgrade(&inner);
        let duck = cfg.duck.clamp(0.0, 1.0);
        let t = std::thread::Builder::new()
            .name("sounds".into())
            .spawn(move || run(weak, rx, player, duck))
            .map_err(|e| log::warn!(event = "sounds_error"; "sounds: thread: {e}"))
            .ok();
        *lock(&inner.thread) = t;
        inner.emit_status();
        Sounds(inner)
    }

    pub fn status(&self) -> Status {
        lock(&self.0.board).status(Instant::now())
    }

    /// A sound is on (or the timer still fading it).
    pub fn sounding(&self) -> bool {
        lock(&self.0.board).any_on()
    }

    pub fn command(&self, c: Command) {
        let r = lock(&self.0.board).apply(&c, Instant::now());
        match r {
            Ok(ch) => {
                // A dragged level bar sends many: those at debug.
                if matches!(c, Command::Level { .. }) {
                    log::debug!(event = "sounds", command = format!("{c:?}").as_str(); "sounds: {c:?}");
                } else {
                    log::info!(event = "sounds", command = format!("{c:?}").as_str(); "sounds: {c:?}");
                }
                if ch.saved {
                    self.0.send(Msg::Save);
                }
                self.0.send(Msg::Changed);
            }
            Err(r) => {
                log::info!(event = "sounds_refused", command = format!("{c:?}").as_str(); "sounds: {c:?} refused: {r:?}");
                (self.0.events)(Event::Refused(r));
            }
        }
        self.0.emit_status();
    }

    /// Lower the sounds under the character (or bring them back).
    pub fn duck(&self, on: bool) {
        self.0.send(Msg::Duck(on));
    }

    /// Stops the thread (a pending save is written): returns in well under a second.
    pub fn shutdown(&self) {
        self.0.send(Msg::Stop);
        lock(&self.0.tx).take();
        if let Some(t) = lock(&self.0.thread).take() {
            let _ = t.join();
        }
    }
}

/// i16 little endian, saturated.
fn pcm_of(x: &[f32], out: &mut Vec<u8>) {
    out.clear();
    for &s in x {
        let v = (s * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
}

fn run(weak: Weak<Inner>, rx: Receiver<Msg>, player: audio::Player, duck: f32) {
    let mut mix = mix::Mix::new(RATE);
    let mut stream: Option<audio::Stream> = None;
    let mut ducked = false;
    let mut save_at: Option<Instant> = None;
    let mut buf = vec![0.0f32; RATE as usize * CHUNK.as_millis() as usize / 1000];
    let mut pcm = Vec::new();
    loop {
        let timeout = {
            let Some(inner) = weak.upgrade() else { break };
            let now = Instant::now();
            let (expired, minute) = {
                let mut b = lock(&inner.board);
                (b.expire(now), b.minute_tick(now))
            };
            if expired || minute {
                inner.emit_status();
            }
            if save_at.is_some_and(|t| t <= now) {
                save_at = None;
                inner.save();
            }
            let any_on = lock(&inner.board).any_on();
            if any_on || !mix.idle() {
                let s = stream.get_or_insert_with(|| {
                    let s = player.open_stream(audio::StreamFormat {
                        rate: RATE,
                        width: 2,
                        channels: 1,
                    });
                    s.set_gain(if ducked { duck } else { 1.0 });
                    s
                });
                while s.queued() < QUEUE_LOW {
                    let at = Instant::now() + s.queued();
                    let (targets, master) = lock(&inner.board).gains(at);
                    let failed = mix.set(&targets, master, &mut |k| inner.open(k));
                    inner.unavailable(failed);
                    if mix.idle() {
                        break;
                    }
                    mix.render(&mut buf);
                    // A recording that broke while playing: off, as one that would not open.
                    inner.unavailable(mix.take_failed());
                    pcm_of(&buf, &mut pcm);
                    if s.push(&pcm).is_err() {
                        break;
                    }
                }
                if mix.idle() && !lock(&inner.board).any_on() {
                    // Everything faded out: what is queued plays out, the stream closes.
                    stream.take();
                }
            }
            let now = Instant::now();
            let wake = [
                stream.is_some().then(|| now + TICK),
                lock(&inner.board).next_wake(now),
                save_at,
            ]
            .into_iter()
            .flatten()
            .min();
            wake.map(|w| w.saturating_duration_since(now))
        };
        let msg = match timeout {
            Some(t) => rx.recv_timeout(t),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match msg {
            Ok(Msg::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(Msg::Duck(d)) => {
                ducked = d;
                if let Some(s) = &stream {
                    s.set_gain(if d { duck } else { 1.0 });
                }
            }
            Ok(Msg::Save) => {
                save_at.get_or_insert(Instant::now() + SAVE_AFTER);
            }
            Ok(Msg::Changed) | Err(RecvTimeoutError::Timeout) => {}
        }
    }
    if save_at.is_some()
        && let Some(inner) = weak.upgrade()
    {
        inner.save();
    }
    if let Some(s) = stream.take() {
        s.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn null_audio() -> audio::Audio {
        audio::Audio::start(
            &audio::AudioConfig {
                backend: audio::Backend::Null,
                realtime: false,
                ..Default::default()
            },
            Box::new(|_| {}),
        )
        .unwrap()
    }

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("hc-sounds-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    type Got = Arc<Mutex<Vec<Event>>>;

    fn sounds_in(
        dir: &std::path::Path,
        files: &std::path::Path,
        a: &audio::Audio,
    ) -> (Sounds, Got) {
        let got: Got = Arc::new(Mutex::new(Vec::new()));
        let g = got.clone();
        let s = Sounds::start(
            &SoundsCfg::default(),
            files,
            a.player(),
            Some(crate::settings::Settings::in_dir(dir)),
            move |e| lock(&g).push(e),
        );
        (s, got)
    }

    fn wait_for(got: &Got, want: impl Fn(&Event) -> bool) -> bool {
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(5) {
            if lock(got).iter().any(&want) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    /// Four on, then stopped: the thread ends at once (well under a second), the levels are
    /// written; started again, nothing is on and the levels are what was set.
    #[test]
    fn a_restart_is_silence_and_shutdown_is_prompt() {
        let dir = tmp("restart");
        let a = null_audio();
        let (s, got) = sounds_in(&dir, &catalogue::repo_dir(), &a);
        assert!(matches!(&lock(&got)[0], Event::Status(st) if st.on == 0 && st.sounds.len() == 12));
        for k in ["rain", "fireplace", "white-noise", "pink-noise"] {
            s.command(Command::On(k.into()));
        }
        s.command(Command::Level {
            key: "rain".into(),
            level: 33,
        });
        s.command(Command::On("storm".into()));
        {
            let g = lock(&got);
            let n = g.len();
            assert_eq!(g[n - 2], Event::Refused(Refusal::TooMany));
            assert!(
                matches!(&g[n - 1], Event::Status(st) if st.on == 4),
                "the truth after"
            );
        }
        // Let it decode and play for a moment.
        std::thread::sleep(Duration::from_millis(600));
        assert!(s.sounding());
        let t0 = Instant::now();
        s.shutdown();
        assert!(
            t0.elapsed() < Duration::from_millis(500),
            "{:?}",
            t0.elapsed()
        );
        let (s, got) = sounds_in(&dir, &catalogue::repo_dir(), &a);
        let st = s.status();
        assert_eq!(st.on, 0, "silence after a restart");
        assert_eq!(
            st.sounds.iter().find(|x| x.key == "rain").unwrap().level,
            33
        );
        assert!(matches!(&lock(&got)[0], Event::Status(_)));
        s.shutdown();
        a.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A recording that will not decode: refused as unavailable when turned on, and off again.
    #[test]
    fn a_broken_file_is_unavailable() {
        let dir = tmp("broken");
        std::fs::write(dir.join("rain.ogg"), b"not an ogg file at all").unwrap();
        let a = null_audio();
        let (s, got) = sounds_in(&dir, &dir, &a);
        assert_eq!(s.status().sounds.len(), 3, "rain and the two noises");
        s.command(Command::On("rain".into()));
        assert!(wait_for(&got, |e| *e
            == Event::Refused(Refusal::Unavailable("rain".into()))));
        assert!(wait_for(
            &got,
            |e| matches!(e, Event::Status(st) if st.on == 0)
        ));
        s.command(Command::On("waves".into()));
        assert!(lock(&got).contains(&Event::Refused(Refusal::Unknown("waves".into()))));
        s.shutdown();
        a.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A timer of a minute counts on its own clock: the status says a minute left; cancelled,
    /// the sounds stay on.
    #[test]
    fn the_timer_is_told() {
        let dir = tmp("timer");
        let a = null_audio();
        let (s, got) = sounds_in(&dir, &dir, &a);
        s.command(Command::Timer(Some(30)));
        assert!(lock(&got).contains(&Event::Refused(Refusal::NothingOn)));
        s.command(Command::On("pink-noise".into()));
        s.command(Command::Timer(Some(1)));
        let t = s.status().timer.unwrap();
        assert!(
            t <= Duration::from_secs(60) && t >= Duration::from_secs(59),
            "{t:?}"
        );
        s.command(Command::Timer(None));
        assert!(s.status().timer.is_none() && s.sounding());
        s.command(Command::AllOff);
        assert!(!s.sounding());
        s.shutdown();
        a.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
