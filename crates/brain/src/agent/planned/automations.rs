// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The automations in Home Assistant that hold the commands: read, made, loaded, deleted.

use super::*;

impl Brain {
    /// The turn to make commands ([`Making`]).
    pub(super) fn making(&self) -> Result<Making<'_>, Trouble> {
        let until = Instant::now() + TURN;
        loop {
            if let Some(m) = self.try_making() {
                return Ok(m);
            }
            if Instant::now() >= until {
                return Err(unreachable(
                    "nothing was set: Home Assistant is slow, another command is still being made",
                ));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn try_making(&self) -> Option<Making<'_>> {
        match self.later_making.try_lock() {
            Ok(m) => Some(m),
            Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    /// Our automations now, after tidying up ([`Brain::settle`]).
    pub(super) fn look(&self, ha: &Ha) -> Result<Board, Trouble> {
        self.look_as(ha, None)
    }

    /// The same, by who is about to make one.
    pub(super) fn look_as(&self, ha: &Ha, making: Option<&Making>) -> Result<Board, Trouble> {
        let mut b = self.read(ha)?;
        self.settle(ha, &mut b, making);
        b.items
            .sort_by_key(|p| (p.next.is_none(), p.next, p.last.map(|t| -t), p.id.clone()));
        if let Some(next) = b.items.iter().filter_map(|p| p.next).min() {
            self.look_before(next + self.now_ms() / 1000 - b.now + LOOK_AFTER);
        }
        Ok(b)
    }

    pub(super) fn read(&self, ha: &Ha) -> Result<Board, Trouble> {
        // Not the one that is being made now: it may be ready before this is over.
        let mine = self.mine(|m| {
            m.iter()
                .filter(|(_, v)| v["half"] != true)
                .map(|(id, _)| id.clone())
                .collect()
        });
        let mut r = ha
            .call_many(
                vec![
                    json!({"type": "auth/current_user"}),
                    json!({"type": "get_config"}),
                    json!({"type": "get_states"}),
                    json!({"type": "config/entity_registry/list_for_display"}),
                    json!({"type": "config/device_registry/list"}),
                ],
                ASK,
            )
            .map_err(unreachable)?
            .into_iter();
        let mut next = || r.next().unwrap_or_else(|| Err("no answer".into()));
        let user = next().map_err(unreachable)?;
        // One that does not say is taken to be up.
        let running = next().is_ok_and(|c| c["state"].as_str().is_none_or(|s| s == "RUNNING"));
        let states = next().map_err(unreachable)?;
        // Without the registries no device is known to be in a room.
        let registry = next().unwrap_or(Value::Null);
        let devices = next().unwrap_or(Value::Null);
        let mut board = Board {
            admin: user["is_admin"] == true,
            running,
            now: self.their_clock(ha)?,
            items: Vec::new(),
            mine,
        };
        let seen = later::find_ours(&states);
        if seen.is_empty() {
            return Ok(board);
        }
        if !board.admin {
            return Err(not_admin());
        }
        let configs = ha
            .call_many(
                seen.iter()
                    .map(|s| json!({"type": "automation/config", "entity_id": s.entity_id}))
                    .collect(),
                ASK,
            )
            .map_err(unreachable)?;
        let now = board.now;
        let mut found: Vec<Found> = seen
            .into_iter()
            .zip(configs)
            .map(|(s, c)| {
                let c = match c {
                    Ok(v) => later::from_automation(&v["config"]).map_err(Some),
                    Err(_) => Err(None),
                };
                // Read by its entity: the id in it must be the one of the states.
                let c = match c {
                    Ok(c) if c.id != s.id => Err(None),
                    c => c,
                };
                let status = match &c {
                    Ok(c) => later::status(&c.timing, &s, now, &zone),
                    Err(_) if s.running => Status::Running,
                    Err(Some(_)) if s.state == "on" => Status::Waiting,
                    Err(Some(_)) if s.state == "off" => Status::SwitchedOff,
                    Err(_) => Status::Unknown,
                };
                (s, c, status)
            })
            .collect();
        self.ask_the_logbook(ha, &mut found, now);

        let ids: Map<String, Value> = found
            .iter()
            .filter_map(|(_, c, _)| c.as_ref().ok())
            .flat_map(|c| c.entity_ids.iter())
            .map(|e| (e.clone(), json!({"conversation": true})))
            .collect();
        // Their devices, exposed to the voice assistant or not: where they are is the question.
        let there = crate::ha::entities_from(
            &json!({"exposed_entities": ids}),
            &states,
            &registry,
            &devices,
            &Value::Null,
        );
        let locked = self.room_lock().is_some();
        board.items = found
            .into_iter()
            .map(|(s, c, status)| {
                let edited = matches!(c, Err(Some(_)));
                let c = c.ok();
                let elsewhere = c.as_ref().is_none_or(|c| {
                    c.entity_ids.iter().any(|id| {
                        there
                            .iter()
                            .find(|e| e.entity_id == *id)
                            .is_none_or(|e| self.needs_pin(e))
                    })
                });
                Planned {
                    name: self.shown_name(c.as_ref().map_or(&s.name, |c| &c.name)),
                    id: s.id,
                    edited,
                    status,
                    next: c.as_ref().and_then(|c| c.timing.next(now, &zone)),
                    last: c.as_ref().and_then(|c| c.timing.last(now, &zone)),
                    pin: locked && elsewhere,
                    missing: c
                        .as_ref()
                        .map(|c| c.missing(&states).iter().map(|e| e.to_string()).collect())
                        .unwrap_or_default(),
                    command: c,
                }
            })
            .collect();
        Ok(board)
    }

    /// What the states alone cannot tell: after a crash Home Assistant forgets up to 15 minutes
    /// of them, and a command that ran looks missed; one that failed and was switched off by
    /// hand looks done. Its logbook remembers. Without it, a missed one is not said to be.
    fn ask_the_logbook(&self, ha: &Ha, found: &mut [Found], now: i64) {
        let doubtful = |s: Status| matches!(s, Status::Done | Status::Missed | Status::Failed);
        let ids: Vec<&str> = found
            .iter()
            .filter(|(_, _, s)| doubtful(*s))
            .map(|(s, _, _)| s.entity_id.as_str())
            .collect();
        let since = found
            .iter()
            .filter(|(_, _, s)| doubtful(*s))
            .flat_map(|(s, c, _)| {
                [
                    s.last_triggered,
                    c.as_ref().ok().and_then(|c| c.timing.last(now, &zone)),
                ]
            })
            .flatten()
            .min();
        let Some(since) = since.filter(|_| !ids.is_empty()) else {
            return;
        };
        let events = ha.call(
            json!({"type": "logbook/get_events", "entity_ids": ids,
                "start_time": later::utc_text(since - 120)}),
            ASK,
        );
        for (s, c, status) in found.iter_mut().filter(|(_, _, s)| doubtful(*s)) {
            let Ok(c) = c else { continue };
            match &events {
                Ok(e) => {
                    *s = std::mem::take(s).with_logbook(e);
                    *status = later::status(&c.timing, s, now, &zone);
                }
                Err(e) => {
                    log::warn!(event = "brain_later"; "Home Assistant's logbook: {e}");
                    if *status == Status::Missed {
                        *status = Status::Unknown;
                    }
                }
            }
        }
    }

    /// Tidies up after a look: what is left of a command that was never made, the single ones
    /// that ran (and, after a week, the ones that did not) are deleted; the ones this device made
    /// that did not run are told, once. Only commands we can read: one changed by hand stays.
    fn settle(&self, ha: &Ha, b: &mut Board, making: Option<&Making>) {
        // Home Assistant is still starting: its automations are not all there yet.
        if !b.running || !b.admin {
            return;
        }
        // Nobody else is making one right now: what is half made will not be finished.
        let mine = making.is_none().then(|| self.try_making()).flatten();
        if making.is_some() || mine.is_some() {
            for id in self.half_made() {
                match self.delete(ha, &id) {
                    Ok(_) => {
                        log::info!(event = "brain_later"; "{id}: never confirmed, deleted");
                        self.mine(|m| m.remove(&id));
                        b.items.retain(|p| p.id != id);
                    }
                    Err(e) => {
                        log::warn!(event = "brain_later", why = e.why.code(); "{id}: never confirmed, not deleted: {}", e.text);
                    }
                }
            }
        }
        drop(mine);
        let now = b.now;
        b.items.retain(|p| {
            let old = p.last.is_some_and(|t| t + KEPT < now);
            if !p.over() || !(p.status == Status::Done || old) {
                return true;
            }
            match self.delete(ha, &p.id) {
                Ok(_) => {
                    log::info!(event = "brain_later", status = p.status.name(); "{}: over, deleted", p.id);
                    false
                }
                Err(e) => {
                    log::warn!(event = "brain_later"; "{}: not deleted: {}", p.id, e.text);
                    true
                }
            }
        });
        // The ones that went, whoever took them away.
        let gone: Vec<&String> = b
            .mine
            .iter()
            .filter(|id| !b.items.iter().any(|p| p.id == **id))
            .collect();
        self.mine(|m| {
            for id in gone {
                m.remove(id);
            }
        });
        for p in &b.items {
            let (Some(last), Some(c)) = (p.last, &p.command) else {
                continue;
            };
            if !matches!(p.status, Status::Missed | Status::Failed)
                || !self.mine(|m| {
                    m.get(&p.id)
                        .is_some_and(|v| v["told"].as_i64().unwrap_or(0) < last)
                })
            {
                continue;
            }
            self.broadcast(&[crate::events::later(Change::DidNotRun {
                id: &p.id,
                name: &p.name,
                failed: p.status == Status::Failed,
                when: last,
                repeat: c.timing.repeat(),
            })]);
            // A body that went away is known only by writing to it: told if somebody is left,
            // else again at the next look.
            if self.hub.get().is_some_and(|h| h.subscribers() > 0) {
                log::info!(event = "brain_later", status = p.status.name(); "{}: did not run", p.id);
                self.mine(|m| {
                    if let Some(v) = m.get_mut(&p.id) {
                        v["told"] = json!(last);
                    }
                });
            }
        }
    }

    /// The ids this device made (see [`MINE`]).
    pub(super) fn mine<T>(&self, f: impl FnOnce(&mut Map<String, Value>) -> T) -> T {
        let m = self.mem();
        let old = m
            .meta(MINE)
            .and_then(|s| serde_json::from_str::<Map<String, Value>>(&s).ok())
            .unwrap_or_default();
        let mut new = old.clone();
        let r = f(&mut new);
        if new != old
            && let Err(e) = m.set_meta(MINE, &Value::Object(new).to_string())
        {
            log::warn!(event = "brain_later"; "the commands for later made here were not saved: {e}");
        }
        r
    }

    /// The ids of the ones that were never seen loaded, or that are being made now.
    pub(super) fn half_made(&self) -> Vec<String> {
        self.mine(|m| {
            m.iter()
                .filter(|(_, v)| v["half"] == true)
                .map(|(id, _)| id.clone())
                .collect()
        })
    }

    /// The command of one group, under a new id.
    pub(super) fn command(&self, group: &[Action], timing: Timing, room: &str) -> Later {
        let lang = Lang::of(&self.language());
        let first = group.first();
        Later {
            id: later::new_id(self.now_ms(), any_number()),
            // As Home Assistant's own list shows it, among the user's automations.
            name: format!("{}: {}", self.name(), crate::house::title(group, lang)),
            entity_ids: group.iter().map(|a| a.entity.entity_id.clone()).collect(),
            service: first.map_or(String::new(), |a| a.service.clone()),
            data: first.map_or(json!({}), |a| a.data.clone()),
            timing,
            room: Some(room.to_string()),
        }
    }

    /// The name in our own list: without who made it.
    pub(super) fn shown_name(&self, name: &str) -> String {
        let own = format!("{}: ", self.name());
        sanitize(name.strip_prefix(own.as_str()).unwrap_or(name), 120)
    }

    /// Home Assistant's clock: the one that starts the automations. Never this device's in its
    /// place: if that is wrong, a command that is to come looks missed, and is deleted.
    fn their_clock(&self, ha: &Ha) -> Result<i64, Trouble> {
        ha.rest("GET", "/api/", None, ASK)
            .map_err(unreachable)?
            .date
            .ok_or_else(|| unreachable("Home Assistant did not say what time it is"))
    }

    /// The offset of Home Assistant's time zone at `at`. For a repeating command also half a year
    /// later: two zones may agree in winter only.
    pub(in crate::agent) fn their_zone(
        &self,
        ha: &Ha,
        at: i64,
        repeat: Repeat,
    ) -> Result<i64, Trouble> {
        let half_year = at + 182 * 86_400;
        let mut moments = vec![at];
        if repeat != Repeat::Once {
            moments.push(half_year);
        }
        let ask: Vec<String> = moments.iter().map(|t| later::zone_question(*t)).collect();
        let r = ha
            .rest(
                "POST",
                "/api/template",
                Some(&json!({"template": ask.join(" ")})),
                ASK,
            )
            .map_err(unreachable)?;
        if r.status != 200 {
            return Err(refused(&r));
        }
        let theirs: Option<Vec<i64>> = r.text.split_whitespace().map(later::zone_answer).collect();
        let theirs = theirs.filter(|v| v.len() == moments.len()).ok_or_else(|| {
            unreachable("nothing was set: Home Assistant did not say its time zone")
        })?;
        for (t, o) in moments.iter().zip(&theirs) {
            if zone(*t) != *o {
                log::warn!(event = "brain_later", ours = zone(*t), theirs = *o; "the time zones differ");
                return Err(trouble(
                    Why::TimeZone,
                    format!(
                        "nothing was set: this device's time zone ({}) is not Home Assistant's ({}), \
                         and it would be at the wrong hour. Tell the user to set the same \
                         time zone on both",
                        clock::offset_text(zone(*t)),
                        clock::offset_text(*o)
                    ),
                ));
            }
        }
        Ok(theirs[0])
    }

    /// Makes one automation and sees that Home Assistant loaded it, switched on. The last check
    /// before it: `group` is `c`'s devices as they are now, and nobody looks again later.
    pub(super) fn make(
        &self,
        ha: &Ha,
        c: &Later,
        group: &[Action],
        pass: Pass,
        now: i64,
        _making: &Making,
    ) -> Result<(), Trouble> {
        for a in group {
            if self.gate_of(&a.entity) == Gate::Never {
                log::warn!(event = "brain_gate", gate = "never"; "{} became never", a.entity.entity_id);
                return Err(never());
            }
            if pass != Pass::Pin && self.needs_pin(&a.entity) {
                log::warn!(event = "brain_gate", gate = "pin"; "{} on {} later needs the PIN", a.service, a.entity.entity_id);
                return Err(trouble(Why::Pin, PIN_NOTE));
            }
        }
        if matches!(c.timing, Timing::Once { at, .. } if at < now + later::MIN_LEAD) {
            return Err(trouble(
                Why::Past,
                "its time went by before the answer: nothing was set",
            ));
        }
        let config = later::to_automation(c).map_err(|e| trouble(Why::Refused, e))?;
        self.mine(|m| m.insert(c.id.clone(), json!({"half": true, "told": 0})));
        let made = self.load(ha, &c.id, &config);
        match &made {
            Ok(()) => {
                self.mine(|m| m.insert(c.id.clone(), json!({"half": false, "told": 0})));
            }
            // Gone for sure, or never there: else the next look deletes it.
            Err(_) if self.delete(ha, &c.id).is_ok() => {
                self.mine(|m| m.remove(&c.id));
            }
            Err(_) => self.look_before(self.now_ms() / 1000),
        }
        made?;
        log::info!(event = "brain_later", devices = c.entity_ids.len(), repeat = c.timing.repeat().name(); "{} set", c.id);
        let next = c.timing.next(now, &zone);
        if let Some(t) = next {
            self.look_before(t + self.now_ms() / 1000 - now + LOOK_AFTER);
        }
        self.broadcast(&[crate::events::later(Change::Set {
            id: &c.id,
            name: &self.shown_name(&c.name),
            when: next.unwrap_or(now),
            repeat: c.timing.repeat(),
            pin: pass == Pass::Pin,
        })]);
        Ok(())
    }

    pub(super) fn load(&self, ha: &Ha, id: &str, config: &Value) -> Result<(), Trouble> {
        let path = format!("{CONFIG}{id}");
        match ha.rest("POST", &path, Some(config), ASK) {
            Ok(r) if r.status == 200 => {}
            Ok(r) => return Err(refused(&r)),
            // The answer was lost, maybe not the request: read it back, never send it again.
            Err(e) => match ha.rest("GET", &path, None, ASK) {
                Ok(r) if r.status == 200 => {
                    log::info!(event = "brain_later"; "{id}: {e}; it is there all the same");
                }
                _ => {
                    return Err(unreachable(format!(
                        "nothing was set: Home Assistant did not answer ({e})"
                    )));
                }
            },
        }
        let until = Instant::now() + LOADED_WITHIN;
        let mut wait = Duration::from_millis(100);
        let mut last: Option<Seen> = None;
        let mut read = false;
        let mut switched_on = false;
        while Instant::now() < until {
            std::thread::sleep(wait);
            wait = (wait * 2).min(Duration::from_secs(1));
            let Ok(states) = ha.call(json!({"type": "get_states"}), ASK) else {
                continue;
            };
            read = true;
            last = later::find_ours(&states).into_iter().find(|s| s.id == id);
            match &last {
                Some(s) if s.armed() => return Ok(()),
                // Born switched off (an older Home Assistant gives it the state of a deleted
                // one with the same name): switched on, and looked at again.
                Some(s) if s.state == "off" && !switched_on => {
                    switched_on = true;
                    let on = ha.control(&s.entity_id, "turn_on", &json!({}), ASK);
                    log::info!(event = "brain_later", ok = on.is_ok(); "{id} was off: switched on");
                }
                _ => {}
            }
        }
        Err(match last {
            _ if !read => unreachable("nothing was set: Home Assistant stopped answering"),
            Some(s) => trouble(
                Why::Refused,
                format!(
                    "nothing was set: Home Assistant does not switch the automation on (it is {})",
                    sanitize(&s.state, 40)
                ),
            ),
            None => trouble(
                Why::NotLoaded,
                "nothing was set: this Home Assistant does not load the automations made from \
                 outside. Its configuration.yaml needs the line `automation: !include \
                 automations.yaml` (Home Assistant's own editor needs it too). Tell the user",
            ),
        })
    }

    /// Deletes one of our automations: false when it was not there.
    pub(super) fn delete(&self, ha: &Ha, id: &str) -> Result<bool, Trouble> {
        if !later::is_our_id(id) {
            return Err(trouble(Why::Refused, "not one of our automations"));
        }
        let path = format!("{CONFIG}{id}");
        match ha.rest("DELETE", &path, None, ASK) {
            Ok(r) if r.status == 200 => Ok(true),
            // 400 is what Home Assistant 2026.12 says of an id it does not have.
            Ok(r) if r.status == 404 => Ok(false),
            Ok(r) if r.status == 400 && r.message().contains("not found") => Ok(false),
            Ok(r) => Err(refused(&r)),
            Err(e) => match ha.rest("GET", &path, None, ASK) {
                Ok(r) if r.status == 404 => Ok(true),
                _ => Err(unreachable(format!(
                    "Home Assistant did not answer ({e}): it may still be there"
                ))),
            },
        }
    }
}
