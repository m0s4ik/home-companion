// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The house tools' side of Home Assistant: its WebSocket API (the body's own minimal client,
//! `crates/home-companion/src/ha/ws.rs`, compiled in here as well), one short connection per call.
//! The house tools read the entities exposed to Assist and call services on them; the memory
//! jobs think through `ai_task.generate_data`. The commands for later are automations, which Home
//! Assistant takes only over its REST API ([`Ha::rest`]).

#[path = "../../home-companion/src/ha/ws.rs"]
#[rustfmt::skip] // formatted with the body, not here
#[allow(dead_code)]
mod ws;

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::config::{HaCfg, read_secret};
use ws::{Message, WebSocket};

/// [`Ha::call`]'s error when Home Assistant took the command and its answer did not come in time:
/// it may have carried it out.
pub const LATE: &str = "Home Assistant did not answer in time";

pub struct Ha {
    cfg: HaCfg,
    /// `[home_assistant] url`, or the body's (`ha.token` with `url`: the QR link's address, so
    /// brain.toml needs none).
    url: Mutex<String>,
    /// The body's access token (`ha.token` on the control socket) and when it expires
    /// (seconds since the epoch): the QR link's tokens, so the brain needs no token of its own.
    pushed: Mutex<Option<(String, u64)>>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// `http://host:port[/base]` → (host, port, websocket path).
pub fn endpoint(url: &str) -> Result<(String, u16, String), String> {
    let rest = url
        .trim()
        .trim_end_matches('/')
        .strip_prefix("http://")
        .ok_or_else(|| format!("{url}: expected http://host:port (no TLS yet)"))?;
    let (auth, base) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let (host, port) = match auth.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().map_err(|_| format!("{url}: bad port"))?),
        None => (auth, 80),
    };
    if host.is_empty() {
        return Err(format!("{url}: no host"));
    }
    Ok((host.to_string(), port, format!("{base}/api/websocket")))
}

/// An answer of Home Assistant's REST API.
#[derive(Debug, Clone, PartialEq)]
pub struct Rest {
    pub status: u16,
    pub text: String,
    /// Home Assistant's clock (its `Date` header), in seconds since the epoch.
    pub date: Option<i64>,
}

impl Rest {
    /// Its `message` when it has one, for an error in words.
    pub fn message(&self) -> String {
        serde_json::from_str::<Value>(&self.text)
            .ok()
            .and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_string))
            .unwrap_or_else(|| format!("HTTP {}", self.status))
    }
}

/// The longest answer taken from the REST API: the ones asked for here are a few hundred bytes.
const REST_MAX: usize = 256 << 10;

/// An HTTP/1.1 answer, whole (`Connection: close`).
fn parse_rest(raw: &[u8]) -> Result<Rest, String> {
    let end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("no HTTP answer")?;
    let head = String::from_utf8_lossy(&raw[..end]).into_owned();
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|l| l.split(' ').nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .ok_or("no HTTP status")?;
    let header = |name: &str| {
        head.split("\r\n").skip(1).find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
        })
    };
    let body = &raw[end + 4..];
    let whole = "the answer was cut off";
    let body = if header("transfer-encoding").is_some_and(|v| v.eq_ignore_ascii_case("chunked")) {
        httpd::dechunk(body).ok_or(whole)?
    } else {
        match header("content-length").and_then(|n| n.parse::<usize>().ok()) {
            Some(n) => body.get(..n).ok_or(whole)?.to_vec(),
            None => body.to_vec(),
        }
    };
    Ok(Rest {
        status,
        text: String::from_utf8_lossy(&body).into_owned(),
        date: header("date").and_then(http_date),
    })
}

/// `Sun, 08 Nov 2026 15:00:00 GMT` as seconds since the epoch.
fn http_date(s: &str) -> Option<i64> {
    const MONTHS: &str = "JanFebMarAprMayJunJulAugSepOctNovDec";
    let mut p = s.split_whitespace().skip(1);
    let (day, month, year, time) = (p.next()?, p.next()?, p.next()?, p.next()?);
    let month = MONTHS
        .find(month)
        .filter(|i| month.len() == 3 && i % 3 == 0)?
        / 3
        + 1;
    crate::clock::parse_rfc3339(&format!("{year}-{month:02}-{day:0>2}T{time}Z"))
}

impl Ha {
    pub fn new(cfg: HaCfg) -> Ha {
        Ha {
            url: Mutex::new(cfg.url.clone()),
            cfg,
            pushed: Mutex::new(None),
        }
    }

    pub fn url(&self) -> String {
        self.url.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Home Assistant's address is known (brain.toml or the body).
    pub fn configured(&self) -> bool {
        !self.url().is_empty()
    }

    /// The body's address for Home Assistant; brain.toml's wins when it has one.
    pub fn set_url(&self, url: &str) {
        if self.cfg.url.is_empty() && !url.is_empty() {
            *self.url.lock().unwrap_or_else(|e| e.into_inner()) = url.to_string();
        }
    }

    /// The body hands over its access token (valid until `expires_at`).
    pub fn set_token(&self, token: String, expires_at: u64) {
        *self.pushed.lock().unwrap_or_else(|e| e.into_inner()) = Some((token, expires_at));
    }

    /// The body's token while it is valid for another 30 s, else the token file's.
    fn token(&self) -> Result<String, String> {
        let pushed = self
            .pushed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        match pushed {
            Some((t, exp)) if exp > now_secs() + 30 => Ok(t),
            other => read_secret(&self.cfg.token_file).ok_or_else(|| {
                log::warn!(
                    event = "ha_token",
                    pushed = other.is_some(),
                    expires_in_s = other.map_or(-1, |(_, e)| e as i64 - now_secs() as i64);
                    "no valid Home Assistant token: the body's {}",
                    match other {
                        Some((_, e)) => format!("expires in {} s", e as i64 - now_secs() as i64),
                        None => "never came".into(),
                    }
                );
                format!(
                    "no Home Assistant token (none from the body, none in {})",
                    self.cfg.token_file
                )
            }),
        }
    }

    /// A token from the body or the token file is there.
    pub fn has_token(&self) -> bool {
        self.configured() && self.token().is_ok()
    }

    /// One command on a fresh, authenticated connection; the `result` of the reply.
    pub fn call(&self, cmd: Value, timeout: Duration) -> Result<Value, String> {
        self.call_many(vec![cmd], timeout)?
            .pop()
            .unwrap_or_else(|| Err("no answer".into()))
    }

    /// Several commands on one authenticated connection, answered in order: one result each
    /// (a failed command does not stop the others; a lost connection fails the whole call).
    pub fn call_many(
        &self,
        cmds: Vec<Value>,
        timeout: Duration,
    ) -> Result<Vec<Result<Value, String>>, String> {
        let token = self.token()?;
        let (host, port, path) = endpoint(&self.url())?;
        let deadline = Instant::now() + timeout;
        let mut ws = WebSocket::connect(&host, port, &path, timeout.min(Duration::from_secs(5)))
            .map_err(|e| format!("Home Assistant: {e}"))?;
        let n = cmds.len();
        let mut out: Vec<Option<Result<Value, String>>> = vec![None; n];
        let mut cmds = Some(cmds);
        loop {
            if out.iter().all(Option::is_some) {
                ws.close();
                return Ok(out.into_iter().flatten().collect());
            }
            if Instant::now() >= deadline {
                ws.close();
                return Err(LATE.into());
            }
            let msg = match ws.read().map_err(|e| format!("Home Assistant: {e}"))? {
                Some(Message::Text(t)) => t,
                Some(Message::Close) => return Err("Home Assistant closed the connection".into()),
                None => continue,
            };
            let v: Value = serde_json::from_str(&msg).unwrap_or(Value::Null);
            match v.get("type").and_then(Value::as_str) {
                Some("auth_required") => {
                    let auth = json!({"type": "auth", "access_token": token}).to_string();
                    ws.send_text(&auth).map_err(|e| e.to_string())?;
                }
                Some("auth_invalid") => return Err("Home Assistant refused the token".into()),
                Some("auth_ok") => {
                    for (i, mut cmd) in cmds.take().into_iter().flatten().enumerate() {
                        cmd["id"] = json!(i + 1);
                        ws.send_text(&cmd.to_string()).map_err(|e| e.to_string())?;
                    }
                }
                Some("result") => {
                    let Some(i) = v
                        .get("id")
                        .and_then(Value::as_u64)
                        .filter(|i| (1..=n as u64).contains(i))
                    else {
                        continue;
                    };
                    out[i as usize - 1] =
                        Some(if v.get("success").and_then(Value::as_bool) == Some(true) {
                            Ok(v.get("result").cloned().unwrap_or(Value::Null))
                        } else {
                            let why = v
                                .pointer("/error/message")
                                .and_then(Value::as_str)
                                .filter(|m| !m.is_empty())
                                .or_else(|| v.pointer("/error/code").and_then(Value::as_str))
                                .unwrap_or("failed");
                            Err(format!("Home Assistant: {why}"))
                        });
                }
                _ => {}
            }
        }
    }

    /// One request to the REST API (`/api/…`), on its own connection. An error is no answer: the
    /// request may have been carried out all the same.
    pub fn rest(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<Rest, String> {
        let token = self.token()?;
        let (host, port, ws) = endpoint(&self.url())?;
        let base = ws.trim_end_matches("/api/websocket");
        let body = body.map(Value::to_string).unwrap_or_default();
        let deadline = Instant::now() + timeout;
        let ask = || -> std::io::Result<Vec<u8>> {
            let late = || std::io::Error::from(std::io::ErrorKind::TimedOut);
            let addr = (host.as_str(), port)
                .to_socket_addrs()?
                .next()
                .ok_or_else(|| std::io::Error::other("no address"))?;
            let mut s = TcpStream::connect_timeout(&addr, timeout.min(Duration::from_secs(5)))?;
            s.set_write_timeout(Some(timeout))?;
            s.write_all(
                format!(
                    "{method} {base}{path} HTTP/1.1\r\nHost: {host}:{port}\r\n\
                     Authorization: Bearer {token}\r\nAccept: application/json\r\n\
                     Content-Type: application/json\r\nContent-Length: {}\r\n\
                     Connection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )?;
            let mut raw = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let left = deadline
                    .checked_duration_since(Instant::now())
                    .filter(|d| !d.is_zero())
                    .ok_or_else(late)?;
                s.set_read_timeout(Some(left))?;
                match s.read(&mut chunk)? {
                    0 => return Ok(raw),
                    n => raw.extend_from_slice(&chunk[..n]),
                }
                if raw.len() > REST_MAX {
                    return Err(std::io::Error::other("the answer is too long"));
                }
            }
        };
        ask()
            .map_err(|e| e.to_string())
            .and_then(|raw| parse_rest(&raw))
            .map_err(|e| format!("Home Assistant: {e}"))
    }

    /// Text from Home Assistant's AI task (`ai_task.generate_data`): `entity` or, when empty,
    /// the AI task entity chosen in Home Assistant's settings. The language model is Home
    /// Assistant's, with its key: the brain has none.
    pub fn generate(
        &self,
        instructions: &str,
        entity: &str,
        timeout: Duration,
    ) -> Result<String, String> {
        let entity = if entity.is_empty() {
            self.ai_task_entity(timeout)?
        } else {
            entity.to_string()
        };
        let data = json!({"task_name": "home-companion-brain", "instructions": instructions, "entity_id": entity});
        let r = self.call(
            json!({"type": "call_service", "domain": "ai_task", "service": "generate_data",
                   "service_data": data, "return_response": true}),
            timeout,
        )?;
        let d = r.pointer("/response/data").cloned().unwrap_or(Value::Null);
        Ok(match d {
            Value::String(s) => s,
            Value::Null => return Err("Home Assistant's AI task gave no answer".into()),
            other => other.to_string(),
        })
    }

    /// The AI task entity to use: the one chosen in Home Assistant's settings, else the first
    /// `ai_task.*` there is (Home Assistant asks for one when none is chosen).
    pub fn ai_task_entity(&self, timeout: Duration) -> Result<String, String> {
        let mut r = self
            .call_many(
                vec![
                    json!({"type": "ai_task/preferences/get"}),
                    json!({"type": "get_states"}),
                ],
                timeout,
            )?
            .into_iter();
        let prefs = r.next().and_then(Result::ok).unwrap_or(Value::Null);
        if let Some(e) = prefs.get("gen_data_entity_id").and_then(Value::as_str) {
            return Ok(e.to_string());
        }
        let states = r.next().and_then(Result::ok).unwrap_or(Value::Null);
        states
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s.get("entity_id").and_then(Value::as_str))
            .find(|id| id.starts_with("ai_task."))
            .map(str::to_string)
            .ok_or_else(|| {
                "Home Assistant has no AI task (add an AI integration such as Google Gemini)".into()
            })
    }

    /// The people registered in Home Assistant (`person.*`): their names.
    pub fn residents(&self, timeout: Duration) -> Result<Vec<String>, String> {
        Ok(residents_from(
            &self.call(json!({"type": "get_states"}), timeout)?,
        ))
    }

    /// The entities exposed to Assist (Home Assistant's own choice, Settings → Voice
    /// assistants → Expose), with name, area, state and the attributes a command needs; and the
    /// rooms of the house.
    pub fn home(&self, timeout: Duration) -> Result<Home, String> {
        let mut r = self
            .call_many(
                vec![
                    json!({"type": "homeassistant/expose_entity/list"}),
                    json!({"type": "get_states"}),
                    json!({"type": "config/entity_registry/list_for_display"}),
                    json!({"type": "config/device_registry/list"}),
                    json!({"type": "config/area_registry/list"}),
                    json!({"type": "config/floor_registry/list"}),
                ],
                timeout,
            )?
            .into_iter();
        let mut next = || r.next().unwrap_or_else(|| Err("no answer".into()));
        let exposed = next()?;
        let states = next()?;
        let registry = next().unwrap_or(Value::Null);
        let devices = next().unwrap_or(Value::Null);
        let areas = next().unwrap_or(Value::Null);
        let floors = next().unwrap_or(Value::Null);
        Ok(Home {
            entities: entities_from(&exposed, &states, &registry, &devices, &areas),
            rooms: rooms_from(&areas, &floors),
            satellites: satellites_from(&registry, &devices),
        })
    }

    /// The house's voice satellites with the rooms they are in; `own`: this device's.
    pub fn satellites(
        &self,
        own: &str,
        timeout: Duration,
    ) -> Result<crate::intercom::Satellites, String> {
        let mut r = self
            .call_many(
                vec![
                    json!({"type": "get_states"}),
                    json!({"type": "config/entity_registry/list_for_display"}),
                    json!({"type": "config/device_registry/list"}),
                    json!({"type": "config/area_registry/list"}),
                ],
                timeout,
            )?
            .into_iter();
        let mut next = || r.next().unwrap_or_else(|| Err("no answer".into()));
        let states = next()?;
        let registry = next().unwrap_or(Value::Null);
        let devices = next().unwrap_or(Value::Null);
        let areas = next().unwrap_or(Value::Null);
        Ok(crate::intercom::Satellites::from(
            &states, &registry, &devices, &areas, own,
        ))
    }

    /// The area an entity is in now: (id, name); None when it has none.
    pub fn area_of(
        &self,
        entity_id: &str,
        timeout: Duration,
    ) -> Result<Option<(String, String)>, String> {
        let mut r = self
            .call_many(
                vec![
                    json!({"type": "config/entity_registry/list_for_display"}),
                    json!({"type": "config/device_registry/list"}),
                    json!({"type": "config/area_registry/list"}),
                ],
                timeout,
            )?
            .into_iter();
        let mut next = || r.next().unwrap_or_else(|| Err("no answer".into()));
        let (registry, devices, areas) = (next()?, next()?, next()?);
        Ok(area_from(entity_id, &registry, &devices, &areas))
    }

    /// A service of the entity's own domain on one entity (`light.turn_on`, `cover.open_cover`…).
    pub fn control(
        &self,
        entity_id: &str,
        service: &str,
        data: &Value,
        timeout: Duration,
    ) -> Result<(), String> {
        let domain = entity_id.split('.').next().unwrap_or("");
        let mut sd = match data {
            Value::Object(_) => data.clone(),
            _ => json!({}),
        };
        sd["entity_id"] = json!(entity_id);
        self.call(
            json!({"type": "call_service", "domain": domain, "service": service, "service_data": sd}),
            timeout,
        )
        .map(|_| ())
    }
}

/// The house as the voice reaches it.
#[derive(Debug, Clone, Default)]
pub struct Home {
    /// Exposed to Assist.
    pub entities: Vec<Entity>,
    /// Every area, with or without something exposed in it.
    pub rooms: Vec<Room>,
    /// The voice satellites with an area: (entity id, area id).
    pub satellites: Vec<(String, String)>,
}

/// A Home Assistant area and what people call it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Room {
    pub id: String,
    /// Its name, then its aliases.
    pub names: Vec<String>,
    /// The name of its floor and the floor's aliases (none without a floor).
    pub floor: Vec<String>,
}

/// The areas (pure, for tests). A floor called like the house ("Casa", "Home") is not one: the
/// word says no room.
pub fn rooms_from(areas: &Value, floors: &Value) -> Vec<Room> {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let names = |v: &Value| -> Vec<String> {
        std::iter::once(&v["name"])
            .chain(v["aliases"].as_array().into_iter().flatten())
            .filter_map(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    };
    let floors = list(floors);
    let mut out: Vec<Room> = Vec::new();
    for a in list(areas) {
        let Some(id) = a["area_id"].as_str() else {
            continue;
        };
        if out.iter().any(|r| r.id == id) {
            continue;
        }
        let floor = floors
            .iter()
            .find(|f| f["floor_id"].is_string() && f["floor_id"] == a["floor_id"]);
        let floor = floor.map(names).unwrap_or_default();
        out.push(Room {
            id: id.to_string(),
            names: names(&a),
            floor: floor
                .into_iter()
                .filter(|n| !crate::intercom::everyone(n))
                .collect(),
        });
    }
    out
}

fn satellites_from(registry: &Value, devices: &Value) -> Vec<(String, String)> {
    registry["entities"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| e["ei"].as_str())
        .filter(|id| id.starts_with("assist_satellite."))
        .filter_map(|id| Some((id.to_string(), area_id_of(id, registry, devices)?)))
        .collect()
}

/// What the scenes of the brain's own snapshots are called ([`crate::agent`]): Home Assistant
/// exposes them like any new scene, and they are nobody's to play.
pub const UNDO_SCENES: &str = "home_companion_undo_";

/// An entity exposed to Assist, as the house tools show it.
#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    pub entity_id: String,
    /// The entity's own name ("Temperatura"), or its device's when it has none (the device's main
    /// feature, or an entity named the old way). Home Assistant 2026.11 composes names from entity,
    /// device and area and plans to drop `friendly_name`, the old "device + entity" string.
    pub name: String,
    /// The device the entity belongs to, when its name is not already the device's ("" otherwise).
    pub device: String,
    pub area: String,
    /// The id of `area`: the entity's own, else its device's ("" without one).
    pub area_id: String,
    pub state: String,
    pub device_class: String,
    /// A few attributes worth knowing (brightness, position, temperature, unit…).
    pub attributes: Value,
    /// A group's members (its `entity_id` attribute: a light group, a Hue room): an Undo
    /// snapshots each of them, not the group as one light.
    pub members: Vec<String>,
    /// The area ids of everything a command on it reaches besides itself: a group's members, the
    /// members of the groups among them, the speakers playing together with it. "" = something
    /// in no area, or a group that does not say what is in it.
    pub reach: Vec<String>,
    /// What a group holds, groups inside groups included, as the gates read it: (entity id,
    /// device class, names).
    pub holds: Vec<(String, String, String)>,
}

impl Entity {
    /// Wholly in the area `area_id`: the entity and all it reaches. Something without an area is
    /// in none.
    pub fn inside(&self, area_id: &str) -> bool {
        !area_id.is_empty() && self.area_id == area_id && self.reach.iter().all(|a| a == area_id)
    }

    /// Name and device together, for matching words like "garage" or "cancello" in either.
    pub fn full_name(&self) -> String {
        if self.device.is_empty() {
            self.name.clone()
        } else {
            format!("{} {}", self.device, self.name)
        }
    }

    pub fn domain(&self) -> &str {
        self.entity_id.split('.').next().unwrap_or("")
    }

    pub fn to_json(&self) -> Value {
        let mut v = json!({"entity_id": self.entity_id, "name": self.name, "state": self.state});
        if !self.device.is_empty() {
            v["device"] = json!(self.device);
        }
        if !self.area.is_empty() {
            v["area"] = json!(self.area);
        }
        if !self.device_class.is_empty() {
            v["device_class"] = json!(self.device_class);
        }
        if self.attributes.as_object().is_some_and(|m| !m.is_empty()) {
            v["attributes"] = self.attributes.clone();
        }
        v
    }
}

const KEPT_ATTRIBUTES: &[&str] = &[
    "unit_of_measurement",
    "brightness",
    "color_temp_kelvin",
    "current_position",
    "current_temperature",
    "temperature",
    "target_temp_low",
    "target_temp_high",
    "hvac_modes",
    "preset_mode",
    "percentage",
    "volume_level",
    "media_title",
    "media_artist",
    "source",
];

/// Exposed entities from the five registry answers (pure, for tests).
/// The `friendly_name`s of the `person.*` states.
pub fn residents_from(states: &Value) -> Vec<String> {
    states
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| {
            s.get("entity_id")
                .and_then(Value::as_str)
                .is_some_and(|e| e.starts_with("person."))
        })
        .filter_map(|s| {
            s.pointer("/attributes/friendly_name")
                .and_then(Value::as_str)
        })
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .collect()
}

/// The area id of an entity: its own, else its device's. `registry` = `list_for_display`
/// (`{"entities": [{"ei": id, "ai": area, "di": device, …}]}`).
fn area_id_of(entity_id: &str, registry: &Value, devices: &Value) -> Option<String> {
    fn find<'a>(list: &'a Value, key: &str, id: &str) -> Option<&'a Value> {
        list.as_array()?
            .iter()
            .find(|x| x.get(key).and_then(Value::as_str) == Some(id))
    }
    fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
        v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
    }
    let e = find(registry.get("entities")?, "ei", entity_id)?;
    text(e, "ai")
        .or_else(|| text(find(devices, "id", text(e, "di")?)?, "area_id"))
        .map(str::to_string)
}

/// The room an entity is in: its area's id and name (pure, for tests).
pub fn area_from(
    entity_id: &str,
    registry: &Value,
    devices: &Value,
    areas: &Value,
) -> Option<(String, String)> {
    let id = area_id_of(entity_id, registry, devices)?;
    let name = areas
        .as_array()?
        .iter()
        .find(|a| a.get("area_id").and_then(Value::as_str) == Some(id.as_str()))?
        .get("name")
        .and_then(Value::as_str)?
        .to_string();
    Some((id, name))
}

/// What a command on an entity also reaches, from its attributes: a group's members
/// (`entity_id`), the speakers that play together with it (`group_members`). None in the list =
/// a group whose members cannot be told: an `entity_id` of another shape, or an integration's
/// own mark (`is_hue_group`, `is_deconz_group`) without them.
fn reached(attrs: &Value) -> Vec<Option<String>> {
    let mut out: Vec<Option<String>> = Vec::new();
    for key in ["entity_id", "group_members"] {
        match attrs.get(key) {
            None | Some(Value::Null) => {}
            Some(Value::Array(v)) => {
                out.extend(v.iter().map(|m| m.as_str().map(str::to_string)));
            }
            Some(_) => out.push(None),
        }
    }
    let marked =
        attrs.as_object().into_iter().flatten().any(|(k, v)| {
            k.starts_with("is_") && k.ends_with("_group") && v.as_bool() == Some(true)
        });
    if marked && out.is_empty() {
        out.push(None);
    }
    out
}

pub fn entities_from(
    exposed: &Value,
    states: &Value,
    registry: &Value,
    devices: &Value,
    areas: &Value,
) -> Vec<Entity> {
    let is_exposed = |id: &str| {
        exposed
            .pointer("/exposed_entities")
            .and_then(|m| m.get(id))
            .and_then(|e| e.get("conversation"))
            .and_then(Value::as_bool)
            == Some(true)
    };
    let area_name = |id: &str| -> String {
        areas
            .as_array()
            .into_iter()
            .flatten()
            .find(|a| a.get("area_id").and_then(Value::as_str) == Some(id))
            .and_then(|a| a.get("name").and_then(Value::as_str))
            .unwrap_or("")
            .to_string()
    };
    let device = |id: &str| -> Option<&Value> {
        devices
            .as_array()
            .into_iter()
            .flatten()
            .find(|d| d.get("id").and_then(Value::as_str) == Some(id))
    };
    let device_name = |id: &str| -> Option<String> {
        let d = device(id)?;
        ["name_by_user", "name"]
            .iter()
            .find_map(|k| {
                d.get(*k)
                    .and_then(Value::as_str)
                    .filter(|n| !n.trim().is_empty())
            })
            .map(|n| n.trim().to_string())
    };
    // list_for_display: {"entities": [{"ei": id, "ai": area, "di": device, …}]}
    let reg = |id: &str| -> Option<&Value> {
        registry
            .pointer("/entities")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|e| e.get("ei").and_then(Value::as_str) == Some(id))
    };
    // The areas of all a group reaches, groups inside groups included (each looked at once, so
    // two groups that hold each other end).
    let reach = |id: &str, attrs: &Value| -> Vec<String> {
        let mut seen: Vec<String> = vec![id.to_string()];
        let mut todo = reached(attrs);
        let mut areas: Vec<String> = Vec::new();
        while let Some(m) = todo.pop() {
            let area = match m {
                Some(m) if seen.contains(&m) => continue,
                Some(m) => {
                    let inner = states
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|s| s.get("entity_id").and_then(Value::as_str) == Some(m.as_str()))
                        .and_then(|s| s.get("attributes"));
                    todo.extend(inner.map(reached).unwrap_or_default());
                    let area = area_id_of(&m, registry, devices).unwrap_or_default();
                    seen.push(m);
                    area
                }
                None => String::new(),
            };
            if !areas.contains(&area) {
                areas.push(area);
            }
        }
        areas
    };
    // The members of a group, for the gates (each looked at once, as above).
    let holds = |id: &str, attrs: &Value| -> Vec<(String, String, String)> {
        let inner = |id: &str, attrs: &Value| -> Vec<String> {
            let list = attrs.get("entity_id").and_then(Value::as_array);
            let list = list.filter(|_| ::safety::is_group(id)).into_iter().flatten();
            list.filter_map(Value::as_str).map(str::to_string).collect()
        };
        let mut todo = inner(id, attrs);
        let mut out: Vec<(String, String, String)> = Vec::new();
        while let Some(m) = todo.pop() {
            if m == id || out.iter().any(|(known, ..)| *known == m) {
                continue;
            }
            let attrs = states
                .as_array()
                .into_iter()
                .flatten()
                .find(|s| s.get("entity_id").and_then(Value::as_str) == Some(m.as_str()))
                .and_then(|s| s.get("attributes"))
                .unwrap_or(&Value::Null);
            todo.extend(inner(&m, attrs));
            let text = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or("").to_string();
            let device = text(reg(&m).and_then(|r| r.get("di")));
            let names = [
                text(attrs.get("friendly_name")),
                text(reg(&m).and_then(|r| r.get("en"))),
                device_name(&device).unwrap_or_default(),
            ];
            out.push((m, text(attrs.get("device_class")), names.join(" ")));
        }
        out
    };
    let mut out: Vec<Entity> = states
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            let id = s.get("entity_id")?.as_str()?;
            let ours = id.strip_prefix("scene.").unwrap_or("");
            if !is_exposed(id) || ours.starts_with(UNDO_SCENES) {
                return None;
            }
            let attrs = s.get("attributes").cloned().unwrap_or(Value::Null);
            // list_for_display: "en" = the entity's own name, "di" = its device.
            let own = reg(id)
                .and_then(|r| r.get("en").and_then(Value::as_str))
                .filter(|n| !n.trim().is_empty());
            let dev = reg(id)
                .and_then(|r| r.get("di").and_then(Value::as_str))
                .and_then(device_name);
            let friendly = attrs
                .get("friendly_name")
                .and_then(Value::as_str)
                .filter(|n| !n.trim().is_empty());
            let (name, device) = match (own, dev) {
                (Some(n), Some(d)) if n.trim() != d => (n.trim().to_string(), d),
                (Some(n), _) => (n.trim().to_string(), String::new()),
                (None, Some(d)) => (d, String::new()),
                (None, None) => (friendly.unwrap_or(id).to_string(), String::new()),
            };
            let area_id = area_id_of(id, registry, devices);
            let mut kept = serde_json::Map::new();
            for k in KEPT_ATTRIBUTES {
                if let Some(v) = attrs.get(*k).filter(|v| !v.is_null()) {
                    kept.insert((*k).to_string(), v.clone());
                }
            }
            Some(Entity {
                entity_id: id.to_string(),
                name,
                device,
                area: area_id.as_deref().map(area_name).unwrap_or_default(),
                area_id: area_id.unwrap_or_default(),
                state: s
                    .get("state")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                device_class: attrs
                    .get("device_class")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                attributes: Value::Object(kept),
                members: attrs
                    .get("entity_id")
                    .and_then(Value::as_array)
                    .map(|v| {
                        v.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
                reach: reach(id, &attrs),
                holds: holds(id, &attrs),
            })
        })
        .collect();
    out.sort_by(|a, b| (&a.area, &a.entity_id).cmp(&(&b.area, &b.entity_id)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints() {
        assert_eq!(
            endpoint("http://ha.example:8123/").unwrap(),
            ("ha.example".into(), 8123, "/api/websocket".into())
        );
        assert!(endpoint("https://x").is_err());
    }

    #[test]
    fn answers_of_the_rest_api() {
        let r = parse_rest(
            b"HTTP/1.1 400 Bad Request\r\nContent-Length: 33\r\n\
              date: Sun, 08 Nov 2026 15:00:00 GMT\r\n\r\n{\"message\": \"Resource not found\"}",
        )
        .unwrap();
        assert_eq!((r.status, r.date), (400, Some(1_794_150_000)));
        assert_eq!(r.message(), "Resource not found");
        let r = parse_rest(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\n+01\r\n2;x\r\n00\r\n0\r\n\r\n",
        )
        .unwrap();
        assert_eq!((r.text.as_str(), r.date), ("+0100", None));
        assert_eq!(r.message(), "HTTP 200");
        for cut in [
            &b""[..],
            b"HTTP/1.1 200 OK\r\n",
            b"nonsense\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nok",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n9\r\nok",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\nok",
        ] {
            assert!(parse_rest(cut).is_err(), "{cut:?}");
        }
        assert_eq!(
            http_date("Fri, 1 Jan 2027 00:00:00 GMT"),
            Some(1_798_761_600)
        );
        for wrong in ["", "Fri, 01 anF 2027 00:00:00 GMT", "Fri, 01 Jan 2027"] {
            assert_eq!(http_date(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn rooms_with_all_their_names() {
        let areas = json!([
            {"area_id": "kitchen", "name": "Kitchen", "aliases": ["Galley", " "], "floor_id": "ground"},
            {"area_id": "attic", "name": "Attic", "floor_id": "home"},
            {"area_id": "shed", "name": "Shed", "floor_id": null}, {"name": "?"}]);
        let floors = json!([
            {"floor_id": "ground", "name": "Ground floor", "aliases": ["Downstairs"]},
            {"floor_id": "home", "name": "Home", "aliases": []}]);
        let r = rooms_from(&areas, &floors);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].names, ["Kitchen", "Galley"]);
        assert_eq!(r[0].floor, ["Ground floor", "Downstairs"]);
        // "The lights at home" is no floor.
        assert_eq!(r[1].floor, Vec::<String>::new());
        assert_eq!(r[2].floor, Vec::<String>::new());
        assert_eq!(rooms_from(&Value::Null, &Value::Null), []);
        assert_eq!(
            rooms_from(&areas, &Value::Null)[0].floor,
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_group_keeps_its_members() {
        // A Hue room or a light group: an Undo snapshots each member, not the group.
        let exposed = json!({"exposed_entities": {"light.office": {"conversation": true}}});
        let states = json!([{"entity_id": "light.office", "state": "on",
            "attributes": {"friendly_name": "Soggiorno", "entity_id": ["light.a", "light.b"]}}]);
        let e = entities_from(&exposed, &states, &json!({}), &json!([]), &json!([]));
        assert_eq!(e[0].members, ["light.a", "light.b"]);
        assert!(e[0].attributes.get("entity_id").is_none());
    }

    #[test]
    fn exposed_entities_with_areas() {
        let exposed = json!({"exposed_entities": {
            "light.kitchen": {"conversation": true},
            "cover.living": {"conversation": true},
            "lock.door": {"conversation": false}}});
        let states = json!([
            {"entity_id": "light.kitchen", "state": "on", "attributes": {"friendly_name": "Luce cucina", "brightness": 200}},
            {"entity_id": "cover.living", "state": "open", "attributes": {"friendly_name": "Tapparella", "device_class": "shutter", "current_position": 100}},
            {"entity_id": "lock.door", "state": "locked", "attributes": {}},
            {"entity_id": "sensor.x", "state": "1", "attributes": {}},
            {"entity_id": "sensor.rm4_temperature", "state": "21", "attributes": {"friendly_name": "RM4 Cucina Temperatura"}}]);
        let exposed = {
            let mut e = exposed;
            e["exposed_entities"]["sensor.rm4_temperature"] = json!({"conversation": true});
            e
        };
        let registry = json!({"entities": [{"ei": "light.kitchen", "ai": "kitchen"}, {"ei": "cover.living", "di": "d1"},
            {"ei": "sensor.rm4_temperature", "en": "Temperatura", "di": "d2"}]});
        let devices = json!([{"id": "d1", "area_id": "living", "name": "Shelly 2PM", "name_by_user": "Tapparella sala"},
            {"id": "d2", "area_id": "kitchen", "name": "RM4 Cucina"}]);
        let areas = json!([{"area_id": "kitchen", "name": "Cucina"}, {"area_id": "living", "name": "Soggiorno"}]);
        let e = entities_from(&exposed, &states, &registry, &devices, &areas);
        assert_eq!(e.len(), 3);
        assert_eq!(e[0].entity_id, "light.kitchen");
        assert_eq!(e[0].area, "Cucina");
        assert_eq!(e[0].attributes["brightness"], 200);
        assert!(e[0].members.is_empty());
        // No registry name, no device: the old friendly_name.
        assert_eq!(
            (e[0].name.as_str(), e[0].device.as_str()),
            ("Luce cucina", "")
        );
        // The entity's own name, with its device beside it.
        assert_eq!(e[1].entity_id, "sensor.rm4_temperature");
        assert_eq!(
            (e[1].name.as_str(), e[1].device.as_str()),
            ("Temperatura", "RM4 Cucina")
        );
        assert_eq!(e[1].full_name(), "RM4 Cucina Temperatura");
        // No own name: the device's, the user's name for it first.
        assert_eq!(e[2].area, "Soggiorno");
        assert_eq!(
            (e[2].name.as_str(), e[2].device.as_str()),
            ("Tapparella sala", "")
        );
        assert_eq!(e[2].device_class, "shutter");
        assert_eq!(e[2].domain(), "cover");
    }

    /// The area an entity counts in, and all a command on it reaches: what the room lock goes by.
    #[test]
    fn inside_a_room_with_all_it_reaches() {
        let ids = [
            "light.desk",
            "light.lamp",
            "light.none",
            "light.empty",
            "light.pair",
            "light.mixed",
            "light.nested",
            "light.loop_a",
            "light.loop_b",
            "light.stray",
            "light.hue",
            "light.odd",
            "media_player.kids",
            "media_player.alone",
        ];
        let exposed = {
            let mut e = json!({"exposed_entities": {}});
            for id in ids {
                e["exposed_entities"][id] = json!({"conversation": true});
            }
            e
        };
        let state = |id: &str, a: Value| json!({"entity_id": id, "state": "on", "attributes": a});
        let states = json!([
            state("light.desk", json!({})),
            state("light.lamp", json!({})),
            state("light.none", json!({})),
            state("light.empty", json!({})),
            state("light.sofa", json!({})),
            state(
                "light.pair",
                json!({"entity_id": ["light.desk", "light.lamp"]})
            ),
            state(
                "light.mixed",
                json!({"entity_id": ["light.desk", "light.sofa"]})
            ),
            // A group in the room, of a group in the room, of a light that is not.
            state(
                "light.nested",
                json!({"entity_id": ["light.pair", "light.mixed"]})
            ),
            state("light.loop_a", json!({"entity_id": ["light.loop_b"]})),
            state("light.loop_b", json!({"entity_id": ["light.loop_a"]})),
            // A member Home Assistant's registry does not know.
            state("light.stray", json!({"entity_id": ["light.yaml"]})),
            // Groups that do not say what is in them.
            state("light.hue", json!({"is_hue_group": true})),
            state("light.odd", json!({"entity_id": "light.sofa"})),
            state(
                "media_player.kids",
                json!({"group_members": ["media_player.kids", "media_player.living"]})
            ),
            state(
                "media_player.alone",
                json!({"group_members": ["media_player.alone"]})
            ),
        ]);
        let mut entries = vec![
            json!({"ei": "light.lamp", "di": "d1"}),
            json!({"ei": "light.none", "di": "d2"}),
            json!({"ei": "light.empty", "ai": ""}),
            json!({"ei": "light.sofa", "ai": "living_room", "di": "d1"}),
            json!({"ei": "media_player.living", "ai": "living_room"}),
        ];
        for id in ids {
            if !entries.iter().any(|e| e["ei"] == id) {
                entries.push(json!({"ei": id, "ai": "kids_room"}));
            }
        }
        let registry = json!({"entities": entries});
        let devices = json!([{"id": "d1", "area_id": "kids_room"}, {"id": "d2", "area_id": null}]);
        let areas = json!([{"area_id": "kids_room", "name": "Kids room"},
            {"area_id": "living_room", "name": "Living room"}]);
        let all = entities_from(&exposed, &states, &registry, &devices, &areas);
        let inside: Vec<&str> = all
            .iter()
            .filter(|e| e.inside("kids_room"))
            .map(|e| e.entity_id.as_str())
            .collect();
        assert_eq!(
            inside,
            [
                "light.desk",
                "light.lamp",
                "light.loop_a",
                "light.loop_b",
                "light.pair",
                "media_player.alone"
            ]
        );
        // No area is no room, not the same room.
        assert!(all.iter().all(|e| !e.inside("")));
        // The registries did not answer: nothing is known to be in the room.
        let all = entities_from(&exposed, &states, &Value::Null, &Value::Null, &Value::Null);
        assert_eq!(all.len(), ids.len());
        assert!(all.iter().all(|e| !e.inside("kids_room")));

        let room = |id: &str| area_from(id, &registry, &devices, &areas);
        assert_eq!(
            room("light.lamp"),
            Some(("kids_room".into(), "Kids room".into()))
        );
        assert_eq!(room("light.none"), None);
        assert_eq!(room("light.unknown"), None);
    }

    #[test]
    fn pushed_token_until_it_expires() {
        let ha = Ha::new(HaCfg {
            url: "http://ha.example:8123".into(),
            token_file: "/nonexistent/ha-token".into(),
        });
        assert!(!ha.has_token());
        ha.set_token("A1".into(), now_secs() + 600);
        assert_eq!(ha.token().unwrap(), "A1");
        ha.set_token("A0".into(), now_secs() + 10);
        assert!(ha.token().is_err());
    }

    #[test]
    fn residents_are_the_persons() {
        let states = json!([
            {"entity_id": "person.marco", "state": "home", "attributes": {"friendly_name": "Marco"}},
            {"entity_id": "light.office", "state": "on", "attributes": {"friendly_name": "Office"}},
            {"entity_id": "person.x", "state": "home", "attributes": {}}
        ]);
        assert_eq!(residents_from(&states), vec!["Marco".to_string()]);
    }
}
