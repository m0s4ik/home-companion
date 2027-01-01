// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The core in-process against the fake Home Assistant: null audio (no device, no sound), the
//! real Wyoming server on a free port, the Talk and Stop buttons pressed through the core's
//! channel when the screen shows the right state. The wake word itself is covered by the
//! end-to-end test (tools/run-e2e.sh).

mod common;

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use home_companion::core::{
    Core, CoreConfig, CoreEvent, Deps, MicControl, MicMode, Phase, Summary, UiCommand, UiEvent,
};
use home_companion::timers::Timers;
use wyoming::fake_ha::{self, Scenario, Step};

#[test]
fn talk_button_conversation_timers_announcement_pause() {
    let r = run(fake_ha::builtin("what-time").unwrap(), &[TALK_AT_HOME]);
    assert!(r.record.failures.is_empty(), "{:?}", r.record.failures);
    assert!(r.record.audio_seconds >= 1.5);
    assert_eq!(
        r.outcomes(),
        vec![
            ("talk".into(), "played".into()),
            ("announcement".into(), "played".into())
        ]
    );
    let c = &r.summary.conversations[0];
    assert_eq!(c.heard, "what time is it");
    assert_eq!(c.answer, "It is ten past two.");
    assert!(c.detect_to_run_pipeline_ms.unwrap() < 50.0);
    assert!((c.answer_seconds - 1.5).abs() < 0.01);
    for p in [
        Phase::Listening,
        Phase::Thinking,
        Phase::Speaking,
        Phase::Home,
    ] {
        assert!(
            r.summary.phases.contains(&p),
            "{p:?} in {:?}",
            r.summary.phases
        );
    }
    assert_eq!(
        *r.summary.phases.last().unwrap(),
        Phase::Offline,
        "pause-satellite then disconnect: offline"
    );
    assert!(r.summary.rung.is_empty(), "the cancelled timer never rings");
    assert_eq!(r.summary.detections_sent, 1);
}

#[test]
fn answer_audio_before_synthesize() {
    let r = run(
        fake_ha::builtin("tts-before-synthesize").unwrap(),
        &[TALK_AT_HOME],
    );
    assert!(r.record.failures.is_empty(), "{:?}", r.record.failures);
    assert_eq!(r.summary.conversations[0].outcome, "played");
    assert_eq!(r.summary.conversations[0].answer, "It is ten past two.");
}

#[test]
fn stop_before_the_transcript_ends_the_stream_and_swallows_the_error() {
    let presses = [
        TALK_AT_HOME,
        Press {
            on: When::View(Phase::Listening),
            wait: Duration::from_millis(800),
            event: stop,
        },
    ];
    let r = run(fake_ha::builtin("stop-button").unwrap(), &presses);
    assert!(r.record.failures.is_empty(), "{:?}", r.record.failures);
    assert_eq!(r.outcomes(), vec![("talk".into(), "stopped".into())]);
    assert!(
        !r.summary.phases.contains(&Phase::Error),
        "a stopped conversation shows no error: {:?}",
        r.summary.phases
    );
}

#[test]
fn stop_while_speaking_sends_played_at_once() {
    let mut steps = fake_ha::builtin("what-time").unwrap().steps;
    // Up to the answer and its `played`, then disconnect.
    let cut = steps
        .iter()
        .position(|s| matches!(s, Step::ExpectPlayed { .. }))
        .unwrap();
    steps.truncate(cut + 1);
    steps.retain(|s| !matches!(s, Step::Probe));
    steps.push(Step::Disconnect);
    let presses = [
        TALK_AT_HOME,
        Press {
            on: When::View(Phase::Speaking),
            wait: Duration::from_millis(300),
            event: stop,
        },
    ];
    let r = run(Scenario { ping: true, steps }, &presses);
    assert!(r.record.failures.is_empty(), "{:?}", r.record.failures);
    assert_eq!(r.outcomes(), vec![("talk".into(), "stopped".into())]);
    let ms = r.record.audio_stop_to_played_ms.unwrap();
    assert!(
        ms < 1000.0,
        "played {ms} ms after audio-stop: the 1.5 s answer was cut"
    );
}

#[test]
fn timer_rings_once_even_with_a_late_finish() {
    let r = run(fake_ha::builtin("timers").unwrap(), &[]);
    assert!(r.record.failures.is_empty(), "{:?}", r.record.failures);
    assert_eq!(r.summary.rung, vec!["t2".to_string()]);
    assert!(r.summary.phases.contains(&Phase::Ringing));
    assert!(r.views.contains(&Phase::Ringing));
}

#[test]
fn probes_while_connected_keep_the_satellite_online() {
    // Home Assistant's describe-only connections while the satellite link is up must not
    // replace it: no disconnect, no offline phase until pause-satellite.
    let r = run(fake_ha::builtin("probe-while-connected").unwrap(), &[]);
    assert!(r.record.failures.is_empty(), "{:?}", r.record.failures);
    let home = r
        .summary
        .phases
        .iter()
        .position(|p| *p == Phase::Home)
        .expect("home");
    let offline: Vec<_> = r.summary.phases[home..]
        .iter()
        .filter(|p| **p == Phase::Offline)
        .collect();
    // only the final pause-satellite
    assert_eq!(offline.len(), 1, "phases {:?}", r.summary.phases);
    assert_eq!(r.summary.phases.last(), Some(&Phase::Offline));
}

#[test]
fn timer_rings_after_home_assistant_left() {
    let steps = vec![
        Step::Connect,
        Step::RunSatellite,
        Step::TimerStarted(wyoming::TimerStarted {
            id: "away".into(),
            total_seconds: 2,
            name: Some("Tea".into()),
            start_hours: None,
            start_minutes: None,
            start_seconds: Some(2),
        }),
        Step::Sleep { ms: 200 },
        Step::Disconnect,
        // The fake Home Assistant is gone from the satellite's point of view; this only keeps
        // the test running until the timer is due.
        Step::Sleep { ms: 3500 },
    ];
    let r = run(Scenario { ping: false, steps }, &[]);
    assert!(r.record.failures.is_empty(), "{:?}", r.record.failures);
    assert_eq!(r.summary.rung, vec!["away".to_string()]);
}

#[test]
fn talk_with_no_home_assistant_shows_offline_and_starts_nothing() {
    // Connected but never ready (no run-satellite): Talk plays the done cue, no detection.
    let steps = vec![Step::Connect, Step::Sleep { ms: 1500 }, Step::Disconnect];
    let presses = [Press {
        on: When::View(Phase::Offline),
        wait: Duration::from_millis(300),
        event: talk,
    }];
    let r = run(Scenario { ping: false, steps }, &presses);
    assert_eq!(r.summary.detections_sent, 0);
    assert!(r.summary.conversations.is_empty());
}

#[test]
fn volume_keys_step_show_the_bar_and_save_at_exit() {
    use home_companion::volume::{Curve, Output, Volume, VolumeRequest};
    let (core_tx, core_rx) = mpsc::channel::<CoreEvent>();
    let (ui_tx, ui_rx) = mpsc::channel();
    let tx = core_tx.clone();
    let acfg = audio::AudioConfig {
        backend: audio::Backend::Null,
        realtime: false,
        ..Default::default()
    };
    let audio = audio::Audio::start(
        &acfg,
        Box::new(move |e| {
            let _ = tx.send(CoreEvent::Audio(e));
        }),
    )
    .unwrap();
    let server = wyoming::Server::start(
        wyoming::ServerConfig {
            bind: "127.0.0.1:0".parse().unwrap(),
            ..Default::default()
        },
        Box::new(|_| {}),
    )
    .unwrap();
    let dir = std::env::temp_dir().join(format!("home-companion-volume-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let settings = home_companion::settings::Settings::in_dir(&dir);
    let curve = Curve {
        min_amp: 47,
        max_amp: 85,
        step: 5,
    };
    // The amplifier at 61 (40 %), nothing saved yet.
    let volume = Volume::with_output(curve, Output::Memory(61), settings.volume());
    let deps = Deps {
        presence: Default::default(),
        sender: server.sender(),
        player: audio.player(),
        recorder: None,
        ui: ui_tx,
        mic: Arc::new(MicControl::default()),
        audio: Some(audio),
        server: Some(server),
        timers: Timers::in_memory(),
        alarms: home_companion::alarms::Alarms::in_memory(),
        settings: Some(settings.clone()),
        volume: Some(volume),
        wake_stats: Arc::new(Mutex::new(None)),
        stop_flag: None,
        reflexes: None,
        music: None,
        sendspin: None,
        sendspin_start: None,
        radio: None,
        sounds: None,
        voice: None,
        brain: None,
        intercom: None,
        nearest: None,
    };
    let core = std::thread::spawn(move || Core::new(CoreConfig::default(), deps).run(core_rx));
    let step = |dir, repeat| CoreEvent::Volume(VolumeRequest::Step { dir, repeat });
    for e in [
        step(1, false),
        step(1, true),
        step(-1, false),
        step(-1, false),
        step(-1, true),
    ] {
        core_tx.send(e).unwrap();
    }
    std::thread::sleep(Duration::from_millis(200));
    core_tx.send(CoreEvent::Quit).unwrap();
    core.join().unwrap();
    let shown: Vec<u8> = ui_rx
        .try_iter()
        .filter_map(|c| match c {
            UiCommand::Volume(p) => Some(p),
            _ => None,
        })
        .collect();
    assert_eq!(shown, vec![45, 50, 45, 40, 35]);
    assert_eq!(settings.volume(), Some(35));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_microphone_switch_wins_over_the_tile_and_talk() {
    use home_companion::core::MicMode;
    let (core_tx, core_rx) = mpsc::channel::<CoreEvent>();
    let (ui_tx, ui_rx) = mpsc::channel();
    let tx = core_tx.clone();
    let acfg = audio::AudioConfig {
        backend: audio::Backend::Null,
        realtime: false,
        ..Default::default()
    };
    let audio = audio::Audio::start(
        &acfg,
        Box::new(move |e| {
            let _ = tx.send(CoreEvent::Audio(e));
        }),
    )
    .unwrap();
    let server = wyoming::Server::start(
        wyoming::ServerConfig {
            bind: "127.0.0.1:0".parse().unwrap(),
            ..Default::default()
        },
        Box::new(|_| {}),
    )
    .unwrap();
    let dir = std::env::temp_dir().join(format!("home-companion-micsw-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let settings = home_companion::settings::Settings::in_dir(&dir);
    let mic = Arc::new(MicControl::default());
    let deps = Deps {
        presence: Default::default(),
        sender: server.sender(),
        player: audio.player(),
        recorder: None,
        ui: ui_tx,
        mic: mic.clone(),
        audio: Some(audio),
        server: Some(server),
        timers: Timers::in_memory(),
        alarms: home_companion::alarms::Alarms::in_memory(),
        settings: Some(settings.clone()),
        volume: None,
        wake_stats: Arc::new(Mutex::new(None)),
        stop_flag: None,
        reflexes: None,
        music: None,
        sendspin: None,
        sendspin_start: None,
        radio: None,
        sounds: None,
        voice: None,
        brain: None,
        intercom: None,
        nearest: None,
    };
    let core = std::thread::spawn(move || Core::new(CoreConfig::default(), deps).run(core_rx));
    let settle = || std::thread::sleep(Duration::from_millis(100));
    let cards = |rx: &Receiver<UiCommand>| -> Vec<UiCommand> {
        rx.try_iter()
            .filter(|c| {
                matches!(
                    c,
                    UiCommand::MicSwitch(_) | UiCommand::Control { .. } | UiCommand::View(_)
                )
            })
            .collect()
    };
    // At start: on, no card.
    core_tx
        .send(CoreEvent::MicSwitch {
            on: true,
            initial: true,
        })
        .unwrap();
    settle();
    assert!(
        !cards(&ui_rx)
            .iter()
            .any(|c| matches!(c, UiCommand::MicSwitch(_)))
    );
    assert_eq!(mic.mode(), MicMode::Wake);
    // Muted: the card, the tile, the microphone off.
    core_tx
        .send(CoreEvent::MicSwitch {
            on: false,
            initial: false,
        })
        .unwrap();
    settle();
    let got = cards(&ui_rx);
    assert!(got.contains(&UiCommand::MicSwitch(false)));
    assert!(got.contains(&UiCommand::Control {
        airplay: None,
        airplay_audio_only: false,
        mic_on: false,
        mic_switch_off: true,
    }));
    assert_eq!(mic.mode(), MicMode::Off);
    // The tile and Talk only show the card again: no conversation, nothing saved.
    core_tx
        .send(CoreEvent::Ui(UiEvent::ControlTile("mic".into())))
        .unwrap();
    core_tx.send(CoreEvent::Ui(UiEvent::Talk)).unwrap();
    settle();
    let got = cards(&ui_rx);
    assert_eq!(
        got.iter()
            .filter(|c| **c == UiCommand::MicSwitch(false))
            .count(),
        2
    );
    assert!(!got.contains(&UiCommand::View(Phase::Listening)));
    assert!(!settings.mic_muted());
    assert_eq!(mic.mode(), MicMode::Off);
    // On again: back to the wake word.
    core_tx
        .send(CoreEvent::MicSwitch {
            on: true,
            initial: false,
        })
        .unwrap();
    settle();
    assert!(cards(&ui_rx).contains(&UiCommand::MicSwitch(true)));
    assert_eq!(mic.mode(), MicMode::Wake);
    core_tx.send(CoreEvent::Quit).unwrap();
    let s = core.join().unwrap();
    assert!(s.conversations.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Runs the core with no Home Assistant and the fake helper: Talk, a spoken second (a tone),
/// silence, then the helper's `result`. Returns the UI commands and what the helper got.
fn reflex_run(text: &str, conf: f32) -> (Vec<UiCommand>, Vec<reflex::proto::Request>, Summary) {
    reflex_run_then(text, conf, |_| {})
}

/// [`reflex_run`], then `then` sends more events before the core quits.
fn reflex_run_then(
    text: &str,
    conf: f32,
    then: impl FnOnce(&Sender<CoreEvent>),
) -> (Vec<UiCommand>, Vec<reflex::proto::Request>, Summary) {
    reflex_run_voice(text, conf, None, then)
}

/// [`reflex_run_then`] with a voice for the reflexes' answers.
fn reflex_run_voice(
    text: &str,
    conf: f32,
    voice: Option<Box<dyn home_companion::voice::VoiceLink>>,
    then: impl FnOnce(&Sender<CoreEvent>),
) -> (Vec<UiCommand>, Vec<reflex::proto::Request>, Summary) {
    reflex_run_radio(text, conf, voice, None, then)
}

/// A radio for [`reflex_run_radio`]: its favourites and a directory of its own; every stream
/// is the Ogg tone (a fake curl).
struct RadioSetup {
    dir: std::path::PathBuf,
    favourites: Vec<home_companion::radio::Station>,
    /// The radio, once the run built it (to look at it from `then`).
    made: Arc<Mutex<Option<home_companion::radio::Radio>>>,
    /// Where the news come from, when chosen.
    news: Option<home_companion::radio::news::Source>,
}

fn radio_setup(tag: &str, favourites: &[&str]) -> RadioSetup {
    let dir = std::env::temp_dir().join(format!("hc-radio-reflex-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    RadioSetup {
        dir,
        favourites: favourites
            .iter()
            .map(|n| home_companion::radio::Station {
                name: n.to_string(),
                url: format!("https://radio.example/{}", n.replace(' ', "-")),
                codec: "OGG".into(),
                ..Default::default()
            })
            .collect(),
        news: None,
        made: Arc::new(Mutex::new(None)),
    }
}

fn make_radio(
    r: &RadioSetup,
    player: audio::Player,
    tx: Sender<CoreEvent>,
) -> (
    home_companion::radio::Radio,
    home_companion::settings::Settings,
) {
    use std::os::unix::fs::PermissionsExt;
    let tone = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/radio/tone.ogg");
    let curl = r.dir.join("curl");
    std::fs::write(
        &curl,
        format!(
            "#!/bin/sh\n\
             case \"$*\" in\n\
             *gone.example*) exit 22 ;;\n\
             *news.example/feed*) echo '<item><title>Nine</title><enclosure url=\"https://news.example/9.ogg\"/></item>'; exit 0 ;;\n\
             esac\n\
             printf 'HTTP/1.1 200 OK\\r\\nContent-Type: audio/ogg\\r\\n\\r\\n'\ncat '{t}' '{t}' '{t}'\nexec sleep 30\n",
            t = tone.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o755)).unwrap();
    let curl = curl.to_str().unwrap().to_string();
    let settings = home_companion::settings::Settings::in_dir(&r.dir);
    settings.save_radio_favourites(&r.favourites);
    if let Some(s) = &r.news {
        settings.save_news_source(s);
    }
    let radio = home_companion::radio::Radio::with_parts(
        &home_companion::radio::RadioCfg::default(),
        player,
        Some(settings.clone()),
        home_companion::radio::player::Opts {
            program: curl.clone(),
            ..Default::default()
        },
        home_companion::feeds::http::Curl::with_program(&curl),
        move |e| {
            let _ = tx.send(CoreEvent::Radio(e));
        },
    );
    *r.made.lock().unwrap() = Some(radio.clone());
    (radio, settings)
}

/// [`reflex_run_voice`] with a radio (None: the radio turned off on the device).
fn reflex_run_radio(
    text: &str,
    conf: f32,
    voice: Option<Box<dyn home_companion::voice::VoiceLink>>,
    radio: Option<&RadioSetup>,
    then: impl FnOnce(&Sender<CoreEvent>),
) -> (Vec<UiCommand>, Vec<reflex::proto::Request>, Summary) {
    reflex_run_with(text, conf, voice, radio, None, then)
}

/// [`reflex_run_radio`] with the background sounds (None: turned off on the device); `prepare`
/// gets them before the utterance (to turn some on).
fn reflex_run_sounds(
    text: &str,
    sounds: Option<&dyn Fn(&home_companion::sounds::Sounds)>,
    then: impl FnOnce(&Sender<CoreEvent>),
) -> (Vec<UiCommand>, Vec<reflex::proto::Request>, Summary) {
    reflex_run_with(text, 1.0, None, None, sounds, then)
}

fn reflex_run_with(
    text: &str,
    conf: f32,
    voice: Option<Box<dyn home_companion::voice::VoiceLink>>,
    radio: Option<&RadioSetup>,
    sounds: Option<&dyn Fn(&home_companion::sounds::Sounds)>,
    then: impl FnOnce(&Sender<CoreEvent>),
) -> (Vec<UiCommand>, Vec<reflex::proto::Request>, Summary) {
    let (core_tx, core_rx) = mpsc::channel::<CoreEvent>();
    let (ui_tx, ui_rx) = mpsc::channel();
    let tx = core_tx.clone();
    let acfg = audio::AudioConfig {
        backend: audio::Backend::Null,
        realtime: false,
        ..Default::default()
    };
    let audio = audio::Audio::start(
        &acfg,
        Box::new(move |e| {
            let _ = tx.send(CoreEvent::Audio(e));
        }),
    )
    .unwrap();
    let server = wyoming::Server::start(
        wyoming::ServerConfig {
            bind: "127.0.0.1:0".parse().unwrap(),
            ..Default::default()
        },
        Box::new(|_| {}),
    )
    .unwrap();
    let sent = Arc::new(Mutex::new(Vec::new()));
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let reflexes = home_companion::reflex::Reflexes::new(
        Box::new(FakeReflex(sent.clone())),
        &home_companion::config::ReflexesCfg::default(),
        repo.join("characters/alfred/grammar"),
        "it",
    );
    let (radio, settings) = match radio {
        Some(r) => {
            let (radio, settings) = make_radio(r, audio.player(), core_tx.clone());
            (Some(radio), Some(settings))
        }
        None => (None, None),
    };
    let sounds = sounds.map(|prepare| {
        let tx = core_tx.clone();
        let s = home_companion::sounds::Sounds::start(
            &home_companion::sounds::SoundsCfg::default(),
            &home_companion::sounds::catalogue::repo_dir(),
            audio.player(),
            None,
            move |e| {
                let _ = tx.send(CoreEvent::Sounds(e));
            },
        );
        prepare(&s);
        s
    });
    let deps = Deps {
        presence: Default::default(),
        sender: server.sender(),
        player: audio.player(),
        recorder: None,
        ui: ui_tx,
        mic: Arc::new(MicControl::default()),
        audio: Some(audio),
        server: Some(server),
        timers: Timers::in_memory(),
        alarms: home_companion::alarms::Alarms::in_memory(),
        settings,
        volume: None,
        wake_stats: Arc::new(Mutex::new(None)),
        stop_flag: None,
        reflexes: Some(reflexes),
        music: None,
        sendspin: None,
        sendspin_start: None,
        radio,
        sounds,
        voice,
        brain: None,
        intercom: None,
        nearest: None,
    };
    let core = std::thread::spawn(move || Core::new(in_italian(), deps).run(core_rx));
    core_tx.send(CoreEvent::Ui(UiEvent::Talk)).unwrap();
    // 0.3 s quiet, 1 s of "speech", 1 s quiet (the detector ends the utterance after 0.7 s).
    for i in 0..115u64 {
        let amp = if (15..65).contains(&i) { 0.05 } else { 0.0005 };
        core_tx.send(frame(i, amp)).unwrap();
    }
    let started = || {
        sent.lock().unwrap().iter().find_map(|r| match r {
            reflex::proto::Request::Start(id) => Some(*id),
            _ => None,
        })
    };
    let id = (0..500)
        .find_map(|_| {
            std::thread::sleep(Duration::from_millis(10));
            started()
        })
        .expect("held back for the reflexes");
    let words: Vec<reflex::Word> = text
        .split(' ')
        .enumerate()
        .map(|(i, w)| reflex::Word {
            word: w.into(),
            conf,
            start: 0.3 + 0.2 * i as f32,
            end: 0.5 + 0.2 * i as f32,
        })
        .map(|mut w| {
            w.end = w.end.min(1.3);
            w
        })
        .collect();
    let mut words = words;
    if let Some(l) = words.last_mut() {
        l.end = 1.3;
    }
    core_tx
        .send(CoreEvent::Reflex(
            home_companion::reflex::ReflexEvent::Result {
                id,
                endpoint: false,
                text: text.into(),
                words,
                ms: 5.0,
            },
        ))
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    then(&core_tx);
    core_tx.send(CoreEvent::Quit).unwrap();
    let summary = core.join().unwrap();
    let ui: Vec<UiCommand> = ui_rx.try_iter().collect();
    let sent = sent.lock().unwrap().clone();
    (ui, sent, summary)
}

/// "Radio" after the wake word, by the reflexes: turned off on the device, no station yet, the
/// first favourite (nothing to Home Assistant); "spegni la radio" with nothing on. The rest of
/// the choices (already playing, next, off) are `core::radio_plan`'s tests.
#[test]
fn the_radio_by_a_reflex() {
    let answer = |ui: &[UiCommand]| {
        ui.iter()
            .rev()
            .find_map(|c| match c {
                UiCommand::Answer(a) if !a.is_empty() => Some(a.clone()),
                _ => None,
            })
            .unwrap_or_default()
    };
    let (ui, _, summary) = reflex_run_radio("radio", 1.0, None, None, |_| {});
    assert_eq!(answer(&ui), "La radio è disattivata su questo dispositivo.");
    assert_eq!(summary.detections_sent, 0);

    let empty = radio_setup("empty", &[]);
    let (ui, _, _) = reflex_run_radio("radio", 1.0, None, Some(&empty), |_| {});
    assert!(
        answer(&ui).starts_with("Non ci sono ancora stazioni"),
        "{ui:?}"
    );
    assert!(!empty.made.lock().unwrap().as_ref().unwrap().is_on());
    let (ui, _, _) = reflex_run_radio("spegni la radio", 1.0, None, Some(&empty), |_| {});
    assert_eq!(answer(&ui), "La radio non è accesa.");

    let favs = radio_setup("favs", &["Example FM", "Jazz Example"]);
    let made = favs.made.clone();
    let (ui, _, summary) = reflex_run_radio("radio", 1.0, None, Some(&favs), |_| {
        let r = made.lock().unwrap().clone().unwrap();
        let t0 = std::time::Instant::now();
        while !r.status().is_some_and(|s| s.sounding()) && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(50));
        }
    });
    assert_eq!(answer(&ui), "Radio: Example FM.");
    assert_eq!(summary.detections_sent, 0, "nothing went to Home Assistant");
    let r = made.lock().unwrap().clone().unwrap();
    assert_eq!(r.status().unwrap().station.name, "Example FM");
    assert!(r.status().unwrap().sounding());
    r.shutdown();
    let _ = std::fs::remove_dir_all(&empty.dir);
    let _ = std::fs::remove_dir_all(&favs.dir);
}

/// "Le notizie": said where they come from, and they play; a feed that does not answer is said
/// aloud after the answer. Nothing goes to Home Assistant.
#[test]
fn the_news_by_a_reflex() {
    let wait = |r: &home_companion::radio::Radio,
                f: &dyn Fn(&home_companion::radio::Radio) -> bool| {
        let t0 = std::time::Instant::now();
        while !f(r) {
            assert!(t0.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let source = |u: &str| home_companion::radio::news::Source::of(u, "");
    let mut set = radio_setup("news", &["Example FM"]);
    set.news = source("https://news.example/feed");
    let made = set.made.clone();
    let (ui, _, summary) = reflex_run_radio("le notizie", 1.0, None, Some(&set), |_| {
        let r = made.lock().unwrap().clone().unwrap();
        wait(&r, &|r| {
            r.status().is_some_and(|s| s.news && s.title == "Nine")
        });
    });
    let said = |ui: &[UiCommand], text: &str| {
        ui.iter()
            .any(|c| matches!(c, UiCommand::Answer(a) if a == text))
    };
    assert!(said(&ui, "Le notizie, da news.example."), "{ui:?}");
    assert_eq!(summary.detections_sent, 0);
    made.lock().unwrap().clone().unwrap().shutdown();

    set.news = source("https://gone.example/feed");
    let asked = Arc::new(Mutex::new(Vec::new()));
    let voice = Box::new(FakeVoice(asked.clone()));
    let heard = asked.clone();
    reflex_run_radio("dimmi le notizie", 1.0, Some(voice), Some(&set), |_| {
        let r = made.lock().unwrap().clone().unwrap();
        wait(&r, &|r| r.news_failures() == 1);
        wait(&r, &|_| heard.lock().unwrap().len() == 2);
    });
    let words: Vec<String> = (asked.lock().unwrap().iter())
        .map(|(_, text, _)| text.clone())
        .collect();
    assert_eq!(
        words,
        [
            "Le notizie, da gone.example.",
            "Non riesco a prendere le notizie adesso."
        ]
    );
    made.lock().unwrap().clone().unwrap().shutdown();
    let _ = std::fs::remove_dir_all(&set.dir);

    // The radio turned off on the device: no reflex, as before there was one.
    let (ui, _, summary) = reflex_run_radio("le notizie", 1.0, None, None, |_| {});
    assert!(
        !ui.iter()
            .any(|c| matches!(c, UiCommand::Answer(a) if !a.is_empty())),
        "{ui:?}"
    );
    assert_eq!(
        summary.conversations.last().map(|r| r.outcome.as_str()),
        Some("no_home_assistant")
    );
}

/// "Spegni la musica fra mezz'ora": the music goes off by itself, another station keeps the time,
/// "lascia accesa la radio" takes it away; with nothing that plays the answer says so.
#[test]
fn the_music_goes_off_after_a_while() {
    let answer = |ui: &[UiCommand]| {
        let last = ui.iter().rev().find_map(|c| match c {
            UiCommand::Answer(a) if !a.is_empty() => Some(a.clone()),
            _ => None,
        });
        last.unwrap_or_default()
    };
    let phrase = "spegni la musica fra mezz'ora";
    let (ui, _, _) = reflex_run_radio(phrase, 1.0, None, None, |_| {});
    assert_eq!(answer(&ui), "Non sta suonando niente.");
    let (ui, _, _) = reflex_run_radio("lascia accesa la radio", 1.0, None, None, |_| {});
    assert_eq!(answer(&ui), "Non sta suonando niente.");

    // A minute of the timer lasts 1.2 s in these runs.
    let favs = radio_setup("timer", &["Example FM", "Jazz Example"]);
    let made = favs.made.clone();
    let radio = || made.lock().unwrap().clone().unwrap();
    let sounds = |r: &home_companion::radio::Radio| r.status().is_some_and(|s| s.sounding());
    let (ui, _, _) = reflex_run_radio("radio", 1.0, None, Some(&favs), |tx| {
        let timer = |minutes| {
            let (done, said) = mpsc::channel();
            tx.send(CoreEvent::MusicTimer(minutes, done)).unwrap();
            said.recv_timeout(Duration::from_secs(5)).unwrap()
        };
        let r = radio();
        while !sounds(&r) {
            std::thread::sleep(Duration::from_millis(20));
        }
        // Taken away: it plays on.
        assert!(timer(Some(1)) && timer(None));
        std::thread::sleep(Duration::from_millis(1600));
        assert!(sounds(&r), "nothing stops it");
        // The next station keeps the time.
        assert!(timer(Some(1)));
        let t0 = std::time::Instant::now();
        let next = home_companion::radio::Command::Next;
        tx.send(CoreEvent::Ui(UiEvent::Radio(next))).unwrap();
        std::thread::sleep(Duration::from_millis(700));
        assert!(sounds(&r) && r.status().unwrap().station.name == "Jazz Example");
        while r.is_on() && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let took = t0.elapsed().as_secs_f32();
        assert!((1.0..2.0).contains(&took), "off after {took} s");
        assert!(!timer(Some(1)), "nothing plays");
    });
    assert!(
        ui.contains(&UiCommand::Radio(home_companion::radio::Event::Status(
            None
        )))
    );
    radio().shutdown();
    let _ = std::fs::remove_dir_all(&favs.dir);
}

/// The body's words in Italian, the rest as it is.
fn in_italian() -> CoreConfig {
    CoreConfig {
        locales_dir: locale::repo_locales(),
        language: "it".into(),
        music_minute: Duration::from_millis(1200),
        ..Default::default()
    }
}

/// The background sounds by the reflexes: one on, with its name in the answer and nothing to
/// Home Assistant; a fifth refused by the sounds themselves (the screen gets their refusal, the
/// answer is its words); the sleep timer; with the sounds turned off on the device the phrase is
/// no reflex (it goes on, here to no Home Assistant).
#[test]
fn the_background_sounds_by_a_reflex() {
    use home_companion::sounds::{Command, Event, Refusal, Sounds};
    let answer = |ui: &[UiCommand]| {
        ui.iter()
            .rev()
            .find_map(|c| match c {
                UiCommand::Answer(a) if !a.is_empty() => Some(a.clone()),
                _ => None,
            })
            .unwrap_or_default()
    };
    let last_status = |ui: &[UiCommand]| {
        ui.iter()
            .rev()
            .find_map(|c| match c {
                UiCommand::Sounds(Event::Status(s)) => Some(s.clone()),
                _ => None,
            })
            .unwrap()
    };
    let none: &dyn Fn(&Sounds) = &|_| {};
    let (ui, _, summary) = reflex_run_sounds("metti la pioggia", Some(none), |_| {});
    assert_eq!(answer(&ui), "Suono acceso: Pioggia.");
    assert_eq!(summary.detections_sent, 0, "nothing went to Home Assistant");
    let st = last_status(&ui);
    assert_eq!(st.on, 1);
    assert!(st.sounds.iter().any(|s| s.key == "rain" && s.on));

    let four: &dyn Fn(&Sounds) = &|s| {
        for k in ["rain", "fireplace", "waves", "wind"] {
            s.command(Command::On(k.into()));
        }
    };
    let (ui, _, _) = reflex_run_sounds("metti il treno", Some(four), |_| {});
    assert_eq!(
        answer(&ui),
        "Al massimo quattro suoni: ne spenga uno prima."
    );
    assert!(
        ui.contains(&UiCommand::Sounds(Event::Refused(Refusal::TooMany))),
        "{ui:?}"
    );
    assert_eq!(last_status(&ui).on, 4);
    let (ui, _, _) = reflex_run_sounds("spegni i suoni fra mezz'ora", Some(four), |_| {});
    assert_eq!(answer(&ui), "Spengo i suoni fra 30 minuti.");
    assert_eq!(last_status(&ui).timer, Some(Duration::from_secs(30 * 60)));
    let (ui, _, _) = reflex_run_sounds("spegni i suoni", Some(four), |_| {});
    assert_eq!(answer(&ui), "Suoni spenti.");
    assert_eq!(last_status(&ui).on, 0);

    // Turned off on the device: not a reflex.
    let (ui, _, summary) = reflex_run_sounds("metti la pioggia", None, |_| {});
    assert_eq!(answer(&ui), "");
    assert_eq!(
        summary.conversations.last().map(|r| r.outcome.as_str()),
        Some("no_home_assistant")
    );
}

/// A bare "ferma" (the music's pause) with only the background sounds on turns them off, with
/// their confirmation; with the radio playing it pauses the radio and leaves the sounds on.
#[test]
fn a_bare_stop_turns_the_sounds_off_unless_music_plays() {
    use home_companion::sounds::{Command, Event, Sounds};
    let answer = |ui: &[UiCommand]| {
        ui.iter()
            .rev()
            .find_map(|c| match c {
                UiCommand::Answer(a) if !a.is_empty() => Some(a.clone()),
                _ => None,
            })
            .unwrap_or_default()
    };
    let last_on = |ui: &[UiCommand]| {
        ui.iter()
            .rev()
            .find_map(|c| match c {
                UiCommand::Sounds(Event::Status(s)) => Some(s.on),
                _ => None,
            })
            .unwrap()
    };
    let rain: &dyn Fn(&Sounds) = &|s| s.command(Command::On("rain".into()));
    let (ui, _, summary) = reflex_run_sounds("ferma", Some(rain), |_| {});
    assert_eq!(answer(&ui), "Suoni spenti.");
    assert_eq!(last_on(&ui), 0);
    assert_eq!(summary.detections_sent, 0, "nothing went to Home Assistant");

    let favs = radio_setup("stop-sounds", &["Example FM"]);
    let made = favs.made.clone();
    let rain_and_radio: &dyn Fn(&Sounds) = &|s| {
        s.command(Command::On("rain".into()));
        let r = made.lock().unwrap().clone().unwrap();
        r.command(home_companion::radio::Command::PlayStation(
            favs.favourites[0].clone(),
        ));
        let t0 = std::time::Instant::now();
        while !r.sounding() && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(r.sounding(), "the radio plays");
    };
    let (ui, _, _) = reflex_run_with(
        "ferma",
        1.0,
        None,
        Some(&favs),
        Some(rain_and_radio),
        |_| {},
    );
    assert_ne!(answer(&ui), "Suoni spenti.", "{ui:?}");
    assert_eq!(last_on(&ui), 1, "the sounds play on");
    let r = favs.made.lock().unwrap().clone().unwrap();
    assert!(!r.sounding(), "the radio paused");
    r.shutdown();
    let _ = std::fs::remove_dir_all(&favs.dir);
}

#[test]
fn a_reflex_sets_a_timer_without_home_assistant() {
    let (ui, sent, summary) = reflex_run("metti un timer di un minuto", 1.0);
    assert!(
        sent.iter()
            .any(|r| matches!(r, reflex::proto::Request::End(_)))
    );
    let timers: Vec<_> = ui
        .iter()
        .filter_map(|c| match c {
            UiCommand::Timers(rows) if !rows.is_empty() => Some(rows.clone()),
            _ => None,
        })
        .collect();
    assert!(!timers.is_empty(), "no timer shown: {ui:?}");
    assert!(
        ui.contains(&UiCommand::Answer("Timer di 01:00 avviato.".into())),
        "{ui:?}"
    );
    assert!(ui.contains(&UiCommand::View(Phase::Speaking)));
    // Nothing went to Home Assistant.
    assert_eq!(summary.detections_sent, 0);
}

/// A voice that records what it is asked.
struct FakeVoice(Arc<Mutex<Vec<(u64, String, bool)>>>);

impl home_companion::voice::VoiceLink for FakeVoice {
    fn say(&self, id: u64, text: &str, online: bool) {
        self.0.lock().unwrap().push((id, text.to_string(), online));
    }
}

#[test]
fn a_reflex_answer_is_said_aloud() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let a2 = asked.clone();
    let (ui, _, summary) = reflex_run_voice(
        "metti un timer di un minuto",
        1.0,
        Some(Box::new(FakeVoice(asked.clone()))),
        move |tx| {
            let (id, _, _) = a2.lock().unwrap()[0].clone();
            let speech = home_companion::voice::Speech {
                format: audio::StreamFormat {
                    rate: 22050,
                    width: 2,
                    channels: 1,
                },
                pcm: vec![0; 2205 * 2],
            };
            tx.send(CoreEvent::Voice(home_companion::voice::VoiceReply {
                id,
                speech: Some(speech),
            }))
            .unwrap();
            // The 0.1 s of voice plays, then the answer's view ends.
            std::thread::sleep(Duration::from_millis(600));
        },
    );
    let asked = asked.lock().unwrap().clone();
    // The words said, not the screen's "01:00"; no Home Assistant: from the cache only.
    assert_eq!(
        asked,
        vec![(1, "Timer di un minuto avviato.".to_string(), false)]
    );
    assert!(
        ui.contains(&UiCommand::Answer("Timer di 01:00 avviato.".into())),
        "{ui:?}"
    );
    assert_eq!(
        summary.conversations.last().map(|r| r.outcome.as_str()),
        Some("reflex")
    );
}

/// A command for later that takes a yes: the question, what will be done and when after the yes,
/// and why not when Home Assistant did not make it, are all said aloud.
#[test]
fn a_command_for_later_says_what_and_when_after_the_yes() {
    const WHAT: &str = "Domani alle 8:00 sposto la tapparella del soggiorno al 20%";
    const NOT: &str = "Tapparella del soggiorno al 20%: Home Assistant non risponde.";
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (_, _, summary) = reflex_run_voice(
        "che timer ho",
        1.0,
        Some(Box::new(FakeVoice(asked.clone()))),
        |tx| {
            let ui = |e| tx.send(CoreEvent::Ui(e)).unwrap();
            // While he answers: at home a question is only shown.
            ui(UiEvent::Question(42, format!("{WHAT}?")));
            std::thread::sleep(Duration::from_millis(300));
            let now_ms = (home_companion::timers::now_unix() * 1000.0) as u64;
            ui(UiEvent::QuestionPending(42, now_ms + 1000));
            // Told once, however often the brain says that it is pending.
            ui(UiEvent::QuestionPending(42, now_ms + 1000));
            // Said once the question is over, not over its words.
            ui(UiEvent::LaterNotSet(NOT.into()));
            ui(UiEvent::QuestionClosed {
                id: 42,
                yes: Some(true),
                via: "voice_reflex".into(),
            });
            std::thread::sleep(Duration::from_millis(300));
        },
    );
    let said: Vec<String> = asked.lock().unwrap().iter().map(|a| a.1.clone()).collect();
    assert_eq!(
        said[1..],
        [format!("{WHAT}?"), format!("{WHAT}."), NOT.to_string()],
        "{said:?}"
    );
    assert_eq!(summary.detections_sent, 0);
}

#[test]
fn not_a_reflex_without_home_assistant_ends_offline() {
    // Unsure words: not a reflex; with no Home Assistant the conversation ends.
    let (ui, _, summary) = reflex_run("che ore sono", 0.5);
    assert!(
        !ui.iter()
            .any(|c| matches!(c, UiCommand::Answer(a) if a.starts_with("Sono le")))
    );
    assert_eq!(summary.detections_sent, 0);
    assert_eq!(
        summary.conversations.last().map(|r| r.outcome.as_str()),
        Some("no_home_assistant")
    );
}

#[test]
fn not_a_reflex_goes_to_home_assistant_in_one_burst() {
    // The null microphone is silent: the detector gives up after 5 s ("nobody spoke"), the fake
    // helper says "[unk]": not a reflex, so Home Assistant gets the pipeline, the 5 s held back
    // in one burst, and audio-stop.
    let steps = vec![
        Step::Connect,
        Step::RunSatellite,
        Step::Sleep { ms: 300 },
        Step::WaitDetection { timeout_ms: 9000 },
        Step::CollectAudio {
            min_ms: 4500,
            max_ms: 9000,
        },
        Step::SendTranscript {
            text: "che tempo fa".into(),
        },
        Step::Sleep { ms: 300 },
        Step::Disconnect,
    ];
    let presses = [Press {
        on: When::View(Phase::Home),
        wait: Duration::from_millis(200),
        event: talk,
    }];
    let r = run_with(Scenario { ping: false, steps }, &presses, Some("[unk]"));
    assert!(r.record.failures.is_empty(), "{:?}", r.record.failures);
    assert_eq!(r.summary.detections_sent, 1);
    assert!(
        r.record.audio_seconds >= 4.5,
        "{} s",
        r.record.audio_seconds
    );
    assert!(
        r.record.received.iter().any(|(_, t, _)| t == "audio-stop"),
        "{:?}",
        r.record.received.iter().map(|x| &x.1).collect::<Vec<_>>()
    );
    assert!(r.views.contains(&Phase::Thinking), "{:?}", r.views);
}

#[test]
fn good_night_turns_the_screen_off_and_does_not_disturb_until_the_morning() {
    let (ui, _, summary) = reflex_run("buonanotte", 1.0);
    let dnd = ui.iter().find_map(|c| match c {
        UiCommand::DoNotDisturb(u) => Some(*u),
        _ => None,
    });
    let until = dnd.flatten().expect("do not disturb on") as f64;
    let now = home_companion::timers::now_unix();
    assert!(until > now && until <= now + 86_400.0, "{until}");
    assert_eq!(home_companion::alarms::Now::at(until as i64).hour, 7);
    // The screen off comes last, after the view went back home.
    let off = ui
        .iter()
        .rposition(|c| *c == UiCommand::ScreenOff)
        .expect("screen off");
    let home = ui
        .iter()
        .rposition(|c| matches!(c, UiCommand::View(_)))
        .unwrap();
    assert!(off > home, "{ui:?}");
    assert!(
        !ui.iter()
            .any(|c| matches!(c, UiCommand::Answer(a) if !a.is_empty()))
    );
    assert_eq!(summary.detections_sent, 0);
}

#[test]
fn screen_off_by_voice() {
    let (ui, _, _) = reflex_run("spegni lo schermo", 1.0);
    assert!(ui.contains(&UiCommand::ScreenOff), "{ui:?}");
    assert!(!ui.iter().any(|c| matches!(c, UiCommand::DoNotDisturb(_))));
}

#[test]
fn do_not_disturb_for_two_hours_and_timers_still_ring() {
    let (ui, _, summary) = reflex_run_then("non disturbare per due ore", 1.0, |tx| {
        // The answer off the screen first (a timer does not ring over a conversation).
        tx.send(CoreEvent::Ui(UiEvent::Stop)).unwrap();
        tx.send(CoreEvent::Ui(UiEvent::TimerStart(1, None)))
            .unwrap();
        std::thread::sleep(Duration::from_millis(2500));
    });
    let until = ui
        .iter()
        .find_map(|c| match c {
            UiCommand::DoNotDisturb(Some(u)) => Some(*u as f64),
            _ => None,
        })
        .expect("do not disturb on");
    let now = home_companion::timers::now_unix();
    assert!((until - (now + 7200.0)).abs() < 10.0, "{until} vs {now}");
    assert!(
        ui.iter()
            .any(|c| matches!(c, UiCommand::Answer(a) if a.starts_with("Non disturbo fino alle"))),
        "{ui:?}"
    );
    assert_eq!(
        summary.rung.len(),
        1,
        "a timer rings even with do not disturb"
    );
}

#[test]
fn do_not_disturb_off() {
    let (ui, _, _) = reflex_run("disattiva non disturbare", 1.0);
    assert!(ui.contains(&UiCommand::DoNotDisturb(None)), "{ui:?}");
    assert!(ui.contains(&UiCommand::Answer("Non disturbare disattivato.".into())));
}

#[test]
fn a_named_timer_by_voice() {
    let (ui, _, _) = reflex_run("timer pasta dieci minuti", 1.0);
    let rows = ui
        .iter()
        .find_map(|c| match c {
            UiCommand::Timers(rows) if !rows.is_empty() => Some(rows.clone()),
            _ => None,
        })
        .expect("a timer shown");
    assert_eq!(rows[0].name, "Pasta");
    assert!(
        ui.contains(&UiCommand::Answer("Timer «Pasta» di 10:00 avviato.".into())),
        "{ui:?}"
    );
}

#[test]
fn nothing_to_repeat_and_no_timers_to_list() {
    let (ui, _, _) = reflex_run("ripeti", 1.0);
    assert!(
        ui.contains(&UiCommand::Answer("Non ho niente da ripetere.".into())),
        "{ui:?}"
    );
    let (ui, _, _) = reflex_run("che timer ho", 1.0);
    assert!(
        ui.contains(&UiCommand::Answer("Non c'è nessun timer.".into())),
        "{ui:?}"
    );
    let (ui, _, _) = reflex_run("quanto manca alla pasta", 1.0);
    assert!(
        ui.contains(&UiCommand::Answer("Non c'è un timer «Pasta».".into())),
        "{ui:?}"
    );
}

#[test]
fn repeat_plays_the_last_answer_again() {
    // An announcement, then Talk and "ripeti": the same words come back on the screen and the
    // audio plays again (a second Speaking), with nothing sent to Home Assistant.
    let steps = vec![
        Step::Connect,
        Step::RunSatellite,
        Step::Sleep { ms: 300 },
        Step::Announce {
            path: fake_ha::announce_wav(),
        },
        Step::Sleep { ms: 9000 },
        Step::Disconnect,
    ];
    let presses = [
        Press {
            on: When::View(Phase::Speaking),
            wait: Duration::ZERO,
            event: tap,
        },
        Press {
            on: When::View(Phase::Home),
            wait: Duration::from_millis(200),
            event: talk,
        },
    ];
    let r = run_with(Scenario { ping: false, steps }, &presses, Some("ripeti"));
    assert!(r.record.failures.is_empty(), "{:?}", r.record.failures);
    assert_eq!(r.summary.detections_sent, 0);
    let speaking = r.views.iter().filter(|p| **p == Phase::Speaking).count();
    assert!(speaking >= 2, "{:?}", r.views);
    assert_eq!(
        r.outcomes(),
        vec![
            ("announcement".into(), "played".into()),
            ("talk".into(), "reflex".into())
        ]
    );
    // The announcement had no words: the replay shows none (not "nothing to repeat").
    assert_eq!(r.summary.conversations[1].answer, "");
}

/// A wake check's answer: text, phrase known; None: it never comes.
type Check = Option<(&'static str, bool)>;

/// The audio that woke the character, so soft that the check asks for it louder too.
const SOFT: i16 = 7;

/// A reflex helper that answers the wake checks with `answers`, in order; those of the louder
/// audio with `louder`, then with nothing heard.
struct CheckingReflex {
    tx: Mutex<Sender<CoreEvent>>,
    sent: Arc<Mutex<Vec<reflex::proto::Request>>>,
    answers: Mutex<std::collections::VecDeque<Check>>,
    louder: Mutex<std::collections::VecDeque<Check>>,
    meanwhile: Option<Meanwhile>,
}

/// What reaches the core while its wake check of this number (from 0) runs, before the answer.
type Meanwhile = (usize, fn() -> CoreEvent);

fn checks(sent: &[reflex::proto::Request]) -> usize {
    let verify = |r: &&_| matches!(r, reflex::proto::Request::Verify { .. });
    sent.iter().filter(verify).count()
}

impl home_companion::reflex::ReflexLink for CheckingReflex {
    fn ready(&self) -> bool {
        true
    }
    fn send(&self, r: reflex::proto::Request) -> bool {
        let before = checks(&self.sent.lock().unwrap());
        if let Some((n, event)) = self.meanwhile
            && matches!(r, reflex::proto::Request::Verify { .. })
            && before == n
        {
            let _ = self.tx.lock().unwrap().send(event());
        }
        if let reflex::proto::Request::Verify { id, samples, .. } = &r
            && let Some((text, known)) = if samples[0] == SOFT {
                self.answers.lock().unwrap().pop_front().flatten()
            } else {
                let louder = self.louder.lock().unwrap().pop_front();
                louder.unwrap_or(Some(("", true)))
            }
        {
            let _ = self.tx.lock().unwrap().send(CoreEvent::Reflex(
                home_companion::reflex::ReflexEvent::Verify {
                    id: *id,
                    text: text.into(),
                    known,
                    ms: 40.0,
                },
            ));
        }
        self.sent.lock().unwrap().push(r);
        true
    }
    fn set_language(&self, _: &str) {}
}

struct CheckRun {
    ui: Vec<UiCommand>,
    sent: Vec<reflex::proto::Request>,
    mic: MicMode,
}

/// A wake word detection (with the wake check on, 200 ms at most) and 10 frames after it, the
/// helper answering the check with `answer`.
fn wake_check_run(answer: Check) -> CheckRun {
    wake_check_runs(&[answer], &[], Duration::from_secs(8))
}

/// The same for a detection every half a second, each with its answer, and `louder` for the louder
/// audio of those without the name; `retry`: how soon after a dropped one the next stands.
fn wake_check_runs(answers: &[Check], louder: &[Check], retry: Duration) -> CheckRun {
    wake_check_with(answers, louder, retry, None, None)
}

/// The same with an event during a check, and the microphone's recordings in a directory.
fn wake_check_with(
    answers: &[Check],
    louder: &[Check],
    retry: Duration,
    meanwhile: Option<Meanwhile>,
    recordings: Option<&std::path::Path>,
) -> CheckRun {
    wake_check_near(answers, louder, retry, meanwhile, recordings, None)
}

/// The same with another device that hears the wake word.
fn wake_check_near(
    answers: &[Check],
    louder: &[Check],
    retry: Duration,
    meanwhile: Option<Meanwhile>,
    recordings: Option<&std::path::Path>,
    other: Option<OtherDevice>,
) -> CheckRun {
    let (core_tx, core_rx) = mpsc::channel::<CoreEvent>();
    let (ui_tx, ui_rx) = mpsc::channel();
    let tx = core_tx.clone();
    let acfg = audio::AudioConfig {
        backend: audio::Backend::Null,
        realtime: false,
        recorder: recordings.map(|dir| audio::RecorderConfig {
            dir: dir.join("utterances"),
            keep: 10,
            pre_roll_ms: 100,
            wake_context_ms: 1000,
        }),
        ..Default::default()
    };
    let audio = audio::Audio::start(
        &acfg,
        Box::new(move |e| {
            let _ = tx.send(CoreEvent::Audio(e));
        }),
    )
    .unwrap();
    let server = wyoming::Server::start(
        wyoming::ServerConfig {
            bind: "127.0.0.1:0".parse().unwrap(),
            ..Default::default()
        },
        Box::new(|_| {}),
    )
    .unwrap();
    let sent = Arc::new(Mutex::new(Vec::new()));
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let reflexes = home_companion::reflex::Reflexes::new(
        Box::new(CheckingReflex {
            tx: Mutex::new(core_tx.clone()),
            sent: sent.clone(),
            answers: Mutex::new(answers.iter().copied().collect()),
            louder: Mutex::new(louder.iter().copied().collect()),
            meanwhile,
        }),
        &home_companion::config::ReflexesCfg::default(),
        repo.join("characters/alfred/grammar"),
        "it",
    );
    let mic = Arc::new(MicControl::default());
    let deps = Deps {
        presence: Default::default(),
        sender: server.sender(),
        player: audio.player(),
        recorder: audio.recorder(),
        ui: ui_tx,
        mic: mic.clone(),
        audio: Some(audio),
        server: Some(server),
        timers: Timers::in_memory(),
        alarms: home_companion::alarms::Alarms::in_memory(),
        settings: None,
        volume: None,
        wake_stats: Arc::new(Mutex::new(None)),
        stop_flag: None,
        reflexes: Some(reflexes),
        music: None,
        sendspin: None,
        sendspin_start: None,
        radio: None,
        sounds: None,
        voice: None,
        brain: None,
        intercom: None,
        nearest: other.map(|says| Box::new(FakeDevice::new(&core_tx, says)) as _),
    };
    let cfg = CoreConfig {
        wake_check: Some(home_companion::core::WakeCheckCfg {
            phrase: "okay alfred".into(),
            timeout: Duration::from_millis(200),
            retry,
        }),
        ..in_italian()
    };
    let core = std::thread::spawn(move || Core::new(cfg, deps).run(core_rx));
    for _ in answers {
        // As the wake thread does: streaming from the detection on.
        mic.set(MicMode::Stream);
        core_tx
            .send(CoreEvent::WakeWord(
                wakeword::Detection {
                    name: "okay_alfred".into(),
                    probability: 0.98,
                    at_samples: 32_000,
                    at: Duration::from_secs(2),
                },
                vec![SOFT; 32_000],
                Some(-60.0),
            ))
            .unwrap();
        for i in 0..10u64 {
            core_tx.send(frame(i, 0.05)).unwrap();
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let mode = mic.mode();
    core_tx.send(CoreEvent::Quit).unwrap();
    core.join().unwrap();
    let ui = ui_rx.try_iter().collect();
    let sent = sent.lock().unwrap().clone();
    CheckRun {
        ui,
        sent,
        mic: mode,
    }
}

fn verify_asked(r: &CheckRun) -> bool {
    r.sent.iter().any(|q| {
        matches!(q, reflex::proto::Request::Verify { phrase, samples, .. }
            if phrase == "okay alfred" && samples.len() == 32_000)
    })
}

fn listened(r: &CheckRun) -> bool {
    r.ui.contains(&UiCommand::View(Phase::Listening))
}

/// The frames heard while the check ran, then given to the conversation.
fn audio_fed(r: &CheckRun) -> usize {
    r.sent
        .iter()
        .filter(|q| matches!(q, reflex::proto::Request::Audio(_)))
        .count()
}

#[test]
fn a_wake_with_the_name_heard_starts_a_conversation_with_the_frames_meanwhile() {
    let r = wake_check_run(Some(("okay alfred", true)));
    assert!(verify_asked(&r));
    assert!(listened(&r), "{:?}", r.ui);
    assert!(
        r.sent
            .iter()
            .any(|q| matches!(q, reflex::proto::Request::Start(_)))
    );
    assert_eq!(
        audio_fed(&r),
        10,
        "every frame after the detection reaches the reflexes"
    );
}

#[test]
fn a_wake_without_the_name_is_dropped_in_silence() {
    let r = wake_check_run(Some(("[unk]", true)));
    assert!(verify_asked(&r));
    assert!(!listened(&r), "{:?}", r.ui);
    assert!(
        !r.sent
            .iter()
            .any(|q| matches!(q, reflex::proto::Request::Start(_)))
    );
    assert_eq!(r.mic, MicMode::Wake, "back to the detector");
}

#[test]
fn a_wake_stands_when_the_check_does_not_answer_or_cannot_check() {
    for answer in [None, Some(("", false))] {
        let r = wake_check_run(answer);
        assert!(verify_asked(&r));
        assert!(listened(&r), "{answer:?}: {:?}", r.ui);
        assert_eq!(audio_fed(&r), 10, "{answer:?}");
    }
}

/// Who is not heard says the name again at once: a second detection soon after a dropped one
/// stands, though the check hears no name in it either.
#[test]
fn a_wake_soon_after_a_dropped_one_stands() {
    let soon = Duration::from_secs(8);
    for second in ["", "okay"] {
        let r = wake_check_runs(&[Some(("", true)), Some((second, true))], &[], soon);
        assert!(listened(&r), "{second:?}: {:?}", r.ui);
        assert_eq!(audio_fed(&r), 10, "{second:?}: the second one's frames");
    }
    // Later, it is a detection as any other.
    let r = wake_check_runs(&[Some(("", true)); 2], &[], Duration::from_millis(300));
    assert!(!listened(&r), "{:?}", r.ui);
    assert_eq!(r.mic, MicMode::Wake);
    // Other words heard, in either: somebody is talking, not calling.
    for (first, second) in [("[unk]", ""), ("", "[unk]"), ("", "okay [unk]")] {
        // Also when only the louder audio has them.
        let words = [Some((first, true)), Some((second, true))];
        let none = [Some(("", true)); 2];
        for (heard, louder) in [(words, none), (none, words)] {
            let r = wake_check_runs(&heard, &louder, soon);
            assert!(!listened(&r), "{first:?}, {second:?}: {:?}", r.ui);
        }
    }
}

/// Said softly, the name may be heard only in the louder audio: there the whole phrase is wanted.
#[test]
fn a_wake_without_the_name_is_checked_again_louder() {
    let soon = Duration::from_secs(8);
    let run = |first, louder: Check| wake_check_runs(&[Some((first, true))], &[louder], soon);
    let asked = |r: &CheckRun| checks(&r.sent);
    for first in ["", "okay", "[unk]"] {
        let r = run(first, Some(("okay alfred", true)));
        assert!(listened(&r), "{first:?}: {:?}", r.ui);
        assert_eq!((asked(&r), audio_fed(&r)), (2, 10), "{first:?}");
    }
    // The name alone, other words, or no answer: the first check's no stands.
    for louder in [
        Some(("alfred", true)),
        Some(("okay alfred [unk]", true)),
        Some(("", true)),
        None,
    ] {
        let r = run("", louder);
        assert!(!listened(&r), "{louder:?}: {:?}", r.ui);
        assert_eq!((asked(&r), r.mic), (2, MicMode::Wake), "{louder:?}");
    }
    // Heard at once: one check.
    let r = run("alfred", None);
    assert!(listened(&r));
    assert_eq!(asked(&r), 1);
}

/// The microphone switched off, or Stop pressed, while a detection is being checked: whatever the
/// check then hears, or if it never answers, no conversation starts and nothing listens.
#[test]
fn a_wake_check_ends_with_the_microphone_off_or_a_stop() {
    let switch = || CoreEvent::MicSwitch {
        on: false,
        initial: false,
    };
    let stop = || CoreEvent::Ui(UiEvent::Stop);
    let events: [fn() -> CoreEvent; 3] = [mic_tile, switch, stop];
    let after = [
        ("tile", MicMode::Off),
        ("switch", MicMode::Off),
        ("stop", MicMode::Wake),
    ];
    let heard = Some(("okay alfred", true));
    let mut wrong = Vec::new();
    for (event, (name, mic)) in events.into_iter().zip(after) {
        for (check, first, louder) in [
            (0, heard, None),
            (0, None, None),
            (1, Some(("", true)), heard),
        ] {
            let meanwhile = Some((check, event));
            let soon = Duration::from_secs(8);
            let r = wake_check_with(&[first], &[louder], soon, meanwhile, None);
            let got = (checks(&r.sent), listened(&r), audio_fed(&r), r.mic);
            if got != (check + 1, false, 0, mic) {
                wrong.push(format!("{name}, check {check}, {first:?}: {got:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn mic_tile() -> CoreEvent {
    CoreEvent::Ui(UiEvent::ControlTile("mic".into()))
}

/// A detection already on its way when the microphone was switched off is not even checked.
#[test]
fn a_wake_after_the_microphone_went_off_is_nothing() {
    let answers = [Some(("", true)), Some(("okay alfred", true))];
    let soon = Duration::from_secs(8);
    let r = wake_check_with(&answers, &[], soon, Some((0, mic_tile)), None);
    assert!(!listened(&r), "{:?}", r.ui);
    assert_eq!((checks(&r.sent), r.mic), (1, MicMode::Off));
}

/// A dropped detection is kept with what both checks heard, to tune them.
#[test]
fn a_dropped_wake_is_kept_with_what_the_checks_heard() {
    let dir = std::env::temp_dir().join(format!("home-companion-dropped-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let soon = Duration::from_secs(8);
    let louder = [Some(("okay [unk]", true))];
    let r = wake_check_with(&[Some(("okay", true))], &louder, soon, None, Some(&dir));
    assert!(!listened(&r), "{:?}", r.ui);
    let kept: Vec<_> = std::fs::read_dir(dir.join("false-wakes"))
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    let text = std::fs::read_to_string(&kept[0]).unwrap();
    let info: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(info["check_heard"], "okay");
    assert_eq!(info["louder"], "okay [unk]");
    assert_eq!(info["wake_score"]["room_dbfs"], -60.0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// One that another device answers is no false wake; its audio stays among the recordings.
#[test]
fn a_wake_answered_elsewhere_is_no_false_wake() {
    let dir = std::env::temp_dir().join(format!("home-companion-near-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let soon = Duration::from_secs(8);
    let yes = [Some(("okay alfred", true))];
    let better: OtherDevice = |m| match m.kind {
        NearKind::Claim => vec![
            (0, other(m, NearKind::Claim, 200, 0)),
            (300, other(m, NearKind::Won, 200, 300)),
        ],
        _ => Vec::new(),
    };
    let r = wake_check_near(&yes, &[], soon, None, Some(&dir), Some(better));
    assert!(!listened(&r), "{:?}", r.ui);
    assert_eq!(audio_fed(&r), 0);
    assert_eq!(r.mic, MicMode::Wake, "back to the detector");
    assert!(!dir.join("false-wakes").exists());
    let names: Vec<String> = std::fs::read_dir(dir.join("utterances"))
        .unwrap()
        .map(|f| f.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    let json = names.iter().find(|n| n.ends_with("-elsewhere.json"));
    let text = std::fs::read_to_string(dir.join("utterances").join(json.unwrap())).unwrap();
    let info: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(info["wake_score"]["room_dbfs"], -60.0, "{info}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// One that stands leaves its score next to the recording of the request.
#[test]
fn a_kept_wake_leaves_its_score_next_to_the_recording() {
    let dir = std::env::temp_dir().join(format!("home-companion-score-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let soon = Duration::from_secs(8);
    let r = wake_check_with(&[Some(("okay alfred", true))], &[], soon, None, Some(&dir));
    assert!(listened(&r), "{:?}", r.ui);
    let mut found = Vec::new();
    let mut dirs = vec![dir.clone()];
    while let Some(d) = dirs.pop() {
        for p in std::fs::read_dir(d).unwrap().map(|f| f.unwrap().path()) {
            if p.is_dir() {
                dirs.push(p);
            } else if p.extension().is_some_and(|e| e == "json") {
                found.push(p);
            }
        }
    }
    assert_eq!(found.len(), 1, "{found:?}");
    let text = std::fs::read_to_string(&found[0]).unwrap();
    let info: serde_json::Value = serde_json::from_str(&text).unwrap();
    // The same sample all along is no sound at all.
    assert_eq!(info["wake_score"]["db"], 0.0, "{info}");
    assert_eq!(info["wake_score"]["room_dbfs"], -60.0, "{info}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The radio on the music road: a station plays (a fake curl serving an Ogg tone), the music
/// page's toggle pauses and resumes it, and AirPlay starting turns it off (one music at a time);
/// no curl is left behind.
#[test]
fn the_radio_is_the_music_until_airplay_starts() {
    use home_companion::airplay::{MusicEvent, MusicSource, NowPlaying};
    use home_companion::radio::{self, Command};
    use std::os::unix::fs::PermissionsExt;
    let dir =
        std::env::temp_dir().join(format!("home-companion-radio-core-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let tone = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/radio/tone.ogg");
    let curl = dir.join("curl");
    std::fs::write(
        &curl,
        format!(
            "#!/bin/sh\necho $$ >> '{}/pids'\nprintf 'HTTP/1.1 200 OK\\r\\nContent-Type: audio/ogg\\r\\nicy-name: Example FM\\r\\n\\r\\n'\ncat '{}' '{}' '{}'\nexec sleep 30\n",
            dir.display(),
            tone.display(),
            tone.display(),
            tone.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o755)).unwrap();
    let curl = curl.to_str().unwrap().to_string();

    let (core_tx, core_rx) = mpsc::channel::<CoreEvent>();
    let (ui_tx, ui_rx) = mpsc::channel();
    let acfg = audio::AudioConfig {
        backend: audio::Backend::Null,
        realtime: false,
        ..Default::default()
    };
    let audio = audio::Audio::start(&acfg, Box::new(|_| {})).unwrap();
    let server = wyoming::Server::start(
        wyoming::ServerConfig {
            bind: "127.0.0.1:0".parse().unwrap(),
            ..Default::default()
        },
        Box::new(|_| {}),
    )
    .unwrap();
    let settings = home_companion::settings::Settings::in_dir(&dir);
    let tx = core_tx.clone();
    let r = radio::Radio::with_parts(
        &radio::RadioCfg::default(),
        audio.player(),
        Some(settings.clone()),
        radio::player::Opts {
            program: curl.clone(),
            ..Default::default()
        },
        home_companion::feeds::http::Curl::with_program(&curl),
        move |e| {
            let _ = tx.send(CoreEvent::Radio(e));
        },
    );
    let mic = Arc::new(MicControl::default());
    let deps = Deps {
        presence: Default::default(),
        sender: server.sender(),
        player: audio.player(),
        recorder: None,
        ui: ui_tx,
        mic: mic.clone(),
        audio: Some(audio),
        server: Some(server),
        timers: Timers::in_memory(),
        alarms: home_companion::alarms::Alarms::in_memory(),
        settings: Some(settings.clone()),
        volume: None,
        wake_stats: Arc::new(Mutex::new(None)),
        stop_flag: None,
        reflexes: None,
        music: None,
        sendspin: None,
        sendspin_start: None,
        radio: Some(r),
        sounds: None,
        voice: None,
        brain: None,
        intercom: None,
        nearest: None,
    };
    let core = std::thread::spawn(move || Core::new(CoreConfig::default(), deps).run(core_rx));
    // The music the screen is told about, until `want` (10 s at most).
    let wait_music = |want: &dyn Fn(&NowPlaying) -> bool| -> Option<NowPlaying> {
        let t0 = std::time::Instant::now();
        while t0.elapsed() < Duration::from_secs(10) {
            if let Ok(UiCommand::Music(Some(n))) = ui_rx.recv_timeout(Duration::from_millis(100))
                && want(&n)
            {
                return Some(n);
            }
        }
        None
    };
    core_tx
        .send(CoreEvent::Ui(UiEvent::Radio(Command::PlayUrl(
            "http://radio.example/live".into(),
        ))))
        .unwrap();
    // The wake word thread is told: what the microphones hear then is not the room.
    let sounding = |want: bool| {
        let t0 = std::time::Instant::now();
        while mic.sounding() != want && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        mic.sounding() == want
    };
    let n = wait_music(&|n| n.kind == MusicSource::Radio && n.source == "Example FM")
        .expect("the radio on the music page, named by the station");
    assert!(n.playing);
    assert!(sounding(true));
    // The last one heard, once it is heard: "playing" is told from the connection on.
    let t0 = std::time::Instant::now();
    while settings.radio_last().is_none() && t0.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        settings.radio_last().unwrap().url,
        "http://radio.example/live"
    );
    core_tx.send(CoreEvent::Ui(UiEvent::MusicToggle)).unwrap();
    wait_music(&|n| n.kind == MusicSource::Radio && !n.playing).expect("paused");
    assert!(sounding(false));
    core_tx.send(CoreEvent::Ui(UiEvent::MusicToggle)).unwrap();
    wait_music(&|n| n.kind == MusicSource::Radio && n.playing).expect("playing again");
    // The stream opened again: a second curl.
    let curls = || {
        std::fs::read_to_string(dir.join("pids"))
            .unwrap_or_default()
            .lines()
            .count()
    };
    let t0 = std::time::Instant::now();
    while curls() < 2 && t0.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(50));
    }
    // A phone starts AirPlay: the radio goes, the page shows the phone.
    core_tx
        .send(CoreEvent::Music(MusicEvent::Now(NowPlaying {
            title: "Song".into(),
            source: "Phone".into(),
            playing: true,
            ..Default::default()
        })))
        .unwrap();
    wait_music(&|n| n.kind == MusicSource::AirPlay && n.source == "Phone").expect("AirPlay shown");
    std::thread::sleep(Duration::from_millis(300));
    core_tx.send(CoreEvent::Quit).unwrap();
    core.join().unwrap();
    let pids = std::fs::read_to_string(dir.join("pids")).unwrap();
    assert_eq!(pids.lines().count(), 2, "the first play and the resume");
    for pid in pids.lines() {
        let stat =
            std::fs::read_to_string(format!("/proc/{}/stat", pid.trim())).unwrap_or_default();
        assert!(
            stat.is_empty() || stat.split_whitespace().nth(2) == Some("Z"),
            "curl {pid} still runs"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The background sounds through the core: up to four on, a fifth refused; the radio's
/// toggle and an AirPlay session leave them alone; Stop at home turns them off; with the sounds
/// disabled every command is refused at once; quitting stops their thread promptly.
#[test]
fn background_sounds_beside_the_music() {
    use home_companion::airplay::{MusicEvent, NowPlaying};
    use home_companion::sounds::{self, Command, Event, Refusal};
    let dir =
        std::env::temp_dir().join(format!("home-companion-sounds-core-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let start = |with_sounds: bool| {
        let (core_tx, core_rx) = mpsc::channel::<CoreEvent>();
        let (ui_tx, ui_rx) = mpsc::channel();
        let acfg = audio::AudioConfig {
            backend: audio::Backend::Null,
            realtime: false,
            ..Default::default()
        };
        let audio = audio::Audio::start(&acfg, Box::new(|_| {})).unwrap();
        let server = wyoming::Server::start(
            wyoming::ServerConfig {
                bind: "127.0.0.1:0".parse().unwrap(),
                ..Default::default()
            },
            Box::new(|_| {}),
        )
        .unwrap();
        let settings = home_companion::settings::Settings::in_dir(&dir);
        let tx = core_tx.clone();
        let s = with_sounds.then(|| {
            sounds::Sounds::start(
                &sounds::SoundsCfg::default(),
                &sounds::catalogue::repo_dir(),
                audio.player(),
                Some(settings.clone()),
                move |e| {
                    let _ = tx.send(CoreEvent::Sounds(e));
                },
            )
        });
        let deps = Deps {
            presence: Default::default(),
            sender: server.sender(),
            player: audio.player(),
            recorder: None,
            ui: ui_tx,
            mic: Arc::new(MicControl::default()),
            audio: Some(audio),
            server: Some(server),
            timers: Timers::in_memory(),
            alarms: home_companion::alarms::Alarms::in_memory(),
            settings: Some(settings),
            volume: None,
            wake_stats: Arc::new(Mutex::new(None)),
            stop_flag: None,
            reflexes: None,
            music: None,
            sendspin: None,
            sendspin_start: None,
            radio: None,
            sounds: s,
            voice: None,
            brain: None,
            intercom: None,
            nearest: None,
        };
        let core = std::thread::spawn(move || Core::new(CoreConfig::default(), deps).run(core_rx));
        (core_tx, ui_rx, core)
    };
    // The sounds' events the screen is told about, until `want` (5 s at most).
    let wait = |rx: &Receiver<UiCommand>, want: &dyn Fn(&Event) -> bool| -> Option<Event> {
        let t0 = std::time::Instant::now();
        while t0.elapsed() < Duration::from_secs(5) {
            if let Ok(UiCommand::Sounds(e)) = rx.recv_timeout(Duration::from_millis(100))
                && want(&e)
            {
                return Some(e);
            }
        }
        None
    };
    let on = |n: usize| move |e: &Event| matches!(e, Event::Status(s) if s.on == n);
    let send =
        |tx: &Sender<CoreEvent>, c: Command| tx.send(CoreEvent::Ui(UiEvent::Sounds(c))).unwrap();

    let (tx, ui, core) = start(true);
    for k in ["rain", "fireplace", "white-noise", "pink-noise"] {
        send(&tx, Command::On(k.into()));
    }
    wait(&ui, &on(4)).expect("four on");
    send(&tx, Command::On("storm".into()));
    wait(&ui, &|e| *e == Event::Refused(Refusal::TooMany)).expect("a fifth refused");
    // Music comes and goes: the sounds stay.
    tx.send(CoreEvent::Music(MusicEvent::Now(NowPlaying {
        title: "Song".into(),
        source: "Phone".into(),
        playing: true,
        ..Default::default()
    })))
    .unwrap();
    tx.send(CoreEvent::Ui(UiEvent::MusicToggle)).unwrap();
    send(
        &tx,
        Command::Level {
            key: "rain".into(),
            level: 30,
        },
    );
    let s = wait(
        &ui,
        &|e| matches!(e, Event::Status(s) if s.sounds[0].level == 30),
    )
    .expect("the level");
    assert!(
        matches!(s, Event::Status(s) if s.on == 4),
        "still four on under the music"
    );
    tx.send(CoreEvent::Music(MusicEvent::Gone)).unwrap();
    // Stop at home with no music sounding: the sounds off.
    std::thread::sleep(Duration::from_millis(200));
    tx.send(CoreEvent::Ui(UiEvent::Stop)).unwrap();
    wait(&ui, &on(0)).expect("Stop at home turns them off");
    send(&tx, Command::On("rain".into()));
    wait(&ui, &on(1)).expect("on again");
    let t0 = std::time::Instant::now();
    tx.send(CoreEvent::Quit).unwrap();
    core.join().unwrap();
    assert!(t0.elapsed() < Duration::from_secs(1), "{:?}", t0.elapsed());

    // Disabled: refused at once, and nothing is saved.
    let (tx, ui, core) = start(false);
    send(&tx, Command::On("rain".into()));
    wait(&ui, &|e| *e == Event::Refused(Refusal::Disabled)).expect("refused when disabled");
    tx.send(CoreEvent::Quit).unwrap();
    core.join().unwrap();
    // The level was saved; what was on was not.
    let s = home_companion::settings::Settings::in_dir(&dir);
    assert_eq!(s.sounds_levels().get("rain"), Some(&30));
    let _ = std::fs::remove_dir_all(&dir);
}
