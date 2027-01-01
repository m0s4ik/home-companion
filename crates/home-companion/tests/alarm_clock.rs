// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Whether one can rely on the alarms, with a clock of the test's own: set right late, a device
//! that was off, two at once, one during an answer, nobody but the device itself.

mod common;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::SeqCst};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use common::*;
use home_companion::alarm_asks::Ask;
use home_companion::alarms::{Alarms, EVERY_DAY, Manner};
use home_companion::clock::Clock;
use home_companion::core::{CoreEvent, Phase, UiCommand, UiEvent};
use home_companion::timers::Timers;
use home_companion::volume::VolumeRequest;
use serde_json::{Value, json};
use wyoming::fake_ha::{Scenario, Step, answer_wav};

/// A clock that starts at `at`, and what the test does to it meanwhile.
#[derive(Clone)]
struct Fake {
    at: Arc<AtomicI64>,
    settled: Arc<AtomicBool>,
    since: Arc<OnceLock<Instant>>,
}

impl Fake {
    fn at(t: i64) -> Fake {
        Fake {
            at: Arc::new(AtomicI64::new(t)),
            settled: Arc::new(AtomicBool::new(true)),
            since: Default::default(),
        }
    }
    fn unsettled(self) -> Fake {
        self.settled.store(false, SeqCst);
        self
    }
    /// It runs from the core's first look.
    fn clock(&self) -> Clock {
        let (me, settled) = (self.clone(), self.settled.clone());
        Clock::new(
            move || {
                let t = me.since.get_or_init(Instant::now).elapsed().as_secs_f64();
                me.at.load(SeqCst) as f64 + t
            },
            move || settled.load(SeqCst),
        )
    }
    /// `ms` after its start, the network sets it: `by` seconds on, and to be believed.
    fn set_right(&self, ms: u64, by: i64) {
        let me = self.clone();
        std::thread::spawn(move || {
            while me
                .since
                .get()
                .is_none_or(|t| t.elapsed() < Duration::from_millis(ms))
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            me.at.fetch_add(by, SeqCst);
            me.settled.store(true, SeqCst);
        });
    }
}

/// Seven in the morning of some day, on the local clock.
fn seven() -> i64 {
    let mut a = Alarms::in_memory();
    a.add(7, 0, 0);
    a.next_ring(1_800_000_000).unwrap()
}

struct Files(PathBuf);

impl Files {
    /// The state of a device whose alarms (hour, minute, days) were set the evening before.
    fn new(name: &str, alarms: &[(u8, u8, u8)]) -> Files {
        let dir = std::env::temp_dir().join(format!("hc-clock-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = Files(dir);
        let mut a = Alarms::load(&f.alarms());
        for (h, m, days) in alarms {
            a.add(*h, *m, *days);
        }
        a.due(seven() - 9 * 3600, 300);
        f
    }
    fn alarms(&self) -> PathBuf {
        self.0.join("alarms.json")
    }
    fn timers(&self) -> PathBuf {
        self.0.join("timers.json")
    }
    fn setup(&self, clock: &Fake, scenario: Scenario, presses: Vec<Press>) -> Setup {
        let mut s = Setup::new(scenario, presses);
        s.alarms = Some(self.alarms());
        s.timers = Some(self.timers());
        s.clock = Some(clock.clock());
        s
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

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

fn passed(r: &Run) -> Vec<&str> {
    r.ui.iter()
        .filter_map(|c| match c {
            UiCommand::AlarmPassed(t) => Some(t.as_str()),
            _ => None,
        })
        .collect()
}

/// What rang, as the screen was told: the names of each ringing.
fn rang(r: &Run) -> Vec<Vec<&str>> {
    let mut all: Vec<Vec<&str>> = Vec::new();
    for c in &r.ui {
        if let UiCommand::Messages(m) = c
            && !m.is_empty()
        {
            assert!(m.iter().all(|m| m.1 == "alarm"), "{m:?}");
            let names: Vec<&str> = m.iter().map(|m| m.0.as_str()).collect();
            if all.last() != Some(&names) {
                all.push(names);
            }
        }
    }
    all
}

/// Switched off at 06:59:58, on again at 09:00: the device thinks that it is still 06:59.
#[test]
fn a_wrong_clock_at_the_start_rings_nothing() {
    let f = Files::new("wrong", &[(7, 0, EVERY_DAY)]);
    let c = Fake::at(seven() - 1).unsettled();
    c.set_right(3000, 2 * 3600);
    let r = run_setup(f.setup(&c, quiet(4500), vec![]));
    assert!(rang(&r).is_empty(), "rang at nine: {:?}", r.views);
    assert_eq!(passed(&r), ["07:00"]);
    // Told: not a second time. And tomorrow's rings.
    let c = Fake::at(seven() + 2 * 3600 + 60);
    let r = run_setup(f.setup(&c, quiet(1500), vec![]));
    assert!(rang(&r).is_empty() && passed(&r).is_empty());
    let next = Alarms::load(&f.alarms()).next_ring(seven() + 3 * 3600);
    let c = Fake::at(next.unwrap());
    let r = run_setup(f.setup(&c, quiet(1500), vec![]));
    assert_eq!(rang(&r), [["07:00"]]);
}

/// The clock is a minute behind when the network comes, two minutes past seven: it rings then.
#[test]
fn a_clock_set_right_in_time_loses_no_alarm() {
    let f = Files::new("late", &[(7, 0, 0)]);
    let c = Fake::at(seven() - 60).unsettled();
    c.set_right(1200, 180);
    let r = run_setup(f.setup(&c, quiet(3000), vec![]));
    assert_eq!(rang(&r), [["07:00"]]);
    assert!(passed(&r).is_empty());
}

/// A snoozed alarm of before the power went is no reason to ring two hours later.
#[test]
fn a_snoozed_alarm_does_not_ring_hours_late() {
    let f = Files::new("snoozed", &[]);
    let mut t = Timers::load(&f.timers(), 600, 0.0).0;
    t.start_alarm("06:50".into(), seven() as f64);
    drop(t);
    let c = Fake::at(seven() - 30).unsettled();
    c.set_right(1200, 2 * 3600);
    let r = run_setup(f.setup(&c, quiet(3000), vec![]));
    assert!(rang(&r).is_empty(), "{:?}", r.views);
    assert_eq!(passed(&r), ["06:50"]);
}

/// The device was off, or asleep, at seven.
#[test]
fn an_alarm_missed_with_the_device_off_is_told_once() {
    let f = Files::new("off", &[(7, 0, 0), (7, 30, EVERY_DAY)]);
    let c = Fake::at(seven() + 3600);
    let r = run_setup(f.setup(&c, quiet(1500), vec![]));
    assert!(rang(&r).is_empty());
    assert_eq!(passed(&r), ["07:00", "07:30"]);
    let r = run_setup(f.setup(&Fake::at(seven() + 3700), quiet(1500), vec![]));
    assert!(rang(&r).is_empty() && passed(&r).is_empty());
    // Off for the last two minutes only: it still wakes somebody.
    let f = Files::new("short", &[(7, 0, 0)]);
    let r = run_setup(f.setup(&Fake::at(seven() + 120), quiet(1500), vec![]));
    assert_eq!(rang(&r), [["07:00"]]);
}

#[test]
fn two_alarms_of_the_same_minute_ring_together() {
    let f = Files::new("two", &[(7, 0, 0), (7, 0, EVERY_DAY)]);
    let presses = vec![press(When::View(Phase::Ringing), 1000, stop)];
    let r = run_setup(f.setup(&Fake::at(seven() - 1), quiet(5000), presses));
    assert_eq!(rang(&r), [["07:00", "07:00"]]);
    // One Stop for both.
    let n = r.views.iter().filter(|p| **p == Phase::Ringing).count();
    assert_eq!(r.views.last(), Some(&Phase::Offline), "{:?}", r.views);
    assert_eq!(n, 1, "{:?}", r.views);
}

/// It waits for the end of the conversation, and is not lost.
#[test]
fn an_alarm_during_an_answer_rings_after_it() {
    let f = Files::new("answer", &[(7, 0, 0)]);
    let presses = vec![
        press(When::View(Phase::Home), 100, talk),
        press(When::View(Phase::Listening), 3000, stop),
    ];
    let mut s = f.setup(&Fake::at(seven() - 2), quiet(6000), presses);
    s.listen_timeout = Some(Duration::from_secs(20));
    let r = run_setup(s);
    assert_eq!(rang(&r), [["07:00"]]);
    let at = |p| r.views.iter().position(|v| *v == p).unwrap();
    assert!(at(Phase::Listening) < at(Phase::Ringing), "{:?}", r.views);
}

/// No Home Assistant, no network: the bell is the device's own.
#[test]
fn an_alarm_rings_with_home_assistant_away() {
    let f = Files::new("alone", &[(7, 0, 0)]);
    let alone = Scenario {
        ping: false,
        steps: vec![Step::Sleep { ms: 3000 }],
    };
    let r = run_setup(f.setup(&Fake::at(seven() - 1), alone, vec![]));
    assert_eq!(rang(&r), [["07:00"]]);
    assert!(!r.views.contains(&Phase::Home), "{:?}", r.views);
}

/// The snoozed alarms, each time the screen was told: their names and when they ring again.
fn snoozed(r: &Run) -> Vec<Vec<(&str, i64)>> {
    r.ui.iter()
        .filter_map(|c| match c {
            UiCommand::Snoozed(l) => Some(
                l.iter()
                    .map(|s| (s.time.as_str(), s.due_unix as i64))
                    .collect(),
            ),
            _ => None,
        })
        .collect()
}

fn snooze() -> UiEvent {
    UiEvent::Snooze
}

/// Snoozed: silent for the minutes chosen, then an alarm again and not a timer, whatever the
/// program and the device did meanwhile. Two at once are both snoozed.
#[test]
fn a_snoozed_alarm_rings_again_as_an_alarm() {
    let f = Files::new("snooze", &[(7, 0, 0), (7, 0, EVERY_DAY)]);
    home_companion::settings::Settings::in_dir(&f.0).save_alarms(Manner {
        snooze: 15,
        ..Default::default()
    });
    let presses = vec![press(When::View(Phase::Ringing), 500, snooze)];
    let mut s = f.setup(&Fake::at(seven() - 1), quiet(4000), presses);
    s.state_dir = Some(f.0.clone());
    let r = run_setup(s);
    let told = snoozed(&r);
    let [(a, at), (b, _)] = told.last().unwrap()[..] else {
        panic!("{told:?}")
    };
    assert_eq!((a, b), ("07:00", "07:00"));
    assert!((seven() + 900..seven() + 904).contains(&at), "{at}");
    // No timer row, and no ticking of a timer's last seconds.
    let rows = |r: &Run| {
        r.ui.iter()
            .any(|c| matches!(c, UiCommand::Timers(t) if !t.is_empty()))
    };
    assert!(!rows(&r));
    // The program starts again just before: ringing, as an alarm, till it is stopped.
    let presses = vec![press(When::View(Phase::Ringing), 1500, stop)];
    let r = run_setup(f.setup(&Fake::at(at - 3), quiet(6500), presses));
    assert_eq!(snoozed(&r)[0].len(), 2);
    assert_eq!(rang(&r), [["07:00", "07:00"]]);
    assert!(!rows(&r) && r.cues("tick") == 0);
    assert!(snoozed(&r).last().unwrap().is_empty());
    let r = run_setup(f.setup(&Fake::at(at + 60), quiet(1500), vec![]));
    assert!(rang(&r).is_empty() && passed(&r).is_empty());
}

/// The alarm deleted, or switched off: its snoozed ringing goes too.
#[test]
fn an_alarm_deleted_does_not_ring_again() {
    let f = Files::new("deleted", &[(7, 0, EVERY_DAY)]);
    let presses = vec![
        press(When::View(Phase::Ringing), 500, snooze),
        press(When::Ms(500), 0, || UiEvent::AlarmToggle(1, false)),
    ];
    let r = run_setup(f.setup(&Fake::at(seven() - 1), quiet(4000), presses));
    let told: Vec<usize> = snoozed(&r).iter().map(Vec::len).collect();
    assert_eq!(told, [1, 0]);
    assert!(Timers::load(&f.timers(), 600, seven() as f64).0.is_empty());
}

/// A command said at home, the first time the home is shown.
fn say(mut s: Setup, what: &'static str) -> Setup {
    s.wake = true;
    s.utts(vec![Utt::says(what)])
}

fn alarms(r: &Run) -> Vec<home_companion::alarms::Alarm> {
    let last = r.ui.iter().rev().find_map(|c| match c {
        UiCommand::Alarms(l) => Some(l.clone()),
        _ => None,
    });
    last.unwrap()
}

/// "Annulla la sveglia": the next one, however far. One that repeats only skips that time, a
/// one-off one goes; the screen can take either back.
#[test]
fn an_alarm_cancelled_by_voice() {
    let f = Files::new("cancel", &[(7, 0, EVERY_DAY)]);
    let evening = seven() - 3600 - 10;
    let run = |presses| {
        let s = f.setup(&Fake::at(evening), quiet(8500), presses);
        run_setup(say(s, "annulla la sveglia"))
    };
    let r = run(vec![]);
    assert_eq!(alarms(&r)[0].skipped(evening), Some(seven()));
    let said = &r.answers()[0];
    assert_eq!(said, "Salto la sveglia: oggi 07:00. Solo per questa volta.");
    // After a restart it is still skipped, and rings the day after.
    let c = Fake::at(seven() - 1);
    assert!(rang(&run_setup(f.setup(&c, quiet(2500), vec![]))).is_empty());
    let c = Fake::at(seven() + 86_400 - 1);
    assert_eq!(
        rang(&run_setup(f.setup(&c, quiet(2500), vec![]))),
        [["07:00"]]
    );

    // One that rings once, taken back with the chip.
    let f = Files::new("cancel-once", &[(7, 0, 0)]);
    let undo = press(When::View(Phase::Speaking), 1000, || {
        UiEvent::AlarmsBack(home_companion::alarms::Undo {
            skipped: vec![],
            gone: vec![home_companion::alarms::Alarm {
                id: 1,
                hour: 7,
                minute: 0,
                days: 0,
                on: true,
                rung_minute: 0,
                since: 0,
                skip: 0,
                station: None,
            }],
        })
    });
    let s = f.setup(&Fake::at(evening), quiet(8500), vec![undo]);
    let r = run_setup(say(s, "annulla la sveglia"));
    assert_eq!(r.answers(), ["Tolta la sveglia delle 07:00."]);
    assert!(r.ui.contains(&UiCommand::Alarms(vec![])));
    let offered = r.ui.iter().any(
        |c| matches!(c, UiCommand::AlarmsQuiet(u) if u.gone.len() == 1 && u.skipped.is_empty()),
    );
    assert!(offered);
    assert_eq!(alarms(&r).len(), 1);
}

/// With a clock not to be believed yet nobody knows which time would be skipped.
#[test]
fn no_alarm_is_skipped_by_a_clock_in_doubt() {
    let f = Files::new("doubt", &[(7, 0, EVERY_DAY)]);
    let c = Fake::at(seven() - 3600).unsettled();
    let r = run_setup(say(f.setup(&c, quiet(6000), vec![]), "annulla la sveglia"));
    assert_eq!(
        r.answers(),
        ["L'ora non è ancora certa: la sveglia resta attiva."]
    );
    assert_eq!(Alarms::load(&f.alarms()).list()[0].skip, 0);
}

/// The wake word over the bell, and these words.
fn over_the_bell(mut s: Setup, what: Utt) -> Setup {
    s.wakes = vec![(When::View(Phase::Ringing), 500)];
    s.utts(vec![what])
}

/// The commands said one after the other at home, and what was answered.
fn said_at_home(f: &Files, at: i64, all: &[&'static str]) -> (Run, Vec<String>) {
    let ms = 1500 + 7000 * all.len() as u64;
    let mut s = f.setup(&Fake::at(at), quiet(ms), vec![]);
    s.wakes = vec![(When::View(Phase::Home), 100); all.len()];
    let r = run_setup(s.utts(all.iter().map(|w| Utt::says(w)).collect()));
    let answers = r.answers();
    (r, answers)
}

/// "Ok Alfred" stops the bell, "rimanda" has it ring again: after the minutes chosen, or those
/// said. Anything else understood, and it stays stopped.
#[test]
fn an_alarm_snoozed_by_voice() {
    let run = |name, what| {
        let f = Files::new(name, &[(7, 0, EVERY_DAY)]);
        let s = f.setup(&Fake::at(seven() - 1), quiet(6500), vec![]);
        run_setup(over_the_bell(s, what))
    };
    let due = |r: &Run| -> Vec<i64> {
        let last = snoozed(r).pop().unwrap_or_default();
        last.iter().map(|(_, at)| (at - seven()) / 60).collect()
    };
    let r = run("voice-snooze", Utt::says("rimanda la sveglia"));
    assert_eq!(due(&r), [10]);
    assert_eq!(r.answers(), ["Suona di nuovo fra 10 minuti."]);
    assert_eq!(r.summary.detections_sent, 0, "nothing for Home Assistant");
    let r = run("voice-five", Utt::says("altri cinque minuti"));
    assert_eq!(due(&r), [5]);
    for (name, what) in [
        ("voice-stops", Utt::says("basta")),
        ("voice-time", Utt::says("che ore sono")),
    ] {
        let r = run(name, what);
        assert_eq!(rang(&r).len(), 1);
        assert!(snoozed(&r).is_empty(), "{name}");
    }
    // Over the bell "the alarm" is the one that rang: tomorrow's rings.
    let r = run("voice-stop", Utt::says("spegni la sveglia"));
    assert_eq!(r.answers(), ["La sveglia delle 07:00 è ferma."]);
    assert_eq!(alarms(&r)[0].skip, 0);
    let r = run(
        "voice-stop-at",
        Utt::says("cancella la sveglia delle sette"),
    );
    assert_eq!(r.answers(), ["La sveglia delle 07:00 è ferma."]);
}

/// The wake word over an alarm and nothing understood: it rings again after the minutes chosen,
/// every alarm of them, and the screen says when. A timer does not, nor an alarm a touch stopped.
#[test]
fn an_alarm_nobody_understood_rings_again() {
    let two = [(7, 0, 0), (7, 0, EVERY_DAY)];
    let error = |code: &str| Step::SendError {
        text: "no".into(),
        code: code.into(),
    };
    let answers = |text: &str| {
        vec![
            Step::SendTranscript {
                text: "blu tre forse".into(),
            },
            Step::SendSynthesize { text: text.into() },
            Step::SendWav { path: answer_wav() },
            Step::ExpectPlayed { timeout_ms: 4000 },
        ]
    };
    // What Home Assistant does with words that are no reflex.
    let run = |name: &str, alarms: &[(u8, u8, u8)], what: Utt, ha: Option<Vec<Step>>| {
        let f = Files::new(name, alarms);
        let mut steps = vec![Step::Connect, Step::RunSatellite];
        let waits = ha.is_some();
        if waits {
            steps.push(Step::WaitDetection { timeout_ms: 9000 });
        }
        steps.extend(ha.unwrap_or_default());
        steps.push(Step::Sleep {
            ms: if waits { 2500 } else { 6500 },
        });
        steps.push(Step::Disconnect);
        let house = Scenario { ping: false, steps };
        let s = f.setup(&Fake::at(seven() - 1), house, vec![]);
        let r = run_setup(over_the_bell(s, what));
        let kept = Timers::load(&f.timers(), 600, seven() as f64).0.snoozed();
        let due: Vec<i64> = (snoozed(&r).pop().unwrap_or_default().iter())
            .map(|(_, at)| (at - seven()) / 60)
            .collect();
        assert_eq!(kept.len(), due.len(), "{name}: and after a restart");
        due
    };
    let words = || Utt::says("blu tre forse");
    assert_eq!(run("lost-silence", &two, Utt::silent(), None), [10, 10]);
    let ha = Some(vec![error("stt-no-text-recognized")]);
    assert_eq!(run("lost-words", &two[1..], words(), ha), [10]);
    let ha = Some(vec![error("intent-failed")]);
    assert_eq!(run("lost-error", &two[1..], words(), ha), [10]);
    let ha = Some(answers("Mi dispiace, non ho capito"));
    assert_eq!(run("lost-sorry", &two[1..], words(), ha), [10]);
    // A model answers the television too.
    let ha = Some(answers("Domani è prevista pioggia."));
    assert_eq!(run("lost-fluent", &two[1..], words(), ha), [10]);

    // No Home Assistant at all.
    let f = Files::new("lost-offline", &two[1..]);
    let nobody = Scenario {
        ping: false,
        steps: vec![Step::Sleep { ms: 6500 }],
    };
    let s = f.setup(&Fake::at(seven() - 1), nobody, vec![]);
    let r = run_setup(over_the_bell(s, words()));
    assert_eq!(snoozed(&r).pop().unwrap().len(), 1, "{:?}", r.views);

    // The program ends in the middle of it: not lost.
    let f = Files::new("lost-restart", &two[1..]);
    let s = f.setup(&Fake::at(seven() - 1), quiet(1900), vec![]);
    let r = run_setup(over_the_bell(s, Utt::silent()));
    assert_eq!(r.outcomes().last().unwrap().1, "shutdown");
    let kept = Timers::load(&f.timers(), 600, seven() as f64).0.snoozed();
    assert_eq!(kept.len(), 1);

    // Stop by touch while he listens.
    let f = Files::new("lost-touch", &two[1..]);
    let stops = vec![press(When::View(Phase::Listening), 300, stop)];
    let s = f.setup(&Fake::at(seven() - 1), quiet(4000), stops);
    assert!(snoozed(&run_setup(over_the_bell(s, Utt::silent()))).is_empty());

    // A timer is only a timer.
    let f = Files::new("lost-timer", &[]);
    let mut t = Timers::load(&f.timers(), 600, seven() as f64).0;
    t.start_local(None, 1, seven() as f64 - 1.0);
    let s = f.setup(&Fake::at(seven() - 1), quiet(6500), vec![]);
    let r = run_setup(over_the_bell(s, Utt::silent()));
    assert!(r.views.contains(&Phase::Ringing) && snoozed(&r).is_empty());
    assert!(Timers::load(&f.timers(), 600, seven() as f64).0.is_empty());
}

/// While somebody talks over it the alarm is on the disk as snoozed, and nowhere else: a program
/// that starts then (the power went) rings it. Understood, it is gone from there; snoozed for other
/// minutes, only those count.
#[test]
fn an_alarm_talked_over_is_not_lost_with_the_power() {
    // The file as it is while he listens, taken by the press.
    static SEEN: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();
    fn copy() -> UiEvent {
        let (from, to) = SEEN.get().unwrap();
        std::fs::copy(from, to).unwrap();
        UiEvent::DoNotDisturb(None)
    }
    let f = Files::new("power", &[(7, 0, EVERY_DAY), (7, 0, 0)]);
    let g = Files::new("power-back", &[]);
    SEEN.set((f.timers(), g.timers())).unwrap();
    let taken = vec![press(When::View(Phase::Listening), 200, copy)];
    let s = f.setup(&Fake::at(seven() - 1), quiet(6500), taken);
    let r = run_setup(over_the_bell(s, Utt::says("che ore sono")));
    // Never on the screen, nor in the file at the end.
    assert!(snoozed(&r).iter().all(Vec::is_empty), "{:?}", snoozed(&r));
    assert!(Timers::load(&f.timers(), 600, 0.0).0.is_empty());

    let kept = Timers::load(&g.timers(), 600, seven() as f64).0.snoozed();
    let due: Vec<i64> = (kept.iter())
        .map(|s| (s.due_unix as i64 - seven()) / 60)
        .collect();
    assert_eq!(due, [10, 10]);
    let r = run_setup(g.setup(&Fake::at(seven() + 60), quiet(1500), vec![]));
    assert_eq!(
        snoozed(&r)[0].len(),
        2,
        "the screen says so after the restart"
    );
    let r = run_setup(g.setup(&Fake::at(seven() + 602), quiet(2500), vec![]));
    assert_eq!(rang(&r).last().unwrap().len(), 2);

    let f = Files::new("power-five", &[(7, 0, EVERY_DAY)]);
    let s = f.setup(&Fake::at(seven() - 1), quiet(6500), vec![]);
    run_setup(over_the_bell(s, Utt::says("altri cinque minuti")));
    let kept = Timers::load(&f.timers(), 600, seven() as f64).0.snoozed();
    assert_eq!(kept.len(), 1);
    assert_eq!((kept[0].due_unix as i64 - seven()) / 60, 5);
}

/// A conversation longer than the snooze: nothing rings over it, and the alarm rings again so many
/// minutes after its end.
#[test]
fn a_long_conversation_over_an_alarm() {
    let f = Files::new("long", &[(7, 0, EVERY_DAY)]);
    let fake = Fake::at(seven() - 1);
    // Eleven minutes pass while he listens.
    fake.set_right(2300, 660);
    let s = f.setup(&fake, quiet(9000), vec![]);
    let r = run_setup(over_the_bell(s, Utt::silent()));
    let listening = r.views.iter().position(|v| *v == Phase::Listening).unwrap();
    assert!(
        !r.views[listening..].contains(&Phase::Ringing),
        "{:?}",
        r.views
    );
    let again = snoozed(&r).pop().unwrap();
    assert_eq!((again.len(), (again[0].1 - seven()) / 60), (1, 21));
}

/// With nothing that rang "rimanda" is for Home Assistant, also a conversation later.
#[test]
fn snooze_with_nothing_that_rang() {
    let f = Files::new("nothing-rang", &[(7, 0, 0)]);
    let mut s = f.setup(&Fake::at(seven() - 1), quiet(15_000), vec![]);
    s.wakes = vec![(When::View(Phase::Ringing), 500), (When::Ms(10_000), 0)];
    let r = run_setup(s.utts(vec![Utt::says("che ore sono"), Utt::says("rimanda")]));
    assert!(snoozed(&r).is_empty(), "{:?}", r.views);
    assert_eq!(r.summary.detections_sent, 1, "{:?}", r.outcomes());
}

/// "Five more minutes" over a timer that rings: that one, by its name, and not the one that runs.
#[test]
fn a_timer_that_rang_goes_on() {
    let start = |event| press(When::Ms(0), 0, event);
    let mut s = Setup::new(
        quiet(9000),
        vec![
            start(|| UiEvent::TimerStart(2, Some("Pasta".into()))),
            start(|| UiEvent::TimerStart(3000, Some("Forno".into()))),
        ],
    );
    s = over_the_bell(s, Utt::says("aggiungi cinque minuti al timer"));
    let r = run_setup(s);
    assert_eq!(r.answers(), ["Pasta: ora mancano 05:00."]);
    let rows = r.ui.iter().rev().find_map(|c| match c {
        UiCommand::Timers(t) => Some(t.iter().map(|t| t.name.clone()).collect::<Vec<_>>()),
        _ => None,
    });
    assert_eq!(rows.unwrap(), ["Pasta", "Forno"]);
}

/// The alarms asked for and cancelled by their time.
#[test]
fn alarms_listed_and_cancelled_by_their_time() {
    let set = [
        (7, 0, EVERY_DAY),
        (7, 0, 0),
        (19, 30, EVERY_DAY),
        (6, 45, 0),
    ];
    let f = Files::new("by-time", &set);
    let evening = seven() - 9 * 3600;
    let (r, said) = said_at_home(
        &f,
        evening,
        &[
            "che sveglie ho",
            "cancella la sveglia delle sette",
            "cancella la sveglia delle sette e mezza",
            "cancella la sveglia delle otto",
        ],
    );
    assert_eq!(
        said,
        [
            "domani 06:45; 07:00 tutti i giorni; domani 07:00; 19:30 tutti i giorni.",
            "Tolta la sveglia delle 07:00.",
            "Salto la sveglia: domani 19:30. Solo per questa volta.",
            "Non c'è una sveglia alle 08:00.",
        ]
    );
    let left = alarms(&r);
    let left: Vec<_> = (left.iter())
        .map(|a| (a.time(), a.days, a.skip != 0))
        .collect();
    assert_eq!(
        left,
        [
            ("06:45".to_string(), 0, false),
            ("07:00".to_string(), EVERY_DAY, false),
            ("19:30".to_string(), EVERY_DAY, true),
        ]
    );
}

/// "Domani non svegliarmi": all those of the day after, one that rings once too; the day after
/// they ring. "Salta la prossima" takes them one at a time.
#[test]
fn alarms_skipped_by_voice() {
    let set = [(7, 0, EVERY_DAY), (7, 30, 0), (21, 0, EVERY_DAY)];
    let f = Files::new("tomorrow", &set);
    let evening = seven() - 9 * 3600 + 60;
    let (_, said) = said_at_home(
        &f,
        evening,
        &[
            "salta la prossima sveglia",
            "domani non svegliarmi",
            "domani non svegliarmi",
        ],
    );
    assert_eq!(
        said,
        [
            "Salto la sveglia: domani 07:00. Solo per questa volta.",
            "Niente sveglia: domani 07:30, domani 21:00.",
            "Domani non suona nessuna sveglia.",
        ]
    );
    let r = run_setup(f.setup(&Fake::at(seven() - 1), quiet(2500), vec![]));
    assert!(rang(&r).is_empty() && passed(&r).is_empty());
    let r = run_setup(f.setup(&Fake::at(seven() + 86_400 - 1), quiet(2500), vec![]));
    assert_eq!(rang(&r), [["07:00"]]);
}

/// Said at six in the morning, today's alarm rings all the same: by voice and by the agent.
#[test]
fn tomorrow_said_before_today_s_alarm() {
    let f = Files::new("at-six", &[(7, 0, EVERY_DAY)]);
    let (_, said) = said_at_home(&f, seven() - 3600, &["domani non svegliarmi"]);
    assert_eq!(said, ["Niente sveglia: domani 07:00."]);
    let r = run_setup(f.setup(&Fake::at(seven() - 1), quiet(2500), vec![]));
    assert_eq!(rang(&r), [["07:00"]]);

    let f = Files::new("at-six-agent", &[(7, 0, EVERY_DAY), (8, 0, EVERY_DAY)]);
    let mut s = f.setup(&Fake::at(seven() - 3600), quiet(2500), vec![]);
    asked_by_the_brain(&mut s, vec![(1000, Ask::SkipTomorrow)]);
    let tomorrow = home_companion::usage::local_day(seven() + 86_400);
    let skipped = |t: &str| json!({"done": "skipped", "time": t, "date": tomorrow});
    let all = json!({"all": [skipped("07:00"), skipped("08:00")]});
    assert_eq!(told(&run_setup(s)), [all]);
}

/// One that is to ring again is the next: skipped, or cancelled, it goes and the others stay.
#[test]
fn a_snoozed_alarm_is_the_next_one() {
    for what in [
        "salta la prossima sveglia",
        "annulla la sveglia",
        "cancella la sveglia delle sette",
    ] {
        let f = Files::new("snoozed-next", &[(7, 0, EVERY_DAY)]);
        let mut t = Timers::load(&f.timers(), 600, 0.0).0;
        t.snooze_alarm("07:00".into(), 600, seven() as f64);
        drop(t);
        assert_eq!(Alarms::load(&f.alarms()).due(seven(), 300).rings.len(), 1);
        let (r, said) = said_at_home(&f, seven() + 60, &[what]);
        assert_eq!(said, ["Tolta la sveglia delle 07:00."], "{what}");
        assert!(snoozed(&r).last().unwrap().is_empty());
        assert_eq!(Alarms::load(&f.alarms()).list()[0].skip, 0);
    }
}

/// The brain's questions, each so many ms after the start of the test.
fn asked_by_the_brain(s: &mut Setup, asks: Vec<(u64, Ask)>) {
    s.brain = Some(Box::new(move |tx| {
        std::thread::spawn(move || {
            let start = Instant::now();
            for (id, (ms, ask)) in asks.into_iter().enumerate() {
                std::thread::sleep(Duration::from_millis(ms).saturating_sub(start.elapsed()));
                let _ = tx.send(CoreEvent::Ask(id as i64, ask));
            }
        });
        Box::new(Nobody)
    }));
}

/// A brain that takes everything and answers nothing.
struct Nobody;

impl home_companion::brain_link::BrainPort for Nobody {
    fn send(&self, _: Value) {}
}

fn told(r: &Run) -> Vec<Value> {
    let all = r.port("alarms.result");
    all.iter().map(|v| v["result"].clone()).collect()
}

/// The tool `alarms` of Home Assistant's agent: what is there, one cancelled by its very time, the
/// next one skipped, and what cannot be done.
#[test]
fn the_agent_and_the_alarms() {
    let set = [(7, 0, EVERY_DAY), (19, 30, 0)];
    let f = Files::new("agent", &set);
    let evening = seven() - 9 * 3600;
    let mut s = f.setup(&Fake::at(evening), quiet(3500), vec![]);
    let asks = [
        Ask::List,
        Ask::Cancel(7, 30),
        Ask::Cancel(19, 30),
        Ask::SkipNext,
        Ask::Cancel(7, 0),
        Ask::List,
        Ask::Snooze(Some(20)),
    ];
    asked_by_the_brain(&mut s, asks.into_iter().map(|a| (1500, a)).collect());
    let r = run_setup(s);
    let day = |n: i64| home_companion::usage::local_day(seven() + n * 86_400);
    let daily = json!({"time": "07:00", "days": 127, "next": day(0)});
    let once = json!({"time": "19:30", "days": 0, "next": day(0)});
    let skips = json!({"time": "07:00", "days": 127, "next": day(1), "skips": day(0)});
    assert_eq!(
        told(&r),
        [
            json!({"alarms": [daily, once]}),
            // Not the evening's: the agent knows what was said.
            json!({"error": "no_alarm", "alarms": [daily, once]}),
            json!({"done": "gone", "time": "19:30", "date": day(0)}),
            json!({"done": "skipped", "time": "07:00", "date": day(0)}),
            json!({"done": "already_skipped", "time": "07:00", "date": day(0)}),
            json!({"alarms": [skips]}),
            json!({"error": "nothing_rang"}),
        ]
    );
}

/// "Twenty more minutes" over the bell is for Home Assistant: while it thinks the agent asks, and
/// what rang is still known. Not any more once the conversation is over.
#[test]
fn the_agent_snoozes_what_rang() {
    let f = Files::new("agent-snooze", &[(7, 0, EVERY_DAY)]);
    let s = f.setup(&Fake::at(seven() - 1), quiet(11_000), vec![]);
    let mut s = over_the_bell(s, Utt::says("altri venti minuti"));
    s.think_timeout = Some(Duration::from_secs(4));
    asked_by_the_brain(&mut s, vec![(5000, Ask::Snooze(Some(20)))]);
    let r = run_setup(s);
    assert_eq!(told(&r), [json!({"snoozed_minutes": 20})], "{:?}", r.views);
    let again = snoozed(&r).pop().unwrap();
    assert_eq!(again.len(), 1, "once");
    assert_eq!((again[0].0, (again[0].1 - seven()) / 60), ("07:00", 20));

    let f = Files::new("agent-late", &[(7, 0, EVERY_DAY)]);
    let s = f.setup(&Fake::at(seven() - 1), quiet(12_000), vec![]);
    let mut s = over_the_bell(s, Utt::says("che ore sono"));
    asked_by_the_brain(&mut s, vec![(11_000, Ask::Snooze(Some(20)))]);
    let r = run_setup(s);
    assert_eq!(told(&r), [json!({"error": "nothing_rang"})]);
    assert!(snoozed(&r).is_empty());
}

/// "I'm awake" to the agent: over, whatever it says afterwards. With nothing that rang, or only a
/// timer, there is nothing to stop; reading the alarms stops none.
#[test]
fn the_agent_stops_what_rang() {
    let run = |name, set: &[(u8, u8, u8)], ask| {
        let f = Files::new(name, set);
        if set.is_empty() {
            let mut t = Timers::load(&f.timers(), 600, seven() as f64).0;
            t.start_local(None, 1, seven() as f64 - 1.0);
        }
        let s = f.setup(&Fake::at(seven() - 1), quiet(11_000), vec![]);
        let mut s = over_the_bell(s, Utt::says("sono sveglio"));
        s.think_timeout = Some(Duration::from_secs(4));
        asked_by_the_brain(&mut s, vec![(5000, ask)]);
        let r = run_setup(s);
        let again = snoozed(&r).pop().unwrap_or_default().len();
        (told(&r).pop().unwrap(), again)
    };
    let one = [(7, 0, EVERY_DAY)];
    let stopped = json!({"done": "stopped", "time": "07:00"});
    assert_eq!(run("agent-stop", &one, Ask::Stop), (stopped, 0));
    let nothing = json!({"error": "nothing_rang"});
    assert_eq!(run("agent-stop-timer", &[], Ask::Stop), (nothing, 0));
    assert_eq!(run("agent-list", &one, Ask::List).1, 1);
}

/// A house command said over the bell and done by the brain itself, then its answer, or none.
#[test]
fn a_house_command_done_keeps_it_stopped() {
    let f = Files::new("house", &[(7, 0, EVERY_DAY)]);
    let s = f.setup(&Fake::at(seven() - 1), quiet(9000), vec![]);
    let mut s = over_the_bell(s, Utt::says("accendi la luce"));
    s.brain = Some(Box::new(|tx| {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5000));
            // The conversation of the run's first wake word.
            let _ = tx.send(CoreEvent::Ui(UiEvent::SentenceDone(1)));
        });
        Box::new(Nobody)
    }));
    let r = run_setup(s);
    assert!(snoozed(&r).is_empty(), "{:?}", r.outcomes());
}

/// "+1 minute" on what rings: each timer again, by its own name.
#[test]
fn timers_that_ring_together_have_one_more_minute_each() {
    let presses = vec![
        press(When::View(Phase::Home), 100, || {
            UiEvent::TimerStart(2, Some("Pasta".into()))
        }),
        press(When::Ms(0), 0, || {
            UiEvent::TimerStart(2, Some("Eggs".into()))
        }),
        press(When::View(Phase::Ringing), 1500, snooze),
    ];
    let r = run_setup(Setup::new(quiet(6000), presses));
    let last = r.ui.iter().rev().find_map(|c| match c {
        UiCommand::Timers(t) => Some(t.iter().map(|t| t.name.as_str()).collect::<Vec<_>>()),
        _ => None,
    });
    let mut last = last.unwrap();
    last.sort();
    assert_eq!(last, ["Eggs", "Pasta"]);
    assert!(snoozed(&r).is_empty());
}

/// The file of the version before, whose program was started again over seven: through the core.
#[test]
fn an_update_over_the_minute_of_an_alarm_does_not_silence_it() {
    let f = Files::new("update", &[(7, 0, 0)]);
    let text = std::fs::read_to_string(f.alarms()).unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v[0].as_object_mut().unwrap().remove("since").unwrap();
    std::fs::write(f.alarms(), v.to_string()).unwrap();
    let at = std::time::UNIX_EPOCH + Duration::from_secs(seven() as u64 - 3600);
    let file = std::fs::File::options()
        .write(true)
        .open(f.alarms())
        .unwrap();
    file.set_modified(at).unwrap();
    let r = run_setup(f.setup(&Fake::at(seven() + 70), quiet(1500), vec![]));
    assert_eq!(rang(&r), [["07:00"]]);
}

/// No network for the four minutes and a clock two days behind; then the network comes, and the
/// alarm of an hour later is still there.
#[test]
fn a_clock_behind_for_long_does_not_take_an_alarm_away() {
    let f = Files::new("behind", &[(7, 0, 0)]);
    let c = Fake::at(seven() - 3600 - 2 * 86400).unsettled();
    c.set_right(1500, 2 * 86400);
    let sure = c.settled.clone();
    let mut s = f.setup(&c, quiet(3500), vec![]);
    let clock = s.clock.take().unwrap();
    s.clock = Some(Clock::new(move || clock.now(), || true).sure_when(move || sure.load(SeqCst)));
    let r = run_setup(s);
    assert!(rang(&r).is_empty() && passed(&r).is_empty());
    let r = run_setup(f.setup(&Fake::at(seven()), quiet(1500), vec![]));
    assert_eq!(rang(&r), [["07:00"]]);
}

/// The bell of an alarm begins soft and rises to its volume, which is not the lowest step the
/// device was left at; then its words. A timer, after it, sounds as the device does.
#[test]
fn the_bell_of_an_alarm_rises() {
    let presses = vec![
        press(When::View(Phase::Ringing), 9500, stop),
        press(When::Ms(300), 0, || UiEvent::TimerStart(1, None)),
    ];
    let f = Files::new("rises", &[(7, 0, 0)]);
    let mut s = f.setup(&Fake::at(seven() - 1), quiet(15500), presses);
    s.volume = Some(5);
    s.alarm_rise = std::time::Duration::from_secs(4);
    s.voice = true;
    let r = run_setup(s);
    let bells = &r.summary.bells;
    let n = bells
        .iter()
        .position(|b| b.1 == 0.0)
        .expect("it never rose");
    assert!(
        n >= 2 && bells[0].1 > -18.5 && bells[0].1 < -17.0,
        "{bells:?}"
    );
    assert!(bells[..=n].windows(2).all(|w| w[0].1 < w[1].1), "{bells:?}");
    assert!(bells[..=n].iter().all(|b| b.0 == 50), "{bells:?}");
    assert_eq!(bells.last(), Some(&(5, 0.0)), "the timer: {bells:?}");
    // The words of the alarm, once; then the timer's.
    assert_eq!(r.said.len(), 2, "{:?}", r.said);
}

/// Not rising, by choice: the words, then the whole bell. A volume above the least stays.
#[test]
fn a_bell_that_does_not_rise() {
    let f = Files::new("flat", &[(7, 0, 0)]);
    home_companion::settings::Settings::in_dir(&f.0).save_alarms(Manner {
        rising: false,
        ..Default::default()
    });
    let presses = vec![press(When::View(Phase::Ringing), 1500, stop)];
    let mut s = f.setup(&Fake::at(seven() - 1), quiet(4000), presses);
    s.volume = Some(80);
    s.alarm_rise = std::time::Duration::from_secs(4);
    s.state_dir = Some(f.0.clone());
    assert_eq!(run_setup(s).summary.bells, [(80, 0.0)]);
}

/// Vol- while it rings is the alarm's: softer at once, shown on the bar, and the volume chosen is
/// back after it. A timer that rang already goes over to the alarm's volume.
#[test]
fn the_volume_keys_are_the_alarms_while_it_rings() {
    let f = Files::new("keys", &[(7, 0, 0)]);
    let clock = Fake::at(seven() - 4);
    let since = clock.since.clone();
    let presses = vec![
        press(When::View(Phase::Home), 0, || UiEvent::TimerStart(1, None)),
        press(When::View(Phase::Ringing), 9000, stop),
    ];
    let mut s = f.setup(&clock, quiet(12500), presses);
    s.volume = Some(20);
    s.alarm_rise = Duration::from_secs(30);
    // The key, while the alarm rises.
    s.brain = Some(Box::new(move |core| {
        std::thread::spawn(move || {
            while since.get().is_none_or(|t| t.elapsed().as_secs() < 7) {
                std::thread::sleep(Duration::from_millis(20));
            }
            let down = VolumeRequest::Step {
                dir: -1,
                repeat: false,
            };
            core.send(CoreEvent::Volume(down)).unwrap();
        });
        Box::new(FakeBrain::default())
    }));
    let r = run_setup(s);
    let levels: Vec<u8> = r.summary.bells.iter().map(|b| b.0).collect();
    assert_eq!(levels.first(), Some(&20), "{levels:?}");
    assert!(levels.contains(&50), "{levels:?}");
    assert_eq!(levels.last(), Some(&45), "{levels:?}");
    let bars: Vec<(bool, u8)> = (r.ui.iter())
        .filter_map(|c| match c {
            UiCommand::Volume(p) => Some((true, *p)),
            UiCommand::VolumeNow(p) => Some((false, *p)),
            _ => None,
        })
        .collect();
    assert_eq!(bars, [(false, 20), (true, 45), (false, 20)]);
}

/// The mixer does not hold back the alarm as it does the rest: it is as loud as its volume.
#[test]
fn the_mixer_holds_back_the_rest_and_not_the_alarm() {
    let peak = |volume| {
        let f = Files::new(&format!("mix{volume}"), &[(7, 0, 0)]);
        let presses = vec![press(When::View(Phase::Ringing), 2000, stop)];
        let mut s = f.setup(&Fake::at(seven() - 1), quiet(4500), presses);
        s.volume = Some(volume);
        run_setup(s).loudest
    };
    let (low, high) = (peak(5), peak(50));
    assert!(
        high > 0.2 && (low / high - 1.0).abs() < 0.05,
        "{low} {high}"
    );
}

/// A step of a recipe is being read for a long while as seven comes: the alarm rings then, not
/// after it, and the step is not said again.
#[test]
fn an_alarm_cuts_a_recipes_step() {
    const STEP: &str = "Tostate il riso.";
    let f = Files::new("recipe", &[(7, 0, 0)]);
    let presses = vec![
        press(When::View(Phase::Home), 0, || UiEvent::RecipeState {
            open: true,
            timer: false,
        }),
        press(When::Ms(100), 0, || UiEvent::RecipeSay {
            words: STEP.into(),
            step: true,
        }),
    ];
    let mut s = f.setup(&Fake::at(seven() - 3), quiet(7000), presses);
    s.voice = true;
    s.speech = Some(Duration::from_secs(20));
    let r = run_setup(s);
    assert_eq!(rang(&r), [["07:00"]]);
    let views: Vec<Phase> = (r.views.iter().copied())
        .filter(|v| matches!(v, Phase::Speaking | Phase::Ringing))
        .collect();
    assert_eq!(views[..2], [Phase::Speaking, Phase::Ringing]);
    assert_eq!(r.said.iter().filter(|w| *w == STEP).count(), 1);
}
