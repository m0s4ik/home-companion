// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The wake word heard by two devices (src/nearest.rs), the core in-process against the fake
//! Home Assistant: who loses leaves no trace, who wins has the whole phrase, and with the
//! setting off nothing changes. The rules themselves are in src/nearest/tests.rs.

mod common;

use common::*;
use home_companion::core::{Phase, UiEvent};
use wyoming::fake_ha::{Scenario, Step, announce_wav, answer_wav};

const CODE: &str = "duplicate_wake_up_detected";

/// The device is linked, `then` happens, and it stays there for a while.
fn house(then: Vec<Step>, bye_ms: u64) -> Scenario {
    let mut steps = vec![Step::Connect, Step::RunSatellite, Step::Sleep { ms: 300 }];
    steps.extend(then);
    steps.extend([Step::Sleep { ms: bye_ms }, Step::Disconnect]);
    Scenario { ping: false, steps }
}

/// Home Assistant gets at least `min_ms` of a command, and answers it.
fn command(min_ms: u64) -> Vec<Step> {
    vec![
        Step::WaitDetection { timeout_ms: 9000 },
        Step::CollectAudio {
            min_ms,
            max_ms: 12000,
        },
        Step::SendTranscript {
            text: "accendi la luce prova".into(),
        },
        Step::SendSynthesize {
            text: "Va bene.".into(),
        },
        Step::SendWav { path: answer_wav() },
        Step::ExpectPlayed { timeout_ms: 4000 },
    ]
}

fn setup(scenario: Scenario, other: OtherDevice) -> Setup {
    let utt = Utt::says("accendi la luce prova");
    let mut s = Setup::new(scenario, vec![]).utts(vec![utt]).checked_wake();
    s.other = Some(other);
    s
}

/// What was said of the word, without the "I am here".
fn said(r: &Run) -> Vec<NearKind> {
    let kinds = r.near.iter().map(|m| m.kind);
    kinds.filter(|k| *k != NearKind::Here).collect()
}

/// No conversation, no sound, a still screen, nothing to Home Assistant.
fn no_trace(r: &Run) {
    assert_eq!(r.outcomes(), []);
    assert!(r.record.run_pipelines.is_empty());
    assert!(r.summary.cues.is_empty(), "{:?}", r.summary.cues);
    // Offline: before Home Assistant comes and after it leaves.
    let still = |v: &Phase| matches!(v, Phase::Home | Phase::Offline);
    assert!(r.views.iter().all(still), "{:?}", r.views);
    assert!(r.port("turn").is_empty());
}

fn answered(r: &Run) {
    assert!(r.record.failures.is_empty(), "{:?}", r.record.failures);
    assert_eq!(r.outcomes(), [("wake".into(), "played".into())]);
    assert_eq!(r.cues("error"), 0);
}

fn better(m: &NearMsg) -> Vec<(u64, NearMsg)> {
    match m.kind {
        NearKind::Claim => vec![
            (0, other(m, NearKind::Claim, 200, 0)),
            (400, other(m, NearKind::Won, 200, 400)),
        ],
        _ => Vec::new(),
    }
}

#[test]
fn a_wake_answered_elsewhere_leaves_no_trace() {
    let r = run_setup(setup(house(vec![], 2500), better));
    no_trace(&r);
    assert_eq!(said(&r)[0], NearKind::Claim);
    assert!(!said(&r).contains(&NearKind::Won), "{:?}", said(&r));
    // Without a wake check too.
    let mut s = setup(house(vec![], 2500), better);
    s.checked = false;
    let r = run_setup(s);
    no_trace(&r);
    assert!(!said(&r).contains(&NearKind::Won), "{:?}", said(&r));
}

#[test]
fn the_best_answers_and_says_so() {
    let r = run_setup(setup(house(command(1000), 500), |m| match m.kind {
        NearKind::Claim => vec![(0, other(m, NearKind::Claim, -100, 0))],
        _ => Vec::new(),
    }));
    answered(&r);
    assert_eq!(said(&r), [NearKind::Claim, NearKind::Won]);
}

/// The better one says nothing more: this one answers late, with all that was said meanwhile.
#[test]
fn who_was_waited_for_in_vain_costs_time_but_no_words() {
    let r = run_setup(setup(house(command(2000), 500), |m| match m.kind {
        NearKind::Claim => vec![(0, other(m, NearKind::Claim, 200, 0))],
        _ => Vec::new(),
    }));
    answered(&r);
    assert_eq!(said(&r), [NearKind::Claim, NearKind::Won]);
    // The sentence is over 1.3 s into the audio, which is played at twice its speed: it was all
    // said while the other was waited for, and what came after is silence. How much of that goes
    // too depends on how busy this machine is.
    let sent = r.summary.conversations[0].audio_seconds_sent;
    assert!(sent >= 2.0, "{sent} s");
}

/// Both answer, as the better one's claim comes too late: this one stops, if it only listened.
#[test]
fn who_hears_of_a_better_one_too_late_stops_listening() {
    let r = run_setup(setup(house(vec![], 2500), |m| match m.kind {
        NearKind::Won => vec![
            (50, other(m, NearKind::Claim, 200, 400)),
            (51, other(m, NearKind::Won, 200, 401)),
        ],
        _ => Vec::new(),
    }));
    assert_eq!(r.outcomes(), [("wake".into(), "elsewhere".into())]);
    assert!(r.record.run_pipelines.is_empty());
    assert_eq!(r.cues("error"), 0);
    let end = [Phase::Listening, Phase::Home, Phase::Offline];
    assert!(r.views.ends_with(&end), "{:?}", r.views);
}

#[test]
fn stop_while_the_others_are_waited_for_ends_it() {
    let mut s = setup(house(vec![], 2500), |m| match m.kind {
        NearKind::Claim => vec![(0, other(m, NearKind::Claim, 200, 0))],
        _ => Vec::new(),
    });
    s.presses = vec![Press {
        on: When::View(Phase::Home),
        wait: std::time::Duration::from_millis(700),
        event: || UiEvent::Stop,
    }];
    let r = run_setup(s);
    no_trace(&r);
    assert_eq!(said(&r), [NearKind::Claim, NearKind::Out]);
}

/// Home Assistant had the same wake word from another device: no error on this one. With the
/// setting off it is an error as before.
#[test]
fn a_wake_home_assistant_has_already_is_no_error() {
    let duplicate = || {
        let error = Step::SendError {
            text: "Duplicate wake-up detected".into(),
            code: CODE.into(),
        };
        house(vec![Step::WaitDetection { timeout_ms: 9000 }, error], 1500)
    };
    let r = run_setup(setup(duplicate(), |_| Vec::new()));
    assert_eq!(r.outcomes(), [("wake".into(), "elsewhere".into())]);
    assert_eq!(r.cues("error"), 0);
    assert!(!r.views.contains(&Phase::Error), "{:?}", r.views);
    let mut off = setup(duplicate(), |_| Vec::new());
    off.other = None;
    let r = run_setup(off);
    assert_eq!(r.cues("error"), 1);
    assert!(r.near.is_empty());
}

/// An announcement begins on this device while it waits for the others: it cannot answer, and
/// tells them, instead of saying that it does.
#[test]
fn an_announcement_meanwhile_leaves_the_word_to_the_others() {
    // The wake word 0.1 s after the start; the wait ends 1.5 s later, inside the announcement.
    let steps = vec![
        Step::Sleep { ms: 1000 },
        Step::AnnounceLive {
            path: announce_wav(),
        },
    ];
    let r = run_setup(setup(house(steps, 1500), |m| match m.kind {
        NearKind::Claim => vec![(0, other(m, NearKind::Claim, 200, 0))],
        _ => Vec::new(),
    }));
    assert!(r.record.failures.is_empty(), "{:?}", r.record.failures);
    assert_eq!(r.outcomes(), [("announcement".into(), "played".into())]);
    assert_eq!(said(&r), [NearKind::Claim, NearKind::Out]);
}

#[test]
fn without_a_way_to_the_others_it_answers_by_itself() {
    let mut s = setup(house(command(1000), 500), better);
    s.refused = true;
    let r = run_setup(s);
    answered(&r);
    assert!(r.near.is_empty());
}
