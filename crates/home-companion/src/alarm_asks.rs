// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The brain's `timer_change` and `alarms` tools on the body's side, and its words for "good morning": their events come on a subscription of their
//! own (crates/brain/src/control.rs) and go to the core, which has the timers and the alarms, does what they say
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
    /// A new one on these days that wakes with the radio.
    SetRadio(u8, u8, u8),
    /// The alarms that are on.
    List,
    /// The one at this time is not to ring its next time.
    Cancel(u8, u8),
    /// The next one.
    SkipNext,
    /// All of tomorrow's.
    SkipTomorrow,
    /// Not a question: the day in words, asked with `briefing.now` (core/morning.rs).
    Briefing(String),
    /// What was ringing stays stopped: they are awake.
    Stop,
    /// What was ringing rings again: after so many minutes, or as many as usual.
    Snooze(Option<u32>),
}

/// An event with its id and what it asks (None: not one, or malformed).
pub fn parse(v: &Value) -> Option<(i64, Ask)> {
    let s = |k: &str| v.get(k).and_then(Value::as_str);
    let id = v.get("id").and_then(Value::as_i64)?;
    if s("event")? == "briefing" {
        return Some((id, Ask::Briefing(s("text")?.into())));
    }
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
        ("alarms", "list") => Ask::List,
        ("alarms", action @ ("cancel" | "set_radio")) => {
            let (h, m) = s("time")?.split_once(':')?;
            let (h, m) = (h.parse().ok()?, m.parse().ok()?);
            let days = v.get("days").and_then(Value::as_u64).unwrap_or(0) as u8;
            let ask = match action {
                "cancel" => Ask::Cancel(h, m),
                _ => Ask::SetRadio(h, m, days & crate::alarms::EVERY_DAY),
            };
            (h < 24 && m < 60).then_some(ask)?
        }
        ("alarms", "skip_next") => Ask::SkipNext,
        ("alarms", "skip_tomorrow") => Ask::SkipTomorrow,
        ("alarms", "stop") => Ask::Stop,
        ("alarms", "snooze") => Ask::Snooze(match v.get("minutes") {
            None => None,
            Some(m) => Some(m.as_u64().filter(|m| (1..=180).contains(m))? as u32),
        }),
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
    crate::brain_link::subscribe_only(path, &["timer_change", "alarms", "briefing"], move |v| {
        match parse(&v) {
            Some((id, a)) => {
                log::info!(event = "alarms_ask", id = id; "timers: the brain asks {a:?}");
                ask(id, a);
            }
            None => log::warn!("timers: not understood from the brain: {v}"),
        }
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
            ["timer_change", "alarms", "briefing"]
                .iter()
                .any(|e| v["event"] == *e)
        });
        let got: Vec<_> = events.iter().map(|v| parse(v).unwrap()).collect();
        assert_eq!(
            got,
            [
                (14, Ask::Timer(Change::Add(300), Some("Pasta".into()))),
                (15, Ask::Timer(Change::Pause, None)),
                (16, Ask::List),
                (17, Ask::Cancel(7, 0)),
                (18, Ask::SkipNext),
                (19, Ask::Snooze(Some(20))),
                (20, Ask::Snooze(None)),
                (22, Ask::SetRadio(7, 0, 31)),
                (
                    23,
                    Ask::Briefing("Sunny, up to 24 degrees. The dentist at 15:00.".into())
                ),
                (24, Ask::Stop),
                (25, Ask::SkipTomorrow),
            ]
        );
        for bad in [
            json!({"event": "timer_change", "action": "pause"}),
            json!({"event": "timer_change", "id": 1, "action": "add"}),
            json!({"event": "timer_change", "id": 1, "action": "take", "seconds": -5}),
            json!({"event": "timer_change", "id": 1, "action": "melt"}),
            json!({"event": "timer", "id": 1, "action": "pause"}),
            json!({"event": "alarms", "id": 1, "action": "cancel"}),
            json!({"event": "alarms", "id": 1, "action": "cancel", "time": "25:00"}),
            json!({"event": "alarms", "id": 1, "action": "snooze", "minutes": 0}),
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
