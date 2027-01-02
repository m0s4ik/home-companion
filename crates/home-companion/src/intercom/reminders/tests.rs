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
    r.signal(sig, &is, DUE, t).map(|d| short(&d))
}

fn short(what: &[Do]) -> Vec<String> {
    what.iter()
        .map(|d| match d {
            Do::Signal {
                kind,
                why: "",
                text,
                ..
            } => match text.as_str() {
                "" => kind.to_string(),
                text => format!("{kind} «{text}»"),
            },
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
    assert_eq!(short(&r.tick(DUE, t + s(2))), ["remind «The oven»"]);
    assert_eq!(short(&r.tick(DUE, t + s(4))), ["remind «The oven»"]);
    assert_eq!(short(&r.tick(DUE, t + s(5))), ["here 5", "ring_over"]);
    assert!(r.deadline().is_none());
    // Too late: closed there.
    assert_eq!(
        hears(&mut r, &sig("remind_shown", CALL), t + s(9)),
        did(&["ring_over"])
    );
}

/// The network there is away for a while: shown once, and then in one place at a time.
#[test]
fn a_room_that_showed_it_may_be_away_for_a_while() {
    let t = Instant::now();
    let mut r = due(t);
    hears(&mut r, &sig("remind_shown", CALL), t);
    let mut out = vec![];
    for n in 0..200 {
        out.extend(short(&r.tick(DUE, t + s(n))));
    }
    assert!(out.iter().all(|d| d == "remind"), "no words: {out:?}");
    assert_eq!(out.len(), 9, "three rounds");
    // It was there all the time: as before.
    hears(&mut r, &sig("remind_shown", CALL), t + s(201));
    assert!(r.tick(DUE, t + s(210)).is_empty());
    // Away for good.
    let mut out = vec![];
    let mut at = 0;
    for n in 210..2000 {
        let d = short(&r.tick(DUE, t + s(n)));
        if d.iter().any(|d| d == "here 5") {
            at = n;
        }
        out.extend(d);
    }
    assert!((400..800).contains(&at), "{at}");
    let end = &out[out.len() - 2..];
    assert_eq!(end, ["here 5", "ring_over"]);
}

#[test]
fn what_was_taken_back_is_closed_and_may_still_be_done_there() {
    for (why, done) in [("", "done 5 false"), ("later", "done 5 true")] {
        let t = Instant::now();
        let mut r = due(t);
        r.tick(DUE, t + s(5));
        // Heard again, whatever it says: once.
        assert!(r.heard("assist_satellite.attic").is_empty());
        assert_eq!(short(&r.heard(THERE)), ["ring_over"]);
        assert!(r.heard(THERE).is_empty());
        let stop = Signal {
            why: why.into(),
            ..sig("stop", CALL)
        };
        // Nobody else can.
        let other = Signal {
            from: "assist_satellite.attic".into(),
            ..stop.clone()
        };
        assert_eq!(hears(&mut r, &other, t + s(8)), None);
        assert_eq!(hears(&mut r, &stop, t + s(9)), did(&[done, "ring_over"]));
        assert_eq!(hears(&mut r, &stop, t + s(9)), None);
    }
}

#[test]
fn its_words_are_sent_again_only_to_who_has_lost_them() {
    let t = Instant::now();
    let mut r = due(t);
    hears(&mut r, &sig("remind_shown", CALL), t);
    assert_eq!(short(&r.tick(DUE, t + s(60))), ["remind"]);
    let what = sig("remind_what", CALL);
    assert_eq!(hears(&mut r, &what, t + s(60)), did(&["remind «The oven»"]));
    let other = Signal {
        from: "assist_satellite.attic".into(),
        ..what.clone()
    };
    assert_ne!(hears(&mut r, &other, t), did(&["remind «The oven»"]));
    assert_eq!(hears(&mut r, &sig("remind_what", "no"), t), did(&[]));
    // The other side: it has started again.
    let empty = Signal {
        text: String::new(),
        ..sig("remind", "c")
    };
    let mut r = Reminders::default();
    assert_eq!(hears(&mut r, &empty, t), did(&["remind_what"]));
    assert_eq!(
        hears(&mut r, &sig("remind", "c"), t),
        did(&["show Kitchen: The oven", "remind_shown"])
    );
    assert_eq!(hears(&mut r, &empty, t), did(&["remind_shown"]));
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
    for n in 0..FAR_MAX {
        hears(&mut r, &sig("remind", &n.to_string()), t);
    }
    assert_eq!(hears(&mut r, &sig("remind", "more"), t), did(&[]));
    // The bells' own.
    for kind in ["rings", "stop", "ring_over", "timer"] {
        assert_eq!(hears(&mut r, &sig(kind, "x"), t), None);
    }
}
