// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The two integrations that hold the body's address: Wyoming (`host`, `port`: Home Assistant
//! connects to the satellite) and MCP (`url`: it reads the tools). The address changes (another
//! network, a new lease, the device installed again: then the state file is gone too), and Home
//! Assistant goes on looking at the old one. [`wyoming`] and [`mcp`] bring the body's entry,
//! whoever made it, to where the body is now:
//!
//! - an entry that works is left alone; one that does not is first tried again (a reload);
//! - still not reachable and not known to be at this address already: changed in place where
//!   Home Assistant can (`supports_reconfigure`), else made again;
//! - an entry that answers but is not this body (another one with the same name) is left
//!   alone: the body gets its own;
//! - an address that is right and yet not reachable is not touched: the row says so.
//!
//! Home Assistant does not tell an entry's data. What it points at is read, in this order,
//! from why its setup failed, from its reconfigure form, from what the body wrote itself. MCP
//! tells none of the first two: an entry nobody remembers (the body installed again, with
//! another name) is found by asking for a reload and seeing whether this body's tools are read
//! ([`reads_these_tools`]).

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Api, Body, BrainFn, Seen, State, auth, entry_state, find_mcp, find_wyoming, flow, s};

/// How long Home Assistant has to connect to the satellite after its integration (re)started.
const CONNECT_WAIT: Duration = if cfg!(test) {
    Duration::from_millis(10)
} else {
    Duration::from_secs(15)
};

/// How long the brain has to say that its tools were read, after an MCP entry's reload (which
/// ends once they are).
const READ_WAIT: Duration = if cfg!(test) {
    Duration::from_millis(10)
} else {
    Duration::from_secs(3)
};

/// No other MCP entry is tried after this long (a reload takes Home Assistant up to its own
/// timeout where nobody answers).
const SEARCH_TIME: Duration = Duration::from_secs(45);

/// What a run did to an address, or could not do, for its row: (row, "moved", "refused" or
/// "taken", the address).
pub type Note = (String, String, String);

pub(super) fn satellite_address(body: &Body) -> String {
    address(&body.host, &body.wyoming_port.to_string())
}

fn address(host: &str, port: &str) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// Where an entry that could not start looks, as Home Assistant says it (`host` and `port`, or
/// `url`, among the failure's words; not every version tells).
fn failed_at(e: &Value) -> Option<String> {
    of_data(e.get("error_reason_translation_placeholders")?)
}

/// An address among an integration's data: "host:port" or its url.
fn of_data(d: &Value) -> Option<String> {
    let text = |k: &str| match d.get(k) {
        Some(Value::String(v)) if !v.is_empty() => Some(v.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    };
    text("url").or_else(|| Some(address(&text("host")?, &text("port")?)))
}

/// Where an entry points as far as a read-only check can know: `written` = what the body wrote
/// into it, if it did. None: it cannot tell.
pub(super) fn known(e: &Value, written: &str) -> Option<String> {
    failed_at(e).or_else(|| (!written.is_empty()).then(|| written.to_string()))
}

fn reload(api: &mut dyn Api, id: &str) {
    // A refusal shows in the state read next.
    if let Err(e) = api.rest(
        "POST",
        &format!("/api/config/config_entries/entry/{id}/reload"),
        None,
    ) {
        log::info!(event = "ha_setup"; "reload: {e}");
    }
}

fn delete(api: &mut dyn Api, id: &str) -> Result<(), String> {
    api.rest(
        "DELETE",
        &format!("/api/config/config_entries/entry/{id}"),
        None,
    )
    .map(|_| ())
}

fn entries(api: &mut dyn Api) -> Result<Vec<Value>, String> {
    let (_, v) = api.rest("GET", "/api/config/config_entries/entry", None)?;
    Ok(v.as_array().cloned().unwrap_or_default())
}

fn entry(api: &mut dyn Api, id: &str) -> Result<Value, String> {
    Ok(entries(api)?
        .into_iter()
        .find(|e| s(e, "entry_id") == id)
        .unwrap_or(Value::Null))
}

fn close_flow(api: &mut dyn Api, id: &str) {
    let _ = api.rest(
        "DELETE",
        &format!("/api/config/config_entries/flow/{id}"),
        None,
    );
}

/// The reconfigure flow of an entry, opened: its id and where the entry points now. None: this
/// integration has none.
fn open_reconfigure(api: &mut dyn Api, e: &Value) -> Option<(String, Option<String>)> {
    if e.get("supports_reconfigure") != Some(&json!(true)) {
        return None;
    }
    let (_, f) = api
        .rest(
            "POST",
            "/api/config/config_entries/flow",
            Some(
                json!({"handler": s(e, "domain"), "entry_id": s(e, "entry_id"),
                        "show_advanced_options": false}),
            ),
        )
        .ok()?;
    if s(&f, "type") != "form" {
        return None;
    }
    let mut data = serde_json::Map::new();
    for x in f["data_schema"].as_array().into_iter().flatten() {
        if let Some(v) = x
            .pointer("/description/suggested_value")
            .or(x.get("default"))
        {
            data.insert(s(x, "name").into(), v.clone());
        }
    }
    Some((s(&f, "flow_id").into(), of_data(&Value::Object(data))))
}

/// What became of an address.
enum Moved {
    Done,
    /// Home Assistant tried the new address and could not reach the body there.
    Refused,
    /// Not possible this way (another entry has this address, an answer not understood).
    No,
}

/// Sends the body's address into an open reconfigure flow.
fn submit_reconfigure(api: &mut dyn Api, flow_id: &str, data: Value) -> Moved {
    let r = match api.rest(
        "POST",
        &format!("/api/config/config_entries/flow/{flow_id}"),
        Some(data),
    ) {
        Ok((_, r)) => r,
        Err(e) => {
            log::info!(event = "ha_setup"; "reconfigure: {e}");
            return Moved::No;
        }
    };
    match (s(&r, "type"), s(&r, "reason")) {
        ("abort", "reconfigure_successful") => Moved::Done,
        ("abort", _) => Moved::No,
        _ => {
            close_flow(api, flow_id);
            if unreachable(&r["errors"].to_string()) {
                Moved::Refused
            } else {
                Moved::No
            }
        }
    }
}

/// An error of a config flow that means "Home Assistant could not reach that address".
fn unreachable(error: &str) -> bool {
    ["cannot_connect", "timeout_connect"]
        .iter()
        .any(|k| error.contains(k))
}

/// Home Assistant is connected to the satellite through an entry with another name (the body had
/// no room in its name yet): the one whose form has this address.
fn wyoming_here(api: &mut dyn Api, seen: &Seen, body: &Body) -> Option<String> {
    if body.presence.is_away() {
        return None;
    }
    let here = satellite_address(body);
    seen.entries
        .iter()
        .filter(|e| s(e, "domain") == "wyoming")
        .find(|e| {
            open_reconfigure(api, e).is_some_and(|(f, at)| {
                close_flow(api, &f);
                at.as_deref() == Some(here.as_str())
            })
        })
        .map(|e| s(e, "entry_id").to_string())
}

/// The satellite's integration at the body's address; `st` and its notes say what was done.
pub(super) fn wyoming(
    api: &mut dyn Api,
    seen: &Seen,
    st: &mut State,
    body: &Body,
) -> Result<(), String> {
    let here = satellite_address(body);
    let data = json!({"host": body.host, "port": body.wyoming_port});
    let mut had_one = false;
    if let Some(id) = find_wyoming(seen, st, body).or_else(|| wyoming_here(api, seen, body)) {
        if st.wyoming_entry != id {
            st.wyoming_entry = id.clone();
            st.wyoming_ours = false;
            st.wyoming_address.clear();
        }
        let e = seen.entry(&id).cloned().unwrap_or(Value::Null);
        // Switched off by the user (the integration, or the satellite's mute switch): theirs.
        if !s(&e, "disabled_by").is_empty() || seen.is_muted(&id) {
            return Ok(());
        }
        if entry_state(&e) == "loaded" && body.presence.settle() {
            return Ok(());
        }
        reload(api, &id);
        let e = entry(api, &id)?;
        let answers = entry_state(&e) == "loaded";
        if answers && body.presence.wait(CONNECT_WAIT) {
            return Ok(());
        }
        had_one = true;
        if !answers {
            let form = open_reconfigure(api, &e);
            let at = failed_at(&e)
                .or_else(|| form.as_ref().and_then(|(_, at)| at.clone()))
                .or_else(|| known(&e, &st.wyoming_address));
            if at.as_deref() == Some(here.as_str()) {
                if let Some((f, _)) = form {
                    close_flow(api, &f);
                }
                st.note("wyoming", "refused", &here);
                return Ok(());
            }
            log::info!(
                event = "ha_setup";
                "Wyoming: Home Assistant looks for the satellite at {}, it is at {here}",
                at.as_deref().unwrap_or("an address it cannot reach")
            );
            if let Some((f, _)) = form {
                match submit_reconfigure(api, &f, data.clone()) {
                    Moved::Done => {
                        st.wyoming_address = here.clone();
                        st.note("wyoming", "moved", &here);
                        body.presence.wait(CONNECT_WAIT);
                        return Ok(());
                    }
                    Moved::Refused => {
                        st.note("wyoming", "refused", &here);
                        return Ok(());
                    }
                    Moved::No => {}
                }
            }
            // Nothing is lost with it: its entities did not work. Before the new one, so that
            // they keep their names (automations use them).
            delete(api, &id)?;
        } else {
            log::info!(event = "ha_setup"; "Wyoming: \"{}\" is another body's, left alone", body.name);
        }
        st.forget_satellite();
    }
    match flow(api, "wyoming", data) {
        Ok(r) if s(&r, "type") == "create_entry" => {
            st.wyoming_entry = r
                .pointer("/result/entry_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .into();
            st.wyoming_ours = true;
            st.wyoming_address = here.clone();
            if had_one {
                st.note("wyoming", "moved", &here);
            }
            log::info!(event = "ha_setup"; "Wyoming integration created: {here}");
            // It connects a moment later.
            body.presence.wait(CONNECT_WAIT);
        }
        // "already_configured": made by hand, under another title.
        Ok(r) => log::info!(event = "ha_setup"; "Wyoming: {}", s(&r, "reason")),
        Err(e) if unreachable(&e) => {
            log::warn!(event = "ha_setup"; "{e}: {here}");
            st.note("wyoming", "refused", &here);
        }
        Err(e) => return Err(e),
    }
    Ok(())
}

/// The tools' integration at the body's address; Home Assistant reads the tools again. A new
/// entry is a new set of tools: `st.retool` asks for them on the agent.
pub(super) fn mcp(
    api: &mut dyn Api,
    seen: &Seen,
    st: &mut State,
    body: &Body,
    brain: BrainFn,
) -> Result<(), String> {
    let here = body.mcp_url();
    let mut old: Option<(String, bool)> = None;
    if let Some(id) = find_mcp(seen, st, body) {
        let adopted = st.mcp_entry != id;
        if adopted {
            st.mcp_entry = id.clone();
            st.mcp_ours = false;
            st.mcp_address.clear();
        }
        let e = seen.entry(&id).cloned().unwrap_or(Value::Null);
        if !s(&e, "disabled_by").is_empty() {
            return Ok(());
        }
        // Read again now (by itself only every 30 minutes).
        reload(api, &id);
        let e = entry(api, &id)?;
        let answers = entry_state(&e) == "loaded";
        let written_elsewhere = !st.mcp_address.is_empty() && st.mcp_address != here;
        if answers && !adopted && !written_elsewhere {
            return Ok(());
        }
        if !answers {
            let form = open_reconfigure(api, &e);
            let at = form
                .as_ref()
                .and_then(|(_, at)| at.clone())
                .or_else(|| known(&e, &st.mcp_address));
            if at.as_deref() == Some(here.as_str()) {
                if let Some((f, _)) = form {
                    close_flow(api, &f);
                }
                st.note("mcp", "refused", &here);
                return Ok(());
            }
            if let Some((f, _)) = form {
                match submit_reconfigure(api, &f, json!({"url": here})) {
                    Moved::Done => {
                        st.mcp_address = here.clone();
                        st.note("mcp", "moved", &here);
                        return Ok(());
                    }
                    Moved::Refused => {
                        st.note("mcp", "refused", &here);
                        return Ok(());
                    }
                    Moved::No => {}
                }
            }
        }
        // One that answers may be another body's: only the flow below tells.
        old = Some((id, !answers || st.mcp_ours));
    }
    let new = match flow(api, "mcp", json!({"url": here})) {
        Ok(r) if s(&r, "type") == "create_entry" => {
            log::info!(event = "ha_setup"; "MCP integration created: {here}");
            st.mcp_ours = true;
            r.pointer("/result/entry_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        }
        Ok(r) if s(&r, "reason") == "already_configured" => {
            match at_this_address(api, body, st, brain)? {
                Some(id) => id,
                // The body was reached: the network is fine, an entry is in the way.
                None => {
                    log::warn!(event = "ha_setup"; "MCP: an entry has {here} already, not known which");
                    st.note("mcp", "taken", &here);
                    return Ok(());
                }
            }
        }
        Ok(r) => return Err(format!("mcp: {}", s(&r, "reason"))),
        Err(e) if unreachable(&e) => {
            log::warn!(event = "ha_setup"; "{e}: {here}");
            st.note("mcp", "refused", &here);
            return Ok(());
        }
        Err(e) => return Err(e),
    };
    st.mcp_address = here.clone();
    if let Some((id, dead)) = old
        && id != new
    {
        if dead {
            delete(api, &id)?;
            st.note("mcp", "moved", &here);
        }
        st.retool = true;
    }
    st.mcp_entry = new;
    Ok(())
}

/// Home Assistant has an MCP entry with the body's address already: which one. It does not say;
/// among the ones with the body's name, the one in use if it answers, else another that does
/// (an entry waiting to try again is asked to, now that the address answered). None with that
/// name (the body had another one then): the only entry there is, or the one whose form says it.
/// Still none: the one that reads this body's tools when reloaded.
fn at_this_address(
    api: &mut dyn Api,
    body: &Body,
    st: &mut State,
    brain: BrainFn,
) -> Result<Option<String>, String> {
    let all: Vec<Value> = entries(api)?
        .into_iter()
        .filter(|e| s(e, "domain") == "mcp")
        .collect();
    let mut mine: Vec<Value> = all
        .iter()
        .filter(|e| s(e, "title") == body.name)
        .cloned()
        .collect();
    // The entries that may be this one: not known to be elsewhere, not tried by name.
    let mut others: Vec<Value> = Vec::new();
    if mine.is_empty() {
        let here = body.mcp_url();
        let only = all.len() == 1;
        for e in all {
            let at = open_reconfigure(api, &e).and_then(|(f, at)| {
                close_flow(api, &f);
                at
            });
            if only || at.as_deref() == Some(here.as_str()) {
                mine.push(e);
            } else if at.is_none() {
                others.push(e);
            }
        }
    } else {
        others.extend(all.into_iter().filter(|e| s(e, "title") != body.name));
    }
    mine.sort_by_key(|e| s(e, "entry_id") != st.mcp_entry);
    for e in &mine {
        let id = s(e, "entry_id");
        if entry_state(e) != "loaded" {
            reload(api, id);
        }
        if entry_state(&entry(api, id)?) == "loaded" {
            if id != st.mcp_entry {
                st.mcp_ours = false;
            }
            return Ok(Some(id.to_string()));
        }
    }
    let found = search(api, others, body, brain);
    if let Some(id) = &found
        && *id != st.mcp_entry
    {
        st.mcp_ours = false;
    }
    Ok(found)
}

/// Among MCP entries that do not say where they point, the one that points here. Each is only
/// reloaded, one at a time, the likely ones first (an earlier name of the body, without its room;
/// then the ones that work), so that other bodies' are seldom touched; the ones the user switched
/// off never. None: no entry read the tools, or the brain does not answer and it cannot tell.
fn search(
    api: &mut dyn Api,
    mut entries: Vec<Value>,
    body: &Body,
    brain: BrainFn,
) -> Option<String> {
    let until = Instant::now() + SEARCH_TIME;
    entries.retain(|e| s(e, "disabled_by").is_empty());
    entries.sort_by_key(|e| {
        (
            !body.name.starts_with(s(e, "title")),
            entry_state(e) != "loaded",
        )
    });
    for e in &entries {
        if Instant::now() >= until {
            break;
        }
        let id = s(e, "entry_id");
        // Twice: once may be a coincidence (Home Assistant reads the tools by itself every 30
        // minutes, or the reload of the entry before ended late).
        if reads_these_tools(api, id, brain) && reads_these_tools(api, id, brain) {
            log::info!(event = "ha_setup"; "MCP: \"{}\" is this body's, under another name", s(e, "title"));
            return Some(id.to_string());
        }
    }
    None
}

/// Whether an MCP entry points at this body: reloaded, it reads the tools, and the brain says
/// when they were last read. False too when the brain does not answer (nothing is reloaded then).
fn reads_these_tools(api: &mut dyn Api, id: &str, brain: BrainFn) -> bool {
    let Some(before) = brain().map(|b| b.tools_listed_at) else {
        return false;
    };
    // The brain counts in seconds: another reading within this one would not show.
    if before == auth::now_secs() {
        std::thread::sleep(Duration::from_secs(1));
    }
    reload(api, id);
    let until = Instant::now() + READ_WAIT;
    loop {
        if brain().is_some_and(|b| b.tools_listed_at > before) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(READ_WAIT / 10);
    }
}
