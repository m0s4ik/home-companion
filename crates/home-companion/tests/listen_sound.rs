// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The listening sound: always, only after a pause, never (L01-L10), and that the rules on the
//! words after a pause hold with each. The core in-process against the fake Home Assistant, as in
//! scenarios.rs; the microphone hears the sound where a device would.

mod common;

use common::*;
use home_companion::core::Phase;
use home_companion::settings::ListenSound::{self, Always, Auto, Never};
use std::time::Duration;
use wyoming::fake_ha::{Scenario, Step, answer_wav};

const ALL: [ListenSound; 3] = ListenSound::ALL;

fn house(rest: Vec<Step>) -> Scenario {
    let mut steps = vec![Step::Connect, Step::RunSatellite, Step::Sleep { ms: 300 }];
    steps.extend(rest);
    steps.push(Step::Disconnect);
    Scenario { ping: false, steps }
}

/// A command Home Assistant ends by its own rule: it fails if it closes before `speech_ms` of
/// sound. Then its answer.
fn command(speech_ms: u64) -> Vec<Step> {
    vec![
        Step::WaitDetection { timeout_ms: 9000 },
        Step::CollectCommand {
            speech_ms,
            max_ms: 12000,
        },
        Step::SendTranscript {
            text: "che tempo fa domani".into(),
        },
        Step::SendSynthesize {
            text: "Domani piove.".into(),
        },
        Step::SendWav { path: answer_wav() },
        Step::ExpectPlayed { timeout_ms: 4000 },
        Step::Sleep { ms: 300 },
    ]
}

fn quiet_house() -> Scenario {
    house(vec![Step::Sleep { ms: 9000 }])
}

fn clean(r: &Run, why: ListenSound) {
    let f = &r.record.failures;
    assert!(f.is_empty(), "{why:?}: {f:?}");
    assert!(!r.views.contains(&Phase::Error), "{why:?}: {:?}", r.views);
}

/// One request, sent once and answered.
fn answered(r: &Run, why: ListenSound) {
    clean(r, why);
    let o = r.outcomes();
    assert_eq!((o.len(), o[0].1.as_str()), (1, "played"), "{why:?}: {o:?}");
    assert_eq!(r.record.run_pipelines.len(), 1, "{why:?}: sent once");
}

/// The end of the name, then where the sound comes back to the microphone with this setting (none
/// with Never), then the words over `words`.
fn after_the_sound(s: ListenSound, words: (f32, f32), text: &'static str) -> Utt {
    let (first, then) = match s {
        // One sound with the end of the name, as on a device.
        Always => (vec![(0.0, 0.9)], vec![text]),
        Auto => (vec![(0.0, 0.3), (1.2, 1.9)], vec!["", text]),
        Never => (vec![(0.0, 0.3)], vec![text]),
    };
    let mut speech = first;
    speech.push(words);
    Utt {
        then,
        ..Utt::says("").speech(&speech)
    }
}

#[test]
fn l01_who_goes_on_at_once_hears_it_only_with_always() {
    for (s, cues) in [(Always, 1), (Auto, 0), (Never, 0)] {
        let utt = Utt::says("che tempo fa domani").speech(&[(0.0, 0.3), (0.5, 1.8)]);
        let r = run_setup(
            Setup::new(house(command(1200)), vec![])
                .utts(vec![utt])
                .sound(s)
                .wake(),
        );
        answered(&r, s);
        assert_eq!(r.cues("wake"), cues, "{s:?}");
    }
}

#[test]
fn l02_who_stops_hears_it_and_the_words_after_it_are_the_command() {
    for (s, cues) in [(Always, 1), (Auto, 1), (Never, 0)] {
        for words in [(2.8, 4.2), (4.0, 5.4)] {
            let utt = after_the_sound(s, words, "che tempo fa domani");
            let r = run_setup(
                Setup::new(house(command(1200)), vec![])
                    .utts(vec![utt])
                    .sound(s)
                    .wake(),
            );
            answered(&r, s);
            assert_eq!(r.cues("wake"), cues, "{s:?} {words:?}");
        }
    }
}

#[test]
fn l03_a_reflex_after_it_is_a_reflex() {
    for s in ALL {
        // Up to 2 s after the sound began, or after the end of the name.
        let from = if s == Auto { 2.8 } else { 2.2 };
        let utt = after_the_sound(s, (from, from + 1.0), "che ore sono");
        let r = run_setup(
            Setup::new(quiet_house(), vec![])
                .utts(vec![utt])
                .sound(s)
                .wake(),
        );
        clean(&r, s);
        let o = r.outcomes();
        assert_eq!(o, [("wake".to_string(), "reflex".to_string())], "{s:?}");
        assert!(r.record.run_pipelines.is_empty(), "{s:?}");
    }
}

#[test]
fn l04_nothing_said_after_it_is_sent_to_nobody() {
    for s in ALL {
        let mut utt = after_the_sound(s, (0.0, 0.0), "");
        utt.speech.pop();
        let r = run_setup(
            Setup::new(quiet_house(), vec![])
                .utts(vec![utt])
                .sound(s)
                .wake(),
        );
        clean(&r, s);
        assert!(r.record.run_pipelines.is_empty(), "{s:?}");
        assert_eq!(r.outcomes().len(), 1, "{s:?}");
        // The last view is the house gone.
        let end = &r.views[r.views.len() - 3..];
        let want = [Phase::Listening, Phase::Home, Phase::Offline];
        assert_eq!(end, want, "{s:?}: {:?}", r.views);
    }
}

#[test]
fn l05_talk_has_it_at_once_unless_never() {
    for (s, cues) in [(Always, 1), (Auto, 1), (Never, 0)] {
        // Speaking from the first moment: a sound that waited would not come.
        let utt = Utt::says("che tempo fa domani").speech(&[(0.0, 1.8)]);
        let r = run_setup(
            Setup::new(house(command(1200)), vec![TALK_AT_HOME])
                .utts(vec![utt])
                .sound(s),
        );
        answered(&r, s);
        assert_eq!(r.cues("wake"), cues, "{s:?}");
    }
}

#[test]
fn l06_without_the_reflexes_too() {
    for (words, cues) in [((0.5, 1.8), 0), ((2.4, 3.8), 1)] {
        let utt = Utt::says("").speech(&[(0.0, 0.2), words]);
        let r = run_setup(
            Setup::new(house(command(1200)), vec![])
                .mic(vec![utt])
                .sound(Auto)
                .wake(),
        );
        answered(&r, Auto);
        assert_eq!(r.cues("wake"), cues, "{words:?}");
    }
}

/// The time the wake check took counts: the pause is measured in what the microphone heard.
#[test]
fn l07_with_the_wake_check() {
    for (words, cues) in [((0.6, 1.9), 0), ((2.8, 4.2), 1)] {
        let utt = match cues {
            0 => Utt::says("che tempo fa domani").speech(&[(0.0, 0.3), words]),
            _ => after_the_sound(Auto, words, "che tempo fa domani"),
        };
        let r = run_setup(
            Setup::new(house(command(1200)), vec![])
                .utts(vec![utt])
                .sound(Auto)
                .checked_wake(),
        );
        answered(&r, Auto);
        assert_eq!(r.cues("wake"), cues, "{words:?}");
    }
}

/// His own music in the microphone all along: nobody could hear a pause in it.
#[test]
fn l09_with_his_own_music_it_does_not_wait() {
    for (s, cues) in [(Always, 1), (Auto, 1), (Never, 0)] {
        let utt = Utt::says("che tempo fa domani").speech(&[(0.0, 2.4)]);
        let mut setup = Setup::new(house(command(1200)), vec![])
            .utts(vec![utt])
            .sound(s)
            .wake();
        setup.noise = true;
        let r = run_setup(setup);
        answered(&r, s);
        assert_eq!(r.cues("wake"), cues, "{s:?}");
    }
}

/// A word shorter than what counts as somebody going on, after the end of the name: the reflexes
/// say whether it was one.
#[test]
fn l10_a_short_word_after_the_name_has_no_sound_over_its_end() {
    let short = [(0.0, 0.3), (0.5, 0.62)];
    let r = run_setup(
        Setup::new(quiet_house(), vec![])
            .utts(vec![Utt {
                takes: Duration::from_millis(60),
                ..Utt::says("che ore sono").speech(&short)
            }])
            .sound(Auto)
            .wake(),
    );
    clean(&r, Auto);
    assert_eq!(r.outcomes(), [("wake".to_string(), "reflex".to_string())]);
    assert_eq!(r.cues("wake"), 0);
    // It was none: the sound, and the words after it.
    let utt = Utt {
        then: vec!["", "che tempo fa domani"],
        takes: Duration::from_millis(60),
        ..Utt::says("").speech(&[short[0], short[1], (1.6, 2.3), (3.2, 4.6)])
    };
    let r = run_setup(
        Setup::new(house(command(1200)), vec![])
            .utts(vec![utt])
            .sound(Auto)
            .wake(),
    );
    answered(&r, Auto);
    assert_eq!(r.cues("wake"), 1);
}

/// The wake word over his answer, then a pause: the same.
#[test]
fn l08_after_an_interruption() {
    let mut steps = command(800);
    steps.pop();
    steps.extend(command(1200));
    let first = Utt::says("che tempo fa domani").speech(&[(0.0, 1.2)]);
    let then = after_the_sound(Auto, (2.8, 4.2), "che tempo fa domani");
    let r = run_setup(
        Setup::new(house(steps), vec![TALK_AT_HOME])
            .utts(vec![first, then])
            .sound(Auto)
            .wake_at(When::View(Phase::Speaking), 200),
    );
    clean(&r, Auto);
    let ends: Vec<_> = r.outcomes().into_iter().map(|o| o.1).collect();
    assert_eq!(ends, ["stopped", "played"]);
    // Talk's, and the one after the pause.
    assert_eq!(r.cues("wake"), 2);
}
