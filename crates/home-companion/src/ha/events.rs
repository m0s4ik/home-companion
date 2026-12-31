// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Cards sent from Home Assistant: an automation or a script fires an event on Home Assistant's
//! bus (the built-in `event` action, nothing to install), the body is subscribed to it
//! (`subscribe_events`, one per event type) and shows a card on the home screen.
//!
//! ```yaml
//! action: event
//! event: home_companion_card
//! event_data:
//!   id: washing          # optional: a card with the same id replaces the old one
//!   title: Laundry       # optional
//!   text: The washing machine is done
//!   icon: mdi:washing-machine   # optional
//!   seconds: 600         # optional: the card goes away by itself
//!   device: Alfred       # optional: only the device with this name (default: every device)
//!   pose: working        # optional: a pose of the character (downloaded, or its own by state) while the card shows
//!   camera: camera.front_door   # optional: its picture on the card, a touch shows it larger
//!   quiet: true          # optional: no sound and no waking the screen (an update of a card already shown)
//!   sound: doorbell      # optional: default, doorbell or none
//!   urgent: true         # optional: it sounds and wakes the screen at night and with do not disturb too
//!   buttons:             # optional, with an `id`: up to three, in place of the OK
//!     - {id: later, label: In an hour}
//! ```
//!
//! A touch on a button fires `home_companion_card_action` ([`card_action_data`]) and, once Home
//! Assistant has it, takes the card away. The body calls nothing by itself: what a button does is the
//! automation's.
//!
//! `home_companion_card_dismiss` with `id` takes a card away.
//!
//! `home_companion_screen` with `state: "off"` puts the screen to sleep, `state: "on"` wakes it
//! (e.g. from a presence sensor); `device` works as for cards.
//!
//! The body fires events too: `home_companion_conversation`, when a conversation starts and ends
//! (see [`conversation_data`]), `home_companion_alarm`, when an alarm rings, is snoozed, stopped,
//! skipped or missed ([`alarm_data`]), and `home_companion_next_alarm`, when the next one to ring is
//! another ([`next_alarm_data`]).

use std::time::Duration;

use serde_json::Value;

/// The event types the body subscribes to.
pub const CARD_EVENT: &str = "home_companion_card";
pub const DISMISS_EVENT: &str = "home_companion_card_dismiss";
/// The event type the body fires when the user taps OK on one of Home Assistant's cards.
pub const CARD_OK_EVENT: &str = "home_companion_card_ok";
/// The event type the body fires when the user touches a button of a card.
pub const CARD_ACTION_EVENT: &str = "home_companion_card_action";
/// The card waits this long for Home Assistant to say that it has the event, and says that it has not.
pub const CARD_ACTION_WAIT: Duration = Duration::from_secs(5);
/// Later than this the event is not sent: less than the wait, so none goes after the card has said no.
pub const CARD_ACTION_FRESH: Duration = Duration::from_secs(4);
pub const SCREEN_EVENT: &str = "home_companion_screen";
/// The event type the body fires when a conversation starts and ends.
pub const CONVERSATION_EVENT: &str = "home_companion_conversation";
/// What became of an alarm, and the next one to ring.
pub const ALARM_EVENT: &str = "home_companion_alarm";
pub const NEXT_ALARM_EVENT: &str = "home_companion_next_alarm";
/// `ringing`, `snoozed`, `stopped` and `skipped` are for now: later than this Home Assistant is not
/// told (a light that comes on two hours after the alarm is worse than none).
pub const ALARM_FRESH: Duration = Duration::from_secs(120);

/// A card from Home Assistant.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HaCard {
    pub id: Option<String>,
    pub title: Option<String>,
    pub text: String,
    /// An `mdi:` name; unknown icons fall back to the generic message icon.
    pub icon: Option<String>,
    /// The card goes away by itself after this many seconds (None: until touched).
    pub seconds: Option<u64>,
    /// A pose of the character shown instead of its home pose while the card shows: a
    /// downloaded one (Settings → Advanced → Poses) or one of its own by state name (`working`); only
    /// lowercase letters, digits, `-` and `_`.
    pub pose: Option<String>,
    /// A camera of Home Assistant whose picture the card shows ([`super::still`]).
    pub camera: Option<String>,
    /// No sound and no waking the screen: for a card sent again and again with fresh values (a
    /// temperature every minute) under the same `id`. The card shows and replaces as any other.
    pub quiet: bool,
    pub sound: CardSound,
    /// It sounds and wakes the screen also at night and with do not disturb.
    pub urgent: bool,
    /// In place of the OK; only on a card with an `id`.
    pub buttons: Vec<CardButton>,
}

/// The sound of a card.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum CardSound {
    /// The reminder's, or an urgent card's own.
    #[default]
    Default,
    Doorbell,
    None,
}

/// A button of a card: what Home Assistant is told, and what is written on it.
#[derive(Debug, Clone, PartialEq)]
pub struct CardButton {
    pub id: String,
    pub label: String,
}

/// Why Home Assistant does not have an event.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NotFired {
    /// It is away, or did not answer in time.
    Away,
    /// It fires events for administrators only.
    Refused,
}

/// What an event asks.
#[derive(Debug, Clone, PartialEq)]
pub enum CardEvent {
    Show(HaCard),
    Dismiss(String),
}

impl CardEvent {
    /// Whether it calls for attention when it changes what is shown: a card, unless `quiet`.
    pub fn chimes(&self) -> bool {
        matches!(self, CardEvent::Show(c) if !c.quiet)
    }
}

/// The card longest and widest the screen takes: longer texts are cut.
const MAX_TEXT: usize = 280;
const MAX_TITLE: usize = 60;
/// A pose's name: maybe a file name, so short and plain.
const MAX_POSE: usize = 40;
const MAX_BUTTONS: usize = 3;
const MAX_LABEL: usize = 16;

/// A pose's name, safe as a file name: lowercase letters, digits, `-` and `_` only.
fn pose_name(s: &str) -> Option<String> {
    (s.len() <= MAX_POSE
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_'))
    .then(|| s.to_string())
}

/// Plain words on one line, `max` letters at most: the marks of a text made for elsewhere (an AI's
/// Markdown) would be read as they are.
fn clipped(s: &str, max: usize) -> String {
    let marks = |c: char| matches!(c, '*' | '#' | '_' | '`');
    let bare = s.replace(marks, "");
    let s = bare.split_whitespace().collect::<Vec<_>>().join(" ");
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", s[..i].trim_end()),
        None => s,
    }
}

/// [`clipped`], if there is any word in it.
fn words(s: &str, max: usize) -> Option<String> {
    Some(clipped(s, max)).filter(|s| !s.is_empty())
}

/// The buttons of a card's data: those that are not well made, and those after the third, are left out.
fn buttons(data: &Value) -> Vec<CardButton> {
    let one = |b: &Value| {
        let s = |k: &str| {
            let v = b.get(k)?.as_str()?.trim();
            (!v.is_empty()).then_some(v)
        };
        Some(CardButton {
            id: pose_name(s("id")?)?,
            label: words(s("label")?, MAX_LABEL)?,
        })
    };
    let all = data.get("buttons").and_then(Value::as_array);
    (all.into_iter().flatten())
        .filter_map(one)
        .take(MAX_BUTTONS)
        .collect()
}

/// One `event` message of a `subscribe_events` subscription (`{"type":"event","event":{
/// "event_type":…,"data":{…}}}`), for the device called `device` (the character's name).
/// None: not a card event, for another device, or without text.
pub fn parse(msg: &Value, device: &str) -> Option<CardEvent> {
    let ev = msg.get("event")?;
    let data = ev.get("data")?;
    let s = |k: &str| {
        data.get(k)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
    };
    let flag = |k: &str| data.get(k).and_then(Value::as_bool).unwrap_or(false);
    if let Some(d) = s("device")
        && !d.eq_ignore_ascii_case(device)
    {
        return None;
    }
    match ev.get("event_type")?.as_str()? {
        CARD_EVENT => Some(CardEvent::Show(HaCard {
            id: s("id").map(String::from),
            title: s("title").and_then(|t| words(t, MAX_TITLE)),
            text: words(s("text")?, MAX_TEXT)?,
            icon: s("icon")
                .filter(|i| i.starts_with("mdi:"))
                .map(String::from),
            seconds: data
                .get("seconds")
                .and_then(Value::as_u64)
                .filter(|n| *n > 0),
            pose: s("pose").and_then(pose_name),
            camera: s("camera")
                .filter(|c| super::still::is_camera(c))
                .map(String::from),
            quiet: flag("quiet"),
            sound: match s("sound") {
                Some("doorbell") => CardSound::Doorbell,
                Some("none") => CardSound::None,
                _ => CardSound::Default,
            },
            urgent: flag("urgent"),
            buttons: match s("id") {
                Some(_) => buttons(data),
                None => Vec::new(),
            },
        })),
        DISMISS_EVENT => Some(CardEvent::Dismiss(s("id")?.to_string())),
        _ => None,
    }
}

/// A `home_companion_screen` event for this device: `Some(true)` wake, `Some(false)` sleep.
/// None: another event, another device, or a `state` that is not "on" or "off".
pub fn parse_screen(msg: &Value, device: &str) -> Option<bool> {
    let ev = msg.get("event")?;
    if ev.get("event_type")?.as_str()? != SCREEN_EVENT {
        return None;
    }
    let data = ev.get("data")?;
    let s = |k: &str| data.get(k).and_then(Value::as_str).map(str::trim);
    if let Some(d) = s("device").filter(|d| !d.is_empty())
        && !d.eq_ignore_ascii_case(device)
    {
        return None;
    }
    match s("state")?.to_ascii_lowercase().as_str() {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

/// The data of `home_companion_card_ok` (the hub adds `device`): the `id` the card was sent with.
pub fn card_ok_data(id: &str) -> Value {
    serde_json::json!({ "id": id })
}

/// The data of `home_companion_card_action` (the hub adds `device`): the card's `id` and its button's.
pub fn card_action_data(id: &str, action: &str) -> Value {
    serde_json::json!({ "id": id, "action": action })
}

/// Who dealt with a conversation, from its outcome: "reflex" (the body itself), "home_assistant"
/// (speech went there or an answer came back) or "none" (stopped, nothing said, or refused:
/// "voice_off", only an adult asked for).
pub fn handled_by(outcome: &str, audio_seconds_sent: f64, answer: &str) -> &'static str {
    if outcome == "reflex" {
        "reflex"
    } else if outcome == "voice_off" || outcome == "elsewhere" {
        "none"
    } else if audio_seconds_sent > 0.0 || !answer.is_empty() {
        "home_assistant"
    } else {
        "none"
    }
}

/// The data of `home_companion_conversation` (the hub adds `device`): `state` is "started" or
/// "ended", `trigger` what started it ("wake", "talk" = a touch, "follow_up"), `handled_by` only
/// on "ended".
pub fn conversation_data(state: &str, trigger: &str, handled_by: Option<&str>) -> Value {
    let mut d = serde_json::json!({"state": state, "trigger": trigger});
    if let Some(h) = handled_by {
        d["handled_by"] = h.into();
    }
    d
}

/// What ended an alarm, or put it off.
pub mod by {
    /// Stop or Snooze on the screen.
    pub const TOUCH: &str = "touch";
    /// Something said after the wake word.
    pub const VOICE: &str = "voice";
    pub const STOP_WORD: &str = "stop_word";
    /// The wake word, and then nothing he understood: it rings again.
    pub const NOT_UNDERSTOOD: &str = "not_understood";
}

/// What became of an alarm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AlarmFact {
    /// It rings, with a station or with the bell.
    Ringing {
        radio: bool,
    },
    /// It rings again at `until` (seconds since the epoch).
    Snoozed {
        by: &'static str,
        until: i64,
    },
    Stopped {
        by: &'static str,
    },
    /// The one time it was not to ring has passed.
    Skipped,
    /// Its time passed with the device off or asleep; or (`rang`) it rang to its end.
    Missed {
        rang: bool,
    },
}

/// The data of `home_companion_alarm` (the hub adds `device`): the alarm's `time` ("07:00"), what
/// became of it (`state`) and when (`at`, seconds since the epoch).
pub fn alarm_data(time: &str, at: i64, fact: &AlarmFact) -> Value {
    let (state, more) = match fact {
        AlarmFact::Ringing { radio } => {
            let sound = if *radio { "radio" } else { "bell" };
            ("ringing", vec![("sound", sound.into())])
        }
        AlarmFact::Snoozed { by, until } => (
            "snoozed",
            vec![("by", (*by).into()), ("until", (*until).into())],
        ),
        AlarmFact::Stopped { by } => ("stopped", vec![("by", (*by).into())]),
        AlarmFact::Skipped => ("skipped", vec![]),
        AlarmFact::Missed { rang } => {
            let why = if *rang { "unanswered" } else { "off" };
            ("missed", vec![("why", why.into())])
        }
    };
    let mut d = serde_json::json!({"state": state, "time": time, "at": at});
    for (k, v) in more {
        d[k] = v;
    }
    d
}

/// The data of `home_companion_next_alarm`: its `time` and when it rings (`at`, seconds since the
/// epoch), both null with none.
pub fn next_alarm_data(next: Option<(&str, i64)>) -> Value {
    serde_json::json!({"time": next.map(|n| n.0), "at": next.map(|n| n.1)})
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(t: &str, data: Value) -> Value {
        json!({"id": 5, "type": "event", "event": {"event_type": t, "data": data,
            "origin": "LOCAL", "time_fired": "2026-11-08T10:00:00+00:00"}})
    }

    #[test]
    fn cards_and_dismissals() {
        let m = event(
            CARD_EVENT,
            json!({"id": "washing", "title": "Laundry", "text": " Done ",
                   "icon": "mdi:washing-machine", "seconds": 600}),
        );
        assert_eq!(
            parse(&m, "Alfred"),
            Some(CardEvent::Show(HaCard {
                id: Some("washing".into()),
                title: Some("Laundry".into()),
                text: "Done".into(),
                icon: Some("mdi:washing-machine".into()),
                seconds: Some(600),
                ..Default::default()
            }))
        );
        assert!(parse(&m, "Alfred").unwrap().chimes());
        // An update: the same card, quiet.
        let m = event(
            CARD_EVENT,
            json!({"id": "kamado", "text": "T1 182 °C", "quiet": true}),
        );
        let quiet = parse(&m, "Alfred").unwrap();
        assert!(matches!(&quiet, CardEvent::Show(c) if c.quiet));
        assert!(!quiet.chimes());
        // Only a true boolean is quiet.
        let m = event(CARD_EVENT, json!({"text": "x", "quiet": "yes"}));
        assert!(parse(&m, "Alfred").unwrap().chimes());
        let m = event(DISMISS_EVENT, json!({"id": "washing"}));
        assert_eq!(
            parse(&m, "Alfred"),
            Some(CardEvent::Dismiss("washing".into()))
        );
    }

    #[test]
    fn only_this_device_and_only_with_text() {
        let m = event(CARD_EVENT, json!({"text": "hi", "device": "alfred"}));
        assert!(parse(&m, "Alfred").is_some());
        let m = event(CARD_EVENT, json!({"text": "hi", "device": "Kitchen"}));
        assert_eq!(parse(&m, "Alfred"), None);
        assert_eq!(
            parse(&event(CARD_EVENT, json!({"title": "x"})), "Alfred"),
            None
        );
        assert_eq!(
            parse(&event("state_changed", json!({"text": "x"})), "Alfred"),
            None
        );
        let m = event(
            CARD_EVENT,
            json!({"text": "hi", "icon": "http://x/y.png", "seconds": 0}),
        );
        let Some(CardEvent::Show(c)) = parse(&m, "Alfred") else {
            panic!()
        };
        assert_eq!((c.icon, c.seconds), (None, None));
    }

    #[test]
    fn screen_on_off_for_this_device() {
        let m = |d: Value| event(SCREEN_EVENT, d);
        assert_eq!(
            parse_screen(&m(json!({"state": "off"})), "Alfred"),
            Some(false)
        );
        assert_eq!(
            parse_screen(&m(json!({"state": " ON "})), "Alfred"),
            Some(true)
        );
        assert_eq!(
            parse_screen(&m(json!({"state": "on", "device": "alfred"})), "Alfred"),
            Some(true)
        );
        assert_eq!(
            parse_screen(&m(json!({"state": "on", "device": "Kitchen"})), "Alfred"),
            None
        );
        assert_eq!(parse_screen(&m(json!({"state": "dim"})), "Alfred"), None);
        assert_eq!(parse_screen(&m(json!({})), "Alfred"), None);
        assert_eq!(
            parse_screen(&event(CARD_EVENT, json!({"state": "on"})), "Alfred"),
            None
        );
        // A screen event is not a card.
        assert_eq!(
            parse(&m(json!({"state": "on", "text": "x"})), "Alfred"),
            None
        );
    }

    #[test]
    fn card_ok_event_data() {
        assert_eq!(card_ok_data("washing"), json!({"id": "washing"}));
    }

    #[test]
    fn conversation_event_data() {
        assert_eq!(
            conversation_data("started", "wake", None),
            json!({"state": "started", "trigger": "wake"})
        );
        assert_eq!(
            conversation_data("ended", "talk", Some("reflex")),
            json!({"state": "ended", "trigger": "talk", "handled_by": "reflex"})
        );
    }

    #[test]
    fn buttons_sound_and_urgent() {
        let card = |data: Value| match parse(
            &json!({"event": {"event_type": CARD_EVENT, "data": data}}),
            "Alfred",
        ) {
            Some(CardEvent::Show(c)) => c,
            other => panic!("{other:?}"),
        };
        let b = |id: &str, label: &str| json!({"id": id, "label": label});
        let made = |c: &HaCard| -> Vec<(String, String)> {
            (c.buttons.iter())
                .map(|b| (b.id.clone(), b.label.clone()))
                .collect()
        };
        let four = json!([
            b("a", "One"),
            b("b", "Two"),
            b("c", "Three"),
            b("d", "Four")
        ]);
        let c = card(json!({"id": "x", "text": "t", "buttons": four}));
        assert_eq!(made(&c).len(), 3);
        assert_eq!(made(&c)[2], ("c".into(), "Three".into()));
        // Without the card's id nobody would know whose button it was.
        assert!(
            card(json!({"text": "t", "buttons": four}))
                .buttons
                .is_empty()
        );
        // Those not well made are left out, and do not count.
        let c = card(json!({"id": "x", "text": "t", "buttons": [
            b("Open the gate", "No"), b("", "No"), b("no-label", " "), "text", {"id": 3, "label": "No"},
            b(&"a".repeat(41), "No"), b("later_1", "Remind me in an hour"),
        ]}));
        assert_eq!(made(&c), [("later_1".into(), "Remind me in an…".into())]);
        assert!(
            card(json!({"id": "x", "text": "t", "buttons": "a"}))
                .buttons
                .is_empty()
        );

        // Plain words on one line, whoever wrote them; nothing left, nothing shown.
        let c = card(
            json!({"id": "x", "title": "# Bins", "text": "**Glass**\n\ttonight, `at` _nine_ ",
            "buttons": [b("a", "*Out*\nnow"), b("b", "**")]}),
        );
        assert_eq!(c.title.as_deref(), Some("Bins"));
        assert_eq!(c.text, "Glass tonight, at nine");
        assert_eq!(made(&c), [("a".into(), "Out now".into())]);
        let empty = json!({"event": {"event_type": CARD_EVENT, "data": {"text": "**\n"}}});
        assert_eq!(parse(&empty, "Alfred"), None);

        let sound = |v: Value| card(json!({"text": "t", "sound": v})).sound;
        assert_eq!(sound(json!("doorbell")), CardSound::Doorbell);
        assert_eq!(sound(json!("none")), CardSound::None);
        assert_eq!(sound(json!("trumpet")), CardSound::Default);
        assert_eq!(sound(json!(7)), CardSound::Default);
        assert!(card(json!({"text": "t", "urgent": true})).urgent);
        assert!(!card(json!({"text": "t"})).urgent);
        assert_eq!(
            card_action_data("door", "later"),
            json!({"id": "door", "action": "later"})
        );
    }

    #[test]
    fn alarm_event_data() {
        let data = |fact| alarm_data("07:00", 1_800_000_000, &fact);
        let is = |state: &str, more: Value| {
            let mut d = json!({"state": state, "time": "07:00", "at": 1_800_000_000});
            for (k, v) in more.as_object().unwrap() {
                d[k] = v.clone();
            }
            d
        };
        for (fact, d) in [
            (
                AlarmFact::Ringing { radio: false },
                is("ringing", json!({"sound": "bell"})),
            ),
            (
                AlarmFact::Ringing { radio: true },
                is("ringing", json!({"sound": "radio"})),
            ),
            (
                AlarmFact::Snoozed {
                    by: by::VOICE,
                    until: 1_800_000_600,
                },
                is("snoozed", json!({"by": "voice", "until": 1_800_000_600})),
            ),
            (
                AlarmFact::Stopped { by: by::TOUCH },
                is("stopped", json!({"by": "touch"})),
            ),
            (AlarmFact::Skipped, is("skipped", json!({}))),
            (
                AlarmFact::Missed { rang: false },
                is("missed", json!({"why": "off"})),
            ),
            (
                AlarmFact::Missed { rang: true },
                is("missed", json!({"why": "unanswered"})),
            ),
        ] {
            assert_eq!(data(fact), d);
        }
        assert_eq!(
            next_alarm_data(Some(("07:00", 1_800_000_000))),
            json!({"time": "07:00", "at": 1_800_000_000})
        );
        assert_eq!(next_alarm_data(None), json!({"time": null, "at": null}));
    }

    #[test]
    fn who_handled_the_conversation() {
        assert_eq!(handled_by("reflex", 0.0, ""), "reflex");
        assert_eq!(handled_by("played", 2.4, "Done."), "home_assistant");
        // Stopped after the speech went to Home Assistant, or with its answer in.
        assert_eq!(handled_by("stopped", 1.0, ""), "home_assistant");
        assert_eq!(handled_by("stopped", 0.0, "Ok"), "home_assistant");
        assert_eq!(handled_by("no speech", 0.0, ""), "none");
        assert_eq!(handled_by("stopped", 0.0, ""), "none");
        // "Only its own room" refused it: its answer is the body's own, also after a first try.
        assert_eq!(handled_by("voice_off", 0.0, "I need a grown-up."), "none");
        assert_eq!(handled_by("voice_off", 1.2, "I need a grown-up."), "none");
    }

    #[test]
    fn a_pose_is_a_plain_file_name() {
        let pose = |p: &str| {
            let m = event(CARD_EVENT, json!({"text": "hi", "pose": p}));
            let Some(CardEvent::Show(c)) = parse(&m, "Alfred") else {
                panic!()
            };
            c.pose
        };
        assert_eq!(pose(" laundry "), Some("laundry".into()));
        assert_eq!(pose("kamado_2"), Some("kamado_2".into()));
        assert_eq!(pose("bbq-grill"), Some("bbq-grill".into()));
        for bad in [
            "",
            "../poses/idle",
            "Laundry",
            "laundry.png",
            "a b",
            &"x".repeat(41),
        ] {
            assert_eq!(pose(bad), None, "{bad:?}");
        }
    }

    /// Whatever could leave the path of the request: the card shows without a picture.
    #[test]
    fn a_camera_is_an_entity_id() {
        let camera = |c: Value| {
            let m = event(CARD_EVENT, json!({"text": "hi", "camera": c}));
            let Some(CardEvent::Show(c)) = parse(&m, "Alfred") else {
                panic!()
            };
            c.camera
        };
        assert_eq!(
            camera(json!(" camera.front_door_2 ")),
            Some("camera.front_door_2".into())
        );
        for bad in [
            "",
            "front_door",
            "camera.",
            "light.kitchen",
            "camera.Front",
            "camera.a/../../states",
            "camera.a?token=x",
            "camera.a\r\nHost: b",
            "http://192.0.2.7/camera.a",
            &format!("camera.{}", "x".repeat(256)),
        ] {
            assert_eq!(camera(json!(bad)), None, "{bad:?}");
        }
        assert_eq!(camera(json!(["camera.front_door"])), None);
    }

    #[test]
    fn long_texts_are_cut() {
        let long = "é".repeat(400);
        let m = event(CARD_EVENT, json!({"text": long}));
        let Some(CardEvent::Show(c)) = parse(&m, "Alfred") else {
            panic!()
        };
        assert_eq!(c.text.chars().count(), MAX_TEXT + 1);
        assert!(c.text.ends_with('…'));
    }
}
