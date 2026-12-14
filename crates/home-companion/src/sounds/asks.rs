// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The brain's sounds tool on the body's side: the brain sends a `sounds` event (one on or off,
//! all off, a level, the sleep timer, what is on) on a subscription of its own
//! (`{"cmd":"subscribe","only":["sounds"]}`, crates/brain/src/control.rs), made only when the
//! sounds are enabled; the body answers with `sounds.result` (the shapes:
//! crates/brain/src/sounds.rs). The answer is read from the sounds' state before the command,
//! which goes to the core like the screen's: a command the sounds would refuse (a fifth sound,
//! a timer with nothing on, an unknown key) is not sent, its error is the answer.

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};

use super::{Command, MAX_ON, Sounds, Status, state::MAX_TIMER_MINUTES};

/// What the brain asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    List,
    On(String),
    Off(String),
    AllOff,
    Level(String, u8),
    /// Minutes from now; 0 cancels.
    Timer(u32),
}

/// A `sounds` event: its id and what it asks (None: not one, or malformed).
pub fn parse(v: &Value) -> Option<(i64, Ask)> {
    if v.get("event").and_then(Value::as_str) != Some("sounds") {
        return None;
    }
    let id = v.get("id").and_then(Value::as_i64)?;
    let sound = || {
        v.get("sound")
            .and_then(Value::as_str)
            .map(|s| s.chars().take(40).collect::<String>())
    };
    let ask = match v.get("action").and_then(Value::as_str)? {
        "list" => Ask::List,
        "on" => Ask::On(sound()?),
        "off" => Ask::Off(sound()?),
        "all_off" => Ask::AllOff,
        "level" => Ask::Level(sound()?, v.get("level")?.as_u64()?.min(100) as u8),
        "timer" => Ask::Timer(v.get("minutes")?.as_u64()?.min(MAX_TIMER_MINUTES as u64) as u32),
        _ => return None,
    };
    Some((id, ask))
}

/// The answer to the brain.
pub fn result_request(id: i64, result: Value) -> Value {
    json!({"cmd": "sounds.result", "id": id, "result": result})
}

/// What the sounds have now (`list`).
pub fn list_result(st: &Status) -> Value {
    let sounds: Vec<Value> = st
        .sounds
        .iter()
        .map(|s| json!({"key": s.key, "on": s.on, "level": s.level}))
        .collect();
    let timer = st.timer.map(|t| t.as_secs().div_ceil(60));
    json!({"sounds": sounds, "timer_minutes": timer})
}

/// What to do for `ask` against the state `st`: the command for the sounds (None: nothing to
/// send) and the result for the brain. Pure.
pub fn plan(ask: &Ask, st: &Status) -> (Option<Command>, Value) {
    let is_on = |k: &str| st.sounds.iter().find(|s| s.key == k).map(|s| s.on);
    let unknown = || (None, json!({"error": "unknown"}));
    match ask {
        Ask::List => (None, list_result(st)),
        Ask::On(k) => match is_on(k) {
            None => unknown(),
            Some(true) => (None, json!({"on": k, "already": true})),
            Some(false) if st.on >= MAX_ON => (None, json!({"error": "too_many"})),
            Some(false) => (
                Some(Command::On(k.clone())),
                json!({"on": k, "already": false}),
            ),
        },
        Ask::Off(k) => match is_on(k) {
            None => unknown(),
            Some(on) => (
                on.then(|| Command::Off(k.clone())),
                json!({"off": k, "was_on": on}),
            ),
        },
        Ask::AllOff => (
            (st.on > 0).then_some(Command::AllOff),
            json!({"turned_off": st.on}),
        ),
        Ask::Level(k, l) => match is_on(k) {
            None => unknown(),
            Some(_) => (
                Some(Command::Level {
                    key: k.clone(),
                    level: *l,
                }),
                json!({"key": k, "level": l}),
            ),
        },
        Ask::Timer(0) => (Some(Command::Timer(None)), json!({"timer_minutes": 0})),
        Ask::Timer(_) if st.on == 0 => (None, json!({"error": "nothing_on"})),
        Ask::Timer(m) => (Some(Command::Timer(Some(*m))), json!({"timer_minutes": m})),
    }
}

/// The body's sounds subscription to the brain, on a thread of its own: every `sounds` event
/// is answered at once with `sounds.result`; `act` hands a command to the core.
pub fn start(sounds: Sounds, act: impl Fn(Command) + Send + Sync + 'static, path: PathBuf) {
    let p = path.clone();
    crate::brain_link::subscribe_only(path, &["sounds"], move |v| {
        let Some((id, ask)) = parse(&v) else { return };
        log::info!(event = "sounds_ask", id = id; "sounds: the brain asks {ask:?}");
        let (cmd, r) = plan(&ask, &sounds.status());
        if let Some(c) = cmd {
            act(c);
        }
        log::info!(event = "sounds_ask_done", id = id; "sounds: answered {r}");
        // The answer on a short thread: the subscription keeps reading.
        let p = p.clone();
        let _ = std::thread::Builder::new()
            .name("sounds-ask".into())
            .spawn(move || {
                let req = result_request(id, r);
                if crate::brain_link::request_within(&p, &req, Duration::from_secs(2)).is_none() {
                    log::info!(event = "sounds_ask_done", id = id; "sounds: the brain did not take the answer");
                }
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sounds::SoundStatus;

    fn status(on: &[&str], timer: Option<u64>) -> Status {
        Status {
            sounds: ["rain", "fireplace", "waves", "wind", "train"]
                .iter()
                .map(|k| SoundStatus {
                    key: k.to_string(),
                    on: on.contains(k),
                    level: 60,
                })
                .collect(),
            on: on.len(),
            timer: timer.map(Duration::from_secs),
            timer_minutes: timer.map(|t| t.div_ceil(60) as u32),
        }
    }

    #[test]
    fn the_brain_s_asks() {
        let none = status(&[], None);
        assert_eq!(
            plan(&Ask::On("rain".into()), &none),
            (
                Some(Command::On("rain".into())),
                json!({"on": "rain", "already": false})
            )
        );
        assert_eq!(
            plan(&Ask::On("rain".into()), &status(&["rain"], None)),
            (None, json!({"on": "rain", "already": true}))
        );
        let four = status(&["rain", "fireplace", "waves", "wind"], None);
        assert_eq!(
            plan(&Ask::On("train".into()), &four),
            (None, json!({"error": "too_many"}))
        );
        assert_eq!(
            plan(&Ask::On("storm".into()), &none),
            (None, json!({"error": "unknown"}))
        );
        assert_eq!(
            plan(&Ask::Off("rain".into()), &none),
            (None, json!({"off": "rain", "was_on": false}))
        );
        assert_eq!(
            plan(&Ask::AllOff, &four),
            (Some(Command::AllOff), json!({"turned_off": 4}))
        );
        assert_eq!(
            plan(&Ask::Level("waves".into(), 30), &none).0,
            Some(Command::Level {
                key: "waves".into(),
                level: 30
            })
        );
        assert_eq!(
            plan(&Ask::Timer(30), &none),
            (None, json!({"error": "nothing_on"}))
        );
        assert_eq!(
            plan(&Ask::Timer(30), &four),
            (Some(Command::Timer(Some(30))), json!({"timer_minutes": 30}))
        );
        assert_eq!(
            plan(&Ask::Timer(0), &none),
            (Some(Command::Timer(None)), json!({"timer_minutes": 0}))
        );
        let l = plan(&Ask::List, &status(&["rain"], Some(41 * 60 + 5))).1;
        assert_eq!(l["timer_minutes"], 42);
        assert_eq!(
            l["sounds"][0],
            json!({"key": "rain", "on": true, "level": 60})
        );
        assert_eq!(l["sounds"].as_array().unwrap().len(), 5);
    }

    /// The brain's contract: its `sounds` events parse, its `sounds.result` lines are what
    /// this side writes.
    #[test]
    fn the_contract_s_events_and_requests() {
        let events: Vec<(i64, Ask)> = include_str!("../../../brain/contract/events.jsonl")
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(|v| v["event"] == "sounds")
            .map(|v| parse(&v).unwrap_or_else(|| panic!("{v}")))
            .collect();
        assert_eq!(
            events,
            [
                (11, Ask::On("rain".into())),
                (12, Ask::Timer(30)),
                (13, Ask::List)
            ]
        );
        let reqs: Vec<Value> = include_str!("../../../brain/contract/requests.jsonl")
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(|v| v["cmd"] == "sounds.result")
            .collect();
        assert_eq!(
            reqs[0],
            result_request(11, plan(&Ask::On("rain".into()), &status(&[], None)).1)
        );
        let mut one = status(&["rain"], None);
        one.sounds.truncate(1);
        one.sounds[0].level = 70;
        assert_eq!(reqs[1], result_request(13, list_result(&one)));
        assert!(parse(&json!({"event": "sounds", "id": 1, "action": "on"})).is_none());
        assert!(parse(&json!({"event": "radio", "id": 1, "action": "stop"})).is_none());
    }
}
