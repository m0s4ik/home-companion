// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;

const ME: &str = "assist_satellite.here";
const THERE: &str = "assist_satellite.there";
const TWIN: &str = "assist_satellite.there_too";
const STRANGER: &str = "assist_satellite.stranger";

fn rooms() -> Vec<Peer> {
    vec![Peer {
        entities: vec![THERE.into(), TWIN.into()],
        name: "Kitchen".into(),
    }]
}

fn around(rooms: &[Peer]) -> Around<'_> {
    Around {
        me: ME,
        rooms,
        held: false,
        dnd: false,
        far: 0,
        fell_back: false,
    }
}

fn sig(kind: &str, call: &str) -> Signal {
    Signal {
        kind: kind.into(),
        call: call.into(),
        from: THERE.into(),
        from_name: "Whatever".into(),
        to: vec![ME.into()],
        seconds: 600,
        text: "Pasta".into(),
        ..Default::default()
    }
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// What is done, short: a signal is "kind→who", with its seconds.
fn short(what: &[Do]) -> Vec<String> {
    what.iter()
        .map(|d| match d {
            Do::Signal {
                kind, to, seconds, ..
            } => {
                let to: Vec<&str> = (to.iter())
                    .map(|t| t.trim_start_matches("assist_satellite."))
                    .collect();
                let s = match seconds {
                    0 => String::new(),
                    s => format!(" {s}"),
                };
                format!("{kind}→{}{s}", to.join("+"))
            }
            Do::Take { room, seconds, .. } => format!("take {seconds} of {room}"),
            Do::Here { seconds, asked, .. } => format!("here {seconds} of {asked}"),
            Do::Told { there, .. } => format!("told {}", if *there { "there" } else { "here" }),
            Do::Sure { .. } => "sure".into(),
            Do::Drop { .. } => "drop".into(),
            Do::Silence { id } => format!("silence {id}"),
            Do::AskRooms => "ask rooms".into(),
            d => unreachable!("{d:?} is a reminder's"),
        })
        .collect()
}

fn asked(t: Instant) -> Bells {
    let mut b = Bells::default();
    let out = b.ask(7, "c".into(), vec![THERE.into()], 600, None, t);
    assert_eq!(short(&out), ["timer→there 600"]);
    b
}

/// One with a call was asked for by the kitchen.
fn bell(id: &str, call: Option<&str>) -> Bell {
    Bell {
        id: id.into(),
        call: call.map(String::from),
        asked_by: call.map(|_| THERE.into()),
        name: "Pasta".into(),
    }
}

#[test]
fn the_other_room_takes_the_timer() {
    let (t, r) = (Instant::now(), rooms());
    let mut b = asked(t);
    let out = b.signal(&sig("timer_set", "c"), around(&r), t + ms(300));
    assert_eq!(short(&out), ["told there", "kept→there"]);
    assert!(b.deadline().is_none(), "nothing more to wait for");
    // Its `kept` was lost: it asks again, and hears the same.
    let out = b.signal(&sig("timer_set", "c"), around(&r), t + ms(9_000));
    assert_eq!(short(&out), ["kept→there"]);
}

#[test]
fn without_an_answer_the_timer_is_here_and_a_late_one_is_called_off() {
    let (t, r) = (Instant::now(), rooms());
    let mut b = asked(t);
    assert!(b.tick(t + ms(2_000)).is_empty());
    assert_eq!(short(&b.tick(t + ms(2_200))), ["timer→there 598"]);
    assert_eq!(short(&b.tick(t + ms(4_400))), ["timer→there 596"]);
    assert!(b.tick(t + ms(4_900)).is_empty());
    assert_eq!(
        short(&b.tick(t + ms(5_000))),
        ["here 595 of 600", "timer_cancel→there", "told here"]
    );
    assert!(b.tick(t + ms(60_000)).is_empty());
    // However late, and however often: never two.
    for at in [5_100, 20_000, 400_000] {
        let out = b.signal(&sig("timer_set", "c"), around(&r), t + ms(at));
        assert_eq!(short(&out), ["timer_cancel→there"]);
    }
    // Even if it only hears of it when it rings there; and no card for that.
    let out = b.signal(&sig("rings", "c"), around(&r), t + ms(600_000));
    assert_eq!(short(&out), ["timer_cancel→there"]);
    assert!(b.view().is_none());
}

#[test]
fn of_two_satellites_in_the_room_one_keeps_it() {
    let (t, r) = (Instant::now(), rooms());
    let mut b = Bells::default();
    b.ask(7, "c".into(), vec![THERE.into(), TWIN.into()], 60, None, t);
    let twin = Signal {
        from: TWIN.into(),
        ..sig("timer_set", "c")
    };
    let out = b.signal(&twin, around(&r), t);
    assert_eq!(
        short(&out),
        ["timer_cancel→there", "told there", "kept→there_too"]
    );
    let out = b.signal(&sig("timer_set", "c"), around(&r), t);
    assert_eq!(short(&out), ["timer_cancel→there"]);
}

#[test]
fn after_a_restart_the_asking_device_still_knows_whose_it_is() {
    let (t, r) = (Instant::now(), rooms());
    let here = Around {
        fell_back: true,
        ..around(&r)
    };
    let out = Bells::default().signal(&sig("timer_set", "c"), here, t);
    assert_eq!(short(&out), ["timer_cancel→there"]);
    let out = Bells::default().signal(&sig("timer_set", "c"), around(&r), t);
    assert_eq!(short(&out), ["kept→there"]);
}

#[test]
fn a_timer_asked_twice_is_one() {
    let (t, r) = (Instant::now(), rooms());
    let mut b = Bells::default();
    let out = b.signal(&sig("timer", "c"), around(&r), t);
    assert_eq!(short(&out), ["take 600 of Kitchen", "timer_set→there"]);
    let out = b.signal(&sig("timer", "c"), around(&r), t + ms(2_200));
    assert_eq!(short(&out), ["timer_set→there"]);
    // Not sure yet: it asks, ever more slowly.
    assert_eq!(short(&b.tick(t + ms(3_000))), ["timer_set→there"]);
    assert!(b.tick(t + ms(5_000)).is_empty());
    assert_eq!(short(&b.tick(t + ms(13_000))), ["timer_set→there"]);
    let out = b.signal(&sig("kept", "c"), around(&r), t + ms(14_000));
    assert_eq!(short(&out), ["sure"]);
    assert!(b.deadline().is_none());
    // Once sure, nobody calls it off.
    let out = b.signal(&sig("timer_cancel", "c"), around(&r), t + ms(15_000));
    assert!(out.is_empty());
}

#[test]
fn called_off_before_or_after_it_came() {
    let (t, r) = (Instant::now(), rooms());
    let mut b = Bells::default();
    b.signal(&sig("timer", "c"), around(&r), t);
    // Only by who asked for it.
    let twin = Signal {
        from: TWIN.into(),
        ..sig("timer_cancel", "c")
    };
    assert!(b.signal(&twin, around(&r), t).is_empty());
    let out = b.signal(&sig("timer_cancel", "c"), around(&r), t);
    assert_eq!(short(&out), ["drop"]);
    assert!(b.signal(&sig("timer", "c"), around(&r), t).is_empty());
    assert!(b.deadline().is_none());
    // The other way round.
    let later = t + ms(5_000);
    assert!(
        b.signal(&sig("timer_cancel", "d"), around(&r), later)
            .is_empty()
    );
    assert!(b.signal(&sig("timer", "d"), around(&r), later).is_empty());
}

#[test]
fn the_limits_of_what_the_others_may_ask() {
    let (t, r) = (Instant::now(), rooms());
    let long = |seconds| Signal {
        seconds,
        ..sig("timer", "c")
    };
    let take = |s: &Signal, is: Around| !Bells::default().signal(s, is, t).is_empty();
    assert!(!take(&long(0), around(&r)) && !take(&long(86_401), around(&r)));
    assert!(take(&long(1), around(&r)) && take(&long(86_400), around(&r)));
    let many = |far| Around { far, ..around(&r) };
    assert!(take(&long(60), many(7)) && !take(&long(60), many(8)));
    // One each two seconds: the others are asked again by who wants them.
    let mut b = Bells::default();
    assert_eq!(b.signal(&sig("timer", "a"), around(&r), t).len(), 2);
    assert!(b.signal(&sig("timer", "b"), around(&r), t).is_empty());
    let out = b.signal(&sig("timer", "b"), around(&r), t + ms(2_200));
    assert_eq!(out.len(), 2);
    // Held to its own room, or not to be disturbed: a timer is set all the same.
    for (held, dnd) in [(true, false), (false, true)] {
        let is = Around {
            held,
            dnd,
            ..around(&r)
        };
        assert!(take(&long(60), is));
    }
}

#[test]
fn only_satellites_of_known_rooms_are_heard() {
    let (t, r) = (Instant::now(), rooms());
    let mut b = Bells::default();
    b.ringing(vec![bell("local-1", None)], &r, || "x".into());
    for kind in [
        "timer",
        "timer_set",
        "timer_cancel",
        "kept",
        "rings",
        "ring_over",
        "stop",
    ] {
        assert!(Bells::theirs(kind));
        let s = Signal {
            from: STRANGER.into(),
            ..sig(kind, "x")
        };
        assert_eq!(short(&b.signal(&s, around(&r), t)), ["ask rooms"], "{kind}");
    }
    assert!(b.view().is_none());
    // Nor one for somebody else, without a call, or its own coming back.
    let others = Signal {
        to: vec![STRANGER.into()],
        ..sig("timer", "c")
    };
    let mine = Signal {
        from: ME.into(),
        ..sig("timer", "c")
    };
    for s in [others, mine, sig("timer", "")] {
        assert!(b.signal(&s, around(&r), t).is_empty());
    }
}

#[test]
fn stop_is_only_for_an_announced_bell_that_still_rings() {
    let (t, r) = (Instant::now(), rooms());
    let mut b = Bells::default();
    // A timer that runs here, asked for by that very room: not one of these.
    b.signal(&sig("timer", "c"), around(&r), t);
    let out = b.signal(&sig("stop", "c"), around(&r), t);
    assert_eq!(short(&out), ["ring_over→there"], "its card is to close");
    let on = vec![bell("local-1", Some("c"))];
    let out = b.ringing(on.clone(), &r, || unreachable!());
    assert_eq!(short(&out), ["rings→there", "rings→there_too"]);
    assert!(b.ringing(on, &r, || unreachable!()).is_empty(), "said once");
    let out = b.signal(&sig("stop", "c"), around(&r), t);
    assert_eq!(short(&out), ["silence local-1"]);
    let out = b.ringing(vec![], &r, || unreachable!());
    assert_eq!(short(&out), ["ring_over→there+there_too"]);
    let out = b.signal(&sig("stop", "c"), around(&r), t);
    assert_eq!(short(&out), ["ring_over→there"]);
}

#[test]
fn only_who_asked_for_it_hears_its_name() {
    let r = rooms();
    let mut b = Bells::default();
    let out = b.ringing(
        vec![bell("own", None), bell("theirs", Some("c"))],
        &r,
        || "x".into(),
    );
    let texts: Vec<(&str, &str, usize)> = (out.iter())
        .map(|d| match d {
            Do::Signal { why, text, to, .. } => (*why, text.as_str(), to.len()),
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(texts, [("", "", 2), ("asked", "Pasta", 1), ("", "", 1)]);
}

#[test]
fn in_the_dark_only_what_was_asked_for_here_has_a_card() {
    let (t, r) = (Instant::now(), rooms());
    let mut b = Bells::default();
    let asked = Signal {
        why: "asked".into(),
        ..sig("rings", "a")
    };
    b.signal(&asked, around(&r), t);
    rings(&mut b, "c", t);
    assert_eq!(shown(&b), far(false, false));
    b.unseen();
    assert_eq!(shown(&b), far(true, false));
    b.unseen();
    assert!(b.view().is_some());
}

fn rings(b: &mut Bells, call: &str, t: Instant) {
    assert!(
        b.signal(&sig("rings", call), around(&rooms()), t)
            .is_empty()
    );
}

fn far(asked: bool, stopping: bool) -> Option<Shown> {
    Some(Shown::FarBell { asked, stopping })
}

fn shown(b: &Bells) -> Option<Shown> {
    b.view().map(|v| v.shown)
}

#[test]
fn the_card_of_a_bell_elsewhere() {
    let (t, r) = (Instant::now(), rooms());
    let mut b = Bells::default();
    rings(&mut b, "c", t);
    let v = b.view().unwrap();
    assert_eq!((v.name.as_str(), v.what.as_str()), ("Kitchen", "Pasta"));
    assert_eq!(short(&b.button(Button::No, t)), ["stop→there"]);
    assert_eq!(shown(&b), far(false, true));
    assert!(b.button(Button::No, t).is_empty(), "once is enough");
    assert_eq!(short(&b.tick(t + ms(2_000))), ["stop→there"]);
    // Another satellite cannot close it.
    let twin = Signal {
        from: TWIN.into(),
        ..sig("ring_over", "c")
    };
    b.signal(&twin, around(&r), t);
    assert!(b.view().is_some());
    b.signal(&sig("ring_over", "c"), around(&r), t);
    assert!(b.view().is_none());
    assert!(b.deadline().is_none());
}

#[test]
fn a_stop_that_does_not_arrive_is_said() {
    let t = Instant::now();
    let mut b = Bells::default();
    rings(&mut b, "c", t);
    b.button(Button::No, t);
    b.tick(t + ms(2_000));
    b.tick(t + ms(6_000));
    assert_eq!(shown(&b), Some(Shown::Failed(Why::Unreachable)));
    b.tick(t + ms(12_000));
    assert_eq!(shown(&b), None);
}

#[test]
fn a_card_has_an_end_of_its_own() {
    let t = Instant::now();
    let mut b = Bells::default();
    rings(&mut b, "c", t);
    b.tick(t + ms(599_000));
    assert!(b.view().is_some());
    assert_eq!(b.deadline(), Some(t + CARD));
    b.tick(t + CARD);
    assert!(b.view().is_none());
    // The cross closes the newest one; the other is still to be stopped.
    rings(&mut b, "d", t);
    rings(&mut b, "e", t);
    assert!(b.button(Button::Close, t).is_empty());
    assert!(matches!(&b.button(Button::No, t)[..], [Do::Signal { call, .. }] if call == "d"));
}

#[test]
fn no_card_when_held_to_its_room_or_not_to_be_disturbed() {
    let (t, r) = (Instant::now(), rooms());
    for (held, dnd) in [(true, false), (false, true)] {
        let mut b = Bells::default();
        let is = Around {
            held,
            dnd,
            ..around(&r)
        };
        assert!(b.signal(&sig("rings", "c"), is, t).is_empty());
        assert!(b.view().is_none());
        assert!(b.button(Button::No, t).is_empty(), "nothing to stop");
    }
    let mut b = Bells::default();
    rings(&mut b, "c", t);
    b.hide();
    assert!(b.view().is_none());
}

#[test]
fn a_timer_that_rings_there_was_taken_there() {
    let (t, r) = (Instant::now(), rooms());
    let mut b = asked(t);
    let out = b.signal(&sig("rings", "c"), around(&r), t + ms(1_500));
    assert_eq!(short(&out), ["told there", "kept→there"]);
    assert!(b.view().is_some());
}

#[test]
fn only_the_last_calls_are_remembered() {
    let mut c = Calls::default();
    for n in 0..KEPT + 1 {
        c.put(n.to_string(), n);
    }
    assert_eq!((c.get("0"), c.get("1")), (None, Some(&1)));
}
