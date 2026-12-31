// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The `timer_change` tool: Home Assistant's agent gives a timer more time or less, pauses it or
//! lets it go on. The timers are the body's: the brain asks it with an event of the same name
//! (events.rs), on the subscriptions that asked for it, and waits for its `alarms.result` request
//! (control.rs) with the same id. The tool is listed only while such a subscription is there.
//!
//! The body's result: `{"name", "left_s", "paused"}`, or `{"error": "no_timer"}`. [`fact`] turns
//! it into the sentence the agent says.

use std::time::Duration;

use serde_json::{Value, json};

/// How long the brain waits for the body (it answers at once from its own state).
pub const WAIT: Duration = Duration::from_secs(3);

/// The most a timer can be made longer or shorter by at once: as the longest one.
const MAX_SECONDS: i64 = 86_400;

/// What the agent asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// `change`: one of [`CHANGES`]; `seconds` with the first two. No name: the one that rings
    /// first.
    Timer {
        change: &'static str,
        seconds: Option<i64>,
        name: Option<String>,
    },
}

pub const CHANGES: [&str; 4] = ["add", "take", "pause", "resume"];

impl Action {
    /// The `timer_change` tool's arguments.
    pub fn timer(args: &Value) -> Result<Action, String> {
        let s = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").trim();
        let change = (CHANGES.into_iter().find(|c| *c == s("action")))
            .ok_or("action: add, take, pause or resume")?;
        let seconds = match change {
            "add" | "take" => Some(
                (args.get("seconds").and_then(Value::as_i64))
                    .filter(|n| (1..=MAX_SECONDS).contains(n))
                    .ok_or("seconds: 1 to 86400")?,
            ),
            _ => None,
        };
        let name = s("name").chars().take(40).collect::<String>();
        Ok(Action::Timer {
            change,
            seconds,
            name: (!name.is_empty()).then_some(name),
        })
    }

    /// The event that asks the body.
    pub fn event(&self, id: i64) -> Value {
        match self {
            Action::Timer {
                change,
                seconds,
                name,
            } => {
                let mut e = json!({"event": "timer_change", "id": id, "action": change});
                if let Some(s) = seconds {
                    e["seconds"] = json!(s);
                }
                if let Some(n) = name {
                    e["name"] = json!(n);
                }
                e
            }
        }
    }
}

/// "1 h 5 min", "40 s".
fn length(seconds: i64) -> String {
    let parts = [
        (seconds / 3600, "h"),
        (seconds / 60 % 60, "min"),
        (seconds % 60, "s"),
    ];
    let said: Vec<String> = (parts.iter())
        .filter(|(n, _)| *n > 0)
        .map(|(n, u)| format!("{n} {u}"))
        .collect();
    if said.is_empty() {
        "0 s".into()
    } else {
        said.join(" ")
    }
}

/// The body's result as the fact the agent says.
pub fn fact(r: &Value) -> Result<Value, String> {
    let s = |k: &str| crate::safety::sanitize(r.get(k).and_then(Value::as_str).unwrap_or(""), 40);
    if let Some(e) = r.get("error").and_then(Value::as_str) {
        return Err(match e {
            "no_timer" => "There is no such timer: nothing was changed.".into(),
            other => format!(
                "The device did not do it ({}).",
                crate::safety::sanitize(other, 40)
            ),
        });
    }
    let left = length(r.get("left_s").and_then(Value::as_i64).unwrap_or(0));
    Ok(json!(match r.get("paused").and_then(Value::as_bool) {
        Some(true) => format!("Timer {:?}: paused, {left} left.", s("name")),
        _ => format!("Timer {:?}: running, {left} left.", s("name")),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_timer_change_needs() {
        let ask = |v: Value| Action::timer(&v).map(|a| a.event(7));
        assert_eq!(
            ask(json!({"action": "add", "seconds": 300, "name": " Pasta "})),
            Ok(
                json!({"event": "timer_change", "id": 7, "action": "add", "seconds": 300, "name": "Pasta"})
            )
        );
        assert_eq!(
            ask(json!({"action": "pause", "seconds": 300, "name": ""})),
            Ok(json!({"event": "timer_change", "id": 7, "action": "pause"}))
        );
        for bad in [
            json!({}),
            json!({"action": "stop"}),
            json!({"action": "add"}),
            json!({"action": "take", "seconds": 0}),
            json!({"action": "take", "seconds": -60}),
        ] {
            assert!(ask(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_body_s_answers() {
        assert_eq!(
            fact(&json!({"name": "Pasta", "left_s": 3905, "paused": false})),
            Ok(json!("Timer \"Pasta\": running, 1 h 5 min 5 s left."))
        );
        assert_eq!(
            fact(&json!({"name": "Timer", "left_s": 60, "paused": true})),
            Ok(json!("Timer \"Timer\": paused, 1 min left."))
        );
        assert!(fact(&json!({"error": "no_timer"})).is_err());
    }
}
