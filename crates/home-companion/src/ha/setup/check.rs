// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What there is in Home Assistant, read and told as rows.

use super::*;

pub(super) fn read(api: &mut dyn Api) -> Result<Seen, String> {
    let (status, entries) = api.rest("GET", "/api/config/config_entries/entry", None)?;
    if status == 401 || status == 403 {
        return Err(format!("config entries: HTTP {status}"));
    }
    let user = api.ws(json!({"type": "auth/current_user"}))?;
    let pl = api.ws(json!({"type": "assist_pipeline/pipeline/list"}))?;
    Ok(Seen {
        entries: entries.as_array().cloned().unwrap_or_default(),
        registry: entity_registry(api)?,
        states: api
            .ws(json!({"type": "get_states"}))?
            .as_array()
            .cloned()
            .unwrap_or_default(),
        pipelines: pl
            .get("pipelines")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        preferred: s(&pl, "preferred_pipeline").to_string(),
        is_admin: user
            .get("is_admin")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

/// The state of an entry: "loaded", "setup_retry", "setup_error", "not_loaded"…
pub(super) fn entry_state(e: &Value) -> &str {
    s(e, "state")
}

/// The Wyoming entry of this satellite: the one the body made, else one titled with its name
/// that has a satellite.
pub(super) fn find_wyoming(seen: &Seen, st: &State, body: &Body) -> Option<String> {
    let mut others = named(seen, "wyoming", &body.name)
        .into_iter()
        .filter(|id| seen.entity_of(id, "-assist_satellite").is_some());
    match seen.entry(&st.wyoming_entry) {
        // It does not work and yet Home Assistant is connected: through another one.
        Some(e) if entry_state(e) != "loaded" && !body.presence.is_away() => others
            .find(|id| seen.entry(id).is_some_and(|e| entry_state(e) == "loaded"))
            .or(Some(st.wyoming_entry.clone())),
        Some(_) => Some(st.wyoming_entry.clone()),
        None => others.next(),
    }
}

/// The entries of a domain with the body's name, the ones that work first.
pub(super) fn named(seen: &Seen, domain: &str, name: &str) -> Vec<String> {
    let mut v: Vec<&Value> = seen
        .entries
        .iter()
        .filter(|e| s(e, "domain") == domain && s(e, "title") == name)
        .collect();
    v.sort_by_key(|e| entry_state(e) != "loaded");
    v.iter().map(|e| s(e, "entry_id").to_string()).collect()
}

pub(super) fn find_mcp(seen: &Seen, st: &State, body: &Body) -> Option<String> {
    if seen.entry(&st.mcp_entry).is_some() {
        return Some(st.mcp_entry.clone());
    }
    named(seen, "mcp", &body.name).into_iter().next()
}

/// The AI to use: the one chosen on the screen while it exists, else the one the agent lives
/// under, else the first one.
pub(super) fn find_ai<'a>(seen: &'a Seen, st: &State, chosen: &str) -> Option<&'a Value> {
    let ais = seen.ais();
    let by_id = |id: &str| {
        (!id.is_empty())
            .then(|| ais.iter().find(|e| s(e, "entry_id") == id))
            .flatten()
    };
    by_id(chosen)
        .or(by_id(&st.ai_entry))
        .or(ais.first())
        .copied()
}

/// The conversation entity of the body's agent, under the AI in use.
pub(super) fn agent_of(seen: &Seen, st: &State, body: &Body) -> Option<String> {
    find_ai(seen, st, &body.choice.ai)
        .filter(|e| s(e, "entry_id") == st.ai_entry)
        .and_then(|_| seen.agent_entity(&st.agent_sub))
}

/// The timbres a voice engine has for a language (`tts/engine/voices`; empty when it has none
/// to choose from or cannot tell).
fn engine_voices(api: &mut dyn Api, engine: &str, language: &str) -> Vec<Pick> {
    if engine.is_empty() || language.is_empty() {
        return Vec::new();
    }
    let r = match api
        .ws(json!({"type": "tts/engine/voices", "engine_id": engine, "language": language}))
    {
        Ok(r) => r,
        Err(e) => {
            log::warn!(event = "ha_setup"; "voices of {engine} ({language}): {e}");
            return Vec::new();
        }
    };
    r.get("voices")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|v| !s(v, "voice_id").is_empty())
        .map(|v| Pick {
            id: s(v, "voice_id").to_string(),
            name: match s(v, "name") {
                "" => s(v, "voice_id").to_string(),
                n => n.to_string(),
            },
        })
        .collect()
}

/// Home Assistant's areas, by name (none when it cannot tell).
pub(super) fn rooms(api: &mut dyn Api) -> Vec<Pick> {
    let areas = match api.ws(json!({"type": "config/area_registry/list"})) {
        Ok(v) => v,
        Err(e) => {
            log::info!(event = "ha_setup"; "areas: {e}");
            return Vec::new();
        }
    };
    let mut v: Vec<Pick> = areas
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| !s(a, "area_id").is_empty() && !s(a, "name").is_empty())
        .map(|a| Pick {
            id: s(a, "area_id").to_string(),
            name: s(a, "name").to_string(),
        })
        .collect();
    v.sort_by_key(|p| p.name.to_lowercase());
    v
}

/// The satellite's device in Home Assistant and its area ("" = none).
fn satellite_device(api: &mut dyn Api, entry: &str) -> Option<(String, String)> {
    let v = api
        .ws(json!({"type": "config/device_registry/list"}))
        .map_err(|e| log::info!(event = "ha_setup"; "devices: {e}"))
        .ok()?;
    v.as_array()?
        .iter()
        .find(|d| {
            d["config_entries"]
                .as_array()
                .is_some_and(|c| c.iter().any(|x| x.as_str() == Some(entry)))
        })
        .map(|d| (s(d, "id").to_string(), s(d, "area_id").to_string()))
}

/// The satellite's entity by the name it has now: the user may rename it in Home Assistant (with
/// its device), and the brain and the intercom know this device by it. Only the entity of the
/// entry in the state; true: `st` changed.
pub fn follow_satellite(api: &mut dyn Api, st: &mut State) -> Result<bool, String> {
    if st.wyoming_entry.is_empty() || st.satellite.is_empty() {
        return Ok(false);
    }
    let entry = st.wyoming_entry.clone();
    let own = |e: &Value| {
        s(e, "config_entry_id") == entry && s(e, "unique_id").ends_with("-assist_satellite")
    };
    // The whole registry may be megabytes: only when this one is not it any more.
    let known = json!({"type": "config/entity_registry/get", "entity_id": st.satellite});
    if api.ws(known).is_ok_and(|e| own(&e)) {
        return Ok(false);
    }
    let all = entity_registry(api)?;
    let Some(now) = all.iter().find(|e| own(e)).map(|e| s(e, "entity_id")) else {
        return Ok(false);
    };
    if now.is_empty() || now == st.satellite {
        return Ok(false);
    }
    log::info!(event = "ha_setup"; "the satellite was {}, now it is {now}", st.satellite);
    st.satellite = now.to_string();
    Ok(true)
}

/// The satellite's device into the room chosen on the screen, once (a later change made in Home
/// Assistant stays). Nothing without a choice or a satellite.
pub(super) fn follow_room(api: &mut dyn Api, seen: &Seen, st: &mut State, body: &Body) {
    if body.room.is_empty() || st.applied_room == body.room {
        return;
    }
    let Some(entry) = find_wyoming(seen, st, body) else {
        return;
    };
    let Some((device, area)) = satellite_device(api, &entry) else {
        return;
    };
    if area != body.room
        && let Err(e) = api.ws(json!({"type": "config/device_registry/update",
            "device_id": device, "area_id": body.room}))
    {
        log::warn!(event = "ha_setup"; "room {}: {e}", body.room);
        return;
    }
    st.applied_room = body.room.clone();
    log::info!(event = "ha_setup"; "the satellite is in {}", body.room);
}

/// What may be chosen and what is in use, as Home Assistant has it (`model`: the agent's, read
/// from its form already).
fn choices_of(
    api: &mut dyn Api,
    seen: &Seen,
    st: &State,
    body: &Body,
    model: Option<model::Model>,
) -> Choices {
    let ai = seen
        .ais()
        .iter()
        .map(|e| Pick {
            id: s(e, "entry_id").to_string(),
            name: s(e, "title").to_string(),
        })
        .collect();
    let pipeline = seen.pipeline(&st.pipeline);
    let engine = |k: &str| pipeline.map(|p| s(p, k).to_string()).unwrap_or_default();
    let voice = engine_voices(api, &engine("tts_engine"), &engine("tts_language"));
    let room = rooms(api);
    // Where Home Assistant has the satellite; before the setup the choice on the screen (an entry
    // with the same name is another device's then).
    let mine = st.configured || seen.entry(&st.wyoming_entry).is_some();
    let in_room = mine
        .then(|| find_wyoming(seen, st, body))
        .flatten()
        .and_then(|e| satellite_device(api, &e))
        .map_or_else(|| body.room.clone(), |(_, area)| area);
    Choices {
        room,
        ai,
        stt: seen.picks("stt"),
        tts: seen.picks("tts"),
        voice,
        model: model.map(Box::new),
        current: Choice {
            ai: find_ai(seen, st, &body.choice.ai)
                .map(|e| s(e, "entry_id").to_string())
                .unwrap_or_default(),
            stt: engine("stt_engine"),
            tts: engine("tts_engine"),
            voice: engine("tts_voice"),
            room: in_room,
        },
        speech: pipeline
            .and_then(super::super::tts::TtsTarget::of_pipeline)
            .map(Box::new),
    }
}

/// What may be chosen on the screen (Home Assistant read once).
pub fn choices(api: &mut dyn Api, st: &State, body: &Body) -> Result<Choices, String> {
    choices_asked(api, st, body, false)
}

/// [`choices`]; `ask`: with the models the agent's form hides ([`model::Model::unread`]).
pub(super) fn choices_asked(
    api: &mut dyn Api,
    st: &State,
    body: &Body,
    ask: bool,
) -> Result<Choices, String> {
    let seen = read(api)?;
    let agent = agent_of(&seen, st, body);
    let model = agent.and_then(|_| model::read(api, &st.ai_entry, &st.agent_sub, ask).ok());
    Ok(choices_of(api, &seen, st, body, model.and_then(|m| m.1)))
}

/// The user chose `id` for `kind` ("ai", "stt", "tts", "voice") on the screen: `choice` changed
/// (the caller saves it and `st`, then runs [`repair`]). An AI with speech-to-text or voice
/// entities of its own preselects them; the pipeline follows at the next run even where it was
/// changed in Home Assistant. Another voice engine forgets the timbre chosen for the old one
/// (its default, or the character's, until one is chosen again).
pub fn choose(
    api: &mut dyn Api,
    st: &mut State,
    choice: &mut Choice,
    kind: &str,
    id: &str,
) -> Result<(), String> {
    match kind {
        "ai" => {
            let seen = read(api)?;
            choice.ai = id.to_string();
            if let Some(stt) = seen.own(id, "stt") {
                choice.stt = stt;
                st.applied_stt.clear();
            }
            if let Some(tts) = seen.own(id, "tts") {
                if choice.tts != tts {
                    choice.voice.clear();
                    st.applied_voice.clear();
                }
                choice.tts = tts;
                st.applied_tts.clear();
            }
            st.pipeline_move = true;
        }
        "stt" => {
            choice.stt = id.to_string();
            st.applied_stt.clear();
        }
        "tts" => {
            if choice.tts != id {
                choice.voice.clear();
                st.applied_voice.clear();
            }
            choice.tts = id.to_string();
            st.applied_tts.clear();
        }
        "voice" => {
            choice.voice = id.to_string();
            st.applied_voice.clear();
        }
        _ => return Err(format!("choose: {kind}")),
    }
    Ok(())
}

/// The user chose a model on the screen ([`model::change`]). The AI's integration loads again
/// after it, a moment later: until then its forms are the old ones, then they do not answer.
pub(super) fn choose_model(api: &mut dyn Api, st: &State, id: &str) -> Result<(), model::Refused> {
    model::change(api, &st.ai_entry, &st.agent_sub, id)?;
    std::thread::sleep(Duration::from_secs(1));
    let _ = wait_for(api, 15, |api| {
        let read = model::read(api, &st.ai_entry, &st.agent_sub, false);
        read.ok().and_then(|(_, model)| model)
    });
    Ok(())
}

/// The first setup waits for the room: neither chosen nor left out by the user, and Home
/// Assistant has some. Whatever started the setup: with the plain name it would find another
/// device's things.
pub(super) fn room_wanted(
    api: &mut dyn Api,
    st: &State,
    settings: &crate::settings::Settings,
) -> bool {
    !st.configured
        && settings.room().is_none_or(|r| r.called.is_empty())
        && !settings.room_left_out()
        && !rooms(api).is_empty()
}

/// Another device is called `name` in Home Assistant already: its satellite, tools, agent,
/// pipeline or memory. (Home Assistant connected to this one through an entry of that name, and
/// none with the name it has now: its own, from before an installation from scratch.)
fn name_taken(api: &mut dyn Api, seen: &Seen, body: &Body, name: &str) -> Result<bool, String> {
    if !named(seen, "wyoming", name).is_empty()
        && named(seen, "wyoming", &body.name).is_empty()
        && !body.presence.is_away()
    {
        return Ok(false);
    }
    if ["wyoming", "mcp"]
        .iter()
        .any(|d| !named(seen, d, name).is_empty())
        || seen.pipelines.iter().any(|p| s(p, "name") == name)
        || seen.state(&super::super::memory::entity_id(name)).is_some()
    {
        return Ok(true);
    }
    for ai in seen.ais() {
        let subs = api
            .ws(json!({"type": "config_entries/subentries/list", "entry_id": s(ai, "entry_id")}))?;
        if subs
            .as_array()
            .is_some_and(|v| v.iter().any(|x| s(x, "title") == name))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A device's name without the room it ends with (`before`).
fn without_room<'a>(name: &'a str, before: &str) -> &'a str {
    match name.strip_suffix(before) {
        Some(p) if !before.is_empty() && !p.trim().is_empty() => p.trim_end(),
        _ => name,
    }
}

/// The device's name once started again: the room just kept in the settings, after the name it
/// had (`before`: the room in that).
pub(super) fn new_name(name: &str, before: &str, settings: &crate::settings::Settings) -> String {
    let called = settings.room().unwrap_or_default().called;
    crate::settings::named_with_room(without_room(name, before), &called)
}

/// The room as it goes into the device's name: numbered when another device has that name.
fn free_name(api: &mut dyn Api, body: &Body, before: &str, room: &str) -> Result<String, String> {
    let plain = without_room(&body.name, before);
    let seen = read(api)?;
    for n in 1..100 {
        let called = if n == 1 {
            room.to_string()
        } else {
            format!("{room} {n}")
        };
        let name = crate::settings::named_with_room(plain, &called);
        if name == body.name || !name_taken(api, &seen, body, &name)? {
            return Ok(called);
        }
    }
    Err(format!("{room}: no free name"))
}

/// The user chose the area `id` as the device's room: kept in the settings, and the satellite's
/// device follows in Home Assistant. Before Home Assistant is set up for the device the room is
/// in its name too, so that two devices with the same character never take each other's things
/// there: true when the name changed (the body starts again).
pub fn choose_room(
    api: &mut dyn Api,
    st: &mut State,
    body: &mut Body,
    settings: &crate::settings::Settings,
    id: &str,
) -> Result<bool, String> {
    let name = rooms(api)
        .into_iter()
        .find(|r| r.id == id)
        .map(|r| r.name)
        .ok_or_else(|| format!("room {id}: not in Home Assistant"))?;
    let before = settings.room().unwrap_or_default().called;
    let called = if st.configured {
        before.clone()
    } else {
        free_name(api, body, &before, &name)?
    };
    let renamed = called != before;
    settings
        .save_room(&crate::settings::Room {
            id: id.to_string(),
            name,
            called,
        })
        .map_err(|e| format!("room: {e}"))?;
    body.room = id.to_string();
    st.applied_room.clear();
    if st.configured {
        let seen = read(api)?;
        follow_room(api, &seen, st, body);
    }
    Ok(renamed)
}

/// The first language an engine supports for `language` (Home Assistant sorts them best first).
fn engine_language(api: &mut dyn Api, kind: &str, engine: &str, language: &str) -> Option<String> {
    let r = api
        .ws(json!({"type": format!("{kind}/engine/list"), "language": language}))
        .ok()?;
    r.get("providers")?
        .as_array()?
        .iter()
        .find(|p| s(p, "engine_id") == engine)?
        .get("supported_languages")?
        .as_array()?
        .first()?
        .as_str()
        .map(String::from)
}

/// The pipeline's fields for a speech-to-text (`stt`) or voice (`tts`) engine in the pipeline's
/// language: the preferred pipeline's own when it uses that engine (its voice too), else the
/// engine's first language for it and its default voice.
pub(super) fn engine_fields(
    api: &mut dyn Api,
    seen: &Seen,
    kind: &str,
    engine: &str,
    language: &str,
) -> serde_json::Map<String, Value> {
    let mut out = serde_json::Map::new();
    let lang_key = format!("{kind}_language");
    out.insert(format!("{kind}_engine"), json!(engine));
    let pref = seen
        .pipeline(&seen.preferred)
        .filter(|p| s(p, &format!("{kind}_engine")) == engine && !s(p, &lang_key).is_empty());
    if let Some(p) = pref {
        let v = p[&lang_key].clone();
        out.insert(lang_key, v);
        if kind == "tts" {
            out.insert(
                "tts_voice".into(),
                p.get("tts_voice").cloned().unwrap_or(Value::Null),
            );
        }
    } else {
        let lang =
            engine_language(api, kind, engine, language).unwrap_or_else(|| language.to_string());
        out.insert(lang_key, json!(lang));
        if kind == "tts" {
            out.insert("tts_voice".into(), Value::Null);
        }
    }
    out
}

/// The timbre to put into the pipeline for its voice `engine` in `language`: the one chosen on
/// the screen, once (only while the engine offers it); else, when the body has just put the
/// engine in (`engine_set`) and nothing is chosen, the character's first preferred timbre the
/// engine offers. None = the pipeline's timbre stays.
pub(super) fn voice_to_set(
    api: &mut dyn Api,
    st: &mut State,
    body: &Body,
    engine: &str,
    language: &str,
    engine_set: bool,
) -> Option<String> {
    let chosen = &body.choice.voice;
    let choice_pending = !chosen.is_empty() && *chosen != st.applied_voice;
    let character = engine_set && chosen.is_empty() && !body.voices.is_empty();
    if !choice_pending && !character {
        return None;
    }
    let voices = engine_voices(api, engine, language);
    let offered = |id: &str| voices.iter().any(|v| v.id == id);
    if choice_pending {
        st.applied_voice = chosen.clone();
        // An empty list is a failed read, not an engine without that voice: the user picked it
        // from Home Assistant's own list.
        if !voices.is_empty() && !offered(chosen) {
            log::info!(event = "ha_setup"; "voice {chosen}: not offered by {engine} ({language})");
            return None;
        }
        return Some(chosen.clone());
    }
    body.voices.iter().find(|v| offered(v)).cloned()
}

/// A choice still to put into the pipeline: chosen, existing, not put in yet.
pub(super) fn pending<'a>(seen: &Seen, chosen: &'a str, applied: &str) -> Option<&'a str> {
    (!chosen.is_empty() && chosen != applied && seen.state(chosen).is_some()).then_some(chosen)
}

/// The agent's current settings, read from its reconfigure form (Home Assistant has no other
/// way to read a subentry's data); the flow is closed again.
pub(super) fn agent_settings(api: &mut dyn Api, ai: &str, sub: &str) -> Result<Value, String> {
    sub_settings(api, ai, "conversation", sub)
}

/// A subentry's current settings (`kind`: its type, "conversation", "tts", "stt"), read from its
/// reconfigure form; the flow is closed again.
pub(super) fn sub_settings(
    api: &mut dyn Api,
    ai: &str,
    kind: &str,
    sub: &str,
) -> Result<Value, String> {
    let (_, f) = api.rest(
        "POST",
        "/api/config/config_entries/subentries/flow",
        Some(
            json!({"handler": [ai, kind], "show_advanced_options": false,
                    "subentry_id": sub, "source": "reconfigure"}),
        ),
    )?;
    if let Some(id) = f.get("flow_id").and_then(Value::as_str) {
        let _ = api.rest(
            "DELETE",
            &format!("/api/config/config_entries/subentries/flow/{id}"),
            None,
        );
    }
    let mut out = serde_json::Map::new();
    for field in f
        .get("data_schema")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let v = shown(field).cloned().unwrap_or(Value::Null);
        out.insert(s(field, "name").to_string(), v);
    }
    Ok(Value::Object(out))
}

/// The LLM API id of an MCP entry, as agents list it.
pub(super) fn mcp_api(entry: &str) -> String {
    format!("mcp-{entry}")
}

pub(super) fn has_api(settings: &Value, api: &str) -> bool {
    match settings.get("llm_hass_api") {
        Some(Value::Array(a)) => a.iter().any(|v| v.as_str() == Some(api)),
        Some(Value::String(v)) => v == api,
        _ => false,
    }
}

/// Asks the brain about its tools (None: it does not answer).
pub type BrainFn = fn() -> Option<BrainInfo>;

/// Every row, read-only. `brain` = what the brain says (None: it does not answer).
pub fn check(api: &mut dyn Api, st: &State, body: &Body, brain: BrainFn) -> Vec<Row> {
    check_all(api, st, body, brain).0
}

/// Home Assistant could not be asked: why, and nothing else known.
pub(super) fn unreachable_rows(error: String) -> Vec<Row> {
    let mut rows = vec![Row::new("link", Level::Bad, "unreachable").arg("error", error)];
    rows.extend(
        ROWS[1..]
            .iter()
            .map(|id| Row::new(id, Level::Unknown, "unknown")),
    );
    rows
}

/// Every row, what may be chosen on the screen (None: Home Assistant could not be read) and
/// whether the voice is sealed.
pub fn check_all(
    api: &mut dyn Api,
    st: &State,
    body: &Body,
    brain: BrainFn,
) -> (Vec<Row>, Option<Choices>, Seal) {
    body.presence.settle();
    let seen = match read(api) {
        Ok(s) => s,
        Err(e) => {
            return (unreachable_rows(e), None, Seal::default());
        }
    };
    let mut cache = AgentCache::default();
    let mut rows = rows_of(api, &seen, st, body, brain, &mut cache);
    let seal = sealed(&rows, &seen, st, body, cache.settings.as_ref());
    if st.room_locked {
        seal::explain(&mut rows, &seal);
    }
    let choices = choices_of(api, &seen, st, body, cache.model);
    (rows, Some(choices), seal)
}

#[derive(Default)]
pub(super) struct AgentCache {
    pub(super) settings: Option<Value>,
    model: Option<model::Model>,
}

pub(super) fn rows_of(
    api: &mut dyn Api,
    seen: &Seen,
    st: &State,
    body: &Body,
    brain: BrainFn,
    cache: &mut AgentCache,
) -> Vec<Row> {
    let brain = brain();
    let mut rows = Vec::new();
    rows.push(if seen.is_admin {
        Row::new("link", Level::Ok, "ok")
    } else {
        Row::new("link", Level::Bad, "not_admin")
    });

    // The satellite: what its integration says, and whether Home Assistant is really connected.
    let wy = find_wyoming(seen, st, body);
    let here = address::satellite_address(body);
    let elsewhere =
        |e: &Value, written: &str, here: &str| address::known(e, written).filter(|at| at != here);
    rows.push(match wy.as_deref().and_then(|id| seen.entry(id)) {
        None => Row::new("wyoming", Level::Bad, "missing"),
        Some(e) if !s(e, "disabled_by").is_empty() => Row::new("wyoming", Level::Bad, "disabled"),
        Some(e) if entry_state(e) == "loaded" && !body.presence.is_away() => {
            Row::new("wyoming", Level::Ok, "ok")
        }
        Some(e) if seen.is_muted(s(e, "entry_id")) => Row::new("wyoming", Level::Bad, "muted"),
        Some(e) => match elsewhere(e, &st.wyoming_address, &here) {
            Some(at) => Row::new("wyoming", Level::Bad, "elsewhere").arg("address", at),
            None if entry_state(e) == "loaded" => {
                Row::new("wyoming", Level::Bad, "not_connected").arg("address", here.clone())
            }
            None => Row::new("wyoming", Level::Bad, "not_loaded").arg("address", here.clone()),
        },
    });
    let hears = rows
        .last()
        .is_some_and(|r| r.level == Level::Ok || r.key == "ha_wyoming_muted");

    // The tools.
    let mcp = find_mcp(seen, st, body);
    rows.push(match mcp.as_deref().and_then(|id| seen.entry(id)) {
        None => Row::new("mcp", Level::Bad, "missing"),
        Some(e) if !s(e, "disabled_by").is_empty() => Row::new("mcp", Level::Bad, "disabled"),
        Some(e) => match (elsewhere(e, &st.mcp_address, &body.mcp_url()), &brain) {
            (Some(at), _) => Row::new("mcp", Level::Bad, "elsewhere").arg("address", at),
            (None, _) if entry_state(e) != "loaded" => {
                Row::new("mcp", Level::Bad, "not_loaded").arg("address", body.mcp_url())
            }
            (None, None) => Row::new("mcp", Level::Warn, "no_brain"),
            (None, Some(b)) if b.tools_listed_at == 0 => Row::new("mcp", Level::Ok, "ok_not_read"),
            (None, Some(b)) => Row::new("mcp", Level::Ok, "ok").arg("time", hm(b.tools_listed_at)),
        },
    });
    // No repair helps while another entry has the body's address.
    if let Some(names) = (st.mcp_taken.as_ref()).and_then(|t| t.names(seen, &body.mcp_url()))
        && let Some(r) = rows.last_mut()
        && r.level == Level::Bad
        && r.key != "ha_mcp_disabled"
    {
        *r = Row::new("mcp", Level::Bad, "taken")
            .arg("address", body.mcp_url())
            .arg("entries", names);
    }

    // The AI and the agent.
    let ai = find_ai(seen, st, &body.choice.ai);
    rows.push(match ai {
        None => Row::new("ai", Level::Skipped, "none"),
        Some(e) if entry_state(e) != "loaded" => Row::new("ai", Level::Bad, "not_loaded")
            .arg("ai", s(e, "title"))
            .arg("state", entry_state(e)),
        Some(e) => Row::new("ai", Level::Ok, "ok").arg("ai", s(e, "title")),
    });
    let agent = agent_of(seen, st, body);
    rows.push(match (ai, &agent) {
        (None, _) => Row::new("agent", Level::Skipped, "no_ai"),
        (Some(_), None) => Row::new("agent", Level::Bad, "missing"),
        (Some(e), Some(entity)) => {
            if cache.settings.is_none()
                && let Ok((settings, model)) =
                    model::read(api, s(e, "entry_id"), &st.agent_sub, false)
            {
                (cache.settings, cache.model) = (Some(settings), model);
            }
            let settings = cache.settings.clone().unwrap_or(Value::Null);
            let recommended = settings.get("recommended") == Some(&json!(true));
            let model = (cache.model.as_ref().map(model::Model::name)).filter(|m| !m.is_empty());
            match &mcp {
                Some(m) if !settings.is_null() && !has_api(&settings, &mcp_api(m)) => {
                    Row::new("agent", Level::Warn, "no_tools")
                        .arg("agent", entity.clone())
                        .repairable()
                }
                // "Only its own room": other tools would go round the brain and its gates.
                Some(m)
                    if st.room_locked
                        && !settings.is_null()
                        && !only_api(&settings, &mcp_api(m)) =>
                {
                    Row::new("agent", Level::Warn, "more_tools")
                        .arg("agent", entity.clone())
                        .repairable()
                }
                _ => match model {
                    Some(m) => Row::new("agent", Level::Ok, "ok_model")
                        .arg("agent", entity.clone())
                        .arg("model", m),
                    None if recommended => {
                        Row::new("agent", Level::Ok, "ok").arg("agent", entity.clone())
                    }
                    None => Row::new("agent", Level::Ok, "ok_plain").arg("agent", entity.clone()),
                },
            }
        }
    });
    // The detail names the AI it lives under ("With Google Generative AI").
    if let (Some(e), Some(r)) = (ai, rows.last_mut()) {
        r.args.push(("ai".into(), s(e, "title").to_string()));
    }

    // The pipeline.
    let want_agent = agent.clone().unwrap_or_else(|| DEFAULT_AGENT.to_string());
    let pipeline = seen.pipeline(&st.pipeline);
    rows.push(match pipeline {
        None => Row::new("pipeline", Level::Bad, "missing"),
        Some(p) => {
            let engine = s(p, "conversation_engine");
            let engine_exists = engine == DEFAULT_AGENT || seen.state(engine).is_some();
            let names = |id: &str| {
                if id.is_empty() {
                    "—".to_string()
                } else {
                    seen.friendly(id)
                }
            };
            let base = |lvl, what| {
                Row::new("pipeline", lvl, what)
                    .arg("stt", names(s(p, "stt_engine")))
                    .arg("tts", names(s(p, "tts_engine")))
            };
            if !engine_exists {
                base(Level::Bad, "agent_gone")
            } else if engine != want_agent || p.get("prefer_local_intents") == Some(&json!(true)) {
                base(Level::Warn, "changed").repairable()
            } else if s(p, "stt_engine").is_empty() || s(p, "tts_engine").is_empty() {
                base(Level::Warn, "no_voice")
            } else {
                base(Level::Ok, "ok")
            }
        }
    });

    // The satellite's selects.
    let pipe_name = pipeline
        .map(|p| s(p, "name").to_string())
        .unwrap_or_else(|| body.name.clone());
    for (id, suffix, want) in [
        ("satellite", "-pipeline", pipe_name.as_str()),
        ("vad", "-vad_sensitivity", "relaxed"),
    ] {
        // Of a satellite Home Assistant does not reach, its options say nothing.
        let sel = wy
            .as_deref()
            .filter(|_| hears)
            .and_then(|w| seen.entity_of(w, suffix));
        rows.push(match sel {
            None => Row::new(id, Level::Unknown, "no_satellite"),
            Some(sel) => {
                let now = seen.current(&sel);
                if now == want {
                    Row::new(id, Level::Ok, "ok")
                } else if id == "satellite" && pipeline.is_none() {
                    Row::new(id, Level::Bad, "no_pipeline")
                } else {
                    let set_before = if id == "satellite" {
                        &st.satellite_select
                    } else {
                        &st.vad_select
                    };
                    // Home Assistant's own options have words of their own on the screen.
                    let what = match (id, now.as_str()) {
                        ("satellite", "preferred") => "changed_preferred",
                        ("vad", "default") => "changed_default",
                        ("vad", "aggressive") => "changed_aggressive",
                        _ => "changed",
                    };
                    let r = Row::new(
                        id,
                        if set_before.is_empty() {
                            Level::Bad
                        } else {
                            Level::Warn
                        },
                        what,
                    )
                    .arg("now", now);
                    if set_before.is_empty() {
                        r
                    } else {
                        r.repairable()
                    }
                }
            }
        });
    }

    // The AI task of the memory jobs.
    let first_task = seen
        .states
        .iter()
        .map(|e| s(e, "entity_id"))
        .find(|id| id.starts_with("ai_task."))
        .map(String::from);
    let preferred = api
        .ws(json!({"type": "ai_task/preferences/get"}))
        .ok()
        .and_then(|p| {
            p.get("gen_data_entity_id")
                .and_then(Value::as_str)
                .map(String::from)
        });
    rows.push(match preferred.or(first_task) {
        Some(t) => Row::new("ai_task", Level::Ok, "ok").arg("entity", seen.friendly(&t)),
        None => Row::new("ai_task", Level::Skipped, "none"),
    });
    // What this run did to an address, or could not.
    for (id, what, at) in &st.notes {
        let applies = |l: Level| (what == "moved") == (l == Level::Ok);
        if let Some(r) = rows.iter_mut().find(|r| r.id == *id && applies(r.level)) {
            r.key = format!("ha_{id}_{what}");
            r.args.push(("address".into(), at.clone()));
        }
    }
    rows
}
