// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The intercom and the announcements between the devices of the house.

use super::*;

/// Where a reminder is shown.
pub(super) enum Remind {
    /// On this device; and why, when another room was asked for.
    Here(Option<String>),
    There {
        room: String,
        satellites: String,
    },
}

fn no_device(room: &str) -> String {
    format!(
        "no other device answers for {:?}",
        sanitize(room.trim(), 60)
    )
}

impl Brain {
    /// The house's voice satellites and their rooms.
    pub(super) fn satellites(&self) -> Result<crate::intercom::Satellites, String> {
        let r = self
            .ha()
            .ok_or("Home Assistant is not configured")?
            .satellites(&self.satellite(), Duration::from_secs(10));
        if let Ok(s) = &r {
            *lock(&self.house) = Some(s.clone());
        }
        r
    }

    /// Where a timer or a reminder for this spoken room goes. With no other satellite in the house
    /// Home Assistant is not asked; when it does not answer, it is as a room without one.
    fn room_place(&self, room: &str) -> Result<crate::intercom::Place, String> {
        let alone = (lock(&self.house).clone()).filter(|s| s.alone() && s.own == self.satellite());
        let house = match alone {
            Some(s) => s,
            None => match self.satellites() {
                Ok(s) => s,
                Err(e) => {
                    log::warn!(event = "brain_timer"; "the rooms are not known: {e}");
                    return Ok(crate::intercom::Place::Nowhere);
                }
            },
        };
        house.place(room, &self.cfg.intercom.names)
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

    /// The `timer` tool with a room: this one's as any other; another one's is asked of it by the
    /// body, which sets it here when nobody there takes it.
    pub(super) fn timer_in_room(
        &self,
        hub: &crate::control::Hub,
        seconds: i64,
        name: Option<&str>,
        room: &str,
    ) -> Result<Value, String> {
        use crate::intercom::{Place, TIMER_WAIT};
        let place = self.room_place(room)?;
        let here = |why: Option<String>| {
            let mut r = json!({"started": true, "seconds": seconds});
            if let Some(why) = why {
                r["where"] = json!("this device");
                r["tell_the_user"] = json!(format!("{why}: the timer is here"));
            }
            r
        };
        let silent = |room: &str| Some(format!("{} did not answer", sanitize(room, 60)));
        let to = match place {
            Place::There(_) | Place::Off(_) if self.room_lock().is_some() => {
                return Err(
                    "this device is kept to its own room: no timer was set. It can \
                            have one here"
                        .into(),
                );
            }
            Place::There(to) => to,
            Place::Here | Place::Off(_) | Place::Nowhere => {
                hub.broadcast(&[crate::events::timer(seconds, name)]);
                log::info!(event = "brain_timer", seconds = seconds; "timer of {seconds} s to the device");
                return Ok(match &place {
                    Place::Off(s) => here(silent(s[0].room())),
                    Place::Nowhere => here(Some(no_device(room))),
                    _ => here(None),
                });
            }
        };
        if hub.subscribers_of("timer") == 0 {
            return Err(
                "this device's program does not know timers for other rooms yet: no \
                        timer was set"
                    .into(),
            );
        }
        let room = sanitize(to[0].room(), 60);
        let to: Vec<String> = to.into_iter().map(|s| s.entity).collect();
        let id = self.next_id();
        self.timer_wait.expect(id);
        hub.broadcast(&[crate::events::timer_there(id, seconds, name, &to, &room)]);
        log::info!(event = "brain_timer", seconds = seconds, to = to.len(); "timer of {seconds} s for another room");
        let r = self.timer_wait.wait(id, TIMER_WAIT);
        match r.as_ref().and_then(|r| r["set"].as_str()) {
            Some("there") => Ok(json!({"started": true, "seconds": seconds, "where": room})),
            Some("here") => Ok(here(silent(&room))),
            _ => Err(
                "the device did not say where the timer is: it may be on this one. Tell the user \
                 to look at the timers"
                    .into(),
            ),
        }
    }

    /// The room a reminder is for. A device that is off now may be there when it is due.
    pub(super) fn room_to_remind(&self, room: &str) -> Result<Remind, String> {
        use crate::intercom::Place;
        if room.trim().is_empty() {
            return Ok(Remind::Here(None));
        }
        let to = match self.room_place(room)? {
            Place::There(to) | Place::Off(to) => to,
            Place::Here => return Ok(Remind::Here(None)),
            Place::Nowhere => {
                let why = format!("{}: the reminder will be here", no_device(room));
                return Ok(Remind::Here(Some(why)));
            }
        };
        if self.room_lock().is_some() {
            return Err(
                "this device is kept to its own room: no reminder was set. It can have \
                        one here"
                    .into(),
            );
        }
        let name = sanitize(to[0].room(), 60);
        let to: Vec<String> = to.into_iter().map(|s| s.entity).collect();
        Ok(Remind::There {
            room: name,
            satellites: to.join(" "),
        })
    }

    /// The body's `timer.result` for the `timer` event `id`: true when the tool still waits.
    pub fn timer_result(&self, id: i64, result: Value) -> bool {
        self.timer_wait.deliver(id, result)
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
        let mut ev = json!({"type": "fire_event", "event_type": crate::intercom::EVENT,
            "event_data": {"kind": kind, "from": own, "from_name": self.own_room(), "to": to,
            "call": text("call", 40), "why": text("why", 20)}});
        // A timer's.
        if let Some(s) = req
            .get("seconds")
            .and_then(Value::as_u64)
            .filter(|s| *s > 0)
        {
            ev["event_data"]["seconds"] = json!(s);
        }
        // The words of a reminder go only to the room that shows it.
        let name = text("text", if kind == "remind" { 200 } else { 40 });
        if !name.is_empty() {
            ev["event_data"]["text"] = json!(name);
        }
        Ok(ev)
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
