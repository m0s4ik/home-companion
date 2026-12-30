// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What the devices tell each other, as an event on Home Assistant's bus: read and written.
//!
//! No name, room, address or audio in it: a word was heard, this clearly. Only an administrator
//! of Home Assistant may fire or follow these events; what comes is checked all the same.

use serde_json::{Value, json};

use super::measure::SCORE_MAX;

pub const EVENT: &str = "home_companion_wake";

/// It changes only with the rule of who wins: a device with another one is not counted. A new
/// field does not change it (what is not known is ignored).
pub const VERSION: u64 = 1;

/// [`Msg::flags`] of a `here`: this device does not take part (the setting is off).
pub const NOT_TAKING_PART: u8 = 16;
/// [`Msg::flags`] of a `here`: its microphone is off.
pub const MIC_OFF: u8 = 32;

/// The most a device may add to its score, in tenths of a dB ([`super::BONUS`]).
const BONUS_MAX: i64 = 60;
const WORD_MAX: usize = 64;
/// A message is about a wake word just heard.
const AGE_MAX_MS: u64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// I exist.
    Here,
    /// I heard it.
    Claim,
    /// I answer.
    Won,
    /// My claim is withdrawn.
    Out,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Here => "here",
            Kind::Claim => "claim",
            Kind::Won => "won",
            Kind::Out => "out",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Msg {
    pub kind: Kind,
    /// The sender: made up at every start, it only tells the devices apart.
    pub from: u64,
    /// The sender's own count of its detections.
    pub round: u16,
    /// The wake word's model: only those that listen for the same word compete.
    pub word: String,
    /// Tenths of a dB ([`super::measure::Score::db10`]).
    pub score: i16,
    pub bonus: i16,
    /// How long after the sender's detection it left (for the journal: no two clocks are
    /// compared).
    pub age_ms: u32,
    /// Of [`super::measure`], and for a `here` the ones above.
    pub flags: u8,
}

impl Msg {
    /// The event's data.
    pub fn to_json(&self) -> Value {
        json!({
            "v": VERSION, "kind": self.kind.name(), "from": format!("{:016x}", self.from),
            "round": format!("{:04x}", self.round), "word": self.word, "score": self.score,
            "bonus": self.bonus, "age_ms": self.age_ms, "flags": self.flags,
        })
    }

    /// The event's data read; None: of another version, or not as [`Msg::to_json`] writes it.
    pub fn from_json(d: &Value) -> Option<Msg> {
        if d.get("v")?.as_u64()? != VERSION {
            return None;
        }
        let s = |k: &str| d.get(k).and_then(Value::as_str);
        let hex = |k: &str, len: usize| {
            s(k).filter(|t| t.len() == len && t.bytes().all(|b| b.is_ascii_hexdigit()))
                .and_then(|t| u64::from_str_radix(t, 16).ok())
        };
        let within = |k: &str, max: i64| {
            d.get(k)
                .and_then(Value::as_i64)
                .filter(|n| (0..=max).contains(n))
        };
        let word = s("word")?;
        if word.is_empty() || word.len() > WORD_MAX || word.chars().any(char::is_control) {
            return None;
        }
        Some(Msg {
            kind: match s("kind")? {
                "here" => Kind::Here,
                "claim" => Kind::Claim,
                "won" => Kind::Won,
                "out" => Kind::Out,
                _ => return None,
            },
            from: hex("from", 16)?,
            round: hex("round", 4)? as u16,
            word: word.to_string(),
            score: within("score", SCORE_MAX as i64)? as i16,
            bonus: within("bonus", BONUS_MAX)? as i16,
            age_ms: within("age_ms", AGE_MAX_MS as i64)? as u32,
            flags: within("flags", u8::MAX as i64)? as u8,
        })
    }
}

/// An `event` message of the subscription as a message of a device (None: another event, another
/// version, or malformed).
pub fn parse(msg: &Value) -> Option<Msg> {
    let ev = msg.get("event")?;
    if ev.get("event_type")?.as_str()? != EVENT {
        return None;
    }
    Msg::from_json(ev.get("data")?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claim() -> Msg {
        Msg {
            kind: Kind::Claim,
            from: 0x9f3c_61d2_0b7a_44e1,
            round: 0x5d01,
            word: "okay_alfred".into(),
            score: 312,
            bonus: 0,
            age_ms: 4,
            flags: 0,
        }
    }

    fn event(data: Value) -> Value {
        json!({"id": 3, "type": "event", "event": {"event_type": EVENT, "data": data}})
    }

    #[test]
    fn what_is_written_is_read() {
        assert_eq!(
            claim().to_json(),
            json!({"v": 1, "kind": "claim", "from": "9f3c61d20b7a44e1", "round": "5d01",
                "word": "okay_alfred", "score": 312, "bonus": 0, "age_ms": 4, "flags": 0})
        );
        for kind in [Kind::Here, Kind::Claim, Kind::Won, Kind::Out] {
            let m = Msg {
                kind,
                from: 1,
                round: 2,
                ..claim()
            };
            assert_eq!(parse(&event(m.to_json())), Some(m));
        }
    }

    #[test]
    fn a_field_more_is_ignored_and_another_version_is_not_read() {
        let mut d = claim().to_json();
        d["later"] = json!({"a": 1});
        assert_eq!(parse(&event(d.clone())), Some(claim()));
        d["v"] = json!(2);
        assert_eq!(parse(&event(d)), None);
        let mut other = event(claim().to_json());
        other["event"]["event_type"] = json!("home_companion_intercom");
        assert_eq!(parse(&other), None);
        assert_eq!(parse(&json!({"type": "result"})), None);
    }

    #[test]
    fn a_field_missing_or_out_of_bounds_is_refused() {
        let good = claim().to_json();
        for k in good.as_object().unwrap().keys() {
            let mut d = good.clone();
            d.as_object_mut().unwrap().remove(k);
            assert_eq!(parse(&event(d)), None, "without {k}");
        }
        for (k, v) in [
            ("kind", json!("mine")),
            ("from", json!("9f3c")),
            ("from", json!("+f3c61d20b7a44e1")),
            ("from", json!(12)),
            ("round", json!("5d011")),
            ("word", json!("")),
            ("word", json!("a\nb")),
            ("word", json!("x".repeat(65))),
            ("score", json!(-1)),
            ("score", json!(601)),
            ("score", json!(31.2)),
            ("score", json!("312")),
            ("bonus", json!(61)),
            ("age_ms", json!(60_001)),
            ("flags", json!(256)),
        ] {
            let mut d = good.clone();
            d[k] = v.clone();
            assert_eq!(parse(&event(d)), None, "{k} = {v}");
        }
    }
}
