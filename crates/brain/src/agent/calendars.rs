// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The calendars of Home Assistant: read for the "next" card and the agenda, and the one tool that
//! writes in them, `calendar_add`. It never writes by itself: every appointment is a question to
//! the user first, one that says it all (house/appointment.rs), or the PIN on a device that keeps
//! to its room; and what the yes carries out is what the question said, not a new call of the
//! model. One fixed service with checked data: the `calendar` domain is not among the ones
//! `home_control` commands.

use super::*;
use crate::calendar::{self, Calendar, NewEvent, Span};

/// How long Home Assistant may take to write an appointment: the calendar may be on the internet.
const WRITE: Duration = Duration::from_secs(25);

pub(super) fn spec() -> ToolSpec {
    ToolSpec {
        name: "calendar_add",
        description: "Write a new appointment in the user's calendar: 'segna il dentista giovedì alle \
                      15', 'put dinner with Anna in the calendar on Friday at 8 pm'. The device itself \
                      asks the user, saying the day, the time and the calendar: call this at once, do not \
                      ask 'shall I?' first, and if the result has asked, say nothing. Resolve the day \
                      yourself from 'Now' in your context. Only when the user asked for an appointment \
                      or an event: to be reminded of something is schedule. If they did not say what \
                      or which day, ask; without a time ask whether it is for the whole day.",
        parameters: json!({
            "type": "object",
            "properties": {
                "title": {"type": "string", "description": "what it is, short, in the user's language, at most 80 characters"},
                "start": {"type": "string", "description": "on this home's clock: YYYY-MM-DDTHH:MM, or YYYY-MM-DD for a whole day"},
                "end": {"type": "string", "description": "only if the user said how long or until when: written like start; for whole days the last day. Without it: one hour, or that day"},
                "calendar": {"type": "string", "description": "the calendar's name, only when the user said one"}
            },
            "required": ["title", "start"]
        }),
    }
}

impl Brain {
    /// The calendars to read and write: brain.toml's, else the ones chosen on the screen; empty:
    /// every one.
    fn chosen_calendars(&self) -> Vec<String> {
        if self.cfg.briefing.calendars.is_empty() {
            lock(&self.chosen_calendars).clone()
        } else {
            self.cfg.briefing.calendars.clone()
        }
    }

    /// The same as entities: all of Home Assistant's when none is chosen.
    pub(super) fn calendar_entities(&self) -> Vec<String> {
        let chosen = self.chosen_calendars();
        if !chosen.is_empty() {
            return chosen;
        }
        self.calendars()
            .map(|v| v.into_iter().map(|c| c.id).collect())
            .unwrap_or_default()
    }

    /// The same as they are in Home Assistant now, with their names (kept for the agenda).
    fn calendars(&self) -> Result<Vec<Calendar>, String> {
        let chosen = self.chosen_calendars();
        let all: Vec<Calendar> = self
            .states_in("calendar")?
            .into_iter()
            .filter(|(id, _, _)| chosen.is_empty() || chosen.contains(id))
            .map(|(id, name, state)| Calendar::new(id, &name, &state))
            .collect();
        lock(&self.upcoming).names = all.iter().map(|c| (c.id.clone(), c.name.clone())).collect();
        Ok(all)
    }

    /// The `upcoming` and `agenda` events now, from one read of the calendars.
    fn fetch_calendars(&self, at: i64) -> Option<(Value, Value)> {
        let ha = self.ha().filter(|h| h.has_token())?;
        let cals = self.calendar_entities();
        let v = if cals.is_empty() {
            Value::Null
        } else {
            // Every state of the house, for a name: only when one is not known yet.
            let known = {
                let st = lock(&self.upcoming);
                cals.iter().all(|c| st.names.contains_key(c))
            };
            if !known && let Err(e) = self.calendars() {
                log::warn!(event = "brain_calendar"; "the calendars' names: {e}");
            }
            let cmd = json!({"type": "call_service", "domain": "calendar", "service": "get_events",
                "service_data": {"duration": {"days": calendar::AGENDA_DAYS}},
                "return_response": true, "target": {"entity_id": cals}});
            ha.call(cmd, Duration::from_secs(15))
                .inspect_err(|e| log::warn!(event = "brain_calendar"; "calendars: {e}"))
                .ok()?
        };
        let names = lock(&self.upcoming).names.clone();
        let agenda = calendar::agenda_from(&v, &names, at);
        Some((
            calendar::to_event(&calendar::upcoming_from(&v, at)),
            crate::events::agenda(&agenda),
        ))
    }

    /// Reads the calendars when the last read is 10 minutes old (or the choice changed, or an
    /// appointment was just written) and returns the events, `upcoming` and `agenda`, that differ
    /// from the ones sent last. Called every few seconds from main.
    pub fn refresh_upcoming(&self, at: i64) -> Vec<Value> {
        let wanted = {
            let st = lock(&self.upcoming);
            if st.checked != 0 && at - st.checked < 600 {
                return Vec::new();
            }
            st.wanted
        };
        let Some((next, agenda)) = self.fetch_calendars(at) else {
            return Vec::new();
        };
        let mut st = lock(&self.upcoming);
        if st.wanted == wanted {
            st.checked = at;
        }
        let mut changed = Vec::new();
        if st.last.as_ref() != Some(&next) {
            st.last = Some(next.clone());
            changed.push(next);
        }
        if st.agenda.as_ref() != Some(&agenda) {
            st.agenda = Some(agenda.clone());
            changed.push(agenda);
        }
        changed
    }

    /// `calendar_add`: the appointment, checked, becomes a question. Nothing is written here.
    pub(super) fn calendar_add(&self, args: &Value) -> Result<Value, String> {
        let get = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").trim();
        let now = self.now_ms() / 1000;
        let title = calendar::new_title(get("title"))?;
        let span = Span::parse(get("start"), get("end"), now, &planned::zone)?;
        let all = self.calendars()?;
        let into = calendar::pick(&all, get("calendar"))?;
        let new = NewEvent {
            calendar: into.id.clone(),
            calendar_name: into.name.clone(),
            title,
            span,
        };
        let then = Then::Event(new.clone());
        if let Some(known) = self.known(|q, _| q.then == then) {
            return Ok(known);
        }
        let lang = crate::house::Lang::of(&self.language());
        let (needs, text) = match self.room_lock() {
            None => (
                Needs::Yes,
                crate::house::event_question(&new, now, &planned::zone, lang),
            ),
            Some(_) => (
                Needs::Pin,
                crate::house::event_pin_text(&new, now, &planned::zone, lang),
            ),
        };
        let mut r = json!({"asked": null});
        let asked = self.ask_then(Vec::new(), needs, then, text, vec![new.title]);
        note_asked(&mut r, asked, needs);
        Ok(r)
    }

    /// The question of an appointment was answered yes (or with its PIN): it is written, once,
    /// whatever Home Assistant answers. Its title if it was not.
    pub(super) fn event_answered(&self, ha: &Ha, new: &NewEvent, pass: Pass) -> Vec<String> {
        // The room lock came on in between: a yes is not enough any more.
        let may = match self.room_lock() {
            Some(_) if pass != Pass::Pin => Err(PIN_NOTE.to_string()),
            _ => Ok(()),
        };
        // Still one of the chosen ones, and there: Home Assistant says "done" for one that is not.
        let there = may.and_then(|()| self.calendars()).and_then(|all| {
            all.iter()
                .any(|c| c.id == new.calendar && c.writable)
                .then_some(())
                .ok_or_else(|| "it takes no events now".to_string())
        });
        let written = there.and_then(|()| {
            let cmd = json!({"type": "call_service", "domain": "calendar",
                "service": "create_event", "service_data": new.service_data()});
            ha.call(cmd, WRITE)
        });
        // Read again also when it failed: an answer that did not come says nothing.
        lock(&self.upcoming).again();
        match written {
            Ok(_) => {
                log::info!(event = "brain_calendar_add", calendar = new.calendar.as_str(); "an appointment written in {}", new.calendar);
                let id = self.next_id();
                self.broadcast(&[crate::events::changed(
                    id,
                    &new.calendar,
                    &new.title,
                    "create_event",
                    None,
                    false,
                )]);
                Vec::new()
            }
            Err(e) => {
                log::warn!(event = "brain_calendar_add", calendar = new.calendar.as_str(); "not written in {}: {e}", new.calendar);
                vec![new.title.clone()]
            }
        }
    }
}
