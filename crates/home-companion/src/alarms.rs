// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Alarms set by touch (Timer e sveglie → Nuova sveglia): an hour and a minute, the days of the
//! week, on or off. They belong to the body (Home Assistant knows nothing of them) and ring like
//! a timer: when one is due the core starts a local timer that is already over. Kept in
//! `<state_dir>/alarms.json`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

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

    /// Its first time after `t` (seconds since the epoch).
    fn next_time(&self, t: i64) -> Option<i64> {
        (0..=8)
            .filter_map(|d| local_time(t, d, self.hour, self.minute))
            .find(|at| *at > t && self.rings_on(*at))
    }

    /// Its last time after `seen` and not after `now`; of a one-off alarm the first, the only one.
    fn last_time(&self, seen: i64, now: i64) -> Option<i64> {
        if self.days == 0 {
            return self.next_time(seen).filter(|at| *at <= now);
        }
        (0..=8)
            .filter_map(|d| local_time(now, -d, self.hour, self.minute))
            .find(|at| *at <= now && self.rings_on(*at))
            .filter(|at| *at > seen)
    }

    /// Minutes from `now` until it rings next (`weekday` 0 = Monday, `minute_of_day`), if on.
    pub fn minutes_until(&self, weekday: usize, minute_of_day: u32) -> Option<u32> {
        if !self.on {
            return None;
        }
        let at = self.hour as u32 * 60 + self.minute as u32;
        (0..8u32)
            .map(|d| d * 1440 + at)
            .filter(|&m| m > minute_of_day)
            .find(|&m| {
                let day = (weekday + (m / 1440) as usize) % 7;
                self.days == 0 || self.days & (1 << day) != 0
            })
            .map(|m| m - minute_of_day)
    }
}

/// How the alarms wake somebody (Timers and alarms, under the list; `[alarms]` of settings.toml).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Manner {
    /// "Snooze": it rings again after this many minutes.
    pub snooze: u32,
    /// The bell starts soft and rises to the volume of the alarm.
    pub rising: bool,
    /// The screen turns light this many minutes before (0 = no).
    pub sunrise: u32,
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

    fn minute_of_day(&self) -> u32 {
        self.hour * 60 + self.minute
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

/// What [`Alarms::due`] found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Due {
    /// They ring now.
    pub rings: Vec<Alarm>,
    /// Their time passed too long ago to ring: the device was off, or its clock was wrong.
    pub missed: Vec<Alarm>,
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
        let id = self.list.iter().map(|a| a.id).max().unwrap_or(0) + 1;
        self.list.push(Alarm {
            id,
            hour: hour.min(23),
            minute: minute.min(59),
            days: days & EVERY_DAY,
            on: true,
            rung_minute: 0,
            since: 0,
        });
        self.list.sort_by_key(|a| (a.hour, a.minute, a.id));
        self.save();
        id
    }

    pub fn set_on(&mut self, id: u32, on: bool) {
        if let Some(a) = self.list.iter_mut().find(|a| a.id == id) {
            a.on = on;
            a.since = 0;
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

    /// Puts back an alarm removed by mistake (the "Annulla" chip).
    pub fn restore(&mut self, a: Alarm) {
        if !self.list.iter().any(|x| x.id == a.id) {
            self.list.push(a);
            self.list.sort_by_key(|a| (a.hour, a.minute, a.id));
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
            let Some(at) = a.last_time(seen, now) else {
                continue;
            };
            a.rung_minute = at.div_euclid(60);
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

    /// The next alarm within `within` minutes: (alarm, minutes until it rings).
    pub fn next_within(&self, now: Now, within: u32) -> Option<(&Alarm, u32)> {
        self.list
            .iter()
            .filter_map(|a| Some((a, a.minutes_until(now.weekday, now.minute_of_day())?)))
            .filter(|(_, m)| *m <= within)
            .min_by_key(|(_, m)| *m)
    }

    /// When the next alarm rings (seconds since the epoch), after the minute of `now`: its time
    /// on the local clock of that day, whatever the clocks do in between.
    pub fn next_ring(&self, now: i64) -> Option<i64> {
        self.list
            .iter()
            .filter(|a| a.on)
            .filter_map(|a| a.next_time(now))
            .min()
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

    fn at(weekday: usize, hour: u32, minute: u32) -> Now {
        Now {
            weekday,
            hour,
            minute,
        }
    }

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

    #[test]
    fn next_alarm_within_hours() {
        let mut a = Alarms::in_memory();
        a.add(7, 0, WEEKDAYS);
        // Sunday 23:00: Monday 7:00 is 8 hours away.
        let (alarm, m) = a.next_within(at(6, 23, 0), 12 * 60).unwrap();
        assert_eq!((alarm.time(), m), ("07:00".to_string(), 480));
        // Friday 23:00: the next is Monday.
        assert!(a.next_within(at(4, 23, 0), 12 * 60).is_none());
    }

    #[test]
    fn remove_and_restore() {
        let mut a = Alarms::in_memory();
        let id = a.add(7, 0, EVERY_DAY);
        let gone = a.remove(id).unwrap();
        assert!(a.list().is_empty());
        a.restore(gone);
        assert_eq!(a.list().len(), 1);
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
}
