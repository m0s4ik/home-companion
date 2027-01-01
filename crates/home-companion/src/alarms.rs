// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Alarms set by touch (Timer e sveglie → Nuova sveglia): an hour and a minute, the days of the
//! week, on or off. They belong to the body (Home Assistant knows nothing of them) and ring like
//! a timer: when one is due the core starts a local timer that is already over. Kept in
//! `<state_dir>/alarms.json`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::radio::Station;

/// Monday to Friday, as the `days` bits (bit 0 = Monday … bit 6 = Sunday).
pub const WEEKDAYS: u8 = 0b001_1111;
pub const WEEKEND: u8 = 0b110_0000;
pub const EVERY_DAY: u8 = 0b111_1111;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alarm {
    pub id: u32,
    pub hour: u8,
    pub minute: u8,
    /// The days it rings (bit 0 = Monday); 0 = once, at the next time it comes.
    pub days: u8,
    pub on: bool,
    /// The minute it last rang or was missed (minutes since the epoch), so it rings once.
    #[serde(default)]
    pub rung_minute: i64,
    /// Since when it is looked after (seconds since the epoch): what came before is no missed
    /// alarm. 0 = from the next look on (new, or switched on); less than 0 = a version without it
    /// wrote the file, then ([`Alarms::load`]).
    #[serde(default = "not_said")]
    pub since: i64,
    /// The one time it does not ring, though it is on (minutes since the epoch; 0 = none). Only of
    /// an alarm that repeats, and only while that time is still to come.
    #[serde(default)]
    pub skip: i64,
    /// It wakes with this station, as it was when the alarm was set (None: the bell).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "station_or_bell"
    )]
    pub station: Option<Station>,
}

/// A station that cannot be read, or used, is no reason to lose an alarm: it rings with the bell.
pub(crate) fn station_or_bell<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Station>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value::<Station>(v)
        .ok()
        .and_then(Station::cleaned))
}

fn not_said() -> i64 {
    -1
}

impl Alarm {
    /// "07:00".
    pub fn time(&self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }

    fn rings_on(&self, at: i64) -> bool {
        self.days == 0 || self.days & (1 << Now::at(at).weekday) != 0
    }

    fn skips(&self, at: i64) -> bool {
        self.skip != 0 && self.days != 0 && at.div_euclid(60) == self.skip
    }

    /// The time still to come after `now` at which it does not ring.
    pub fn skipped(&self, now: i64) -> Option<i64> {
        (self.on && self.days != 0 && self.skip * 60 > now).then_some(self.skip * 60)
    }

    /// Its first time after `t` (seconds since the epoch) that it is not to skip.
    fn next_time(&self, t: i64) -> Option<i64> {
        (0..=DAYS_AHEAD)
            .filter_map(|d| local_time(t, d, self.hour, self.minute))
            .find(|at| *at > t && self.rings_on(*at) && !self.skips(*at))
    }

    /// Its last time after `seen` and not after `now`; of a one-off alarm the first, the only one.
    fn last_time(&self, seen: i64, now: i64) -> Option<i64> {
        if self.days == 0 {
            return self.next_time(seen).filter(|at| *at <= now);
        }
        (0..=8)
            .filter_map(|d| local_time(now, -d, self.hour, self.minute))
            .find(|at| *at <= now && self.rings_on(*at) && !self.skips(*at))
            .filter(|at| *at > seen)
    }
}

/// How far an alarm is looked for, in days: one that rings once a week and is skipped once is two
/// weeks away.
const DAYS_AHEAD: i32 = 15;

/// How the alarms wake somebody (Timers and alarms, under the list; `[alarms]` of settings.toml).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Manner {
    /// "Snooze": it rings again after this many minutes.
    pub snooze: u32,
    /// The bell starts soft and rises to the volume of the alarm.
    pub rising: bool,
    /// The screen turns light this many minutes before (0 = no).
    pub sunrise: u32,
    /// Once it is stopped, he says good morning (core/morning.rs).
    pub morning: bool,
}

/// The minutes to choose from.
pub const SNOOZES: [u32; 3] = [5, 10, 15];
pub const SUNRISES: [u32; 3] = [0, 15, 30];

impl Default for Manner {
    fn default() -> Manner {
        Manner {
            snooze: 10,
            rising: true,
            sunrise: 0,
            morning: false,
        }
    }
}

/// The next of `all` after `now` (`by` 1) or before it (-1); the ends stay.
pub fn step(all: &[u32], now: u32, by: i32) -> u32 {
    let i = all.iter().position(|m| *m == now).unwrap_or(0) as i32;
    all[(i + by.signum()).clamp(0, all.len() as i32 - 1) as usize]
}

/// Local time as the alarms need it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Now {
    /// 0 = Monday.
    pub weekday: usize,
    pub hour: u32,
    pub minute: u32,
}

impl Now {
    pub fn local() -> Now {
        // SAFETY: time(NULL) only returns the time.
        Now::at(unsafe { libc::time(std::ptr::null_mut()) })
    }

    /// Local time at `t` (seconds since the epoch).
    pub fn at(t: i64) -> Now {
        // SAFETY: localtime_r only writes into the struct we pass.
        let tm = unsafe {
            let mut tm: libc::tm = std::mem::zeroed();
            let tt = t as libc::time_t;
            libc::localtime_r(&tt, &mut tm);
            tm
        };
        Now {
            weekday: ((tm.tm_wday + 6) % 7) as usize,
            hour: tm.tm_hour as u32,
            minute: tm.tm_min as u32,
        }
    }
}

/// `hour`:`minute` on the local clock, `days` after the day of `t` (seconds since the epoch). Once a
/// day whatever the clocks do: in the hour they show twice, the first time; in the one they skip, as
/// long after midnight as on any other day (02:30 is 03:30 that night).
fn local_time(t: i64, days: i32, hour: u8, minute: u8) -> Option<i64> {
    let at = |isdst: libc::c_int| {
        // SAFETY: localtime_r and mktime only read and write the struct we pass.
        let at = unsafe {
            let mut tm: libc::tm = std::mem::zeroed();
            let tt = t as libc::time_t;
            if libc::localtime_r(&tt, &mut tm).is_null() {
                return None;
            }
            tm.tm_mday += days;
            tm.tm_hour = hour as libc::c_int;
            tm.tm_min = minute as libc::c_int;
            tm.tm_sec = 0;
            tm.tm_isdst = isdst;
            libc::mktime(&mut tm)
        };
        (at != -1).then_some(at as i64)
    };
    let shown = |at: &i64| {
        let n = Now::at(*at);
        (n.hour, n.minute) == (hour as u32, minute as u32)
    };
    let (summer, winter) = (at(1), at(0));
    [summer, winter]
        .into_iter()
        .flatten()
        .filter(shown)
        .min()
        // Skipped: the later of the two (which of them is "summer" depends on the country).
        .or(summer.max(winter))
}

/// The hour from which "tomorrow" is the day after on the calendar.
const DAY_BEGINS: u32 = 4;

/// What "tomorrow" is for somebody who says it at `now`: after when, and until when. Before four in
/// the morning they are not in bed yet: the next 24 hours.
fn tomorrow(now: i64) -> (i64, i64) {
    let midnight = |days| local_time(now, days, 0, 0);
    match (midnight(1), midnight(2)) {
        (Some(from), Some(to)) if Now::at(now).hour >= DAY_BEGINS => (from - 1, to - 1),
        _ => (now, now + 24 * 3600),
    }
}

/// What [`Alarms::due`] found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Due {
    /// They ring now.
    pub rings: Vec<Alarm>,
    /// Their time passed too long ago to ring: the device was off, or its clock was wrong.
    pub missed: Vec<Alarm>,
    /// The time these were to skip is over, and when it was: they ring again from now on.
    pub skipped: Vec<(Alarm, i64)>,
}

/// What became of an alarm that is not to ring its next time ([`Alarms::quiet`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Quiet {
    /// It rang only once: it is gone. When it would have rung.
    Gone(Alarm, i64),
    /// It repeats: it skips that time.
    Skips(Alarm, i64),
    /// It skips an earlier one already, and rings after that: nothing changed.
    Already(Alarm, i64),
}

/// What makes the alarms quieted by voice ring again: the "Undo" on the screen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Undo {
    pub skipped: Vec<u32>,
    pub gone: Vec<Alarm>,
}

/// An alarm that rang, or was seen, later than this after now was judged by a wrong clock.
const FROM_THE_FUTURE: i64 = 3600;

#[derive(Debug, Default)]
pub struct Alarms {
    list: Vec<Alarm>,
    path: Option<PathBuf>,
    /// The clock is only the best there is ([`Alarms::clock_is`]).
    doubt: bool,
    /// What `since` and `rung_minute` were of the alarms first looked at with such a clock, by id.
    before: HashMap<u32, (i64, i64)>,
}

impl Alarms {
    /// No file: kept in memory only (tests).
    pub fn in_memory() -> Alarms {
        Alarms::default()
    }

    /// A copy of a list (the screen's, to find the next one).
    pub fn from_list(list: Vec<Alarm>) -> Alarms {
        Alarms {
            list,
            ..Default::default()
        }
    }

    pub fn load(path: &Path) -> Alarms {
        let mut list: Vec<Alarm> = match std::fs::read_to_string(path) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
                log::warn!("{}: {e}: alarms ignored", path.display());
                Vec::new()
            }),
            Err(_) => Vec::new(),
        };
        // The version before did not say since when it looked after them, but it wrote the file each
        // time one was made, switched on or rang: nothing before that is a missed one.
        let written = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        let written = written
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(1, |t| t.as_secs().max(1) as i64);
        for a in list.iter_mut().filter(|a| a.since == not_said()) {
            a.since = -written;
        }
        Alarms {
            list,
            path: Some(path.to_path_buf()),
            ..Default::default()
        }
    }

    /// Sorted by time of day.
    pub fn list(&self) -> &[Alarm] {
        &self.list
    }

    pub fn add(&mut self, hour: u8, minute: u8, days: u8) -> u32 {
        self.add_with(hour, minute, days, None)
    }

    /// One that wakes with a station.
    pub fn add_with(&mut self, hour: u8, minute: u8, days: u8, station: Option<Station>) -> u32 {
        let id = self.list.iter().map(|a| a.id).max().unwrap_or(0) + 1;
        self.list.push(Alarm {
            id,
            hour: hour.min(23),
            minute: minute.min(59),
            days: days & EVERY_DAY,
            on: true,
            rung_minute: 0,
            since: 0,
            skip: 0,
            station: station.and_then(Station::cleaned),
        });
        self.list.sort_by_key(|a| (a.hour, a.minute, a.id));
        self.save();
        id
    }

    pub fn set_on(&mut self, id: u32, on: bool) {
        if let Some(a) = self.list.iter_mut().find(|a| a.id == id) {
            a.on = on;
            a.since = 0;
            a.skip = 0;
            self.before.remove(&id);
            self.save();
        }
    }

    pub fn remove(&mut self, id: u32) -> Option<Alarm> {
        let i = self.list.iter().position(|a| a.id == id)?;
        let mut a = self.list.remove(i);
        if let Some((since, _)) = self.before.remove(&id) {
            a.since = since;
        }
        self.save();
        Some(a)
    }

    /// Puts back an alarm removed by mistake (the "Annulla" chip), by another id if a new one has
    /// taken its own.
    pub fn restore(&mut self, mut a: Alarm) {
        if self.list.iter().any(|x| x.id == a.id) {
            a.id = self.list.iter().map(|a| a.id).max().unwrap_or(0) + 1;
        }
        self.list.push(a);
        self.list.sort_by_key(|a| (a.hour, a.minute, a.id));
        self.save();
    }

    /// The next time of this alarm after `now` passes in silence: a one-off alarm goes, one that
    /// repeats skips it. `now` must be a clock to believe.
    pub fn quiet(&mut self, id: u32, now: i64) -> Option<Quiet> {
        self.quiet_after(id, now, now)
    }

    /// The same for its next time after `after`, not before `now`.
    pub fn quiet_after(&mut self, id: u32, after: i64, now: i64) -> Option<Quiet> {
        let a = self.list.iter_mut().find(|a| a.id == id && a.on)?;
        let at = a.next_time(after)?;
        if a.days == 0 {
            return self.remove(id).map(|a| Quiet::Gone(a, at));
        }
        if let Some(earlier) = a.skipped(now) {
            return Some(Quiet::Already(a.clone(), earlier));
        }
        a.skip = at.div_euclid(60);
        let a = a.clone();
        self.save();
        Some(Quiet::Skips(a, at))
    }

    /// The alarms that ring "tomorrow", said at `now`, for [`Alarms::quiet_after`].
    pub fn tomorrow(&self, now: i64) -> (Vec<u32>, i64) {
        let (after, until) = tomorrow(now);
        let rings = |a: &&Alarm| {
            // One that rings once does so at its first time from now.
            let at = a.next_time(if a.days == 0 { now } else { after });
            a.on && at.is_some_and(|at| at > after && at <= until)
        };
        (
            self.list.iter().filter(rings).map(|a| a.id).collect(),
            after,
        )
    }

    /// The alarm skips nothing any more.
    pub fn unskip(&mut self, id: u32) {
        if let Some(a) = self.list.iter_mut().find(|a| a.id == id && a.skip != 0) {
            a.skip = 0;
            self.save();
        }
    }

    /// How far the clock can be believed: for sure (set from the network), or as the best there is
    /// (`sure` false: a device that found no network); `moved`: it has just jumped. An alarm that says
    /// it was looked after later than now shows that it is behind. What was judged by such a clock is
    /// judged again by the right one: the time in between did not pass, and is no missed alarm.
    pub fn clock_is(&mut self, sure: bool, moved: bool, now: i64) {
        self.doubt = !sure;
        if !(sure || moved) || self.before.is_empty() {
            return;
        }
        for (id, (since, rung)) in std::mem::take(&mut self.before) {
            let Some(a) = self.list.iter_mut().find(|a| a.id == id) else {
                continue;
            };
            let later = since.max(rung * 60) > now + FROM_THE_FUTURE;
            if a.rung_minute * 60 > now {
                a.rung_minute = 0;
            }
            if sure && later {
                // It was that clock, ahead, that was wrong.
                a.since = 0;
            } else {
                a.since = since;
                a.rung_minute = a.rung_minute.max(rung);
            }
        }
        self.save();
    }

    /// The alarms whose time came since they were last looked at: they ring, or they are missed if
    /// that was more than `late` seconds ago (each is told once, and only its last time). A one-off
    /// alarm turns itself off either way. `now` must be a clock to believe (crate::clock).
    pub fn due(&mut self, now: i64, late: i64) -> Due {
        let mut due = Due::default();
        let mut changed = false;
        for a in self.list.iter_mut().filter(|a| a.on) {
            let mut seen = a.since.max(a.rung_minute * 60);
            if a.since <= 0 || seen > now + FROM_THE_FUTURE {
                if self.doubt {
                    self.before.insert(a.id, (a.since, a.rung_minute));
                }
                // New or on again: from this minute. Of a version that did not say since when: also what
                // still rings, if that version did not see it.
                let minute = now - now.rem_euclid(60) - 1;
                a.since = match -a.since {
                    written if written > 0 && written <= now => {
                        minute.min(written.max(now - late - 1))
                    }
                    _ => minute,
                };
                if a.rung_minute * 60 > now + FROM_THE_FUTURE {
                    a.rung_minute = 0;
                }
                seen = a.since.max(a.rung_minute * 60);
                changed = true;
            }
            let at = a.last_time(seen, now);
            // The time to skip is over (what comes before it was looked at just now), or it is none
            // that could have been asked for: written by a clock ahead.
            if a.skip != 0 {
                let over = a.skip * 60 <= now;
                if over && a.days != 0 {
                    a.rung_minute = a.rung_minute.max(a.skip);
                    due.skipped.push((a.clone(), a.skip * 60));
                }
                if over || a.skip * 60 > now + i64::from(DAYS_AHEAD) * 86_400 {
                    a.skip = 0;
                    changed = true;
                }
            }
            let Some(at) = at else {
                continue;
            };
            a.rung_minute = a.rung_minute.max(at.div_euclid(60));
            a.on = a.days != 0;
            changed = true;
            if now - at <= late {
                due.rings.push(a.clone());
            } else {
                due.missed.push(a.clone());
            }
        }
        if changed {
            self.save();
        }
        due
    }

    /// The next alarm to ring, and when (seconds since the epoch), if within `within` minutes of
    /// `now`; of two at once the one-off one.
    pub fn next_within(&self, now: i64, within: u32) -> Option<(&Alarm, i64)> {
        self.next(now)
            .filter(|(_, at)| at - now <= i64::from(within) * 60)
    }

    /// When the next alarm rings (seconds since the epoch), after the minute of `now`: its time
    /// on the local clock of that day, whatever the clocks do in between.
    pub fn next_ring(&self, now: i64) -> Option<i64> {
        self.next(now).map(|(_, at)| at)
    }

    /// The next alarm to ring, however far, and when.
    pub fn next(&self, now: i64) -> Option<(&Alarm, i64)> {
        self.coming(now).min_by_key(|(a, at)| (*at, a.days != 0))
    }

    /// Those that are on, each with its next time.
    pub fn coming(&self, now: i64) -> impl Iterator<Item = (&Alarm, i64)> {
        (self.list.iter())
            .filter(|a| a.on)
            .filter_map(move |a| Some((a, a.next_time(now)?)))
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        // What a doubtful clock hides is not lost with a restart.
        let mut list = self.list.clone();
        for a in &mut list {
            if let Some((since, rung)) = self.before.get(&a.id)
                && (*since).max(*rung * 60) > a.since
            {
                a.since = (*since).max(*rung * 60);
            }
        }
        let r = serde_json::to_string_pretty(&list)
            .map_err(std::io::Error::other)
            .and_then(|text| crate::keep::write(path, &text, false));
        if let Err(e) = r {
            log::warn!("{}: {e}: alarms not saved", path.display());
        }
    }
}

/// "Today 07:00", "Tomorrow 07:00", "Friday 07:00"; a week or more away with the date.
pub fn when_text(l: &locale::Locale, now: i64, at: i64) -> String {
    let (time, day) = crate::ui::screen::local_hm(at);
    let key = match day - crate::ui::screen::local_hm(now).1 {
        0 => "when_today",
        1 => "when_tomorrow",
        _ => "when_day",
    };
    l.text(key)
        .replace("{d}", &day_text(l, now, at))
        .replace("{t}", &time)
}

/// "Friday"; a week or more away "Friday 8 Jan".
pub fn day_text(l: &locale::Locale, now: i64, at: i64) -> String {
    let name = (l.days.get((Now::at(at).weekday + 1) % 7)).map_or("", String::as_str);
    if at - now < 6 * 86_400 {
        name.to_string()
    } else {
        format!("{name} {}", crate::ui::screen::short_date(l, at))
    }
}

/// The days of an alarm in words: `names` are the locale's day names, Sunday first (as
/// locales/*.toml `days`); `words` gives "every_day", "weekdays", "weekend", "once".
pub fn days_text(days: u8, names: &[String], words: impl Fn(&str) -> String) -> String {
    match days & EVERY_DAY {
        0 => words("once"),
        EVERY_DAY => words("every_day"),
        WEEKDAYS => words("weekdays"),
        WEEKEND => words("weekend"),
        d => (0..7)
            .filter(|i| d & (1 << i) != 0)
            .map(|i| {
                let n = names.get((i + 1) % 7).map_or("", String::as_str);
                n.chars().take(3).collect::<String>()
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Seconds after an alarm's time in which it still rings.
    const LATE: i64 = 300;

    /// The next `weekday` at this time (seconds since the epoch), in any time zone.
    fn on(weekday: usize, hour: u8, minute: u8) -> i64 {
        (0..7)
            .filter_map(|d| local_time(1_800_000_000, d, hour, minute))
            .find(|t| Now::at(*t).weekday == weekday)
            .unwrap()
    }

    #[test]
    fn rings_on_its_days_once_a_minute() {
        let mut a = Alarms::in_memory();
        let id = a.add(7, 0, WEEKDAYS);
        let monday = on(0, 7, 0);
        assert_eq!(a.due(monday - 1, LATE), Due::default());
        assert_eq!(a.due(monday, LATE).rings.len(), 1);
        // The same minute again: not twice, not even switched off and on.
        assert_eq!(a.due(monday + 1, LATE), Due::default());
        a.set_on(id, false);
        a.set_on(id, true);
        assert_eq!(a.due(monday + 2, LATE), Due::default());
        for day in 1..5 {
            assert_eq!(a.due(monday + day * 86400, LATE).rings.len(), 1);
        }
        // Saturday: no.
        assert_eq!(a.due(monday + 5 * 86400, LATE), Due::default());
        a.set_on(id, false);
        assert_eq!(a.due(monday + 7 * 86400, LATE), Due::default());
    }

    #[test]
    fn a_one_off_alarm_turns_itself_off() {
        let mut a = Alarms::in_memory();
        a.add(9, 30, 0);
        let t = on(3, 9, 30);
        // Set within its own minute: it rings.
        assert_eq!(a.due(t + 40, LATE).rings.len(), 1);
        assert!(!a.list()[0].on);
        assert_eq!(a.due(t + 86400, LATE), Due::default());
    }

    #[test]
    fn a_time_that_passed_unseen_rings_late_or_is_missed_once() {
        let mut a = Alarms::in_memory();
        a.add(7, 0, EVERY_DAY);
        let once = a.add(7, 1, 0);
        let t = on(0, 7, 0);
        assert_eq!(a.due(t - 3600, LATE), Due::default());
        // Four minutes late: both ring.
        let mut b = Alarms::from_list(a.list().to_vec());
        assert_eq!(b.due(t + 240, LATE).rings.len(), 2);
        // Three days off: each told once, by its time, and the one-off is over.
        let d = a.due(t + 3 * 86400 + 3600, LATE);
        assert!(d.rings.is_empty());
        assert_eq!(d.missed.len(), 2);
        assert!(!a.list().iter().find(|a| a.id == once).unwrap().on);
        assert_eq!(a.due(t + 3 * 86400 + 3601, LATE), Due::default());
        assert_eq!(a.due(t + 4 * 86400, LATE).rings.len(), 1);
        // The one-off of three days ago is not today's.
        let mut c = Alarms::in_memory();
        c.add(7, 0, 0);
        c.due(t - 3600, LATE);
        assert_eq!(c.due(t + 3 * 86400 + 60, LATE).missed.len(), 1);
    }

    #[test]
    fn a_clock_put_back_does_not_silence_an_alarm() {
        let mut a = Alarms::in_memory();
        a.add(7, 0, EVERY_DAY);
        let t = on(0, 7, 0);
        a.due(t - 60, LATE);
        // Rung by a clock a month ahead; then the right one comes.
        assert_eq!(a.due(t + 30 * 86400, LATE).rings.len(), 1);
        assert_eq!(a.due(t - 30, LATE), Due::default());
        assert_eq!(a.due(t, LATE).rings.len(), 1);
        // A few seconds back: not twice.
        assert_eq!(a.due(t - 3, LATE), Due::default());
        assert_eq!(a.due(t, LATE), Due::default());
    }

    /// No network, and a clock three days behind: the alarms go by it, but when the right time comes
    /// nothing is missed that was not, and the one-off alarm rings at its own.
    #[test]
    fn a_clock_behind_loses_no_alarm() {
        let t = on(3, 7, 0);
        let mut a = Alarms::in_memory();
        let once = a.add(7, 0, 0);
        a.due(t - 9 * 3600, LATE);
        let false_now = t - 9 * 3600 - 3 * 86400;
        a.clock_is(false, true, false_now);
        assert_eq!(a.due(false_now, LATE), Due::default());
        let new = a.add(8, 0, 0);
        assert_eq!(a.due(false_now + 1, LATE), Due::default());
        // The network. (The clock is set a moment before it is known to be right, or together.)
        let mut b = Alarms::from_list(a.list().to_vec());
        b.before = a.before.clone();
        b.clock_is(false, true, t - 7200);
        assert_eq!(b.due(t - 7200, LATE), Due::default());
        for mut a in [a, b] {
            a.clock_is(true, false, t - 7199);
            assert_eq!(a.due(t - 7199, LATE), Due::default());
            assert_eq!(a.due(t, LATE).rings[0].id, once);
            assert_eq!(a.due(t + 3600, LATE).rings[0].id, new);
        }
    }

    /// The same with its time passed meanwhile: missed, and told. By the wrong clock it rings too.
    #[test]
    fn a_clock_behind_still_rings_and_tells() {
        let t = on(3, 7, 0);
        let mut a = Alarms::in_memory();
        a.add(7, 0, EVERY_DAY);
        a.due(t - 9 * 3600, LATE);
        let false_seven = t - 3 * 86400;
        a.clock_is(false, true, false_seven - 60);
        assert_eq!(a.due(false_seven - 60, LATE), Due::default());
        assert_eq!(a.due(false_seven, LATE).rings.len(), 1);
        a.clock_is(true, true, t + 3600);
        assert_eq!(a.due(t + 3600, LATE).missed.len(), 1);
        assert_eq!(a.due(t + 3601, LATE), Due::default());
    }

    #[test]
    fn the_file_of_another_version() {
        let dir =
            std::env::temp_dir().join(format!("home-companion-alarms-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("alarms.json");
        // Set, and written, an hour before its time or `written` seconds after it.
        let t = on(0, 7, 0);
        let old = |days: u8, written: i64| {
            let old = format!(r#"[{{"id":1,"hour":7,"minute":0,"days":{days},"on":true}}]"#);
            std::fs::write(&path, old).unwrap();
            let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs((t + written) as u64);
            let f = std::fs::File::options().write(true).open(&path).unwrap();
            f.set_modified(at).unwrap();
            Alarms::load(&path)
        };
        // Its minute passed while the update started the program again: it rings.
        for days in [0, EVERY_DAY] {
            let mut a = old(days, -3600);
            assert_eq!(a.due(t + 90, LATE).rings.len(), 1);
            assert_eq!(a.due(t + 91, LATE), Due::default());
        }
        // Made after its minute, for tomorrow: not today.
        assert_eq!(old(0, 70).due(t + 90, LATE), Due::default());
        // Hours ago: who knows whether it was on. And a file with a time to come says nothing.
        assert_eq!(old(EVERY_DAY, -3600).due(t + 3600, LATE), Due::default());
        assert_eq!(old(0, 86400).due(t + 90, LATE).rings.len(), 0);
        // A new one of this version, not looked at yet, has nothing before it, also after a restart.
        std::fs::remove_file(&path).unwrap();
        Alarms::load(&path).add(7, 0, 0);
        assert_eq!(Alarms::load(&path).due(t + 90, LATE), Due::default());

        let mut a = old(EVERY_DAY, 3600);
        assert_eq!(a.due(t + 3600, LATE), Due::default());
        // From here on it is known, also after a restart.
        let mut a = Alarms::load(&path);
        assert_eq!(a.due(t + 2 * 86400, LATE).rings.len(), 1);
        // The version before reads the file by these names, and passes over the new one.
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        for k in ["id", "hour", "minute", "days", "on", "rung_minute"] {
            assert!(!v[0][k].is_null(), "{k}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The minutes the voice knows are those of the settings.
    #[test]
    fn the_snooze_said_and_chosen() {
        assert_eq!(SNOOZES, reflex::grammar::SNOOZE_MINUTES);
    }

    #[test]
    fn next_alarm_within_hours() {
        let mut a = Alarms::in_memory();
        a.add(7, 0, WEEKDAYS);
        // Sunday 23:00: Monday 7:00 is 8 hours away.
        let sunday = on(6, 23, 0);
        let (alarm, at) = a.next_within(sunday, 12 * 60).unwrap();
        assert_eq!((alarm.time().as_str(), at), ("07:00", sunday + 8 * 3600));
        assert!(a.next_within(sunday, 7 * 60).is_none());
        // Friday 23:00: the next is Monday.
        assert!(a.next_within(on(4, 23, 0), 12 * 60).is_none());
        // Two at the same time: the one-off one, whichever was made first.
        a.add(7, 0, 0);
        assert_eq!(a.next(sunday).unwrap().0.days, 0);
        // Monday is skipped: Tuesday, and the one-off one goes first.
        let one = a.next(sunday).unwrap().0.id;
        assert!(matches!(a.quiet(one, sunday), Some(Quiet::Gone(..))));
        assert!(matches!(a.quiet(1, sunday), Some(Quiet::Skips(..))));
        assert!(a.next_within(sunday, 12 * 60).is_none());
        assert_eq!(a.next_ring(sunday), Some(sunday + 32 * 3600));
    }

    /// Its next time in silence, the one after as ever: the skipped one is not missed either,
    /// whether the device was on or off meanwhile.
    #[test]
    fn a_skipped_alarm_rings_the_time_after() {
        let monday = on(0, 7, 0);
        let evening = monday - 9 * 3600;
        let mut a = Alarms::in_memory();
        let id = a.add(7, 0, WEEKDAYS);
        a.due(evening, LATE);
        let Some(Quiet::Skips(_, at)) = a.quiet(id, evening) else {
            panic!()
        };
        assert_eq!((at, a.list()[0].skipped(evening)), (monday, Some(monday)));
        // Asked again: Tuesday's is not taken too, and Monday's stays skipped.
        assert!(matches!(a.quiet(id, evening), Some(Quiet::Already(_, t)) if t == monday));
        for at in [monday - 1, monday, monday + 1, monday + 3600] {
            let mut a = Alarms::from_list(a.list().to_vec());
            let d = a.due(at, LATE);
            assert_eq!((d.rings.len(), d.missed.len()), (0, 0), "{}", at - monday);
            let skipped: Vec<i64> = d.skipped.iter().map(|(_, at)| *at).collect();
            assert_eq!(skipped, vec![monday; usize::from(at >= monday)]);
            assert_eq!(a.due(at + 60, LATE).rings.len(), 0);
            assert_eq!(a.due(monday + 86_400, LATE).rings.len(), 1);
        }
        // Off from Sunday to Wednesday at eight: Wednesday's is the one missed.
        let d = a.due(monday + 2 * 86_400 + 3600, LATE);
        assert_eq!((d.rings.len(), d.missed.len()), (0, 1));
        assert_eq!(a.list()[0].skip, 0);
    }

    /// Off since before the time skipped, with one unseen before it: that one is told, once.
    #[test]
    fn what_was_missed_before_the_skipped_one_is_told() {
        let monday = on(0, 7, 0);
        let mut a = Alarms::in_memory();
        let id = a.add(7, 0, EVERY_DAY);
        a.due(monday - 86_400 - 3600, LATE);
        // Skipped by hand: Monday, with Sunday's never seen.
        a.list[0].skip = monday / 60;
        let d = a.due(monday + 60, LATE);
        assert_eq!((d.rings.len(), d.missed.len()), (0, 1));
        assert_eq!(a.due(monday + 120, LATE), Due::default());
        assert_eq!(a.due(monday + 86_400, LATE).rings[0].id, id);
    }

    #[test]
    fn once_a_week_skipped_is_two_weeks_away() {
        let monday = on(0, 7, 0);
        let mut a = Alarms::in_memory();
        let id = a.add(7, 0, 1);
        a.quiet(id, monday + 60);
        let next = a.next_ring(monday + 60).unwrap();
        assert_eq!((next - monday + 43_200) / 86_400, 14);
    }

    /// "Domani" said at six is not the alarm of seven, an hour away; said at one it is.
    #[test]
    fn tomorrow_is_the_day_after() {
        let seven = on(2, 7, 0);
        let h = 3600;
        let mut a = Alarms::in_memory();
        let daily = a.add(7, 0, EVERY_DAY);
        let once = a.add(8, 0, 0);
        let evening = a.add(23, 0, EVERY_DAY);
        assert_eq!(a.tomorrow(seven - h).0, [daily, evening]);
        let all = [daily, once, evening];
        assert_eq!(a.tomorrow(seven - 6 * h).0, all, "at one at night");
        // At nine in the evening, the one of eight that rings once is tomorrow's.
        let (ids, after) = a.tomorrow(seven + 14 * h);
        assert_eq!(ids, all);
        let q = a.quiet_after(daily, after, seven + 14 * h);
        assert!(matches!(q, Some(Quiet::Skips(_, at)) if at == on(3, 7, 0)));
        a.unskip(daily);
        // Skipped tomorrow, it rings today.
        let after = a.tomorrow(seven - h).1;
        a.due(seven - h, LATE);
        a.quiet_after(daily, after, seven - h);
        assert_eq!(a.due(seven, LATE).rings.len(), 1);
        assert_eq!(a.tomorrow(seven + 60).0, [evening], "already");
        a.due(on(3, 7, 0) - 60, LATE);
        assert!(!a.due(on(3, 7, 0), LATE).rings.iter().any(|a| a.id == daily));
    }

    #[test]
    fn a_skip_goes_with_the_switch_and_with_the_undo() {
        let monday = on(0, 7, 0);
        let mut a = Alarms::in_memory();
        let id = a.add(7, 0, EVERY_DAY);
        a.due(monday - 3600, LATE);
        a.quiet(id, monday - 3600);
        a.unskip(id);
        assert_eq!(a.due(monday, LATE).rings.len(), 1);
        a.quiet(id, monday + 60);
        a.set_on(id, false);
        assert_eq!(a.list()[0].skipped(monday + 60), None);
        a.set_on(id, true);
        assert_eq!(a.next_ring(monday + 60), Some(monday + 86_400));
        // Off, it has nothing to skip.
        a.set_on(id, false);
        assert_eq!(a.quiet(id, monday + 60), None);
    }

    /// The clock was wrong when, or after, it was skipped: at the worst it rings.
    #[test]
    fn a_skip_and_a_clock_in_doubt() {
        let monday = on(0, 7, 0);
        let mut a = Alarms::in_memory();
        let id = a.add(7, 0, EVERY_DAY);
        a.due(monday - 3600, LATE);
        // Three days behind after a restart, then right again: Monday's is still skipped.
        a.quiet(id, monday - 3600);
        let mut b = Alarms::from_list(a.list().to_vec());
        let wrong = monday - 3600 - 3 * 86_400;
        b.clock_is(false, true, wrong);
        assert_eq!(b.due(wrong, LATE), Due::default());
        b.clock_is(true, true, monday - 1800);
        assert_eq!(b.due(monday, LATE).rings.len(), 0);
        assert_eq!(b.due(monday + 86_400, LATE).rings.len(), 1);
        // A month ahead it is long over; then the right clock: nobody knows any more, it rings.
        let mut b = Alarms::from_list(a.list().to_vec());
        b.clock_is(false, true, monday + 30 * 86_400);
        b.due(monday + 30 * 86_400 + 7200, LATE);
        b.clock_is(true, true, monday - 1800);
        b.due(monday - 1800, LATE);
        assert_eq!(b.due(monday, LATE).rings.len(), 1);
        // A time to skip that no clock near this one can have written.
        a.list[0].skip = (monday + 40 * 86_400) / 60;
        a.due(monday - 60, LATE);
        assert_eq!(a.list()[0].skip, 0);
    }

    /// The skip outlives a restart, before and after its time; the version before, which does not
    /// know it, reads the file and rings.
    #[test]
    fn a_skip_in_the_file() {
        let dir = std::env::temp_dir().join(format!("home-companion-skip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("alarms.json");
        let monday = on(0, 7, 0);
        let mut a = Alarms::load(&path);
        let id = a.add(7, 0, EVERY_DAY);
        a.due(monday - 3600, LATE);
        a.quiet(id, monday - 3600);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(Alarms::load(&path).due(monday + 1, LATE).rings.len(), 0);
        // Its time passed, and the program started again within the minutes an alarm rings late.
        assert_eq!(Alarms::load(&path).due(monday + 30, LATE), Due::default());
        assert_eq!(
            Alarms::load(&path).due(monday + 86_400, LATE).rings.len(),
            1
        );

        #[derive(Deserialize)]
        struct Before {
            on: bool,
            since: i64,
            rung_minute: i64,
        }
        let old: Vec<Before> = serde_json::from_str(&text).unwrap();
        assert!(old[0].on && old[0].since < monday && old[0].rung_minute < monday / 60);
        // And what that version writes has no skip.
        let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
        v[0].as_object_mut().unwrap().remove("skip");
        std::fs::write(&path, v.to_string()).unwrap();
        assert_eq!(Alarms::load(&path).due(monday, LATE).rings.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_and_restore() {
        let mut a = Alarms::in_memory();
        let id = a.add(7, 0, EVERY_DAY);
        let gone = a.remove(id).unwrap();
        assert!(a.list().is_empty());
        a.restore(gone.clone());
        assert_eq!(a.list().len(), 1);
        // Its id was given to a new one meanwhile.
        a.restore(gone);
        assert_eq!(a.list().iter().map(|a| a.id).collect::<Vec<_>>(), [1, 2]);
    }

    #[test]
    fn days_in_words() {
        let names: Vec<String> = [
            "domenica",
            "lunedì",
            "martedì",
            "mercoledì",
            "giovedì",
            "venerdì",
            "sabato",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let w = |k: &str| k.to_string();
        assert_eq!(days_text(WEEKDAYS, &names, w), "weekdays");
        assert_eq!(days_text(0, &names, w), "once");
        assert_eq!(days_text(0b000_0101, &names, w), "lun mer");
        assert_eq!(days_text(0b100_0000, &names, w), "dom");
    }

    /// The station is the alarm's own copy; one that cannot be read is no reason to lose the list.
    #[test]
    fn an_alarm_keeps_its_station_and_a_bad_one_is_the_bell() {
        let dir = std::env::temp_dir().join(format!("hc-alarm-station-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("alarms.json");
        let st = Station {
            name: "Example FM".into(),
            url: "https://radio.example/fm".into(),
            ..Default::default()
        };
        let mut a = Alarms::load(&path);
        a.add_with(7, 0, 0, Some(st.clone()));
        a.add(8, 0, 0);
        let no_use = Station {
            url: "file:///etc/passwd".into(),
            ..st.clone()
        };
        a.add_with(9, 0, 0, Some(no_use));
        let stations = |a: &Alarms| -> Vec<Option<Station>> {
            a.list().iter().map(|a| a.station.clone()).collect()
        };
        assert_eq!(stations(&a), [Some(st.clone()), None, None]);
        assert_eq!(stations(&Alarms::load(&path)), [Some(st), None, None]);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("station").count(), 1, "older versions' file");
        for bad in [
            "7",
            "null",
            "[]",
            r#"{"url": 3}"#,
            r#"{"name": "x", "url": "ftp://x"}"#,
        ] {
            let file =
                format!(r#"[{{"id":1,"hour":7,"minute":0,"days":0,"on":true,"station":{bad}}}]"#);
            std::fs::write(&path, file).unwrap();
            assert_eq!(stations(&Alarms::load(&path)), [None], "{bad}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
