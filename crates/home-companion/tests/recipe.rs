// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The recipe's reflexes, only while one is open, and its steps said aloud.

mod common;

use std::time::Duration;

use common::*;
use home_companion::core::{Phase, RecipeDo, UiCommand, UiEvent};
use wyoming::fake_ha::{Scenario, Step};

const STEP: &str = "Tostate il riso.";

fn open() -> UiEvent {
    UiEvent::RecipeState {
        open: true,
        timer: false,
    }
}
fn open_with_minutes() -> UiEvent {
    UiEvent::RecipeState {
        open: true,
        timer: true,
    }
}
fn step(words: &str) -> UiEvent {
    UiEvent::RecipeSay {
        words: words.into(),
        step: true,
    }
}
fn say() -> UiEvent {
    step(STEP)
}
fn say_next() -> UiEvent {
    step("Servite.")
}

fn setup(ms: u64, presses: Vec<Press>) -> Setup {
    let steps = vec![
        Step::Connect,
        Step::RunSatellite,
        Step::Sleep { ms },
        Step::Disconnect,
    ];
    let mut s = Setup::new(Scenario { ping: false, steps }, presses);
    s.voice = true;
    s.speech = Some(Duration::from_millis(900));
    s
}

fn asked(r: &Run) -> Vec<RecipeDo> {
    (r.ui.iter())
        .filter_map(|c| match c {
            UiCommand::Recipe(d) => Some(*d),
            _ => None,
        })
        .collect()
}

/// The words said after the wake word, with the recipe open or not.
fn words(says: &'static str, state: Option<fn() -> UiEvent>) -> Run {
    let presses = state.map(|e| press(When::View(Phase::Home), 0, e));
    let mut s = setup(4000, presses.into_iter().collect());
    s.wakes.push((When::View(Phase::Home), 300));
    s.checked = true;
    run_setup(s.utts(vec![Utt::says(says)]))
}

#[test]
fn its_reflexes_are_only_for_an_open_recipe() {
    std::thread::scope(|scope| {
        for (says, want) in [
            ("avanti", RecipeDo::Next),
            ("indietro", RecipeDo::Back),
            ("avvia il timer", RecipeDo::Timer),
            ("ingredienti", RecipeDo::Ingredients),
            ("chiudi la ricetta", RecipeDo::Close),
        ] {
            scope.spawn(move || {
                let r = words(says, None);
                assert_eq!(asked(&r), [], "{says}");
                assert_eq!(r.received("run-pipeline"), 1, "{says}: for Home Assistant");
                let r = words(says, Some(open_with_minutes));
                assert_eq!(asked(&r), [want], "{says}");
                assert_eq!(r.received("run-pipeline"), 0, "{says}");
            });
        }
        // A step with nothing to wait for: which timer is Home Assistant's to ask.
        scope.spawn(|| {
            let r = words("avvia il timer", Some(open));
            assert_eq!((asked(&r).len(), r.received("run-pipeline")), (0, 1));
        });
        // Nothing said yet: the step is said now.
        scope.spawn(|| {
            let r = words("ripeti", Some(open));
            assert_eq!(asked(&r), [RecipeDo::Repeat]);
            assert!(r.answers().is_empty(), "{:?}", r.answers());
        });
    });
}

/// Said on its own page: no answer for the conversations, and Home Assistant hears of none.
#[test]
fn a_step_is_said() {
    let r = run_setup(setup(
        2500,
        vec![
            press(When::View(Phase::Home), 0, open),
            press(When::Ms(100), 0, say),
        ],
    ));
    assert_eq!(r.said, [STEP]);
    assert_eq!(asked(&r), [RecipeDo::Reading]);
    assert!(r.views.contains(&Phase::Speaking) && r.answers().is_empty());
    assert_eq!(r.outcomes(), [("recipe".into(), "reflex".into())]);
    let told = |c: &UiCommand| matches!(c, UiCommand::Conversation { .. });
    assert!(!r.ui.iter().any(told));
}

#[test]
fn stop_and_the_next_step_end_the_one_being_said() {
    let begun = When::View(Phase::Speaking);
    let first = [
        press(When::View(Phase::Home), 0, open),
        press(When::Ms(100), 0, say),
    ];
    let mut s = setup(2500, first.to_vec());
    s.presses.push(press(begun, 100, stop));
    let r = run_setup(s);
    assert_eq!(r.outcomes(), [("recipe".into(), "stopped".into())]);
    let mut s = setup(3500, first.to_vec());
    s.presses.push(press(begun, 100, say_next));
    let r = run_setup(s);
    assert_eq!(r.said, [STEP, "Servite."]);
    let ends: Vec<String> = r.outcomes().into_iter().map(|o| o.1).collect();
    assert_eq!(ends, ["stopped", "reflex"]);
}

/// The wake word in the middle of a step: he listens, and the step is not said again by itself.
#[test]
fn ok_alfred_interrupts_a_step() {
    let presses = vec![
        press(When::View(Phase::Home), 0, open),
        press(When::Ms(100), 0, say),
    ];
    let mut s = setup(5000, presses);
    s.speech = Some(Duration::from_secs(4));
    s.wakes.push((When::View(Phase::Speaking), 300));
    s.checked = true;
    let r = run_setup(s.utts(vec![Utt::says("avanti")]));
    assert_eq!(asked(&r), [RecipeDo::Reading, RecipeDo::Next]);
    assert_eq!(r.said, [STEP]);
}

/// No voice: the step stays written, and the sound says that it was heard.
#[test]
fn without_a_voice_the_done_sound() {
    let mut s = setup(
        1500,
        vec![
            press(When::View(Phase::Home), 0, open),
            press(When::Ms(100), 0, say),
        ],
    );
    s.voice = false;
    let r = run_setup(s);
    assert_eq!((asked(&r).len(), r.cues("done")), (0, 1));
    assert!(!r.views.contains(&Phase::Speaking));
}

/// One tap after the other: only the step where they stop is asked of the voice; left before
/// that, none.
#[test]
fn quick_taps_ask_for_one_voice() {
    let taps = |last: fn() -> UiEvent| {
        vec![
            press(When::View(Phase::Home), 0, open),
            press(When::Ms(100), 0, say_next),
            press(When::Ms(200), 0, say_next),
            press(When::Ms(300), 0, say),
            press(When::Ms(400), 0, last),
        ]
    };
    assert_eq!(run_setup(setup(2500, taps(say))).said, [STEP]);
    let left = run_setup(setup(2000, taps(|| UiEvent::RecipeQuiet)));
    assert!(left.said.is_empty() && !left.views.contains(&Phase::Speaking));
}

/// A timer does not wait for the end of a step, and the step is not said again after it. (An
/// alarm the same: alarm_clock.rs.)
#[test]
fn a_timer_cuts_a_step() {
    let start = || UiEvent::TimerStart(2, Some("Pasta".into()));
    let mut s = setup(
        6000,
        vec![
            press(When::View(Phase::Home), 0, open),
            press(When::Ms(100), 0, say),
            press(When::View(Phase::Speaking), 0, start),
        ],
    );
    s.speech = Some(Duration::from_secs(20));
    let r = run_setup(s);
    let views: Vec<Phase> = (r.views.iter().copied())
        .filter(|v| matches!(v, Phase::Speaking | Phase::Ringing))
        .collect();
    assert_eq!(views[..2], [Phase::Speaking, Phase::Ringing]);
    assert_eq!(r.said.iter().filter(|w| *w == STEP).count(), 1);
    assert_eq!(r.outcomes()[0], ("recipe".into(), "stopped".into()));
}

/// "Avanti" with a question on the screen may be its yes: not the recipe's.
#[test]
fn with_a_question_waiting_next_is_not_the_recipes() {
    let ask = || UiEvent::Question(5, "Chiudo la tapparella?".into());
    let mut s = setup(
        4000,
        vec![
            press(When::View(Phase::Home), 0, open),
            press(When::Ms(50), 0, ask),
        ],
    );
    s.wakes.push((When::View(Phase::Home), 300));
    s.checked = true;
    assert_eq!(asked(&run_setup(s.utts(vec![Utt::says("avanti")]))), []);
}
