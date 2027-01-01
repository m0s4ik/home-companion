// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! "Turn on the light" without waiting for the model, which takes two or three seconds to call
//! `home_control`. Only a sentence that is nothing else ([`Plain`]), only a target that is sure
//! for `home_control` too when the model gives it nothing but the user's words, and only what may
//! be done at once: a question, the PIN, a refusal, any doubt are the model's.
//!
//! The model still answers the same turn, and usually asks for the same command: `home_control`
//! waits for this one and finds it done ([`Brain::done_directly`]). Its answer is not worth waiting
//! for: the body is told that all is done, and goes home.

use super::*;
use crate::aim::Plain;

/// Home Assistant's agent has the brain's tools: it read them or called one, once at least.
pub(super) const TOOLS_READ: &str = "tools_read";

/// What a name may be of here.
const DOMAINS: [&str; 3] = ["light", "switch", "fan"];

impl Brain {
    /// The sentence of the turn `id` is carried out, if it is one for here. Waits for Home
    /// Assistant.
    pub fn do_directly(&self, id: u64) {
        // Another assistant answers: what the voice does in the house is decided there.
        if !self.own_agent() {
            return;
        }
        let _doing = lock(&self.directing);
        // The model was faster, or the turn is over.
        let Some(turn) = self
            .open_turn()
            .filter(|t| t.id == id && t.tools.is_empty() && t.direct.is_empty())
        else {
            return;
        };
        if turn.follows || turn.answers.is_some() {
            return;
        }
        let Some(plain) = Plain::of(&turn.text) else {
            return;
        };
        if self.mem().meta(TOOLS_READ).is_none() {
            log::info!(event = "brain_direct", done = 0; "left to the model: Home Assistant's agent has not used the tools yet");
            return;
        }
        let actions = match self.sure(&plain, turn.clone()) {
            Ok(actions) => actions,
            Err(why) => {
                log::info!(event = "brain_direct", done = 0; "left to the model: {why}");
                return;
            }
        };
        let Some(ha) = self.ha() else { return };
        let mut done = Vec::new();
        for a in &actions {
            match self.run_control(ha, &a.entity, &a.service, &a.data, Pass::Asked) {
                Ok(()) => done.push((a.entity.entity_id.clone(), a.service.clone())),
                Err(e) => {
                    log::warn!(event = "brain_direct"; "{}: {e}: left to the model", a.entity.entity_id)
                }
            }
        }
        log::info!(event = "brain_direct", done = done.len(), ms = self.now_ms() - turn.at_ms; "house command without the model");
        let whole = !done.is_empty() && done.len() == actions.len();
        {
            let mut turns = lock(&self.turns);
            let turns = &mut *turns;
            for t in [&mut turns.open, &mut turns.last].into_iter().flatten() {
                if t.seq == turn.seq {
                    t.direct = done.clone();
                }
            }
        }
        // Not when something failed: the model may say what.
        if whole {
            self.broadcast(&[crate::events::sentence_done(id)]);
        }
    }

    /// What was done without the model in the turn going on, once it is: (entity, service).
    pub(super) fn done_directly(&self) -> Vec<(String, String)> {
        let _doing = lock(&self.directing);
        self.open_turn().map_or(Vec::new(), |t| t.direct)
    }

    /// The actions, all to be done at once; or why the model should look at it.
    fn sure(&self, plain: &Plain, turn: Turn) -> Result<Vec<Action>, String> {
        // Off, the memory has no say here either.
        let facts = match self.memory_on() {
            true => self.mem().list_context().map_err(|e| e.to_string())?,
            false => Vec::new(),
        };
        if facts.iter().any(|f| plain.is_in(&f.text)) {
            return Err("a memory speaks of it".into());
        }
        let home = self.home(self.room_lock().is_some())?;
        let said = turn.said();
        let named = |e: &crate::ha::Entity| plain.is_name(&e.name) || plain.is_name(&e.full_name());
        // The same name on something else that can be turned on: which one, the model asks.
        let other = |e: &&crate::ha::Entity| {
            !DOMAINS.contains(&e.domain())
                && crate::house::canonical(e.domain(), plain.service).is_ok()
                && named(e)
        };
        if let Some(e) = home.entities.iter().find(other) {
            return Err(format!("{} is called so too", e.entity_id));
        }
        // Every word is accounted for: [`crate::aim`] leaves out the time and the value of a command,
        // which the model gives apart.
        let mut rooms = home.rooms.iter().flat_map(|r| &r.names);
        let lights = plain.here || rooms.any(|r| plain.is_light_of(r));
        let of = |domain: &&str| {
            let args =
                json!({"service": plain.service, "domain": domain, "place_words": plain.place});
            let actions = self.aimed_by(Some(said.clone()), &home, &args).ok()?;
            let one = matches!(actions.as_slice(), [a] if named(&a.entity));
            (one || (*domain == "light" && lights && !actions.is_empty())).then_some(actions)
        };
        let kinds = match plain.here {
            true => &DOMAINS[..1],
            false => &DOMAINS[..],
        };
        let mut found = kinds.iter().filter_map(of);
        let actions = match (found.next(), found.next()) {
            (Some(actions), None) => actions,
            (None, _) => return Err("no sure target".into()),
            _ => return Err("more than one target".into()),
        };
        let sorted = self.sort_out(actions);
        if !sorted.confirm.is_empty() || !sorted.never.is_empty() {
            return Err("not to be done at once".into());
        }
        Ok(sorted.allow)
    }
}
