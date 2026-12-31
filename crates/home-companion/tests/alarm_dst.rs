// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The instant an alarm rings across the change of the clocks: a test of its own process, since
//! the time zone is the process's.

use home_companion::alarms::{Alarms, EVERY_DAY, Now, Quiet};

#[test]
fn an_alarm_rings_at_its_local_time_across_the_change_of_the_clocks() {
    // SAFETY: the only test of this process, before anything reads the time zone.
    unsafe { std::env::set_var("TZ", "Europe/Rome") };
    let mut a = Alarms::in_memory();
    a.add(7, 0, EVERY_DAY);
    // 2026-03-28 23:00 CET: the clocks go forward in the night, 07:00 CEST is 7 hours away.
    let spring = 1_774_735_200;
    assert_eq!(Now::at(spring).hour, 23);
    assert_eq!(a.next_ring(spring), Some(spring + 7 * 3600));
    // 2026-10-24 23:00 CEST: they go back, 07:00 CET is 9 hours away.
    let autumn = 1_792_875_600;
    assert_eq!(Now::at(autumn).hour, 23);
    assert_eq!(a.next_ring(autumn), Some(autumn + 9 * 3600));
    // Its own minute has rung already: tomorrow's.
    let ring = spring + 7 * 3600;
    assert_eq!(a.next_ring(ring + 5), Some(ring + 86400));

    // 02:30 does not exist on the night of March: 03:30 is as long after midnight.
    let mut night = Alarms::in_memory();
    night.add(2, 30, EVERY_DAY);
    assert_eq!(night.due(spring, 300), Default::default());
    let skipped = spring + 3 * 3600 + 1800;
    assert_eq!(night.next_ring(spring), Some(skipped));
    assert_eq!((Now::at(skipped).hour, Now::at(skipped).minute), (3, 30));
    assert_eq!(night.due(skipped - 1, 300), Default::default());
    assert_eq!(night.due(skipped, 300).rings.len(), 1);
    // The next night it is itself again.
    let next = night.next_ring(skipped).unwrap();
    assert_eq!((Now::at(next).hour, Now::at(next).minute), (2, 30));
    // In October 02:30 comes twice: it rings the first time only.
    let mut night = Alarms::in_memory();
    night.add(2, 30, EVERY_DAY);
    night.due(autumn, 300);
    let first = autumn + 3 * 3600 + 1800;
    assert_eq!(night.due(first, 300).rings.len(), 1);
    assert_eq!(Now::at(first + 3600).hour, 2, "shown again");
    assert_eq!(night.due(first + 3600, 300), Default::default());
    assert_eq!(night.next_ring(first), Some(first + 25 * 3600));

    // Skipped on the nights the clocks change: that time only, whatever it is called, and once.
    for (evening, hours) in [(spring, 3), (autumn, 3)] {
        let mut night = Alarms::in_memory();
        let id = night.add(2, 30, EVERY_DAY);
        let seven = night.add(7, 0, EVERY_DAY);
        night.due(evening, 300);
        let at = evening + hours * 3600 + 1800;
        let skips = |q| matches!(q, Some(Quiet::Skips(..)));
        assert!(skips(night.quiet(id, evening)) && skips(night.quiet(seven, evening)));
        assert_eq!(night.list()[0].skipped(evening), Some(at));
        // Looked at every half hour until noon: nothing, and nothing missed.
        for t in (evening..evening + 13 * 3600).step_by(1800) {
            let d = night.due(t, 300);
            assert!(
                d.rings.is_empty() && d.missed.is_empty(),
                "{:?}",
                Now::at(t)
            );
        }
        let next = night.next_ring(evening + 13 * 3600).unwrap();
        assert_eq!((Now::at(next).hour, Now::at(next).minute), (2, 30));
        assert_eq!(night.due(next, 300).rings.len(), 1);
    }

    // Its days only: Sunday's alarm on a Sunday evening is a week away.
    let mut sunday = Alarms::in_memory();
    sunday.add(7, 0, 1 << 6);
    assert_eq!(sunday.next_ring(ring + 5), Some(ring + 7 * 86400));

    // Dublin says that its winter, not its summer, is the special time: 01:30 of the same night of
    // March, skipped too, is 02:30 and not half past midnight.
    // SAFETY: as above.
    unsafe {
        std::env::set_var("TZ", "Europe/Dublin");
        tzset();
    }
    let mut night = Alarms::in_memory();
    night.add(1, 30, EVERY_DAY);
    let ring = night.next_ring(spring).unwrap();
    assert_eq!((Now::at(ring).hour, Now::at(ring).minute), (2, 30));
}

unsafe extern "C" {
    fn tzset();
}
