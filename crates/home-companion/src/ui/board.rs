// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The board: grids of tiles, each a Home Assistant entity (a button, a sensor, a level), on
//! pages of their own (6 x 4 cells) and in custom widgets of the home (4 x 2 cells). Pure: the
//! file `board.json` (written by the body only, next to settings.toml), its validation, what a
//! tap does (a closed table from the entity's domain, [`action_for`], [`set_level`]), the
//! default icons and words, and the model the screen draws ([`view`], [`line`]).
//!
//! - **Never offered, never done**: locks, alarms and the covers (or relays) the gates never
//!   allow ([`safety::SafetyCfg::entity_gate`], the same table as the brain's voice) are dropped
//!   by [`validate`] and have no action even if they slipped in.
//! - **A yes first** for covers and valves by default ([`needs_confirm`]); a tile may turn it
//!   off or on.
//! - A bad tile is dropped with a reason, never the whole file.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ha::widgets::{Curve, Entity, State, States};

pub mod controls;
pub mod draw;
/// The icons' table (written by tools/make-board-icons.py) and the MDI version it holds.
pub mod icon_table;
pub mod icons;
mod pending;
mod words;
pub use pending::{FAILED_FOR, PENDING_FOR, Pending, TileState};
pub use words::degrees_text;
pub use words::{BoardWords, default_icon, state_words};
use words::{level_text, number_text, range_text};

/// The file's format.
pub const VERSION: u32 = 1;
/// Pages at most, tiles on a page at most, custom widgets at most, tiles in a widget at most.
pub const MAX_PAGES: usize = 6;
pub const MAX_PAGE_TILES: usize = 24;
pub const MAX_WIDGETS: usize = 4;
pub const MAX_WIDGET_TILES: usize = 8;
/// Entities followed for the whole board at most (one subscription with the widget's).
pub const MAX_ENTITIES: usize = 64;
/// A page's grid and a widget's, in cells (columns, rows).
pub const PAGE_GRID: (u8, u8) = (6, 4);
pub const WIDGET_GRID: (u8, u8) = (4, 2);
/// A canvas's or a tile's name at most, in characters; an icon's name; a canvas's id.
pub const MAX_NAME: usize = 40;
pub const MAX_ICON: usize = 64;
pub const MAX_ID: usize = 16;
/// An "Advanced" tile's `service_data`, as JSON, at most.
pub const MAX_SERVICE_DATA: usize = 1024;

/// What a tile is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TileKind {
    /// A tap does the domain's action ([`action_for`]).
    Button,
    /// A value (and its day when wide); a tap does nothing.
    Sensor,
    /// A bar to drag ([`set_level`]); a tap on the icon switches on and off.
    Level,
}

impl TileKind {
    /// The domains a tile of this kind may show.
    pub fn domains(self) -> &'static [&'static str] {
        match self {
            TileKind::Button => &[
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
                "media_player",
                "climate",
            ],
            TileKind::Sensor => &["sensor", "binary_sensor", "input_number", "number"],
            TileKind::Level => &[
                "light",
                "media_player",
                "cover",
                "input_number",
                "number",
                "fan",
            ],
        }
    }

    /// The sizes (columns, rows) a tile of this kind may have.
    pub fn spans(self) -> &'static [(u8, u8)] {
        match self {
            TileKind::Button | TileKind::Sensor => &[(1, 1), (2, 1), (2, 2), (4, 1)],
            TileKind::Level => &[(2, 1), (4, 1)],
        }
    }
}

/// A tile: where it is (cells), what it is, which entity, and what the user changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tile {
    pub x: u8,
    pub y: u8,
    pub w: u8,
    pub h: u8,
    pub kind: TileKind,
    pub entity_id: String,
    /// "" = Home Assistant's name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// An MDI icon's name without "mdi:" ("" = from the domain and the device class).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// Ask before doing it (None = the domain's default: [`needs_confirm`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<bool>,
    /// "Advanced": `domain.service` instead of the domain's action (buttons only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_data: Option<Value>,
}

impl Tile {
    pub fn domain(&self) -> &str {
        self.entity_id.split('.').next().unwrap_or("")
    }
}

/// A page or a custom widget.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Canvas {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub tiles: Vec<Tile>,
}

/// `board.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub version: u32,
    #[serde(default)]
    pub pages: Vec<Canvas>,
    #[serde(default)]
    pub widgets: Vec<Canvas>,
}

impl Default for Board {
    fn default() -> Self {
        Board {
            version: VERSION,
            pages: Vec::new(),
            widgets: Vec::new(),
        }
    }
}

/// A custom widget's page number from its canvas's id ("w2" → 2): its page of the home's turn
/// ("custom-2", widgets::Page). Ids that are not `w1`…`w4` have none ([`validate`] gives every
/// widget one).
pub fn widget_number(id: &str) -> Option<u8> {
    let n: u8 = id.strip_prefix('w')?.parse().ok()?;
    ((1..=MAX_WIDGETS as u8).contains(&n) && id == format!("w{n}")).then_some(n)
}

impl Board {
    /// The custom widget of page number `n` (its canvas `w<n>`).
    pub fn widget(&self, n: u8) -> Option<&Canvas> {
        self.widgets
            .iter()
            .find(|c| widget_number(&c.id) == Some(n))
    }

    fn tiles(&self) -> impl Iterator<Item = &Tile> {
        self.pages
            .iter()
            .chain(&self.widgets)
            .flat_map(|c| c.tiles.iter())
    }

    /// Every entity of the board, once, in order (what the hub follows).
    pub fn entities(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        self.tiles()
            .filter(|t| seen.insert(t.entity_id.as_str()))
            .map(|t| t.entity_id.clone())
            .take(MAX_ENTITIES)
            .collect()
    }

    /// The sensors whose day is drawn (a `sensor` tile at least two cells wide).
    pub fn curve_entities(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        self.tiles()
            .filter(|t| t.kind == TileKind::Sensor && t.w >= 2)
            .filter(|t| seen.insert(t.entity_id.as_str()))
            .map(|t| t.entity_id.clone())
            .collect()
    }

    /// The "Advanced" calls: (entity id, "domain.service").
    pub fn advanced(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = self
            .tiles()
            .filter_map(|t| Some((t.entity_id.clone(), t.service.clone()?)))
            .collect();
        out.sort();
        out.dedup();
        out
    }
}

// ---- the file --------------------------------------------------------------------------------

#[derive(Deserialize)]
struct RawBoard {
    #[serde(default)]
    version: Option<u32>,
    #[serde(default)]
    pages: Vec<Value>,
    #[serde(default)]
    widgets: Vec<Value>,
}

#[derive(Deserialize)]
struct RawCanvas {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    tiles: Vec<Value>,
}

/// `board.json`'s text → the board as written, a tile or a canvas that cannot be read left out
/// (each with a reason); not validated ([`validate`]). Unreadable as a whole: an empty board.
pub fn parse(text: &str) -> (Board, Vec<String>) {
    let mut why = Vec::new();
    let raw: RawBoard = match serde_json::from_str(text) {
        Ok(r) => r,
        Err(e) => return (Board::default(), vec![format!("board.json: {e}")]),
    };
    if let Some(v) = raw.version.filter(|v| *v != VERSION) {
        why.push(format!("version {v}: read as version {VERSION}"));
    }
    let mut canvases = |list: Vec<Value>, what: &str| -> Vec<Canvas> {
        list.into_iter()
            .enumerate()
            .filter_map(|(i, v)| match serde_json::from_value::<RawCanvas>(v) {
                Ok(c) => Some(Canvas {
                    tiles: c
                        .tiles
                        .into_iter()
                        .enumerate()
                        .filter_map(|(j, t)| {
                            serde_json::from_value::<Tile>(t)
                                .map_err(|e| why.push(format!("{what} {}: tile {j}: {e}", c.id)))
                                .ok()
                        })
                        .collect(),
                    id: c.id,
                    name: c.name,
                }),
                Err(e) => {
                    why.push(format!("{what} {i}: {e}"));
                    None
                }
            })
            .collect()
    };
    let pages = canvases(raw.pages, "page");
    let widgets = canvases(raw.widgets, "widget");
    (
        Board {
            version: VERSION,
            pages,
            widgets,
        },
        why,
    )
}

/// The board as `board.json`'s text.
pub fn to_json(b: &Board) -> String {
    serde_json::to_string_pretty(b).unwrap_or_else(|_| "{}".into())
}

// ---- validation ------------------------------------------------------------------------------

fn clean_text(s: &str) -> String {
    crate::feeds::clean_name(s)
        .chars()
        .take(MAX_NAME)
        .collect::<String>()
        .trim()
        .to_string()
}

fn valid_icon(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_ICON
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn clean_id(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(MAX_ID)
        .collect::<String>()
        .to_ascii_lowercase()
}

/// The keys of a service call's data that name a target: Home Assistant merges them with the
/// call's own target, so an "Advanced" tile's data could act on other entities. A tile's target
/// is always its own entity: these keys are stripped by [`validate`] and refused by the hub.
pub const TARGET_KEYS: [&str; 8] = [
    "entity_id",
    "device_id",
    "area_id",
    "floor_id",
    "label_id",
    "target",
    // scene.apply / scene.create: the entities the scene sets.
    "entities",
    "snapshot_entities",
];

/// `data` names a target of its own ([`TARGET_KEYS`]).
pub fn data_targets(data: &Value) -> bool {
    data.as_object()
        .is_some_and(|o| o.keys().any(|k| TARGET_KEYS.contains(&k.as_str())))
}

/// A `domain.service` name (lower case letters, digits, `_`).
fn split_service(s: &str) -> Option<(&str, &str)> {
    let (d, v) = s.split_once('.')?;
    let ok = |p: &str| {
        !p.is_empty()
            && p.len() <= 64
            && p.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    };
    (ok(d) && ok(v)).then_some((d, v))
}

/// A string anywhere in `v` that is an entity of a domain never controlled.
fn names_never(v: &Value, gates: &safety::SafetyCfg) -> bool {
    match v {
        Value::String(s) => s.split(|c: char| c == ',' || c.is_whitespace()).any(|id| {
            id.split_once('.')
                .is_some_and(|(d, _)| gates.never_domains.iter().any(|n| n == d))
        }),
        Value::Array(a) => a.iter().any(|x| names_never(x, gates)),
        Value::Object(o) => o.values().any(|x| names_never(x, gates)),
        _ => false,
    }
}

/// Why a tile cannot stay (None: it can), apart from its place on the canvas.
fn tile_problem(t: &Tile, catalog: &[Entity], gates: &safety::SafetyCfg) -> Option<String> {
    if !crate::settings::valid_entity(&t.entity_id, t.kind.domains()) {
        return Some(format!("{:?} cannot show {}", t.kind, t.entity_id).to_lowercase());
    }
    let known = catalog.iter().find(|e| e.id == t.entity_id);
    let (class, name) = known.map_or(("", ""), |e| (e.device_class.as_str(), e.name.as_str()));
    if gates.entity_gate(&t.entity_id, class, &format!("{} {name}", t.name)) == safety::Gate::Never
    {
        return Some(format!("{} is never controlled", t.entity_id));
    }
    if !t.kind.spans().contains(&(t.w, t.h)) {
        return Some(format!("{}x{} is not a size for this tile", t.w, t.h));
    }
    if let Some(s) = &t.service {
        let Some((d, _)) = split_service(s) else {
            return Some(format!("service {s:?} is not domain.service"));
        };
        if gates.never_domains.iter().any(|n| n == d) {
            return Some(format!("service {s} is never called"));
        }
        // Only a button keeps it (validate drops the rest's).
        if t.kind == TileKind::Button
            && let Some(why) = advanced_problem(&t.entity_id, s)
        {
            return Some(why);
        }
    }
    if t.service_data
        .as_ref()
        .is_some_and(|v| names_never(v, gates))
    {
        return Some("service_data names an entity never controlled".into());
    }
    None
}

/// The board as it may be used: canvases within the limits with ids of their own, tiles that
/// fit (inside, no overlap, a size and a domain of their kind, never a never-domain, at most
/// [`MAX_ENTITIES`] entities). What goes is said in the reasons, one line each; the rest stays.
/// `catalog` (Home Assistant's entities, may be empty) gives device classes and names to the
/// gates.
pub fn validate(b: Board, catalog: &[Entity]) -> (Board, Vec<String>) {
    let gates = safety::SafetyCfg::default();
    let mut why = Vec::new();
    let mut entities: HashSet<String> = HashSet::new();
    let mut ids: HashSet<String> = HashSet::new();
    let mut canvases = |list: Vec<Canvas>,
                        what: &str,
                        prefix: char,
                        max: usize,
                        max_tiles: usize,
                        (cols, rows): (u8, u8),
                        why: &mut Vec<String>|
     -> Vec<Canvas> {
        if list.len() > max {
            why.push(format!("{} {what}s: the first {max} kept", list.len()));
        }
        let mut out = Vec::new();
        for (i, c) in list.into_iter().take(max).enumerate() {
            let mut id = clean_id(&c.id);
            // A widget's id is its page's number in the home's turn: `w1`…`w4`.
            let bad = prefix == 'w' && widget_number(&id).is_none();
            if id.is_empty() || ids.contains(&id) || bad {
                // A widget takes the first number free (they are four at most).
                let from = if prefix == 'w' { 0 } else { i };
                id = (1..)
                    .map(|n| format!("{prefix}{}", n + from))
                    .find(|x| !ids.contains(x))
                    .unwrap_or_default();
            }
            ids.insert(id.clone());
            let mut taken = vec![false; cols as usize * rows as usize];
            let mut tiles = Vec::new();
            for mut t in c.tiles {
                let at = format!("{what} {id}: {} at {},{}", t.entity_id, t.x, t.y);
                if tiles.len() >= max_tiles {
                    why.push(format!("{at}: more than {max_tiles} tiles"));
                    continue;
                }
                if let Some(p) = tile_problem(&t, catalog, &gates) {
                    why.push(format!("{at}: {p}"));
                    continue;
                }
                let (x, y, w, h) = (t.x as usize, t.y as usize, t.w as usize, t.h as usize);
                if x + w > cols as usize || y + h > rows as usize {
                    why.push(format!("{at}: {w}x{h} does not fit"));
                    continue;
                }
                let cells: Vec<usize> = (y..y + h)
                    .flat_map(|r| (x..x + w).map(move |c| r * cols as usize + c))
                    .collect();
                if cells.iter().any(|&i| taken[i]) {
                    why.push(format!("{at}: over another tile"));
                    continue;
                }
                if !entities.contains(&t.entity_id) && entities.len() >= MAX_ENTITIES {
                    why.push(format!("{at}: more than {MAX_ENTITIES} entities"));
                    continue;
                }
                if t.service.is_some() && t.kind != TileKind::Button {
                    why.push(format!("{at}: a service only on a button (left out)"));
                    t.service = None;
                }
                if t.service.is_none() {
                    t.service_data = None;
                }
                if let Some(d) = &t.service_data
                    && (!d.is_object() || d.to_string().len() > MAX_SERVICE_DATA)
                {
                    why.push(format!(
                        "{at}: service_data not an object or too big (left out)"
                    ));
                    t.service_data = None;
                }
                if let Some(Value::Object(o)) = &mut t.service_data
                    && o.keys().any(|k| TARGET_KEYS.contains(&k.as_str()))
                {
                    o.retain(|k, _| !TARGET_KEYS.contains(&k.as_str()));
                    why.push(format!(
                        "{at}: service_data names a target (left out: the tile's own entity is the target)"
                    ));
                }
                if !t.icon.is_empty() && !valid_icon(&t.icon) {
                    why.push(format!("{at}: icon {:?} (left out)", t.icon));
                    t.icon.clear();
                }
                t.name = clean_text(&t.name);
                for i in cells {
                    taken[i] = true;
                }
                entities.insert(t.entity_id.clone());
                tiles.push(t);
            }
            out.push(Canvas {
                id,
                name: clean_text(&c.name),
                tiles,
            });
        }
        out
    };
    let pages = canvases(
        b.pages,
        "page",
        'p',
        MAX_PAGES,
        MAX_PAGE_TILES,
        PAGE_GRID,
        &mut why,
    );
    let widgets = canvases(
        b.widgets,
        "widget",
        'w',
        MAX_WIDGETS,
        MAX_WIDGET_TILES,
        WIDGET_GRID,
        &mut why,
    );
    (
        Board {
            version: VERSION,
            pages,
            widgets,
        },
        why,
    )
}

/// An entity the search may offer for a tile of `kind`: a domain of the kind, never one the
/// gates never allow.
pub fn offered(kind: TileKind, e: &Entity) -> bool {
    kind.domains().contains(&e.domain())
        && safety::SafetyCfg::default().entity_gate(&e.id, &e.device_class, &e.name)
            != safety::Gate::Never
}

// ---- actions ---------------------------------------------------------------------------------

/// A Home Assistant service call (`call_service`) on one entity.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub domain: String,
    pub service: String,
    pub entity_id: String,
    /// `service_data` without the target (an object; empty for none).
    pub data: Value,
}

impl Call {
    fn new(service: &str, entity_id: &str, data: Value) -> Call {
        let (d, s) = service.split_once('.').unwrap_or(("", service));
        Call {
            domain: d.into(),
            service: s.into(),
            entity_id: entity_id.into(),
            data,
        }
    }

    /// The hub's command for this call.
    pub fn into_cmd(self, id: u64) -> crate::ha::hub::HubCmd {
        crate::ha::hub::HubCmd::Call {
            id,
            domain: self.domain,
            service: self.service,
            entity_id: self.entity_id,
            data: self.data,
        }
    }
}

/// The services a tile may call without "Advanced": the domain's actions and the levels.
pub const SERVICES: [&str; 24] = [
    "homeassistant.toggle",
    "scene.turn_on",
    "script.turn_on",
    "button.press",
    "input_button.press",
    "cover.toggle",
    "valve.toggle",
    "media_player.media_play_pause",
    "light.turn_on",
    "media_player.volume_set",
    "cover.set_cover_position",
    "number.set_value",
    "input_number.set_value",
    "fan.set_percentage",
    // What a cover's or a valve's question binds to ([`bound_to_state`]).
    "cover.open_cover",
    "cover.close_cover",
    "valve.open_valve",
    "valve.close_valve",
    // Only from the controls a long press opens ([`controls`]).
    "cover.stop_cover",
    "media_player.media_next_track",
    "media_player.media_previous_track",
    "climate.set_temperature",
    "climate.turn_on",
    "climate.turn_off",
];

/// A service of the closed list, on an entity it is for: one of its own domain, or the toggle
/// of a domain whose tap is that.
pub fn allowed(domain: &str, service: &str, entity_id: &str) -> bool {
    let own = entity_id.split('.').next().unwrap_or("");
    SERVICES
        .iter()
        .any(|s| s.split_once('.') == Some((domain, service)))
        && (domain == own || domain_action(own).is_some_and(|a| a == format!("{domain}.{service}")))
}

/// The domain's action of a tap (the plan's table).
fn domain_action(domain: &str) -> Option<&'static str> {
    Some(match domain {
        "light" | "switch" | "fan" | "input_boolean" | "automation" => "homeassistant.toggle",
        "scene" => "scene.turn_on",
        "script" => "script.turn_on",
        "button" => "button.press",
        "input_button" => "input_button.press",
        "cover" => "cover.toggle",
        "valve" => "valve.toggle",
        "media_player" => "media_player.media_play_pause",
        _ => return None,
    })
}

/// Nothing to do with this entity: not there, or not known yet. "unknown" is not that: it is a
/// scene or a button nobody used yet, or a cover or a switch that never tells its state.
fn unavailable(st: Option<&State>) -> bool {
    st.is_none_or(|s| matches!(s.state.as_str(), "unavailable" | ""))
}

fn never(tile: &Tile, st: Option<&State>) -> bool {
    if st.is_some_and(|s| s.barred) {
        return true;
    }
    let (class, name) = st.map_or(("", ""), |s| (s.device_class.as_str(), s.name.as_str()));
    safety::SafetyCfg::default().entity_gate(
        &tile.entity_id,
        class,
        &format!("{} {name}", tile.name),
    ) == safety::Gate::Never
}

/// What a tap on the tile does (on a `level` tile: on its icon), None for nothing: a sensor, an
/// entity unavailable or not yet known, one the gates never allow, a number. An "Advanced"
/// service replaces the domain's action.
pub fn action_for(tile: &Tile, st: Option<&State>) -> Option<Call> {
    if tile.kind == TileKind::Sensor || unavailable(st) || never(tile, st) {
        return None;
    }
    if tile.kind == TileKind::Button
        && let Some(s) = &tile.service
    {
        split_service(s)?;
        let data = tile
            .service_data
            .clone()
            .filter(Value::is_object)
            .unwrap_or_else(|| Value::Object(Default::default()));
        if data_targets(&data) || advanced_problem(&tile.entity_id, s).is_some() {
            return None;
        }
        return Some(Call::new(s, &tile.entity_id, data));
    }
    let service = domain_action(tile.domain())?;
    Some(Call::new(
        service,
        &tile.entity_id,
        Value::Object(Default::default()),
    ))
}

/// A tap on the tile opens its controls: a thermostat has no one thing a tap would do (an
/// "Advanced" service is one).
pub fn opens_controls(tile: &Tile) -> bool {
    tile.domain() == "climate" && tile.service.is_none()
}

/// The call that sets a `level` tile to `percent` (0-100) of its range: a light's brightness,
/// a player's volume, a cover's position, a fan's speed, a number between its `min` and `max`
/// (on its `step`).
pub fn set_level(tile: &Tile, st: Option<&State>, percent: u8) -> Option<Call> {
    if tile.kind != TileKind::Level {
        return None;
    }
    level_call(tile, st, percent)
}

/// [`set_level`] whatever the tile's kind (a button's controls have the level too).
fn level_call(tile: &Tile, st: Option<&State>, percent: u8) -> Option<Call> {
    if unavailable(st) || never(tile, st) {
        return None;
    }
    let p = percent.min(100);
    let f = f64::from(p) / 100.0;
    let id = tile.entity_id.as_str();
    let (service, data) = match tile.domain() {
        "light" => ("light.turn_on", serde_json::json!({"brightness_pct": p})),
        "media_player" => (
            "media_player.volume_set",
            serde_json::json!({"volume_level": f}),
        ),
        "cover" => (
            "cover.set_cover_position",
            serde_json::json!({"position": p}),
        ),
        "fan" => ("fan.set_percentage", serde_json::json!({"percentage": p})),
        d @ ("input_number" | "number") => {
            let s = st?;
            let (min, max) = (s.min.unwrap_or(0.0), s.max.unwrap_or(100.0));
            if max <= min {
                return None;
            }
            let mut v = min + f * (max - min);
            if let Some(step) = s.step.filter(|x| *x > 0.0) {
                v = min + ((v - min) / step).round() * step;
            }
            let v = (v.clamp(min, max) * 1e6).round() / 1e6;
            let service = if d == "number" {
                "number.set_value"
            } else {
                "input_number.set_value"
            };
            (service, serde_json::json!({"value": v}))
        }
        _ => return None,
    };
    Some(Call::new(service, id, data))
}

/// The state is "on" for the tile's colours: a light on, a cover open, a player playing, a
/// script running; never for scenes and buttons.
pub fn is_on(domain: &str, state: &str) -> bool {
    match domain {
        "light" | "switch" | "fan" | "input_boolean" | "automation" | "script"
        | "binary_sensor" => state == "on",
        "cover" => matches!(state, "open" | "opening"),
        "valve" => matches!(state, "open" | "opening"),
        "media_player" => state == "playing",
        "climate" => !matches!(state, "off" | "unknown" | "unavailable" | ""),
        _ => false,
    }
}

/// A yes before the tile's action: the tile's choice, else the gates' default (covers and
/// valves, and the switches the gates read as a shutter, by the tile's name or Home
/// Assistant's, `ha_name`, as the voice reads it).
pub fn needs_confirm(tile: &Tile, device_class: &str, ha_name: &str) -> bool {
    tile.confirm.unwrap_or_else(|| {
        let g = safety::SafetyCfg::default();
        g.confirm_domain(tile.domain())
            || g.entity_gate(
                &tile.entity_id,
                device_class,
                &format!("{} {ha_name}", tile.name),
            ) == safety::Gate::Confirm
    })
}

/// The call a question binds to: for a cover or a valve the action that was asked ("Close
/// …?" closes), not a toggle, so a Yes after the state changed (someone used the wall switch
/// meanwhile) does not do the opposite. `state` is the one the question was asked from, as
/// [`ask_key`] reads it.
pub fn bound_to_state(call: Call, state: &str) -> Call {
    let open = matches!(state, "open" | "opening");
    let service = match (call.domain.as_str(), call.service.as_str()) {
        ("cover", "toggle") if open => "close_cover",
        ("cover", "toggle") => "open_cover",
        ("valve", "toggle") if open => "close_valve",
        ("valve", "toggle") => "open_valve",
        _ => return call,
    };
    Call {
        service: service.into(),
        ..call
    }
}

/// The percent a level call sets, as the bar showed it while dragging (`board_ask_level`'s
/// "{pct}"): a light's brightness, a cover's position, a fan's speed, a player's volume, a
/// number's place between its `min` and `max`. None for a call that sets no level.
pub fn ask_percent(call: &Call, st: Option<&State>) -> Option<f64> {
    let o = call.data.as_object()?;
    let num = |k: &str| o.get(k).and_then(Value::as_f64);
    let p = num("brightness_pct")
        .or_else(|| num("position"))
        .or_else(|| num("percentage"))
        .or_else(|| num("volume_level").map(|v| v * 100.0))
        .or_else(|| {
            let v = num("value")?;
            let s = st?;
            let (min, max) = (s.min.unwrap_or(0.0), s.max.unwrap_or(100.0));
            (max > min).then_some((v - min) / (max - min) * 100.0)
        })?;
    Some(p.clamp(0.0, 100.0))
}

/// What a call sets, in words, for its question's "{value}": a number's own value, a
/// thermostat's degrees, a white's kelvin; "" for the others.
pub fn ask_value(call: &Call, st: Option<&State>, w: &BoardWords) -> String {
    let num = |k: &str| call.data.get(k).and_then(Value::as_f64);
    if let Some(t) = num("temperature") {
        degrees_text(t, w)
    } else if let Some(k) = num("color_temp_kelvin") {
        format!("{k:.0} K")
    } else if let Some(v) = num("value") {
        let st = State {
            state: v.to_string(),
            ..st.cloned().unwrap_or_default()
        };
        number_text(&st, w).unwrap_or_default()
    } else {
        String::new()
    }
}

/// Why a tile's "Advanced" service cannot be (None: it can): only a service of the tile's own
/// domain or `homeassistant.turn_on/turn_off/toggle/update_entity` (both act on the tile's
/// entity, whose gate was looked at), and
/// of `script` only turning the tile's script on, off or over: `script.<name>` runs that
/// script, whatever the target, and its gate was never looked at.
pub fn advanced_problem(entity_id: &str, service: &str) -> Option<String> {
    let Some((d, s)) = split_service(service) else {
        return Some(format!("service {service:?} is not domain.service"));
    };
    let own = entity_id.split('.').next().unwrap_or("");
    if d == "homeassistant" {
        // The ones that act on the tile's entity; never restart, stop, reload…
        return (!matches!(s, "turn_on" | "turn_off" | "toggle" | "update_entity"))
            .then(|| format!("service {service} is not one a tile may call"));
    }
    if d != own {
        return Some(format!(
            "service {service} is not of the tile's domain ({own})"
        ));
    }
    if d == "script"
        && !matches!(s, "turn_on" | "turn_off" | "toggle")
        && format!("script.{s}") != entity_id
    {
        return Some(format!("service {service} runs another script"));
    }
    None
}

/// The locale key of a tile's question ("Close {name}?"): what the call does, from the state
/// it acts on (a cover open is closed, a light on is switched off). `board_ask_level` says
/// "{pct}".
pub fn ask_key(call: &Call, state: &str) -> &'static str {
    match (call.domain.as_str(), call.service.as_str()) {
        (_, "set_value" | "set_temperature") => "board_ask_value",
        (_, "set_cover_position" | "volume_set" | "set_percentage") => "board_ask_level",
        ("light", "turn_on") if call.data.get("brightness_pct").is_some() => "board_ask_level",
        ("light", "turn_on") if call.data.get("color_temp_kelvin").is_some() => "board_ask_warmth",
        ("light", "turn_on") if call.data.get("hs_color").is_some() => "board_ask_colour",
        (_, "media_next_track") => "board_ask_next",
        (_, "media_previous_track") => "board_ask_previous",
        (_, "stop_cover") => "board_ask_stop",
        ("climate", "turn_on") => "board_ask_on",
        ("climate", "turn_off") => "board_ask_off",
        (_, "toggle") => {
            let domain = call.entity_id.split('.').next().unwrap_or("");
            match domain {
                "cover" | "valve" if matches!(state, "open" | "opening") => "board_ask_close",
                "cover" | "valve" => "board_ask_open",
                _ if state == "on" => "board_ask_off",
                _ => "board_ask_on",
            }
        }
        (_, "close_cover" | "close_valve") => "board_ask_close",
        (_, "open_cover" | "open_valve") => "board_ask_open",
        (_, "media_play_pause") if state == "playing" => "board_ask_pause",
        (_, "media_play_pause") => "board_ask_play",
        (_, "turn_on") if call.domain == "light" => "board_ask_on",
        _ => "board_ask_run",
    }
}

// ---- icons and words -------------------------------------------------------------------------

/// The tiles while Home Assistant is not reachable: what was last known, dimmed
/// ([`TileState::Stale`]) and not tappable; a button's or a level's state says it is not
/// answering (a sensor keeps its last value). Unavailable ones stay so.
pub fn away(views: &mut [TileView], w: &BoardWords) {
    for v in views {
        if v.state == TileState::Unavailable {
            continue;
        }
        v.state = TileState::Stale;
        v.tappable = false;
        v.holds = false;
        if v.kind != TileKind::Sensor {
            v.status = w.away.clone();
        }
    }
}

/// A `level` tile's position, 0-100 (None when unknown).
pub fn level_of(domain: &str, st: &State) -> Option<u8> {
    let pct = |x: f64| Some(x.clamp(0.0, 100.0).round() as u8);
    match domain {
        "light" if st.state == "off" => Some(0),
        "light" => pct(st.brightness? / 255.0 * 100.0),
        "media_player" => pct(st.volume? * 100.0),
        "cover" => pct(st.position?),
        "fan" if st.state == "off" => Some(0),
        "fan" => pct(st.percentage?),
        "input_number" | "number" => {
            let v: f64 = st.state.trim().parse().ok()?;
            let (min, max) = (st.min.unwrap_or(0.0), st.max.unwrap_or(100.0));
            if max <= min {
                return None;
            }
            pct((v - min) / (max - min) * 100.0)
        }
        _ => None,
    }
}

// ---- what the screen draws -------------------------------------------------------------------

/// A tile as the screen draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct TileView {
    pub x: u8,
    pub y: u8,
    pub w: u8,
    pub h: u8,
    pub kind: TileKind,
    pub entity_id: String,
    pub state: TileState,
    /// An MDI icon's name.
    pub icon: String,
    pub name: String,
    /// A sensor's or a level's value ("21.5 °C", "40%"); "" none.
    pub value: String,
    /// The state in words ("On", "Open", "On · 60%" for a dimmed light, "Didn't work"); ""
    /// none.
    pub status: String,
    /// A wide sensor's day in words ("min 8.1° · max 14.9°"); "" none.
    pub range: String,
    /// A `level` tile's position, 0-100.
    pub level: Option<u8>,
    /// A wide sensor's last day.
    pub curve: Option<Curve>,
    pub tappable: bool,
    /// A long press opens its controls ([`controls`]).
    pub holds: bool,
    /// A tap asks first.
    pub confirm: bool,
}

/// "living_room_lamp" → "Living room lamp": a name before Home Assistant's is known.
fn name_from_id(id: &str) -> String {
    let o = id.split_once('.').map_or(id, |(_, o)| o).replace('_', " ");
    let mut c = o.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// The tiles of a canvas as the screen draws them, from the states the hub keeps, the curves
/// of the wide sensors, the taps waiting and the screen's words.
pub fn view(
    canvas: &Canvas,
    states: &States,
    curves: &HashMap<String, Curve>,
    pending: &Pending,
    w: &BoardWords,
    now: Instant,
) -> Vec<TileView> {
    canvas
        .tiles
        .iter()
        .map(|t| {
            let st = states.by_id.get(&t.entity_id);
            let domain = t.domain();
            let class = st.map_or("", |s| s.device_class.as_str());
            // A sensor's tile is its reading: without one there is nothing to show.
            let gone = unavailable(st)
                || (t.kind == TileKind::Sensor && st.is_some_and(|s| s.state == "unknown"));
            let name = if !t.name.is_empty() {
                t.name.clone()
            } else if let Some(n) = st.map(|s| s.name.clone()).filter(|n| !n.is_empty()) {
                n
            } else {
                name_from_id(&t.entity_id)
            };
            let icon = if t.icon.is_empty() {
                default_icon(domain, class).to_string()
            } else {
                t.icon.clone()
            };
            let mut status = match st {
                Some(s) if !gone => state_words(domain, class, &s.state, w),
                _ => w.unavailable.clone(),
            };
            if domain == "scene" && !gone {
                status = w.scene.clone();
            }
            // A number's value is in its bar; its raw state beside the name said it twice.
            if t.kind == TileKind::Level && matches!(domain, "input_number" | "number") && !gone {
                status = String::new();
            }
            // A light on at less than full: how much ("On · 60%"); a level tile has its bar.
            if t.kind == TileKind::Button
                && domain == "light"
                && let Some(p) = st
                    .filter(|s| s.state == "on")
                    .and_then(|s| level_of(domain, s))
                    .filter(|p| *p < 100)
            {
                status = format!("{status} · {p}%");
            }
            // A thermostat: how warm it is, first: in a small tile the mode is cut ("20.5° · Heat").
            if domain == "climate"
                && let Some(c) = st.filter(|_| !gone).and_then(|s| s.current)
            {
                let c = degrees_text(c, w);
                status = if status.is_empty() {
                    c
                } else {
                    format!("{c} · {status}")
                };
            }
            let (value, level) = match (t.kind, st) {
                (_, None) => (String::new(), None),
                (TileKind::Sensor, Some(s)) if domain != "binary_sensor" => {
                    (number_text(s, w).unwrap_or_else(|| status.clone()), None)
                }
                (TileKind::Level, Some(s)) if !gone => {
                    let l = level_of(domain, s);
                    let v = match domain {
                        "input_number" | "number" => number_text(s, w).unwrap_or_default(),
                        _ => l.map(|p| format!("{p}%")).unwrap_or_default(),
                    };
                    (v, l)
                }
                _ => (String::new(), None),
            };
            let holds = !controls::offers(t, st).is_empty();
            let tappable = !gone
                && match t.kind {
                    TileKind::Sensor => false,
                    TileKind::Button => action_for(t, st).is_some() || (holds && opens_controls(t)),
                    TileKind::Level => set_level(t, st, 0).is_some() || action_for(t, st).is_some(),
                };
            let state = if gone {
                TileState::Unavailable
            } else if let Some(p) = pending.state_of(&t.entity_id, states, now) {
                p
            } else if st.is_some_and(|s| is_on(domain, &s.state)) {
                TileState::On
            } else {
                TileState::Off
            };
            if state == TileState::Failed {
                status = w.failed.clone();
            }
            // A level released waits at the level it was let go, not the old one.
            let (value, level) = match (t.kind, st, pending.held_level(&t.entity_id, states, now)) {
                (TileKind::Level, Some(s), Some(h)) if state == TileState::Pending => {
                    (level_text(domain, s, h, w).unwrap_or(value), Some(h))
                }
                _ => (value, level),
            };
            let curve = (t.kind == TileKind::Sensor && t.w >= 2)
                .then(|| curves.get(&t.entity_id).cloned())
                .flatten();
            let range = match (&curve, st) {
                (Some(c), Some(s)) if t.h >= 2 && !gone => range_text(s, c, w),
                _ => String::new(),
            };
            TileView {
                x: t.x,
                y: t.y,
                w: t.w,
                h: t.h,
                kind: t.kind,
                entity_id: t.entity_id.clone(),
                state,
                icon,
                name,
                value,
                status,
                range,
                level,
                curve,
                tappable,
                holds,
                confirm: needs_confirm(t, class, st.map_or("", |s| s.name.as_str())),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
