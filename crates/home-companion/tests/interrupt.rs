// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The wake word while the character thinks or speaks (I01-I14): it stops his answer and he
//! listens, except over his own name, an announcement, a call or a question that waits for a yes.
//! The core in-process against the fake Home Assistant, as in scenarios.rs.

mod common;

use common::*;
use home_companion::core::{Phase, UiCommand, UiEvent};
use home_companion::intercom::{Button, Cmd, Signal};
use serde_json::json;
use wyoming::fake_ha::{Scenario, Step, announce_wav, answer_wav};

const OLD: &str = "Domani piove tutto il giorno.";
const NEW: &str = "Sono le dieci.";

fn sc(parts: Vec<Vec<Step>>) -> Scenario {
    let mut steps = vec![Step::Connect, Step::RunSatellite, Step::Sleep { ms: 300 }];
    steps.extend(parts.into_iter().flatten());
    steps.push(Step::Disconnect);
    Scenario { ping: false, steps }
}

fn hear(text: &str) -> Vec<Step> {
    vec![
        Step::WaitDetection { timeout_ms: 9000 },
        Step::CollectAudio {
            min_ms: 800,
            max_ms: 12000,
        },
        Step::SendTranscript { text: text.into() },
    ]
}

fn answer(text: &str) -> Vec<Step> {
    vec![
        Step::SendSynthesize { text: text.into() },
        Step::SendWav { path: answer_wav() },
        Step::ExpectPlayed { timeout_ms: 4000 },
    ]
}

fn sleep(ms: u64) -> Vec<Step> {
    vec![Step::Sleep { ms }]
}

/// A sentence that is no reflex: to Home Assistant.
fn asks() -> Utt {
    Utt::says("che tempo fa domani")
}

/// Talk, then an answer that says `said`, with the wake word over it.
fn over(said: &str, rest: Vec<Vec<Step>>) -> Setup {
    let mut parts = vec![hear("che tempo fa domani"), answer(said)];
    parts.extend(rest);
    Setup::new(sc(parts), vec![TALK_AT_HOME])
        .utts(vec![asks(), asks()])
        .wake_at(When::View(Phase::Speaking), 200)
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    let own = |s: &str| s.to_string();
    list.iter().map(|(a, b)| (own(a), own(b))).collect()
}

fn clean(r: &Run) {
    assert!(r.record.failures.is_empty(), "{:?}", r.record.failures);
    assert!(!r.views.contains(&Phase::Error), "{:?}", r.views);
}

/// The wake word changed nothing: one conversation, played to its end.
fn went_on(r: &Run) {
    clean(r);
    assert_eq!(r.outcomes(), pairs(&[("talk", "played")]));
    assert_eq!(r.record.run_pipelines.len(), 1);
}

#[test]
fn i01_over_his_answer_he_stops_and_listens() {
    let r = run_setup(over(
        OLD,
        vec![hear("che ore sono adesso"), answer(NEW), sleep(300)],
    ));
    clean(&r);
    assert_eq!(
        r.outcomes(),
        pairs(&[("talk", "stopped"), ("wake", "played")])
    );
    assert_eq!(r.answers(), [OLD, NEW]);
    // From speaking straight to listening: the home view is not seen in between.
    let speaking = r.views.iter().position(|v| *v == Phase::Speaking).unwrap();
    let next = r.views[speaking..].iter().find(|v| **v != Phase::Speaking);
    assert_eq!(next, Some(&Phase::Listening), "{:?}", r.views);
    // The brain hears once that each turn is over.
    for id in [1, 2] {
        let ends = r.port("turn.end");
        let n = ends.iter().filter(|e| e["id"] == json!(id)).count();
        assert_eq!(n, 1, "turn {id}: {ends:?}");
    }
}

#[test]
fn i02_while_he_thinks_the_old_answer_is_never_heard_or_shown() {
    let setup = Setup::new(
        sc(vec![
            hear("che tempo fa domani"),
            sleep(1500),
            answer(OLD),
            hear("che ore sono adesso"),
            answer(NEW),
            sleep(300),
        ]),
        vec![TALK_AT_HOME],
    )
    .utts(vec![asks(), asks()])
    .wake_at(When::Port("turn", 1), 100);
    let r = run_setup(setup);
    clean(&r);
    assert_eq!(
        r.outcomes(),
        pairs(&[("talk", "stopped"), ("wake", "played")])
    );
    assert_eq!(r.answers(), [NEW]);
    // The new run is asked for when the old one is over.
    assert_eq!(r.record.run_pipelines.len(), 2);
}

#[test]
fn i03_his_own_name_does_not_wake_him() {
    for said in ["Sono Alfred, il maggiordomo.", "Metti il vino al freddo."] {
        let r = run_setup(over(said, vec![sleep(1500)]));
        went_on(&r);
        assert_eq!(r.answers(), [said]);
    }
}

#[test]
fn i04_over_his_voice_only_the_phrase_heard_will_do() {
    // Other words, nothing at all: at home the second one in a few seconds would do. The name alone
    // is found in ordinary sentences.
    for hears in ["[unk]", "", "alfred"] {
        let mut setup = over(OLD, vec![sleep(1500)]).wake_at(When::Ms(700), 0);
        setup.check_hears = hears;
        went_on(&run_setup(setup));
    }
}

#[test]
fn i05_without_a_check_only_the_stop_word_is_for_his_voice() {
    // No helper: nobody could tell his voice from the user's.
    let r = run_setup(over(OLD, vec![sleep(1500)]).mic(vec![asks()]));
    went_on(&r);
}

#[test]
fn i06_without_a_check_he_still_hears_it_while_he_thinks() {
    let setup = Setup::new(
        sc(vec![
            hear("che tempo fa domani"),
            sleep(1000),
            answer(OLD),
            hear("che ore sono adesso"),
            answer(NEW),
            sleep(300),
        ]),
        vec![TALK_AT_HOME],
    )
    .mic(vec![asks(), asks()])
    .wake_at(When::View(Phase::Thinking), 300);
    let r = run_setup(setup);
    clean(&r);
    assert_eq!(
        r.outcomes(),
        pairs(&[("talk", "stopped"), ("wake", "played")])
    );
    assert_eq!(r.answers(), [NEW]);
}

#[test]
fn i14_a_false_detection_while_he_thinks_leaves_the_answer() {
    for hears in ["[unk]", ""] {
        let parts = vec![hear("che tempo fa domani"), sleep(1800), answer(OLD)];
        let mut setup = Setup::new(sc(parts), vec![TALK_AT_HOME])
            .utts(vec![asks()])
            .wake_at(When::Port("turn", 1), 100)
            .wake_at(When::Ms(800), 0);
        setup.check_hears = hears;
        let r = run_setup(setup);
        went_on(&r);
        assert_eq!(r.answers(), [OLD]);
    }
}

#[test]
fn i07_an_announcement_goes_on() {
    let announce = vec![Step::Announce {
        path: announce_wav(),
    }];
    let setup = Setup::new(sc(vec![announce, sleep(1500)]), vec![])
        .utts(vec![asks()])
        .wake_at(When::View(Phase::Speaking), 100);
    let r = run_setup(setup);
    clean(&r);
    assert_eq!(r.outcomes(), pairs(&[("announcement", "played")]));
}

#[test]
fn i08_the_voice_of_a_call_goes_on() {
    fn signal(kind: &str) -> UiEvent {
        UiEvent::Intercom(Cmd::Signal(Signal {
            kind: kind.into(),
            call: "c1".into(),
            from: "assist_satellite.kitchen".into(),
            from_name: "Kitchen".into(),
            to: vec!["assist_satellite.here".into()],
            why: String::new(),
            length_ms: 1400,
            ..Default::default()
        }))
    }
    let announce = vec![Step::Announce {
        path: announce_wav(),
    }];
    let setup = Setup::new(
        sc(vec![sleep(1200), announce, sleep(1500)]),
        vec![
            press(When::View(Phase::Home), 100, || signal("ring")),
            press(When::Ms(300), 0, || {
                UiEvent::Intercom(Cmd::Button(Button::Yes))
            }),
            press(When::Port("intercom.signal", 2), 100, || signal("talk")),
        ],
    )
    .utts(vec![Utt::silent()])
    .wake_at(When::View(Phase::Speaking), 100);
    let r = run_setup(setup);
    clean(&r);
    assert!(r.record.run_pipelines.is_empty());
    assert!(
        !r.outcomes().iter().any(|o| o.0 == "wake"),
        "{:?}",
        r.outcomes()
    );
}

#[test]
fn i09_a_question_that_waits_for_a_yes_is_not_stopped() {
    // The question stays on the screen while something else is asked and answered.
    let mut setup = over(OLD, vec![sleep(1500)]);
    setup.presses = vec![
        press(When::View(Phase::Home), 100, || {
            UiEvent::Question(42, "Chiudo la tapparella?".into())
        }),
        press(When::Ms(300), 0, talk),
    ];
    let r = run_setup(setup);
    went_on(&r);
    assert!(r.port("confirm.answer").is_empty());
}

#[test]
fn i10_over_a_bell_it_stops_the_bell_and_listens() {
    let setup = Setup::new(
        sc(vec![hear("che ore sono adesso"), answer(NEW), sleep(300)]),
        vec![press(When::View(Phase::Home), 100, || {
            UiEvent::TimerStart(1, None)
        })],
    )
    .utts(vec![asks()])
    .wake_at(When::View(Phase::Ringing), 100);
    let r = run_setup(setup);
    clean(&r);
    assert_eq!(r.summary.rung.len(), 1);
    assert_eq!(r.outcomes(), pairs(&[("wake", "played")]));
}

#[test]
fn i11_a_reflexs_answer_is_stopped_too() {
    let setup = Setup::new(
        sc(vec![hear("che tempo fa domani"), answer(NEW), sleep(300)]),
        vec![TALK_AT_HOME],
    )
    .utts(vec![Utt::says("che ore sono"), asks()])
    .wake_at(When::View(Phase::Speaking), 100);
    let r = run_setup(setup);
    clean(&r);
    let o = r.outcomes();
    assert_eq!(
        (o.len(), o[1].0.as_str(), o[1].1.as_str()),
        (2, "wake", "played")
    );
}

#[test]
fn i12_a_timer_due_meanwhile_rings_after_the_new_conversation() {
    let mut setup = over(
        OLD,
        vec![hear("che ore sono adesso"), answer(NEW), sleep(3000)],
    );
    setup
        .presses
        .push(press(When::View(Phase::Thinking), 0, || {
            UiEvent::TimerStart(1, None)
        }));
    let r = run_setup(setup);
    clean(&r);
    assert_eq!(
        r.outcomes(),
        pairs(&[("talk", "stopped"), ("wake", "played")])
    );
    let last = |p: Phase| r.views.iter().rposition(|v| *v == p).unwrap();
    let first = r.views.iter().position(|v| *v == Phase::Ringing).unwrap();
    assert!(first > last(Phase::Speaking), "{:?}", r.views);
}

#[test]
fn i13_an_answer_that_ends_during_the_check_leaves_a_wake_word() {
    let mut setup = over(
        OLD,
        vec![hear("che ore sono adesso"), answer(NEW), sleep(300)],
    );
    // 1.5 s of voice, the check 0.27 s.
    setup.wakes = vec![(When::View(Phase::Speaking), 1380)];
    let r = run_setup(setup);
    clean(&r);
    let o = r.outcomes();
    assert_eq!(o.last(), Some(&("wake".into(), "played".into())), "{o:?}");
    assert!(r.ui.contains(&UiCommand::View(Phase::Listening)));
}
