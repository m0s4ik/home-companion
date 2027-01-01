// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The intercom through the whole core: messages in the user's own voice, their answers and a
//! call, with the fake Home Assistant playing the announcements, the other room's signals
//! injected as the hub forwards them, and what goes out recorded in the brain's port.

mod common;

use common::*;
use home_companion::core::{Phase, UiCommand, UiEvent};
use home_companion::intercom::{Action, Button, Cmd, Home, Peer, Press, Shown, Signal, What, Why};
use serde_json::json;
use wyoming::fake_ha::{Scenario, Step, announce_wav, answer_wav};

fn sc(steps: Vec<Step>) -> Scenario {
    let mut all = vec![Step::Connect, Step::RunSatellite, Step::Sleep { ms: 300 }];
    all.extend(steps);
    Scenario {
        ping: false,
        steps: all,
    }
}

fn announce() -> Step {
    Step::Announce {
        path: announce_wav(),
    }
}

/// A message's voice as its brain hands it over: the chime, then a tone up to `ms`. The other
/// announcements here ([`announce`]) have no chime, as Home Assistant's own.
fn voice(ms: usize) -> Step {
    Step::Announce {
        path: voice_file(ms),
    }
}
fn voice_file(ms: usize) -> std::path::PathBuf {
    let mut pcm = home_companion::intercom::chime();
    pcm.extend((pcm.len()..ms * 16).map(|i| ((i as f32 * 0.17).sin() * 6000.0) as i16));
    let data: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + data.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1, 0, 1, 0]);
    wav.extend(16_000u32.to_le_bytes());
    wav.extend(32_000u32.to_le_bytes());
    wav.extend([2, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = format!("hc-voice-{}-{n}.wav", std::process::id());
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, wav).unwrap();
    path
}

fn from_there(kind: &str) -> UiEvent {
    UiEvent::Intercom(Cmd::Signal(Signal {
        kind: kind.into(),
        call: if kind == "message" { "" } else { "c1" }.into(),
        from: THERE.into(),
        from_name: "Kitchen".into(),
        to: vec![HERE.into()],
        length_ms: if kind == "message" { 900 } else { 0 },
        ..Default::default()
    }))
}
fn message() -> UiEvent {
    from_there("message")
}
/// A message of a third room, not the one of the call.
fn third_message() -> UiEvent {
    UiEvent::Intercom(Cmd::Signal(Signal {
        kind: "message".into(),
        call: String::new(),
        from: "assist_satellite.attic".into(),
        from_name: "Attic".into(),
        to: vec![HERE.into()],
        length_ms: 1400,
        ..Default::default()
    }))
}
fn ring() -> UiEvent {
    from_there("ring")
}
fn talks() -> UiEvent {
    from_there("talk")
}
fn hangs_up() -> UiEvent {
    from_there("hangup")
}
fn yes() -> UiEvent {
    UiEvent::Intercom(Cmd::Button(Button::Yes))
}
fn no() -> UiEvent {
    UiEvent::Intercom(Cmd::Button(Button::No))
}
fn close() -> UiEvent {
    UiEvent::Intercom(Cmd::Button(Button::Close))
}
fn ask(action: Action) -> UiEvent {
    UiEvent::Intercom(Cmd::Ask {
        id: 7,
        action,
        to: Peer {
            entities: vec![THERE.into()],
            name: "Kitchen".into(),
        },
    })
}
fn ask_message() -> UiEvent {
    ask(Action::Message)
}
fn ask_record() -> UiEvent {
    ask(Action::Record)
}
fn quiet() -> UiEvent {
    UiEvent::DoNotDisturb(Some(u64::MAX))
}

fn rooms() -> UiEvent {
    let room = |name: &str, entity: &str| Peer {
        entities: vec![entity.into()],
        name: name.into(),
    };
    UiEvent::Intercom(Cmd::Rooms(vec![
        room("Attic", "assist_satellite.attic"),
        room("Kitchen", THERE),
    ]))
}
fn touch(p: Press) -> UiEvent {
    UiEvent::Intercom(Cmd::Press(p))
}
fn call_kitchen() -> UiEvent {
    touch(Press::Call("Kitchen".into()))
}
fn call_nowhere() -> UiEvent {
    touch(Press::Call("Cellar".into()))
}
fn tell_all() -> UiEvent {
    touch(Press::All)
}
fn listen_again() -> UiEvent {
    touch(Press::Listen)
}
fn reply_last() -> UiEvent {
    touch(Press::Reply)
}

/// What the widget was told, in order.
fn homes(r: &Run) -> Vec<Home> {
    r.ui.iter()
        .filter_map(|c| match c {
            UiCommand::IntercomHome(h) => Some(h.clone()),
            _ => None,
        })
        .collect()
}

fn shown(r: &Run) -> Vec<Option<Shown>> {
    r.ui.iter()
        .filter_map(|c| match c {
            UiCommand::Intercom(v) => Some(v.as_ref().map(|v| v.shown)),
            _ => None,
        })
        .collect()
}

fn message_window(heard: bool, again: bool) -> Option<Shown> {
    Some(Shown::Message { heard, again })
}

fn signals(r: &Run) -> Vec<String> {
    r.port("intercom.signal")
        .iter()
        .map(|s| {
            let why = s["why"].as_str().unwrap();
            let kind = s["kind"].as_str().unwrap();
            if why.is_empty() {
                kind.to_string()
            } else {
                format!("{kind}:{why}")
            }
        })
        .collect()
}

fn speaking(r: &Run) -> usize {
    r.views.iter().filter(|v| **v == Phase::Speaking).count()
}

fn clean(r: &Run) {
    assert!(r.record.failures.is_empty(), "{:?}", r.record.failures);
    assert!(!r.views.contains(&Phase::Error), "{:?}", r.views);
}

/// "Tell the kitchen that …": the model calls the tool while it thinks, and the words just said
/// go there; the model's own answer is played as ever.
#[test]
fn the_words_just_said_go_as_a_message() {
    let r = run_setup(
        Setup::new(
            sc(vec![
                Step::WaitDetection { timeout_ms: 9000 },
                Step::CollectAudio {
                    min_ms: 900,
                    max_ms: 12000,
                },
                Step::SendTranscript {
                    text: "tell the kitchen I am coming down".into(),
                },
                Step::Sleep { ms: 500 },
                Step::SendSynthesize {
                    text: "Told the kitchen.".into(),
                },
                Step::SendWav { path: answer_wav() },
                Step::ExpectPlayed { timeout_ms: 4000 },
                Step::Sleep { ms: 300 },
                Step::Disconnect,
            ]),
            vec![
                TALK_AT_HOME,
                press(When::View(Phase::Thinking), 50, ask_message),
            ],
        )
        .mic(vec![Utt::says("")]),
    );
    clean(&r);
    let sent = r.port("intercom.send");
    assert_eq!(sent.len(), 1, "{:?}", r.port);
    assert_eq!(
        (&sent[0]["kind"], &sent[0]["to"]),
        (&json!("message"), &json!([THERE]))
    );
    // The chime, then about a second of voice.
    let voice = sent[0]["samples"].as_u64().unwrap() as f64 / 16_000.0 - 0.67;
    assert!((0.8..2.0).contains(&voice), "{voice}");
    assert_eq!(
        r.port("intercom.result"),
        vec![json!({"cmd": "intercom.result", "id": 7, "result": {"to": "Kitchen"}})]
    );
    assert_eq!(shown(&r), [Some(Shown::Sending), Some(Shown::Sent)]);
    assert_eq!(r.received("played"), 1);
}

/// A message comes, is played, and "Reply" opens the microphone: the answer goes back once the
/// user stops speaking; Home Assistant sees no conversation.
#[test]
fn a_message_received_is_answered_with_the_voice() {
    let r = run_setup(
        Setup::new(
            sc(vec![
                Step::Sleep { ms: 600 },
                announce(),
                Step::Sleep { ms: 4500 },
                Step::Disconnect,
            ]),
            vec![
                press(When::View(Phase::Home), 100, message),
                press(When::View(Phase::Home), 100, yes),
            ],
        )
        .mic(vec![Utt::says("").speech(&[(1.2, 2.4)])]),
    );
    clean(&r);
    let sent = r.port("intercom.send");
    assert_eq!(sent.len(), 1, "{:?} {:?}", r.port, shown(&r));
    assert_eq!(sent[0]["to"], json!([THERE]));
    let s = shown(&r);
    assert_eq!(s[0], message_window(true, false));
    assert!(
        s.contains(&Some(Shown::Record { listening: true })),
        "{s:?}"
    );
    assert_eq!(*s.last().unwrap(), Some(Shown::Sent));
    assert_eq!(r.cues("wake"), 1);
    assert!(signals(&r).is_empty());
    assert_eq!(r.record.run_pipelines.len(), 0);
}

#[test]
fn a_message_in_do_not_disturb_is_told_back() {
    let r = run_setup(Setup::new(
        sc(vec![Step::Sleep { ms: 1500 }, Step::Disconnect]),
        vec![
            press(When::View(Phase::Home), 100, quiet),
            press(When::Ms(50), 0, message),
        ],
    ));
    clean(&r);
    assert_eq!(signals(&r), ["missed:dnd"]);
    // Its voice never came: nothing to repeat.
    assert_eq!(shown(&r), [message_window(false, false)]);
}

/// Nobody speaks: nothing is sent, and it is said.
#[test]
fn a_recording_with_nobody_speaking_is_dropped() {
    let r = run_setup(
        Setup::new(
            sc(vec![Step::Sleep { ms: 5500 }, Step::Disconnect]),
            vec![press(When::View(Phase::Home), 100, ask_record)],
        )
        .mic(vec![Utt::silent()]),
    );
    clean(&r);
    assert!(r.port("intercom.send").is_empty());
    assert!(shown(&r).contains(&Some(Shown::Failed(Why::Silence))));
}

/// The called side of a call: it rings with the microphone closed, someone answers, the caller
/// speaks, then this room; "hang up" said in its turn is the reflex, not a word for the other
/// room.
#[test]
fn a_call_answered_a_turn_each_and_hung_up_by_voice() {
    let r = run_setup(
        Setup::new(
            sc(vec![
                Step::Sleep { ms: 1500 },
                announce(),
                Step::Sleep { ms: 3500 },
                announce(),
                Step::Sleep { ms: 3500 },
                Step::Disconnect,
            ]),
            vec![
                press(When::View(Phase::Home), 100, ring),
                press(When::Ms(300), 0, yes),
                press(When::Port("intercom.signal", 2), 100, talks),
                press(When::Port("intercom.send", 1), 400, talks),
            ],
        )
        .utts(vec![
            Utt::says("ciao").speech(&[(1.2, 2.4)]),
            Utt::says("chiudi la chiamata").speech(&[(1.2, 2.4)]),
        ]),
    );
    clean(&r);
    assert_eq!(signals(&r), ["ringing", "accept", "hangup"]);
    let sent = r.port("intercom.send");
    assert_eq!(sent.len(), 1, "{:?}", shown(&r));
    assert_eq!(
        (&sent[0]["kind"], &sent[0]["call"]),
        (&json!("talk"), &json!("c1"))
    );
    assert_eq!(
        shown(&r),
        [
            Some(Shown::Incoming),
            Some(Shown::Theirs),
            Some(Shown::Mine { listening: true }),
            Some(Shown::Passing),
            Some(Shown::Theirs),
            Some(Shown::Mine { listening: true }),
            Some(Shown::Ended),
        ]
    );
    // One "wake" sound per turn, no conversation at Home Assistant.
    assert_eq!(r.cues("wake"), 2);
    assert!(r.record.run_pipelines.is_empty());
}

/// The other room hangs up while this one speaks: the microphone closes at once.
#[test]
fn a_hang_up_from_the_other_side_closes_the_microphone() {
    let r = run_setup(
        Setup::new(
            sc(vec![
                Step::Sleep { ms: 1500 },
                announce(),
                Step::Sleep { ms: 2500 },
                Step::Disconnect,
            ]),
            vec![
                press(When::View(Phase::Home), 100, ring),
                press(When::Ms(300), 0, yes),
                press(When::Port("intercom.signal", 2), 100, talks),
                press(When::View(Phase::Listening), 300, hangs_up),
            ],
        )
        .mic(vec![Utt::says("").speech(&[(0.4, 9.0)])]),
    );
    clean(&r);
    assert!(r.port("intercom.send").is_empty());
    assert_eq!(*shown(&r).last().unwrap(), Some(Shown::Ended));
    assert_eq!(*r.views.last().unwrap(), Phase::Offline);
}

/// The widget: a room touched rings there; one that is not there (any more) makes the error's
/// sound, and nothing goes out.
#[test]
fn the_widget_calls_a_room() {
    let r = run_setup(Setup::new(
        sc(vec![Step::Sleep { ms: 1500 }, Step::Disconnect]),
        vec![
            press(When::View(Phase::Home), 50, rooms),
            press(When::Ms(50), 0, call_nowhere),
            press(When::Ms(300), 0, call_kitchen),
        ],
    ));
    clean(&r);
    let h = homes(&r);
    assert_eq!(
        h[0].rooms,
        Some(vec!["Attic".to_string(), "Kitchen".to_string()])
    );
    assert_eq!(r.cues("error"), 1);
    assert_eq!(signals(&r), ["ring"]);
    assert_eq!(r.port("intercom.signal")[0]["to"], json!([THERE]));
    assert_eq!(shown(&r), [Some(Shown::Calling { rings: false })]);
}

/// The rooms asked again (Home Assistant changed, the page opened): the request goes out, and
/// the widget shows the new ones, never one that is gone.
#[test]
fn the_rooms_are_asked_again() {
    let ask = || UiEvent::Intercom(Cmd::AskRooms { now: true });
    let fewer = || {
        UiEvent::Intercom(Cmd::Rooms(vec![Peer {
            entities: vec![THERE.into()],
            name: "Kitchen".into(),
        }]))
    };
    let r = run_setup(Setup::new(
        sc(vec![Step::Sleep { ms: 800 }, Step::Disconnect]),
        vec![
            press(When::View(Phase::Home), 50, rooms),
            press(When::Ms(100), 0, ask),
            press(When::Ms(200), 0, fewer),
        ],
    ));
    clean(&r);
    assert_eq!(r.port("intercom.rooms").len(), 1);
    let told: Vec<usize> = homes(&r)
        .iter()
        .map(|h| h.rooms.as_ref().map_or(0, Vec::len))
        .collect();
    assert_eq!(told, [2, 1]);
}

/// "Tell everyone" on the widget: the microphone opens, one recording goes to every room.
#[test]
fn the_widget_tells_everyone() {
    let r = run_setup(
        Setup::new(
            sc(vec![Step::Sleep { ms: 5000 }, Step::Disconnect]),
            vec![
                press(When::View(Phase::Home), 50, rooms),
                press(When::Ms(100), 0, tell_all),
            ],
        )
        .mic(vec![Utt::says("").speech(&[(1.2, 2.4)])]),
    );
    clean(&r);
    let sent = r.port("intercom.send");
    assert_eq!(sent.len(), 1, "{:?}", shown(&r));
    assert_eq!(sent[0]["to"], json!(["assist_satellite.attic", THERE]));
    assert_eq!(*shown(&r).last().unwrap(), Some(Shown::Sent));
}

/// A message that came with do not disturb on is not played, but its voice is kept: the widget
/// plays it when someone asks, and answers it.
#[test]
fn a_message_not_heard_is_played_from_the_widget() {
    let r = run_setup(
        Setup::new(
            sc(vec![
                Step::Sleep { ms: 600 },
                announce(),
                Step::Sleep { ms: 7500 },
                Step::Disconnect,
            ]),
            vec![
                press(When::View(Phase::Home), 100, quiet),
                press(When::Ms(50), 0, message),
                press(When::Ms(1200), 0, listen_again),
                press(When::View(Phase::Home), 200, reply_last),
            ],
        )
        .mic(vec![Utt::says("").speech(&[(1.2, 2.4)])]),
    );
    clean(&r);
    let states: Vec<(bool, bool)> = homes(&r)
        .iter()
        .filter_map(|h| h.last.as_ref())
        .map(|m| (m.heard, m.voice))
        .collect();
    assert_eq!(states, [(false, false), (false, true), (true, true)]);
    // Silent when it came, heard when asked for.
    assert_eq!(
        r.views.iter().filter(|v| **v == Phase::Speaking).count(),
        1,
        "{:?}",
        r.views
    );
    let sent = r.port("intercom.send");
    assert_eq!(sent.len(), 1, "{:?}", shown(&r));
    assert_eq!(sent[0]["to"], json!([THERE]));
}

/// A message not played (do not disturb): once its voice is here its window has Repeat, which
/// plays it all the same, and stays.
#[test]
fn a_message_not_heard_is_repeated_from_its_window() {
    let r = run_setup(Setup::new(
        sc(vec![
            Step::Sleep { ms: 600 },
            announce(),
            Step::Sleep { ms: 3500 },
            Step::Disconnect,
        ]),
        vec![
            press(When::View(Phase::Home), 100, quiet),
            press(When::Ms(50), 0, message),
            press(When::Ms(1200), 0, no),
        ],
    ));
    clean(&r);
    assert_eq!(
        shown(&r),
        [
            message_window(false, false),
            message_window(false, true),
            message_window(true, true),
        ],
        "never closed"
    );
    assert_eq!(speaking(&r), 1, "{:?}", r.views);
    assert_eq!(last_message(&r), Some((true, true)));
}

/// A message heard is repeated from its window once it is over; touched while it plays, it
/// stops, as Listen on the widget. The cross closes the window.
#[test]
fn a_message_is_repeated_and_stopped_from_its_window() {
    let r = run_setup(Setup::new(
        sc(vec![
            Step::Sleep { ms: 600 },
            announce(),
            Step::Sleep { ms: 5000 },
            Step::Disconnect,
        ]),
        vec![
            press(When::View(Phase::Home), 100, message),
            // While it plays the first time there is nothing to repeat.
            press(When::View(Phase::Speaking), 200, no),
            press(When::View(Phase::Home), 200, no),
            // Stopped, then again: were it still playing, this would stop it.
            press(When::View(Phase::Speaking), 200, no),
            press(When::Ms(200), 0, no),
            press(When::Ms(1500), 0, close),
        ],
    ));
    clean(&r);
    assert_eq!(
        shown(&r),
        [
            message_window(true, false),
            message_window(true, true),
            None
        ]
    );
    assert_eq!(speaking(&r), 3, "{:?}", r.views);
    assert_eq!(r.cues("error"), 0);
}

/// Home Assistant's announcement may be faster than its event: the voice that started just
/// before the signal is the message's all the same, and the next announcement is not.
#[test]
fn the_signal_may_come_after_the_voice() {
    let r = run_setup(Setup::new(
        sc(vec![
            Step::Sleep { ms: 600 },
            voice(900),
            Step::Sleep { ms: 3000 },
            announce(),
            Step::Sleep { ms: 3000 },
            Step::Disconnect,
        ]),
        vec![
            press(When::View(Phase::Speaking), 50, message),
            press(When::View(Phase::Home), 200, listen_again),
        ],
    ));
    clean(&r);
    let states: Vec<(bool, bool)> = homes(&r)
        .iter()
        .filter_map(|h| h.last.as_ref())
        .map(|m| (m.heard, m.voice))
        .collect();
    assert_eq!(states.last(), Some(&(true, true)), "{states:?}");
    assert!(states.len() <= 2, "{states:?}");
}

/// Do not disturb switched on in a call (or a call made with it on): the other room's voice is
/// heard all the same, whoever is in the call wants it.
#[test]
fn the_voice_of_a_call_is_heard_with_do_not_disturb() {
    let r = run_setup(Setup::new(
        sc(vec![
            Step::Sleep { ms: 1500 },
            announce(),
            Step::Sleep { ms: 300 },
            Step::Disconnect,
        ]),
        vec![
            press(When::View(Phase::Home), 100, ring),
            press(When::Ms(300), 0, yes),
            press(When::Ms(50), 0, quiet),
            press(When::Port("intercom.signal", 2), 100, talks),
        ],
    ));
    clean(&r);
    assert!(r.views.contains(&Phase::Speaking), "{:?}", r.views);
    assert_eq!(r.received("played"), 1);
}

/// The same when Home Assistant plays the voice before its signal comes: it waits for it.
#[test]
fn the_voice_of_a_call_is_heard_with_do_not_disturb_before_its_signal() {
    let r = run_setup(Setup::new(
        sc(vec![
            Step::Sleep { ms: 1000 },
            announce(),
            Step::Sleep { ms: 300 },
            Step::Disconnect,
        ]),
        vec![
            press(When::View(Phase::Home), 100, ring),
            press(When::Ms(300), 0, yes),
            press(When::Ms(50), 0, quiet),
            press(When::Ms(1500), 0, talks),
        ],
    ));
    clean(&r);
    assert!(r.views.contains(&Phase::Speaking), "{:?}", r.views);
    assert_eq!(r.received("played"), 1);
    assert!(shown(&r).contains(&Some(Shown::Mine { listening: true })));
}

/// With do not disturb on, a call lets in the other room's voice and nothing else: Home
/// Assistant's own announcement stays silent, and does not take the turn.
#[test]
fn another_announcement_in_a_call_stays_silent_with_do_not_disturb() {
    let r = run_setup(Setup::new(
        sc(vec![
            Step::Sleep { ms: 1000 },
            announce(),
            Step::Sleep { ms: 1200 },
            announce(),
            Step::Sleep { ms: 300 },
            Step::Disconnect,
        ]),
        vec![
            press(When::View(Phase::Home), 100, ring),
            press(When::Ms(300), 0, yes),
            press(When::Ms(50), 0, quiet),
            // Between the two announcements: the second is the other room's.
            press(When::Ms(3100), 0, talks),
        ],
    ));
    clean(&r);
    assert_eq!(
        r.views.iter().filter(|v| **v == Phase::Speaking).count(),
        1,
        "{:?}",
        r.views
    );
    assert_eq!(r.received("played"), 2);
    assert!(shown(&r).contains(&Some(Shown::Mine { listening: true })));
}

/// (heard, voice kept) of the last message, as the widget was told in the end.
fn last_message(r: &Run) -> Option<(bool, bool)> {
    let last = homes(r).last()?.last.clone()?;
    Some((last.heard, last.voice))
}

/// A message that comes while the microphone records for the intercom waits: its sender is told,
/// and it plays by itself once the recording is over.
#[test]
fn a_message_during_a_recording_waits_for_its_end() {
    let r = run_setup(
        Setup::new(
            sc(vec![
                Step::Sleep { ms: 1000 },
                announce(),
                Step::Sleep { ms: 6000 },
                Step::Disconnect,
            ]),
            vec![
                press(When::View(Phase::Home), 100, ask_record),
                press(When::View(Phase::Listening), 200, message),
            ],
        )
        .mic(vec![Utt::says("").speech(&[(1.2, 3.4)])]),
    );
    clean(&r);
    assert_eq!(signals(&r), ["queued", "played"]);
    // The recording went out as if nothing came, before the message played.
    let sent = r.port_times("intercom.send");
    assert_eq!(sent.len(), 1, "{:?}", shown(&r));
    assert!(sent[0] < r.port_times("intercom.signal")[1]);
    assert_eq!(speaking(&r), 1, "{:?}", r.views);
    // The microphone opened once, for the recording.
    assert_eq!((r.cues("wake"), r.record.run_pipelines.len()), (1, 0));
    assert_eq!(heard_and_kept(&r), [(false, false), (true, true)]);
    let s = shown(&r);
    // Under the recording's window until then.
    assert_eq!(*s.last().unwrap(), message_window(true, true), "{s:?}");
}

/// The microphone opens between the signal and the voice: it waits after all.
#[test]
fn a_recording_begun_before_the_voice_of_a_message() {
    let r = run_setup(
        Setup::new(
            sc(vec![
                Step::Sleep { ms: 1000 },
                announce(),
                Step::Sleep { ms: 5000 },
                Step::Disconnect,
            ]),
            vec![
                press(When::View(Phase::Home), 100, message),
                press(When::Ms(100), 0, ask_record),
            ],
        )
        .mic(vec![Utt::says("").speech(&[(1.2, 3.4)])]),
    );
    clean(&r);
    assert_eq!(signals(&r), ["queued", "played"]);
    assert_eq!(last_message(&r), Some((true, true)));
}

/// The voice was held back, the microphone is closed again, and only then its signal comes.
#[test]
fn a_message_told_after_its_voice_was_held_back() {
    let r = run_setup(
        Setup::new(
            sc(vec![
                Step::Sleep { ms: 300 },
                voice(900),
                Step::Sleep { ms: 2500 },
                Step::Disconnect,
            ]),
            vec![
                press(When::View(Phase::Home), 100, ask_record),
                press(When::View(Phase::Listening), 900, no),
                press(When::Ms(50), 0, message),
            ],
        )
        .mic(vec![Utt::says("").speech(&[(1.2, 9.0)])]),
    );
    clean(&r);
    assert_eq!(signals(&r), ["queued", "played"]);
    assert_eq!(last_message(&r), Some((true, true)));
}

/// What the widget was told of the last message: (heard, voice kept), in order.
fn heard_and_kept(r: &Run) -> Vec<(bool, bool)> {
    homes(r)
        .iter()
        .filter_map(|h| h.last.as_ref())
        .map(|m| (m.heard, m.voice))
        .collect()
}

/// A message in the middle of a question: Home Assistant cancels the question's run to
/// announce, so the question goes to it again; its answer comes first, then the message.
#[test]
fn a_message_during_a_question_waits_for_the_answer() {
    let r = run_setup(
        Setup::new(
            sc(vec![
                Step::WaitDetection { timeout_ms: 9000 },
                Step::CollectAudio {
                    min_ms: 900,
                    max_ms: 12000,
                },
                Step::ForgetRun,
                announce(),
                Step::WaitDetection { timeout_ms: 4000 },
                Step::CollectAudio {
                    min_ms: 800,
                    max_ms: 12000,
                },
                Step::SendTranscript {
                    text: "what time is it".into(),
                },
                Step::SendSynthesize {
                    text: "Ten past eight.".into(),
                },
                Step::SendWav { path: answer_wav() },
                Step::ExpectPlayed { timeout_ms: 6000 },
                Step::Sleep { ms: 2500 },
                Step::Disconnect,
            ]),
            vec![
                TALK_AT_HOME,
                press(When::View(Phase::Listening), 50, message),
            ],
        )
        .mic(vec![Utt::says("").speech(&[(0.1, 6.0)])]),
    );
    clean(&r);
    assert_eq!(signals(&r), ["queued", "played"]);
    assert_eq!(r.outcomes()[0], ("talk".into(), "played".into()));
    assert_eq!(r.summary.conversations.len(), 1, "{:?}", r.outcomes());
    assert_eq!(r.answers().last().unwrap(), "Ten past eight.");
    assert_eq!(speaking(&r), 2, "{:?}", r.views);
    // The microphone opened for the question only.
    assert_eq!((r.cues("wake"), r.record.run_pipelines.len()), (1, 2));
    assert_eq!(last_message(&r), Some((true, true)));
}

/// A message while the answer of a question is said: right after it.
#[test]
fn a_message_during_an_answer_waits_for_its_end() {
    let r = run_setup(
        Setup::new(
            sc(vec![
                Step::WaitDetection { timeout_ms: 9000 },
                Step::CollectAudio {
                    min_ms: 900,
                    max_ms: 12000,
                },
                Step::SendTranscript {
                    text: "what time is it".into(),
                },
                Step::SendSynthesize {
                    text: "Ten past eight.".into(),
                },
                Step::SendWav { path: answer_wav() },
                Step::Sleep { ms: 300 },
                announce(),
                Step::ExpectPlayed { timeout_ms: 6000 },
                Step::Sleep { ms: 2500 },
                Step::Disconnect,
            ]),
            vec![
                TALK_AT_HOME,
                press(When::View(Phase::Speaking), 50, message),
            ],
        )
        .mic(vec![Utt::says("")]),
    );
    clean(&r);
    assert_eq!(signals(&r), ["queued", "played"]);
    assert_eq!(r.outcomes()[0], ("talk".into(), "played".into()));
    assert_eq!(speaking(&r), 2, "{:?}", r.views);
    assert_eq!(r.record.run_pipelines.len(), 1);
}

/// Two messages of two rooms while the microphone records: both play, in the order they came.
#[test]
fn the_messages_of_two_rooms_play_in_their_order() {
    let r = run_setup(
        Setup::new(
            sc(vec![
                Step::Sleep { ms: 700 },
                announce(),
                Step::Sleep { ms: 500 },
                announce(),
                Step::Sleep { ms: 7000 },
                Step::Disconnect,
            ]),
            vec![
                press(When::View(Phase::Home), 100, ask_record),
                press(When::View(Phase::Listening), 100, message),
                press(When::Ms(700), 0, third_message),
            ],
        )
        .mic(vec![Utt::says("").speech(&[(1.2, 4.4)])]),
    );
    clean(&r);
    let told: Vec<(String, String)> = r
        .port("intercom.signal")
        .iter()
        .map(|s| {
            (
                s["kind"].as_str().unwrap().into(),
                s["to"][0].as_str().unwrap().into(),
            )
        })
        .collect();
    let attic = "assist_satellite.attic";
    let want = [
        ("queued", THERE),
        ("queued", attic),
        ("played", THERE),
        ("played", attic),
    ];
    assert_eq!(told, want.map(|(k, t)| (k.to_string(), t.to_string())));
    assert_eq!(speaking(&r), 2, "{:?}", r.views);
    let last = homes(&r).last().unwrap().last.clone().unwrap();
    assert_eq!(
        (&last.from[..], last.heard, last.voice),
        ("Attic", true, true)
    );
}

/// Do not disturb goes on while a message waits: not played, its sender told, its voice kept.
#[test]
fn a_message_that_waits_when_do_not_disturb_goes_on() {
    let r = run_setup(
        Setup::new(
            sc(vec![
                Step::Sleep { ms: 700 },
                announce(),
                Step::Sleep { ms: 5000 },
                Step::Disconnect,
            ]),
            vec![
                press(When::View(Phase::Home), 100, ask_record),
                press(When::View(Phase::Listening), 100, message),
                press(When::Ms(900), 0, quiet),
            ],
        )
        .mic(vec![Utt::says("").speech(&[(1.2, 3.4)])]),
    );
    clean(&r);
    assert_eq!(signals(&r), ["queued", "missed:dnd"]);
    assert_eq!(speaking(&r), 0, "{:?}", r.views);
    assert_eq!(last_message(&r), Some((false, true)));
}

/// A third room's message in a call: the call goes on, the message plays when it is over.
#[test]
fn a_message_in_a_call_plays_after_it() {
    let r = run_setup(Setup::new(
        sc(vec![
            Step::Sleep { ms: 1000 },
            announce(),
            Step::Sleep { ms: 4000 },
            Step::Disconnect,
        ]),
        vec![
            press(When::View(Phase::Home), 100, ring),
            press(When::Ms(300), 0, yes),
            press(When::Ms(100), 0, third_message),
            press(When::Ms(1800), 0, hangs_up),
        ],
    ));
    clean(&r);
    assert_eq!(signals(&r), ["ringing", "accept", "queued", "played"]);
    let s = shown(&r);
    assert!(
        !s.iter().any(|v| matches!(v, Some(Shown::Mine { .. }))),
        "the message is not the other room's turn: {s:?}"
    );
    assert_eq!(speaking(&r), 1, "{:?}", r.views);
    let last = homes(&r).last().unwrap().last.clone().unwrap();
    assert_eq!((&last.from[..], last.heard), ("Attic", true));
}

/// An alarm comes in a call: it rings over it, Stop is for the bell, and the call is still there.
#[test]
fn an_alarm_in_a_call_rings_and_leaves_the_call() {
    let at = 1_800_000_000;
    let mut s = Setup::new(
        sc(vec![Step::Sleep { ms: 5000 }, Step::Disconnect]),
        vec![
            press(When::View(Phase::Home), 100, ring),
            press(When::Ms(300), 0, yes),
            press(When::View(Phase::Ringing), 700, stop),
            press(When::View(Phase::Home), 500, hangs_up),
        ],
    );
    s.alarm_at = Some(at);
    let started = std::time::Instant::now();
    s.clock = Some(home_companion::clock::Clock::new(
        move || at as f64 - 2.5 + started.elapsed().as_secs_f64(),
        || true,
    ));
    let r = run_setup(s);
    clean(&r);
    assert_eq!(r.summary.rung.len(), 1);
    // The other room hung up, not the Stop.
    assert_eq!(signals(&r), ["ringing", "accept"]);
    let s = shown(&r);
    assert!(matches!(s.last(), Some(None | Some(Shown::Ended))), "{s:?}");
}

/// A timer rings: the message plays when it is silent again, not over the bell.
#[test]
fn a_message_waits_for_the_bell() {
    let start = press(When::View(Phase::Home), 100, || {
        UiEvent::TimerStart(1, None)
    });
    let r = run_setup(Setup::new(
        sc(vec![
            Step::Sleep { ms: 2600 },
            announce(),
            Step::Sleep { ms: 6000 },
            Step::Disconnect,
        ]),
        vec![start, press(When::View(Phase::Ringing), 100, message)],
    ));
    clean(&r);
    assert_eq!(signals(&r), ["queued", "played"]);
    let at = |p: Phase| r.views.iter().position(|v| *v == p).unwrap();
    let silent = r.views[at(Phase::Ringing)..]
        .iter()
        .position(|v| *v == Phase::Home)
        .unwrap()
        + at(Phase::Ringing);
    assert!(at(Phase::Speaking) > silent, "{:?}", r.views);
}

/// Home Assistant plays one announcement at a time: the second message is told here at once,
/// and its voice comes once the first is over.
#[test]
fn a_message_during_another_one() {
    let r = run_setup(Setup::new(
        sc(vec![
            Step::Sleep { ms: 600 },
            voice(900),
            Step::Sleep { ms: 1500 },
            voice(1400),
            Step::Sleep { ms: 1500 },
            Step::Disconnect,
        ]),
        vec![
            press(When::View(Phase::Home), 100, message),
            press(When::View(Phase::Speaking), 200, third_message),
        ],
    ));
    clean(&r);
    assert_eq!(signals(&r), ["queued", "played"]);
    assert_eq!(speaking(&r), 2, "{:?}", r.views);
    let last = homes(&r).last().unwrap().last.clone().unwrap();
    assert_eq!(
        (&last.from[..], last.heard, last.voice),
        ("Attic", true, true)
    );
}

/// Music does not hold a message back: it plays at once, over it.
#[test]
fn a_message_plays_over_the_music() {
    let mut s = Setup::new(
        sc(vec![
            Step::Sleep { ms: 600 },
            announce(),
            Step::Sleep { ms: 800 },
            Step::Disconnect,
        ]),
        vec![press(When::View(Phase::Home), 100, message)],
    );
    s.music = true;
    let r = run_setup(s);
    clean(&r);
    assert!(signals(&r).is_empty(), "{:?}", signals(&r));
    // Its phase turns the music down (core.rs, `ducks`), and the next one brings it back.
    let i = r.views.iter().position(|v| *v == Phase::Speaking).unwrap();
    assert_eq!(r.views[i + 1], Phase::Home, "{:?}", r.views);
    assert_eq!(last_message(&r), Some((true, true)));
}

/// A message whose voice comes first, in a call with do not disturb on: not played, its sender
/// told, its voice on the widget, and the call goes on.
#[test]
fn a_message_in_a_call_with_do_not_disturb_is_told_back_and_kept() {
    let r = run_setup(Setup::new(
        sc(vec![
            Step::Sleep { ms: 1000 },
            voice(900),
            Step::Sleep { ms: 1500 },
            Step::Disconnect,
        ]),
        vec![
            press(When::View(Phase::Home), 100, ring),
            press(When::Ms(300), 0, yes),
            press(When::Ms(50), 0, quiet),
            press(When::Ms(1500), 0, message),
        ],
    ));
    clean(&r);
    assert!(!r.views.contains(&Phase::Speaking), "{:?}", r.views);
    assert_eq!(signals(&r), ["ringing", "accept", "missed:dnd"]);
    assert_eq!(r.received("played"), 1);
    assert_eq!(last_message(&r), Some((false, true)));
    assert_eq!(
        shown(&r),
        [Some(Shown::Incoming), Some(Shown::Theirs)],
        "the call waits for its own voice"
    );
}

/// In a call with do not disturb on, a third room's message (`voice`: how it comes, `told`: its
/// signal, after the call's start) and, while it is dealt with, the signal of the other room's
/// voice, that comes next.
fn a_message_then_the_turn(voice: Step, told: u64, talk: u64) -> Run {
    run_setup(Setup::new(
        sc(vec![
            Step::Sleep { ms: 1000 },
            voice,
            Step::Sleep { ms: 1500 },
            announce(),
            Step::Sleep { ms: 300 },
            Step::Disconnect,
        ]),
        vec![
            press(When::View(Phase::Home), 100, ring),
            press(When::Ms(300), 0, yes),
            press(When::Ms(50), 0, quiet),
            press(When::Ms(told), 0, third_message),
            press(When::Ms(talk), 0, talks),
        ],
    ))
}

/// The message is told back and kept, only the other room's voice is heard, and only that voice
/// ends its turn.
fn only_the_turn_was_heard(r: &Run) {
    clean(r);
    // Then its own turn, in which nobody speaks here.
    assert_eq!(signals(r)[..3], ["ringing", "accept", "missed:dnd"]);
    assert_eq!(r.received("played"), 2, "{:?}", r.record.received);
    // Which of the two was played: the message is acknowledged as soon as it is all here, the
    // other room's voice (0.8 s, sent at once) when it was heard.
    let at = |kind: &str, all: Vec<(f64, &String)>| -> Vec<f64> {
        let of_kind = all.into_iter().filter(|m| m.1 == kind);
        of_kind.map(|m| m.0).collect()
    };
    let ends = at(
        "audio-stop",
        r.record.sent.iter().map(|m| (m.0, &m.1)).collect(),
    );
    let played = at(
        "played",
        r.record.received.iter().map(|m| (m.0, &m.1)).collect(),
    );
    let after = [played[0] - ends[0], played[1] - ends[1]];
    assert!(after[0] < 0.4 && after[1] > 0.6, "played {after:?} s after");
    let spoken = r.views.iter().filter(|v| **v == Phase::Speaking).count();
    assert_eq!(spoken, 1, "{:?}", r.views);
    assert_eq!(last_message(r), Some((false, true)));
    let first = |p: &dyn Fn(&UiCommand) -> bool| r.ui.iter().position(p);
    let heard = first(&|c| matches!(c, UiCommand::Announcing(true)));
    let mine = first(
        &|c| matches!(c, UiCommand::Intercom(Some(v)) if matches!(v.shown, Shown::Mine { .. })),
    );
    assert!(heard.is_some() && heard < mine, "{heard:?} {mine:?}");
}

/// The signal, the voice, all of it, then the turn's signal.
#[test]
fn the_turn_after_a_message_with_do_not_disturb() {
    only_the_turn_was_heard(&a_message_then_the_turn(announce(), 200, 1500));
}

/// The turn's signal comes while the message's voice is still coming.
#[test]
fn the_turn_during_a_message_with_do_not_disturb() {
    let live = Step::AnnounceLive { path: answer_wav() };
    only_the_turn_was_heard(&a_message_then_the_turn(live, 200, 1300));
}

/// The message's voice is faster than its signal, and both signals come while it is coming.
#[test]
fn the_turn_during_a_message_told_late_with_do_not_disturb() {
    let live = Step::AnnounceLive {
        path: voice_file(1500),
    };
    only_the_turn_was_heard(&a_message_then_the_turn(live, 1200, 300));
}

/// A question asked and understood, then `rest`.
fn asked(rest: Vec<Step>, touches: Vec<common::Press>) -> Run {
    let mut steps = vec![
        Step::WaitDetection { timeout_ms: 9000 },
        Step::CollectAudio {
            min_ms: 900,
            max_ms: 12000,
        },
        Step::SendTranscript {
            text: "what time is it".into(),
        },
    ];
    steps.extend(rest);
    steps.push(Step::Disconnect);
    let mut all = vec![TALK_AT_HOME];
    all.extend(touches);
    run_setup(Setup::new(sc(steps), all).mic(vec![Utt::says("")]))
}
fn synthesize() -> Step {
    Step::SendSynthesize {
        text: "Ten past eight.".into(),
    }
}
fn stop() -> UiEvent {
    UiEvent::Stop
}

/// A message is told while the answer is on its way, and the answer's voice comes before its
/// words (Home Assistant streams it): it is the answer, and the message's voice the next one.
#[test]
fn an_answer_that_streams_is_not_the_message_that_waits() {
    let r = asked(
        vec![
            Step::Sleep { ms: 500 },
            Step::SendWav { path: answer_wav() },
            synthesize(),
            Step::ExpectPlayed { timeout_ms: 4000 },
            Step::Sleep { ms: 300 },
            voice(900),
            Step::Sleep { ms: 1800 },
        ],
        vec![press(When::View(Phase::Thinking), 50, message)],
    );
    clean(&r);
    assert_eq!(r.outcomes()[0], ("talk".into(), "played".into()));
    assert!(r.summary.conversations[0].answer_seconds > 1.4);
    assert_eq!(signals(&r), ["queued", "played"]);
    assert_eq!(speaking(&r), 2, "{:?}", r.views);
    assert_eq!(last_message(&r), Some((true, true)));
}

/// Between the answer's words and their voice, with the answer stopped: the message's voice is
/// the message's, and the answer's is the one thrown away.
#[test]
fn a_message_before_the_voice_of_a_stopped_answer() {
    let r = asked(
        vec![
            synthesize(),
            Step::Sleep { ms: 700 },
            voice(900),
            Step::Sleep { ms: 300 },
            Step::SendWav { path: answer_wav() },
            Step::Sleep { ms: 2500 },
        ],
        vec![
            press(When::View(Phase::Thinking), 100, stop),
            press(When::Ms(200), 0, message),
        ],
    );
    clean(&r);
    assert_eq!(signals(&r), ["queued", "played"]);
    assert_eq!(r.outcomes()[0], ("talk".into(), "stopped".into()));
    assert_eq!(speaking(&r), 1, "{:?}", r.views);
    assert_eq!(last_message(&r), Some((true, true)));
    // Neither was played as Home Assistant sent it: both acknowledged as soon as they were here.
    let of = |kind: &str, at: f64, k: &str| (k == kind).then_some(at);
    let sent = r.record.sent.iter();
    let ends: Vec<f64> = sent.filter_map(|m| of("audio-stop", m.0, &m.1)).collect();
    let received = r.record.received.iter();
    let played: Vec<f64> = received.filter_map(|m| of("played", m.0, &m.1)).collect();
    assert_eq!((ends.len(), played.len()), (2, 2));
    for (end, played) in ends.iter().zip(&played) {
        assert!(played - end < 0.4, "{ends:?} {played:?}");
    }
}

/// The same with the answer still wanted: it is heard first, whole, then the message.
#[test]
fn a_message_between_the_words_of_an_answer_and_their_voice() {
    let r = asked(
        vec![
            synthesize(),
            Step::Sleep { ms: 500 },
            voice(900),
            Step::Sleep { ms: 300 },
            Step::SendWav { path: answer_wav() },
            Step::ExpectPlayed { timeout_ms: 4000 },
            Step::Sleep { ms: 2500 },
        ],
        vec![press(When::View(Phase::Thinking), 100, message)],
    );
    clean(&r);
    assert_eq!(signals(&r), ["queued", "played"]);
    assert_eq!(r.outcomes()[0], ("talk".into(), "played".into()));
    assert!(r.summary.conversations[0].answer_seconds > 1.4);
    assert_eq!(speaking(&r), 2, "{:?}", r.views);
}

/// With do not disturb on, a message in the middle of a question is never said as its answer,
/// and can be repeated.
#[test]
fn a_message_during_a_question_with_do_not_disturb() {
    let r = asked(
        vec![
            Step::Sleep { ms: 500 },
            Step::ForgetRun,
            voice(900),
            Step::Sleep { ms: 1000 },
        ],
        vec![
            press(When::View(Phase::Listening), 0, quiet),
            press(When::View(Phase::Thinking), 100, message),
        ],
    );
    clean(&r);
    assert_eq!(signals(&r), ["missed:dnd"]);
    assert_eq!(speaking(&r), 0, "{:?}", r.views);
    assert_eq!(last_message(&r), Some((false, true)));
}

/// Home Assistant leaves a question that it has understood to announce a message: no answer
/// comes, and the conversation ends at once, not at the end of its time; then the message.
#[test]
fn a_question_left_for_a_message_ends_at_once() {
    let r = asked(
        vec![
            Step::Sleep { ms: 500 },
            Step::ForgetRun,
            voice(900),
            Step::Sleep { ms: 2000 },
        ],
        vec![press(When::View(Phase::Thinking), 100, message)],
    );
    clean(&r);
    assert_eq!(r.outcomes()[0], ("talk".into(), "announcement".into()));
    assert_eq!(r.record.run_pipelines.len(), 1, "not asked twice");
    assert_eq!((r.cues("cancelled"), r.cues("error")), (1, 0));
    assert_eq!(signals(&r), ["queued", "played"]);
    assert_eq!(speaking(&r), 1, "{:?}", r.views);
    assert_eq!(last_message(&r), Some((true, true)));
}

/// Who each `played` went to, and who the window named while a message played.
fn heard_from(r: &Run) -> (Vec<String>, Vec<String>) {
    let told = r.port("intercom.signal");
    let played = told.iter().filter(|s| s["kind"] == "played");
    let mut named: Vec<String> =
        r.ui.iter()
            .filter_map(|c| match c {
                UiCommand::Intercom(Some(v)) if matches!(v.shown, Shown::Message { .. }) => {
                    Some(v.name.clone())
                }
                _ => None,
            })
            .collect();
    named.dedup();
    let to = |s: &serde_json::Value| s["to"][0].as_str().unwrap().to_string();
    (played.map(to).collect(), named)
}

/// Two messages refused while Home Assistant announces something: the second one's voice gets
/// through first, and is said to be its own.
#[test]
fn the_voices_of_two_messages_come_the_other_way_round() {
    let r = run_setup(Setup::new(
        sc(vec![
            Step::Sleep { ms: 300 },
            announce(),
            Step::Sleep { ms: 300 },
            voice(1400),
            Step::Sleep { ms: 2500 },
            voice(900),
            Step::Sleep { ms: 1800 },
            Step::Disconnect,
        ]),
        vec![
            press(When::View(Phase::Speaking), 200, message),
            press(When::Ms(50), 0, third_message),
        ],
    ));
    clean(&r);
    let attic = "assist_satellite.attic".to_string();
    let (played, named) = heard_from(&r);
    assert_eq!(played, [attic, THERE.to_string()]);
    assert_eq!(named, ["Attic", "Kitchen"]);
    assert_eq!(speaking(&r), 3, "{:?}", r.views);
}

/// An automation's announcement while a message waits for a voice that never came: it is only
/// that, and nobody is told that the message was heard.
#[test]
fn an_announcement_is_not_the_message_that_waits() {
    let r = run_setup(Setup::new(
        sc(vec![
            Step::Sleep { ms: 300 },
            announce(),
            Step::Sleep { ms: 300 },
            announce(),
            Step::Sleep { ms: 1200 },
            Step::Disconnect,
        ]),
        vec![press(When::View(Phase::Speaking), 300, third_message)],
    ));
    clean(&r);
    assert_eq!(speaking(&r), 2, "{:?}", r.views);
    assert_eq!(signals(&r), ["queued"]);
    assert_eq!(last_message(&r), Some((false, false)));
}

/// Do not disturb goes on while a message plays and another one waits: that one is on the
/// widget and in the window, to be repeated.
#[test]
fn a_message_that_waits_for_another_one_is_kept_in_do_not_disturb() {
    let r = run_setup(
        Setup::new(
            sc(vec![
                Step::Sleep { ms: 700 },
                voice(2500),
                Step::Sleep { ms: 300 },
                voice(1400),
                Step::Sleep { ms: 7000 },
                Step::Disconnect,
            ]),
            vec![
                press(When::View(Phase::Home), 100, ask_record),
                press(When::View(Phase::Listening), 100, message),
                press(When::Ms(500), 0, third_message),
                press(When::View(Phase::Speaking), 500, quiet),
            ],
        )
        .mic(vec![Utt::says("").speech(&[(1.2, 3.4)])]),
    );
    clean(&r);
    assert_eq!(signals(&r), ["queued", "queued", "missed:dnd", "played"]);
    assert_eq!(speaking(&r), 1, "{:?}", r.views);
    let last = homes(&r).last().unwrap().last.clone().unwrap();
    assert_eq!(
        (&last.from[..], last.heard, last.voice),
        ("Attic", false, true)
    );
    let window = r.ui.iter().rev().find_map(|c| match c {
        UiCommand::Intercom(v) => Some(v.clone()),
        _ => None,
    });
    let window = window.flatten().unwrap();
    assert_eq!(Some(window.shown), message_window(false, true));
    assert_eq!(window.name, "Attic");
}

/// "Basta" with the card of the kitchen's bell on the screen and nothing that sounds here: that
/// bell stops. "Grazie" is no stop, and with music on it is for the music.
#[test]
fn a_bare_stop_silences_the_bell_of_the_other_room() {
    fn rings() -> UiEvent {
        UiEvent::Intercom(Cmd::Signal(Signal {
            kind: "rings".into(),
            call: "c9".into(),
            from: THERE.into(),
            to: vec![HERE.into()],
            why: "timer".into(),
            text: "Pasta".into(),
            ..Default::default()
        }))
    }
    for (word, stops) in [("basta", true), ("stop", true), ("grazie", false)] {
        let r = run_setup(
            Setup::new(
                sc(vec![Step::Sleep { ms: 5500 }, Step::Disconnect]),
                vec![
                    press(When::View(Phase::Home), 0, rooms),
                    press(When::Ms(50), 0, rings),
                    press(When::Ms(300), 0, talk),
                ],
            )
            .utts(vec![Utt::says(word)]),
        );
        let bell = Shown::FarBell {
            what: What::Timer,
            stopping: false,
        };
        assert_eq!(shown(&r)[0], Some(bell), "{word}");
        let n = signals(&r).iter().filter(|s| *s == "stop").count();
        assert_eq!(n > 0, stops, "{word}: {:?}", signals(&r));
    }
}
