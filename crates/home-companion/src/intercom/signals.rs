// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What goes between two devices and between the brain and the body, read and written.

use super::*;

/// The event of the signals (the brain fires it, the hub subscribes to it).
pub const EVENT: &str = "home_companion_intercom";

/// The other side: its satellites, and what its room is called.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Peer {
    pub entities: Vec<String>,
    pub name: String,
}

/// A signal received.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Signal {
    pub kind: String,
    pub call: String,
    pub from: String,
    pub from_name: String,
    pub to: Vec<String>,
    pub why: String,
    /// How long a message's voice is, its chime included (0: not said, by an older companion).
    pub length_ms: u64,
    /// A timer's length, and its name ([`super::Bells`]).
    pub seconds: u64,
    pub text: String,
}

/// An event of the hub's subscription as a signal (None: another event, or malformed).
pub fn parse_signal(msg: &Value) -> Option<Signal> {
    let ev = msg.get("event")?;
    if ev.get("event_type")?.as_str()? != EVENT {
        return None;
    }
    let d = ev.get("data")?;
    let s = |k: &str, max: usize| {
        crate::feeds::clean_text(d.get(k).and_then(Value::as_str).unwrap_or(""), max)
    };
    let sat = |e: &str| e.starts_with("assist_satellite.") && e.len() <= 255;
    let from = s("from", 255);
    let to: Vec<String> = d
        .get("to")?
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .filter(|e| sat(e))
        .take(32)
        .map(String::from)
        .collect();
    if !sat(&from) || to.is_empty() {
        return None;
    }
    let name = s("from_name", 60);
    Some(Signal {
        kind: s("kind", 20),
        call: s("call", 40),
        from_name: if name.is_empty() { from.clone() } else { name },
        from,
        to,
        why: s("why", 20),
        length_ms: d.get("length_ms").and_then(Value::as_u64).unwrap_or(0),
        seconds: d.get("seconds").and_then(Value::as_u64).unwrap_or(0),
        text: match d.get("kind").and_then(Value::as_str) {
            Some("remind") => s("text", reminders::WORDS),
            _ => s("text", bells::TEXT),
        },
    })
}

/// What the brain's `intercom` tool asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// The words just said are the message.
    Message,
    /// The message is still to be said.
    Record,
    Call,
    Reply,
    HangUp,
}

/// The brain's `intercom` event: its id, what it asks and of whom.
pub fn parse_ask(v: &Value) -> Option<(i64, Action, Peer)> {
    if v.get("event").and_then(Value::as_str) != Some("intercom") {
        return None;
    }
    let action = match v.get("action").and_then(Value::as_str)? {
        "message" => Action::Message,
        "record" => Action::Record,
        "call" => Action::Call,
        "reply" => Action::Reply,
        "hang_up" => Action::HangUp,
        _ => return None,
    };
    let entities: Vec<String> = v
        .get("to")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(String::from)
        .collect();
    if entities.is_empty() && !matches!(action, Action::Reply | Action::HangUp) {
        return None;
    }
    let name = crate::feeds::clean_text(v.get("room").and_then(Value::as_str).unwrap_or(""), 80);
    Some((v.get("id")?.as_i64()?, action, Peer { entities, name }))
}

/// The brain's `timer` event for another room (one without `to` is this device's own).
pub fn parse_far_timer(v: &Value) -> Option<Cmd> {
    if v.get("event").and_then(Value::as_str) != Some("timer") {
        return None;
    }
    let to: Vec<String> = (v.get("to")?.as_array()?.iter())
        .filter_map(Value::as_str)
        .map(String::from)
        .collect();
    Some(Cmd::Timer {
        id: v.get("id")?.as_i64()?,
        to,
        seconds: v.get("seconds")?.as_u64().filter(|s| *s > 0)?,
        name: crate::brain_link::timer_name(v.get("name").and_then(Value::as_str)),
    })
}

/// The brain's `notify` event of a reminder for another room.
pub fn parse_reminder(v: &Value) -> Option<Cmd> {
    let to = v.get("to")?.as_array()?.iter().filter_map(Value::as_str);
    Some(Cmd::Remind {
        job: v.get("id")?.as_i64()?,
        to: to.map(String::from).collect(),
        text: v.get("text")?.as_str()?.to_string(),
        due: v.get("due_at").and_then(Value::as_i64).unwrap_or(0),
    })
}

/// The answer to [`parse_far_timer`]'s: set there, or here because nobody there took it.
pub fn timer_result(id: i64, there: bool) -> Value {
    let whose = if there { "there" } else { "here" };
    json!({"cmd": "timer.result", "id": id, "result": {"set": whose}})
}

/// The brain says that the other rooms may have changed: to be asked again.
pub fn rooms_changed(v: &Value) -> bool {
    v["event"] == "intercom" && v["action"] == "rooms"
}

/// The events on Home Assistant's bus after which a room may have a satellite more or less, or
/// another name (any user may follow them).
pub const REGISTRY_EVENTS: [&str; 3] = [
    "entity_registry_updated",
    "device_registry_updated",
    "area_registry_updated",
];

/// One of [`REGISTRY_EVENTS`] that may change the rooms: a satellite added, removed or changed,
/// a device moved to another area, an area renamed or removed.
pub fn moves_rooms(msg: &Value) -> bool {
    let ev = &msg["event"];
    let d = &ev["data"];
    let changed = |k: &str| d["changes"].get(k).is_some();
    match ev["event_type"].as_str() {
        Some("entity_registry_updated") => d["entity_id"]
            .as_str()
            .is_some_and(|e| e.starts_with("assist_satellite.")),
        Some("device_registry_updated") => changed("area_id") || changed("name_by_user"),
        Some("area_registry_updated") => d["action"] == "update" || d["action"] == "remove",
        _ => false,
    }
}

/// The answer to the brain's `intercom` event.
pub fn result_request(id: i64, r: Result<String, &'static str>) -> Value {
    let result = match r {
        Ok(to) => json!({ "to": to }),
        Err(e) => json!({ "error": e }),
    };
    json!({"cmd": "intercom.result", "id": id, "result": result})
}
