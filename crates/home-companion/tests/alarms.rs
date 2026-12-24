// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Timers and alarms that ring through the core.

mod common;

use common::*;
use home_companion::core::{Phase, UiCommand, UiEvent};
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
