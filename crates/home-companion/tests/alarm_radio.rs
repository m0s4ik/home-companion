// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! An alarm that wakes with a station always rings: whatever the station does, the bell comes in
//! its place, in time and at the alarm's volume. A real curl against a server of the test's own.

mod common;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use common::*;
use home_companion::alarms::{Alarms, EVERY_DAY};
use home_companion::clock::Clock;
use home_companion::core::{Phase, UiCommand, UiEvent};
use home_companion::radio::Station;
use home_companion::radio::player::Opts;
use home_companion::timers::Timers;
use wyoming::fake_ha::{Scenario, Step};

/// What the station does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Does {
    /// Plays for ever.
    Plays,
    /// Takes the connection and never answers.
    NoAnswer,
    NotFound,
    /// A page, not a station.
    Page,
    /// Plays for so many ms, then the network is silent.
    StallsAfter(u64),
    /// Plays for so many ms, then closes.
    ClosesAfter(u64),
    /// Answers at once and sounds only after so many ms.
    SoundsAfter(u64),
    /// A stream that is all there, of silence.
    Mute,
}

/// A station on this machine; how many times it was called.
struct Server {
    port: u16,
    calls: Arc<AtomicUsize>,
}

const TONE: &[u8] = include_bytes!("../fixtures/radio/tone.ogg");

fn serve(mut s: TcpStream, does: Does) -> std::io::Result<()> {
    let mut asked = Vec::new();
    let mut b = [0u8; 1024];
    while !asked.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = s.read(&mut b)?;
        if n == 0 {
            return Ok(());
        }
        asked.extend_from_slice(&b[..n]);
    }
    let still = || std::thread::sleep(Duration::from_secs(60));
    let mut head = |status: &str, kind: &str| {
        write!(
            s,
            "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nConnection: close\r\n\r\n"
        )
    };
    match does {
        Does::NoAnswer => still(),
        Does::NotFound => head("404 Not Found", "text/html")?,
        Does::Page => {
            head("200 OK", "text/html")?;
            s.write_all(b"<html>Welcome</html>")?;
        }
        Does::Mute => {
            head("200 OK", "audio/mpeg")?;
            // 26 ms of silence each: MPEG 1 layer III, 128 kbit/s, 44.1 kHz.
            let mut frame = vec![0u8; 417];
            frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
            loop {
                s.write_all(&frame.repeat(8))?;
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        Does::Plays | Does::StallsAfter(_) | Does::ClosesAfter(_) | Does::SoundsAfter(_) => {
            head("200 OK", "audio/ogg")?;
            if let Does::SoundsAfter(ms) = does {
                std::thread::sleep(Duration::from_millis(ms));
            }
            let start = Instant::now();
            loop {
                s.write_all(TONE)?;
                // A second of sound.
                std::thread::sleep(Duration::from_millis(900));
                let past = |ms| start.elapsed() >= Duration::from_millis(ms);
                match does {
                    Does::StallsAfter(ms) if past(ms) => still(),
                    Does::ClosesAfter(ms) if past(ms) => return Ok(()),
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

impl Server {
    fn new(does: Does) -> Server {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let calls = Arc::new(AtomicUsize::new(0));
        let n = calls.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                n.fetch_add(1, SeqCst);
                std::thread::spawn(move || serve(s, does));
            }
        });
        Server { port, calls }
    }
    fn station(&self) -> Station {
        station(self.port)
    }
}

fn station(port: u16) -> Station {
    Station {
        name: "Example FM".into(),
        url: format!("http://127.0.0.1:{port}/live"),
        ..Default::default()
    }
}

/// Shorter than on the device: a second and a half to sound, two seconds of silence.
fn quick() -> Opts {
    Opts {
        connect_deadline: Duration::from_millis(1500),
        waits: [Duration::ZERO; 3],
        ..Default::default()
    }
}

/// Seven in the morning of some day, on the local clock.
fn seven() -> i64 {
    let mut a = Alarms::in_memory();
    a.add(7, 0, 0);
    a.next_ring(1_800_000_000).unwrap()
}

/// A clock that starts at `at` with the core's first look.
fn clock(at: i64) -> Clock {
    let since = OnceLock::new();
    Clock::new(
        move || at as f64 + since.get_or_init(Instant::now).elapsed().as_secs_f64(),
        || true,
    )
}

struct Files(PathBuf);

impl Files {
    /// The alarms at 7:00, each with its station or the bell, set the evening before.
    fn new(name: &str, alarms: &[Option<Station>]) -> Files {
        let dir = std::env::temp_dir().join(format!("hc-wakes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = Files(dir);
        let mut a = Alarms::load(&f.0.join("alarms.json"));
        for s in alarms {
            a.add_with(7, 0, EVERY_DAY, s.clone());
        }
        a.due(seven() - 9 * 3600, 300);
        f
    }
    fn setup(&self, at: i64, ms: u64, presses: Vec<Press>) -> Setup {
        let quiet = Scenario {
            ping: false,
            steps: vec![
                Step::Connect,
                Step::RunSatellite,
                Step::Sleep { ms },
                Step::Disconnect,
            ],
        };
        let mut s = Setup::new(quiet, presses);
        s.alarms = Some(self.0.join("alarms.json"));
        s.timers = Some(self.0.join("timers.json"));
        s.clock = Some(clock(at));
        s.radio = Some(quick());
        // Chosen low: the alarm has its own, higher.
        s.volume = Some(20);
        s
    }
    fn timers(&self) -> Timers {
        Timers::load(&self.0.join("timers.json"), 600, seven() as f64).0
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The volume an alarm has at least.
const ALARM: u8 = 50;

fn missed(r: &Run) -> usize {
    let missed = |c: &&UiCommand| matches!(c, UiCommand::AlarmMissed(_));
    r.ui.iter().filter(missed).count()
}

/// The bell came by itself, in the station's place, between these seconds after it was asked for,
/// at the volume of the alarm; and rings until somebody stops it.
fn the_bell_came(r: &Run, name: &str, (from, to): (f32, f32)) {
    let [rang] = &r.summary.radio_rings[..] else {
        panic!("{name}: {:?}", r.summary.radio_rings)
    };
    assert_eq!(rang.percent, ALARM, "{name}");
    let (after, why) = rang.bell.unwrap_or_else(|| panic!("{name}: no bell"));
    assert!((from..to).contains(&after), "{name}: {after} s ({why})");
    let bells = &r.summary.bells;
    assert!(bells.len() > 1, "{name}: it goes on: {bells:?}");
    assert!(
        bells.iter().all(|b| *b == (ALARM, 0.0)),
        "{name}: {bells:?}"
    );
    assert_eq!(r.views.last(), Some(&Phase::Ringing), "{name}");
    assert!(r.loudest > 0.01, "{name}: {}", r.loudest);
    // The screen says why it is the bell.
    let told = r.ui.iter().rev().find_map(|c| match c {
        UiCommand::WakesWith(w) => Some(w.as_ref().map(|w| w.bell)),
        _ => None,
    });
    assert_eq!(told, Some((name != "later").then_some(true)), "{name}");
}

#[test]
fn whatever_the_station_does_the_alarm_rings() {
    let cases = [
        ("no-answer", Does::NoAnswer, (1.4, 2.2)),
        ("not-found", Does::NotFound, (0.0, 1.0)),
        ("page", Does::Page, (0.0, 1.0)),
        ("late", Does::SoundsAfter(3000), (1.4, 2.2)),
        ("mute", Does::Mute, (1.4, 2.2)),
        // The network falls silent while it plays: two seconds of silence and the sound still to
        // play.
        ("stalls", Does::StallsAfter(700), (2.0, 4.5)),
        ("closes", Does::ClosesAfter(700), (0.0, 2.5)),
    ];
    std::thread::scope(|scope| {
        for (name, does, when) in cases {
            scope.spawn(move || {
                let server = Server::new(does);
                let f = Files::new(name, &[Some(server.station())]);
                let r = run_setup(f.setup(seven() - 1, 8000, vec![]));
                the_bell_came(&r, name, when);
            });
        }
    });
    // Nobody listens at that address; no curl on the device.
    let nobody = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = nobody.local_addr().unwrap().port();
    drop(nobody);
    let f = Files::new("nobody", &[Some(station(port))]);
    let r = run_setup(f.setup(seven() - 1, 4000, vec![]));
    the_bell_came(&r, "nobody", (0.0, 1.0));
    let mut s = f.setup(seven() + 86_400 - 1, 4000, vec![]);
    s.radio.as_mut().unwrap().program = "/nonexistent/curl".into();
    the_bell_came(&run_setup(s), "no curl", (0.0, 1.0));
}

/// The device's own times: eight seconds, not more.
#[test]
fn a_station_has_eight_seconds() {
    let server = Server::new(Does::SoundsAfter(10_000));
    let f = Files::new("eight", &[Some(server.station())]);
    let mut s = f.setup(seven() - 1, 12_500, vec![]);
    s.radio = Some(home_companion::core::CoreConfig::default().alarm_radio);
    the_bell_came(&run_setup(s), "eight", (7.9, 8.8));
}

/// It plays: no bell, softly at first; nobody stops it: it ends with the alarm, and a card says so.
#[test]
fn an_alarm_wakes_with_its_station() {
    let server = Server::new(Does::Plays);
    let f = Files::new("plays", &[Some(server.station())]);
    let mut s = f.setup(seven() - 1, 6500, vec![]);
    s.alarm_ring = Some(Duration::from_secs(3));
    s.alarm_rise = Duration::from_secs(1);
    s.voice = true;
    let r = run_setup(s);
    let [rang] = &r.summary.radio_rings[..] else {
        panic!("{:?}", r.summary.radio_rings)
    };
    assert_eq!((rang.percent, rang.bell), (ALARM, None));
    assert!(
        r.summary.bells.is_empty() && r.said.is_empty(),
        "{:?}",
        r.said
    );
    assert_eq!(missed(&r), 1);
    assert_ne!(r.views.last(), Some(&Phase::Ringing), "{:?}", r.views);
    assert!(r.loudest > 0.01);
    assert_eq!(server.calls.load(SeqCst), 1);
}

/// Stopped by touch it is over; snoozed it comes back with the station, and so after a restart in
/// the middle, with the same care.
#[test]
fn stopped_snoozed_and_started_again() {
    let server = Server::new(Does::Plays);
    let f = Files::new("stopped", &[Some(server.station())]);
    let presses = vec![press(When::View(Phase::Ringing), 1000, stop)];
    let r = run_setup(f.setup(seven() - 1, 3500, presses));
    assert_eq!(r.summary.radio_rings.len(), 1);
    assert_ne!(r.views.last(), Some(&Phase::Ringing));
    assert_eq!(missed(&r), 0);
    assert!(f.timers().is_empty());

    let f = Files::new("again", &[Some(server.station())]);
    let presses = vec![press(When::View(Phase::Ringing), 1000, || UiEvent::Snooze)];
    run_setup(f.setup(seven() - 1, 3500, presses));
    let again = f.timers().snoozed();
    let at = again[0].due_unix as i64;
    assert!((seven() + 600..seven() + 605).contains(&at));
    // The body goes away while it rings again.
    let r = run_setup(f.setup(at - 1, 3000, vec![]));
    assert_eq!(r.summary.radio_rings.len(), 1);
    assert!(r.summary.bells.is_empty());
    // And is back a minute later: the station first, if it is there.
    let r = run_setup(f.setup(at + 60, 3000, vec![]));
    assert_eq!(r.summary.radio_rings[0].bell, None);
}

#[test]
fn a_restart_while_it_rings_with_the_network_gone() {
    let server = Server::new(Does::NoAnswer);
    let f = Files::new("restart", &[]);
    let mut t = f.timers();
    let id = t.start_alarm("07:00".into(), seven() as f64);
    t.wakes_with(&id, Some(server.station()));
    t.alarm_rings(&id, seven() as f64 + 300.0);
    t.mark_rung(&id);
    drop(t);
    let r = run_setup(f.setup(seven() + 60, 5000, vec![]));
    the_bell_came(&r, "restart", (1.4, 2.2));
}

/// Two at once: the station if both have one, else the bell. A timer that ends meanwhile is on the
/// card, and the station goes on.
#[test]
fn two_alarms_and_a_timer() {
    let server = Server::new(Does::Plays);
    let st = || Some(server.station());
    let f = Files::new("two", &[st(), st()]);
    let presses = vec![press(When::Ms(0), 0, || UiEvent::TimerStart(2, None))];
    let mut s = f.setup(seven() - 1, 5000, presses);
    s.voice = true;
    let r = run_setup(s);
    assert_eq!(r.summary.radio_rings.len(), 1);
    assert!(r.summary.bells.is_empty() && r.said.is_empty());
    assert_eq!(r.summary.rung.len(), 3, "{:?}", r.summary.rung);
    let card = r.ui.iter().rev().find_map(|c| match c {
        UiCommand::Messages(m) if !m.is_empty() => Some(m.len()),
        _ => None,
    });
    assert_eq!(card, Some(3));

    let f = Files::new("mixed", &[st(), None]);
    let r = run_setup(f.setup(seven() - 1, 3000, vec![]));
    assert!(r.summary.radio_rings.is_empty() && !r.summary.bells.is_empty());

    // The one with the bell comes while the station plays.
    let f = Files::new("later", &[st()]);
    let mut t = f.timers();
    t.snooze_alarm("06:50".into(), 2, seven() as f64);
    drop(t);
    let r = run_setup(f.setup(seven() - 1, 5000, vec![]));
    the_bell_came(&r, "later", (0.5, 3.5));
}

/// When the alarm rings again, in minutes after seven: as last told to the screen.
fn again(r: &Run) -> Vec<i64> {
    let told = r.ui.iter().rev().find_map(|c| match c {
        UiCommand::Snoozed(l) => Some(l.clone()),
        _ => None,
    });
    (told.unwrap_or_default().iter())
        .map(|s| (s.due_unix as i64 - seven()) / 60)
        .collect()
}

/// "Good morning after the alarm" is on, and the brain has its words at once.
fn greets(f: &Files, s: &mut Setup) {
    use home_companion::alarm_asks::Ask;
    use home_companion::core::CoreEvent;
    struct Brain(std::sync::Mutex<std::sync::mpsc::Sender<CoreEvent>>);
    impl home_companion::brain_link::BrainPort for Brain {
        fn send(&self, req: serde_json::Value) {
            if req["cmd"] == "briefing.now" {
                let ask = Ask::Briefing("Sole.".into());
                let id = req["id"].as_i64().unwrap();
                let _ = self.0.lock().unwrap().send(CoreEvent::Ask(id, ask));
            }
        }
    }
    let on = home_companion::alarms::Manner {
        morning: true,
        ..Default::default()
    };
    home_companion::settings::Settings::in_dir(&f.0).save_alarms(on);
    s.state_dir = Some(f.0.clone());
    s.brain = Some(Box::new(|tx| Box::new(Brain(tx.into()))));
}

fn greeted(r: &Run) -> bool {
    let card = |c: &UiCommand| matches!(c, UiCommand::Morning { .. });
    r.ui.iter().any(card)
}

/// The second ring of an alarm put off by what the station may have said is the bell; asked for by
/// somebody, it is the station's again.
#[test]
fn put_off_by_the_radio_it_is_the_bell() {
    let server = Server::new(Does::Plays);
    let run = |name, what: Option<Utt>| {
        let f = Files::new(name, &[Some(server.station())]);
        let mut s = f.setup(seven() - 1, 9000, vec![]);
        s.listen_timeout = Some(Duration::from_secs(3));
        if let Some(what) = what {
            s.wakes = vec![(When::View(Phase::Ringing), 1000)];
            s.checked = true;
            run_setup(s.utts(vec![what]));
        } else {
            s.stop_word = true;
            s.stop_word_after = 1000;
            run_setup(s);
        }
        let at = f.timers().snoozed()[0].due_unix as i64;
        let r = run_setup(f.setup(at - 1, 3000, vec![]));
        (r.summary.radio_rings.len(), !r.summary.bells.is_empty())
    };
    assert_eq!(run("bell-word", None), (0, true));
    assert_eq!(run("bell-wake", Some(Utt::silent())), (0, true));
    let five = Some(Utt::says("altri cinque minuti"));
    assert_eq!(run("bell-asked", five), (1, false));
}

/// The stop word is said by nobody in the room, for all the device knows: the station is silent,
/// and the alarm comes back. Over the bell, its own or in the station's place, it is over.
#[test]
fn the_stop_word_over_a_station_is_a_snooze() {
    let run = |name, station, ms| {
        let f = Files::new(name, &[station]);
        let mut s = f.setup(seven() - 1, 5000, vec![]);
        s.stop_word = true;
        s.stop_word_after = ms;
        greets(&f, &mut s);
        run_setup(s)
    };
    let server = Server::new(Does::Plays);
    let r = run("word-station", Some(server.station()), 1000);
    assert_eq!(again(&r), [10]);
    assert!(!greeted(&r), "it rings again");
    assert_ne!(r.views.last(), Some(&Phase::Ringing));
    assert!(r.summary.bells.is_empty());

    let r = run("word-bell", None, 1000);
    assert!(again(&r).is_empty() && !r.summary.bells.is_empty());
    assert!(greeted(&r));
    assert_ne!(r.views.last(), Some(&Phase::Ringing));

    let deaf = Server::new(Does::NotFound);
    let r = run("word-reserve", Some(deaf.station()), 2500);
    assert!(r.summary.radio_rings[0].bell.is_some());
    assert!(again(&r).is_empty(), "the bell's rule");
    assert_ne!(r.views.last(), Some(&Phase::Ringing));
}

/// The wake word, or Talk, over an alarm with nothing understood after it: the alarm comes back,
/// its station or the bell. Something understood, or a touch on Stop, and it is over.
#[test]
fn a_false_wake_over_an_alarm_is_a_snooze() {
    let server = Server::new(Does::Plays);
    let run = |name, station, what: Utt, presses| {
        let f = Files::new(name, &[station]);
        let mut s = f.setup(seven() - 1, 9000, presses);
        s.wakes = vec![(When::View(Phase::Ringing), 1000)];
        s.checked = true;
        s.listen_timeout = Some(Duration::from_secs(3));
        greets(&f, &mut s);
        run_setup(s.utts(vec![what]))
    };
    let st = || Some(server.station());
    let r = run("wake-silent", st(), Utt::silent(), vec![]);
    assert!(r.views.contains(&Phase::Listening), "{:?}", r.views);
    assert_eq!(again(&r), [10], "{:?}", r.views);
    assert!(!greeted(&r));
    let r = run("wake-words", st(), Utt::says("che ore sono"), vec![]);
    assert!(again(&r).is_empty() && greeted(&r), "{:?}", r.answers());
    let r = run("wake-five", st(), Utt::says("altri cinque minuti"), vec![]);
    assert_eq!(again(&r), [5]);
    let presses = vec![press(When::View(Phase::Listening), 300, stop)];
    let r = run("wake-stop", st(), Utt::silent(), presses);
    assert!(again(&r).is_empty());
    let r = run("wake-bell", None, Utt::silent(), vec![]);
    assert_eq!(again(&r), [10], "the bell too");
    assert!(!greeted(&r));

    let f = Files::new("talk", &[st()]);
    let presses = vec![press(When::View(Phase::Ringing), 1000, talk)];
    let mut s = f.setup(seven() - 1, 8000, presses);
    s.listen_timeout = Some(Duration::from_secs(3));
    let r = run_setup(s.utts(vec![Utt::silent()]));
    assert!(r.views.contains(&Phase::Listening));
    assert_eq!(again(&r), [10]);
}

/// Set by voice, by the brain or on the screen: with the station "radio" would start, with the one
/// chosen; with none to start the bell, and it is said.
#[test]
fn an_alarm_set_with_the_radio() {
    use home_companion::alarm_asks::Ask;
    use home_companion::core::{AlarmSound, CoreEvent};
    let run = |name, last: Option<Station>, screen: fn() -> UiEvent| {
        let f = Files::new(name, &[]);
        let mut s = f.setup(
            seven() - 9 * 3600,
            6000,
            vec![press(When::Ms(300), 0, screen)],
        );
        s.wake = true;
        s.radio_last = last;
        s.brain = Some(Box::new(|tx| {
            let _ = tx.send(CoreEvent::Ask(1, Ask::SetRadio(9, 0, 31)));
            Box::new(FakeBrain::default())
        }));
        let r = run_setup(s.utts(vec![Utt::says("svegliami alle sette e mezza con la radio")]));
        let set: Vec<_> = Alarms::load(&f.0.join("alarms.json"))
            .list()
            .iter()
            .map(|a| (a.time(), a.days, a.station.as_ref().map(|s| s.name.clone())))
            .collect();
        (r, set)
    };
    let fm = || Some("Example FM".to_string());
    let time = |t: &str| t.to_string();
    let (r, set) = run("set", Some(station(9)), || {
        let jazz = Station {
            name: "Jazz Example".into(),
            ..station(9)
        };
        UiEvent::AlarmSave(8, 0, 3, AlarmSound::Station(Box::new(jazz)))
    });
    assert_eq!(
        set,
        [
            (time("07:30"), 0, fm()),
            (time("08:00"), 3, Some("Jazz Example".into())),
            (time("09:00"), 31, fm()),
        ]
    );
    assert_eq!(r.answers(), ["Sveglia alle 07:30 con Example FM."]);
    let told = &r.port("alarms.result")[0]["result"];
    assert_eq!(
        *told,
        serde_json::json!({"set": "09:00", "station": "Example FM"})
    );

    let (r, set) = run("set-none", None, || {
        UiEvent::AlarmSave(8, 0, 3, AlarmSound::Bell)
    });
    assert_eq!(
        set,
        [
            (time("07:30"), 0, None),
            (time("08:00"), 3, None),
            (time("09:00"), 31, None),
        ]
    );
    assert_eq!(
        r.answers(),
        ["Sveglia alle 07:30 con la campana: non c'è una stazione radio da far suonare."]
    );
    assert!(r.port("alarms.result")[0]["result"]["station"].is_null());
}

/// The radio turned off on the device: the bell.
#[test]
fn without_a_radio_it_is_the_bell() {
    let server = Server::new(Does::Plays);
    let f = Files::new("no-radio", &[Some(server.station())]);
    let mut s = f.setup(seven() - 1, 3000, vec![]);
    s.radio = None;
    let r = run_setup(s);
    assert!(r.summary.radio_rings.is_empty() && !r.summary.bells.is_empty());
}
