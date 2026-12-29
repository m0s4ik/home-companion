// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Lists, views, announcements, calendars, the radio, the photos, the intercom.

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

    /// The house's voice satellites and their rooms.
    pub(super) fn satellites(&self) -> Result<crate::intercom::Satellites, String> {
        self.ha()
            .ok_or("Home Assistant is not configured")?
            .satellites(&self.satellite(), Duration::from_secs(10))
    }

    /// The other rooms with a voice satellite (`intercom.rooms`).
    pub fn intercom_rooms(&self) -> Result<Value, String> {
        self.satellites()?.list()
    }

    /// The `announce` tool: a message said by the other rooms' voice satellites.
    pub(super) fn announce_tool(&self, args: &Value) -> Result<Value, String> {
        let message = sanitize(
            args.get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim(),
            200,
        );
        if message.is_empty() {
            return Err("message: what to say".into());
        }
        let ha = self.ha().ok_or("Home Assistant is not configured")?;
        // `satellites`: entities, as an agent that read the older tool still says.
        let rooms: Vec<String> = ["rooms", "satellites"]
            .iter()
            .filter_map(|k| args.get(*k).and_then(Value::as_array))
            .flatten()
            .filter_map(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let satellites = self.satellites()?;
        // One room is a call or the user's own voice, and models reach for this tool all the
        // same ("chiama il salone" → "a call for the living room", to everyone): the room they
        // named, or the one the user just said, sends them to the intercom.
        let as_asked = args.get("as_asked").and_then(Value::as_bool) == Some(true);
        if !as_asked && self.has_intercom() {
            let said = lock(&self.turns).open.as_ref().map(|t| t.text.clone());
            let one = match (&rooms[..], said) {
                ([one], _) => Some(one.clone()),
                ([], Some(said)) => match &satellites.named_in(&said, &self.cfg.intercom.names)[..]
                {
                    [one] => Some(one.to_string()),
                    _ => None,
                },
                _ => None,
            };
            if let Some(room) = one {
                return Err(format!(
                    "not announced yet. The user named one room ({room:?}): use the intercom tool, \
                     now, with action call if they asked to call it, action message if they said \
                     what to tell it. Only if they want the whole house, or YOU to speak there, \
                     announce again with as_asked true"
                ));
            }
        }
        let to = satellites.targets(&rooms, &self.cfg.intercom.names)?;
        let entities: Vec<&str> = to.iter().map(|s| s.entity.as_str()).collect();
        let cmd = json!({"type": "call_service", "domain": "assist_satellite", "service": "announce",
            "service_data": {"message": message}, "target": {"entity_id": entities}});
        ha.call(cmd, Duration::from_secs(25))?;
        log::info!(event = "brain_announce", satellites = to.len(); "announced on {}", entities.join(", "));
        let names: Vec<String> = to.iter().map(|s| sanitize(s.room(), 60)).collect();
        Ok(json!({"announced_on": to.len(), "rooms": names}))
    }

    /// The body listens to the intercom's requests.
    fn has_intercom(&self) -> bool {
        self.hub
            .get()
            .is_some_and(|h| h.subscribers_of("intercom") > 0)
    }

    /// The `intercom` tool: the room is found here, the body does the rest (its microphone, its
    /// speaker, the user's voice) and says how it stands with `intercom.result`.
    pub(super) fn intercom(&self, args: &Value) -> Result<Value, String> {
        use crate::intercom::{Action, WAIT, fact};
        let action = Action::parse(args)?;
        let hub = self
            .hub
            .get()
            .filter(|_| self.has_intercom())
            .ok_or("the intercom is not available: the device is not connected")?;
        let to = if action.needs_room() {
            let room = args.get("room").and_then(Value::as_str).unwrap_or("");
            if room.trim().is_empty() {
                return Err("room: which room? Ask the user".into());
            }
            self.satellites()?
                .targets(&[room.to_string()], &self.cfg.intercom.names)?
        } else {
            Vec::new()
        };
        if action == Action::Call && to.len() > 1 {
            return Err(
                "a call goes to one room: ask which (announce speaks to the whole house)".into(),
            );
        }
        let name = {
            let mut rooms: Vec<&str> = to.iter().map(|s| s.room()).collect();
            rooms.dedup();
            sanitize(&rooms.join(", "), 80)
        };
        let id = self.next_id();
        self.intercom_wait.expect(id);
        let entities: Vec<String> = to.iter().map(|s| s.entity.clone()).collect();
        hub.broadcast(&[crate::events::intercom(id, action.name(), &entities, &name)]);
        log::info!(event = "brain_intercom", action = action.name(), rooms = to.len(); "intercom: {} to the device", action.name());
        match self.intercom_wait.wait(id, WAIT) {
            Some(r) => fact(action, &name, &r),
            None => Err("the device did not answer in time: nothing was sent".into()),
        }
    }

    /// The body's `intercom.result` for the `intercom` event `id`: true when the tool still waits.
    pub fn intercom_result(&self, id: i64, result: Value) -> bool {
        self.intercom_wait.deliver(id, result)
    }

    /// A recorded voice Home Assistant fetches (mcp.rs).
    pub fn clip(&self, path: &str) -> Option<Arc<Vec<u8>>> {
        self.clips.get(path)
    }

    /// The event of one signal from this device: who it is, for whom.
    fn intercom_event(&self, req: &Value) -> Result<Value, String> {
        let kind = req.get("kind").and_then(Value::as_str).unwrap_or("");
        if !crate::intercom::KINDS.contains(&kind) {
            return Err(format!(
                "kind {kind:?}: one of {:?}",
                crate::intercom::KINDS
            ));
        }
        let to: Vec<&str> = req
            .get("to")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|e| e.starts_with("assist_satellite."))
            .collect();
        if to.is_empty() {
            return Err("to: assist_satellite.* entities".into());
        }
        let own = self.satellite();
        if own.is_empty() {
            return Err("this device's own satellite is not known yet".into());
        }
        let text = |k: &str, max: usize| {
            sanitize(req.get(k).and_then(Value::as_str).unwrap_or("").trim(), max)
        };
        Ok(
            json!({"type": "fire_event", "event_type": crate::intercom::EVENT, "event_data": {
            "kind": kind, "from": own, "from_name": self.own_room(), "to": to,
            "call": text("call", 40), "why": text("why", 20)}}),
        )
    }

    /// The room this device is in, as the other one shows it; asked of Home Assistant once
    /// every ten minutes (it may be moved).
    pub(super) fn own_room(&self) -> String {
        let own = self.satellite();
        {
            let c = lock(&self.own_room);
            if let Some((entity, room, at)) = c.as_ref()
                && *entity == own
                && at.elapsed() < Duration::from_secs(600)
            {
                return room.clone();
            }
        }
        let room = self
            .satellites()
            .ok()
            .and_then(|s| s.own().map(|s| sanitize(s.room(), 60)));
        match room {
            Some(r) => {
                *lock(&self.own_room) = Some((own, r.clone(), std::time::Instant::now()));
                r
            }
            None => self.device_name(),
        }
    }

    /// A signal to another companion (`intercom.signal`): an event on Home Assistant's bus.
    pub fn intercom_signal(&self, req: &Value) -> Result<(), String> {
        let ev = self.intercom_event(req)?;
        self.ha()
            .ok_or("Home Assistant is not configured")?
            .call(ev, Duration::from_secs(8))
            .map(|_| ())
    }

    /// The body's recording (16 kHz mono 16-bit samples) played on the satellites of `to`
    /// (`intercom.send`): the signal first, so the other screen knows whose voice it is, then the
    /// announcement. Back once it was played there.
    pub fn intercom_send(&self, req: &Value, pcm: &[u8]) -> Result<(), String> {
        let mut ev = self.intercom_event(req)?;
        // Two voices that wait for another one there may come in any order: this tells them apart.
        ev["event_data"]["length_ms"] = json!(pcm.len() / 32);
        let to = ev["event_data"]["to"].clone();
        let ha = self.ha().ok_or("Home Assistant is not configured")?;
        let (host, port, _) = crate::ha::endpoint(&ha.url())?;
        let me = crate::intercom::local_address(&host, port)?;
        let my_port = self
            .cfg
            .listen
            .rsplit_once(':')
            .and_then(|(_, p)| p.parse::<u16>().ok())
            .ok_or("listen: no port")?;
        let address = std::net::SocketAddr::new(me, my_port);
        let seconds = pcm.len() as f64 / 32_000.0;
        let t = std::time::Instant::now();
        let turn = req.get("kind").and_then(Value::as_str) == Some("talk");
        let tries = if turn {
            crate::intercom::TURN_TRIES
        } else {
            crate::intercom::MESSAGE_TRIES
        };
        let mut to: Vec<Value> = to.as_array().cloned().unwrap_or_default();
        let mut signal = Some(ev);
        let mut failed = None;
        loop {
            let path = self.clips.put(pcm)?;
            // One call a satellite: each says how it went there, and only the busy ones are
            // asked again.
            let announce = to.iter().map(|e| {
                json!({"type": "call_service", "domain": "assist_satellite", "service": "announce",
                    "service_data": {"media_id": format!("http://{address}{path}"), "preannounce": false},
                    "target": {"entity_id": [e]}})
            });
            let first = signal.take();
            let signalled = first.is_some();
            let cmds = first.into_iter().chain(announce).collect();
            let r = ha.call_many(cmds, Duration::from_secs_f64(seconds + 20.0));
            self.clips.drop_path(&path);
            let mut r = r?.into_iter();
            // A user who may not send events: the voice plays all the same, without its name.
            if signalled && let Some(Err(e)) = r.next() {
                log::warn!(event = "brain_intercom"; "the signal was refused: {e}");
            }
            let mut busy = Vec::new();
            for (e, r) in to.into_iter().zip(r) {
                match r {
                    Err(why) if crate::intercom::announcing(&why) => busy.push(e),
                    Err(why) => failed = Some(why),
                    Ok(_) => {}
                }
            }
            if busy.is_empty() {
                break;
            }
            if t.elapsed() >= tries {
                return Err("Home Assistant was announcing something else there all along".into());
            }
            log::info!(event = "brain_intercom", busy = busy.len(); "another announcement plays there: again in a moment");
            to = busy;
            std::thread::sleep(crate::intercom::TRY_EVERY);
        }
        if let Some(e) = failed {
            return Err(e);
        }
        log::info!(event = "brain_intercom", seconds = seconds, took_s = t.elapsed().as_secs_f64(); "voice of {seconds:.1} s played in {:.1} s", t.elapsed().as_secs_f64());
        Ok(())
    }
}

/// Words of a request to put something on a list (Italian, English, Dutch and German, lower case;
/// a word's start is enough: "aggiung" for aggiungi, aggiungere).
pub(super) const ASK_ADD: &[&str] = &[
    "aggiung",
    "compra",
    "spesa",
    "lista",
    "metti",
    "mettere",
    "segna",
    "prend",
    "manca",
    "finit",
    "buy",
    "add",
    "list",
    "shopping",
    "put ",
    "need",
    "lijst",
    "boodschap",
    "voeg",
    "koop",
    "kopen",
    "nodig",
    "zet ",
    "liste",
    "einkauf",
    "hinzu",
    "kauf",
    "brauch",
    "setz",
];

/// … to take something off a list or tick it.
pub(super) const ASK_REMOVE: &[&str] = &[
    "togli",
    "rimuov",
    "cancell",
    "spunt",
    "comprat",
    "pres",
    "elimin",
    "lev",
    "remove",
    "delete",
    "tick",
    "bought",
    "got ",
    "off",
    "verwijder",
    "haal",
    "vink",
    "gekocht",
    "schrap",
    "streep",
    "entfern",
    "lösch",
    "streich",
    "gekauft",
    "abhak",
    "hake",
];

/// … to write on the board.
pub(super) const ASK_NOTE: &[&str] = &[
    "appunt",
    "bachec",
    "annota",
    "scrivi",
    "scrivere",
    "note",
    "board",
    "jot",
    "write down",
    "write on",
    "prikbord",
    "notitie",
    "briefje",
    "schrijf",
    "noteer",
    "pinnwand",
    "notiz",
    "zettel",
    "schreib",
    "notier",
];

/// … to be reminded of something.
pub(super) const ASK_REMIND: &[&str] = &[
    "ricord",
    "promemoria",
    "avvis",
    "rammenta",
    "dimentic",
    "remind",
    "forget",
    "alert",
    "notify",
    "tell me",
    "herinner",
    "geheugensteun",
    "seintje",
    "waarschuw",
    "laat me weten",
    "vergeten",
    "erinner",
    "vergess",
    "benachrichtig",
    "sag mir",
    "warn",
];

/// Whether `text` has one of `words` (lower case, ignoring accents' absence).
pub(super) fn asked_in(text: &str, words: &[&str]) -> bool {
    let t = text.to_lowercase();
    words.iter().any(|w| t.contains(w))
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
