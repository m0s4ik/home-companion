// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

#[test]
fn a_timer_from_the_brain_keeps_its_name() {
    use super::{BrainMsg, parse_event};
    use serde_json::json;
    let t = |v| match parse_event(v) {
        Some(BrainMsg::Timer(s, n)) => (s, n),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        t(json!({"event": "timer", "seconds": 60, "name": "pasta"})),
        (60, Some("Pasta".into()))
    );
    assert_eq!(
        t(json!({"event": "timer", "seconds": 60, "name": " tè "})),
        (60, Some("Tè".into()))
    );
    assert_eq!(t(json!({"event": "timer", "seconds": 30})), (30, None));
    assert_eq!(
        t(json!({"event": "timer", "seconds": 30, "name": ""})),
        (30, None)
    );
}

#[test]
fn ha_token_request_carries_the_choices() {
    let r = super::ha_token_request(
        "t",
        1794150000,
        "http://ha.example:8123",
        "assist_satellite.x",
        &["192.0.2.10".to_string()],
        "it",
        &["todo.shopping".to_string(), "todo.bring_home".to_string()],
        &[],
        "Alfred Kitchen",
        Some(true),
        None,
    );
    // The same shape as the brain's contract (crates/brain/contract).
    let line = include_str!("../../../brain/contract/requests.jsonl")
        .lines()
        .find(|l| l.contains("ha.token"))
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap());
    if let Some(c) = line {
        assert_eq!(r, c);
    }
    assert_eq!(r["calendars"], serde_json::json!([]));
    assert_eq!(r["lists"][1], "todo.bring_home");
}
use super::*;
use std::os::unix::net::UnixListener;

fn contract(file: &str) -> Vec<Value> {
    file.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

const OWN: [&str; 6] = [
    "radio",
    "sounds",
    "intercom",
    "timer_change",
    "alarms",
    "briefing",
];

const LATER: &str = "home_companion_later_1794150000000_0a1b2c3d";

/// The brain's examples (crates/brain/contract) parse into what the screen expects.
#[test]
fn contract_events_parse() {
    use crate::ui::recipe::Asked;
    // The radio's, the sounds', the intercom's and the timers' events go to their own subscriptions
    // (radio/asks.rs, sounds/asks.rs, intercom.rs and alarm_asks.rs test them).
    let got: Vec<BrainMsg> = contract(include_str!("../../../brain/contract/events.jsonl"))
        .into_iter()
        .filter(|v| !OWN.iter().any(|e| v["event"] == *e))
        // A timer for another room is the core's (intercom/signals.rs).
        .filter(|v| v["event"] != "timer" || v["to"].is_null())
        .map(|v| parse_event(v.clone()).unwrap_or_else(|| panic!("{v}")))
        .collect();
    assert_eq!(
        got,
        vec![
            BrainMsg::Changed(Changed {
                id: 41,
                entity_id: "light.kitchen".into(),
                name: "Kitchen light".into(),
                service: "turn_off".into(),
                state: Some("off".into()),
                undo: true,
            }),
            BrainMsg::SentenceDone(7),
            BrainMsg::Confirm {
                id: 42,
                text: "Close Living room blind?".into(),
                names: vec!["Living room blind".into()],
                expires_at: 1_794_150_000,
                needs_pin: false,
                later: false,
                cancels: false,
                undo: true,
            },
            BrainMsg::ConfirmPending {
                id: 42,
                until_ms: 1_794_150_001_000,
            },
            BrainMsg::ConfirmDone {
                id: 42,
                yes: Some(true),
                via: "voice_reflex".into(),
                failed: vec![],
                unsure: false,
            },
            BrainMsg::ConfirmDone {
                id: 42,
                yes: Some(true),
                via: "screen".into(),
                failed: vec!["Living room blind".into()],
                unsure: false,
            },
            BrainMsg::ConfirmDone {
                id: 43,
                yes: Some(false),
                via: "stop".into(),
                failed: vec![],
                unsure: false,
            },
            BrainMsg::ConfirmDone {
                id: 44,
                yes: None,
                via: "timeout".into(),
                failed: vec![],
                unsure: false,
            },
            BrainMsg::ShowView(View::Path("/lovelace/energy".into())),
            BrainMsg::ShowView(View::Camera("camera.front_door".into())),
            BrainMsg::ShowAgenda,
            BrainMsg::TakePhoto,
            BrainMsg::Upcoming(vec![Upcoming {
                start: 1_794_150_000,
                end: 1_794_153_600,
                all_day: false,
                title: "Dentist".into(),
                calendar: "calendar.family".into(),
            }]),
            BrainMsg::Dnd(Some(Some(60))),
            BrainMsg::Dnd(Some(None)),
            BrainMsg::Dnd(None),
            BrainMsg::Notes(vec![
                Note {
                    id: 1,
                    text: "The plumber comes on Tuesday".into(),
                    created: 1_794_150_000,
                },
                Note {
                    id: 2,
                    text: "Water the plants".into(),
                    created: 1_794_153_600,
                },
            ]),
            BrainMsg::Confirm {
                id: 45,
                text: "To turn off Living room light, the PIN is needed.".into(),
                names: vec!["Living room light".into()],
                expires_at: 1_794_150_060,
                needs_pin: true,
                later: false,
                cancels: false,
                undo: false,
            },
            BrainMsg::Confirm {
                id: 46,
                text: "Tomorrow at 8:00, open Living room blind?".into(),
                names: vec!["Living room blind".into()],
                expires_at: 1_794_150_030,
                needs_pin: false,
                later: true,
                cancels: false,
                undo: true,
            },
            BrainMsg::Later(Later::Set {
                id: LATER.into(),
                name: "Living room blind to 20%".into(),
                when: 1_794_211_200,
                repeat: "once".into(),
                pin: false,
            }),
            BrainMsg::Later(Later::Cancelled { id: LATER.into() }),
            BrainMsg::Later(Later::DidNotRun {
                id: LATER.into(),
                name: "Living room blind to 20%".into(),
                when: 1_794_211_200,
                failed: false,
            }),
            BrainMsg::Later(Later::DidNotRun {
                id: LATER.into(),
                name: "Living room blind to 20%".into(),
                when: 1_794_211_200,
                failed: true,
            }),
            BrainMsg::Later(Later::NotSet {
                name: "Living room blind to 20%".into(),
                why: "not_loaded".into(),
            }),
            BrainMsg::Confirm {
                id: 47,
                text: "Remove Living room blind to 20%, tomorrow at 8:00?".into(),
                names: vec!["Living room blind to 20% (tomorrow at 8:00)".into()],
                expires_at: 1_794_150_030,
                needs_pin: false,
                later: true,
                cancels: true,
                undo: false,
            },
            BrainMsg::Later(Later::NotCancelled {
                name: "Living room blind to 20%".into(),
                why: "gone".into(),
            }),
            BrainMsg::Later(Later::NotAsked {
                question: "Remove Living room blind to 20%, tomorrow at 8:00".into(),
            }),
            BrainMsg::Agenda {
                more: false,
                items: vec![AgendaItem {
                    start: 1_794_150_000,
                    end: 1_794_153_600,
                    all_day: false,
                    title: "Dentist".into(),
                    calendar: "calendar.family".into(),
                    calendar_name: "Family".into(),
                }]
            },
            BrainMsg::Changed(Changed {
                id: 48,
                entity_id: "calendar.family".into(),
                name: "Dentist".into(),
                service: "create_event".into(),
                state: None,
                undo: false,
            }),
            BrainMsg::Confirm {
                id: 49,
                text: "Add \"Dentist\" on Thursday, January 7 at 15:00 to the calendar Family?"
                    .into(),
                names: vec!["Dentist".into()],
                expires_at: 1_794_150_045,
                needs_pin: false,
                later: true,
                cancels: false,
                undo: false,
            },
            BrainMsg::ConfirmDone {
                id: 49,
                yes: Some(true),
                via: "screen".into(),
                failed: vec!["Dentist".into()],
                unsure: true,
            },
            BrainMsg::Agenda {
                more: true,
                items: vec![],
            },
            BrainMsg::Recipe(Asked::Show(crate::ui::recipe::sample(
                "Risotto",
                "4 people",
                "Rice=320 g|Salt",
                "Toast the rice.=2|Serve.",
            ))),
            BrainMsg::Recipe(Asked::Close),
            BrainMsg::Recipe(Asked::Next),
            BrainMsg::Recipe(Asked::Back),
        ]
    );
    for unknown in [
        json!({"event": "later", "change": "new_in_v9", "id": LATER}),
        json!({"event": "later", "change": "set", "name": "no id", "when": 1}),
    ] {
        assert_eq!(parse_event(unknown), None);
    }
    assert_eq!(
        parse_event(json!({"event": "show_view", "path": "lovelace"})),
        None
    );
    assert_eq!(
        parse_event(json!({"event": "show_view", "camera": "light.x"})),
        None
    );
    assert_eq!(parse_event(json!({"event": "new_in_v9"})), None);
}

#[test]
fn the_room_of_the_device() {
    assert_eq!(
        room_of(&json!({"ok": true, "area_id": "kids_room", "room": "Kids room"})),
        Some(("kids_room".into(), "Kids room".into()))
    );
    assert_eq!(
        room_of(&json!({"ok": true, "area_id": "kids_room"})),
        Some(("kids_room".into(), "kids_room".into()))
    );
    for none in [
        json!({"ok": false, "code": "no_area", "error": "no area"}),
        json!({"ok": true, "area_id": null}),
        json!({"ok": true, "area_id": ""}),
        json!(null),
    ] {
        assert_eq!(room_of(&none), None, "{none}");
    }
    assert!(no_area(
        &json!({"ok": false, "code": "no_area", "error": "none"})
    ));
    for unknown in [
        json!({"ok": false, "error": "Home Assistant is not configured"}),
        json!({"ok": false}),
        json!(null),
    ] {
        assert!(!no_area(&unknown), "{unknown}");
    }
}

#[test]
fn contract_requests_match() {
    let req = contract(include_str!("../../../brain/contract/requests.jsonl"));
    assert_eq!(confirm_answer(42, true, Via::Screen), req[0]);
    assert_eq!(undo(41), req[1]);
    assert_eq!(turn(7, "Close the living room blind.", None, false), req[3]);
    assert_eq!(turn(8, "sì", Some(42), true), req[4]);
    assert_eq!(turn_end(7, "Done."), req[5]);
    assert_eq!(confirm_answer(42, false, Via::Stop), req[6]);
    assert_eq!(confirm_answer(42, true, Via::VoiceReflex), req[7]);
    assert_eq!(json!({"cmd": "notes.list"}), req[8]);
    assert_eq!(note_add("The plumber comes on Tuesday"), req[9]);
    assert_eq!(note_edit(1, "The plumber comes on Wednesday"), req[10]);
    assert_eq!(note_delete(1), req[11]);
    // Then the radio's, the sounds' and the intercom's (tested where they are made).
    assert!(req[12..14].iter().all(|r| r["cmd"] == "radio.result"));
    assert!(req[14..16].iter().all(|r| r["cmd"] == "sounds.result"));
    assert_eq!(req[16]["cmd"], "intercom.result");
    assert_eq!(req[17]["cmd"], "intercom.signal");
    assert_eq!(turn(9, "Tomorrow at nine", None, true), req[18]);
    assert_eq!(room_lock_set(Some("kids_room")), req[19]);
    assert_eq!(room_lock_set(None), req[20]);
    assert_eq!(room_lock_here(), req[21]);
    assert_eq!(confirm_answer(45, true, Via::Pin), req[22]);
    assert_eq!(later_list(), req[23]);
    assert_eq!(later_cancel(LATER, Via::Screen), req[24]);
    assert_eq!(later_cancel(LATER, Via::Pin), req[25]);
    assert_eq!(listening(), req[26]);
    // The timers' answer (alarm_asks.rs tests it).
    assert_eq!(req[27]["cmd"], "alarms.result");
    assert_eq!(briefing_now(23, "weather.home"), req[30]);
    assert_eq!(briefing_done(), req[31]);
    // The memory switched off on the screen (the same request as at every token).
    assert_eq!(
        (&req[32]["cmd"], &req[32]["memory"]),
        (&json!("ha.token"), &json!(false))
    );
    // A timer for another room (intercom/tests.rs).
    assert_eq!(req[33]["cmd"], "timer.result");
    assert_eq!(req[34]["cmd"], "intercom.signal");
    // A reminder nobody in its room took (core/bells.rs).
    assert_eq!(req[35]["cmd"], "job.here");
    // Another assistant answers.
    assert_eq!(
        (&req[36]["cmd"], &req[36]["own_agent"]),
        (&json!("ha.token"), &json!(false))
    );
    assert_eq!(req.len(), 37);
}

/// A settings file that cannot be read says nothing of the memory: the brain keeps what it has.
#[test]
fn a_broken_settings_file_does_not_switch_the_memory_on() {
    let file = std::env::temp_dir().join(format!("hc-settings-brain-{}.toml", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let settings = crate::settings::Settings::in_file(file.clone());
    let told = || {
        let (memory, own) = settings.for_the_brain();
        let r = ha_token_request("t", 1, "", "", &[], "it", &[], &[], "A", memory, own);
        (r.get("memory").cloned(), r.get("own_agent").cloned())
    };
    let is = |b: bool| Some(json!(b));
    assert_eq!(told(), (is(true), is(true)), "no file yet");
    settings.save_memory(false);
    assert_eq!(told(), (is(false), is(true)));
    settings.save_assistant(&crate::ha::setup::Choice {
        assistant: "p1".into(),
        ..Default::default()
    });
    assert_eq!(told(), (is(false), is(false)));
    std::fs::write(&file, "memory = false\nvolume = ").unwrap();
    assert_eq!(told(), (None, None));
    std::fs::write(&file, "memory = \"no\"").unwrap();
    assert_eq!(told(), (None, is(true)));
    std::fs::remove_file(&file).unwrap();
    // One that is there and cannot be read.
    std::fs::create_dir(&file).unwrap();
    assert_eq!(told(), (None, None));
    let _ = std::fs::remove_dir(&file);
}

#[test]
fn a_bell_rung_before_the_wait_is_heard_once() {
    let b = Bell::new();
    b.ring();
    b.ring();
    assert!(b.wait(Duration::from_secs(5)));
    assert!(!b.wait(Duration::from_millis(1)));
}

/// Home Assistant slow to answer about the commands for later holds up nothing else.
#[test]
fn a_slow_list_does_not_hold_up_the_rest() {
    let dir =
        std::env::temp_dir().join(format!("home-companion-brain-later-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("brain.sock");
    let _ = std::fs::remove_file(&path);
    let l = UnixListener::bind(&path).unwrap();
    let (go_tx, go) = channel::<()>();
    std::thread::spawn(move || {
        let mut go = Some(go);
        for c in l.incoming() {
            let mut c = c.unwrap();
            let mut line = String::new();
            BufReader::new(c.try_clone().unwrap())
                .read_line(&mut line)
                .unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            match v["cmd"].as_str().unwrap() {
                "subscribe" => {}
                "later.list" => {
                    let go = go.take().unwrap();
                    std::thread::spawn(move || {
                        let _ = go.recv();
                        let _ = writeln!(c, "{}", json!({"ok": true, "items": []}));
                    });
                }
                _ => writeln!(c, "{}", json!({"ok": true})).unwrap(),
            }
        }
    });
    let link = BrainLink::start_at(path);
    link.send_later(later_list());
    link.send(undo(41));
    let next = || {
        for _ in 0..500 {
            match link.try_recv() {
                Some(BrainMsg::Present(_)) | None => std::thread::sleep(Duration::from_millis(10)),
                Some(m) => return m,
            }
        }
        panic!("no answer")
    };
    assert!(matches!(next(), BrainMsg::Reply { cmd, .. } if cmd == "control.undo"));
    go_tx.send(()).unwrap();
    assert_eq!(
        next(),
        BrainMsg::LaterReply {
            req: later_list(),
            answer: Some(json!({"ok": true, "items": []})),
        }
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Requests reach the brain in the order they were made, even when it answers slowly.
#[test]
fn ordered_requests_arrive_in_order() {
    let dir = std::env::temp_dir().join(format!(
        "home-companion-brain-ordered-{}",
        std::process::id()
    ));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("brain.sock");
    let _ = std::fs::remove_file(&path);
    let l = UnixListener::bind(&path).unwrap();
    let (got_tx, got_rx) = channel::<i64>();
    std::thread::spawn(move || {
        let mut seed: u64 = 7;
        for c in l.incoming() {
            let mut c = c.unwrap();
            // Every connection answered on its own thread, after a short "random" delay.
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let delay = Duration::from_millis((seed >> 33) % 15);
            let got_tx = got_tx.clone();
            std::thread::spawn(move || {
                let mut line = String::new();
                BufReader::new(c.try_clone().unwrap())
                    .read_line(&mut line)
                    .unwrap();
                let v: Value = serde_json::from_str(&line).unwrap();
                std::thread::sleep(delay);
                let _ = got_tx.send(v["n"].as_i64().unwrap());
                let _ = writeln!(c, "{}", json!({"ok": true}));
            });
        }
    });
    let o = Ordered::start(path);
    for n in 0..20 {
        o.send(json!({"cmd": "turn", "n": n}));
    }
    let got: Vec<i64> = (0..20)
        .map(|_| got_rx.recv_timeout(Duration::from_secs(5)).unwrap())
        .collect();
    assert_eq!(got, (0..20).collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_missing_socket_drops_the_request() {
    let o = Ordered::start(PathBuf::from("/nonexistent/brain.sock"));
    o.send(json!({"cmd": "turn"}));
}

#[test]
fn requests_and_events() {
    let dir =
        std::env::temp_dir().join(format!("home-companion-brain-link-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("brain.sock");
    let _ = std::fs::remove_file(&path);
    let l = UnixListener::bind(&path).unwrap();
    std::thread::spawn(move || {
        for c in l.incoming() {
            let mut c = c.unwrap();
            std::thread::spawn(move || {
                let mut r = BufReader::new(c.try_clone().unwrap());
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let v: Value = serde_json::from_str(&line).unwrap();
                match v["cmd"].as_str().unwrap() {
                    "subscribe" => {
                        writeln!(c, "{}", json!({"ok": true})).unwrap();
                        writeln!(c, "{}", json!({"event": "notify", "id": 7, "text": "pane"}))
                            .unwrap();
                        std::thread::sleep(Duration::from_secs(2));
                    }
                    _ => writeln!(c, "{}", json!({"ok": true, "facts": 3})).unwrap(),
                }
            });
        }
    });
    let link = BrainLink::start_at(path);
    link.ask("status");
    let mut got = Vec::new();
    let until = std::time::Instant::now() + Duration::from_secs(5);
    let done = |got: &[BrainMsg]| {
        got.contains(&BrainMsg::Present(true))
            && got.iter().any(|m| matches!(m, BrainMsg::Notify(_)))
            && got.iter().any(|m| matches!(m, BrainMsg::Reply { .. }))
    };
    while !done(&got) && std::time::Instant::now() < until {
        match link.try_recv() {
            Some(m) => got.push(m),
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    assert!(got.contains(&BrainMsg::Present(true)), "{got:?}");
    assert!(
        got.iter()
            .any(|m| matches!(m, BrainMsg::Notify(v) if v["id"] == 7))
    );
    assert!(got.iter().any(|m| matches!(m, BrainMsg::Reply { cmd, answer: Some(a) } if cmd == "status" && a["facts"] == 3)));
    let _ = std::fs::remove_dir_all(dir);
}

/// The titles are somebody else's words: one line, not too long, not too many.
#[test]
fn the_agenda_is_bounded() {
    let item = serde_json::json!({"start": 1, "title": format!("a\nb{}", "x".repeat(200)),
        "calendar_name": "n".repeat(90)});
    let v = serde_json::json!({"event": "agenda", "items": vec![item; 60]});
    let Some(BrainMsg::Agenda { items: a, .. }) = parse_event(v) else {
        panic!()
    };
    assert_eq!(a.len(), 40);
    assert!(a[0].title.starts_with("a bx") && a[0].title.chars().count() == 80);
    assert_eq!(a[0].calendar_name.len(), 40);
}
