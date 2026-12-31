// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The timers changed by voice: what a reflex and the brain's tools do, in one place.

use serde_json::{Value, json};

use super::*;
use crate::alarm_asks::Ask;
use crate::timers::Change;

/// A timer after a change.
struct Changed {
    name: String,
    left: f64,
    paused: bool,
}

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
