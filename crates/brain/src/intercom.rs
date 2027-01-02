// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The intercom: which voice satellite a spoken room means, the recorded voices on their way to
//! another room, and the signals between two companions.
//!
//! Everything goes through Home Assistant, which already reaches every device, also when they
//! are on different networks that do not reach each other:
//!
//! - **a room** is a Home Assistant area: the satellites of that area, by the area's name, one
//!   of its aliases, or a name of `[intercom.names]` in brain.toml ([`Satellites::find`]);
//! - **a voice** (a message, a turn of a call) is a WAV kept in memory for two minutes at the
//!   most, under a random name on the tools' port (`GET /intercom/<random>.wav`, only for Home
//!   Assistant's address); `assist_satellite.announce` with that address plays it in the other
//!   room, and its answer comes once it was played;
//! - **a signal** (who sends, a call ringing, accepted, over) is the event
//!   [`EVENT`] on Home Assistant's bus; the other companion's body listens to it.
//!
//! The agent's `intercom` tool only resolves the room and asks the body with an `intercom` event
//! (events.rs): the body holds the microphone, the speaker and the screen, and has the user's
//! voice. It answers with `intercom.result`, and asks for what goes out with `intercom.signal`
//! and `intercom.send` (control.rs).

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::safety::sanitize;

/// The event of the signals on Home Assistant's bus.
pub const EVENT: &str = "home_companion_intercom";
/// The signals' kinds (docs/automations.md says what each means).
pub const KINDS: &[&str] = &[
    "message",
    "ring",
    "ringing",
    "accept",
    "decline",
    "busy",
    "talk",
    "pass",
    "hangup",
    "missed",
    "queued",
    "played",
    // A timer for another room, and what rings there.
    "timer",
    "timer_set",
    "timer_cancel",
    "kept",
    "rings",
    "ring_over",
    "stop",
    "remind",
    "remind_shown",
    "remind_what",
];
/// How long the brain waits for the body's `timer.result`: the other room has 5 s to take it.
pub const TIMER_WAIT: Duration = Duration::from_secs(6);
/// How long the brain waits for the body's `intercom.result`.
pub const WAIT: Duration = Duration::from_secs(5);
/// Home Assistant plays one announcement at a time on a satellite and refuses the others: a
/// voice is tried again this often, for so long (a turn of a call does not wait).
pub const TRY_EVERY: Duration = Duration::from_millis(1500);
pub const MESSAGE_TRIES: Duration = Duration::from_secs(180);
pub const TURN_TRIES: Duration = Duration::from_secs(15);
/// The longest voice taken: a minute of 16 kHz mono 16-bit samples, and a little.
pub const MAX_CLIP: usize = 65 * 32_000;
/// A voice nobody fetched any more goes after this long.
const KEEP: Duration = Duration::from_secs(120);
/// At most this many voices kept at a time.
const MAX_CLIPS: usize = 4;

// ---- rooms ---------------------------------------------------------------------------------

/// A voice satellite of the house and the names of the room it is in.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Satellite {
    pub entity: String,
    /// Its friendly name.
    pub name: String,
    /// Its area's name ("" without one).
    pub area: String,
    /// The area's aliases in Home Assistant.
    pub aliases: Vec<String>,
}

impl Satellite {
    /// What it is called to the user: the room, else its own name.
    pub fn room(&self) -> &str {
        if self.area.is_empty() {
            &self.name
        } else {
            &self.area
        }
    }
}

/// The house's voice satellites, and which one is this device's.
#[derive(Debug, Clone, Default)]
pub struct Satellites {
    pub all: Vec<Satellite>,
    /// Those that are not there now (a device turned off).
    pub off: Vec<Satellite>,
    pub own: String,
    /// Home Assistant has `own` (reachable or not): only then can this device be told from the
    /// others. Not before the body said which one it is, nor after it was removed or renamed.
    pub own_there: bool,
}

/// Where a timer asked for a room goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// This device's own room.
    Here,
    There(Vec<Satellite>),
    /// A room whose satellites are turned off.
    Off(Vec<Satellite>),
    /// A room without a satellite of its own.
    Nowhere,
}

/// Why no satellite was found: what to say of it.
enum Missing {
    /// The name does not tell which.
    Which(String),
    Nobody(String),
}

pub(crate) use reflex::text::words;

/// Articles and prepositions before a room's name, in the languages of the screen ("in the
/// kitchen", "allo studio", "nella camera", "im Büro", "de keuken").
pub(crate) const SMALL: &[&str] = &[
    "the", "in", "to", "at", "my", "il", "lo", "la", "i", "gli", "le", "l", "al", "allo", "alla",
    "ai", "agli", "alle", "all", "nel", "nello", "nella", "nei", "nelle", "nell", "del", "dello",
    "della", "dell", "di", "a", "im", "der", "die", "das", "den", "dem", "ins", "de", "het",
    "naar",
];

/// A room's name without the small words around it (all of it when nothing else is left).
fn room_words(s: &str) -> Vec<String> {
    let all = words(s);
    let kept: Vec<String> = all
        .iter()
        .filter(|w| !SMALL.contains(&w.as_str()))
        .cloned()
        .collect();
    if kept.is_empty() { all } else { kept }
}

/// Words that mean every room ("tell everyone", "avvisa casa").
pub(crate) fn everyone(s: &str) -> bool {
    let w = room_words(s);
    !w.is_empty()
        && w.iter().all(|w| {
            matches!(
                w.as_str(),
                "all"
                    | "everyone"
                    | "everybody"
                    | "everywhere"
                    | "house"
                    | "whole"
                    | "entire"
                    | "home"
                    | "tutti"
                    | "tutta"
                    | "tutte"
                    | "casa"
                    | "ovunque"
                    | "alle"
                    | "haus"
                    | "ganze"
                    | "iedereen"
                    | "huis"
                    | "hele"
            )
        })
}

impl Satellites {
    /// From Home Assistant's states and registries (pure, for tests).
    pub fn from(
        states: &Value,
        registry: &Value,
        devices: &Value,
        areas: &Value,
        own: &str,
    ) -> Self {
        let find = |list: &Value, key: &str, id: &str| -> Option<Value> {
            list.as_array()?
                .iter()
                .find(|x| x.get(key).and_then(Value::as_str) == Some(id))
                .cloned()
        };
        let text = |v: &Value, k: &str| -> Option<String> {
            v.get(k)
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        let entries = registry.get("entities").cloned().unwrap_or(Value::Null);
        // Not there (a device turned off): nothing can be said on it.
        let off = |s: &&Value| s.get("state").and_then(Value::as_str) == Some("unavailable");
        let (off, on): (Vec<&Value>, Vec<&Value>) =
            states.as_array().into_iter().flatten().partition(off);
        let satellites = |states: Vec<&Value>| -> Vec<Satellite> {
            let of = |s: &Value| {
                let entity = text(s, "entity_id").filter(|e| e.starts_with("assist_satellite."))?;
                let name = s
                    .get("attributes")
                    .and_then(|a| text(a, "friendly_name"))
                    .unwrap_or_else(|| entity.clone());
                let e = find(&entries, "ei", &entity).unwrap_or(Value::Null);
                let area = text(&e, "ai")
                    .or_else(|| {
                        let d = text(&e, "di")?;
                        text(&find(devices, "id", &d)?, "area_id")
                    })
                    .and_then(|a| find(areas, "area_id", &a));
                Some(Satellite {
                    entity,
                    name,
                    area: area
                        .as_ref()
                        .and_then(|a| text(a, "name"))
                        .unwrap_or_default(),
                    aliases: area
                        .as_ref()
                        .and_then(|a| a.get("aliases"))
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(String::from)
                        .collect(),
                })
            };
            states.into_iter().filter_map(of).collect()
        };
        Satellites {
            all: satellites(on),
            off: satellites(off),
            own: own.to_string(),
            own_there: states
                .as_array()
                .into_iter()
                .flatten()
                .any(|s| text(s, "entity_id").as_deref() == Some(own)),
        }
    }

    /// Every satellite but this device's own: whoever asks is in front of it already.
    pub fn others(&self) -> Vec<&Satellite> {
        self.all.iter().filter(|s| s.entity != self.own).collect()
    }

    /// [`Satellites::others`] for a message to the whole house. An error while Home Assistant
    /// has not this device's satellite under the name known here (renamed a moment ago): the
    /// message would come back here too.
    fn everyone_else(&self) -> Result<Vec<Satellite>, String> {
        if !self.own.is_empty() && !self.own_there {
            return Err(format!(
                "which satellite is this device's own is not known right now: nothing was sent. \
                 Name the rooms ({}), or try again in a minute",
                self.rooms()
            ));
        }
        Ok(self.others().into_iter().cloned().collect())
    }

    /// The only one of the house, those turned off included: no other room can take anything.
    pub fn alone(&self) -> bool {
        let mut all = self.all.iter().chain(&self.off);
        self.own_there && all.all(|s| s.entity == self.own)
    }

    pub fn own(&self) -> Option<&Satellite> {
        self.all.iter().find(|s| s.entity == self.own)
    }

    /// The rooms that can be reached, for an answer that says which there are.
    fn rooms(&self) -> String {
        let mut r: Vec<&str> = self.others().iter().map(|s| s.room()).collect();
        r.sort_unstable();
        r.dedup();
        if r.is_empty() {
            "none".into()
        } else {
            sanitize(&r.join(", "), 300)
        }
    }

    /// The other rooms as the body's widget lists them, in the alphabet's order: a room's name
    /// and its satellites. An error while this device cannot be told from them: it would be one
    /// of its own "other" rooms.
    pub fn list(&self) -> Result<Value, String> {
        if !self.own_there {
            return Err("this device's own satellite is not known yet".into());
        }
        let mut rooms: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for s in self.others() {
            rooms
                .entry(sanitize(s.room(), 60))
                .or_default()
                .push(&s.entity);
        }
        Ok(rooms
            .into_iter()
            .map(|(name, entities)| json!({"name": name, "entities": entities}))
            .collect())
    }

    /// The satellites a spoken room (or an `assist_satellite.*` entity) means; `names`:
    /// brain.toml's nicknames, a room's name → more names for it. The words for the whole
    /// house: every other satellite.
    pub fn find(
        &self,
        spoken: &str,
        names: &BTreeMap<String, Vec<String>>,
    ) -> Result<Vec<Satellite>, String> {
        self.seek(spoken, names)
            .map_err(|(Missing::Which(e) | Missing::Nobody(e))| e)
    }

    fn seek(
        &self,
        spoken: &str,
        names: &BTreeMap<String, Vec<String>>,
    ) -> Result<Vec<Satellite>, Missing> {
        let spoken = sanitize(spoken.trim(), 80);
        if let Some(s) = self.all.iter().find(|s| s.entity == spoken) {
            return Ok(vec![s.clone()]);
        }
        let asked = room_words(&spoken);
        if asked.is_empty() {
            return Err(Missing::Which(format!(
                "which room? Rooms: {}",
                self.rooms()
            )));
        }
        // 0 the same words, 1 the same letters, 2 every word asked is in the name.
        let rank = |name: &str| -> Option<u8> {
            let n = room_words(name);
            if n.is_empty() {
                None
            } else if n == asked {
                Some(0)
            } else if n.concat() == asked.concat() {
                Some(1)
            } else if asked.iter().all(|w| n.contains(w)) {
                Some(2)
            } else {
                None
            }
        };
        let of = |s: &Satellite| -> Option<u8> {
            let nick = names
                .iter()
                .filter(|(room, _)| rank_same(room, &s.area) || rank_same(room, &s.name))
                .flat_map(|(_, more)| more);
            // A satellite's own name counts after the rooms' ("Alfred Kitchen").
            std::iter::once(&s.area)
                .chain(&s.aliases)
                .chain(nick)
                .filter_map(|n| rank(n))
                .min()
                .or_else(|| rank(&s.name).map(|r| r + 3))
        };
        let best = self.all.iter().filter_map(of).min();
        match best {
            Some(b) => {
                let hit: Vec<Satellite> = self
                    .all
                    .iter()
                    .filter(|s| of(s) == Some(b))
                    .cloned()
                    .collect();
                // Loose matches in different rooms ("camera" of "Camera Anna" and "Camera
                // Luca"): ask, do not guess.
                let rooms: std::collections::BTreeSet<&str> =
                    hit.iter().map(|s| s.room()).collect();
                if b >= 2 && rooms.len() > 1 {
                    return Err(Missing::Which(format!(
                        "{spoken:?} may be {}: ask which",
                        rooms.into_iter().collect::<Vec<_>>().join(" or ")
                    )));
                }
                Ok(hit)
            }
            None if everyone(&spoken) => self.everyone_else().map_err(Missing::Which),
            None => Err(Missing::Nobody(format!(
                "no voice satellite in {spoken:?}. Rooms with one: {}",
                self.rooms()
            ))),
        }
    }

    /// Where a timer for this spoken room goes: one room, this one too.
    pub fn place(
        &self,
        spoken: &str,
        names: &BTreeMap<String, Vec<String>>,
    ) -> Result<Place, String> {
        let hit = match self.seek(spoken, names) {
            Ok(hit) => hit,
            Err(missing) => {
                let off = Satellites {
                    all: self.off.clone(),
                    ..Default::default()
                };
                let hit = off.find(spoken, names).unwrap_or_default();
                return match hit.first() {
                    Some(s) if s.entity == self.own => Ok(Place::Here),
                    Some(_) if !everyone(spoken) => Ok(Place::Off(hit)),
                    _ => match missing {
                        Missing::Which(e) => Err(e),
                        Missing::Nobody(_) => Ok(Place::Nowhere),
                    },
                };
            }
        };
        let own = self.own().map(Satellite::room);
        let here = |s: &Satellite| s.entity == self.own || own == Some(s.room());
        let rooms: std::collections::BTreeSet<&str> = hit.iter().map(|s| s.room()).collect();
        match rooms.len() {
            0 => Ok(Place::Nowhere),
            1 if hit.iter().any(here) => Ok(Place::Here),
            1 => Ok(Place::There(hit)),
            _ => Err("a timer is for one room: ask which".into()),
        }
    }

    /// The other rooms a sentence names, by their area, its aliases or the nicknames.
    pub fn named_in(&self, text: &str, names: &BTreeMap<String, Vec<String>>) -> Vec<&str> {
        let said = words(text);
        let is_said = |name: &str| {
            let n = room_words(name);
            !n.is_empty() && said.windows(n.len()).any(|w| w == n)
        };
        let mut out: Vec<&str> = self
            .others()
            .into_iter()
            .filter(|s| {
                let nick = names.iter().filter(|(room, _)| rank_same(room, &s.area));
                is_said(&s.area)
                    || s.aliases.iter().any(|a| is_said(a))
                    || nick.flat_map(|(_, more)| more).any(|n| is_said(n))
            })
            .map(|s| s.room())
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The satellites of several rooms, each once, this device's own left out: `Err` when a
    /// room is unknown, or nothing but this device is left.
    pub fn targets(
        &self,
        rooms: &[String],
        names: &BTreeMap<String, Vec<String>>,
    ) -> Result<Vec<Satellite>, String> {
        let mut out: Vec<Satellite> = Vec::new();
        if rooms.is_empty() {
            out = self.everyone_else()?;
        }
        for r in rooms {
            for s in self.find(r, names)? {
                if s.entity != self.own && !out.contains(&s) {
                    out.push(s);
                }
            }
        }
        if out.is_empty() {
            return Err(if rooms.is_empty() {
                "there is no other voice satellite in this house: only this one".into()
            } else {
                format!(
                    "that is the room of this device itself. Other rooms: {}",
                    self.rooms()
                )
            });
        }
        Ok(out)
    }
}

/// The same room written two ways (accents, case, an article).
pub(crate) fn rank_same(a: &str, b: &str) -> bool {
    !b.is_empty() && room_words(a) == room_words(b)
}

/// Home Assistant refused an announcement because it plays another one there
/// (`SatelliteBusyError`, an error with no words of its own: only its code comes).
pub fn announcing(error: &str) -> bool {
    error.ends_with("home_assistant_error") || error.to_lowercase().contains("busy")
}

// ---- voices on their way -------------------------------------------------------------------

struct Clip {
    token: String,
    wav: std::sync::Arc<Vec<u8>>,
    until: Instant,
}

/// The recorded voices Home Assistant may fetch, each under its random name.
#[derive(Default)]
pub struct Clips(Mutex<Vec<Clip>>);

/// 128 random bits, in hexadecimal.
fn token() -> std::io::Result<String> {
    use std::io::Read;
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

impl Clips {
    /// Keeps a voice (16 kHz mono 16-bit samples) as a WAV; its path on the tools' port.
    pub fn put(&self, pcm: &[u8]) -> Result<String, String> {
        let token = token().map_err(|e| format!("no random name: {e}"))?;
        let mut c = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        c.retain(|c| c.until > now);
        if c.len() >= MAX_CLIPS {
            c.remove(0);
        }
        let path = format!("/intercom/{token}.wav");
        c.push(Clip {
            token,
            wav: std::sync::Arc::new(wav(pcm)),
            until: now + KEEP,
        });
        Ok(path)
    }

    /// The voice at `path`, if it is one and still kept.
    pub fn get(&self, path: &str) -> Option<std::sync::Arc<Vec<u8>>> {
        let t = path.strip_prefix("/intercom/")?.strip_suffix(".wav")?;
        let now = Instant::now();
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|c| c.token == t && c.until > now)
            .map(|c| c.wav.clone())
    }

    /// Played (or failed): forgotten at once.
    pub fn drop_path(&self, path: &str) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|c| !path.contains(&c.token));
    }
}

/// 16 kHz mono 16-bit samples as a WAV file.
pub fn wav(pcm: &[u8]) -> Vec<u8> {
    let n = pcm.len() as u32;
    let mut w = Vec::with_capacity(44 + pcm.len());
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + n).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&16_000u32.to_le_bytes());
    w.extend_from_slice(&32_000u32.to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&n.to_le_bytes());
    w.extend_from_slice(pcm);
    w
}

/// This device's address as Home Assistant's host sees it: the local end of a (never used)
/// socket towards it, so the right network of several.
pub fn local_address(ha_host: &str, ha_port: u16) -> Result<std::net::IpAddr, String> {
    use std::net::ToSocketAddrs;
    let to = (ha_host, ha_port)
        .to_socket_addrs()
        .ok()
        .and_then(|mut a| a.next())
        .ok_or("Home Assistant's address does not resolve")?;
    let any = if to.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" };
    std::net::UdpSocket::bind(any)
        .and_then(|s| {
            s.connect(to)?;
            s.local_addr()
        })
        .map(|a| a.ip())
        .map_err(|e| format!("no way to Home Assistant: {e}"))
}

// ---- the tool --------------------------------------------------------------------------------

/// What the agent asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// The user's words just said are the message: their recording goes.
    Message,
    /// The user wants to leave a message but has not said it yet: the body asks for it.
    Record,
    Call,
    Reply,
    HangUp,
}

impl Action {
    pub fn parse(args: &Value) -> Result<Action, String> {
        match args.get("action").and_then(Value::as_str).unwrap_or("") {
            "message" => Ok(Action::Message),
            "record" => Ok(Action::Record),
            "call" => Ok(Action::Call),
            "reply" => Ok(Action::Reply),
            "hang_up" => Ok(Action::HangUp),
            other => Err(format!(
                "action {other:?}: message, record, call, reply or hang_up"
            )),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Action::Message => "message",
            Action::Record => "record",
            Action::Call => "call",
            Action::Reply => "reply",
            Action::HangUp => "hang_up",
        }
    }

    /// Goes to a room (a reply goes to whoever wrote or calls).
    pub fn needs_room(self) -> bool {
        matches!(self, Action::Message | Action::Record | Action::Call)
    }
}

/// The body's `intercom.result` as the fact the agent says.
pub fn fact(action: Action, room: &str, r: &Value) -> Result<Value, String> {
    if let Some(e) = r.get("error").and_then(Value::as_str) {
        return Err(match e {
            "busy" => "the intercom is already in use on this device: a call is on".into(),
            "no_voice" => {
                "there is no recording of the user's words: call again with action record".into()
            }
            "nobody" => "nobody called or left a message: there is nothing to answer".into(),
            "no_call" => "no call is on".into(),
            "mic_off" => "this device's microphone is off".into(),
            e => format!("the device could not do it: {}", sanitize(e, 80)),
        });
    }
    let to = r
        .get("to")
        .and_then(Value::as_str)
        .map(|t| sanitize(t, 80))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| room.to_string());
    Ok(match action {
        Action::Message => {
            json!({"to": to, "message": "on its way, in the user's own voice", "say": "only that you are telling them, in three or four words"})
        }
        Action::Record | Action::Reply => {
            json!({"to": to, "microphone": "opens after your answer, for the user's voice", "say": "only 'go ahead' in the user's language"})
        }
        Action::Call => {
            json!({"to": to, "call": "ringing there; nobody answered yet, the screen shows it", "say": "only that you are calling, in two or three words"})
        }
        Action::HangUp => {
            json!({"call": "closed", "say": "only that it is closed, in one or two words"})
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn house() -> Satellites {
        let states = json!([
            {"entity_id": "assist_satellite.a", "state": "idle", "attributes": {"friendly_name": "Alfred"}},
            {"entity_id": "assist_satellite.b", "state": "idle", "attributes": {"friendly_name": "Alfred Living"}},
            {"entity_id": "assist_satellite.c", "state": "idle", "attributes": {"friendly_name": "Alfred Anna"}},
            {"entity_id": "assist_satellite.d", "state": "idle", "attributes": {"friendly_name": "Alfred Luca"}},
            {"entity_id": "assist_satellite.off", "state": "unavailable", "attributes": {"friendly_name": "Old"}},
            {"entity_id": "light.x", "state": "on"}]);
        let reg = json!({"entities": [
            {"ei": "assist_satellite.a", "di": "d1"}, {"ei": "assist_satellite.b", "ai": "living"},
            {"ei": "assist_satellite.c", "ai": "anna"}, {"ei": "assist_satellite.d", "ai": "luca"}]});
        let dev = json!([{"id": "d1", "area_id": "office"}]);
        let areas = json!([
            {"area_id": "office", "name": "Studio", "aliases": ["Ufficio"]},
            {"area_id": "living", "name": "Living Room", "aliases": []},
            {"area_id": "anna", "name": "Camera Anna"}, {"area_id": "luca", "name": "Camera Luca"}]);
        Satellites::from(&states, &reg, &dev, &areas, "assist_satellite.b")
    }

    fn found(spoken: &str) -> Result<Vec<String>, String> {
        let names = BTreeMap::from([("living room".to_string(), vec!["lounge".to_string()])]);
        house()
            .find(spoken, &names)
            .map(|v| v.into_iter().map(|s| s.entity).collect())
    }

    #[test]
    fn a_sentence_s_rooms() {
        let names = BTreeMap::from([("studio".to_string(), vec!["bottega".to_string()])]);
        let h = house();
        for (text, rooms) in [
            ("Alfred, chiama lo studio.", vec!["Studio"]),
            ("Call the ufficio", vec!["Studio"]),
            ("di' alla bottega che scendo", vec!["Studio"]),
            (
                "call camera anna and camera luca",
                vec!["Camera Anna", "Camera Luca"],
            ),
            // Its own room, and words that only look like one.
            ("tell everyone I am in the living room", vec![]),
            ("avvisa casa che la camera è pronta", vec![]),
        ] {
            assert_eq!(h.named_in(text, &names), rooms, "{text}");
        }
    }

    #[test]
    fn a_spoken_room_is_its_satellite() {
        let one = |e: &str| Ok(vec![e.to_string()]);
        assert_eq!(house().all.len(), 4, "the one turned off is not there");
        assert_eq!(found("studio"), one("assist_satellite.a"));
        assert_eq!(found("allo Studio"), one("assist_satellite.a"));
        assert_eq!(found("l'ufficio"), one("assist_satellite.a"));
        assert_eq!(found("the living room"), one("assist_satellite.b"));
        assert_eq!(found("livingroom"), one("assist_satellite.b"));
        assert_eq!(found("lounge"), one("assist_satellite.b"));
        assert_eq!(found("Anna"), one("assist_satellite.c"));
        assert_eq!(found("assist_satellite.d"), one("assist_satellite.d"));
        assert!(
            found("camera")
                .unwrap_err()
                .contains("Camera Anna or Camera Luca")
        );
        let e = found("garage").unwrap_err();
        assert!(e.contains("Studio") && !e.contains("Living"), "{e}");
        assert!(found("  ").is_err());
    }

    #[test]
    fn a_timer_is_for_one_room() {
        let place = |spoken: &str| house().place(spoken, &BTreeMap::new());
        let there = |r: Result<Place, String>| match r {
            Ok(Place::There(s)) => s.into_iter().map(|s| s.entity).collect::<Vec<_>>(),
            r => panic!("{r:?}"),
        };
        assert_eq!(there(place("nello studio")), ["assist_satellite.a"]);
        assert_eq!(place("the living room"), Ok(Place::Here));
        assert!(matches!(place("old"), Ok(Place::Off(s)) if s[0].room() == "Old"));
        assert!(place("camera").unwrap_err().contains("ask which"));
        assert!(place("everywhere").unwrap_err().contains("ask which"));
        assert_eq!(place("garage"), Ok(Place::Nowhere));
        let mut alone = house();
        assert!(!alone.alone());
        alone.all.retain(|s| s.entity == alone.own);
        assert!(!alone.alone(), "one that is off may come back");
        alone.off.clear();
        assert!(alone.alone());
        for (spoken, place) in [
            ("everywhere", Place::Nowhere),
            ("kitchen", Place::Nowhere),
            ("the living room", Place::Here),
        ] {
            assert_eq!(alone.place(spoken, &BTreeMap::new()), Ok(place), "{spoken}");
        }
    }

    #[test]
    fn the_whole_house_is_everyone_else() {
        for w in [
            "casa",
            "a tutti",
            "everyone",
            "the whole house",
            "tutta la casa",
        ] {
            assert_eq!(found(w).unwrap().len(), 3, "{w}");
        }
        let h = house();
        let none = BTreeMap::new();
        assert_eq!(h.targets(&[], &none).unwrap().len(), 3);
        assert_eq!(
            h.targets(&["studio".into(), "anna".into(), "ufficio".into()], &none)
                .unwrap()
                .len(),
            2
        );
        assert!(
            h.targets(&["living room".into()], &none)
                .unwrap_err()
                .contains("itself")
        );
        let alone = Satellites {
            all: vec![h.all[1].clone()],
            own: h.own.clone(),
            own_there: true,
            ..Default::default()
        };
        assert!(
            alone
                .targets(&[], &none)
                .unwrap_err()
                .contains("only this one")
        );
    }

    /// The widget's rooms: never this device's, and none while it cannot be told from them.
    #[test]
    fn this_device_is_never_one_of_the_other_rooms() {
        let names = |s: &Satellites| -> Vec<String> {
            let l = s.list().unwrap();
            let l = l.as_array().unwrap().iter();
            l.map(|r| r["name"].as_str().unwrap().to_string()).collect()
        };
        assert_eq!(names(&house()), ["Camera Anna", "Camera Luca", "Studio"]);
        let of = |own: &str, state: &str| {
            let states = json!([
                {"entity_id": "assist_satellite.me", "state": state, "attributes": {"friendly_name": "Alfred"}},
                {"entity_id": "assist_satellite.a", "state": "idle", "attributes": {"friendly_name": "Kitchen"}}]);
            let none = json!([]);
            Satellites::from(&states, &json!({"entities": []}), &none, &none, own)
        };
        assert_eq!(names(&of("assist_satellite.me", "idle")), ["Kitchen"]);
        // Its own one not connected yet: known all the same.
        assert_eq!(
            names(&of("assist_satellite.me", "unavailable")),
            ["Kitchen"]
        );
        // Before the setup found it, and once it has another name in Home Assistant.
        assert!(of("", "idle").list().is_err());
        let renamed = of("assist_satellite.renamed", "idle");
        assert!(renamed.list().is_err());
        // Nor is it told what goes to everyone; a room by its name still is.
        let names = BTreeMap::new();
        for all in [vec![], vec!["everyone".to_string()]] {
            let e = renamed.targets(&all, &names).unwrap_err();
            assert!(e.contains("in a minute") && e.contains("Kitchen"), "{e}");
        }
        let kitchen = renamed.targets(&["kitchen".into()], &names).unwrap();
        assert_eq!(kitchen[0].entity, "assist_satellite.a");
    }

    #[test]
    fn voices_have_a_random_name_and_go() {
        let c = Clips::default();
        let a = c.put(&[1, 0, 2, 0]).unwrap();
        let b = c.put(&[3, 0]).unwrap();
        assert_ne!(a, b);
        assert_eq!(a.len(), "/intercom/".len() + 32 + 4);
        let w = c.get(&a).unwrap();
        assert_eq!((&w[..4], w.len()), (&b"RIFF"[..], 48));
        assert!(c.get("/intercom/.wav").is_none() && c.get("/mcp").is_none());
        c.drop_path(&a);
        assert!(c.get(&a).is_none() && c.get(&b).is_some());
        for _ in 0..MAX_CLIPS {
            c.put(&[0, 0]).unwrap();
        }
        assert!(
            c.get(&b).is_none(),
            "the oldest goes when there are too many"
        );
    }

    #[test]
    fn the_tool_s_actions_and_facts() {
        assert_eq!(Action::parse(&json!({"action": "call"})), Ok(Action::Call));
        assert!(Action::parse(&json!({})).is_err());
        assert!(!Action::Reply.needs_room() && Action::Record.needs_room());
        let ok = fact(Action::Call, "Studio", &json!({})).unwrap();
        assert_eq!(ok["to"], "Studio");
        let e = fact(Action::Reply, "", &json!({"error": "nobody"})).unwrap_err();
        assert!(e.contains("nothing to answer"));
    }
}
