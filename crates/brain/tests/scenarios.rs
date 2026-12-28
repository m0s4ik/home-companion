// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The Yes/No question of the house commands, row by row: scripted sequences of what Home
//! Assistant's model calls (there is no model in the brain: the script is the model), what the
//! body sends (turns, answers on the screen, by voice, by the stop word) and how time passes (a
//! hand-driven clock: no row sleeps). Every bug found in the field becomes one more row.

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use brain::agent::Brain;
use brain::clock::ManualClock;
use brain::config::Config;
use brain::control::Hub;
use brain::question::CONFIRM_DELAY_MS;
use common::*;
use serde_json::{Value, json};

/// One row's world: the brain on a manual clock, the fake house, the body's event stream.
struct S {
    b: Arc<Brain>,
    f: Fake,
    clock: Arc<ManualClock>,
    hub: Arc<Hub>,
    ev: Events,
    seen: usize,
    cfg: Config,
    dir: PathBuf,
}

/// The fixture house (generic names only).
fn house() -> Fake {
    Fake {
        exposed: exposed(&[
            ("light.kitchen", "Kitchen light", ""),
            ("light.office_left", "Office left", ""),
            ("light.office_right", "Office right", ""),
            ("light.office", "Office", ""),
            ("cover.living_left", "Living room left blind", "shutter"),
            ("cover.living_right", "Living room right blind", "shutter"),
            ("cover.office", "Office blind", "shutter"),
            ("valve.garden", "Garden water", "water"),
            ("lock.front", "Front door", ""),
            ("cover.garage", "Garage door", "garage"),
        ]),
        areas: vec![
            ("light.kitchen", "Kitchen"),
            ("light.office_left", "Office"),
            ("light.office_right", "Office"),
            ("light.office", "Office"),
            ("cover.living_left", "Living room"),
            ("cover.living_right", "Living room"),
            ("cover.office", "Office"),
        ],
        groups: vec![(
            "light.office",
            vec!["light.office_left", "light.office_right"],
        )],
        states: vec![("todo.shopping", "Shopping")],
        ..Fake::default()
    }
}

impl S {
    fn new(name: &str) -> S {
        S::with(name, |_| {})
    }

    fn with(name: &str, tweak: impl FnOnce(&mut Config)) -> S {
        let f = house();
        let (mut cfg, dir) = setup(&format!("scenario-{name}"), &fake_ha(f.clone()));
        cfg.lists.shopping = "todo.shopping".into();
        tweak(&mut cfg);
        let clock = Arc::new(ManualClock::new(1_794_150_000_000));
        let b = Arc::new(Brain::with_clock(cfg.clone(), clock.clone()).unwrap());
        let hub = Arc::new(Hub::default());
        b.set_hub(hub.clone());
        let ev = Events::join(&hub);
        S {
            b,
            f,
            clock,
            hub,
            ev,
            seen: 0,
            cfg,
            dir,
        }
    }

    fn now(&self) -> i64 {
        use brain::clock::Clock;
        self.clock.now_ms()
    }

    /// The model calls a tool: its result (an error as `{"error": …}`).
    fn call(&self, name: &str, args: Value) -> Value {
        self.b.mcp_call(name, &args).0
    }

    fn control(&self, req: Value) -> Value {
        brain::control::answer(&self.b, &req).0
    }

    /// Home Assistant's transcript of the body's conversation `id`.
    fn turn(&self, id: u64, text: &str, answers: Option<i64>) -> Value {
        self.control(json!({"cmd": "turn", "id": id, "text": text, "answers": answers}))
    }

    fn turn_end(&self, id: u64, said: &str) -> Value {
        self.control(json!({"cmd": "turn.end", "id": id, "said": said}))
    }

    /// The body answers question `id` (the request, then the brain's clock work).
    fn answer(&self, id: i64, yes: bool, via: &str) -> Value {
        let r = self.control(json!({"cmd": "confirm.answer", "id": id, "yes": yes, "via": via}));
        self.b.poll_questions();
        r
    }

    fn advance(&self, ms: i64) {
        self.clock.advance(ms);
        self.b.poll_questions();
    }

    /// A body that (re)connects: what the brain replays to it.
    fn subscribe(&self) -> Vec<Value> {
        let (_, sub) = brain::control::answer(&self.b, &json!({"cmd": "subscribe"}));
        assert!(sub);
        self.b.replay()
    }

    /// The services called since the last look: "domain.service entity_id [data]".
    fn services(&mut self) -> Vec<String> {
        let calls = self.f.calls.lock().unwrap().clone();
        let out = calls[self.seen..]
            .iter()
            .filter(|c| c["type"] == "call_service")
            .map(|c| {
                let (d, s) = (
                    c["domain"].as_str().unwrap(),
                    c["service"].as_str().unwrap(),
                );
                if d == "scene" && s == "create" {
                    return "scene.create".to_string();
                }
                let mut data = c["service_data"].clone();
                let id = data["entity_id"].as_str().unwrap_or("").to_string();
                data.as_object_mut().unwrap().remove("entity_id");
                if data.as_object().unwrap().is_empty() {
                    format!("{d}.{s} {id}")
                } else {
                    format!("{d}.{s} {id} {data}")
                }
            })
            .collect();
        self.seen = calls.len();
        out
    }

    /// Exactly these services and these events (by name) since the last look; the events back.
    fn expect(&mut self, services: &[&str], events: &[&str]) -> Vec<Value> {
        let mut got = self.services();
        // The Undo snapshot before a house command is the house module's business: a row that
        // cares names it, the others look at the commands only.
        if !services.iter().any(|x| x.starts_with("scene.create")) {
            got.retain(|x| !x.starts_with("scene.create"));
        }
        assert_eq!(got, services, "services");
        let ev = self.ev.drain();
        let names: Vec<&str> = ev.iter().map(|e| e["event"].as_str().unwrap()).collect();
        assert_eq!(names, events, "events: {ev:?}");
        ev
    }

    /// The first question of a call's result.
    fn asked(r: &Value) -> i64 {
        r["asked"]["id"]
            .as_i64()
            .unwrap_or_else(|| panic!("nothing asked: {r}"))
    }
}

impl Drop for S {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn close(entity: &str) -> Value {
    json!({"entity_id": entity, "service": "close_cover"})
}

fn assert_shape(r: &Value) {
    for k in ["done", "refused", "failed"] {
        assert!(r[k].is_array(), "{k} in {r}");
    }
    assert!(r.get("asked").is_some(), "asked in {r}");
}

use brain::question::SAY_NOTHING;

#[test]
fn b01_close_one_cover_asks() {
    let mut s = S::new("b01");
    let r = s.call(
        "home_control",
        json!({"entity_id": "cover.living_left", "service": "close"}),
    );
    assert_shape(&r);
    assert_eq!(r["say"], SAY_NOTHING, "{r}");
    let q = S::asked(&r);
    let ev = s.expect(&[], &["confirm"]);
    assert_eq!(ev[0]["id"], q);
    assert_eq!(ev[0]["names"], json!(["Living room left blind"]));
    assert_eq!(ev[0]["expires_at"], s.now() / 1000 + 30);
}

#[test]
fn b02_position_zero_keeps_its_service() {
    let mut s = S::new("b02");
    let r = s.call(
        "home_control",
        json!({"entity_ids": ["cover.living_left"], "service": "set_cover_position", "data": {"position": 0}}),
    );
    let q = S::asked(&r);
    let text = r["asked"]["question"].as_str().unwrap();
    assert!(
        text.starts_with("Chiudo") || text.starts_with("Close"),
        "{text}"
    );
    s.expect(&[], &["confirm"]);
    s.answer(q, true, "screen");
    s.expect(
        &[r#"cover.set_cover_position cover.living_left {"position":0}"#],
        &["changed", "confirm_done"],
    );
}

#[test]
fn b03_a_room_with_one_cover_asks() {
    let mut s = S::new("b03");
    let r = s.call(
        "home_control",
        json!({"area": "Office", "domain": "cover", "service": "close_cover"}),
    );
    assert_shape(&r);
    S::asked(&r);
    assert_eq!(r["done"], json!([]));
    s.expect(&[], &["confirm"]);
}

#[test]
fn b04_a_room_with_two_covers_one_question() {
    let mut s = S::new("b04");
    let r = s.call(
        "home_control",
        json!({"area": "Living room", "domain": "cover", "service": "close_cover"}),
    );
    let q = S::asked(&r);
    let ev = s.expect(&[], &["confirm"]);
    assert_eq!(ev[0]["names"].as_array().unwrap().len(), 2);
    s.answer(q, true, "screen");
    let ev = s.expect(
        &[
            "cover.close_cover cover.living_left",
            "cover.close_cover cover.living_right",
        ],
        &["changed", "changed", "confirm_done"],
    );
    assert_eq!(ev[0]["undo"], true);
    assert_eq!(ev[1]["undo"], true);
    assert_eq!(
        ev[2],
        json!({"event": "confirm_done", "id": q, "yes": true, "via": "screen", "failed": []})
    );
}

#[test]
fn b05_a_no_then_the_same_call_in_the_same_turn() {
    let mut s = S::new("b05");
    s.turn(7, "chiudi la tapparella", None);
    let r = s.call("home_control", close("cover.office"));
    let q = S::asked(&r);
    s.expect(&[], &["confirm"]);
    s.answer(q, false, "screen");
    let ev = s.expect(&[], &["confirm_done"]);
    assert_eq!(
        (ev[0]["yes"].clone(), ev[0]["via"].clone()),
        (json!(false), json!("screen"))
    );
    let mut again = close("cover.office");
    again["confirm_id"] = json!(q);
    let r = s.call("home_control", again);
    assert_eq!(r["state"], "answered_no", "{r}");
    assert!(r["asked"].is_null());
    s.expect(&[], &[]);
}

fn after_a_no_a_new_turn_asks_again(name: &str, later_ms: i64) {
    let mut s = S::new(name);
    s.turn(7, "chiudi la tapparella", None);
    let q = S::asked(&s.call("home_control", close("cover.office")));
    s.answer(q, false, "screen");
    s.expect(&[], &["confirm", "confirm_done"]);
    s.advance(later_ms);
    s.turn(8, "chiudi la tapparella", None);
    let mut again = close("cover.office");
    again["confirm_id"] = json!(q);
    let r = s.call("home_control", again);
    let q2 = S::asked(&r);
    assert_ne!(q2, q);
    let ev = s.expect(&[], &["confirm"]);
    assert_eq!(ev[0]["id"], q2);
}

#[test]
fn b06_after_a_no_a_new_turn_asks_again() {
    after_a_no_a_new_turn_asks_again("b06", 10_000);
}

#[test]
fn b07_after_a_no_minutes_later_asks_again() {
    after_a_no_a_new_turn_asks_again("b07", 300_000);
}

#[test]
fn b08_a_screen_yes_executes_without_pending() {
    let mut s = S::new("b08");
    let q = S::asked(&s.call("home_control", close("cover.office")));
    s.expect(&[], &["confirm"]);
    let r = s.answer(q, true, "screen");
    assert_eq!(r["ok"], true, "{r}");
    let ev = s.expect(
        &["cover.close_cover cover.office"],
        &["changed", "confirm_done"],
    );
    assert_eq!(ev[1]["via"], "screen");
}

#[test]
fn b09_a_voice_yes_waits_a_second() {
    let mut s = S::new("b09");
    let q = S::asked(&s.call("home_control", close("cover.office")));
    s.expect(&[], &["confirm"]);
    let r = s.answer(q, true, "voice_reflex");
    assert_eq!(r["state"], "confirming", "{r}");
    let ev = s.expect(&[], &["confirm_pending"]);
    assert_eq!(ev[0]["until_ms"], s.now() + CONFIRM_DELAY_MS);
    s.advance(CONFIRM_DELAY_MS - 1);
    s.expect(&[], &[]);
    s.advance(1);
    let ev = s.expect(
        &["cover.close_cover cover.office"],
        &["changed", "confirm_done"],
    );
    assert_eq!(
        ev[1],
        json!({"event": "confirm_done", "id": q, "yes": true, "via": "voice_reflex", "failed": []})
    );
}

fn voice_yes_then(name: &str, yes: bool, via: &str) -> S {
    let mut s = S::new(name);
    let q = S::asked(&s.call("home_control", close("cover.office")));
    s.answer(q, true, "voice_reflex");
    s.expect(&[], &["confirm", "confirm_pending"]);
    s.advance(500);
    s.answer(q, yes, via);
    s
}

#[test]
fn b10_a_screen_no_inside_the_second_wins() {
    let mut s = voice_yes_then("b10", false, "screen");
    let ev = s.expect(&[], &["confirm_done"]);
    assert_eq!(
        (ev[0]["yes"].clone(), ev[0]["via"].clone()),
        (json!(false), json!("screen"))
    );
    s.advance(2000);
    s.expect(&[], &[]);
}

#[test]
fn b11_the_stop_word_inside_the_second_is_a_no() {
    let mut s = voice_yes_then("b11", false, "stop");
    let ev = s.expect(&[], &["confirm_done"]);
    assert_eq!(
        (ev[0]["yes"].clone(), ev[0]["via"].clone()),
        (json!(false), json!("stop"))
    );
    s.advance(2000);
    s.expect(&[], &[]);
}

#[test]
fn b12_a_screen_yes_inside_the_second_executes_once() {
    let mut s = voice_yes_then("b12", true, "screen");
    let ev = s.expect(
        &["cover.close_cover cover.office"],
        &["changed", "confirm_done"],
    );
    assert_eq!(ev[1]["via"], "screen");
    s.advance(2000);
    s.expect(&[], &[]);
}

#[test]
fn b13_a_yes_heard_by_home_assistant() {
    let mut s = S::new("b13");
    s.turn(7, "chiudi la tapparella", None);
    let q = S::asked(&s.call("home_control", close("cover.office")));
    s.expect(&[], &["confirm"]);
    s.turn(8, "Sì.", Some(q));
    s.expect(&[], &["confirm_pending"]);
    s.advance(CONFIRM_DELAY_MS);
    let ev = s.expect(
        &["cover.close_cover cover.office"],
        &["changed", "confirm_done"],
    );
    assert_eq!(ev[1]["via"], "voice_ha");
}

#[test]
fn b14_a_no_heard_by_home_assistant() {
    let mut s = S::new("b14");
    s.turn(7, "chiudi la tapparella", None);
    let q = S::asked(&s.call("home_control", close("cover.office")));
    s.expect(&[], &["confirm"]);
    s.turn(8, "No, grazie.", Some(q));
    let ev = s.expect(&[], &["confirm_done"]);
    assert_eq!(
        ev[0],
        json!({"event": "confirm_done", "id": q, "yes": false, "via": "voice_ha", "failed": []})
    );
}

#[test]
fn b15_a_yes_in_a_turn_that_answers_nothing() {
    let mut s = S::new("b15");
    let q = S::asked(&s.call("home_control", close("cover.office")));
    s.expect(&[], &["confirm"]);
    s.turn(8, "sì", None);
    s.advance(5000);
    s.expect(&[], &[]);
    // Still open: it expires.
    s.advance(25_001);
    let ev = s.expect(&[], &["confirm_done"]);
    assert_eq!(
        (ev[0]["id"].as_i64(), ev[0]["via"].as_str()),
        (Some(q), Some("timeout"))
    );
}

#[test]
fn b16_sentences_that_are_not_an_answer() {
    let mut s = S::new("b16");
    let q = S::asked(&s.call("home_control", close("cover.office")));
    s.expect(&[], &["confirm"]);
    for (i, t) in [
        "Si può sapere che ore sono?",
        "sì però aspetta",
        "no anzi sì",
    ]
    .iter()
    .enumerate()
    {
        s.turn(8 + i as u64, t, Some(q));
        s.advance(CONFIRM_DELAY_MS);
        s.expect(&[], &[]);
    }
    s.advance(30_001);
    let ev = s.expect(&[], &["confirm_done"]);
    assert_eq!(ev[0]["via"], "timeout");
}

#[test]
fn b17_the_model_calls_again_after_the_yes() {
    let mut s = S::new("b17");
    s.turn(7, "chiudi la tapparella", None);
    let q = S::asked(&s.call("home_control", close("cover.office")));
    s.turn(8, "sì", Some(q));
    s.expect(&[], &["confirm", "confirm_pending"]);
    let r = s.call("home_control", close("cover.office"));
    assert_eq!(r["state"], "confirming", "{r}");
    assert!(r["asked"].is_null());
    s.expect(&[], &[]);
    s.advance(CONFIRM_DELAY_MS);
    s.expect(
        &["cover.close_cover cover.office"],
        &["changed", "confirm_done"],
    );
    let r = s.call("home_control", close("cover.office"));
    assert_eq!(r["state"], "done", "{r}");
    let mut wrong = close("cover.office");
    wrong["confirm_id"] = json!(q + 1000);
    let r = s.call("home_control", wrong);
    assert_eq!(r["state"], "done", "{r}");
    s.advance(2000);
    s.expect(&[], &[]);
}

#[test]
fn b18_double_answers() {
    let mut s = S::new("b18");
    let q = S::asked(&s.call("home_control", close("cover.office")));
    s.expect(&[], &["confirm"]);
    // voice_ha and timeout are the brain's own names, never an answer from the body.
    for via in ["voice_ha", "timeout"] {
        let r = s.answer(q, true, via);
        assert_eq!(r["ok"], false, "{via}: {r}");
        s.advance(2000);
        s.expect(&[], &[]);
    }
    s.answer(q, true, "screen");
    let r = s.answer(q, true, "screen");
    assert_eq!(
        (r["ok"].clone(), r["state"].clone()),
        (json!(true), json!("yes"))
    );
    s.expect(
        &["cover.close_cover cover.office"],
        &["changed", "confirm_done"],
    );
    let q = S::asked(&s.call("home_control", close("cover.living_left")));
    s.answer(q, true, "screen");
    let r = s.answer(q, false, "screen");
    assert_eq!(
        (r["ok"].clone(), r["state"].clone()),
        (json!(true), json!("yes"))
    );
    s.expect(
        &["cover.close_cover cover.living_left"],
        &["confirm", "changed", "confirm_done"],
    );
}

#[test]
fn b19a_lights_at_once_the_lock_never() {
    let mut s = S::new("b19a");
    let r = s.call(
        "home_control",
        json!({"entity_ids": ["light.kitchen", "light.office_left", "lock.front"], "service": "turn_off"}),
    );
    assert_shape(&r);
    assert_eq!(r["done"].as_array().unwrap().len(), 2, "{r}");
    assert_eq!(r["refused"], json!(["Front door"]));
    assert!(r["note"].as_str().unwrap().contains("never"), "{r}");
    assert!(r["asked"].is_null());
    let ev = s.expect(
        &[
            "scene.create",
            "light.turn_off light.kitchen",
            "scene.create",
            "light.turn_off light.office_left",
        ],
        &["changed", "changed"],
    );
    assert!(ev.iter().all(|e| e["undo"] == true));
}

#[test]
fn b19b_a_blind_asks_the_garage_never() {
    let mut s = S::new("b19b");
    let r = s.call(
        "home_control",
        json!({"entity_ids": ["cover.office", "cover.garage"], "service": "close_cover"}),
    );
    assert_shape(&r);
    S::asked(&r);
    assert_eq!(r["refused"], json!(["Garage door"]));
    let ev = s.expect(&[], &["confirm"]);
    assert_eq!(ev[0]["names"], json!(["Office blind"]));
}

#[test]
fn b20_groups_made_up_ids_and_areas() {
    let mut s = S::new("b20");
    let r = s.call(
        "home_control",
        json!({"entity_ids": ["light.office", "light.office_left", "light.office_right"], "service": "turn_on"}),
    );
    assert_eq!(r["done"].as_array().unwrap().len(), 2, "{r}");
    s.expect(
        &[
            "scene.create",
            "light.turn_on light.office_left",
            "scene.create",
            "light.turn_on light.office_right",
        ],
        &["changed", "changed"],
    );
    let r = s.call(
        "home_control",
        json!({"entity_id": "light.kitchen_light", "service": "turn_on"}),
    );
    assert_eq!(r["done"], json!(["Kitchen light"]), "{r}");
    s.expect(
        &["scene.create", "light.turn_on light.kitchen"],
        &["changed"],
    );
    let r = s.call(
        "home_control",
        json!({"area": "Attic", "service": "turn_off"}),
    );
    assert!(r["error"].as_str().unwrap().contains("Kitchen"), "{r}");
    s.expect(&[], &[]);
}

#[test]
fn b21_services_and_data_outside_the_table() {
    let mut s = S::new("b21");
    for service in ["toggle", "set_cover_tilt_position"] {
        let r = s.call(
            "home_control",
            json!({"entity_id": "cover.office", "service": service}),
        );
        let e = r["error"].as_str().unwrap_or_else(|| panic!("{r}"));
        assert!(e.contains("close_cover") && e.contains("open_cover"), "{e}");
    }
    let r = s.call(
        "home_control",
        json!({"entity_id": "cover.office", "service": "close_cover", "data": {"brightness_pct": 10}}),
    );
    assert!(r["error"].as_str().unwrap().contains("position"), "{r}");
    let r = s.call(
        "home_control",
        json!({"entity_id": "cover.office", "service": "set_cover_position", "data": {"position": 150}}),
    );
    assert!(r["error"].is_string(), "{r}");
    s.expect(&[], &[]);
    let r = s.call(
        "home_control",
        json!({"entity_id": "cover.office", "service": "close_cover", "data": {"entity_id": "cover.garage"}}),
    );
    let q = S::asked(&r);
    s.answer(q, true, "screen");
    s.expect(
        &["cover.close_cover cover.office"],
        &["confirm", "changed", "confirm_done"],
    );
}

fn changed_between_question_and_yes(name: &str, change: impl FnOnce(&S)) {
    let mut s = S::new(name);
    let q = S::asked(&s.call("home_control", close("cover.office")));
    s.expect(&[], &["confirm"]);
    change(&s);
    s.answer(q, true, "screen");
    let ev = s.expect(&[], &["confirm_done"]);
    assert_eq!(
        ev[0],
        json!({"event": "confirm_done", "id": q, "yes": true, "via": "screen", "failed": ["Office blind"]})
    );
}

#[test]
fn b22a_the_gate_becomes_never() {
    changed_between_question_and_yes("b22a", |s| {
        s.b.set_gate("cover.office", Some("never")).unwrap()
    });
}

#[test]
fn b22b_no_longer_exposed() {
    changed_between_question_and_yes("b22b", |s| s.f.unexpose("cover.office"));
}

#[test]
fn b22c_home_assistant_down() {
    changed_between_question_and_yes("b22c", |s| s.f.set_down(true));
}

#[test]
fn b23_one_of_two_fails() {
    let mut s = S::new("b23");
    s.f.fail("cover.living_right");
    let q = S::asked(&s.call(
        "home_control",
        json!({"area": "Living room", "domain": "cover", "service": "close_cover"}),
    ));
    s.answer(q, true, "screen");
    let ev = s.expect(
        &[
            "cover.close_cover cover.living_left",
            "cover.close_cover cover.living_right",
        ],
        &["confirm", "changed", "confirm_done"],
    );
    assert_eq!(ev[2]["failed"], json!(["Living room right blind"]));
    assert_eq!(ev[2]["yes"], true);
}

#[test]
fn b24_a_second_question_while_one_is_open() {
    let mut s = S::new("b24");
    s.turn(7, "chiudi la tapparella", None);
    let q = S::asked(&s.call("home_control", close("cover.office")));
    let first = s.expect(&[], &["confirm"])[0].clone();
    s.advance(5000);
    let r = s.call("home_control", close("cover.office"));
    assert_eq!(r["state"], "waiting", "{r}");
    assert_eq!(r["asked"]["id"], q, "{r}");
    assert_eq!(r["say"], SAY_NOTHING);
    s.expect(&[], &[]);
    let replay = s.subscribe();
    let c = replay.iter().find(|e| e["event"] == "confirm").unwrap();
    assert_eq!(
        (c["id"].clone(), c["expires_at"].clone()),
        (json!(q), first["expires_at"].clone())
    );
    let r = s.call("home_control", close("cover.living_left"));
    let q2 = S::asked(&r);
    let ev = s.expect(&[], &["confirm_done", "confirm"]);
    assert_eq!(
        ev[0],
        json!({"event": "confirm_done", "id": q, "yes": null, "via": "replaced", "failed": []})
    );
    assert_eq!(ev[1]["id"], q2);
}

#[test]
fn b25_too_late() {
    let mut s = S::new("b25");
    let q = S::asked(&s.call("home_control", close("cover.office")));
    s.expect(&[], &["confirm"]);
    s.advance(30_001);
    let ev = s.expect(&[], &["confirm_done"]);
    assert_eq!(
        ev[0],
        json!({"event": "confirm_done", "id": q, "yes": null, "via": "timeout", "failed": []})
    );
    let r = s.answer(q, true, "screen");
    assert_eq!(
        (r["ok"].clone(), r["state"].clone()),
        (json!(true), json!("expired"))
    );
    s.turn(9, "sì", Some(q));
    s.advance(2000);
    s.expect(&[], &[]);
}

#[test]
fn b26_a_body_that_reconnects_sees_the_question() {
    let mut s = S::new("b26");
    let q = S::asked(&s.call("home_control", close("cover.office")));
    let first = s.expect(&[], &["confirm"])[0].clone();
    let names = |v: &[Value]| -> Vec<String> {
        v.iter()
            .filter(|e| e["event"].as_str().unwrap().starts_with("confirm"))
            .map(|e| e["event"].as_str().unwrap().to_string())
            .collect()
    };
    let replay = s.subscribe();
    assert_eq!(names(&replay), ["confirm"]);
    assert_eq!(
        replay.iter().find(|e| e["event"] == "confirm").unwrap(),
        &first
    );
    s.answer(q, true, "voice_reflex");
    let replay = s.subscribe();
    assert_eq!(names(&replay), ["confirm", "confirm_pending"]);
    s.advance(CONFIRM_DELAY_MS);
    let replay = s.subscribe();
    assert!(names(&replay).is_empty(), "{replay:?}");
}

#[test]
fn b27_undo_after_a_yes() {
    let mut s = S::new("b27");
    let q = S::asked(&s.call("home_control", close("cover.office")));
    s.answer(q, true, "screen");
    let ev = s.expect(
        &["scene.create", "cover.close_cover cover.office"],
        &["confirm", "changed", "confirm_done"],
    );
    assert_eq!(ev[1]["undo"], true);
    let r = s.control(json!({"cmd": "control.undo", "id": ev[1]["id"]}));
    assert_eq!(r["ok"], true, "{r}");
    let got = s.services();
    assert!(
        got.len() == 1 && got[0].starts_with("scene.turn_on scene."),
        "{got:?}"
    );
}

#[test]
fn b27b_undo_of_a_position_after_a_yes() {
    let mut s = S::new("b27b");
    let q = S::asked(&s.call(
        "home_control",
        json!({"entity_id": "cover.office", "service": "set_cover_position", "data": {"position": 0}}),
    ));
    s.answer(q, true, "screen");
    let ev = s.expect(
        &[
            "scene.create",
            "cover.set_cover_position cover.office {\"position\":0}",
        ],
        &["confirm", "changed", "confirm_done"],
    );
    assert_eq!(ev[1]["undo"], true);
    let r = s.control(json!({"cmd": "control.undo", "id": ev[1]["id"]}));
    assert_eq!(r["ok"], true, "{r}");
    let got = s.services();
    assert!(
        got.len() == 1 && got[0].starts_with("scene.turn_on scene."),
        "{got:?}"
    );
}

#[test]
fn b28_the_answering_turn_after_a_no() {
    let mut s = S::new("b28");
    s.turn(7, "chiudi la tapparella", None);
    let q = S::asked(&s.call("home_control", close("cover.office")));
    s.turn(8, "no", Some(q));
    s.expect(&[], &["confirm", "confirm_done"]);
    let r = s.call("home_control", close("cover.office"));
    assert_eq!(r["state"], "answered_no", "{r}");
    s.expect(&[], &[]);
}

#[test]
fn b29_legacy_heard_and_said() {
    let mut s = S::with("b29", |c| c.memory.session_gap_minutes = 0);
    let q = S::asked(&s.call("home_control", close("cover.office")));
    s.expect(&[], &["confirm"]);
    s.control(json!({"cmd": "heard", "text": "sì"}));
    s.advance(2000);
    s.expect(&[], &[]);
    let _ = q;
    // heard + said: an exchange the memory job reads.
    s.f.ai.lock().unwrap().push(
        "{\"summary\": \"s\", \"ops\": [{\"op\": \"add\", \"text\": \"La caldaia è in cantina\"}]}"
            .into(),
    );
    s.control(json!({"cmd": "heard", "text": "la caldaia è in cantina"}));
    s.control(json!({"cmd": "said", "text": "Me lo ricordo."}));
    s.b.close_sessions();
    assert!(
        s.f.asked.lock().unwrap()[0].contains("la caldaia è in cantina"),
        "{:?}",
        s.f.asked
    );
    // The writing tools only when the turn asked for them.
    s.turn(20, "Quanti gradi ci sono a Roma?", None);
    let r = s.call("list_add", json!({"items": ["Richiedi la temperatura"]}));
    assert!(r["error"].as_str().unwrap().contains("did not ask"), "{r}");
    s.turn(21, "aggiungi il latte alla spesa", None);
    let r = s.call("list_add", json!({"items": ["latte"]}));
    assert!(r.get("error").is_none(), "{r}");
}

#[test]
fn b30_a_restarted_brain_knows_no_old_question() {
    let mut s = S::new("b30");
    let q = S::asked(&s.call("home_control", close("cover.office")));
    s.expect(&[], &["confirm"]);
    let b2 = Brain::with_clock(s.cfg.clone(), s.clock.clone()).unwrap();
    let (r, _) = brain::control::answer(
        &b2,
        &json!({"cmd": "confirm.answer", "id": q, "yes": true, "via": "screen"}),
    );
    assert_eq!(r["error"], "no such question", "{r}");
    assert!(b2.replay().iter().all(|e| e["event"] != "confirm"));
}

#[test]
fn b31_a_new_call_after_the_turn_ended() {
    let mut s = S::new("b31");
    s.turn(7, "chiudi la tapparella", None);
    let q = S::asked(&s.call("home_control", close("cover.office")));
    s.turn_end(7, "");
    let q2 = S::asked(&s.call("home_control", close("cover.office")));
    assert_ne!(q, q2);
    let ev = s.expect(&[], &["confirm", "confirm_done", "confirm"]);
    assert_eq!(
        (ev[1]["id"].as_i64(), ev[1]["via"].as_str()),
        (Some(q), Some("replaced"))
    );
    assert_eq!(ev[2]["id"], q2);
}

#[test]
fn b32_a_light_at_once_with_undo() {
    let mut s = S::new("b32");
    let r = s.call(
        "home_control",
        json!({"entity_id": "light.kitchen", "service": "turn_off"}),
    );
    assert_shape(&r);
    assert_eq!(r["done"], json!(["Kitchen light"]), "{r}");
    let ev = s.expect(
        &["scene.create", "light.turn_off light.kitchen"],
        &["changed"],
    );
    assert_eq!(ev[0]["undo"], true);
    let r = s.control(json!({"cmd": "control.undo", "id": ev[0]["id"]}));
    assert_eq!(r["ok"], true, "{r}");
    let got = s.services();
    assert_eq!(got.len(), 1);
    assert!(got[0].starts_with("scene.turn_on scene."), "{got:?}");
    let _ = &s.hub;
}

/// The body keeps the asking turn open until Home Assistant's run for it ends (body row C25):
/// a question answered by reflex or on the screen meanwhile, then the model's same call again
/// in that run, reports the answer and asks nothing new.
fn answered_outside_then_the_same_call(name: &str, yes: bool, via: &str) {
    let mut s = S::new(name);
    s.turn(7, "chiudi la tapparella", None);
    let q = S::asked(&s.call("home_control", close("cover.office")));
    s.expect(&[], &["confirm"]);
    s.answer(q, yes, via);
    if yes {
        s.advance(if via == "voice_reflex" {
            CONFIRM_DELAY_MS
        } else {
            0
        });
        s.expect(
            &["cover.close_cover cover.office"],
            &if via == "voice_reflex" {
                vec!["confirm_pending", "changed", "confirm_done"]
            } else {
                vec!["changed", "confirm_done"]
            },
        );
    } else {
        s.expect(&[], &["confirm_done"]);
    }
    let r = s.call("home_control", close("cover.office"));
    assert_eq!(
        r["state"],
        if yes { "done" } else { "answered_no" },
        "{name}: {r}"
    );
    assert!(r["asked"].is_null(), "{name}: {r}");
    s.expect(&[], &[]);
    s.turn_end(7, "");
    s.expect(&[], &[]);
}

#[test]
fn b33_answered_by_reflex_or_screen_with_the_asking_turn_open() {
    answered_outside_then_the_same_call("b33-reflex-yes", true, "voice_reflex");
    answered_outside_then_the_same_call("b33-reflex-no", false, "voice_reflex");
    answered_outside_then_the_same_call("b33-screen-yes", true, "screen");
    answered_outside_then_the_same_call("b33-screen-no", false, "screen");
    answered_outside_then_the_same_call("b33-stop", false, "stop");
}

#[test]
fn b34_an_answer_to_his_question_goes_on_with_what_was_asked() {
    let s = S::new("b34");
    // The body's microphone opened again by itself after his answer.
    let follows = |id: u64, text: &str| {
        s.control(json!({"cmd": "turn", "id": id, "text": text, "answers": null, "follows": true}))
    };
    let later = |text: &str| {
        let when = rfc3339(brain::memory::now() + 86400);
        s.call("schedule", json!({"when": when, "text": text}))
    };
    let refused = |r: &Value| {
        r["error"]
            .as_str()
            .is_some_and(|e| e.contains("did not ask"))
    };
    s.turn(1, "Ricordami una cosa", None);
    s.turn_end(1, "Cosa devo ricordarti?");
    follows(2, "di chiamare Luca");
    s.turn_end(2, "A che ora?");
    follows(3, "domani alle nove");
    let r = later("chiamare Luca");
    assert!(r.get("error").is_none(), "{r}");
    s.turn_end(3, "Va bene.");

    // Conversation mode: going on after an answer that is no question.
    s.turn(4, "Aggiungi il latte alla spesa", None);
    s.turn_end(4, "Fatto.");
    follows(5, "e anche il pane");
    let r = s.call("list_add", json!({"items": ["pane"]}));
    assert!(r.get("error").is_none(), "{r}");
    s.turn_end(5, "Fatto.");

    // A new conversation (the wake word again) starts from nothing…
    s.turn(6, "Quanti gradi ci sono a Roma?", None);
    assert!(refused(&s.call("list_add", json!({"items": ["Roma"]}))));
    assert!(refused(&later("Roma")));
    s.turn_end(6, "Dodici.");
    // … and so does what goes on from it.
    follows(7, "e a Milano?");
    assert!(refused(&s.call("list_add", json!({"items": ["Milano"]}))));
    s.turn_end(7, "Dieci.");

    // Too long ago.
    s.turn(8, "Aggiungi qualcosa alla spesa", None);
    s.turn_end(8, "Cosa?");
    s.advance(130_000);
    follows(9, "latte e uova");
    assert!(refused(&s.call("list_add", json!({"items": ["latte"]}))));
}

/// Going on for as long as the microphone opens again by itself: the request may be several
/// sentences back. Only what an answer completes: a fact said later is not one to remember.
#[test]
fn b35_the_request_lasts_as_long_as_the_conversation_goes_on() {
    let s = S::new("b35");
    let follows = |id: u64, text: &str| {
        s.control(json!({"cmd": "turn", "id": id, "text": text, "answers": null, "follows": true}))
    };
    let refused = |r: &Value| {
        r["error"]
            .as_str()
            .is_some_and(|e| e.contains("did not ask"))
    };
    // Conversation mode at its most: one sentence and ten windows, more than two minutes in all.
    s.turn(1, "Aggiungi il latte alla spesa", None);
    s.turn_end(1, "Fatto.");
    for id in 2..=11 {
        s.advance(20_000);
        follows(id, "e il burro");
        let r = s.call("list_add", json!({"items": [format!("burro {id}")]}));
        assert!(r.get("error").is_none(), "sentence {id}: {r}");
        s.turn_end(id, "Fatto.");
    }

    s.turn(20, "Ricordami una cosa", None);
    s.turn_end(20, "Cosa?");
    follows(21, "di chiamare Luca");
    s.turn_end(21, "Quando?");
    follows(22, "domani");
    s.turn_end(22, "A che ora?");
    follows(23, "alle nove");
    let when = rfc3339(brain::memory::now() + 86400);
    let r = s.call("schedule", json!({"when": when, "text": "chiamare Luca"}));
    assert!(r.get("error").is_none(), "{r}");
    s.turn_end(23, "Va bene.");

    // "Remember that…" and "forget that…" are for their own sentence only.
    s.turn(30, "Ricordati che mi piace il tè", None);
    s.turn_end(30, "Me lo ricordo.");
    follows(31, "Marco sta divorziando");
    s.call(
        "remember",
        json!({"text": "Marco sta divorziando", "kind": "person", "importance": 5}),
    );
    let known = s.call("recall", json!({"query": "Marco divorziando"}));
    assert_eq!(known["facts"], json!([]), "not taken as asked for: {known}");
    s.turn_end(31, "Mi dispiace.");
    s.turn(32, "Dimentica che mi piace il tè", None);
    s.turn_end(32, "Dimenticato.");
    follows(33, "e com'è il tempo?");
    assert!(refused(&s.call("forget", json!({"query": "caffè"}))));
}

/// The transcription wrote its own prompt back for a noise: Home Assistant's agent has it all the
/// same, and may call anything. The body sends a turn in which nobody said a thing ("…"; c31 in
/// its own scenarios): nothing is written, whatever was asked for a moment before.
#[test]
fn b36_nobodys_words_ask_for_nothing() {
    let nobody = |s: &S, id: u64| s.turn(id, "…", None);
    let refused_all = |s: &S, why: &str| {
        let when = rfc3339(brain::memory::now() + 86400);
        let calls = [
            ("schedule", json!({"when": when, "text": "chiamare Luca"})),
            ("list_add", json!({"items": ["latte"]})),
            ("list_done", json!({"items": ["latte"]})),
            ("list_remove", json!({"items": ["latte"]})),
            ("note_add", json!({"text": "arriva il tecnico"})),
            ("note_remove", json!({"words": "tecnico"})),
            ("forget", json!({"query": "caffè"})),
            ("radio", json!({"action": "play"})),
        ];
        for (tool, args) in calls {
            let r = s.call(tool, args);
            let e = r["error"].as_str().unwrap_or_default();
            assert!(e.contains("did not ask"), "{why}, {tool}: {r}");
        }
    };
    // Nothing said before.
    let s = S::new("b36-first");
    nobody(&s, 1);
    refused_all(&s, "first");
    // The agent's late calls, once Home Assistant's run is over.
    s.turn_end(1, "");
    refused_all(&s, "first, ended");

    // A request a moment before, granted then.
    let s = S::new("b36-after");
    let when = rfc3339(brain::memory::now() + 86400);
    s.turn(1, "Ricordami di chiamare Luca domani", None);
    let r = s.call("schedule", json!({"when": when, "text": "chiamare Luca"}));
    assert!(r.get("error").is_none(), "{r}");
    s.turn_end(1, "Va bene.");
    nobody(&s, 2);
    refused_all(&s, "after a request");
    s.turn_end(2, "");
    refused_all(&s, "after a request, ended");

    // It answers no question either, and the next sentence is heard as ever.
    s.turn(3, "Ricordami di chiamare Anna domani", None);
    let r = s.call("schedule", json!({"when": when, "text": "chiamare Anna"}));
    assert!(r.get("error").is_none(), "{r}");
}

/// The same turn, and the house: without a room a command would be for this one, and nobody asked
/// for it. Refused with any arguments and in a language without its words here, also when the
/// agent calls late; the next sentence is heard as ever.
#[test]
fn b37_nobodys_words_move_nothing() {
    let refused_all = |s: &mut S, why: &str| {
        let on = json!({"service": "turn_on", "domain": "light", "place_words": ""});
        let named = json!({"service": "turn_on", "entity_id": "light.kitchen", "place_words": "…"});
        let house = json!({"service": "turn_off", "area": "whole house", "place_words": "…"});
        let blind = close("cover.office");
        for args in [on, named, house, blind] {
            for tool in ["home_control", "home_later"] {
                let mut args = args.clone();
                if tool == "home_later" {
                    args["when"] = json!(rfc3339(brain::memory::now() + 86400));
                    args["repeat"] = json!("once");
                }
                let r = s.call(tool, args);
                let e = r["error"].as_str().unwrap_or_default();
                assert!(e.contains("nobody said anything"), "{why}, {tool}: {r}");
            }
        }
        s.expect(&[], &[]);
    };
    for language in ["it", "fr"] {
        let mut s = S::with(&format!("b37-{language}"), |c| c.language = language.into());
        s.turn(1, "…", None);
        refused_all(&mut s, "first");
        s.turn_end(1, "");
        refused_all(&mut s, "ended");
    }
    let mut s = S::new("b37-after");
    s.turn(1, "Accendi la luce tra un'ora", None);
    s.turn_end(1, "Va bene.");
    s.turn(2, "…", None);
    refused_all(&mut s, "after a request");
    s.turn_end(2, "");
    // The next words are heard as ever.
    s.turn(3, "Spegni la luce in cucina", None);
    let off =
        json!({"service": "turn_off", "entity_id": "light.kitchen", "place_words": "in cucina"});
    let r = s.call("home_control", off);
    assert_eq!(r["done"], json!(["Kitchen light"]), "{r}");
}
