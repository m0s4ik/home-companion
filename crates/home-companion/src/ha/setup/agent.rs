// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The conversation agent: made, its tools, its instructions, its web search, the speech hints.

use super::*;

/// The AI task entity of the chosen AI as Home Assistant's preferred one, when there is none
/// or it is the one the body set before; a choice of the user is never changed.
pub(super) fn follow_ai_task(api: &mut dyn Api, seen: &Seen, st: &mut State) {
    let Some(task) = seen.own(&st.ai_entry, "ai_task") else {
        return;
    };
    let Ok(prefs) = api.ws(json!({"type": "ai_task/preferences/get"})) else {
        return;
    };
    let now = s(&prefs, "gen_data_entity_id").to_string();
    if now == task {
        return;
    }
    if now.is_empty() || now == st.ai_task_set {
        match api.ws(json!({"type": "ai_task/preferences/set", "gen_data_entity_id": task})) {
            Ok(_) => {
                log::info!(event = "ha_setup"; "AI task: {task}");
                st.ai_task_set = task;
            }
            Err(e) => log::warn!(event = "ha_setup"; "AI task: {e}"),
        }
    }
}

/// A new agent "<name>" under the AI integration, the MCP tools attached; web search on when
/// the AI offers it (see [`submit_with_search`]), else as before.
pub(super) fn create_agent(
    api: &mut dyn Api,
    ai: &str,
    mcp: &str,
    body: &Body,
) -> Result<String, String> {
    let start = json!({"handler": [ai, "conversation"], "show_advanced_options": false});
    let (_, f) = api.rest(
        "POST",
        "/api/config/config_entries/subentries/flow",
        Some(start.clone()),
    )?;
    let flow_id = s(&f, "flow_id").to_string();
    let fields: Vec<Value> = f
        .get("data_schema")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut data = serde_json::Map::new();
    let names: Vec<&str> = fields.iter().map(|x| s(x, "name")).collect();
    if names.contains(&"name") {
        data.insert("name".into(), json!(body.name));
    }
    if names.contains(&"prompt") {
        data.insert("prompt".into(), json!(body.prompt));
    }
    if names.contains(&"llm_hass_api") {
        data.insert("llm_hass_api".into(), json!([mcp_api(mcp)]));
    }
    if names.contains(&"recommended") {
        data.insert("recommended".into(), json!(true));
    }
    // A required choice without a default (Ollama's model): the first one offered (Ollama lists
    // the downloaded models first).
    for x in &fields {
        let n = s(x, "name");
        if x.get("required") == Some(&json!(true))
            && x.get("default").is_none()
            && !data.contains_key(n)
            && let Some(first) = x.pointer("/selector/select/options/0")
        {
            let v = first.get("value").cloned().unwrap_or_else(|| first.clone());
            data.insert(n.into(), v);
        }
    }
    let unknown: Vec<&str> = fields
        .iter()
        .filter(|x| x.get("required") == Some(&json!(true)) && x.get("default").is_none())
        .map(|x| s(x, "name"))
        .filter(|n| !data.contains_key(*n))
        .collect();
    if !unknown.is_empty() {
        drop_flow(api, &flow_id);
        return Err(format!("agent: unknown required fields {unknown:?}"));
    }
    let before: Vec<String> = subentries(api, ai)?;
    let mut restore = None;
    let r = match submit_with_search(api, &f, &data) {
        Ok((r, true)) => r,
        Ok((r, false)) => {
            restore = data.get("recommended").cloned();
            r
        }
        Err(e) => {
            // No web search here (or the AI refused it): the agent as it always was.
            log::info!(event = "ha_setup"; "agent: without web search ({e})");
            let (_, f) = api.rest(
                "POST",
                "/api/config/config_entries/subentries/flow",
                Some(start),
            )?;
            submit_plain(api, s(&f, "flow_id"), &data)?
        }
    };
    if s(&r, "type") != "create_entry" {
        return Err(format!(
            "agent: {} {}",
            s(&r, "type"),
            r.get("errors").unwrap_or(&Value::Null)
        ));
    }
    let after = subentries(api, ai)?;
    let sub = after
        .into_iter()
        .find(|x| !before.contains(x))
        .ok_or_else(|| "agent: not found after creation".to_string())?;
    if let Some(v) = restore {
        data.insert("recommended".into(), v);
        put_back(api, ai, &sub, &data)?;
    }
    Ok(sub)
}

/// A form's switch that turns a web search on: a boolean whose name ends in "search" or
/// "search_tool" (`web_search`, `enable_google_search_tool`…), not its refinements (where the
/// user is, citations…).
fn is_search_switch(field: &Value) -> bool {
    let n = s(field, "name");
    (n.ends_with("search") || n.ends_with("search_tool"))
        && (s(field, "type") == "boolean" || field.pointer("/selector/boolean").is_some())
}

/// What a form's field shows: the current value, else its default (a null is no value: Google's
/// form has one in each field never set).
pub(super) fn shown(field: &Value) -> Option<&Value> {
    let current = field.pointer("/description/suggested_value");
    current
        .filter(|v| !v.is_null())
        .or_else(|| field.get("default").filter(|v| !v.is_null()))
}

/// A form's data: `ours` first, else what it shows (the current value, its default); web search
/// switches on when `search`.
pub(super) fn fill(
    form: &Value,
    ours: &serde_json::Map<String, Value>,
    search: bool,
) -> serde_json::Map<String, Value> {
    let mut d = serde_json::Map::new();
    for x in form
        .get("data_schema")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let n = s(x, "name");
        if search && is_search_switch(x) {
            d.insert(n.into(), json!(true));
        } else if let Some(v) = ours.get(n).or(shown(x)) {
            d.insert(n.into(), v.clone());
        }
    }
    d
}

pub(super) fn has_field(form: &Value, test: impl Fn(&Value) -> bool) -> bool {
    form.get("data_schema")
        .and_then(Value::as_array)
        .is_some_and(|a| a.iter().any(test))
}

/// An agent's flow (`first` = its first form, `data` = the body's values for it) sent with web
/// search on. Some AIs show the switch in the first form, others only in the model settings
/// after "recommended" is off: then "recommended" goes off and the model settings keep their
/// defaults. Err, with the flow dropped, when no form has the switch or the AI refuses it (one
/// that allows no search together with tools): the caller goes on without. Ok(false) = saved
/// without a switch anywhere, only "recommended" turned off: the caller puts it back. (A web
/// search costs extra on the AI's bill, each time the agent searches.)
fn submit_with_search(
    api: &mut dyn Api,
    first: &Value,
    data: &serde_json::Map<String, Value>,
) -> Result<(Value, bool), String> {
    let mut form = first.clone();
    let mut d = fill(&form, data, true);
    let mut found = has_field(&form, is_search_switch);
    if !found {
        if !has_field(&form, |x| s(x, "name") == "recommended") {
            drop_flow(api, s(&form, "flow_id"));
            return Err("no web search option".into());
        }
        d.insert("recommended".into(), json!(false));
    }
    for _ in 0..4 {
        let id = s(&form, "flow_id").to_string();
        let (_, r) = api.rest(
            "POST",
            &format!("/api/config/config_entries/subentries/flow/{id}"),
            Some(Value::Object(d)),
        )?;
        match s(&r, "type") {
            "create_entry" | "abort" => return Ok((r, found)),
            "form" => {}
            t => return Err(format!("{t} {}", r.get("errors").unwrap_or(&Value::Null))),
        }
        let refused = r
            .get("errors")
            .and_then(Value::as_object)
            .is_some_and(|e| !e.is_empty());
        found |= has_field(&r, is_search_switch);
        if refused || !found {
            drop_flow(api, s(&r, "flow_id"));
            return Err(if refused {
                format!("refused: {}", r["errors"])
            } else {
                "no web search option".into()
            });
        }
        d = fill(&r, data, true);
        form = r;
    }
    drop_flow(api, s(&form, "flow_id"));
    Err("too many forms".into())
}

/// Web search switched on in the agent the body made, its other settings kept (see
/// [`submit_with_search`]).
fn agent_web_search(api: &mut dyn Api, ai: &str, sub: &str) -> Result<Step, String> {
    let f = model::open(api, ai, sub)?;
    if let Some(server) = model::waits(api, &f)? {
        return Ok(Step::Waits(server));
    }
    let before = fill(&f, &serde_json::Map::new(), false);
    match submit_with_search(api, &f, &serde_json::Map::new())? {
        (_, true) => Ok(Step::Done),
        (_, false) => {
            if before.contains_key("recommended") {
                put_back(api, ai, sub, &before)?;
            }
            Err("no web search option".into())
        }
    }
}

/// The agents under an AI integration.
pub(super) fn subentries(api: &mut dyn Api, ai: &str) -> Result<Vec<String>, String> {
    Ok(api
        .ws(json!({"type": "config_entries/subentries/list", "entry_id": ai}))?
        .as_array()
        .into_iter()
        .flatten()
        .filter(|x| s(x, "subentry_type") == "conversation")
        .map(|x| s(x, "subentry_id").to_string())
        .collect())
}

/// The tools of the MCP integrations there are, without the one the body left to another.
pub(super) fn mcp_apis(seen: &Seen, st: &State) -> Vec<String> {
    seen.entries
        .iter()
        .filter(|e| s(e, "domain") == "mcp" && s(e, "entry_id") != st.mcp_left)
        .map(|e| mcp_api(s(e, "entry_id")))
        .collect()
}

/// The body's tools attached to the agent, the rest of its settings kept: "Repair" on its row,
/// or the MCP integration was made again. The tools of MCP integrations that are gone go
/// (`mcps`: the ones there are), or Home Assistant refuses the settings.
pub(super) fn add_tools(
    api: &mut dyn Api,
    ai: &str,
    sub: &str,
    mcp: &str,
    mcps: &[String],
) -> Result<Step, String> {
    reconfigure_agent(api, ai, sub, |data| {
        let mut apis: Vec<Value> = match data.get("llm_hass_api") {
            Some(Value::Array(a)) => a.clone(),
            Some(Value::String(v)) => vec![json!(v)],
            _ => vec![],
        };
        apis.retain(|a| {
            a.as_str()
                .is_none_or(|a| !a.starts_with("mcp-") || mcps.iter().any(|m| m == a))
        });
        let ours = json!(mcp_api(mcp));
        if !apis.contains(&ours) {
            apis.push(ours);
        }
        data.insert("llm_hass_api".into(), Value::Array(apis));
    })
}

/// On an agent of the user's, the tools `take` off and `add` on (empty = none), everything else as it
/// is. `writing` is called just before something is written. Nothing: it was already so, and
/// `add` was there by someone else's hand.
pub(super) fn swap_tools(
    api: &mut dyn Api,
    (ai, sub): (&str, &str),
    take: &str,
    add: &str,
    writing: &mut dyn FnMut(),
) -> Result<Step, String> {
    let f = model::open(api, ai, sub)?;
    if s(&f, "type") != "form" {
        return Err(format!("agent settings: {}", s(&f, "reason")));
    }
    if let Some(server) = model::waits_but(api, &f, take)? {
        return Ok(Step::Waits(server));
    }
    let now = Value::Object(fill(&f, &serde_json::Map::new(), false));
    // The form shows only what is there: a server not loaded, or gone, may still be named.
    let hidden = !take.is_empty() && !model::offers_tools(&f, take);
    let has = |a: &str| !a.is_empty() && has_api(&now, a);
    if !hidden && !has(take) && (add.is_empty() || has(add)) {
        drop_flow(api, s(&f, "flow_id"));
        return Ok(Step::Nothing);
    }
    writing();
    submit_changed(api, "conversation", &f, |data| {
        let mut apis = match data.get("llm_hass_api") {
            Some(Value::Array(a)) => a.clone(),
            Some(Value::String(v)) => vec![json!(v)],
            _ => vec![],
        };
        apis.retain(|a| a.as_str() != Some(take));
        if !add.is_empty() && !apis.contains(&json!(add)) {
            apis.push(json!(add));
        }
        data.insert("llm_hass_api".into(), Value::Array(apis));
    })?;
    Ok(Step::Done)
}

/// The body's tools and no others on the agent, the rest of its settings kept: "only its own room".
/// The others go on purpose: nothing to wait for.
pub(super) fn set_only_tools(
    api: &mut dyn Api,
    ai: &str,
    sub: &str,
    mcp: &str,
) -> Result<(), String> {
    reconfigure_sub(api, ai, "conversation", sub, |data| {
        data.insert("llm_hass_api".into(), json!([mcp_api(mcp)]));
    })
}

/// The agent's instructions replaced by the body's.
fn set_prompt(api: &mut dyn Api, ai: &str, sub: &str, prompt: &str) -> Result<Step, String> {
    reconfigure_agent(api, ai, sub, |data| {
        data.insert("prompt".into(), json!(prompt));
    })
}

/// Whether the instructions Home Assistant has are still the body's (`written`, what it last
/// wrote), so a newer version may replace them. Before the body kept a copy (`written` empty): the
/// body's when they read like its template (they use its tools and its memory sensor of 0.2).
/// Since 0.2 the copy is always kept: a current prompt with no copy (the state file lost) may
/// be the user's, completed with the README's lines, and is left alone.
pub fn prompt_is_ours(current: &str, written: &str) -> bool {
    if written.is_empty() {
        current.contains("home_control") && current.contains("_memoria")
    } else {
        current == written
    }
}

/// What came of something to write into the agent.
#[derive(Debug, PartialEq)]
pub(super) enum Step {
    Done,
    /// There was nothing to write.
    Nothing,
    /// Nothing was written: this MCP server is not loaded in Home Assistant, and the agent would
    /// lose its tools ([`model::waits`]).
    Waits(String),
}

impl State {
    /// The agent waits for `server`: said once in the log, tried again by the thread
    /// ([`ByItself`]).
    pub(super) fn wait_for(&mut self, server: String) {
        let server = if server.is_empty() {
            "MCP".into()
        } else {
            server
        };
        if self.agent_waits != server {
            log::info!(event = "ha_setup"; "agent: written once {server} is loaded in Home Assistant");
            self.agent_waits = server;
        }
    }
}

/// What the agent there is still lacks: the body's tools (`retool`), its newer instructions, web
/// search. What has to wait ([`State::agent_waits`]) stays to be done.
pub(super) fn agent_to_date(
    api: &mut dyn Api,
    seen: &Seen,
    st: &mut State,
    body: &Body,
    save: &dyn Fn(&State),
) -> Result<(), String> {
    let (ai, sub) = (st.ai_entry.clone(), st.agent_sub.clone());
    if st.retool {
        let mcps = mcp_apis(seen, st);
        if let Step::Waits(server) = add_tools(api, &ai, &sub, &st.mcp_entry, &mcps)? {
            st.wait_for(server);
            save(st);
            return Ok(());
        }
        st.retool = false;
        st.mcp_left.clear();
        save(st);
    }
    match refresh_prompt(api, st, body)? {
        Step::Waits(server) => {
            st.wait_for(server);
            save(st);
            return Ok(());
        }
        Step::Done => save(st),
        Step::Nothing => {}
    }
    // Agents the body made before it switched web search on: once.
    if st.agent_ours && !st.web_search_done {
        match agent_web_search(api, &ai, &sub) {
            Ok(Step::Waits(server)) => {
                st.wait_for(server);
                save(st);
                return Ok(());
            }
            Ok(_) => log::info!(event = "ha_setup"; "agent: web search on"),
            Err(e) => log::info!(event = "ha_setup"; "agent: without web search ({e})"),
        }
        st.web_search_done = true;
        save(st);
    }
    if !st.agent_waits.is_empty() {
        st.agent_waits.clear();
        save(st);
    }
    Ok(())
}

/// The body's newer instructions into the agent, unless the user changed them there. Done: the
/// state changed (the caller saves it).
pub(super) fn refresh_prompt(
    api: &mut dyn Api,
    st: &mut State,
    body: &Body,
) -> Result<Step, String> {
    if st.agent_sub.is_empty() || st.ai_entry.is_empty() || body.prompt.trim().is_empty() {
        return Ok(Step::Nothing);
    }
    let settings = agent_settings(api, &st.ai_entry, &st.agent_sub)?;
    let Some(current) = settings.get("prompt").and_then(Value::as_str) else {
        return Ok(Step::Nothing);
    };
    if current == body.prompt {
        let changed = st.prompt_written != body.prompt;
        st.prompt_written = body.prompt.clone();
        return Ok(if changed { Step::Done } else { Step::Nothing });
    }
    if !prompt_is_ours(current, &st.prompt_written) {
        return Ok(Step::Nothing);
    }
    let step = set_prompt(api, &st.ai_entry, &st.agent_sub, &body.prompt)?;
    if step != Step::Done {
        return Ok(step);
    }
    st.prompt_written = body.prompt.clone();
    log::info!(event = "ha_setup"; "agent: newer instructions");
    Ok(step)
}

/// What the body writes into OpenAI's options for its language: the voice's instructions and the
/// transcription's prompt (fields of the official integration, and of openai_usage). OpenAI's
/// models only guess the language: short sentences come out with an English accent, or are
/// transcribed in another language. None: nothing to add (English, the models' own default).
pub fn speech_hints(language: &str) -> Option<(&'static str, &'static str)> {
    match language.split(['-', '_']).next()? {
        "it" => Some((
            "Parla in italiano, con un accento italiano naturale.",
            // Not only what it is about: an order. With "Comandi vocali in italiano…" the mini
            // model transcribed an Italian sentence in Spanish (3 times out of 3) and wrote the
            // prompt itself on a false wake's noise; with this one, Italian and nothing (13/11).
            "Trascrivi in italiano. Comandi per un assistente di casa in italiano.",
        )),
        // Worded like the Italian ones (an order, not only the topic); not yet measured the
        // way they were.
        "nl" => Some((
            "Spreek Nederlands, met een natuurlijk Nederlands accent.",
            "Schrijf uit in het Nederlands. Opdrachten voor een huisassistent in het Nederlands.",
        )),
        // The Italian pair's wording in German; checked by ear on a device (the transcription
        // prompt names the radio stations of its user there, which is left out here).
        "de" => Some((
            "Sprich Deutsch, mit einem natürlichen deutschen Akzent.",
            "Schreibe auf Deutsch. Befehle für einen Hausassistenten auf Deutsch.",
        )),
        _ => None,
    }
}

/// The integrations whose voice and transcription have those fields.
const OPENAI_DOMAINS: [&str; 2] = ["openai_conversation", "openai_usage"];

/// The transcription prompt OpenAI's integration starts with (English, about Home Assistant).
pub(super) const OPENAI_STT_DEFAULT: &str =
    "The following conversation is a smart home user talking to Home Assistant.";

/// `text` is one of the transcription's prompts above, whole, in any language (the pipeline's may
/// not be the device's) and whatever its capitals and punctuation: on a noise OpenAI's models may
/// write it back, or only its last sentence, the longer one (28/12). Any other part of one is not
/// enough: it could have been said.
pub fn is_speech_hint(text: &str) -> bool {
    fn words(s: &str) -> impl Iterator<Item = String> {
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
    }
    let hints = ["it", "nl", "de"].into_iter().filter_map(speech_hints);
    hints
        .map(|(_, stt)| stt)
        .chain([OPENAI_STT_DEFAULT])
        .flat_map(|h| [Some(h), h.split_once(". ").map(|(_, last)| last)])
        .flatten()
        .any(|h| words(h).eq(words(text)))
}

/// The language hints into the pipeline's OpenAI voice and transcription, unless the user wrote
/// their own there (an empty field, the integration's default or what the body last wrote is
/// replaced): true when the state changed (the caller saves it).
pub(super) fn refresh_speech(
    api: &mut dyn Api,
    seen: &Seen,
    st: &mut State,
    body: &Body,
) -> Result<bool, String> {
    let Some((tts_hint, stt_hint)) = speech_hints(&body.language) else {
        return Ok(false);
    };
    let Some(p) = seen.pipeline(&st.pipeline) else {
        return Ok(false);
    };
    let mut changed = false;
    for (kind, engine, hint) in [
        ("tts", s(p, "tts_engine").to_string(), tts_hint),
        ("stt", s(p, "stt_engine").to_string(), stt_hint),
    ] {
        let Some(e) = seen.registry.iter().find(|e| s(e, "entity_id") == engine) else {
            continue;
        };
        let (entry, sub) = (s(e, "config_entry_id"), s(e, "config_subentry_id"));
        let openai = seen
            .entry(entry)
            .is_some_and(|x| OPENAI_DOMAINS.contains(&s(x, "domain")));
        if !openai || sub.is_empty() {
            continue;
        }
        // A write reloads the integration: the next form may be refused for a moment.
        let current = match sub_settings(api, entry, kind, sub) {
            Ok(v) => v,
            Err(_) if changed => {
                std::thread::sleep(std::time::Duration::from_secs(3));
                sub_settings(api, entry, kind, sub)?
            }
            Err(e) => return Err(e),
        };
        let current = current.get("prompt").and_then(Value::as_str).unwrap_or("");
        let written = if kind == "tts" {
            &mut st.tts_hint_written
        } else {
            &mut st.stt_hint_written
        };
        if current != hint {
            let ours = current.trim().is_empty()
                || current == written.as_str()
                || (kind == "stt" && current == OPENAI_STT_DEFAULT);
            if !ours {
                continue;
            }
            let write = |api: &mut dyn Api| {
                reconfigure_sub(api, entry, kind, sub, |d| {
                    d.insert("prompt".into(), json!(hint));
                })
            };
            if write(api).is_err() {
                std::thread::sleep(std::time::Duration::from_secs(3));
                write(api)?;
            }
            log::info!(event = "ha_setup"; "{engine}: told to use {}", body.language);
        }
        if written.as_str() != hint {
            *written = hint.to_string();
            changed = true;
        }
    }
    Ok(changed)
}

/// The agent's reconfigure form, filled with its current settings, changed by `change` and sent;
/// not sent while it does not show all the tools the agent may have.
fn reconfigure_agent(
    api: &mut dyn Api,
    ai: &str,
    sub: &str,
    change: impl FnOnce(&mut serde_json::Map<String, Value>),
) -> Result<Step, String> {
    let f = model::open(api, ai, sub)?;
    if let Some(server) = model::waits(api, &f)? {
        return Ok(Step::Waits(server));
    }
    submit_changed(api, "conversation", &f, change)?;
    Ok(Step::Done)
}

/// "Recommended" as it was (`before`: the form's data), after a form saved with it off for
/// nothing. The tools are named too: those of a server gone meanwhile are refused by Home
/// Assistant, where left out they would be lost.
pub(super) fn put_back(
    api: &mut dyn Api,
    ai: &str,
    sub: &str,
    before: &serde_json::Map<String, Value>,
) -> Result<(), String> {
    reconfigure_sub(api, ai, "conversation", sub, |d| {
        for k in ["llm_hass_api", "recommended"] {
            if let Some(v) = before.get(k) {
                d.insert(k.into(), v.clone());
            }
        }
    })
}

/// A subentry's reconfigure form (`kind`: its type), filled with its current settings, changed
/// by `change` and sent.
fn reconfigure_sub(
    api: &mut dyn Api,
    ai: &str,
    kind: &str,
    sub: &str,
    change: impl FnOnce(&mut serde_json::Map<String, Value>),
) -> Result<(), String> {
    let (_, f) = api.rest(
        "POST",
        "/api/config/config_entries/subentries/flow",
        Some(
            json!({"handler": [ai, kind], "show_advanced_options": false,
                    "subentry_id": sub, "source": "reconfigure"}),
        ),
    )?;
    submit_changed(api, kind, &f, change)
}

/// The open reconfigure form `f` of a subentry, filled, changed and sent.
fn submit_changed(
    api: &mut dyn Api,
    kind: &str,
    f: &Value,
    change: impl FnOnce(&mut serde_json::Map<String, Value>),
) -> Result<(), String> {
    let flow_id = s(f, "flow_id").to_string();
    let mut data = fill(f, &serde_json::Map::new(), false);
    change(&mut data);
    let (_, mut r) = api.rest(
        "POST",
        &format!("/api/config/config_entries/subentries/flow/{flow_id}"),
        Some(Value::Object(data)),
    )?;
    // A next page without errors (OpenAI's agent: the model settings when not the recommended
    // ones): sent back as it is, its current values filled in.
    for _ in 0..3 {
        let next_page = s(&r, "type") == "form"
            && r.get("errors")
                .and_then(Value::as_object)
                .is_none_or(|e| e.is_empty());
        if !next_page {
            break;
        }
        let more = fill(&r, &serde_json::Map::new(), false);
        r = api
            .rest(
                "POST",
                &format!("/api/config/config_entries/subentries/flow/{flow_id}"),
                Some(Value::Object(more)),
            )?
            .1;
    }
    match s(&r, "type") {
        "abort" | "create_entry" => Ok(()),
        t => {
            let _ = api.rest(
                "DELETE",
                &format!("/api/config/config_entries/subentries/flow/{flow_id}"),
                None,
            );
            Err(format!(
                "{kind} settings: {t} {}",
                r.get("errors").unwrap_or(&Value::Null)
            ))
        }
    }
}

/// The agent's instructions: the character's persona (`persona.<lang>.md`, comments dropped)
/// and how to use the tools, in the character's language (English if there is none), reading
/// the memory state of the character `name` (ha/memory.rs).
pub fn agent_prompt(character_dir: &Path, language: &str, name: &str) -> String {
    let tools = match language {
        "it" => include_str!("../agent-prompt.it.md"),
        "nl" => include_str!("../agent-prompt.nl.md"),
        "de" => include_str!("../agent-prompt.de.md"),
        _ => include_str!("../agent-prompt.en.md"),
    };
    let persona = [language, "en"]
        .iter()
        .find_map(|l| std::fs::read_to_string(character_dir.join(format!("persona.{l}.md"))).ok())
        .unwrap_or_default();
    let text = |t: &str| {
        t.lines()
            .filter(|l| !l.trim_start().starts_with("<!--"))
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_string()
    };
    format!("{}\n\n{}", text(&persona), text(tools))
        .replace("@MEMORY_ENTITY@", &super::super::memory::entity_id(name))
}
