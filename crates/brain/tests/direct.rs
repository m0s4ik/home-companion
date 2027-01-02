// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The commands the brain carries out without waiting for the model (agent/direct.rs): only the
//! sure ones, once, and the model's own call for the same finds them done.

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use brain::agent::Brain;
use common::*;
use serde_json::{Value, json};

struct H {
    b: Arc<Brain>,
    f: Fake,
    id: u64,
    seen: usize,
    dir: PathBuf,
}

impl H {
    /// The study with two lights, and what else there is; Home Assistant has read the tools.
    fn new(name: &str) -> H {
        H::with(name, |_| {})
    }

    fn with(name: &str, change: impl Fn(&mut Fake)) -> H {
        let mut f = Fake {
            exposed: exposed(&[
                ("light.desk", "Lampada scrivania", ""),
                ("light.study", "Luce prova", ""),
                ("light.kitchen", "Luce lavello", ""),
                ("switch.porch", "Luce portico", ""),
                ("switch.star", "Stella", ""),
                ("scene.star", "Stella", ""),
                ("cover.study", "Tapparella", "shutter"),
                ("light.twin_1", "Faretto", ""),
                ("light.twin_2", "Faretto", ""),
            ]),
            areas: vec![
                ("light.desk", "Studio"),
                ("light.study", "Studio"),
                ("cover.study", "Studio"),
                ("light.kitchen", "Cucina"),
                ("light.twin_1", "Cucina"),
                ("light.twin_2", "Soffitta"),
                ("assist_satellite.here", "Studio"),
            ],
            states: vec![("assist_satellite.here", "Alfred")],
            ..Fake::default()
        };
        change(&mut f);
        let (mut cfg, dir) = setup(&format!("direct-{name}"), &fake_ha(f.clone()));
        cfg.language = "it".into();
        cfg.jobs.satellite_entity = "assist_satellite.here".into();
        let b = Arc::new(Brain::new(cfg).unwrap());
        b.tools_listed();
        H {
            b,
            f,
            id: 0,
            seen: 0,
            dir,
        }
    }

    /// The sentence arrives, and the brain does what it can by itself.
    fn hears(&mut self, text: &str) -> Vec<String> {
        self.hears_on(text, false)
    }

    fn hears_on(&mut self, text: &str, follows: bool) -> Vec<String> {
        self.id += 10;
        self.b.turn_on(self.id, text, None, follows);
        self.b.do_directly(self.id);
        self.done()
    }

    fn model(&self, args: Value) -> Value {
        self.b.mcp_call("home_control", &args).0
    }

    /// The devices' services since the last look.
    fn done(&mut self) -> Vec<String> {
        let all: Vec<String> = services(&self.f);
        let new = all[self.seen..]
            .iter()
            .filter(|s| !s.starts_with("scene.create"));
        let mut new: Vec<String> = new.cloned().collect();
        self.seen = all.len();
        new.sort();
        new
    }
}

impl Drop for H {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_sure_command_is_done_at_once() {
    let mut h = H::new("sure");
    for (text, done) in [
        ("Accendi la luce prova.", vec!["light.turn_on light.study"]),
        (
            "Per favore, spegni la lampada scrivania",
            vec!["light.turn_off light.desk"],
        ),
        (
            "Accendi la luce portico",
            vec!["switch.turn_on switch.porch"],
        ),
        (
            "Spegni la luce",
            vec!["light.turn_off light.desk", "light.turn_off light.study"],
        ),
        (
            "Accendi le luci in cucina",
            vec!["light.turn_on light.kitchen", "light.turn_on light.twin_1"],
        ),
    ] {
        assert_eq!(h.hears(text), done, "{text}");
        h.b.turn_end(h.id, "Fatto.");
    }
}

#[test]
fn a_doubt_is_the_models() {
    let mut h = H::new("doubt");
    for text in [
        "Accendi il faretto",
        "Accendi stella",
        "Accendi la cucina",
        "Accendi la luce in cantina",
        "Accendi la luce di là",
        "Accendi tutte le luci",
        "Accendi la luce di casa",
        "Accendi la luce prova al 50%",
        "Accendi la luce prova alle otto",
        "Accendi la luce prova e la lampada scrivania",
        "Accendi la luce tranne la lampada scrivania",
        "Accendi la luce prova?",
        "Non accendere la luce prova",
        "Accendi la tapparella",
        "Chiudi la tapparella",
        "Accendi la luce alle otto",
        "Spegni la luce tra dieci minuti",
        "Spegni la luce dopo cena",
        "Accendi la luce domani",
        "Accendi la luce ogni sera",
        "Accendi la luce al 50%",
        "Accendi la luce un po'",
        "Accendi le luci in cucina alle otto",
        "Spegni la luce e accendi la lampada scrivania",
        "Turn off the light in ten minutes",
        "Turn on the light at eight",
        "Accendi la luce per",
        "Grazie",
    ] {
        assert!(h.hears(text).is_empty(), "{text}");
        h.b.turn_end(h.id, "");
    }
    // It goes on from what was said before.
    assert!(h.hears_on("Accendi la luce", true).is_empty());
}

#[test]
fn the_models_call_finds_it_done() {
    let mut h = H::new("once");
    assert_eq!(h.hears("Accendi la luce prova").len(), 1);
    for service in ["turn_on", "toggle"] {
        let r = h.model(
            json!({"service": service, "entity_id": "light.study", "place_words": "la luce prova"}),
        );
        assert_eq!(r["done"], json!(["Luce prova"]), "{r}");
        assert_eq!(r["failed"], json!([]), "{r}");
        assert!(h.done().is_empty());
    }
    // More than was done is still to do.
    h.model(json!({"service": "turn_on", "entity_id": "light.study", "data": {"brightness_pct": 50}, "place_words": "la luce prova"}));
    assert_eq!(h.done(), ["light.turn_on light.study"]);
    h.b.turn_end(h.id, "Fatto.");
    // The next turn is another command.
    h.id += 1;
    h.b.turn_on(h.id, "Spegni la luce prova", None, false);
    h.model(
        json!({"service": "turn_off", "entity_id": "light.study", "place_words": "la luce prova"}),
    );
    assert_eq!(h.done(), ["light.turn_off light.study"]);
    // The model was faster: not again.
    h.b.do_directly(h.id);
    assert!(h.done().is_empty());
}

/// "Turn on the light, prova": one light has that name, and the room "Prova" has two.
#[test]
fn the_model_adds_nothing_of_its_own() {
    let mut h = H::with("more", |f| {
        for (_, room) in f.areas.iter_mut().filter(|(_, room)| *room == "Studio") {
            *room = "Stanza di prova";
        }
    });
    assert_eq!(
        h.hears("Accendi la luce, prova."),
        ["light.turn_on light.study"]
    );
    for args in [
        json!({"service": "turn_on", "domain": "light", "area": "Stanza di prova", "place_words": "prova"}),
        json!({"service": "turn_on", "domain": "light", "place_words": "la luce, prova"}),
    ] {
        let r = h.model(args);
        assert_eq!(r["done"], json!(["Luce prova"]), "{r}");
        assert!(h.done().is_empty());
    }
}

#[test]
fn only_with_the_tools_a_turn_open_and_no_memory_of_it() {
    let mut h = H::new("when");
    h.b.turn_on(1, "Accendi la luce prova", None, false);
    h.b.turn_end(1, "");
    h.b.do_directly(1);
    h.b.turn_on(2, "Accendi la luce prova", Some(7), false);
    h.b.do_directly(2);
    assert!(h.done().is_empty());

    // "When I say the test light I mean the desk lamp."
    h.b.add_fact("Per luce prova intende la lampada della scrivania");
    assert!(h.hears("Accendi la luce prova").is_empty());
    assert_eq!(
        h.hears("Accendi la lampada scrivania").len(),
        0,
        "in it too"
    );
    assert_eq!(h.hears("Accendi la luce portico").len(), 1);
    // The memory off: what it knows has no say.
    h.b.set_memory(false);
    assert_eq!(h.hears("Accendi la luce prova").len(), 1);
    h.b.set_memory(true);

    let (mut cfg, dir) = setup("direct-no-tools", &fake_ha(h.f.clone()));
    cfg.jobs.satellite_entity = "assist_satellite.here".into();
    let b = Brain::new(cfg).unwrap();
    b.turn_on(1, "Accendi la luce prova", None, false);
    b.do_directly(1);
    assert!(h.done().is_empty(), "nobody read the tools");
    b.turn_end(1, "");

    // Home Assistant read them before this brain was installed: its agent's first call says so.
    let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "list_jobs", "arguments": {}}});
    brain::mcp::answer(&b, &call).unwrap();
    b.turn_on(2, "Accendi la luce prova", None, false);
    b.do_directly(2);
    assert_eq!(h.done().len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// An assistant of the user's answers: the command is its own to do, or not.
#[test]
fn nothing_without_the_model_when_another_assistant_answers() {
    let mut h = H::new("other");
    let token = |own: Option<bool>| {
        let mut r = json!({"cmd": "ha.token", "token": "t", "expires_at": u32::MAX});
        if let Some(own) = own {
            r["own_agent"] = json!(own);
        }
        r
    };
    let says = |h: &H, own| {
        let (a, _) = brain::control::answer(&h.b, &token(own));
        assert_eq!(a["ok"], true, "{a}");
    };
    says(&h, Some(false));
    assert!(h.hears("Accendi la luce prova").is_empty());
    // Not said: as it was.
    says(&h, None);
    assert!(h.hears("Accendi la luce prova").is_empty());
    says(&h, Some(true));
    assert_eq!(h.hears("Accendi la luce prova").len(), 1);
}

#[test]
fn what_needs_a_yes_or_the_pin_is_the_models() {
    let mut h = H::new("gates");
    assert_eq!(h.hears("Accendi la luce lavello").len(), 1);
    h.b.turn_end(h.id, "");
    let (a, _) =
        brain::control::answer(&h.b, &json!({"cmd": "room_lock.set", "area_id": "studio"}));
    assert_eq!(a["ok"], true, "{a}");
    assert!(h.hears("Accendi la luce lavello").is_empty());
}

/// Over the socket, as the body does: the answer first, then the event.
#[test]
fn the_body_hears_of_it() {
    let h = H::new("socket");
    let mut screen = Screen::connect(&h.b, &h.dir);
    let mut s = std::os::unix::net::UnixStream::connect(h.dir.join("c.sock")).unwrap();
    use std::io::Write;
    writeln!(
        s,
        r#"{{"cmd":"turn","id":1,"text":"Accendi la luce prova","answers":null,"follows":false}}"#
    )
    .unwrap();
    let e = screen.event("changed");
    assert_eq!(
        (&e["entity_id"], &e["undo"]),
        (&json!("light.study"), &json!(true))
    );
    // It was the whole sentence: the model's answer is not worth waiting for.
    assert_eq!(screen.event("sentence_done")["id"], 1);
}

/// Of two lights one did not answer: the model says what happened, so nobody goes home before it.
#[test]
fn done_by_half_is_not_all_done() {
    let h = H::new("half");
    h.f.failing.lock().unwrap().push("light.desk".into());
    let mut screen = Screen::connect(&h.b, &h.dir);
    h.b.turn_on(1, "Accendi la luce", None, false);
    h.b.do_directly(1);
    h.b.turn_end(1, "");
    h.f.failing.lock().unwrap().clear();
    h.b.turn_on(2, "Accendi la luce prova", None, false);
    h.b.do_directly(2);
    assert_eq!(screen.event("sentence_done")["id"], 2, "not of the first");
}
