// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The controls of a tile's device, in the sheet a long press on the tile opens: which ones
//! ([`offers`], from the entity's domain and what it says it can do), where and how they are
//! drawn ([`controls`]) and the call each one makes ([`control_call`]). Pure.
//!
//! - Nothing for a sensor, a scene, a switch…: a press there stays the tap it is.
//! - Nothing for what the gates never allow, nor for an entity that is not available.
//! - A control is there only if the entity can do it: a light without colours has no colours.
//! - A light or a fan that only goes on and off has no sheet: its tap does that.
//! - The yes of a cover or a valve is the screen's side ([`asks`] says for which controls).

use serde_json::json;

use super::words::number_text;
use super::*;

/// The sheet's content: its width, a row's height and the gap between two things, in pixels.
pub const WIDTH: i32 = 768;
pub const ROW: i32 = 88;
pub const GAP: i32 = 16;
/// The line of a caption (over the colours).
const CAPTION: i32 = 32;
/// The − and + keys.
const STEP_KEY: i32 = 120;
/// A thermostat's row: its degrees are read from afar.
const TALL: i32 = 120;

/// The colours offered: hue (full saturation) and how the sheet paints it.
pub const COLOURS: [(u16, u32); 8] = [
    (0, 0xe5_3935),
    (28, 0xfb_8c00),
    (50, 0xfd_d835),
    (120, 0x43_a047),
    (180, 0x26_c6da),
    (225, 0x3f_6fe5),
    (275, 0x8e_44d6),
    (325, 0xe8_4aa5),
];

/// Home Assistant's `supported_features` of each domain (the same in every installation).
mod can {
    pub const FAN_SPEED: u32 = 1;
    pub const COVER_OPEN: u32 = 1;
    pub const COVER_CLOSE: u32 = 2;
    pub const COVER_POSITION: u32 = 4;
    pub const COVER_STOP: u32 = 8;
    pub const PLAYER_PAUSE: u32 = 1;
    pub const PLAYER_VOLUME: u32 = 4;
    pub const PLAYER_PREVIOUS: u32 = 16;
    pub const PLAYER_NEXT: u32 = 32;
    pub const PLAYER_PLAY: u32 = 16384;
    pub const CLIMATE_TARGET: u32 = 1;
    pub const CLIMATE_OFF: u32 = 128;
    pub const CLIMATE_ON: u32 = 256;
}

/// A control's look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// A level to drag.
    Bar,
    /// A key with its icon (and its word).
    Key,
    /// A round colour.
    Swatch,
    /// A line of text over what follows.
    Caption,
    /// A value to read, large, and its name under it.
    Value,
    /// On/off: the sheet's own large button.
    Power,
}

impl Look {
    pub fn key(self) -> &'static str {
        match self {
            Look::Bar => "bar",
            Look::Key => "key",
            Look::Swatch => "swatch",
            Look::Caption => "caption",
            Look::Value => "value",
            Look::Power => "power",
        }
    }
}

/// A control as the sheet draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    /// What it does ([`control_call`]); "" for a caption and a value.
    pub id: &'static str,
    /// The value a touch sends with the id (a colour's place); a bar sends where the finger is.
    pub arg: i32,
    pub look: Look,
    /// An MDI icon's name ("" none).
    pub icon: &'static str,
    pub label: String,
    pub value: String,
    /// A bar's level, 0-100 (None: not known).
    pub level: Option<u8>,
    /// The colour the light has now.
    pub on: bool,
    /// A swatch's colour, 0xrrggbb.
    pub rgb: u32,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// The entity can do it: it says so, or it does not say what it can do and `else_`.
fn able(st: &State, bits: u32, else_: bool) -> bool {
    st.features.map_or(else_, |f| f as u32 & bits != 0)
}

/// A light's warmest and coldest white, in kelvin.
fn whites(st: &State) -> Option<(f64, f64)> {
    let (low, high) = (st.kelvin_min?, st.kelvin_max?);
    (st.light.white && high > low && low > 0.0).then_some((low, high))
}

/// A thermostat's range, when it has one target (not a pair to stay between).
fn target_range(st: &State) -> Option<(f64, f64)> {
    st.target?;
    let (min, max) = (st.target_min?, st.target_max?);
    (max > min && able(st, can::CLIMATE_TARGET, true)).then_some((min, max))
}

/// The ids of the controls of this tile's device, in the sheet's order; empty: no sheet.
pub fn offers(tile: &Tile, st: Option<&State>) -> Vec<&'static str> {
    if tile.kind == TileKind::Sensor || unavailable(st) || never(tile, st) {
        return Vec::new();
    }
    let Some(s) = st else { return Vec::new() };
    let mut out = Vec::new();
    let mut add = |id: &'static str, yes: bool| {
        if yes {
            out.push(id);
        }
    };
    match tile.domain() {
        "light" => {
            add("level", s.light.dims || s.brightness.is_some());
            add("warmth", whites(s).is_some());
            add("colour", s.light.colour);
            add("power", true);
        }
        "fan" => {
            add("level", able(s, can::FAN_SPEED, s.percentage.is_some()));
            add("power", true);
        }
        "media_player" => {
            add(
                "level",
                s.volume.is_some() && able(s, can::PLAYER_VOLUME, true),
            );
            add("previous", able(s, can::PLAYER_PREVIOUS, true));
            add("play", able(s, can::PLAYER_PLAY | can::PLAYER_PAUSE, true));
            add("next", able(s, can::PLAYER_NEXT, true));
        }
        "cover" => {
            add(
                "level",
                s.position.is_some() && able(s, can::COVER_POSITION, true),
            );
            add("open", able(s, can::COVER_OPEN, true));
            add("stop", able(s, can::COVER_STOP, true));
            add("close", able(s, can::COVER_CLOSE, true));
        }
        // A valve's first two bits are a cover's.
        "valve" => {
            add("open", able(s, can::COVER_OPEN, true));
            add("close", able(s, can::COVER_CLOSE, true));
        }
        "climate" => {
            let target = target_range(s).is_some();
            add("less", target);
            add("more", target);
            let power = if is_on("climate", &s.state) {
                can::CLIMATE_OFF
            } else {
                can::CLIMATE_ON
            };
            add("power", able(s, power, true));
        }
        "number" | "input_number" if level_of("number", s).is_some() => {
            add("less", true);
            add("level", true);
            add("more", true);
        }
        _ => {}
    }
    // Nothing more than the tile's own tap.
    if matches!(tile.domain(), "light" | "fan") && out == ["power"] {
        out.clear();
    }
    out
}

/// This control waits for the tile's yes ([`needs_confirm`]). Stopping a cover that moves does
/// not; one that is still may move at a Stop (some motors go to their favourite position).
pub fn asks(id: &str, confirm: bool, state: &str) -> bool {
    confirm && !(id == "stop" && matches!(state, "opening" | "closing"))
}

/// This bar's call goes only when the finger lifts: a motor gets one position, not a stream.
pub fn at_lift(call: &Call) -> bool {
    call.service == "set_cover_position"
}

/// A light's white as the bar shows it: full is the warmest.
fn warmth_of(st: &State) -> Option<u8> {
    let (low, high) = whites(st)?;
    let k = st.kelvin?.clamp(low, high);
    Some(((high - k) / (high - low) * 100.0).round() as u8)
}

/// The colour of [`COLOURS`] the light has now.
fn colour_of(st: &State) -> Option<usize> {
    let hue = st.hue.filter(|_| st.light.coloured)?;
    COLOURS.iter().position(|(h, _)| {
        let d = (hue - f64::from(*h)).rem_euclid(360.0);
        d.min(360.0 - d) < 10.0
    })
}

/// One step of a thermostat's target: its own, else half a degree (one on a Fahrenheit range).
/// On round steps of the scale: a minimum converted to Fahrenheit (44.6) is not one.
fn target_stepped(st: &State, up: bool) -> Option<f64> {
    let (min, max) = target_range(st)?;
    let usual = if min > 35.0 { 1.0 } else { 0.5 };
    let step = st.target_step.filter(|s| *s > 0.0).unwrap_or(usual);
    on_step(st.target?, step, up, (0.0, min, max))
}

/// The next step of a number, counted from its minimum, within its range.
fn stepped(st: &State, up: bool) -> Option<f64> {
    let v: f64 = st.state.trim().parse().ok()?;
    let (min, max) = (st.min.unwrap_or(0.0), st.max.unwrap_or(100.0));
    let step = st.step.filter(|s| *s > 0.0).unwrap_or(1.0);
    on_step(v, step, up, (min, min, max))
}

/// The step after (`up`) or before `v` on the scale `from` + n × `step`, without the crumbs of a
/// binary fraction; None past `min` or `max`.
fn on_step(v: f64, step: f64, up: bool, (from, min, max): (f64, f64, f64)) -> Option<f64> {
    const NEAR: f64 = 1e-6;
    let at = (v - from) / step;
    let n = if up {
        (at + NEAR).floor() + 1.0
    } else {
        (at - NEAR).ceil() - 1.0
    };
    let to = ((from + n * step) * 1e6).round() / 1e6;
    (to >= min - NEAR && to <= max + NEAR).then_some(to)
}

/// The call of control `id` from the state `st`: `arg` is a bar's percent or a colour's place.
/// None: this tile has no such control (now).
pub fn control_call(tile: &Tile, st: Option<&State>, id: &str, arg: i32) -> Option<Call> {
    if !offers(tile, st).contains(&id) {
        return None;
    }
    let s = st?;
    let domain = tile.domain();
    let none = || Value::Object(Default::default());
    let (service, data) = match id {
        "level" => return level_call(tile, st, arg.clamp(0, 100) as u8),
        // Not the tile's own action, which may be an "Advanced" one.
        "power" if domain == "climate" => {
            let service = if is_on(domain, &s.state) {
                "climate.turn_off"
            } else {
                "climate.turn_on"
            };
            (service, none())
        }
        "power" => (domain_action(domain)?, none()),
        "play" => ("media_player.media_play_pause", none()),
        "previous" => ("media_player.media_previous_track", none()),
        "next" => ("media_player.media_next_track", none()),
        "warmth" => {
            let (low, high) = whites(s)?;
            let k = high - f64::from(arg.clamp(0, 100)) / 100.0 * (high - low);
            // Tens are fine enough; the ends are the light's own.
            let k = ((k / 10.0).round() * 10.0).clamp(low, high).round() as i64;
            ("light.turn_on", json!({ "color_temp_kelvin": k }))
        }
        "colour" => {
            let (hue, _) = COLOURS.get(usize::try_from(arg).ok()?)?;
            ("light.turn_on", json!({ "hs_color": [hue, 100] }))
        }
        "open" if domain == "valve" => ("valve.open_valve", none()),
        "open" => ("cover.open_cover", none()),
        "close" if domain == "valve" => ("valve.close_valve", none()),
        "close" => ("cover.close_cover", none()),
        "stop" => ("cover.stop_cover", none()),
        "less" | "more" if domain == "climate" => {
            let t = target_stepped(s, id == "more")?;
            ("climate.set_temperature", json!({ "temperature": t }))
        }
        "less" | "more" => {
            let v = stepped(s, id == "more")?;
            let service = if domain == "number" {
                "number.set_value"
            } else {
                "input_number.set_value"
            };
            (service, json!({ "value": v }))
        }
        _ => return None,
    };
    Some(Call::new(service, &tile.entity_id, data))
}

/// The state once `call` is done, for what the sheet shows until Home Assistant tells: two quick
/// touches of + are two steps, and a bar let go stays there.
pub fn expect(st: &mut State, call: &Call) {
    let num = |k: &str| call.data.get(k).and_then(Value::as_f64);
    if let Some(p) = num("brightness_pct") {
        st.brightness = Some(p / 100.0 * 255.0);
        st.state = if p > 0.0 { "on" } else { "off" }.into();
    }
    if let Some(v) = num("volume_level") {
        st.volume = Some(v);
    }
    if let Some(p) = num("position") {
        st.position = Some(p);
    }
    if let Some(p) = num("percentage") {
        st.percentage = Some(p);
        st.state = if p > 0.0 { "on" } else { "off" }.into();
    }
    if let Some(t) = num("temperature") {
        st.target = Some(t);
    }
    if let Some(v) = num("value") {
        st.state = v.to_string();
    }
    if let Some(k) = num("color_temp_kelvin") {
        st.kelvin = Some(k);
        st.light.coloured = false;
        st.state = "on".into();
    }
    if let Some(h) = call.data.pointer("/hs_color/0").and_then(Value::as_f64) {
        st.hue = Some(h);
        st.light.coloured = true;
        st.kelvin = None;
        st.state = "on".into();
    }
}

/// The controls of a tile's device as the sheet draws them; empty: no sheet.
pub fn controls(tile: &Tile, st: Option<&State>, w: &BoardWords) -> Vec<Control> {
    let ids = offers(tile, st);
    let Some(s) = st else { return Vec::new() };
    let domain = tile.domain();
    let base = Control {
        id: "",
        arg: 0,
        look: Look::Key,
        icon: "",
        label: String::new(),
        value: String::new(),
        level: None,
        on: false,
        rgb: 0,
        x: 0,
        y: 0,
        w: WIDTH,
        h: ROW,
    };
    let mut out: Vec<Control> = Vec::new();
    let mut y = 0;
    let stepper = ids.contains(&"less");
    if ids.contains(&"level") {
        let (icon, label) = match domain {
            "light" => ("brightness-5", &w.brightness),
            "fan" => ("fan", &w.speed),
            "media_player" => ("volume-high", &w.volume),
            "cover" => ("window-shutter", &w.position),
            _ => ("numeric", &w.value),
        };
        let level = level_of(domain, s);
        out.push(Control {
            id: "level",
            look: Look::Bar,
            icon,
            label: label.clone(),
            value: match domain {
                "number" | "input_number" => number_text(s, w).unwrap_or_default(),
                _ => level.map(|p| format!("{p}%")).unwrap_or_default(),
            },
            level,
            // Between its − and +.
            x: if stepper { STEP_KEY + GAP } else { 0 },
            w: if stepper {
                WIDTH - 2 * (STEP_KEY + GAP)
            } else {
                WIDTH
            },
            y,
            ..base.clone()
        });
        y += ROW + GAP;
    } else if let Some(t) = s.target.filter(|_| stepper) {
        out.push(Control {
            look: Look::Value,
            label: w.target.clone(),
            value: degrees_text(t, w),
            x: STEP_KEY + GAP,
            w: WIDTH - 2 * (STEP_KEY + GAP),
            h: TALL,
            ..base.clone()
        });
        y += TALL + GAP;
    }
    if stepper {
        for (id, icon, x) in [("less", "minus", 0), ("more", "plus", WIDTH - STEP_KEY)] {
            out.push(Control {
                id,
                icon,
                x,
                w: STEP_KEY,
                h: y - GAP,
                ..base.clone()
            });
        }
    }
    if ids.contains(&"warmth") {
        out.push(Control {
            id: "warmth",
            look: Look::Bar,
            icon: "thermometer",
            label: w.warmth.clone(),
            value: s.kelvin.map(|k| format!("{k:.0} K")).unwrap_or_default(),
            level: warmth_of(s),
            y,
            ..base.clone()
        });
        y += ROW + GAP;
    }
    if ids.contains(&"colour") {
        out.push(Control {
            look: Look::Caption,
            label: w.colour.clone(),
            y,
            h: CAPTION,
            ..base.clone()
        });
        y += CAPTION;
        let now = colour_of(s);
        let cell = WIDTH / COLOURS.len() as i32;
        for (i, (_, rgb)) in COLOURS.iter().enumerate() {
            out.push(Control {
                id: "colour",
                arg: i as i32,
                look: Look::Swatch,
                on: now == Some(i),
                rgb: *rgb,
                x: i as i32 * cell,
                y,
                w: cell,
                ..base.clone()
            });
        }
        y += ROW + GAP;
    }
    // One row of keys.
    let keys: Vec<(&'static str, &'static str, &str)> = ids
        .iter()
        .filter_map(|id| {
            Some(match *id {
                "previous" => (*id, "skip-previous", ""),
                "play" if s.state == "playing" => (*id, "pause", ""),
                "play" => (*id, "play", ""),
                "next" => (*id, "skip-next", ""),
                "open" => (*id, "arrow-up", w.do_open.as_str()),
                "stop" => (*id, "stop", w.do_stop.as_str()),
                "close" => (*id, "arrow-down", w.do_close.as_str()),
                _ => return None,
            })
        })
        .collect();
    let n = keys.len() as i32;
    for (i, (id, icon, label)) in keys.into_iter().enumerate() {
        let wide = (WIDTH - (n - 1) * GAP) / n;
        out.push(Control {
            id,
            // A valve has no up and down.
            icon: if domain == "valve" { "" } else { icon },
            label: label.to_string(),
            x: i as i32 * (wide + GAP),
            y,
            w: wide,
            ..base.clone()
        });
    }
    if ids.contains(&"power") {
        let on = is_on(domain, &s.state);
        out.push(Control {
            id: "power",
            look: Look::Power,
            label: if on { &w.turn_off } else { &w.turn_on }.clone(),
            on,
            h: 0,
            y: 0,
            ..base
        });
    }
    out
}

/// The sheet's line under the name: the tile's (`status`), but a thermostat's reading says it is
/// one ("Heat · now 20.5°"): its target is under it.
pub fn status(tile: &Tile, st: Option<&State>, tile_status: &str, w: &BoardWords) -> String {
    match st.and_then(|s| Some((s, s.current?))) {
        Some((s, c)) if tile.domain() == "climate" && tile_status != w.failed => {
            let now = w.now.replace("{t}", &degrees_text(c, w));
            match state_words("climate", "", &s.state, w) {
                mode if mode.is_empty() => now,
                mode => format!("{mode} · {now}"),
            }
        }
        _ => tile_status.to_string(),
    }
}

/// How tall the controls are together (the on/off button is not among them).
pub fn height(controls: &[Control]) -> i32 {
    controls.iter().map(|c| c.y + c.h).max().unwrap_or(0)
}

#[cfg(test)]
mod tests;
