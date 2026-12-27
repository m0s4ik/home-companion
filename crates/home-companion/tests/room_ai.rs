// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! "Only its room" and Home Assistant's pipeline: with the mode on, no speech leaves the body
//! while the setup's check does not say that the pipeline answers only through the brain
//! (`ha/setup/seal.rs`); the reflexes stay, and it is said and shown that it takes an adult.

mod common;

use std::path::PathBuf;

use common::*;
use home_companion::core::{Phase, UiCommand};
use wyoming::fake_ha::{Scenario, Step};

/// A state directory, with the mode on or off.
fn state_dir(name: &str, locked: bool) -> PathBuf {
    let d = std::env::temp_dir().join(format!("home-companion-room-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    if locked {
        std::fs::write(d.join("room-lock.json"), "{}").unwrap();
    }
    d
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
    let mut s = Setup::new(quiet_house(8000), vec![TALK_AT_HOME]);
    s.state_dir = Some(state_dir("off", true));
    let r = run_setup(s);
    nothing_sent(&r);
    assert_eq!(r.answers(), ["I can't answer now: I need a grown-up."]);
    assert_eq!(r.cues("error"), 1);
    assert!(!r.views.contains(&Phase::Listening), "{:?}", r.views);
    // Shown, then back to the wake word.
    let said = r.views.iter().position(|p| *p == Phase::Speaking).unwrap();
    assert!(r.views[said..].contains(&Phase::Home), "{:?}", r.views);
}

#[test]
fn not_sealed_the_reflexes_stay() {
    let mut s = Setup::new(
        quiet_house(14_000),
        vec![TALK_AT_HOME, press(When::View(Phase::Home), 200, talk)],
    )
    .utts(vec![
        Utt::says("accendi la luce"),
        Utt::says("che ore sono"),
    ]);
    s.state_dir = Some(state_dir("reflexes", true));
    let r = run_setup(s);
    nothing_sent(&r);
    let answers = r.answers();
    assert_eq!(answers.len(), 2, "{answers:?}");
    assert_eq!(answers[0], "Adesso non posso rispondere: serve un adulto.");
    assert!(answers[1].starts_with("Sono le "), "{answers:?}");
}

/// Sealed with the mode on, or not sealed with it off: a conversation as always.
#[test]
fn sealed_or_with_the_mode_off_the_voice_goes_on() {
    for (name, locked, sealed) in [("sealed", true, true), ("mode-off", false, false)] {
        let mut s = Setup::new(
            wyoming::fake_ha::builtin("what-time").unwrap(),
            vec![TALK_AT_HOME],
        );
        s.state_dir = Some(state_dir(name, locked));
        s.sealed = sealed;
        let r = run_setup(s);
        assert!(r.record.failures.is_empty(), "{name}: {:?}", r.record);
        assert_eq!(r.summary.detections_sent, 1, "{name}");
        assert!(
            r.ui.contains(&UiCommand::Answer("It is ten past two.".into())),
            "{name}"
        );
    }
}
