// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The other tools that go through Home Assistant or the body: lists, calendars, views, the radio, the photos.

use super::*;

impl Brain {
    /// The states of Home Assistant's entities of one domain: (entity id, friendly name).
    fn states_of(&self, domain: &str) -> Result<Vec<(String, String)>, String> {
        let ha = self.ha().ok_or("Home Assistant is not configured")?;
        let v = ha.call(json!({"type": "get_states"}), Duration::from_secs(10))?;
        let prefix = format!("{domain}.");
        Ok(v.as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| {
                let id = s.get("entity_id")?.as_str()?;
                id.starts_with(&prefix).then(|| {
                    let name = s
                        .pointer("/attributes/friendly_name")
                        .and_then(Value::as_str)
                        .filter(|n| !n.trim().is_empty())
                        .unwrap_or(id);
                    (id.to_string(), name.trim().to_string())
                })
            })
            .collect())
    }

    /// The `todo.*` list a list tool works on: the `list` argument (name or entity id) among
    /// the lists chosen on the screen, else the shopping list.
    pub(super) fn pick_list(&self, wanted: &str) -> Result<(String, String), String> {
        let shopping = self.cfg.lists.shopping.as_str();
        let chosen = self
            .chosen_lists
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        // The names are needed only to match a name or to find the default among several.
        let known = if wanted.trim().is_empty() && !shopping.is_empty() {
            Vec::new()
        } else {
            self.states_of("todo")?
        };
        crate::lists::pick(&known, &chosen, shopping, wanted)
    }

    /// The calendars to read: the chosen ones, or every `calendar.*` of Home Assistant.
    pub(super) fn calendar_entities(&self) -> Vec<String> {
        let chosen = self
            .chosen_calendars
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if !chosen.is_empty() {
            return chosen;
        }
        self.states_of("calendar")
            .map(|v| v.into_iter().map(|(id, _)| id).collect())
            .unwrap_or_default()
    }

    /// The `upcoming` event now: the events of the next 36 hours.
    fn fetch_upcoming(&self, at: i64) -> Option<Value> {
        let ha = self.ha().filter(|h| h.has_token())?;
        let cals = if self.cfg.briefing.calendars.is_empty() {
            self.calendar_entities()
        } else {
            self.cfg.briefing.calendars.clone()
        };
        if cals.is_empty() {
            return Some(crate::calendar::to_event(&[]));
        }
        let cmd = json!({"type": "call_service", "domain": "calendar", "service": "get_events",
            "service_data": {"duration": {"hours": crate::calendar::HORIZON_HOURS}},
            "return_response": true, "target": {"entity_id": cals}});
        match ha.call(cmd, Duration::from_secs(15)) {
            Ok(v) => Some(crate::calendar::to_event(&crate::calendar::upcoming_from(
                &v, at,
            ))),
            Err(e) => {
                log::warn!(event = "brain_calendar"; "calendars: {e}");
                None
            }
        }
    }

    /// Reads the calendars when the last read is 10 minutes old (or the choice changed) and
    /// returns the `upcoming` event when it differs from the one sent last. Called every few
    /// seconds from main.
    pub fn refresh_upcoming(&self, at: i64) -> Option<Value> {
        {
            let st = self.upcoming.lock().unwrap_or_else(|e| e.into_inner());
            if st.checked != 0 && at - st.checked < 600 {
                return None;
            }
        }
        let ev = self.fetch_upcoming(at)?;
        let mut st = self.upcoming.lock().unwrap_or_else(|e| e.into_inner());
        st.checked = at;
        if st.last.as_ref() == Some(&ev) {
            None
        } else {
            st.last = Some(ev.clone());
            Some(ev)
        }
    }

    /// The `radio` tool: the body is asked (a `radio` event to its radio's subscription) and its
    /// `radio.result` becomes the fact the agent says (radio.rs). Playing only when the user
    /// asked for it: a model must not start music nobody wanted.
    pub(super) fn radio(&self, args: &Value) -> Result<Value, String> {
        use crate::radio::{ASK_PLAY, Action};
        let action = Action::parse(args)?;
        if matches!(action, Action::Play(_)) && !self.asked(ASK_PLAY) {
            return Err("the user did not ask for the radio: nothing plays".into());
        }
        let hub = self
            .hub
            .get()
            .filter(|h| h.subscribers_of("radio") > 0)
            .ok_or("the device's radio is not available (turned off on the device, or the device is not connected)")?;
        let id = self.next_id();
        let name = match &action {
            Action::Play(n) => n.as_deref(),
            _ => None,
        };
        self.radio_wait.expect(id);
        hub.broadcast(&[crate::events::radio(id, action.name(), name)]);
        log::info!(event = "brain_radio", action = action.name(), named = name.is_some(); "radio: {} to the device", action.name());
        match self.radio_wait.wait(id, action.wait()) {
            Some(r) => crate::radio::fact(&action, &r),
            None => Err("the device did not answer in time: nothing was changed".into()),
        }
    }

    /// The `sounds` tool: the body is asked (a `sounds` event to its sounds' subscription) and
    /// its `sounds.result` becomes the fact the agent says (sounds.rs). A sound on, a level or
    /// the sleep timer only when the user's sentence asked for it (`sounds::asked_for`).
    pub(super) fn sounds(&self, args: &Value) -> Result<Value, String> {
        use crate::sounds::{Action, WAIT, asked_for};
        let action = Action::parse(args)?;
        if !self.asked_by(|t| asked_for(&action, t)) {
            return Err("the user did not ask for that: the sounds were not changed".into());
        }
        let hub = self
            .hub
            .get()
            .filter(|h| h.subscribers_of("sounds") > 0)
            .ok_or("the device's background sounds are not available (turned off on the device, or the device is not connected)")?;
        let id = self.next_id();
        self.sounds_wait.expect(id);
        hub.broadcast(&[action.event(id)]);
        log::info!(event = "brain_sounds", action = action.name(); "sounds: {} to the device", action.name());
        match self.sounds_wait.wait(id, WAIT) {
            Some(r) => crate::sounds::fact(&action, &r),
            None => Err("the device did not answer in time: nothing was changed".into()),
        }
    }

    /// The `timer_change` and `alarms` tools: the body is asked, and its `alarms.result` becomes the fact the
    /// agent says (alarms.rs).
    pub(super) fn alarms(&self, action: crate::alarms::Action) -> Result<Value, String> {
        if action.quiets() && !self.asked_going_on(crate::alarms::ASK_ALARM) {
            return Err("the user did not speak of an alarm: none was changed".into());
        }
        let id = self.next_id();
        let event = action.event(id);
        let name = event["event"].as_str().unwrap_or("");
        let hub = (self.hub.get())
            .filter(|h| h.subscribers_of(name) > 0)
            .ok_or("the device is not connected: nothing was changed")?;
        self.alarms_wait.expect(id);
        log::info!(event = "brain_alarms", tool = name; "{name}: to the device");
        hub.broadcast(std::slice::from_ref(&event));
        match self.alarms_wait.wait(id, crate::alarms::WAIT) {
            Some(r) => crate::alarms::fact(&r),
            None => Err("the device did not answer in time: it may not have been done".into()),
        }
    }

    /// The body's `alarms.result` for the event `id`: true when the tool still waits.
    pub fn alarms_result(&self, id: i64, result: Value) -> bool {
        self.alarms_wait.deliver(id, result)
    }

    /// The body's `sounds.result` for the `sounds` event `id`: true when the tool still waits.
    pub fn sounds_result(&self, id: i64, result: Value) -> bool {
        self.sounds_wait.deliver(id, result)
    }

    /// The body's `radio.result` for the `radio` event `id`: true when the tool still waits.
    pub fn radio_result(&self, id: i64, result: Value) -> bool {
        self.radio_wait.deliver(id, result)
    }

    /// The `take_photo` tool: the body opens its camera page with the countdown.
    pub(super) fn take_photo(&self) -> Result<Value, String> {
        match self.hub.get() {
            Some(h) if h.subscribers() > 0 => {
                h.broadcast(&[crate::events::take_photo()]);
                log::info!(event = "brain_take_photo"; "photo asked on the device");
                Ok(json!({
                    "camera": "open on the screen",
                    "photo": "not taken yet: a 3-second countdown starts when the conversation ends, and the user can cancel it",
                    "say": "only that the camera is open"
                }))
            }
            _ => Err("the device's screen is not connected: no photo".into()),
        }
    }

    /// The `show_view` tool: Home Assistant's view opens on a dashboard path or a camera.
    pub(super) fn show_view(&self, args: &Value) -> Result<Value, String> {
        let get = |k: &str| {
            args.get(k)
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string()
        };
        let (path, mut camera) = (get("path"), get("camera"));
        match (path.is_empty(), camera.is_empty()) {
            (false, true) => {
                let ok = path.starts_with('/')
                    && !path.starts_with("//")
                    && path.len() <= 200
                    && !path.contains("..")
                    && path.chars().all(|c| c.is_ascii_graphic() && c != '\\');
                if !ok {
                    return Err(
                        "path: a dashboard path starting with /, like /lovelace/energy".into(),
                    );
                }
                // Only what exists: a made-up path opens Home Assistant's home instead, and the
                // model says "done" (13/11: "mostrami la gamma ingresso" became
                // /lovelace/gamma-ingresso for the camera "Cam Ingresso").
                if let Some(ha) = self.ha()
                    && !dashboard_exists(ha, &path)
                {
                    return Err(format!(
                        "{path} is not a dashboard or view of this Home Assistant. {}",
                        self.what_can_be_shown()
                    ));
                }
            }
            (true, false) => {
                if !camera.starts_with("camera.") {
                    return Err(format!(
                        "camera: a camera.* entity. {}",
                        self.what_can_be_shown()
                    ));
                }
                let exposed = self.exposed(false)?;
                let cams: Vec<crate::ha::Entity> = exposed
                    .into_iter()
                    .filter(|e| e.domain() == "camera")
                    .collect();
                match resolve_entity(&cams, &camera) {
                    Ok(e) => camera = e.entity_id.clone(),
                    Err(_) => {
                        return Err(format!(
                            "{camera} is not a camera exposed to the voice assistant. {}",
                            self.what_can_be_shown()
                        ));
                    }
                }
            }
            _ => return Err("give either path or camera".into()),
        }
        match self.hub.get() {
            Some(h) if h.subscribers() > 0 => {
                let ev = if camera.is_empty() {
                    crate::events::show_view(crate::events::View::Path(&path))
                } else {
                    crate::events::show_view(crate::events::View::Camera(&camera))
                };
                h.broadcast(&[ev]);
                log::info!(event = "brain_show_view"; "view shown on the device");
                Ok(json!({"shown": if camera.is_empty() { path } else { camera }}))
            }
            _ => Err("the device's screen is not connected: nothing can be shown".into()),
        }
    }

    /// What `show_view` can open, for a model that asked for something else: the exposed
    /// cameras by name and the dashboards.
    fn what_can_be_shown(&self) -> String {
        let cams: Vec<String> = self
            .exposed(false)
            .unwrap_or_default()
            .iter()
            .filter(|e| e.domain() == "camera")
            .map(|e| format!("{} ({})", e.entity_id, e.full_name()))
            .collect();
        let boards: Vec<String> = self
            .ha()
            .map(|ha| {
                dashboards(ha)
                    .into_iter()
                    .map(|d| format!("/{d}"))
                    .collect()
            })
            .unwrap_or_default();
        format!(
            "Cameras: {}. Dashboards: {}. Call show_view again with one of these if it is what the \
             user meant (the transcript may have a word wrong), else say it is not there",
            if cams.is_empty() {
                "none exposed".to_string()
            } else {
                cams.join(", ")
            },
            boards.join(", ")
        )
    }
}

/// The dashboards' first path segments: the built-in pages and the user's dashboards.
fn dashboards(ha: &crate::ha::Ha) -> Vec<String> {
    let mut v: Vec<String> = BUILT_IN_PAGES.iter().map(|s| s.to_string()).collect();
    if let Ok(list) = ha.call(
        json!({"type": "lovelace/dashboards/list"}),
        Duration::from_secs(5),
    ) {
        for d in list.as_array().into_iter().flatten() {
            if let Some(u) = d["url_path"].as_str() {
                v.push(u.to_string());
            }
        }
    }
    v
}

/// A dashboard path that exists: its dashboard, and its view when one is named (by path or
/// number). A dashboard whose views cannot be read (generated by Home Assistant) takes any.
fn dashboard_exists(ha: &crate::ha::Ha, path: &str) -> bool {
    let mut parts = path
        .trim_start_matches('/')
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .split('/')
        .filter(|p| !p.is_empty());
    let Some(board) = parts.next() else {
        return false;
    };
    if !dashboards(ha).iter().any(|d| d == board) {
        return false;
    }
    let Some(view) = parts.next() else {
        return true;
    };
    if !matches!(board, "lovelace") && BUILT_IN_PAGES.contains(&board) {
        return true;
    }
    let url_path = if board == "lovelace" {
        Value::Null
    } else {
        json!(board)
    };
    match ha.call(
        json!({"type": "lovelace/config", "url_path": url_path}),
        Duration::from_secs(5),
    ) {
        Ok(cfg) => match cfg["views"].as_array() {
            Some(views) => views
                .iter()
                .enumerate()
                .any(|(i, v)| v["path"].as_str() == Some(view) || i.to_string() == view),
            None => true,
        },
        Err(_) => true,
    }
}
