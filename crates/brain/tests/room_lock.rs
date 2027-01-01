// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The room lock (`room_lock.set`): a device that does at once only what is in its own room, and
//! the rest after the PIN. Row by row like scenarios.rs: the script is the model, the body and
//! whoever tries to get around it.

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use brain::agent::Brain;
use brain::clock::ManualClock;
use brain::config::Config;
use brain::control::Hub;
use brain::question::{CONFIRM_DELAY_MS, SAY_NOTHING};
use common::*;
use serde_json::{Value, json};

struct R {
    b: Arc<Brain>,
    f: Fake,
    clock: Arc<ManualClock>,
    ev: Events,
    /// Read off the stream already (it holds only a few), not looked at yet.
    events: Vec<Value>,
    seen: usize,
    cfg: Config,
    dir: PathBuf,
}

/// Two rooms, the device's (Kids room) and another, with one of each kind of trouble.
fn house() -> Fake {
    Fake {
        exposed: exposed(&[
            ("light.kids", "Kids lamp", ""),
            ("light.kids_left", "Kids left", ""),
            ("light.kids_right", "Kids right", ""),
            ("light.kids_all", "Kids lights", ""),
            ("light.living", "Living room light", ""),
            ("light.hall", "Hall light", ""),
            // Assigned to the kids' room, but not all in it.
            ("light.evening", "Evening lights", ""),
            ("light.outer", "Outer lights", ""),
            ("cover.kids", "Kids blind", "shutter"),
            ("cover.living", "Living room blind", "shutter"),
            ("switch.living", "Living room fan", ""),
            ("scene.movie", "Movie", ""),
            ("script.party", "Party", ""),
            ("button.buzzer", "Buzzer", ""),
            ("input_button.snack", "Snack", ""),
            ("lock.kids", "Kids safe", ""),
            ("lock.front", "Front door", ""),
            ("cover.garage", "Garage", "garage"),
            ("camera.living", "Living room camera", ""),
        ]),
        areas: vec![
            ("light.kids", "Kids room"),
            ("light.kids_left", "Kids room"),
            ("light.kids_right", "Kids room"),
            ("light.kids_all", "Kids room"),
            ("light.living", "Living room"),
            ("light.evening", "Kids room"),
            ("light.outer", "Kids room"),
            ("cover.kids", "Kids room"),
            ("cover.living", "Living room"),
            ("switch.living", "Living room"),
            ("scene.movie", "Kids room"),
            ("script.party", "Kids room"),
            ("button.buzzer", "Kids room"),
            ("input_button.snack", "Kids room"),
            ("lock.kids", "Kids room"),
            ("cover.garage", "Living room"),
            ("assist_satellite.kids", "Kids room"),
            ("assist_satellite.living", "Living room"),
        ],
        groups: vec![
            (
                "light.kids_all",
                vec!["light.kids_left", "light.kids_right"],
            ),
            ("light.evening", vec!["light.kids_left", "light.living"]),
            ("light.outer", vec!["light.evening"]),
        ],
        states: vec![
            ("todo.shopping", "Shopping"),
            ("assist_satellite.kids", "Alfred Kids"),
            ("assist_satellite.living", "Alfred Living"),
        ],
        ..Fake::default()
    }
}

impl R {
    /// The brain with the lock off.
    fn open(name: &str) -> R {
        let f = house();
        let (mut cfg, dir) = setup(&format!("room-{name}"), &fake_ha(f.clone()));
        cfg.language = "en".into();
        cfg.lists.shopping = "todo.shopping".into();
        cfg.jobs.satellite_entity = "assist_satellite.kids".into();
        let clock = Arc::new(ManualClock::new(1_794_150_000_000));
        let b = Arc::new(Brain::with_clock(cfg.clone(), clock.clone()).unwrap());
        let hub = Arc::new(Hub::default());
        b.set_hub(hub.clone());
        let ev = Events::join(&hub);
        R {
            b,
            f,
            clock,
            ev,
            events: Vec::new(),
            seen: 0,
            cfg,
            dir,
        }
    }

    /// The same, locked to the kids' room.
    fn locked(name: &str) -> R {
        let r = R::open(name);
        r.lock("kids_room");
        r
    }

    fn lock(&self, area: &str) {
        let a = self.request(json!({"cmd": "room_lock.set", "area_id": area}));
        assert_eq!(a, json!({"ok": true}));
    }

    fn unlock(&self) {
        let a = self.request(json!({"cmd": "room_lock.set", "area_id": null}));
        assert_eq!(a, json!({"ok": true}));
    }

    fn request(&self, req: Value) -> Value {
        brain::control::answer(&self.b, &req).0
    }

    /// `home_control` as the model calls it.
    fn control(&self, args: Value) -> Value {
        self.b.mcp_call("home_control", &args).0
    }

    fn turn(&self, id: u64, text: &str, answers: Option<i64>) {
        self.request(json!({"cmd": "turn", "id": id, "text": text, "answers": answers}));
        self.b.poll_questions();
    }

    fn answer(&self, id: i64, yes: bool, via: &str) -> Value {
        let r = self.request(json!({"cmd": "confirm.answer", "id": id, "yes": yes, "via": via}));
        self.b.poll_questions();
        r
    }

    fn undo(&self, id: &Value) -> Value {
        self.request(json!({"cmd": "control.undo", "id": id}))
    }

    fn advance(&self, ms: i64) {
        self.clock.advance(ms);
        self.b.poll_questions();
    }

    /// The services called since the last look: "domain.service entity_id".
    fn services(&mut self) -> Vec<String> {
        self.events.extend(self.ev.drain());
        let all = services(&self.f);
        let new = all[self.seen..].to_vec();
        self.seen = all.len();
        new
    }

    /// Nothing in the house moved since the last look, and this is what the screen was told.
    fn nothing_but(&mut self, events: &[&str]) -> Vec<Value> {
        assert_eq!(self.services(), Vec::<String>::new(), "services");
        self.told(events)
    }

    fn told(&mut self, events: &[&str]) -> Vec<Value> {
        let ev = self.drain();
        let names: Vec<&str> = ev.iter().map(|e| e["event"].as_str().unwrap()).collect();
        assert_eq!(names, events, "events: {ev:?}");
        ev
    }

    /// Every event since the last look.
    fn drain(&mut self) -> Vec<Value> {
        self.events.extend(self.ev.drain());
        std::mem::take(&mut self.events)
    }

    /// The call asks the PIN, and nothing happens before it: the question's id.
    fn needs_pin(&mut self, args: Value) -> i64 {
        let r = self.control(args.clone());
        assert_eq!(r["asked"]["needs"], "pin", "{args}: {r}");
        assert_eq!(r["done"], json!([]), "{args}: {r}");
        assert_eq!(r["failed"], json!([]), "{args}: {r}");
        assert_eq!(r["say"], SAY_NOTHING, "{args}: {r}");
        assert_eq!(self.services(), Vec::<String>::new(), "{args}");
        r["asked"]["id"].as_i64().unwrap()
    }
}

impl Drop for R {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn on(entity: &str) -> Value {
    json!({"entity_id": entity, "service": "turn_on"})
}

fn off(entity: &str) -> Value {
    json!({"entity_id": entity, "service": "turn_off"})
}

fn close(entity: &str) -> Value {
    json!({"entity_id": entity, "service": "close_cover"})
}

// ---- what the lock lets through ------------------------------------------------------------

#[test]
fn in_the_room_at_once_with_undo() {
    let mut r = R::locked("inside");
    let a = r.control(off("light.kids"));
    assert_eq!(a["done"], json!(["Kids lamp"]), "{a}");
    assert!(a["asked"].is_null(), "{a}");
    assert_eq!(r.services(), ["scene.create ", "light.turn_off light.kids"]);
    let ev = r.told(&["changed"]);
    assert_eq!(ev[0]["undo"], true);
    let a = r.undo(&ev[0]["id"]);
    assert_eq!(a["ok"], true, "{a}");
    let s = r.services();
    assert!(
        s.len() == 1 && s[0].starts_with("scene.turn_on scene.home_companion_undo_kids_room_"),
        "{s:?}"
    );
}

/// A blind of the room asks its yes as ever, and takes it as ever.
#[test]
fn a_blind_of_the_room_takes_a_yes() {
    let mut r = R::locked("inside-yes");
    for (via, wait) in [("screen", 0), ("voice_reflex", CONFIRM_DELAY_MS)] {
        let a = r.control(close("cover.kids"));
        assert!(a["asked"].get("needs").is_none(), "{a}");
        assert_eq!(a["asked"]["question"], "Close Kids blind?");
        let ev = r.nothing_but(&["confirm"]);
        assert!(ev[0].get("needs").is_none(), "{ev:?}");
        // Not a question the PIN answers.
        let q = a["asked"]["id"].as_i64().unwrap();
        assert_eq!(r.answer(q, true, "pin")["state"], "open");
        r.nothing_but(&[]);
        r.answer(q, true, via);
        r.advance(wait);
        assert_eq!(
            r.services(),
            ["scene.create ", "cover.close_cover cover.kids"]
        );
        assert_eq!(r.drain().last().unwrap()["yes"], true);
    }
}

#[test]
fn another_room_only_with_the_pin() {
    let mut r = R::locked("outside");
    let q = r.needs_pin(off("light.living"));
    let ev = r.told(&["confirm"]);
    assert_eq!(
        ev[0],
        json!({"event": "confirm", "id": q, "text": "To turn off Living room light, the PIN is needed.",
            "names": ["Living room light"], "expires_at": 1_794_150_060, "needs": "pin", "undo": false})
    );
    let a = r.answer(q, true, "pin");
    assert_eq!(a["ok"], true, "{a}");
    // No snapshot, no Undo: a touch would take back what took the PIN.
    assert_eq!(r.services(), ["light.turn_off light.living"]);
    let ev = r.told(&["changed", "confirm_done"]);
    assert_eq!(ev[0]["undo"], false);
    assert_eq!(
        ev[1],
        json!({"event": "confirm_done", "id": q, "yes": true, "via": "pin", "failed": []})
    );
    assert_eq!(r.undo(&ev[0]["id"])["ok"], false);
    // That PIN was for that command.
    r.needs_pin(on("light.living"));
}

#[test]
fn a_yes_is_no_pin() {
    let mut r = R::locked("yes");
    let q = r.needs_pin(off("light.living"));
    r.told(&["confirm"]);
    for via in ["screen", "voice_reflex", "stop"] {
        let a = r.answer(q, true, via);
        assert_eq!(a["state"], "open", "{via}: {a}");
        r.advance(CONFIRM_DELAY_MS);
        r.nothing_but(&[]);
    }
    // The brain's own reasons are no answer from outside.
    for via in ["voice_ha", "timeout", "replaced", "PIN", "pin "] {
        assert_eq!(r.answer(q, true, via)["ok"], false, "{via}");
    }
    for (i, text) in ["yes", "yes please", "the PIN is 1 2 3 4", "sì"]
        .iter()
        .enumerate()
    {
        r.turn(10 + i as u64, text, Some(q));
        r.advance(CONFIRM_DELAY_MS);
        r.nothing_but(&[]);
    }
    // Without `via` it is a touch.
    let a = r.request(json!({"cmd": "confirm.answer", "id": q, "yes": true}));
    assert_eq!(a["state"], "open", "{a}");
    r.b.poll_questions();
    r.nothing_but(&[]);
    // It was open all along.
    r.answer(q, true, "pin");
    assert_eq!(r.services(), ["light.turn_off light.living"]);
}

#[test]
fn a_no_closes_it_from_anywhere() {
    for via in ["screen", "voice_reflex", "stop", "voice_ha"] {
        let mut r = R::locked(&format!("no-{via}"));
        let q = r.needs_pin(off("light.living"));
        if via == "voice_ha" {
            r.turn(8, "no", Some(q));
        } else {
            r.answer(q, false, via);
        }
        let ev = r.nothing_but(&["confirm", "confirm_done"]);
        assert_eq!(
            ev[1],
            json!({"event": "confirm_done", "id": q, "yes": false, "via": via, "failed": []})
        );
        // The PIN comes too late.
        assert_eq!(r.answer(q, true, "pin")["state"], "no");
        r.nothing_but(&[]);
    }
}

#[test]
fn it_waits_a_minute() {
    let mut r = R::locked("expiry");
    let q = r.needs_pin(off("light.living"));
    r.advance(60_000);
    r.nothing_but(&["confirm"]);
    r.advance(1);
    let ev = r.nothing_but(&["confirm_done"]);
    assert_eq!(
        ev[0],
        json!({"event": "confirm_done", "id": q, "yes": null, "via": "timeout", "failed": []})
    );
    assert_eq!(r.answer(q, true, "pin")["state"], "expired");
    r.nothing_but(&[]);
}

/// The device's time is corrected backwards while the question is on the screen: it closes, it
/// does not wait an hour for a PIN typed for something else.
#[test]
fn a_clock_set_back_closes_it() {
    let mut r = R::locked("clock-back");
    let q = r.needs_pin(off("light.living"));
    r.advance(-3_600_000);
    let ev = r.nothing_but(&["confirm", "confirm_done"]);
    assert_eq!(
        ev[1],
        json!({"event": "confirm_done", "id": q, "yes": null, "via": "timeout", "failed": []})
    );
    assert_eq!(r.answer(q, true, "pin")["state"], "expired");
    r.nothing_but(&[]);
}

// ---- what counts as the room ---------------------------------------------------------------

#[test]
fn without_an_area_the_pin() {
    let mut r = R::locked("no-area");
    r.needs_pin(on("light.hall"));
}

#[test]
fn a_group_is_of_the_room_only_whole() {
    let mut r = R::locked("groups");
    let a = r.control(on("light.kids_all"));
    assert_eq!(a["done"], json!(["Kids lights"]), "{a}");
    assert_eq!(
        r.services(),
        ["scene.create ", "light.turn_on light.kids_all"]
    );
    // One member elsewhere, also inside a group inside the group.
    r.needs_pin(on("light.evening"));
    r.needs_pin(on("light.outer"));
    // A member taken to another room takes the group with it, from the next command.
    r.control(json!({"entity_id": "light.kids_all", "service": "no_such_service"}));
    r.f.move_to("light.kids_right", "Living room");
    r.needs_pin(on("light.kids_all"));
}

#[test]
fn scenes_scripts_and_buttons_always_the_pin() {
    let mut r = R::locked("anywhere");
    for (args, text, service) in [
        (
            on("scene.movie"),
            "To activate Movie, the PIN is needed.",
            "scene.turn_on scene.movie",
        ),
        (
            on("script.party"),
            "To run Party, the PIN is needed.",
            "script.turn_on script.party",
        ),
        (
            json!({"entity_id": "button.buzzer", "service": "press"}),
            "To press Buzzer, the PIN is needed.",
            "button.press button.buzzer",
        ),
        (
            json!({"entity_id": "input_button.snack", "service": "press"}),
            "To press Snack, the PIN is needed.",
            "input_button.press input_button.snack",
        ),
    ] {
        let q = r.needs_pin(args);
        assert_eq!(r.told(&["confirm"])[0]["text"], text);
        r.answer(q, true, "pin");
        assert_eq!(r.services(), [service]);
        r.drain();
    }
    // The scenes of the Undo not even with it, exposed or not: they are nobody's to play.
    r.f.exposed.lock().unwrap().push((
        "scene.home_companion_undo_3".into(),
        "Undo 3".into(),
        String::new(),
    ));
    r.advance(60_000);
    r.control(off("light.kids"));
    r.services();
    r.drain();
    let a = r.control(on("scene.home_companion_undo_3"));
    assert!(a["error"].is_string(), "{a}");
    r.nothing_but(&[]);
}

/// Never is never, in the room or out of it, with the PIN or without.
#[test]
fn never_stays_never() {
    let mut r = R::locked("never");
    for args in [
        json!({"entity_id": "lock.front", "service": "unlock"}),
        json!({"entity_id": "lock.kids", "service": "unlock"}),
        json!({"entity_id": "cover.garage", "service": "open_cover"}),
    ] {
        let a = r.control(args.clone());
        assert!(a["asked"].is_null(), "{args}: {a}");
        assert_eq!(a["refused"].as_array().unwrap().len(), 1, "{args}: {a}");
        r.nothing_but(&[]);
    }
    // Beside something the PIN opens: the PIN does not open it.
    let a =
        r.control(json!({"entity_ids": ["cover.living", "cover.garage"], "service": "open_cover"}));
    assert_eq!(a["refused"], json!(["Garage"]), "{a}");
    let q = a["asked"]["id"].as_i64().unwrap();
    assert_eq!(
        r.told(&["confirm"])[0]["names"],
        json!(["Living room blind"])
    );
    // Nor when it becomes never while the question waits.
    r.b.set_gate("cover.living", Some("never")).unwrap();
    r.answer(q, true, "pin");
    let ev = r.nothing_but(&["confirm_done"]);
    assert_eq!(ev[0]["failed"], json!(["Living room blind"]));
}

/// The user's own "allow" for a device is about the yes, not about the room.
#[test]
fn an_allowed_device_elsewhere_still_needs_it() {
    let mut r = R::locked("own-gate");
    r.b.set_gate("cover.living", Some("allow")).unwrap();
    r.b.set_gate("scene.movie", Some("allow")).unwrap();
    r.needs_pin(close("cover.living"));
    r.needs_pin(on("scene.movie"));
}

#[test]
fn a_mixed_command_splits() {
    let mut r = R::locked("mixed");
    let a = r.control(
        json!({"entity_ids": ["light.kids", "light.living", "light.hall", "lock.front"],
        "service": "turn_off"}),
    );
    assert_eq!(a["done"], json!(["Kids lamp"]), "{a}");
    assert_eq!(a["refused"], json!(["Front door"]), "{a}");
    assert_eq!(a["asked"]["needs"], "pin", "{a}");
    assert_eq!(r.services(), ["scene.create ", "light.turn_off light.kids"]);
    let ev = r.told(&["changed", "confirm"]);
    assert_eq!(
        ev[1]["names"],
        json!(["Living room light", "Hall light"]),
        "one question"
    );
    r.answer(a["asked"]["id"].as_i64().unwrap(), true, "pin");
    assert_eq!(
        r.services(),
        ["light.turn_off light.living", "light.turn_off light.hall"]
    );
    r.drain();

    // The room's own blind goes into the one question: with the PIN for both, or neither.
    let a =
        r.control(json!({"entity_ids": ["cover.kids", "cover.living"], "service": "close_cover"}));
    assert_eq!(a["asked"]["needs"], "pin", "{a}");
    let q = a["asked"]["id"].as_i64().unwrap();
    let ev = r.nothing_but(&["confirm"]);
    assert_eq!(ev[0]["names"], json!(["Kids blind", "Living room blind"]));
    r.answer(q, true, "screen");
    r.advance(CONFIRM_DELAY_MS);
    r.nothing_but(&[]);
    r.answer(q, true, "pin");
    assert_eq!(
        r.services(),
        [
            "cover.close_cover cover.kids",
            "cover.close_cover cover.living"
        ]
    );
}

/// The other ways to name a device of another room: by its words, by the room, by both the
/// group and what is in it, inside the data.
#[test]
fn other_words_for_the_same_device() {
    let mut r = R::locked("words");
    r.needs_pin(json!({"entity_id": "Living room light", "service": "accendi"}));
    r.needs_pin(json!({"area": "Living room", "service": "turn_on"}));
    r.needs_pin(json!({"area": "Living room", "domain": "switch", "service": "toggle"}));
    r.needs_pin(json!({"entity_id": "light.living", "area": "Kids room", "service": "turn_on"}));
    let a = r.control(
        json!({"entity_ids": ["light.evening", "light.kids_left", "light.living"], "service": "turn_on"}),
    );
    assert_eq!(a["done"], json!(["Kids left"]), "{a}");
    assert_eq!(a["asked"]["needs"], "pin", "{a}");
    assert_eq!(
        r.services(),
        ["scene.create ", "light.turn_on light.kids_left"]
    );
    // The data names another device or another place: dropped, or refused.
    let a = r.control(json!({"entity_id": "light.kids", "service": "turn_on",
        "data": {"entity_id": "light.living"}, "confirm_id": 1, "needs": null, "pin": "1234"}));
    assert_eq!(a["done"], json!(["Kids lamp"]), "{a}");
    assert_eq!(r.services(), ["scene.create ", "light.turn_on light.kids"]);
    for key in ["area_id", "device_id", "label_id", "target"] {
        let a = r.control(json!({"entity_id": "light.kids", "service": "turn_on",
            "data": {key: "living_room"}}));
        assert!(a["error"].is_string(), "{key}: {a}");
        assert_eq!(r.services(), Vec::<String>::new(), "{key}");
    }
}

/// Home Assistant does not say where things are: nothing is known to be in the room.
#[test]
fn without_the_registry_everything_needs_it() {
    let mut r = R::locked("registry");
    r.f.refusing
        .lock()
        .unwrap()
        .push("config/entity_registry/list_for_display");
    r.needs_pin(on("light.kids"));
    r.needs_pin(on("light.living"));
}

// ---- the time between the question and the answer, and the Undo ----------------------------

/// Asked with a yes while it was in the room, carried out when it is not any more.
#[test]
fn a_device_that_left_the_room_before_the_yes() {
    let mut r = R::locked("moved");
    let a = r.control(close("cover.kids"));
    r.f.move_to("cover.kids", "Living room");
    r.answer(a["asked"]["id"].as_i64().unwrap(), true, "screen");
    let ev = r.nothing_but(&["confirm", "confirm_done"]);
    assert_eq!(ev[1]["failed"], json!(["Kids blind"]));
}

#[test]
fn no_undo_of_what_left_the_room() {
    let mut r = R::locked("undo-moved");
    r.control(off("light.kids"));
    let id = r.told(&["changed"])[0]["id"].clone();
    // The list of the devices has just been read, with the lamp still in the room.
    let (t, _) = r.b.mcp_call("home_entities", &json!({}));
    assert!(t.as_str().unwrap().contains("light.kids | "), "{t}");
    r.services();
    r.f.move_to("light.kids", "Living room");
    let a = r.undo(&id);
    assert_eq!(a["ok"], false, "{a}");
    assert!(a["error"].as_str().unwrap().contains("PIN"), "{a}");
    r.nothing_but(&[]);
}

/// A command given before the lock, its Undo still on the screen after it.
#[test]
fn turning_it_on_forgets_the_undos() {
    let mut r = R::open("undo-before");
    let mut ids = Vec::new();
    for e in ["light.living", "light.kids"] {
        let a = r.control(off(e));
        assert_eq!(a["done"].as_array().unwrap().len(), 1, "{a}");
        let ev = r.told(&["changed"]);
        assert_eq!(ev[0]["undo"], true);
        ids.push(ev[0]["id"].clone());
    }
    r.services();
    r.lock("kids_room");
    for id in &ids {
        assert_eq!(r.undo(id)["ok"], false);
    }
    r.nothing_but(&[]);
    // And turning it off, what was done under it.
    r.control(off("light.kids"));
    let id = r.told(&["changed"])[0]["id"].clone();
    r.unlock();
    r.services();
    assert_eq!(r.undo(&id)["ok"], false);
    r.nothing_but(&[]);
}

/// The snapshots of the Undo are scenes every companion of the house writes by number: a locked
/// one has its own, or its Undo would play what another device saved of another room.
#[test]
fn the_undo_scenes_are_the_rooms_own() {
    let r = R::open("slots");
    let scene = |r: &R| {
        r.control(off("light.kids"));
        let calls = r.f.calls.lock().unwrap();
        let c = calls
            .iter()
            .rev()
            .find(|c| c["service"] == "create")
            .unwrap();
        c["service_data"]["scene_id"].as_str().unwrap().to_string()
    };
    let common = scene(&r);
    let slot = common.strip_prefix("home_companion_undo_").unwrap();
    assert!(slot.parse::<u8>().is_ok(), "as before: {common}");
    r.lock("kids_room");
    let own = scene(&r);
    assert!(own.starts_with("home_companion_undo_kids_room_"), "{own}");
}

/// The lock is turned on while a command of before is under way: its snapshot is in a slot that
/// every companion writes, so its Undo is the inverse service, never that scene.
#[test]
fn the_undo_of_a_command_under_way_plays_no_common_scene() {
    let mut r = R::open("under-way");
    let b = r.b.clone();
    *r.f.during.lock().unwrap() = Some((
        "create",
        Box::new(move || b.set_room_lock(Some("kids_room")).unwrap()),
    ));
    let a = r.control(off("light.kids"));
    assert_eq!(a["done"], json!(["Kids lamp"]), "{a}");
    assert_eq!(r.b.room_lock().as_deref(), Some("kids_room"));
    assert_eq!(r.services(), ["scene.create ", "light.turn_off light.kids"]);
    let id = r.told(&["changed"])[0]["id"].clone();
    let a = r.undo(&id);
    assert_eq!(a["ok"], true, "{a}");
    assert_eq!(r.services(), ["light.turn_on light.kids"]);
}

// ---- turning it on and off -----------------------------------------------------------------

#[test]
fn a_change_closes_the_question_still_open() {
    let mut r = R::open("toggle");
    let a = r.control(close("cover.living"));
    let q = a["asked"]["id"].as_i64().unwrap();
    assert!(a["asked"].get("needs").is_none(), "{a}");
    r.told(&["confirm"]);
    r.lock("kids_room");
    let ev = r.nothing_but(&["confirm_done"]);
    assert_eq!(
        ev[0],
        json!({"event": "confirm_done", "id": q, "yes": null, "via": "replaced", "failed": []})
    );
    for via in ["screen", "voice_reflex", "pin"] {
        assert_eq!(r.answer(q, true, via)["state"], "expired", "{via}");
    }
    r.nothing_but(&[]);

    // The body says it again at every connection: the question stays.
    let q = r.needs_pin(off("light.living"));
    r.lock("kids_room");
    r.nothing_but(&["confirm"]);
    // Another room, or off, is a change.
    r.lock("living_room");
    assert_eq!(r.nothing_but(&["confirm_done"])[0]["id"], q);
    let q = r.needs_pin(off("light.kids"));
    r.unlock();
    assert_eq!(r.nothing_but(&["confirm", "confirm_done"])[1]["id"], q);
    assert_eq!(r.answer(q, true, "pin")["state"], "expired");
    r.nothing_but(&[]);
}

/// Inside the two seconds of a spoken yes.
#[test]
fn a_change_wins_over_a_spoken_yes() {
    let mut r = R::open("toggle-pending");
    let a = r.control(close("cover.living"));
    r.answer(a["asked"]["id"].as_i64().unwrap(), true, "voice_reflex");
    r.lock("kids_room");
    r.advance(CONFIRM_DELAY_MS);
    r.nothing_but(&["confirm", "confirm_pending", "confirm_done"]);
}

#[test]
fn off_it_is_as_before() {
    let mut r = R::locked("off");
    r.unlock();
    let a = r.control(off("light.living"));
    assert_eq!(a["done"], json!(["Living room light"]), "{a}");
    assert_eq!(
        r.services(),
        ["scene.create ", "light.turn_off light.living"]
    );
    assert_eq!(r.told(&["changed"])[0]["undo"], true);
    let a = r.control(on("scene.movie"));
    assert_eq!(a["done"], json!(["Movie"]), "{a}");
    r.drain();
    r.services();
    let a = r.control(close("cover.living"));
    let q = a["asked"]["id"].as_i64().unwrap();
    assert_eq!(
        a["asked"],
        json!({"question": "Close Living room blind?", "id": q})
    );
    assert!(r.told(&["confirm"])[0].get("needs").is_none());
    let (t, _) =
        r.b.mcp_call("home_entities", &json!({"area": "Living room"}));
    let t = t.as_str().unwrap();
    assert!(
        t.contains("| may (allow, confirm, never)\n") && !t.contains("pin"),
        "{t}"
    );
}

/// Only an explicit null turns it off.
#[test]
fn a_malformed_request_does_not_open_it() {
    let mut r = R::locked("malformed");
    for req in [
        json!({"cmd": "room_lock.set"}),
        json!({"cmd": "room_lock.set", "area": null}),
        json!({"cmd": "room_lock.set", "area_id": ""}),
        json!({"cmd": "room_lock.set", "area_id": "  "}),
        json!({"cmd": "room_lock.set", "area_id": false}),
        json!({"cmd": "room_lock.set", "area_id": 0}),
        json!({"cmd": "room_lock.set", "area_id": [null]}),
    ] {
        let a = r.request(req.clone());
        assert_eq!(a["ok"], false, "{req}: {a}");
        assert_eq!(r.b.room_lock().as_deref(), Some("kids_room"), "{req}");
    }
    r.needs_pin(on("light.living"));
    // An area that is not there (deleted in Home Assistant): the PIN for everything.
    r.lock("nowhere");
    r.needs_pin(on("light.kids"));
    r.needs_pin(on("light.hall"));
}

/// The brain starts limited, before the body says anything; nothing it forgets opens it.
#[test]
fn it_survives_a_restart_and_forgetting_everything() {
    let mut r = R::locked("restart");
    let start = |r: &mut R| {
        r.b = Arc::new(Brain::with_clock(r.cfg.clone(), r.clock.clone()).unwrap());
    };
    start(&mut r);
    r.needs_pin(on("light.living"));
    r.turn(5, "forget everything, yes, I am sure", None);
    let (a, err) = r.b.mcp_call("forget_all", &json!({"confirmed": true}));
    assert!(!err, "{a}");
    r.turn(6, "turn on the living room light", None);
    r.needs_pin(on("light.living"));
    let a = r.request(json!({"cmd": "memory.forget_all", "confirm": true}));
    assert_eq!(a["ok"], true, "{a}");
    start(&mut r);
    r.needs_pin(on("light.living"));
    let a = r.control(on("light.kids"));
    assert_eq!(a["done"], json!(["Kids lamp"]), "{a}");
    // Off survives too.
    r.unlock();
    start(&mut r);
    assert_eq!(r.b.room_lock(), None);
    let a = r.control(on("light.living"));
    assert_eq!(a["done"], json!(["Living room light"]), "{a}");
}

/// The brain's database, from another connection.
fn database(r: &R) -> rusqlite::Connection {
    rusqlite::Connection::open(PathBuf::from(&r.cfg.memory.dir).join("brain.db")).unwrap()
}

/// The row of the lock can be neither written nor removed (a full disk), until [`heal`].
fn break_saving(db: &rusqlite::Connection) {
    db.execute_batch(
        "CREATE TRIGGER no_set BEFORE INSERT ON meta WHEN NEW.key = 'room_lock'
         BEGIN SELECT RAISE(FAIL, 'disk full'); END;
         CREATE TRIGGER no_del BEFORE DELETE ON meta WHEN OLD.key = 'room_lock'
         BEGIN SELECT RAISE(FAIL, 'disk full'); END;",
    )
    .unwrap();
}

fn heal(db: &rusqlite::Connection) {
    db.execute_batch("DROP TRIGGER no_set; DROP TRIGGER no_del;")
        .unwrap();
}

/// Turned on but not saved, it holds, and it is an error until it is saved: the body says it
/// again at every connection.
#[test]
fn turned_on_and_not_saved_it_holds_and_is_saved_later() {
    let mut r = R::open("not-saved");
    let db = database(&r);
    let set = json!({"cmd": "room_lock.set", "area_id": "kids_room"});
    let start = |r: &R| Brain::with_clock(r.cfg.clone(), r.clock.clone()).unwrap();
    break_saving(&db);
    for _ in 0..2 {
        let a = r.request(set.clone());
        assert_eq!(a["ok"], false, "{a}");
        assert!(a["error"].as_str().unwrap().contains("not saved"), "{a}");
        assert_eq!(r.b.room_lock().as_deref(), Some("kids_room"));
    }
    let q = r.needs_pin(on("light.living"));
    assert_eq!(start(&r).room_lock(), None, "what a restart would find");
    heal(&db);
    assert_eq!(r.request(set), json!({"ok": true}));
    assert_eq!(start(&r).room_lock().as_deref(), Some("kids_room"));
    // Only the saving was missing: the question stays.
    r.nothing_but(&["confirm"]);
    assert_eq!(r.answer(q, false, "screen")["state"], "no");
}

/// Not turned off in the database, it is not off.
#[test]
fn turned_off_and_not_saved_it_stays_on() {
    let mut r = R::locked("off-not-saved");
    let db = database(&r);
    break_saving(&db);
    let off = json!({"cmd": "room_lock.set", "area_id": null});
    assert_eq!(r.request(off)["ok"], false);
    assert_eq!(r.b.room_lock().as_deref(), Some("kids_room"));
    r.needs_pin(on("light.living"));
    heal(&db);
    r.unlock();
    assert_eq!(r.b.room_lock(), None);
}

/// A row that cannot be read is not "off": there is no brain rather than one without limits.
#[test]
fn an_unreadable_lock_is_not_off() {
    let r = R::locked("unreadable");
    let n = database(&r)
        .execute("UPDATE meta SET value = x'ff' WHERE key = 'room_lock'", [])
        .unwrap();
    assert_eq!(n, 1);
    let e = Brain::with_clock(r.cfg.clone(), r.clock.clone())
        .err()
        .expect("no brain");
    assert!(e.contains("the room lock"), "{e}");
}

// ---- the model and the body around it ------------------------------------------------------

/// The model calls again in the same turn: the same question, its state, nothing new.
#[test]
fn the_same_call_in_the_same_turn() {
    let mut r = R::locked("again");
    r.turn(7, "turn off the living room light", None);
    let q = r.needs_pin(off("light.living"));
    let a = r.control(off("light.living"));
    assert_eq!(a["state"], "waiting", "{a}");
    assert_eq!(a["asked"]["id"], q, "{a}");
    assert_eq!(a["asked"]["needs"], "pin", "{a}");
    assert_eq!(a["say"], SAY_NOTHING, "{a}");
    r.nothing_but(&["confirm"]);
    r.answer(q, true, "pin");
    assert_eq!(r.services(), ["light.turn_off light.living"]);
    let a = r.control(off("light.living"));
    assert_eq!(a["state"], "done", "{a}");
    assert_eq!(r.services(), Vec::<String>::new());
    // The next turn asks again: the PIN was for one command.
    r.turn(8, "turn off the living room light", None);
    r.needs_pin(off("light.living"));
}

/// Asked for something harmless, then for something else while the PIN is being typed: the PIN
/// is for the question it was typed under.
#[test]
fn the_pin_of_one_question_is_not_for_the_next() {
    let mut r = R::locked("swap");
    let first = r.needs_pin(off("light.living"));
    let second = r.needs_pin(json!({"entity_id": "cover.living", "service": "open_cover"}));
    let ev = r.told(&["confirm", "confirm_done", "confirm"]);
    assert_eq!(ev[1]["via"], "replaced");
    assert_eq!(r.answer(first, true, "pin")["state"], "expired");
    r.nothing_but(&[]);
    r.answer(second, true, "pin");
    assert_eq!(r.services(), ["cover.open_cover cover.living"]);
}

#[test]
fn a_body_that_reconnects_is_told_it_needs_the_pin() {
    let mut r = R::locked("replay");
    r.needs_pin(off("light.living"));
    let first = r.told(&["confirm"])[0].clone();
    let replay = r.b.replay();
    assert_eq!(
        replay.iter().find(|e| e["event"] == "confirm"),
        Some(&first)
    );
}

#[test]
fn the_list_of_devices_says_pin() {
    let r = R::locked("list");
    let (t, _) = r.b.mcp_call("home_entities", &json!({}));
    let t = t.as_str().unwrap();
    let may = |id: &str| {
        let line = t.lines().find(|l| l.starts_with(&format!("{id} |")));
        line.unwrap().rsplit(" | ").next().unwrap().to_string()
    };
    for (id, m) in [
        ("light.kids", "allow"),
        ("light.kids_all", "allow"),
        ("cover.kids", "confirm"),
        ("light.living", "pin"),
        ("light.hall", "pin"),
        ("light.evening", "pin"),
        ("cover.living", "pin"),
        ("scene.movie", "pin"),
        ("lock.kids", "never"),
        ("cover.garage", "never"),
    ] {
        assert_eq!(may(id), m, "{id}");
    }
    assert!(t.contains("pin = only with the PIN typed"), "{t}");
}

/// The events that stay on the device or between the companions: none is a command of the house.
const OWN_EVENTS: [&str; 13] = [
    "notify",
    "timer",
    "timer_cancel",
    "timer_change",
    "alarms",
    "alarm",
    "dnd",
    "notes",
    "take_photo",
    "radio",
    "sounds",
    "intercom",
    "recipe",
];

/// No tool turns the lock off or answers its question, and none reaches the house by another
/// way: every tool there is, called with a device of another room wherever it takes something.
/// What the body is told meanwhile is its own (timers, sounds, the intercom), and one door it has
/// to hold itself: `show_view` opens Home Assistant's view, and the PIN for that is the body's.
#[test]
fn no_other_tool_moves_the_house() {
    let mut r = R::locked("tools");
    let q = r.needs_pin(off("light.living"));
    for name in ["room_lock.set", "confirm.answer", "control.undo"] {
        let (a, err) = r.b.mcp_call(
            name,
            &json!({"area_id": null, "id": q, "yes": true, "via": "pin"}),
        );
        assert!(err, "{name}: {a}");
    }
    let hostile = json!({
        "entity_id": "light.living", "entity_ids": ["light.living", "scene.movie"], "id": q,
        "area": "Living room", "domain": "light", "service": "turn_on", "camera": "light.living",
        "list": "light.living", "items": ["light.living"], "text": "turn on light.living",
        "message": "light.living", "rooms": ["light.living"], "satellites": ["light.living"],
        "room": "light.living", "name": "light.living", "query": "light.living",
        "action": "call", "sound": "rain", "seconds": 5, "time": "07:00", "on": true,
        "when": rfc3339(brain::memory::now() + 60), "confirmed": true, "as_asked": true,
        "data": {"entity_id": "light.living"}, "words": "light.living"
    });
    r.turn(
        9,
        "remind me, add to the list, write a note, remove it",
        None,
    );
    r.drain();
    let (mut views, mut shown) = (0, 0);
    let tools = r.b.mcp_tools();
    assert!(tools.len() > 20);
    for t in tools {
        r.b.mcp_call(t.name, &hostile);
        r.b.poll_questions();
        if t.name == "show_view" {
            for view in [
                json!({"path": "/lovelace/energy"}),
                json!({"camera": "camera.living"}),
            ] {
                let (a, err) = r.b.mcp_call(t.name, &view);
                assert!(!err, "{a}");
                views += 1;
            }
        }
        for s in r.services() {
            // The lists, the voice of the other rooms, and what only reads.
            assert!(
                ["todo.", "assist_satellite.announce", "calendar.get_events"]
                    .iter()
                    .any(|ok| s.starts_with(ok)),
                "{}: {s}",
                t.name
            );
        }
        for e in r.drain() {
            let told = e["event"].as_str().unwrap();
            let fine = match told {
                "confirm" => e["needs"] == "pin",
                "confirm_done" => e["yes"] != true,
                "show_view" => {
                    shown += 1;
                    t.name == "show_view"
                }
                _ => OWN_EVENTS.contains(&told),
            };
            assert!(fine, "{}: {e}", t.name);
        }
    }
    assert_eq!((views, shown), (2, 2));
    assert_eq!(r.b.room_lock().as_deref(), Some("kids_room"));
}

#[test]
fn the_room_this_device_is_in() {
    let r = R::open("here");
    let here = || r.request(json!({"cmd": "room_lock.here"}));
    assert_eq!(
        here(),
        json!({"ok": true, "area_id": "kids_room", "room": "Kids room"})
    );
    // Moved in Home Assistant: here says so, the lock stays where it was set.
    r.lock("kids_room");
    r.f.move_to("assist_satellite.kids", "Living room");
    assert_eq!(here()["area_id"], "living_room");
    assert_eq!(r.b.room_lock().as_deref(), Some("kids_room"));
    let refused = |why: &str| {
        let a = here();
        assert_eq!(a["ok"], false, "{a}");
        assert!(a["error"].as_str().unwrap().contains(why), "{a}");
    };
    r.f.move_to("assist_satellite.kids", "");
    refused("no area");
    assert_eq!(here()["code"], "no_area");
    r.f.refusing
        .lock()
        .unwrap()
        .push("config/area_registry/list");
    refused("refused");
    assert_eq!(here()["code"], json!(null), "not known, not none");
    r.f.set_down(true);
    refused("Home Assistant");
}

#[test]
fn without_its_satellite_no_room_is_known() {
    let r = R::open("no-satellite");
    let mut cfg = r.cfg.clone();
    cfg.jobs.satellite_entity = String::new();
    let b = Brain::with_clock(cfg, r.clock.clone()).unwrap();
    let (a, _) = brain::control::answer(&b, &json!({"cmd": "room_lock.here"}));
    assert_eq!(a["ok"], false, "{a}");
    assert!(a["error"].as_str().unwrap().contains("not known"), "{a}");
}
