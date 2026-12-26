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
//! ([`is_this_body`]).

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Api, Body, BrainFn, Seen, State, auth, entry_state, find_mcp, find_wyoming, flow, s};

/// How long Home Assistant has to connect to the satellite after its integration (re)started.
const CONNECT_WAIT: Duration = if cfg!(test) {
    Duration::from_millis(10)
} else {
    Duration::from_secs(15)
};

/// How long the brain has to say that its tools were read, after an MCP entry's reload (which
/// ends once they are): short, a tool called meanwhile reads them too.
const READ_WAIT: Duration = if cfg!(test) {
    Duration::from_millis(10)
} else {
    Duration::from_secs(1)
};

/// How long nobody may read the tools, after the reloads, for their readings to count.
const QUIET: Duration = if cfg!(test) {
    Duration::from_millis(10)
} else {
    Duration::from_secs(3)
};

/// No other MCP entry is tried after this long (a reload takes Home Assistant up to its own
/// timeout where nobody answers).
const SEARCH_TIME: Duration = Duration::from_secs(45);

/// What a run did to an address, or could not do, for its row: (row, "moved" or "refused", the
/// address).
pub type Note = (String, String, String);

/// The body's MCP address is another entry's, not known whose: only the user can remove it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Taken {
    pub address: String,
    /// The entries it may be.
    pub entries: Vec<String>,
}

impl Taken {
    /// The names of those entries, as Home Assistant shows them. None: no longer so (the body is
    /// elsewhere, one of them was removed).
    pub(super) fn names(&self, seen: &Seen, here: &str) -> Option<String> {
        let names: Option<Vec<&str>> = self
            .entries
            .iter()
            .map(|id| seen.entry(id).map(|e| s(e, "title")))
            .collect();
        (self.address == here)
            .then_some(names?)
            .map(|n| n.join(", "))
    }
}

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

/// False: refused, or not over in time (it shows in the state read next, too).
fn reload(api: &mut dyn Api, id: &str) -> bool {
    api.rest(
        "POST",
        &format!("/api/config/config_entries/entry/{id}/reload"),
        None,
    )
    .inspect_err(|e| log::info!(event = "ha_setup"; "reload: {e}"))
    .is_ok()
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

/// The MCP entry the body had when a run began.
struct Old {
    id: String,
    /// Something answers where it points.
    answers: bool,
    /// The body made it.
    ours: bool,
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
    st.mcp_taken = None;
    let mut old: Option<Old> = None;
    if let Some(id) = find_mcp(seen, st, body) {
        let adopted = st.mcp_entry != id;
        if adopted {
            st.mcp_entry = id.clone();
            st.mcp_ours = false;
            st.mcp_address.clear();
            st.retool = true;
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
        old = Some(Old {
            id,
            answers,
            ours: st.mcp_ours,
        });
    }
    let mut searched = false;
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
            let id = match at_this_address(api, body, &st.mcp_entry)? {
                Here::Known(id) => id,
                Here::Among(others) => match search(api, others, body, brain) {
                    Ok(id) => {
                        searched = true;
                        id
                    }
                    // The body was reached: the network is fine, an entry is in the way.
                    Err(mut entries) => {
                        if entries.is_empty() {
                            entries = ids(seen.entries.iter().filter(|e| s(e, "domain") == "mcp"));
                        }
                        log::warn!(event = "ha_setup"; "MCP: an entry has {here} already, not known which");
                        st.mcp_taken = Some(Taken {
                            address: here,
                            entries,
                        });
                        return Ok(());
                    }
                },
            };
            if id != st.mcp_entry {
                st.mcp_ours = false;
            }
            id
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
    if let Some(old) = old
        && old.id != new
    {
        let remove = if old.answers {
            // Something answers at the body's old address. Another body there has no other entry
            // than this one (Home Assistant takes an address once): left to it.
            old.ours && is_this_body(api, &old.id, brain) == Some(true)
        } else {
            // One the body only took for its name, while its own was another: a namesake's, off.
            old.ours || !searched
        };
        if remove {
            delete(api, &old.id)?;
        } else if old.ours {
            st.mcp_left = old.id;
        }
        if remove || old.ours {
            st.note("mcp", "moved", &here);
        }
    }
    // Also when the one before was removed in Home Assistant: the agent still names it.
    if st.mcp_entry != new {
        st.retool = true;
    }
    st.mcp_entry = new;
    Ok(())
}

/// The MCP entry with the body's address.
enum Here {
    Known(String),
    /// One of these.
    Among(Vec<Value>),
}

/// Home Assistant has an MCP entry with the body's address already: which one. It does not say;
/// among the ones with the body's name, the one in use if it answers, else another that does
/// (an entry waiting to try again is asked to, now that the address answered). None with that
/// name (the body had another one then): the only entry there is, or the one whose form says it.
fn at_this_address(api: &mut dyn Api, body: &Body, in_use: &str) -> Result<Here, String> {
    let all: Vec<Value> = entries(api)?
        .into_iter()
        .filter(|e| s(e, "domain") == "mcp")
        .collect();
    // The entries that may be this one: not known to be elsewhere, not tried by name.
    let (mut mine, mut others): (Vec<Value>, Vec<Value>) = all
        .into_iter()
        .partition(|e| s(e, "title") == body.name && is_on(e));
    if mine.is_empty() {
        let here = body.mcp_url();
        let only = others.len() == 1;
        for e in std::mem::take(&mut others) {
            let at = open_reconfigure(api, &e).and_then(|(f, at)| {
                close_flow(api, &f);
                at
            });
            if is_on(&e) && (only || at.as_deref() == Some(here.as_str())) {
                mine.push(e);
            } else if at.is_none() {
                others.push(e);
            }
        }
    }
    mine.sort_by_key(|e| s(e, "entry_id") != in_use);
    for e in &mine {
        let id = s(e, "entry_id");
        if entry_state(e) != "loaded" {
            reload(api, id);
        }
        if entry_state(&entry(api, id)?) == "loaded" {
            return Ok(Here::Known(id.to_string()));
        }
    }
    Ok(Here::Among(others))
}

/// An entry the user did not switch off.
fn is_on(e: &Value) -> bool {
    s(e, "disabled_by").is_empty()
}

fn ids<'a>(entries: impl IntoIterator<Item = &'a Value>) -> Vec<String> {
    entries
        .into_iter()
        .map(|e| s(e, "entry_id").to_string())
        .collect()
}

/// Among MCP entries that do not say where they point, the one that points here; else the ones it
/// may be (empty: it cannot tell). Each is only reloaded, one at a time, the likely ones first (the
/// body's name or an earlier one, without its room; then the ones that work), so that other bodies'
/// are seldom touched: one that is off loses its tools until it is back. Never the ones the user
/// switched off, nor the ones known to have another program's tools.
fn search(
    api: &mut dyn Api,
    entries: Vec<Value>,
    body: &Body,
    brain: BrainFn,
) -> Result<String, Vec<String>> {
    let until = Instant::now() + SEARCH_TIME;
    let mut may: Vec<(bool, Value)> = Vec::new();
    for e in entries {
        let server = server(api, &e);
        if server.as_ref().is_none_or(|x| x.alfred) {
            let named = server.is_some_and(|x| x.name == body.name)
                || body.name.starts_with(s(&e, "title"));
            may.push((named, e));
        }
    }
    may.sort_by_key(|(named, e)| (!named, entry_state(e) != "loaded"));
    let mut left = ids(may.iter().map(|(_, e)| e));
    for (_, e) in may.iter().filter(|(_, e)| is_on(e)) {
        if Instant::now() >= until {
            break;
        }
        // Reloads are slow where nobody answers: Home Assistant's pings are answered meanwhile,
        // or it closes the WebSocket the rest of the run needs.
        let _ = api.ws(json!({"type": "auth/current_user"}));
        let id = s(e, "entry_id");
        match is_this_body(api, id, brain) {
            Some(true) => {
                log::info!(event = "ha_setup"; "MCP: \"{}\" is this body's, under another name", s(e, "title"));
                return Ok(id.to_string());
            }
            Some(false) => left.retain(|x| x != id),
            None => {}
        }
    }
    Err(left)
}

/// What answers at an MCP entry's address, as Home Assistant last read it.
struct Server {
    name: String,
    /// It has a body's tools.
    alfred: bool,
}

/// From the entry's diagnostics: Home Assistant 2026.11 and later, for an entry that works.
fn server(api: &mut dyn Api, e: &Value) -> Option<Server> {
    if entry_state(e) != "loaded" {
        return None;
    }
    let path = format!("/api/diagnostics/config_entry/{}", s(e, "entry_id"));
    let (_, v) = api.rest("GET", &path, None).ok()?;
    let tools = v.pointer("/data/tools")?.as_array()?;
    Some(Server {
        name: v
            .pointer("/data/server/serverInfo/name")?
            .as_str()?
            .to_string(),
        alfred: tools.iter().any(|t| s(t, "name") == "remember"),
    })
}

/// Whether an MCP entry points at this body: reloaded, it reads the tools. None: it cannot tell
/// (the brain does not answer, or the tools are being read by something else too).
///
/// A reading by itself proves nothing: Home Assistant reads the tools every 30 minutes and with
/// every tool it calls. So: twice, the entry works, its server has the brain's name (where Home
/// Assistant tells), and then nobody reads them for a while.
fn is_this_body(api: &mut dyn Api, id: &str, brain: BrainFn) -> Option<bool> {
    for _ in 0..2 {
        if !reads_these_tools(api, id, brain)? {
            return Some(false);
        }
    }
    let e = entry(api, id).ok()?;
    if entry_state(&e) != "loaded" {
        return Some(false);
    }
    let now = brain()?;
    if !now.name.is_empty() && server(api, &e).is_some_and(|x| x.name != now.name) {
        return Some(false);
    }
    std::thread::sleep(QUIET);
    (brain()?.tools_listed_at == now.tools_listed_at).then_some(true)
}

/// Whether the brain's tools are read when an MCP entry is reloaded. None: the brain does not
/// answer (nothing is reloaded then), or the reload did not end.
fn reads_these_tools(api: &mut dyn Api, id: &str, brain: BrainFn) -> Option<bool> {
    let before = brain()?.tools_listed_at;
    // The brain counts in seconds: another reading within this one would not show.
    if before == auth::now_secs() {
        std::thread::sleep(Duration::from_secs(1));
    }
    let ended = reload(api, id);
    let until = Instant::now() + READ_WAIT;
    loop {
        if brain()?.tools_listed_at > before {
            return Some(true);
        }
        if Instant::now() >= until {
            return ended.then_some(false);
        }
        std::thread::sleep(READ_WAIT / 10);
    }
}
