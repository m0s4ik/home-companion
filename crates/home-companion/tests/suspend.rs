// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Settings → Suspend through the core, in the dry run (nothing sleeps): a test of its own
//! process, since the dry run is asked in the environment.

mod common;

use common::*;
use home_companion::core::{Phase, UiCommand, UiEvent};
use home_companion::timers::now_unix;
use wyoming::fake_ha::{Scenario, Step};

/// An alarm set, and no timer: the RTC wakes the device ten seconds before the alarm.
#[test]
fn the_device_sleeps_until_shortly_before_the_next_alarm() {
    // SAFETY: the only test of this process, before any thread is started.
    unsafe { std::env::set_var("HOME_COMPANION_SUSPEND_DRY_RUN", "1") };
    let before = now_unix();
    // On a whole minute, about two hours away.
    let rings = (before as i64 / 60 + 120) * 60;
    let mut setup = Setup::new(
        Scenario {
            ping: false,
            steps: vec![
                Step::Connect,
                Step::RunSatellite,
                Step::Sleep { ms: 3500 },
                Step::Disconnect,
            ],
        },
        vec![press(When::View(Phase::Home), 100, || UiEvent::Suspend)],
    );
    setup.alarm_at = Some(rings);
    let r = run_setup(setup);
    let after = now_unix();
    assert!(r.ui.contains(&UiCommand::Suspending) && r.ui.contains(&UiCommand::Resumed));
    let [Some(rtc)] = r.summary.suspends[..] else {
        panic!("no RTC alarm: {:?}", r.summary.suspends);
    };
    // Asked somewhere between `before` and `after`, and rounded down to a second.
    let wakes = rings as f64 - 10.0;
    let (min, max) = (wakes - after - 1.0, wakes - before);
    assert!((min..=max).contains(&(rtc as f64)), "{rtc}: {min} to {max}");
}
