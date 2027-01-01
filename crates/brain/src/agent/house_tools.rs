// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! `home_control` and `home_entities`: the devices of the house, what was said about them, what was done.

use super::*;
use crate::safety::SafetyCfg;

impl Brain {
    pub(super) fn exposed(&self, fresh: bool) -> Result<Vec<crate::ha::Entity>, String> {
        self.home(fresh).map(|h| h.entities)
    }

    /// What the user just said, when it was heard (not in the text chat).
    pub(super) fn heard_now(&self) -> Option<crate::aim::Said> {
        let now = |t: &Turn| !t.text.trim().is_empty() && self.now_ms() - t.at_ms < TURN_MS;
        self.open_turn().filter(now).map(Turn::said)
    }

    /// The actions of `home_control`'s arguments, checked with what the user said (aim.rs),
    /// before any gate.
    pub(super) fn aimed(
        &self,
        home: &crate::ha::Home,
        args: &Value,
    ) -> Result<Vec<Action>, String> {
        self.aimed_by(self.heard_now(), home, args)
    }

    /// [`Self::aimed`], for this sentence.
    pub(super) fn aimed_by(
        &self,
        said: Option<crate::aim::Said>,
        home: &crate::ha::Home,
        args: &Value,
    ) -> Result<Vec<Action>, String> {
        let own = self.satellite();
        let here = home.satellites.iter().find(|(id, _)| *id == own);
        let aim = crate::aim::Aim {
            exposed: &home.entities,
            rooms: &home.rooms,
            here: here.map_or("", |(_, area)| area),
            said,
        };
        crate::house::plan(&aim, args, &|e| self.gate_of(e) == Gate::Never)
    }

    /// The house as Home Assistant has it (up to a minute old, unless `fresh`), the rooms with
    /// brain.toml's nicknames too.
    pub(super) fn home(&self, fresh: bool) -> Result<crate::ha::Home, String> {
        let ha = self.ha().ok_or("Home Assistant is not configured")?;
        let mut cache = self.entities.lock().unwrap_or_else(|e| e.into_inner());
        if !fresh
            && let Some((at, v)) = cache.as_ref()
            && at.elapsed() < Duration::from_secs(60)
        {
            return Ok(v.clone());
        }
        let mut v = ha.home(Duration::from_secs(10))?;
        for r in &mut v.rooms {
            let nick = self.cfg.intercom.names.iter();
            let nick = nick.filter(|(room, _)| {
                r.names
                    .first()
                    .is_some_and(|n| crate::intercom::rank_same(room, n))
            });
            let more: Vec<String> = nick.flat_map(|(_, more)| more.clone()).collect();
            r.names.extend(more);
        }
        *cache = Some((Instant::now(), v.clone()));
        Ok(v)
    }

    /// The user is talking: the house is read now (over a second on a small device), so that the
    /// command finds it ready. Not again when it was read a moment ago.
    pub fn listening(&self) {
        let cache = self.entities.lock().unwrap_or_else(|e| e.into_inner());
        let just_read =
            matches!(cache.as_ref(), Some((at, _)) if at.elapsed() < Duration::from_secs(10));
        drop(cache);
        if !just_read && let Err(e) = self.home(true) {
            log::debug!("the house, before the command: {e}");
        }
    }

    /// What may be done with one entity: the user's choice for it, else the default gates. A
    /// group that holds something never controlled never is.
    pub fn gate_of(&self, e: &crate::ha::Entity) -> Gate {
        let choices = self
            .mem()
            .meta("gates")
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .unwrap_or(Value::Null);
        gate_with(&choices, &self.cfg.safety, e)
    }

    pub(super) fn home_entities(&self, area: &str, domain: &str) -> Result<Value, String> {
        let (area, domain) = (
            area.trim().to_lowercase(),
            domain.trim().trim_end_matches('.').to_lowercase(),
        );
        let all = self.exposed(false)?;
        if all.is_empty() {
            return Err("no devices are exposed to the voice assistant in Home Assistant".into());
        }
        let hits: Vec<&crate::ha::Entity> = all
            .iter()
            .filter(|e| domain.is_empty() || e.domain() == domain)
            .filter(|e| area.is_empty() || e.area.to_lowercase().contains(&area))
            .collect();
        if hits.is_empty() {
            return Err("nothing matches: try without the area or the domain".into());
        }
        // Many and no filter: an overview by area and domain first.
        if hits.len() > 60 && area.is_empty() && domain.is_empty() {
            let mut by: std::collections::BTreeMap<
                String,
                std::collections::BTreeMap<String, usize>,
            > = Default::default();
            for e in &hits {
                let a = if e.area.is_empty() {
                    "(no area)".to_string()
                } else {
                    e.area.clone()
                };
                *by.entry(a)
                    .or_default()
                    .entry(e.domain().to_string())
                    .or_default() += 1;
            }
            let lines: Vec<String> = by
                .iter()
                .map(|(a, d)| {
                    let d: Vec<String> = d.iter().map(|(k, n)| format!("{k} {n}")).collect();
                    format!("{a}: {}", d.join(", "))
                })
                .collect();
            return Ok(Value::from(external(
                &format!(
                    "{} devices. Call again with area and/or domain for the list. By area: {}",
                    hits.len(),
                    lines.join("; ")
                ),
                4000,
            )));
        }
        // One line each: id | name | area | state [attributes] | may
        let lines: Vec<String> = hits
            .iter()
            .take(120)
            .map(|e| {
                let attrs = e
                    .attributes
                    .as_object()
                    .filter(|m| !m.is_empty())
                    .map(|m| format!(" {}", Value::Object(m.clone())))
                    .unwrap_or_default();
                let class = if e.device_class.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", e.device_class)
                };
                let device = if e.device.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", e.device)
                };
                format!(
                    "{} | {}{device}{class} | {} | {}{attrs} | {}",
                    e.entity_id,
                    e.name,
                    e.area,
                    e.state,
                    self.may(e).name()
                )
            })
            .collect();
        let may = if self.room_lock().is_some() {
            "allow, confirm, pin = only with the PIN typed on the device's screen, never"
        } else {
            "allow, confirm, never"
        };
        Ok(Value::from(external(
            &format!(
                "entity_id | name [device] (class) | area | state | may ({may})\n{}",
                lines.join("\n")
            ),
            12000,
        )))
    }

    /// The one split of a command's actions by their gates ([`Brain::may`]).
    pub(super) fn sort_out(&self, actions: Vec<Action>) -> Sorted {
        let mut s = Sorted {
            allow: Vec::new(),
            confirm: Vec::new(),
            never: Vec::new(),
            needs: Needs::Yes,
        };
        for a in actions {
            match self.may(&a.entity) {
                May::Allow => s.allow.push(a),
                May::Confirm => s.confirm.push(a),
                May::Pin => {
                    s.needs = Needs::Pin;
                    s.confirm.push(a);
                }
                May::Never => s.never.push(a),
            }
        }
        s
    }

    /// `home_control`: plan → gate each action → the allowed ones at once (with Undo), the ones
    /// that need a yes in ONE question (or the state of the question they already have in this
    /// turn), the never ones named back. The result always has done, asked, refused, failed.
    /// One that needs the PIN ([`Brain::needs_pin`]) makes it a question with the PIN for all of
    /// them. What the brain did by itself in this turn (direct.rs) is done, and not done again; it
    /// was all the sentence asked for, so the same is not done to anything else.
    pub(super) fn home_control(&self, args: &Value) -> Result<Value, String> {
        let already = self.done_directly();
        // With the room lock on, what is in the room now: a list a minute old may have a device
        // moved since, or a group that was not up yet and did not say what is in it.
        let home = self.home(self.room_lock().is_some())?;
        let mut actions = self.aimed(&home, args)?;
        let aimed = actions.len();
        // "Turn on the light, prova" is one light for the brain, and for the model a room's too.
        actions.retain(|a| {
            already.is_empty()
                || already.iter().any(|(id, _)| *id == a.entity.entity_id)
                || !already
                    .iter()
                    .any(|(_, s)| *s == a.service || a.service == "toggle")
        });
        let more = aimed - actions.len();
        if more > 0 {
            log::info!(event = "brain_direct", left = more; "the model wanted more than was asked: left as it is");
        }
        let Sorted {
            allow,
            confirm,
            never,
            needs,
        } = self.sort_out(actions);
        let refused: Vec<String> = never.iter().map(|a| a.entity.full_name()).collect();
        let mut r = json!({"done": [], "asked": null, "refused": refused, "failed": []});
        if !refused.is_empty() {
            log::info!(event = "brain_gate", gate = "never", devices = refused.len(); "house command refused");
            r["note"] = json!(NEVER_NOTE);
        }
        if !confirm.is_empty()
            && let Some(known) = self.known_question(&confirm, needs, &Then::Do)
        {
            for (k, v) in known.as_object().into_iter().flatten() {
                r[k] = v.clone();
            }
            return Ok(r);
        }
        let ha = self.ha().ok_or("Home Assistant is not configured")?;
        let (mut done, mut failed) = (Vec::new(), Vec::new());
        for a in &allow {
            // A toggle would undo it; a brightness is something more to do.
            let same = |(id, service): &(String, String)| {
                *id == a.entity.entity_id
                    && (*service == a.service || a.service == "toggle")
                    && a.data.as_object().is_none_or(|d| d.is_empty())
            };
            if already.iter().any(same) {
                done.push(a.entity.full_name());
                continue;
            }
            match self.run_control(ha, &a.entity, &a.service, &a.data, Pass::Asked) {
                Ok(()) => done.push(a.entity.full_name()),
                Err(e) => failed.push(format!("{}: {e}", a.entity.full_name())),
            }
        }
        log::info!(event = "brain_house", done = done.len(), failed = failed.len(), asked = confirm.len(), refused = never.len(); "house command");
        if more > 0 && done.is_empty() {
            let id = |e: &&crate::ha::Entity| already.iter().any(|(i, _)| *i == e.entity_id);
            done.extend(home.entities.iter().filter(id).map(|e| e.full_name()));
        }
        r["done"] = json!(done);
        r["failed"] = json!(failed);
        if !confirm.is_empty() {
            note_asked(&mut r, self.ask(confirm, needs), needs);
        }
        Ok(r)
    }
}

/// [`Agent::gate_of`] from the user's `choices` (entity id → "allow", "confirm", "never").
pub(super) fn gate_with(choices: &Value, cfg: &SafetyCfg, e: &crate::ha::Entity) -> Gate {
    let gate = |id: &str, class: &str, name: &str| {
        let chosen = choices.get(id).and_then(Value::as_str).and_then(gate_from);
        chosen.unwrap_or_else(|| cfg.entity_gate(id, class, name))
    };
    let held = |(id, class, name): &(String, String, String)| gate(id, class, name) == Gate::Never;
    if e.holds.iter().any(held) {
        return Gate::Never;
    }
    gate(&e.entity_id, &e.device_class, &e.full_name())
}
