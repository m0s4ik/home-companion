// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Timers and alarms that ring through the core.

mod common;

use std::time::Duration;

use common::*;
use home_companion::core::{CoreEvent, Phase, UiCommand, UiEvent};
use wyoming::fake_ha::{Scenario, Step};

/// Home Assistant connected for `ms`, nothing said.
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

/// The views from the first ringing one on.
fn since_ringing(r: &Run) -> &[Phase] {
    let i = r.views.iter().position(|p| *p == Phase::Ringing);
    &r.views[i.unwrap_or_else(|| panic!("it never rang: {:?}", r.views))..]
}

/// The alarms the screen was told nobody stopped.
fn missed(r: &Run) -> Vec<String> {
    r.ui.iter()
        .filter_map(|c| match c {
            UiCommand::AlarmMissed(t) => Some(t.clone()),
            _ => None,
        })
        .collect()
}

/// Without a voice (Home Assistant not linked yet) the bell is all there is.
#[test]
fn a_timer_rings_its_bell_without_a_voice() {
    let start = press(When::View(Phase::Home), 100, || {
        UiEvent::TimerStart(1, None)
    });
    let r = run_setup(Setup::new(quiet(6000), vec![start]));
    // The bell played out, so the ringing is over.
    assert!(
        since_ringing(&r).starts_with(&[Phase::Ringing, Phase::Home]),
        "{:?}",
        r.views
    );
}

#[test]
fn an_alarm_nobody_stops_rings_past_its_first_bells() {
    let r = run_setup(Setup::new(quiet(6000), vec![]).alarm());
    assert!(
        !since_ringing(&r).contains(&Phase::Home),
        "two bells and it was over: {:?}",
        r.views
    );
    assert!(missed(&r).is_empty());
}

#[test]
fn an_alarm_rings_to_its_end_and_leaves_a_card() {
    let mut s = Setup::new(quiet(8000), vec![]).alarm();
    s.alarm_ring = Some(std::time::Duration::from_secs(3));
    let r = run_setup(s);
    assert!(
        since_ringing(&r).contains(&Phase::Home),
        "it never ends: {:?}",
        r.views
    );
    let m = missed(&r);
    assert_eq!(m.len(), 1);
    assert_eq!((m[0].len(), &m[0][2..3]), (5, ":"), "its time: {m:?}");
}

#[test]
fn a_stopped_alarm_leaves_no_card() {
    let press = press(When::View(Phase::Ringing), 1000, stop);
    let mut s = Setup::new(quiet(6000), vec![press]).alarm();
    s.alarm_ring = Some(std::time::Duration::from_secs(3));
    let r = run_setup(s);
    assert!(
        since_ringing(&r).contains(&Phase::Home),
        "the stop ended it: {:?}",
        r.views
    );
    assert!(missed(&r).is_empty());
}

/// A timer of Home Assistant's paused here, which it cannot be told: its end there rings nothing,
/// nor after the program starts again. One left alone does ring.
#[test]
fn a_timer_paused_here_does_not_ring_when_home_assistant_says() {
    let dir = std::env::temp_dir().join(format!("home-companion-paused-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let started = |id: &str| {
        Step::TimerStarted(wyoming::TimerStarted {
            id: id.into(),
            total_seconds: 30,
            name: Some(id.into()),
            start_hours: None,
            start_minutes: None,
            start_seconds: Some(30),
        })
    };
    let ends = |id: &str| Step::TimerFinished { id: id.into() };
    let run = |steps: Vec<Step>, presses: Vec<Press>| {
        let mut s = quiet(500);
        s.steps.splice(2..2, steps);
        let mut s = Setup::new(s, presses);
        s.timers = Some(dir.join("timers.json"));
        run_setup(s)
    };
    let pause = press(When::View(Phase::Home), 500, || {
        UiEvent::TimerPause("Pasta".into())
    });
    let wait = Step::Sleep { ms: 1500 };
    let r = run(vec![started("Pasta"), wait, ends("Pasta")], vec![pause]);
    assert!(r.summary.rung.is_empty(), "{:?}", r.summary.rung);
    let r = run(vec![ends("Pasta")], vec![]);
    assert!(r.summary.rung.is_empty(), "{:?}", r.summary.rung);
    let shown = r.ui.iter().rev().find_map(|c| match c {
        UiCommand::Timers(t) => t.first().map(|t| t.paused),
        _ => None,
    });
    assert_eq!(shown, Some(true), "still there, paused");
    let r = run(vec![started("Eggs"), ends("Eggs")], vec![]);
    assert_eq!(r.summary.rung, ["Eggs"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// More time, a pause and going on by voice: of the timer that rings first, or of one by name; the
/// brain's tool does the same and is told how much is left.
#[test]
fn timers_changed_by_voice() {
    let start = |ms, event| press(When::Ms(ms), 0, event);
    let mut s = Setup::new(
        quiet(22_000),
        vec![
            start(0, || UiEvent::TimerStart(600, Some("Pasta".into()))),
            start(0, || UiEvent::TimerStart(300, None)),
        ],
    )
    .utts(vec![
        Utt::says("aggiungi dieci minuti al timer"),
        Utt::says("metti in pausa il timer della pasta"),
        Utt::says("riprendi il timer del forno"),
    ]);
    s.voice = true;
    s.wakes = vec![(When::View(Phase::Home), 100); 3];
    s.brain = Some(Box::new(|tx| {
        std::thread::spawn(move || {
            use home_companion::{alarm_asks::Ask, timers::Change};
            std::thread::sleep(Duration::from_millis(17_000));
            for (id, ask) in [
                (1, Ask::Timer(Change::Take(3600), Some("pasta".into()))),
                (2, Ask::Timer(Change::Resume, None)),
                (3, Ask::Timer(Change::Pause, Some("Rice".into()))),
            ] {
                let _ = tx.send(CoreEvent::Ask(id, ask));
            }
        });
        Box::new(Nobody)
    }));
    let r = run_setup(s);
    let said = r.answers();
    assert_eq!(said.len(), 3, "{said:?}");
    assert!(said[0].starts_with("Timer: ora mancano 14:"), "{said:?}");
    assert!(
        said[1].starts_with("Pasta in pausa, mancano 09:"),
        "{said:?}"
    );
    assert_eq!(said[2], "Non c'è un timer «Forno».");
    assert!(r.said[0].contains("14 minuti e"), "{:?}", r.said);
    assert_eq!(r.summary.detections_sent, 0, "nothing for Home Assistant");
    let told = r.port("alarms.result");
    let of = |id: usize| told[id - 1]["result"].clone();
    assert_eq!(
        of(1),
        serde_json::json!({"name": "Pasta", "left_s": 5, "paused": true})
    );
    assert_eq!(
        (&of(2)["name"], &of(2)["paused"]),
        (&"Pasta".into(), &false.into())
    );
    assert_eq!(of(3), serde_json::json!({"error": "no_timer"}));
}

/// A brain that takes everything and answers nothing.
struct Nobody;

impl home_companion::brain_link::BrainPort for Nobody {
    fn send(&self, _: serde_json::Value) {}
}

/// The program starts again (a crash, an update, the power) while an alarm rings: it goes on for
/// the time left, and one whose time is up meanwhile leaves its card.
#[test]
fn an_alarm_rings_on_after_a_restart() {
    use std::time::Duration;
    let dir = std::env::temp_dir().join(format!("home-companion-ring-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let setup = |ms: u64, ring: u64| {
        let mut s = Setup::new(quiet(ms), vec![]);
        s.alarm_ring = Some(Duration::from_secs(ring));
        s.timers = Some(dir.join("timers.json"));
        s
    };
    let r = run_setup(setup(2500, 12).alarm());
    assert!(!since_ringing(&r).contains(&Phase::Home), "{:?}", r.views);
    // Again, with no alarm due: the one that was ringing, to its end and not from the start.
    let t = std::time::Instant::now();
    let r = run_setup(setup(12_000, 60));
    let took = t.elapsed();
    assert!(since_ringing(&r).contains(&Phase::Home), "{:?}", r.views);
    let kinds: Vec<&str> =
        r.ui.iter()
            .filter_map(|c| match c {
                UiCommand::Messages(m) => m.first().map(|m| m.1.as_str()),
                _ => None,
            })
            .collect();
    assert!(!kinds.is_empty() && kinds.iter().all(|k| *k == "alarm"));
    assert_eq!(missed(&r).len(), 1, "after {took:?}");
    // Its card was told: not a second time.
    let r = run_setup(setup(1500, 60));
    assert!(!r.views.contains(&Phase::Ringing), "{:?}", r.views);
    assert!(missed(&r).is_empty());

    // Its time was up while the program was not running.
    let r = run_setup(setup(1500, 2).alarm());
    assert!(!since_ringing(&r).contains(&Phase::Home), "{:?}", r.views);
    std::thread::sleep(Duration::from_secs(2));
    let r = run_setup(setup(1500, 60));
    assert!(!r.views.contains(&Phase::Ringing), "{:?}", r.views);
    assert_eq!(missed(&r).len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}
