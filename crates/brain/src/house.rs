// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! One entry for house commands: what `home_control`'s arguments mean, as a list of canonical
//! actions ([`plan`]), before any gate or any call to Home Assistant. Pure: the exposed entities
//! come in, actions or the error the model reads come out.
//!
//! The services are an allowlist ([`SERVICES`]): per domain, the canonical services and the data
//! fields each takes. Models' words are mapped to them ("close" on a cover is `close_cover`,
//! "spegni" is `turn_off`); anything else is an error naming what the domain does take. A
//! position stays a position (`set_cover_position` 0 is not rewritten to `close_cover`: inverted
//! covers and valves); only the question's words read it as closing or opening.

use serde_json::{Map, Value, json};

use crate::aim::{Aim, Call};
use crate::ha::Entity;
use crate::later::{Days, Timing, Zone};

/// One thing to do: a canonical service with its checked data, on one exposed entity.
#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    pub entity: Entity,
    pub service: String,
    pub data: Value,
}

impl Action {
    /// What makes two actions the same: entity, service, data (canonical JSON).
    pub fn key(&self) -> (String, String, String) {
        (
            self.entity.entity_id.clone(),
            self.service.clone(),
            self.data.to_string(),
        )
    }
}

/// The identity of a set of actions: sorted, so the order the model used does not matter.
pub fn key_of(actions: &[Action]) -> Vec<(String, String, String)> {
    let mut k: Vec<_> = actions.iter().map(Action::key).collect();
    k.sort();
    k.dedup();
    k
}

const PCT: &[&str] = &["position", "brightness_pct", "percentage", "humidity"];

/// Per domain: (canonical service, the data fields it takes).
/// A service and the data fields it takes.
pub type Service = (&'static str, &'static [&'static str]);

pub const SERVICES: &[(&str, &[Service])] = &[
    (
        "light",
        &[
            (
                "turn_on",
                &[
                    "brightness_pct",
                    "brightness",
                    "color_temp_kelvin",
                    "rgb_color",
                    "color_name",
                    "effect",
                    "transition",
                ],
            ),
            ("turn_off", &["transition"]),
            ("toggle", &[]),
        ],
    ),
    (
        "switch",
        &[("turn_on", &[]), ("turn_off", &[]), ("toggle", &[])],
    ),
    (
        "input_boolean",
        &[("turn_on", &[]), ("turn_off", &[]), ("toggle", &[])],
    ),
    (
        "fan",
        &[
            ("turn_on", &["percentage"]),
            ("turn_off", &[]),
            ("toggle", &[]),
            ("set_percentage", &["percentage"]),
        ],
    ),
    (
        "cover",
        &[
            ("open_cover", &[]),
            ("close_cover", &[]),
            ("stop_cover", &[]),
            ("set_cover_position", &["position"]),
        ],
    ),
    (
        "valve",
        &[
            ("open_valve", &[]),
            ("close_valve", &[]),
            ("stop_valve", &[]),
            ("set_valve_position", &["position"]),
        ],
    ),
    (
        "climate",
        &[
            (
                "set_temperature",
                &[
                    "temperature",
                    "target_temp_high",
                    "target_temp_low",
                    "hvac_mode",
                ],
            ),
            ("set_hvac_mode", &["hvac_mode"]),
            ("set_fan_mode", &["fan_mode"]),
            ("set_preset_mode", &["preset_mode"]),
            ("turn_on", &[]),
            ("turn_off", &[]),
        ],
    ),
    (
        "media_player",
        &[
            ("media_play", &[]),
            ("media_pause", &[]),
            ("media_play_pause", &[]),
            ("media_stop", &[]),
            ("media_next_track", &[]),
            ("media_previous_track", &[]),
            ("volume_up", &[]),
            ("volume_down", &[]),
            ("volume_set", &["volume_level"]),
            ("volume_mute", &["is_volume_muted"]),
            ("turn_on", &[]),
            ("turn_off", &[]),
        ],
    ),
    (
        "humidifier",
        &[
            ("turn_on", &[]),
            ("turn_off", &[]),
            ("set_humidity", &["humidity"]),
        ],
    ),
    ("water_heater", &[("set_temperature", &["temperature"])]),
    (
        "vacuum",
        &[
            ("start", &[]),
            ("pause", &[]),
            ("stop", &[]),
            ("return_to_base", &[]),
        ],
    ),
    (
        "lawn_mower",
        &[("start_mowing", &[]), ("pause", &[]), ("dock", &[])],
    ),
    ("scene", &[("turn_on", &[])]),
    ("script", &[("turn_on", &[])]),
    ("button", &[("press", &[])]),
    ("input_button", &[("press", &[])]),
    ("input_number", &[("set_value", &["value"])]),
    ("number", &[("set_value", &["value"])]),
    ("input_select", &[("select_option", &["option"])]),
    ("select", &[("select_option", &["option"])]),
];

fn row(domain: &str) -> Option<&'static [Service]> {
    SERVICES.iter().find(|(d, _)| *d == domain).map(|(_, r)| *r)
}

/// The canonical service a model's word means on `domain`, and the fields it takes.
pub fn canonical(
    domain: &str,
    verb: &str,
) -> Result<(&'static str, &'static [&'static str]), String> {
    let r = row(domain)
        .ok_or_else(|| format!("{domain} devices cannot be controlled with home_control"))?;
    let verb = verb.trim().to_lowercase();
    let wanted = match (verb.as_str(), domain) {
        ("open" | "apri", "cover" | "valve") => format!("open_{domain}"),
        ("close" | "chiudi", "cover" | "valve") => format!("close_{domain}"),
        ("stop" | "ferma", "cover" | "valve") => format!("stop_{domain}"),
        ("stop" | "ferma", "media_player") => "media_stop".into(),
        ("ferma", _) => "stop".into(),
        ("on" | "accendi", _) => "turn_on".into(),
        ("off" | "spegni", _) => "turn_off".into(),
        ("set_position", _) => format!("set_{domain}_position"),
        (v, _) => v.to_string(),
    };
    r.iter()
        .find(|(s, _)| *s == wanted)
        .map(|(s, f)| (*s, *f))
        .ok_or_else(|| {
            format!(
                "{domain} has no service {verb:?}; valid services: {}",
                r.iter().map(|(s, _)| *s).collect::<Vec<_>>().join(", ")
            )
        })
}

/// The data of `service`: only the allowed fields (an `entity_id` in it is dropped), percentages
/// within 0..=100.
fn check_data(domain: &str, service: &str, fields: &[&str], data: &Value) -> Result<Value, String> {
    let mut out = Map::new();
    for (k, v) in data.as_object().into_iter().flatten() {
        if k == "entity_id" {
            continue;
        }
        if !fields.contains(&k.as_str()) {
            return Err(if fields.is_empty() {
                let others: Vec<String> = row(domain)
                    .into_iter()
                    .flatten()
                    .filter(|(_, f)| !f.is_empty())
                    .map(|(s, f)| format!("{s} ({})", f.join(", ")))
                    .collect();
                format!(
                    "{service} takes no data (not {k}); the {domain} services with data: {}",
                    if others.is_empty() {
                        "none".to_string()
                    } else {
                        others.join("; ")
                    }
                )
            } else {
                format!(
                    "{service} does not take {k}; allowed fields: {}",
                    fields.join(", ")
                )
            });
        }
        if PCT.contains(&k.as_str()) {
            match v.as_f64() {
                Some(n) if (0.0..=100.0).contains(&n) => {}
                _ => return Err(format!("{k}: a number from 0 to 100")),
            }
        }
        out.insert(k.clone(), v.clone());
    }
    Ok(Value::Object(out))
}

fn strings(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::String(s)) if !s.trim().is_empty() => vec![s.trim().to_string()],
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

/// `home_control`'s arguments → the actions to gate: `entity_id` and/or `entity_ids` (names
/// instead of ids are resolved), else `area` (+ `domain`, default light); which devices those
/// are, [`Aim`] says. A group whose members are all in the list goes (its lights are done one by
/// one); duplicates go. Every target must take the service, or nothing is done; except the ones
/// `never` says are never controlled by voice (a lock has no services here): they come back as
/// they are, to be named as refused.
pub fn plan(
    aim: &Aim,
    args: &Value,
    never: &dyn Fn(&Entity) -> bool,
) -> Result<Vec<Action>, String> {
    let get = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").trim();
    let service = get("service");
    if service.is_empty() || !service.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
        return Err("service: a service name like turn_on".into());
    }
    let mut ids = strings(args.get("entity_id"));
    ids.extend(strings(args.get("entity_ids")));
    let mut domain = get("domain").trim_end_matches('.').to_lowercase();
    let area = get("area");
    let heard = aim.said.is_some();
    // "light" for "turn on the light" is a kind, not a device.
    if let [one] = ids.as_slice() {
        let kind = one.trim_end_matches('.').to_lowercase();
        if heard && row(&kind).is_some() && aim.is_kind(&kind, area) {
            domain = kind;
            ids.clear();
        }
    }
    let can = |domain: &str| canonical(domain, service).is_ok();
    if domain.is_empty() {
        // Lights, or the first kind that takes the service ("close_cover").
        let first = SERVICES.iter().map(|(d, _)| *d).find(|d| can(d));
        domain = first.filter(|_| heard).unwrap_or("light").into();
    }
    let words = args.get("place_words").filter(|w| !w.is_null());
    let call = Call {
        ids,
        area,
        domain: &domain,
        words: words.map(|w| strings(Some(w)).join(" ")),
        except: strings(args.get("except")),
    };
    let mut targets = aim.targets(&call, &|e| can(e.domain()))?;
    let mut seen: Vec<String> = Vec::new();
    targets.retain(|e| {
        let new = !seen.contains(&e.entity_id);
        seen.push(e.entity_id.clone());
        new
    });
    if targets.len() > 1 {
        let all: Vec<String> = targets.iter().map(|e| e.entity_id.clone()).collect();
        targets.retain(|e| e.members.is_empty() || !e.members.iter().all(|m| all.contains(m)));
    }
    let data = args
        .get("data")
        .filter(|d| d.is_object())
        .cloned()
        .unwrap_or_else(|| json!({}));
    targets
        .into_iter()
        .map(|e| {
            if never(&e) {
                return Ok(Action {
                    entity: e,
                    service: service.to_string(),
                    data: json!({}),
                });
            }
            let (service, fields) = canonical(e.domain(), service)?;
            let data = check_data(e.domain(), service, fields, &data)?;
            Ok(Action {
                entity: e,
                service: service.to_string(),
                data,
            })
        })
        .collect()
}

/// The language of the questions and words written here: Italian, English (also every
/// language without its own words), Dutch and German.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    It,
    En,
    Nl,
    De,
}

impl Lang {
    /// From a language code ("it", "nl-NL", "en_US"); English when there are no words for it.
    pub fn of(code: &str) -> Lang {
        match code.split(['-', '_']).next().unwrap_or("") {
            "it" => Lang::It,
            "nl" => Lang::Nl,
            "de" => Lang::De,
            _ => Lang::En,
        }
    }

    /// One of four words: Italian, English, Dutch, German.
    fn pick<T>(self, it: T, en: T, nl: T, de: T) -> T {
        match self {
            Lang::It => it,
            Lang::En => en,
            Lang::Nl => nl,
            Lang::De => de,
        }
    }
}

/// The question before a command that needs a yes, in the user's words: "Chiudo Tapparella
/// salone?", "Sposto Tapparella salone al 30%?" (position 0 and 100 read as closing and
/// opening); a service without a verb here keeps its name. Dutch and German put the
/// verb last ("Rolluik woonkamer sluiten?", "Rollladen Wohnzimmer schließen?").
pub fn confirm_question(name: &str, service: &str, data: &Value, lang: Lang) -> String {
    let pos = data.get("position").and_then(Value::as_i64);
    let verb = match (service, pos) {
        ("set_cover_position" | "set_valve_position", Some(0)) => {
            ("Chiudo", "Close", "sluiten", "schließen")
        }
        ("set_cover_position" | "set_valve_position", Some(100)) => {
            ("Apro", "Open", "openen", "öffnen")
        }
        ("open_cover" | "open_valve", _) => ("Apro", "Open", "openen", "öffnen"),
        ("close_cover" | "close_valve", _) => ("Chiudo", "Close", "sluiten", "schließen"),
        ("stop_cover" | "stop_valve", _) => ("Fermo", "Stop", "stoppen", "stoppen"),
        ("turn_on", _) => ("Accendo", "Turn on", "aanzetten", "einschalten"),
        ("turn_off", _) => ("Spengo", "Turn off", "uitzetten", "ausschalten"),
        ("set_cover_position" | "set_valve_position", _) => {
            let p = pos.map_or(String::new(), |p| format!(" {p}%"));
            return match lang {
                Lang::It => format!("Sposto {name} al{p}?"),
                Lang::En => format!("Move {name} to{p}?"),
                Lang::Nl => format!("{name} naar{p} zetten?"),
                Lang::De => format!("{name} auf{p} stellen?"),
            };
        }
        _ => {
            let s = service.replace('_', " ");
            return format!(
                "{name} ({s}): {}?",
                lang.pick("confermi", "confirm", "bevestigen", "bestätigen")
            );
        }
    };
    match lang {
        Lang::It => format!("{} {name}?", verb.0),
        Lang::En => format!("{} {name}?", verb.1),
        Lang::Nl => format!("{name} {}?", verb.2),
        Lang::De => format!("{name} {}?", verb.3),
    }
}

/// What several devices of one kind are called, in the plural.
fn kind_plural(e: &Entity, lang: Lang) -> &'static str {
    let domain = e.entity_id.split('.').next().unwrap_or("");
    let (it, en, nl, de) = match (domain, e.device_class.as_str()) {
        ("cover", "curtain") => ("tende", "curtains", "gordijnen", "Vorhänge"),
        ("cover", "awning") => ("tende da sole", "awnings", "zonneschermen", "Markisen"),
        ("cover", _) => ("tapparelle", "blinds", "rolluiken", "Rollläden"),
        ("light", _) => ("luci", "lights", "lampen", "Lampen"),
        ("valve", _) => ("valvole", "valves", "kleppen", "Ventile"),
        ("switch", _) => ("prese", "switches", "schakelaars", "Schalter"),
        ("fan", _) => ("ventilatori", "fans", "ventilatoren", "Ventilatoren"),
        _ => ("dispositivi", "devices", "apparaten", "Geräte"),
    };
    lang.pick(it, en, nl, de)
}

/// All the actions do the same thing: one service with the same data.
fn one_service(actions: &[Action]) -> bool {
    actions
        .iter()
        .all(|a| a.service == actions[0].service && a.data == actions[0].data)
}

/// The devices of the actions in words: up to three by name ("A, B e C"), more by kind and room
/// ("5 tapparelle in Salone").
fn devices_text(actions: &[Action], lang: Lang) -> String {
    let Some(first) = actions.first() else {
        return String::new();
    };
    let names: Vec<String> = actions.iter().map(|a| a.entity.full_name()).collect();
    match names.as_slice() {
        [one] => one.clone(),
        many if many.len() <= 3 => {
            let (last, rest) = many.split_last().unwrap_or((&many[0], &[]));
            format!(
                "{} {} {last}",
                rest.join(", "),
                lang.pick("e", "and", "en", "und")
            )
        }
        many => {
            // "4 tapparelle in Salone": what they are (all the same kind) and where (all in one
            // room), never just "4 dispositivi".
            let kind = |a: &Action| kind_plural(&a.entity, lang);
            let noun = kind(first);
            let noun = if actions.iter().all(|a| kind(a) == noun) {
                noun
            } else {
                lang.pick("dispositivi", "devices", "apparaten", "Geräte")
            };
            let area = first.entity.area.trim();
            let one_room = !area.is_empty() && actions.iter().all(|a| a.entity.area.trim() == area);
            if one_room {
                format!("{} {noun} in {area}", many.len())
            } else {
                format!("{} {noun}", many.len())
            }
        }
    }
}

/// The question for several actions: one service on up to three devices names them ("Chiudo
/// A, B e C?"), on more counts them by kind and room ("Chiudo 5 tapparelle in Salone?"); mixed services: "Confermo 3
/// comandi?".
pub fn question_text(actions: &[Action], lang: Lang) -> String {
    let Some(first) = actions.first() else {
        return String::new();
    };
    if !one_service(actions) {
        let n = actions.len();
        return match lang {
            Lang::It => format!("Confermo {n} comandi?"),
            Lang::En => format!("Confirm {n} commands?"),
            Lang::Nl => format!("{n} opdrachten bevestigen?"),
            Lang::De => format!("{n} Befehle bestätigen?"),
        };
    }
    let who = devices_text(actions, lang);
    confirm_question(&who, &first.service, &first.data, lang)
}

/// What a command does to `who`, as the sentence of [`pin_text`] needs it ("spegnere Luce
/// salone", "turn off Living room light", "Lamp uit te zetten", "Lampe auszuschalten"); None for
/// a service without a verb here.
fn doing(who: &str, action: &Action, lang: Lang) -> Option<String> {
    let number = |k: &str| action.data.get(k).and_then(Value::as_f64);
    // Around the device's name: (before, after) in each language.
    let around = |it: &str, en: &str, nl: &str, de: &str| match lang {
        Lang::It => format!("{it} {who}"),
        Lang::En => format!("{en} {who}"),
        Lang::Nl => format!("{who} {nl}"),
        Lang::De => format!("{who} {de}"),
    };
    let position = number("position");
    Some(match (action.service.as_str(), action.entity.domain()) {
        ("turn_on", "scene") => around("attivare", "activate", "te activeren", "zu aktivieren"),
        ("turn_on", "script") => around("avviare", "run", "te starten", "zu starten"),
        ("turn_on", _) => around("accendere", "turn on", "aan te zetten", "einzuschalten"),
        ("turn_off", _) => around("spegnere", "turn off", "uit te zetten", "auszuschalten"),
        ("open_cover" | "open_valve", _) => around("aprire", "open", "te openen", "zu öffnen"),
        ("close_cover" | "close_valve", _) => {
            around("chiudere", "close", "te sluiten", "zu schließen")
        }
        ("stop_cover" | "stop_valve", _) => around("fermare", "stop", "te stoppen", "zu stoppen"),
        ("set_cover_position" | "set_valve_position", _) => match position? {
            0.0 => around("chiudere", "close", "te sluiten", "zu schließen"),
            100.0 => around("aprire", "open", "te openen", "zu öffnen"),
            p => match lang {
                Lang::It => format!("spostare {who} al {p}%"),
                Lang::En => format!("move {who} to {p}%"),
                Lang::Nl => format!("{who} naar {p}% te zetten"),
                Lang::De => format!("{who} auf {p}% zu stellen"),
            },
        },
        ("set_temperature", _) => {
            let t = number("temperature")?.to_string();
            match lang {
                Lang::It => format!("portare {who} a {}°", t.replace('.', ",")),
                Lang::En => format!("set {who} to {t}°"),
                Lang::Nl => format!("{who} op {}° te zetten", t.replace('.', ",")),
                Lang::De => format!("{who} auf {}° zu stellen", t.replace('.', ",")),
            }
        }
        ("press", _) => match lang {
            Lang::It => format!("premere {who}"),
            Lang::En => format!("press {who}"),
            Lang::Nl => format!("op {who} te drukken"),
            Lang::De => format!("{who} zu drücken"),
        },
        _ => return None,
    })
}

/// What a question that needs the PIN says ([`crate::question::Needs::Pin`]): what would be done
/// and to what, so that whoever types the PIN knows what for ("Per spegnere Luce salone serve il
/// PIN."); without a verb for it, or with mixed services, the devices alone ("Per Radio salone
/// serve il PIN."). A statement, not a question: a yes is no answer to it.
pub fn pin_text(actions: &[Action], lang: Lang) -> String {
    let Some(first) = actions.first() else {
        return String::new();
    };
    let who = devices_text(actions, lang);
    let what = one_service(actions)
        .then(|| doing(&who, first, lang))
        .flatten();
    match (what, lang) {
        (Some(w), Lang::It) => format!("Per {w} serve il PIN."),
        (Some(w), Lang::En) => format!("To {w}, the PIN is needed."),
        (Some(w), Lang::Nl) => format!("Om {w} is de pincode nodig."),
        (Some(w), Lang::De) => format!("Um {w}, ist die PIN nötig."),
        (None, Lang::It) => format!("Per {who} serve il PIN."),
        (None, Lang::En) => format!("For {who}, the PIN is needed."),
        (None, Lang::Nl) => format!("Voor {who} is de pincode nodig."),
        (None, Lang::De) => format!("Für {who} ist die PIN nötig."),
    }
}

// ------------------------------------------------------------ commands for later: their words

/// What a command does, as the name of its row in the list and in Home Assistant ("Chiudi
/// Tapparella salone", "Living room blind to 20%", "Lampe ausschalten"); a service without a verb
/// here keeps its own words.
pub fn title(actions: &[Action], lang: Lang) -> String {
    let Some(first) = actions.first() else {
        return String::new();
    };
    let who = devices_text(actions, lang);
    let number = |k: &str| first.data.get(k).and_then(Value::as_f64);
    let to = |it: &str, en: &str, nl: &str, de: &str, what: String| {
        format!("{who} {} {what}", lang.pick(it, en, nl, de))
    };
    let verb = match (first.service.as_str(), first.entity.domain()) {
        ("turn_on", "scene") => ("Attiva", "Activate", "activeren", "aktivieren"),
        ("turn_on", "script") => ("Avvia", "Run", "starten", "starten"),
        ("turn_on", _) => ("Accendi", "Turn on", "aanzetten", "einschalten"),
        ("turn_off", _) => ("Spegni", "Turn off", "uitzetten", "ausschalten"),
        ("open_cover" | "open_valve", _) => ("Apri", "Open", "openen", "öffnen"),
        ("close_cover" | "close_valve", _) => ("Chiudi", "Close", "sluiten", "schließen"),
        ("stop_cover" | "stop_valve", _) => ("Ferma", "Stop", "stoppen", "stoppen"),
        ("press", _) => ("Premi", "Press", "indrukken", "drücken"),
        ("set_cover_position" | "set_valve_position", _) => match number("position") {
            Some(0.0) => ("Chiudi", "Close", "sluiten", "schließen"),
            Some(100.0) => ("Apri", "Open", "openen", "öffnen"),
            p => return to("al", "to", "naar", "auf", format!("{}%", p.unwrap_or(0.0))),
        },
        ("set_temperature", _) if number("temperature").is_some() => {
            let t = number("temperature").unwrap_or(0.0).to_string();
            let t = lang.pick(
                t.replace('.', ","),
                t.clone(),
                t.replace('.', ","),
                t.replace('.', ","),
            );
            return to("a", "to", "op", "auf", format!("{t}°"));
        }
        (service, _) => return format!("{who}: {}", service.replace('_', " ")),
    };
    // "Accendi Luce cucina al 30%".
    let level = match (first.service.as_str(), number("brightness_pct")) {
        ("turn_on", Some(p)) => {
            format!(" {} {p}%", lang.pick("al", "at", "op", "auf"))
        }
        _ => String::new(),
    };
    match lang {
        Lang::It => format!("{} {who}{level}", verb.0),
        Lang::En => format!("{} {who}{level}", verb.1),
        Lang::Nl => format!("{who} {}{level}", verb.2),
        Lang::De => format!("{who}{level} {}", verb.3),
    }
}

const DAY: i64 = 86_400;
const IT_DAYS: [&str; 7] = [
    "lunedì",
    "martedì",
    "mercoledì",
    "giovedì",
    "venerdì",
    "sabato",
    "domenica",
];
const EN_DAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const NL_DAYS: [&str; 7] = [
    "maandag",
    "dinsdag",
    "woensdag",
    "donderdag",
    "vrijdag",
    "zaterdag",
    "zondag",
];
const DE_DAYS: [&str; 7] = [
    "Montag",
    "Dienstag",
    "Mittwoch",
    "Donnerstag",
    "Freitag",
    "Samstag",
    "Sonntag",
];
const IT_MONTHS: [&str; 12] = [
    "gennaio",
    "febbraio",
    "marzo",
    "aprile",
    "maggio",
    "giugno",
    "luglio",
    "agosto",
    "settembre",
    "ottobre",
    "novembre",
    "dicembre",
];
const EN_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const NL_MONTHS: [&str; 12] = [
    "januari",
    "februari",
    "maart",
    "april",
    "mei",
    "juni",
    "juli",
    "augustus",
    "september",
    "oktober",
    "november",
    "december",
];
const DE_MONTHS: [&str; 12] = [
    "Januar",
    "Februar",
    "März",
    "April",
    "Mai",
    "Juni",
    "Juli",
    "August",
    "September",
    "Oktober",
    "November",
    "Dezember",
];

/// The name of a day of the week (0 = Monday).
fn weekday_name(d: i64, lang: Lang) -> &'static str {
    lang.pick(IT_DAYS, EN_DAYS, NL_DAYS, DE_DAYS)[d.rem_euclid(7) as usize]
}

/// A date without its preposition: "3 gennaio", "January 3", "3 januari", "3. Januar", with the
/// year when it is not the one of `today` (days since 1970-01-01).
fn date_text(day: i64, today: i64, lang: Lang) -> String {
    let text = crate::later::date(day);
    let part = |r: std::ops::Range<usize>| text.get(r).and_then(|s| s.parse::<usize>().ok());
    let month = part(5..7).unwrap_or(1).clamp(1, 12) - 1;
    let d = part(8..10).unwrap_or(1);
    let year = match text.get(..4) {
        Some(y) if crate::later::date(today).get(..4) != Some(y) => {
            format!("{}{y}", if lang == Lang::En { ", " } else { " " })
        }
        _ => String::new(),
    };
    match lang {
        Lang::It if d == 1 => format!("1° {}{year}", IT_MONTHS[month]),
        Lang::It => format!("{d} {}{year}", IT_MONTHS[month]),
        Lang::En => format!("{} {d}{year}", EN_MONTHS[month]),
        Lang::Nl => format!("{d} {}{year}", NL_MONTHS[month]),
        Lang::De => format!("{d}. {}{year}", DE_MONTHS[month]),
    }
}

/// `date_text` with "the": "il 3 gennaio", "l'8 gennaio".
fn it_date(prefix: (&str, &str), date: &str) -> String {
    let vowel = date.starts_with("8 ") || date.starts_with("11 ");
    if vowel {
        format!("{}{date}", prefix.1)
    } else {
        format!("{} {date}", prefix.0)
    }
}

/// When a command runs, to begin a sentence with: "Domani alle 8:00", "On Monday at 8:00", "Dal
/// lunedì al venerdì alle 7:30". A repeating one that begins later than its next natural time
/// says from when.
pub fn when_text(timing: &Timing, now: i64, zone: Zone, lang: Lang) -> String {
    let local = |t: i64| t + zone(t);
    let today = local(now).div_euclid(DAY);
    let (second, days) = match *timing {
        Timing::Once { at, offset } => ((at + offset).rem_euclid(DAY), None),
        Timing::Every { days, second, .. } => (second as i64, Some(days)),
    };
    let hour = second / 3600;
    let clock = format!("{hour}:{:02}", second % 3600 / 60);
    let at = match lang {
        Lang::It if hour == 1 => format!("all'{clock}"),
        Lang::It => format!("alle {clock}"),
        Lang::En => format!("at {clock}"),
        Lang::Nl => format!("om {clock}"),
        Lang::De => format!("um {clock} Uhr"),
    };
    let day = match (days, *timing) {
        (None, Timing::Once { at, offset }) => {
            let day = (at + offset).div_euclid(DAY);
            match day - today {
                0 => lang.pick("Oggi", "Today", "Vandaag", "Heute").to_string(),
                1 => lang
                    .pick("Domani", "Tomorrow", "Morgen", "Morgen")
                    .to_string(),
                2..=6 => {
                    let d = weekday_name(day + 3, lang);
                    match lang {
                        Lang::En => format!("On {d}"),
                        Lang::De => format!("Am {d}"),
                        _ => capital(d),
                    }
                }
                _ => {
                    let d = date_text(day, today, lang);
                    match lang {
                        Lang::It => it_date(("Il", "L'"), &d),
                        Lang::En => format!("On {d}"),
                        Lang::Nl => format!("Op {d}"),
                        Lang::De => format!("Am {d}"),
                    }
                }
            }
        }
        (Some(Days::All), _) => lang
            .pick("Ogni giorno", "Every day", "Elke dag", "Jeden Tag")
            .to_string(),
        (Some(Days::Weekdays), _) => lang
            .pick(
                "Dal lunedì al venerdì",
                "Monday to Friday",
                "Maandag tot en met vrijdag",
                "Montag bis Freitag",
            )
            .to_string(),
        (Some(Days::Weekend), _) => lang
            .pick(
                "Sabato e domenica",
                "Saturday and Sunday",
                "Zaterdag en zondag",
                "Samstag und Sonntag",
            )
            .to_string(),
        (Some(Days::One(d)), _) => {
            let d = weekday_name(d as i64, lang);
            match lang {
                Lang::It => format!("Ogni {d}"),
                Lang::En => format!("Every {d}"),
                Lang::Nl => format!("Elke {d}"),
                Lang::De => format!("Jeden {d}"),
            }
        }
        (None, Timing::Every { .. }) => String::new(),
    };
    // "Every day at 8:00" that begins next month is not every day.
    let from = match *timing {
        Timing::Every { days, second, .. } => {
            let soon = Timing::Every {
                days,
                from: today,
                second,
            };
            let first = timing.next(now, zone);
            first.filter(|_| first != soon.next(now, zone))
        }
        Timing::Once { .. } => None,
    };
    let from = from.map_or(String::new(), |t| {
        let d = date_text(local(t).div_euclid(DAY), today, lang);
        match lang {
            Lang::It => format!(" {}", it_date(("dal", "dall'"), &d)),
            Lang::En => format!(" from {d}"),
            Lang::Nl => format!(" vanaf {d}"),
            Lang::De => format!(" ab dem {d}"),
        }
    });
    format!("{day} {at}{from}")
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

fn small(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or(String::new(), |f| f.to_lowercase().chain(c).collect())
}

/// The question before a command for later: what [`question_text`] asks, with the day and the
/// time in front ("Domani alle 8:00 chiudo Tapparella salone?", "Tomorrow at 8:00, close Living
/// room blind?"). Without the question mark it is what is about to be set.
pub fn later_question(actions: &[Action], when: &str, lang: Lang) -> String {
    let q = question_text(actions, lang);
    // The verb comes first in Italian and English; a device's name keeps its capital.
    let named = actions
        .first()
        .is_some_and(|a| q.starts_with(&a.entity.full_name()));
    match lang {
        Lang::It if !named => format!("{when} {}", small(&q)),
        Lang::En if !named => format!("{when}, {}", small(&q)),
        Lang::En => format!("{when}, {q}"),
        _ => format!("{when} {q}"),
    }
}

/// The same for a command that needs the PIN ([`pin_text`]): "Domani alle 8:00: per spegnere Luce
/// salone serve il PIN."
pub fn later_pin_text(actions: &[Action], when: &str, lang: Lang) -> String {
    let t = pin_text(actions, lang);
    match lang {
        Lang::De => format!("{when}: {t}"),
        _ => format!("{when}: {}", small(&t)),
    }
}

/// Up to these many are all named in a question; of more, the first [`FEW`] - 1.
const FEW: usize = 3;
/// The others that the body's screen names under a question whether to cancel (`names_rest`).
const ON_SCREEN: usize = 5;

/// The most commands of one question whether to cancel: all of them named, said or on the screen,
/// where the PIN's keys leave no room for more than the question.
pub fn most_to_cancel(pin: bool) -> usize {
    if pin { FEW } else { FEW - 1 + ON_SCREEN }
}

/// The names of `items`, and how many more there are.
fn first_few<T>(items: &[T]) -> (&[T], usize) {
    match items.len() {
        n if n > FEW => (&items[..FEW - 1], n - (FEW - 1)),
        _ => (items, 0),
    }
}

/// The question before commands for later are taken away: which they are (name, when it runs, ""
/// = not known), so that who said "the blind at ten" hears that it is the one at seven ("Tolgo
/// Apri Tapparella salone, dal lunedì al venerdì alle 7:00?"). Its verb is none of the words that
/// say no to a question.
pub fn cancel_question(items: &[(String, String)], lang: Lang) -> String {
    let n = items.len();
    let list = cancel_list(items, lang);
    match (lang, n > FEW) {
        (Lang::It, false) => format!("Tolgo {list}?"),
        (Lang::It, true) => format!("Tolgo {n} comandi: {list}?"),
        (Lang::En, false) => format!("Remove {list}?"),
        (Lang::En, true) => format!("Remove {n} commands: {list}?"),
        (Lang::Nl, false) => format!("Verwijderen: {list}?"),
        (Lang::Nl, true) => format!("{n} opdrachten verwijderen: {list}?"),
        (Lang::De, false) => format!("Löschen: {list}?"),
        (Lang::De, true) => format!("{n} Befehle löschen: {list}?"),
    }
}

/// "A, tomorrow at 8:00; B, every day at 9:00; and 3 more".
fn cancel_list(items: &[(String, String)], lang: Lang) -> String {
    let (named, more) = first_few(items);
    let mut parts: Vec<String> = named
        .iter()
        .map(|(name, when)| match when.is_empty() {
            true => name.clone(),
            false => format!("{name}, {}", small_when(when, lang)),
        })
        .collect();
    if more > 0 {
        parts.push(match lang {
            Lang::It => format!("altri {more}"),
            Lang::En => format!("{more} more"),
            Lang::Nl => format!("nog {more}"),
            Lang::De => format!("{more} weitere"),
        });
    }
    match parts.split_last() {
        Some((last, rest)) if !rest.is_empty() => {
            format!("{}; {} {last}", rest.join("; "), and(lang))
        }
        _ => parts.concat(),
    }
}

fn and(lang: Lang) -> &'static str {
    lang.pick("e", "and", "en", "und")
}

/// "X (tomorrow at 8:00)": one of them on the screen.
pub fn cancel_name(name: &str, when: &str, lang: Lang) -> String {
    match when.is_empty() {
        true => name.into(),
        false => format!("{name} ({})", small_when(when, lang)),
    }
}

fn quoted(name: &str, lang: Lang) -> String {
    match lang {
        Lang::It => format!("«{name}»"),
        Lang::De => format!("\u{201e}{name}\u{201c}"),
        _ => format!("\u{201c}{name}\u{201d}"),
    }
}

/// The same when one of them needs the PIN ([`most_to_cancel`]: all of them named).
pub fn cancel_pin_text(items: &[(String, String)], lang: Lang) -> String {
    let names: Vec<String> = items
        .iter()
        .map(|(name, when)| cancel_name(&quoted(name, lang), when, lang))
        .collect();
    let which = match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => {
            format!("{} {} {last}", rest.join(", "), and(lang))
        }
        _ => names.concat(),
    };
    match lang {
        Lang::It => format!("Per annullare {which} serve il PIN."),
        Lang::En => format!("To cancel {which}, the PIN is needed."),
        Lang::Nl => format!("Om {which} te annuleren is de pincode nodig."),
        Lang::De => format!("Um {which} abzubrechen, ist die PIN nötig."),
    }
}

/// The reminders that just went, before a question about the rest: what the model would say is
/// not heard then.
pub fn reminders_gone(items: &[(String, String)], lang: Lang) -> String {
    let list: Vec<String> = items
        .iter()
        .map(|(text, when)| format!("{}, {}", quoted(text, lang), small_when(when, lang)))
        .collect();
    let list = list.join("; ");
    match lang {
        Lang::It => format!("Promemoria tolto: {list}."),
        Lang::En => format!("Reminder removed: {list}."),
        Lang::Nl => format!("Geheugensteuntje verwijderd: {list}."),
        Lang::De => format!("Erinnerung gelöscht: {list}."),
    }
}

/// [`when_text`] inside a sentence: the names of the days keep their capital in English and
/// German.
fn small_when(when: &str, lang: Lang) -> String {
    let keeps = match lang {
        Lang::En => EN_DAYS.iter().any(|d| when.starts_with(d)),
        Lang::De => DE_DAYS.iter().any(|d| when.starts_with(d)),
        _ => false,
    };
    if keeps { when.into() } else { small(when) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan2(h: &[Entity], args: &Value) -> Result<Vec<Action>, String> {
        plan3(h, args, &|_| false)
    }

    /// Without a sentence.
    fn plan3(
        h: &[Entity],
        args: &Value,
        never: &dyn Fn(&Entity) -> bool,
    ) -> Result<Vec<Action>, String> {
        let mut rooms: Vec<crate::ha::Room> = Vec::new();
        for e in h.iter().filter(|e| !e.area.is_empty()) {
            if !rooms.iter().any(|r| r.id == e.area_id) {
                rooms.push(crate::ha::Room {
                    id: e.area_id.clone(),
                    names: vec![e.area.clone()],
                    floor: Vec::new(),
                });
            }
        }
        let aim = Aim {
            exposed: h,
            rooms: &rooms,
            here: "",
            said: None,
        };
        plan(&aim, args, never)
    }

    fn ent(id: &str, name: &str, area: &str) -> Entity {
        Entity {
            entity_id: id.into(),
            name: name.into(),
            device: String::new(),
            area: area.into(),
            area_id: area.to_lowercase().replace(' ', "_"),
            state: "on".into(),
            device_class: String::new(),
            attributes: json!({}),
            members: Vec::new(),
            reach: Vec::new(),
        }
    }

    fn house() -> Vec<Entity> {
        let mut group = ent("light.office", "Office", "Office");
        group.members = vec!["light.office_left".into(), "light.office_right".into()];
        vec![
            ent("light.kitchen", "Kitchen light", "Kitchen"),
            ent("light.office_left", "Office left", "Office"),
            ent("light.office_right", "Office right", "Office"),
            group,
            ent("cover.living_left", "Living left", "Living room"),
            ent("cover.living_right", "Living right", "Living room"),
            ent("valve.garden", "Garden water", ""),
            ent("media_player.tv", "TV", "Living room"),
        ]
    }

    fn ids(a: &[Action]) -> Vec<(&str, &str)> {
        a.iter()
            .map(|a| (a.entity.entity_id.as_str(), a.service.as_str()))
            .collect()
    }

    #[test]
    fn targets_by_id_list_or_area() {
        let h = house();
        let p = plan2(
            &h,
            &json!({"entity_id": "cover.living_left", "service": "close"}),
        )
        .unwrap();
        assert_eq!(ids(&p), [("cover.living_left", "close_cover")]);
        let p = plan2(
            &h,
            &json!({"area": "living room", "domain": "cover", "service": "chiudi"}),
        )
        .unwrap();
        assert_eq!(p.len(), 2);
        let p = plan2(&h, &json!({"area": "Office", "service": "spegni"})).unwrap();
        assert_eq!(
            ids(&p),
            [
                ("light.office_left", "turn_off"),
                ("light.office_right", "turn_off")
            ]
        );
        // A group alone stays a group; duplicates go.
        let p = plan2(
            &h,
            &json!({"entity_ids": ["light.office", "light.office"], "service": "on"}),
        )
        .unwrap();
        assert_eq!(ids(&p), [("light.office", "turn_on")]);
        // Names instead of ids.
        let p = plan2(
            &h,
            &json!({"entity_id": "light.kitchen_light", "service": "off"}),
        )
        .unwrap();
        assert_eq!(ids(&p), [("light.kitchen", "turn_off")]);
        let e = plan2(&h, &json!({"area": "Attic", "service": "off"})).unwrap_err();
        assert!(e.contains("Kitchen") && e.contains("Office"), "{e}");
        let e = plan2(&h, &json!({"service": "off"})).unwrap_err();
        assert!(e.contains("which devices"), "{e}");
        assert!(plan2(&h, &json!({"entity_id": "light.nope", "service": "off"})).is_err());
    }

    #[test]
    fn the_service_table() {
        let h = house();
        let e = plan2(
            &h,
            &json!({"entity_id": "cover.living_left", "service": "toggle"}),
        )
        .unwrap_err();
        assert!(
            e.contains("open_cover, close_cover, stop_cover, set_cover_position"),
            "{e}"
        );
        assert!(
            plan2(
                &h,
                &json!({"entity_id": "cover.living_left", "service": "set_cover_tilt_position"})
            )
            .is_err()
        );
        let p = plan2(&h,
            &json!({"entity_id": "valve.garden", "service": "set_position", "data": {"position": 0}}),
        )
        .unwrap();
        assert_eq!(ids(&p), [("valve.garden", "set_valve_position")]);
        assert_eq!(p[0].data, json!({"position": 0}));
        let p = plan2(
            &h,
            &json!({"entity_id": "media_player.tv", "service": "stop"}),
        )
        .unwrap();
        assert_eq!(ids(&p), [("media_player.tv", "media_stop")]);
        let e = plan2(&h,
            &json!({"entity_id": "cover.living_left", "service": "close_cover", "data": {"brightness_pct": 10}}),
        )
        .unwrap_err();
        assert!(e.contains("takes no data"), "{e}");
        let e = plan2(
            &h,
            &json!({"entity_id": "light.kitchen", "service": "turn_on", "data": {"position": 10}}),
        )
        .unwrap_err();
        assert!(e.contains("brightness_pct"), "{e}");
        assert!(plan2(&h, &json!({"entity_id": "light.kitchen", "service": "turn_on", "data": {"brightness_pct": 101}})).is_err());
        let p = plan2(&h,
            &json!({"entity_id": "light.kitchen", "service": "turn_on", "data": {"brightness_pct": 30, "entity_id": "light.x"}}),
        )
        .unwrap();
        assert_eq!(p[0].data, json!({"brightness_pct": 30}));
        // Every target must take the service.
        assert!(plan2(&h, &json!({"entity_ids": ["light.kitchen", "cover.living_left"], "service": "turn_off"})).is_err());
        assert!(canonical("lock", "unlock").is_err());
        // A device never controlled by voice comes back as asked, to be refused.
        let mut h = h;
        h.push(ent("lock.front", "Front door", ""));
        let never = |e: &Entity| e.domain() == "lock";
        let p = plan3(
            &h,
            &json!({"entity_ids": ["light.kitchen", "lock.front"], "service": "turn_off"}),
            &never,
        )
        .unwrap();
        assert_eq!(
            ids(&p),
            [("light.kitchen", "turn_off"), ("lock.front", "turn_off")]
        );
        assert!(
            plan3(
                &h,
                &json!({"entity_id": "lock.front", "service": "unlock"}),
                &|_: &Entity| false
            )
            .is_err()
        );
    }

    #[test]
    fn questions_in_the_user_words() {
        let q = confirm_question;
        assert_eq!(
            q("Tapparella salone", "close_cover", &json!({}), Lang::It),
            "Chiudo Tapparella salone?"
        );
        assert_eq!(
            q("Living blind", "open_cover", &json!({}), Lang::En),
            "Open Living blind?"
        );
        assert_eq!(
            q(
                "Tapparella salone",
                "set_cover_position",
                &json!({"position": 30}),
                Lang::It
            ),
            "Sposto Tapparella salone al 30%?"
        );
        assert_eq!(
            q("X", "set_cover_position", &json!({"position": 0}), Lang::It),
            "Chiudo X?"
        );
        assert_eq!(
            q(
                "X",
                "set_valve_position",
                &json!({"position": 100}),
                Lang::En
            ),
            "Open X?"
        );
        assert_eq!(
            q("X", "set_foo", &json!({}), Lang::It),
            "X (set foo): confermi?"
        );
        let h = house();
        let two = plan2(
            &h,
            &json!({"area": "Living room", "domain": "cover", "service": "close"}),
        )
        .unwrap();
        assert_eq!(
            question_text(&two, Lang::It),
            "Chiudo Living left e Living right?"
        );
        assert_eq!(
            question_text(&two, Lang::En),
            "Close Living left and Living right?"
        );
        let mut five = two.clone();
        for i in 0..3 {
            let mut a = two[0].clone();
            a.entity.entity_id = format!("cover.x{i}");
            five.push(a);
        }
        assert_eq!(
            question_text(&five, Lang::It),
            "Chiudo 5 tapparelle in Living room?"
        );
        assert_eq!(
            question_text(&five, Lang::En),
            "Close 5 blinds in Living room?"
        );
        let mut spread = five.clone();
        spread[4].entity.area = "Office".into();
        assert_eq!(question_text(&spread, Lang::It), "Chiudo 5 tapparelle?");
        let mut kinds = five.clone();
        kinds[4].entity.entity_id = "light.x".into();
        assert_eq!(
            question_text(&kinds, Lang::It),
            "Chiudo 5 dispositivi in Living room?"
        );
        let mut mixed = two.clone();
        mixed[1].service = "open_cover".into();
        assert_eq!(question_text(&mixed, Lang::It), "Confermo 2 comandi?");
        assert_eq!(question_text(&mixed, Lang::En), "Confirm 2 commands?");
        // Dutch: the verb last, as an infinitive.
        assert_eq!(
            q("Rolluik woonkamer", "close_cover", &json!({}), Lang::Nl),
            "Rolluik woonkamer sluiten?"
        );
        assert_eq!(
            q("Keukenlamp", "turn_on", &json!({}), Lang::Nl),
            "Keukenlamp aanzetten?"
        );
        assert_eq!(
            q(
                "X",
                "set_cover_position",
                &json!({"position": 30}),
                Lang::Nl
            ),
            "X naar 30% zetten?"
        );
        assert_eq!(
            q("X", "set_foo", &json!({}), Lang::Nl),
            "X (set foo): bevestigen?"
        );
        assert_eq!(
            question_text(&two, Lang::Nl),
            "Living left en Living right sluiten?"
        );
        assert_eq!(
            question_text(&five, Lang::Nl),
            "5 rolluiken in Living room sluiten?"
        );
        assert_eq!(
            question_text(&kinds, Lang::Nl),
            "5 apparaten in Living room sluiten?"
        );
        assert_eq!(question_text(&mixed, Lang::Nl), "2 opdrachten bevestigen?");
        assert_eq!(Lang::of("nl-NL"), Lang::Nl);
        assert_eq!(Lang::of("it"), Lang::It);
        // German: the verb last, as an infinitive.
        assert_eq!(
            q("Rollladen Wohnzimmer", "close_cover", &json!({}), Lang::De),
            "Rollladen Wohnzimmer schließen?"
        );
        assert_eq!(
            q("Küchenlampe", "turn_on", &json!({}), Lang::De),
            "Küchenlampe einschalten?"
        );
        assert_eq!(
            q(
                "X",
                "set_cover_position",
                &json!({"position": 30}),
                Lang::De
            ),
            "X auf 30% stellen?"
        );
        assert_eq!(
            q("X", "set_foo", &json!({}), Lang::De),
            "X (set foo): bestätigen?"
        );
        assert_eq!(
            question_text(&two, Lang::De),
            "Living left und Living right schließen?"
        );
        assert_eq!(
            question_text(&five, Lang::De),
            "5 Rollläden in Living room schließen?"
        );
        assert_eq!(
            question_text(&kinds, Lang::De),
            "5 Geräte in Living room schließen?"
        );
        assert_eq!(question_text(&mixed, Lang::De), "2 Befehle bestätigen?");
        assert_eq!(Lang::of("de-DE"), Lang::De);
        assert_eq!(Lang::of("fr"), Lang::En);
    }

    #[test]
    fn the_pin_says_what_it_is_for() {
        let one = |id: &str, name: &str, service: &str, data: Value| {
            vec![Action {
                entity: ent(id, name, "Living room"),
                service: service.into(),
                data,
            }]
        };
        let light = one(
            "light.living",
            "Living room light",
            "turn_off",
            json!({"transition": 2}),
        );
        for (lang, text) in [
            (Lang::It, "Per spegnere Living room light serve il PIN."),
            (
                Lang::En,
                "To turn off Living room light, the PIN is needed.",
            ),
            (
                Lang::Nl,
                "Om Living room light uit te zetten is de pincode nodig.",
            ),
            (
                Lang::De,
                "Um Living room light auszuschalten, ist die PIN nötig.",
            ),
        ] {
            assert_eq!(pin_text(&light, lang), text);
        }
        let it = |a: &[Action]| pin_text(a, Lang::It);
        let at = |p: i64| {
            one(
                "cover.x",
                "Tenda",
                "set_cover_position",
                json!({"position": p}),
            )
        };
        assert_eq!(it(&at(0)), "Per chiudere Tenda serve il PIN.");
        assert_eq!(it(&at(100)), "Per aprire Tenda serve il PIN.");
        assert_eq!(it(&at(30)), "Per spostare Tenda al 30% serve il PIN.");
        let warm = one(
            "climate.x",
            "Termostato",
            "set_temperature",
            json!({"temperature": 21.5}),
        );
        assert_eq!(it(&warm), "Per portare Termostato a 21,5° serve il PIN.");
        assert_eq!(
            pin_text(&warm, Lang::En),
            "To set Termostato to 21.5°, the PIN is needed."
        );
        for (id, service, text) in [
            ("scene.x", "turn_on", "Per attivare X serve il PIN."),
            ("script.x", "turn_on", "Per avviare X serve il PIN."),
            ("button.x", "press", "Per premere X serve il PIN."),
            ("valve.x", "open_valve", "Per aprire X serve il PIN."),
            // No verb for it: the device alone.
            ("media_player.x", "volume_up", "Per X serve il PIN."),
            // No position, no temperature to say.
            ("cover.x", "set_cover_position", "Per X serve il PIN."),
            ("climate.x", "set_temperature", "Per X serve il PIN."),
        ] {
            assert_eq!(it(&one(id, "X", service, json!({}))), text);
        }
        // Several: by name up to three, then by kind and room; mixed services: only the devices.
        let mut two = light.clone();
        two.extend(one("switch.tv", "TV", "turn_off", json!({"transition": 2})));
        assert_eq!(
            it(&two),
            "Per spegnere Living room light e TV serve il PIN."
        );
        two[1].service = "toggle".into();
        for (lang, text) in [
            (Lang::It, "Per Living room light e TV serve il PIN."),
            (Lang::En, "For Living room light and TV, the PIN is needed."),
            (
                Lang::Nl,
                "Voor Living room light en TV is de pincode nodig.",
            ),
            (Lang::De, "Für Living room light und TV ist die PIN nötig."),
        ] {
            assert_eq!(pin_text(&two, lang), text);
        }
        let four = vec![light[0].clone(); 4];
        assert_eq!(
            it(&four),
            "Per spegnere 4 luci in Living room serve il PIN."
        );
        assert_eq!(it(&[]), "");
    }

    #[test]
    fn a_command_for_later_has_a_name() {
        let named = |id: &str, service: &str, data: Value| {
            let a = [Action {
                entity: ent(id, "X", "Study"),
                service: service.into(),
                data,
            }];
            [Lang::It, Lang::En, Lang::Nl, Lang::De].map(|l| title(&a, l))
        };
        for (id, service, data, texts) in [
            (
                "light.x",
                "turn_off",
                json!({"transition": 2}),
                ["Spegni X", "Turn off X", "X uitzetten", "X ausschalten"],
            ),
            (
                "light.x",
                "turn_on",
                json!({"brightness_pct": 30}),
                [
                    "Accendi X al 30%",
                    "Turn on X at 30%",
                    "X aanzetten op 30%",
                    "X auf 30% einschalten",
                ],
            ),
            (
                "cover.x",
                "set_cover_position",
                json!({"position": 20}),
                ["X al 20%", "X to 20%", "X naar 20%", "X auf 20%"],
            ),
            (
                "valve.x",
                "set_valve_position",
                json!({"position": 0}),
                ["Chiudi X", "Close X", "X sluiten", "X schließen"],
            ),
            (
                "climate.x",
                "set_temperature",
                json!({"temperature": 20.5}),
                ["X a 20,5°", "X to 20.5°", "X op 20,5°", "X auf 20,5°"],
            ),
            (
                "script.x",
                "turn_on",
                json!({}),
                ["Avvia X", "Run X", "X starten", "X starten"],
            ),
            (
                "media_player.x",
                "media_pause",
                json!({}),
                [
                    "X: media pause",
                    "X: media pause",
                    "X: media pause",
                    "X: media pause",
                ],
            ),
        ] {
            assert_eq!(named(id, service, data), texts);
        }
        assert_eq!(title(&[], Lang::It), "");
    }

    #[test]
    fn when_it_runs_in_words() {
        use crate::later::Repeat;
        let ts = |s: &str| crate::clock::parse_rfc3339(s).unwrap();
        let zone = |_: i64| 3600;
        // Thursday 31 December 2026.
        let now = ts("2026-12-31T21:00:00+01:00");
        let when = |at: &str, repeat| {
            let t = Timing::new(ts(at), repeat, now, &zone, 3600).unwrap();
            [Lang::It, Lang::En, Lang::Nl, Lang::De].map(|l| when_text(&t, now, &zone, l))
        };
        for (at, repeat, texts) in [
            (
                "2026-12-31T21:30:00+01:00",
                Repeat::Once,
                [
                    "Oggi alle 21:30",
                    "Today at 21:30",
                    "Vandaag om 21:30",
                    "Heute um 21:30 Uhr",
                ],
            ),
            (
                "2027-01-01T01:05:00+01:00",
                Repeat::Once,
                [
                    "Domani all'1:05",
                    "Tomorrow at 1:05",
                    "Morgen om 1:05",
                    "Morgen um 1:05 Uhr",
                ],
            ),
            (
                "2027-01-04T08:00:00+01:00",
                Repeat::Once,
                [
                    "Lunedì alle 8:00",
                    "On Monday at 8:00",
                    "Maandag om 8:00",
                    "Am Montag um 8:00 Uhr",
                ],
            ),
            (
                "2027-01-08T08:00:00+01:00",
                Repeat::Once,
                [
                    "L'8 gennaio 2027 alle 8:00",
                    "On January 8, 2027 at 8:00",
                    "Op 8 januari 2027 om 8:00",
                    "Am 8. Januar 2027 um 8:00 Uhr",
                ],
            ),
            (
                "2027-01-01T08:00:00+01:00",
                Repeat::Daily,
                [
                    "Ogni giorno alle 8:00",
                    "Every day at 8:00",
                    "Elke dag om 8:00",
                    "Jeden Tag um 8:00 Uhr",
                ],
            ),
            (
                "2027-02-01T08:00:00+01:00",
                Repeat::Daily,
                [
                    "Ogni giorno alle 8:00 dal 1° febbraio 2027",
                    "Every day at 8:00 from February 1, 2027",
                    "Elke dag om 8:00 vanaf 1 februari 2027",
                    "Jeden Tag um 8:00 Uhr ab dem 1. Februar 2027",
                ],
            ),
            (
                "2027-01-04T08:00:00+01:00",
                Repeat::Weekly,
                [
                    "Ogni lunedì alle 8:00",
                    "Every Monday at 8:00",
                    "Elke maandag om 8:00",
                    "Jeden Montag um 8:00 Uhr",
                ],
            ),
            (
                "2027-01-01T07:30:00+01:00",
                Repeat::Weekdays,
                [
                    "Dal lunedì al venerdì alle 7:30",
                    "Monday to Friday at 7:30",
                    "Maandag tot en met vrijdag om 7:30",
                    "Montag bis Freitag um 7:30 Uhr",
                ],
            ),
            (
                "2027-01-11T09:00:00+01:00",
                Repeat::Weekend,
                [
                    "Sabato e domenica alle 9:00 dal 16 gennaio 2027",
                    "Saturday and Sunday at 9:00 from January 16, 2027",
                    "Zaterdag en zondag om 9:00 vanaf 16 januari 2027",
                    "Samstag und Sonntag um 9:00 Uhr ab dem 16. Januar 2027",
                ],
            ),
        ] {
            assert_eq!(when(at, repeat), texts);
        }
        // This year has no year; the first Saturday to come is not "from".
        let june = ts("2027-06-01T12:00:00+01:00");
        let t = Timing::new(
            ts("2027-06-11T08:00:00+01:00"),
            Repeat::Once,
            june,
            &zone,
            3600,
        );
        assert_eq!(
            when_text(&t.unwrap(), june, &zone, Lang::It),
            "L'11 giugno alle 8:00"
        );
        let t = Timing::new(
            ts("2027-06-02T08:00:00+01:00"),
            Repeat::Weekend,
            june,
            &zone,
            3600,
        );
        assert_eq!(
            when_text(&t.unwrap(), june, &zone, Lang::En),
            "Saturday and Sunday at 8:00"
        );
    }

    #[test]
    fn the_question_says_when() {
        let a = |service: &str, data: Value| {
            vec![Action {
                entity: ent("cover.x", "Blind", "Study"),
                service: service.into(),
                data,
            }]
        };
        let close = a("close_cover", json!({}));
        for (lang, when, question, pin) in [
            (
                Lang::It,
                "Domani alle 8:00",
                "Domani alle 8:00 chiudo Blind?",
                "Domani alle 8:00: per chiudere Blind serve il PIN.",
            ),
            (
                Lang::En,
                "Tomorrow at 8:00",
                "Tomorrow at 8:00, close Blind?",
                "Tomorrow at 8:00: to close Blind, the PIN is needed.",
            ),
            (
                Lang::Nl,
                "Morgen om 8:00",
                "Morgen om 8:00 Blind sluiten?",
                "Morgen om 8:00: om Blind te sluiten is de pincode nodig.",
            ),
            (
                Lang::De,
                "Morgen um 8:00 Uhr",
                "Morgen um 8:00 Uhr Blind schließen?",
                "Morgen um 8:00 Uhr: Um Blind zu schließen, ist die PIN nötig.",
            ),
        ] {
            assert_eq!(later_question(&close, when, lang), question);
            assert_eq!(later_pin_text(&close, when, lang), pin);
        }
        // A service without a verb: the device's name keeps its capital.
        let other = a("fan_only", json!({}));
        assert_eq!(
            later_question(&other, "Domani alle 8:00", Lang::It),
            "Domani alle 8:00 Blind (fan only): confermi?"
        );
        for (lang, when, text) in [
            (
                Lang::It,
                "Domani alle 8:00",
                "Per annullare «Chiudi X» (domani alle 8:00) serve il PIN.",
            ),
            (Lang::It, "", "Per annullare «Chiudi X» serve il PIN."),
            (
                Lang::En,
                "Monday to Friday at 8:00",
                "To cancel “Chiudi X” (Monday to Friday at 8:00), the PIN is needed.",
            ),
            (
                Lang::En,
                "On Monday at 8:00",
                "To cancel “Chiudi X” (on Monday at 8:00), the PIN is needed.",
            ),
            (
                Lang::De,
                "Montag bis Freitag um 8:00 Uhr",
                "Um „Chiudi X“ (Montag bis Freitag um 8:00 Uhr) abzubrechen, ist die PIN nötig.",
            ),
        ] {
            assert_eq!(
                cancel_pin_text(&[("Chiudi X".into(), when.into())], lang),
                text
            );
        }
    }

    #[test]
    fn taking_away_says_which_and_when() {
        let items = |n: usize, when: &str| -> Vec<(String, String)> {
            (["A", "B", "C", "D", "E"][..n].iter())
                .map(|x| (x.to_string(), when.to_string()))
                .collect()
        };
        for (lang, when, one, two, five) in [
            (
                Lang::It,
                "Dal lunedì al venerdì alle 7:00",
                "Tolgo A, dal lunedì al venerdì alle 7:00?",
                "Tolgo A, dal lunedì al venerdì alle 7:00; e B, dal lunedì al venerdì alle 7:00?",
                "Tolgo 5 comandi: A, dal lunedì al venerdì alle 7:00; B, dal lunedì al venerdì \
                 alle 7:00; e altri 3?",
            ),
            (
                Lang::En,
                "Every day at 7:00",
                "Remove A, every day at 7:00?",
                "Remove A, every day at 7:00; and B, every day at 7:00?",
                "Remove 5 commands: A, every day at 7:00; B, every day at 7:00; and 3 more?",
            ),
            (
                Lang::Nl,
                "Morgen om 7:00",
                "Verwijderen: A, morgen om 7:00?",
                "Verwijderen: A, morgen om 7:00; en B, morgen om 7:00?",
                "5 opdrachten verwijderen: A, morgen om 7:00; B, morgen om 7:00; en nog 3?",
            ),
            (
                Lang::De,
                "Jeden Tag um 7:00 Uhr",
                "Löschen: A, jeden Tag um 7:00 Uhr?",
                "Löschen: A, jeden Tag um 7:00 Uhr; und B, jeden Tag um 7:00 Uhr?",
                "5 Befehle löschen: A, jeden Tag um 7:00 Uhr; B, jeden Tag um 7:00 Uhr; und 3 \
                 weitere?",
            ),
        ] {
            assert_eq!(cancel_question(&items(1, when), lang), one);
            assert_eq!(cancel_question(&items(2, when), lang), two);
            assert_eq!(cancel_question(&items(5, when), lang), five);
        }
        assert_eq!(cancel_question(&items(1, ""), Lang::It), "Tolgo A?");
        assert_eq!(
            cancel_pin_text(&items(3, ""), Lang::It),
            "Per annullare «A», «B» e «C» serve il PIN."
        );
        assert_eq!(
            reminders_gone(&items(1, "Domani alle 8:00"), Lang::It),
            "Promemoria tolto: «A», domani alle 8:00."
        );
    }

    #[test]
    fn keys_ignore_the_order() {
        let h = house();
        let a = plan2(
            &h,
            &json!({"entity_ids": ["cover.living_left", "cover.living_right"], "service": "close"}),
        )
        .unwrap();
        let b = plan2(&h, &json!({"entity_ids": ["cover.living_right", "cover.living_left"], "service": "close_cover"})).unwrap();
        assert_eq!(key_of(&a), key_of(&b));
        let c = plan2(
            &h,
            &json!({"entity_ids": ["cover.living_right"], "service": "close_cover"}),
        )
        .unwrap();
        assert_ne!(key_of(&a), key_of(&c));
    }
}
