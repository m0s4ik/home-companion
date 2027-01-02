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
            Row::new("agent", Level::Unknown, "unknown")
                .arg("assistant", st.assistant_name.clone()),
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
        (Some(_), Some(_), None) => Row::new("agent", Level::Warn, "other_no_tools"),
        (None, ..) if seen.registry.is_empty() => Row::new("agent", Level::Unknown, "unknown"),
        // Home Assistant's own, or one with its settings elsewhere: nothing to put right.
        (None, ..) => Row::new("agent", Level::Skipped, "other_cannot"),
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

/// The body's tools (`api`) on an agent of the user's, put there by the body. Empty: asked for, still
/// to be written.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Given {
    pub ai: String,
    pub sub: String,
    pub api: String,
}

/// The agent of the assistant chosen, when it can have tools.
fn chosen(seen: &Seen, st: &State, body: &Body) -> Option<(String, String)> {
    let p = in_use(seen, st, body).filter(|_| body.other())?;
    agent_sub(seen, p)
}

/// "Repair" on the agent's row: it is to have the body's tools ([`settle`] writes them). The body's own
/// agent, under another pipeline, is not the user's: as always.
pub(super) fn ask(seen: &Seen, st: &mut State, body: &Body) {
    let Some((ai, sub)) = chosen(seen, st, body) else {
        return;
    };
    if is_own(st, &ai, &sub) {
        st.retool = true;
    } else if !(st.tools_given.iter()).any(|g| (&g.ai, &g.sub) == (&ai, &sub)) {
        let api = String::new();
        st.tools_given.push(Given { ai, sub, api });
    }
}

fn is_own(st: &State, ai: &str, sub: &str) -> bool {
    (st.ai_entry.as_str(), st.agent_sub.as_str()) == (ai, sub)
}

/// The agents the body gave its tools to, as they are to be: the one of the assistant chosen has them
/// from the MCP entry there is now, the others not any more (Home Assistant fails every
/// conversation of an agent that names tools it does not have). Only what the body added is taken
/// off. Some: what is left waits for this server. Err: with `again` ("Repair" on the row), why the
/// chosen one could not be given them; the rest is in the log, and is tried again.
pub(super) fn settle(
    api: &mut dyn Api,
    seen: &Seen,
    st: &mut State,
    body: &Body,
    again: bool,
    save: &dyn Fn(&State),
) -> Result<Option<String>, String> {
    // Not read: which one is chosen is not known.
    if body.other() && (seen.registry.is_empty() || seen.pipelines.is_empty()) {
        return Ok(None);
    }
    let mut waits = None;
    let mut failed = None;
    let chosen = chosen(seen, st, body);
    let ours = find_mcp(seen, st, body).map(|m| mcp_api(&m));
    if let Some((ai, sub)) = chosen.as_ref().filter(|(a, b)| is_own(st, a, b))
        && let (true, Some(mcp)) = (st.retool, find_mcp(seen, st, body))
    {
        match agent::add_tools(api, ai, sub, &mcp, &agent::mcp_apis(seen, st))? {
            Step::Waits(server) => waits = Some(server),
            _ => {
                st.retool = false;
                st.mcp_left.clear();
                save(st);
                readable(api, ai, sub);
            }
        }
    }
    for g in st.tools_given.clone() {
        let here = (g.ai.clone(), g.sub.clone());
        let stays = chosen.as_ref() == Some(&here);
        let add = match &ours {
            _ if !stays => "",
            Some(m) if again || *m != g.api => m,
            // As it is, or no tools to give now.
            _ => continue,
        };
        let r = if is_own(st, &g.ai, &g.sub) || (!stays && g.api.is_empty()) || gone(api, &g) {
            // Its own by now, never written, or deleted in Home Assistant.
            forget(st, &here);
            save(st);
            continue;
        } else {
            let take = if g.api == add { "" } else { &g.api };
            // Kept before: if Home Assistant's answer is lost, what was added is still known.
            agent::swap_tools(api, (&g.ai, &g.sub), take, add, &mut || {
                if stays && let Some(x) = st.tools_given.iter_mut().find(|x| **x == g) {
                    x.api = add.into();
                    save(st);
                }
            })
        };
        match r {
            Ok(Step::Waits(server)) => waits = Some(server),
            Ok(step) => {
                // There already, and not by the body: the user's.
                if !stays || (step == Step::Nothing && g.api != add) {
                    forget(st, &here);
                    save(st);
                }
                if step == Step::Done {
                    let what = if stays { "given to" } else { "taken off" };
                    log::info!(event = "ha_setup"; "the body's tools {what} an assistant of the user's");
                    readable(api, &g.ai, &g.sub);
                }
            }
            Err(e) => {
                log::warn!(event = "ha_setup"; "the body's tools on an assistant of the user's: {e}");
                // The entry was made again: the old tools' name is still the one to take off.
                if stays
                    && !g.api.is_empty()
                    && let Some(x) = st
                        .tools_given
                        .iter_mut()
                        .find(|x| (&x.ai, &x.sub) == (&g.ai, &g.sub))
                {
                    x.api = g.api.clone();
                    save(st);
                }
                if stays && again {
                    failed = Some(e);
                } else {
                    let ai = seen.entry(&g.ai).map(|e| s(e, "title").to_string());
                    waits = waits.or(ai);
                }
            }
        }
    }
    failed.map_or(Ok(waits), Err)
}

fn forget(st: &mut State, (ai, sub): &(String, String)) {
    st.tools_given.retain(|g| (&g.ai, &g.sub) != (ai, sub));
}

/// Its AI loads again after a write: until then it tells nothing, and takes nothing.
fn readable(api: &mut dyn Api, ai: &str, sub: &str) {
    let _ = repair::wait_for(api, 20, |api| {
        sub_settings(api, ai, "conversation", sub)
            .ok()
            .filter(|v| v.as_object().is_some_and(|o| !o.is_empty()))
    });
}

/// The agent, or its AI, was deleted in Home Assistant.
fn gone(api: &mut dyn Api, g: &Given) -> bool {
    let Ok((200, Value::Array(all))) = api.rest("GET", "/api/config/config_entries/entry", None)
    else {
        return false;
    };
    !all.iter().any(|e| s(e, "entry_id") == g.ai)
        || agent::subentries(api, &g.ai).is_ok_and(|a| !a.contains(&g.sub))
}

/// "Unlink": the body's tools off every agent of the user's that it gave them to. What could not be
/// done: the MCP entry has to stay, or those assistants would fail on every device of the house.
pub(super) fn take_all_back(api: &mut dyn Api, st: &State) -> Vec<String> {
    let mut left = Vec::new();
    for g in &st.tools_given {
        if g.api.is_empty() || is_own(st, &g.ai, &g.sub) || gone(api, g) {
            continue;
        }
        match agent::swap_tools(api, (&g.ai, &g.sub), &g.api, "", &mut || {}) {
            Ok(Step::Waits(server)) => left.push(format!("{server} is not loaded")),
            Ok(_) => readable(api, &g.ai, &g.sub),
            Err(e) => left.push(e),
        }
    }
    left
}
