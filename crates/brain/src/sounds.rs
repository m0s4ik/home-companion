// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The `sounds` tool: Home Assistant's agent turns the device's background sounds (rain, a
//! fireplace, waves...) on and off, sets a sound's level or the sleep timer, or asks what is
//! on. The body has the sounds: the brain asks it with a `sounds` event (events.rs) on the
//! subscriptions that asked for those (`{"cmd":"subscribe","only":["sounds"]}`, sent only when
//! the sounds are enabled on the device) and waits for its `sounds.result` request (control.rs)
//! with the same id. The tool is listed only while such a subscription is there.
//!
//! The body's result, by action:
//!
//! | action | result |
//! |---|---|
//! | `list` | `{"sounds": [{"key", "on", "level"}], "timer_minutes": N\|null}` |
//! | `on` | `{"on": key, "already": bool}` |
//! | `off` | `{"off": key, "was_on": bool}` |
//! | `all_off` | `{"turned_off": N}` |
//! | `level` | `{"key": key, "level": N}` |
//! | `timer` | `{"timer_minutes": N}` (0: cancelled) |
//!
//! or `{"error": "unknown"|"too_many"|"nothing_on"}`. [`fact`] turns it into the sentence the
//! agent says. Everything in it comes from the body's own catalogue: nothing from outside.

use std::time::Duration;

use serde_json::{Value, json};

/// The sounds, by their keys (the body's catalogue: crates/home-companion/src/sounds).
pub const KEYS: [&str; 12] = [
    "rain",
    "fireplace",
    "storm",
    "wind",
    "waves",
    "stream",
    "birds",
    "summer-night",
    "coffee-shop",
    "train",
    "white-noise",
    "pink-noise",
];

/// The longest sleep timer (the body's `sounds::state::MAX_TIMER_MINUTES`).
pub const MAX_TIMER_MINUTES: u64 = 12 * 60;

/// How long the brain waits for the body (it answers at once from its own state).
pub const WAIT: Duration = Duration::from_secs(3);

/// What the agent asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    List,
    On(String),
    Off(String),
    AllOff,
    Level(String, u8),
    /// Minutes from now; 0 cancels.
    Timer(u32),
}

impl Action {
    /// The tool's arguments: `action`, `sound` (a key of [`KEYS`]), `level` (0-100),
    /// `minutes` (0 cancels the timer).
    pub fn parse(args: &Value) -> Result<Action, String> {
        let sound = || -> Result<String, String> {
            let s = args
                .get("sound")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_lowercase().replace([' ', '_'], "-"))
                .unwrap_or_default();
            if KEYS.contains(&s.as_str()) {
                Ok(s)
            } else {
                Err(format!("sound: one of {}", KEYS.join(", ")))
            }
        };
        let number = |k: &str| args.get(k).and_then(Value::as_f64).map(|n| n.round());
        match args.get("action").and_then(Value::as_str).unwrap_or("") {
            "list" => Ok(Action::List),
            "on" => Ok(Action::On(sound()?)),
            "off" => Ok(Action::Off(sound()?)),
            "all_off" => Ok(Action::AllOff),
            "level" => {
                let l = number("level").ok_or("level: 0 to 100")?;
                Ok(Action::Level(sound()?, l.clamp(0.0, 100.0) as u8))
            }
            "timer" => {
                let m = number("minutes").ok_or("minutes: 0 (cancel) to 720")?;
                if !(0.0..=MAX_TIMER_MINUTES as f64).contains(&m) {
                    return Err("minutes: 0 (cancel) to 720".into());
                }
                Ok(Action::Timer(m as u32))
            }
            other => Err(format!(
                "action {other:?}: list, on, off, all_off, level or timer"
            )),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Action::List => "list",
            Action::On(_) => "on",
            Action::Off(_) => "off",
            Action::AllOff => "all_off",
            Action::Level(..) => "level",
            Action::Timer(_) => "timer",
        }
    }

    /// The `sounds` event that asks the body for it.
    pub fn event(&self, id: i64) -> Value {
        let mut e = json!({"event": "sounds", "id": id, "action": self.name()});
        match self {
            Action::On(s) | Action::Off(s) => e["sound"] = json!(s),
            Action::Level(s, l) => {
                e["sound"] = json!(s);
                e["level"] = json!(l);
            }
            Action::Timer(m) => e["minutes"] = json!(m),
            Action::List | Action::AllOff => {}
        }
        e
    }
}

/// Words that name the background sounds, in English and Italian (every name the reflexes'
/// grammars give a sound, `characters/alfred/grammar/{en,it}.toml`, `[sound_names]`) and the
/// generic ones in the four languages. Matched at a word's start (see [`asked_for`]).
pub const SOUND_WORDS: &[&str] = &[
    // Generic.
    "sound",
    "noise",
    "suono",
    "suoni",
    "rumor",
    "geluid",
    "geräusch",
    // English (a trailing space: the whole word, "sea" not in "search").
    "rain",
    "fireplace",
    "storm",
    "thunder",
    "wind ",
    "winds",
    "wave",
    "ocean",
    "sea ",
    "stream ",
    "streams",
    "river",
    "bird",
    "summer night",
    "cricket",
    "coffee shop",
    "cafe",
    "train ",
    "trains",
    "white noise",
    "pink noise",
    // Italian.
    "pioggia",
    "camino",
    "temporale",
    "vento",
    "onde",
    "mare ",
    "ruscello",
    "uccell",
    "notte d'estate",
    "grilli",
    "bar ",
    "caffetteria",
    "treno",
];

/// Verbs of a request to turn something on (Italian, English, Dutch and German), at a word's
/// start; a sound turned on needs one of these or a word of [`SOUND_WORDS`].
pub const ASK_ON: &[&str] = &[
    "mett",
    "accend",
    "aggiung",
    "fai partire",
    "sentire",
    "play",
    "put on",
    "turn on",
    "switch on",
    "add ",
    "start",
    "zet",
    "speel",
    "spiel",
    "mach ",
    "anmach",
];

/// Words of the sleep timer, at a word's start (besides [`SOUND_WORDS`]).
pub const TIMER_WORDS: &[&str] = &[
    "timer", "minut", "mezz'ora", "un'ora", "hour", "sleep", "dormi", "slaap", "uur", "schlaf",
    "stunde",
];

/// The agent's call was asked for by the user's sentence `text` (the gate of [`Action`]): a
/// sound on needs a request (a verb of [`ASK_ON`]) or the sound named; a level, the sounds
/// named; the sleep timer (set or cancelled), the sounds or the timer named. Off, all off and
/// the list are never gated (they only quiet or tell). A loose gate on purpose: it stops a model
/// that acts on its own (a web page's text, a weather question), not a sentence about sounds
/// the user did not mean; the worst it lets through is a sound, never the house. Words match at
/// a word's start ("start" not in "restart", "rain" not in "training").
pub fn asked_for(action: &Action, text: &str) -> bool {
    let words: &[&[&str]] = match action {
        Action::On(_) => &[ASK_ON, SOUND_WORDS],
        Action::Level(..) => &[SOUND_WORDS],
        Action::Timer(_) => &[SOUND_WORDS, TIMER_WORDS],
        Action::Off(_) | Action::AllOff | Action::List => return true,
    };
    // The text's words, each after one space: " metti la pioggia ".
    let mut t = String::from(" ");
    for c in text.to_lowercase().chars() {
        if c.is_alphanumeric() || c == '\'' {
            t.push(c);
        } else if !t.ends_with(' ') {
            t.push(' ');
        }
    }
    t.push(' ');
    words
        .iter()
        .flat_map(|l| l.iter())
        .any(|w| t.contains(&format!(" {w}")))
}

/// The body's result as the short fact the agent says (an error: the agent says that instead).
pub fn fact(action: &Action, r: &Value) -> Result<Value, String> {
    let s = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let b = |k: &str| r.get(k).and_then(Value::as_bool) == Some(true);
    let n = |k: &str| r.get(k).and_then(Value::as_u64);
    if let Some(e) = r.get("error").and_then(Value::as_str) {
        return Err(match e {
            "unknown" => "That sound is not on this device.".into(),
            "too_many" => {
                "Four sounds at most are on at once: one must be turned off first.".into()
            }
            "nothing_on" => "No sound is on: there is nothing to time.".into(),
            other => format!(
                "The sounds did not do it ({}).",
                crate::safety::sanitize(other, 40)
            ),
        });
    }
    Ok(json!(match action {
        Action::On(_) if b("already") => format!("The {} sound is already on.", s("on")),
        Action::On(_) => format!("The {} sound is on.", s("on")),
        Action::Off(_) if b("was_on") => format!("The {} sound is off.", s("off")),
        Action::Off(_) => format!("The {} sound was not on.", s("off")),
        Action::AllOff => match n("turned_off") {
            Some(0) | None => "No sound was on.".to_string(),
            Some(_) => "The background sounds are off.".to_string(),
        },
        Action::Level(..) => format!(
            "The {} sound's level is {}%.",
            s("key"),
            n("level").unwrap_or(0)
        ),
        Action::Timer(_) => match n("timer_minutes") {
            Some(0) | None => "The sleep timer is cancelled.".to_string(),
            Some(m) => format!("The sounds turn off in {m} minutes."),
        },
        Action::List => {
            let on: Vec<String> = r
                .get("sounds")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|x| x.get("on").and_then(Value::as_bool) == Some(true))
                .filter_map(|x| {
                    let k = x.get("key").and_then(Value::as_str)?;
                    let l = x.get("level").and_then(Value::as_u64).unwrap_or(0);
                    KEYS.contains(&k).then(|| format!("{k} at {l}%"))
                })
                .collect();
            let timer = match n("timer_minutes") {
                Some(m) => format!(" They turn off in {m} minutes."),
                None => String::new(),
            };
            if on.is_empty() {
                format!("No sound is on. The sounds: {}.", KEYS.join(", "))
            } else {
                format!("On: {}.{timer}", on.join(", "))
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        let p = |v: Value| Action::parse(&v);
        assert_eq!(p(json!({"action": "list"})), Ok(Action::List));
        assert_eq!(
            p(json!({"action": "on", "sound": " Rain "})),
            Ok(Action::On("rain".into()))
        );
        assert_eq!(
            p(json!({"action": "off", "sound": "summer night"})),
            Ok(Action::Off("summer-night".into()))
        );
        assert_eq!(
            p(json!({"action": "on", "sound": "white_noise"})),
            Ok(Action::On("white-noise".into()))
        );
        assert!(p(json!({"action": "on", "sound": "pioggia"})).is_err());
        assert!(p(json!({"action": "on"})).is_err());
        assert_eq!(p(json!({"action": "all_off"})), Ok(Action::AllOff));
        assert_eq!(
            p(json!({"action": "level", "sound": "waves", "level": 140})),
            Ok(Action::Level("waves".into(), 100))
        );
        assert!(p(json!({"action": "level", "sound": "waves"})).is_err());
        assert_eq!(
            p(json!({"action": "timer", "minutes": 30})),
            Ok(Action::Timer(30))
        );
        assert_eq!(
            p(json!({"action": "timer", "minutes": 0})),
            Ok(Action::Timer(0))
        );
        assert!(p(json!({"action": "timer", "minutes": 721})).is_err());
        assert!(p(json!({"action": "timer", "minutes": -1})).is_err());
        assert!(p(json!({"action": "record"})).is_err());
    }

    #[test]
    fn events() {
        assert_eq!(
            Action::On("rain".into()).event(4),
            json!({"event": "sounds", "id": 4, "action": "on", "sound": "rain"})
        );
        assert_eq!(
            Action::Level("waves".into(), 60).event(5),
            json!({"event": "sounds", "id": 5, "action": "level", "sound": "waves", "level": 60})
        );
        assert_eq!(
            Action::Timer(30).event(6),
            json!({"event": "sounds", "id": 6, "action": "timer", "minutes": 30})
        );
        assert_eq!(
            Action::List.event(7),
            json!({"event": "sounds", "id": 7, "action": "list"})
        );
    }

    #[test]
    fn facts() {
        let on = Action::On("rain".into());
        assert_eq!(
            fact(&on, &json!({"on": "rain", "already": false})),
            Ok(json!("The rain sound is on."))
        );
        assert_eq!(
            fact(&on, &json!({"on": "rain", "already": true})),
            Ok(json!("The rain sound is already on."))
        );
        assert!(
            fact(&on, &json!({"error": "too_many"}))
                .unwrap_err()
                .contains("Four sounds")
        );
        assert_eq!(
            fact(
                &Action::Off("rain".into()),
                &json!({"off": "rain", "was_on": false})
            ),
            Ok(json!("The rain sound was not on."))
        );
        assert_eq!(
            fact(&Action::AllOff, &json!({"turned_off": 2})),
            Ok(json!("The background sounds are off."))
        );
        assert_eq!(
            fact(&Action::Timer(30), &json!({"timer_minutes": 30})),
            Ok(json!("The sounds turn off in 30 minutes."))
        );
        assert_eq!(
            fact(&Action::Timer(0), &json!({"timer_minutes": 0})),
            Ok(json!("The sleep timer is cancelled."))
        );
        assert_eq!(
            fact(
                &Action::List,
                &json!({"sounds": [{"key": "rain", "on": true, "level": 70},
                                   {"key": "waves", "on": false, "level": 60}],
                        "timer_minutes": 41})
            ),
            Ok(json!("On: rain at 70%. They turn off in 41 minutes."))
        );
        assert!(
            fact(&Action::List, &json!({"sounds": [], "timer_minutes": null}))
                .unwrap()
                .as_str()
                .unwrap()
                .starts_with("No sound is on.")
        );
    }

    #[test]
    fn turning_on_is_asked_for() {
        let on = Action::On("rain".into());
        for t in [
            "Metti la pioggia",
            "accendi il camino",
            "il camino, per favore",
            "un po' di vento",
            "ocean waves please",
            "play some rain",
            "I'd like ocean sounds",
            "un po' di rumore bianco",
            "i grilli",
            "Zet de regen aan",
        ] {
            assert!(asked_for(&on, t), "{t}");
        }
        for t in [
            "Che tempo fa domani?",
            "What's the weather tomorrow?",
            "What is my address?",
            "Restart the router",
            "How was the training?",
            "Tell me about this machine",
            "Search the web for the news",
            "Open the window",
            "Suonano alla porta?",
            "Cosa c'è in agenda oggi?",
        ] {
            assert!(!asked_for(&on, t), "{t}");
        }
    }

    /// Every name the reflexes' grammars give a sound in English and Italian counts.
    #[test]
    fn every_sound_name_counts() {
        let on = Action::On("rain".into());
        for t in [
            "the thunderstorm",
            "the river",
            "birds",
            "summer night",
            "the coffee shop",
            "the cafe",
            "the train",
            "pink noise",
            "il temporale",
            "le onde",
            "il mare",
            "il ruscello",
            "gli uccellini",
            "gli uccelli",
            "la notte d'estate",
            "il bar",
            "la caffetteria",
            "il treno",
            "il rumore rosa",
        ] {
            assert!(asked_for(&on, t), "{t}");
        }
    }

    /// A level needs the sounds named; the sleep timer, the sounds or a timer; off, all off and
    /// the list are never refused.
    #[test]
    fn level_and_timer_are_asked_for() {
        let level = Action::Level("rain".into(), 100);
        assert!(asked_for(&level, "alza la pioggia"));
        assert!(asked_for(&level, "louder rain"));
        assert!(!asked_for(&level, "alza il volume della TV"));
        assert!(!asked_for(&level, "turn it up"));
        for m in [0, 30] {
            let timer = Action::Timer(m);
            assert!(asked_for(&timer, "spegni i suoni fra mezz'ora"));
            assert!(asked_for(&timer, "turn the sounds off in an hour"));
            assert!(asked_for(&timer, "annulla il timer"));
            assert!(asked_for(&timer, "cancel the sleep timer"));
            assert!(!asked_for(&timer, "che tempo fa domani?"));
        }
        for a in [Action::Off("rain".into()), Action::AllOff, Action::List] {
            assert!(asked_for(&a, "che tempo fa domani?"), "{a:?}");
        }
    }
}
