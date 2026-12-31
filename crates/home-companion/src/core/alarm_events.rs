// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What Home Assistant is told of the alarms ([`crate::ha::events`]: `home_companion_alarm`,
//! `home_companion_next_alarm`). Only told: each is a message left to the screen's thread once the
//! thing is done, nothing is waited for and no answer is read, so an alarm rings the same with or
//! without Home Assistant.

use super::*;
use crate::ha::events;

impl Core {
    /// What became of the alarm of this time.
    pub(super) fn tell_alarm(&self, time: &str, fact: AlarmFact) {
        self.ui(UiCommand::AlarmEvent {
            event_type: events::ALARM_EVENT,
            data: events::alarm_data(time, self.now() as i64, &fact),
            // A missed one is news also when Home Assistant is back; that one rings is not.
            fresh: !matches!(fact, AlarmFact::Missed { .. }),
        });
    }

    /// The next alarm to ring, a snoozed one too, when it is another.
    pub(super) fn tell_next_alarm(&mut self) {
        if !self.watch.settled() {
            return;
        }
        let now = self.now() as i64;
        let snoozed = (self.d.timers.snoozed().into_iter())
            .map(|s| (s.time, s.due_unix as i64))
            .next();
        let set = self.d.alarms.next(now).map(|(a, at)| (a.time(), at));
        let next = snoozed.into_iter().chain(set).min_by_key(|(_, at)| *at);
        if self.watch.next_told.as_ref() != Some(&next) {
            self.ui(UiCommand::AlarmEvent {
                event_type: events::NEXT_ALARM_EVENT,
                data: events::next_alarm_data(next.as_ref().map(|(t, at)| (t.as_str(), *at))),
                fresh: false,
            });
            self.watch.next_told = Some(next);
        }
    }
}
