// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What the user may choose for the device in Home Assistant (voice, agent, room, model), and the choice made.

use super::*;

/// The timbres a voice engine has for a language (`tts/engine/voices`; empty when it has none
/// to choose from or cannot tell).
pub(super) fn engine_voices(api: &mut dyn Api, engine: &str, language: &str) -> Vec<Pick> {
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

/// What may be chosen and what is in use, as Home Assistant has it (`model`: the agent's, read
/// from its form already).
pub(super) fn choices_of(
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
    let pipeline = other::in_use(seen, st, body);
    let engine = |k: &str| pipeline.map(|p| s(p, k).to_string()).unwrap_or_default();
    // Another assistant's voice is not chosen here.
    let voice = if body.other() {
        Vec::new()
    } else {
        engine_voices(api, &engine("tts_engine"), &engine("tts_language"))
    };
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
        assistant: other::offered(seen, st),
        assistant_name: match pipeline.filter(|_| body.other()) {
            Some(p) => s(p, "name").to_string(),
            None if body.other() => st.assistant_name.clone(),
            None => String::new(),
        },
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
            assistant: body.choice.assistant.clone(),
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
    let agent = agent_of(&seen, st, body).filter(|_| !body.other());
    let model = agent.and_then(|_| model::read(api, &st.ai_entry, &st.agent_sub, ask).ok());
    Ok(choices_of(api, &seen, st, body, model.and_then(|m| m.1)))
}

/// The user chose `id` for `kind` ("assistant", "ai", "stt", "tts", "voice") on the screen: `choice` changed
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
        "assistant" => {
            st.assistant_name = if id.is_empty() {
                String::new()
            } else if st.room_locked {
                return Err("only its own room: no other assistant".into());
            } else {
                let seen = read(api)?;
                let p = seen.pipeline(id).ok_or("assistant: not there any more")?;
                s(p, "name").to_string()
            };
            // What waited was for the agent of the one before.
            st.agent_waits.clear();
            choice.assistant = id.to_string();
        }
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
