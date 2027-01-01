// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What Home Assistant is told of the alarms, in its order.

mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
use std::time::{Duration, Instant};

use common::*;
use home_companion::alarms::{Alarms, EVERY_DAY};
use home_companion::clock::Clock;
use home_companion::core::{Phase, UiCommand, UiEvent};
use home_companion::ha::events::{ALARM_EVENT, NEXT_ALARM_EVENT};
use serde_json::{Value, json};
use wyoming::fake_ha::{Scenario, Step};

const DAY: i64 = 86_400;

fn quiet(ms: u64) -> Scenario {
    Scenario {
        ping: false,
        steps: vec![
            Step::Connect,
            Step::RunSatellite,
            Step::Sleep { ms },
            Step::Disconnect,
        ],
    }
}

/// Seven in the morning of some day, on the local clock.
fn seven() -> i64 {
    let mut a = Alarms::in_memory();
    a.add(7, 0, 0);
    a.next_ring(1_800_000_000).unwrap()
}

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A device with an alarm at seven set the evening before, its clock at `at`; `later`: so many
/// milliseconds after the start the clock goes on by so many seconds.
fn device(
    name: &str,
    days: u8,
    at: i64,
    later: Option<(u64, i64)>,
    ms: u64,
    presses: Vec<Press>,
) -> (Dir, Setup) {
    let dir = std::env::temp_dir().join(format!("hc-told-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut a = Alarms::load(&dir.join("alarms.json"));
    a.add(7, 0, days);
    a.due(seven() - 9 * 3600, 300);
    let (by, since) = (Arc::new(AtomicI64::new(0)), Instant::now());
    if let Some((after, seconds)) = later {
        let by = by.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(after));
            by.store(seconds, SeqCst);
        });
    }
    let now = move || (at + by.load(SeqCst)) as f64 + since.elapsed().as_secs_f64();
    let mut s = Setup::new(quiet(ms), presses);
    s.alarms = Some(dir.join("alarms.json"));
    s.timers = Some(dir.join("timers.json"));
    s.clock = Some(Clock::new(now, || true));
    (Dir(dir), s)
}

fn told(r: &Run, which: &str) -> Vec<(Value, bool)> {
    (r.ui.iter())
        .filter_map(|c| match c {
            UiCommand::AlarmEvent {
                event_type,
                data,
                fresh,
            } if *event_type == which => Some((data.clone(), *fresh)),
            _ => None,
        })
        .collect()
}

/// The alarm's events without their moments, and whether all of them are for now only.
fn facts(r: &Run) -> Vec<Value> {
    let all = told(r, ALARM_EVENT);
    for (d, fresh) in &all {
        assert_eq!(*fresh, d["state"] != "missed", "{d}");
        assert_eq!(d["time"], "07:00", "{d}");
        assert!(d["at"].as_i64().is_some(), "{d}");
    }
    let bare = |(mut d, _): (Value, bool)| {
        let o = d.as_object_mut().unwrap();
        o.remove("at");
        o.remove("time");
        d
    };
    all.into_iter().map(bare).collect()
}

/// When the next one rings, as told, in seconds from seven.
fn next(r: &Run) -> Vec<Option<i64>> {
    (told(r, NEXT_ALARM_EVENT).into_iter())
        .map(|(d, fresh)| {
            assert!(!fresh && d["time"].is_null() == d["at"].is_null(), "{d}");
            d["at"].as_i64().map(|at| at - seven())
        })
        .collect()
}

fn stop() -> UiEvent {
    UiEvent::Stop
}

/// It rings, "snooze" is said over it, it rings again, a touch stops it.
#[test]
fn snoozed_by_voice_then_stopped_by_touch() {
    let presses = vec![
        press(When::View(Phase::Speaking), 0, || UiEvent::Notice(false)),
        press(When::View(Phase::Ringing), 700, stop),
    ];
    let (_d, mut s) = device(
        "snooze",
        EVERY_DAY,
        seven() - 1,
        Some((8000, 597)),
        15_000,
        presses,
    );
    s.wakes = vec![(When::View(Phase::Ringing), 500)];
    let r = run_setup(s.utts(vec![Utt::says("rimanda la sveglia")]));
    let mut facts = facts(&r);
    let until = facts[1]["until"].take().as_i64().unwrap() - seven();
    assert!((600..612).contains(&until), "{until}");
    let ringing = json!({"state": "ringing", "sound": "bell"});
    assert_eq!(
        facts,
        [
            ringing.clone(),
            json!({"state": "snoozed", "by": "voice", "until": null}),
            ringing,
            json!({"state": "stopped", "by": "touch"}),
        ]
    );
    // Today's, tomorrow's once it rings, the snoozed one, tomorrow's again.
    assert_eq!(
        next(&r),
        [Some(0), Some(DAY), Some(until), Some(DAY)],
        "{until}"
    );
}

/// Snoozed, then called off before it rings again: it is stopped, by whoever did it, once.
#[test]
fn a_snoozed_one_called_off_is_stopped() {
    let run = |name, off: Option<fn() -> UiEvent>| {
        let mut presses = vec![];
        if let Some(off) = off {
            presses.push(press(When::View(Phase::Ringing), 500, || UiEvent::Snooze));
            presses.push(press(When::Ms(500), 0, off));
        } else {
            let read = || UiEvent::Notice(false);
            presses.push(press(When::View(Phase::Speaking), 0, read));
        }
        let ms = if off.is_some() { 4000 } else { 20_000 };
        let (_d, mut s) = device(name, EVERY_DAY, seven() - 1, None, ms, presses);
        if off.is_none() {
            s.wakes = vec![(When::View(Phase::Ringing), 500), (When::Ms(9000), 0)];
            let said = ["rimanda la sveglia", "spegni la sveglia"];
            s = s.utts(said.into_iter().map(Utt::says).collect());
        }
        let facts = facts(&run_setup(s));
        let states: Vec<_> = facts.iter().map(|f| f["state"].clone()).collect();
        assert_eq!(states, ["ringing", "snoozed", "stopped"], "{name}");
        facts[2]["by"].clone()
    };
    assert_eq!(
        run("off-toggle", Some(|| UiEvent::AlarmToggle(1, false))),
        "touch"
    );
    assert_eq!(run("off-delete", Some(|| UiEvent::AlarmDelete(1))), "touch");
    let row = || UiEvent::TimerCancel("local-0".into());
    assert_eq!(run("off-row", Some(row)), "touch");
    assert_eq!(run("off-voice", None), "voice");
}

/// The words understood over it stop it; the stop word too; nothing understood puts it off.
#[test]
fn who_stopped_it() {
    let over = |name, what| {
        let (_d, mut s) = device(name, EVERY_DAY, seven() - 1, None, 10_000, vec![]);
        s.wakes = vec![(When::View(Phase::Ringing), 500)];
        let r = run_setup(s.utts(vec![what]));
        facts(&r).pop().unwrap()
    };
    let stopped = |by| json!({"state": "stopped", "by": by});
    assert_eq!(over("voice", Utt::says("che ore sono")), stopped("voice"));
    assert_eq!(over("hello", Utt::says("buongiorno")), stopped("voice"));
    let lost = over("lost", Utt::silent());
    assert_eq!(lost["by"], "not_understood", "{lost}");
    assert_eq!(lost["state"], "snoozed");
    let (_d, mut s) = device("word", EVERY_DAY, seven() - 1, None, 4000, vec![]);
    s.stop_word = true;
    s.stop_word_after = 1500;
    let last = facts(&run_setup(s)).pop().unwrap();
    assert_eq!(last, stopped("stop_word"));
}

/// The time it is to skip; its time with the device off; nobody there.
#[test]
fn skipped_and_missed() {
    let (d, s) = device("skip", EVERY_DAY, seven() - 1, None, 2500, vec![]);
    let mut a = Alarms::load(&d.0.join("alarms.json"));
    a.quiet(1, seven() - 3600).unwrap();
    let r = run_setup(s);
    assert_eq!(facts(&r), [json!({"state": "skipped"})]);
    assert_eq!(next(&r), [Some(DAY)]);

    // Skipped long ago: no news.
    let (d, s) = device("skip-old", EVERY_DAY, seven() + 3600, None, 1500, vec![]);
    let mut a = Alarms::load(&d.0.join("alarms.json"));
    a.quiet(1, seven() - 3600).unwrap();
    assert!(facts(&run_setup(s)).is_empty());

    let (_d, s) = device("off", 0, seven() + 3600, None, 1500, vec![]);
    let r = run_setup(s);
    assert_eq!(facts(&r), [json!({"state": "missed", "why": "off"})]);
    assert_eq!(next(&r), [None]);

    let (_d, mut s) = device("nobody", 0, seven() - 1, None, 6000, vec![]);
    s.alarm_ring = Some(Duration::from_secs(2));
    let r = run_setup(s);
    assert_eq!(
        facts(&r),
        [
            json!({"state": "ringing", "sound": "bell"}),
            json!({"state": "missed", "why": "unanswered"})
        ]
    );
    assert_eq!(next(&r), [Some(0), None]);
}

/// A new one, switched off, deleted: the next one each time it is another.
#[test]
fn the_next_one_whenever_it_changes() {
    let presses = vec![
        // Later than the other: nothing new.
        press(When::View(Phase::Home), 1500, || {
            UiEvent::AlarmSave(9, 0, 0, home_companion::core::AlarmSound::Bell)
        }),
        press(When::Ms(1500), 0, || UiEvent::AlarmToggle(1, false)),
        press(When::Ms(1500), 0, || UiEvent::AlarmDelete(2)),
    ];
    let (_d, s) = device("next", EVERY_DAY, seven() - 3600, None, 7500, presses);
    let r = run_setup(s);
    assert_eq!(next(&r), [Some(0), Some(7200), None]);
    assert!(facts(&r).is_empty());
}

/// A card's sound, urgent or not, never comes over an alarm; with do not disturb only the urgent one.
#[test]
fn a_cards_sound_stays_under_the_alarm() {
    let urgent = || UiEvent::CardSound {
        doorbell: false,
        urgent: true,
    };
    let doorbell = || UiEvent::CardSound {
        doorbell: true,
        urgent: false,
    };
    let presses = vec![
        press(When::View(Phase::Ringing), 300, urgent),
        press(When::Ms(200), 0, doorbell),
    ];
    let (_d, s) = device("card-ringing", EVERY_DAY, seven() - 1, None, 4000, presses);
    let r = run_setup(s);
    assert_eq!((r.cues("urgent"), r.cues("doorbell")), (0, 0));

    let evening = seven() - 9 * 3600;
    let presses = vec![
        press(When::View(Phase::Home), 200, doorbell),
        press(When::Ms(800), 0, || UiEvent::DoNotDisturb(Some(u64::MAX))),
        press(When::Ms(200), 0, doorbell),
        press(When::Ms(200), 0, urgent),
    ];
    let (_d, s) = device("card-dnd", EVERY_DAY, evening, None, 4000, presses);
    let r = run_setup(s);
    assert_eq!((r.cues("urgent"), r.cues("doorbell")), (1, 1));
}
