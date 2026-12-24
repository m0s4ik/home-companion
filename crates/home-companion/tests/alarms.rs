// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Timers and alarms that ring through the core.

mod common;

use common::*;
use home_companion::core::{Phase, UiEvent};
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
