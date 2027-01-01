// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Local timers (design section 5): Home Assistant's timers are mirrored from the Wyoming
//! timer events and rung by the body with its own clock, whether or not `timer-finished`
//! arrives. Kept in `<state_dir>/timers.json`, so they survive a restart.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Timer {
    pub id: String,
    pub name: Option<String>,
    /// When it rings, seconds since the epoch (meaningful while active).
    pub due_unix: f64,
    pub total_seconds: u64,
    pub active: bool,
    /// Seconds left when paused (shown frozen).
    pub remaining_at_pause: f64,
    /// Already rung by us: a late `timer-finished` must not ring it again.
    pub finished_locally: bool,
    /// An alarm that came due ([`Timers::start_alarm`]).
    #[serde(default)]
    pub alarm: bool,
    /// An alarm that rings, or rang: until when, seconds since the epoch. It rings on after a
    /// restart of the body ([`Timers::load`]).
    #[serde(default)]
    pub rings_until: Option<f64>,
    /// Paused, resumed, made longer or shorter here since Home Assistant last told about it: it
    /// does not know, so the end it announces is not this one ([`Timers::ends_elsewhere`]).
    #[serde(default)]
    pub changed_here: bool,
    /// The station of an alarm that wakes with one: also after a snooze, or a restart.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::alarms::station_or_bell"
    )]
    pub station: Option<crate::radio::Station>,
    /// The signals' name for a timer asked from one room for another: on the device where it runs,
    /// also where it was set because the other room did not answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
    /// Another room asked for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    /// Only in the file: [`Timers::hold_alarm`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    held: bool,
}

impl Timer {
    pub fn remaining(&self, now: f64) -> f64 {
        if self.active {
            (self.due_unix - now).max(0.0)
        } else {
            self.remaining_at_pause.max(0.0)
        }
    }

    /// The name shown ("Timer" when Home Assistant gave none).
    pub fn label(&self) -> String {
        self.name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "Timer".into())
    }

    /// The room that asked for it ("": this one).
    pub fn room(&self) -> &str {
        self.origin.as_ref().map_or("", |o| &o.room)
    }
}

/// `mm:ss`, or `h:mm:ss` from one hour; rounded up, so 0:00 shows only when it rings.
pub fn format_left(secs: f64) -> String {
    let s = secs.max(0.0).ceil() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

/// What the voice does to a timer that runs or is paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// So many seconds more.
    Add(u64),
    /// Or less ([`LEAST_LEFT`]).
    Take(u64),
    Pause,
    Resume,
}

/// A timer made shorter keeps at least this many seconds.
pub const LEAST_LEFT: f64 = 5.0;

/// A timer ticks softly each second of its last this many seconds.
pub const FINAL_SECONDS: u64 = 10;

pub fn now_unix() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Where a timer comes from, when another room asked for it ([`crate::intercom::Bells`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    /// The satellite that asked.
    pub entity: String,
    /// Its room's name.
    pub room: String,
    /// That one has said that the timer is ours.
    #[serde(default)]
    pub sure: bool,
}

/// A timer as the screen shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct TimerView {
    pub id: String,
    pub name: String,
    /// "07:42".
    pub left: String,
    /// What is left of the whole, 1 → 0 (the ring).
    pub fraction: f32,
    pub paused: bool,
    /// When it rings (seconds since the epoch; meaningful while running).
    pub due_unix: f64,
}

/// An alarm that rang and was snoozed.
#[derive(Debug, Clone, PartialEq)]
pub struct Snoozed {
    pub id: String,
    /// The alarm's time ("07:00").
    pub time: String,
    /// When it rings again (seconds since the epoch).
    pub due_unix: f64,
}

/// Beside the timers' file ([`Timers::falls_back`]).
const FELL_BACK: &str = "timers-here.json";

#[derive(Debug, Default)]
pub struct Timers {
    list: Vec<Timer>,
    /// Alarms being talked over: in the file, so that they are not lost with the program, and
    /// nowhere else.
    held: Vec<Timer>,
    path: Option<PathBuf>,
    /// Ids rung and removed recently (a late `timer-finished` is matched against these).
    rung: VecDeque<String>,
    /// The calls of the timers set here because the other room did not answer, also of those
    /// that rang long ago: whoever has one of them still must drop it. In a file of their own.
    fell_back: VecDeque<String>,
    /// The names of the alarms whose time was up while the body was not running.
    missed: Vec<String>,
}

/// What [`Timers::load`] found.
#[derive(Debug, Default)]
pub struct Loaded {
    pub kept: usize,
    /// Overdue by more than the limit: dropped silently.
    pub dropped: Vec<String>,
}

impl Timers {
    /// No file: kept in memory only (tests).
    pub fn in_memory() -> Timers {
        Timers::default()
    }

    /// Loads `path` (missing = no timers); drops timers overdue by more than `overdue_limit`
    /// seconds. Due ones stay and ring at the next tick, and so does an alarm that was ringing,
    /// for the time it has left; one with none left is for [`Timers::take_missed`].
    pub fn load(path: &Path, overdue_limit: u64, now: f64) -> (Timers, Loaded) {
        let mut t = Timers {
            path: Some(path.to_path_buf()),
            ..Default::default()
        };
        if let Ok(s) = std::fs::read_to_string(path.with_file_name(FELL_BACK)) {
            t.fell_back = serde_json::from_str(&s).unwrap_or_default();
        }
        let mut loaded = Loaded::default();
        let list: Vec<Timer> = match std::fs::read_to_string(path) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
                log::warn!("{}: {e}: timers ignored", path.display());
                Vec::new()
            }),
            Err(_) => Vec::new(),
        };
        for mut timer in list {
            // The program went away while somebody talked over it: it rings again.
            timer.held = false;
            if timer.alarm {
                let over = match timer.rings_until {
                    Some(until) => until <= now,
                    None => now - timer.due_unix > overdue_limit as f64,
                };
                if over {
                    t.missed.push(timer.label());
                    loaded.dropped.push(timer.id);
                } else {
                    timer.finished_locally = false;
                    t.list.push(timer);
                }
            } else if timer.finished_locally
                || (timer.active && now - timer.due_unix > overdue_limit as f64)
            {
                loaded.dropped.push(timer.id);
            } else {
                t.list.push(timer);
            }
        }
        loaded.kept = t.list.len();
        if !loaded.dropped.is_empty() {
            t.save();
        }
        (t, loaded)
    }

    pub fn get(&self, id: &str) -> Option<&Timer> {
        self.list.iter().find(|t| t.id == id)
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// `timer-started`: a new timer (or a restart of a known id).
    pub fn start(&mut self, t: &wyoming::TimerStarted, now: f64) {
        self.list.retain(|x| x.id != t.id);
        self.list.push(Timer {
            id: t.id.clone(),
            name: t.name.clone(),
            due_unix: now + t.total_seconds as f64,
            total_seconds: t.total_seconds,
            active: true,
            remaining_at_pause: t.total_seconds as f64,
            finished_locally: false,
            alarm: false,
            rings_until: None,
            changed_here: false,
            station: None,
            call: None,
            origin: None,
            held: false,
        });
        self.save();
    }

    /// `timer-updated`: `total_seconds` is the time left. An unknown id is created (Home
    /// Assistant restarted before us). Returns true when it was created.
    pub fn update(&mut self, u: &wyoming::TimerUpdated, now: f64) -> bool {
        let left = u.total_seconds as f64;
        let created = match self.list.iter_mut().find(|x| x.id == u.id) {
            Some(t) => {
                t.due_unix = now + left;
                t.active = u.is_active;
                t.remaining_at_pause = left;
                t.changed_here = false;
                if left > 0.0 {
                    t.finished_locally = false;
                }
                false
            }
            None => {
                self.list.push(Timer {
                    id: u.id.clone(),
                    name: None,
                    due_unix: now + left,
                    total_seconds: u.total_seconds,
                    active: u.is_active,
                    remaining_at_pause: left,
                    finished_locally: false,
                    alarm: false,
                    rings_until: None,
                    changed_here: false,
                    station: None,
                    call: None,
                    origin: None,
                    held: false,
                });
                true
            }
        };
        self.save();
        created
    }

    pub fn remove(&mut self, id: &str) -> Option<Timer> {
        let i = self.list.iter().position(|t| t.id == id)?;
        let t = self.list.remove(i);
        if t.finished_locally {
            self.remember_rung(id);
        }
        self.save();
        Some(t)
    }

    /// Active timers whose time has come and that were not rung yet.
    pub fn due(&self, now: f64) -> Vec<String> {
        self.list
            .iter()
            .filter(|t| t.active && !t.finished_locally && t.due_unix <= now)
            .map(|t| t.id.clone())
            .collect()
    }

    /// When the next active timer rings (seconds since the epoch), if any.
    pub fn next_due(&self) -> Option<f64> {
        self.next_due_early(|_| 0.0)
    }

    /// The same, each `early` seconds before: given whether it wakes with a station.
    pub fn next_due_early(&self, early: impl Fn(bool) -> f64) -> Option<f64> {
        self.list
            .iter()
            .filter(|t| t.active && !t.finished_locally)
            .map(|t| t.due_unix - early(t.station.is_some()))
            .min_by(f64::total_cmp)
    }

    /// The same, a timer only: no snoozed alarm.
    pub fn next_timer(&self) -> Option<f64> {
        self.timers()
            .filter(|t| t.active)
            .map(|t| t.due_unix)
            .min_by(f64::total_cmp)
    }

    /// Those that have not rung and are not an alarm's.
    fn timers(&self) -> impl Iterator<Item = &Timer> {
        self.list.iter().filter(|t| !t.finished_locally && !t.alarm)
    }

    /// A running timer is in its last [`FINAL_SECONDS`] (the soft tick each second).
    pub fn in_final_seconds(&self, now: f64) -> bool {
        self.timers().any(|t| {
            let left = t.due_unix - now;
            t.active && left > 0.0 && left <= FINAL_SECONDS as f64
        })
    }

    /// The ids of the timers shown with this name (a reflex's "il timer della pasta"), any case.
    pub fn named(&self, name: &str) -> Vec<String> {
        self.timers()
            .filter(|t| t.label().to_lowercase() == name.to_lowercase())
            .map(|t| t.id.clone())
            .collect()
    }

    /// The timer a change said aloud is for: of that name, or of any; the one that rings first, and
    /// to go on the paused one with the least left. Never a snoozed alarm.
    pub fn to_change(&self, name: Option<&str>, change: Change, now: f64) -> Option<String> {
        let name = name.map(str::to_lowercase);
        self.timers()
            .filter(|t| (name.as_ref()).is_none_or(|n| t.label().to_lowercase() == *n))
            .min_by(|a, b| {
                let other = |t: &Timer| t.active == (change == Change::Resume);
                (other(a).cmp(&other(b))).then(a.remaining(now).total_cmp(&b.remaining(now)))
            })
            .map(|t| t.id.clone())
    }

    pub fn mark_rung(&mut self, id: &str) {
        if let Some(t) = self.list.iter_mut().find(|t| t.id == id) {
            t.finished_locally = true;
            self.save();
        }
        self.remember_rung(id);
    }

    /// Rung by us (still listed, or removed recently).
    pub fn was_rung(&self, id: &str) -> bool {
        self.get(id).is_some_and(|t| t.finished_locally) || self.rung.iter().any(|r| r == id)
    }

    fn remember_rung(&mut self, id: &str) {
        if !self.rung.iter().any(|r| r == id) {
            self.rung.push_back(id.to_string());
            while self.rung.len() > 32 {
                self.rung.pop_front();
            }
        }
    }

    /// The timers for the screen, soonest first; rung timers are left out (the ringing screen
    /// shows them), and so are the alarms ([`Timers::snoozed`]).
    pub fn rows(&self, now: f64) -> Vec<TimerView> {
        let mut v: Vec<&Timer> = self.timers().collect();
        v.sort_by(|a, b| a.remaining(now).total_cmp(&b.remaining(now)));
        v.into_iter()
            .map(|t| {
                let left = t.remaining(now);
                TimerView {
                    id: t.id.clone(),
                    name: t.label(),
                    left: format_left(left),
                    fraction: if t.total_seconds > 0 {
                        (left / t.total_seconds as f64).clamp(0.0, 1.0) as f32
                    } else {
                        0.0
                    },
                    paused: !t.active,
                    due_unix: t.due_unix,
                }
            })
            .collect()
    }

    /// A timer of the body's own (set by touch, "+1 minuto", an alarm): `local-<n>` ids, never
    /// sent to Home Assistant.
    pub fn start_local(&mut self, name: Option<String>, seconds: u64, now: f64) -> String {
        let id = self.free_id();
        self.start(
            &wyoming::TimerStarted {
                id: id.clone(),
                total_seconds: seconds,
                name,
                start_hours: None,
                start_minutes: None,
                start_seconds: None,
            },
            now,
        );
        id
    }

    /// The timer `id`, already running, is one of `total` seconds: what it says when it rings.
    pub fn is_of(&mut self, id: &str, total: u64) {
        if let Some(t) = self.list.iter_mut().find(|t| t.id == id) {
            t.total_seconds = total;
        }
    }

    /// The timer `id` is the one the signals call so, asked for by `origin`.
    pub fn comes_from(&mut self, id: &str, call: Option<String>, origin: Option<Origin>) {
        if let Some(t) = self.list.iter_mut().find(|t| t.id == id) {
            (t.call, t.origin) = (call, origin);
            self.save();
        }
    }

    /// The timer of this call is this device's for good.
    pub fn falls_back(&mut self, call: &str) {
        self.fell_back.push_back(call.to_string());
        while self.fell_back.len() > 32 {
            self.fell_back.pop_front();
        }
        let Some(path) = &self.path else { return };
        let path = path.with_file_name(FELL_BACK);
        let r = serde_json::to_string(&self.fell_back)
            .map_err(std::io::Error::other)
            .and_then(|text| crate::keep::write(&path, &text, false));
        if let Err(e) = r {
            log::warn!("{}: {e}: not saved", path.display());
        }
    }

    pub fn fell_back(&self, call: &str) -> bool {
        self.fell_back.iter().any(|c| c == call)
    }

    /// The timer that the signals call so, rung or not.
    pub fn of_call(&self, call: &str) -> Option<&Timer> {
        self.list.iter().find(|t| t.call.as_deref() == Some(call))
    }

    /// It is this room's: who asked for it has said so.
    pub fn sure(&mut self, call: &str) {
        let of = |t: &&mut Timer| t.call.as_deref() == Some(call);
        if let Some(o) = (self.list.iter_mut().find(of)).and_then(|t| t.origin.as_mut()) {
            o.sure = true;
            self.save();
        }
    }

    /// The timers that other rooms asked for.
    pub fn of_others(&self) -> impl Iterator<Item = (&str, &Origin)> {
        (self.list.iter()).filter_map(|t| Some((t.call.as_deref()?, t.origin.as_ref()?)))
    }

    fn free_id(&self) -> String {
        let taken = |id: &String| self.list.iter().chain(&self.held).any(|t| t.id == *id);
        let mut ids = (0..).map(|n| format!("local-{n}"));
        ids.find(|id| !taken(id)).unwrap_or_default()
    }

    /// An alarm somebody talks over, by its name: until [`Timers::let_go`] it is in the file as one
    /// that rings again in `seconds`, for the program that starts after a crash or a power cut. In
    /// this one it is no timer and no alarm: it does not ring, is not shown nor found by anything.
    pub fn hold_alarm(&mut self, name: String, seconds: u64, now: f64) {
        self.held.push(Timer {
            id: self.free_id(),
            name: Some(name),
            due_unix: now + seconds as f64,
            total_seconds: seconds,
            active: true,
            remaining_at_pause: 0.0,
            finished_locally: false,
            alarm: true,
            rings_until: None,
            changed_here: false,
            station: None,
            call: None,
            origin: None,
            held: true,
        });
        self.save();
    }

    /// What was talked over is decided: stopped, or snoozed as any other.
    pub fn let_go(&mut self) {
        if !std::mem::take(&mut self.held).is_empty() {
            self.save();
        }
    }

    /// An alarm that is due, by its name ("07:00"): a local timer that is already over.
    pub fn start_alarm(&mut self, name: String, now: f64) -> String {
        let id = self.start_local(Some(name), 0, now);
        if let Some(t) = self.list.iter_mut().find(|t| t.id == id) {
            t.alarm = true;
            self.save();
        }
        id
    }

    /// An alarm that rang, by its name: it rings again in `seconds`. A version that knows no
    /// snoozing finds an alarm not yet due in the file, and rings it too.
    pub fn snooze_alarm(&mut self, name: String, seconds: u64, now: f64) -> String {
        let id = self.start_alarm(name, now);
        if let Some(t) = self.list.iter_mut().find(|t| t.id == id) {
            t.due_unix = now + seconds as f64;
            t.total_seconds = seconds;
            self.save();
        }
        id
    }

    /// The alarm `id` wakes with this station (None: the bell).
    pub fn wakes_with(&mut self, id: &str, station: Option<crate::radio::Station>) {
        if let Some(t) = self.list.iter_mut().find(|t| t.id == id && t.alarm)
            && t.station != station
        {
            t.station = station;
            self.save();
        }
    }

    /// The snoozed alarms, soonest first (not one that is due and waits for a conversation to end).
    pub fn snoozed(&self) -> Vec<Snoozed> {
        let mut v: Vec<Snoozed> = (self.list.iter())
            .filter(|t| t.alarm && !t.finished_locally && t.total_seconds > 0)
            .map(|t| Snoozed {
                id: t.id.clone(),
                time: t.label(),
                due_unix: t.due_unix,
            })
            .collect();
        v.sort_by(|a, b| a.due_unix.total_cmp(&b.due_unix));
        v
    }

    pub fn is_alarm(&self, id: &str) -> bool {
        self.get(id).is_some_and(|t| t.alarm)
    }

    /// An alarm starts ringing, until `until`; after a restart, until when it was to ring
    /// before. When it stops (None: not an alarm).
    pub fn alarm_rings(&mut self, id: &str, until: f64) -> Option<f64> {
        let t = self.list.iter_mut().find(|t| t.id == id && t.alarm)?;
        if t.rings_until.is_none() {
            t.rings_until = Some(until);
            self.save();
            return Some(until);
        }
        t.rings_until
    }

    /// The time jumped to `now` (the device slept, or its clock was put right): the alarms whose
    /// ringing would be over by then are missed, by their names. Not those in `ringing`.
    pub fn alarms_over(&mut self, now: f64, ring: f64, ringing: &[String]) -> Vec<String> {
        let over = |t: &Timer| {
            t.alarm && !ringing.contains(&t.id) && t.rings_until.unwrap_or(t.due_unix + ring) <= now
        };
        let names: Vec<String> = self
            .list
            .iter()
            .filter(|t| over(t))
            .map(Timer::label)
            .collect();
        if !names.is_empty() {
            self.list.retain(|t| !over(t));
            self.save();
        }
        names
    }

    /// The alarms nobody stopped that ended while the body was not running, told once.
    pub fn take_missed(&mut self) -> Vec<String> {
        std::mem::take(&mut self.missed)
    }

    /// A timer that has not rung, to be changed here: never an alarm that was snoozed.
    fn changeable(&mut self, id: &str) -> Option<&mut Timer> {
        (self.list.iter_mut()).find(|t| t.id == id && !t.alarm && !t.finished_locally)
    }

    /// Pauses a running timer or resumes a paused one (by touch).
    pub fn toggle_pause(&mut self, id: &str, now: f64) {
        if let Some(t) = self.get(id) {
            self.set_paused(id, t.active, now);
        }
    }

    /// Pauses a timer or lets it go on; what is left of it (None: no such timer). For Home
    /// Assistant's timers this is local only: Wyoming has no way to tell Home Assistant.
    pub fn set_paused(&mut self, id: &str, paused: bool, now: f64) -> Option<f64> {
        let t = self.changeable(id)?;
        let left = t.remaining(now);
        if t.active == paused {
            t.remaining_at_pause = left;
            t.due_unix = now + left;
            t.active = !paused;
            t.changed_here = true;
            self.save();
        }
        Some(left)
    }

    /// `seconds` more for a timer, running or paused, or less (it keeps [`LEAST_LEFT`] then, or
    /// the little it had); what is left of it (None: no such timer). Local only, as a pause.
    pub fn add(&mut self, id: &str, seconds: i64, now: f64) -> Option<f64> {
        let t = self.changeable(id)?;
        let had = t.remaining(now);
        let left = (had + seconds as f64).max(had.min(LEAST_LEFT));
        t.due_unix = now + left;
        t.remaining_at_pause = left;
        // The whole grows with it, for the bar.
        t.total_seconds = t.total_seconds.saturating_add_signed(seconds.max(0));
        t.changed_here = true;
        self.save();
        Some(left)
    }

    /// Home Assistant says that this timer is over, but it was changed here and goes on.
    pub fn ends_elsewhere(&self, id: &str, now: f64) -> bool {
        (self.get(id)).is_some_and(|t| {
            t.changed_here && !t.finished_locally && !(t.active && t.due_unix <= now)
        })
    }

    /// Cancelled by touch: gone, and a late `timer-finished` for it is ignored.
    pub fn cancel(&mut self, id: &str) -> Option<Timer> {
        self.remember_rung(id);
        let i = self.list.iter().position(|t| t.id == id)?;
        let t = self.list.remove(i);
        self.save();
        Some(t)
    }

    /// Written on every change: to `.tmp`, then renamed.
    fn save(&self) {
        let Some(path) = &self.path else { return };
        let all: Vec<&Timer> = self.list.iter().chain(&self.held).collect();
        let r = serde_json::to_string_pretty(&all)
            .map_err(std::io::Error::other)
            .and_then(|text| crate::keep::write(path, &text, false));
        if let Err(e) = r {
            log::warn!("{}: {e}: timers not saved", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn started(id: &str, secs: u64) -> wyoming::TimerStarted {
        wyoming::TimerStarted {
            id: id.into(),
            total_seconds: secs,
            name: Some("Pasta".into()),
            start_hours: None,
            start_minutes: None,
            start_seconds: Some(secs as u32),
        }
    }

    #[test]
    fn a_timer_kept_here_is_remembered_after_it_rang_and_a_restart() {
        let dir = std::env::temp_dir().join(format!("hc-fell-back-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("timers.json");
        let (mut t, _) = Timers::load(&path, 60, 1000.0);
        let id = t.start_local(None, 5, 1000.0);
        t.falls_back("c");
        t.comes_from(&id, Some("c".into()), None);
        t.mark_rung(&id);
        t.remove(&id);
        let (t, _) = Timers::load(&path, 60, 1010.0);
        assert!(t.is_empty() && t.fell_back("c") && !t.fell_back("d"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn mirror_ring_and_late_finish() {
        let mut t = Timers::in_memory();
        t.start(&started("a", 90), 1000.0);
        let r = &t.rows(1000.0)[0];
        assert_eq!(
            (r.name.as_str(), r.left.as_str(), r.fraction),
            ("Pasta", "01:30", 1.0)
        );
        assert_eq!(t.rows(1045.0)[0].fraction, 0.5);
        assert_eq!(t.next_due(), Some(1090.0));
        t.start(&started("b", 30), 1000.0);
        assert_eq!(t.next_due(), Some(1030.0));
        t.remove("b");
        assert!(t.due(1089.0).is_empty());
        assert_eq!(t.due(1090.0), vec!["a".to_string()]);
        t.mark_rung("a");
        assert!(t.due(1100.0).is_empty(), "rung once only");
        assert_eq!(t.next_due(), None);
        assert!(t.rows(1100.0).is_empty());
        t.remove("a");
        assert!(t.was_rung("a"), "remembered after removal");
        assert!(!t.was_rung("b"));
    }

    #[test]
    fn updates_pause_and_unknown_ids() {
        let mut t = Timers::in_memory();
        t.start(&started("a", 60), 0.0);
        let paused = wyoming::TimerUpdated {
            id: "a".into(),
            is_active: false,
            total_seconds: 42,
        };
        assert!(!t.update(&paused, 10.0));
        assert_eq!(t.rows(500.0)[0].left, "00:42", "frozen while paused");
        assert!(t.rows(500.0)[0].paused);
        assert!(t.due(500.0).is_empty());
        let resumed = wyoming::TimerUpdated {
            id: "a".into(),
            is_active: true,
            total_seconds: 42,
        };
        t.update(&resumed, 500.0);
        assert_eq!(t.due(542.0), vec!["a".to_string()]);
        let unknown = wyoming::TimerUpdated {
            id: "z".into(),
            is_active: true,
            total_seconds: 3700,
        };
        assert!(t.update(&unknown, 0.0));
        assert_eq!(t.get("z").unwrap().label(), "Timer");
        assert_eq!(format_left(3700.0), "1:01:40");
        assert_eq!(format_left(0.2), "00:01");
    }

    #[test]
    fn persisted_and_overdue_dropped() {
        let dir =
            std::env::temp_dir().join(format!("home-companion-timers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("timers.json");
        let (mut t, l) = Timers::load(&path, 600, 0.0);
        assert_eq!(l.kept, 0);
        t.start(&started("soon", 10), 1000.0);
        t.start(&started("old", 10), 0.0);
        t.start(&started("later", 100), 1000.0);
        let (t2, l) = Timers::load(&path, 600, 1020.0);
        assert_eq!(l.dropped, vec!["old".to_string()]);
        assert_eq!(l.kept, 2);
        assert_eq!(
            t2.due(1020.0),
            vec!["soon".to_string()],
            "due at start: rings at the next tick"
        );
        assert!(!path.with_extension("json.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_alarm_that_rings_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("home-companion-alarm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("timers.json");
        let (mut t, _) = Timers::load(&path, 600, 0.0);
        let a = t.start_alarm("07:00".into(), 1000.0);
        let station = crate::radio::Station::from_url("https://radio.example/a");
        t.wakes_with(&a, station.clone());
        assert_eq!(t.alarm_rings(&a, 1300.0), Some(1300.0));
        t.mark_rung(&a);
        let plain = t.start_local(None, 0, 1000.0);
        assert_eq!(t.alarm_rings(&plain, 1300.0), None, "a timer");
        t.mark_rung(&plain);
        // Two minutes in: due again, until the same end; the timer that rang is gone.
        let (mut t, _) = Timers::load(&path, 600, 1120.0);
        assert!(t.is_alarm(&a) && t.take_missed().is_empty());
        assert_eq!(t.get(&a).unwrap().station, station);
        assert_eq!(t.due(1120.0), std::slice::from_ref(&a));
        assert_eq!(t.alarm_rings(&a, 1420.0), Some(1300.0));
        t.mark_rung(&a);
        // Its end passed meanwhile: told once.
        let (mut t, l) = Timers::load(&path, 600, 1300.0);
        assert_eq!(l.dropped, [a]);
        assert_eq!(t.take_missed(), ["07:00"]);
        assert!(t.take_missed().is_empty() && t.is_empty());
        assert!(Timers::load(&path, 600, 1300.0).0.take_missed().is_empty());
        // The file of an earlier version.
        let old = r#"[{"id":"x","name":null,"due_unix":1310.0,"total_seconds":10,"active":true,
            "remaining_at_pause":10.0,"finished_locally":false}]"#;
        std::fs::write(&path, old).unwrap();
        assert_eq!(Timers::load(&path, 600, 1300.0).1.kept, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_snoozed_alarm_is_no_timer() {
        let mut t = Timers::in_memory();
        let id = t.snooze_alarm("07:00".into(), 600, 1000.0);
        assert!(t.is_alarm(&id));
        assert_eq!(t.snoozed()[0].due_unix, 1600.0);
        // Not among the timers, their last seconds or their names, but the device wakes for it.
        assert!(t.rows(1000.0).is_empty() && t.named("07:00").is_empty());
        assert!(!t.in_final_seconds(1595.0) && t.next_timer().is_none());
        assert_eq!(t.next_due(), Some(1600.0));
        assert_eq!(t.due(1600.0), std::slice::from_ref(&id));
        t.mark_rung(&id);
        assert!(t.snoozed().is_empty(), "it rings");
    }

    #[test]
    fn local_timers_by_touch() {
        let mut t = Timers::in_memory();
        let a = t.start_local(Some("Uova".into()), 60, 0.0);
        let b = t.start_local(None, 120, 0.0);
        assert_eq!((a.as_str(), b.as_str()), ("local-0", "local-1"));
        t.toggle_pause(&a, 30.0);
        assert!(t.due(100.0).is_empty(), "paused");
        t.toggle_pause(&a, 100.0);
        assert_eq!(t.next_due(), Some(120.0));
        assert!(t.cancel(&b).is_some());
        assert!(t.was_rung(&b), "a late timer-finished is ignored");
        assert_eq!(t.len(), 1);
    }

    #[test]
    fn a_timer_is_made_longer_or_shorter() {
        let mut t = Timers::in_memory();
        t.start(&started("a", 600), 0.0);
        assert_eq!(t.add("a", 300, 100.0), Some(800.0));
        let r = &t.rows(100.0)[0];
        assert_eq!((r.left.as_str(), r.due_unix), ("13:20", 900.0));
        assert!((r.fraction - 800.0 / 900.0).abs() < 1e-6, "{}", r.fraction);
        // Never under five seconds, nor longer than it was when it had less.
        assert_eq!(t.add("a", -3600, 100.0), Some(5.0));
        assert_eq!(t.add("a", -60, 102.0), Some(3.0));
        // Paused: it stays so, and goes on from there.
        assert_eq!(t.add("a", 57, 102.0), Some(60.0));
        assert_eq!(t.set_paused("a", true, 110.0), Some(52.0));
        assert_eq!(t.add("a", 60, 500.0), Some(112.0));
        assert!(t.due(5000.0).is_empty());
        assert_eq!(t.set_paused("a", false, 5000.0), Some(112.0));
        assert_eq!(t.next_due(), Some(5112.0));
        // One whose time came while somebody spoke starts from now.
        assert_eq!(t.add("a", 60, 6000.0), Some(60.0));
        assert_eq!(t.next_due(), Some(6060.0));
        t.mark_rung("a");
        assert_eq!(t.add("a", 60, 6060.0), None, "it rings");
        assert_eq!(t.add("z", 60, 0.0), None);
    }

    #[test]
    fn the_timer_the_voice_means() {
        let mut t = Timers::in_memory();
        t.snooze_alarm("07:00".into(), 10, 0.0);
        assert_eq!(t.to_change(None, Change::Pause, 0.0), None);
        let pasta = t.start_local(Some("Pasta".into()), 600, 0.0);
        let eggs = t.start_local(Some("Eggs".into()), 300, 0.0);
        let rice = t.start_local(Some("Rice".into()), 900, 0.0);
        let means = |t: &Timers, name, c| t.to_change(name, c, 0.0);
        assert_eq!(means(&t, None, Change::Add(60)), Some(eggs.clone()));
        assert_eq!(means(&t, Some("pasta"), Change::Add(60)), Some(pasta));
        assert_eq!(means(&t, Some("Tea"), Change::Add(60)), None);
        // Of those that run, but to go on, of those that are paused.
        t.set_paused(&eggs, true, 0.0);
        t.set_paused(&rice, true, 0.0);
        assert_ne!(means(&t, None, Change::Pause), Some(eggs.clone()));
        assert_eq!(means(&t, None, Change::Resume), Some(eggs));
        assert_eq!(means(&t, Some("rice"), Change::Take(60)), Some(rice));
    }

    /// A snoozed alarm is not to be put off for ever by what is meant for the timers.
    #[test]
    fn a_snoozed_alarm_is_not_paused() {
        let mut t = Timers::in_memory();
        let id = t.snooze_alarm("07:00".into(), 600, 0.0);
        t.toggle_pause(&id, 10.0);
        assert_eq!(t.set_paused(&id, true, 10.0), None);
        assert_eq!(t.add(&id, 600, 10.0), None);
        assert_eq!(t.due(600.0), [id]);
    }

    /// Home Assistant's own end of a timer changed here is not its end, also after a restart; one
    /// it changed itself afterwards is its again.
    #[test]
    fn home_assistant_ends_only_what_it_knows() {
        let dir = std::env::temp_dir().join(format!("home-companion-here-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("timers.json");
        let (mut t, _) = Timers::load(&path, 600, 0.0);
        for id in ["as it was", "paused", "longer", "shorter"] {
            t.start(&started(id, 60), 0.0);
        }
        t.toggle_pause("paused", 10.0);
        t.add("longer", 60, 10.0);
        t.add("shorter", -30, 10.0);
        let (mut t, _) = Timers::load(&path, 600, 60.0);
        assert!(!t.ends_elsewhere("as it was", 60.0));
        assert!(t.ends_elsewhere("paused", 60.0));
        assert!(t.ends_elsewhere("longer", 60.0));
        assert!(!t.ends_elsewhere("shorter", 60.0), "due here too");
        assert!(!t.ends_elsewhere("longer", 120.0), "and now it is over");
        assert!(!t.ends_elsewhere("unknown", 60.0));
        let u = wyoming::TimerUpdated {
            id: "paused".into(),
            is_active: true,
            total_seconds: 30,
        };
        t.update(&u, 60.0);
        assert!(!t.ends_elsewhere("paused", 60.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn final_seconds_and_names() {
        let mut t = Timers::in_memory();
        let a = t.start_local(Some("Pasta".into()), 60, 0.0);
        t.start_local(None, 100, 0.0);
        assert!(!t.in_final_seconds(49.0));
        assert!(t.in_final_seconds(50.0));
        assert!(t.in_final_seconds(59.5));
        assert!(!t.in_final_seconds(60.0), "ringing, not ticking");
        t.toggle_pause(&a, 55.0);
        assert!(!t.in_final_seconds(55.0), "paused");
        assert_eq!(t.named("pasta"), vec![a.clone()]);
        assert_eq!(t.named("Timer").len(), 1);
        assert!(t.named("Uova").is_empty());
        t.mark_rung(&a);
        assert!(
            t.named("Pasta").is_empty(),
            "rung timers are not asked about"
        );
    }
}
