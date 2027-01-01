// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;

const ME: &str = "assist_satellite.here";
const THERE: &str = "assist_satellite.there";
const DUE: i64 = 1_800_000_000;
const CALL: &str = "reminder-5-1800000000";

fn rooms() -> Vec<Peer> {
    vec![Peer {
        entities: vec![THERE.into()],
        name: "Kitchen".into(),
    }]
}

fn sig(kind: &str, call: &str) -> Signal {
    Signal {
        kind: kind.into(),
        call: call.into(),
        from: THERE.into(),
        to: vec![ME.into()],
        seconds: 3,
        text: "The oven".into(),
        ..Default::default()
    }
}

fn s(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn hears(r: &mut Reminders, sig: &Signal, t: Instant) -> Option<Vec<String>> {
    let rooms = rooms();
    let is = Around {
        me: ME,
        rooms: &rooms,
        held: false,
        dnd: false,
        far: 0,
        fell_back: false,
    };
    r.signal(sig, &is, t).map(|d| short(&d))
}

fn short(what: &[Do]) -> Vec<String> {
    what.iter()
        .map(|d| match d {
            Do::Signal { kind, why: "", .. } => kind.to_string(),
            Do::Signal { kind, why, .. } => format!("{kind}:{why}"),
            Do::Show { room, text, .. } => format!("show {room}: {text}"),
            Do::Hide { .. } => "hide".into(),
            Do::RemindHere { job } => format!("here {job}"),
            Do::Done { job, later } => format!("done {job} {later}"),
            Do::AskRooms => "ask rooms".into(),
            d => unreachable!("{d:?}"),
        })
        .collect()
}

fn due(t: Instant) -> Reminders {
    let mut r = Reminders::default();
    let out = r.remind(5, vec![THERE.into()], "The oven", (DUE, DUE + 2), t);
    assert!(
        matches!(&out[..], [Do::Signal { kind: "remind", call, text, seconds: 2, .. }]
            if call == CALL && text == "The oven")
    );
    r
}

fn did(v: &[&str]) -> Option<Vec<String>> {
    Some(v.iter().map(|s| s.to_string()).collect())
}

#[test]
fn shown_there_and_done_there() {
    for (why, done) in [("", "done 5 false"), ("later", "done 5 true")] {
        let t = Instant::now();
        let mut r = due(t);
        assert_eq!(hears(&mut r, &sig("remind_shown", CALL), t), did(&[]));
        // The brain that connects again says it again: once is enough.
        let again = r.remind(5, vec![THERE.into()], "The oven", (DUE, DUE), t);
        assert!(again.is_empty());
        // Now and then: is it still there?
        assert!(r.tick(DUE, t + s(59)).is_empty());
        assert_eq!(short(&r.tick(DUE, t + s(60))), ["remind"]);
        hears(&mut r, &sig("remind_shown", CALL), t + s(61));
        assert!(r.tick(DUE, t + s(70)).is_empty());
        let stop = Signal {
            why: why.into(),
            ..sig("stop", CALL)
        };
        assert_eq!(hears(&mut r, &stop, t + s(80)), did(&[done, "ring_over"]));
        assert!(r.deadline().is_none());
        // Once: the next one is not about a reminder that is known here.
        assert_eq!(hears(&mut r, &stop, t + s(80)), None);
    }
}

#[test]
fn nobody_there_shows_it_here() {
    let t = Instant::now();
    let mut r = due(t);
    assert_eq!(short(&r.tick(DUE, t + s(2))), ["remind"]);
    assert_eq!(short(&r.tick(DUE, t + s(4))), ["remind"]);
    assert_eq!(short(&r.tick(DUE, t + s(5))), ["here 5", "ring_over"]);
    assert!(r.deadline().is_none());
    // Too late: closed there.
    assert_eq!(
        hears(&mut r, &sig("remind_shown", CALL), t + s(9)),
        did(&["ring_over"])
    );
    // The room goes away while it shows it.
    let mut r = due(t);
    hears(&mut r, &sig("remind_shown", CALL), t);
    r.tick(DUE, t + s(60));
    assert_eq!(short(&r.tick(DUE, t + s(65))), ["here 5", "ring_over"]);
}

#[test]
fn another_rooms_reminder_is_shown_once() {
    let t = Instant::now();
    let mut r = Reminders::default();
    let key = format!("{THERE} c");
    assert_eq!(
        hears(&mut r, &sig("remind", "c"), t),
        did(&["show Kitchen: The oven", "remind_shown"])
    );
    assert_eq!(
        hears(&mut r, &sig("remind", "c"), t),
        did(&["remind_shown"])
    );
    assert_eq!(short(&r.answered(&key, true)), ["stop:later"]);
    assert!(r.answered(&key, true).is_empty());
    // Its `stop` was lost: said again when asked.
    assert_eq!(hears(&mut r, &sig("remind", "c"), t), did(&["stop:later"]));
    assert_eq!(hears(&mut r, &sig("ring_over", "c"), t), did(&[]));
    assert_eq!(hears(&mut r, &sig("remind", "c"), t), did(&[]));
    // Closed by its owner, before anybody here touched it.
    hears(&mut r, &sig("remind", "d"), t);
    assert_eq!(hears(&mut r, &sig("ring_over", "d"), t), did(&["hide"]));
    assert!(r.answered(&format!("{THERE} d"), false).is_empty());
}

#[test]
fn what_is_not_shown() {
    let t = Instant::now();
    let mut r = Reminders::default();
    let stranger = Signal {
        from: "assist_satellite.stranger".into(),
        ..sig("remind", "c")
    };
    assert_eq!(hears(&mut r, &stranger, t), did(&["ask rooms"]));
    let empty = Signal {
        text: String::new(),
        ..sig("remind", "c")
    };
    assert_eq!(hears(&mut r, &empty, t), did(&[]));
    for n in 0..FAR_MAX {
        hears(&mut r, &sig("remind", &n.to_string()), t);
    }
    assert_eq!(hears(&mut r, &sig("remind", "more"), t), did(&[]));
    // The bells' own.
    for kind in ["rings", "stop", "ring_over", "timer"] {
        assert_eq!(hears(&mut r, &sig(kind, "x"), t), None);
    }
}
