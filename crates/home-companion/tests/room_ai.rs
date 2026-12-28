// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! "Only its own room" and Home Assistant's pipeline: with the mode on, no speech leaves the body
//! while the setup's check does not say that the pipeline answers only through the brain
//! (`ha/setup/seal.rs`), or while the brain has not said that it holds the device to its room;
//! the reflexes stay, and it is said and shown that it takes an adult.

mod common;

use std::path::PathBuf;
use std::sync::OnceLock;

use common::*;
use home_companion::core::{Phase, UiCommand, UiEvent};
use wyoming::fake_ha::{Scenario, Step};

/// A state directory, with the mode on or off; gone at the end of its test.
struct StateDir(PathBuf);

impl StateDir {
    fn new(name: &str, locked: bool) -> StateDir {
        let d =
            std::env::temp_dir().join(format!("home-companion-room-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        if locked {
            std::fs::write(d.join("room-lock.json"), "{}").unwrap();
        }
        StateDir(d)
    }

    fn path(&self) -> Option<PathBuf> {
        Some(self.0.clone())
    }
}

impl Drop for StateDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A conversation from the button that was refused.
fn refused() -> (String, String) {
    ("talk".into(), "voice_off".into())
}

/// Home Assistant connected for `ms`, asking for nothing.
fn quiet_house(ms: u64) -> Scenario {
    Scenario {
        ping: true,
        steps: vec![
            Step::Connect,
            Step::RunSatellite,
            Step::Sleep { ms },
            Step::Disconnect,
        ],
    }
}

fn nothing_sent(r: &Run) {
    for kind in [
        "detection",
        "run-pipeline",
        "audio-start",
        "audio-chunk",
        "audio-stop",
    ] {
        assert_eq!(r.received(kind), 0, "{kind}: {:?}", r.record.received);
    }
    assert_eq!(r.summary.detections_sent, 0);
}

#[test]
fn not_sealed_no_speech_leaves_and_an_adult_is_asked_for() {
    let dir = StateDir::new("off", true);
    let mut s = Setup::new(quiet_house(8000), vec![TALK_AT_HOME]);
    s.state_dir = dir.path();
    let r = run_setup(s);
    nothing_sent(&r);
    assert_eq!(
        r.answers(),
        ["Adesso non posso rispondere: serve un adulto."]
    );
    assert_eq!(r.cues("error"), 1);
    assert!(!r.views.contains(&Phase::Listening), "{:?}", r.views);
    assert_eq!(r.outcomes(), [refused()], "not a reflex's answer");
    // Shown, then back to the wake word.
    let said = r.views.iter().position(|p| *p == Phase::Speaking).unwrap();
    assert!(r.views[said..].contains(&Phase::Home), "{:?}", r.views);
}

/// Sealed, but the brain it leads to does not hold the device to its room (an older one, one that
/// lost its database, a mode whose file nobody can read): it would do any command at once.
#[test]
fn sealed_with_a_brain_that_does_not_hold_the_room_sends_nothing() {
    let dir = StateDir::new("not-held", true);
    let mut s = Setup::new(quiet_house(8000), vec![TALK_AT_HOME]);
    s.state_dir = dir.path();
    s.sealed = true;
    let r = run_setup(s);
    nothing_sent(&r);
    assert_eq!(
        r.answers(),
        ["Adesso non posso rispondere: serve un adulto."]
    );
    assert_eq!(r.outcomes(), [refused()]);
}

#[test]
fn not_sealed_the_wake_word_sends_nothing_either() {
    let dir = StateDir::new("wake", true);
    let mut s = Setup::new(quiet_house(8000), vec![]).wake();
    s.state_dir = dir.path();
    let r = run_setup(s);
    nothing_sent(&r);
    assert_eq!(r.outcomes(), [("wake".into(), "voice_off".into())]);
}

/// Do not disturb changes nothing of it (whether it is said aloud is not seen here: these tests
/// have no voice).
#[test]
fn not_sealed_under_do_not_disturb() {
    fn quiet() -> UiEvent {
        UiEvent::DoNotDisturb(Some(home_companion::timers::now_unix() as u64 + 3600))
    }
    let dir = StateDir::new("dnd", true);
    let presses = vec![
        press(When::View(Phase::Home), 100, quiet),
        press(When::Ms(200), 0, talk),
    ];
    let mut s = Setup::new(quiet_house(8000), presses);
    s.state_dir = dir.path();
    let r = run_setup(s);
    nothing_sent(&r);
    assert_eq!(
        r.answers(),
        ["Adesso non posso rispondere: serve un adulto."]
    );
    assert_eq!(r.outcomes(), [refused()]);
}

static LOCKED_LATER: OnceLock<PathBuf> = OnceLock::new();

/// The mode goes on while a run that failed waits to be tried again (its speech is kept): the
/// second try sends nothing.
#[test]
fn a_run_is_not_tried_again_once_the_voice_is_off() {
    let dir = StateDir::new("retry", false);
    LOCKED_LATER.set(dir.0.join("room-lock.json")).unwrap();
    fn lock() -> UiEvent {
        std::fs::write(LOCKED_LATER.get().unwrap(), "{}").unwrap();
        UiEvent::DoNotDisturb(None)
    }
    let house = Scenario {
        ping: false,
        steps: vec![
            Step::Connect,
            Step::RunSatellite,
            Step::Sleep { ms: 300 },
            Step::WaitDetection { timeout_ms: 9000 },
            Step::SendError {
                text: "No speech-to-text provider".into(),
                code: "stt-provider-missing".into(),
            },
            Step::Sleep { ms: 10_000 },
            Step::Disconnect,
        ],
    };
    let presses = vec![TALK_AT_HOME, press(When::View(Phase::Listening), 500, lock)];
    let mut s = Setup::new(house, presses).mic(vec![Utt::says("")]);
    s.state_dir = dir.path();
    let r = run_setup(s);
    assert_eq!(r.received("run-pipeline"), 1, "{:?}", r.record.received);
    assert_eq!(r.outcomes(), [refused()]);
    assert_eq!(
        r.answers(),
        ["Adesso non posso rispondere: serve un adulto."]
    );
}

#[test]
fn not_sealed_the_reflexes_stay() {
    let dir = StateDir::new("reflexes", true);
    let mut s = Setup::new(
        quiet_house(14_000),
        vec![TALK_AT_HOME, press(When::View(Phase::Home), 200, talk)],
    )
    .utts(vec![
        Utt::says("accendi la luce"),
        Utt::says("che ore sono"),
    ]);
    s.state_dir = dir.path();
    let r = run_setup(s);
    nothing_sent(&r);
    let answers = r.answers();
    assert_eq!(answers.len(), 2, "{answers:?}");
    assert_eq!(answers[0], "Adesso non posso rispondere: serve un adulto.");
    assert!(answers[1].starts_with("Sono le "), "{answers:?}");
    assert_eq!(r.outcomes(), [refused(), ("talk".into(), "reflex".into())]);
}

/// Sealed and held with the mode on, or neither with it off: a conversation as always.
#[test]
fn sealed_or_with_the_mode_off_the_voice_goes_on() {
    for (name, locked, sealed) in [("sealed", true, true), ("mode-off", false, false)] {
        let dir = StateDir::new(name, locked);
        let mut s = Setup::new(
            wyoming::fake_ha::builtin("what-time").unwrap(),
            vec![TALK_AT_HOME],
        );
        s.state_dir = dir.path();
        s.sealed = sealed;
        s.held = sealed;
        let r = run_setup(s);
        assert!(r.record.failures.is_empty(), "{name}: {:?}", r.record);
        assert_eq!(r.summary.detections_sent, 1, "{name}");
        assert!(
            r.ui.contains(&UiCommand::Answer("It is ten past two.".into())),
            "{name}"
        );
    }
}
