// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The `timer_change` and `alarms` tools: Home Assistant's agent gives a timer more time or less,
//! pauses it or lets it go on; it reads the alarms, cancels one, skips the next one, has what rang
//! ring again. Timers and alarms are the body's: the brain asks it with an event of the tool's name
//! (events.rs), on the subscriptions that asked for it, and waits for its `alarms.result` request
//! (control.rs) with the same id. A tool is listed only while such a subscription is there.
//!
//! The body's result, by action (an alarm: `{"time": "07:00", "days": bits, "next": "2027-01-15"}`,
//! with `skips` (a date) or, one that rang and rings again, only `time` and `rings_again`: a time):
//!
//! | action | result |
//! |---|---|
//! | of `timer_change` | `{"name", "left_s", "paused"}` |
//! | `list` | `{"alarms": [...]}` |
//! | `cancel`, `skip_next` | `{"done": "gone"\|"skipped"\|"already_skipped"\|"stopped"\|"not_again", "time", "date"}` (`date` with the first three) |
//! | `skip_tomorrow` | as `skip_next`; more than one: `{"all": [those]}` |
//! | `set_radio` (the `alarm` tool, with the radio) | `{"set": "07:00", "station": name or null}` (null: none to play, the bell) |
//! | `stop` | `{"done": "stopped", "time"}` |
//! | `snooze` | `{"snoozed_minutes": N}` |
//!
//! or `{"error": "no_timer"|"no_alarm"|"no_clock"|"nothing_rang"}`, `no_alarm` with the `alarms`
//! there are. [`fact`] turns it into the sentence the agent says.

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
    List,
    /// A new alarm (hour, minute, days) that wakes with the radio.
    SetRadio(u8, u8, u8),
    /// The alarm at this time.
    Cancel(u8, u8),
    SkipNext,
    /// All of tomorrow's.
    SkipTomorrow,
    /// What was ringing when the user began to talk stays stopped.
    Stop,
    /// The same rings again; None: after the minutes chosen on the device.
    Snooze(Option<i64>),
}

/// The `alarms` tool's actions.
pub const ACTIONS: [&str; 6] = [
    "list",
    "cancel",
    "skip_next",
    "skip_tomorrow",
    "stop",
    "snooze",
];

/// The longest snooze, in minutes.
pub const MAX_SNOOZE: i64 = 180;

/// What a sentence that asks to cancel or skip an alarm is about, in the four languages: a model
/// must not take away an alarm nobody spoke of.
pub const ASK_ALARM: &[&str] = &[
    "svegl", "dorm", "alarm", "wak", "sleep", "wek", "slap", "slaap", "weck", "schlaf",
];

/// The same for one that says they are awake.
pub const ASK_STOP: &[&str] = &[
    "svegl", "alarm", "wak", "wek", "weck", "alz", "piedi", " up", "stop", "basta", "ferm",
    "spegn", "opgest", "wakker", "aufgest", "wach",
];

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

    /// The `alarms` tool's arguments.
    pub fn alarms(args: &Value) -> Result<Action, String> {
        let s = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").trim();
        Ok(match s("action") {
            "list" => Action::List,
            "cancel" => {
                let (h, m) = (s("time").split_once(':'))
                    .and_then(|(h, m)| Some((h.parse::<u8>().ok()?, m.parse::<u8>().ok()?)))
                    .filter(|(h, m)| *h < 24 && *m < 60)
                    .ok_or("cancel needs the alarm's time: HH:MM, 24 hours")?;
                Action::Cancel(h, m)
            }
            "skip_next" => Action::SkipNext,
            "skip_tomorrow" => Action::SkipTomorrow,
            "stop" => Action::Stop,
            "snooze" => match args.get("minutes").filter(|m| !m.is_null()) {
                None => Action::Snooze(None),
                Some(m) => Action::Snooze(Some(
                    (m.as_i64())
                        .filter(|m| (1..=MAX_SNOOZE).contains(m))
                        .ok_or("minutes: 1 to 180")?,
                )),
            },
            _ => {
                return Err("action: list, cancel, skip_next, skip_tomorrow, stop or snooze".into());
            }
        })
    }

    /// An alarm will not ring because of it: only if the user's sentence has one of these words.
    pub fn needs(&self) -> Option<&'static [&'static str]> {
        match self {
            Action::Cancel(..) | Action::SkipNext | Action::SkipTomorrow => Some(ASK_ALARM),
            Action::Stop => Some(ASK_STOP),
            _ => None,
        }
    }

    /// The event that asks the body.
    pub fn event(&self, id: i64) -> Value {
        let alarms = |action: &str| json!({"event": "alarms", "id": id, "action": action});
        match self {
            Action::List => alarms("list"),
            Action::Cancel(h, m) => {
                let mut e = alarms("cancel");
                e["time"] = json!(format!("{h:02}:{m:02}"));
                e
            }
            Action::SetRadio(h, m, days) => {
                let mut e = alarms("set_radio");
                e["time"] = json!(format!("{h:02}:{m:02}"));
                e["days"] = json!(days);
                e
            }
            Action::SkipNext => alarms("skip_next"),
            Action::SkipTomorrow => alarms("skip_tomorrow"),
            Action::Stop => alarms("stop"),
            Action::Snooze(minutes) => {
                let mut e = alarms("snooze");
                if let Some(m) = minutes {
                    e["minutes"] = json!(m);
                }
                e
            }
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

/// "Monday, Friday"; "" for one that rings once.
fn days(bits: u64) -> String {
    const NAMES: [&str; 7] = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    match bits & 127 {
        0 => String::new(),
        127 => "every day".into(),
        0b001_1111 => "Monday to Friday".into(),
        d => (NAMES.iter().enumerate())
            .filter(|(i, _)| d & (1 << i) != 0)
            .map(|(_, n)| *n)
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// "07:00 every day, next on 2027-01-15; 09:30 once, on 2027-01-16".
fn alarms(r: &Value) -> Option<String> {
    let all: Vec<String> = (r.get("alarms")?.as_array()?.iter().take(20))
        .map(|a| {
            let s = |k: &str| {
                let v = a.get(k).and_then(Value::as_str).unwrap_or("");
                crate::safety::sanitize(v, 40)
            };
            let with = match a.get("station") {
                Some(_) => format!(" with the radio ({})", s("station")),
                None => String::new(),
            };
            if a.get("rings_again").is_some() {
                return format!("{} snoozed, rings again at {}", s("time"), s("rings_again"));
            }
            let days = days(a.get("days").and_then(Value::as_u64).unwrap_or(0));
            if days.is_empty() {
                return format!("{} once, on {}{with}", s("time"), s("next"));
            }
            let skips = match a.get("skips") {
                Some(_) => format!(", skipped on {}", s("skips")),
                None => String::new(),
            };
            format!("{} {days}{skips}, next on {}{with}", s("time"), s("next"))
        })
        .collect();
    (!all.is_empty()).then(|| all.join("; "))
}

/// The body's result as the fact the agent says.
pub fn fact(r: &Value) -> Result<Value, String> {
    let s = |k: &str| crate::safety::sanitize(r.get(k).and_then(Value::as_str).unwrap_or(""), 40);
    if let Some(e) = r.get("error").and_then(Value::as_str) {
        return Err(match e {
            "no_timer" => "There is no such timer: nothing was changed.".into(),
            "no_alarm" => match alarms(r) {
                Some(all) => {
                    format!("There is no such alarm: nothing was changed. Those on: {all}.")
                }
                None => "No alarm is on: nothing was changed.".into(),
            },
            "no_clock" => {
                "The device does not know the time for sure yet: no alarm was skipped.".into()
            }
            "nothing_rang" => {
                "Nothing was ringing when the user began to talk: there is nothing to stop or snooze. A snoozed alarm is removed with cancel and its time."
                    .into()
            }
            other => format!(
                "The device did not do it ({}).",
                crate::safety::sanitize(other, 40)
            ),
        });
    }
    if let Some(all) = r.get("all").and_then(Value::as_array) {
        let facts: Result<Vec<String>, String> = (all.iter().take(20))
            .map(|one| fact(one).map(|f| f.as_str().unwrap_or("").to_string()))
            .collect();
        return Ok(json!(facts?.join(" ")));
    }
    if r.get("alarms").is_some() {
        return Ok(json!(match alarms(r) {
            Some(all) => format!("Alarms on: {all}."),
            None => "No alarm is on.".into(),
        }));
    }
    if r.get("set").is_some() {
        let time = s("set");
        return Ok(json!(match r.get("station").and_then(Value::as_str) {
            Some(_) => format!("The {time} alarm is set and wakes with {}.", s("station")),
            None => format!(
                "The {time} alarm is set, but with the bell: the device has no radio station to play. Say so."
            ),
        }));
    }
    if let Some(m) = r.get("snoozed_minutes").and_then(Value::as_i64) {
        return Ok(json!(format!("It rings again in {m} minutes.")));
    }
    if let Some(done) = r.get("done").and_then(Value::as_str) {
        let (time, date) = (s("time"), s("date"));
        return Ok(json!(match done {
            "gone" => format!("The {time} alarm of {date} is cancelled."),
            "skipped" => format!(
                "The {time} alarm repeats: it does not ring on {date}, only that once, and rings again the times after."
            ),
            "already_skipped" => format!(
                "Nothing was changed: the {time} alarm was already not to ring on {date}. It rings the times after; to turn it off for good, its switch is on the device's screen."
            ),
            "stopped" =>
                format!("The {time} alarm that was ringing is stopped; nothing else was changed."),
            _ => format!("The snoozed {time} alarm does not ring again."),
        }));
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
    fn what_the_alarms_need() {
        let ask = |v: Value| Action::alarms(&v).map(|a| a.event(7));
        assert_eq!(
            ask(json!({"action": "cancel", "time": "7:05"})),
            Ok(json!({"event": "alarms", "id": 7, "action": "cancel", "time": "07:05"}))
        );
        assert_eq!(
            ask(json!({"action": "snooze", "minutes": null})),
            Ok(json!({"event": "alarms", "id": 7, "action": "snooze"}))
        );
        // Taken only from somebody who speaks of it: television does not.
        let stop = Action::alarms(&json!({"action": "stop"})).unwrap();
        assert_eq!(
            stop.event(7),
            json!({"event": "alarms", "id": 7, "action": "stop"})
        );
        let said = |t: &str| stop.needs().unwrap().iter().any(|w| t.contains(w));
        assert!(said("sono sveglio") && said("i'm up") && said("spegni la sveglia"));
        assert!(!said("domani è prevista pioggia"));
        for bad in [
            json!({}),
            json!({"action": "off"}),
            // Which one? Not any.
            json!({"action": "cancel"}),
            json!({"action": "cancel", "time": "24:00"}),
            json!({"action": "snooze", "minutes": 0}),
            json!({"action": "snooze", "minutes": 600}),
        ] {
            assert!(ask(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_alarm_with_the_radio() {
        let e = Action::SetRadio(7, 5, 31).event(9);
        let sent =
            json!({"event": "alarms", "id": 9, "action": "set_radio", "time": "07:05", "days": 31});
        assert_eq!(e, sent);
        let said = |station: Value| fact(&json!({"set": "07:05", "station": station})).unwrap();
        assert_eq!(
            said(json!("Example FM")),
            "The 07:05 alarm is set and wakes with Example FM."
        );
        assert!(
            said(Value::Null)
                .as_str()
                .unwrap()
                .contains("with the bell")
        );
        let one = json!({"alarms": [{"time": "07:05", "days": 0, "next": "2027-01-15", "station": "Example FM"}]});
        assert_eq!(
            fact(&one),
            Ok(json!(
                "Alarms on: 07:05 once, on 2027-01-15 with the radio (Example FM)."
            ))
        );
    }

    #[test]
    fn the_alarms_in_words() {
        let all = json!([
            {"time": "07:00", "rings_again": "07:10"},
            {"time": "07:00", "days": 31, "next": "2027-01-15", "skips": "2027-01-14"},
            {"time": "09:30", "days": 0, "next": "2027-01-16"},
            {"time": "10:00", "days": 65, "next": "2027-01-17"},
        ]);
        let words = "07:00 snoozed, rings again at 07:10; 07:00 Monday to Friday, skipped on \
                     2027-01-14, next on 2027-01-15; 09:30 once, on 2027-01-16; 10:00 Monday, \
                     Sunday, next on 2027-01-17";
        assert_eq!(
            fact(&json!({"alarms": all})),
            Ok(json!(format!("Alarms on: {words}.")))
        );
        assert_eq!(fact(&json!({"alarms": []})), Ok(json!("No alarm is on.")));
        let none = fact(&json!({"error": "no_alarm", "alarms": all})).unwrap_err();
        assert!(none.contains("There is no such alarm") && none.contains(words));
        for e in ["no_alarm", "no_clock", "nothing_rang", "other"] {
            assert!(fact(&json!({"error": e})).is_err());
        }
        assert_eq!(
            fact(&json!({"snoozed_minutes": 20})),
            Ok(json!("It rings again in 20 minutes."))
        );
        let done = |d: &str| {
            let r = fact(&json!({"done": d, "time": "07:00", "date": "2027-01-15"}));
            r.unwrap().as_str().unwrap().to_string()
        };
        assert!(done("gone").contains("cancelled"));
        assert!(done("skipped").contains("only that once"));
        assert!(done("already_skipped").starts_with("Nothing was changed"));
        let two = json!({"all": [
            {"done": "gone", "time": "07:00", "date": "2027-01-15"},
            {"done": "skipped", "time": "08:00", "date": "2027-01-15"},
        ]});
        let two = fact(&two).unwrap();
        assert!(
            ["07:00", "08:00"]
                .iter()
                .all(|t| two.as_str().unwrap().contains(t))
        );
        assert!(done("stopped").contains("is stopped"));
        assert!(done("not_again").contains("does not ring again"));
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
