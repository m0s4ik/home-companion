// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Repeating reminders across the change of the clocks: a test of its own process, since the
//! time zone is the process's.

use brain::{clock, jobs};
use rusqlite::Connection;

/// The next time of a reminder due at `due`, after a pass of the scheduler at `at`.
fn next(due: i64, repeat: &str, at: i64) -> i64 {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(jobs::SCHEMA).unwrap();
    jobs::add(&db, due, repeat, "pills", "card", "voice", 0).unwrap();
    jobs::pass(&db, at, false, 120, true).unwrap();
    let p = jobs::pending(&db).unwrap();
    assert_eq!(p.len(), 1);
    p[0].due_at
}

#[test]
fn a_repeating_reminder_keeps_its_local_time_across_the_change_of_the_clocks() {
    // SAFETY: the only test of this process, before anything reads the time zone.
    unsafe { std::env::set_var("TZ", "Europe/Rome") };
    let t = |s: &str| clock::parse_rfc3339(s).unwrap();
    let day = 86400;
    // The clocks go forward in the night after the 28th of March 2026…
    let spring = t("2026-03-28T08:00:00+01:00");
    assert_eq!(
        next(spring, "daily", spring),
        t("2026-03-29T08:00:00+02:00")
    );
    assert_eq!(
        next(spring, "weekly", spring),
        t("2026-04-04T08:00:00+02:00")
    );
    // … and back in the one after the 24th of October.
    let autumn = t("2026-10-24T08:00:00+02:00");
    assert_eq!(
        next(autumn, "daily", autumn),
        t("2026-10-25T08:00:00+01:00")
    );
    assert_eq!(
        next(autumn, "weekly", autumn),
        t("2026-10-31T08:00:00+01:00")
    );
    // Any other day, and a device that was off for three days across the change.
    assert_eq!(
        next(spring + 30 * day, "daily", spring + 30 * day),
        spring + 31 * day
    );
    assert_eq!(
        next(spring, "daily", spring + 3 * day),
        t("2026-04-01T08:00:00+02:00")
    );
    // 02:30 does not exist on the 29th of March: the day after, still at 02:30.
    let night = t("2026-03-28T02:30:00+01:00");
    assert_eq!(next(night, "daily", night), t("2026-03-30T02:30:00+02:00"));
}
