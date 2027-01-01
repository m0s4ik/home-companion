// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The memory's switch (`memory` of `ha.token`): off, nothing is kept or recalled and what is
//! known stays; the reminders, the timers, the lists and the house do not notice.

mod common;

use std::sync::Arc;

use brain::agent::Brain;
use brain::control::answer;
use common::*;
use serde_json::{Value, json};

const MEMORY_TOOLS: [&str; 4] = ["remember", "recall", "forget", "forget_all"];

/// The body's `ha.token`, with the switch or (a body from before) without.
fn handover(b: &Brain, memory: Option<bool>) {
    let mut req = json!({"cmd": "ha.token", "token": "t", "expires_at": u32::MAX});
    if let Some(on) = memory {
        req["memory"] = json!(on);
    }
    let (r, _) = answer(b, &req);
    assert_eq!(r["ok"], true, "{r}");
}

fn specs(b: &Brain) -> Vec<(String, Value)> {
    b.mcp_tools()
        .iter()
        .map(|t| (t.name.to_string(), json!([t.description, t.parameters])))
        .collect()
}

#[test]
fn the_memory_tools_go_and_the_others_stay_as_they_are() {
    let (cfg, dir) = setup("memory-tools", &fake_ha(Fake::default()));
    let b = Brain::new(cfg).unwrap();
    let (on, hash) = (specs(&b), b.status()["tools_hash"].clone());
    assert_eq!(b.status()["memory"], true);
    handover(&b, Some(false));
    assert_eq!(b.status()["memory"], false);
    let off = specs(&b);
    let left: Vec<_> = (on.iter())
        .filter(|(n, _)| !MEMORY_TOOLS.contains(&n.as_str()))
        .cloned()
        .collect();
    assert_eq!(off, left);
    assert_eq!(off.len() + MEMORY_TOOLS.len(), on.len());
    for name in ["schedule", "timer", "list_add", "home_control", "note_add"] {
        assert!(off.iter().any(|(n, _)| n == name), "{name}");
    }
    // Another hash: the body has Home Assistant read the tools again.
    assert_ne!(b.status()["tools_hash"], hash);
    // Home Assistant may still have the old list.
    for name in MEMORY_TOOLS {
        let args = json!({"text": "Il gatto si chiama Neve", "query": "gatto", "confirmed": true});
        let (r, err) = tool(&b, name, args);
        assert!(err && r["error"].as_str().unwrap().contains("off"), "{r}");
    }
    handover(&b, Some(true));
    assert_eq!(specs(&b), on);
    assert_eq!(b.status()["tools_hash"], hash);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn nothing_is_kept_and_nothing_is_lost() {
    let f = Fake::default();
    let (mut cfg, dir) = setup("memory-off", &fake_ha(f.clone()));
    cfg.memory.session_gap_minutes = 0;
    let b = Brain::new(cfg.clone()).unwrap();
    b.add_fact("Il gatto si chiama Neve");
    let before = b.memory_context();
    assert_eq!(before["text"], "- Il gatto si chiama Neve");
    handover(&b, Some(false));
    // What the agent reads says only that, and is new: the body writes it in Home Assistant.
    let off = b.memory_context();
    let says = off["text"].as_str().unwrap();
    assert!(says.starts_with("Memory is switched off"), "{says}");
    assert!(!says.contains("Neve"));
    assert_eq!((&off["shown"], &off["active"]), (&json!(0), &json!(0)));
    assert_ne!(off["rev"], before["rev"]);
    // Said again at every token: nothing changes.
    handover(&b, Some(false));
    handover(&b, None);
    assert_eq!(b.memory_context(), off);
    // A conversation: answered, not kept; no model is asked at its end.
    b.turn(1, "ricordati che la caldaia è in cantina", None);
    b.turn_end(1, "Non posso.");
    b.close_sessions();
    // The night's hours, one by one: no tidy-up.
    let now = brain::memory::now();
    for h in 0..24 {
        b.tick(now + h * 3600);
    }
    assert_eq!(b.consolidate().skipped, "memory off");
    assert!(f.asked.lock().unwrap().is_empty());
    assert_eq!(b.status()["tidy"], Value::Null);
    // The facts are there; a brain that starts has the memory off before the body says it.
    assert_eq!(b.status()["facts"], 1);
    drop(b);
    let b = Brain::new(cfg).unwrap();
    assert!(!b.memory_on());
    assert_eq!(b.memory_context()["text"], off["text"]);
    // On again: as before, and the conversation is nowhere.
    handover(&b, Some(true));
    let back = b.memory_context();
    assert_eq!(back["text"], before["text"]);
    assert_ne!(back["rev"], off["rev"]);
    b.close_sessions();
    assert!(f.asked.lock().unwrap().is_empty());
    let (r, _) = tool(&b, "recall", json!({"query": "caldaia cantina"}));
    assert_eq!(r, json!({"facts": [], "conversations": []}));
    let _ = std::fs::remove_dir_all(dir);
}

/// What was said before the switch is not learned when the memory comes back on, days later.
#[test]
fn a_conversation_from_before_is_not_learned_later() {
    let f = Fake::default();
    f.ai.lock().unwrap().push(
        r#"{"summary": "La caldaia.", "ops": [{"op": "add", "text": "La caldaia di casa è in cantina",
            "kind": "house", "quote": "la caldaia è in cantina", "importance": 6}]}"#
            .into(),
    );
    let (mut cfg, dir) = setup("memory-before", &fake_ha(f.clone()));
    cfg.memory.session_gap_minutes = 0;
    let b = Brain::new(cfg).unwrap();
    b.turn(1, "la caldaia è in cantina, ricordatelo", None);
    b.turn_end(1, "Va bene.");
    handover(&b, Some(false));
    b.close_sessions();
    assert!(f.asked.lock().unwrap().is_empty());
    handover(&b, Some(true));
    b.close_sessions();
    assert!(f.asked.lock().unwrap().is_empty());
    assert!(b.facts("caldaia").is_empty());
    // From here on it learns as always.
    b.turn(2, "la caldaia è in cantina, ricordatelo", None);
    b.turn_end(2, "Va bene.");
    b.close_sessions();
    assert_eq!(b.facts("caldaia").len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn reminders_timers_and_lists_work_as_before() {
    let f = Fake {
        states: vec![("todo.shopping", "Shopping")],
        ..Fake::default()
    };
    let (cfg, dir) = setup("memory-rest", &fake_ha(f.clone()));
    let b = Arc::new(Brain::new(cfg).unwrap());
    let mut screen = Screen::connect(&b, &dir);
    handover(&b, Some(false));
    b.turn(1, "ricordami tra un'ora di chiamare Luca", None);
    let when = rfc3339(brain::memory::now() + 3600);
    let (r, err) = tool(
        &b,
        "schedule",
        json!({"when": when, "text": "chiamare Luca"}),
    );
    assert!(!err, "{r}");
    assert_eq!(b.jobs_list().as_array().unwrap().len(), 1);
    let (r, err) = tool(&b, "timer", json!({"seconds": 60}));
    assert!(!err, "{r}");
    assert_eq!(screen.event("timer")["seconds"], 60);
    b.turn(2, "aggiungi il latte alla spesa", None);
    let (r, err) = tool(&b, "list_add", json!({"items": ["latte"]}));
    assert!(!err, "{r}");
    assert!(f.todo.lock().unwrap().iter().any(|i| i.1 == "latte"));
    let _ = std::fs::remove_dir_all(dir);
}
