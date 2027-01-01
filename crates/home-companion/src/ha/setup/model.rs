// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The model the agent thinks with: read from the agent's own form in Home Assistant, and changed
//! through it. Nothing here knows an AI by name, nor any model: what may be chosen is what the
//! form offers, where the form has it:
//!
//! - in the first form, also while "recommended" hides it (Home Assistant 2026.12: OpenAI, Google,
//!   Anthropic), or without any "recommended" (Ollama);
//! - in the first form shown again once "recommended" is off (Google before);
//! - in a page after the first one, with "recommended" off (OpenAI and Anthropic before).
//!
//! A form that takes the model as free text (OpenAI's) offers no list: then only the one in use
//! and the one Home Assistant recommends (the field's default) may be picked.
//!
//! "Recommended" is that default, written as the model: turning the form's switch on instead would
//! drop the settings behind it (OpenAI's web search, the limits). A flow saves only at its last
//! page, so whatever is refused before leaves the agent as it was; every flow left open is
//! closed.
//!
//! A form shows only the tools that are there: those of an MCP server that is not loaded just then
//! are missing from it, and what is sent is saved. So whatever writes the agent waits for them
//! ([`waits`]).

use std::sync::Mutex;

use serde_json::{Map, Value, json};

use super::{Api, Pick, drop_flow, entry_state, fill, has_field, mcp_api, put_back, s, shown};

/// The pick that stands for the model Home Assistant recommends (no model is called so).
pub const RECOMMENDED: &str = "(recommended)";

/// The fields that hold the model.
const FIELDS: [&str; 2] = ["chat_model", "model"];
const SWITCH: &str = "recommended";

/// How many models the screen lists (an AI that resells others' may have hundreds).
pub const LISTED: usize = 100;

/// The agent's model, as its form tells it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Model {
    /// In use ("" = the form does not say).
    pub now: String,
    /// The one Home Assistant recommends ("" = the form does not say which); None: the form has
    /// no such thing.
    pub recommended: Option<String>,
    /// What the form offers, at most [`LISTED`]; empty = no list (free text).
    pub offered: Vec<Pick>,
    /// It offers more than [`LISTED`].
    pub more: bool,
    /// The list is behind "recommended", which is on: not asked yet.
    pub unread: bool,
}

/// One line of the choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub id: String,
    /// The model's name ("" = the recommended one, whichever it is).
    pub name: String,
    pub recommended: bool,
    pub on: bool,
}

impl Model {
    fn name_of(&self, id: &str) -> String {
        let named = self.offered.iter().find(|p| p.id == id);
        named.map_or_else(|| id.to_string(), |p| p.name.clone())
    }

    /// The name of the one in use ("" = the recommended one, whichever it is).
    pub fn name(&self) -> String {
        self.name_of(&self.now)
    }

    /// What may be picked: the recommended one, the one in use, the others.
    pub fn lines(&self) -> Vec<Line> {
        let line = |id: &str, name: String, recommended, on| Line {
            id: id.to_string(),
            name,
            recommended,
            on,
        };
        let mut out = Vec::new();
        let recommended = self.recommended.as_deref();
        if let Some(r) = recommended.filter(|r| !r.is_empty() || self.now.is_empty()) {
            out.push(line(RECOMMENDED, self.name_of(r), true, self.now == r));
        }
        let listed = self.offered.iter().any(|p| p.id == self.now);
        if !self.now.is_empty() && !listed && recommended != Some(&self.now) {
            out.push(line(&self.now, self.now.clone(), false, true));
        }
        out.extend(
            self.offered
                .iter()
                .filter(|p| recommended != Some(&p.id))
                .map(|p| line(&p.id, p.name.clone(), false, p.id == self.now)),
        );
        out
    }
}

/// Why the model was not changed: the locale key of the reason, and Home Assistant's own words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub key: &'static str,
    pub why: String,
}

impl Refused {
    fn new(key: &'static str) -> Refused {
        Refused {
            key,
            why: String::new(),
        }
    }
}

impl From<String> for Refused {
    fn from(why: String) -> Refused {
        Refused {
            key: "ha_failed_model",
            why,
        }
    }
}

/// Agents whose form, sent on to find the model, was saved instead of going on: not tried again
/// (each time Home Assistant would load their AI again).
static NO_MODEL: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn fields(form: &Value) -> impl Iterator<Item = &Value> {
    form.get("data_schema")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

/// The form's field with the model.
fn model_field(form: &Value) -> Option<&Value> {
    FIELDS
        .iter()
        .find_map(|n| fields(form).find(|x| s(x, "name") == *n))
}

/// "Recommended" in the form: on or off; None: there is none.
fn switch(form: &Value) -> Option<bool> {
    let x = fields(form).find(|x| s(x, "name") == SWITCH)?;
    Some(shown(x) == Some(&json!(true)))
}

/// The options of a field, as a selector (`{value, label}` or plain words) or as Home Assistant's
/// older lists (`[value, label]`) have them.
fn options(field: &Value) -> Vec<Pick> {
    let text = |v: &Value| v.as_str().map(String::from);
    field
        .pointer("/selector/select/options")
        .or_else(|| field.get("options"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|o| {
            let (id, name) = match o {
                Value::Array(a) => (a.first().and_then(text)?, a.get(1).and_then(text)),
                Value::Object(_) => (
                    o.get("value").and_then(text)?,
                    o.get("label").and_then(text),
                ),
                _ => (text(o)?, None),
            };
            let name = name.filter(|n| !n.is_empty()).unwrap_or(id.clone());
            (!id.is_empty()).then_some(Pick { id, name })
        })
        .collect()
}

/// Whether `field` still takes `v`: one of its options, within its limits.
fn takes(field: &Value, v: &Value) -> bool {
    let options = options(field);
    if !options.is_empty() && field.pointer("/selector/select/custom_value") != Some(&json!(true)) {
        let one = |v: &Value| options.iter().any(|o| v.as_str() == Some(&o.id));
        return v.as_array().map_or_else(|| one(v), |a| a.iter().all(one));
    }
    let limit = |selector: &str, plain: &str| {
        let l = field.pointer(selector).or_else(|| field.get(plain));
        l.and_then(Value::as_f64)
    };
    v.as_f64().is_none_or(|n| {
        limit("/selector/number/min", "valueMin").is_none_or(|min| n >= min)
            && limit("/selector/number/max", "valueMax").is_none_or(|max| n <= max)
    })
}

/// A page after the model's, sent back as it is: the values in use where the page still takes them
/// (they may be another model's), else its defaults.
fn kept(form: &Value) -> Map<String, Value> {
    fields(form)
        .filter_map(|x| {
            let v = shown(x)
                .filter(|v| takes(x, v))
                .or_else(|| x.get("default").filter(|v| !v.is_null()))?;
            Some((s(x, "name").to_string(), v.clone()))
        })
        .collect()
}

/// What a form with the model's field says (`switch`: "recommended" in the first form).
fn model_of(form: &Value, switch: Option<bool>) -> Option<Model> {
    let field = model_field(form)?;
    let text = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or_default().to_string();
    let mut offered = options(field);
    let more = offered.len() > LISTED;
    offered.truncate(LISTED);
    Some(Model {
        now: text(shown(field)),
        recommended: switch.map(|_| text(field.get("default"))),
        offered,
        more,
        unread: false,
    })
}

/// The agent's form with its settings in use, open.
pub(super) fn open(api: &mut dyn Api, ai: &str, sub: &str) -> Result<Value, String> {
    let (_, f) = api.rest(
        "POST",
        "/api/config/config_entries/subentries/flow",
        Some(
            json!({"handler": [ai, "conversation"], "show_advanced_options": false,
                    "subentry_id": sub, "source": "reconfigure"}),
        ),
    )?;
    Ok(f)
}

/// What came of a page sent.
enum Sent {
    /// Another page.
    Page(Value),
    Saved,
}

/// The words of a form's errors ("model_not_supported"), or why a flow ended.
fn reason(r: &Value) -> String {
    let errors = r.get("errors").and_then(Value::as_object);
    let words: Vec<&str> = errors
        .into_iter()
        .flat_map(|e| e.values())
        .filter_map(Value::as_str)
        .collect();
    match (words.is_empty(), s(r, "reason")) {
        (false, _) => words.join(", "),
        (true, "") => s(r, "type").to_string(),
        (true, why) => why.to_string(),
    }
}

/// One page of the flow `id` sent. An error closes the flow.
fn send(api: &mut dyn Api, id: &str, data: Map<String, Value>) -> Result<Sent, Refused> {
    let path = format!("/api/config/config_entries/subentries/flow/{id}");
    let r = match api.rest("POST", &path, Some(Value::Object(data))) {
        Ok((_, r)) => r,
        Err(e) => {
            drop_flow(api, id);
            return Err(e.into());
        }
    };
    let errors = r.get("errors").and_then(Value::as_object);
    match s(&r, "type") {
        "create_entry" => Ok(Sent::Saved),
        "abort" if s(&r, "reason") == "reconfigure_successful" => Ok(Sent::Saved),
        // Ended by Home Assistant: nothing to close.
        "abort" => Err(reason(&r).into()),
        "form" if errors.is_none_or(Map::is_empty) => Ok(Sent::Page(r)),
        "progress" => {
            // A model to download first (Ollama's): gigabytes, not to be started from here. The
            // download stops with its flow.
            drop_flow(api, id);
            Err(Refused::new("ha_failed_model_download"))
        }
        _ => {
            drop_flow(api, id);
            Err(reason(&r).into())
        }
    }
}

/// Where the model is, from the agent's first form on.
enum Place {
    /// In this form, open.
    Here(Value),
    /// Behind "recommended", which is on (closed again).
    Behind,
    /// Nowhere (closed again).
    Nowhere,
}

/// Follows the form `first` (of the agent `sub`) to the one with the model. `ask`: also with
/// "recommended" off when it is on, in the flow only (nothing is saved).
fn find(api: &mut dyn Api, ai: &str, sub: &str, first: Value, ask: bool) -> Result<Place, Refused> {
    if model_field(&first).is_some() {
        return Ok(Place::Here(first));
    }
    let id = s(&first, "flow_id").to_string();
    let on = switch(&first);
    let known = NO_MODEL.lock().is_ok_and(|v| v.iter().any(|x| x == sub));
    // Only "recommended" says that there is more after this form: any other would be saved.
    let wait = on == Some(true) && !ask;
    if on.is_none() || known || wait {
        if !id.is_empty() {
            drop_flow(api, &id);
        }
        return Ok(if wait && !known {
            Place::Behind
        } else {
            Place::Nowhere
        });
    }
    // It may be the only one, and saved.
    if let Some(why) = waits(api, &first)? {
        return Err(Refused {
            key: "ha_failed_model_tools",
            why,
        });
    }
    let before = fill(&first, &Map::new(), false);
    let mut data = before.clone();
    data.insert(SWITCH.into(), json!(false));
    for _ in 0..3 {
        match send(api, &id, data)? {
            Sent::Page(form) if model_field(&form).is_some() => return Ok(Place::Here(form)),
            Sent::Page(form) => data = fill(&form, &Map::new(), false),
            Sent::Saved => {
                log::info!(event = "ha_setup"; "the agent's form has no model");
                if let Ok(mut v) = NO_MODEL.lock() {
                    v.push(sub.to_string());
                }
                if on == Some(true) {
                    put_back(api, ai, sub, &before)?;
                }
                return Ok(Place::Nowhere);
            }
        }
    }
    drop_flow(api, &id);
    Ok(Place::Nowhere)
}

/// The agent's settings (its first form's fields) and its model (None: the form tells nothing of
/// one), read from its form; nothing is saved. `ask`: the list too, when it is behind
/// "recommended" ([`Model::unread`]).
pub(super) fn read(
    api: &mut dyn Api,
    ai: &str,
    sub: &str,
    ask: bool,
) -> Result<(Value, Option<Model>), String> {
    let first = open(api, ai, sub)?;
    let settings = fields(&first)
        .map(|x| {
            let v = shown(x).cloned().unwrap_or(Value::Null);
            (s(x, "name").to_string(), v)
        })
        .collect();
    let on = switch(&first);
    let id = s(&first, "flow_id").to_string();
    // Not told: the recommended one, whichever it is, or nothing at all.
    let untold = |unread| {
        (on == Some(true)).then(|| Model {
            recommended: Some(String::new()),
            unread,
            ..Default::default()
        })
    };
    let model = match find(api, ai, sub, first, ask) {
        Ok(Place::Here(form)) => {
            drop_flow(api, &id);
            model_of(&form, on)
        }
        Ok(Place::Behind) => untold(true),
        Ok(Place::Nowhere) => untold(false),
        Err(e) => {
            // Only a list that was asked for can fail: it still has to be read.
            log::info!(event = "ha_setup"; "the agent's model: {}", e.why);
            untold(ask)
        }
    };
    Ok((Value::Object(settings), model))
}

/// The name of an MCP server whose tools `form` cannot show now: not loaded, and not switched off
/// by the user. `but`: its tools are to go, so it is not looked at.
fn tools_away(api: &mut dyn Api, form: &Value, but: &str) -> Result<Option<String>, String> {
    let Some(tools) = fields(form).find(|x| s(x, "name") == "llm_hass_api") else {
        return Ok(None);
    };
    let offered = options(tools);
    let (_, entries) = api.rest("GET", "/api/config/config_entries/entry", None)?;
    let away = entries.as_array().into_iter().flatten().find(|e| {
        let id = mcp_api(s(e, "entry_id"));
        s(e, "domain") == "mcp"
            && id != but
            && s(e, "disabled_by").is_empty()
            && (entry_state(e) != "loaded"
                || !(offered.is_empty() || offered.iter().any(|o| o.id == id)))
    });
    Ok(away.map(|e| s(e, "title").to_string()))
}

/// The tools `api` are among those `form` offers; true too when it does not say what it offers.
pub(super) fn offers_tools(form: &Value, api: &str) -> bool {
    let tools = fields(form).find(|x| s(x, "name") == "llm_hass_api");
    let offered = tools.map(options).unwrap_or_default();
    offered.is_empty() || offered.iter().any(|o| o.id == api)
}

/// The MCP server to wait for before anything of the agent's `form` is sent ([`tools_away`]); the
/// form is closed then, and when that cannot be told.
pub(super) fn waits(api: &mut dyn Api, form: &Value) -> Result<Option<String>, String> {
    waits_but(api, form, "")
}

/// [`waits`], without the server of the tools `but`.
pub(super) fn waits_but(
    api: &mut dyn Api,
    form: &Value,
    but: &str,
) -> Result<Option<String>, String> {
    let away = tools_away(api, form, but);
    if !matches!(away, Ok(None)) {
        drop_flow(api, s(form, "flow_id"));
    }
    away
}

/// The agent `sub` on the model `pick` (one of [`Model::lines`]), everything else it has kept.
/// An error leaves it as it was.
pub(super) fn change(api: &mut dyn Api, ai: &str, sub: &str, pick: &str) -> Result<(), Refused> {
    let user = api.ws(json!({"type": "auth/current_user"}))?;
    if user.get("is_admin") != Some(&json!(true)) {
        return Err(Refused::new("ha_failed_admin"));
    }
    if ai.is_empty() || sub.is_empty() {
        return Err(Refused::new("ha_failed_model_gone"));
    }
    let first = open(api, ai, sub)?;
    if s(&first, "type") != "form" {
        return Err(reason(&first).into());
    }
    let on = switch(&first);
    let id = s(&first, "flow_id").to_string();
    if let Some(why) = waits(api, &first)? {
        return Err(Refused {
            key: "ha_failed_model_tools",
            why,
        });
    }
    let Place::Here(form) = find(api, ai, sub, first, true)? else {
        return Err(Refused::new("ha_failed_model_gone"));
    };
    let model = model_of(&form, on).unwrap_or_default();
    let wanted = match (pick, &model.recommended) {
        (RECOMMENDED, r) => r.clone().unwrap_or_default(),
        _ => {
            let all = model_field(&form).map(options).unwrap_or_default();
            let offered = all.into_iter().find(|p| p.id == pick);
            offered.map(|p| p.id).unwrap_or_default()
        }
    };
    if wanted.is_empty() || wanted == model.now {
        drop_flow(api, &id);
        return if wanted.is_empty() {
            Err(Refused::new("ha_failed_model_gone"))
        } else {
            Ok(())
        };
    }
    let mut data = fill(&form, &Map::new(), false);
    let name = model_field(&form).map_or("", |x| s(x, "name"));
    data.insert(name.into(), json!(wanted));
    if has_field(&form, |x| s(x, "name") == SWITCH) {
        data.insert(SWITCH.into(), json!(false));
    }
    for _ in 0..4 {
        match send(api, &id, data)? {
            Sent::Saved => {
                log::info!(event = "ha_setup"; "agent: model {wanted} (was {})", model.now);
                return Ok(());
            }
            Sent::Page(next) => data = kept(&next),
        }
    }
    drop_flow(api, &id);
    Err("too many pages".to_string().into())
}

#[cfg(test)]
mod tests;
