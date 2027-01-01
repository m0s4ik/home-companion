// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Timers and reminders for another room, with two whole devices: each its core and its brain on a real socket,
//! in front of one fake Home Assistant, whose bus carries the signals from one to the other (and
//! loses those it is told to). No sound: null audio.

#[path = "../../brain/tests/common/mod.rs"]
mod house;

use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use brain::agent::Brain;
use brain::control::Hub;
use home_companion::brain_link::{self, BrainMsg, BrainPort};
use home_companion::core::{
    Core, CoreConfig, CoreEvent, Deps, MicControl, Phase, UiCommand, UiEvent,
};
use home_companion::intercom::{BrainWay, Button, Cmd, Shown, View, parse_reminder, parse_signal};
use home_companion::timers::Timers;
use serde_json::{Value, json};

const HALL: &str = "assist_satellite.hall";
const KITCHEN: &str = "assist_satellite.kitchen";

/// Signals the bus loses: (kind, for whom).
type Lost = Arc<Mutex<Vec<(&'static str, &'static str)>>>;

struct ToTheBrain(Mutex<Sender<Value>>);

impl BrainPort for ToTheBrain {
    fn send(&self, req: Value) {
        let _ = self.0.lock().unwrap().send(req);
    }
}

/// What a device's screen was told, and by when.
#[derive(Default)]
struct Seen {
    timers: Vec<String>,
    view: Option<Phase>,
    /// Every phase it went through.
    phases: Vec<Phase>,
    card: Option<View>,
    /// The bells on the ringing page.
    rings: Vec<String>,
    /// Another room's reminder: its key, its room and its words.
    reminder: Option<(String, String, String)>,
    /// What this device's own brain had it show.
    own: Vec<String>,
}

struct Device {
    core: Sender<CoreEvent>,
    brain: Arc<Brain>,
    hub: Arc<Hub>,
    /// What the core asked of its brain.
    asked: Arc<Mutex<Vec<Value>>>,
    seen: Arc<Mutex<Seen>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

struct House {
    hall: Device,
    kitchen: Device,
    lost: Lost,
    dirs: Vec<PathBuf>,
}

fn device(name: &str, entity: &'static str, url: &str, dirs: &mut Vec<PathBuf>) -> Device {
    let (mut cfg, dir) = house::setup(&format!("far-{name}"), url);
    cfg.jobs.satellite_entity = entity.into();
    let sock = dir.join("brain.sock");
    let brain = Arc::new(Brain::new(cfg).unwrap());
    let hub = Arc::new(Hub::default());
    brain.set_hub(hub.clone());
    brain::control::start(brain.clone(), hub.clone(), &sock.display().to_string()).unwrap();

    let (core_tx, core_rx) = channel::<CoreEvent>();
    let (ui_tx, ui_rx) = channel();
    let tx = core_tx.clone();
    let acfg = audio::AudioConfig {
        backend: audio::Backend::Null,
        realtime: true,
        ..Default::default()
    };
    let audio = audio::Audio::start(
        &acfg,
        Box::new(move |e| {
            let _ = tx.send(CoreEvent::Audio(e));
        }),
    )
    .unwrap();
    let server = wyoming::Server::start(
        wyoming::ServerConfig {
            bind: "127.0.0.1:0".parse().unwrap(),
            ..Default::default()
        },
        Box::new(|_| {}),
    )
    .unwrap();
    let setup = dir.join("setup.json");
    std::fs::write(&setup, json!({"satellite": entity}).to_string()).unwrap();
    let to_core = Mutex::new(core_tx.clone());
    let way = BrainWay::start(sock.clone(), setup, move |c| {
        let _ = (to_core.lock().unwrap()).send(CoreEvent::Ui(UiEvent::Intercom(c)));
    });
    let (port, asked) = channel::<Value>();
    let seen = Arc::new(Mutex::new(Seen::default()));
    // The screen's subscription, and what it does with a reminder (ui/screen/brain_ui.rs).
    let link = brain_link::BrainLink::start_at(sock.clone());
    let (to, core) = (seen.clone(), core_tx.clone());
    std::thread::spawn(move || {
        loop {
            match link.try_recv() {
                Some(BrainMsg::Notify(v)) => match parse_reminder(&v) {
                    Some(c) => drop(core.send(CoreEvent::Ui(UiEvent::Intercom(c)))),
                    None => (to.lock().unwrap().own).push(v["text"].as_str().unwrap().into()),
                },
                Some(_) => {}
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    });
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    std::thread::spawn(move || {
        for req in asked {
            brain_link::request(&sock, &req);
            log.lock().unwrap().push(req);
        }
    });
    let deps = Deps {
        presence: Default::default(),
        sender: server.sender(),
        player: audio.player(),
        recorder: None,
        ui: ui_tx,
        mic: Arc::new(MicControl::default()),
        audio: Some(audio),
        server: Some(server),
        timers: Timers::in_memory(),
        alarms: home_companion::alarms::Alarms::in_memory(),
        settings: None,
        volume: None,
        wake_stats: Arc::new(Mutex::new(None)),
        stop_flag: None,
        reflexes: None,
        music: None,
        sendspin: None,
        sendspin_start: None,
        radio: None,
        sounds: None,
        voice: None,
        brain: Some(Box::new(ToTheBrain(Mutex::new(port)))),
        intercom: Some(Box::new(way)),
        nearest: None,
    };
    let cfg = CoreConfig {
        bell_repeats: 60,
        locales_dir: concat!(env!("CARGO_MANIFEST_DIR"), "/../../locales").into(),
        language: "en".into(),
        ..Default::default()
    };
    let thread = std::thread::spawn(move || {
        Core::new(cfg, deps).run(core_rx);
    });
    let to = seen.clone();
    std::thread::spawn(move || {
        for c in ui_rx {
            let mut s = to.lock().unwrap();
            match c {
                UiCommand::Timers(t) => s.timers = t.into_iter().map(|t| t.name).collect(),
                UiCommand::View(p) => {
                    s.view = Some(p);
                    s.phases.push(p);
                }
                UiCommand::Intercom(v) => s.card = v,
                UiCommand::FarReminder {
                    key, room, text, ..
                } => s.reminder = Some((key, room, text)),
                UiCommand::FarReminderOver(_) => s.reminder = None,
                UiCommand::Messages(m) => s.rings = m.into_iter().map(|m| m.0).collect(),
                _ => {}
            }
        }
    });
    dirs.push(dir);
    Device {
        core: core_tx,
        brain,
        hub,
        asked: requests,
        seen,
        thread: Some(thread),
    }
}

impl Device {
    fn until(&self, what: &str, for_: Duration, f: impl Fn(&Seen) -> bool) {
        let end = Instant::now() + for_;
        while !f(&self.seen.lock().unwrap()) {
            let s = self.seen.lock().unwrap();
            assert!(
                Instant::now() < end,
                "{what}: timers {:?}, view {:?}, card {:?}",
                s.timers,
                s.view,
                s.card
            );
            drop(s);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn touch(&self, b: Button) {
        let _ = (self.core).send(CoreEvent::Ui(UiEvent::Intercom(Cmd::Button(b))));
    }

    fn timers(&self) -> Vec<String> {
        self.seen.lock().unwrap().timers.clone()
    }

    fn rang(&self) -> bool {
        self.seen.lock().unwrap().phases.contains(&Phase::Ringing)
    }

    fn listened(&self) -> bool {
        self.seen.lock().unwrap().phases.contains(&Phase::Listening)
    }
}

impl House {
    fn new(name: &str) -> House {
        let fake = house::Fake {
            states: vec![(HALL, "Alfred Hall"), (KITCHEN, "Alfred Kitchen")],
            areas: vec![(HALL, "Hall"), (KITCHEN, "Kitchen")],
            ..Default::default()
        };
        let url = house::fake_ha(fake.clone());
        let mut dirs = Vec::new();
        let hall = device(&format!("{name}-hall"), HALL, &url, &mut dirs);
        let kitchen = device(&format!("{name}-kitchen"), KITCHEN, &url, &mut dirs);
        let lost = Lost::default();
        let (losing, to) = (lost.clone(), [hall.core.clone(), kitchen.core.clone()]);
        std::thread::spawn(move || {
            let mut read = 0;
            loop {
                std::thread::sleep(Duration::from_millis(10));
                let new: Vec<Value> = {
                    let calls = fake.calls.lock().unwrap();
                    let new = calls[read..].to_vec();
                    read = calls.len();
                    new
                };
                for c in new.iter().filter(|c| c["type"] == "fire_event") {
                    let msg = json!({"type": "event", "event":
                        {"event_type": c["event_type"], "data": c["event_data"]}});
                    let s = parse_signal(&msg).expect("a signal as the hub reads it");
                    let lost = losing.lock().unwrap();
                    for (me, core) in [HALL, KITCHEN].into_iter().zip(&to) {
                        // Each hears its own too, as on the real bus.
                        if lost.iter().any(|(k, who)| *k == s.kind && *who == me) {
                            continue;
                        }
                        let ev = CoreEvent::Ui(UiEvent::Intercom(Cmd::Signal(s.clone())));
                        if core.send(ev).is_err() {
                            return;
                        }
                    }
                }
            }
        });
        // The links and the rooms.
        std::thread::sleep(Duration::from_millis(1200));
        House {
            hall,
            kitchen,
            lost,
            dirs,
        }
    }

    /// The hall's agent: a timer in a room.
    fn ask(&self, seconds: u64, room: &str) -> Value {
        let args = json!({"seconds": seconds, "name": "pasta", "room": room});
        let (r, err) = house::tool(&self.hall.brain, "timer", args);
        assert!(!err, "{r}");
        r
    }

    fn lose(&self, what: &[(&'static str, &'static str)]) {
        *self.lost.lock().unwrap() = what.to_vec();
    }
}

impl Drop for House {
    fn drop(&mut self) {
        for d in [&mut self.hall, &mut self.kitchen] {
            let _ = d.core.send(CoreEvent::Quit);
            if let Some(t) = d.thread.take() {
                let _ = t.join();
            }
        }
        for d in &self.dirs {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

const SOON: Duration = Duration::from_secs(8);

#[test]
fn a_timer_in_the_kitchen_rings_there_and_is_stopped_from_the_hall() {
    let h = House::new("stop");
    let r = h.ask(3, "the kitchen");
    assert_eq!(r["where"], "Kitchen", "{r}");
    assert!(r.get("tell_the_user").is_none(), "{r}");
    h.kitchen
        .until("set there", SOON, |s| s.timers == ["Pasta · from Hall"]);
    assert!(h.hall.timers().is_empty());
    // A stop for the timer that still runs does nothing: there is no card, and no bell.
    h.hall.touch(Button::No);
    h.kitchen.until("rings there", SOON, |s| {
        s.view == Some(Phase::Ringing) && s.rings == ["Pasta · from Hall"]
    });
    h.hall.until("the card", SOON, |s| {
        s.card.as_ref().is_some_and(|c| {
            matches!(
                c.shown,
                Shown::FarBell {
                    stopping: false,
                    ..
                }
            ) && (c.name.as_str(), c.what.as_str()) == ("Kitchen", "Pasta")
        })
    });
    h.hall.touch(Button::No);
    h.kitchen
        .until("silent", SOON, |s| s.view != Some(Phase::Ringing));
    h.hall.until("no card", SOON, |s| s.card.is_none());
    assert!(!h.hall.rang(), "one rings");
    assert!(!h.kitchen.listened() && !h.hall.listened(), "no microphone");
    assert!(h.kitchen.timers().is_empty() && h.hall.timers().is_empty());
}

/// The kitchen sets it and every answer is lost: the timer is the hall's, and the kitchen's goes
/// as soon as the two hear each other.
#[test]
fn an_answer_lost_leaves_one_timer() {
    let h = House::new("lost");
    h.lose(&[("timer_set", HALL), ("timer_cancel", KITCHEN)]);
    let r = h.ask(600, "kitchen");
    assert_eq!(r["where"], "this device", "{r}");
    assert!(r["tell_the_user"].as_str().unwrap().contains("Kitchen"));
    assert_eq!(h.hall.timers(), ["Pasta"]);
    assert_eq!(h.kitchen.timers().len(), 1, "it does not know yet");
    h.lose(&[]);
    h.kitchen.until("called off", Duration::from_secs(15), |s| {
        s.timers.is_empty()
    });
    assert_eq!(h.hall.timers(), ["Pasta"]);
}

/// Nobody there (turned off, or an older version, which does not know these signals).
#[test]
fn a_silent_kitchen_leaves_the_timer_in_the_hall() {
    let h = House::new("silent");
    h.lose(&[("timer", KITCHEN)]);
    let r = h.ask(6, "kitchen");
    assert_eq!(r["where"], "this device", "{r}");
    h.hall
        .until("rings here", SOON, |s| s.view == Some(Phase::Ringing));
    // From the kitchen it is stopped as any other,
    // without hearing its name.
    h.kitchen.until("the card", SOON, |s| {
        s.card.as_ref().is_some_and(|c| c.what.is_empty())
    });
    h.kitchen.touch(Button::No);
    h.hall
        .until("silent", SOON, |s| s.view != Some(Phase::Ringing));
    assert!(!h.kitchen.rang(), "one rings");
}

/// A reminder set in the hall for the kitchen comes due, as the brain's clock has it.
fn remind(h: &House) {
    let at = home_companion::timers::now_unix() as i64;
    let when = house::rfc3339(at + 5);
    let args = json!({"when": when, "text": "The oven", "room": "kitchen", "how": "card"});
    let (r, err) = house::tool(&h.hall.brain, "schedule", args);
    assert!(!err && r["where"] == "Kitchen", "{r}");
    h.hall.hub.broadcast(&h.hall.brain.tick(at + 6));
}

#[test]
fn a_reminder_for_the_kitchen_is_shown_and_done_there() {
    let h = House::new("remind");
    remind(&h);
    h.kitchen
        .until("shown there", SOON, |s| s.reminder.is_some());
    let (key, room, text) = h.kitchen.seen.lock().unwrap().reminder.clone().unwrap();
    assert_eq!((room.as_str(), text.as_str()), ("Hall", "The oven"));
    assert!(h.hall.seen.lock().unwrap().own.is_empty(), "not here");
    let ok = Cmd::Reminded { key, later: false };
    let _ = (h.kitchen.core).send(CoreEvent::Ui(UiEvent::Intercom(ok)));
    let acked = |v: &[Value]| v.iter().any(|r| r["cmd"] == "job.ack");
    h.hall
        .until("done", SOON, |_| acked(&h.hall.asked.lock().unwrap()));
    // Nothing left to show to a body that connects again.
    assert!(h.hall.brain.replay().iter().all(|e| e["event"] != "notify"));
}

#[test]
fn a_reminder_nobody_shows_comes_back() {
    let h = House::new("remind-silent");
    h.lose(&[("remind", KITCHEN)]);
    remind(&h);
    h.hall.until("here", SOON, |s| s.own == ["The oven"]);
    assert!(h.kitchen.seen.lock().unwrap().reminder.is_none());
}

/// What the hall's "stop" used to do to a reminder that the kitchen had not read: nothing now.
#[test]
fn a_reminder_shown_in_the_kitchen_is_not_stopped_from_the_hall() {
    let h = House::new("remind-stop");
    remind(&h);
    h.kitchen
        .until("shown there", SOON, |s| s.reminder.is_some());
    let _ = (h.kitchen.core).send(CoreEvent::Ui(UiEvent::Notice(true)));
    std::thread::sleep(Duration::from_millis(600));
    assert!(h.hall.seen.lock().unwrap().card.is_none());
    let call = {
        let key = h.kitchen.seen.lock().unwrap().reminder.clone().unwrap().0;
        key.split_once(' ').unwrap().1.to_string()
    };
    let stop = home_companion::intercom::Signal {
        kind: "stop".into(),
        call,
        from: HALL.into(),
        to: vec![KITCHEN.into()],
        ..Default::default()
    };
    let _ = (h.kitchen.core).send(CoreEvent::Ui(UiEvent::Intercom(Cmd::Signal(stop))));
    std::thread::sleep(Duration::from_millis(600));
    assert!(h.kitchen.seen.lock().unwrap().reminder.is_some());
    let acked = (h.hall.asked.lock().unwrap().iter()).any(|r| r["cmd"] == "job.ack");
    assert!(!acked && !h.hall.brain.replay().is_empty());
}
