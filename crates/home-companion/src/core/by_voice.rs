// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The timers and alarms changed by voice: what a reflex and the brain's tools do, in one place.

use serde_json::{Value, json};

use super::ringing::Rang;
use super::*;
use crate::alarm_asks::Ask;
use crate::alarms::Quiet;
use crate::timers::Change;

/// A timer after a change.
struct Changed {
    name: String,
    left: f64,
    paused: bool,
}

/// The alarms a command said aloud is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Which {
    /// "The alarm": the one that has just rung, else the next one.
    Next,
    /// The next one to ring ("salta la prossima sveglia").
    Coming,
    /// The one at this time, or twelve hours later.
    At(u8, u8),
    /// The one at this time and no other (the brain's: it knows which of the two is meant).
    Exactly(u8, u8),
    /// All those of tomorrow ([`Alarms::tomorrow`]).
    Tomorrow,
}

/// What became of them.
#[derive(Debug)]
enum Quieted {
    /// It was ringing until a moment ago, by its time: it is stopped, and nothing else is changed.
    Stopped(String),
    /// It was to ring again: not any more.
    Snoozed(String),
    /// At least one.
    Done(Vec<Quiet>),
    None,
    NoneAt(String),
    /// The clock is not to be believed yet: nothing changed.
    NoClock,
}

impl Core {
    /// A new alarm; the station it wakes with, if it has one.
    pub(super) fn set_alarm(
        &mut self,
        (hour, minute): (u8, u8),
        days: u8,
        sound: AlarmSound,
        by: &str,
    ) -> Option<String> {
        let station = match sound {
            AlarmSound::Bell => None,
            AlarmSound::Station(s) => Some(*s),
            AlarmSound::Radio => self.d.radio.as_ref().and_then(|r| r.resume_target()),
        };
        let id = self.d.alarms.add_with(hour, minute, days, station);
        let set = self.d.alarms.list().iter().find(|a| a.id == id);
        let station = set.and_then(|a| a.station.as_ref()).map(|s| s.name.clone());
        log::info!(event = "alarm_set", id = id, days = days, by = by, radio = station.is_some(); "alarm {hour:02}:{minute:02} set ({by})");
        self.ui(UiCommand::Alarms(self.d.alarms.list().to_vec()));
        station
    }

    /// "Svegliami alle sette con la radio": with no station to play it is the bell, and he says so.
    pub(super) fn radio_alarm_reflex(&mut self, hour: u8, minute: u8) -> String {
        let time = format!("{hour:02}:{minute:02}");
        match self.set_alarm((hour, minute), 0, AlarmSound::Radio, "reflex") {
            Some(name) => self.reflex_text(
                "reflex_alarm_set_radio",
                &[("time", &time), ("station", &name)],
            ),
            None => self.reflex_text("reflex_alarm_set_no_radio", &[("time", &time)]),
        }
    }

    /// The timer of this name, or the one that rings first, is changed. None: there is none.
    fn change_timer(&mut self, change: Change, name: Option<&str>) -> Option<Changed> {
        let now = self.now();
        // One that was ringing until a moment ago has nothing left: it starts from what is added.
        let named = |r: &Rang| {
            let label = r.name.as_deref().unwrap_or("Timer").to_lowercase();
            !r.alarm && name.is_none_or(|n| n.to_lowercase() == label)
        };
        if let Change::Add(s) = change
            && let Some(i) = self.rang.iter().position(named)
        {
            let r = self.rang.remove(i);
            let id = self.d.timers.start_local(r.name, s, now);
            log::info!(event = "timer_changed", id = id.as_str(), left_s = s; "what rang goes on as {id}: {s} s");
            self.refresh_rows(true);
            return Some(Changed {
                name: self.d.timers.get(&id)?.label(),
                left: s as f64,
                paused: false,
            });
        }
        let id = self.d.timers.to_change(name, change, now)?;
        let left = match change {
            Change::Add(s) => self.d.timers.add(&id, s as i64, now),
            Change::Take(s) => self.d.timers.add(&id, -(s as i64), now),
            Change::Pause => self.d.timers.set_paused(&id, true, now),
            Change::Resume => self.d.timers.set_paused(&id, false, now),
        }?;
        log::info!(event = "timer_changed", id = id.as_str(), left_s = left; "timer {id}: {change:?}, {left:.0} s left");
        self.refresh_rows(true);
        let t = self.d.timers.get(&id)?;
        Some(Changed {
            name: t.label(),
            left,
            paused: !t.active,
        })
    }

    /// The answer of a reflex that changes a timer: the words shown and, when others, those said.
    pub(super) fn timer_reflex(
        &mut self,
        change: Change,
        name: Option<&str>,
    ) -> (String, Option<String>) {
        let Some(t) = self.change_timer(change, name) else {
            let words = match name {
                Some(n) => self.reflex_text("reflex_no_timer_named", &[("name", n)]),
                None => self.reflex_text("reflex_no_timer", &[]),
            };
            return (words, None);
        };
        let key = match change {
            Change::Add(_) | Change::Take(_) => "reflex_timer_changed",
            Change::Pause => "reflex_timer_paused",
            Change::Resume => "reflex_timer_resumed",
        };
        let words = |left: &str| self.reflex_text(key, &[("name", &t.name), ("left", left)]);
        let left = crate::timers::format_left(t.left);
        (words(&left), Some(words(&self.said_duration(t.left))))
    }

    /// The alarms meant are not to ring their next time ([`Alarms::quiet`]), and the screen offers to
    /// take it back.
    fn quiet_alarms(&mut self, which: Which) -> Quieted {
        let now = self.now() as i64;
        let time = |(h, m): (u8, u8)| format!("{h:02}:{m:02}");
        let at = match which {
            Which::At(h, m) => Some(self.alarm_time_meant(h, m)),
            Which::Exactly(h, m) => Some((h, m)),
            _ => None,
        };
        // The one that has just been stopped, by the wake word: it is that one that is meant, and not
        // tomorrow's.
        let rang = (self.rang.iter()).find(|r| {
            r.alarm && (at.is_none() || r.name == at.map(time)) && !matches!(which, Which::Tomorrow)
        });
        if let Some(r) = rang.filter(|_| which != Which::Coming) {
            let time = r.name.clone().unwrap_or_default();
            // Also if the agent that asked for it fails afterwards.
            self.rang_heard(by::VOICE);
            return Quieted::Stopped(time);
        }
        // The one that is to ring again, before the next ones.
        let snoozed = (self.d.timers.snoozed().into_iter())
            .find(|s| at.is_none_or(|at| s.time == time(at)))
            .filter(|_| which != Which::Tomorrow);
        if let Some(s) = snoozed {
            self.drop_snoozed(&s.time, by::VOICE);
            return Quieted::Snoozed(s.time);
        }
        // Which day it is, and so which time would be skipped, nobody knows yet: better that it
        // rings.
        let settled = self.watch.settled();
        let coming = || self.d.alarms.coming(now);
        let mut after = now;
        let ids: Vec<u32> = match which {
            Which::Tomorrow if !settled => return Quieted::NoClock,
            Which::Tomorrow => {
                let (ids, from) = self.d.alarms.tomorrow(now);
                after = from;
                ids
            }
            Which::At(..) | Which::Exactly(..) => coming()
                .filter(|(a, _)| at == Some((a.hour, a.minute)))
                .min_by_key(|(a, at)| (a.days != 0, *at))
                .map(|(a, _)| a.id)
                .into_iter()
                .collect(),
            Which::Next | Which::Coming => self
                .d
                .alarms
                .next(now)
                .map(|(a, _)| a.id)
                .into_iter()
                .collect(),
        };
        let repeats = |a: &Alarm| ids.contains(&a.id) && a.days != 0;
        if !settled && self.d.alarms.list().iter().any(repeats) {
            return Quieted::NoClock;
        }
        let done: Vec<Quiet> = (ids.into_iter())
            .filter_map(|id| self.d.alarms.quiet_after(id, after, now))
            .collect();
        let mut undo = crate::alarms::Undo::default();
        for q in &done {
            match q {
                Quiet::Gone(a, _) => undo.gone.push(a.clone()),
                Quiet::Skips(a, _) => undo.skipped.push(a.id),
                Quiet::Already(..) => {}
            }
        }
        if undo != Default::default() {
            log::info!(event = "alarm_quiet", by = "voice"; "alarms not to ring their next time: {done:?}");
            self.ui(UiCommand::Alarms(self.d.alarms.list().to_vec()));
            self.ui(UiCommand::AlarmsQuiet(undo));
        }
        match (done.is_empty(), at) {
            (true, Some(at)) => Quieted::NoneAt(time(at)),
            (true, None) => Quieted::None,
            _ => Quieted::Done(done),
        }
    }

    /// The time an alarm is named by: "delle sette" with none at 7:00 is the one at 19:00.
    fn alarm_time_meant(&self, hour: u8, minute: u8) -> (u8, u8) {
        let there = |h: u8| {
            let time = format!("{h:02}:{minute:02}");
            self.rang
                .iter()
                .any(|r| r.alarm && r.name.as_ref() == Some(&time))
                || self.d.timers.snoozed().iter().any(|s| s.time == time)
                || (self.d.alarms.list().iter()).any(|a| a.on && (a.hour, a.minute) == (h, minute))
        };
        let evening = (1..12).contains(&hour) && !there(hour) && there(hour + 12);
        (if evening { hour + 12 } else { hour }, minute)
    }

    /// "Tomorrow 07:00", in the words of the screen.
    fn when(&self, at: i64) -> String {
        let now = self.now() as i64;
        (self.words.as_ref()).map_or_else(String::new, |l| crate::alarms::when_text(l, now, at))
    }

    /// The answer of a reflex that wants alarms quiet.
    pub(super) fn quiet_reflex(&mut self, which: Which) -> String {
        let (key, arg, value) = match self.quiet_alarms(which) {
            Quieted::Stopped(time) => ("reflex_alarm_stopped", "time", time),
            Quieted::Snoozed(time) => ("reflex_alarm_cancelled", "time", time),
            Quieted::NoneAt(time) => ("reflex_no_alarm_at", "time", time),
            Quieted::NoClock => ("reflex_alarm_no_clock", "", String::new()),
            Quieted::None if which == Which::Tomorrow => {
                ("reflex_no_alarm_tomorrow", "", String::new())
            }
            Quieted::None => ("reflex_no_alarm", "", String::new()),
            // Those to skip an earlier time keep that one: an alarm skips one at a time.
            Quieted::Done(all)
                if which == Which::Tomorrow
                    && !all.iter().all(|q| matches!(q, Quiet::Already(..))) =>
            {
                let times: Vec<String> = (all.iter())
                    .filter_map(|q| match q {
                        Quiet::Gone(_, at) | Quiet::Skips(_, at) => Some(self.when(*at)),
                        Quiet::Already(..) => None,
                    })
                    .collect();
                ("reflex_alarms_quiet", "when", times.join(", "))
            }
            Quieted::Done(all) => match &all[0] {
                Quiet::Gone(a, _) => ("reflex_alarm_cancelled", "time", a.time()),
                Quiet::Skips(_, at) => ("reflex_alarm_skipped", "when", self.when(*at)),
                Quiet::Already(_, at) => ("reflex_alarm_already_skipped", "when", self.when(*at)),
            },
        };
        self.reflex_text(key, &[(arg, &value)])
    }

    /// The alarms that are on, those to ring again first, then by when they ring.
    pub(super) fn alarm_list_reflex(&mut self) -> String {
        let now = self.now() as i64;
        let again = self.d.timers.snoozed().into_iter().map(|s| {
            let t = crate::ui::screen::local_hm(s.due_unix as i64).0;
            let until = self.reflex_text("snoozed_until", &[("t", &t)]);
            format!("{} ({})", s.time, until.to_lowercase())
        });
        let mut coming: Vec<(&Alarm, i64)> = self.d.alarms.coming(now).collect();
        coming.sort_by_key(|(_, at)| *at);
        let alarms = coming.into_iter().map(|(a, at)| {
            if a.days == 0 {
                return self.when(at);
            }
            let mut item = format!("{} {}", a.time(), self.days_said(a.days));
            if let (Some(skip), Some(l)) = (a.skipped(now), &self.words) {
                let day = crate::alarms::day_text(l, now, skip);
                let skipped = self.reflex_text("alarm_skipped", &[("d", &day)]);
                item += &format!(" ({})", skipped.to_lowercase());
            }
            item
        });
        let items: Vec<String> = again.chain(alarms).collect();
        if items.is_empty() {
            return self.reflex_text("reflex_no_alarm", &[]);
        }
        format!("{}.", items.join("; "))
    }

    /// The days of an alarm as they are said: "every day", "Monday, Wednesday".
    fn days_said(&self, days: u8) -> String {
        use crate::alarms::{EVERY_DAY, WEEKDAYS, WEEKEND};
        let key = match days {
            EVERY_DAY => "say_every_day",
            WEEKDAYS => "say_weekdays",
            WEEKEND => "say_weekend",
            _ => {
                let names = self.words.as_ref().map_or(&[][..], |l| &l.days);
                let on: Vec<&str> = (0..7)
                    .filter(|i| days & (1 << i) != 0)
                    .filter_map(|i| names.get((i + 1) % 7).map(String::as_str))
                    .collect();
                return on.join(", ");
            }
        };
        self.reflex_text(key, &[])
    }

    /// What rang rings again: after how many seconds. None: nothing was ringing.
    fn snooze_what_rang(&mut self, minutes: Option<u32>) -> Option<u64> {
        let rang = std::mem::take(&mut self.rang);
        let first = self.ring_again(rang, minutes, by::VOICE);
        self.rang_heard(by::VOICE);
        first
    }

    pub(super) fn snooze_reflex(&mut self, minutes: Option<u32>) -> String {
        let Some(s) = self.snooze_what_rang(minutes) else {
            return String::new();
        };
        let d = self.said_duration(s as f64);
        self.reflex_text("reflex_snoozed", &[("duration", &d)])
    }

    /// "Undo" on the screen, or "skipped" touched: they ring as before.
    pub(super) fn alarms_back(&mut self, undo: crate::alarms::Undo) {
        log::info!(event = "alarm_back", by = "touch"; "alarms to ring again: {undo:?}");
        for id in undo.skipped {
            self.d.alarms.unskip(id);
        }
        for a in undo.gone {
            self.d.alarms.restore(a);
        }
        self.ui(UiCommand::Alarms(self.d.alarms.list().to_vec()));
    }

    /// The brain's tools ask (crate::alarm_asks): done, and answered.
    pub(super) fn on_ask(&mut self, id: i64, ask: Ask) {
        let ask = match ask {
            Ask::Briefing(text) => return self.on_briefing(id, text),
            ask => ask,
        };
        let about_alarms = !matches!(ask, Ask::List | Ask::Timer(..));
        let result = self.answer_ask(ask);
        if about_alarms && result.get("error").is_none() {
            self.rang_heard(by::VOICE);
        }
        log::info!(event = "alarms_ask_done", id = id; "timers: answered {result}");
        self.brain_send(crate::alarm_asks::result_request(id, result));
    }

    fn quiet_told(&mut self, which: Which) -> Value {
        let done = |done: &str, time: String| json!({"done": done, "time": time});
        match self.quiet_alarms(which) {
            Quieted::Stopped(time) => done("stopped", time),
            Quieted::Snoozed(time) => done("not_again", time),
            Quieted::Done(all) => {
                let told = |q: &Quiet| {
                    let (what, a, at) = match q {
                        Quiet::Gone(a, at) => ("gone", a, at),
                        Quiet::Skips(a, at) => ("skipped", a, at),
                        Quiet::Already(a, at) => ("already_skipped", a, at),
                    };
                    let mut v = done(what, a.time());
                    v["date"] = json!(crate::usage::local_day(*at));
                    v
                };
                match &all[..] {
                    [one] => told(one),
                    all => json!({"all": all.iter().map(told).collect::<Vec<_>>()}),
                }
            }
            Quieted::None | Quieted::NoneAt(_) => {
                json!({"error": "no_alarm", "alarms": self.alarms_told()})
            }
            Quieted::NoClock => json!({"error": "no_clock"}),
        }
    }

    /// The alarms that are on, as crates/brain/src/alarms.rs has them.
    fn alarms_told(&self) -> Vec<Value> {
        let now = self.now() as i64;
        let again = self.d.timers.snoozed().into_iter().map(|s| {
            let t = crate::ui::screen::local_hm(s.due_unix as i64).0;
            json!({"time": s.time, "rings_again": t})
        });
        let mut coming: Vec<(&Alarm, i64)> = self.d.alarms.coming(now).collect();
        coming.sort_by_key(|(_, at)| *at);
        let day = crate::usage::local_day;
        let alarms = coming.into_iter().map(|(a, at)| {
            let mut v = json!({"time": a.time(), "days": a.days, "next": day(at)});
            if let Some(s) = &a.station {
                v["station"] = json!(s.name);
            }
            if let Some(skip) = a.skipped(now) {
                v["skips"] = json!(day(skip));
            }
            v
        });
        again.chain(alarms).collect()
    }

    fn answer_ask(&mut self, ask: Ask) -> Value {
        match ask {
            Ask::Timer(change, name) => match self.change_timer(change, name.as_deref()) {
                Some(t) => {
                    json!({"name": t.name, "left_s": t.left.ceil() as i64, "paused": t.paused})
                }
                None => json!({"error": "no_timer"}),
            },
            Ask::SetRadio(h, m, days) => {
                let station = self.set_alarm((h, m), days, AlarmSound::Radio, "brain");
                json!({"set": format!("{h:02}:{m:02}"), "station": station})
            }
            // Taken by `on_ask`.
            Ask::Briefing(_) => Value::Null,
            Ask::List => json!({"alarms": self.alarms_told()}),
            Ask::Cancel(h, m) => self.quiet_told(Which::Exactly(h, m)),
            Ask::SkipNext => self.quiet_told(Which::Coming),
            Ask::SkipTomorrow => self.quiet_told(Which::Tomorrow),
            Ask::Stop => match self.rang.iter().find(|r| r.alarm) {
                Some(r) => json!({"done": "stopped", "time": r.name}),
                None => json!({"error": "nothing_rang"}),
            },
            Ask::Snooze(minutes) => match self.snooze_what_rang(minutes) {
                Some(s) => json!({"snoozed_minutes": s / 60}),
                None => json!({"error": "nothing_rang"}),
            },
        }
    }
}
