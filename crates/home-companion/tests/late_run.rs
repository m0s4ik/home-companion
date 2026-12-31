// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What Home Assistant still sends of a run given up (R01-R05): it cancels a run when a new one is
//! asked for, but the voice of its answer goes on to its end, mixed with the new run's messages.
//! None of it is shown or heard. The core in-process against the fake Home Assistant.

mod common;

use common::*;
use home_companion::core::{Phase, UiEvent};
use std::path::PathBuf;
use wyoming::fake_ha::{Scenario, Step, answer_wav};

const OLD: &str = "Domani piove tutto il giorno.";
const NEW: &str = "Sono le dieci.";

fn sc(parts: Vec<Vec<Step>>) -> Scenario {
    let mut steps = vec![Step::Connect, Step::RunSatellite, Step::Sleep { ms: 300 }];
    steps.extend(parts.into_iter().flatten());
    steps.push(Step::Disconnect);
    Scenario { ping: false, steps }
}

/// A run up to its transcript, `meanwhile` between its start and that.
fn hear(meanwhile: Vec<Step>) -> Vec<Step> {
    let mut steps = vec![Step::WaitDetection { timeout_ms: 12000 }];
    steps.extend(meanwhile);
    steps.extend([
        Step::CollectAudio {
            min_ms: 800,
            max_ms: 12000,
        },
        Step::SendTranscript {
            text: "che tempo fa domani".into(),
        },
    ]);
    steps
}

fn words(text: &str) -> Step {
    Step::SendSynthesize { text: text.into() }
}

/// The new run's answer, its voice (1.5 s) in one burst.
fn answer() -> Vec<Step> {
    vec![words(NEW), Step::SendWav { path: answer_wav() }]
}

fn sleep(ms: u64) -> Vec<Step> {
    vec![Step::Sleep { ms }]
}

/// A long answer's voice, coming as fast as it plays.
fn voice(seconds: usize, end: bool) -> Step {
    let name = format!("hc-late-{}-{seconds}.wav", std::process::id());
    let path: PathBuf = std::env::temp_dir().join(name);
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 22_050,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    // Written whole before it has its name: the tests run together.
    let made = path.with_extension(format!("{:?}", std::thread::current().id()));
    let mut w = hound::WavWriter::create(&made, spec).unwrap();
    for i in 0..22_050 * seconds {
        w.write_sample(((i as f32 * 0.1).sin() * 3000.0) as i16)
            .unwrap();
    }
    w.finalize().unwrap();
    std::fs::rename(&made, &path).unwrap();
    Step::StreamWav { path, end }
}

fn asks() -> Utt {
    Utt::says("che tempo fa domani")
}

/// Only the new answer was heard and shown, whole; `played`: how many voices ended.
fn only_the_new(r: &Run, first: &str, played: usize) {
    assert!(r.record.failures.is_empty(), "{:?}", r.record.failures);
    assert!(!r.views.contains(&Phase::Error), "{:?}", r.views);
    let ends: Vec<_> = r.outcomes().into_iter().map(|o| o.1).collect();
    assert_eq!(ends, [first, "played"]);
    let last = r.answers().pop();
    assert_eq!(last.as_deref(), Some(NEW), "{:?}", r.answers());
    let heard = r.summary.conversations[1].answer_seconds;
    assert!((1.4..1.6).contains(&heard), "{heard} s of voice");
    let (sent, got) = (&r.record.sent, &r.record.received);
    let sent: Vec<_> = sent.iter().filter(|s| s.1 != "audio-chunk").collect();
    let got: Vec<_> = got.iter().filter(|s| s.1 != "audio-chunk").collect();
    assert_eq!(r.received("played"), played, "{sent:?} {got:?}");
    assert_eq!(r.record.run_pipelines.len(), 2);
}

#[test]
fn r01_a_long_answer_interrupted_while_it_is_still_sent() {
    let r = run_setup(
        Setup::new(
            sc(vec![
                hear(vec![]),
                vec![words(OLD), voice(10, true), Step::ForgetRun],
                hear(vec![]),
                // Over the old voice, which ends after it.
                answer(),
                sleep(5000),
            ]),
            vec![TALK_AT_HOME],
        )
        .utts(vec![asks(), asks()])
        .wake_at(When::View(Phase::Speaking), 1000),
    );
    only_the_new(&r, "stopped", 2);
}

#[test]
fn r02_interrupted_while_he_thinks_for_longer_than_the_wait() {
    // Its words and voice on their way when the new run was asked for; or its voice after the new
    // transcript.
    for before in [true, false] {
        let (now, then) = match before {
            true => (vec![words(OLD), voice(3, true)], vec![]),
            false => (vec![words(OLD)], vec![voice(3, true)]),
        };
        let r = run_setup(
            Setup::new(
                sc(vec![
                    hear(vec![Step::ForgetRun]),
                    vec![Step::ForgetRun],
                    hear(now),
                    then,
                    sleep(300),
                    answer(),
                    sleep(4000),
                ]),
                vec![TALK_AT_HOME],
            )
            .utts(vec![asks(), asks()])
            .wake_at(When::Port("turn", 1), 100),
        );
        only_the_new(&r, "stopped", 2);
        assert_eq!(r.answers(), [NEW]);
    }
}

#[test]
fn r03_spoken_to_again_at_once_when_all_was_done_without_the_model() {
    let r = run_setup(
        Setup::new(
            sc(vec![
                hear(vec![]),
                vec![Step::ForgetRun],
                hear(vec![words(OLD), voice(6, true)]),
                answer(),
                sleep(7500),
            ]),
            vec![
                TALK_AT_HOME,
                press(When::Port("turn", 1), 50, || UiEvent::SentenceDone(1)),
                press(When::View(Phase::Home), 50, talk),
            ],
        )
        .mic(vec![asks(), asks()]),
    );
    only_the_new(&r, "house_quiet", 2);
    assert_eq!(r.answers(), [NEW]);
}

#[test]
fn r04_a_voice_that_never_ends_holds_nothing_up() {
    let r = run_setup(
        Setup::new(
            sc(vec![
                hear(vec![]),
                vec![words(OLD), voice(4, false), Step::ForgetRun],
                hear(vec![]),
                answer(),
                sleep(2500),
            ]),
            vec![TALK_AT_HOME],
        )
        .utts(vec![asks(), asks()])
        .wake_at(When::View(Phase::Speaking), 1000),
    );
    only_the_new(&r, "stopped", 1);
}

#[test]
fn r05_a_transcript_that_comes_late_is_not_the_new_ones() {
    let old = Step::SendTranscript {
        text: "accendi la luce".into(),
    };
    let mut first = hear(vec![]);
    first.pop();
    let r = run_setup(
        Setup::new(
            sc(vec![
                first,
                vec![Step::ForgetRun],
                hear(vec![old, words(OLD), voice(3, true)]),
                answer(),
                sleep(3500),
            ]),
            vec![
                TALK_AT_HOME,
                press(When::View(Phase::Thinking), 300, stop),
                press(When::View(Phase::Home), 50, talk),
            ],
        )
        .mic(vec![asks(), asks()]),
    );
    only_the_new(&r, "stopped", 2);
    let heard: Vec<_> = r.port("turn").iter().map(|t| t["text"].clone()).collect();
    assert_eq!(heard, ["che tempo fa domani"]);
}
