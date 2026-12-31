// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The whole device to sleep (Settings → Advanced → Suspend, Andrea, 2026-11-04): a system suspend
//! (s2idle, the only mode of the ThinkSmart View's kernel: under 0.5 W). Vol+ or Vol− wakes it,
//! and so does the RTC: if a timer or a reminder is pending or an alarm is on, an RTC alarm is set
//! shortly before the first of them, so it still rings. Touch does not wake it, and nothing is heard while it sleeps.
//!
//! The body writes `/sys/power/state` and `/sys/class/rtc/rtc0/wakealarm` itself, as user
//! `home-companion` without polkit or sudo: packaging/home-companion.service gives group `home-companion` write access to both
//! at start (`ExecStartPre=+`, like the CPU governors). `HOME_COMPANION_SUSPEND_DRY_RUN=1` checks that
//! both can be opened for writing and logs what would be written, without writing.
//!
//! The PMIC's RTC is not on the epoch (it counts from its own zero), so the alarm is written
//! relative to now (`+N`).

use std::io::Write;
use std::time::{Duration, SystemTime};

use crate::alarms::Alarms;
use crate::timers::Timers;

pub const STATE: &str = "/sys/power/state";
pub const WAKEALARM: &str = "/sys/class/rtc/rtc0/wakealarm";
/// The device is up this long before a timer is due (resume, Wi-Fi, the screen).
pub const EARLY: f64 = 10.0;
/// And this much longer before an alarm that wakes with a station: the Wi-Fi has to be there.
const RADIO_EARLY: f64 = 35.0;
/// The shortest alarm (the kernel needs a moment to go to sleep).
pub const MIN_ALARM: u64 = 5;

/// When the next timer or alarm rings, or the next reminder is due (`reminder`, the brain's), in
/// seconds since the epoch, if any. An alarm with a sunrise counts from the start of it, if that
/// is still to come (`sunrise`, minutes); one that wakes with a station, a little earlier.
pub fn next_ring(
    timers: &Timers,
    alarms: &Alarms,
    sunrise: u32,
    reminder: Option<f64>,
    now: f64,
) -> Option<f64> {
    let early = |radio: bool| if radio { RADIO_EARLY } else { 0.0 };
    let alarm = alarms.next_ring(now as i64).map(|t| {
        let light = t as f64 - sunrise as f64 * 60.0;
        if light > now { light } else { t as f64 }
    });
    let radio = (alarms.coming(now as i64))
        .filter(|(a, _)| a.station.is_some())
        .map(|(_, t)| t as f64 - RADIO_EARLY);
    timers
        .next_due_early(early)
        .into_iter()
        .chain(radio)
        .chain(alarm)
        .chain(reminder.filter(|t| *t > now))
        .min_by(f64::total_cmp)
}

/// Seconds from `now` to the RTC alarm for the next of them, which rings at `next_due`
/// (both seconds since the epoch); None without one.
pub fn alarm_in(now: f64, next_due: Option<f64>) -> Option<u64> {
    let due = next_due.filter(|d| d.is_finite())?;
    let secs = (due - EARLY - now).floor();
    Some(if secs < MIN_ALARM as f64 {
        MIN_ALARM
    } else {
        secs as u64
    })
}

/// The dry-run switch from the environment.
pub fn dry_run() -> bool {
    std::env::var("HOME_COMPANION_SUSPEND_DRY_RUN").is_ok_and(|v| !v.is_empty() && v != "0")
}

fn open(path: &str) -> Result<std::fs::File, String> {
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|e| format!("{path}: {e}"))
}

/// The body may suspend this device: `/sys/power/state` opens for writing (nothing is written).
/// The unit gives the permission where suspending works; without it (the Echo Show 5's drop-in, a
/// kernel without suspend) Settings has no Suspend.
pub fn available() -> bool {
    available_at(STATE)
}

fn available_at(path: &str) -> bool {
    match open(path) {
        Ok(_) => true,
        Err(e) => {
            log::info!("suspend: not offered on this device ({e})");
            false
        }
    }
}

fn write(path: &str, value: &str) -> Result<(), String> {
    open(path)?
        .write_all(value.as_bytes())
        .map_err(|e| format!("{path}: write {value:?}: {e}"))
}

/// Suspends now, with an RTC alarm `alarm` seconds from now if Some; returns when the device
/// is back (or at once in a dry run), with the time it slept (wall clock).
pub fn suspend(alarm: Option<u64>, dry: bool) -> Result<Duration, String> {
    if dry {
        open(STATE)?;
        open(WAKEALARM)?;
        match alarm {
            Some(n) => log::info!("suspend (dry run): would write \"+{n}\" to {WAKEALARM}"),
            None => log::info!("suspend (dry run): no timer, alarm or reminder, no RTC alarm"),
        }
        log::info!("suspend (dry run): would write \"mem\" to {STATE}");
        return Ok(Duration::ZERO);
    }
    // An alarm already set refuses a new one: clear it first (and so an old one never wakes us).
    write(WAKEALARM, "0")?;
    if let Some(n) = alarm {
        write(WAKEALARM, &format!("+{n}"))?;
    }
    let before = SystemTime::now();
    // Blocks until the device is back.
    let r = write(STATE, "mem");
    let slept = SystemTime::now()
        .duration_since(before)
        .unwrap_or(Duration::ZERO);
    if alarm.is_some() {
        let _ = write(WAKEALARM, "0");
    }
    r.map(|()| slept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alarms::Now;

    #[test]
    fn the_next_alarm_wakes_the_device_as_a_timer_does() {
        // On a whole minute; the alarm an hour later on the local clock.
        let t = 1_800_000_000;
        let n = Now::at(t + 3600);
        let mut alarms = Alarms::in_memory();
        let id = alarms.add(n.hour as u8, n.minute as u8, 0);
        let mut timers = Timers::in_memory();
        // Seconds into the minute do not move it.
        let now = t as f64 + 20.5;
        let at = Some(t as f64 + 3600.0);
        assert_eq!(next_ring(&timers, &alarms, 0, None, now), at);
        // With a timer too, the first of the two.
        timers.start_local(None, 7200, now);
        assert_eq!(next_ring(&timers, &alarms, 0, None, now), at);
        timers.start_local(None, 60, now);
        assert_eq!(next_ring(&timers, &alarms, 0, None, now), Some(now + 60.0));
        // With a sunrise, at its start; if that is past, at the alarm.
        let none = Timers::in_memory();
        assert_eq!(
            next_ring(&none, &alarms, 30, None, now),
            at.map(|t| t - 1800.0)
        );
        assert_eq!(next_ring(&none, &alarms, 30, None, now + 1800.0), at);
        // An alarm that is off wakes nobody.
        alarms.set_on(id, false);
        assert_eq!(next_ring(&Timers::in_memory(), &alarms, 0, None, now), None);
        // A reminder does, but not one whose time has passed.
        let none = Timers::in_memory();
        assert_eq!(
            next_ring(&none, &alarms, 0, Some(now + 9.0), now),
            Some(now + 9.0)
        );
        assert_eq!(next_ring(&none, &alarms, 0, Some(now - 9.0), now), None);
    }

    /// 45 seconds before the alarm, in all.
    #[test]
    fn an_alarm_with_a_station_wakes_the_device_earlier() {
        let t = 1_800_000_000;
        let n = Now::at(t + 3600);
        let station = crate::radio::Station::from_url("https://radio.example/a");
        let mut alarms = Alarms::in_memory();
        alarms.add_with(n.hour as u8, n.minute as u8, 0, station.clone());
        let (now, at) = (t as f64 + 20.0, t as f64 + 3600.0);
        let none = Timers::in_memory();
        assert_eq!(next_ring(&none, &alarms, 0, None, now), Some(at - 35.0));
        assert_eq!(
            alarm_in(now, next_ring(&none, &alarms, 0, None, now)),
            Some(3535)
        );
        // The light comes first; an alarm of the bell just before it, too.
        assert_eq!(next_ring(&none, &alarms, 30, None, now), Some(at - 1800.0));
        // Snoozed, the same.
        let mut timers = Timers::in_memory();
        let id = timers.snooze_alarm("07:00".into(), 600, now);
        let bell = Alarms::in_memory();
        assert_eq!(next_ring(&timers, &bell, 0, None, now), Some(now + 600.0));
        timers.wakes_with(&id, station);
        assert_eq!(next_ring(&timers, &bell, 0, None, now), Some(now + 565.0));
    }

    #[test]
    fn offered_only_where_the_state_file_can_be_written() {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("home-companion-suspend-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = dir.join("state");
        let path = state.to_str().unwrap();
        // Missing: not offered, and not created.
        assert!(!available_at(path));
        assert!(!state.exists());
        // Writable: offered, and looking does not touch it.
        std::fs::write(&state, "freeze mem\n").unwrap();
        assert!(available_at(path));
        assert_eq!(std::fs::read_to_string(&state).unwrap(), "freeze mem\n");
        // Read-only: not offered (root writes everywhere: not checked as root).
        std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o444)).unwrap();
        if std::fs::OpenOptions::new()
            .write(true)
            .open(&state)
            .is_err()
        {
            assert!(!available_at(path));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rtc_alarm_before_the_next_timer() {
        assert_eq!(alarm_in(1000.0, None), None);
        assert_eq!(alarm_in(1000.0, Some(f64::NAN)), None);
        // Ten seconds early.
        assert_eq!(alarm_in(1000.0, Some(1600.0)), Some(590));
        assert_eq!(alarm_in(1000.5, Some(1600.0)), Some(589));
        // Soon or already due: the shortest alarm.
        assert_eq!(alarm_in(1000.0, Some(1012.0)), Some(MIN_ALARM));
        assert_eq!(alarm_in(1000.0, Some(900.0)), Some(MIN_ALARM));
    }
}
