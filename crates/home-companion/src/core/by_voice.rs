// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The timers and alarms changed by voice: what a reflex and the brain's tools do, in one place.

use serde_json::{Value, json};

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

/// The clock is not to be believed yet.
struct NoClock;

impl Core {
    /// The timer of this name, or the one that rings first, is changed. None: there is none.
    fn change_timer(&mut self, change: Change, name: Option<&str>) -> Option<Changed> {
        let now = self.now();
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

    /// An alarm's next time passes in silence ([`Alarms::quiet`]), and the screen offers to take it
    /// back. None: there is no such alarm, or (with `Err`) the clock may be wrong: which time
    /// would be skipped, nobody knows, and it is better that it rings.
    fn quiet_alarm(&mut self, id: Option<u32>) -> Result<Option<Quiet>, NoClock> {
        let now = self.now() as i64;
        let repeats = |id| (self.d.alarms.list().iter()).any(|a| a.id == id && a.days != 0);
        if !self.watch.settled() && id.is_some_and(repeats) {
            return Err(NoClock);
        }
        let done = id.and_then(|id| self.d.alarms.quiet(id, now));
        let mut undo = crate::alarms::Undo::default();
        match &done {
            Some(Quiet::Gone(a, _)) => undo.gone.push(a.clone()),
            Some(Quiet::Skips(a, _)) => undo.skipped.push(a.id),
            _ => return Ok(done),
        }
        log::info!(event = "alarm_quiet", id = id, by = "voice"; "alarm not to ring its next time: {done:?}");
        self.ui(UiCommand::Alarms(self.d.alarms.list().to_vec()));
        self.ui(UiCommand::AlarmsQuiet(undo));
        Ok(done)
    }

    /// The answer of a reflex that wants this alarm quiet.
    pub(super) fn quiet_reflex(&mut self, id: Option<u32>) -> String {
        let now = self.now() as i64;
        let when = |me: &Self, at| {
            (me.words.as_ref()).map_or_else(String::new, |l| crate::alarms::when_text(l, now, at))
        };
        match self.quiet_alarm(id) {
            Ok(Some(Quiet::Gone(a, _))) => {
                self.reflex_text("reflex_alarm_cancelled", &[("time", &a.time())])
            }
            Ok(Some(Quiet::Skips(_, at))) => {
                self.reflex_text("reflex_alarm_skipped", &[("when", &when(self, at))])
            }
            Ok(Some(Quiet::Already(_, at))) => {
                self.reflex_text("reflex_alarm_already_skipped", &[("when", &when(self, at))])
            }
            Ok(None) => self.reflex_text("reflex_no_alarm", &[]),
            Err(NoClock) => self.reflex_text("reflex_alarm_no_clock", &[]),
        }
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
        let result = self.answer_ask(ask);
        log::info!(event = "alarms_ask_done", id = id; "timers: answered {result}");
        self.brain_send(crate::alarm_asks::result_request(id, result));
    }

    fn answer_ask(&mut self, ask: Ask) -> Value {
        match ask {
            Ask::Timer(change, name) => match self.change_timer(change, name.as_deref()) {
                Some(t) => {
                    json!({"name": t.name, "left_s": t.left.ceil() as i64, "paused": t.paused})
                }
                None => json!({"error": "no_timer"}),
            },
        }
    }
}
