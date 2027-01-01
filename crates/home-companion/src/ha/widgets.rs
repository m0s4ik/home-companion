// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Home Assistant's data for the home's widget: the sensors chosen from the browser panel, what
//! to check (doors and windows open, batteries low), what a chosen media player plays, who is
//! home. Pure: the hub (hub.rs) asks and subscribes on its connection, this file reads.
//!
//! - **The catalogue** ([`parse_catalog`]): `get_states`, read at each connection, every six
//!   hours and when the panel opens its widget section (once a minute at most). Only the
//!   entities of a few domains are kept, and of each only its id, name, unit and classes, read
//!   through a struct of those fields (never the whole answer as a JSON value: a big
//!   installation's answer is megabytes, issue #1).
//! - **One subscription** (`subscribe_entities` with `entity_ids`) for every entity the widget
//!   needs ([`wanted`]): the compact format `{"a": {id: {"s", "a"}}, "c": {id: {"+", "-"}},
//!   "r": [id]}` is read by [`States::apply`]; when the set changes, the old subscription is
//!   dropped (`unsubscribe_events`) and a new one made.
//! - [`view`] turns the states into the widget's rows.
//!
//! Nothing here names a room or an entity: the user's choices come from settings.toml.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::ui::widgets::{CheckRow, Person, Place, Playing};

/// Sensors at most, people at most, entities to check at most.
pub const MAX_SENSORS: usize = 8;
pub const MAX_PEOPLE: usize = 8;
pub const MAX_CHECK: usize = 96;
/// A battery under this (percent) is to check.
pub const LOW_BATTERY: f64 = 20.0;
/// The `binary_sensor` classes that are an opening.
pub const OPENINGS: [&str; 4] = ["door", "window", "opening", "garage_door"];

/// What the catalogue keeps of an entity.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Entity {
    pub id: String,
    /// The friendly name (the id without one), cleaned.
    pub name: String,
    pub unit: String,
    pub device_class: String,
    /// Has long-term statistics (`state_class`).
    pub statistics: bool,
}

impl Entity {
    pub fn domain(&self) -> &str {
        self.id.split('.').next().unwrap_or("")
    }

    /// A number the sensors' page can show: a `sensor` whose state is a number, or an
    /// `input_number`.
    pub fn numeric(&self) -> bool {
        matches!(self.domain(), "sensor" | "input_number")
    }

    pub fn opening(&self) -> bool {
        self.domain() == "binary_sensor" && OPENINGS.contains(&self.device_class.as_str())
    }

    pub fn battery(&self) -> bool {
        self.domain() == "sensor" && self.device_class == "battery" && self.unit == "%"
    }
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    result: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    entity_id: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    attributes: Attrs,
}

#[derive(Deserialize, Default)]
struct Attrs {
    #[serde(default)]
    friendly_name: Option<String>,
    #[serde(default)]
    unit_of_measurement: Option<String>,
    #[serde(default)]
    device_class: Option<String>,
    #[serde(default)]
    state_class: Option<String>,
    /// A group's members.
    #[serde(default)]
    entity_id: Value,
}

/// The members in an `entity_id` attribute (a scene's are what it sets: it is no group).
fn members(id: &str, list: Option<&Value>) -> Vec<String> {
    if !safety::is_group(id) {
        return Vec::new();
    }
    let list = list.and_then(Value::as_array).into_iter().flatten();
    list.filter_map(Value::as_str).map(str::to_string).collect()
}

/// The domains the widget and the board's tiles may ever show; anything else (locks, alarms,
/// trackers, cameras…) never enters the catalogue, so it can never reach the browser panel
/// either. Of these, an entity the gates never allow (a garage door, a gate, a relay named so:
/// [`safety::SafetyCfg::entity_gate`]) stays out too.
pub const DOMAINS: [&str; 18] = [
    "sensor",
    "input_number",
    "binary_sensor",
    "media_player",
    "person",
    "light",
    "switch",
    "fan",
    "input_boolean",
    "automation",
    "scene",
    "script",
    "button",
    "input_button",
    "cover",
    "valve",
    "number",
    "climate",
];

/// A `get_states` answer (its text) → the catalogue, by name. A sensor counts only when its
/// state is a number (or unavailable now); what the gates never allow is left out.
#[cfg(test)]
pub fn parse_catalog(text: &str) -> Result<Vec<Entity>, String> {
    read_catalog(text).map(|(c, _)| c)
}

/// The catalogue ([`parse_catalog`]), and all that the gates never allow: by what it is, or a
/// group that holds such a thing (groups of groups too).
pub fn read_catalog(text: &str) -> Result<(Vec<Entity>, HashSet<String>), String> {
    let a: Answer = serde_json::from_str(text).map_err(|e| format!("get_states: {e}"))?;
    if !a.success {
        return Err("get_states refused".into());
    }
    let gates = safety::SafetyCfg::default();
    let mut barred: HashSet<String> = HashSet::new();
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for r in &a.result {
        let text = |s: &Option<String>| s.clone().unwrap_or_default();
        let (class, name) = (
            text(&r.attributes.device_class),
            text(&r.attributes.friendly_name),
        );
        if gates.entity_gate(&r.entity_id, &class, &name) == safety::Gate::Never {
            barred.insert(r.entity_id.clone());
        }
        let m = members(&r.entity_id, Some(&r.attributes.entity_id));
        if !m.is_empty() {
            groups.push((r.entity_id.clone(), m));
        }
    }
    // Until no more groups are: each round goes one group deeper.
    loop {
        let before = barred.len();
        for (id, m) in &groups {
            if m.iter().any(|m| barred_member(m, &barred, &gates)) {
                barred.insert(id.clone());
            }
        }
        if barred.len() == before {
            break;
        }
    }
    let mut out: Vec<Entity> = a
        .result
        .into_iter()
        .filter(|r| DOMAINS.contains(&r.entity_id.split('.').next().unwrap_or("")))
        .filter_map(|r| {
            let e = Entity {
                name: crate::feeds::clean_name(
                    r.attributes
                        .friendly_name
                        .as_deref()
                        .unwrap_or(&r.entity_id),
                ),
                unit: crate::feeds::clean_name(
                    r.attributes.unit_of_measurement.as_deref().unwrap_or(""),
                ),
                device_class: r.attributes.device_class.unwrap_or_default(),
                statistics: r.attributes.state_class.is_some(),
                id: r.entity_id,
            };
            let ok = match e.domain() {
                "sensor" => {
                    r.state.parse::<f64>().is_ok() || super::weather::is_unavailable(&r.state)
                }
                _ => !barred.contains(&e.id),
            };
            ok.then_some(e)
        })
        .collect();
    out.sort_by_key(|e| e.name.to_lowercase());
    Ok((out, barred))
}

/// A group's member that is never controlled: known so, or so by its id alone.
fn barred_member(id: &str, barred: &HashSet<String>, gates: &safety::SafetyCfg) -> bool {
    barred.contains(id) || gates.entity_gate(id, "", "") == safety::Gate::Never
}

/// The `get_states` request.
pub fn catalog_request(id: u64) -> String {
    json!({"id": id, "type": "get_states"}).to_string()
}

/// What the widget asks of Home Assistant (settings.toml `[widgets]`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Want {
    pub sensors: Vec<String>,
    /// The media player shown ("" none).
    pub player: String,
    /// The people shown (none chosen: nobody); None: who is home is off.
    pub people: Option<Vec<String>>,
    /// What to check: openings, batteries (each may be off).
    pub openings: bool,
    pub batteries: bool,
    /// The board's tiles' entities (ui/board.rs: at most [`crate::ui::board::MAX_ENTITIES`]),
    /// those whose day is drawn (a wide `sensor` tile), and the services the tiles' "Advanced"
    /// set by hand: (entity id, "domain.service"), the only calls outside the closed list.
    pub tiles: Vec<String>,
    pub tile_curves: Vec<String>,
    pub advanced: Vec<(String, String)>,
}

/// Every entity the widget needs now, sorted (the subscription's `entity_ids`).
pub fn wanted(w: &Want, catalog: &[Entity]) -> Vec<String> {
    // Every sensors' page's (each holds at most MAX_SENSORS).
    let most = MAX_SENSORS * crate::ui::widgets::MAX_SAME as usize;
    let mut out: Vec<String> = w.sensors.iter().take(most).cloned().collect();
    if !w.player.is_empty() {
        out.push(w.player.clone());
    }
    if let Some(p) = &w.people {
        out.extend(p.iter().take(MAX_PEOPLE).cloned());
    }
    let check: Vec<String> = catalog
        .iter()
        .filter(|e| (w.openings && e.opening()) || (w.batteries && e.battery()))
        .map(|e| e.id.clone())
        .collect();
    if check.len() > MAX_CHECK {
        log::info!(event = "ha_widgets"; "to check: {} entities, the first {MAX_CHECK} by name", check.len());
    }
    out.extend(check.into_iter().take(MAX_CHECK));
    out.extend(w.tiles.iter().take(crate::ui::board::MAX_ENTITIES).cloned());
    out.sort();
    out.dedup();
    out
}

/// The subscription of `ids`.
pub fn subscribe(id: u64, ids: &[String]) -> String {
    json!({"id": id, "type": "subscribe_entities", "entity_ids": ids}).to_string()
}

pub fn unsubscribe(id: u64, subscription: u64) -> String {
    json!({"id": id, "type": "unsubscribe_events", "subscription": subscription}).to_string()
}

/// An entity's state as the widget and the board's tiles need it: of the attributes only these.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct State {
    pub state: String,
    pub name: String,
    pub unit: String,
    pub title: String,
    pub artist: String,
    pub device_class: String,
    /// `brightness` (0-255), `volume_level` (0-1), `current_position` (0-100), `percentage`
    /// (0-100), and an input number's `min`, `max`, `step`.
    pub brightness: Option<f64>,
    pub volume: Option<f64>,
    pub position: Option<f64>,
    pub percentage: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    /// What the entity can do (`supported_features`, its domain's bits).
    pub features: Option<f64>,
    /// A light's white now, its warmest and its coldest (`color_temp_kelvin` and its min and
    /// max), and its colour's hue (0-360, of `hs_color`).
    pub kelvin: Option<f64>,
    pub kelvin_min: Option<f64>,
    pub kelvin_max: Option<f64>,
    pub hue: Option<f64>,
    pub light: LightModes,
    /// A thermostat's target, its reading, the target's range and step (`temperature`,
    /// `current_temperature`, `min_temp`, `max_temp`, `target_temp_step`).
    pub target: Option<f64>,
    pub current: Option<f64>,
    pub target_min: Option<f64>,
    pub target_max: Option<f64>,
    pub target_step: Option<f64>,
    /// A group's members (`entity_id`); one of them is never controlled, so neither is the group
    /// ([`States::bar_groups`]).
    pub members: Vec<String>,
    pub barred: bool,
}

/// What a light can do (`supported_color_modes`) and does (`color_mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LightModes {
    pub dims: bool,
    /// It has whites from warm to cold; it has colours.
    pub white: bool,
    pub colour: bool,
    /// A colour is on now, not a white (whose hue Home Assistant tells too).
    pub coloured: bool,
}

/// A colour mode that is a colour.
fn is_colour(mode: &str) -> bool {
    matches!(mode, "hs" | "xy" | "rgb" | "rgbw" | "rgbww")
}

/// The attributes of a light's colours in `a` into `st`: only those present (null: gone).
fn read_light(st: &mut State, a: &Value) {
    if let Some(v) = a.get("supported_color_modes") {
        let modes: Vec<&str> = v
            .as_array()
            .map(|l| l.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        st.light.dims = modes.iter().any(|m| !matches!(*m, "onoff" | "unknown"));
        st.light.white = modes.contains(&"color_temp");
        st.light.colour = modes.iter().any(|m| is_colour(m));
    }
    if let Some(v) = a.get("color_mode") {
        st.light.coloured = v.as_str().is_some_and(is_colour);
    }
    if let Some(v) = a.get("hs_color") {
        st.hue = v.get(0).and_then(Value::as_f64).filter(|h| h.is_finite());
    }
}

/// The numeric attributes kept (attribute → field).
fn number_slot<'a>(st: &'a mut State, key: &str) -> Option<&'a mut Option<f64>> {
    Some(match key {
        "brightness" => &mut st.brightness,
        "volume_level" => &mut st.volume,
        "current_position" => &mut st.position,
        "percentage" => &mut st.percentage,
        "min" => &mut st.min,
        "max" => &mut st.max,
        "step" => &mut st.step,
        "supported_features" => &mut st.features,
        "color_temp_kelvin" => &mut st.kelvin,
        "min_color_temp_kelvin" => &mut st.kelvin_min,
        "max_color_temp_kelvin" => &mut st.kelvin_max,
        "temperature" => &mut st.target,
        "current_temperature" => &mut st.current,
        "min_temp" => &mut st.target_min,
        "max_temp" => &mut st.target_max,
        "target_temp_step" => &mut st.target_step,
        _ => return None,
    })
}

const NUMBERS: [&str; 16] = [
    "brightness",
    "volume_level",
    "current_position",
    "percentage",
    "min",
    "max",
    "step",
    "supported_features",
    "color_temp_kelvin",
    "min_color_temp_kelvin",
    "max_color_temp_kelvin",
    "temperature",
    "current_temperature",
    "min_temp",
    "max_temp",
    "target_temp_step",
];

/// The numeric attributes of `a` (an attributes object) into `st`: only those present.
fn read_numbers(st: &mut State, a: &Value) {
    for k in NUMBERS {
        if let Some(v) = a.get(k) {
            let n = v.as_f64().filter(|n| n.is_finite());
            if let Some(slot) = number_slot(st, k) {
                *slot = n;
            }
        }
    }
}

/// The states of the subscribed entities.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct States {
    pub by_id: HashMap<String, State>,
}

fn attr(a: &Value, k: &str) -> Option<String> {
    a.get(k)
        .and_then(Value::as_str)
        .map(crate::feeds::clean_name)
}

impl States {
    /// Marks the groups that hold something never controlled: `barred` is the catalogue's
    /// ([`read_catalog`]); without it, a member's id and its state here still tell.
    pub fn bar_groups(&mut self, barred: &HashSet<String>) {
        // Most homes have no group here.
        if self
            .by_id
            .values()
            .all(|s| s.members.is_empty() && !s.barred)
        {
            return;
        }
        let gates = safety::SafetyCfg::default();
        let here: HashSet<String> = self
            .by_id
            .iter()
            .filter(|(id, s)| {
                gates.entity_gate(id, &s.device_class, &s.name) == safety::Gate::Never
            })
            .map(|(id, _)| id.clone())
            .collect();
        for (id, s) in &mut self.by_id {
            let member = |m: &String| here.contains(m) || barred_member(m, barred, &gates);
            s.barred =
                !s.members.is_empty() && (barred.contains(id) || s.members.iter().any(member));
        }
    }

    /// An event of the subscription; true when something changed (only the entities named are
    /// touched; nothing is copied).
    pub fn apply(&mut self, ev: &Value) -> bool {
        let mut changed = false;
        if let Some(all) = ev.get("a").and_then(Value::as_object) {
            for (id, e) in all {
                let a = e.get("a").cloned().unwrap_or(Value::Null);
                let mut new = State {
                    state: e.get("s").and_then(Value::as_str).unwrap_or("").into(),
                    name: attr(&a, "friendly_name").unwrap_or_default(),
                    unit: attr(&a, "unit_of_measurement").unwrap_or_default(),
                    title: attr(&a, "media_title").unwrap_or_default(),
                    artist: attr(&a, "media_artist").unwrap_or_default(),
                    device_class: attr(&a, "device_class").unwrap_or_default(),
                    members: members(id, a.get("entity_id")),
                    barred: self.by_id.get(id).is_some_and(|s| s.barred),
                    ..Default::default()
                };
                read_numbers(&mut new, &a);
                read_light(&mut new, &a);
                if self.by_id.get(id) != Some(&new) {
                    self.by_id.insert(id.clone(), new);
                    changed = true;
                }
            }
        }
        if let Some(changes) = ev.get("c").and_then(Value::as_object) {
            for (id, c) in changes {
                let st = self.by_id.entry(id.clone()).or_default();
                let before = st.clone();
                if let Some(plus) = c.get("+") {
                    if let Some(s) = plus.get("s").and_then(Value::as_str) {
                        st.state = s.into();
                    }
                    if let Some(a) = plus.get("a") {
                        if let Some(v) = attr(a, "friendly_name") {
                            st.name = v;
                        }
                        if let Some(v) = attr(a, "unit_of_measurement") {
                            st.unit = v;
                        }
                        if let Some(v) = attr(a, "media_title") {
                            st.title = v;
                        }
                        if let Some(v) = attr(a, "media_artist") {
                            st.artist = v;
                        }
                        if let Some(v) = attr(a, "device_class") {
                            st.device_class = v;
                        }
                        if let Some(v) = a.get("entity_id") {
                            st.members = members(id, Some(v));
                        }
                        read_numbers(st, a);
                        read_light(st, a);
                    }
                }
                if let Some(gone) = c.pointer("/-/a").and_then(Value::as_array) {
                    for k in gone.iter().filter_map(Value::as_str) {
                        match k {
                            "media_title" => st.title.clear(),
                            "media_artist" => st.artist.clear(),
                            "device_class" => st.device_class.clear(),
                            "entity_id" => st.members.clear(),
                            "hs_color" => st.hue = None,
                            "color_mode" => st.light.coloured = false,
                            "supported_color_modes" => st.light = LightModes::default(),
                            k => {
                                if let Some(slot) = number_slot(st, k) {
                                    *slot = None;
                                }
                            }
                        }
                    }
                }
                changed |= *st != before;
            }
        }
        if let Some(r) = ev.get("r").and_then(Value::as_array) {
            for id in r.iter().filter_map(Value::as_str) {
                changed |= self.by_id.remove(id).is_some();
            }
        }
        changed
    }
}

/// A sensor's value now.
#[derive(Debug, Clone, PartialEq)]
pub struct SensorNow {
    pub id: String,
    pub name: String,
    pub value: f64,
    /// Digits after the separator, as Home Assistant wrote the state.
    pub decimals: u8,
    pub unit: String,
}

/// The widget's data from Home Assistant.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WidgetsData {
    pub sensors: Vec<SensorNow>,
    pub check: Vec<CheckRow>,
    pub playing: Option<Playing>,
    pub people: Vec<Person>,
}

/// The digits after the separator of a state ("21.50" → 2).
fn decimals_of(state: &str) -> u8 {
    state
        .split_once('.')
        .map_or(0, |(_, f)| f.len().min(4) as u8)
}

/// The states as the widget's rows: the chosen sensors in their order (those with a number);
/// the openings open and the batteries under 20%; the player while it plays; the people.
pub fn view(w: &Want, catalog: &[Entity], s: &States) -> WidgetsData {
    let name = |id: &str, st: &State| {
        if !st.name.is_empty() {
            return st.name.clone();
        }
        catalog
            .iter()
            .find(|e| e.id == id)
            .map_or_else(|| id.to_string(), |e| e.name.clone())
    };
    let sensors = w
        .sensors
        .iter()
        .filter_map(|id| {
            let st = s.by_id.get(id)?;
            let value: f64 = st
                .state
                .trim()
                .parse()
                .ok()
                .filter(|v: &f64| v.is_finite())?;
            let unit = if st.unit.is_empty() {
                catalog
                    .iter()
                    .find(|e| e.id == *id)
                    .map(|e| e.unit.clone())
                    .unwrap_or_default()
            } else {
                st.unit.clone()
            };
            Some(SensorNow {
                id: id.clone(),
                name: name(id, st),
                value,
                decimals: decimals_of(&st.state),
                unit,
            })
        })
        .collect();
    let mut check: Vec<CheckRow> = Vec::new();
    for e in catalog {
        let Some(st) = s.by_id.get(&e.id) else {
            continue;
        };
        if w.openings && e.opening() && st.state == "on" {
            check.push(CheckRow {
                name: name(&e.id, st),
                battery: None,
            });
        } else if w.batteries
            && e.battery()
            && let Ok(p) = st.state.parse::<f64>()
            && p < LOW_BATTERY
        {
            check.push(CheckRow {
                name: name(&e.id, st),
                battery: Some(p.clamp(0.0, 100.0).round() as u8),
            });
        }
    }
    let playing = (!w.player.is_empty())
        .then(|| s.by_id.get(&w.player))
        .flatten()
        .filter(|st| st.state == "playing" && !st.title.is_empty())
        .map(|st| Playing {
            title: st.title.clone(),
            artist: st.artist.clone(),
            player: name(&w.player, st),
        });
    let people = match &w.people {
        None => Vec::new(),
        Some(chosen) => chosen
            .iter()
            .take(MAX_PEOPLE)
            .filter_map(|id| {
                let st = s.by_id.get(id)?;
                let place = match st.state.as_str() {
                    "home" => Place::Home,
                    "not_home" => Place::Away,
                    s if super::weather::is_unavailable(s) || s.is_empty() => return None,
                    zone => Place::Zone(crate::feeds::clean_name(zone)),
                };
                Some(Person {
                    name: name(id, st),
                    place,
                })
            })
            .collect(),
    };
    WidgetsData {
        sensors,
        check,
        playing,
        people,
    }
}

/// The catalogue's entities for a search from the browser panel: those of the role whose name
/// or id holds every word of `q`, by name, at most six.
pub fn search(catalog: &[Entity], role: crate::feeds::What, q: &str) -> Vec<crate::feeds::Found> {
    use crate::feeds::{Choice, Found, Hit, What};
    let words: Vec<String> = q.split_whitespace().map(str::to_lowercase).collect();
    catalog
        .iter()
        .filter(|e| match role {
            What::Sensor => e.numeric(),
            What::Player => e.domain() == "media_player",
            What::Person => e.domain() == "person",
            What::Tile(kind) => crate::ui::board::offered(kind, e),
            _ => false,
        })
        .filter(|e| {
            let hay = format!("{} {}", e.name.to_lowercase(), e.id);
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .take(crate::feeds::MAX_HITS)
        .map(|e| Found {
            hit: Hit {
                key: e.id.clone(),
                name: e.name.clone(),
                detail: if e.unit.is_empty() {
                    e.id.clone()
                } else {
                    format!("{} · {}", e.id, e.unit)
                },
            },
            choice: Choice::Entity(e.id.clone()),
        })
        .collect()
}

/// A sensor's last day.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    /// At most 32 points.
    pub points: Vec<f32>,
    /// The first value of the day (the change is against it), the lowest, the highest.
    pub first: f64,
    pub low: f64,
    pub high: f64,
}

/// An answer this big is not read (a sensor that changes every second): no curve.
pub const MAX_HISTORY: usize = 1 << 20;

/// The request for a sensor's last 24 hours: its 5-minute statistics when it has them, else its
/// history (numbers only, no attributes). `start` is RFC 3339.
pub fn curve_request(id: u64, entity: &str, statistics: bool, start: &str) -> String {
    if statistics {
        json!({"id": id, "type": "recorder/statistics_during_period", "start_time": start,
               "statistic_ids": [entity], "period": "5minute", "types": ["mean", "state"]})
        .to_string()
    } else {
        json!({"id": id, "type": "history/history_during_period", "start_time": start,
               "entity_ids": [entity], "minimal_response": true, "no_attributes": true,
               "significant_changes_only": false})
        .to_string()
    }
}

/// An answer to [`curve_request`] (its text) → the curve; None without two numbers.
pub fn parse_curve(text: &str, entity: &str) -> Option<Curve> {
    if text.len() > MAX_HISTORY {
        return None;
    }
    let v: Value = serde_json::from_str(text).ok()?;
    let rows = v.get("result")?.get(entity)?.as_array()?;
    let values: Vec<f64> = rows
        .iter()
        .filter_map(|r| {
            let x = r
                .get("mean")
                .or_else(|| r.get("state"))
                .or_else(|| r.get("s"))?;
            match x {
                Value::Number(n) => n.as_f64(),
                Value::String(s) => s.trim().parse().ok(),
                _ => None,
            }
        })
        .filter(|x: &f64| x.is_finite())
        .collect();
    if values.len() < 2 {
        return None;
    }
    let low = values.iter().copied().fold(f64::INFINITY, f64::min);
    let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    Some(Curve {
        points: crate::ui::widgets::downsample(&values, crate::ui::widgets::CURVE_POINTS),
        first: values[0],
        low,
        high,
    })
}

/// "2026-11-19T14:25:00Z" for a unix time.
pub fn rfc3339(t: i64) -> String {
    let days = t.div_euclid(86400);
    let s = t.rem_euclid(86400);
    let (y, m, d) = crate::logger::civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        s / 3600,
        s % 3600 / 60,
        s % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures/ha")
                .join(name),
        )
        .unwrap()
    }

    /// A group with a garage door in it, or in a group in it, is never controlled: out of the
    /// catalogue, and marked among the states.
    #[test]
    fn a_group_that_holds_a_garage_door() {
        let e = |id: &str, a: Value| json!({"entity_id": id, "state": "open", "attributes": a});
        let text = json!({"id": 1, "type": "result", "success": true, "result": [
            e("cover.outer", json!({"entity_id": ["cover.inner"]})),
            e("cover.inner", json!({"entity_id": ["cover.a", "cover.b"]})),
            e("cover.a", json!({"device_class": "shutter"})),
            e("cover.b", json!({"device_class": "garage"})),
            e("cover.shutters", json!({"entity_id": ["cover.a", "cover.shutters"]})),
            e("switch.all", json!({"entity_id": ["switch.garage"]})),
            e("scene.night", json!({"entity_id": ["cover.b"]})),
            e("light.odd", json!({"entity_id": "light.a"})),
        ]})
        .to_string();
        let (c, barred) = read_catalog(&text).unwrap();
        let mut ids: Vec<&str> = c.iter().map(|e| e.id.as_str()).collect();
        ids.sort_unstable();
        assert_eq!(
            ids,
            ["cover.a", "cover.shutters", "light.odd", "scene.night"]
        );
        let mut s = States::default();
        s.apply(&json!({"a": {
            "cover.outer": {"s": "open", "a": {"entity_id": ["cover.inner"]}},
            "cover.shutters": {"s": "open", "a": {"entity_id": ["cover.a"]}},
            "cover.by_name": {"s": "open", "a": {"entity_id": ["cover.garage_door"]}},
            "scene.night": {"s": "x", "a": {"entity_id": ["cover.b"]}},
        }}));
        let marked = |s: &States| {
            let mut v: Vec<String> = s
                .by_id
                .iter()
                .filter(|(_, s)| s.barred)
                .map(|(id, _)| id.clone())
                .collect();
            v.sort_unstable();
            v
        };
        s.bar_groups(&HashSet::new());
        assert_eq!(
            marked(&s),
            ["cover.by_name"],
            "without the catalogue: by id"
        );
        s.bar_groups(&barred);
        assert_eq!(marked(&s), ["cover.by_name", "cover.outer"]);
        // A member more, then the garage door gone.
        s.apply(
            &json!({"c": {"cover.shutters": {"+": {"a": {"entity_id": ["cover.a", "cover.b"]}}},
            "cover.by_name": {"-": {"a": ["entity_id"]}}}}),
        );
        s.bar_groups(&barred);
        assert_eq!(marked(&s), ["cover.outer", "cover.shutters"]);
    }

    #[test]
    fn the_catalogue_keeps_only_what_the_widget_may_show() {
        let c = parse_catalog(&fixture("widgets-get-states.json")).unwrap();
        let ids: Vec<&str> = c.iter().map(|e| e.id.as_str()).collect();
        for gone in [
            "lock.front",
            "alarm_control_panel.house",
            "device_tracker.phone_one",
            "sensor.status_text",
            "camera.garden",
            // Never controlled: a garage door by its class, a relay by its name.
            "cover.garage",
            "switch.relay_2",
        ] {
            assert!(!ids.contains(&gone), "{gone}");
        }
        for kept in [
            "sensor.outdoor_temperature",
            "sensor.remote_battery",
            "input_number.target",
            "binary_sensor.kitchen_window",
            "media_player.speaker",
            "person.ada",
            "sensor.power",
            "binary_sensor.motion_hall",
            "light.lamp",
            "cover.living_room",
            "switch.coffee_machine",
            "scene.movie_night",
            "valve.garden_water",
            "fan.ceiling",
            "number.speaker_offset",
        ] {
            assert!(ids.contains(&kept), "{kept}");
        }
        let t = c
            .iter()
            .find(|e| e.id == "sensor.outdoor_temperature")
            .unwrap();
        assert_eq!(
            (t.name.as_str(), t.unit.as_str(), t.statistics),
            ("Outdoor temperature", "°C", true)
        );
        assert!(
            c.iter()
                .find(|e| e.id == "input_number.target")
                .unwrap()
                .numeric()
        );
        // Sorted by name.
        let names: Vec<String> = c.iter().map(|e| e.name.to_lowercase()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
        assert!(parse_catalog(r#"{"id":1,"type":"result","success":false}"#).is_err());
        assert!(parse_catalog("[").is_err());
    }

    fn want() -> Want {
        Want {
            sensors: vec![
                "sensor.outdoor_temperature".into(),
                "input_number.target".into(),
            ],
            player: "media_player.speaker".into(),
            people: Some(vec!["person.ada".into(), "person.bob".into()]),
            openings: true,
            batteries: true,
            ..Default::default()
        }
    }

    #[test]
    fn one_subscription_for_everything() {
        let c = parse_catalog(&fixture("widgets-get-states.json")).unwrap();
        let ids = wanted(&want(), &c);
        for id in [
            "sensor.outdoor_temperature",
            "input_number.target",
            "media_player.speaker",
            "person.ada",
            "person.bob",
            "binary_sensor.kitchen_window",
            "binary_sensor.front_door",
            "sensor.remote_battery",
        ] {
            assert!(ids.contains(&id.to_string()), "{id}");
        }
        assert!(!ids.contains(&"sensor.power".to_string()), "not chosen");
        let off = Want {
            people: None,
            openings: false,
            batteries: false,
            ..want()
        };
        assert_eq!(wanted(&off, &c).len(), 3);
        // The board's tiles join the same subscription, at most MAX_ENTITIES of them.
        let tiles = Want {
            tiles: (0..70).map(|i| format!("light.l{i:02}")).collect(),
            ..off.clone()
        };
        let with_tiles = wanted(&tiles, &c);
        assert_eq!(with_tiles.len(), 3 + crate::ui::board::MAX_ENTITIES);
        assert!(
            with_tiles.contains(&"light.l63".to_string())
                && !with_tiles.contains(&"light.l64".to_string())
        );
        assert_eq!(
            subscribe(4, &ids[..1]),
            r#"{"entity_ids":["binary_sensor.front_door"],"id":4,"type":"subscribe_entities"}"#
        );
    }

    #[test]
    fn states_become_rows() {
        let c = parse_catalog(&fixture("widgets-get-states.json")).unwrap();
        let mut s = States::default();
        let events: Vec<Value> = fixture("widgets-subscribe-entities.jsonl")
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert!(s.apply(&events[0]["event"]));
        let v = view(&want(), &c, &s);
        assert_eq!(v.sensors.len(), 2);
        assert_eq!(v.sensors[0].name, "Outdoor temperature");
        assert_eq!(
            (
                v.sensors[0].value,
                v.sensors[0].decimals,
                v.sensors[0].unit.as_str()
            ),
            (12.5, 1, "°C")
        );
        // Open: the kitchen window; low: the remote; the front door is closed, the hall sensor
        // unavailable.
        let check: Vec<(&str, Option<u8>)> = v
            .check
            .iter()
            .map(|r| (r.name.as_str(), r.battery))
            .collect();
        assert_eq!(
            check,
            [("Kitchen window", None), ("Remote battery", Some(12))]
        );
        // Paused: no page.
        assert_eq!(v.playing, None);
        let people: Vec<(&str, &Place)> = v
            .people
            .iter()
            .map(|p| (p.name.as_str(), &p.place))
            .collect();
        assert_eq!(
            people,
            [("Ada", &Place::Home), ("Bob", &Place::Zone("Work".into()))]
        );
        // Changes: it plays, the window closes, a sensor goes.
        for e in &events[1..] {
            s.apply(&e["event"]);
        }
        let v = view(&want(), &c, &s);
        assert_eq!(
            v.playing,
            Some(Playing {
                title: "Song".into(),
                artist: "Band".into(),
                player: "Speaker".into()
            })
        );
        assert_eq!(v.check.len(), 1);
        assert_eq!(v.sensors.len(), 1, "the input number was removed");
        // The same event again: nothing changes.
        assert!(!s.apply(&events[1]["event"]));
    }

    #[test]
    fn searching_the_catalogue() {
        use crate::feeds::What;
        let c = parse_catalog(&fixture("widgets-get-states.json")).unwrap();
        let keys = |role, q| {
            search(&c, role, q)
                .into_iter()
                .map(|f| f.hit.key)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            keys(What::Sensor, "outdoor"),
            ["sensor.outdoor_temperature"]
        );
        assert_eq!(keys(What::Sensor, "TARGET"), ["input_number.target"]);
        assert!(
            keys(What::Sensor, "window").is_empty(),
            "an opening is not a sensor's number"
        );
        assert_eq!(keys(What::Player, "speak"), ["media_player.speaker"]);
        assert_eq!(keys(What::Person, ""), ["person.ada", "person.bob"]);
        assert!(keys(What::Sensor, "lock").is_empty() && keys(What::Person, "lock").is_empty());
        // The board's tiles: by kind, never what the gates refuse.
        use crate::ui::board::TileKind;
        assert_eq!(keys(What::Tile(TileKind::Button), "lamp"), ["light.lamp"]);
        assert_eq!(
            keys(What::Tile(TileKind::Level), "shutter"),
            ["cover.living_room"]
        );
        assert!(keys(What::Tile(TileKind::Button), "garage").is_empty());
        assert!(keys(What::Tile(TileKind::Button), "front").is_empty());
        assert!(
            keys(What::Tile(TileKind::Level), "coffee").is_empty(),
            "a switch has no level"
        );
        assert_eq!(
            keys(What::Tile(TileKind::Sensor), "motion"),
            ["binary_sensor.motion_hall"]
        );
    }

    #[test]
    fn the_tiles_attributes_are_kept_and_follow_changes() {
        let mut s = States::default();
        let full = serde_json::json!({"a": {
            "light.lamp": {"s": "on", "a": {"friendly_name": "Lamp", "brightness": 128,
                "color_mode": "brightness", "supported_color_modes": ["brightness"]}},
            "cover.living_room": {"s": "open", "a": {"device_class": "shutter",
                "current_position": 70}},
            "input_number.target": {"s": "21.0", "a": {"min": 5, "max": 30, "step": 0.5,
                "unit_of_measurement": "°C"}}}});
        assert!(s.apply(&full));
        let lamp = &s.by_id["light.lamp"];
        assert_eq!((lamp.brightness, lamp.name.as_str()), (Some(128.0), "Lamp"));
        assert_eq!(s.by_id["cover.living_room"].device_class, "shutter");
        assert_eq!(s.by_id["cover.living_room"].position, Some(70.0));
        let t = &s.by_id["input_number.target"];
        assert_eq!((t.min, t.max, t.step), (Some(5.0), Some(30.0), Some(0.5)));
        // The light goes off: Home Assistant takes its brightness away.
        let off = serde_json::json!({"c": {"light.lamp": {"+": {"s": "off"}, "-": {"a": ["brightness"]}}}});
        assert!(s.apply(&off));
        assert_eq!(s.by_id["light.lamp"].brightness, None);
        assert_eq!(s.by_id["light.lamp"].state, "off");
        let moved =
            serde_json::json!({"c": {"cover.living_room": {"+": {"a": {"current_position": 20}}}}});
        assert!(s.apply(&moved));
        assert_eq!(s.by_id["cover.living_room"].position, Some(20.0));
        assert!(!s.apply(&moved), "the same again: nothing changes");
    }

    #[test]
    fn a_thermostats_degrees_are_kept_and_follow_changes() {
        let mut s = States::default();
        assert!(
            s.apply(&serde_json::json!({"a": {"climate.a": {"s": "heat", "a": {
            "temperature": 21, "current_temperature": 20.3, "min_temp": 7, "max_temp": 30,
            "target_temp_step": 0.5, "supported_features": 385}}}}))
        );
        let t = s.by_id["climate.a"].clone();
        assert_eq!((t.target, t.current), (Some(21.0), Some(20.3)));
        assert_eq!(
            (t.target_min, t.target_max, t.target_step),
            (Some(7.0), Some(30.0), Some(0.5))
        );
        // Off, some have no target.
        assert!(
            s.apply(&serde_json::json!({"c": {"climate.a": {"+": {"s": "off",
            "a": {"temperature": null}}}}}))
        );
        assert_eq!(s.by_id["climate.a"].target, None);
    }

    #[test]
    fn a_lights_colours_are_kept_and_follow_changes() {
        let mut s = States::default();
        assert!(s.apply(&serde_json::json!({"a": {
            "light.lamp": {"s": "on", "a": {"supported_features": 44, "color_mode": "color_temp",
                "supported_color_modes": ["color_temp", "xy"], "color_temp_kelvin": 2700,
                "min_color_temp_kelvin": 2000, "max_color_temp_kelvin": 6535,
                "hs_color": [28.3, 65.6]}},
            "light.plain": {"s": "on", "a": {"supported_color_modes": ["onoff"]}}}})));
        let lamp = s.by_id["light.lamp"].clone();
        let modes = |dims, white, colour, coloured| LightModes {
            dims,
            white,
            colour,
            coloured,
        };
        assert_eq!(lamp.light, modes(true, true, true, false));
        assert_eq!(
            (
                lamp.features,
                lamp.kelvin,
                lamp.kelvin_min,
                lamp.kelvin_max,
                lamp.hue
            ),
            (
                Some(44.0),
                Some(2700.0),
                Some(2000.0),
                Some(6535.0),
                Some(28.3)
            )
        );
        assert_eq!(s.by_id["light.plain"].light, LightModes::default());
        // A colour: the white's kelvin is null then.
        assert!(
            s.apply(&serde_json::json!({"c": {"light.lamp": {"+": {"a": {
            "color_mode": "xy", "color_temp_kelvin": null, "hs_color": [240, 100]}}}}}))
        );
        let lamp = &s.by_id["light.lamp"];
        assert_eq!((lamp.kelvin, lamp.hue), (None, Some(240.0)));
        assert!(lamp.light.coloured && lamp.light.white);
        assert!(
            s.apply(&serde_json::json!({"c": {"light.lamp": {"+": {"s": "off"},
            "-": {"a": ["hs_color", "color_mode"]}}}}))
        );
        let lamp = &s.by_id["light.lamp"];
        assert_eq!((lamp.hue, lamp.light.coloured), (None, false));
    }

    #[test]
    fn curves_from_statistics_or_history() {
        let stats = r#"{"id":9,"type":"result","success":true,"result":{"sensor.t":[
            {"start":1,"end":2,"mean":10.0,"state":10.0},{"start":2,"end":3,"mean":null,"state":11.0},
            {"start":3,"end":4,"mean":12.5}]}}"#;
        let c = parse_curve(stats, "sensor.t").unwrap();
        assert_eq!((c.first, c.low, c.high), (10.0, 10.0, 12.5));
        assert_eq!(c.points, vec![10.0, 12.5]);
        let hist = r#"{"id":9,"type":"result","success":true,"result":{"input_number.x":[
            {"s":"20","lu":1},{"s":"unavailable","lu":2},{"s":"21.5","lu":3}]}}"#;
        let c = parse_curve(hist, "input_number.x").unwrap();
        assert_eq!((c.first, c.high), (20.0, 21.5));
        assert!(parse_curve(hist, "sensor.other").is_none());
        assert!(parse_curve(r#"{"result":{"sensor.t":[{"s":"1"}]}}"#, "sensor.t").is_none());
        let big = format!(
            r#"{{"result":{{"sensor.t":[{}{{"s":"1"}}]}}}}"#,
            r#"{"s":"1"},"#.repeat(110_000)
        );
        assert!(
            parse_curve(&big, "sensor.t").is_none(),
            "over a mebibyte: no curve"
        );
        assert_eq!(rfc3339(1_793_715_900), "2026-11-03T14:25:00Z");
        let r: Value = serde_json::from_str(&curve_request(3, "sensor.t", true, "x")).unwrap();
        assert_eq!(r["type"], "recorder/statistics_during_period");
        assert_eq!(r["period"], "5minute");
        let r: Value =
            serde_json::from_str(&curve_request(3, "input_number.x", false, "x")).unwrap();
        assert_eq!(r["type"], "history/history_during_period");
        assert_eq!(r["no_attributes"], true);
    }
}
