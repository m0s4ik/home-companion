// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Music Assistant's music in the core: its turns with the radio, AirPlay and the background sounds, the
//! character over it, the commands and the volume. The real player, called by the fake server of
//! crates/sendspin on this machine; the radio's curl and AirPlay's UxPlay are scripts.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use audio::{Audio, AudioConfig, Backend, Player, raw_micros};
use common::{FakeReflex, frame};
use home_companion::airplay::{AirplayCfg, Music, MusicEvent, MusicSource, NowPlaying};
use home_companion::core::{
    Core, CoreConfig, CoreEvent, Deps, MicControl, Phase, Summary, UiCommand, UiEvent,
    sendspin_events,
};
use home_companion::radio::{self, Radio};
use home_companion::reflex::{ReflexEvent, Reflexes};
use home_companion::sendspin::{Event, FromScreen, Sendspin, SendspinCfg, Setup};
use home_companion::sounds::{self, Sounds};
use home_companion::volume::{Curve, Output, Volume, VolumeRequest};
use reflex::proto::Request;
use sendspin::fake_server::{Caller, FakeMa, ROLES, sine};
use sendspin::msg::Format;
use serde_json::json;

const PATIENCE: Duration = Duration::from_secs(10);
/// Blocks of 25 ms.
const FRAMES: usize = 1200;

fn script(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// What else there is in the device.
#[derive(Default)]
struct With {
    radio: bool,
    airplay: bool,
    sounds: bool,
    /// The way of the events in the body, which asks about a new server; else every server gets a yes.
    as_shipped: bool,
    /// Music Assistant's player is not there until it is switched on.
    off: bool,
}

struct Device {
    dir: PathBuf,
    core: Option<std::thread::JoinHandle<Summary>>,
    tx: Sender<CoreEvent>,
    ui: Receiver<UiCommand>,
    mic: Arc<MicControl>,
    out: Player,
    handle: Arc<OnceLock<Sendspin>>,
    asked: Arc<Mutex<Vec<Request>>>,
}

impl Device {
    fn new(name: &str, with: With) -> Device {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("sendspin-core-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, rx) = channel::<CoreEvent>();
        let (ui_tx, ui) = channel();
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
        let audio_tx = tx.clone();
        let to_core = move |e| drop(audio_tx.send(CoreEvent::Audio(e)));
        let audio = Audio::start(&cfg, Box::new(to_core)).unwrap();
        let server = wyoming::Server::start(
            wyoming::ServerConfig {
                bind: "127.0.0.1:0".parse().unwrap(),
                ..Default::default()
            },
            Box::new(|_| {}),
        )
        .unwrap();

        let handle: Arc<OnceLock<Sendspin>> = Arc::default();
        let (core, state, out) = (tx.clone(), dir.clone(), audio.player());
        let started = handle.clone();
        let as_shipped = with.as_shipped;
        let start: home_companion::sendspin::Starter = Box::new(move |volume| {
            let events = sendspin_events(core.clone());
            let yes = started.clone();
            let player = Sendspin::start(
                &SendspinCfg {
                    enabled: true,
                    port: 0, // A free one.
                    duck: 0.25,
                    ..SendspinCfg::default()
                },
                Setup {
                    name: "Player".into(),
                    state_dir: state.clone(),
                    home: ("127.0.0.1".into(), 8123),
                    volume,
                },
                out.clone(),
                Box::new(move |e| match (&e, yes.get()) {
                    (Event::Consent { server_id, .. }, Some(p)) if !as_shipped => {
                        p.answer(server_id, true);
                        true
                    }
                    _ => events(e),
                }),
            )?;
            let _ = started.set(player.clone());
            Some(player)
        });

        let asked = Arc::new(Mutex::new(Vec::new()));
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let reflexes = Reflexes::new(
            Box::new(FakeReflex(asked.clone())),
            &home_companion::config::ReflexesCfg::default(),
            repo.join("characters/alfred/grammar"),
            "en",
        );
        let curve = Curve {
            min_amp: 47,
            max_amp: 85,
            step: 5,
        };
        let mic = Arc::new(MicControl::default());
        let deps = Deps {
            presence: Default::default(),
            sender: server.sender(),
            player: audio.player(),
            recorder: None,
            ui: ui_tx,
            mic: mic.clone(),
            music: with
                .airplay
                .then(|| airplay(&dir, audio.player(), tx.clone())),
            sendspin: (!with.off).then(|| start(40)).flatten(),
            sendspin_start: Some(start),
            radio: with.radio.then(|| radio(&dir, audio.player(), tx.clone())),
            sounds: with.sounds.then(|| {
                let tx = tx.clone();
                Sounds::start(
                    &sounds::SoundsCfg::default(),
                    &sounds::catalogue::repo_dir(),
                    audio.player(),
                    None,
                    move |e| drop(tx.send(CoreEvent::Sounds(e))),
                )
            }),
            timers: home_companion::timers::Timers::in_memory(),
            alarms: home_companion::alarms::Alarms::in_memory(),
            settings: None,
            volume: Some(Volume::with_output(curve, Output::Memory(61), Some(40))),
            wake_stats: Arc::new(Mutex::new(None)),
            stop_flag: None,
            reflexes: Some(reflexes),
            voice: None,
            brain: None,
            intercom: None,
            nearest: None,
            server: Some(server),
            audio: Some(audio),
        };
        let out = deps.player.clone();
        let cfg = CoreConfig {
            locales_dir: repo.join("locales"),
            ..CoreConfig::default()
        };
        let core = std::thread::spawn(move || Core::new(cfg, deps).run(rx));
        Device {
            dir,
            core: Some(core),
            tx,
            ui,
            mic,
            out,
            handle,
            asked,
        }
    }

    fn player(&self) -> &Sendspin {
        self.handle.get().expect("the player")
    }

    fn send(&self, e: CoreEvent) {
        self.tx.send(e).unwrap();
    }

    fn touch(&self, e: UiEvent) {
        self.send(CoreEvent::Ui(e));
    }

    /// What the screen is told, until `want`.
    fn shown<T>(&self, what: &str, want: impl Fn(&UiCommand) -> Option<T>) -> T {
        let end = Instant::now() + PATIENCE;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let c = self.ui.recv_timeout(left).unwrap_or_else(|_| {
                panic!("not on the screen: {what}");
            });
            if let Some(t) = want(&c) {
                return t;
            }
        }
    }

    /// The music page shows this source, playing or not.
    fn music(&self, kind: MusicSource, playing: bool) -> NowPlaying {
        self.shown(&format!("{kind:?}, playing {playing}"), |c| match c {
            UiCommand::Music(Some(n)) if n.kind == kind && n.playing == playing => Some(n.clone()),
            _ => None,
        })
    }

    fn phase(&self, p: Phase) {
        self.shown(p.name(), |c| {
            matches!(c, UiCommand::View(v) if *v == p).then_some(())
        });
    }

    /// It is heard, or not, in a moment.
    fn sounds(&self, want: bool) {
        let end = Instant::now() + PATIENCE;
        while self.player().playing() != want {
            assert!(Instant::now() < end, "playing: {}", !want);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The last thing the screen was told about the music, if anything new.
    fn latest_music(&self) -> Option<Option<NowPlaying>> {
        let news = self.ui.try_iter().filter_map(|c| match c {
            UiCommand::Music(n) => Some(n),
            _ => None,
        });
        news.last()
    }

    /// A server that asks to play.
    fn call(&self) -> FakeMa {
        let end = Instant::now() + PATIENCE;
        let address = loop {
            if let Some(a) = self.player().address() {
                break a;
            }
            assert!(Instant::now() < end, "it does not listen");
            std::thread::sleep(Duration::from_millis(5));
        };
        let mut ma = FakeMa::call(address, Caller::named("Music")).unwrap();
        ma.activate(&["playback"], Some(&ROLES)).unwrap();
        ma.group(true).unwrap();
        ma
    }

    /// Music Assistant plays, and the music page says so.
    fn playing(&self) -> FakeMa {
        let mut ma = self.call();
        ma.expect("client/state").unwrap();
        ma.controls(&["play", "pause", "next", "previous"]).unwrap();
        ma.title(ma.now(), "A440", "Nobody").unwrap();
        ma.start_stream(&Format::MONO).unwrap();
        let end = Instant::now() + PATIENCE;
        // The title and the stream come one after the other.
        while self.music(MusicSource::Sendspin, true).title != "A440" {
            assert!(Instant::now() < end);
        }
        silence(&mut ma);
        self.sounds(true);
        ma
    }

    /// The end of the program, and what came out of the loudspeaker.
    fn quit(mut self) -> Vec<f64> {
        self.send(CoreEvent::Quit);
        let summary = self.core.take().unwrap().join().unwrap();
        assert_eq!(summary.exit_code, 0);
        let mut r = hound::WavReader::open(self.dir.join("out.wav")).unwrap();
        let channels = r.spec().channels as usize;
        let all = r.samples::<i16>().map(|s| f64::from(s.unwrap()));
        let all = all.step_by(channels).collect();
        let _ = std::fs::remove_dir_all(&self.dir);
        all
    }
}

fn radio(dir: &Path, player: Player, tx: Sender<CoreEvent>) -> Radio {
    let tone = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/radio/tone.ogg");
    let curl = dir.join("curl");
    script(
        &curl,
        &format!(
            "#!/bin/sh\ncase \"$*\" in\n\
             *gone.example*) exit 22 ;;\n\
             *news.example/feed*) while [ ! -e '{d}/feed' ]; do sleep 0.05; done\n\
             echo '<item><title>Nine</title><enclosure url=\"https://news.example/9.ogg\"/></item>'; exit 0 ;;\n\
             esac\nprintf 'HTTP/1.1 200 OK\\r\\nContent-Type: audio/ogg\\r\\n\\r\\n'\ncat '{t}' '{t}' '{t}'\nexec sleep 30\n",
            d = dir.display(),
            t = tone.display()
        ),
    );
    let curl = curl.to_str().unwrap().to_string();
    Radio::with_parts(
        &radio::RadioCfg::default(),
        player,
        Some(home_companion::settings::Settings::in_dir(dir)),
        radio::player::Opts {
            program: curl.clone(),
            ..Default::default()
        },
        home_companion::feeds::http::Curl::with_program(&curl),
        move |e| drop(tx.send(CoreEvent::Radio(e))),
    )
}

/// UxPlay: a phone that connects when there is a file `near`, and plays silence as soon as there is `phone`.
fn airplay(dir: &Path, player: Player, tx: Sender<CoreEvent>) -> Music {
    let uxplay = dir.join("uxplay");
    script(
        &uxplay,
        &format!(
            "#!/bin/sh\ncd '{}'\necho >> starts\nwhile [ ! -e phone ]; do sleep 0.05; [ ! -e near ] || {{ rm near; echo '@hc client Phone'; }}; done\nrm phone\necho '@hc client Phone'\nwhile :; do head -c 17640 /dev/zero >&3; sleep 0.1; done\n",
            dir.display()
        ),
    );
    let cfg = AirplayCfg {
        enabled: true,
        uxplay: uxplay.to_str().unwrap().into(),
        ..AirplayCfg::default()
    };
    Music::start(&cfg, "Player", dir, player, move |e| {
        drop(tx.send(CoreEvent::Music(e)))
    })
    .unwrap()
}

/// As Music Assistant does with a player that left: its stream ends, it is in a group that is still.
fn left(ma: &mut FakeMa) {
    ma.expect("client/leave").unwrap();
    ma.end_stream().unwrap();
    ma.group(false).unwrap();
}

/// Somebody plays on this player again from Music Assistant.
fn again(ma: &mut FakeMa) {
    ma.group(true).unwrap();
    ma.start_stream(&Format::MONO).unwrap();
    silence(ma);
}

/// Four seconds of a very quiet record, all at once.
fn silence(ma: &mut FakeMa) {
    let start = ma.now() + 300_000;
    for n in 0..160 {
        ma.audio(start + n * 25_000, &[0; 2 * FRAMES]).unwrap();
    }
}

/// No message of this kind for a while.
fn silent_about(ma: &mut FakeMa, kind: &str) {
    let all = ma.idle(Duration::from_millis(300)).unwrap();
    assert!(all.iter().all(|(k, _)| k != kind), "{all:?}");
}

fn play_radio(d: &Device) {
    d.touch(UiEvent::Radio(radio::Command::PlayUrl(
        "http://radio.example/live".into(),
    )));
}

#[test]
fn turns_with_the_radio() {
    let d = Device::new(
        "radio",
        With {
            radio: true,
            ..With::default()
        },
    );
    let mut ma = d.playing();
    play_radio(&d);
    d.music(MusicSource::Radio, true);
    left(&mut ma);
    assert!(!d.player().playing());
    // What Music Assistant says of its music now does not end the radio, nor hides it.
    ma.title(ma.now(), "Another", "Nobody").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(!matches!(d.latest_music(), Some(None)));
    assert!(d.mic.sounding());
    // The radio paused, the page's buttons are still its own.
    d.touch(UiEvent::MusicToggle);
    d.music(MusicSource::Radio, false);
    silent_about(&mut ma, "client/command");
    d.touch(UiEvent::MusicToggle);
    d.music(MusicSource::Radio, true);
    // The last one started wins, the other way round too.
    again(&mut ma);
    let n = d.music(MusicSource::Sendspin, true);
    assert_eq!(n.source, "Music");
    std::thread::sleep(Duration::from_millis(300));
    assert!(d.player().playing());
    // When it is over there is no radio under it.
    ma.end_stream().unwrap();
    d.music(MusicSource::Sendspin, false);
    d.quit();
}

/// The news asked while other music plays: it goes on while they are looked for, and when they are
/// not had; it ends when they are there.
#[test]
fn the_news_take_the_turn_when_they_are_there() {
    let d = Device::new(
        "news",
        With {
            radio: true,
            airplay: true,
            ..With::default()
        },
    );
    let news = |url: &str| {
        let source = radio::news::Source::by_hand(url, "N").unwrap();
        d.touch(UiEvent::Radio(radio::Command::NewsSource(source)));
        d.touch(UiEvent::Radio(radio::Command::News));
    };
    let mut ma = d.playing();
    news("https://gone.example/feed");
    d.music(MusicSource::Radio, true);
    d.music(MusicSource::Sendspin, true);
    assert!(d.player().playing());
    silent_about(&mut ma, "client/leave");
    news("https://news.example/feed");
    d.music(MusicSource::Radio, true);
    silent_about(&mut ma, "client/leave");
    assert!(d.player().playing());
    std::fs::write(d.dir.join("feed"), "").unwrap();
    left(&mut ma);
    assert!(!d.player().playing());

    // A phone: a new title of its own while they are looked for does not stop them.
    std::fs::write(d.dir.join("phone"), "").unwrap();
    d.music(MusicSource::AirPlay, true);
    std::fs::remove_file(d.dir.join("feed")).unwrap();
    news("https://news.example/feed");
    d.music(MusicSource::Radio, true);
    let song = |title: &str| {
        CoreEvent::Music(MusicEvent::Now(NowPlaying {
            title: title.into(),
            source: "Phone".into(),
            playing: true,
            ..Default::default()
        }))
    };
    d.send(song("Another"));
    std::thread::sleep(Duration::from_millis(300));
    assert!(!matches!(
        d.latest_music(),
        Some(Some(n)) if n.kind == MusicSource::AirPlay
    ));
    std::fs::write(d.dir.join("feed"), "").unwrap();
    let t0 = std::time::Instant::now();
    loop {
        let n = d.music(MusicSource::Radio, true);
        if n.title == "Nine" {
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(10));
    }
    d.quit();
}

#[test]
fn turns_with_airplay() {
    let d = Device::new(
        "airplay",
        With {
            airplay: true,
            ..With::default()
        },
    );
    let mut ma = d.playing();
    std::fs::write(d.dir.join("phone"), "").unwrap();
    assert_eq!(d.music(MusicSource::AirPlay, true).source, "Phone");
    left(&mut ma);
    assert!(!d.player().playing());

    again(&mut ma);
    d.music(MusicSource::Sendspin, true);
    // The phone's session is over, and its end does not take the page from the one that plays.
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(d.latest_music(), None);
    assert!(d.player().playing());
    silent_about(&mut ma, "client/leave");

    // A mirrored screen has its own sound.
    let video = Some(("Phone".into(), d.dir.join("video")));
    d.send(CoreEvent::Music(MusicEvent::Mirror(video)));
    left(&mut ma);
    d.quit();
}

/// What the phone said just before its session was ended does not end the music that ended it.
#[test]
fn late_news_of_airplay_ends_nothing() {
    let d = Device::new(
        "late",
        With {
            airplay: true,
            ..With::default()
        },
    );
    let mut ma = d.playing();
    std::fs::write(d.dir.join("phone"), "").unwrap();
    let phone = d.music(MusicSource::AirPlay, true);
    left(&mut ma);
    ma.idle(Duration::from_millis(200)).unwrap();
    let now = home_companion::sendspin::Now {
        server: "Music".into(),
        playing: true,
        ..Default::default()
    };
    d.send(CoreEvent::Sendspin(Event::Now(now)));
    d.send(CoreEvent::Music(MusicEvent::Now(phone)));
    std::thread::sleep(Duration::from_millis(500));
    let last = d.latest_music().flatten().expect("a music");
    assert_eq!((last.kind, last.playing), (MusicSource::Sendspin, true));
    // Its next session is news again.
    std::fs::write(d.dir.join("phone"), "").unwrap();
    d.music(MusicSource::AirPlay, true);
    d.quit();
}

/// A new title is not a new start: a phone that is only connected stays.
#[test]
fn a_new_title_does_not_send_the_phone_away() {
    let d = Device::new(
        "title",
        With {
            airplay: true,
            ..With::default()
        },
    );
    let mut ma = d.playing();
    std::fs::write(d.dir.join("near"), "").unwrap();
    std::thread::sleep(Duration::from_millis(400));
    ma.title(ma.now(), "Another", "Nobody").unwrap();
    while d.music(MusicSource::Sendspin, true).title != "Another" {}
    std::thread::sleep(Duration::from_millis(400));
    let starts = std::fs::read_to_string(d.dir.join("starts")).unwrap();
    assert_eq!(starts.lines().count(), 1, "its session was ended");
    d.quit();
}

/// They are not music: nobody leaves, and Stop at home is for the music first.
#[test]
fn the_background_sounds_stay() {
    let d = Device::new(
        "sounds",
        With {
            sounds: true,
            ..With::default()
        },
    );
    let on = |n: usize| {
        d.shown("the sounds", |c| match c {
            UiCommand::Sounds(sounds::Event::Status(s)) if s.on == n => Some(()),
            _ => None,
        })
    };
    d.touch(UiEvent::Sounds(sounds::Command::On("rain".into())));
    on(1);
    let mut ma = d.playing();
    d.touch(UiEvent::Sounds(sounds::Command::On("waves".into())));
    on(2);
    silent_about(&mut ma, "client/leave");
    assert!(d.player().playing());

    d.touch(UiEvent::Stop);
    let sent = ma.expect("client/command").unwrap();
    assert_eq!(sent["controller"]["command"], "pause");
    ma.end_stream().unwrap();
    d.music(MusicSource::Sendspin, false);
    assert!(d.mic.sounding(), "the sounds go on");
    d.touch(UiEvent::Stop);
    on(0);
    d.quit();
}

#[test]
fn the_buttons_and_the_voice_reach_music_assistant() {
    let d = Device::new("commands", With::default());
    let mut ma = d.playing();
    let command = |ma: &mut FakeMa| {
        let sent = ma.expect("client/command").unwrap();
        sent["controller"]["command"].as_str().unwrap().to_string()
    };
    d.touch(UiEvent::MusicNext);
    assert_eq!(command(&mut ma), "next");
    d.touch(UiEvent::MusicPrevious);
    assert_eq!(command(&mut ma), "previous");
    d.touch(UiEvent::MusicToggle);
    assert_eq!(command(&mut ma), "pause");
    ma.end_stream().unwrap();
    // The title stays, and the same button plays again.
    assert_eq!(d.music(MusicSource::Sendspin, false).title, "A440");
    d.touch(UiEvent::MusicToggle);
    assert_eq!(command(&mut ma), "play");
    again(&mut ma);
    d.music(MusicSource::Sendspin, true);

    // "Pause", said.
    d.touch(UiEvent::Talk);
    for i in 0..115 {
        let speaks = (15..65).contains(&i);
        d.send(frame(i, if speaks { 0.05 } else { 0.0005 }));
    }
    let end = Instant::now() + PATIENCE;
    let id = loop {
        let start = |r: &Request| match r {
            Request::Start(id) => Some(*id),
            _ => None,
        };
        if let Some(id) = d.asked.lock().unwrap().iter().find_map(start) {
            break id;
        }
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(10));
    };
    d.send(CoreEvent::Reflex(ReflexEvent::Result {
        id,
        endpoint: false,
        text: "pause".into(),
        words: vec![reflex::Word {
            word: "pause".into(),
            conf: 1.0,
            start: 0.3,
            end: 1.3,
        }],
        ms: 5.0,
    }));
    assert_eq!(command(&mut ma), "pause");

    // Said here, it is so at once: the server's stream is still open.
    d.music(MusicSource::Sendspin, false);
    assert!(!d.player().playing());
    d.touch(UiEvent::MusicToggle);
    assert_eq!(command(&mut ma), "play");
    silence(&mut ma);
    d.music(MusicSource::Sendspin, true);

    // It cannot be paused: it is left, which is silence too.
    ma.controls(&["play"]).unwrap();
    d.shown("what it takes now", |c| match c {
        UiCommand::Music(Some(n)) if n.no_next => Some(()),
        _ => None,
    });
    d.touch(UiEvent::MusicToggle);
    left(&mut ma);
    assert!(!d.player().playing());
    d.quit();
}

#[test]
fn the_volume_goes_both_ways() {
    let d = Device::new("volume", With::default());
    let mut ma = d.playing();
    let shown = |want: u8| {
        d.shown("the volume", |c| {
            matches!(c, UiCommand::Volume(v) if *v == want).then_some(())
        })
    };
    let told = |ma: &mut FakeMa, volume: u8, muted: bool| loop {
        let p = &ma.expect("client/state").unwrap()["player"];
        if p["volume"] == volume && p["muted"] == muted {
            break;
        }
    };
    ma.volume(33).unwrap();
    shown(33);
    told(&mut ma, 33, false);
    // The lowest step is not silence, and the server is told.
    ma.volume(0).unwrap();
    shown(5);
    told(&mut ma, 5, false);
    let up = VolumeRequest::Step {
        dir: 1,
        repeat: false,
    };
    d.send(CoreEvent::Volume(up));
    shown(10);
    told(&mut ma, 10, false);
    // A key pressed here may have told the server another level meanwhile: it is always answered.
    d.player().set_volume_state(50, false);
    told(&mut ma, 50, false);
    d.send(CoreEvent::Sendspin(Event::Volume(10)));
    told(&mut ma, 10, false);
    // Muted from there; a key here is somebody who wants to hear it.
    ma.send(
        "server/command",
        json!({"player": {"command": "mute", "mute": true}}),
    )
    .unwrap();
    told(&mut ma, 10, true);
    d.sounds(false);
    d.send(CoreEvent::Volume(up));
    told(&mut ma, 15, false);
    d.sounds(true);
    d.quit();
}

/// How loud the note is around this frame: the bell and the cues over it are other notes.
fn level(all: &[f64], at: i64) -> f64 {
    let turn = std::f64::consts::TAU * 440.0 / 48_000.0;
    let from = at as usize;
    let n = 12_000;
    let (mut s, mut c) = (0.0, 0.0);
    for (k, v) in all[from..from + n].iter().enumerate() {
        s += v * (turn * k as f64).sin();
        c += v * (turn * k as f64).cos();
    }
    2.0 * s.hypot(c) / n as f64
}

#[test]
fn it_goes_down_while_the_character_listens_or_rings() {
    let d = Device::new("duck", With::default());
    let mut ma = d.playing();
    ma.clear_stream(None).unwrap();
    // The note, half a second ahead, in a thread of its own.
    let note = std::thread::spawn(move || {
        let start = ma.now() + 500_000;
        for n in 0..260u64 {
            let at = start + n as i64 * 25_000;
            let pcm = sine(&Format::MONO, 440.0, n * FRAMES as u64, FRAMES);
            ma.audio(at, &pcm).unwrap();
            let ahead = (at - ma.now() - 450_000).max(0);
            ma.idle(Duration::from_micros(ahead as u64)).unwrap();
        }
    });
    let mut at = Vec::new();
    // The frame that comes out in a tenth of a second, after what was mixed already.
    let mut mark = |what| {
        let clock = d.out.output_clock().unwrap();
        at.push((what, clock.frame_at(raw_micros() + 100_000)));
        std::thread::sleep(Duration::from_millis(850));
    };
    std::thread::sleep(Duration::from_millis(700));
    mark(("alone", 3276.0));
    d.touch(UiEvent::Talk);
    d.phase(Phase::Listening);
    mark(("listening", 819.0));
    d.touch(UiEvent::Stop);
    d.phase(Phase::Offline);
    mark(("alone again", 3276.0));
    d.touch(UiEvent::TimerStart(1, None));
    d.phase(Phase::Ringing);
    mark(("ringing", 819.0));
    d.touch(UiEvent::Stop);
    d.phase(Phase::Offline);
    mark(("at the end", 3276.0));
    note.join().unwrap();
    let all = d.quit();
    for ((what, want), frame) in at {
        // It gets there within half a second, on a busy machine too.
        let levels: Vec<f64> = (0..10).map(|n| level(&all, frame + n * 2_400)).collect();
        let there = |l: &f64| (l - want).abs() < want * 0.1;
        assert!(levels.iter().any(there), "{what}: {levels:.0?}");
    }
}

/// Nobody but a finger on the screen lets a new server in: until then, and after a no, it changes nothing.
#[test]
fn a_new_server_waits_for_the_screen() {
    let d = Device::new(
        "stranger",
        With {
            as_shipped: true,
            ..With::default()
        },
    );
    let mut ma = d.call();
    let id = d.shown("the question", |c| match c {
        UiCommand::Player(Event::Consent { server_id, name }) if name == "Music" => {
            Some(server_id.clone())
        }
        _ => None,
    });
    d.touch(UiEvent::Player(FromScreen::Shown(id.clone(), true)));
    ma.volume(100).unwrap();
    ma.title(ma.now(), "A440", "Nobody").unwrap();
    ma.start_stream(&Format::MONO).unwrap();
    silent_about(&mut ma, "client/leave");
    d.touch(UiEvent::Player(FromScreen::Answer(id, false)));
    ma.expect("client/leave").unwrap();
    ma.idle(Duration::from_millis(300)).unwrap();
    assert!(!d.player().playing());
    let heard = |c: UiCommand| matches!(c, UiCommand::Music(_) | UiCommand::Volume(_));
    assert!(!d.ui.try_iter().any(heard));
    d.quit();
}

/// The switch, on a device where it was off: it starts at once, with no restart, and stops at once.
#[test]
fn it_is_switched_on_and_off() {
    let d = Device::new(
        "switch",
        With {
            off: true,
            ..With::default()
        },
    );
    let listens = |want: bool| {
        d.shown("whether it listens", |c| match c {
            UiCommand::Player(Event::Status(s)) if s.listening == want => Some(s.clone()),
            _ => None,
        })
    };
    std::thread::sleep(Duration::from_millis(200));
    assert!(d.handle.get().is_none(), "off, there is nothing");
    d.touch(UiEvent::Player(FromScreen::On(true)));
    assert_eq!(listens(true).name, "Player");
    let ma = d.playing();
    d.touch(UiEvent::Player(FromScreen::On(false)));
    listens(false);
    assert_eq!(d.player().address(), None);
    drop(ma);
    d.touch(UiEvent::Player(FromScreen::On(true)));
    assert_eq!(listens(true).servers.len(), 1);
    d.playing();
    d.quit();
}
