// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Music Assistant's player as the body runs it, called by the fake server of crates/sendspin: on this
//! machine only (nothing is announced on the loopback), the sound in a WAV file.

use std::io::{ErrorKind, Read};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use audio::{Audio, AudioConfig, Backend, raw_micros};
use home_companion::sendspin::{Event, Now, Remote, STATE_FILE, Sendspin, SendspinCfg, Setup};
use sendspin::fake_server::{Caller, FakeMa, ROLES, sine};
use sendspin::msg::Format;
use serde_json::{Value, json};

/// Blocks of 25 ms, as Music Assistant makes them.
const FRAMES: usize = 1200;
const RATE: f64 = 48_000.0;
const PATIENCE: Duration = Duration::from_secs(10);

fn dir(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("sendspin-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

struct World {
    dir: PathBuf,
    audio: Audio,
    player: Sendspin,
    events: Receiver<Event>,
}

fn cfg() -> SendspinCfg {
    SendspinCfg {
        enabled: true,
        port: 0, // A free one.
        duck: 0.25,
        ..SendspinCfg::default()
    }
}

fn start_audio(dir: &Path) -> Audio {
    let backend = Backend::File {
        capture: None,
        playback: Some(dir.join("out.wav")),
        realtime: true,
    };
    let cfg = AudioConfig {
        backend,
        realtime: false,
        volume: 1.0,
        ..AudioConfig::default()
    };
    Audio::start(&cfg, Box::new(|_| {})).unwrap()
}

fn start(
    cfg: &SendspinCfg,
    dir: &Path,
    audio: &Audio,
    listen: bool,
) -> Option<(Sendspin, Receiver<Event>)> {
    let setup = Setup {
        name: "Player".into(),
        state_dir: dir.into(),
        home: ("127.0.0.1".into(), 8123),
        volume: 40,
    };
    let (tell, events) = channel();
    let tell = Mutex::new(tell);
    let take = move |e| listen && tell.lock().unwrap().send(e).is_ok();
    Some((
        Sendspin::start(cfg, setup, audio.player(), Box::new(take))?,
        events,
    ))
}

impl World {
    /// `listen`: there is a core that takes the events.
    fn new(name: &str, listen: bool) -> World {
        let dir = dir(name);
        let audio = start_audio(&dir);
        let (player, events) = start(&cfg(), &dir, &audio, listen).unwrap();
        World {
            dir,
            audio,
            player,
            events,
        }
    }

    fn address(&self) -> SocketAddr {
        let end = Instant::now() + PATIENCE;
        loop {
            if let Some(a) = self.player.address() {
                return a;
            }
            assert!(Instant::now() < end, "it does not listen");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The next one, but for what the settings show ([`World::status`]).
    fn event(&self) -> Event {
        loop {
            match self.events.recv_timeout(PATIENCE).expect("an event") {
                Event::Status(_) => {}
                e => return e,
            }
        }
    }

    /// The names that may play here, as the settings show them next.
    fn status(&self) -> (bool, Vec<String>) {
        loop {
            if let Event::Status(s) = self.events.recv_timeout(PATIENCE).expect("a status") {
                assert_eq!(s.name, "Player");
                let names = s.servers.into_iter().map(|a| a.name);
                return (s.listening, names.collect());
            }
        }
    }

    /// The server that asks next.
    fn asks(&self) -> String {
        match self.event() {
            Event::Consent { server_id, .. } => server_id,
            other => panic!("{other:?}"),
        }
    }

    /// The next one, which is about what is playing.
    fn now(&self) -> Now {
        match self.event() {
            Event::Now(n) => n,
            other => panic!("{other:?}"),
        }
    }

    /// Calls, asks to play and is let in.
    fn playing(&self, name: &str) -> FakeMa {
        let mut ma = call(self.address(), name);
        match self.event() {
            Event::Consent { server_id, name: n } => {
                assert_eq!(n, name);
                self.player.answer(&server_id, true);
            }
            other => panic!("{other:?}"),
        }
        ma.expect("client/state").unwrap();
        ma
    }
}

fn call(to: SocketAddr, name: &str) -> FakeMa {
    let mut ma = FakeMa::call(to, Caller::named(name)).unwrap();
    ma.activate(&["playback"], Some(&ROLES)).unwrap();
    ma.group(true).unwrap();
    ma
}

/// With a no the player leaves the group as soon as there is something to hear.
fn refused(ma: &mut FakeMa) {
    ma.start_stream(&Format::MONO).unwrap();
    ma.expect("client/leave").unwrap();
}

/// Sends `n` blocks of a note from `start` on (the server's clock), some ahead of their time.
fn note(ma: &mut FakeMa, start: i64, n: u64) {
    for k in 0..n {
        let at = start + k as i64 * 25_000;
        let pcm = sine(&Format::MONO, 440.0, k * FRAMES as u64, FRAMES);
        ma.audio(at, &pcm).unwrap();
        let ahead = (at - ma.now() - 400_000).max(0);
        ma.idle(Duration::from_micros(ahead as u64)).unwrap();
    }
}

fn wait(ma: &mut FakeMa, until: i64) {
    let left = (until - ma.now()).max(0);
    ma.idle(Duration::from_micros(left as u64)).unwrap();
}

/// Until the player closes: its messages.
fn to_the_end(ma: &mut FakeMa) -> Vec<(String, Value)> {
    let end = Instant::now() + PATIENCE;
    let mut all = Vec::new();
    while Instant::now() < end {
        match ma.receive(Duration::from_secs(1)) {
            Ok(m) => all.extend(m),
            Err(e) if e.kind() == ErrorKind::ConnectionAborted => return all,
            Err(e) => panic!("{e}"),
        }
    }
    panic!("the player does not close: {all:?}");
}

fn goodbye(ma: &mut FakeMa) -> String {
    let all = to_the_end(ma);
    let last = all.last().expect("a goodbye");
    assert_eq!(last.0, "client/goodbye");
    last.1["reason"].as_str().unwrap().to_string()
}

fn left(wav: &Path) -> Vec<f64> {
    let mut r = hound::WavReader::open(wav).unwrap();
    let channels = r.spec().channels as usize;
    let all = r.samples::<i16>().map(|s| f64::from(s.unwrap()));
    all.step_by(channels).collect()
}

/// How loud the note is in this piece, and by how many frames it is late with respect to a note that
/// started at frame `start`.
fn measure(all: &[f64], start: f64, from: usize, n: usize) -> (f64, f64) {
    let turn = std::f64::consts::TAU * 440.0 / RATE;
    let (mut s, mut c) = (0.0, 0.0);
    for (k, v) in all[from..from + n].iter().enumerate() {
        let phase = turn * ((from + k) as f64 - start);
        s += v * phase.sin();
        c += v * phase.cos();
    }
    let level = 2.0 * s.hypot(c) / n as f64;
    (level, (-c).atan2(s) / turn)
}

/// The whole way: a yes, a note at its frame, lowered under the character, the title, the commands and
/// the volume both ways, the end.
#[test]
fn a_note_is_heard_at_its_frame() {
    let w = World::new("note", true);
    let mut ma = w.playing("Music");
    assert_eq!(ma.hello["name"], "Player");
    ma.start_stream(&Format::MONO).unwrap();
    let now = w.now();
    assert!(now.playing && now.server == "Music");

    let start = ma.now() + 800_000;
    // The same moment on this machine's clock: the two are read one after the other.
    let ahead = (0..100)
        .map(|_| {
            let (before, there, after) = (raw_micros(), ma.now(), raw_micros());
            (after - before, there - (before + after) / 2)
        })
        .min()
        .unwrap()
        .1;
    note(&mut ma, start, 60);
    assert!(w.player.playing());
    w.player.duck(true);
    wait(&mut ma, start + 60 * 25_000 - 350_000);
    for k in 60..90 {
        let pcm = sine(&Format::MONO, 440.0, k * FRAMES as u64, FRAMES);
        ma.audio(start + k as i64 * 25_000, &pcm).unwrap();
    }
    let title = ma.now();
    ma.title(title, "A440", "Nobody").unwrap();
    assert_eq!(w.now().track.title.as_deref(), Some("A440"));
    ma.controls(&["pause"]).unwrap();
    assert!(w.now().controls.pause);
    w.player.remote(Remote::Next);
    w.player.remote(Remote::Pause);
    let sent = ma.expect("client/command").unwrap();
    assert_eq!(sent["controller"]["command"], "pause");
    ma.volume(33).unwrap();
    assert_eq!(w.event(), Event::Volume(33));
    // The curve of the volume made it another one.
    w.player.set_volume_state(35, true);
    while ma.expect("client/state").unwrap()["player"]["volume"] != 35 {}
    wait(&mut ma, start + 90 * 25_000 + 200_000);
    let clock = w.audio.player().output_clock().unwrap();
    let first = clock.frame_at(start - ahead) as f64;
    ma.end_stream().unwrap();
    // The title stays: it is paused.
    let now = w.now();
    assert!(!now.playing && now.track.title.is_some());
    assert!(!w.player.playing());

    w.player.shutdown();
    assert_eq!(goodbye(&mut ma), "shutdown");
    w.audio.stop();
    let all = left(&w.dir.join("out.wav"));
    let at = |blocks: f64| (first + blocks * FRAMES as f64) as usize;
    assert!(all[..at(-0.1)].iter().all(|v| *v == 0.0), "before its time");
    // Within a millisecond, which is what the protocol asks, on a machine busy with other tests.
    for block in [1.0, 10.0, 25.0, 40.0] {
        let (level, late) = measure(&all, first, at(block), 1200);
        assert!((level - 3276.0).abs() < 60.0, "{block}: {level}");
        assert!(late.abs() < 48.0, "{block}: {late} frames late");
        eprintln!("block {block}: {late:.1} frames late");
    }
    let (level, late) = measure(&all, first, at(80.0), 1200);
    assert!((level - 819.0).abs() < 30.0, "under the character: {level}");
    assert!(late.abs() < 48.0, "{late} frames late");
    let after = &all[at(92.0)..];
    assert!(!after.is_empty() && after.iter().all(|v| *v == 0.0));
    let _ = std::fs::remove_dir_all(&w.dir);
}

/// Two seconds of a note, all at once.
fn ahead(ma: &mut FakeMa) {
    let start = ma.now() + 200_000;
    for k in 0..80 {
        let pcm = sine(&Format::MONO, 440.0, k * FRAMES as u64, FRAMES);
        ma.audio(start + k as i64 * 25_000, &pcm).unwrap();
    }
}

fn sounds(w: &World, want: bool) {
    let end = Instant::now() + PATIENCE;
    while w.player.playing() != want {
        assert!(Instant::now() < end, "playing: {}", !want);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A pause asked here is silence at once, also from a server that takes no notice; which is left then.
#[test]
fn a_pause_does_not_wait_for_the_server() {
    let w = World::new("deaf", true);
    let mut ma = w.playing("Deaf");
    ma.controls(&["play", "pause"]).unwrap();
    ma.start_stream(&Format::MONO).unwrap();
    ahead(&mut ma);
    sounds(&w, true);
    ma.idle(Duration::from_millis(500)).unwrap();
    w.player.pause();
    assert!(!w.player.playing());
    let clock = w.audio.player().output_clock().unwrap();
    let from = clock.frame_at(raw_micros() + 200_000) as usize;
    let asked = Instant::now();
    loop {
        ahead(&mut ma);
        assert!(!w.player.playing());
        let sent = ma.idle(Duration::from_millis(100)).unwrap();
        if sent.iter().any(|(kind, _)| kind == "client/leave") {
            break;
        }
        assert!(asked.elapsed() < PATIENCE, "it is not left");
    }
    assert!(asked.elapsed() > Duration::from_secs(2));
    drop(w.player);
    w.audio.stop();
    let all = left(&w.dir.join("out.wav"));
    assert!(all[..from].iter().any(|v| *v != 0.0));
    let late = all.iter().rposition(|v| *v != 0.0).unwrap();
    assert!(late < from && from < all.len(), "{late}, {from}");
    let _ = std::fs::remove_dir_all(&w.dir);
}

/// One that pauses but leaves its stream open, and even sends some more: silence until it plays again, or
/// Play is touched here.
#[test]
fn a_paused_stream_comes_back_when_it_is_played() {
    let w = World::new("open", true);
    let mut ma = w.playing("Open");
    ma.controls(&["play", "pause"]).unwrap();
    ma.start_stream(&Format::MONO).unwrap();
    ahead(&mut ma);
    sounds(&w, true);
    w.player.pause();
    ma.expect("client/command").unwrap();
    ma.group(false).unwrap();
    for _ in 0..35 {
        ahead(&mut ma);
        let sent = ma.idle(Duration::from_millis(100)).unwrap();
        assert!(sent.iter().all(|(kind, _)| kind != "client/leave"));
        assert!(!w.player.playing(), "it came back by itself");
    }
    w.player.remote(Remote::Play);
    let sent = ma.expect("client/command").unwrap();
    assert_eq!(sent["controller"]["command"], "play");
    ahead(&mut ma);
    sounds(&w, true);
    // The other way round: played again from there.
    w.player.pause();
    ma.expect("client/command").unwrap();
    ma.group(false).unwrap();
    ma.group(true).unwrap();
    ahead(&mut ma);
    sounds(&w, true);
    drop(w.player);
    w.audio.stop();
    let _ = std::fs::remove_dir_all(&w.dir);
}

/// A stream with nothing in it is not music.
#[test]
fn an_empty_stream_does_not_play() {
    let w = World::new("empty", true);
    let mut ma = w.playing("Empty");
    ma.start_stream(&Format::MONO).unwrap();
    assert!(w.now().playing);
    ma.idle(Duration::from_millis(300)).unwrap();
    assert!(!w.player.playing());
    ahead(&mut ma);
    sounds(&w, true);
    ma.idle(Duration::from_millis(2600)).unwrap();
    assert!(!w.player.playing(), "it is over, and nobody said so");
    drop(w.player);
    w.audio.stop();
    let _ = std::fs::remove_dir_all(&w.dir);
}

/// The volume is the whole device's: a server has it only while its music is here.
#[test]
fn an_idle_server_does_not_set_the_volume() {
    let w = World::new("idle", true);
    let mut ma = w.playing("Idle");
    let last = |ma: &mut FakeMa| {
        let all = ma.idle(Duration::from_millis(200)).unwrap();
        let mut states = all.into_iter().filter(|(kind, _)| kind == "client/state");
        states.next_back().expect("an answer").1["player"].clone()
    };
    ma.volume(100).unwrap();
    assert_eq!(last(&mut ma)["volume"], 40);
    let mute = json!({"player": {"command": "mute", "mute": true}});
    ma.send("server/command", mute).unwrap();
    assert_eq!(last(&mut ma)["muted"], false);
    ma.start_stream(&Format::MONO).unwrap();
    assert!(w.now().playing, "nothing was said of the volume");
    ahead(&mut ma);
    sounds(&w, true);
    ma.volume(33).unwrap();
    assert_eq!(w.event(), Event::Volume(33));
    assert_eq!(last(&mut ma)["volume"], 33);
    drop(w.player);
    w.audio.stop();
    let _ = std::fs::remove_dir_all(&w.dir);
}

/// Off, there is nothing at all.
#[test]
fn off_it_leaves_no_trace() {
    let dir = dir("off");
    let audio = start_audio(&dir);
    let off = SendspinCfg {
        enabled: false,
        ..cfg()
    };
    assert!(start(&off, &dir, &audio, true).is_none());
    assert!(!dir.join(STATE_FILE).exists());
    audio.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

/// With nobody to ask, the answer is no: nothing is heard, the volume stays, and the same server is
/// not asked about again.
#[test]
fn a_stranger_is_not_heard() {
    let w = World::new("stranger", false);
    for _ in 0..2 {
        let mut ma = call(w.address(), "Stranger");
        refused(&mut ma);
        let start = ma.now() + 100_000;
        note(&mut ma, start, 10);
        ma.volume(100).unwrap();
        ma.idle(Duration::from_millis(200)).unwrap();
        assert!(!w.player.playing());
    }
    let state = std::fs::read_to_string(w.dir.join(STATE_FILE)).unwrap();
    let state: Value = serde_json::from_str(&state).unwrap();
    assert_eq!(state["approved"], serde_json::json!([]));
    w.player.shutdown();
    w.audio.stop();
    assert!(left(&w.dir.join("out.wav")).iter().all(|v| *v == 0.0));
    let _ = std::fs::remove_dir_all(&w.dir);
}

/// A no on the screen; a question whose server goes away; an answer about somebody else.
#[test]
fn the_question_is_asked_once() {
    let w = World::new("question", true);
    let mut ma = call(w.address(), "One");
    let one = w.asks();
    w.player.answer("somebody else", true);
    w.player.answer(&one, false);
    refused(&mut ma);
    drop(ma);
    // Again: no question, but a no.
    refused(&mut call(w.address(), "One"));

    let ma = call(w.address(), "Two");
    let two = w.asks();
    w.player.shown(&two, true);
    std::thread::sleep(Duration::from_millis(100));
    drop(ma);
    assert_eq!(
        w.event(),
        Event::ConsentOver {
            server_id: two.clone()
        }
    );
    // Too late.
    w.player.answer(&two, true);
    refused(&mut call(w.address(), "Two"));

    // Switched off and on by hand: it may ask again.
    w.player.set_enabled(false);
    w.player.set_enabled(true);
    std::thread::sleep(Duration::from_millis(100));
    let _ma = call(w.address(), "Two");
    assert_eq!(w.asks(), two);
    drop(w.player);
    w.audio.stop();
    let _ = std::fs::remove_dir_all(&w.dir);
}

/// A question that nobody could see (the night, an alarm ringing) is not a no: it waits, and the
/// server may ask again.
#[test]
fn a_question_nobody_saw_is_not_a_no() {
    let w = World::new("unseen", true);
    let ma = call(w.address(), "One");
    let one = w.asks();
    drop(ma);
    let over = |id: &str| Event::ConsentOver {
        server_id: id.into(),
    };
    assert_eq!(w.event(), over(&one));

    let ma = call(w.address(), "One");
    assert_eq!(w.asks(), one);
    // On the screen, and off it again.
    w.player.shown(&one, true);
    w.player.shown(&one, false);
    std::thread::sleep(Duration::from_millis(100));
    drop(ma);
    assert_eq!(w.event(), over(&one));

    // Called again while it waits: still one question, and the yes is for the new connection.
    let _old = call(w.address(), "One");
    assert_eq!(w.asks(), one);
    let mut ma = call(w.address(), "One");
    std::thread::sleep(Duration::from_millis(100));
    w.player.answer(&one, true);
    ma.expect("client/state").unwrap();
    ma.start_stream(&Format::MONO).unwrap();
    assert!(w.now().playing);
    drop(w.player);
    w.audio.stop();
    let _ = std::fs::remove_dir_all(&w.dir);
}

/// What the settings show: whether a server can call, who may play; one forgotten is sent away and does
/// not ask again at once.
#[test]
fn the_settings_know_who_may_play() {
    let w = World::new("status", true);
    assert_eq!(w.status(), (true, vec![]));
    let mut one = w.playing("One");
    assert_eq!(w.status(), (true, vec!["One".to_string()]));
    let Some(id) = one_approved(&w.dir) else {
        panic!("nobody is approved");
    };
    w.player.forget("somebody else");
    w.player.forget(&id);
    assert_eq!(goodbye(&mut one), "user_request");
    assert_eq!(w.status(), (true, vec![]));
    refused(&mut call(w.address(), "One"));
    w.player.set_enabled(false);
    assert_eq!(w.status(), (false, vec![]));
    w.player.set_enabled(true);
    assert_eq!(w.status(), (true, vec![]));
    drop(w.player);
    w.audio.stop();
    let _ = std::fs::remove_dir_all(&w.dir);
}

/// The first server with a yes, in the file.
fn one_approved(dir: &Path) -> Option<String> {
    let state = std::fs::read_to_string(dir.join(STATE_FILE)).unwrap();
    let state: Value = serde_json::from_str(&state).unwrap();
    Some(state["approved"][0]["server_id"].as_str()?.to_string())
}

/// Another music, another server, the yes taken back, the switch: each with the right goodbye.
#[test]
fn who_has_to_go_is_told_why() {
    let w = World::new("goodbyes", true);
    let mut one = w.playing("One");
    one.start_stream(&Format::STEREO).unwrap();
    assert!(w.now().playing);
    w.player.yield_to_other();
    one.expect("client/leave").unwrap();
    assert_eq!(w.event(), Event::Left);

    // A stranger does not push in; one with a yes does, and it is heard.
    let mut two = call(w.address(), "Two");
    assert_eq!(goodbye(&mut two), "concurrent_attempt");
    w.player.forget(&one_approved(&w.dir).unwrap());
    assert_eq!(goodbye(&mut one), "user_request");
    let mut two = w.playing("Two");
    two.start_stream(&Format::MONO).unwrap();
    assert_eq!(w.now().server, "Two");
    // The yes to One was taken back: it has to ask, and cannot while Two is here.
    let mut one = call(w.address(), "One");
    assert_eq!(goodbye(&mut one), "concurrent_attempt");

    let before = w.address();
    w.player.set_enabled(false);
    assert_eq!(goodbye(&mut two), "shutdown");
    assert_eq!(w.event(), Event::Gone);
    assert_eq!(w.player.address(), None);
    assert_eq!(
        TcpStream::connect(before).unwrap_err().kind(),
        ErrorKind::ConnectionRefused
    );
    w.player.set_enabled(true);
    // It is known.
    let mut two = call(w.address(), "Two");
    two.expect("client/state").unwrap();
    two.start_stream(&Format::MONO).unwrap();
    assert!(w.now().playing);
    // The server disappears in the middle.
    drop(two);
    assert_eq!(w.event(), Event::Gone);
    assert!(!w.player.playing());
    drop(w.player);
    w.audio.stop();
    let _ = std::fs::remove_dir_all(&w.dir);
}

/// Who opens connections and says nothing does not keep a server out.
#[test]
fn silent_connections_make_room() {
    let w = World::new("silent", true);
    let mut silent: Vec<TcpStream> = (0..10)
        .map(|_| TcpStream::connect(w.address()).unwrap())
        .collect();
    let _ma = w.playing("Music");
    // Two of them at most are still open.
    let open = |s: &mut TcpStream| {
        s.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        matches!(s.read(&mut [0; 8]), Err(e)
            if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut))
    };
    let still = silent
        .iter_mut()
        .filter_map(|s| open(s).then_some(()))
        .count();
    assert!(still <= 2, "{still}");
    drop(w.player);
    w.audio.stop();
    let _ = std::fs::remove_dir_all(&w.dir);
}
