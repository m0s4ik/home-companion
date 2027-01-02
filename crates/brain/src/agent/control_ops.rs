// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What the body asks over the control socket: the memories, the notes, the jobs, the token.

use super::*;

impl Brain {
    /// `status`: what the "Ricordi" page shows on its first line.
    /// `ha.token`: the body's access token for Home Assistant.
    /// `ha.token`: the body's access token, and (optionally) Home Assistant's address and the
    /// device's satellite, as the body's setup found them. brain.toml's own values win.
    pub fn set_ha_token(
        &self,
        token: String,
        expires_at: u64,
        url: Option<&str>,
        satellite: Option<&str>,
    ) -> Result<(), String> {
        if let Some(u) = url {
            self.ha.set_url(u);
        }
        let mut moved = false;
        if let Some(s) = satellite
            && self.cfg.jobs.satellite_entity.is_empty()
            && s.starts_with("assist_satellite.")
        {
            let mut own = self.satellite.lock().unwrap_or_else(|e| e.into_inner());
            moved = *own != s;
            *own = s.to_string();
        }
        if !self.ha.configured() {
            return Err("no Home Assistant address (brain.toml or the body)".into());
        }
        self.ha.set_token(token, expires_at);
        if moved && let Some(h) = self.hub.get() {
            // The other rooms are all but this one.
            h.broadcast(&[crate::events::intercom_rooms()]);
        }
        Ok(())
    }

    /// The body's list of Home Assistant's addresses (each token handover).
    pub fn set_learned_allow(&self, addrs: &[String]) {
        let v: Vec<std::net::IpAddr> = addrs.iter().filter_map(|a| a.parse().ok()).collect();
        let mut l = self.learned_allow.lock().unwrap_or_else(|e| e.into_inner());
        if *l != v {
            log::info!("Home Assistant's addresses from the body: {v:?}");
            *l = v;
        }
    }

    pub fn learned_allow(&self) -> Vec<std::net::IpAddr> {
        self.learned_allow
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn status(&self) -> Value {
        let m = self.mem();
        let tidy: Option<TidyResult> = m
            .meta("tidy_last")
            .and_then(|s| serde_json::from_str(&s).ok());
        json!({
            // "key": the brain can think (Home Assistant's AI is reachable): the Ricordi page.
            "key": self.ai.available(),
            "provider": "home_assistant",
            "model": if self.ai.entity().is_empty() { "ai_task" } else { self.ai.entity() },
            "facts": m.count_facts(),
            // The switch on the screen, as the brain has it.
            "memory": self.memory_on(),
            "jobs": jobs::count_pending(m.db()),
            "tidy": tidy,
            "ha_token": self.ha.has_token(),
            "tools_listed_at": self.tools_listed_at.load(std::sync::atomic::Ordering::Relaxed),
            // Another hash after an update: the body has Home Assistant read the tools again.
            "tools_hash": self.tools_hash(),
            // What Home Assistant knows the MCP server by.
            "mcp_name": self.device_name(),
        })
    }

    /// `memory.list`: the active facts in the context's order (the first `shown` are the ones
    /// the agent reads), then the candidates. `profile`/`notes` stay, empty, for a body older
    /// than 0.3.
    pub fn memory_list(&self) -> Value {
        let m = self.mem();
        let (_, shown, _) = m
            .context(self.cfg.memory.context_chars())
            .unwrap_or_default();
        let mut facts = m.list_context().unwrap_or_default();
        facts.extend(m.list_candidates(200).unwrap_or_default());
        json!({"profile": "", "notes": "", "facts": facts, "shown": shown})
    }

    /// `memory.context`: what the agent always knows, as the body publishes it in Home
    /// Assistant. While the memory is off only that it is, which is nobody's fact.
    pub fn memory_context(&self) -> Value {
        let m = self.mem();
        if !self.memory_on() {
            let text = super::recall::MEMORY_OFF_CONTEXT;
            return json!({"text": text, "shown": 0, "active": 0, "rev": m.facts_rev()});
        }
        let (text, shown, active) = m
            .context(self.cfg.memory.context_chars())
            .unwrap_or_default();
        json!({"text": text, "shown": shown, "active": active, "rev": m.facts_rev()})
    }

    /// "Right" on the screen: the fact becomes the user's own.
    pub fn memory_confirm(&self, id: i64) -> Result<usize, String> {
        let n = self.mem().confirm_fact(id).map_err(|e| e.to_string())?;
        log::info!(event = "brain_memory"; "fact {id} confirmed on the screen");
        Ok(n)
    }

    /// Deleted (or "Wrong") on the screen: rejected, so it is not learned again.
    pub fn delete_fact(&self, id: i64) -> Result<usize, String> {
        let n = self.mem().reject_fact(id).map_err(|e| e.to_string())?;
        log::info!(event = "brain_memory"; "fact {id} rejected on the screen");
        Ok(n)
    }

    pub fn forget_everything(&self) -> Result<(), String> {
        log::warn!(event = "brain_forget"; "forget everything, from the screen");
        self.mem().forget_all().map_err(|e| e.to_string())
    }

    pub fn jobs_list(&self) -> Value {
        json!(jobs::pending(self.mem().db()).unwrap_or_default())
    }

    pub fn cancel_job(&self, id: i64) -> Result<usize, String> {
        jobs::cancel(self.mem().db(), id).map_err(|e| e.to_string())
    }

    pub fn ack_job(&self, id: i64) -> Result<usize, String> {
        jobs::ack(self.mem().db(), id).map_err(|e| e.to_string())
    }

    pub fn snooze_job(&self, id: i64, minutes: i64) -> Result<Option<i64>, String> {
        jobs::snooze(self.mem().db(), id, minutes, now()).map_err(|e| e.to_string())
    }

    /// The board's notes, oldest first.
    pub fn notes_list(&self) -> Vec<crate::notes::Note> {
        crate::notes::list(self.mem().db()).unwrap_or_default()
    }

    /// The board changed: the body hears the whole list.
    fn notes_changed(&self) {
        if let Some(h) = self.hub.get() {
            h.broadcast(&[crate::events::notes(&self.notes_list())]);
        }
    }

    pub fn note_add(&self, text: &str) -> Result<crate::notes::Note, crate::notes::NoteError> {
        let n = crate::notes::add(self.mem().db(), text, now())?;
        log::info!(event = "brain_notes", id = n.id; "note {} written", n.id);
        self.notes_changed();
        Ok(n)
    }

    pub fn note_edit(&self, id: i64, text: &str) -> Result<(), crate::notes::NoteError> {
        crate::notes::edit(self.mem().db(), id, text)?;
        log::info!(event = "brain_notes", id = id; "note {id} changed");
        self.notes_changed();
        Ok(())
    }

    pub fn note_delete(&self, id: i64) -> Result<(), crate::notes::NoteError> {
        crate::notes::delete(self.mem().db(), id)?;
        log::info!(event = "brain_notes", id = id; "note {id} removed");
        self.notes_changed();
        Ok(())
    }
}
