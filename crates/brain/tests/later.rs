// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! House commands for later (`home_later`), against the fake Home Assistant: the script is the
//! model, the body, Home Assistant when a time comes, and its user at work on his automations. The
//! home is in Rome (the whole process: the time zone is the process's); it is Sunday 8 November
//! 2026, four in the afternoon.

mod common;

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Once};
use std::time::Duration;

use brain::agent::Brain;
use brain::clock::ManualClock;
use brain::config::Config;
use brain::control::Hub;
use brain::question::{CONFIRM_DELAY_MS, SAY_NOTHING};
use common::*;
use serde_json::{Value, json};

const NOW: i64 = 1_794_150_000;
const DAY: i64 = 86_400;
/// Tomorrow at eight.
const EIGHT: &str = "2026-11-09T08:00:00+01:00";

fn ts(s: &str) -> i64 {
    brain::clock::parse_rfc3339(s).unwrap()
}

struct L {
    b: Arc<Brain>,
    f: Fake,
    clock: Arc<ManualClock>,
    hub: Arc<Hub>,
    ev: Events,
    cfg: Config,
    dir: PathBuf,
}

/// Two rooms: the device's (Kids room) and another.
fn house() -> Fake {
    Fake {
        exposed: exposed(&[
            ("light.kids", "Kids lamp", ""),
            ("light.all", "All lights", ""),
            ("light.living", "Living room light", ""),
            ("switch.kids", "Kids fan", ""),
            ("cover.kids", "Kids blind", "shutter"),
            ("cover.living", "Living room blind", "shutter"),
            ("climate.kids", "Kids heating", ""),
            ("scene.movie", "Movie", ""),
            ("lock.front", "Front door", ""),
            ("cover.garage", "Garage", "garage"),
        ]),
        areas: vec![
            ("light.kids", "Kids room"),
            ("light.all", "Kids room"),
            ("light.living", "Living room"),
            ("switch.kids", "Kids room"),
            ("cover.kids", "Kids room"),
            ("cover.living", "Living room"),
            ("climate.kids", "Kids room"),
            ("scene.movie", "Kids room"),
            ("lock.front", "Kids room"),
            ("cover.garage", "Living room"),
            ("assist_satellite.kids", "Kids room"),
        ],
        groups: vec![("light.all", vec!["light.kids", "light.living"])],
        states: vec![("assist_satellite.kids", "Alfred Kids")],
        ..Fake::default()
    }
}

impl L {
    fn new(name: &str) -> L {
        L::speaking(name, "en")
    }

    fn speaking(name: &str, language: &str) -> L {
        L::in_house(name, language, house())
    }

    /// Another device in a house.
    fn in_house(name: &str, language: &str, f: Fake) -> L {
        static ROME: Once = Once::new();
        // SAFETY: once, before any test of this process reads the time zone.
        ROME.call_once(|| unsafe { std::env::set_var("TZ", "Europe/Rome") });
        let (mut cfg, dir) = setup(&format!("later-{name}"), &fake_ha(f.clone()));
        cfg.language = language.into();
        cfg.jobs.satellite_entity = "assist_satellite.kids".into();
        let clock = Arc::new(ManualClock::new(NOW * 1000));
        f.clocks.lock().unwrap().push(clock.clone());
        let b = Arc::new(Brain::with_clock(cfg.clone(), clock.clone()).unwrap());
        let hub = Arc::new(Hub::default());
        b.set_hub(hub.clone());
        let ev = Events::join(&hub);
        L {
            b,
            f,
            clock,
            hub,
            ev,
            cfg,
            dir,
        }
    }

    /// Its brain starts again, with what it had written down.
    fn restart(&mut self) {
        self.b = Arc::new(Brain::with_clock(self.cfg.clone(), self.clock.clone()).unwrap());
        self.b.set_hub(self.hub.clone());
    }

    /// The same, keeping to the kids' room.
    fn locked(name: &str) -> L {
        let l = L::new(name);
        l.lock();
        l
    }

    fn lock(&self) {
        let a = self.request(json!({"cmd": "room_lock.set", "area_id": "kids_room"}));
        assert_eq!(a, json!({"ok": true}));
    }

    fn request(&self, req: Value) -> Value {
        brain::control::answer(&self.b, &req).0
    }

    fn call(&self, tool: &str, args: Value) -> Value {
        self.b.mcp_call(tool, &args).0
    }

    /// What Home Assistant heard (`answers`: a question's id).
    fn turn(&self, id: i64, text: &str, answers: Option<i64>, follows: bool) {
        let r = self.request(
            json!({"cmd": "turn", "id": id, "text": text, "answers": answers,
            "follows": follows}),
        );
        assert_eq!(r, json!({"ok": true}));
    }

    /// `home_later` as the model calls it.
    fn later(&self, entity: &str, service: &str, when: &str) -> Value {
        self.call(
            "home_later",
            json!({"entity_id": entity, "service": service, "when": when}),
        )
    }

    /// The same, and it is refused: why.
    fn no(&self, entity: &str, service: &str, when: &str) -> String {
        let r = self.later(entity, service, when);
        r["error"]
            .as_str()
            .unwrap_or_else(|| panic!("{entity} {service} {when}: {r}"))
            .to_string()
    }

    /// Set at once: its id.
    fn set(&self, entity: &str, service: &str, when: &str) -> String {
        let r = self.later(entity, service, when);
        assert_eq!(r["asked"], json!(null), "{r}");
        r["scheduled"][0]["id"]
            .as_str()
            .unwrap_or_else(|| panic!("{r}"))
            .to_string()
    }

    fn answer(&self, id: i64, yes: bool, via: &str) {
        let r = self.request(json!({"cmd": "confirm.answer", "id": id, "yes": yes, "via": via}));
        assert_eq!(r["ok"], true, "{r}");
        self.b.poll_questions();
    }

    /// Asked, and answered on the screen: its id.
    fn after(&self, via: &str, entity: &str, service: &str, when: &str) -> String {
        let before = self.ids();
        let r = self.later(entity, service, when);
        self.answer(r["asked"]["id"].as_i64().expect("asked"), true, via);
        let new: Vec<String> = self
            .ids()
            .into_iter()
            .filter(|i| !before.contains(i))
            .collect();
        assert_eq!(new.len(), 1, "{r}");
        new[0].clone()
    }

    fn list(&self) -> Vec<Value> {
        let r = self.request(json!({"cmd": "later.list"}));
        assert_eq!(r["ok"], true, "{r}");
        r["items"].as_array().unwrap().clone()
    }

    fn cancel(&self, id: &str, via: &str) -> Value {
        self.request(json!({"cmd": "later.cancel", "id": id, "via": via}))
    }

    /// The ids of the automations in Home Assistant.
    fn ids(&self) -> Vec<String> {
        self.f.automations().into_iter().map(|a| a.id).collect()
    }

    /// The device's clock goes on, and the brain's minute with it.
    fn pass(&self, seconds: i64) {
        self.clock.advance(seconds * 1000);
        self.b.later_pass();
    }

    /// The names of the events since the last look, `later` ones with what changed.
    fn told(&mut self) -> Vec<String> {
        self.ev
            .drain()
            .iter()
            .map(|e| match e["change"].as_str() {
                Some(c) => format!("later {c}"),
                None => e["event"].as_str().unwrap().to_string(),
            })
            .collect()
    }

    /// The requests of the REST API that make, delete or evaluate.
    fn written(&self) -> Vec<String> {
        let all = self.f.rest.lock().unwrap();
        all.iter()
            .filter(|r| !r.starts_with("GET "))
            .cloned()
            .collect()
    }

    /// No device was touched, and nothing was exposed to the voice assistant.
    fn nothing_moved(&self) {
        let moved: Vec<String> = services(&self.f)
            .into_iter()
            .filter(|s| !s.starts_with("automation."))
            .collect();
        assert_eq!(moved, Vec::<String>::new());
        let calls = self.f.calls.lock().unwrap();
        assert!(calls.iter().all(|c| {
            let t = c["type"].as_str().unwrap();
            !t.contains("expose_entity") || t.ends_with("/list")
        }));
    }
}

impl Drop for L {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn made_listed_and_cancelled() {
    let mut l = L::new("light");
    let r = l.call(
        "home_later",
        json!({"entity_id": "Kids lamp", "service": "off", "when": "2026-11-08T16:30:00+01:00"}),
    );
    let id = r["scheduled"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(
        r,
        json!({"scheduled": [{"id": id, "what": "Turn off Kids lamp", "when": "2026-11-08 16:30",
                "in_words": "Today at 16:30", "repeat": "once"}],
            "asked": null, "refused": [], "failed": []})
    );
    let a = &l.f.automations()[0];
    assert_eq!((a.id.as_str(), a.state.as_str()), (id.as_str(), "on"));
    assert_eq!(
        a.config,
        json!({
            "id": id,
            "alias": "Alfred: Turn off Kids lamp",
            "description": "home-companion; room: Kids room",
            "triggers": [{"trigger": "time", "at": "16:30:00"}],
            "conditions": [{"condition": "template",
                "value_template": "{{ now().strftime('%Y-%m-%d %z') == '2026-11-08 +0100' }}"}],
            "actions": [
                {"action": "light.turn_off", "target": {"entity_id": ["light.kids"]}, "data": {}},
                {"action": "automation.turn_off", "target": {"entity_id": "{{ this.entity_id }}"},
                 "data": {"stop_actions": false}}],
            "mode": "single"
        })
    );
    l.nothing_moved();
    let set = l.ev.drain();
    assert_eq!(
        set,
        [
            json!({"event": "later", "change": "set", "id": id, "name": "Turn off Kids lamp",
                "when": NOW + 1800, "repeat": "once", "pin": false})
        ]
    );

    // The screen's list, and the model's beside the reminders.
    let item = json!({"id": id, "name": "Turn off Kids lamp", "when": NOW + 1800, "last": null,
        "repeat": "once", "status": "waiting", "edited": false, "pin": false,
        "room": "Kids room", "missing": []});
    assert_eq!(l.list(), [item]);
    let r = l.call("list_jobs", json!({}));
    assert_eq!(
        r,
        json!({"reminders": [], "commands": [{"id": id, "what": "Turn off Kids lamp",
            "status": "waiting", "repeat": "once", "when": "2026-11-08 16:30",
            "in_words": "Today at 16:30"}]})
    );

    // A second one: cancelled by voice the first, on the screen the other.
    let other = l.set("light.kids", "turn_on", EIGHT);
    assert_ne!(id, other);
    assert_eq!(l.told(), ["later set"]);
    let r = l.says(1, "Cancel the lamp", &[&id]);
    l.answer(asked(&r).0, true, "screen");
    // The model calls again: it hears what the yes did.
    let r = l.call("cancel_job", json!({"ids": [id]}));
    assert_eq!(
        (&r["state"], &r["cancelled"]),
        (
            &json!("cancelled"),
            &json!(["Turn off Kids lamp (today at 16:30)"])
        )
    );
    l.request(json!({"cmd": "turn.end", "id": 1, "said": ""}));
    assert_eq!(l.ids(), std::slice::from_ref(&other));
    assert_eq!(l.cancel(&other, "screen"), json!({"ok": true}));
    assert_eq!(
        l.told(),
        [
            "confirm",
            "later cancelled",
            "confirm_done",
            "later cancelled"
        ]
    );
    assert_eq!(l.list(), Vec::<Value>::new());
    // Twice, or something that is not one of ours.
    for id in [id.as_str(), "home_companion_later_", "other", ""] {
        assert_eq!(l.cancel(id, "screen")["code"], "gone", "{id}");
        assert!(l.call("cancel_job", json!({"id": id}))["error"].is_string());
    }
    assert_eq!(l.cancel(&other, "voice_reflex")["ok"], false);
    l.nothing_moved();
}

#[test]
fn reminders_and_commands_in_one_list() {
    let l = L::new("both");
    let at = rfc3339(brain::memory::now() + 3600);
    let r = l.call("schedule", json!({"when": at, "text": "the bins"}));
    let id = r["id"].as_i64().unwrap();
    let command = l.set("light.kids", "turn_off", EIGHT);
    let r = l.call("list_jobs", json!({}));
    assert_eq!(r["reminders"][0]["id"], id.to_string(), "{r}");
    assert_eq!(r["commands"][0]["id"], command.as_str(), "{r}");
    // Home Assistant away: the reminders are there, and the rest is said to be unreadable.
    l.f.set_down(true);
    let r = l.call("list_jobs", json!({}));
    assert_eq!(r["reminders"][0]["text"], "the bins", "{r}");
    assert_eq!(r["commands"], json!(null), "{r}");
    assert!(
        r["commands_error"].as_str().unwrap().contains("cannot"),
        "{r}"
    );
    let r = l.request(json!({"cmd": "later.list"}));
    assert_eq!(
        (&r["ok"], &r["code"]),
        (&json!(false), &json!("unreachable"))
    );
    assert_eq!(l.cancel(&command, "screen")["code"], "unreachable");
    // A reminder's id as the list gives it, or as a number.
    let r = l.call("cancel_job", json!({"id": id.to_string()}));
    assert_eq!(r["cancelled"][0]["what"], "the bins", "{r}");
    assert!(l.call("cancel_job", json!({"id": id}))["error"].is_string());
    l.f.set_down(false);
    assert_eq!(l.ids(), [command]);
}

#[test]
fn a_blind_asks_now_with_the_day_and_the_time() {
    let mut l = L::speaking("blind", "it");
    let args = json!({"entity_id": "cover.kids", "service": "set_cover_position",
        "data": {"position": 20}, "when": EIGHT, "repeat": "weekdays",
        "repeat_words": "ogni mattina feriale"});
    l.request(json!({"cmd": "turn", "id": 1,
        "text": "ogni mattina feriale alle otto metti la tapparella al 20%"}));
    let r = l.call("home_later", args.clone());
    let text = "Dal lunedì al venerdì alle 8:00 sposto Kids blind al 20%?";
    assert_eq!(r["asked"]["question"], text, "{r}");
    assert_eq!(r["say"], SAY_NOTHING);
    assert_eq!(r["scheduled"], json!([]));
    assert_eq!(l.ids(), Vec::<String>::new());
    // The model calls again: the same question.
    let again = l.call("home_later", args.clone());
    assert_eq!(
        (&again["state"], &again["asked"]),
        (&json!("waiting"), &r["asked"])
    );
    let q = r["asked"]["id"].as_i64().unwrap();
    let ev = l.ev.drain();
    assert_eq!((ev.len(), &ev[0]["text"]), (1, &json!(text)));
    assert_eq!(ev[0]["names"], json!(["Kids blind"]));

    // No: nothing.
    l.answer(q, false, "voice_reflex");
    assert_eq!(l.told(), ["confirm_done"]);
    assert_eq!(l.call("home_later", args.clone())["state"], "answered_no");
    assert_eq!(l.written(), ["POST /api/template"; 3]);

    // Another time is another question.
    let mut nine = args.clone();
    nine["when"] = json!("2026-11-09T09:00:00+01:00");
    let r = l.call("home_later", nine);
    assert!(
        r["asked"]["question"].as_str().unwrap().contains("9:00"),
        "{r}"
    );
    // Yes, by voice: after the second in which a no still wins.
    l.told();
    l.answer(r["asked"]["id"].as_i64().unwrap(), true, "voice_reflex");
    assert_eq!(l.ids(), Vec::<String>::new());
    l.clock.advance(CONFIRM_DELAY_MS);
    l.b.poll_questions();
    let a = l.f.automations();
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].config["alias"], "Alfred: Kids blind al 20%");
    assert_eq!(a[0].config["triggers"][0]["at"], "09:00:00");
    assert_eq!(
        a[0].config["conditions"][1]["weekday"],
        json!(["mon", "tue", "wed", "thu", "fri"])
    );
    let told = l.ev.drain();
    assert_eq!(told[0]["event"], "confirm_pending");
    assert_eq!(told[1]["change"], "set");
    assert_eq!(told[1]["when"], ts("2026-11-09T09:00:00+01:00"));
    assert_eq!(told[1]["repeat"], "weekdays");
    assert_eq!(told[2]["event"], "confirm_done");
    assert_eq!((told.len(), &told[2]["failed"]), (3, &json!([])));
    l.nothing_moved();
}

#[test]
fn what_is_never_done_by_voice_is_not_done_later() {
    let mut l = L::new("never");
    for (entity, service) in [("lock.front", "unlock"), ("cover.garage", "open_cover")] {
        let r = l.later(entity, service, EIGHT);
        assert_eq!(r["refused"].as_array().unwrap().len(), 1, "{r}");
        assert!(r["note"].as_str().unwrap().contains("never"), "{r}");
        assert_eq!(
            (&r["scheduled"], &r["asked"]),
            (&json!([]), &json!(null)),
            "{r}"
        );
    }
    // The user's own "never" for a device, and one not exposed.
    l.b.set_gate("light.living", Some("never")).unwrap();
    assert_eq!(
        l.later("light.living", "turn_on", EIGHT)["refused"],
        json!(["Living room light"])
    );
    l.f.unexpose("switch.kids");
    l.no("switch.kids", "turn_on", EIGHT);
    assert_eq!(l.ids(), Vec::<String>::new());
    assert_eq!(l.written(), Vec::<String>::new());
    assert_eq!(l.told(), Vec::<String>::new());
    // With the PIN too.
    l.lock();
    let r = l.later("cover.garage", "open_cover", EIGHT);
    assert_eq!(
        (&r["asked"], &r["refused"]),
        (&json!(null), &json!(["Garage"]))
    );

    // What only home_control can do: it depends on what it finds.
    for service in ["toggle", "volume_up", "explode"] {
        l.no("light.kids", service, EIGHT);
    }
    let r = l.call(
        "home_later",
        json!({"entity_id": "climate.kids", "service": "set_temperature", "when": EIGHT,
            "data": {"temperature": "{{ states('sensor.x') }}"}}),
    );
    assert!(r["error"].as_str().unwrap().contains("a number"), "{r}");
    assert_eq!(l.ids(), Vec::<String>::new());
    assert!(!l.written().iter().any(|r| r.contains("/config/")));
}

#[test]
fn the_yes_is_weighed_again() {
    let mut l = L::new("again");
    let ask = |l: &L| {
        let r = l.later("cover.kids", "close_cover", EIGHT);
        r["asked"]["id"].as_i64().unwrap()
    };
    let not_set = |l: &mut L, why: &str| {
        assert_eq!(l.ids(), Vec::<String>::new());
        let ev = l.ev.drain();
        let e = ev.iter().find(|e| e["event"] == "later").unwrap();
        assert_eq!(
            *e,
            json!({"event": "later", "change": "not_set", "name": "Close Kids blind", "why": why})
        );
        let done = ev.last().unwrap();
        assert_eq!(done["event"], "confirm_done");
        assert_eq!(done["failed"], json!(["Kids blind"]));
    };
    // Never, since the question.
    let q = ask(&l);
    l.b.set_gate("cover.kids", Some("never")).unwrap();
    l.answer(q, true, "screen");
    not_set(&mut l, "never");
    l.b.set_gate("cover.kids", None).unwrap();
    // Home Assistant away.
    let q = ask(&l);
    l.f.set_down(true);
    l.answer(q, true, "screen");
    not_set(&mut l, "unreachable");
    l.f.set_down(false);
    // Its time went by.
    let r = l.later("cover.kids", "close_cover", "2026-11-08T16:00:20+01:00");
    l.clock.advance(18_000);
    l.answer(r["asked"]["id"].as_i64().unwrap(), true, "screen");
    not_set(&mut l, "past");
    // Not exposed any more.
    let q = ask(&l);
    l.f.unexpose("cover.kids");
    l.answer(q, true, "screen");
    not_set(&mut l, "gone");
    l.nothing_moved();
}

#[test]
fn outside_the_room_it_takes_the_pin() {
    let mut l = L::locked("pin");
    // In the room as ever: at once, or after a yes.
    let lamp = l.set("light.kids", "turn_off", EIGHT);
    let blind = l.after("screen", "cover.kids", "close_cover", EIGHT);
    l.told();
    // A light elsewhere, a group that reaches it, a scene, a blind elsewhere.
    for (entity, service) in [
        ("light.living", "turn_on"),
        ("light.all", "turn_on"),
        ("scene.movie", "turn_on"),
        ("cover.living", "close_cover"),
    ] {
        let r = l.later(entity, service, EIGHT);
        assert_eq!(r["asked"]["needs"], "pin", "{r}");
        let ev = l.ev.drain();
        let asks = ev.iter().find(|e| e["event"] == "confirm").unwrap();
        assert_eq!(asks["later"], true, "{ev:?}");
        assert_eq!(r["scheduled"], json!([]), "{r}");
        assert_eq!(l.ids().len(), 2);
    }
    let r = l.later("light.living", "turn_on", EIGHT);
    let q = r["asked"]["id"].as_i64().unwrap();
    assert_eq!(
        r["asked"]["question"],
        "Tomorrow at 8:00: to turn on Living room light, the PIN is needed."
    );
    // A yes is not the PIN.
    for via in ["screen", "voice_reflex"] {
        l.answer(q, true, via);
        l.clock.advance(CONFIRM_DELAY_MS);
        l.b.poll_questions();
    }
    assert_eq!(l.ids().len(), 2);
    l.told();
    l.answer(q, true, "pin");
    let far = l.ids().pop().unwrap();
    let ev = l.ev.drain();
    assert_eq!(
        (&ev[0]["change"], &ev[0]["pin"]),
        (&json!("set"), &json!(true))
    );

    let pins: Vec<(Value, Value)> = l
        .list()
        .iter()
        .map(|i| (i["id"].clone(), i["pin"].clone()))
        .collect();
    for (id, pin) in [(&lamp, false), (&blind, false), (&far, true)] {
        assert!(pins.contains(&(json!(id), json!(pin))), "{id}: {pins:?}");
    }
    // On the screen: the PIN for that one only.
    let r = l.cancel(&far, "screen");
    assert_eq!((&r["ok"], &r["code"]), (&json!(false), &json!("pin")));
    assert_eq!(l.cancel(&lamp, "screen"), json!({"ok": true}));
    // By voice: the question with the PIN, and a no leaves it.
    let ask = |l: &L| {
        l.turn(1, "Cancel the living room light", None, false);
        let r = l.call("cancel_job", json!({"id": far}));
        assert_eq!(r["asked"]["needs"], "pin", "{r}");
        assert_eq!(
            (&r["cancelled"], &r["say"]),
            (&json!(null), &json!(SAY_NOTHING))
        );
        assert_eq!(
            r["asked"]["question"],
            "To cancel “Turn on Living room light” (tomorrow at 8:00), the PIN is needed."
        );
        r["asked"]["id"].as_i64().unwrap()
    };
    let q = ask(&l);
    l.answer(q, true, "screen");
    l.answer(q, false, "screen");
    assert!(l.ids().contains(&far));
    l.told();
    let q = ask(&l);
    l.answer(q, true, "pin");
    assert_eq!(l.ids(), std::slice::from_ref(&blind));
    assert_eq!(l.told(), ["confirm", "later cancelled", "confirm_done"]);
    let r = l.says(2, "Cancel the blind", &[&blind]);
    l.answer(asked(&r).0, true, "screen");
    assert_eq!(l.ids(), Vec::<String>::new());
    l.nothing_moved();
}

#[test]
fn a_permission_holds_when_the_room_lock_comes() {
    // The lamp has its state also when it is not exposed, as in a real Home Assistant.
    let mut f = house();
    f.states.push(("light.kids", "Kids lamp"));
    let l = L::in_house("holds", "en", f);
    let far = l.set("light.living", "turn_on", EIGHT);
    let near = l.set("light.kids", "turn_on", EIGHT);
    // A question asked without the lock goes with it.
    let r = l.later("cover.living", "close_cover", EIGHT);
    l.lock();
    l.answer(r["asked"]["id"].as_i64().unwrap(), true, "screen");
    assert_eq!(l.ids(), [far.clone(), near.clone()]);
    // What was set stays set; taking it away now takes the PIN.
    assert_eq!(l.cancel(&far, "screen")["code"], "pin");
    assert_eq!(l.cancel(&far, "pin"), json!({"ok": true}));
    // The room is where the device is now, not where it was asked from; exposed or not.
    l.f.unexpose("light.kids");
    assert_eq!(l.list()[0]["pin"], false);
    l.f.move_to("light.kids", "Living room");
    assert_eq!(l.list()[0]["pin"], true);
    assert_eq!(l.cancel(&near, "screen")["code"], "pin");
}

#[test]
fn moved_out_of_the_room_before_the_yes() {
    let mut l = L::locked("moved");
    let r = l.later("cover.kids", "close_cover", EIGHT);
    assert_eq!(r["asked"].get("needs"), None);
    l.f.move_to("cover.kids", "Living room");
    l.answer(r["asked"]["id"].as_i64().unwrap(), true, "screen");
    assert_eq!(l.ids(), Vec::<String>::new());
    let ev = l.ev.drain();
    assert!(ev.iter().any(|e| e["why"] == "pin"), "{ev:?}");
}

#[test]
fn the_same_command_twice_is_one() {
    let l = L::locked("twice");
    let id = l.set("light.kids", "turn_off", EIGHT);
    let again = l.later("light.kids", "turn_off", EIGHT);
    assert_eq!(again["scheduled"][0]["id"], id.as_str(), "{again}");
    assert!(again["scheduled"][0]["already"].is_string(), "{again}");
    assert_eq!(l.ids().len(), 1);
    // One that takes a yes is not asked again either; from another device too.
    let blind = l.after("screen", "cover.kids", "close_cover", EIGHT);
    let other = L::in_house("twice-2", "en", l.f.clone());
    for d in [&l, &other] {
        let r = d.later("cover.kids", "close_cover", EIGHT);
        assert_eq!(
            (&r["asked"], &r["scheduled"][0]["id"]),
            (&json!(null), &json!(blind))
        );
    }
    // Another time, another thing to do, every day, or with one device more: not the same.
    l.set("light.kids", "turn_off", "2026-11-10T08:00:00+01:00");
    l.set("light.kids", "turn_on", EIGHT);
    let daily = json!({"entity_id": "light.kids", "service": "turn_off", "when": EIGHT,
        "repeat": "daily"});
    l.call("home_later", daily.clone());
    assert_eq!(l.ids().len(), 5);
    // Every day at eight, asked for on another day: still the same one.
    l.clock.advance(3 * DAY * 1000);
    let mut later = daily;
    later["when"] = json!("2026-11-12T08:00:00+01:00");
    let r = l.call("home_later", later.clone());
    assert!(r["scheduled"][0]["already"].is_string(), "{r}");
    // Switched off by hand it would not run: a new one.
    let old = r["scheduled"][0]["id"].as_str().unwrap().to_string();
    l.f.automation(&old, |a| a.state = "off".into());
    let r = l.call("home_later", later);
    assert_eq!(r["scheduled"][0].get("already"), None, "{r}");
}

#[test]
fn only_an_administrator_makes_automations() {
    let mut l = L::new("admin");
    l.f.not_admin.store(true, Ordering::SeqCst);
    // Said before asking, in words; Home Assistant counts every 401 as a failed login: none.
    for (entity, service) in [("light.kids", "turn_off"), ("cover.kids", "close_cover")] {
        let e = l.no(entity, service, EIGHT);
        assert!(e.contains("administrator") && e.contains("link"), "{e}");
    }
    assert_eq!(l.written(), Vec::<String>::new());
    // The page says why it is empty; the reminders are told all the same.
    let r = l.request(json!({"cmd": "later.list"}));
    assert_eq!((&r["ok"], &r["code"]), (&json!(false), &json!("not_admin")));
    assert_eq!(
        l.call("list_jobs", json!({})),
        json!({"reminders": [], "commands": []})
    );
    // No longer one since the question: nothing is even tried.
    l.f.not_admin.store(false, Ordering::SeqCst);
    let r = l.later("cover.kids", "close_cover", EIGHT);
    let before = l.written();
    l.told();
    l.f.not_admin.store(true, Ordering::SeqCst);
    l.answer(r["asked"]["id"].as_i64().unwrap(), true, "screen");
    assert_eq!(l.ev.drain()[0]["why"], "not_admin");
    assert_eq!(l.written(), before);
    // One made by another device, or by this one before: not to be read or cancelled.
    l.f.not_admin.store(false, Ordering::SeqCst);
    let id = l.set("light.kids", "turn_off", EIGHT);
    let before = l.written();
    l.f.not_admin.store(true, Ordering::SeqCst);
    let r = l.request(json!({"cmd": "later.list"}));
    assert_eq!((&r["ok"], &r["code"]), (&json!(false), &json!("not_admin")));
    assert_eq!(l.cancel(&id, "screen")["code"], "not_admin");
    let r = l.call("list_jobs", json!({}));
    assert!(
        r["commands_error"]
            .as_str()
            .unwrap()
            .contains("administrator"),
        "{r}"
    );
    l.pass(2 * DAY);
    assert_eq!(l.written(), before);
    assert_eq!(l.ids(), [id]);
}

#[test]
fn at_most_twenty_in_the_house() {
    let l = L::new("limit");
    for i in 0..20 {
        l.set(
            "light.kids",
            "turn_off",
            &format!("2026-11-09T08:{i:02}:00+01:00"),
        );
    }
    let e = l.no("light.kids", "turn_on", EIGHT);
    assert!(e.contains("20") && e.contains("cancel"), "{e}");
    // Not even asked. Another device counts the same ones.
    l.no("cover.kids", "close_cover", EIGHT);
    let other = L::in_house("limit-2", "en", l.f.clone());
    other.no("light.kids", "turn_on", EIGHT);
    // One changed by hand counts; one that is over does not.
    let ids = l.ids();
    l.f.automation(&ids[0], |a| a.config["mode"] = json!("restart"));
    l.no("light.kids", "turn_on", EIGHT);
    l.f.run(&ids[1], NOW + 10);
    l.set("light.kids", "turn_on", EIGHT);
    assert_eq!(l.ids().len(), 20);
    // Two automations (a light and a switch) in one command: both or none.
    l.f.run(&ids[2], NOW + 10);
    let two = json!({"entity_ids": ["light.kids", "switch.kids"], "service": "turn_off",
        "when": EIGHT});
    assert!(l.call("home_later", two.clone())["error"].is_string());
    assert_eq!(l.ids().len(), 19);
    l.f.run(&ids[3], NOW + 10);
    let r = l.call("home_later", two);
    assert_eq!(r["scheduled"].as_array().unwrap().len(), 2, "{r}");
    assert_eq!(l.ids().len(), 20);
}

#[test]
fn twenty_also_after_a_yes_and_all_at_once() {
    let mut l = L::new("limit-yes");
    let minute = |i: i32| format!("2026-11-09T09:{i:02}:00+01:00");
    for i in 0..19 {
        l.set("light.kids", "turn_off", &minute(i));
    }
    // The twentieth is made while a question waits.
    let r = l.later("cover.kids", "close_cover", EIGHT);
    l.set("light.kids", "turn_on", EIGHT);
    l.told();
    l.answer(r["asked"]["id"].as_i64().unwrap(), true, "screen");
    assert_eq!(l.ids().len(), 20);
    let ev = l.ev.drain();
    assert_eq!(
        (&ev[0]["change"], &ev[0]["why"]),
        (&json!("not_set"), &json!("limit"))
    );
    assert_eq!(ev[1]["failed"], json!(["Kids blind"]));

    // Six calls at the same moment, with one place left.
    let ids = l.ids();
    l.f.automations.lock().unwrap().retain(|a| a.id != ids[0]);
    let calls: Vec<_> = (30..36)
        .map(|i| {
            let (b, when) = (l.b.clone(), minute(i));
            std::thread::spawn(move || {
                let args = json!({"entity_id": "light.kids", "service": "turn_off", "when": when});
                b.mcp_call("home_later", &args).0
            })
        })
        .collect();
    let r: Vec<Value> = calls.into_iter().map(|c| c.join().unwrap()).collect();
    assert_eq!(
        r.iter().filter(|r| r["error"].is_string()).count(),
        5,
        "{r:?}"
    );
    assert_eq!(l.ids().len(), 20);

    // The same command twice at the same moment is one.
    let l = L::new("limit-same");
    let calls: Vec<_> = (0..4)
        .map(|_| {
            let b = l.b.clone();
            std::thread::spawn(move || {
                let args = json!({"entity_id": "light.kids", "service": "turn_off", "when": EIGHT});
                b.mcp_call("home_later", &args).0
            })
        })
        .collect();
    for c in calls {
        assert_eq!(c.join().unwrap()["failed"], json!([]));
    }
    assert_eq!(l.ids().len(), 1);
}

#[test]
fn the_time_zones_must_be_the_same() {
    let l = L::new("zone");
    *l.f.zone.lock().unwrap() = Some("+0000");
    for (entity, service) in [("light.kids", "turn_off"), ("cover.kids", "close_cover")] {
        let e = l.no(entity, service, EIGHT);
        assert!(
            e.contains("+01:00") && e.contains("+00:00") && e.contains("time zone"),
            "{e}"
        );
    }
    // The same in winter only: good for once, not for every day.
    *l.f.zone.lock().unwrap() = Some("+0100");
    let daily = json!({"entity_id": "light.kids", "service": "turn_off", "when": EIGHT,
        "repeat": "daily"});
    let r = l.call("home_later", daily.clone());
    assert!(r["error"].as_str().unwrap().contains("+02:00"), "{r}");
    assert_eq!(l.ids(), Vec::<String>::new());
    l.set("light.kids", "turn_off", EIGHT);
    *l.f.zone.lock().unwrap() = Some("Rome");
    assert!(l.no("light.kids", "turn_on", EIGHT).contains("time zone"));
    *l.f.zone.lock().unwrap() = None;
    assert_eq!(l.call("home_later", daily)["failed"], json!([]));
}

/// The user sets the time zone right, as told, and says the same thing again.
#[test]
fn another_time_zone_is_seen_at_once() {
    let l = L::new("zone-changed");
    for repeat in ["once", "daily"] {
        let ask = || {
            l.call(
                "home_later",
                json!({"entity_id": "light.kids", "service": "turn_off", "when": EIGHT,
                    "repeat": repeat}),
            )
        };
        *l.f.zone.lock().unwrap() = Some("+0000");
        let r = ask();
        assert!(r["error"].as_str().unwrap().contains("time zone"), "{r}");
        *l.f.zone.lock().unwrap() = None;
        let r = ask();
        let id = r["scheduled"][0]["id"].as_str().expect(repeat).to_string();
        l.cancel(&id, "screen");
        // And the other way round: what was right before is not taken for right.
        *l.f.zone.lock().unwrap() = Some("-0500");
        let r = ask();
        assert!(r["error"].as_str().unwrap().contains("-05:00"), "{r}");
        assert_eq!(l.ids(), Vec::<String>::new());
    }
}

#[test]
fn when_in_words_and_in_the_automation() {
    let l = L::new("when");
    let set = |when: &str, repeat: &str| {
        let r = l.call(
            "home_later",
            json!({"entity_id": "light.kids", "service": "turn_off", "when": when,
                "repeat": repeat}),
        );
        let last = l.f.automations().pop().unwrap();
        (
            r["scheduled"][0]["in_words"].as_str().unwrap().to_string(),
            last.config["triggers"][0]["at"]
                .as_str()
                .unwrap()
                .to_string(),
            r["time_note"].is_string(),
        )
    };
    let is = |a: &str, b: &str, moved| (a.to_string(), b.to_string(), moved);
    // Eight in the morning said in the afternoon: tomorrow, and the model is told.
    assert_eq!(
        set("2026-11-08T08:00:00+01:00", "once"),
        is("Tomorrow at 8:00", "08:00:00", true)
    );
    assert_eq!(
        set("2026-11-08T20:00:00+01:00", "once"),
        is("Today at 20:00", "20:00:00", false)
    );
    // Sunday past: the next one. Saturday and Sunday: not tomorrow.
    assert_eq!(
        set("2026-11-08T08:00:00+01:00", "weekly"),
        is("Every Sunday at 8:00", "08:00:00", true)
    );
    let item = l.list().pop().unwrap();
    assert_eq!(item["when"], ts("2026-11-15T08:00:00+01:00"));
    assert_eq!(
        set("2026-11-08T08:00:00+01:00", "weekend"),
        is("Saturday and Sunday at 8:00", "08:00:00", true)
    );
    let item = l.list().into_iter().find(|i| i["repeat"] == "weekend");
    assert_eq!(item.unwrap()["when"], ts("2026-11-14T08:00:00+01:00"));
    // The offset of "Now" on a summer day: eight is eight.
    assert_eq!(
        set("2027-04-01T08:00:00+01:00", "once"),
        is("On April 1, 2027 at 8:00", "08:00:00", false)
    );
    let c = l.f.automations().pop().unwrap().config;
    let day = c["conditions"][0]["value_template"].as_str().unwrap();
    assert!(day.contains("'2027-04-01 +0200'"), "{day}");

    let made = l.ids();
    for (when, why) in [
        ("2026-11-07T20:00:00+01:00", "past"),
        ("2026-11-08T15:58:00+01:00", "just passed"),
        ("2026-11-08T16:00:02+01:00", "just passed"),
        ("2027-12-01T08:00:00+01:00", "a year"),
        ("2027-03-28T02:30:00+01:00", "skip"),
        ("2026-11-09T08:00:00Z", "+01:00"),
        ("tomorrow at eight", "RFC 3339"),
        ("", "missing"),
    ] {
        for (entity, service) in [("light.kids", "turn_off"), ("cover.kids", "close_cover")] {
            let e = l.no(entity, service, when);
            assert!(e.contains(why), "{when}: {e}");
        }
    }
    let r = l.call(
        "home_later",
        json!({"entity_id": "light.kids", "service": "turn_off", "when": EIGHT,
            "repeat": "monthly"}),
    );
    assert!(r["error"].as_str().unwrap().contains("weekdays"), "{r}");
    assert_eq!(l.ids(), made);
}

#[test]
fn it_is_home_assistants_clock_that_counts() {
    let l = L::new("clock");
    // The device is ten minutes ahead: 16:00 here, 15:50 there.
    l.f.now.store(NOW - 600, Ordering::SeqCst);
    let id = l.set("light.kids", "turn_off", "2026-11-08T15:55:00+01:00");
    // Five minutes to go there, though it is past here.
    assert_eq!(l.list()[0]["status"], "waiting");
    l.f.now.store(NOW - 200, Ordering::SeqCst);
    assert_eq!(l.list()[0]["status"], "missed");
    assert_eq!(l.ids(), [id]);
}

/// The device's clock is wrong and Home Assistant does not say the time: nothing is judged by
/// the wrong one.
#[test]
fn without_home_assistants_clock_nothing_is_said_or_done() {
    let mut l = L::new("no-clock");
    // Nine days ahead: "tomorrow at eight" is well past here.
    let theirs = NOW - 9 * DAY;
    l.f.now.store(theirs, Ordering::SeqCst);
    let id = l.set("light.kids", "turn_off", "2026-10-31T08:00:00+01:00");
    let q = l.later("cover.kids", "close_cover", "2026-10-31T08:00:00+01:00");
    let q = q["asked"]["id"].as_i64().unwrap();
    l.told();
    let made = l.written();
    // The answer with the time is lost; or it comes without the time.
    for lost in [true, false] {
        let lose = |l: &L| {
            if lost {
                *l.f.lose.lock().unwrap() = Some("GET");
            } else {
                l.f.now.store(NO_DATE, Ordering::SeqCst);
            }
        };
        lose(&l);
        let r = l.request(json!({"cmd": "later.list"}));
        assert_eq!(r["code"], "unreachable", "{r}");
        lose(&l);
        l.no("light.kids", "turn_on", "2026-10-31T09:00:00+01:00");
        lose(&l);
        assert_eq!(l.cancel(&id, "screen")["code"], "unreachable");
        l.f.now.store(theirs, Ordering::SeqCst);
        assert_eq!(l.written(), made, "nothing made, nothing deleted");
        assert_eq!(l.told(), Vec::<String>::new());
        assert_eq!(l.list()[0]["status"], "waiting");
    }
    // A yes: whether its time is past, nobody knows.
    *l.f.lose.lock().unwrap() = Some("GET");
    l.answer(q, true, "screen");
    let ev = l.ev.drain();
    assert_eq!(
        (&ev[0]["change"], &ev[0]["why"]),
        (&json!("not_set"), &json!("unreachable"))
    );
    assert_eq!(l.ids(), [id]);
}

#[test]
fn only_when_the_user_said_a_time() {
    let l = L::new("said");
    l.turn(1, "Turn off the lamp", None, false);
    let e = l.no("light.kids", "turn_off", EIGHT);
    assert!(e.contains("home_control"), "{e}");
    // The time comes in the answer to "when?".
    l.request(json!({"cmd": "turn.end", "id": 1, "said": "When?"}));
    l.turn(2, "Tomorrow at eight", None, true);
    l.set("light.kids", "turn_off", EIGHT);
    l.turn(3, "Turn it off at eleven", None, false);
    l.set("light.kids", "turn_off", "2026-11-08T23:00:00+01:00");
    // A number is not a time.
    l.turn(4, "Set the lamp to 20%", None, false);
    l.no("light.kids", "turn_on", EIGHT);
    l.turn(5, "Turn on the two lamps", None, false);
    l.no("light.kids", "turn_on", EIGHT);
    assert_eq!(l.ids().len(), 2);
}

/// In the turn of the yes the model calls again what it had asked, with "in half an hour" worked
/// out again from a clock that went on.
#[test]
fn a_yes_is_not_asked_again_for_a_minute_more() {
    let mut l = L::new("yes");
    let half_past = "2026-11-08T16:30:00+01:00";
    let later = |l: &L, when: &str| l.later("cover.kids", "close_cover", when);
    l.turn(1, "Close the blind in half an hour", None, false);
    let r = later(&l, half_past);
    let q = r["asked"]["id"].as_i64().unwrap();
    l.request(json!({"cmd": "turn.end", "id": 1, "said": ""}));
    l.told();
    l.turn(2, "yes", Some(q), true);
    // While a no still wins, and once it is made.
    let r = later(&l, "2026-11-08T16:31:00+01:00");
    assert_eq!(
        (&r["state"], &r["asked"]),
        (&json!("confirming"), &json!(null)),
        "{r}"
    );
    l.clock.advance(CONFIRM_DELAY_MS);
    l.b.poll_questions();
    for when in [
        half_past,
        "2026-11-08T16:31:00+01:00",
        "2026-11-08T16:29:00+01:00",
    ] {
        let r = later(&l, when);
        assert!(r["state"].as_str().unwrap().starts_with("set"), "{r}");
        assert_eq!(r["scheduled"], json!(["Kids blind"]), "{r}");
        // What was set, whatever the model worked out.
        assert_eq!(r["in_words"], "Today at 16:30", "{r}");
    }
    assert_eq!(l.told(), ["confirm_pending", "later set", "confirm_done"]);
    assert_eq!(l.ids().len(), 1);
    // Another time, or another thing to do, is another command.
    let r = later(&l, "2026-11-08T16:45:00+01:00");
    assert!(r["asked"]["id"].is_i64(), "{r}");
    let r = l.later("cover.kids", "open_cover", "2026-11-08T16:31:00+01:00");
    assert!(r["asked"]["id"].is_i64(), "{r}");
    l.request(json!({"cmd": "turn.end", "id": 2, "said": "Done"}));

    // In a turn of its own a minute later is a minute later.
    l.told();
    l.turn(3, "Close the blind at 16:31", None, false);
    let r = later(&l, "2026-11-08T16:31:00+01:00");
    let q = r["asked"]["id"].as_i64().unwrap();
    l.request(json!({"cmd": "turn.end", "id": 3, "said": ""}));
    // A no is not asked again either; what is neither, is.
    l.turn(4, "no", Some(q), true);
    let r = later(&l, "2026-11-08T16:32:00+01:00");
    assert_eq!(r["state"], "answered_no", "{r}");
    l.request(json!({"cmd": "turn.end", "id": 4, "said": ""}));
    l.turn(5, "Close the blind at 16:31", None, false);
    let q = later(&l, "2026-11-08T16:31:00+01:00")["asked"]["id"].as_i64();
    l.turn(6, "make it 16:32", q, true);
    let r = later(&l, "2026-11-08T16:32:00+01:00");
    assert!(
        r["asked"]["question"].as_str().unwrap().contains("16:32"),
        "{r}"
    );
    assert_eq!(l.ids().len(), 1);
}

/// A light set at once beside a blind that asks: called again in the turn of the yes, it is the
/// one that is there.
#[test]
fn a_yes_does_not_double_what_was_set_at_once() {
    let l = L::new("yes-light");
    l.turn(
        1,
        "In half an hour turn off the lamp and close the blind",
        None,
        false,
    );
    l.set("light.kids", "turn_off", "2026-11-08T16:30:00+01:00");
    let r = l.later("cover.kids", "close_cover", "2026-11-08T16:30:00+01:00");
    l.turn(2, "yes", r["asked"]["id"].as_i64(), true);
    let r = l.later("light.kids", "turn_off", "2026-11-08T16:31:00+01:00");
    assert!(r["scheduled"][0]["already"].is_string(), "{r}");
    assert_eq!(r["scheduled"][0]["in_words"], "Today at 16:30", "{r}");
    assert_eq!(l.ids().len(), 1);
}

#[test]
fn a_command_goes_only_when_the_user_asked() {
    let l = L::new("asked-off");
    let r = l.call(
        "home_later",
        json!({"entity_id": "light.kids", "service": "turn_off", "when": EIGHT, "repeat": "daily"}),
    );
    let id = r["scheduled"][0]["id"].as_str().unwrap().to_string();
    let other = l.set("switch.kids", "turn_off", EIGHT);
    l.turn(1, "What is scheduled for tonight?", None, false);
    let r = l.call("cancel_job", json!({"id": id}));
    assert!(
        r["error"]
            .as_str()
            .unwrap()
            .contains("nothing was cancelled"),
        "{r}"
    );
    assert_eq!(l.ids().len(), 2);
    // "Which one?", and the answer.
    l.turn(2, "Cancel the one at eight", None, false);
    l.request(json!({"cmd": "turn.end", "id": 2, "said": "Which one?"}));
    l.turn(3, "The lamp", None, true);
    asked(&l.call("cancel_job", json!({"id": id})));
    // "Shall I cancel it?"
    l.turn(5, "What is scheduled?", None, false);
    l.request(json!({"cmd": "turn.end", "id": 5, "said": "The lamp. Shall I cancel it?"}));
    l.turn(6, "Yes", None, true);
    asked(&l.call("cancel_job", json!({"id": id})));
    // To change one is to cancel it and make another.
    l.turn(7, "Make the fan nine instead", None, false);
    asked(&l.call("cancel_job", json!({"id": other})));
}

/// An Italian home with two blinds and two lamps; the device is in the study.
fn casa() -> Fake {
    Fake {
        exposed: exposed(&[
            ("cover.prova", "Tapparella prova", "shutter"),
            ("cover.salone", "Tapparella salone", "shutter"),
            ("light.scrivania", "Luce scrivania", ""),
            ("light.salone", "Luce salone", ""),
        ]),
        areas: vec![
            ("cover.prova", "Studio"),
            ("cover.salone", "Salone"),
            ("light.scrivania", "Studio"),
            ("light.salone", "Salone"),
            ("assist_satellite.kids", "Studio"),
        ],
        states: vec![("assist_satellite.kids", "Alfred Studio")],
        ..Fake::default()
    }
}

const SEVEN: &str = "2026-11-09T07:00:00+01:00";

impl L {
    /// A command that repeats, made and confirmed when it needs it: its id.
    fn every(&self, entity: &str, service: &str, when: &str, repeat: &str) -> String {
        let before = self.ids();
        let args = json!({"entity_id": entity, "service": service, "when": when, "repeat": repeat});
        let r = self.call("home_later", args);
        if let Some(q) = r["asked"]["id"].as_i64() {
            self.answer(q, true, "screen");
        }
        let new: Vec<String> = (self.ids().into_iter())
            .filter(|i| !before.contains(i))
            .collect();
        assert_eq!(new.len(), 1, "{r}");
        new[0].clone()
    }

    /// The blind of what happened on a real device: open, Monday to Friday at seven.
    fn seven(&self) -> String {
        self.every("cover.prova", "open_cover", SEVEN, "weekdays")
    }

    /// The user says this, and the model takes `ids` away.
    fn says(&self, turn: i64, text: &str, ids: &[&str]) -> Value {
        self.turn(turn, text, None, false);
        self.call("cancel_job", json!({"ids": ids}))
    }

    /// The assistant answers the turn, and the user goes on.
    fn goes_on(&self, turn: i64, his: &str, text: &str, ids: &[&str]) -> Value {
        self.request(json!({"cmd": "turn.end", "id": turn, "said": his}));
        self.turn(turn + 1, text, None, true);
        self.call("cancel_job", json!({"ids": ids}))
    }

    /// The time in which a no still wins goes by.
    fn settled(&self) {
        self.clock.advance(CONFIRM_DELAY_MS);
        self.b.poll_questions();
    }
}

/// The question of a result, and its id.
fn asked(r: &Value) -> (i64, &str) {
    let q = r["asked"]["question"].as_str();
    (
        r["asked"]["id"].as_i64().unwrap_or_else(|| panic!("{r}")),
        q.unwrap_or_else(|| panic!("{r}")),
    )
}

/// What happened on a real device: the only blind there was, at seven, went for the one "at ten".
#[test]
fn the_one_at_ten_is_not_the_one_at_seven() {
    let mut l = L::in_house("ten", "it", casa());
    let seven = l.seven();
    l.told();
    l.turn(1, "Annulla la tapparella delle dieci.", None, false);
    let r = l.call("cancel_job", json!({"id": seven}));
    assert_eq!(l.ids(), std::slice::from_ref(&seven), "{r}");
    let text = "Tolgo Apri Tapparella prova, dal lunedì al venerdì alle 7:00?";
    let (q, question) = asked(&r);
    assert_eq!(question, text);
    assert_eq!(
        (&r["cancelled"], &r["asked"]["needs"], &r["say"]),
        (&json!(null), &json!(null), &json!(SAY_NOTHING))
    );
    // The model calls again: the same question.
    let again = l.call("cancel_job", json!({"ids": [seven]}));
    assert_eq!(
        (&again["state"], &again["asked"]["id"]),
        (&json!("waiting"), &json!(q))
    );
    let ev = l.ev.drain();
    assert_eq!((ev.len(), &ev[0]["text"]), (1, &json!(text)));
    assert_eq!(
        (&ev[0]["later"], &ev[0]["cancels"]),
        (&json!(true), &json!(true))
    );
    // No: it stays.
    l.answer(q, false, "voice_reflex");
    l.settled();
    assert_eq!(l.ids(), std::slice::from_ref(&seven));
    // Said right it asks the same: nobody compares words. Yes: it goes, after the time in which
    // a no still wins.
    let r = l.says(2, "Annulla la tapparella delle sette", &[&seven]);
    assert_eq!(asked(&r).1, text);
    l.answer(asked(&r).0, true, "voice_reflex");
    assert_eq!(l.ids(), std::slice::from_ref(&seven));
    l.settled();
    assert_eq!(l.ids(), Vec::<String>::new());
    assert!(l.told().contains(&"later cancelled".to_string()));
    l.nothing_moved();
}

/// The answers as Home Assistant writes them: to this question "cancel" is a yes, the whole
/// sentence or nothing.
#[test]
fn cancel_is_a_yes_to_this_question() {
    let answers = [
        (
            "it",
            "Annulla.|Sì, annulla.|Annullala|Sì, annullala.|Toglila|Sì, toglila|Sì|Va bene|Sì, grazie",
            "No|Lascia|Lasciala|Tienila|No, tienila.|No, non annullarla|Lascia stare",
            "Annulla l'altra.|Annulla solo la luce|Annulla tutto tranne la luce.|Togli i piedi dal divano!",
        ),
        (
            "en",
            "Cancel|Cancel it.|Yes, cancel|Yes, cancel it.|Remove it|Yes, please",
            "No|Keep it|Leave it|No, keep it.|Don't cancel it|Never mind",
            "Cancel the other one.|Cancel only the lamp|Cancel everything but the lamp.|Take your feet off the sofa!",
        ),
        (
            "nl",
            "Annuleer|Annuleren.|Ja, annuleer|Ja, annuleren|Verwijder|Ja, verwijderen",
            "Nee|Laat staan|Nee, laat staan|Niet annuleren|Laat maar",
            "Annuleer de andere.|Annuleer alleen de lamp|Annuleer alles behalve de lamp.|Haal je voeten van de bank!",
        ),
        (
            "de",
            "Lösch|Löschen.|Ja, löschen|Ja, lösch ihn|Lösch es",
            "Nein|Behalten|Nein, behalten|Nicht löschen|Lass es",
            "Lösch den anderen.|Lösch nur die Lampe|Lösch alles außer der Lampe.|Nimm die Füße vom Sofa!",
        ),
    ];
    for (language, yes, no, neither) in answers {
        let mut l = L::in_house(&format!("answers-{language}"), language, casa());
        let id = l.set("light.scrivania", "turn_off", EIGHT);
        let mut turn = 1;
        for (texts, told) in [
            (yes, vec!["confirm_pending"]),
            (no, vec!["confirm_done"]),
            (neither, vec![]),
        ] {
            for text in texts.split('|') {
                l.clock.advance(180_000);
                let r = l.says(turn, "Annulla, cancel, annuleer, storniere", &[&id]);
                let (q, _) = asked(&r);
                l.told();
                l.turn(turn + 1, text, Some(q), true);
                assert_eq!(l.told(), told, "{language}: {text}");
                turn += 2;
                l.answer(q, false, "screen");
            }
        }
        assert_eq!(l.ids(), [id]);
        // Any other question is as it was: "cancel" is a no.
        let r = l.later("cover.prova", "open_cover", EIGHT);
        let word = yes.split('|').next().unwrap();
        l.turn(100, word, r["asked"]["id"].as_i64(), true);
        l.settled();
        assert_eq!(l.ids().len(), 1, "{language}: {word}");
    }
}

/// An answer that is neither, and the model asks to take the same one away again: the question
/// is said again, not left waiting in silence.
#[test]
fn asked_again_it_asks_again() {
    let mut l = L::in_house("again", "it", casa());
    let seven = l.seven();
    let r = l.says(1, "Annulla la tapparella", &[&seven]);
    let (first, text) = asked(&r);
    l.told();
    l.turn(2, "Annulla quella delle sette", Some(first), true);
    let again = l.call("cancel_job", json!({"ids": [seven]}));
    let (second, same) = asked(&again);
    assert_ne!(first, second);
    assert_eq!(same, text);
    assert_eq!(l.told(), ["confirm_done", "confirm"]);
    // Without the microphone open for it, all the same.
    l.request(json!({"cmd": "turn.end", "id": 2, "said": ""}));
    let r = l.says(3, "Annulla la tapparella", &[&seven]);
    assert_ne!(asked(&r).0, second);
    l.answer(asked(&r).0, true, "screen");
    assert_eq!(l.ids(), Vec::<String>::new());
}

#[test]
fn several_in_one_question() {
    let mut l = L::in_house("several", "it", casa());
    let seven = l.seven();
    let night = l.every(
        "light.salone",
        "turn_off",
        "2026-11-08T23:00:00+01:00",
        "daily",
    );
    let lamp = l.set("light.scrivania", "turn_off", EIGHT);
    l.told();
    // All but one: the model chooses, the question says which.
    let r = l.says(
        1,
        "Annulla tutto tranne la luce del salone",
        &[&seven, &lamp],
    );
    let (q, text) = asked(&r);
    assert_eq!(
        text,
        "Tolgo Apri Tapparella prova, dal lunedì al venerdì alle 7:00; e Spegni Luce scrivania, \
         domani alle 8:00?"
    );
    l.answer(q, true, "screen");
    assert_eq!(l.ids(), std::slice::from_ref(&night));
    assert_eq!(
        l.told(),
        [
            "confirm",
            "later cancelled",
            "later cancelled",
            "confirm_done"
        ]
    );
    // Many: how many, the first by name, and all of them on the screen.
    l.clock.advance(180_000);
    let mut ids = vec![night];
    for hour in 10..14 {
        ids.push(l.set(
            "light.scrivania",
            "turn_on",
            &format!("2026-11-09T{hour}:00:00+01:00"),
        ));
    }
    l.told();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let r = l.says(2, "Annulla tutto", &ids);
    let (q, text) = asked(&r);
    assert_eq!(
        text,
        "Tolgo 5 comandi: Spegni Luce salone, ogni giorno alle 23:00; Accendi Luce scrivania, \
         domani alle 10:00; e altri 3?"
    );
    let ev = l.ev.drain();
    assert_eq!(ev[0]["names"].as_array().unwrap().len(), 5);
    assert_eq!(
        ev[0]["names"][4],
        "Accendi Luce scrivania (domani alle 13:00)"
    );
    l.answer(q, true, "screen");
    assert_eq!(l.ids(), Vec::<String>::new());
}

/// "Yes" to what the assistant proposed: enough for the question.
#[test]
fn a_yes_to_the_assistant_gets_to_the_question() {
    let l = L::in_house("proposed", "it", casa());
    let seven = l.seven();
    let his = "Alle dieci non c'è niente. C'è la tapparella delle 7: la annullo?";
    for (i, text) in ["Sì", "Sì, annullala", "Sì, quella", "Certo che sì"]
        .into_iter()
        .enumerate()
    {
        l.clock.advance(180_000);
        let turn = i as i64 * 10 + 1;
        l.turn(turn, "Che cosa c'è in programma alle dieci?", None, false);
        let r = l.goes_on(turn, his, text, &[&seven]);
        l.answer(asked(&r).0, false, "screen");
    }
    // A no is one, and so is another question.
    for (turn, text) in [(51, "No"), (61, "No, grazie")] {
        l.clock.advance(180_000);
        l.turn(turn, "Che cosa c'è in programma alle dieci?", None, false);
        let r = l.goes_on(turn, his, text, &[&seven]);
        assert!(r["error"].is_string(), "{text}: {r}");
    }
    l.clock.advance(180_000);
    let r = l.says(71, "Che cosa c'è in programma?", &[&seven]);
    assert!(r["error"].as_str().unwrap().contains("did not ask"), "{r}");
    assert_eq!(l.ids(), [seven]);
}

/// "Move it to nine": two questions would take each other's place. The second is not asked, and
/// nobody keeps quiet about it: the model reads it, the device says it.
#[test]
fn two_questions_do_not_take_each_others_place() {
    let mut l = L::in_house("move", "it", casa());
    let seven = l.seven();
    let nine = "2026-11-09T09:00:00+01:00";
    l.told();
    l.turn(1, "Sposta la tapparella alle nove di domani", None, false);
    let r = l.later("cover.prova", "open_cover", nine);
    let (q, _) = asked(&r);
    let r = l.call("cancel_job", json!({"ids": [seven]}));
    assert!(
        r["error"].as_str().unwrap().contains("one thing at a time"),
        "{r}"
    );
    let ev = l.ev.drain();
    assert_eq!(ev.len(), 2, "{ev:?}");
    assert_eq!(
        (&ev[1]["change"], &ev[1]["name"]),
        (
            &json!("not_asked"),
            &json!("Tolgo Apri Tapparella prova, dal lunedì al venerdì alle 7:00")
        )
    );
    l.answer(q, true, "screen");
    assert_eq!(l.ids().len(), 2);
    // The other way round, also with a command for now.
    l.clock.advance(180_000);
    l.told();
    let r = l.says(
        2,
        "Annulla quella delle sette, chiudi il salone e poi di nuovo domani alle nove",
        &[&seven],
    );
    let (q, _) = asked(&r);
    let r = l.call(
        "home_control",
        json!({"entity_id": "cover.salone", "service": "close_cover"}),
    );
    assert!(
        r["failed"][0]
            .as_str()
            .is_some_and(|e| e.contains("one thing")),
        "{r}"
    );
    assert_eq!(r["asked"], json!(null));
    let r = l.later("cover.salone", "close_cover", nine);
    assert!(
        r["failed"][0]
            .as_str()
            .is_some_and(|e| e.contains("one thing")),
        "{r}"
    );
    // Nor another one to cancel, nor while its yes waits its seconds.
    let other = l.ids().into_iter().find(|i| *i != seven).unwrap();
    l.turn(3, "Sì", Some(q), true);
    let r = l.call("cancel_job", json!({"ids": [other]}));
    assert!(r["error"].is_string(), "{r}");
    assert_eq!(
        l.told(),
        [
            "confirm",
            "later not_asked",
            "later not_asked",
            "confirm_pending",
            "later not_asked"
        ]
    );
    l.settled();
    assert_eq!(l.ids(), [other]);
    l.nothing_moved();
}

/// Between the question and the yes it ran, or somebody changed it: it is said.
#[test]
fn not_there_any_more_after_the_yes() {
    let mut l = L::in_house("gone", "it", casa());
    let (seven, lamp) = (l.seven(), l.set("light.scrivania", "turn_off", EIGHT));
    let r = l.says(1, "Annulla tutto", &[&seven, &lamp]);
    // Its time was moved: not what the user said yes to.
    l.f.automation(&seven, |a| {
        a.config["triggers"][0]["at"] = json!("07:30:00")
    });
    l.f.automations.lock().unwrap().retain(|a| a.id != lamp);
    l.told();
    l.answer(asked(&r).0, true, "screen");
    assert_eq!(l.ids(), std::slice::from_ref(&seven));
    let ev = l.ev.drain();
    let said: Vec<(&str, &str)> = ev
        .iter()
        .filter(|e| e["change"] == "not_cancelled")
        .map(|e| (e["name"].as_str().unwrap(), e["why"].as_str().unwrap()))
        .collect();
    assert_eq!(
        said,
        [
            ("Apri Tapparella prova", "edited"),
            ("Spegni Luce scrivania", "gone")
        ]
    );
    let done = ev.last().unwrap();
    assert_eq!(done["failed"].as_array().unwrap().len(), 2, "{done}");
    // To the model too. Asked for again, the question has the new time.
    let r = l.call("cancel_job", json!({"ids": [seven]}));
    assert_eq!(
        (&r["state"], &r["cancelled"]),
        (&json!("not cancelled"), &json!([]))
    );
    let r = l.says(2, "Annulla la tapparella", &[&seven]);
    assert!(asked(&r).1.contains("alle 7:30"), "{r}");

    // One that is not there is not asked about; of several, it is said and the rest is asked.
    l.clock.advance(180_000);
    let r = l.says(3, "Annulla la luce", &[&lamp]);
    assert!(r["error"].as_str().unwrap().contains("no such"), "{r}");
    l.told();
    let r = l.says(4, "Annulla tutto", &[&lamp, &seven]);
    assert!(asked(&r).1.starts_with("Tolgo Apri"), "{r}");
    assert!(r["failed"][0].as_str().unwrap().contains("no such"), "{r}");
}

#[test]
fn a_reminder_goes_at_once_and_is_said() {
    let l = L::in_house("reminders", "it", casa());
    let add = |hours: i64, text: &str| {
        let when = rfc3339(brain::memory::now() + hours * 3600);
        let r = l.call("schedule", json!({"when": when, "text": text}));
        r["id"].as_i64().unwrap().to_string()
    };
    let (luca, paper) = (add(30, "chiamare Luca"), add(40, "buttare la carta"));
    let r = l.says(1, "Annulla il promemoria di Luca", &[&luca]);
    let gone = &r["cancelled"][0];
    assert_eq!(gone["what"], "chiamare Luca", "{r}");
    // "alle 7:21", but "all'1:21".
    let words = gone["in_words"].as_str().unwrap();
    assert!(words.contains(" alle ") || words.contains(" all'1:"), "{r}");
    assert!(r["say"].as_str().unwrap().contains("time"), "{r}");
    // With a command: the reminder goes, and the question says so, since the model is not heard.
    l.clock.advance(180_000);
    let seven = l.seven();
    let r = l.says(2, "Annulla tutto", &[&paper, &seven]);
    let (q, text) = asked(&r);
    assert!(
        text.starts_with("Promemoria tolto: «buttare la carta», ")
            && text.contains(". Tolgo Apri Tapparella prova, "),
        "{text}"
    );
    assert_eq!(l.call("list_jobs", json!({}))["reminders"], json!([]));
    l.answer(q, true, "screen");
    assert_eq!(l.ids(), Vec::<String>::new());
    // One that is not there: nothing at all.
    let r = l.says(3, "Annulla", &["999"]);
    assert!(r["error"].is_string(), "{r}");
    assert!(l.call("cancel_job", json!({}))["error"].is_string());
}

/// The PIN names the command and its time: it is the only question.
#[test]
fn with_the_pin_there_is_one_question() {
    let mut l = L::in_house("one-pin", "it", casa());
    let far = l.every("cover.salone", "open_cover", SEVEN, "weekdays");
    let near = l.set("light.scrivania", "turn_off", EIGHT);
    let a = l.request(json!({"cmd": "room_lock.set", "area_id": "studio"}));
    assert_eq!(a, json!({"ok": true}));
    l.told();
    let r = l.says(1, "Annulla la tapparella delle dieci", &[&far]);
    let (q, text) = asked(&r);
    assert_eq!(r["asked"]["needs"], "pin");
    assert_eq!(
        text,
        "Per annullare «Apri Tapparella salone» (dal lunedì al venerdì alle 7:00) serve il PIN."
    );
    // By voice, or with a touch, it is no yes.
    l.answer(q, true, "voice_reflex");
    l.answer(q, true, "screen");
    l.settled();
    assert_eq!(l.ids().len(), 2);
    // One of several is enough for it.
    let r = l.says(2, "Annulla tutto", &[&near, &far]);
    let (q, text) = asked(&r);
    assert_eq!(r["asked"]["needs"], "pin");
    assert_eq!(
        text,
        "Per annullare «Spegni Luce scrivania» (domani alle 8:00) e «Apri Tapparella salone» (dal \
         lunedì al venerdì alle 7:00) serve il PIN."
    );
    l.answer(q, true, "pin");
    assert_eq!(l.ids(), Vec::<String>::new());
    let told = l.told();
    assert_eq!(
        told.iter().filter(|t| *t == "confirm").count(),
        2,
        "{told:?}"
    );
}

/// A question is about no more commands than the user is told of, by voice and on the screen: one
/// that nobody hears named may be one too many. Three with the PIN, whose pad takes the screen.
#[test]
fn no_question_about_commands_it_cannot_name() {
    let mut l = L::in_house("too-many", "it", casa());
    let mut ids = vec![l.every("cover.salone", "open_cover", SEVEN, "weekdays")];
    for hour in 10..17 {
        ids.push(l.set(
            "light.scrivania",
            "turn_on",
            &format!("2026-11-09T{hour}:00:00+01:00"),
        ));
        l.clock.advance(180_000);
    }
    l.told();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let refused = |r: &Value, most: &str| {
        let why = r["error"].as_str().unwrap_or_default();
        assert!(why.contains(most), "{r}");
    };
    refused(&l.says(1, "Annulla tutto", &ids), "at most 7");
    assert_eq!(l.told(), Vec::<String>::new());
    asked(&l.says(2, "Annulla tutto", &ids[..7]));
    let a = l.request(json!({"cmd": "room_lock.set", "area_id": "studio"}));
    assert_eq!(a, json!({"ok": true}));
    l.told();
    refused(&l.says(3, "Annulla tutto", &ids[..4]), "at most 3");
    assert_eq!(l.told(), Vec::<String>::new());
    assert_eq!(l.ids().len(), 8);
    // Only the room's own: no PIN.
    let r = l.says(4, "Annulla quelle della luce", &ids[1..5]);
    asked(&r);
    assert!(r["asked"]["needs"].is_null(), "{r}");
    l.told();
    let r = l.says(5, "Annulla le prime tre", &ids[..3]);
    let (q, text) = asked(&r);
    assert!(
        text.contains("alle 7:00") && text.contains("alle 10:00") && text.contains("alle 11:00")
    );
    l.answer(q, true, "pin");
    assert_eq!(l.ids().len(), 5);
}

/// Home Assistant's text chat: no device asks the question there.
#[test]
fn from_the_chat_nothing_is_cancelled() {
    let l = L::new("chat");
    let id = l.set("light.kids", "turn_off", EIGHT);
    let refused = |l: &L| {
        let r = l.call("cancel_job", json!({"ids": [id]}));
        let e = r["error"].as_str().unwrap_or_else(|| panic!("{r}"));
        assert!(e.contains("chat") && e.contains("on the device"), "{e}");
        assert!(!e.contains("did not ask"), "{e}");
        assert_eq!(l.ids(), std::slice::from_ref(&id));
    };
    refused(&l);
    // Also just after something was said on the device.
    l.turn(1, "What time is it?", None, false);
    l.request(json!({"cmd": "turn.end", "id": 1, "said": "Four."}));
    refused(&l);
}

#[test]
fn one_changed_by_hand_is_shown_and_left_alone() {
    let l = L::locked("edited");
    let id = l.set("light.kids", "turn_off", EIGHT);
    let other = l.set("light.kids", "turn_on", EIGHT);
    // The user's own: another id, one that looks like ours, none at all.
    let user = |id: &str| Automation {
        id: id.into(),
        config: json!({"id": id, "alias": "Alfred: mine", "triggers": [], "actions": []}),
        state: "off".into(),
        last_triggered: Some(NOW - 30 * DAY),
        running: false,
    };
    for id in [
        "1700000000000",
        "home_companion",
        "home_companion_later_A/..",
    ] {
        l.f.automations.lock().unwrap().push(user(id));
    }
    // Another time or name is still one of ours; one more step is not.
    l.f.automation(&other, |a| {
        a.config["triggers"][0]["at"] = json!("09:30:00");
        a.config["alias"] = json!("Good morning");
    });
    l.f.automation(&id, |a| {
        a.config["alias"] = json!("Bedtime");
        let steps = a.config["actions"].as_array_mut().unwrap();
        steps.push(json!({"action": "light.turn_off", "target": {"entity_id": "light.living"}}));
    });
    let list = l.list();
    assert_eq!(list.len(), 2, "{list:?}");
    assert_eq!(list[0]["name"], "Good morning");
    assert_eq!(list[0]["when"], ts("2026-11-09T09:30:00+01:00"));
    assert_eq!(list[0]["edited"], false);
    assert_eq!(
        list[1],
        json!({"id": id, "name": "Bedtime", "when": null, "last": null, "repeat": null,
            "status": "waiting", "edited": true, "pin": true, "room": null, "missing": []})
    );
    let r = l.call("list_jobs", json!({}));
    let bedtime = &r["commands"][1];
    assert_eq!(bedtime["what"], "Bedtime", "{r}");
    assert!(
        bedtime["edited"].as_str().unwrap().contains("changed"),
        "{r}"
    );
    // Not from here, with the PIN either; and not when it is over.
    for via in ["screen", "pin"] {
        assert_eq!(l.cancel(&id, via)["code"], "edited");
    }
    let r = l.says(1, "Cancel Bedtime", &[&id]);
    assert!(
        r["error"].as_str().unwrap().contains("Home Assistant"),
        "{r}"
    );
    l.f.run(&id, ts(EIGHT));
    l.pass(30 * DAY);
    assert_eq!(l.list()[0]["status"], "switched_off");
    let left = l.ids();
    assert_eq!(left.len(), 4, "{left:?}");
    assert!(left.contains(&id) && !left.contains(&other), "{left:?}");
}

#[test]
fn ok_is_not_made() {
    let l = L::new("loaded");
    // `automation:` is not in configuration.yaml: "ok", and nothing.
    l.f.not_loaded.store(true, Ordering::SeqCst);
    let r = l.later("light.kids", "turn_off", EIGHT);
    let failed = r["failed"][0].as_str().unwrap();
    assert!(
        failed.contains("automations.yaml") && failed.contains("Turn off Kids lamp"),
        "{r}"
    );
    assert_eq!(r["scheduled"], json!([]));
    let last = l.written().pop().unwrap();
    assert!(last.starts_with("DELETE "), "{last}");
    l.f.not_loaded.store(false, Ordering::SeqCst);
    // Born switched off: switched on.
    l.f.born_off.store(true, Ordering::SeqCst);
    let id = l.set("light.kids", "turn_off", EIGHT);
    let a = l.f.automations();
    assert_eq!((a.len(), a[0].state.as_str()), (1, "on"));
    assert_eq!(a[0].id, id);
}

#[test]
fn a_lost_answer_makes_no_double_and_leaves_nothing_behind() {
    let mut l = L::new("lost");
    let lose = |method| *l.f.lose.lock().unwrap() = Some(method);
    lose("POST");
    // The zone is asked first with a POST: that one is lost, and nothing is made.
    l.no("light.kids", "turn_off", EIGHT);
    let r = l.later("cover.kids", "close_cover", EIGHT);
    lose("POST");
    l.answer(r["asked"]["id"].as_i64().unwrap(), true, "screen");
    let ids = l.ids();
    assert_eq!(ids.len(), 1);
    let posts = |l: &L| {
        let w = l.written();
        w.iter()
            .filter(|r| r.starts_with("POST /api/config"))
            .count()
    };
    assert_eq!(posts(&l), 1);
    assert!(l.told().contains(&"later set".to_string()));
    let l2 = &l;
    *l2.f.lose.lock().unwrap() = Some("DELETE");
    assert_eq!(l.cancel(&ids[0], "screen"), json!({"ok": true}));
    assert_eq!(l.ids(), Vec::<String>::new());

    // Home Assistant goes away right after taking it: not set, so it must not run either.
    let r = l.later("cover.kids", "close_cover", EIGHT);
    let f = l.f.clone();
    *l.f.lose.lock().unwrap() = Some("POST");
    let away = std::thread::spawn(move || {
        while !f.automations().iter().any(|_| true) {
            std::thread::sleep(Duration::from_millis(1));
        }
        f.set_down(true);
    });
    l.told();
    l.answer(r["asked"]["id"].as_i64().unwrap(), true, "screen");
    away.join().unwrap();
    let told = l.told();
    if told.contains(&"later not_set".to_string()) {
        assert_eq!(l.ids().len(), 1);
        l.f.set_down(false);
        l.pass(1);
        assert_eq!(l.ids(), Vec::<String>::new());
        assert_eq!(l.told(), Vec::<String>::new());
    } else {
        // The one that read it back was faster than the switch.
        assert!(told.contains(&"later set".to_string()), "{told:?}");
    }
}

/// Home Assistant takes the automation and goes away before anybody sees it: the user is told
/// that it was not set, so that it must not run. Its id.
fn half_made(l: &mut L) -> String {
    let r = l.later("cover.kids", "close_cover", "2026-11-08T16:30:00+01:00");
    l.told();
    *l.f.falls_after.lock().unwrap() = Some("POST");
    l.answer(r["asked"]["id"].as_i64().unwrap(), true, "screen");
    // (The first POST is the question about the time zone, before the yes.)
    assert_eq!(l.told(), ["later not_set", "confirm_done"]);
    let ids = l.ids();
    assert_eq!(ids.len(), 1);
    ids[0].clone()
}

#[test]
fn half_made_is_looked_for_every_minute_until_it_is_gone() {
    // Home Assistant is back, and still starting when the brain looks.
    let mut l = L::new("half-starting");
    let id = half_made(&mut l);
    l.f.set_down(false);
    l.f.starting.store(true, Ordering::SeqCst);
    for _ in 0..3 {
        l.pass(60);
        assert_eq!(l.ids(), std::slice::from_ref(&id));
    }
    l.f.starting.store(false, Ordering::SeqCst);
    l.pass(60);
    assert_eq!(l.ids(), Vec::<String>::new());
    // Nothing left to look for: once an hour again.
    let looks = l.f.calls.lock().unwrap().len();
    l.pass(60);
    assert_eq!(l.f.calls.lock().unwrap().len(), looks);

    // It is up, and does not manage to delete it; the brain starts again meanwhile.
    let mut l = L::new("half-broken");
    let id = half_made(&mut l);
    l.f.set_down(false);
    l.f.broken.lock().unwrap().push("DELETE");
    l.pass(60);
    assert_eq!(l.ids(), std::slice::from_ref(&id));
    // The same command again is a new one: this one will be deleted.
    let new = l.after(
        "screen",
        "cover.kids",
        "close_cover",
        "2026-11-08T16:30:00+01:00",
    );
    l.restart();
    for _ in 0..3 {
        l.pass(60);
        assert_eq!(l.ids().len(), 2);
    }
    l.f.broken.lock().unwrap().clear();
    l.pass(60);
    assert_eq!(l.ids(), [new]);
    l.nothing_moved();
}

#[test]
fn half_made_is_deleted_when_home_assistant_is_back() {
    let mut l = L::new("half");
    let r = l.later("cover.kids", "close_cover", EIGHT);
    // It takes the automation, and is away before anybody sees it.
    l.f.not_loaded.store(true, Ordering::SeqCst);
    let f = l.f.clone();
    let taken = std::thread::spawn(move || {
        loop {
            let rest = f.rest.lock().unwrap();
            if let Some(p) = rest.iter().find(|r| r.starts_with("POST /api/config")) {
                f.down.store(true, Ordering::SeqCst);
                return p.rsplit('/').next().unwrap().to_string();
            }
            drop(rest);
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    l.answer(r["asked"]["id"].as_i64().unwrap(), true, "screen");
    let id = taken.join().unwrap();
    assert!(l.told().contains(&"later not_set".to_string()));
    // Back, with the automation loaded after all.
    l.f.set_down(false);
    l.f.automations.lock().unwrap().push(Automation {
        id: id.clone(),
        config: json!({"id": id, "alias": "x"}),
        state: "on".into(),
        last_triggered: None,
        running: false,
    });
    l.pass(1);
    assert_eq!(l.ids(), Vec::<String>::new());
}

#[test]
fn one_that_ran_is_deleted_by_whoever_sees_it() {
    let mut l = L::new("ran");
    let mut other = L::in_house("ran-2", "en", l.f.clone());
    let eight = ts(EIGHT);
    let first = l.set("light.kids", "turn_off", EIGHT);
    let daily = {
        let r = l.call(
            "home_later",
            json!({"entity_id": "light.kids", "service": "turn_on", "when": EIGHT,
                "repeat": "daily"}),
        );
        r["scheduled"][0]["id"].as_str().unwrap().to_string()
    };
    l.told();
    // Nothing to look at before it is due, but once an hour.
    l.pass(0);
    let looked = |l: &L| {
        let c = l.f.calls.lock().unwrap();
        c.iter()
            .filter(|c| c["type"] == "auth/current_user")
            .count()
    };
    let before = looked(&l);
    for _ in 0..59 {
        l.pass(60);
    }
    assert_eq!(looked(&l), before);
    l.pass(60);
    assert_eq!(looked(&l), before + 1);
    // Its time comes: right after, the device that made it takes it away. The daily one stays.
    l.f.run(&first, eight);
    l.f.run(&daily, eight);
    l.pass(eight + 71 - NOW - 3600);
    assert_eq!(l.ids(), std::slice::from_ref(&daily));
    assert_eq!(l.told(), Vec::<String>::new());
    assert_eq!(l.list()[0]["when"], eight + DAY);
    assert_eq!(l.list()[0]["last"], eight);
    // With that device off: any other, when it reads the list.
    let second = l.set("light.kids", "turn_off", "2026-11-10T08:00:00+01:00");
    l.f.run(&second, eight + DAY);
    l.f.run(&daily, eight + DAY);
    other.clock.advance((eight + DAY + 600 - NOW) * 1000);
    assert_eq!(other.list().len(), 1);
    assert_eq!(l.ids(), [daily]);
    assert_eq!(other.told(), Vec::<String>::new());
}

#[test]
fn one_that_did_not_run_is_told_once_and_stays_a_week() {
    let mut l = L::new("missed");
    let mut other = L::in_house("missed-2", "en", l.f.clone());
    let eight = ts(EIGHT);
    let missed = l.set("light.kids", "turn_off", EIGHT);
    let failed = l.set("light.kids", "turn_on", EIGHT);
    let crashed = l.set("switch.kids", "turn_on", EIGHT);
    l.told();
    // Home Assistant was off; it refused one; it ran one, and crashed before keeping its state.
    l.f.automation(&failed, |a| a.last_triggered = Some(eight));
    l.f.run(&crashed, eight);
    l.f.automation(&crashed, |a| {
        a.state = "on".into();
        a.last_triggered = None;
    });
    // Still starting: nothing is said, nothing is deleted or made, and what is not there may come.
    l.f.starting.store(true, Ordering::SeqCst);
    let e = l.no("light.kids", "turn_on", "2026-11-12T08:00:00+01:00");
    assert!(e.contains("starting"), "{e}");
    let all = std::mem::take(&mut *l.f.automations.lock().unwrap());
    let r = l.request(json!({"cmd": "later.list"}));
    assert_eq!(r["code"], "unreachable", "{r}");
    assert_eq!(l.cancel(&missed, "screen")["code"], "unreachable");
    *l.f.automations.lock().unwrap() = all;
    l.pass(eight + 600 - NOW);
    assert_eq!(l.ids().len(), 3);
    assert_eq!(l.told(), Vec::<String>::new());
    l.f.starting.store(false, Ordering::SeqCst);
    // Nobody at the screen: it waits.
    let listening = std::mem::replace(&mut l.ev, Events::join(&Hub::default()));
    drop(listening);
    l.pass(3601);
    assert_eq!(l.ids(), [missed.clone(), failed.clone()]);
    l.ev = Events::join(&l.hub);
    l.b.replay();
    l.pass(60);
    let mut ev = l.ev.drain();
    ev.sort_by_key(|e| e["change"].to_string());
    assert_eq!(
        ev,
        [
            json!({"event": "later", "change": "failed", "id": failed, "name": "Turn on Kids lamp",
                "when": eight, "repeat": "once"}),
            json!({"event": "later", "change": "missed", "id": missed, "name": "Turn off Kids lamp",
                "when": eight, "repeat": "once"}),
        ]
    );
    // Once, and only here: the other device shows them in its list.
    l.pass(3601);
    assert_eq!(l.told(), Vec::<String>::new());
    other.clock.advance((eight + DAY - NOW) * 1000);
    other.b.later_pass();
    assert_eq!(other.told(), Vec::<String>::new());
    let status: Vec<Value> = other.list().iter().map(|i| i["status"].clone()).collect();
    assert_eq!(status.len(), 2);
    assert!(status.contains(&json!("missed")) && status.contains(&json!("failed")));
    let r = other.call("list_jobs", json!({}));
    assert_eq!(r["commands"][0]["was_due"], "2026-11-09 08:00", "{r}");
    // Taken away by hand, or after a week.
    assert_eq!(other.cancel(&failed, "screen"), json!({"ok": true}));
    l.pass(6 * DAY);
    assert_eq!(l.ids(), [missed]);
    l.pass(DAY);
    assert_eq!(l.ids(), Vec::<String>::new());
}

#[test]
fn without_the_logbook_missed_is_not_said() {
    let mut l = L::new("logbook");
    l.set("light.kids", "turn_off", EIGHT);
    l.told();
    l.f.refusing.lock().unwrap().push("logbook/get_events");
    l.pass(ts(EIGHT) + 600 - NOW);
    assert_eq!(l.told(), Vec::<String>::new());
    assert_eq!(l.list()[0]["status"], "unknown");
}

#[test]
fn a_repeating_one_is_told_each_time_it_is_missed() {
    let mut l = L::new("daily");
    let r = l.call(
        "home_later",
        json!({"entity_id": "light.kids", "service": "turn_on", "when": EIGHT, "repeat": "daily"}),
    );
    let id = r["scheduled"][0]["id"].as_str().unwrap().to_string();
    let eight = ts(EIGHT);
    l.told();
    l.pass(eight + 71 - NOW);
    assert_eq!(l.told(), ["later missed"]);
    l.pass(3601);
    assert_eq!(l.told(), Vec::<String>::new());
    let item = &l.list()[0];
    assert_eq!(
        (&item["status"], &item["when"], &item["last"]),
        (&json!("missed"), &json!(eight + DAY), &json!(eight))
    );
    // The next day it runs, and the one after it does not.
    l.f.run(&id, eight + DAY);
    l.pass(DAY);
    assert_eq!(l.told(), Vec::<String>::new());
    assert_eq!(l.list()[0]["status"], "waiting");
    l.pass(DAY);
    assert_eq!(l.told(), ["later missed"]);
    // It goes on until somebody cancels it.
    assert_eq!(l.ids(), [id]);
}

#[test]
fn a_device_that_is_gone_is_named() {
    let l = L::new("gone");
    l.set("light.kids", "turn_off", EIGHT);
    l.f.unexpose("light.kids");
    assert_eq!(l.list()[0]["missing"], json!(["light.kids"]));
    let r = l.call("list_jobs", json!({}));
    assert_eq!(
        r["commands"][0]["devices_not_found"],
        json!(["light.kids"]),
        "{r}"
    );
}
