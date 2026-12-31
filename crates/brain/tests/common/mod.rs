// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What the brain's integration tests share: a fake Home Assistant (its WebSocket API, with
//! entities that can be un-exposed, services that fail and a switch that takes it down; and the
//! little of its REST API that makes automations, answering as 2026.12.3 does), the
//! body's side of the control socket, and readers of the brain's events that never sleep.

#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use brain::agent::Brain;
use brain::clock::{Clock, ManualClock, SystemClock};
use brain::config::Config;
use serde_json::{Value, json};

pub type Todo = Arc<Mutex<Vec<(String, String, String)>>>;
/// Exposed entities: (entity_id, name, device_class); changeable while a test runs.
pub type Exposed = Arc<Mutex<Vec<(String, String, String)>>>;

pub fn exposed(v: &[(&str, &str, &str)]) -> Exposed {
    Arc::new(Mutex::new(
        v.iter()
            .map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string()))
            .collect(),
    ))
}

/// A calendar: (entity_id, name, `supported_features`; -1: unavailable).
pub type Calendar = (&'static str, &'static str, i64);

/// A service's name ("create") and what to do when it is called.
pub type During = (&'static str, Box<dyn FnOnce() + Send>);

/// An automation of the fake Home Assistant: made by `POST`, and changed by the tests as Home
/// Assistant (or its user) would.
#[derive(Debug, Clone, PartialEq)]
pub struct Automation {
    pub id: String,
    pub config: Value,
    /// "on", "off", "unavailable".
    pub state: String,
    pub last_triggered: Option<i64>,
    pub running: bool,
}

impl Automation {
    pub fn entity_id(&self) -> String {
        format!("automation.a_{}", self.id)
    }

    fn state(&self) -> Value {
        json!({"entity_id": self.entity_id(), "state": self.state, "attributes": {
            "id": self.id, "friendly_name": self.config["alias"], "mode": "single",
            "last_triggered": self.last_triggered.map(rfc3339),
            "current": i64::from(self.running)}})
    }
}

/// What the fake Home Assistant knows and answers.
#[derive(Default, Clone)]
pub struct Fake {
    /// `ai_task.generate_data` answers, in order; the instructions it got are kept.
    pub ai: Arc<Mutex<Vec<String>>>,
    pub asked: Arc<Mutex<Vec<String>>>,
    pub exposed: Exposed,
    pub todo: Todo,
    /// Every command received.
    pub calls: Arc<Mutex<Vec<Value>>>,
    /// Other entities in `get_states` (not exposed): (entity_id, friendly name).
    pub states: Vec<(&'static str, &'static str)>,
    /// The calendars that say what they can do. Changeable while a test runs.
    pub calendars: Arc<Mutex<Vec<Calendar>>>,
    /// The `calendar.get_events` answer (`{"calendar.x": {"events": […]}}`).
    pub calendar: Arc<Mutex<Value>>,
    /// Areas of exposed entities: (entity_id, area name).
    pub areas: Vec<(&'static str, &'static str)>,
    /// Other names of an area: (area name, alias).
    pub aliases: Vec<(&'static str, &'static str)>,
    /// The floors of the areas: (area name, floor name).
    pub floors: Vec<(&'static str, &'static str)>,
    /// Entities moved while a test runs: (entity_id, the name of its area now, "" = none).
    pub moved: Arc<Mutex<Vec<(String, String)>>>,
    /// Command types Home Assistant refuses (`success: false`).
    pub refusing: Arc<Mutex<Vec<&'static str>>>,
    /// Groups among the exposed entities: (entity_id, members).
    pub groups: Vec<(&'static str, Vec<&'static str>)>,
    /// Entities whose `call_service` fails (`success: false`).
    pub failing: Arc<Mutex<Vec<String>>>,
    /// Satellites that play something else: each refuses one announcement for every time it is
    /// here (`SatelliteBusyError`: no words, its code only).
    pub announcing: Arc<Mutex<Vec<String>>>,
    /// Home Assistant is down: every connection is dropped at once.
    pub down: Arc<AtomicBool>,
    /// Something that happens (once) while Home Assistant carries out this service.
    pub during: Arc<Mutex<Option<During>>>,
    pub automations: Arc<Mutex<Vec<Automation>>>,
    /// Every request of the REST API: "POST /api/…".
    pub rest: Arc<Mutex<Vec<String>>>,
    /// The token is of a user who is not an administrator.
    pub not_admin: Arc<AtomicBool>,
    /// `configuration.yaml` does not load `automations.yaml`: "ok", and no automation.
    pub not_loaded: Arc<AtomicBool>,
    /// New automations are born switched off.
    pub born_off: Arc<AtomicBool>,
    /// Home Assistant is still starting.
    pub starting: Arc<AtomicBool>,
    /// The next request with this method ("POST") is carried out and its answer is lost.
    pub lose: Arc<Mutex<Option<&'static str>>>,
    /// Its time zone as `+0100`; None: the device's.
    pub zone: Arc<Mutex<Option<&'static str>>>,
    /// What it worked out when it first read a template: (template, where in it) and the text.
    pub folded: Arc<Mutex<HashMap<(String, usize), String>>>,
    /// After its next answer to a request with this method, it is down.
    pub falls_after: Arc<Mutex<Option<&'static str>>>,
    /// Methods it answers with an error of its own (500), and does nothing.
    pub broken: Arc<Mutex<Vec<&'static str>>>,
    /// The clock in its HTTP answers (seconds; 0: right, as `clocks` say; [`NO_DATE`]: none).
    pub now: Arc<AtomicI64>,
    /// The clocks of the devices of this house (none: the real one). Moved one at a time by the
    /// tests: the right time is the latest.
    pub clocks: Arc<Mutex<Vec<Arc<ManualClock>>>>,
    pub logbook: Arc<Mutex<Vec<Value>>>,
}

/// [`Fake::now`]: its answers do not say what time it is.
pub const NO_DATE: i64 = -1;

impl Fake {
    fn date(&self) -> Option<i64> {
        match self.now.load(Ordering::SeqCst) {
            NO_DATE => None,
            0 => {
                let clocks = self.clocks.lock().unwrap();
                let latest = clocks.iter().map(|c| c.now_ms()).max();
                Some(latest.unwrap_or_else(|| SystemClock.now_ms()) / 1000)
            }
            t => Some(t),
        }
    }

    /// Takes an entity out of the ones exposed to the voice assistant.
    pub fn unexpose(&self, entity_id: &str) {
        self.exposed.lock().unwrap().retain(|e| e.0 != entity_id);
    }

    pub fn fail(&self, entity_id: &str) {
        self.failing.lock().unwrap().push(entity_id.to_string());
    }

    pub fn set_down(&self, down: bool) {
        self.down.store(down, Ordering::SeqCst);
    }

    /// Puts an entity in another area ("" = in none).
    pub fn move_to(&self, entity_id: &str, area: &str) {
        self.moved
            .lock()
            .unwrap()
            .push((entity_id.into(), area.into()));
    }

    /// The automations there are now.
    pub fn automations(&self) -> Vec<Automation> {
        self.automations.lock().unwrap().clone()
    }

    /// Changes the automation `id`.
    pub fn automation(&self, id: &str, change: impl FnOnce(&mut Automation)) {
        let mut all = self.automations.lock().unwrap();
        change(all.iter_mut().find(|a| a.id == id).expect("automation"));
    }

    /// The automation `id` runs at `at`, as Home Assistant's own would: a single one switches
    /// itself off at the end.
    pub fn run(&self, id: &str, at: i64) {
        let mut entity = String::new();
        let mut once = false;
        self.automation(id, |a| {
            entity = a.entity_id();
            a.last_triggered = Some(at);
            once = a.config["actions"].as_array().unwrap().len() > 1;
            if once {
                a.state = "off".into();
            }
        });
        let mut log = self.logbook.lock().unwrap();
        log.push(
            json!({"when": at as f64, "entity_id": entity, "domain": "automation",
            "message": "triggered by time", "item_id": id}),
        );
        if once {
            log.push(json!({"when": at as f64 + 0.3, "entity_id": entity, "state": "off"}));
        }
    }

    /// Where the entities are now: (entity_id, area name).
    fn placed(&self) -> Vec<(String, String)> {
        let moved = self.moved.lock().unwrap();
        self.areas
            .iter()
            .map(|(id, area)| {
                let now = moved.iter().rev().find(|(m, _)| m == id);
                (
                    id.to_string(),
                    now.map_or(area.to_string(), |(_, a)| a.clone()),
                )
            })
            .collect()
    }
}

/// "2026-11-05T17:00:00Z" for a time in seconds (UTC).
pub fn rfc3339(ts: i64) -> String {
    let days = ts.div_euclid(86400);
    let secs = ts.rem_euclid(86400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

fn ws_read(s: &mut TcpStream) -> Option<Value> {
    let mut h = [0u8; 2];
    s.read_exact(&mut h).ok()?;
    let mut len = (h[1] & 0x7f) as usize;
    if len == 126 {
        let mut b = [0u8; 2];
        s.read_exact(&mut b).ok()?;
        len = u16::from_be_bytes(b) as usize;
    } else if len == 127 {
        let mut b = [0u8; 8];
        s.read_exact(&mut b).ok()?;
        len = u64::from_be_bytes(b) as usize;
    }
    let mut mask = [0u8; 4];
    if h[1] & 0x80 != 0 {
        s.read_exact(&mut mask).ok()?;
    }
    let mut p = vec![0u8; len];
    s.read_exact(&mut p).ok()?;
    for (i, b) in p.iter_mut().enumerate() {
        *b ^= mask[i % 4];
    }
    if h[0] & 0x0f != 1 {
        return None;
    }
    serde_json::from_slice(&p).ok()
}

fn ws_send(s: &mut TcpStream, v: &Value) {
    let p = v.to_string().into_bytes();
    let mut f = vec![0x81u8];
    if p.len() < 126 {
        f.push(p.len() as u8);
    } else if p.len() < 65536 {
        f.push(126);
        f.extend_from_slice(&(p.len() as u16).to_be_bytes());
    } else {
        f.push(127);
        f.extend_from_slice(&(p.len() as u64).to_be_bytes());
    }
    f.extend_from_slice(&p);
    let _ = s.write_all(&f);
}

fn answer(f: &Fake, cmd: &Value) -> Result<Value, String> {
    f.calls.lock().unwrap().push(cmd.clone());
    if let Some(t) = cmd["type"].as_str()
        && f.refusing.lock().unwrap().contains(&t)
    {
        return Err(format!("{t} is refused"));
    }
    let user = !f.not_admin.load(Ordering::SeqCst);
    match (cmd["type"].as_str(), cmd["service"].as_str()) {
        (Some("auth/current_user"), _) => {
            return Ok(json!({"id": "u1", "name": "Alfred", "is_admin": user}));
        }
        (Some("get_config"), _) => {
            let starting = f.starting.load(Ordering::SeqCst);
            return Ok(json!({"state": if starting { "STARTING" } else { "RUNNING" }}));
        }
        // For administrators only.
        (Some("homeassistant/expose_entity/list" | "automation/config"), _) if !user => {
            return Err("Unauthorized".into());
        }
        (Some("automation/config"), _) => {
            return f
                .automations()
                .into_iter()
                .find(|a| cmd["entity_id"] == a.entity_id())
                .map(|a| json!({"config": a.config}))
                .ok_or("Entity not found".into());
        }
        (Some("logbook/get_events"), _) => {
            let since = brain::clock::parse_rfc3339(cmd["start_time"].as_str().unwrap()).unwrap();
            let ids = cmd["entity_ids"].as_array().unwrap();
            let log = f.logbook.lock().unwrap();
            return Ok(log
                .iter()
                .filter(|e| ids.contains(&e["entity_id"]))
                .filter(|e| e["when"].as_f64().unwrap() >= since as f64)
                .cloned()
                .collect());
        }
        (Some("call_service"), Some(service)) if cmd["domain"] == "automation" => {
            let mut all = f.automations.lock().unwrap();
            for a in all
                .iter_mut()
                .filter(|a| cmd["service_data"]["entity_id"] == a.entity_id())
            {
                a.state = service.trim_start_matches("turn_").into();
            }
            return Ok(json!(null));
        }
        _ => {}
    }
    let now = f
        .during
        .lock()
        .unwrap()
        .take_if(|(service, _)| cmd["service"] == *service);
    if let Some((_, act)) = now {
        act();
    }
    if cmd["type"] == "call_service"
        && let Some(id) = cmd["service_data"]["entity_id"].as_str()
        && f.failing.lock().unwrap().iter().any(|x| x == id)
    {
        return Err(format!("{id} is unavailable"));
    }
    if cmd["service"] == "announce" {
        let mut busy = f.announcing.lock().unwrap();
        let there = cmd["target"]["entity_id"][0].as_str().unwrap_or("");
        if let Some(i) = busy.iter().position(|e| e == there) {
            busy.remove(i);
            return Err(String::new());
        }
    }
    let mut t = f.todo.lock().unwrap();
    let exposed = f.exposed.lock().unwrap().clone();
    Ok(
        match (
            cmd["type"].as_str(),
            cmd["domain"].as_str(),
            cmd["service"].as_str(),
        ) {
            (Some("ai_task/preferences/get"), _, _) => {
                json!({"gen_data_entity_id": "ai_task.test"})
            }
            (Some("call_service"), Some("ai_task"), Some("generate_data")) => {
                f.asked.lock().unwrap().push(
                    cmd["service_data"]["instructions"]
                        .as_str()
                        .unwrap_or("")
                        .to_string(),
                );
                let mut q = f.ai.lock().unwrap();
                let data = if q.is_empty() {
                    String::new()
                } else {
                    q.remove(0)
                };
                json!({"response": {"data": data, "conversation_id": "c"}})
            }
            (Some("homeassistant/expose_entity/list"), _, _) => {
                let m: serde_json::Map<String, Value> = exposed
                    .iter()
                    .map(|(id, _, _)| (id.to_string(), json!({"conversation": true})))
                    .collect();
                json!({"exposed_entities": m})
            }
            (Some("get_states"), _, _) => json!(
                exposed
                    .iter()
                    .map(|(id, name, class)| {
                        let mut a = json!({"friendly_name": name, "device_class": class});
                        if let Some((_, m)) = f.groups.iter().find(|(g, _)| g == id) {
                            a["entity_id"] = json!(m);
                        }
                        json!({"entity_id": id, "state": "open", "attributes": a})
                    })
                    .chain(f.states.iter().map(|(id, name)| {
                        json!({"entity_id": id, "state": "idle",
                    "attributes": {"friendly_name": name}})
                    }))
                    .chain(
                        f.calendars
                            .lock()
                            .unwrap()
                            .iter()
                            .map(|(id, name, features)| {
                                let state = if *features < 0 { "unavailable" } else { "off" };
                                json!({"entity_id": id, "state": state, "attributes": {
                            "friendly_name": name, "supported_features": features.max(&0)}})
                            })
                    )
                    .chain(f.automations().iter().map(Automation::state))
                    .collect::<Vec<_>>()
            ),
            (Some("call_service"), Some("calendar"), Some("get_events")) => {
                json!({"context": {}, "response": f.calendar.lock().unwrap().clone()})
            }
            (Some("config/entity_registry/list_for_display"), _, _) => json!({"entities":
            f.placed().iter().map(|(id, a)| if a.is_empty() { json!({"ei": id}) } else {
                json!({"ei": id, "ai": a.to_lowercase().replace(' ', "_")}) }).collect::<Vec<_>>()}),
            (Some("config/area_registry/list"), _, _) => {
                let id = |name: &str| name.to_lowercase().replace(' ', "_");
                let aliases = |area: &str| -> Vec<&str> {
                    let of = f.aliases.iter().filter(|(a, _)| *a == area);
                    of.map(|(_, alias)| *alias).collect()
                };
                let floor = |area: &str| {
                    let on = f.floors.iter().find(|(a, _)| *a == area);
                    on.map(|(_, floor)| id(floor))
                };
                f.areas
                    .iter()
                    .map(|(_, a)| {
                        json!({"area_id": id(a), "name": a, "aliases": aliases(a),
                            "floor_id": floor(a)})
                    })
                    .collect()
            }
            (Some("config/floor_registry/list"), _, _) => f
                .floors
                .iter()
                .map(|(_, name)| {
                    json!({"floor_id": name.to_lowercase().replace(' ', "_"), "name": name,
                        "aliases": []})
                })
                .collect(),
            (Some("config/device_registry/list"), _, _) => json!([]),
            (Some("lovelace/dashboards/list"), _, _) => {
                json!([{"url_path": "dashboard-casa", "title": "Casa"}])
            }
            (Some("lovelace/config"), _, _) if cmd["url_path"].is_null() => {
                json!({"views": [{"path": "energy"}, {"title": "no path"}]})
            }
            (Some("todo/item/list"), _, _) => json!({"items": t.iter().map(|(u, s, st)|
            json!({"uid": u, "summary": s, "status": st})).collect::<Vec<_>>()}),
            (Some("call_service"), _, Some("add_item")) => {
                let n = t.len() + 1;
                t.push((
                    format!("u{n}"),
                    cmd["service_data"]["item"].as_str().unwrap().into(),
                    "needs_action".into(),
                ));
                json!(null)
            }
            (Some("call_service"), _, Some("update_item")) => {
                let uid = cmd["service_data"]["item"].as_str().unwrap();
                for i in t.iter_mut().filter(|i| i.0 == uid) {
                    i.2 = cmd["service_data"]["status"].as_str().unwrap().into();
                }
                json!(null)
            }
            (Some("call_service"), _, Some("remove_item")) => {
                let uids: Vec<String> = cmd["service_data"]["item"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_str().unwrap().to_string())
                    .collect();
                t.retain(|i| !uids.contains(&i.0));
                json!(null)
            }
            _ => json!(null),
        },
    )
}

/// A template of `{% set t = 1794150000 %}` and `{{ t | timestamp_custom('%z', true) }}`, the
/// moment also written in place of `t`. As in the real one, an expression of constants only is
/// worked out when the template is first read, and a template read once is remembered: asked again
/// it says the same, also in another time zone.
fn render(f: &Fake, template: &str) -> String {
    let zone = *f.zone.lock().unwrap();
    let offset = |at: &str| {
        let ours = brain::clock::local(at.parse().unwrap()).offset;
        let ours = brain::clock::offset_text(ours).replace(':', "");
        zone.map_or(ours, str::to_string)
    };
    let (mut out, mut t, mut rest) = (String::new(), None, template);
    while let Some(c) = rest.chars().next() {
        if let Some(set) = rest.strip_prefix("{% set t = ") {
            let (at, after) = set.split_once(" %}").unwrap();
            (t, rest) = (Some(at), after);
        } else if let Some(expression) = rest.strip_prefix("{{ ") {
            let (expression, after) = expression.split_once(" }}").unwrap();
            let (at, filter) = expression.split_once(" | ").unwrap();
            assert_eq!(filter, "timestamp_custom('%z', true)");
            if at == "t" {
                out += &offset(t.expect("t is set"));
            } else {
                let mut folded = f.folded.lock().unwrap();
                let here = (template.to_string(), rest.len());
                out += folded.entry(here).or_insert_with(|| offset(at));
            }
            rest = after;
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// The REST API: (status, body).
fn rest(f: &Fake, method: &str, path: &str, body: &str) -> (u16, String) {
    f.rest.lock().unwrap().push(format!("{method} {path}"));
    let not_found = json!({"message": "Resource not found"}).to_string();
    if path == "/api/" {
        return (200, json!({"message": "API running."}).to_string());
    }
    if f.not_admin.load(Ordering::SeqCst) {
        return (401, "401: Unauthorized".into());
    }
    if f.broken.lock().unwrap().contains(&method) {
        return (500, "500: Internal Server Error".into());
    }
    let body: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    if path == "/api/template" {
        return (200, render(f, body["template"].as_str().unwrap()));
    }
    let Some(id) = path.strip_prefix("/api/config/automation/config/") else {
        return (404, "404: Not Found".into());
    };
    let mut all = f.automations.lock().unwrap();
    let there = all.iter().position(|a| a.id == id);
    match (method, there) {
        ("GET", Some(i)) => (200, all[i].config.to_string()),
        ("GET", None) => (404, not_found),
        ("DELETE", Some(i)) => {
            all.remove(i);
            (200, json!({"result": "ok"}).to_string())
        }
        ("DELETE", None) => (400, not_found),
        ("POST", None) => {
            if !f.not_loaded.load(Ordering::SeqCst) {
                let off = f.born_off.load(Ordering::SeqCst);
                all.push(Automation {
                    id: id.into(),
                    config: body,
                    state: if off { "off" } else { "on" }.into(),
                    last_triggered: None,
                    running: false,
                });
            }
            (200, json!({"result": "ok"}).to_string())
        }
        // An id is used once.
        ("POST", Some(_)) => panic!("{id} is there already"),
        _ => (405, "405: Method Not Allowed".into()),
    }
}

fn serve_rest(f: &Fake, s: &mut TcpStream, head: &str, mut body: Vec<u8>) {
    let mut line = head.lines().next().unwrap().split(' ');
    let (method, path) = (line.next().unwrap(), line.next().unwrap());
    assert!(head.contains("Authorization: Bearer t\r\n"), "{head}");
    let length: usize = head
        .lines()
        .find_map(|l| l.strip_prefix("Content-Length: "))
        .map_or(0, |n| n.parse().unwrap());
    while body.len() < length {
        let mut b = [0u8; 512];
        match s.read(&mut b) {
            Ok(n) if n > 0 => body.extend_from_slice(&b[..n]),
            _ => return,
        }
    }
    let (status, text) = rest(f, method, path, &String::from_utf8(body).unwrap());
    if f.lose.lock().unwrap().take_if(|m| *m == method).is_some() {
        return;
    }
    let date = f
        .date()
        .map_or(String::new(), |t| format!("Date: {}\r\n", http_date(t)));
    let _ = write!(
        s,
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         {date}\r\n{text}",
        text.len()
    );
    let falls = f.falls_after.lock().unwrap().take_if(|m| *m == method);
    if falls.is_some() {
        f.set_down(true);
    }
}

/// "Sun, 08 Nov 2026 15:00:00 GMT" (the day of the week is not looked at).
fn http_date(ts: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let t = rfc3339(ts);
    let month: usize = t[5..7].parse().unwrap();
    format!(
        "Sun, {} {} {} {} GMT",
        &t[8..10],
        MONTHS[month - 1],
        &t[..4],
        &t[11..19]
    )
}

/// A fake Home Assistant: any number of commands on each connection, answered in order.
pub fn fake_ha(f: Fake) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for c in l.incoming() {
            let Ok(mut s) = c else { break };
            if f.down.load(Ordering::SeqCst) {
                drop(s);
                continue;
            }
            let f = f.clone();
            std::thread::spawn(move || {
                let mut req = Vec::new();
                while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                    let mut b = [0u8; 512];
                    let n = s.read(&mut b).unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    req.extend_from_slice(&b[..n]);
                }
                let end = req.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
                let body = req.split_off(end);
                let head = String::from_utf8(req).unwrap();
                if !head.contains("/api/websocket ") {
                    return serve_rest(&f, &mut s, &head, body);
                }
                let _ = s.write_all(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n");
                ws_send(&mut s, &json!({"type": "auth_required"}));
                if ws_read(&mut s).is_none() {
                    return;
                }
                ws_send(&mut s, &json!({"type": "auth_ok"}));
                while let Some(cmd) = ws_read(&mut s) {
                    let reply = match answer(&f, &cmd) {
                        Ok(result) => {
                            json!({"id": cmd["id"], "type": "result", "success": true, "result": result})
                        }
                        Err(e) => json!({"id": cmd["id"], "type": "result", "success": false,
                            "error": {"code": "home_assistant_error", "message": e}}),
                    };
                    ws_send(&mut s, &reply);
                }
            });
        }
    });
    url
}

pub fn setup(name: &str, ha_url: &str) -> (Config, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "home-companion-brain-test-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let tok = dir.join("tok");
    std::fs::write(&tok, "t\n").unwrap();
    let mut c = Config {
        character_dir: concat!(env!("CARGO_MANIFEST_DIR"), "/../../characters/alfred").into(),
        ..Config::default()
    };
    c.home_assistant.url = ha_url.into();
    c.home_assistant.token_file = tok.to_string_lossy().into();
    c.memory.dir = dir.join("mem").to_string_lossy().into();
    (c, dir)
}

pub fn tool(b: &Brain, name: &str, args: Value) -> (Value, bool) {
    b.mcp_call(name, &args)
}

/// The services Home Assistant was asked for: "domain.service entity_id".
pub fn services(f: &Fake) -> Vec<String> {
    f.calls
        .lock()
        .unwrap()
        .iter()
        .filter(|c| c["type"] == "call_service")
        .map(|c| {
            format!(
                "{}.{} {}",
                c["domain"].as_str().unwrap(),
                c["service"].as_str().unwrap(),
                c["service_data"]["entity_id"].as_str().unwrap_or("")
            )
        })
        .collect()
}

/// The body's side of the control socket: a `subscribe` connection reading the brain's events.
pub struct Screen {
    r: std::io::BufReader<UnixStream>,
}

impl Screen {
    pub fn connect(b: &Arc<Brain>, dir: &std::path::Path) -> Screen {
        let hub = Arc::new(brain::control::Hub::default());
        b.set_hub(hub.clone());
        let path = dir.join("c.sock").to_string_lossy().to_string();
        brain::control::start(b.clone(), hub.clone(), &path).unwrap();
        let mut s = UnixStream::connect(&path).unwrap();
        s.write_all(b"{\"cmd\":\"subscribe\"}\n").unwrap();
        s.set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let mut r = std::io::BufReader::new(s);
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        assert!(line.contains("\"ok\":true"), "{line}");
        // The connection joins the hub after the replay: wait for it.
        for _ in 0..100 {
            if hub.subscribers() > 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(hub.subscribers(), 1);
        Screen { r }
    }

    /// The next event named `name` (others are skipped); panics after 5 s.
    pub fn event(&mut self, name: &str) -> Value {
        loop {
            let mut line = String::new();
            assert!(
                self.r.read_line(&mut line).unwrap() > 0,
                "closed while waiting for {name}"
            );
            let v: Value = serde_json::from_str(line.trim()).unwrap();
            if v["event"] == name {
                return v;
            }
        }
    }
}

/// A subscriber added straight to a hub: what the brain broadcast is read at once, without
/// waiting (the brain writes its events before the call that caused them returns).
pub struct Events {
    s: UnixStream,
    pending: Vec<u8>,
}

impl Events {
    pub fn join(hub: &brain::control::Hub) -> Events {
        let (mine, theirs) = UnixStream::pair().unwrap();
        hub.add_subscriber(theirs);
        mine.set_nonblocking(true).unwrap();
        Events {
            s: mine,
            pending: Vec::new(),
        }
    }

    /// Every event received since the last call (none: empty).
    pub fn drain(&mut self) -> Vec<Value> {
        let mut b = [0u8; 4096];
        loop {
            match self.s.read(&mut b) {
                Ok(0) => break,
                Ok(n) => self.pending.extend_from_slice(&b[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => panic!("events: {e}"),
            }
        }
        let mut out = Vec::new();
        while let Some(i) = self.pending.iter().position(|c| *c == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=i).collect();
            out.push(serde_json::from_slice(&line).unwrap());
        }
        out
    }
}
