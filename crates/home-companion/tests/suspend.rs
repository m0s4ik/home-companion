// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Settings → Advanced → Suspend through the core, in the dry run (nothing sleeps): a test of its own
//! process, since the dry run is asked in the environment.

mod common;

use common::*;
use home_companion::core::{Phase, UiCommand, UiEvent};
use home_companion::timers::now_unix;
use wyoming::fake_ha::{Scenario, Step};

/// An alarm set, and no timer: the RTC wakes the device ten seconds before the alarm, or before a
/// reminder that comes first.
#[test]
fn the_device_sleeps_until_shortly_before_the_next_alarm() {
    // SAFETY: the only test of this process, before any thread is started.
    unsafe { std::env::set_var("HOME_COMPANION_SUSPEND_DRY_RUN", "1") };
    let suspend = press(When::View(Phase::Home), 100, || UiEvent::Suspend);
    sleeps(vec![suspend], 7200);
    let reminder = press(When::View(Phase::Home), 0, || {
        UiEvent::NextReminder(Some(now_unix() as i64 + 3600))
    });
    let then = press(When::Ms(100), 0, || UiEvent::Suspend);
    sleeps(vec![reminder, then], 3600);
}

/// The alarm is about two hours away; the device wakes for what comes in `next` seconds.
fn sleeps(presses: Vec<Press>, next: i64) {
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
        presses,
    );
    setup.alarm_at = Some(rings);
    let r = run_setup(setup);
    let after = now_unix();
    assert!(r.ui.contains(&UiCommand::Suspending) && r.ui.contains(&UiCommand::Resumed));
    let [Some(rtc)] = r.summary.suspends[..] else {
        panic!("no RTC alarm: {:?}", r.summary.suspends);
    };
    // Asked somewhere between `before` and `after`, and rounded down to a second.
    let (min, max) = if next == 7200 {
        let wakes = rings as f64 - 10.0;
        (wakes - after - 1.0, wakes - before)
    } else {
        (
            next as f64 - 10.0 - (after - before) - 2.0,
            next as f64 - 10.0,
        )
    };
    assert!((min..=max).contains(&(rtc as f64)), "{rtc}: {min} to {max}");
}
