// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! "Only its own room" from the voice to the house: the core with the fake Home Assistant's
//! pipeline, and the brain itself on its real socket, with the fake Home Assistant whose house it
//! moves. What the screen does with the brain's questions is done here as it does it
//! (`ui/screen.rs`, `render_house`); the pages and the pad have their own test with the brain
//! (`ui/screen/room_lock_ui.rs`).

mod common;
#[path = "../../brain/tests/common/mod.rs"]
mod house;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use brain::agent::Brain;
use brain::config::Config;
use brain::control::Hub;
use common::*;
use home_companion::brain_link::{self, BrainLink, BrainMsg, BrainPort, Via};
use home_companion::core::{CoreEvent, Phase, UiEvent};
use serde_json::{Value, json};
use wyoming::fake_ha::{Scenario, Step, answer_wav};

const ROOM: &str = "kids_room";

/// A house of two rooms, the device's (Kids room) and another, and the brain in front of it.
struct Rig {
    brain: Arc<Brain>,
    house: house::Fake,
    cfg: Config,
    dir: PathBuf,
    /// The last question the brain asked.
    asked: Arc<AtomicI64>,
}

/// The brain as its own `main` starts it: the control socket and the questions' clock.
fn start(cfg: &Config, sock: &Path) -> Arc<Brain> {
    let b = Arc::new(Brain::new(cfg.clone()).unwrap());
    let hub = Arc::new(Hub::default());
    b.set_hub(hub.clone());
    brain::control::start(b.clone(), hub, &sock.display().to_string()).unwrap();
    let q = b.clone();
    std::thread::spawn(move || {
        loop {
            q.wait_questions(Duration::from_millis(50));
            q.poll_questions();
        }
    });
    b
}

/// What Home Assistant's agent does with the words, as a tool call.
fn the_agent(text: &str) -> Option<Value> {
    let (entity, service, words) = match text {
        "spegni la lampada dei bambini" => ("light.kids", "turn_off", "la lampada dei bambini"),
        "spegni la luce del soggiorno" => ("light.living", "turn_off", "la luce del soggiorno"),
        "chiudi la tapparella" => ("cover.living", "close_cover", "la tapparella"),
        _ => return None,
    };
    Some(json!({"entity_id": entity, "service": service, "place_words": words}))
}

/// The core's requests in their order, and Home Assistant's agent, which calls the brain's tool
/// when it has heard the words.
struct ToTheBrain(std::sync::Mutex<Sender<Value>>);

impl BrainPort for ToTheBrain {
    fn send(&self, req: Value) {
        let _ = self.0.lock().unwrap().send(req);
    }
}

impl Rig {
    fn new(name: &str) -> Rig {
        let house = house::Fake {
            exposed: house::exposed(&[
                ("light.kids", "Kids lamp", ""),
                ("light.living", "Living room light", ""),
                ("cover.living", "Living room blind", "shutter"),
            ]),
            areas: vec![
                ("light.kids", "Kids room"),
                ("light.living", "Living room"),
                ("cover.living", "Living room"),
                ("assist_satellite.kids", "Kids room"),
            ],
            states: vec![("assist_satellite.kids", "Alfred Kids")],
            ..house::Fake::default()
        };
        let (mut cfg, dir) = house::setup(&format!("body-{name}"), &house::fake_ha(house.clone()));
        cfg.language = "en".into();
        cfg.jobs.satellite_entity = "assist_satellite.kids".into();
        Rig {
            brain: start(&cfg, &dir.join("brain.sock")),
            house,
            cfg,
            dir,
            asked: Arc::default(),
        }
    }

    /// Another process of the same brain (its memory, its settings), on a socket of its own.
    fn restarted(&self, n: u32) -> (Arc<Brain>, PathBuf) {
        let sock = self.dir.join(format!("brain{n}.sock"));
        (start(&self.cfg, &sock), sock)
    }

    fn request(&self, req: Value) -> Value {
        brain_link::request(&self.dir.join("brain.sock"), &req).expect("the brain answers")
    }

    /// What Home Assistant was asked to move (not the scenes behind "Undo").
    fn moved(&self) -> Vec<String> {
        let mut all = house::services(&self.house);
        all.retain(|s| !s.starts_with("scene.create"));
        all
    }

    fn asked(&self) -> i64 {
        self.asked.load(Ordering::SeqCst)
    }

    /// The core's port and the screen's link, on the brain's socket; `room`: what the body says
    /// at the connection, as [`home_companion::room_lock`] has it.
    fn wire(&self, room: Option<&'static str>) -> Wire {
        let sock = self.dir.join("brain.sock");
        let (brain, asked) = (self.brain.clone(), self.asked.clone());
        Box::new(move |core| {
            let link = BrainLink::start_at(sock.clone());
            let (told, ready) = channel();
            std::thread::spawn(move || {
                loop {
                    let Some(m) = link.try_recv() else {
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    };
                    let ev = match m {
                        BrainMsg::Present(true) => {
                            link.send(brain_link::room_lock_set(room));
                            continue;
                        }
                        BrainMsg::Reply { cmd, answer } if cmd == "room_lock.set" => {
                            let _ = told.send(answer);
                            continue;
                        }
                        BrainMsg::Confirm {
                            id,
                            text,
                            needs_pin,
                            ..
                        } => {
                            asked.store(id, Ordering::SeqCst);
                            if needs_pin {
                                UiEvent::PinQuestion(id, text)
                            } else {
                                UiEvent::Question(id, text)
                            }
                        }
                        BrainMsg::ConfirmPending { id, until_ms } => {
                            UiEvent::QuestionPending(id, until_ms as u64)
                        }
                        BrainMsg::ConfirmDone { id, yes, via, .. } => {
                            UiEvent::QuestionClosed { id, yes, via }
                        }
                        _ => continue,
                    };
                    if core.send(CoreEvent::Ui(ev)).is_err() {
                        return;
                    }
                }
            });
            let a = ready.recv_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(a, Some(json!({"ok": true})), "room_lock.set");
            let (tx, rx) = channel::<Value>();
            std::thread::spawn(move || {
                for req in rx {
                    brain_link::request(&sock, &req);
                    let call = (req["cmd"] == "turn")
                        .then(|| the_agent(req["text"].as_str().unwrap()))
                        .flatten();
                    if let Some(args) = call {
                        brain.mcp_call("home_control", &args);
                    }
                }
            });
            Box::new(ToTheBrain(std::sync::Mutex::new(tx)))
        })
    }

    /// The body with this brain; `room`: held to it (the brain has said so before the body
    /// starts, [`Rig::wire`]), its voice sealed.
    fn body(&self, room: Option<&'static str>, steps: Vec<Step>, presses: Vec<Press>) -> Setup {
        let state = self.dir.join("body");
        std::fs::create_dir_all(&state).unwrap();
        if room.is_some() {
            std::fs::write(state.join(home_companion::room_lock::FILE), "{}").unwrap();
        }
        let mut s = Setup::new(Scenario { ping: false, steps }, presses);
        s.state_dir = Some(state);
        s.sealed = room.is_some();
        s.held = room.is_some();
        s.brain = Some(self.wire(room));
        s
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Home Assistant hears `text`, thinks for `think_ms` (its agent calls the brain) and answers.
fn hears(text: &str, think_ms: u64) -> Vec<Step> {
    vec![
        Step::WaitDetection { timeout_ms: 20_000 },
        Step::CollectAudio {
            min_ms: 800,
            max_ms: 12_000,
        },
        Step::SendTranscript { text: text.into() },
        Step::Sleep { ms: think_ms },
        Step::SendSynthesize {
            text: "Fatto.".into(),
        },
        Step::SendWav { path: answer_wav() },
        Step::ExpectPlayed { timeout_ms: 4000 },
    ]
}

fn connected(then: Vec<Vec<Step>>, bye_ms: u64) -> Vec<Step> {
    let mut v = vec![Step::Connect, Step::RunSatellite, Step::Sleep { ms: 300 }];
    v.extend(then.into_iter().flatten());
    v.extend([Step::Sleep { ms: bye_ms }, Step::Disconnect]);
    v
}

fn no_failures(r: &Run) {
    assert!(r.record.failures.is_empty(), "{:?}", r.record.failures);
    assert!(!r.views.contains(&Phase::Error), "{:?}", r.views);
}

/// Said in its room, about its room: at once, nothing asked.
#[test]
fn a_command_on_its_own_room_goes_at_once() {
    let rig = Rig::new("own");
    let said = "spegni la lampada dei bambini";
    let steps = connected(vec![hears(said, 800)], 1000);
    let r = run_setup(
        rig.body(Some(ROOM), steps, vec![TALK_AT_HOME])
            .utts(vec![Utt::says(said)]),
    );
    no_failures(&r);
    assert_eq!(rig.moved(), ["light.turn_off light.kids"]);
    assert_eq!(rig.asked(), 0, "nothing asked");
    assert!(r.port("confirm.answer").is_empty());
}

/// Another room: the brain asks for the PIN, a touched or a spoken yes does nothing, and nothing
/// but the PIN moves the house.
#[test]
fn another_room_waits_for_the_pin() {
    static RIG: OnceLock<Rig> = OnceLock::new();
    let rig = RIG.get_or_init(|| Rig::new("pin"));
    fn touched() -> UiEvent {
        let rig = RIG.get().unwrap();
        assert_ne!(rig.asked(), 0, "asked by now");
        UiEvent::QuestionAnswer {
            id: rig.asked(),
            yes: true,
        }
    }
    fn typed() -> UiEvent {
        let rig = RIG.get().unwrap();
        let id = rig.asked();
        // Not even said straight to the brain, by a body that forgot what the question needs: as
        // its own yes, or as words that answer it.
        for via in [Via::Screen, Via::VoiceReflex] {
            let a = rig.request(brain_link::confirm_answer(id, true, via));
            assert_eq!(a["state"], "open", "{via:?}: {a}");
        }
        rig.request(brain_link::turn(99, "yes", Some(id), false));
        // Time for whatever a yes had started.
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(rig.moved(), Vec::<String>::new());
        UiEvent::PinAnswer(id)
    }
    let steps = connected(
        vec![hears("chiudi la tapparella", 3000), hears("sì", 500)],
        4500,
    );
    let presses = vec![
        TALK_AT_HOME,
        press(When::Port("turn", 1), 1200, touched),
        press(When::View(Phase::Home), 300, talk),
        press(When::Port("turn", 2), 300, typed),
    ];
    let r = run_setup(
        rig.body(Some(ROOM), steps, presses)
            .utts(vec![Utt::says("chiudi la tapparella"), Utt::says("sì")]),
    );
    no_failures(&r);
    let listening = r.views.iter().filter(|p| **p == Phase::Listening).count();
    assert_eq!(listening, 2, "none for the question: {:?}", r.views);
    assert_eq!(
        r.port("turn")[1],
        json!({"cmd": "turn", "id": 2, "text": "sì", "answers": null}),
        "said to Home Assistant, not to the question"
    );
    assert_eq!(
        r.port("confirm.answer"),
        [brain_link::confirm_answer(rig.asked(), true, Via::Pin)]
    );
    assert_eq!(rig.moved(), ["cover.close_cover cover.living"]);
}

/// The mode off, with the same brain and body: another room at once, and a blind after a spoken
/// yes, as before there was a mode.
#[test]
fn with_the_mode_off_a_yes_is_enough() {
    let rig = Rig::new("mode-off");
    let light = "spegni la luce del soggiorno";
    let steps = connected(
        vec![hears(light, 800), hears("chiudi la tapparella", 1500)],
        3500,
    );
    let presses = vec![TALK_AT_HOME, press(When::View(Phase::Home), 300, talk)];
    let r = run_setup(rig.body(None, steps, presses).utts(vec![
        Utt::says(light),
        Utt::says("chiudi la tapparella"),
        Utt::says("sì"),
    ]));
    no_failures(&r);
    let listening = r.views.iter().filter(|p| **p == Phase::Listening).count();
    assert_eq!(listening, 3, "one for the question: {:?}", r.views);
    assert_eq!(
        r.port("confirm.answer"),
        [brain_link::confirm_answer(
            rig.asked(),
            true,
            Via::VoiceReflex
        )]
    );
    assert_eq!(
        rig.moved(),
        [
            "light.turn_off light.living",
            "cover.close_cover cover.living"
        ]
    );
}

/// A brain that starts again holds the device to its room before the body has said a word, and
/// what the body says at the connection wins: the file removed while it was off, no lock.
#[test]
fn a_restarted_brain_is_held_to_the_room_at_once() {
    let rig = Rig::new("restart");
    let ok = json!({"ok": true});
    assert_eq!(rig.request(brain_link::room_lock_set(Some(ROOM))), ok);
    let close = the_agent("chiudi la tapparella").unwrap();

    let (b, sock) = rig.restarted(2);
    let (a, _) = b.mcp_call("home_control", &close);
    assert_eq!(a["asked"]["needs"], "pin", "{a}");
    assert_eq!(a["done"], json!([]), "{a}");
    let id = a["asked"]["id"].as_i64().unwrap();
    // The body that connects now is told of the question, and that it takes the PIN.
    let link = BrainLink::start_at(sock.clone());
    let mut waited = 0;
    let needs = loop {
        match link.try_recv() {
            Some(BrainMsg::Confirm {
                id: q, needs_pin, ..
            }) if q == id => break needs_pin,
            Some(_) => {}
            None => {
                assert!(waited < 1000, "never told");
                waited += 1;
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    };
    assert!(needs);
    let answer = |via| brain_link::request(&sock, &brain_link::confirm_answer(id, true, via));
    assert_eq!(answer(Via::Screen).unwrap()["state"], "open");
    assert_eq!(rig.moved(), Vec::<String>::new());
    assert_eq!(answer(Via::Pin).unwrap()["ok"], true);
    for _ in 0..1000 {
        if !rig.moved().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(rig.moved(), ["cover.close_cover cover.living"]);

    let off = brain_link::request(&sock, &brain_link::room_lock_set(None));
    assert_eq!(off, Some(ok));
    let (b, _) = rig.restarted(3);
    let light = the_agent("spegni la luce del soggiorno").unwrap();
    let (a, _) = b.mcp_call("home_control", &light);
    assert_eq!(a["done"], json!(["Living room light"]), "{a}");
}
