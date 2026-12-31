// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The brain's `timer_change` tool on the body's side: its events come on a subscription of their
//! own (crates/brain/src/control.rs) and go to the core, which has the timers, does what they say
//! (core/by_voice.rs, as for the reflexes) and answers with `alarms.result` (the shapes:
//! crates/brain/src/alarms.rs).

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::timers::Change;

/// What the brain asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// The timer of this name (None: the one that rings first).
    Timer(Change, Option<String>),
}

/// An event with its id and what it asks (None: not one, or malformed).
pub fn parse(v: &Value) -> Option<(i64, Ask)> {
    let s = |k: &str| v.get(k).and_then(Value::as_str);
    let id = v.get("id").and_then(Value::as_i64)?;
    let ask = match (s("event")?, s("action")?) {
        ("timer_change", action) => {
            let seconds = || (v.get("seconds")?.as_u64()).filter(|n| (1..=86_400).contains(n));
            let change = match action {
                "add" => Change::Add(seconds()?),
                "take" => Change::Take(seconds()?),
                "pause" => Change::Pause,
                "resume" => Change::Resume,
                _ => return None,
            };
            Ask::Timer(change, s("name").map(|n| n.chars().take(40).collect()))
        }
        _ => return None,
    };
    Some((id, ask))
}

/// The answer to the brain.
pub fn result_request(id: i64, result: Value) -> Value {
    json!({"cmd": "alarms.result", "id": id, "result": result})
}

/// The subscription, on a thread of its own: `ask` hands each question to the core.
pub fn start(ask: impl Fn(i64, Ask) + Send + Sync + 'static, path: PathBuf) {
    crate::brain_link::subscribe_only(path, &["timer_change"], move |v| match parse(&v) {
        Some((id, a)) => {
            log::info!(event = "alarms_ask", id = id; "timers: the brain asks {a:?}");
            ask(id, a);
        }
        None => log::warn!("timers: not understood from the brain: {v}"),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contract(text: &str, of: impl Fn(&Value) -> bool) -> Vec<Value> {
        (text.lines())
            .filter_map(|l| serde_json::from_str(l).ok())
            .filter(of)
            .collect()
    }

    /// The brain's examples (crates/brain/contract).
    #[test]
    fn the_brain_s_asks() {
        let events = contract(include_str!("../../brain/contract/events.jsonl"), |v| {
            v["event"] == "timer_change"
        });
        let got: Vec<_> = events.iter().map(|v| parse(v).unwrap()).collect();
        assert_eq!(
            got,
            [
                (14, Ask::Timer(Change::Add(300), Some("Pasta".into()))),
                (15, Ask::Timer(Change::Pause, None)),
            ]
        );
        for bad in [
            json!({"event": "timer_change", "action": "pause"}),
            json!({"event": "timer_change", "id": 1, "action": "add"}),
            json!({"event": "timer_change", "id": 1, "action": "take", "seconds": -5}),
            json!({"event": "timer_change", "id": 1, "action": "melt"}),
            json!({"event": "timer", "id": 1, "action": "pause"}),
        ] {
            assert_eq!(parse(&bad), None, "{bad}");
        }
        let results = contract(include_str!("../../brain/contract/requests.jsonl"), |v| {
            v["cmd"] == "alarms.result"
        });
        assert_eq!(
            results[0],
            result_request(14, json!({"name": "Pasta", "left_s": 480, "paused": false}))
        );
    }
}
