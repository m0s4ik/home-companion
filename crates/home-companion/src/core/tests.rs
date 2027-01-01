// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::answers::asks_for_answer;
use super::reflexes::{duration_parts, one_letter_away, word_spans};

/// An announcement or a message plays in the Speaking phase, over the music.
#[test]
fn the_music_goes_down_under_a_voice() {
    use super::{Phase, ducks};
    assert!(ducks(Phase::Speaking) && ducks(Phase::Listening) && ducks(Phase::Ringing));
    assert!(!ducks(Phase::Home) && !ducks(Phase::Offline));
}

#[test]
fn the_sounds_reflexes_plan() {
    use crate::sounds::{Command, SoundStatus, Status};
    let status = |on: &[&str]| {
        let keys = ["rain", "fireplace", "waves", "wind", "birds", "train"];
        Status {
            sounds: keys
                .iter()
                .map(|k| SoundStatus {
                    key: k.to_string(),
                    on: on.contains(k),
                    level: 50,
                })
                .collect(),
            on: on.len(),
            timer: None,
            timer_minutes: None,
        }
    };
    let on = |s: &str| Reflex::SoundOn { sound: s.into() };
    let off = |s: &str| Reflex::SoundOff { sound: s.into() };
    let say = |k: &'static str, s: &str| SoundsPlan::Say(k, s.into(), 0);
    assert_eq!(
        sounds_plan(&on("rain"), &status(&[])),
        SoundsPlan::Do(
            Command::On("rain".into()),
            "reflex_sound_on",
            "rain".into(),
            0
        )
    );
    assert_eq!(
        sounds_plan(&on("rain"), &status(&["rain"])),
        say("reflex_sound_already", "rain")
    );
    // A recording not on this device.
    assert_eq!(
        sounds_plan(&on("storm"), &status(&[])),
        say("reflex_sound_missing", "")
    );
    // The fifth: the sounds refuse it, the answer is their refusal's words.
    assert_eq!(
        sounds_plan(
            &on("train"),
            &status(&["rain", "fireplace", "waves", "wind"])
        ),
        SoundsPlan::Do(
            Command::On("train".into()),
            "sounds_too_many",
            "train".into(),
            0
        )
    );
    assert_eq!(
        sounds_plan(&off("rain"), &status(&["rain"])),
        SoundsPlan::Do(
            Command::Off("rain".into()),
            "reflex_sound_off",
            "rain".into(),
            0
        )
    );
    assert_eq!(
        sounds_plan(&off("rain"), &status(&["waves"])),
        say("reflex_sound_not_on", "rain")
    );
    assert_eq!(
        sounds_plan(&Reflex::SoundsOff, &status(&["waves"])),
        SoundsPlan::Do(Command::AllOff, "reflex_sounds_off", String::new(), 0)
    );
    assert_eq!(
        sounds_plan(&Reflex::SoundsOff, &status(&[])),
        say("reflex_sounds_none_on", "")
    );
    assert_eq!(
        sounds_plan(&Reflex::SoundsTimer { minutes: 30 }, &status(&["waves"])),
        SoundsPlan::Do(
            Command::Timer(Some(30)),
            "reflex_sounds_timer",
            String::new(),
            30
        )
    );
    assert_eq!(
        sounds_plan(&Reflex::SoundsTimer { minutes: 30 }, &status(&[])),
        say("reflex_sounds_timer_nothing", "")
    );
    assert_eq!(sound_name_key("summer-night"), "sound_summer_night");
}

/// The voice's sleep timer offers what the screen offers.
#[test]
fn the_voice_s_sleep_timer_is_the_screen_s() {
    assert_eq!(
        reflex::grammar::SLEEP_MINUTES,
        crate::ui::sounds_view::TIMER_CHOICES
    );
}

#[test]
fn the_radio_reflexes_plan() {
    use crate::radio::{Command, Station};
    let st = |n: &str| Station {
        name: n.into(),
        url: format!("https://radio.example/{n}"),
        ..Station::default()
    };
    let (a, b) = (st("Example FM"), st("Jazz Example"));
    let plan = |c: Reflex, on, p: Option<&Station>, t: Option<&Station>| radio_plan(&c, on, p, t);
    let say = |k: &'static str, n: &str| RadioPlan::Say(k, n.into());
    // "Radio" from off, from paused: the target plays.
    assert_eq!(
        plan(Reflex::RadioOn, false, None, Some(&a)),
        RadioPlan::Do(Command::Resume, "reflex_radio_on", "Example FM".into())
    );
    assert_eq!(
        plan(Reflex::RadioOn, true, None, Some(&a)),
        RadioPlan::Do(Command::Resume, "reflex_radio_on", "Example FM".into())
    );
    // Said while it plays: nothing restarts.
    assert_eq!(
        plan(Reflex::RadioOn, true, Some(&a), Some(&a)),
        say("reflex_radio_already", "Example FM")
    );
    // Nothing to play.
    assert_eq!(
        plan(Reflex::RadioOn, false, None, None),
        say("reflex_radio_none", "")
    );
    assert_eq!(
        plan(Reflex::RadioNext, false, None, None),
        say("reflex_radio_none", "")
    );
    // The next favourite; the only one already playing: nothing restarts.
    assert_eq!(
        plan(Reflex::RadioNext, true, Some(&a), Some(&b)),
        RadioPlan::Do(Command::Next, "reflex_radio_on", "Jazz Example".into())
    );
    assert_eq!(
        plan(Reflex::RadioNext, true, Some(&a), Some(&a)),
        say("reflex_radio_already", "Example FM")
    );
    // Off, or not on.
    assert_eq!(
        plan(Reflex::RadioOff, true, None, Some(&a)),
        RadioPlan::Do(Command::Stop, "reflex_radio_off", String::new())
    );
    assert_eq!(
        plan(Reflex::RadioOff, false, None, Some(&a)),
        say("reflex_radio_not_on", "")
    );
    // The news: from their source, over a station too; with none to take them from, where to
    // choose it.
    for playing in [None, Some(&b)] {
        assert_eq!(
            plan(Reflex::News, playing.is_some(), playing, Some(&a)),
            RadioPlan::Do(Command::News, "reflex_news", "Example FM".into())
        );
    }
    assert_eq!(
        plan(Reflex::News, true, Some(&b), None),
        say("reflex_news_none", "")
    );
}

#[test]
fn a_run_may_last_a_window_and_a_whole_turn() {
    // A window of 6 s, speech from its last moment for the 20 s of a turn, an answer after
    // 55 s: 81 s after the run opened, and not forgotten as "too old".
    let cfg = CoreConfig {
        follow_up_window: Duration::from_secs(6),
        listen_timeout: Duration::from_secs(20),
        think_timeout: Duration::from_secs(60),
        ..Default::default()
    };
    assert!(Duration::from_secs(6 + 20 + 55) <= cfg.run_limit());
    assert_eq!(cfg.run_limit(), Duration::from_secs(86));
}

#[test]
fn courtesy_questions_do_not_open_the_microphone() {
    assert!(asks_for_answer("A che ora devo ricordarglielo?"));
    assert!(asks_for_answer("Chiudo la tapparella del salotto?"));
    assert!(!asks_for_answer(
        "Sono le 18:32 di oggi. Ha bisogno di ulteriore aiuto?"
    ));
    assert!(!asks_for_answer(
        "Non posso farlo. Posso assisterLa in altro modo?"
    ));
    assert!(!asks_for_answer("Fatto. C'è altro?"));
    assert!(!asks_for_answer("Done. Anything else I can do?"));
    assert!(!asks_for_answer("Fatto."));
    // Conversation mode: a window after an answer that says something, never in place of a
    // question's own turn, never for a window of no length or with the mode off.
    let six = Some(Duration::from_secs(6));
    assert_eq!(after_answer("Fatto.", None), AfterAnswer::Nothing);
    assert_eq!(after_answer("Fatto.", six), AfterAnswer::Window);
    assert_eq!(
        after_answer("Done. Anything else I can do?", six),
        AfterAnswer::Window
    );
    assert_eq!(
        after_answer("Chiudo la tapparella del salotto?", six),
        AfterAnswer::Question
    );
    assert_eq!(
        after_answer("Chiudo la tapparella del salotto?", None),
        AfterAnswer::Question
    );
    assert_eq!(after_answer("", six), AfterAnswer::Nothing);
    assert_eq!(after_answer(" … ", six), AfterAnswer::Nothing);
    assert_eq!(
        after_answer("Fatto.", Some(Duration::ZERO)),
        AfterAnswer::Nothing
    );
}
use super::*;

/// The first moment (ms of the utterance) [`listen_sound::CueWait`] decides, and what.
fn cue_wait(speech: &[(usize, usize)]) -> (usize, bool) {
    let mut w = listen_sound::CueWait::new();
    for ms in (0..5000).step_by(20) {
        let loud = speech.iter().any(|(a, b)| (*a..*b).contains(&ms));
        let amp = if loud { 3000 } else { 10 };
        let f: Vec<i16> = (0..320)
            .map(|i| if i % 8 < 4 { amp } else { -amp })
            .collect();
        if let Some(play) = w.push(&f) {
            return (ms + 20, play);
        }
    }
    panic!("never decided");
}

#[test]
fn the_listening_sound_waits_for_a_pause() {
    // Nothing, or the end of the name: a second after the detection (0.16 s in).
    for tail in [&[][..], &[(0, 300)], &[(0, 460)]] {
        let (ms, play) = cue_wait(tail);
        assert!(play && (1140..=1180).contains(&ms), "{tail:?}: {ms}");
    }
    // Who goes on, also after a short breath.
    for words in [&[(0, 2000)][..], &[(0, 300), (700, 1500)], &[(1000, 2000)]] {
        assert!(!cue_wait(words).1, "{words:?}");
    }
    // A click is nobody: the pause begins again after it.
    let (ms, play) = cue_wait(&[(0, 300), (800, 860)]);
    assert!(play && (1560..=1580).contains(&ms), "{ms}");
}

#[test]
fn his_voice_before_the_name_is_not_the_users() {
    let frame = |index| audio::CaptureFrame {
        index,
        samples: vec![0; 320].into(),
        level: audio::Level::of(&[0; 320]),
        clean: None,
    };
    // The wake thread's frames from before the detection, then those heard during the check.
    let pre = crate::wake_thread::PRE_ROLL_FRAMES as u64;
    let mut frames: Vec<_> = (0..pre + 20).map(frame).collect();
    wake::from_the_name_on(&mut frames);
    // 0.1 s before the detection: "turn off the light" said straight on is whole.
    assert_eq!(frames[0].index, pre - 5);
    assert_eq!(frames.len(), 25);
    let mut few = vec![frame(0)];
    wake::from_the_name_on(&mut few);
    assert!(few.is_empty());
}

#[test]
fn his_name_in_what_he_says() {
    let says = |text| wake::says_name("okay alfred", text);
    for yes in [
        "Sono Alfred.",
        "Alfredo ha chiamato",
        "ALFRED!",
        "Mi chiamo Alfre",
        "Porta il vino al freddo",
        "Al. Fred.",
        "Si cena al fresco",
        "Ok, alle tre.",
    ] {
        assert!(says(yes), "{yes}");
    }
    for no in [
        "",
        "Sono le dieci.",
        "Fa freddo",
        "Metto un altro timer",
        "Alle tre, ok",
    ] {
        assert!(!says(no), "{no}");
    }
    // No name known: everything may be it.
    assert!(wake::says_name("", "Sono le dieci."));
}

#[test]
fn a_stop_word_like_a_word_being_said_is_the_bodys_voice_near_that_word() {
    let secs = |s: f32| Some(Duration::from_secs_f32(s));
    let text = "Tè un minuto e 45 secondi; Pasta 4 minuti e 32 secondi.";
    // 55 characters in 6.2 s: "Pasta" (28-32) at about 3.4 s.
    let e = echo_at("basta", text, secs(4.0), secs(6.2)).unwrap();
    assert_eq!(e.word, "Pasta");
    assert!((e.at_s - 3.4).abs() < 0.3, "{}", e.at_s);
    assert!(e.ignored && !e.estimated);
    // Heard long before the word: the user's.
    let e = echo_at("basta", text, secs(0.5), secs(6.2)).unwrap();
    assert!(!e.ignored);
    // A long answer: only near the word.
    let long = format!(
        "{} Ne ho abbastanza. {}",
        "parole ".repeat(40),
        "altre ".repeat(40)
    );
    let e = echo_at("basta", &long, secs(1.0), None).unwrap();
    assert_eq!(e.word, "abbastanza");
    assert!(e.estimated && !e.ignored, "{e:?}");
    let at = e.at_s;
    assert!(
        echo_at("basta", &long, secs(at + 1.0), None)
            .unwrap()
            .ignored
    );
    // No start known: ignored as before (the whole phrase).
    assert!(
        echo_at("basta", "Il timer «Pasta» è finito.", None, None)
            .unwrap()
            .ignored
    );
    assert_eq!(
        echo_at("basta", "Il timer «Tè» è finito.", secs(1.0), None),
        None
    );
    assert_eq!(echo_at("stop", "Pasta pronta.", secs(1.0), None), None);
    assert!(
        echo_at("stop_alfred", "Stop.", secs(0.2), None)
            .unwrap()
            .ignored
    );
    assert!(one_letter_away("basta", "basti"));
    assert!(!one_letter_away("basta", "bestia"));
    assert_eq!(word_spans("È «Pasta»!"), vec![(0, "È"), (3, "Pasta")]);
}

#[test]
fn durations_to_say() {
    assert_eq!(duration_parts(300.0), vec![("minute", 5)]);
    assert_eq!(duration_parts(59.2), vec![("minute", 1)]);
    assert_eq!(duration_parts(3605.0), vec![("hour", 1), ("second", 5)]);
    assert_eq!(
        duration_parts(5430.0),
        vec![("hour", 1), ("minute", 30), ("second", 30)]
    );
    assert_eq!(duration_parts(0.0), vec![]);
}

#[test]
fn short_answers_after_a_command_are_not_spoken() {
    assert!(quiet_after_command("Fatto."));
    assert!(quiet_after_command("Ho acceso la luce del soggiorno."));
    assert!(quiet_after_command(" Done. "));
    assert!(!quiet_after_command(""));
    assert!(!quiet_after_command("Vuoi che accenda anche la cucina?"));
    assert!(!quiet_after_command(
        "Ho acceso la luce del soggiorno, ma in cucina non trovo nessuna lampada."
    ));
}

#[test]
fn phases_round_trip() {
    for p in [
        "home",
        "listening",
        "thinking",
        "speaking",
        "error",
        "offline",
        "ringing",
    ] {
        assert_eq!(Phase::parse(p).unwrap().name(), p);
    }
    assert!(Phase::parse("nope").is_none());
}

#[test]
fn wave_shapes() {
    let mut h = VecDeque::new();
    h.push_front(1.0);
    let w = mirror(&h);
    assert_eq!(w.len(), BARS);
    assert_eq!(w[BARS / 2 - 1], 1.0);
    assert_eq!(w[BARS / 2], 1.0);
    assert_eq!(w[0], 0.0);
    assert_eq!(thinking_wave(1.0).len(), BARS);
    assert_eq!(level_to_bar(-60.0), 0.0);
    assert_eq!(level_to_bar(0.0), 1.0);
}

#[test]
fn mic_control() {
    let m = MicControl::default();
    assert_eq!(m.mode(), MicMode::Wake);
    m.set(MicMode::Stream);
    assert_eq!(m.mode(), MicMode::Stream);
    m.request_reset();
    assert!(m.take_reset());
    assert!(!m.take_reset());
    assert_eq!(m.take_wake_sensitivity(), None);
    for s in [
        WakeSensitivity::Less,
        WakeSensitivity::Normal,
        WakeSensitivity::More,
    ] {
        m.set_wake_sensitivity(s);
        assert_eq!(m.take_wake_sensitivity(), Some(s));
        assert_eq!(m.take_wake_sensitivity(), None, "taken once");
    }
}

#[test]
fn do_not_disturb_until() {
    let day = 86_400 * 1000; // a midnight (local time of day is given apart)
    // 22:30: until 07:00 tomorrow; 03:00: until 07:00 today; 10:00: an hour.
    assert_eq!(
        next_morning(day + 22 * 3600 + 1800, 22 * 3600 + 1800),
        (day + 86_400 + 7 * 3600) as u64
    );
    assert_eq!(
        next_morning(day + 3 * 3600, 3 * 3600),
        (day + 7 * 3600) as u64
    );
    assert_eq!(
        next_morning(day + 7 * 3600, 7 * 3600),
        (day + 86_400 + 7 * 3600) as u64
    );
    assert_eq!(
        dnd_default_until(day + 22 * 3600, 22 * 3600),
        (day + 86_400 + 7 * 3600) as u64
    );
    assert_eq!(
        dnd_default_until(day + 2 * 3600, 2 * 3600),
        (day + 7 * 3600) as u64
    );
    assert_eq!(
        dnd_default_until(day + 10 * 3600, 10 * 3600),
        (day + 11 * 3600) as u64
    );
    assert_eq!(
        dnd_default_until(day + 20 * 3600, 20 * 3600),
        (day + 21 * 3600) as u64
    );
    assert_eq!(
        dnd_default_until(day + 21 * 3600, 21 * 3600),
        (day + 86_400 + 7 * 3600) as u64
    );
}

#[test]
fn final_ticks_only_on_a_quiet_home() {
    assert!(final_tick_allowed(Phase::Home, false, false, false));
    assert!(final_tick_allowed(Phase::Offline, false, false, false));
    assert!(
        !final_tick_allowed(Phase::Home, false, true, false),
        "do not disturb"
    );
    assert!(
        !final_tick_allowed(Phase::Home, false, false, true),
        "night"
    );
    assert!(
        !final_tick_allowed(Phase::Home, true, false, false),
        "speaker busy"
    );
    for p in [
        Phase::Listening,
        Phase::Thinking,
        Phase::Speaking,
        Phase::Ringing,
    ] {
        assert!(!final_tick_allowed(p, false, false, false), "{p:?}");
    }
}

#[test]
fn stop_after_the_wake_word_is_a_false_alarm() {
    use crate::conversation::Trigger;
    assert!(stop_is_a_false_wake(Phase::Listening, Some(Trigger::Wake)));
    assert!(!stop_is_a_false_wake(Phase::Listening, Some(Trigger::Talk)));
    assert!(!stop_is_a_false_wake(
        Phase::Listening,
        Some(Trigger::FollowUp)
    ));
    assert!(!stop_is_a_false_wake(Phase::Thinking, Some(Trigger::Wake)));
    assert!(!stop_is_a_false_wake(Phase::Speaking, Some(Trigger::Wake)));
    assert!(!stop_is_a_false_wake(Phase::Listening, None));
}
