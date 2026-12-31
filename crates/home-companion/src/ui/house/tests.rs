// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;

#[test]
fn the_pop_up_splits_name_and_state() {
    assert_eq!(split_line("Luce cucina: spento"), ("Luce cucina", "spento"));
    assert_eq!(split_line("Fatto"), ("Fatto", ""));
}

#[test]
fn an_undo_pops_up_first_then_the_card_stays() {
    let t0 = Instant::now();
    let mut c = HouseCards::default();
    c.changed(7, "Luce soggiorno: spenta".into(), true, t0);
    assert!(c.popup());
    assert_eq!(c.popup_left(t0), 1.0);
    assert!((c.popup_left(t0 + UNDO_POPUP / 2) - 0.5).abs() < 0.01);
    // After 5 s the pop-up goes, the card stays until 20 s.
    assert!(c.tick(t0 + UNDO_POPUP, 0.0));
    assert!(!c.popup() && c.done.is_some());
    assert!(!c.tick(t0 + UNDO_POPUP + Duration::from_secs(1), 0.0));
    assert!(c.tick(t0 + DONE_CARD, 0.0));
    assert!(c.done.is_none());
    // OK closes the pop-up only; without an Undo there is no pop-up.
    let t0 = t0 + DONE_CARD;
    c.changed(8, "x".into(), true, t0);
    assert!(c.close_popup() && !c.popup() && c.done.is_some());
    assert!(!c.close_popup());
    c.changed(9, "y".into(), false, t0 + GROUP * 2);
    assert!(!c.popup());
    assert_eq!(c.popup_left(t0), 0.0);
}

#[test]
fn commands_close_together_are_one_card_with_one_undo() {
    let t0 = Instant::now();
    let s = Duration::from_millis(70);
    let mut c = HouseCards::default();
    assert!(!c.changed(1, "Soggiorno SX: spento".into(), true, t0));
    assert!(c.changed(2, "Soggiorno centro: spento".into(), true, t0 + s));
    assert!(c.changed(3, "Piantana: spento".into(), true, t0 + s * 2));
    let d = c.done.clone().unwrap();
    let more = "{name} e altri {n}";
    assert_eq!(
        d.texts(more, "e altri {n}"),
        (
            "Soggiorno SX e altri 2: spento".to_string(),
            "Soggiorno SX\nSoggiorno centro\nPiantana".to_string(),
            "spento".to_string()
        )
    );
    // States that differ: no state; four names: two, then "and 2 more".
    c.changed(4, "Tenda: aperto".into(), true, t0 + s * 3);
    let t = c.done.as_ref().unwrap().texts(more, "e altri {n}");
    assert_eq!(t.2, "");
    assert_eq!(t.1, "Soggiorno SX\nSoggiorno centro\ne altri 2");
    assert_eq!(c.undo(), Some([1, 2, 3, 4].map(Command::Ran).to_vec()));
    // Far apart, or one with Undo and one without: two cards (the newer replaces).
    c.changed(5, "a: spento".into(), true, t0);
    assert!(!c.changed(6, "b: spento".into(), true, t0 + GROUP * 2));
    assert!(!c.changed(7, "c: acceso".into(), false, t0 + GROUP * 2));
    assert_eq!(c.done.as_ref().unwrap().commands, [Command::Ran(7)]);
    assert_eq!(
        c.done.as_ref().unwrap().texts("x", "y"),
        ("c: acceso".into(), "c".into(), "acceso".into())
    );
}

fn it(k: &str) -> Option<String> {
    match k {
        "house_state_off" => Some("spenta".into()),
        "house_state_on" => Some("accesa".into()),
        "house_state_closed" => Some("chiusa".into()),
        "house_done" => Some("fatto".into()),
        _ => None,
    }
}

#[test]
fn done_card_goes_after_its_time() {
    let t0 = Instant::now();
    let mut c = HouseCards::default();
    // (No Undo here: no pop-up going away at 5 s.)
    c.changed(41, "Kitchen light: off".into(), false, t0);
    assert!(!c.tick(t0 + Duration::from_secs(19), 0.0));
    assert!(c.done.is_some());
    assert!(c.tick(t0 + DONE_CARD, 0.0));
    assert!(c.done.is_none());
    // A newer one replaces it, and starts its own time.
    c.changed(41, "a".into(), true, t0);
    c.changed(42, "b".into(), false, t0 + Duration::from_secs(5));
    assert!(!c.tick(t0 + Duration::from_secs(24), 0.0));
    assert_eq!(c.done.as_ref().unwrap().commands, [Command::Ran(42)]);
}

#[test]
fn undo_only_when_offered() {
    let t0 = Instant::now();
    let mut c = HouseCards::default();
    c.changed(7, "x".into(), false, t0);
    assert_eq!(c.undo(), None);
    assert!(c.done.is_some(), "a card without Undo stays");
    c.changed(8, "y".into(), true, t0);
    assert_eq!(c.undo(), Some(vec![Command::Ran(8)]));
    assert!(c.done.is_none());
    assert_eq!(c.undo(), None);
}

/// A command for later has the same card: its Undo cancels it, and it goes when it is
/// cancelled another way. It never joins the card of one that ran.
#[test]
fn a_command_for_later_has_the_same_card() {
    let t0 = Instant::now();
    let s = Duration::from_millis(70);
    let mut c = HouseCards::default();
    c.changed(1, "Hall light: off".into(), true, t0);
    assert!(!c.done.as_ref().unwrap().for_later());
    assert!(!c.scheduled("a".into(), "Lamp off: tomorrow 8:00".into(), false, t0 + s));
    assert!(c.scheduled("b".into(), "Fan off: tomorrow 8:00".into(), true, t0 + s));
    let d = c.done.clone().unwrap();
    assert!(d.for_later() && c.popup());
    assert_eq!(
        d.texts("{name} and {n} more", "and {n} more").0,
        "Lamp off and 1 more: tomorrow 8:00"
    );
    assert!(c.unscheduled("a"));
    assert!(!c.unscheduled("a"), "once");
    let b = Command::Later {
        id: "b".into(),
        pin: true,
    };
    assert_eq!(c.done.as_ref().unwrap().commands, vec![b.clone()]);
    assert_eq!(c.done.as_ref().unwrap().lines, ["Fan off: tomorrow 8:00"]);
    assert_eq!(c.clone().undo(), Some(vec![b]));
    assert!(c.unscheduled("b"));
    assert!(c.done.is_none() && !c.popup());
}

/// A yes to a command for later takes Home Assistant many seconds: the window works until the
/// brain closes it, past the question's own time; a brain that goes away closes it at once.
#[test]
fn a_yes_works_as_long_as_it_takes() {
    let t0 = Instant::now();
    let yes = |c: &mut HouseCards| {
        assert!(c.confirm(42, "At 8?".into(), vec![], 1010, false, 1000.0));
        c.takes_long(42);
        let _ = c.take_closed();
        assert_eq!(c.answer(1009.0, true), Some(42));
    };
    let mut c = HouseCards::default();
    yes(&mut c);
    assert!(!c.tick(t0, 1009.0 + WORKING_WAIT_S - 0.1));
    assert!(!c.scheduled("a".into(), "Lamp off: tomorrow 8:00".into(), false, t0));
    assert!(c.confirm_done(42, Some(true), "screen", vec![], t0));
    assert!(c.popup_from_ask(), "the same window goes on");
    assert_eq!(c.cancel(0), Cancel::Undo);

    let mut c = HouseCards::default();
    yes(&mut c);
    assert!(c.tick(t0, 1009.0 + WORKING_WAIT_S), "not for ever");
    // A spoken yes: from its seconds on.
    let mut c = HouseCards::default();
    ask(&mut c, 43);
    c.takes_long(43);
    c.pending(43, 1_990_000);
    assert!(!c.tick(t0, 2000.0));
    assert!(c.tick(t0, 1990.0 + WORKING_WAIT_S));

    let mut c = HouseCards::default();
    ask(&mut c, 44);
    c.brain_gone();
    assert!(c.ask.is_some(), "not answered yet: it may be back");
    let _ = c.answer(1001.0, true);
    c.brain_gone();
    assert!(c.ask.is_none());
    assert_eq!(c.take_closed().map(|x| x.via), Some("brain".into()));
}

/// An appointment cannot be put back: Cancel only while a no is still in time.
#[test]
fn no_cancel_for_what_cannot_be_put_back() {
    let t0 = Instant::now();
    let mut c = HouseCards::default();
    ask(&mut c, 50);
    c.takes_long(50);
    c.for_good(50);
    c.pending(50, 1_002_000);
    assert!(c.ask.as_ref().unwrap().can_cancel(1_001_999));
    assert!(!c.tick(t0, 1001.9));
    assert!(c.tick(t0, 1002.0), "the button goes: drawn again");
    assert!(!c.tick(t0, 1002.1), "once");
    assert_eq!(c.cancel(1_002_100), Cancel::Nothing);
    assert!(!c.clone().ask.unwrap().can_cancel(1_002_100));
    let mut c = HouseCards::default();
    ask(&mut c, 51);
    c.for_good(51);
    c.pending(51, 1_002_000);
    assert_eq!(c.cancel(1_001_000), Cancel::No(51), "in time");
    // Touched: it is written at once.
    let mut c = HouseCards::default();
    ask(&mut c, 52);
    c.for_good(52);
    assert_eq!(c.answer(1001.0, true), Some(52));
    assert_eq!(c.cancel(1_001_001), Cancel::Nothing);
    // A command has its Cancel to the end.
    let mut c = HouseCards::default();
    ask(&mut c, 53);
    assert_eq!(c.answer(1001.0, true), Some(53));
    assert!(c.ask.as_ref().unwrap().can_cancel(1_005_000));
    assert_eq!(c.cancel(1_005_000), Cancel::Later);
}

/// A yes to a command for now is carried out in a moment: as before there were any for later.
#[test]
fn a_yes_for_now_does_not_wait_long() {
    let t0 = Instant::now();
    let mut c = HouseCards::default();
    ask(&mut c, 42);
    let _ = c.answer(1001.0, true);
    assert!(!c.tick(t0, 1001.0 + TAPPED_WAIT_S - 0.1));
    assert!(c.tick(t0, 1001.0 + TAPPED_WAIT_S));
    assert_eq!(c.take_closed().map(|x| x.via), Some("screen".into()));
    // A spoken one: until the question's own time.
    ask(&mut c, 43);
    c.pending(43, 1_002_000);
    assert!(!c.tick(t0, 1999.9));
    assert!(c.tick(t0, 2000.0));
}

/// Not made after a yes: said on its own card, no "not done" line next to it.
#[test]
fn a_command_for_later_not_made_is_told_once() {
    let t0 = Instant::now();
    let mut c = HouseCards::default();
    ask(&mut c, 42);
    let _ = c.answer(1001.0, true);
    c.not_scheduled();
    ask(&mut c, 42);
    c.confirm_done(42, Some(true), "screen", vec!["Lamp: not done".into()], t0);
    assert!(c.done.is_none() && c.ask.is_none());
    // The next question is another matter.
    ask(&mut c, 43);
    let _ = c.answer(1001.0, true);
    c.confirm_done(43, Some(true), "screen", vec!["Lamp: not done".into()], t0);
    assert!(c.done.is_some());
}

fn ask(c: &mut HouseCards, id: i64) -> bool {
    c.confirm(
        id,
        "Chiudo?".into(),
        vec!["Tapparella".into()],
        2000,
        false,
        1000.0,
    )
}

/// Whether to cancel: the question has the names of a few; of many, the others are under it,
/// as long as they leave room for its buttons.
#[test]
fn a_question_whether_to_cancel_lists_what_it_does_not_name() {
    let line = |n: usize, pin: bool| {
        let mut c = HouseCards::default();
        let names = (1..=n).map(|i| i.to_string()).collect();
        assert!(c.confirm(42, "Remove?".into(), names, 1030, pin, 1000.0));
        c.cancels(42);
        let a = c.ask.unwrap();
        assert!(a.cancels);
        a.names_rest("and {n} more")
    };
    assert_eq!(line(1, false), "");
    assert_eq!(line(3, false), "");
    assert_eq!(line(4, false), "3, 4");
    assert_eq!(line(7, false), "3, 4, 5, 6, 7");
    assert_eq!(line(20, false), "3, 4, 5, 6 and 14 more");
    assert_eq!(line(20, true), "");
}

#[test]
fn a_question_that_needs_the_pin_takes_no_plain_yes() {
    let mut c = HouseCards::default();
    let confirm = |c: &mut HouseCards| {
        assert!(c.confirm(42, "Turn it off?".into(), vec![], 1060, true, 1000.0));
    };
    confirm(&mut c);
    assert_eq!(c.answer(1001.0, true), None);
    assert!(!c.ask.as_ref().unwrap().working());
    assert_eq!(c.pin_answer(41, 1001.0), None, "another question's PIN");
    // The brain's replay keeps it so, and Cancel is a No.
    confirm(&mut c);
    assert_eq!(c.answer(1002.0, false), Some(42));
    assert_eq!(c.pin_answer(42, 1002.0), None, "answered already");
    c.confirm_done(42, Some(false), "screen", vec![], Instant::now());
    confirm(&mut c);
    assert_eq!(c.pin_answer(42, 1003.0), Some(42));
    assert!(c.ask.as_ref().unwrap().working());
    // Where no PIN is asked, none is taken.
    let mut c = HouseCards::default();
    assert!(ask(&mut c, 43));
    assert_eq!(c.pin_answer(43, 1001.0), None);
    assert_eq!(c.answer(1001.0, true), Some(43));
}

#[test]
fn ask_expires_and_counts_down() {
    let t0 = Instant::now();
    let mut c = HouseCards::default();
    assert!(c.confirm(42, "Close the blind?".into(), vec![], 1030, false, 1000.0));
    assert_eq!(c.ask_left(1000.0), 1.0);
    assert!((c.ask_left(1015.0) - 0.5).abs() < 1e-6);
    assert!(!c.tick(t0, 1029.9));
    // The safety net: closed at expires_at (the brain died), the core told so.
    assert!(c.tick(t0, 1030.0));
    assert!(c.ask.is_none());
    assert_eq!(
        c.take_closed(),
        Some(Closed {
            id: 42,
            yes: None,
            via: "screen".into()
        })
    );
    assert_eq!(c.take_closed(), None, "once");
    assert_eq!(c.ask_left(1031.0), 0.0);
    // Already over when it arrives: nothing.
    assert!(!c.confirm(43, "late".into(), vec![], 999, false, 1000.0));
    assert!(c.ask.is_none());
}

#[test]
fn confirm_done_closes_only_its_own() {
    let t0 = Instant::now();
    let mut c = HouseCards::default();
    ask(&mut c, 42);
    assert!(
        !c.confirm_done(41, None, "timeout", vec![], t0),
        "another question"
    );
    assert!(c.ask.is_some());
    // A newer question replaced 42: 42's end leaves it.
    ask(&mut c, 43);
    assert_eq!(
        c.take_closed().map(|x| (x.id, x.via)),
        Some((42, "replaced".into()))
    );
    assert!(!c.confirm_done(42, None, "replaced", vec![], t0));
    assert!(c.confirm_done(43, Some(false), "voice_reflex", vec![], t0));
    assert!(c.ask.is_none());
    assert_eq!(
        c.take_closed(),
        Some(Closed {
            id: 43,
            yes: Some(false),
            via: "voice_reflex".into()
        })
    );
    assert!(!c.confirm_done(43, Some(false), "voice_reflex", vec![], t0));
}

/// C24: a tap marks the card (later taps ignored) and it stays until the brain's
/// `confirm_done`; without one it closes 3 s after the tap.
#[test]
fn a_tap_marks_the_card_until_the_brain_closes_it() {
    let t0 = Instant::now();
    let mut c = HouseCards::default();
    assert_eq!(c.answer(1000.0, true), None, "nothing to answer");
    ask(&mut c, 42);
    assert_eq!(c.answer(1001.0, true), Some(42));
    assert_eq!(c.answer(1001.5, false), None, "one tap only");
    assert!(c.ask.is_some(), "still on screen after the tap");
    assert!(
        c.ask.as_ref().unwrap().working(),
        "a touched yes works at once"
    );
    assert!(!c.tick(t0, 1003.9));
    assert!(c.confirm_done(42, Some(true), "screen", vec![], t0));
    assert!(c.ask.is_none());
    // No confirm_done: 3 s after the tap it goes by itself.
    ask(&mut c, 44);
    let _ = c.take_closed();
    assert_eq!(c.answer(1010.0, false), Some(44));
    assert!(!c.ask.as_ref().unwrap().working(), "a no does not work");
    assert!(!c.tick(t0, 1012.9));
    assert!(c.tick(t0, 1013.0));
    assert_eq!(c.take_closed().map(|x| (x.id, x.yes)), Some((44, None)));
}

/// A spoken yes makes the window work ("Doing it…", Cancel); the brain's replay keeps it;
/// a tap on the old Yes/No no longer answers.
#[test]
fn a_spoken_yes_works_until_the_brain_closes_it() {
    let t0 = Instant::now();
    let mut c = HouseCards::default();
    assert!(!c.pending(42, 5000), "no question on screen");
    ask(&mut c, 42);
    assert!(!c.ask.as_ref().unwrap().working());
    assert!(!c.pending(41, 5000), "another question");
    assert!(c.pending(42, 5000));
    assert!(c.ask.as_ref().unwrap().working());
    assert_eq!(c.answer(1001.0, false), None, "Yes/No are gone");
    ask(&mut c, 42);
    assert!(c.ask.as_ref().unwrap().working(), "the replay keeps it");
    assert!(c.confirm_done(42, Some(true), "voice_reflex", vec![], t0));
    assert!(c.ask.is_none());
}

/// One window from the yes on: Cancel within the spoken yes's seconds is a no; later it
/// undoes what is done as soon as it is here; the done goes on in the question's window.
#[test]
fn one_window_from_the_yes_to_the_done() {
    let t0 = Instant::now();
    let mut c = HouseCards::default();
    assert_eq!(c.cancel(1000), Cancel::Nothing, "nothing on screen");
    ask(&mut c, 42);
    assert_eq!(c.cancel(1000), Cancel::Nothing, "no Cancel before the yes");
    c.pending(42, 5000);
    assert_eq!(c.cancel(4999), Cancel::No(42), "within the seconds: a no");
    assert_eq!(c.cancel(4999), Cancel::Nothing, "once");

    // The seconds are over: Cancel waits for the done, which is undone at once.
    let mut c = HouseCards::default();
    ask(&mut c, 43);
    c.pending(43, 5000);
    assert_eq!(c.cancel(5000), Cancel::Later);
    assert_eq!(c.cancel(5001), Cancel::Nothing, "already asked");
    assert!(!c.changed(7, "Tapparella: Ho chiuso".into(), true, t0));
    assert!(c.done.as_ref().unwrap().from_ask);
    assert!(c.take_undo_now());
    assert!(!c.take_undo_now(), "once");

    // A touched yes, the done, then Cancel: the done's own undo.
    let mut c = HouseCards::default();
    ask(&mut c, 44);
    assert_eq!(c.answer(1000.0, true), Some(44));
    c.changed(8, "Tapparella: Ho chiuso".into(), true, t0);
    assert!(c.confirm_done(44, Some(true), "screen", vec![], t0));
    assert!(c.popup_from_ask());
    assert!(!c.take_undo_now());
    assert_eq!(c.cancel(1001), Cancel::Undo);

    // The done a moment after its question closed still goes on in its window.
    let mut c = HouseCards::default();
    ask(&mut c, 45);
    c.pending(45, 5000);
    assert_eq!(c.cancel(6000), Cancel::Later);
    assert!(c.confirm_done(45, Some(true), "voice_reflex", vec![], t0));
    c.changed(
        9,
        "Tapparella: Ho chiuso".into(),
        true,
        t0 + Duration::from_secs(1),
    );
    assert!(c.popup_from_ask());
    assert!(c.take_undo_now());

    // A light with no question: its own pop-up, as before.
    let mut c = HouseCards::default();
    c.changed(10, "Luce: spenta".into(), true, t0);
    assert!(c.popup() && !c.popup_from_ask());
    assert_eq!(c.cancel(1000), Cancel::Nothing);
}

/// C24: a new subscription forgets the question; the brain's replay brings it back.
#[test]
fn a_new_subscription_clears_and_the_replay_restores() {
    let mut c = HouseCards::default();
    ask(&mut c, 42);
    c.clear_question();
    assert!(c.ask.is_none());
    assert_eq!(
        c.take_closed().map(|x| (x.id, x.via)),
        Some((42, "brain".into()))
    );
    assert!(ask(&mut c, 42));
    assert_eq!(c.ask.as_ref().map(|a| a.id), Some(42));
    c.clear_question();
    c.clear_question();
    assert_eq!(c.take_closed().map(|x| x.id), Some(42));
    assert_eq!(c.take_closed(), None);
}

/// C24: several names under the question; after a yes the ones that failed stay as a card
/// without Undo.
#[test]
fn names_and_failed_lines() {
    let t0 = Instant::now();
    let mut c = HouseCards::default();
    c.confirm(
        42,
        "Chiudo 2 tapparelle?".into(),
        vec!["Tapparella sinistra".into(), "Tapparella destra".into()],
        2000,
        false,
        1000.0,
    );
    assert_eq!(
        c.ask.as_ref().unwrap().names_line(),
        "Tapparella sinistra, Tapparella destra"
    );
    ask(&mut c, 43);
    assert_eq!(
        c.ask.as_ref().unwrap().names_line(),
        "",
        "one name: in the question"
    );
    assert!(c.confirm_done(
        43,
        Some(true),
        "screen",
        vec!["Tapparella: non riuscito".into()],
        t0
    ));
    let d = c.done.clone().expect("a card for what failed");
    assert_eq!(d.lines, vec!["Tapparella: non riuscito".to_string()]);
    assert!(!d.undo && !c.popup());
    // A no: no card.
    let mut c = HouseCards::default();
    ask(&mut c, 44);
    c.confirm_done(44, Some(false), "screen", vec!["x".into()], t0);
    assert!(c.done.is_none());
}

#[test]
fn the_done_line() {
    assert_eq!(
        done_line("Luce cucina", Some("off"), "turn_off", &it),
        "Luce cucina: spenta"
    );
    // No state yet: the service tells.
    assert_eq!(
        done_line("Luce cucina", None, "turn_on", &it),
        "Luce cucina: accesa"
    );
    assert_eq!(
        done_line("Tapparella", None, "close_cover", &it),
        "Tapparella: chiusa"
    );
    // A state the locale has no word for: as Home Assistant says it.
    assert_eq!(
        done_line("Termostato", Some("heat"), "set_hvac_mode", &it),
        "Termostato: heat"
    );
    assert_eq!(
        done_line("Scena", None, "turn_on_scene", &it),
        "Scena: fatto"
    );
    assert_eq!(done_line("", Some("off"), "turn_off", &it), "spenta");
    let created = |k: &str| (k == "house_state_created").then(|| "aggiunto".to_string());
    assert_eq!(
        done_line("Dentista", None, "create_event", &created),
        "Dentista: aggiunto"
    );
}

#[test]
fn dnd_until_and_off() {
    let mut d = Dnd::default();
    assert!(!d.active(100));
    d.set(Some(200));
    assert!(d.active(100) && d.active(199));
    assert!(!d.expire(199));
    assert!(!d.active(200));
    assert!(d.expire(200));
    assert_eq!(d.until(), None);
    assert!(!d.expire(300), "once");
    d.set(Some(500));
    d.set(None);
    assert!(!d.active(100));
}

#[test]
fn next_morning() {
    // 2026-11-03 14:25 UTC, in UTC: 07:00 the next day.
    let now = 1_793_715_900;
    let day = 1_793_664_000; // 2026-11-03 00:00 UTC
    assert_eq!(next_hour(now, 0, 7), day + 86_400 + 7 * 3600);
    // Before 7 in the morning: today's.
    assert_eq!(next_hour(day + 3600, 0, 7), day + 7 * 3600);
    // Exactly 7: tomorrow's.
    assert_eq!(next_hour(day + 7 * 3600, 0, 7), day + 86_400 + 7 * 3600);
    // In Rome (UTC+1): 07:00 local = 06:00 UTC.
    assert_eq!(next_hour(now, 3600, 7), day + 86_400 + 6 * 3600);
}

#[test]
fn what_rows_have_the_name() {
    let w = |k: &str| match k {
        "what_time" => "Tempo".to_string(),
        "what_time_say" => "Che ore sono? | Timer di 5 minuti".to_string(),
        "what_screen_say" => "{name}, spegni lo schermo".to_string(),
        "what_quote" => "«{s}»".to_string(),
        k => k.to_string(),
    };
    let r = what_rows(&w, "Alfred");
    assert_eq!(r.len(), WHAT_GROUPS.len());
    assert_eq!(
        r[0],
        (
            "timer".to_string(),
            "Tempo".to_string(),
            "«Che ore sono?»   «Timer di 5 minuti»".to_string()
        )
    );
    assert_eq!(r[6].2, "«Alfred, spegni lo schermo»");
}
