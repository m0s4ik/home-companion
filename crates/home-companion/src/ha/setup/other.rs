// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! An assistant of the user's answers on the device instead of the body's own ([`Choice::assistant`]):
//! what may be chosen, its rows, and the body's tools given to its agent. Nothing else of it is the
//! body's to change, and the body's own agent and pipeline stay as they are, for when the user
//! comes back to them.

use super::agent::Step;
use super::check::{find_mcp, has_api, mcp_api, sub_settings};
use super::*;

/// The pipeline the device uses: the one chosen on the screen, else the body's.
pub(super) fn in_use<'a>(seen: &'a Seen, st: &State, body: &Body) -> Option<&'a Value> {
    seen.pipeline(if body.other() {
        &body.choice.assistant
    } else {
        &st.pipeline
    })
}

/// The body's own (no id, no name: the screen has the words), then the other pipelines. The
/// satellite's select knows them by name: one that two of them have cannot be told apart.
pub(super) fn offered(seen: &Seen, st: &State) -> Vec<Pick> {
    let once = |name: &str| (seen.pipelines.iter().filter(|p| s(p, "name") == name)).count() == 1;
    let mut others: Vec<Pick> = seen
        .pipelines
        .iter()
        .filter(|p| s(p, "id") != st.pipeline)
        .filter(|p| !s(p, "name").is_empty() && once(s(p, "name")))
        .map(|p| Pick {
            id: s(p, "id").to_string(),
            name: s(p, "name").to_string(),
        })
        .collect();
    others.sort_by_key(|p| p.name.to_lowercase());
    others.insert(0, Pick::default());
    others
}

/// "Only its own room" needs the body's assistant: the user's choice is forgotten (true: the
/// caller saves `choice` and `st`), and the repair that follows puts the satellite back.
pub(super) fn back_to_own(st: &mut State, choice: &mut Choice, scope: &Scope) -> bool {
    if choice.assistant.is_empty() || !(*scope == Scope::Seal || st.room_locked) {
        return false;
    }
    choice.assistant.clear();
    st.assistant_name.clear();
    st.agent_waits.clear();
    true
}

/// The assistant's agent when it lives under an AI integration, as the body's does: the AI's entry
/// and the agent's subentry. Any other agent keeps its settings elsewhere.
pub(super) fn agent_sub(seen: &Seen, pipeline: &Value) -> Option<(String, String)> {
    let engine = s(pipeline, "conversation_engine");
    let e = (seen.registry.iter()).find(|e| s(e, "entity_id") == engine)?;
    let (ai, sub) = (s(e, "config_entry_id"), s(e, "config_subentry_id"));
    (!sub.is_empty() && seen.ais().iter().any(|a| s(a, "entry_id") == ai))
        .then(|| (ai.to_string(), sub.to_string()))
}

/// The AI its agent lives under (None: the body's own assistant, or another kind of agent).
pub(super) fn ai<'a>(seen: &'a Seen, st: &State, body: &Body) -> Option<&'a Value> {
    let p = in_use(seen, st, body).filter(|_| body.other())?;
    seen.entry(&agent_sub(seen, p)?.0)
}

/// The rows of its agent and of its pipeline. `settings`: the agent's, once read.
pub(super) fn rows(
    api: &mut dyn Api,
    seen: &Seen,
    st: &State,
    body: &Body,
    settings: &mut Option<Value>,
) -> [Row; 2] {
    let Some(p) = in_use(seen, st, body) else {
        // Deleted: the satellite's row says it.
        return [
            Row::new("agent", Level::Unknown, "unknown"),
            Row::new("pipeline", Level::Unknown, "unknown"),
        ];
    };
    let name = s(p, "name");
    let sub = agent_sub(seen, p);
    if let (Some((ai, sub)), None) = (&sub, &settings) {
        *settings = sub_settings(api, ai, "conversation", sub).ok();
    }
    let tools = find_mcp(seen, st, body).map(|m| mcp_api(&m));
    let agent = match (&sub, settings, &tools) {
        (Some(_), Some(v), Some(tools)) if has_api(v, tools) => {
            Row::new("agent", Level::Ok, "other_ok")
        }
        // Its AI is loading again: nothing known.
        (Some(_), None, _) => Row::new("agent", Level::Unknown, "unknown"),
        (Some(_), Some(_), Some(_)) => {
            Row::new("agent", Level::Warn, "other_no_tools").repairable()
        }
        _ => Row::new("agent", Level::Warn, "other_no_tools"),
    };
    let engine = s(p, "conversation_engine");
    let (stt, tts) = (s(p, "stt_engine"), s(p, "tts_engine"));
    let pipeline = if engine != DEFAULT_AGENT && seen.state(engine).is_none() {
        Row::new("pipeline", Level::Bad, "other_no_agent")
    } else if stt.is_empty() || tts.is_empty() {
        Row::new("pipeline", Level::Warn, "no_voice")
    } else {
        Row::new("pipeline", Level::Ok, "other_ok")
            .arg("stt", seen.friendly(stt))
            .arg("tts", seen.friendly(tts))
    };
    [
        agent.arg("assistant", name),
        pipeline.arg("assistant", name),
    ]
}

/// The satellite's row, told of the assistant chosen and not of the character.
pub(super) fn satellite_row(row: Row, seen: &Seen, st: &State, body: &Body) -> Row {
    let Some(p) = in_use(seen, st, body) else {
        return Row::new("satellite", Level::Bad, "other_gone")
            .arg("assistant", st.assistant_name.clone());
    };
    let key = match row.key.as_str() {
        "ha_satellite_ok" => "ha_satellite_other_ok",
        "ha_satellite_changed" => "ha_satellite_other_changed",
        "ha_satellite_changed_preferred" => "ha_satellite_other_changed_preferred",
        _ => return row,
    };
    Row {
        key: key.into(),
        ..row
    }
    .arg("assistant", s(p, "name"))
}

/// The body's tools beside the ones its agent has: only when the user asks ("Repair" on the row).
pub(super) fn give_tools(
    api: &mut dyn Api,
    seen: &Seen,
    st: &mut State,
    body: &Body,
) -> Result<(), String> {
    let Some((ai, sub)) = in_use(seen, st, body).and_then(|p| agent_sub(seen, p)) else {
        st.agent_waits.clear();
        return Ok(());
    };
    let Some(mcp) = find_mcp(seen, st, body) else {
        return Ok(());
    };
    match agent::add_tools(api, &ai, &sub, &mcp, &agent::mcp_apis(seen, st))? {
        Step::Waits(server) => st.wait_for(server),
        Step::Done | Step::Nothing => {
            st.agent_waits.clear();
            log::info!(event = "ha_setup"; "the body's tools given to the assistant chosen");
            // Its AI loads again after a write: until then it tells nothing.
            let _ = repair::wait_for(api, 20, |api| {
                sub_settings(api, &ai, "conversation", &sub)
                    .ok()
                    .filter(|v| has_api(v, &mcp_api(&mcp)))
            });
        }
    }
    Ok(())
}
