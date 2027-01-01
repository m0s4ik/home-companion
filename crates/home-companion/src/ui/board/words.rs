// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! A tile's state in words and in an icon.

use super::*;

/// The default icon (an MDI name) of a domain and a device class.
pub fn default_icon(domain: &str, class: &str) -> &'static str {
    match (domain, class) {
        ("light", _) => "lightbulb",
        ("switch", "outlet") => "power-socket-eu",
        ("switch", _) => "toggle-switch",
        ("fan", _) => "fan",
        ("input_boolean", _) => "toggle-switch-outline",
        ("automation", _) => "robot",
        ("scene", _) => "palette",
        ("script", _) => "script-text",
        ("button" | "input_button", _) => "gesture-tap-button",
        ("cover", "blind") => "blinds",
        ("cover", "curtain") => "curtains",
        ("cover", "awning") => "awning-outline",
        ("cover", "shade") => "roller-shade",
        ("cover", "window") => "window-open-variant",
        ("cover", "garage") => "garage",
        ("cover", "gate") => "gate",
        ("cover", "door") => "door",
        ("cover", _) => "window-shutter",
        ("valve", "water") => "pipe-valve",
        ("valve", "gas") => "gas-burner",
        ("valve", _) => "valve",
        ("media_player", "tv") => "television",
        ("media_player", "receiver") => "audio-video",
        ("media_player", _) => "speaker",
        ("climate", _) => "thermostat",
        ("sensor", "temperature") => "thermometer",
        ("sensor", "humidity" | "moisture") => "water-percent",
        ("sensor", "power") => "flash",
        ("sensor", "energy") => "lightning-bolt",
        ("sensor", "battery") => "battery",
        ("sensor", "illuminance") => "brightness-5",
        ("sensor", "pressure" | "atmospheric_pressure") => "gauge",
        ("sensor", "carbon_dioxide") => "molecule-co2",
        ("sensor", "pm25" | "pm10" | "pm1") => "blur",
        ("sensor", "voltage") => "sine-wave",
        ("sensor", "current") => "current-ac",
        ("sensor", "gas") => "meter-gas",
        ("sensor", "water") => "water",
        ("sensor", "signal_strength") => "wifi",
        ("sensor", "wind_speed") => "weather-windy",
        ("sensor", "precipitation" | "precipitation_intensity") => "weather-rainy",
        ("sensor", "timestamp" | "duration") => "clock-outline",
        ("sensor", "monetary") => "cash",
        ("sensor", _) => "eye",
        ("binary_sensor", "door") => "door",
        ("binary_sensor", "window") => "window-closed",
        ("binary_sensor", "garage_door") => "garage",
        ("binary_sensor", "opening") => "square-outline",
        ("binary_sensor", "motion" | "moving") => "motion-sensor",
        ("binary_sensor", "occupancy" | "presence") => "home-account",
        ("binary_sensor", "smoke") => "smoke-detector",
        ("binary_sensor", "moisture") => "water-alert",
        ("binary_sensor", "connectivity") => "lan-connect",
        ("binary_sensor", "plug" | "power") => "power-plug",
        ("binary_sensor", "problem" | "safety") => "alert-circle",
        ("binary_sensor", "battery") => "battery-alert",
        ("binary_sensor", _) => "checkbox-blank-circle-outline",
        ("input_number" | "number", _) => "numeric",
        _ => "help-circle-outline",
    }
}

/// The words of the tiles' states (locales: `board_*`) and the number separators.
#[derive(Debug, Clone, PartialEq)]
pub struct BoardWords {
    pub on: String,
    pub off: String,
    pub open: String,
    pub closed: String,
    /// A cover's or a valve's (in Italian a tapparella, a valvola: «Aperta»).
    pub cover_open: String,
    pub cover_closed: String,
    pub opening: String,
    pub closing: String,
    pub playing: String,
    pub paused: String,
    pub idle: String,
    pub running: String,
    pub detected: String,
    pub clear: String,
    pub unavailable: String,
    /// Home Assistant not reachable ([`away`]).
    pub away: String,
    /// A scene's tile ("Scene"), a call that failed ("Didn't work").
    pub scene: String,
    pub failed: String,
    /// A wide sensor's day: "min {low} · max {high}".
    pub range: String,
    /// The controls' ([`controls`]): the bars, the keys, on and off.
    pub brightness: String,
    pub warmth: String,
    pub colour: String,
    pub speed: String,
    pub volume: String,
    pub position: String,
    pub value: String,
    pub do_open: String,
    pub do_stop: String,
    pub do_close: String,
    pub turn_on: String,
    pub turn_off: String,
    pub target: String,
    /// A thermostat's reading beside its target: "now {t}".
    pub now: String,
    /// A thermostat's modes.
    pub heat: String,
    pub cool: String,
    pub heat_cool: String,
    pub auto: String,
    pub dry: String,
    pub fan_only: String,
    pub decimal: char,
    pub group: char,
}

impl BoardWords {
    /// From the screen's words (`text(key)`: the key itself when missing).
    pub fn new(text: impl Fn(&str) -> String) -> BoardWords {
        let ch = |k: &str, d: char| {
            let t = text(k);
            if t == k {
                d
            } else {
                t.chars().next().unwrap_or(d)
            }
        };
        BoardWords {
            on: text("board_on"),
            off: text("board_off"),
            open: text("board_open"),
            closed: text("board_closed"),
            cover_open: text("board_cover_open"),
            cover_closed: text("board_cover_closed"),
            opening: text("board_opening"),
            closing: text("board_closing"),
            playing: text("board_playing"),
            paused: text("board_paused"),
            idle: text("board_idle"),
            running: text("board_running"),
            detected: text("board_detected"),
            clear: text("board_clear"),
            unavailable: text("board_unavailable"),
            away: text("board_away"),
            scene: text("board_label_scene"),
            failed: text("board_failed"),
            range: text("board_range"),
            brightness: text("board_brightness"),
            warmth: text("board_warmth"),
            colour: text("board_colour"),
            speed: text("board_speed"),
            volume: text("board_volume"),
            position: text("board_position"),
            value: text("board_value"),
            do_open: text("board_do_open"),
            do_stop: text("board_do_stop"),
            do_close: text("board_do_close"),
            turn_on: text("board_turn_on"),
            turn_off: text("board_turn_off"),
            target: text("board_target"),
            now: text("board_now"),
            heat: text("board_heat"),
            cool: text("board_cool"),
            heat_cool: text("board_heat_cool"),
            auto: text("board_auto"),
            dry: text("board_dry"),
            fan_only: text("board_fan_only"),
            decimal: ch("number_decimal", '.'),
            group: ch("number_group", ','),
        }
    }

    pub fn from_locale(l: &locale::Locale) -> BoardWords {
        BoardWords::new(|k| l.text(k).to_string())
    }
}

/// A state in words: by the domain (and a binary sensor's class); one it has no words for as it
/// is, "" for "unknown".
pub fn state_words(domain: &str, class: &str, state: &str, w: &BoardWords) -> String {
    let pick = |s: &String| s.clone();
    match (domain, state) {
        (_, "unavailable" | "") => pick(&w.unavailable),
        ("scene" | "button" | "input_button", _) | (_, "unknown") => String::new(),
        ("script", "on") => pick(&w.running),
        ("binary_sensor", s) => {
            let on = s == "on";
            match class {
                "door" | "window" | "opening" | "garage_door" => {
                    pick(if on { &w.open } else { &w.closed })
                }
                "motion" | "moving" | "occupancy" | "presence" | "sound" | "vibration" => {
                    pick(if on { &w.detected } else { &w.clear })
                }
                _ => pick(if on { &w.on } else { &w.off }),
            }
        }
        (_, "on") => pick(&w.on),
        (_, "off") => pick(&w.off),
        ("cover" | "valve", "open") => pick(&w.cover_open),
        ("cover" | "valve", "closed") => pick(&w.cover_closed),
        ("cover" | "valve", "opening") => pick(&w.opening),
        ("cover" | "valve", "closing") => pick(&w.closing),
        ("media_player", "playing") => pick(&w.playing),
        ("media_player", "paused") => pick(&w.paused),
        ("media_player", "idle") => pick(&w.idle),
        ("media_player", "standby") => pick(&w.off),
        ("climate", "heat") => pick(&w.heat),
        ("climate", "cool") => pick(&w.cool),
        ("climate", "heat_cool") => pick(&w.heat_cool),
        ("climate", "auto") => pick(&w.auto),
        ("climate", "dry") => pick(&w.dry),
        ("climate", "fan_only") => pick(&w.fan_only),
        (_, s) => crate::feeds::clean_name(s).chars().take(24).collect(),
    }
}

/// "21.5 °C", "40%": a number with its unit (no space before "%" and "°…").
fn with_unit(n: String, unit: &str) -> String {
    if unit.is_empty() {
        n
    } else if unit == "%" || unit.starts_with('°') {
        format!("{n}{unit}")
    } else {
        format!("{n} {unit}")
    }
}

/// The digits after the separator of a state that is a number.
fn decimals_of(st: &State) -> u8 {
    let digits = |t: &str| t.split_once('.').map_or(0, |(_, f)| f.len().min(4) as u8);
    // A number's step says how fine it is ("30.0" on a step of 1 is 30); a sensor's state
    // has the digits Home Assistant gives it.
    match st.step.filter(|s| s.is_finite() && *s > 0.0) {
        Some(step) => {
            let t = format!("{:.4}", step);
            digits(t.trim_end_matches('0').trim_end_matches('.'))
        }
        None => digits(st.state.trim()),
    }
}

/// A state that is a number, in the screen's words, with its unit.
pub(super) fn number_text(st: &State, w: &BoardWords) -> Option<String> {
    let v: f64 = st
        .state
        .trim()
        .parse()
        .ok()
        .filter(|v: &f64| v.is_finite())?;
    let n = crate::ui::widgets::format_number_sep(v, decimals_of(st), w.decimal, w.group);
    Some(with_unit(n, &st.unit))
}

/// A thermostat's degrees: "21°", "20.5°" (Home Assistant gives no unit with them).
pub fn degrees_text(v: f64, w: &BoardWords) -> String {
    let v = (v * 10.0).round() / 10.0;
    let digits = u8::from(v.fract() != 0.0);
    let n = crate::ui::widgets::format_number_sep(v, digits, w.decimal, w.group);
    format!("{n}°")
}

/// A wide sensor's day in words: "min 8.1° · max 14.9°" (as many digits as its state).
pub(super) fn range_text(st: &State, c: &Curve, w: &BoardWords) -> String {
    if !c.low.is_finite() || !c.high.is_finite() || w.range.is_empty() {
        return String::new();
    }
    let n = |v: f64| {
        let t =
            crate::ui::widgets::format_number_sep(v, decimals_of(st).max(1), w.decimal, w.group);
        // The unit's sign only ("°", "%"): the value above has the whole unit.
        match st.unit.as_str() {
            u if u.starts_with('°') => format!("{t}°"),
            "%" => format!("{t}%"),
            _ => t,
        }
    };
    w.range
        .replace("{low}", &n(c.low))
        .replace("{high}", &n(c.high))
}

/// A `level` tile's value at `percent` of its range, as its bar writes it: "40%", or a
/// number's own value ("21.5 °C") on its `step` between `min` and `max`.
pub(super) fn level_text(domain: &str, st: &State, percent: u8, w: &BoardWords) -> Option<String> {
    match domain {
        "input_number" | "number" => {
            let (min, max) = (st.min.unwrap_or(0.0), st.max.unwrap_or(100.0));
            if max <= min {
                return None;
            }
            let mut v = min + f64::from(percent.min(100)) / 100.0 * (max - min);
            if let Some(step) = st.step.filter(|x| *x > 0.0) {
                v = min + ((v - min) / step).round() * step;
            }
            let v = (v.clamp(min, max) * 1e6).round() / 1e6;
            number_text(
                &State {
                    state: v.to_string(),
                    ..st.clone()
                },
                w,
            )
        }
        _ => Some(format!("{percent}%")),
    }
}
