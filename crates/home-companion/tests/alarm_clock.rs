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
use home_companion::alarms::{Alarms, EVERY_DAY};
use home_companion::clock::Clock;
use home_companion::core::{Phase, UiCommand};
use home_companion::timers::Timers;
use wyoming::fake_ha::{Scenario, Step};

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
