// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! "Good morning" after an alarm that somebody stopped, and asked by voice.

mod common;

use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use common::*;
use home_companion::alarm_asks::Ask;
use home_companion::alarms::{Alarms, EVERY_DAY, Manner};
use home_companion::brain_link::BrainPort;
use home_companion::clock::Clock;
use home_companion::core::{CoreEvent, Phase, UiCommand, UiEvent};
use serde_json::Value;
use wyoming::fake_ha::{Scenario, Step};

const DAY: &str = "Sole, fino a 24 gradi.";

/// A brain that has the day's words after so many ms (None: no brain on the device).
struct Words(Arc<Mutex<Sender<CoreEvent>>>, Option<u64>);

impl BrainPort for Words {
    fn send(&self, req: Value) {
        if req["cmd"] != "briefing.now" {
            return;
        }
        let (id, tx, ms) = (req["id"].as_i64().unwrap(), self.0.clone(), self.1.unwrap());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(ms));
            let e = CoreEvent::Ask(id, Ask::Briefing(DAY.into()));
            let _ = tx.lock().unwrap().send(e);
        });
    }
    fn there(&self) -> bool {
        self.1.is_some()
    }
}

struct Files(PathBuf);

impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An alarm at `hour`, rung a second after the start of a run of `ms`; good morning chosen or not;
/// the brain's words take so long.
fn setup(name: &str, hour: u8, on: bool, words: Option<u64>, ms: u64) -> (Setup, Files) {
    let dir = std::env::temp_dir().join(format!("hc-morning-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    home_companion::settings::Settings::in_dir(&dir).save_alarms(manner(on));
    let mut a = Alarms::load(&dir.join("alarms.json"));
    a.add(hour, 0, EVERY_DAY);
    let at = a.next_ring(1_800_000_000).unwrap();
    a.due(at - 3600, 300);
    let quiet = Scenario {
        ping: false,
        steps: vec![
            Step::Connect,
            Step::RunSatellite,
            Step::Sleep { ms },
            Step::Disconnect,
        ],
    };
    let mut s = Setup::new(quiet, vec![]);
    s.alarms = Some(dir.join("alarms.json"));
    s.state_dir = Some(dir.clone());
    let since = OnceLock::new();
    s.clock = Some(Clock::new(
        move || (at - 1) as f64 + since.get_or_init(Instant::now).elapsed().as_secs_f64(),
        || true,
    ));
    s.voice = true;
    s.speech = Some(Duration::from_millis(700));
    s.brain = Some(Box::new(move |tx| {
        Box::new(Words(Arc::new(Mutex::new(tx)), words))
    }));
    (s, Files(dir))
}

fn manner(morning: bool) -> Manner {
    Manner {
        rising: false,
        morning,
        ..Default::default()
    }
}

const RINGS: When = When::View(Phase::Ringing);

/// Its cards, and whether they were said.
fn cards(r: &Run) -> Vec<(String, bool)> {
    (r.ui.iter())
        .filter_map(|c| match c {
            UiCommand::Morning { text, said } => Some((text.clone(), *said)),
            _ => None,
        })
        .collect()
}

fn hello(r: &Run) -> usize {
    let hello = |s: &&String| s.starts_with("Buongiorno.");
    r.said.iter().filter(hello).count()
}

/// The body greets with the time, the brain's words follow in the same voice; asked for before the
/// alarm rings, and the brain hears that they were given.
#[test]
fn said_after_an_alarm_stopped_by_touch() {
    let (mut s, _f) = setup("said", 7, true, Some(100), 5500);
    s.presses = vec![press(RINGS, 300, stop)];
    let r = run_setup(s);
    assert_eq!(cards(&r), [(DAY.to_string(), true)]);
    let words = format!("Buongiorno. Sono le 7:00. {DAY}");
    assert_eq!(r.answers(), [words]);
    let asked = r.port("briefing.now");
    assert_eq!(asked.len(), 1);
    assert_eq!(r.port("briefing.done").len(), 1);
    assert!(r.port("turn.end").is_empty());
    let ends = &r.views[r.views.len() - 3..];
    assert_eq!(
        (ends[0], r.outcomes()),
        (Phase::Speaking, vec![("morning".into(), "reflex".into())]),
        "{:?}",
        r.views
    );
    // Home Assistant's bus knows of conversations only.
    let told = |c: &UiCommand| matches!(c, UiCommand::Conversation { .. });
    assert!(!r.ui.iter().any(told));
}

/// Two alarms the same morning: one good morning, and its words asked for once, also after a restart
/// in between. A voice that asks has it all the same.
#[test]
fn once_a_day() {
    let (mut s, f) = setup("once", 7, true, Some(100), 10_000);
    let timers = f.0.join("timers.json");
    let at = Alarms::load(&f.0.join("alarms.json"))
        .next_ring(1_800_000_000)
        .unwrap() as f64;
    let second = |after: f64| {
        let mut t = home_companion::timers::Timers::load(&timers, 600, at).0;
        t.snooze_alarm("07:05".into(), 1, at + after);
    };
    second(5.0);
    s.timers = Some(timers.clone());
    s.presses = vec![press(RINGS, 300, stop), press(RINGS, 300, stop)];
    let r = run_setup(s);
    let rings = r.views.iter().filter(|v| **v == Phase::Ringing).count();
    assert_eq!((rings, cards(&r).len()), (2, 1), "{:?}", r.views);
    assert_eq!(r.port("briefing.now").len(), 1);

    let again = |says: Option<&'static str>| {
        second(1.0);
        let (mut s, _other) = setup("once-again", 7, true, Some(100), 6500);
        s.alarms = None;
        s.timers = Some(timers.clone());
        s.state_dir = Some(f.0.clone());
        let Some(says) = says else {
            s.presses = vec![press(RINGS, 300, stop)];
            return run_setup(s);
        };
        s.wakes.push((RINGS, 300));
        s.checked = true;
        run_setup(s.utts(vec![Utt::says(says)]))
    };
    let r = again(None);
    assert!(r.views.contains(&Phase::Ringing) && cards(&r).is_empty());
    assert!(r.port("briefing.now").is_empty());
    assert_eq!(cards(&again(Some("buongiorno"))).len(), 1);
}

/// Words later than six seconds, or no voice: only the card.
#[test]
fn a_card_when_it_cannot_be_said_in_time() {
    let (mut late, _f) = setup("late", 7, true, Some(9000), 11_000);
    late.presses = vec![press(RINGS, 300, stop)];
    let (mut mute, _g) = setup("mute", 7, true, Some(100), 3500);
    mute.presses = vec![press(RINGS, 300, stop)];
    mute.voice = false;
    // The voice is there but its sound never comes.
    let (mut slow, _h) = setup("slow", 7, true, Some(100), 9500);
    slow.presses = vec![press(RINGS, 300, stop)];
    slow.speech = None;
    std::thread::scope(|scope| {
        for (name, s) in [("late", late), ("mute", mute), ("slow", slow)] {
            scope.spawn(move || {
                let r = run_setup(s);
                assert_eq!(cards(&r), [(DAY.to_string(), false)], "{name}");
                assert!(!r.views.contains(&Phase::Speaking), "{name}");
                assert_eq!(r.port("briefing.done").len(), 1, "{name}");
            });
        }
    });
}

/// Not chosen, not a morning's, snoozed, stopped by nobody, taken away before it rings.
#[test]
fn no_good_morning() {
    let stops = || vec![press(RINGS, 300, stop)];
    let (mut off, _a) = setup("off", 7, false, Some(100), 4000);
    off.presses = stops();
    let (mut noon, _b) = setup("noon", 12, true, Some(100), 4000);
    noon.presses = stops();
    let (mut snoozed, _c) = setup("snoozed", 7, true, Some(100), 4000);
    snoozed.presses = vec![press(RINGS, 300, || UiEvent::Snooze)];
    let (mut nobody, _d) = setup("nobody", 7, true, Some(100), 5000);
    nobody.alarm_ring = Some(Duration::from_secs(2));
    let (mut gone, _e) = setup("gone", 7, true, Some(300), 4000);
    gone.presses = vec![press(When::Port("briefing.now", 1), 0, || {
        UiEvent::AlarmDelete(1)
    })];
    std::thread::scope(|scope| {
        for (name, asked, s) in [
            ("off", 0, off),
            ("noon", 0, noon),
            ("snoozed", 1, snoozed),
            ("nobody", 1, nobody),
            ("gone", 1, gone),
        ] {
            scope.spawn(move || {
                let r = run_setup(s);
                assert_eq!(cards(&r), [], "{name}");
                assert_eq!(hello(&r), 0, "{name}: {:?}", r.said);
                assert_eq!(r.port("briefing.now").len(), asked, "{name}");
                assert_eq!(r.port("briefing.done").len(), 0, "{name}");
            });
        }
    });
}

/// Snoozed for a minute: what was ready is thrown away, and asked for again.
#[test]
fn a_snoozed_alarm_asks_for_fresh_words() {
    let (mut s, _f) = setup("fresh", 7, true, Some(100), 4000);
    let one = || {
        UiEvent::Alarms(Manner {
            snooze: 1,
            ..manner(true)
        })
    };
    s.presses = vec![
        press(RINGS, 100, one),
        press(When::Ms(0), 200, || UiEvent::Snooze),
    ];
    let r = run_setup(s);
    let ids: Vec<_> = (r.port("briefing.now").iter())
        .map(|v| v["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, [1, 2]);
    assert_eq!(cards(&r), []);
}

/// "Okay Alfred" over the bell: what was asked first, then good morning; nothing if it was snoozed.
#[test]
fn after_the_conversation_that_stopped_it() {
    let over = |name, says| {
        let (mut s, f) = setup(name, 7, true, Some(100), 8000);
        s.wakes.push((RINGS, 300));
        s.checked = true;
        (s.utts(vec![Utt::says(says)]), f)
    };
    let (s, _f) = over("time", "che ore sono");
    let r = run_setup(s);
    let answers = r.answers();
    assert_eq!(answers.len(), 2, "{answers:?}");
    assert_eq!(answers[0], "Sono le 07:00.");
    assert!(answers[1].starts_with("Buongiorno. Sono le 7:00."));
    assert_eq!(cards(&r), [(DAY.to_string(), true)]);

    let (s, _f) = over("later", "rimanda");
    let r = run_setup(s);
    assert_eq!((cards(&r), hello(&r)), (vec![], 0), "{:?}", r.said);
    // "Buongiorno" over the bell: once.
    let (s, _f) = over("greeted", "buongiorno");
    let r = run_setup(s);
    assert_eq!((cards(&r).len(), hello(&r)), (1, 1), "{:?}", r.said);
}

/// The alarm stopped by the stop word gives it too; Stop and the wake word end it as an answer of his
/// (and the stop word, which is Stop there: `stop_wanted`).
#[test]
fn it_can_be_stopped() {
    let long = |name| {
        let (mut s, f) = setup(name, 7, true, Some(100), 6000);
        s.presses = vec![press(RINGS, 300, stop)];
        s.speech = Some(Duration::from_secs(4));
        (s, f)
    };
    let speaks = When::View(Phase::Speaking);
    let (mut word, _f) = long("word");
    word.presses.clear();
    word.stop_word = true;
    word.stop_word_after = 300;
    word.speech = Some(Duration::from_millis(700));
    let r = run_setup(word);
    assert_eq!(r.outcomes(), [("morning".into(), "reflex".into())]);

    let (mut touch, _f) = long("touch");
    touch.presses.push(press(speaks, 300, stop));
    let r = run_setup(touch);
    assert_eq!(r.outcomes(), [("morning".into(), "stopped".into())]);
    assert_eq!(cards(&r).len(), 1);

    let (mut wake, _f) = long("wake");
    wake.scenario.steps[2] = Step::Sleep { ms: 9000 };
    wake.wakes.push((speaks, 300));
    wake.checked = true;
    let r = run_setup(wake.utts(vec![Utt::says("che ore sono")]));
    let o = r.outcomes();
    assert_eq!(o[0], ("morning".into(), "stopped".into()));
    assert_eq!(o[1], ("wake".into(), "reflex".into()));
}

/// "Buongiorno" at any hour, chosen or not: greeted at once, the day after; without the brain it
/// is for Home Assistant.
#[test]
fn asked_by_voice() {
    let (mut s, _f) = setup("asked", 23, false, Some(1500), 7000);
    s.alarms = None;
    s.wake = true;
    let r = run_setup(s.utts(vec![Utt::says("buongiorno")]));
    assert_eq!(r.answers(), ["Buongiorno. Sono le 23:00.", DAY]);
    assert_eq!(cards(&r), [(DAY.to_string(), true)]);

    let (mut s, _f) = setup("nobrain", 23, false, None, 4000);
    s.alarms = None;
    s.wake = true;
    let r = run_setup(s.utts(vec![Utt::says("buongiorno")]));
    assert_eq!((cards(&r), hello(&r)), (vec![], 0));
    assert_eq!(r.received("run-pipeline"), 1);
}

/// "Mostra l'agenda" opens its page; without the brain, which reads the calendars, it is for Home
/// Assistant.
#[test]
fn the_agenda_by_voice() {
    let pages = |r: &Run| -> Vec<&'static str> {
        (r.ui.iter())
            .filter_map(|c| match c {
                UiCommand::Page(p) => Some(*p),
                _ => None,
            })
            .collect()
    };
    let (mut s, _f) = setup("agenda", 23, false, Some(1500), 7000);
    s.alarms = None;
    s.wake = true;
    let r = run_setup(s.utts(vec![Utt::says("mostra l'agenda")]));
    assert_eq!((pages(&r), r.received("run-pipeline")), (vec!["agenda"], 0));

    let (mut s, _f) = setup("agenda-nobrain", 23, false, None, 4000);
    s.alarms = None;
    s.wake = true;
    let r = run_setup(s.utts(vec![Utt::says("mostra l'agenda")]));
    assert_eq!((pages(&r), r.received("run-pipeline")), (vec![], 1));
}
