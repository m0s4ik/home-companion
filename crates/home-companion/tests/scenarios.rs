// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The body's side of the Yes/No question and of the reflex gate, row by row (C01-C28): each
//! test a sequence seen for real (the model's ways of asking, the answering channels, the
//! timings), the core in-process against the fake Home Assistant, the brain's events injected
//! as the screen forwards them, and the brain's port recorded. C24 is in src/ui/house.rs.
//! The question's id is 42; the conversations are numbered from 1.

mod common;

use common::*;
use home_companion::core::{Phase, UiEvent};
use serde_json::{Value, json};
use wyoming::fake_ha::{Scenario, Step, answer_wav};

fn sc(steps: Vec<Step>) -> Scenario {
    Scenario { ping: false, steps }
}

fn hello() -> Vec<Step> {
    vec![Step::Connect, Step::RunSatellite, Step::Sleep { ms: 300 }]
}

/// The satellite's next run: its audio (at least `min_ms`) and Home Assistant's transcript.
fn hear(text: &str, min_ms: u64) -> Vec<Step> {
    vec![
        Step::WaitDetection { timeout_ms: 9000 },
        Step::CollectAudio {
            min_ms,
            max_ms: 12000,
        },
        Step::SendTranscript { text: text.into() },
    ]
}

/// The same, the end of the command judged by Home Assistant on the sound it gets, with at least
/// `speech_ms` of it.
fn hear_command(text: &str, speech_ms: u64) -> Vec<Step> {
    vec![
        Step::WaitDetection { timeout_ms: 9000 },
        Step::CollectCommand {
            speech_ms,
            max_ms: 12000,
        },
        Step::SendTranscript { text: text.into() },
    ]
}

/// Home Assistant's answer: its words, its voice, and the satellite's `played`.
fn answer(text: &str) -> Vec<Step> {
    vec![
        Step::SendSynthesize { text: text.into() },
        Step::SendWav { path: answer_wav() },
        Step::ExpectPlayed { timeout_ms: 4000 },
    ]
}

fn bye(ms: u64) -> Vec<Step> {
    vec![Step::Sleep { ms }, Step::Disconnect]
}

fn cat(parts: Vec<Vec<Step>>) -> Vec<Step> {
    parts.into_iter().flatten().collect()
}

fn question() -> UiEvent {
    UiEvent::Question(42, "Chiudo la tapparella?".into())
}

/// The asking request: "chiudi la tapparella" (not a reflex: to Home Assistant), its
/// transcript, then (the model calls the tool) the brain's question 42 on the screen while the
/// conversation thinks; `late` = what Home Assistant still sends for that run `pause_ms` later.
fn asking(pause_ms: u64, late: Vec<Step>, rest: Vec<Step>) -> Scenario {
    sc(cat(vec![
        hello(),
        hear("chiudi la tapparella", 800),
        vec![Step::Sleep { ms: pause_ms }],
        late,
        rest,
    ]))
}

/// The asking run's late answer (the spoken question), swallowed.
fn late_question() -> Vec<Step> {
    answer("Chiudo la tapparella del soggiorno?")
}

/// Talk, then the question when the brain has the asking turn.
fn asking_presses(more: &[Press]) -> Vec<Press> {
    let mut p = vec![TALK_AT_HOME, press(When::Port("turn", 1), 50, question)];
    p.extend_from_slice(more);
    p
}

fn chiudi() -> Utt {
    Utt::says("chiudi la tapparella")
}

fn confirm(yes: bool, via: &str) -> Value {
    json!({"cmd": "confirm.answer", "id": 42, "yes": yes, "via": via})
}

fn pair(a: &str, b: &str) -> (String, String) {
    (a.to_string(), b.to_string())
}

fn assert_clean(r: &Run) {
    assert!(r.record.failures.is_empty(), "{:?}", r.record.failures);
    assert!(
        !r.views.contains(&Phase::Error),
        "no error view: {:?}",
        r.views
    );
}

/// The answering window after the asking request, its utterance `utt`, the asking run's late
/// answer 1.5 s after the transcript.
fn window(utt: Utt, more: &[Press]) -> Run {
    run_setup(
        Setup::new(
            asking(1500, late_question(), bye(2000)),
            asking_presses(more),
        )
        .utts(vec![chiudi(), utt]),
    )
}

#[test]
fn c01_the_question_opens_the_microphone_and_swallows_the_asking_answer() {
    let r = window(Utt::says("sì"), &[]);
    assert_clean(&r);
    assert_eq!(
        r.outcomes(),
        vec![pair("talk", "question"), pair("follow_up", "reflex")]
    );
    // The spoken question was never shown nor played; its audio-stop got `played`, and no
    // second run-pipeline came before it (the fake checks it).
    assert!(r.answers().is_empty(), "{:?}", r.answers());
    assert_eq!(r.record.run_pipelines.len(), 1);
    assert_eq!(r.received("played"), 1);
    // The asking turn ended with its run (nothing said: it was not heard; see C25).
    assert_eq!(
        r.port("turn"),
        vec![json!({"cmd": "turn", "id": 1, "text": "chiudi la tapparella", "answers": null})]
    );
    assert_eq!(
        r.port("turn.end"),
        vec![json!({"cmd": "turn.end", "id": 1, "said": ""})]
    );
}

#[test]
fn c02_a_spoken_yes_in_the_window_answers_by_reflex() {
    let r = window(Utt::says("sì"), &[]);
    assert_clean(&r);
    assert_eq!(
        r.port("confirm.answer"),
        vec![confirm(true, "voice_reflex")]
    );
    assert_eq!(r.summary.detections_sent, 1, "no run-pipeline for the yes");
    assert_eq!(r.outcomes()[1], pair("follow_up", "reflex"));
}

#[test]
fn c03_a_spoken_no_or_basta_in_the_window_answers_no() {
    for word in ["no", "basta"] {
        let r = window(Utt::says(word), &[]);
        assert_clean(&r);
        assert_eq!(
            r.port("confirm.answer"),
            vec![confirm(false, "voice_reflex")],
            "{word}"
        );
        assert_eq!(r.summary.detections_sent, 1, "{word}");
        assert_eq!(r.outcomes()[1], pair("follow_up", "reflex"), "{word}");
    }
}

fn cancel_question(pin: bool) -> UiEvent {
    UiEvent::CancelQuestion {
        id: 42,
        text: "Tolgo Apri Tapparella prova, dal lunedì al venerdì alle 7:00?".into(),
        pin,
    }
}

/// To the question whether to cancel something the reflexes take a plain yes or no; "annulla…" is
/// for Home Assistant, whose transcript the brain judges whole. So it is when the helper heard no
/// words, and after the wake word with the PIN's question on the screen: never the no it is to
/// any other question.
#[test]
fn c03_cancel_goes_to_home_assistant_when_that_is_the_question() {
    let to = |utt: Utt, rest: Vec<Step>| {
        run_setup(
            Setup::new(
                asking(600, late_question(), rest),
                vec![
                    TALK_AT_HOME,
                    press(When::Port("turn", 1), 300, || cancel_question(false)),
                ],
            )
            .utts(vec![chiudi(), utt]),
        )
    };
    for (word, yes) in [
        ("sì", true),
        ("va bene", true),
        ("tienila", false),
        ("no", false),
    ] {
        let r = to(Utt::says(word), bye(2500));
        assert_clean(&r);
        assert_eq!(
            r.port("confirm.answer"),
            vec![confirm(yes, "voice_reflex")],
            "{word}"
        );
    }
    // What Vosk hears, what was said.
    for (word, said) in [
        ("annulla", "Annulla l'altra."),
        ("[unk]", "Annulla."),
        ("non annullare", "Non annullarla."),
    ] {
        let heard = cat(vec![hear(said, 800), answer("Va bene."), bye(500)]);
        let r = to(Utt::says(word), heard);
        assert_clean(&r);
        assert!(r.port("confirm.answer").is_empty(), "{said}: {:?}", r.port);
        let turn = &r.port("turn")[1];
        assert_eq!(
            (&turn["text"], &turn["answers"]),
            (&json!(said), &json!(42))
        );
    }
    let r = to(
        short_yes(),
        cat(vec![hear("Annulla l'altra.", 800), bye(1000)]),
    );
    assert!(r.port("confirm.answer").is_empty(), "{:?}", r.port);
    let r = to(
        short_yes(),
        cat(vec![hear("Sì, annullala.", 800), bye(1000)]),
    );
    assert_clean(&r);
    assert_eq!(
        r.port("confirm.answer"),
        vec![confirm(true, "voice_reflex")]
    );

    let r = run_setup(
        Setup::new(
            sc(cat(vec![
                hello(),
                hear("annulla", 800),
                answer("Va bene."),
                bye(500),
            ])),
            vec![
                press(When::View(Phase::Home), 100, || cancel_question(true)),
                press(When::Ms(300), 0, talk),
            ],
        )
        .utts(vec![Utt::says("annulla")]),
    );
    assert_clean(&r);
    assert!(r.port("confirm.answer").is_empty(), "{:?}", r.port);
    assert_eq!(r.port("turn").len(), 1);
}

/// The listening cue's echo, a pause, then the answer: Home Assistant would take the echo for the
/// whole command, so it gets the words alone, and all of them ("annulla l'altra" is no yes).
#[test]
fn c03_a_cancel_answered_after_the_cue_and_a_pause_reaches_home_assistant() {
    // What Vosk hears, what was said. A plain yes so long after a sound is judged there too.
    let cases = [("annulla", "Annulla l'altra."), ("sì", "Sì.")];
    each(cases, |(word, said)| {
        let utt = Utt::after_a_sound((0.1, 0.8), word, (3.0, 4.3));
        let heard = cat(vec![hear_command(said, 1200), answer("Va bene."), bye(500)]);
        let r = run_setup(
            Setup::new(
                asking(600, late_question(), heard),
                vec![
                    TALK_AT_HOME,
                    press(When::Port("turn", 1), 300, || cancel_question(false)),
                ],
            )
            .utts(vec![chiudi(), utt]),
        );
        assert_clean(&r);
        assert!(r.port("confirm.answer").is_empty(), "{said}: {:?}", r.port);
        let turn = &r.port("turn")[1];
        assert_eq!(
            (&turn["text"], &turn["answers"]),
            (&json!(said), &json!(42))
        );
    });
}

/// The microphone off on the screen: Talk listens all the same, but the brain's question opens
/// nothing by itself and stays on the screen with its buttons.
#[test]
fn c03_a_question_does_not_listen_with_the_microphone_off() {
    let r = run_setup(
        Setup::new(
            asking(600, late_question(), bye(2000)),
            vec![
                press(When::View(Phase::Home), 100, || {
                    UiEvent::ControlTile("mic".into())
                }),
                press(When::Ms(200), 0, || UiEvent::Talk),
                press(When::Port("turn", 1), 50, question),
            ],
        )
        .utts(vec![chiudi(), Utt::says("sì")]),
    );
    assert_clean(&r);
    assert_eq!(r.outcomes(), vec![pair("talk", "question")]);
    let listened = r.views.iter().filter(|p| **p == Phase::Listening).count();
    assert_eq!(listened, 1, "{:?}", r.views);
    assert!(r.port("confirm.answer").is_empty(), "{:?}", r.port);
}

/// What could not be done while a question waits is said after its answer, not over it.
#[test]
fn c03_what_went_wrong_waits_for_the_question() {
    let mut s = Setup::new(
        sc(cat(vec![hello(), bye(2000)])),
        vec![
            press(When::View(Phase::Home), 100, question),
            press(When::Ms(100), 0, || {
                UiEvent::LaterNotSet("Tolgo X: no.".into())
            }),
            press(When::Ms(500), 0, || UiEvent::QuestionClosed {
                id: 42,
                yes: Some(false),
                via: "screen".into(),
            }),
        ],
    );
    s.voice = true;
    let r = run_setup(s);
    assert_eq!(r.said, ["Va bene, lascio stare. Tolgo X: no."]);
    assert_eq!(r.cues("error"), 1);
}

/// The question on the screen, a new conversation (Talk): it answers nothing.
fn new_conversation(utt: Utt, rest: Vec<Step>) -> Run {
    run_setup(
        Setup::new(
            sc(cat(vec![hello(), rest])),
            vec![
                press(When::View(Phase::Home), 100, question),
                press(When::Ms(300), 0, talk),
            ],
        )
        .utts(vec![utt]),
    )
}

#[test]
fn c04_yes_in_a_new_conversation_goes_to_home_assistant() {
    let r = new_conversation(
        Utt::says("sì"),
        cat(vec![hear("sì", 800), answer("Va bene."), bye(500)]),
    );
    assert_clean(&r);
    assert!(r.port("confirm.answer").is_empty());
    assert_eq!(
        r.port("turn"),
        vec![json!({"cmd": "turn", "id": 1, "text": "sì", "answers": null})]
    );
    assert_eq!(r.summary.detections_sent, 1);
    assert_eq!(r.outcomes(), vec![pair("talk", "played")]);
}

#[test]
fn c04_no_in_a_new_conversation_ends_quietly() {
    let r = new_conversation(Utt::says("no"), bye(3500));
    assert_clean(&r);
    assert_eq!(r.port, vec![json!({"cmd": "listening"})]);
    assert_eq!(r.summary.detections_sent, 0);
    assert_eq!(r.outcomes(), vec![pair("talk", "reflex")]);
}

#[test]
fn c05_stop_in_the_window_is_a_no() {
    let r = window(
        Utt::silent(),
        &[press(When::View(Phase::Listening), 300, stop)],
    );
    assert_clean(&r);
    assert_eq!(r.port("confirm.answer"), vec![confirm(false, "stop")]);
    assert_eq!(r.outcomes()[1], pair("follow_up", "stopped"));
}

#[test]
fn c05_stop_in_another_conversation_answers_nothing() {
    let r = run_setup(
        Setup::new(
            sc(cat(vec![hello(), bye(2500)])),
            vec![
                press(When::View(Phase::Home), 100, question),
                press(When::Ms(200), 0, talk),
                press(When::View(Phase::Listening), 300, stop),
            ],
        )
        .utts(vec![Utt::silent()]),
    );
    assert_clean(&r);
    assert!(r.port("confirm.answer").is_empty());
    assert_eq!(r.outcomes(), vec![pair("talk", "stopped")]);
}

#[test]
fn c05_stop_over_a_ringing_timer_stops_the_bell_only() {
    let r = run_setup(
        Setup::new(
            sc(cat(vec![hello(), bye(3500)])),
            vec![
                press(When::View(Phase::Home), 100, || {
                    UiEvent::TimerStart(1, None)
                }),
                press(When::View(Phase::Ringing), 100, question),
                press(When::Ms(200), 0, stop),
            ],
        )
        .utts(vec![]),
    );
    assert_clean(&r);
    assert_eq!(r.summary.rung.len(), 1);
    assert!(r.port("confirm.answer").is_empty());
    let ringing = r.views.iter().rposition(|p| *p == Phase::Ringing).unwrap();
    assert!(
        r.views[ringing..].contains(&Phase::Home),
        "the bell stopped: {:?}",
        r.views
    );
    assert!(r.summary.conversations.is_empty());
}

#[test]
fn c06_a_tap_in_the_window_answers_once_and_ends_it() {
    for yes in [true, false] {
        let tap: fn() -> UiEvent = if yes {
            || UiEvent::QuestionAnswer { id: 42, yes: true }
        } else {
            || UiEvent::QuestionAnswer { id: 42, yes: false }
        };
        let r = window(
            Utt::silent(),
            &[press(When::View(Phase::Listening), 300, tap)],
        );
        assert_clean(&r);
        assert_eq!(r.port("confirm.answer"), vec![confirm(yes, "screen")]);
        assert_eq!(r.outcomes()[1], pair("follow_up", "question"));
        assert_eq!(r.summary.detections_sent, 1);
    }
}

#[test]
fn c07_the_confirming_second_rings_once_and_stop_takes_the_yes_back() {
    let r = run_setup(
        Setup::new(
            sc(cat(vec![hello(), bye(3500)])),
            vec![
                press(When::View(Phase::Home), 100, || {
                    UiEvent::QuestionPending(42, now_ms() + 1000)
                }),
                press(When::Ms(50), 0, || UiEvent::HouseDone),
                // At home, inside the second: the stop word's No.
                press(When::Ms(100), 0, stop),
                press(When::Ms(1300), 0, || UiEvent::QuestionClosed {
                    id: 42,
                    yes: Some(false),
                    via: "stop".into(),
                }),
                // After the second and the close: nothing to answer.
                press(When::Ms(100), 0, stop),
            ],
        )
        .utts(vec![]),
    );
    assert_clean(&r);
    assert_eq!(r.cues("success"), 1, "{:?}", r.summary.cues);
    assert_eq!(r.port("confirm.answer"), vec![confirm(false, "stop")]);
}

#[test]
fn c08_the_window_closes_unanswered_quietly() {
    let r = run_setup(
        Setup::new(
            asking(
                1500,
                late_question(),
                cat(vec![hear("sì", 800), answer("Va bene."), bye(500)]),
            ),
            asking_presses(&[
                press(When::View(Phase::Listening), 300, || {
                    UiEvent::QuestionClosed {
                        id: 42,
                        yes: None,
                        via: "timeout".into(),
                    }
                }),
                // Later, a "sì" in a new conversation is for Home Assistant (C04).
                press(When::View(Phase::Home), 300, talk),
            ]),
        )
        .utts(vec![chiudi(), Utt::silent(), Utt::says("sì")]),
    );
    assert_clean(&r);
    assert_eq!(
        r.outcomes(),
        vec![
            pair("talk", "question"),
            pair("follow_up", "question"),
            pair("talk", "played")
        ]
    );
    assert!(r.port("confirm.answer").is_empty());
    assert_eq!(r.cues("error"), 0);
    assert_eq!(r.cues("not_understood"), 0);
    // The window's end sent nothing to Home Assistant; the "sì" waited for the asking run.
    assert_eq!(r.summary.detections_sent, 2);
}

/// The window released to Home Assistant (the reflexes were unsure of the "sì"): its transcript
/// `heard`, then what the brain did (`events`), then Home Assistant's `said`.
fn window_with_ha(heard: &str, said: &str, events: &[Press]) -> Run {
    let mut presses = vec![];
    presses.extend_from_slice(events);
    run_setup(
        Setup::new(
            asking(
                1500,
                late_question(),
                cat(vec![
                    hear(heard, 800),
                    vec![Step::Sleep { ms: 800 }],
                    answer(said),
                    bye(2500),
                ]),
            ),
            asking_presses(&presses),
        )
        .utts(vec![chiudi(), Utt::says("sì").conf(0.5)]),
    )
}

#[test]
fn c09_a_yes_heard_by_home_assistant_swallows_its_done() {
    let r = window_with_ha(
        "sì",
        "Fatto.",
        &[
            press(When::Port("turn", 2), 50, || {
                UiEvent::QuestionPending(42, now_ms() + 1000)
            }),
            press(When::Ms(100), 0, || UiEvent::HouseDone),
            press(When::Ms(100), 0, || UiEvent::QuestionClosed {
                id: 42,
                yes: Some(true),
                via: "voice_ha".into(),
            }),
        ],
    );
    assert_clean(&r);
    assert_eq!(
        r.port("turn")[1],
        json!({"cmd": "turn", "id": 2, "text": "sì", "answers": 42})
    );
    let ends: Vec<Value> = r
        .port("turn.end")
        .into_iter()
        .filter(|t| t["id"] == 2)
        .collect();
    assert_eq!(ends.len(), 1, "{ends:?}");
    assert!(!r.answers().contains(&"Fatto.".to_string()));
    // Played (acknowledged), no follow-up conversation after it.
    assert_eq!(r.received("played"), 2);
    assert_eq!(
        r.outcomes(),
        vec![pair("talk", "question"), pair("follow_up", "question")]
    );
    // The yes's own sound once; the done card that follows adds none.
    assert_eq!(r.cues("success"), 1, "{:?}", r.summary.cues);
    assert!(r.port("confirm.answer").is_empty(), "the brain answered it");
}

#[test]
fn c10_something_else_in_the_window_plays_normally() {
    let r = window_with_ha("che ore sono", "Sono le dieci.", &[]);
    assert_clean(&r);
    assert_eq!(
        r.port("turn")[1],
        json!({"cmd": "turn", "id": 2, "text": "che ore sono", "answers": 42})
    );
    assert!(r.answers().contains(&"Sono le dieci.".to_string()));
    assert_eq!(r.outcomes()[1], pair("follow_up", "played"));
}

#[test]
fn c11_the_models_words_after_a_no_are_swallowed() {
    let r = window_with_ha(
        "no",
        "Va bene.",
        &[press(When::Port("turn", 2), 50, || {
            UiEvent::QuestionClosed {
                id: 42,
                yes: Some(false),
                via: "voice_ha".into(),
            }
        })],
    );
    assert_clean(&r);
    assert!(!r.answers().contains(&"Va bene.".to_string()));
    assert_eq!(
        r.outcomes(),
        vec![pair("talk", "question"), pair("follow_up", "question")]
    );
}

#[test]
fn c12_the_asking_runs_error_is_swallowed() {
    let r = run_setup(
        Setup::new(
            asking(
                200,
                vec![Step::SendError {
                    text: "intent failed".into(),
                    code: "intent-failed".into(),
                }],
                bye(2500),
            ),
            asking_presses(&[]),
        )
        .utts(vec![chiudi(), Utt::says("sì")]),
    );
    assert_clean(&r);
    assert_eq!(r.cues("error"), 0);
    assert_eq!(
        r.outcomes(),
        vec![pair("talk", "question"), pair("follow_up", "reflex")]
    );
    assert_eq!(
        r.port("confirm.answer"),
        vec![confirm(true, "voice_reflex")]
    );
}

#[test]
fn c13_a_run_that_never_ends_is_given_up_after_three_seconds() {
    // No reflexes: the gate only waits for the previous run.
    let r = run_setup(
        Setup::new(
            sc(cat(vec![
                hello(),
                hear("che tempo fa", 1000),
                vec![Step::Sleep { ms: 300 }, Step::ForgetRun],
                hear("che ore sono", 1500),
                answer("Sono le dieci."),
                bye(500),
            ])),
            vec![
                TALK_AT_HOME,
                press(When::Port("turn", 1), 50, stop),
                press(When::View(Phase::Home), 50, talk),
            ],
        )
        .mic(vec![Utt::says(""), Utt::says("").speech(&[(0.3, 3.0)])]),
    );
    assert_clean(&r);
    let transcript = r
        .record
        .sent
        .iter()
        .find(|s| s.1 == "transcript")
        .unwrap()
        .0;
    assert_eq!(r.record.run_pipelines.len(), 2);
    let gap = r.record.run_pipelines[1] - transcript;
    assert!((2.9..5.0).contains(&gap), "{gap} s");
    assert_eq!(
        r.outcomes(),
        vec![pair("talk", "stopped"), pair("talk", "played")]
    );
    // The speech of the wait went with it (the buffer, then live).
    assert!(r.record.audio_seconds >= 2.5, "{}", r.record.audio_seconds);
}

#[test]
fn c14_a_plain_conversation_tells_the_brain_its_turn() {
    let r = run_setup(
        Setup::new(
            sc(cat(vec![
                hello(),
                hear("che tempo fa", 800),
                answer("Sole."),
                bye(500),
            ])),
            vec![TALK_AT_HOME],
        )
        .mic(vec![Utt::says("")]),
    );
    assert_clean(&r);
    assert_eq!(
        r.port,
        vec![
            json!({"cmd": "listening"}),
            json!({"cmd": "turn", "id": 1, "text": "che tempo fa", "answers": null}),
            json!({"cmd": "turn.end", "id": 1, "said": "Sole."}),
        ]
    );
}

#[test]
fn c14_a_stopped_conversation_ends_its_turn_once_with_nothing_said() {
    let r = run_setup(
        Setup::new(
            sc(cat(vec![
                hello(),
                hear("che tempo fa", 800),
                vec![Step::Sleep { ms: 500 }],
                answer("Sole."),
                bye(500),
            ])),
            vec![TALK_AT_HOME, press(When::Port("turn", 1), 50, stop)],
        )
        .mic(vec![Utt::says("")]),
    );
    assert_clean(&r);
    assert_eq!(
        r.port,
        vec![
            json!({"cmd": "listening"}),
            json!({"cmd": "turn", "id": 1, "text": "che tempo fa", "answers": null}),
            json!({"cmd": "turn.end", "id": 1, "said": ""}),
        ]
    );
    assert_eq!(r.outcomes(), vec![pair("talk", "stopped")]);
}

#[test]
fn c15_talk_right_after_stop_never_plays_the_old_answer() {
    let r = run_setup(
        Setup::new(
            sc(cat(vec![
                hello(),
                hear("che tempo fa", 800),
                vec![Step::Sleep { ms: 500 }],
                answer("Vecchia risposta."),
                hear("che ore sono", 800),
                answer("Sono le dieci."),
                bye(500),
            ])),
            vec![
                TALK_AT_HOME,
                press(When::Port("turn", 1), 50, stop),
                press(When::View(Phase::Home), 50, talk),
            ],
        )
        .mic(vec![Utt::says(""), Utt::says("")]),
    );
    assert_clean(&r);
    assert_eq!(r.answers(), vec!["Sono le dieci.".to_string()]);
    assert_eq!(
        r.outcomes(),
        vec![pair("talk", "stopped"), pair("talk", "played")]
    );
    assert_eq!(r.record.run_pipelines.len(), 2);
}

/// A house command done by the brain (its card: HouseDone) when the brain has the turn, then
/// Home Assistant's `after`.
fn house(after: Vec<Step>, think_s: Option<u64>) -> Run {
    let mut s = Setup::new(
        sc(cat(vec![
            hello(),
            hear("accendi la luce", 800),
            vec![Step::Sleep { ms: 400 }],
            after,
        ])),
        vec![
            TALK_AT_HOME,
            press(When::Port("turn", 1), 50, || UiEvent::HouseDone),
        ],
    )
    .mic(vec![Utt::says("")]);
    s.think_timeout = think_s.map(std::time::Duration::from_secs);
    run_setup(s)
}

#[test]
fn c16_a_short_answer_after_a_house_command_is_not_spoken() {
    let r = house(cat(vec![answer("Fatto."), bye(500)]), None);
    assert_clean(&r);
    assert_eq!(r.outcomes(), vec![pair("talk", "house_quiet")]);
    assert!(r.answers().is_empty(), "{:?}", r.answers());
    // "I heard you" when the sentence was over, then the "ok".
    let cues = r.summary.cues.iter().filter(|c| **c != "wake");
    assert_eq!(cues.collect::<Vec<_>>(), [&"heard", &"success"]);
}

#[test]
fn c16_silence_after_a_house_command_ends_quietly() {
    let r = house(bye(3000), Some(2));
    assert_clean(&r);
    assert_eq!(r.outcomes(), vec![pair("talk", "house_done_silent")]);
}

#[test]
fn c16_a_long_answer_after_a_house_command_is_spoken() {
    let long = "Ho acceso la luce, ma in quella stanza non trovo nessuna lampada da accendere.";
    let r = house(cat(vec![answer(long), bye(500)]), None);
    assert_clean(&r);
    assert_eq!(r.outcomes(), vec![pair("talk", "played")]);
    assert_eq!(r.answers(), vec![long.to_string()]);
}

/// The brain did the whole sentence without the model: home at once, whatever Home Assistant says
/// seconds later; its turn stays open until then, for the model's calls.
#[test]
fn c16_a_sentence_all_done_does_not_wait_for_the_answer() {
    let long = "Ho acceso la luce, ma in quella stanza non trovo nessuna lampada da accendere.";
    // The second time its card joined the one of the sentence before: no HouseDone.
    for card in [true, false] {
        let mut presses = vec![TALK_AT_HOME];
        if card {
            presses.push(press(When::Port("turn", 1), 50, || UiEvent::HouseDone));
        }
        presses.push(press(When::Port("turn", 1), 50, || {
            UiEvent::SentenceDone(1)
        }));
        // Well before the answer of the first, which comes after three seconds.
        presses.push(press(When::View(Phase::Home), 50, talk));
        let r = run_setup(
            Setup::new(
                sc(cat(vec![
                    hello(),
                    hear("accendi la luce", 800),
                    vec![Step::Sleep { ms: 3000 }],
                    answer(long),
                    hear("che ore sono", 800),
                    answer("Sono le dieci."),
                    bye(500),
                ])),
                presses,
            )
            .mic(vec![Utt::says(""), Utt::says("")]),
        );
        assert_clean(&r);
        assert_eq!(
            r.outcomes(),
            vec![pair("talk", "house_quiet"), pair("talk", "played")]
        );
        assert_eq!(r.answers(), vec!["Sono le dieci.".to_string()]);
        assert_eq!(r.cues("success"), 1, "{:?}", r.summary.cues);
        let turns: Vec<_> = r
            .port
            .iter()
            .filter(|v| v["cmd"] != "listening")
            .map(|v| (v["cmd"].as_str().unwrap(), v["id"].as_u64().unwrap()))
            .collect();
        assert_eq!(
            turns,
            [("turn", 1), ("turn.end", 1), ("turn", 2), ("turn.end", 2)]
        );
    }
}

/// Said of another conversation, it closes nothing.
#[test]
fn c16_all_done_of_another_sentence_is_not_this_ones() {
    let r = run_setup(
        Setup::new(
            sc(cat(vec![
                hello(),
                hear("che tempo fa", 800),
                vec![Step::Sleep { ms: 400 }],
                answer("Sole."),
                bye(500),
            ])),
            vec![
                TALK_AT_HOME,
                press(When::Port("turn", 1), 50, || UiEvent::SentenceDone(7)),
            ],
        )
        .mic(vec![Utt::says("")]),
    );
    assert_clean(&r);
    assert_eq!(r.outcomes(), vec![pair("talk", "played")]);
}

/// A command for later made by the brain when it has the turn ("domani alle 8 spegni la luce"):
/// `events` as its card comes, then Home Assistant's `after`.
fn for_later(events: &[fn() -> UiEvent], after: Vec<Step>, think_s: Option<u64>) -> Run {
    let mut presses = vec![TALK_AT_HOME];
    for (i, e) in events.iter().enumerate() {
        presses.push(if i == 0 {
            press(When::Port("turn", 1), 50, *e)
        } else {
            press(When::Ms(50), 0, *e)
        });
    }
    let mut s = Setup::new(
        sc(cat(vec![
            hello(),
            hear("domani alle otto spegni la luce", 800),
            vec![Step::Sleep { ms: 400 }],
            after,
        ])),
        presses,
    )
    .mic(vec![Utt::says("")]);
    s.think_timeout = think_s.map(std::time::Duration::from_secs);
    run_setup(s)
}

/// For later, the answer is what tells what and when: spoken however short, with one success
/// sound, also when something else is done in the same turn (in either order).
#[test]
fn c16_a_command_for_later_is_told_aloud() {
    let set: fn() -> UiEvent = || UiEvent::LaterSet;
    let done: fn() -> UiEvent = || UiEvent::HouseDone;
    let words = "Domani alle 8 la spengo.";
    for events in [&[set][..], &[set, done], &[done, set]] {
        let r = for_later(events, cat(vec![answer(words), bye(500)]), None);
        assert_clean(&r);
        assert_eq!(r.outcomes(), vec![pair("talk", "played")]);
        assert_eq!(r.answers(), vec![words.to_string()]);
        assert_eq!(r.cues("success"), 1, "{:?}", r.summary.cues);
    }
}

/// Its card is up: a Home Assistant that says nothing is no error.
#[test]
fn c16_silence_after_a_command_for_later_ends_quietly() {
    let r = for_later(&[|| UiEvent::LaterSet], bye(3000), Some(2));
    assert_clean(&r);
    assert_eq!(r.outcomes(), vec![pair("talk", "house_done_silent")]);
}

/// After a yes, it could not be made: the error sound, once, and no success.
#[test]
fn c16_a_command_for_later_not_made_after_a_yes_is_an_error() {
    let r = run_setup(
        Setup::new(
            sc(cat(vec![hello(), bye(1500)])),
            vec![press(When::View(Phase::Home), 200, || {
                UiEvent::LaterNotSet("Tapparella al 20%: Non programmato.".into())
            })],
        )
        .utts(vec![]),
    );
    assert_clean(&r);
    assert_eq!(r.cues("error"), 1, "{:?}", r.summary.cues);
    assert_eq!(r.cues("success"), 0, "{:?}", r.summary.cues);
    assert!(r.summary.conversations.is_empty());
}

/// The milliseconds of audio in the release's burst: the chunks that came within 30 ms of the
/// first.
fn burst_ms(r: &Run) -> usize {
    let chunks: Vec<f64> = r
        .record
        .received
        .iter()
        .filter(|m| m.1 == "audio-chunk")
        .map(|m| m.0)
        .collect();
    chunks.iter().filter(|t| **t - chunks[0] < 0.03).count() * 20
}

#[test]
fn c17_a_partial_that_is_no_reflex_releases_early_and_live() {
    let r = run_setup(
        Setup::new(
            sc(cat(vec![
                hello(),
                hear("raccontami una barzelletta divertente", 3000),
                answer("Eccone una."),
                bye(500),
            ])),
            vec![TALK_AT_HOME],
        )
        .utts(vec![
            Utt::says("raccontami una barzelletta divertente")
                .speech(&[(0.3, 4.0)])
                .partials(&[(0.8, "raccontami"), (1.0, "raccontami barzelletta")]),
        ]),
    );
    assert_clean(&r);
    // Released before the detector's end of speech (4.7 s): the buffer in one burst, then live,
    // and Home Assistant's own end of speech ended it (no audio-stop from the body).
    let burst = burst_ms(&r);
    assert!((800..2500).contains(&burst), "burst {burst} ms");
    assert_eq!(r.received("audio-stop"), 0);
    assert!(r.record.audio_seconds >= 3.0);
    assert_eq!(r.outcomes(), vec![pair("talk", "played")]);
}

#[test]
fn c18_a_prefix_of_a_phrase_is_held_for_the_reflex() {
    let r = run_setup(
        // The answer stays on the screen 5 s.
        Setup::new(sc(cat(vec![hello(), bye(7000)])), vec![TALK_AT_HOME]).utts(vec![
            Utt::says("che ore sono").partials(&[(0.8, "che"), (1.0, "che ore")]),
        ]),
    );
    assert_clean(&r);
    assert_eq!(r.summary.detections_sent, 0);
    assert!(
        r.answers().iter().any(|a| a.starts_with("Sono le")),
        "{:?}",
        r.answers()
    );
    assert_eq!(r.outcomes(), vec![pair("talk", "reflex")]);
}

#[test]
fn c19_a_long_sentence_that_starts_as_a_reflex_goes_live() {
    let r = run_setup(
        Setup::new(
            sc(cat(vec![
                hello(),
                hear("che ore sono a new york", 3000),
                answer("Le nove a New York."),
                bye(500),
            ])),
            vec![TALK_AT_HOME],
        )
        .utts(vec![
            Utt::says("che ore sono")
                .speech(&[(0.3, 4.0)])
                .partials(&[(1.0, "che ore sono"), (1.4, "che ore sono [unk]")]),
        ]),
    );
    assert_clean(&r);
    assert_eq!(r.summary.detections_sent, 1);
    assert!(!r.answers().iter().any(|a| a.starts_with("Sono le")));
    assert_eq!(r.received("audio-stop"), 0);
    assert_eq!(r.outcomes(), vec![pair("talk", "played")]);
}

#[test]
fn c20_a_pause_on_an_open_word_goes_live() {
    let r = run_setup(
        Setup::new(
            sc(cat(vec![
                hello(),
                hear("metti una sveglia alle sette", 3000),
                answer("Sveglia alle sette."),
                bye(500),
            ])),
            vec![TALK_AT_HOME],
        )
        .utts(vec![
            Utt::says("metti una sveglia alle").speech(&[(0.3, 1.3), (2.6, 3.2)]),
        ]),
    );
    assert_clean(&r);
    assert_eq!(r.summary.detections_sent, 1);
    assert_eq!(r.received("audio-stop"), 0, "live: Home Assistant ends it");
    assert!(r.record.audio_seconds >= 3.0);
}

#[test]
fn c21_only_noise_ends_quietly() {
    let r = run_setup(
        Setup::new(sc(cat(vec![hello(), bye(4500)])), vec![TALK_AT_HOME]).utts(vec![Utt::silent()]),
    );
    assert_clean(&r);
    assert_eq!(r.summary.detections_sent, 0);
    assert_eq!(r.outcomes(), vec![pair("talk", "no speech")]);
    assert_eq!(r.cues("not_understood"), 1);
}

#[test]
fn c21_the_helper_lost_in_the_middle_releases() {
    let r = run_setup(
        Setup::new(
            sc(cat(vec![
                hello(),
                hear("che ore sono", 1500),
                answer("Sono le dieci."),
                bye(500),
            ])),
            vec![TALK_AT_HOME],
        )
        .utts(vec![
            Utt::says("che ore sono").speech(&[(0.3, 3.0)]).lost_at(1.0),
        ]),
    );
    assert_clean(&r);
    assert_eq!(r.summary.detections_sent, 1);
    assert_eq!(r.outcomes(), vec![pair("talk", "played")]);
}

/// A plain conversation whose answer is `said`, then `rest`.
fn answered(said: &str, rest: Vec<Step>) -> Run {
    run_setup(
        Setup::new(
            sc(cat(vec![
                hello(),
                hear("ricordami di chiamare", 800),
                answer(said),
                rest,
            ])),
            vec![TALK_AT_HOME],
        )
        .mic(vec![Utt::says(""), Utt::says("")]),
    )
}

#[test]
fn c22_a_real_question_listens_again() {
    let r = answered(
        "A che ora?",
        cat(vec![hear("alle cinque", 800), answer("Va bene."), bye(500)]),
    );
    assert_clean(&r);
    // The brain knows that the answer goes on from the request.
    let turns = r.port("turn");
    assert_eq!(turns[0]["follows"], Value::Null, "{turns:?}");
    assert_eq!(
        (&turns[1]["text"], &turns[1]["follows"]),
        (&json!("alle cinque"), &json!(true)),
        "{turns:?}"
    );
    assert_eq!(
        r.outcomes(),
        vec![pair("talk", "played"), pair("follow_up", "played")]
    );
}

#[test]
fn c22_a_real_question_listens_again_over_a_reminder() {
    // A reminder left full screen (until OK, maybe for hours) does not keep a question of
    // Alfred's from being answered.
    let r = run_setup(
        Setup::new(
            sc(cat(vec![
                hello(),
                hear("ricordami di chiamare", 800),
                answer("A che ora?"),
                hear("alle cinque", 800),
                answer("Va bene."),
                bye(500),
            ])),
            vec![
                press(When::View(Phase::Home), 50, || UiEvent::Notice(true)),
                press(When::Ms(50), 0, talk),
            ],
        )
        .mic(vec![Utt::says(""), Utt::says("")]),
    );
    assert_clean(&r);
    assert_eq!(
        r.outcomes(),
        vec![pair("talk", "played"), pair("follow_up", "played")]
    );
}

#[test]
fn c22_a_question_does_not_listen_with_the_microphone_off() {
    // Muted while he asks: no Listening that hears nothing.
    let r = run_setup(
        Setup::new(
            sc(cat(vec![
                hello(),
                hear("ricordami di chiamare", 800),
                answer("A che ora?"),
                bye(2500),
            ])),
            vec![
                TALK_AT_HOME,
                press(When::View(Phase::Speaking), 0, || {
                    UiEvent::ControlTile("mic".into())
                }),
            ],
        )
        .mic(vec![Utt::says(""), Utt::says("")]),
    );
    assert_clean(&r);
    assert_eq!(r.outcomes(), vec![pair("talk", "played")]);
    assert_eq!(r.record.run_pipelines.len(), 1);
    let speaking = r.views.iter().position(|p| *p == Phase::Speaking).unwrap();
    assert!(
        !r.views[speaking..].contains(&Phase::Listening),
        "no listening: {:?}",
        r.views
    );
}

#[test]
fn c22_a_courtesy_question_does_not() {
    let r = answered("Fatto. C'è altro?", bye(2000));
    assert_clean(&r);
    assert_eq!(r.outcomes(), vec![pair("talk", "played")]);
}

#[test]
fn c22_an_empty_answer_does_not() {
    let r = answered("", bye(2000));
    assert_clean(&r);
    assert_eq!(r.outcomes(), vec![pair("talk", "played")]);
}

/// Conversation mode (Settings) switched on at the home, then a plain conversation answered
/// `said`, then `rest`; the window lasts 1.5 s, at most `max()` in a row.
fn conversing(said: &str, max: fn() -> UiEvent, mic: Vec<Utt>, rest: Vec<Step>) -> Run {
    run_setup(conversing_setup(said, max, rest, &[]).mic(mic))
}

/// [`conversing`]'s setup, with `more` after its Talk; the microphone (and the reflexes, if
/// any) are the caller's.
fn conversing_setup(said: &str, max: fn() -> UiEvent, rest: Vec<Step>, more: &[Press]) -> Setup {
    let mut presses = vec![
        press(When::View(Phase::Home), 50, || {
            UiEvent::ConversationMode(true)
        }),
        press(When::Ms(50), 0, max),
        press(When::Ms(50), 0, talk),
    ];
    presses.extend_from_slice(more);
    let mut s = Setup::new(
        sc(cat(vec![
            hello(),
            hear("che ore sono", 800),
            answer(said),
            rest,
        ])),
        presses,
    );
    s.follow_up = Some(std::time::Duration::from_millis(1500));
    s
}

/// A window that heard something (a cough, the television): Home Assistant got it and found no
/// words in it.
fn noise() -> Vec<Step> {
    not_transcribed("stt-no-text-recognized")
}

/// Home Assistant got the satellite's audio and its run ends with the error `code`.
fn not_transcribed(code: &str) -> Vec<Step> {
    vec![
        Step::WaitDetection { timeout_ms: 9000 },
        Step::CollectAudio {
            min_ms: 800,
            max_ms: 12000,
        },
        Step::SendError {
            text: "No text recognized".into(),
            code: code.into(),
        },
    ]
}

/// The window closed as one nobody spoke in: no error's sound, no error's face.
fn assert_window_closed_quietly(r: &Run) {
    assert_clean(r);
    assert_eq!(
        r.outcomes(),
        vec![pair("talk", "played"), pair("follow_up", "no speech")]
    );
    assert_eq!(r.cues("error"), 0, "{:?}", r.summary.cues);
    assert_eq!(r.cues("not_understood"), 0, "{:?}", r.summary.cues);
}

#[test]
fn c26_conversation_mode_listens_again_after_a_plain_answer() {
    let r = conversing(
        "Sono le cinque.",
        || UiEvent::ConversationMax(3),
        vec![Utt::says(""), Utt::says(""), Utt::silent()],
        cat(vec![
            hear("e domani che giorno è", 800),
            answer("Sabato."),
            bye(2500),
        ]),
    );
    assert_clean(&r);
    assert_eq!(r.answers(), vec!["Sono le cinque.", "Sabato."]);
    assert_eq!(
        r.outcomes(),
        vec![
            pair("talk", "played"),
            pair("follow_up", "played"),
            pair("follow_up", "stopped")
        ]
    );
    // The window nobody spoke in closed without a sound and without the error's face.
    assert_eq!(r.cues("error"), 0, "{:?}", r.summary.cues);
    assert_eq!(r.cues("not_understood"), 0);
    assert!(!r.views.contains(&Phase::Error), "{:?}", r.views);
    // Nor did Home Assistant hear it: no run for the third.
    assert_eq!(r.record.run_pipelines.len(), 2);
}

#[test]
fn c26_a_silent_window_without_reflexes_opens_no_run() {
    // No reflex helper: the window holds its audio and opens Home Assistant's pipeline only
    // when its detector hears speech. Nobody speaks: Home Assistant never transcribes the room.
    let r = conversing(
        "Sono le cinque.",
        || UiEvent::ConversationMax(3),
        vec![Utt::says(""), Utt::silent()],
        bye(3000),
    );
    assert_clean(&r);
    assert_eq!(
        r.outcomes(),
        vec![pair("talk", "played"), pair("follow_up", "stopped")]
    );
    assert_eq!(r.record.run_pipelines.len(), 1);
    assert_eq!(r.summary.detections_sent, 1);
    assert_eq!(r.cues("error"), 0, "{:?}", r.summary.cues);
    assert_eq!(r.cues("not_understood"), 0);
}

#[test]
fn c26_conversation_mode_stops_after_the_most_in_a_row() {
    // One window at most: the second answer goes back to the wake word.
    let r = conversing(
        "Sono le cinque.",
        || UiEvent::ConversationMax(1),
        vec![Utt::says(""), Utt::says("")],
        cat(vec![
            hear("e domani che giorno è", 800),
            answer("Sabato."),
            bye(2500),
        ]),
    );
    assert_clean(&r);
    assert_eq!(
        r.outcomes(),
        vec![pair("talk", "played"), pair("follow_up", "played")]
    );
    assert_eq!(r.record.run_pipelines.len(), 2);
}

#[test]
fn c26_conversation_mode_counts_a_question_in_its_windows() {
    // Noise heard in the only window and answered with a question ("Può ripetere?"): the
    // question counts as one more in a row, so the microphone does not open again.
    let r = conversing(
        "Sono le cinque.",
        || UiEvent::ConversationMax(1),
        vec![Utt::says(""), Utt::says("")],
        cat(vec![
            hear("la colonna può ripetere", 800),
            answer("Mi perdoni, non ho capito. Può ripetere?"),
            bye(2500),
        ]),
    );
    assert_clean(&r);
    assert_eq!(
        r.outcomes(),
        vec![pair("talk", "played"), pair("follow_up", "played")]
    );
    assert_eq!(r.record.run_pipelines.len(), 2);
}

#[test]
fn c26_conversation_mode_leaves_a_question_its_whole_turn() {
    // A question of his is answered well after the window's 1.5 s would have closed.
    let r = conversing(
        "A che ora?",
        || UiEvent::ConversationMax(3),
        vec![
            Utt::says(""),
            Utt {
                speech: vec![(3.0, 3.8)],
                ..Utt::says("")
            },
            Utt::silent(),
        ],
        cat(vec![
            hear("alle cinque", 4000),
            answer("Va bene."),
            bye(2500),
        ]),
    );
    assert_clean(&r);
    assert_eq!(r.answers(), vec!["A che ora?", "Va bene."]);
    assert_eq!(r.cues("error"), 0, "{:?}", r.summary.cues);
}

#[test]
fn c26_a_noise_in_the_window_ends_it_quietly() {
    // No reflexes: Home Assistant hears the window live and answers "no text" within it.
    let r = conversing(
        "Sono le cinque.",
        || UiEvent::ConversationMax(3),
        vec![Utt::says(""), Utt::says("")],
        cat(vec![noise(), bye(2500)]),
    );
    assert_window_closed_quietly(&r);
    assert_eq!(r.record.run_pipelines.len(), 2);
}

#[test]
fn c26_a_noise_the_reflexes_sent_on_ends_the_window_quietly() {
    // The reflexes heard something that is no reflex (the television's words) and sent it to
    // Home Assistant, which found no text in it.
    let r = run_setup(
        conversing_setup(
            "Sono le cinque.",
            || UiEvent::ConversationMax(3),
            cat(vec![noise(), bye(2500)]),
            &[],
        )
        .utts(vec![chiudi(), chiudi()]),
    );
    assert_window_closed_quietly(&r);
    assert_eq!(r.record.run_pipelines.len(), 2);
}

#[test]
fn c26_a_window_kept_for_speech_with_no_end_heard_closes_quietly() {
    // Someone (the television) keeps speaking in the window: it is kept open for a whole
    // turn, Home Assistant never hears an end of speech, the listening time runs out. Nobody
    // asked for the window: it closes without the error's sound or face. Short pauses keep
    // the body's own detector hearing speech (a steady sound would stop counting).
    let chatter: Vec<(f32, f32)> = (0..60).map(|i| (i as f32, i as f32 + 0.8)).collect();
    let mut s = conversing_setup(
        "Sono le cinque.",
        || UiEvent::ConversationMax(3),
        cat(vec![
            vec![
                Step::WaitDetection { timeout_ms: 9000 },
                Step::ExpectAudioStop { timeout_ms: 9000 },
                Step::SendError {
                    text: "No text recognized".into(),
                    code: "stt-no-text-recognized".into(),
                },
            ],
            bye(1500),
        ]),
        &[],
    )
    .mic(vec![Utt::says(""), Utt::says("").speech(&chatter)]);
    s.listen_timeout = Some(std::time::Duration::from_secs(3));
    let r = run_setup(s);
    assert_clean(&r);
    assert_eq!(
        r.outcomes(),
        vec![pair("talk", "played"), pair("follow_up", "stopped")]
    );
    assert_eq!(r.record.run_pipelines.len(), 2);
    assert_eq!(r.cues("error"), 0, "{:?}", r.summary.cues);
    assert_eq!(r.cues("not_understood"), 0);
}

#[test]
fn c26_no_text_after_the_wake_word_is_still_an_error() {
    // Without the reflexes nothing tells silence from a request nobody understood (C28 has the
    // case with them): the user is told.
    let r = run_setup(
        Setup::new(
            sc(cat(vec![hello(), noise(), bye(1500)])),
            vec![TALK_AT_HOME],
        )
        .mic(vec![Utt::says("")]),
    );
    assert!(r.record.failures.is_empty(), "{:?}", r.record.failures);
    assert_eq!(r.cues("error"), 1, "{:?}", r.summary.cues);
    assert!(r.views.contains(&Phase::Error), "{:?}", r.views);
}

#[test]
fn c26_no_window_with_the_microphone_off() {
    // Muted while he speaks: the answer ends the conversation, as with the mode off.
    let r = run_setup(
        conversing_setup(
            "Sono le cinque.",
            || UiEvent::ConversationMax(3),
            bye(2500),
            &[press(When::View(Phase::Speaking), 0, || {
                UiEvent::ControlTile("mic".into())
            })],
        )
        .mic(vec![Utt::says(""), Utt::says("")]),
    );
    assert_clean(&r);
    assert_eq!(r.outcomes(), vec![pair("talk", "played")]);
    assert_eq!(r.record.run_pipelines.len(), 1);
}

#[test]
fn c26_no_window_over_a_ringing_timer() {
    // A timer comes due while Alfred thinks (it waits for the conversation's end): after the
    // answer the bell rings, and no window opens over it to send the bell to Home Assistant.
    let mut s = Setup::new(
        sc(cat(vec![
            hello(),
            hear("che ore sono", 800),
            vec![Step::Sleep { ms: 2500 }],
            answer("Sono le cinque."),
            bye(2500),
        ])),
        vec![
            press(When::View(Phase::Home), 50, || {
                UiEvent::ConversationMode(true)
            }),
            press(When::Ms(50), 0, || UiEvent::ConversationMax(3)),
            press(When::Ms(0), 0, || UiEvent::TimerStart(1, None)),
            press(When::Ms(50), 0, talk),
        ],
    )
    .mic(vec![Utt::says(""), Utt::says("")]);
    s.follow_up = Some(std::time::Duration::from_millis(1500));
    let r = run_setup(s);
    assert_clean(&r);
    assert_eq!(r.summary.rung.len(), 1);
    assert_eq!(r.outcomes(), vec![pair("talk", "played")]);
    assert_eq!(r.record.run_pipelines.len(), 1);
    let speaking = r.views.iter().position(|p| *p == Phase::Speaking).unwrap();
    assert!(
        r.views[speaking..].contains(&Phase::Ringing),
        "the bell after the answer: {:?}",
        r.views
    );
    assert!(
        !r.views[speaking..].contains(&Phase::Listening),
        "no window: {:?}",
        r.views
    );
}

#[test]
fn c26_no_window_over_a_reminder() {
    // Its chime every 15 s would be heard in the window.
    let r = run_setup(
        conversing_setup(
            "Sono le cinque.",
            || UiEvent::ConversationMax(3),
            bye(2500),
            &[press(When::Ms(0), 0, || UiEvent::Notice(true))],
        )
        .mic(vec![Utt::says(""), Utt::says("")]),
    );
    assert_clean(&r);
    assert_eq!(r.outcomes(), vec![pair("talk", "played")]);
    assert_eq!(r.record.run_pipelines.len(), 1);
}

#[test]
fn c26_no_window_while_music_plays() {
    // AirPlay music is only ducked: a window would hear it as speech.
    let mut s = conversing_setup(
        "Sono le cinque.",
        || UiEvent::ConversationMax(3),
        bye(2500),
        &[],
    )
    .mic(vec![Utt::says(""), Utt::says("")]);
    s.music = true;
    let r = run_setup(s);
    assert_clean(&r);
    assert_eq!(r.outcomes(), vec![pair("talk", "played")]);
    assert_eq!(r.record.run_pipelines.len(), 1);
}

#[test]
fn c26_without_conversation_mode_a_plain_answer_ends_it() {
    let r = answered("Sono le cinque.", bye(2500));
    assert_clean(&r);
    assert_eq!(r.outcomes(), vec![pair("talk", "played")]);
    assert_eq!(r.record.run_pipelines.len(), 1);
}

/// Do not disturb does not silence the success sound of a spoken yes received, as it does not
/// silence a house command's (the rule: the user just asked and waits for it; only the
/// speaker busy with an answer or the bell holds it back).
#[test]
fn c23_do_not_disturb_keeps_the_yes_received_sound() {
    let r = run_setup(
        Setup::new(
            sc(cat(vec![hello(), bye(2500)])),
            vec![
                press(When::View(Phase::Home), 100, || {
                    UiEvent::DoNotDisturb(Some(now_ms() / 1000 + 3600))
                }),
                press(When::Ms(100), 0, question),
                press(When::Ms(100), 0, || {
                    UiEvent::QuestionPending(42, now_ms() + 1000)
                }),
            ],
        )
        .utts(vec![]),
    );
    assert_clean(&r);
    assert_eq!(r.cues("success"), 1, "{:?}", r.summary.cues);
    // At home the question only shows: no conversation.
    assert!(r.summary.conversations.is_empty());
}

/// A question that needs the PIN (another room's, with the device held to one): the asking
/// answer is swallowed as always, but the microphone never opens for it; a touched yes is no
/// answer, the PIN's is sent as such.
#[test]
fn c27_a_question_with_the_pin_opens_no_microphone() {
    let r = run_setup(
        Setup::new(
            asking(1500, late_question(), bye(2500)),
            vec![
                TALK_AT_HOME,
                press(When::Port("turn", 1), 50, || {
                    UiEvent::PinQuestion(42, "Chiudo la tapparella?".into())
                }),
                press(When::Ms(600), 0, || UiEvent::QuestionAnswer {
                    id: 42,
                    yes: true,
                }),
                press(When::Ms(100), 0, || UiEvent::PinAnswer(42)),
            ],
        )
        .utts(vec![chiudi(), Utt::says("sì")]),
    );
    assert_clean(&r);
    let listening = r.views.iter().filter(|p| **p == Phase::Listening).count();
    assert_eq!(listening, 1, "only the request's: {:?}", r.views);
    assert!(r.answers().is_empty(), "{:?}", r.answers());
    assert_eq!(r.port("confirm.answer"), vec![confirm(true, "pin")]);
    assert_eq!(r.summary.detections_sent, 1);
}

/// A command for later that needs a yes, or the PIN, is asked as one for now: the same question,
/// so the same microphone (or none) and the same answers.
#[test]
fn c27_a_command_for_later_is_asked_as_one_for_now() {
    const WHAT: &str = "Domani alle 8:00 sposto la tapparella del soggiorno al 20%?";
    let ask = |asks: fn() -> UiEvent, answers: &[Press]| {
        let mut presses = vec![TALK_AT_HOME, press(When::Port("turn", 1), 50, asks)];
        presses.extend_from_slice(answers);
        let r = run_setup(
            Setup::new(asking(1500, late_question(), bye(2500)), presses)
                .utts(vec![chiudi(), Utt::says("sì")]),
        );
        assert_clean(&r);
        let listening = r.views.iter().filter(|p| **p == Phase::Listening).count();
        (listening, r.port("confirm.answer"))
    };
    let (listening, answers) = ask(|| UiEvent::Question(42, WHAT.into()), &[]);
    assert_eq!(listening, 2, "the request, and its answer");
    assert_eq!(answers, vec![confirm(true, "voice_reflex")]);
    let (listening, answers) = ask(
        || UiEvent::PinQuestion(42, WHAT.into()),
        &[press(When::Ms(600), 0, || UiEvent::PinAnswer(42))],
    );
    assert_eq!(listening, 1, "a yes would be no answer");
    assert_eq!(answers, vec![confirm(true, "pin")]);
}

/// At home, Cancel on the pad is a No like any other; the PIN of a question that asks none
/// opens nothing.
#[test]
fn c28_no_closes_a_question_with_the_pin() {
    let r = run_setup(
        Setup::new(
            sc(cat(vec![hello(), bye(2000)])),
            vec![
                press(When::View(Phase::Home), 100, || {
                    UiEvent::PinQuestion(42, "Chiudo la tapparella?".into())
                }),
                press(When::Ms(200), 0, || UiEvent::QuestionAnswer {
                    id: 42,
                    yes: false,
                }),
                press(When::Ms(100), 0, || UiEvent::QuestionClosed {
                    id: 42,
                    yes: Some(false),
                    via: "screen".into(),
                }),
                press(When::Ms(100), 0, question),
                press(When::Ms(100), 0, || UiEvent::PinAnswer(42)),
            ],
        )
        .utts(vec![]),
    );
    assert_clean(&r);
    assert_eq!(r.port("confirm.answer"), vec![confirm(false, "screen")]);
    assert!(r.summary.conversations.is_empty());
}

/// With the reflexes off (`install.sh --no-reflexes`) the words are the language's all the same,
/// never their keys: a question answered No, one nobody answers, an alarm, timers.
#[test]
fn c30_without_the_reflexes_the_words_are_said() {
    let said = |scenario: Vec<Step>, presses: Vec<Press>, alarm: bool| {
        let mut s = Setup::new(sc(scenario), presses);
        s.voice = true;
        s.alarm = alarm;
        run_setup(s).said
    };
    let closed = |event: fn() -> UiEvent| {
        said(
            cat(vec![hello(), bye(2000)]),
            vec![
                press(When::View(Phase::Home), 100, || {
                    UiEvent::PinQuestion(42, "Chiudo la tapparella?".into())
                }),
                press(When::Ms(200), 0, event),
            ],
            false,
        )
    };
    let no = closed(|| UiEvent::QuestionClosed {
        id: 42,
        yes: Some(false),
        via: "screen".into(),
    });
    assert_eq!(no, ["Va bene, lascio stare."]);
    let expired = closed(|| UiEvent::QuestionClosed {
        id: 42,
        yes: None,
        via: "timeout".into(),
    });
    assert_eq!(expired, ["Nessuna risposta: lascio stare."]);
    // Another language chosen on the screen: its words from then on.
    let steps = cat(vec![hello(), bye(2000)]);
    let presses = vec![
        press(When::View(Phase::Home), 100, || {
            UiEvent::Language("en".into())
        }),
        press(When::Ms(100), 0, || {
            UiEvent::PinQuestion(42, "Close the shutter?".into())
        }),
        press(When::Ms(200), 0, || UiEvent::QuestionClosed {
            id: 42,
            yes: Some(false),
            via: "screen".into(),
        }),
    ];
    assert_eq!(said(steps, presses, false), ["All right, I'll leave it."]);

    let alarm = said(cat(vec![hello(), bye(2000)]), vec![], true);
    assert!(
        alarm.iter().any(|t| t.starts_with("Sveglia delle ")),
        "{alarm:?}"
    );
    let timer = |name: Option<&str>| {
        Step::TimerStarted(wyoming::TimerStarted {
            id: "t".into(),
            total_seconds: 1,
            name: name.map(String::from),
            start_hours: None,
            start_minutes: None,
            start_seconds: Some(1),
        })
    };
    for (name, words) in [
        (None, "Il timer di un secondo è finito."),
        (Some("pasta"), "Il timer «pasta» è finito."),
    ] {
        let steps = cat(vec![hello(), vec![timer(name)], bye(3000)]);
        let timer = said(steps, vec![], false);
        assert!(timer.iter().any(|t| t == words), "{timer:?}");
    }
}

/// No microphone opens for the answer to a question that needs the PIN: a "no" (or "basta") after
/// the wake word closes it, a "sì" is no answer to it and goes to Home Assistant as any words.
#[test]
fn c29_a_spoken_no_closes_a_question_with_the_pin() {
    let said = |word: &'static str, rest: Vec<Step>| {
        let r = run_setup(
            Setup::new(
                sc(cat(vec![hello(), rest])),
                vec![
                    press(When::View(Phase::Home), 100, || {
                        UiEvent::PinQuestion(42, "Per spegnere X serve il PIN.".into())
                    }),
                    press(When::Ms(300), 0, talk),
                ],
            )
            .utts(vec![Utt::says(word)]),
        );
        assert_clean(&r);
        r
    };
    for word in ["no", "basta"] {
        let r = said(word, bye(3500));
        assert_eq!(
            r.port("confirm.answer"),
            vec![confirm(false, "voice_reflex")],
            "{word}"
        );
        assert_eq!(r.summary.detections_sent, 0, "{word}");
        assert_eq!(r.outcomes(), vec![pair("talk", "reflex")], "{word}");
    }
    let r = said(
        "sì",
        cat(vec![hear("sì", 800), answer("Va bene."), bye(500)]),
    );
    assert!(r.port("confirm.answer").is_empty(), "{:?}", r.port);
    assert_eq!(
        r.port("turn"),
        vec![json!({"cmd": "turn", "id": 1, "text": "sì", "answers": null})]
    );
}

/// The stop word too, while that question waits on the screen: it is listened for then, and is a
/// No. A question with a Yes and a No is as it was: its time runs out by itself.
#[test]
fn c29_the_stop_word_closes_a_question_with_the_pin() {
    let stopped = |asks: fn() -> UiEvent| {
        let mut s = Setup::new(
            sc(cat(vec![hello(), bye(2500)])),
            vec![press(When::View(Phase::Home), 300, asks)],
        )
        .utts(vec![]);
        s.stop_word = true;
        let r = run_setup(s);
        assert_clean(&r);
        assert!(r.summary.conversations.is_empty());
        r.port("confirm.answer")
    };
    assert_eq!(
        stopped(|| UiEvent::PinQuestion(42, "Per spegnere X serve il PIN.".into())),
        vec![confirm(false, "stop")]
    );
    assert_eq!(stopped(question), Vec::<Value>::new());
}

/// The asking turn's `turn.end`s and their times, and the first time the fake sent `kind`
/// after the transcript of the asking request.
fn asking_end(r: &Run, kind: &str) -> (Vec<Value>, f64, f64) {
    let ends: Vec<Value> = r
        .port("turn.end")
        .into_iter()
        .filter(|t| t["id"] == 1)
        .collect();
    let at: Vec<f64> = r
        .port_at
        .iter()
        .filter(|p| p.1["cmd"] == "turn.end" && p.1["id"] == 1)
        .map(|p| p.0)
        .collect();
    assert_eq!(at.len(), 1, "one turn.end of the asking turn: {ends:?}");
    let transcript = r.sent_times("transcript")[0];
    let sent = r
        .sent_times(kind)
        .into_iter()
        .find(|t| *t > transcript)
        .unwrap_or_else(|| panic!("no {kind} after the transcript"));
    (ends, at[0], sent)
}

#[test]
fn c25_the_asking_turn_ends_with_its_runs_answer() {
    // The question closes the asking conversation while Home Assistant's run still works on
    // it (the model may call the tool again): its turn stays open for the brain until the
    // run's words come, then ends once with nothing said.
    let r = window(Utt::says("sì"), &[]);
    assert_clean(&r);
    let (ends, end_at, synth_at) = asking_end(&r, "synthesize");
    assert_eq!(ends, vec![json!({"cmd": "turn.end", "id": 1, "said": ""})]);
    assert!(
        end_at >= synth_at,
        "turn.end at {end_at:.2} s, the run's answer at {synth_at:.2} s"
    );
}

#[test]
fn c25_the_asking_turn_ends_with_its_runs_error() {
    let r = run_setup(
        Setup::new(
            asking(
                1500,
                vec![Step::SendError {
                    text: "intent failed".into(),
                    code: "intent-failed".into(),
                }],
                bye(2000),
            ),
            asking_presses(&[]),
        )
        .utts(vec![chiudi(), Utt::says("sì")]),
    );
    assert_clean(&r);
    let (ends, end_at, error_at) = asking_end(&r, "error");
    assert_eq!(ends, vec![json!({"cmd": "turn.end", "id": 1, "said": ""})]);
    assert!(
        end_at >= error_at,
        "turn.end at {end_at:.2} s, the run's error at {error_at:.2} s"
    );
}

#[test]
fn c25_the_asking_turn_ends_at_the_cap_of_a_run_that_never_ends() {
    // The run never ends; the answer is no reflex (unsure): it waits for the run, at most 3 s,
    // and only then the asking turn ends and the answer's run opens.
    let r = run_setup(
        Setup::new(
            asking(
                0,
                vec![Step::ForgetRun],
                cat(vec![hear("forse", 800), answer("Come vuole."), bye(2500)]),
            ),
            asking_presses(&[]),
        )
        .utts(vec![chiudi(), Utt::says("forse").conf(0.5)]),
    );
    assert_clean(&r);
    let (ends, end_at, _) = asking_end(&r, "transcript");
    assert_eq!(ends, vec![json!({"cmd": "turn.end", "id": 1, "said": ""})]);
    let transcript = r.sent_times("transcript")[0];
    assert!(
        end_at - transcript >= 2.5,
        "turn.end {:.2} s after the asking transcript",
        end_at - transcript
    );
    assert_eq!(r.record.run_pipelines.len(), 2);
    let second = &r.port("turn")[1];
    assert_eq!(second["answers"], 42, "{second}");
}

#[test]
fn c26_a_run_quiet_after_its_question_is_over_without_a_wait() {
    // Seen 13/11: after the question the model answers nothing; Home Assistant ends the run
    // then without a word to the satellite. The next utterance, seconds later, must not wait
    // 3 s for a run that is long over.
    let r = run_setup(
        Setup::new(
            asking(
                0,
                vec![Step::ForgetRun],
                cat(vec![
                    vec![Step::Sleep { ms: 5000 }],
                    hear("forse", 800),
                    answer("Come vuole."),
                    bye(2500),
                ]),
            ),
            vec![
                TALK_AT_HOME,
                press(When::Port("turn", 1), 50, question),
                press(When::Port("confirm.answer", 1), 7000, talk),
            ],
        )
        .utts(vec![
            chiudi(),
            Utt::says("no"),
            Utt::says("forse").conf(0.5),
        ]),
    );
    assert_clean(&r);
    assert_eq!(
        r.port("confirm.answer"),
        vec![confirm(false, "voice_reflex")]
    );
    assert_eq!(r.record.run_pipelines.len(), 2);
    let no_at = r.port_times("confirm.answer")[0];
    let gap = r.record.run_pipelines[1] - no_at;
    // 7 s, the speech and the reflex's verdict; the old wait added 3 s more.
    assert!(gap < 10.0, "the second run {gap:.2} s after the no");
    // The asking turn ended once, before the new one.
    let ends: Vec<Value> = r
        .port("turn.end")
        .into_iter()
        .filter(|t| t["id"] == 1)
        .collect();
    assert_eq!(ends, vec![json!({"cmd": "turn.end", "id": 1, "said": ""})]);
}

/// Home Assistant's run fails at once with `stt-provider-missing` (an integration reloading
/// after the setup wrote the agent's instructions).
fn provider_missing() -> Vec<Step> {
    vec![
        Step::WaitDetection { timeout_ms: 9000 },
        Step::SendError {
            text: "No speech-to-text provider".into(),
            code: "stt-provider-missing".into(),
        },
    ]
}

#[test]
fn c27_a_missing_speech_to_text_is_tried_once_more_with_the_same_audio() {
    let r = run_setup(
        Setup::new(
            sc(cat(vec![
                hello(),
                provider_missing(),
                hear("che ore sono", 800),
                answer("Sono le cinque."),
                bye(1500),
            ])),
            vec![TALK_AT_HOME],
        )
        .mic(vec![Utt::says("")]),
    );
    assert_clean(&r);
    assert_eq!(r.outcomes(), vec![pair("talk", "played")]);
    assert_eq!(r.record.run_pipelines.len(), 2);
    assert_eq!(r.answers(), vec!["Sono le cinque."]);
    assert_eq!(r.cues("error"), 0, "{:?}", r.summary.cues);
    assert_eq!(r.cues("heard"), 1, "{:?}", r.summary.cues);
}

#[test]
fn c27_a_missing_speech_to_text_is_tried_only_once() {
    let r = run_setup(
        Setup::new(
            sc(cat(vec![
                hello(),
                provider_missing(),
                provider_missing(),
                bye(1500),
            ])),
            vec![TALK_AT_HOME],
        )
        .mic(vec![Utt::says("")]),
    );
    assert!(r.record.failures.is_empty(), "{:?}", r.record.failures);
    assert_eq!(r.record.run_pipelines.len(), 2);
    assert_eq!(r.cues("error"), 1, "{:?}", r.summary.cues);
    assert!(r.views.contains(&Phase::Error), "{:?}", r.views);
}

/// Sound the body's detector takes for speech (a chair, a breath) and its recognizer finds no
/// words in, late enough that the gate gives it to Home Assistant ("no words yet").
fn sound_without_words() -> Utt {
    Utt::says("").speech(&[(2.5, 3.1)])
}

/// The wake word, then `utt`; Home Assistant hears it and its run ends with the error `code`.
fn woken_then(utt: Utt, code: &str) -> Run {
    run_setup(
        Setup::new(
            sc(cat(vec![hello(), not_transcribed(code), bye(1500)])),
            vec![],
        )
        .utts(vec![utt])
        .wake(),
    )
}

/// The conversation closed with no error shown, no error's sound and nothing said.
fn assert_closed_silently(r: &Run, why: &str) {
    assert_clean(r);
    assert_eq!(r.outcomes(), vec![pair("wake", "no speech")], "{why}");
    assert_eq!(r.cues("error"), 0, "{why}: {:?}", r.summary.cues);
    assert!(!r.views.contains(&Phase::Speaking), "{why}: {:?}", r.views);
    assert!(r.answers().is_empty(), "{why}: {:?}", r.answers());
    assert_eq!(r.received("played"), 0, "{why}");
    // Back to the wake word (Offline is the fake Home Assistant leaving at the end).
    let last = r.views.iter().rfind(|p| **p != Phase::Offline);
    assert_eq!(last, Some(&Phase::Home), "{why}: {:?}", r.views);
}

/// The failure is shown and heard, as for any request that went wrong.
fn assert_failed(r: &Run, code: &str) {
    assert!(r.record.failures.is_empty(), "{:?}", r.record.failures);
    assert_eq!(r.record.run_pipelines.len(), 1, "{code}");
    assert_eq!(
        r.outcomes(),
        vec![pair("wake", &format!("error:{code}"))],
        "{code}"
    );
    assert_eq!(r.cues("error"), 1, "{code}: {:?}", r.summary.cues);
    assert!(r.views.contains(&Phase::Error), "{code}: {:?}", r.views);
}

#[test]
fn c28_the_wake_word_then_silence_closes_silently() {
    // Not a sound: the body ends it by itself, Home Assistant is never asked.
    let r = run_setup(
        Setup::new(sc(cat(vec![hello(), bye(4500)])), vec![])
            .utts(vec![Utt::silent()])
            .wake(),
    );
    assert_closed_silently(&r, "silence");
    assert!(r.record.run_pipelines.is_empty());
    // Only the body's own two soft notes, as after the Talk button (C21): no error.
    assert_eq!(r.cues("not_understood"), 1, "{:?}", r.summary.cues);
}

#[test]
fn c28_no_text_and_no_words_after_the_wake_word_closes_silently() {
    // A sound without words: Home Assistant is asked, and finds no text in it either.
    let code = "stt-no-text-recognized";
    let r = woken_then(sound_without_words(), code);
    assert_closed_silently(&r, code);
    assert_eq!(r.record.run_pipelines.len(), 1);
    assert_eq!(r.cues("not_understood"), 0, "{:?}", r.summary.cues);
    assert_eq!(r.cues("heard"), 0, "{:?}", r.summary.cues);
}

#[test]
fn c28_a_failed_stream_and_no_words_after_the_wake_word_closes_silently() {
    // A streaming speech-to-text that answers an empty text with a failure (OpenAI's).
    let code = "stt-stream-failed";
    let r = woken_then(sound_without_words(), code);
    assert_closed_silently(&r, code);
    assert_eq!(r.record.run_pipelines.len(), 1);
    assert_eq!(r.cues("not_understood"), 0, "{:?}", r.summary.cues);
    assert_eq!(r.cues("heard"), 0, "{:?}", r.summary.cues);
}

/// The turn the brain gets for conversation `id` when nobody said its words: it asks for nothing,
/// answers no question and goes on from no other sentence.
fn nobodys_turn(id: u64) -> Value {
    json!({"cmd": "turn", "id": id, "text": "…", "answers": null})
}

/// How the brain's turn of conversation `id` ended.
fn turn_ends(r: &Run, id: u64) -> Vec<Value> {
    let mut all = r.port("turn.end");
    all.retain(|t| t["id"] == id);
    all
}

/// OpenAI's transcription may write its own prompt for a noise without words: as no text, though
/// Home Assistant's agent answers it. Nothing is shown or said; the brain has a turn in which
/// nobody asked for anything, or it would weigh the agent's tools by an earlier sentence
/// (b36 in its own scenarios).
#[test]
fn c31_the_transcriptions_own_prompt_is_silence() {
    let hint = home_companion::ha::setup::speech_hints("it").unwrap().1;
    let noise = || cat(vec![hear(hint, 800), answer("Mi dica."), bye(1500)]);
    let r = run_setup(
        Setup::new(sc(cat(vec![hello(), noise()])), vec![])
            .utts(vec![sound_without_words()])
            .wake(),
    );
    assert_clean(&r);
    assert_eq!(r.outcomes(), vec![pair("wake", "no speech")]);
    assert!(r.answers().is_empty(), "{:?}", r.answers());
    assert!(!r.views.contains(&Phase::Speaking), "{:?}", r.views);
    assert_eq!(r.cues("error"), 0, "{:?}", r.summary.cues);
    // Home Assistant is told that its answer has played, or it would wait for it.
    assert_eq!(r.received("played"), 1);
    // Its turn lasts as long as the run, and nothing of it is kept.
    assert_eq!(r.port("turn"), vec![nobodys_turn(1)]);
    let end = json!({"cmd": "turn.end", "id": 1, "said": ""});
    assert_eq!(turn_ends(&r, 1), vec![end.clone()]);
    let answered = r.sent_times("synthesize")[0];
    assert!(r.port_times("turn.end")[0] >= answered, "{:?}", r.port_at);

    // In a conversation mode window, which it closes: no other opens after it.
    let r = conversing(
        "Sono le cinque.",
        || UiEvent::ConversationMax(3),
        vec![Utt::says(""), Utt::says("")],
        noise(),
    );
    assert_window_closed_quietly(&r);
    assert_eq!(r.answers(), vec!["Sono le cinque."]);
    assert_eq!(r.port("turn")[1..], [nobodys_turn(2)]);

    // Over the brain's question, in a sentence the reflexes left to Home Assistant.
    let r = run_setup(confirming(Utt::says("[unk]"), noise(), &[]));
    assert_clean(&r);
    assert_eq!(r.outcomes()[1], pair("follow_up", "no speech"));
    assert_eq!(r.port("turn")[1..], [nobodys_turn(2)]);
    assert!(r.port("confirm.answer").is_empty(), "{:?}", r.port);

    // Stopped before the transcript came.
    let slow = cat(vec![
        vec![
            Step::WaitDetection { timeout_ms: 9000 },
            Step::Sleep { ms: 2500 },
            Step::SendTranscript { text: hint.into() },
        ],
        answer("Mi dica."),
        bye(500),
    ]);
    let setup = |more: Press| {
        Setup::new(sc(cat(vec![hello(), slow.clone()])), vec![more])
            .utts(vec![sound_without_words()])
            .wake()
    };
    let r = run_setup(setup(press(When::View(Phase::Thinking), 100, stop)));
    assert_clean(&r);
    assert_eq!(r.outcomes(), vec![pair("wake", "stopped")]);
    assert!(r.answers().is_empty(), "{:?}", r.answers());
    assert_eq!(r.port("turn"), vec![nobodys_turn(1)]);
    assert_eq!(turn_ends(&r, 1), vec![end.clone()]);

    // A timer rings over it.
    let r = run_setup(setup(press(When::View(Phase::Thinking), 0, || {
        UiEvent::TimerStart(1, None)
    })));
    assert_clean(&r);
    assert_eq!(r.summary.rung.len(), 1);
    assert_eq!(r.port("turn"), vec![nobodys_turn(1)]);
    assert_eq!(turn_ends(&r, 1), vec![end]);
}

#[test]
fn c28_a_failed_stream_after_heard_words_is_still_an_error() {
    // The body's recognizer heard words: somebody asked something, and it went wrong.
    for code in ["stt-stream-failed", "stt-no-text-recognized"] {
        assert_failed(&woken_then(chiudi(), code), code);
    }
}

#[test]
fn c28_a_failed_stream_without_reflexes_is_still_an_error() {
    // No recognizer of the body's own: nothing says that nobody spoke.
    let code = "stt-stream-failed";
    let r = run_setup(
        Setup::new(
            sc(cat(vec![hello(), not_transcribed(code), bye(1500)])),
            vec![],
        )
        .mic(vec![sound_without_words()])
        .wake(),
    );
    assert_failed(&r, code);
}

#[test]
fn c28_another_failure_without_words_is_still_an_error() {
    // Not speech-to-text's way of saying "nothing": the user should know.
    let code = "stt-provider-unsupported-metadata";
    assert_failed(&woken_then(sound_without_words(), code), code);
}

/// An answer too short for the body's recognizer: its detector hears it, its text is empty.
fn short_yes() -> Utt {
    Utt::says("").speech(&[(1.0, 1.3)])
}

/// "Chiudi la tapparella", answered with a question of Alfred's (not the brain's Yes/No one),
/// then `utt` in the listening it opens and `rest`.
fn asked_back(utt: Utt, rest: Vec<Step>) -> Run {
    run_setup(asked_back_setup(vec![utt], rest))
}

fn asked_back_setup(utts: Vec<Utt>, rest: Vec<Step>) -> Setup {
    let mut all = vec![chiudi()];
    all.extend(utts);
    Setup::new(
        sc(cat(vec![
            hello(),
            hear("chiudi la tapparella", 800),
            answer("Intendeva la tapparella dello studio?"),
            rest,
        ])),
        vec![TALK_AT_HOME],
    )
    .utts(all)
}

/// The brain's question 42 ("Chiudo la tapparella?") over the asking request, `utt` in the
/// listening it opens, then `rest` and `more`. The question comes well after the microphone has
/// closed: a loaded machine's scripted one must notice that a new utterance begins.
fn confirming(utt: Utt, rest: Vec<Step>, more: &[Press]) -> Setup {
    let mut presses = vec![TALK_AT_HOME, press(When::Port("turn", 1), 300, question)];
    presses.extend_from_slice(more);
    Setup::new(asking(600, late_question(), rest), presses).utts(vec![chiudi(), utt])
}

/// The cases a few at a time: each is a whole conversation of several seconds.
fn each<T: Send>(cases: impl IntoIterator<Item = T>, test: impl Fn(T) + Sync) {
    let cases = std::sync::Mutex::new(cases.into_iter().collect::<Vec<T>>());
    let next = || cases.lock().unwrap().pop();
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                while let Some(case) = next() {
                    test(case);
                }
            });
        }
    });
}

/// The second conversation ended as one nobody spoke in: nothing shown, heard, said.
fn assert_nobody_answered(r: &Run, why: &str) {
    assert!(
        r.record.failures.is_empty(),
        "{why}: {:?}",
        r.record.failures
    );
    assert_eq!(r.outcomes()[1], pair("follow_up", "no speech"), "{why}");
    for cue in ["error", "not_understood", "cancelled"] {
        assert_eq!(r.cues(cue), 0, "{why}: {:?}", r.summary.cues);
    }
    assert!(!r.views.contains(&Phase::Error), "{why}: {:?}", r.views);
}

/// The last run Home Assistant was asked for ends at speech-to-text: its agent hears nothing.
fn assert_words_only(r: &Run, why: &str) {
    let runs: Vec<&Value> = (r.record.received.iter())
        .filter(|m| m.1 == "run-pipeline")
        .map(|m| &m.2["end_stage"])
        .collect();
    assert_eq!(runs, ["tts", "asr"], "{why}");
}

#[test]
fn c32_a_short_yes_to_a_question_goes_to_home_assistant() {
    let r = asked_back(
        short_yes(),
        cat(vec![hear("sì", 800), answer("Va bene."), bye(500)]),
    );
    assert_clean(&r);
    assert_eq!(
        r.outcomes(),
        vec![pair("talk", "played"), pair("follow_up", "played")]
    );
    assert_eq!(r.port("turn")[1]["text"], json!("sì"));
    // When the listening closes, 3 s after the sound, with all that was heard.
    let sent = r.summary.conversations[1].audio_seconds_sent;
    assert!((4.2..4.6).contains(&sent), "{sent}");
}

#[test]
fn c32_a_calm_answer_after_a_noise_stays_a_reflex() {
    let mut cases = Vec::new();
    for sound in [(1.0, 1.3), (0.1, 1.0)] {
        for at in [(2.3, 2.7), (3.2, 3.6)] {
            for (word, yes) in [
                ("sì", Some(true)),
                ("no", Some(false)),
                ("annulla", Some(false)),
                ("basta", Some(false)),
            ] {
                cases.push((sound, at, word, yes));
                if yes != Some(true) {
                    cases.push((sound, at, word, None));
                }
            }
        }
    }
    each(cases, |(sound, at, word, yes)| {
        let why = format!("{sound:?}, {word} at {at:?}, the brain's: {yes:?}");
        let utt = Utt::after_a_sound(sound, word, at);
        let r = match yes {
            Some(_) => run_setup(confirming(utt, bye(4000), &[])),
            None => asked_back(utt, bye(4000)),
        };
        assert_clean(&r);
        assert_eq!(r.outcomes()[1], pair("follow_up", "reflex"), "{why}");
        assert_eq!(r.record.run_pipelines.len(), 1, "{why}");
        assert_eq!(r.port("turn").len(), 1, "{why}");
        let said: Vec<Value> = yes
            .map(|y| confirm(y, "voice_reflex"))
            .into_iter()
            .collect();
        assert_eq!(r.port("confirm.answer"), said, "{why}");
    });
}

#[test]
fn c32_a_calm_sentence_after_a_noise_is_sent_whole() {
    // The first two may be a "sì" the reflexes did not understand: they go too, with a shorter
    // pause. The third is the listening cue: nobody's.
    let cases = [
        ((1.0, 1.3), hear_command("quella dello studio", 1500)),
        ((0.1, 1.1), hear_command("quella dello studio", 2200)),
        ((0.1, 0.8), hear_command("quella dello studio", 1200)),
    ];
    each(cases, |(sound, hear)| {
        let r = asked_back(
            Utt::after_a_sound(sound, "[unk]", (3.2, 4.5)),
            cat(vec![hear, answer("Va bene."), bye(500)]),
        );
        assert_clean(&r);
        assert_eq!(r.outcomes()[1], pair("follow_up", "played"), "{sound:?}");
        assert_eq!(r.port("turn")[1]["text"], json!("quella dello studio"));
    });
}

#[test]
fn c32_the_cues_echo_alone_is_nobody() {
    let mut cases = Vec::new();
    for echo in [(0.1, 0.7), (0.1, 1.0), (0.2, 0.6)] {
        cases.extend([(echo, false), (echo, true)]);
    }
    each(cases, |(echo, brains)| {
        let why = format!("{echo:?}, the brain's: {brains}");
        let utt = Utt::says("").speech(&[echo]);
        let r = if brains {
            run_setup(confirming(utt, bye(4500), &[]))
        } else {
            asked_back(utt, bye(4500))
        };
        assert_nobody_answered(&r, &why);
        assert_eq!(r.record.run_pipelines.len(), 1, "{why}");
        assert_eq!(r.port("turn").len(), 1, "{why}");
        assert!(r.port("confirm.answer").is_empty(), "{why}");
    });
}

#[test]
fn c32_a_noise_that_does_not_stop_is_not_an_answer() {
    // A hoover, for 8 s; and one noise after another until the listening's time is up.
    let hoover = Utt::says("").speech(&[(1.0, 30.0)]);
    let coughs = [1.0, 3.0, 5.0, 7.0, 9.0, 11.0].map(|t| (t, t + 0.3));
    let coughs = Utt::says("").speech(&coughs);
    let cases = [(hoover, None), (coughs, Some(2500))];
    each(cases, |(utt, limit_ms)| {
        let mut s = asked_back_setup(vec![utt], bye(9000));
        s.listen_timeout = limit_ms.map(std::time::Duration::from_millis);
        let r = run_setup(s);
        let why = format!("a limit of {limit_ms:?} ms");
        assert_nobody_answered(&r, &why);
        assert_eq!(r.record.run_pipelines.len(), 1, "{why}");
    });
}

#[test]
fn c32_silence_after_a_question_asks_home_assistant_nothing() {
    let r = asked_back(Utt::silent(), bye(4500));
    assert_nobody_answered(&r, "silence");
    assert_eq!(r.record.run_pipelines.len(), 1);
}

/// What can go wrong with a sound without words sent to Home Assistant.
#[derive(Debug, Clone, Copy)]
enum Wrong {
    Code(&'static str),
    /// It understood words, then failed.
    CodeAfterWords(&'static str),
    /// It never answers.
    Silent,
    SilentAfterWords,
    /// It leaves while the body listens, or once it has the audio.
    GoneListening,
    GoneThinking,
    /// It drops the run to announce something, before or after it understood.
    Announcement,
    AnnouncementAfterWords,
}

#[test]
fn c32_a_cough_after_a_question_never_shows_an_error() {
    use Wrong::*;
    let all = [
        Code("stt-no-text-recognized"),
        Code("stt-stream-failed"),
        Code("stt-provider-unsupported-metadata"),
        Code("stt-provider-missing"),
        Code("timeout"),
        Code("intent-failed"),
        Code("a-code-of-tomorrow"),
        CodeAfterWords("intent-failed"),
        CodeAfterWords("tts-failed"),
        Silent,
        SilentAfterWords,
        GoneListening,
        GoneThinking,
        Announcement,
        AnnouncementAfterWords,
    ];
    let mut cases = Vec::new();
    for wrong in all {
        cases.push((wrong, false));
        // To the brain's question Home Assistant only transcribes: nothing follows the words.
        if !matches!(
            wrong,
            CodeAfterWords(_) | SilentAfterWords | AnnouncementAfterWords
        ) {
            cases.push((wrong, true));
        }
    }
    each(cases, |(wrong, brains)| {
        let why = format!("{wrong:?}, the brain's: {brains}");
        let sent = || vec![Step::WaitDetection { timeout_ms: 9000 }];
        let failed = |code: &str| {
            vec![Step::SendError {
                text: "It failed".into(),
                code: code.into(),
            }]
        };
        let announced = || {
            vec![
                Step::Sleep { ms: 500 },
                Step::ForgetRun,
                Step::Announce {
                    path: wyoming::fake_ha::announce_wav(),
                },
            ]
        };
        let rest = match wrong {
            Code(code) => cat(vec![not_transcribed(code), bye(3500)]),
            CodeAfterWords(code) => cat(vec![hear("Grazie.", 800), failed(code), bye(1500)]),
            Silent => cat(vec![sent(), bye(2500)]),
            SilentAfterWords => cat(vec![hear("Grazie.", 800), bye(2500)]),
            GoneListening => cat(vec![bye(1000), vec![Step::Sleep { ms: 3000 }]]),
            GoneThinking => cat(vec![sent(), bye(500), vec![Step::Sleep { ms: 1000 }]]),
            Announcement => cat(vec![sent(), announced(), bye(1500)]),
            AnnouncementAfterWords => cat(vec![hear("Grazie.", 800), announced(), bye(1500)]),
        };
        let mut s = if brains {
            confirming(short_yes(), rest, &[])
        } else {
            asked_back_setup(vec![short_yes()], rest)
        };
        s.think_timeout = Some(std::time::Duration::from_millis(1500));
        let r = run_setup(s);
        assert!(r.record.failures.is_empty(), "{why}: {:?}", r.record);
        for cue in ["error", "not_understood", "cancelled"] {
            assert_eq!(r.cues(cue), 0, "{why}: {:?}", r.summary.cues);
        }
        assert!(!r.views.contains(&Phase::Error), "{why}: {:?}", r.views);
        // Ended, whatever it is called, and tried once.
        assert_eq!(r.summary.conversations[1].trigger, "follow_up", "{why}");
        let gone = matches!(wrong, GoneListening);
        assert_eq!(r.record.run_pipelines.len(), 2 - gone as usize, "{why}");
        assert!(r.port("confirm.answer").is_empty(), "{why}");
        // Back to the wake word (Offline: Home Assistant gone, by the test's end in any case).
        let last = r.views.iter().rfind(|p| **p != Phase::Offline);
        if matches!(wrong, GoneListening | GoneThinking) {
            assert_eq!(r.views.last(), Some(&Phase::Offline), "{why}");
        } else {
            assert_eq!(last, Some(&Phase::Home), "{why}: {:?}", r.views);
        }
    });
}

#[test]
fn c32_words_after_a_question_that_fail_are_still_an_error() {
    // The reflexes heard somebody speak: he should know that it went wrong.
    let r = asked_back(
        Utt::after_a_sound((1.0, 1.3), "[unk]", (3.2, 4.5)),
        cat(vec![not_transcribed("stt-stream-failed"), bye(1500)]),
    );
    assert_eq!(
        r.outcomes()[1],
        pair("follow_up", "error:stt-stream-failed")
    );
    assert_eq!(r.cues("error"), 1, "{:?}", r.summary.cues);
}

#[test]
fn c32_the_helper_lost_after_a_question() {
    // Nobody can tell any more whether there were words: Home Assistant listens on, live, and
    // what it hears is an answer as any other, whenever it is said.
    let mut cases = Vec::new();
    for lost_at in [0.1, 0.5, 0.8, 1.1, 1.6] {
        cases.push((lost_at, (0.3, 2.0), None, "quella dello studio"));
        for heard in ["Sì.", "Va bene.", "No, lascia stare."] {
            cases.push((lost_at, (0.3, 2.0), Some(42), heard));
        }
    }
    cases.push((0.3, (1.5, 3.0), None, "quella dello studio"));
    cases.push((0.3, (1.5, 1.9), Some(42), "Sì."));
    // After a sound without words too.
    cases.push((2.5, (1.0, 1.3), Some(42), "Va bene."));
    each(cases, |(lost_at, speech, answers, heard)| {
        let why = format!("lost at {lost_at}, speech {speech:?}, {heard} to {answers:?}");
        let utt = Utt::says("").speech(&[speech]).lost_at(lost_at);
        let rest = cat(vec![hear(heard, 1500), answer("Va bene."), bye(500)]);
        let r = match answers {
            Some(_) => run_setup(confirming(utt, rest, &[])),
            None => asked_back(utt, rest),
        };
        assert_clean(&r);
        let runs: Vec<&Value> = (r.record.received.iter())
            .filter(|m| m.1 == "run-pipeline")
            .map(|m| &m.2["end_stage"])
            .collect();
        assert_eq!(runs, ["tts", "tts"], "{why}");
        let turns = r.port("turn");
        assert_eq!(turns.len(), 2, "{why}: {turns:?}");
        assert_eq!(turns[1]["text"], json!(heard), "{why}");
        assert_eq!(turns[1]["answers"], json!(answers), "{why}");
    });

    // And what goes wrong with it is an error, as with no reflexes at all.
    let code = "intent-failed";
    let r = asked_back(
        short_yes().lost_at(1.6),
        cat(vec![not_transcribed(code), bye(1500)]),
    );
    assert_eq!(
        r.outcomes()[1],
        pair("follow_up", &format!("error:{code}")),
        "{:?}",
        r.record.failures
    );
    assert_eq!(r.cues("error"), 1, "{:?}", r.summary.cues);
}

#[test]
fn c32_a_plain_yes_home_assistant_heard_answers_the_brains_question() {
    each(["sì", "Sì.", "si", "Yes.", "Ja!"], |heard| {
        let r = run_setup(confirming(
            short_yes(),
            cat(vec![hear(heard, 800), bye(1000)]),
            &[],
        ));
        assert_clean(&r);
        assert_words_only(&r, heard);
        // As the reflex it would have been: the brain hears of the yes alone.
        assert_eq!(
            r.port("confirm.answer"),
            vec![confirm(true, "voice_reflex")],
            "{heard}"
        );
        assert_eq!(r.port("turn").len(), 1, "{heard}");
        assert_eq!(r.outcomes()[1], pair("follow_up", "reflex"), "{heard}");
    });
}

#[test]
fn c32_anything_else_leaves_the_brains_question_on_the_screen() {
    let hint = home_companion::ha::setup::speech_hints("it").unwrap().1;
    let heard = [
        "Va bene.",
        "Ok.",
        "Grazie.",
        "Sì, grazie.",
        "Certo.",
        "No.",
        "Basta.",
        "Chiudi la tapparella.",
        "",
        hint,
    ];
    each(heard, |heard| {
        let tap: fn() -> UiEvent = || UiEvent::QuestionAnswer { id: 42, yes: true };
        let r = run_setup(confirming(
            short_yes(),
            // Home Assistant's agent is not asked: the fake fails if its answer is awaited.
            cat(vec![hear(heard, 800), bye(2500)]),
            &[
                press(When::View(Phase::Thinking), 0, || UiEvent::Notice(false)),
                press(When::View(Phase::Home), 700, tap),
            ],
        ));
        assert_nobody_answered(&r, heard);
        assert_words_only(&r, heard);
        assert_eq!(r.port("turn").len(), 1, "{heard}: nothing for the model");
        assert!(r.answers().is_empty(), "{heard}: {:?}", r.answers());
        // Only the button answers it, later.
        assert_eq!(
            r.port("confirm.answer"),
            vec![confirm(true, "screen")],
            "{heard}"
        );
    });
}

#[test]
fn c32_a_question_closed_meanwhile_takes_no_late_yes() {
    // Touched, stopped, expired or replaced by one that needs the PIN while Home Assistant
    // transcribes: its "sì" is nobody's.
    type Case = (&'static str, fn() -> UiEvent, Vec<Value>);
    let cases: [Case; 4] = [
        (
            "touched",
            || UiEvent::QuestionAnswer { id: 42, yes: false },
            vec![confirm(false, "screen")],
        ),
        ("stopped", stop, vec![confirm(false, "stop")]),
        (
            "expired",
            || UiEvent::QuestionClosed {
                id: 42,
                yes: None,
                via: "timeout".into(),
            },
            vec![],
        ),
        (
            "the PIN's",
            || UiEvent::PinQuestion(43, "Apro la tapparella?".into()),
            vec![],
        ),
    ];
    each(cases, |(why, event, answers)| {
        let r = run_setup(confirming(
            short_yes(),
            cat(vec![
                vec![
                    Step::WaitDetection { timeout_ms: 9000 },
                    Step::Sleep { ms: 900 },
                    Step::SendTranscript { text: "sì".into() },
                ],
                bye(1500),
            ]),
            &[
                press(When::View(Phase::Listening), 0, || UiEvent::Notice(false)),
                press(When::View(Phase::Thinking), 300, event),
            ],
        ));
        assert_clean(&r);
        assert_words_only(&r, why);
        assert_eq!(r.port("confirm.answer"), answers, "{why}");
        assert_eq!(r.port("turn").len(), 1, "{why}");
        assert_eq!(r.cues("error"), 0, "{why}: {:?}", r.summary.cues);
    });
}

#[test]
fn c32_a_second_sound_without_words_in_a_row_is_not_sent() {
    // The room makes noise, the transcription makes words up, the model asks to repeat.
    let made_up = || cat(vec![hear("Grazie.", 800), answer("Può ripetere?")]);
    let r = run_setup(asked_back_setup(
        vec![short_yes(), short_yes()],
        cat(vec![made_up(), bye(4500)]),
    ));
    assert_clean(&r);
    assert_eq!(
        r.outcomes(),
        vec![
            pair("talk", "played"),
            pair("follow_up", "played"),
            pair("follow_up", "no speech"),
        ]
    );
    assert_eq!(r.record.run_pipelines.len(), 2);
    assert_eq!(r.cues("not_understood"), 0, "{:?}", r.summary.cues);
    let last = r.views.iter().rfind(|p| **p != Phase::Offline);
    assert_eq!(last, Some(&Phase::Home), "{:?}", r.views);

    // Words between two of them, and the second is sent again.
    let r = run_setup(asked_back_setup(
        vec![short_yes(), chiudi(), short_yes()],
        cat(vec![
            made_up(),
            hear("chiudi la tapparella", 800),
            answer("Quella dello studio?"),
            hear("sì", 800),
            answer("Va bene."),
            bye(500),
        ]),
    ));
    assert_clean(&r);
    assert_eq!(r.record.run_pipelines.len(), 4);

    // So is it after the wake word or a touch.
    let mut s = asked_back_setup(
        vec![short_yes(), short_yes(), chiudi(), short_yes()],
        cat(vec![
            made_up(),
            hear("chiudi la tapparella", 800),
            answer("Quella dello studio?"),
            hear("sì", 800),
            answer("Va bene."),
            bye(500),
        ]),
    );
    // Home after the first answer, after the second, and once the third listening closed.
    for _ in 0..2 {
        s.presses.push(press(When::View(Phase::Speaking), 0, || {
            UiEvent::Notice(false)
        }));
    }
    s.presses.push(press(When::View(Phase::Listening), 0, || {
        UiEvent::Notice(false)
    }));
    s.presses.push(press(When::View(Phase::Home), 200, talk));
    let r = run_setup(s);
    assert_clean(&r);
    assert_eq!(r.record.run_pipelines.len(), 4);
    assert_eq!(r.outcomes()[2], pair("follow_up", "no speech"));
    assert_eq!(r.outcomes()[4], pair("follow_up", "played"));
}

/// A question of Alfred's answered with a short "sì", and the model calls the tool: the brain's
/// question 42, `utt` in the listening it opens, then `rest`.
fn then_confirming(first: Utt, utt: Utt, heard: &str, rest: Vec<Step>) -> Setup {
    let mut s = asked_back_setup(
        // One more, if anything listened again.
        vec![first, utt.clone(), utt],
        cat(vec![
            hear(heard, 800),
            vec![Step::Sleep { ms: 900 }],
            late_question(),
            rest,
        ]),
    );
    s.presses.push(press(When::Port("turn", 2), 300, question));
    s
}

#[test]
fn c32_two_short_yeses_in_a_row_both_arrive() {
    // "Intendeva la tapparella dello studio?" "Sì." "Chiudo la tapparella?" "Sì."
    each([(1.0, 1.3), (2.6, 3.0)], |at| {
        let short = || Utt::says("").speech(&[at]);
        let r = run_setup(then_confirming(
            short(),
            short(),
            "Sì.",
            cat(vec![hear("Sì.", 800), bye(1500)]),
        ));
        assert_clean(&r);
        assert_eq!(r.port("turn")[1]["text"], json!("Sì."), "{at:?}");
        assert_eq!(
            r.port("confirm.answer"),
            vec![confirm(true, "voice_reflex")],
            "{at:?}"
        );
        assert_eq!(r.outcomes()[2], pair("follow_up", "reflex"), "{at:?}");
        assert_eq!(r.record.run_pipelines.len(), 3, "{at:?}");
    });
}

#[test]
fn c32_noise_over_the_brains_question_goes_round_no_more() {
    // The room makes noise and the transcription makes words up, all the time: the brain's
    // question is transcribed once, the agent hears nothing of it, the microphone stays closed.
    each(["Grazie.", "Va bene.", ""], |heard| {
        let r = run_setup(then_confirming(
            short_yes(),
            short_yes(),
            "Grazie.",
            cat(vec![hear(heard, 800), bye(6000)]),
        ));
        assert_clean(&r);
        assert_eq!(
            r.outcomes(),
            vec![
                pair("talk", "played"),
                pair("follow_up", "question"),
                pair("follow_up", "no speech"),
            ],
            "{heard:?}"
        );
        assert_eq!(r.record.run_pipelines.len(), 3, "{heard:?}");
        assert_eq!(r.port("turn").len(), 2, "{heard:?}: nothing for the model");
        assert!(r.port("confirm.answer").is_empty(), "{heard:?}");
        let listened = r.views.iter().filter(|p| **p == Phase::Listening).count();
        assert_eq!(listened, 3, "{heard:?}: {:?}", r.views);
        let last = r.views.iter().rfind(|p| **p != Phase::Offline);
        assert_eq!(last, Some(&Phase::Home), "{heard:?}: {:?}", r.views);
    });
}

#[test]
fn c32_a_short_sound_nobody_was_asked_for_stays_here() {
    // A conversation mode window, opened by no question: a cough or the television in it is
    // not sent.
    let r = run_setup(
        conversing_setup(
            "Sono le cinque.",
            || UiEvent::ConversationMax(3),
            bye(5500),
            &[],
        )
        .utts(vec![chiudi(), short_yes()]),
    );
    assert_window_closed_quietly(&r);
    assert_eq!(r.record.run_pipelines.len(), 1);

    // The wake word, a breath and nothing else: the two soft notes, as with silence.
    let r = run_setup(
        Setup::new(sc(cat(vec![hello(), bye(5500)])), vec![])
            .utts(vec![short_yes()])
            .wake(),
    );
    assert_closed_silently(&r, "a breath");
    assert!(r.record.run_pipelines.is_empty());
    assert_eq!(r.cues("not_understood"), 1, "{:?}", r.summary.cues);
}

/// Who waits for the listening cue and then speaks: Home Assistant takes the end of the name, the
/// cue and the pause for a command already over, and would transcribe those alone.
#[test]
fn c33_words_after_the_cue_and_a_pause_are_the_command() {
    let cue = (0.0, 0.8);
    let unk = |at: (f32, f32)| Utt::after_a_sound(cue, "[unk]", at);
    let cases = [
        // Released while still speaking, by a partial.
        ("live", unk((2.6, 4.4)).partials(&[(3.0, "[unk]")])),
        // Released when the speech is over.
        ("over", unk((2.6, 4.4))),
        // The voice comes back before the empty result does.
        ("soon", unk((1.55, 3.35)).partials(&[(2.2, "[unk]")])),
    ];
    each(cases, |(why, utt)| {
        let steps = cat(vec![
            hello(),
            hear_command("alle dieci spegni la luce", 1700),
            answer("Va bene."),
            bye(500),
        ]);
        let r = run_setup(Setup::new(sc(steps), vec![]).utts(vec![utt]).wake());
        assert!(
            r.record.failures.is_empty(),
            "{why}: {:?}",
            r.record.failures
        );
        assert_eq!(r.outcomes(), vec![pair("wake", "played")], "{why}");
        assert_eq!(r.port("turn")[0]["text"], "alle dieci spegni la luce");
    });
}

/// A short first word the helper did not get ("non"), a pause, the rest: such a sound does not
/// begin a command for Home Assistant, so nothing closes before the rest and the word is sent too.
#[test]
fn c33_a_short_first_word_before_a_pause_is_sent() {
    each([0.18, 0.28], |long| {
        let utt = Utt::after_a_sound((0.6, 0.6 + long), "[unk]", (2.2, 4.0));
        let heard = hear_command("non accendere la luce", 1900);
        let steps = cat(vec![hello(), heard, answer("Va bene."), bye(500)]);
        let r = run_setup(Setup::new(sc(steps), vec![]).utts(vec![utt]).wake());
        let failures = &r.record.failures;
        assert!(failures.is_empty(), "{long}: {failures:?}");
        let sent = r.summary.conversations[0].audio_seconds_sent;
        // The 2.2 s before the rest, but for the middle of the pause.
        assert!(sent > 3.2, "{long}: {sent} s");
    });
}

/// What the wake word's listening hears: the end of the name and the cue, as measured on a device
/// (the cue 0.5 s into the audio, the sound over 0.6 s after it).
const NAME_AND_CUE: (f32, f32) = (0.0, 1.17);

/// The wake word, checked, then `utt`; Home Assistant ends the command by itself and must have at
/// least `speech_ms` of sound in it.
fn checked_wake_then(utt: Utt, speech_ms: u64, why: &str) -> Run {
    let heard = hear_command("accendi la luce prova", speech_ms);
    let steps = cat(vec![hello(), heard, answer("Va bene."), bye(500)]);
    let setup = Setup::new(sc(steps), vec![]).utts(vec![utt]);
    let r = run_setup(setup.checked_wake());
    let failures = &r.record.failures;
    assert!(failures.is_empty(), "{why}: {failures:?}");
    assert_eq!(r.outcomes(), vec![pair("wake", "played")], "{why}");
    assert_eq!(r.port("turn")[0]["text"], "accendi la luce prova", "{why}");
    r
}

/// The cue, a pause of some seconds, a sentence: the helper finds no words in the sentence either
/// (29/12). Home Assistant gets the sentence, without the cue.
#[test]
fn c33_a_sentence_the_helper_does_not_get_after_the_cue_is_the_command() {
    let utt = Utt::after_a_sound(NAME_AND_CUE, "", (3.9, 5.58));
    let r = checked_wake_then(utt, 1600, "no words");
    // 6.4 s were held: what was sent begins in the pause.
    let sent = r.summary.conversations[0].audio_seconds_sent;
    assert!(sent < 5.2, "{sent} s");
}

/// A sentence as it is said: words, and a little silence between them.
fn words_at(from: f32) -> Vec<(f32, f32)> {
    let words = [(0.0, 0.4), (0.52, 0.8), (0.92, 1.3), (1.42, 1.8)];
    words.map(|(a, b)| (from + a, from + b)).to_vec()
}

/// Home Assistant finds no words in what it takes for the command; then the rest.
fn no_words_then(code: &str, then: Vec<Step>) -> Vec<Step> {
    let closed = vec![
        Step::WaitDetection { timeout_ms: 9000 },
        Step::CollectCommand {
            speech_ms: 0,
            max_ms: 12000,
        },
        Step::SendError {
            text: "speech-to-text failed".into(),
            code: code.into(),
        },
    ];
    cat(vec![hello(), closed, then])
}

/// The journal of a device, 29/12: the sound with the cue lasted too long to be only that, so it
/// was sent with the sentence after the pause. Home Assistant adds the silences up, closed the
/// command before the sentence was over and found no words: it gets the sentence alone.
#[test]
fn c33_no_words_up_to_a_pause_sends_what_followed_alone() {
    each(["stt-stream-failed", "stt-no-text-recognized"], |code| {
        let mut utt = Utt::says("").speech(&[(0.0, 1.8)]);
        utt.speech.extend(words_at(4.2));
        let heard = hear_command("accendi la luce prova", 1300);
        let steps = no_words_then(code, cat(vec![heard, answer("Va bene."), bye(500)]));
        let setup = Setup::new(sc(steps), vec![]).utts(vec![utt]);
        let r = run_setup(setup.checked_wake());
        assert_clean(&r);
        assert_eq!(r.outcomes(), vec![pair("wake", "played")], "{code}");
        assert_eq!(r.record.run_pipelines.len(), 2, "{code}");
        assert_eq!(r.cues("error"), 0, "{code}: {:?}", r.summary.cues);
        assert_eq!(r.port("turn").len(), 1, "{code}");
        assert_eq!(r.port("turn")[0]["text"], "accendi la luce prova");
    });
}

/// Two noises: what followed the first is tried once, then nobody spoke, without an error.
#[test]
fn c33_no_words_after_the_pause_either_is_nobody() {
    let code = "stt-stream-failed";
    let mut utt = Utt::says("").speech(&[(0.0, 1.8)]);
    utt.speech.extend(words_at(4.2));
    let again = no_words_then(code, bye(1500)).split_off(hello().len());
    let setup = Setup::new(sc(no_words_then(code, again)), vec![]).utts(vec![utt]);
    let r = run_setup(setup.checked_wake());
    assert_clean(&r);
    assert_eq!(r.outcomes(), vec![pair("wake", "no speech")]);
    assert_eq!(r.record.run_pipelines.len(), 2);
    assert_eq!(r.cues("error"), 0, "{:?}", r.summary.cues);
}

/// What is not the cue may be somebody's words, whatever the helper makes of it: Home Assistant
/// gets it with what follows the pause, as one command.
#[test]
fn c33_nothing_said_before_a_pause_is_lost() {
    let cases = [
        // "Non", long, not understood; a pause; the rest, understood or not.
        ("non, [unk]", (1.6, 2.1), "[unk]", (3.6, 5.0), 1800),
        ("non, nothing", (1.6, 2.1), "", (3.6, 5.0), 1800),
        // A whole sentence the helper does not get, then a noise.
        ("a noise after", (0.9, 2.1), "", (3.2, 3.6), 1100),
    ];
    each(cases, |(why, first, text, then, speech_ms)| {
        checked_wake_then(Utt::after_a_sound(first, text, then), speech_ms, why);
    });
}
