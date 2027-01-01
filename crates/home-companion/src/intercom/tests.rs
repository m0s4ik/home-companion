// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::link::{ROOMS_AGAIN, ROOMS_EVERY, ROOMS_RETRY, rooms_wait, wait_to_ask};
use super::*;

const ME: &str = "assist_satellite.here";
const THERE: &str = "assist_satellite.there";
const FREE: Situation = Situation {
    dnd: false,
    talking: false,
    full: false,
};

fn there() -> Peer {
    Peer {
        entities: vec![THERE.into()],
        name: "Kitchen".into(),
    }
}

fn sig(kind: &str, call: &str) -> Signal {
    Signal {
        kind: kind.into(),
        call: call.into(),
        from: THERE.into(),
        from_name: "Kitchen".into(),
        to: vec![ME.into()],
        ..Default::default()
    }
}

fn kinds(acts: &[Act]) -> Vec<String> {
    acts.iter()
        .map(|a| match a {
            Act::Signal { kind, why: "", .. } => kind.to_string(),
            Act::Signal { kind, why, .. } => format!("{kind}:{why}"),
            Act::Send { kind, .. } => format!("send {kind}"),
            Act::Say { key, .. } => format!("say {key}"),
            Act::Cue(c) => format!("cue {c}"),
            Act::Listen => "listen".into(),
        })
        .collect()
}

fn shown(i: &Intercom) -> Option<Shown> {
    i.view().map(|v| v.shown)
}

fn s(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn calling(t: Instant) -> Intercom {
    let mut i = Intercom::default();
    let (r, a) = i.ask(Action::Call, there(), None, "c1".into(), t);
    assert_eq!((r, kinds(&a)), (Ok("Kitchen".into()), vec!["ring".into()]));
    i
}

#[test]
fn a_call_from_the_caller_s_side() {
    let t = Instant::now();
    let mut i = calling(t);
    assert_eq!(shown(&i), Some(Shown::Calling { rings: false }));
    assert!(!i.wants_mic());
    i.signal(&sig("ringing", "c1"), ME, FREE, t);
    assert_eq!(shown(&i), Some(Shown::Calling { rings: true }));
    // Another call's signal, or one for someone else: nothing.
    let a = i.signal(&sig("accept", "zz"), ME, FREE, t);
    assert_eq!(kinds(&a), ["hangup"], "told that it is over");
    let mut other = sig("accept", "c1");
    other.to = vec!["assist_satellite.x".into()];
    i.signal(&other, ME, FREE, t);
    assert!(!i.wants_mic());
    i.signal(&sig("accept", "c1"), ME, FREE, t);
    assert!(i.wants_mic() && i.mic_for_call());
    i.listening(true, t);
    assert_eq!(shown(&i), Some(Shown::Mine { listening: true }));
    assert_eq!(kinds(&i.recorded(Some(vec![1; 100]), t)), ["send talk"]);
    assert_eq!(shown(&i), Some(Shown::Passing));
    assert!(i.sent("c1", 0, true, t).is_empty());
    assert_eq!(shown(&i), Some(Shown::Theirs));
    // Their voice: its signal, then the announcement ends. A third room's message in
    // between is not theirs.
    assert!(i.may_be_theirs() && !i.turn_comes(), "its signal is late");
    let mut third = sig("message", "");
    third.from = "assist_satellite.x".into();
    i.signal(&third, ME, FREE, t);
    assert!(i.message_comes(t) && !i.turn_comes());
    assert!(i.voice_starts(t));
    i.signal(&sig("talk", "c1"), ME, FREE, t);
    assert!(i.turn_comes() && !i.may_be_theirs());
    assert!(!i.wants_mic());
    i.announcement_over(t);
    assert!(i.wants_mic() && !i.may_be_theirs());
    assert_eq!(kinds(&i.hang_up(t).1), ["hangup", "cue cancelled"]);
    assert!(!i.may_be_theirs() && !i.turn_comes());
    assert_eq!(shown(&i), Some(Shown::Ended));
    assert!(i.tick(t + s(7)).is_empty());
    assert_eq!(shown(&i), None);
}

#[test]
fn a_call_from_the_called_side() {
    let t = Instant::now();
    let mut i = Intercom::default();
    let a = i.signal(&sig("ring", "c1"), ME, FREE, t);
    assert_eq!(
        kinds(&a),
        ["ringing", "cue reminder", "say intercom_call_from"]
    );
    assert_eq!(shown(&i), Some(Shown::Incoming));
    assert!(!i.wants_mic(), "closed until someone accepts");
    assert_eq!(kinds(&i.tick(t + s(4))), ["cue reminder"]);
    assert!(i.can_reply(t));
    assert_eq!(kinds(&i.button(Button::Yes, t)), ["accept"]);
    assert_eq!(shown(&i), Some(Shown::Theirs));
    assert!(!i.wants_mic(), "the caller speaks first");
    // An announcement of something else is not their turn.
    i.announcement_over(t);
    assert!(!i.wants_mic());
    // The voice was over before its signal came.
    i.signal(&sig("talk", "c1"), ME, FREE, t + s(1));
    assert!(i.wants_mic());
    // Nobody speaks here, then nobody there: over.
    assert_eq!(kinds(&i.recorded(None, t)), ["pass"]);
    i.signal(&sig("pass", "c1"), ME, FREE, t);
    assert!(i.wants_mic());
    assert_eq!(kinds(&i.recorded(None, t)), ["hangup", "cue cancelled"]);
    assert!(i.idle());
}

#[test]
fn calls_that_do_not_go_through() {
    let t = Instant::now();
    // Nobody there: its companion never says that it rings.
    let mut i = calling(t);
    assert!(i.tick(t + s(5)).is_empty());
    assert_eq!(
        kinds(&i.tick(t + s(6))),
        ["hangup", "say intercom_unreachable"]
    );
    assert_eq!(shown(&i), Some(Shown::Failed(Why::Unreachable)));
    // Rings, nobody takes it.
    let mut i = calling(t);
    i.signal(&sig("ringing", "c1"), ME, FREE, t);
    assert!(i.tick(t + s(30)).is_empty());
    assert_eq!(
        kinds(&i.tick(t + s(40))),
        ["hangup", "say intercom_no_answer"]
    );
    for (kind, why, key) in [
        ("decline", "", "say intercom_declined"),
        ("busy", "busy", "say intercom_busy"),
        ("busy", "dnd", "say intercom_dnd"),
    ] {
        let mut i = calling(t);
        let mut x = sig(kind, "c1");
        x.why = why.into();
        assert_eq!(kinds(&i.signal(&x, ME, FREE, t)), [key]);
        assert!(i.idle());
    }
    // The caller gives up: a missed call, which can be answered with a message.
    let mut i = Intercom::default();
    i.signal(&sig("ring", "c1"), ME, FREE, t);
    i.signal(&sig("hangup", "c1"), ME, FREE, t);
    assert_eq!(shown(&i), Some(Shown::MissedCall));
    i.button(Button::Yes, t);
    assert_eq!(shown(&i), Some(Shown::Record { listening: false }));
    // Do not disturb, a conversation, another call: refused at once, without a sound.
    for (is, back) in [
        (Situation { dnd: true, ..FREE }, "busy:dnd"),
        (
            Situation {
                talking: true,
                ..FREE
            },
            "busy:busy",
        ),
    ] {
        let mut i = Intercom::default();
        assert_eq!(kinds(&i.signal(&sig("ring", "c1"), ME, is, t)), [back]);
        assert!(i.idle());
    }
    let mut i = calling(t);
    let mut other = sig("ring", "c2");
    other.from = "assist_satellite.x".into();
    assert_eq!(kinds(&i.signal(&other, ME, FREE, t)), ["busy:busy"]);
    assert_eq!(shown(&i), Some(Shown::Calling { rings: false }));
    // Its caller started again and calls anew: the new call rings.
    let mut again = Intercom::default();
    again.signal(&sig("ring", "c1"), ME, FREE, t);
    assert_eq!(
        kinds(&again.signal(&sig("ring", "c2"), ME, FREE, t))[0],
        "ringing"
    );
    // Both called at once: here waits, there answers, in the call of the first.
    let mut here = calling(t);
    assert!(here.signal(&sig("ring", "c2"), ME, FREE, t).is_empty());
    let mut there = calling(t);
    let mut ring = sig("ring", "c0");
    (ring.from, ring.to) = (THERE.into(), vec!["assist_satellite.zz".into()]);
    let a = there.signal(&ring, "assist_satellite.zz", FREE, t);
    assert_eq!(kinds(&a), ["accept"]);
    assert_eq!(shown(&there), Some(Shown::Theirs));
    // A turn that could not be played ends the call.
    i.signal(&sig("accept", "c1"), ME, FREE, t);
    i.recorded(Some(vec![1]), t);
    assert_eq!(
        kinds(&i.sent("c1", 0, false, t)),
        ["hangup", "say intercom_unreachable"]
    );
    // The other side vanished in its turn.
    let mut i = calling(t);
    i.signal(&sig("accept", "c1"), ME, FREE, t);
    i.recorded(None, t);
    assert!(i.tick(t + s(90)).is_empty());
    assert_eq!(kinds(&i.tick(t + s(100)))[0], "hangup");
}

#[test]
fn a_message_there_and_its_answer() {
    let t = Instant::now();
    let mut i = Intercom::default();
    let none = i.ask(Action::Message, there(), None, String::new(), t);
    assert_eq!(none, (Err("no_voice"), vec![]));
    let (r, a) = i.ask(Action::Message, there(), Some(vec![1; 9]), String::new(), t);
    assert_eq!(
        (r, kinds(&a)),
        (Ok("Kitchen".into()), vec!["send message".into()])
    );
    assert_eq!(shown(&i), Some(Shown::Sending));
    assert_eq!(kinds(&i.sent("", 1, true, t)), ["cue done"]);
    assert_eq!(shown(&i), Some(Shown::Sent));
    // Not heard there: said, whatever the announcement's end says after.
    let (r, _) = i.ask(Action::Message, there(), Some(vec![1; 9]), String::new(), t);
    assert!(r.is_ok());
    let mut m = sig("missed", "");
    m.why = "dnd".into();
    assert_eq!(kinds(&i.signal(&m, ME, FREE, t)), ["say intercom_dnd"]);
    assert!(i.sent("", 2, true, t).is_empty());
    assert_eq!(shown(&i), Some(Shown::Failed(Why::Dnd)));

    // The other side: the card says who, "reply" records and goes back.
    let mut i = Intercom::default();
    assert_eq!(i.reply(t).0, Err("nobody"));
    assert!(i.signal(&sig("message", ""), ME, FREE, t).is_empty());
    assert_eq!(shown(&i), message(true, false));
    assert_eq!(i.reply(t + s(60)).0, Ok("Kitchen".into()));
    assert!(i.wants_mic() && !i.mic_for_call());
    assert_eq!(kinds(&i.recorded(None, t)), ["say intercom_nothing_heard"]);
    assert!(i.reply(t).0.is_ok());
    match &i.recorded(Some(vec![1; 9]), t)[0] {
        Act::Send { kind, to, .. } => assert_eq!((*kind, &to[0][..]), ("message", THERE)),
        a => panic!("{a:?}"),
    }
    assert!(!i.can_reply(t + s(601)));
    let mut i = Intercom::default();
    let dnd = Situation { dnd: true, ..FREE };
    assert_eq!(
        kinds(&i.signal(&sig("message", ""), ME, dnd, t)),
        ["missed:dnd"]
    );
    assert_eq!(shown(&i), message(false, false));
    // Said to be heard, but the microphone opened before its voice came.
    i.signal(&sig("message", ""), ME, FREE, t);
    assert_eq!(shown(&i), message(true, false));
    assert_eq!(kinds(&i.queued(&there(), t)), ["queued"]);
    assert_eq!(shown(&i), Some(Shown::Waits));
    i.button(Button::Close, t);
    assert_eq!(shown(&i), None);
    assert!(i.can_reply(t), "the card closed, not the answer");
}

/// A message for a device whose voice is in use: queued, never refused, unless do not
/// disturb is on or the queue is full.
#[test]
fn a_message_waits_for_the_voice() {
    let t = Instant::now();
    let mut i = Intercom::default();
    let busy = Situation {
        talking: true,
        ..FREE
    };
    let m = sig("message", "");
    assert_eq!(kinds(&i.signal(&m, ME, busy, t)), ["queued"]);
    assert_eq!(shown(&i), Some(Shown::Waits));
    assert!(i.idle() && !i.wants_mic());
    i.plays(&there(), t);
    assert_eq!(shown(&i), message(true, false));
    assert_eq!(kinds(&i.played(&there())), ["played"]);
    // Do not disturb went on, or it waited too long: the window says so if it is its own.
    i.queued(&there(), t);
    let a = i.not_played(&there(), "late", false, t);
    assert_eq!(
        (kinds(&a), shown(&i)),
        (vec!["missed:late".into()], Some(Shown::Waits))
    );
    i.not_played(&there(), "dnd", true, t);
    assert_eq!(shown(&i), message(false, false));
    for (is, back) in [
        (Situation { full: true, ..busy }, "missed:busy"),
        (Situation { dnd: true, ..busy }, "missed:dnd"),
    ] {
        assert_eq!(kinds(&i.signal(&m, ME, is, t)), [back]);
    }
}

/// The sender of a message to everyone: where it is queued, and when it was heard there.
#[test]
fn what_became_of_a_message_sent() {
    let t = Instant::now();
    let from = |kind: &str, entity: &str, name: &str, why: &str| Signal {
        from: entity.into(),
        from_name: name.into(),
        why: why.into(),
        ..sig(kind, "")
    };
    const ATTIC: &str = "assist_satellite.attic";
    let everyone = Peer {
        entities: vec![THERE.into(), ATTIC.into()],
        name: "everyone".into(),
    };
    let send = |i: &mut Intercom| {
        i.ask(
            Action::Message,
            everyone.clone(),
            Some(vec![1; 9]),
            String::new(),
            t,
        )
    };
    let says = |i: &Intercom| i.view().map(|v| (v.shown, v.name));
    let is = |shown, name: &str| Some((shown, name.to_string()));
    let mut i = Intercom::default();
    send(&mut i).0.unwrap();
    assert!(
        i.signal(&from("queued", ATTIC, "Attic", ""), ME, FREE, t)
            .is_empty()
    );
    assert_eq!(says(&i), is(Shown::Queued, "Attic"));
    // Home Assistant is done: heard in one room, and not yet in the other.
    assert!(i.sent("", 1, true, t).is_empty());
    assert_eq!(says(&i), is(Shown::Queued, "Attic"));
    let played = from("played", ATTIC, "Attic", "");
    assert_eq!(kinds(&i.signal(&played, ME, FREE, t)), ["cue done"]);
    assert_eq!(says(&i), is(Shown::Sent, "everyone"));
    assert!(i.signal(&played, ME, FREE, t).is_empty(), "once");
    // The signal comes after Home Assistant's answer; one room refuses in the end.
    send(&mut i).0.unwrap();
    i.sent("", 2, true, t);
    i.signal(&from("queued", ATTIC, "Attic", ""), ME, FREE, t);
    i.signal(&from("queued", THERE, "Kitchen", ""), ME, FREE, t);
    assert_eq!(says(&i), is(Shown::Queued, "Attic, Kitchen"));
    let dnd = from("missed", THERE, "Kitchen", "dnd");
    assert_eq!(kinds(&i.signal(&dnd, ME, FREE, t)), ["say intercom_dnd"]);
    assert!(i.signal(&played, ME, FREE, t).is_empty());
    assert_eq!(says(&i), is(Shown::Sent, "Attic"));
    // Two messages to the same room: the first one queued is the first one heard.
    i.tick(t + s(30));
    for id in 3..5 {
        i.ask(
            Action::Message,
            there(),
            Some(vec![1; 9]),
            String::new(),
            t + s(30),
        )
        .0
        .unwrap();
        i.signal(&from("queued", THERE, "Kitchen", ""), ME, FREE, t + s(30));
        i.sent("", id, true, t + s(30));
    }
    let heard = from("played", THERE, "Kitchen", "");
    assert_eq!(kinds(&i.signal(&heard, ME, FREE, t + s(60))), ["cue done"]);
    // Of the other nothing comes: that device started again and lost it.
    assert!(i.tick(t + s(500)).is_empty());
    assert_eq!(kinds(&i.tick(t + s(520))), ["say intercom_unplayed"]);
    assert!(i.tick(t + s(530)).is_empty());
}

/// Two messages on their way: the second one is heard first (the first one's room was playing
/// something, and its brain tried again), and each outcome is its own.
#[test]
fn the_outcomes_of_two_messages_in_any_order() {
    let t = Instant::now();
    let mut i = Intercom::default();
    let study = Peer {
        entities: vec!["assist_satellite.study".into()],
        name: "Study".into(),
    };
    let mut ids = Vec::new();
    for to in [there(), study] {
        let (r, a) = i.ask(Action::Message, to, Some(vec![1; 9]), String::new(), t);
        r.unwrap();
        ids.extend(a.iter().map(|a| match a {
            Act::Send { id, .. } => *id,
            a => panic!("{a:?}"),
        }));
    }
    let says = |i: &Intercom| i.view().map(|v| (v.shown, v.name));
    assert_eq!(kinds(&i.sent("", ids[1], true, t)), ["cue done"]);
    assert_eq!(says(&i), Some((Shown::Sent, "Study".into())));
    let late = i.sent("", ids[0], false, t + s(180));
    assert_eq!(kinds(&late), ["say intercom_unreachable"]);
    assert_eq!(
        says(&i),
        Some((Shown::Failed(Why::Unreachable), "Kitchen".into()))
    );
    assert!(i.sent("", ids[0], true, t + s(181)).is_empty(), "once");
}

#[test]
fn a_message_is_told_by_its_chime() {
    let bytes = |s: &[i16]| s.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>();
    // As Home Assistant sends it: 22050 Hz.
    let at_22050 = |s: &[i16]| -> Vec<i16> {
        (0..s.len() * 22_050 / 16_000 - 2)
            .map(|i| {
                let x = i as f32 * 16_000.0 / 22_050.0;
                let (n, f) = (x as usize, x.fract());
                (s[n] as f32 * (1.0 - f) + s[(n + 1).min(s.len() - 1)] as f32 * f) as i16
            })
            .collect()
    };
    let is = |s: &[i16], rate| begins_with_chime(&bytes(s), rate, 2, 1);
    let c = chime();
    assert_eq!(is(&c, 16_000), Some(true));
    assert_eq!(is(&at_22050(&c), 22_050), Some(true));
    assert_eq!(is(&c[..16 * 50], 16_000), None);
    assert_eq!(is(&c[..16 * 200], 16_000), None, "one note is not it yet");
    let two: Vec<i16> = c.iter().flat_map(|s| [*s, *s]).collect();
    assert_eq!(begins_with_chime(&bytes(&two), 16_000, 2, 2), Some(true));
    // Silence, another tone, the first note held, a buzz as rich as a voice.
    let tone = |hz: f32| -> Vec<i16> {
        (0..8_000)
            .map(|i| ((i as f32 * hz / 16_000.0 * std::f32::consts::TAU).sin() * 7e3) as i16)
            .collect()
    };
    assert_eq!(is(&[0; 16 * 60], 16_000), Some(false));
    assert_eq!(is(&tone(440.0)[..16 * 60], 16_000), Some(false));
    assert_eq!(is(&tone(660.0), 16_000), Some(false));
    let buzz: Vec<i16> = (0..960).map(|i| (i % 107 * 200) as i16 - 10_700).collect();
    assert_eq!(is(&buzz, 16_000), Some(false));
    assert_eq!(begins_with_chime(&[0; 4_000], 16_000, 4, 1), Some(false));
}

fn message(heard: bool, again: bool) -> Option<Shown> {
    Some(Shown::Message { heard, again })
}

#[test]
fn a_message_is_repeated_from_its_window() {
    let t = Instant::now();
    let mut i = Intercom::default();
    let dnd = Situation { dnd: true, ..FREE };
    i.signal(&sig("message", ""), ME, dnd, t);
    // Its voice is not here (yet): no Repeat, and a touch where it was does nothing.
    assert!(i.button(Button::No, t).is_empty());
    assert_eq!(shown(&i), message(false, false));
    i.can_play_again(true);
    assert_eq!(shown(&i), message(false, true));
    assert_eq!(i.button(Button::No, t), [Act::Listen]);
    i.heard_again();
    assert_eq!(shown(&i), message(true, true), "the window stays");
    assert_eq!(i.button(Button::No, t), [Act::Listen], "as often as wanted");
    // Its cross, and a tap around it, close it.
    assert!(i.button(Button::Close, t).is_empty());
    assert_eq!(shown(&i), None);
    // Any other window is not a message's: No is still a no.
    i.can_play_again(true);
    i.signal(&sig("ring", "c1"), ME, FREE, t);
    i.can_play_again(true);
    assert_eq!(
        kinds(&i.button(Button::No, t)),
        ["decline", "cue cancelled"]
    );
}

#[test]
fn signals_and_requests_from_outside() {
    let ev = |data: Value| json!({"type": "event", "event": {"event_type": EVENT, "data": data}});
    let ok = parse_signal(&ev(json!({"kind": "ring", "call": "c", "from": THERE,
            "from_name": "Kit\u{202e}chen", "to": [ME, "light.x"]})))
    .unwrap();
    assert_eq!((ok.from_name.as_str(), ok.to.len()), ("Kitchen", 1));
    assert_eq!(ok.length_ms, 0, "an older companion does not say it");
    let said = json!({"kind": "message", "from": THERE, "to": [ME], "length_ms": 3125});
    assert_eq!(parse_signal(&ev(said)).unwrap().length_ms, 3125);
    assert!(parse_signal(&ev(json!({"kind": "ring", "from": "light.x", "to": [ME]}))).is_none());
    assert!(parse_signal(&ev(json!({"kind": "ring", "from": THERE, "to": []}))).is_none());
    assert!(parse_signal(&json!({"event": {"event_type": "x", "data": {}}})).is_none());
    // The brain's contract.
    let lines: Vec<Value> = include_str!("../../../brain/contract/events.jsonl")
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let asks: Vec<_> = lines.iter().filter_map(parse_ask).collect();
    assert_eq!(asks.len(), 2);
    assert_eq!(
        (asks[0].0, asks[0].1, asks[0].2.name.as_str()),
        (14, Action::Call, "Kitchen")
    );
    assert_eq!(asks[1].1, Action::HangUp);
    assert_eq!(lines.iter().filter(|l| rooms_changed(l)).count(), 1);
    let req: Vec<Value> = include_str!("../../../brain/contract/requests.jsonl")
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert!(req.contains(&result_request(14, Ok("Kitchen".into()))));
    let timers: Vec<Cmd> = lines.iter().filter_map(parse_far_timer).collect();
    assert_eq!(
        timers,
        [Cmd::Timer {
            id: 31,
            to: vec!["assist_satellite.kitchen".into()],
            seconds: 600,
            name: Some("Pasta".into()),
        }],
        "not the ones of this device"
    );
    assert!(req.contains(&timer_result(31, true)));
    assert_eq!(timer_result(1, false)["result"]["set"], "here");
    // A reminder for another room; one for this device is the screen's.
    let due = json!({"event": "notify", "id": 5, "kind": "reminder", "text": "The oven",
        "due_at": 9, "to": [THERE], "room": "Kitchen"});
    assert_eq!(
        parse_reminder(&due),
        Some(Cmd::Remind {
            job: 5,
            to: vec![THERE.into()],
            text: "The oven".into(),
            due: 9,
        })
    );
    assert_eq!(parse_reminder(&json!({"id": 5, "text": "x"})), None);
    // Another companion's timer, as the brain fires it.
    let timer = json!({"kind": "timer", "call": "c", "from": THERE, "to": [ME], "seconds": 600,
        "text": format!("Pas\u{202e}ta {}", "x".repeat(60))});
    let timer = parse_signal(&ev(timer)).unwrap();
    assert_eq!((timer.seconds, timer.text.chars().count()), (600, 40));
    assert!(timer.text.starts_with("Pasta x"));
    assert_eq!(result_request(1, Err("busy"))["result"]["error"], "busy");
}

#[test]
fn the_rooms_of_the_widget() {
    let r = parse_rooms(&json!({"ok": true, "rooms": [
        {"name": "Kitchen", "entities": [THERE, "light.x"]},
        {"name": "", "entities": [THERE]},
        {"name": "Attic", "entities": []},
    ]}));
    assert_eq!(r, Some(vec![there()]));
    assert_eq!(parse_rooms(&json!({"ok": true, "rooms": []})), Some(vec![]));
    assert_eq!(parse_rooms(&json!({"ok": true})), None);
}

#[test]
fn what_changes_the_rooms() {
    let ev = |t: &str, data: Value| moves_rooms(&json!({"event": {"event_type": t, "data": data}}));
    let entity = "entity_registry_updated";
    assert!(ev(entity, json!({"action": "remove", "entity_id": THERE})));
    assert!(ev(entity, json!({"action": "create", "entity_id": THERE})));
    assert!(!ev(
        entity,
        json!({"action": "create", "entity_id": "light.x"})
    ));
    let device = "device_registry_updated";
    let to = json!({"action": "update", "device_id": "d", "changes": {"area_id": null}});
    assert!(ev(device, to), "from no area to one");
    let version = json!({"action": "update", "device_id": "d", "changes": {"sw_version": "1"}});
    assert!(!ev(device, version));
    let area = "area_registry_updated";
    assert!(ev(area, json!({"action": "update", "area_id": "kitchen"})));
    assert!(!ev(area, json!({"action": "create", "area_id": "kitchen"})));
    assert!(!ev(EVENT, json!({"kind": "ring"})));
}

#[test]
fn the_rooms_are_asked_once_for_changes_in_a_row() {
    let (tx, rx) = std::sync::mpsc::channel();
    let (long, short) = (Duration::from_secs(60), Duration::from_millis(20));
    let t = Instant::now();
    for _ in 0..3 {
        tx.send(false).unwrap();
    }
    assert_eq!(wait_to_ask(&rx, long, short), Some(true));
    assert!(
        t.elapsed() < Duration::from_secs(30),
        "at once, not in a minute"
    );
    assert!(rx.try_recv().is_err(), "the three are one");
    assert_eq!(
        wait_to_ask(&rx, short, short),
        Some(false),
        "nobody asked: the time is over"
    );
    // Someone looks at them: no wait for more changes, also while it waits for them.
    tx.send(true).unwrap();
    assert_eq!(wait_to_ask(&rx, long, long), Some(true));
    tx.send(false).unwrap();
    tx.send(true).unwrap();
    assert_eq!(wait_to_ask(&rx, long, long), Some(true));
    assert!(t.elapsed() < Duration::from_secs(30));
    drop(tx);
    assert_eq!(wait_to_ask(&rx, long, short), None);
}

/// Home Assistant started again: it answers, but the other satellites come after it.
#[test]
fn after_a_change_the_rooms_are_asked_once_more_soon() {
    let mut again = true;
    assert_eq!(rooms_wait(false, &mut again), ROOMS_RETRY);
    assert_eq!(rooms_wait(true, &mut again), ROOMS_AGAIN);
    assert_eq!(rooms_wait(true, &mut again), ROOMS_EVERY);
}

#[test]
fn a_recording_is_cut_and_brought_up() {
    let mut pcm = vec![0i16; 32_000];
    pcm.extend((0..16_000).map(|i| ((i as f32 * 0.2).sin() * 1_200.0) as i16));
    pcm.extend(vec![0i16; 32_000]);
    let out = prepare(&pcm).unwrap();
    let secs = out.len() as f32 / 16_000.0;
    assert!((1.4..1.7).contains(&secs), "{secs}");
    let peak = out.iter().map(|s| s.unsigned_abs()).max().unwrap();
    assert!(peak > 5_000 && peak < 32_700, "{peak}");
    assert!(prepare(&vec![0; 48_000]).is_none());
    // A quiet room's rustle (-60 dBFS) is nobody.
    let rustle = |i: usize| if i / 1600 % 2 == 0 { 45.0 } else { 15.0 };
    let room: Vec<i16> = (0..64_000)
        .map(|i| ((i as f32 * 0.3).sin() * rustle(i)) as i16)
        .collect();
    assert!(prepare(&room).is_none(), "{:?}", levels(&room));
    assert!(chime().len() > 8_000);
}
