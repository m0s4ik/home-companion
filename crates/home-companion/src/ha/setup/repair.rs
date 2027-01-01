// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The missing pieces made, the ones the body made put right, and taken away.

use super::*;

pub(super) fn flow(api: &mut dyn Api, handler: &str, data: Value) -> Result<Value, String> {
    let (_, f) = api.rest(
        "POST",
        "/api/config/config_entries/flow",
        Some(json!({"handler": handler, "show_advanced_options": false})),
    )?;
    match s(&f, "type") {
        "form" => {}
        "abort" => return Ok(f),
        t => {
            return Err(format!(
                "{handler}: {t} {}",
                f.get("errors").unwrap_or(&Value::Null)
            ));
        }
    }
    let id = s(&f, "flow_id").to_string();
    let (_, r) = api.rest(
        "POST",
        &format!("/api/config/config_entries/flow/{id}"),
        Some(data),
    )?;
    if s(&r, "type") == "form" {
        let _ = api.rest(
            "DELETE",
            &format!("/api/config/config_entries/flow/{id}"),
            None,
        );
        return Err(format!(
            "{handler}: {}",
            r.get("errors").map(Value::to_string).unwrap_or_default()
        ));
    }
    Ok(r)
}

/// The other pipelines named as the body's: renamed "<name> (backup)" ("(backup 2)"…). Their new
/// names.
fn rename_namesakes(api: &mut dyn Api, seen: &Seen, st: &State) -> Result<Vec<String>, String> {
    let Some(ours) = seen.pipeline(&st.pipeline) else {
        return Ok(Vec::new());
    };
    let name = s(ours, "name").to_string();
    let mut taken: Vec<String> = seen
        .pipelines
        .iter()
        .map(|p| s(p, "name").to_string())
        .collect();
    let mut out = Vec::new();
    for p in seen
        .pipelines
        .iter()
        .filter(|p| s(p, "id") != st.pipeline && s(p, "name") == name)
    {
        let new_name = (1..)
            .map(|i| {
                if i == 1 {
                    format!("{name} (backup)")
                } else {
                    format!("{name} (backup {i})")
                }
            })
            .find(|n| !taken.contains(n))
            .unwrap_or_default();
        let mut upd = p.clone();
        let o = upd.as_object_mut().ok_or("pipeline")?;
        let id = s(p, "id").to_string();
        o.remove("id");
        o.insert("name".into(), json!(new_name));
        o.insert("type".into(), json!("assist_pipeline/pipeline/update"));
        o.insert("pipeline_id".into(), json!(id));
        api.ws(upd)?;
        log::info!(event = "ha_setup"; "pipeline {id} had the body's name: now {new_name:?}");
        taken.push(new_name.clone());
        out.push(new_name);
    }
    Ok(out)
}

pub(super) fn select(api: &mut dyn Api, entity: &str, option: &str) -> Result<(), String> {
    api.ws(
        json!({"type": "call_service", "domain": "select", "service": "select_option",
                  "service_data": {"entity_id": entity, "option": option}}),
    )
    .map(|_| ())
}

/// Waits (up to `secs`) for something to appear in Home Assistant after a change.
pub(super) fn wait_for<T>(
    api: &mut dyn Api,
    secs: u32,
    mut probe: impl FnMut(&mut dyn Api) -> Option<T>,
) -> Option<T> {
    for i in 0..=secs * 2 {
        if let Some(v) = probe(api) {
            return Some(v);
        }
        if i < secs * 2 {
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    None
}

pub(super) fn registry(api: &mut dyn Api) -> Vec<Value> {
    entity_registry(api).unwrap_or_default()
}

/// The fields of the entity registry the body reads.
const REGISTRY_FIELDS: [&str; 6] = [
    "entity_id",
    "config_entry_id",
    "config_subentry_id",
    "unique_id",
    "platform",
    "disabled_by",
];

/// The entity registry, only its enabled entities and the fields the body reads: on a large
/// installation the whole list is megabytes, mostly entities integrations made and the user
/// disabled.
pub fn entity_registry(api: &mut dyn Api) -> Result<Vec<Value>, String> {
    let v = api.ws(json!({"type": "config/entity_registry/list"}))?;
    Ok(slim_registry(v))
}

/// [`entity_registry`]'s filter on an answer of `config/entity_registry/list`.
pub fn slim_registry(v: Value) -> Vec<Value> {
    let Value::Array(all) = v else {
        return Vec::new();
    };
    all.into_iter()
        .filter(|e| e.get("disabled_by").is_none_or(Value::is_null))
        .map(|mut e| {
            if let Value::Object(o) = &mut e {
                o.retain(|k, _| REGISTRY_FIELDS.contains(&k.as_str()));
            }
            e
        })
        .collect()
}

/// Does what is missing (and, with [`Scope::Row`], puts that row back), saving what it made in
/// `st` after every step; `progress` gets the rows after each one. Returns the final rows.
pub fn repair(
    api: &mut dyn Api,
    st: &mut State,
    state_file: &Path,
    body: &Body,
    brain: BrainFn,
    scope: Scope,
    progress: Progress,
) -> Result<Vec<Row>, String> {
    let save = |st: &State| {
        if let Err(e) = st.save(state_file) {
            log::warn!(event = "ha_setup"; "{}: {e}", state_file.display());
        }
    };
    let forced = |id: &str| scope == Scope::Row(id.to_string());
    let sealing = scope == Scope::Seal || st.room_locked;
    let mut seen = read(api)?;
    if !seen.is_admin {
        return Err("not_admin".into());
    }
    let mut cache = AgentCache::default();
    progress(&rows_of(api, &seen, st, body, brain, &mut cache));

    // 1 and 2. The satellite and the tools, at the address the body has now.
    st.notes.clear();
    let r = address::wyoming(api, &seen, st, body);
    save(st);
    r?;
    // Before Home Assistant reads them: what it then has is this, or newer.
    let tools = brain().map(|b| b.tools_hash);
    let r = address::mcp(api, &seen, st, body, brain);
    save(st);
    r?;
    if let Some(tools) = tools {
        st.tools_hash = tools;
        save(st);
    }
    // Changed meanwhile (the memory switched on or off during the repair): read again.
    match worker::follow_tools(api, st, &brain()) {
        Ok(true) => save(st),
        Ok(false) => {}
        Err(e) => log::warn!(event = "ha_setup"; "the tools: {e}"),
    }
    seen = read(api)?;
    if body.other() && forced("agent") {
        other::ask(&seen, st, body);
    }
    let waits = other::settle(api, &seen, st, body, forced("agent"), &save);
    save(st);
    let waits = waits?;
    progress(&rows_of(api, &seen, st, body, brain, &mut cache));

    // 3. The agent, under the AI (if there is one). With another assistant chosen ([`other`])
    // neither it nor the pipeline is made, or touched where there is one.
    // Without the tools' integration there is nothing to give it yet: the next run makes it.
    let mut agent: Option<String> = None;
    if let Some(ai) = find_ai(&seen, st, &body.choice.ai)
        .filter(|_| !st.mcp_entry.is_empty() && !body.other())
        .cloned()
    {
        let ai_id = s(&ai, "entry_id").to_string();
        if ai_id != st.ai_entry {
            // Another AI (chosen on the screen, or the first): a new agent under it, the
            // pipeline on it. The old one is removed afterwards if the body made it (it went
            // with its AI if that is gone).
            if !st.ai_entry.is_empty() && !st.agent_sub.is_empty() {
                if st.agent_ours && seen.entry(&st.ai_entry).is_some() {
                    st.retired_agents
                        .push((st.ai_entry.clone(), st.agent_sub.clone()));
                }
                st.pipeline_move = true;
            }
            st.ai_entry = ai_id.clone();
            st.agent_sub.clear();
            st.agent_ours = false;
            save(st);
        }
        if !st.agent_sub.is_empty() && !subentries(api, &ai_id)?.contains(&st.agent_sub) {
            log::info!(event = "ha_setup"; "the agent was deleted in Home Assistant: made again");
            st.agent_sub.clear();
            st.agent_ours = false;
            save(st);
        }
        if st.agent_sub.is_empty() {
            // One made before (by the prototype, by the body before a move back, or the state
            // file was lost)?
            let subs =
                api.ws(json!({"type": "config_entries/subentries/list", "entry_id": ai_id}))?;
            if let Some(sub) = subs
                .as_array()
                .into_iter()
                .flatten()
                .find(|x| s(x, "subentry_type") == "conversation" && s(x, "title") == body.name)
            {
                st.agent_sub = s(sub, "subentry_id").to_string();
                // Its tools may be those of an earlier installation.
                st.retool = true;
                let retired = (ai_id.clone(), st.agent_sub.clone());
                if st.retired_agents.contains(&retired) {
                    st.retired_agents.retain(|r| *r != retired);
                    st.agent_ours = true;
                }
            } else {
                st.agent_sub = create_agent(api, &ai_id, &st.mcp_entry, body)?;
                st.agent_ours = true;
                st.prompt_written = body.prompt.clone();
                st.web_search_done = true;
                st.retool = false;
                st.mcp_left.clear();
                log::info!(event = "ha_setup"; "agent created under {}", s(&ai, "title"));
            }
            save(st);
        }
        // Only when there is something to take off: the AI's integration reloads.
        let to_seal = sealing
            && !only_api(
                &agent_settings(api, &ai_id, &st.agent_sub)?,
                &mcp_api(&st.mcp_entry),
            );
        if to_seal {
            set_only_tools(api, &ai_id, &st.agent_sub, &st.mcp_entry)?;
            log::info!(event = "ha_setup"; "agent: only the body's tools");
            st.retool = false;
            st.mcp_left.clear();
            save(st);
        } else if forced("agent") {
            st.retool = true;
        }
        agent_to_date(api, &seen, st, body, &save)?;
        let sub = st.agent_sub.clone();
        // The AI integration reloads after a new agent: its entity comes a few seconds later.
        agent = wait_for(api, 20, |api| {
            registry(api)
                .iter()
                .find(|e| {
                    s(e, "config_subentry_id") == sub
                        && s(e, "entity_id").starts_with("conversation.")
                })
                .map(|e| s(e, "entity_id").to_string())
        });
        if agent.is_none() {
            return Err("agent: no entity".into());
        }
    }
    // Not before: bringing the body's own agent up to date forgets what waited.
    if let Some(server) = waits {
        st.wait_for(server);
        save(st);
    } else if body.other() && !st.agent_waits.is_empty() {
        st.agent_waits.clear();
        save(st);
    }
    seen = read(api)?;
    cache = AgentCache::default();
    progress(&rows_of(api, &seen, st, body, brain, &mut cache));

    // 4. The pipeline.
    // Without an AI there is no agent of the body's to bring the pipeline to.
    let seal_pipeline = sealing && agent.is_some();
    let want_agent = agent.unwrap_or_else(|| DEFAULT_AGENT.to_string());
    match seen.pipeline(&st.pipeline).cloned() {
        _ if body.other() => {}
        Some(p) => {
            let engine = s(&p, "conversation_engine");
            let engine_gone = engine != DEFAULT_AGENT && seen.state(engine).is_none();
            // The agent changed under the body (a new AI, the first AI): ours to follow. A
            // choice the user made: only with "Repair".
            let follows = engine_gone
                || st.pipeline_move
                || (engine == DEFAULT_AGENT && want_agent != DEFAULT_AGENT);
            let local = p.get("prefer_local_intents");
            let agent_moves = ((follows || forced("pipeline"))
                && (engine != want_agent || local == Some(&json!(true))))
                || (seal_pipeline && (engine != want_agent || local != Some(&json!(false))));
            // The speech-to-text and the voice chosen on the screen, once.
            let stt = pending(&seen, &body.choice.stt, &st.applied_stt).map(String::from);
            let tts = pending(&seen, &body.choice.tts, &st.applied_tts).map(String::from);
            let mut upd = p.clone();
            let o = upd.as_object_mut().ok_or("pipeline")?;
            let language = s(&p, "language").to_string();
            let mut voice_moves = false;
            let mut tts_set = false;
            for (kind, engine) in [("stt", &stt), ("tts", &tts)] {
                if let Some(e) = engine
                    && s(&p, &format!("{kind}_engine")) != e
                {
                    o.extend(engine_fields(api, &seen, kind, e, &language));
                    voice_moves = true;
                    tts_set |= kind == "tts";
                }
            }
            // The timbre: chosen on the screen, or the character's with a new engine.
            let (engine, lang) = (
                o.get("tts_engine")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                o.get("tts_language")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            );
            let timbre = voice_to_set(api, st, body, &engine, &lang, tts_set);
            if let Some(v) = &timbre
                && o.get("tts_voice").and_then(Value::as_str) != Some(v)
            {
                o.insert("tts_voice".into(), json!(v));
                voice_moves = true;
            }
            if agent_moves || voice_moves {
                o.remove("id");
                if agent_moves {
                    o.insert("conversation_engine".into(), json!(want_agent));
                    o.insert("prefer_local_intents".into(), json!(false));
                }
                o.insert("type".into(), json!("assist_pipeline/pipeline/update"));
                o.insert("pipeline_id".into(), json!(st.pipeline));
                api.ws(upd)?;
                log::info!(
                    event = "ha_setup";
                    "pipeline: agent {}, speech-to-text {}, voice {}, timbre {}",
                    if agent_moves { want_agent.as_str() } else { "kept" },
                    stt.as_deref().unwrap_or("kept"),
                    tts.as_deref().unwrap_or("kept"),
                    timbre.as_deref().unwrap_or("kept")
                );
            }
            st.pipeline_move = false;
            if let Some(e) = stt {
                st.applied_stt = e;
            }
            if let Some(e) = tts {
                st.applied_tts = e;
            }
            save(st);
        }
        None => {
            let pref = seen
                .pipeline(&seen.preferred)
                .or(seen.pipelines.first())
                .cloned()
                .unwrap_or(json!({}));
            let mut new = serde_json::Map::new();
            for k in [
                "language",
                "stt_engine",
                "stt_language",
                "tts_engine",
                "tts_language",
                "tts_voice",
            ] {
                new.insert(k.into(), pref.get(k).cloned().unwrap_or(Value::Null));
            }
            let lang = pref
                .get("conversation_language")
                .cloned()
                .unwrap_or(Value::Null);
            new.insert("conversation_language".into(), lang);
            // The speech-to-text and the voice chosen on the screen, if any.
            let language = s(&pref, "language").to_string();
            let stt = pending(&seen, &body.choice.stt, "").map(String::from);
            let tts = pending(&seen, &body.choice.tts, "").map(String::from);
            for (kind, engine) in [("stt", &stt), ("tts", &tts)] {
                if let Some(e) = engine
                    && s(&pref, &format!("{kind}_engine")) != e
                {
                    new.extend(engine_fields(api, &seen, kind, e, &language));
                }
            }
            if let Some(e) = stt {
                st.applied_stt = e;
            }
            if let Some(e) = tts {
                st.applied_tts = e;
            }
            // The timbre: chosen on the screen, else the character's (the body puts the engine in).
            let (engine, lang) = (
                new.get("tts_engine")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                new.get("tts_language")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            );
            if let Some(v) = voice_to_set(api, st, body, &engine, &lang, true) {
                new.insert("tts_voice".into(), json!(v));
            }
            st.pipeline_move = false;
            // The body hears its own wake word.
            new.insert("wake_word_entity".into(), Value::Null);
            new.insert("wake_word_id".into(), Value::Null);
            new.insert("name".into(), json!(body.name));
            new.insert("conversation_engine".into(), json!(want_agent));
            // Local intents off: Home Assistant's own commands would bypass the gates.
            new.insert("prefer_local_intents".into(), json!(false));
            new.insert("type".into(), json!("assist_pipeline/pipeline/create"));
            let r = api.ws(Value::Object(new))?;
            st.pipeline = s(&r, "id").to_string();
            st.pipeline_ours = true;
            save(st);
            log::info!(event = "ha_setup"; "pipeline created");
        }
    }
    // The agents left behind by a move, now that the pipeline is on the new one.
    if !body.other() {
        retire_agents(api, &seen, st);
        save(st);
    }
    // The memory jobs' AI task: the chosen AI's, while Home Assistant has none of the user's.
    if !body.choice.ai.is_empty() && !st.ai_entry.is_empty() && !body.other() {
        follow_ai_task(api, &seen, st);
        save(st);
    }
    seen = read(api)?;
    // Another pipeline with the body's pipeline's name (an older setup, a copy): the satellite's
    // select names pipelines, so Home Assistant would take the first of the two. Renamed
    // "<name> (backup)", nothing deleted; a satellite left on it comes back to the body's.
    let renamed = if body.other() {
        Vec::new()
    } else {
        rename_namesakes(api, &seen, st)?
    };
    if !renamed.is_empty() {
        seen = read(api)?;
    }
    progress(&rows_of(api, &seen, st, body, brain, &mut cache));

    // 5. The satellite's selects: set the first time; afterwards the user's choice.
    let wy = find_wyoming(&seen, st, body);
    if let Some(w) = wy {
        if let Some(sat) = seen.entity_of(&w, "-assist_satellite")
            && st.satellite != sat
        {
            st.satellite = sat;
            save(st);
        }
        // None: the assistant chosen was deleted in Home Assistant. Nothing in its place: the user
        // chooses another.
        let pipe_name = other::in_use(&seen, st, body)
            .map(|p| s(p, "name").to_string())
            .or_else(|| (!body.other()).then(|| body.name.clone()));
        if let Some(name) = pipe_name.as_ref().filter(|_| body.other()) {
            st.assistant_name = name.clone();
        }
        follow_room(api, &seen, st, body);
        save(st);
        // The selects appear with the satellite's first connection.
        let w2 = w.clone();
        let pipe_sel = wait_for(api, 15, |api| {
            registry(api)
                .iter()
                .find(|e| s(e, "config_entry_id") == w2 && s(e, "unique_id").ends_with("-pipeline"))
                .map(|e| s(e, "entity_id").to_string())
        });
        seen = read(api)?;
        if let (Some(sel), Some(pipe_name)) = (pipe_sel, pipe_name) {
            let first = st.satellite_select.is_empty();
            let chosen = st.applied_assistant != body.choice.assistant;
            let on_namesake = renamed.contains(&seen.current(&sel));
            if (first || chosen || forced("satellite") || on_namesake || sealing)
                && seen.current(&sel) != pipe_name
            {
                // The new pipeline is among the options a moment after it was made.
                let (sel2, name2) = (sel.clone(), pipe_name.clone());
                wait_for(api, 10, |api| {
                    let states = api.ws(json!({"type": "get_states"})).ok()?;
                    states
                        .as_array()?
                        .iter()
                        .find(|e| s(e, "entity_id") == sel2)?
                        .pointer("/attributes/options")?
                        .as_array()?
                        .iter()
                        .any(|o| o.as_str() == Some(&name2))
                        .then_some(())
                });
                if first {
                    st.satellite_select = sel.clone();
                    st.satellite_before = seen.current(&sel);
                    save(st);
                }
                select(api, &sel, &pipe_name)?;
            } else if first {
                st.satellite_select = sel.clone();
                st.satellite_before = seen.current(&sel);
                save(st);
            }
            if chosen {
                log::info!(event = "ha_setup"; "the satellite is on the assistant chosen");
                st.applied_assistant = body.choice.assistant.clone();
                save(st);
            }
        }
        if let Some(sel) = seen.entity_of(&w, "-vad_sensitivity") {
            let first = st.vad_select.is_empty();
            if first {
                st.vad_select = sel.clone();
                st.vad_before = seen.current(&sel);
                save(st);
            }
            if (first || forced("vad"))
                && seen.current(&sel) != "relaxed"
                && seen.options(&sel).iter().any(|o| o == "relaxed")
            {
                // 1.25 s of silence instead of 0.7: the first pause does not end the sentence.
                select(api, &sel, "relaxed")?;
            }
        }
    }
    let spoken = if body.other() {
        Ok(false)
    } else {
        refresh_speech(api, &seen, st, body)
    };
    match spoken {
        Ok(true) => save(st),
        Ok(false) => {}
        Err(e) => log::warn!(event = "ha_setup"; "language of the voice: {e}"),
    }
    st.configured = true;
    save(st);
    seen = read(api)?;
    cache = AgentCache::default();
    let mut rows = rows_of(api, &seen, st, body, brain, &mut cache);
    st.set_seal(sealed(&rows, &seen, st, body, cache.settings.as_ref()));
    save(st);
    if st.room_locked {
        seal::explain(&mut rows, &st.seal);
    }
    progress(&rows);
    Ok(rows)
}

/// Removes the agents the body made under an AI it moved away from (errors are logged and
/// retried at the next run; an agent whose AI is gone went with it).
fn retire_agents(api: &mut dyn Api, seen: &Seen, st: &mut State) {
    let mut keep = Vec::new();
    for (entry, sub) in std::mem::take(&mut st.retired_agents) {
        if seen.entry(&entry).is_none() || (entry == st.ai_entry && sub == st.agent_sub) {
            continue;
        }
        match api.ws(
            json!({"type": "config_entries/subentries/delete", "entry_id": entry,
                            "subentry_id": sub}),
        ) {
            Ok(_) => log::info!(event = "ha_setup"; "the agent under the AI left behind removed"),
            Err(e) => {
                log::warn!(event = "ha_setup"; "the agent left behind: {e}");
                keep.push((entry, sub));
            }
        }
    }
    st.retired_agents = keep;
}

pub(super) fn drop_flow(api: &mut dyn Api, flow_id: &str) {
    let _ = api.rest(
        "DELETE",
        &format!("/api/config/config_entries/subentries/flow/{flow_id}"),
        None,
    );
}

/// The agent's first form sent with `data`; a further form (the model settings when not
/// recommended) gets its defaults.
pub(super) fn submit_plain(
    api: &mut dyn Api,
    flow_id: &str,
    data: &serde_json::Map<String, Value>,
) -> Result<Value, String> {
    let (_, mut r) = api.rest(
        "POST",
        &format!("/api/config/config_entries/subentries/flow/{flow_id}"),
        Some(Value::Object(data.clone())),
    )?;
    for _ in 0..3 {
        if s(&r, "type") != "form" {
            break;
        }
        let id = s(&r, "flow_id").to_string();
        let d = fill(&r, data, false);
        r = api
            .rest(
                "POST",
                &format!("/api/config/config_entries/subentries/flow/{id}"),
                Some(Value::Object(d)),
            )?
            .1;
    }
    Ok(r)
}

/// "Unlink": the satellite's options back as they were, the body's tools off the user's assistants it
/// gave them to, and what the body made removed (the pipeline, the agent and any left behind by a move, the preferred AI task it set, the MCP and
/// the Wyoming integrations, the memory state of the character `name`), newest first. Errors are
/// logged and the rest goes on.
pub fn unlink(api: &mut dyn Api, st: &State, name: &str) -> Vec<String> {
    let mut errors = Vec::new();
    let mut note = |what: &str, r: Result<(), String>| {
        if let Err(e) = r {
            log::warn!(event = "ha_setup"; "unlink: {what}: {e}");
            errors.push(format!("{what}: {e}"));
        }
    };
    if !st.vad_select.is_empty() && !st.vad_before.is_empty() {
        note("vad", select(api, &st.vad_select, &st.vad_before));
    }
    if !st.satellite_select.is_empty() && !st.satellite_before.is_empty() {
        note(
            "satellite",
            select(api, &st.satellite_select, &st.satellite_before),
        );
    }
    if st.pipeline_ours && !st.pipeline.is_empty() {
        let r =
            api.ws(json!({"type": "assist_pipeline/pipeline/delete", "pipeline_id": st.pipeline}));
        note("pipeline", r.map(|_| ()));
    }
    // Before the tools go: an assistant that still named them would fail everywhere.
    // And before the agents: an AI loads again after losing one, and then takes nothing.
    let named = other::take_all_back(api, st);
    for e in &named {
        note("an assistant that has the body's tools", Err(e.clone()));
    }
    // An agent deleted in Home Assistant before is no error: nothing is left to remove.
    if st.agent_ours
        && !st.agent_sub.is_empty()
        && !subentries(api, &st.ai_entry).is_ok_and(|a| !a.contains(&st.agent_sub))
    {
        let r = api.ws(
            json!({"type": "config_entries/subentries/delete", "entry_id": st.ai_entry,
                              "subentry_id": st.agent_sub}),
        );
        note("agent", r.map(|_| ()));
    }
    for (entry, sub) in &st.retired_agents {
        let r = api.ws(
            json!({"type": "config_entries/subentries/delete", "entry_id": entry,
                              "subentry_id": sub}),
        );
        note("agent", r.map(|_| ()));
    }
    if !st.ai_task_set.is_empty() {
        let now = api
            .ws(json!({"type": "ai_task/preferences/get"}))
            .map(|p| s(&p, "gen_data_entity_id").to_string());
        if now.as_deref() == Ok(st.ai_task_set.as_str()) {
            let r = api.ws(json!({"type": "ai_task/preferences/set", "gen_data_entity_id": null}));
            note("ai_task", r.map(|_| ()));
        }
    }
    for (ours, id, what) in [
        (st.mcp_ours && named.is_empty(), &st.mcp_entry, "mcp"),
        (st.wyoming_ours, &st.wyoming_entry, "wyoming"),
    ] {
        if ours && !id.is_empty() {
            let r = api.rest(
                "DELETE",
                &format!("/api/config/config_entries/entry/{id}"),
                None,
            );
            note(what, r.map(|_| ()));
        }
    }
    // Never set up: nothing was published, that state is another device's.
    if !st.configured && st.mcp_entry.is_empty() {
        return errors;
    }
    // What the agent knew (ha/memory.rs): gone with the link; already gone is fine.
    let path = format!("/api/states/{}", super::super::memory::entity_id(name));
    match api.rest("DELETE", &path, None) {
        Err(e) if !e.contains("HTTP 404") => note("memory", Err(e)),
        _ => {}
    }
    errors
}
