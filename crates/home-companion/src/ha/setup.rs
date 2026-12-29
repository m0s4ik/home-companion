// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Home Assistant set up for the body, after the QR link, with only what a normal installation has and the link's token:
//!
//! | row | what | made by the body |
//! |---|---|---|
//! | `link` | the QR link's token works (an administrator's: config flows need one) | no: the QR page |
//! | `wyoming` | the Wyoming integration for the satellite (`host`, `port`) | yes |
//! | `mcp` | the MCP integration on home-companion-brain's tools (`http://<body>:<port>/mcp`) | yes; reloaded by "Check and repair" |
//! | `ai` | an AI integration with conversation agents (Gemini, OpenAI, Anthropic, Ollama…) | no: the user adds it; "skipped" without |
//! | `agent` | the agent "<name>" under it, the MCP tools attached, web search on where the AI has it | yes |
//! | `pipeline` | the pipeline "<name>": speech-to-text and voice copied from the preferred one, the agent, local intents off | yes |
//! | `satellite` | the satellite on that pipeline | yes (first time; afterwards only with "Repair") |
//! | `vad` | end of speech "relaxed" | yes (idem) |
//! | `ai_task` | an AI task entity for the memory jobs | no: the user's; "skipped" without |
//!
//! The user may choose, on the screen, the AI the agent lives under, the speech-to-text and the
//! voice of the pipeline "<name>" ([`Choice`], in the body's settings): whatever Home Assistant
//! has, listed as it lists them ([`Choices`]). Nothing chosen = the AI the agent already lives
//! under (else the first) and the preferred pipeline's speech-to-text and voice. Choosing another
//! AI moves the agent: a new one under it, the pipeline on it, the old one removed (only when the
//! body made it); an AI with speech-to-text or voice entities of its own preselects them. The
//! voice engine's voices (`tts/engine/voices`) may be chosen too; until one is, a voice engine the
//! body puts in speaks with the character's preferred voice when it has one. The model of the
//! agent is chosen too, from its own form ([`model`]).
//!
//! The Wyoming and the MCP integration hold the body's address: when they point at another one
//! (the device installed again, a new lease), the run brings them here, whoever made them
//! ([`address`]). A satellite whose integration is "loaded" but that Home Assistant is not connected to
//! is red ([`Presence`]).
//!
//! Otherwise what exists is never changed by itself: what the body made is in `<state_dir>/ha-setup.json`
//! (with the satellite's options as they were) and [`unlink`] removes exactly that. A row that
//! differs because of the user's choice in Home Assistant (another pipeline on the satellite, the
//! agent's tools changed) is yellow, and only its own "Repair" puts it back. Not so with "only its
//! own room" on: there every repair leaves the agent the body's tools alone, and the pipeline and
//! the satellite on it ([`seal`]).
//!
//! Everything goes through [`Api`] (Home Assistant's WebSocket and REST APIs): [`HaApi`] on the
//! device, a fake in the tests.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

mod address;
pub mod model;
pub mod seal;

use super::auth::{self, Auth};
use super::presence::Presence;
use super::ws::{Message, WebSocket};
use super::{Endpoint, endpoint};
use seal::{Seal, SealTo, Unsaved, only_api, sealed};

/// What the body made, in `<state_dir>/ha-setup.json`.
pub const STATE_FILE: &str = "ha-setup.json";

/// Home Assistant's own agent: the pipeline's agent while there is no AI integration.
pub const DEFAULT_AGENT: &str = "conversation.home_assistant";

/// The rows, in screen order.
pub const ROWS: [&str; 9] = [
    "link",
    "wyoming",
    "mcp",
    "ai",
    "agent",
    "pipeline",
    "satellite",
    "vad",
    "ai_task",
];

/// A row's colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Green.
    Ok,
    /// Yellow: works, but not as set up (the user's choice, or something only the user can add).
    Warn,
    /// Red: missing or broken.
    Bad,
    /// Grey: not needed or not possible now (no AI in Home Assistant).
    Skipped,
    /// Not checked yet.
    Unknown,
}

/// One row of Settings → Home Assistant: the locale key of its detail ("ha_<row>_<what>") and
/// the words to put in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub id: String,
    pub level: Level,
    pub key: String,
    pub args: Vec<(String, String)>,
    /// "Repair" on the row: it puts back a choice the user changed in Home Assistant.
    pub repair: bool,
}

impl Row {
    fn new(id: &str, level: Level, what: &str) -> Row {
        Row {
            id: id.into(),
            level,
            key: format!("ha_{id}_{what}"),
            args: Vec::new(),
            repair: false,
        }
    }

    fn arg(mut self, k: &str, v: impl Into<String>) -> Row {
        self.args.push((k.into(), v.into()));
        self
    }

    fn repairable(mut self) -> Row {
        self.repair = true;
        self
    }

    /// The detail in the screen's language: `text(key)` with `{arg}`s filled in.
    pub fn detail(&self, text: impl Fn(&str) -> String) -> String {
        let mut s = text(&self.key);
        for (k, v) in &self.args {
            s = s.replace(&format!("{{{k}}}"), v);
        }
        s
    }
}

/// What the body made (and what was there before).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// The user said "set up" once: the checks run by themselves from now on.
    pub configured: bool,
    pub wyoming_entry: String,
    pub wyoming_ours: bool,
    /// The satellite's `assist_satellite` entity (handed to the brain for its announcements).
    pub satellite: String,
    pub mcp_entry: String,
    pub mcp_ours: bool,
    /// The AI integration the agent lives under, and the agent (a subentry of it).
    pub ai_entry: String,
    pub agent_sub: String,
    pub agent_ours: bool,
    pub pipeline: String,
    pub pipeline_ours: bool,
    /// The satellite's selects and their options before the body set them.
    pub satellite_select: String,
    pub satellite_before: String,
    pub vad_select: String,
    pub vad_before: String,
    /// The brain's tools as Home Assistant last read them (a hash, from the brain): another
    /// value at start = the tools changed, the MCP integration is reloaded.
    pub tools_hash: String,
    /// The last check by itself (seconds since the epoch).
    pub checked_at: u64,
    /// Home Assistant's own addresses (its network adapters): they may connect to the satellite
    /// and to the brain's tools without `satellite.allowed`.
    pub ha_addresses: Vec<String>,
    /// The agent's instructions as the body last wrote them: while Home Assistant still has these
    /// (the user did not edit them), a newer version of the body's instructions replaces them.
    pub prompt_written: String,
    /// Agents the body made under an AI it moved away from, still to remove (entry, subentry).
    pub retired_agents: Vec<(String, String)>,
    /// The pipeline follows the agent at the next run (an AI chosen on the screen).
    pub pipeline_move: bool,
    /// The speech-to-text and the voice chosen on the screen as last put into the pipeline:
    /// another choice is put in once; a later change made in Home Assistant stays.
    pub applied_stt: String,
    pub applied_tts: String,
    /// The voice (timbre) chosen on the screen as last put into the pipeline, likewise.
    pub applied_voice: String,
    /// Web search was switched on (or tried) on the agent the body made: once, so the user
    /// may switch it off again in Home Assistant.
    pub web_search_done: bool,
    /// The room chosen on the screen as last given to the satellite's device: once, a later change
    /// made in Home Assistant stays.
    pub applied_room: String,
    /// The AI task entity the body made Home Assistant's preferred one (none was): it follows
    /// the chosen AI while it is still the preferred one, and goes with "Unlink".
    pub ai_task_set: String,
    /// What the body last wrote into the pipeline's OpenAI voice instructions and transcription
    /// prompt ([`speech_hints`]): while they are still there, a newer text may replace them.
    pub tts_hint_written: String,
    pub stt_hint_written: String,
    /// The body's address as it wrote it into the Wyoming ("host:port") and MCP (url)
    /// integrations; empty = made by someone else, or before 0.6: not known.
    pub wyoming_address: String,
    pub mcp_address: String,
    /// The MCP integration is another one than the agent knows: its tools are still to be
    /// attached to it.
    pub retool: bool,
    /// The MCP entry the body had, now another body's: taken off the agent with `retool`.
    pub mcp_left: String,
    /// The MCP server that has to be loaded in Home Assistant before the agent can be written
    /// without losing its tools ([`agent_to_date`]); empty = nothing waits.
    pub agent_waits: String,
    /// Why there is no MCP entry: one the user has to remove first.
    pub mcp_taken: Option<address::Taken>,
    /// Whether the voice reaches the house only through the brain, as the last check found it
    /// ([`seal`]).
    pub seal: Seal,
    /// What this run did to an address, for its row ([`address`]).
    #[serde(skip)]
    pub notes: Vec<address::Note>,
    /// "Only its own room" was on when the state was read ([`crate::room_lock::is_on`]).
    #[serde(skip)]
    pub room_locked: bool,
}

/// What the user chose on the screen (`[assistant]` in the body's settings): an AI integration's
/// entry, an `stt.*` and a `tts.*` entity, one of that voice's timbres (a `voice_id` of the
/// engine); empty = not chosen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    pub ai: String,
    pub stt: String,
    pub tts: String,
    pub voice: String,
    /// The area the device is in; chosen, it is kept apart ([`crate::settings::Room`]).
    pub room: String,
}

/// One thing Home Assistant has, to choose on the screen: its id and its name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pick {
    pub id: String,
    pub name: String,
}

/// What may be chosen, and what is in use now (the AI the agent lives under, the pipeline's
/// engines; empty = none).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choices {
    pub ai: Vec<Pick>,
    pub stt: Vec<Pick>,
    pub tts: Vec<Pick>,
    /// The timbres of the pipeline's voice engine in the pipeline's language.
    pub voice: Vec<Pick>,
    /// The areas of Home Assistant.
    pub room: Vec<Pick>,
    /// The model of the body's agent (None: no agent, or its form tells nothing of one).
    pub model: Option<Box<model::Model>>,
    /// In use: `voice` empty = the engine's default timbre.
    pub current: Choice,
    /// The pipeline's voice as the reflexes ask for it (None: no pipeline or no voice engine).
    pub speech: Option<Box<super::tts::TtsTarget>>,
}

impl Choices {
    /// The options of one kind ("room", "ai", "model", "stt", "tts", "voice").
    pub fn of(&self, kind: &str) -> &[Pick] {
        match kind {
            "room" => &self.room,
            "ai" => &self.ai,
            "model" => self.model.as_ref().map_or(&[], |m| &m.offered),
            "stt" => &self.stt,
            "voice" => &self.voice,
            _ => &self.tts,
        }
    }

    /// The id in use of one kind.
    pub fn current_of(&self, kind: &str) -> &str {
        match kind {
            "room" => &self.current.room,
            "ai" => &self.current.ai,
            "model" => self.model.as_ref().map_or("", |m| &m.now),
            "stt" => &self.current.stt,
            "voice" => &self.current.voice,
            _ => &self.current.tts,
        }
    }

    /// The name of what is in use of one kind ("" = none).
    pub fn current_name(&self, kind: &str) -> String {
        let id = self.current_of(kind);
        self.of(kind)
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| id.to_string())
    }
}

/// The kinds of choice, in screen order.
pub const CHOICES: [&str; 6] = ["room", "ai", "model", "stt", "tts", "voice"];

/// Home Assistant's own addresses, from its network adapters (`network`, admin only): the
/// enabled ones (all of them when none is), never loopback. Empty when it cannot tell.
pub fn ha_addresses(api: &mut dyn Api) -> Vec<String> {
    let Ok(r) = api.ws(json!({"type": "network"})) else {
        return Vec::new();
    };
    let adapters = r["adapters"].as_array().cloned().unwrap_or_default();
    let any_enabled = adapters.iter().any(|a| a["enabled"] == true);
    let mut out = Vec::new();
    for a in adapters
        .iter()
        .filter(|a| !any_enabled || a["enabled"] == true)
    {
        for fam in ["ipv4", "ipv6"] {
            for ip in a[fam].as_array().into_iter().flatten() {
                if let Some(ip) = ip["address"]
                    .as_str()
                    .and_then(|s| s.parse::<std::net::IpAddr>().ok())
                    && !ip.is_loopback()
                    && !out.contains(&ip.to_string())
                {
                    out.push(ip.to_string());
                }
            }
        }
    }
    out
}

/// Learns Home Assistant's addresses (each run): kept in the state file and put in the shared
/// list the satellite's server reads. True when they changed.
fn learn_addresses(api: &mut dyn Api, st: &mut State, learned: &Option<Learned>) -> bool {
    let now = ha_addresses(api);
    if now.is_empty() || now == st.ha_addresses {
        return false;
    }
    log::info!(event = "ha_setup"; "Home Assistant's addresses: {}", now.join(", "));
    st.ha_addresses = now;
    set_learned(learned, &st.ha_addresses);
    true
}

/// The satellite's list of learned addresses (wyoming::ServerConfig::learned).
pub type Learned = Arc<std::sync::RwLock<Vec<wyoming::Net>>>;

pub fn set_learned(learned: &Option<Learned>, addrs: &[String]) {
    if let Some(l) = learned
        && let Ok(mut v) = l.write()
    {
        *v = addrs
            .iter()
            .filter_map(|a| wyoming::Net::parse(a).ok())
            .collect();
    }
}

impl State {
    fn note(&mut self, row: &str, what: &str, address: &str) {
        self.notes.push((row.into(), what.into(), address.into()));
    }

    /// A check's outcome ([`seal`]).
    fn set_seal(&mut self, seal: Seal) {
        if self.seal == seal {
            return;
        }
        log::info!(event = "ha_seal", sealed = seal.is_sealed(); "the voice goes only through the body's tools: {}", if seal.is_sealed() { "yes".into() } else { format!("no, {:?}", seal.gaps()) });
        self.seal = seal;
    }

    /// Another satellite in Home Assistant: its selects are to be set as the first time.
    fn forget_satellite(&mut self) {
        self.wyoming_entry.clear();
        self.wyoming_ours = false;
        self.wyoming_address.clear();
        for x in [
            &mut self.satellite,
            &mut self.satellite_select,
            &mut self.satellite_before,
            &mut self.vad_select,
            &mut self.vad_before,
            &mut self.applied_room,
        ] {
            x.clear();
        }
    }

    pub fn load(path: &Path) -> State {
        let mut st: State = std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        st.room_locked = path.parent().is_some_and(crate::room_lock::is_on);
        st
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(&tmp, path)
    }
}

/// Home Assistant's APIs, as the setup uses them.
pub trait Api {
    /// One WebSocket command (`type` and its fields; the id is added): its `result`.
    fn ws(&mut self, msg: Value) -> Result<Value, String>;
    /// One REST call: (status, JSON body or null).
    fn rest(
        &mut self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<(u16, Value), String>;
}

/// What the setup needs to know about the body.
#[derive(Debug, Clone)]
pub struct Body {
    /// The satellite's (and the character's) name: the agent and the pipeline are called so.
    pub name: String,
    /// The body's address as Home Assistant reaches it.
    pub host: String,
    pub wyoming_port: u16,
    /// home-companion-brain's MCP server.
    pub mcp_port: u16,
    /// The agent's instructions (the character's persona and how to use the tools).
    pub prompt: String,
    /// What the user chose on the screen.
    pub choice: Choice,
    /// The area chosen on the screen ("" = none).
    pub room: String,
    /// The character's voices (`[voice] prefer` in its character.toml): when the body puts a
    /// voice engine into the pipeline and no timbre was chosen, the first one the engine offers.
    pub voices: Vec<String>,
    /// The character's language ("it"): what the voice and the transcription are told to use.
    pub language: String,
    /// Whether Home Assistant is connected to the satellite.
    pub presence: Presence,
}

impl Body {
    pub fn mcp_url(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        format!("http://{host}:{}/mcp", self.mcp_port)
    }
}

/// What the brain says about the tools (its `status`): when Home Assistant last read them, their
/// hash and the name its MCP server gives. None = the brain does not answer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BrainInfo {
    pub tools_listed_at: u64,
    pub tools_hash: String,
    pub name: String,
}

/// Home Assistant as one check saw it.
#[derive(Debug, Default, Clone)]
struct Seen {
    entries: Vec<Value>,
    registry: Vec<Value>,
    states: Vec<Value>,
    pipelines: Vec<Value>,
    preferred: String,
    is_admin: bool,
}

impl Seen {
    fn entry(&self, id: &str) -> Option<&Value> {
        (!id.is_empty())
            .then(|| self.entries.iter().find(|e| s(e, "entry_id") == id))
            .flatten()
    }

    fn state(&self, entity: &str) -> Option<&Value> {
        self.states.iter().find(|e| s(e, "entity_id") == entity)
    }

    fn options(&self, entity: &str) -> Vec<String> {
        self.state(entity)
            .and_then(|st| st.pointer("/attributes/options"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|o| o.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn current(&self, entity: &str) -> String {
        self.state(entity)
            .map(|st| s(st, "state").to_string())
            .unwrap_or_default()
    }

    /// The satellite of a Wyoming entry is switched off in Home Assistant (its mute switch):
    /// it does not connect to it meanwhile.
    fn is_muted(&self, entry: &str) -> bool {
        self.entity_of(entry, "-mute")
            .is_some_and(|e| self.current(&e) == "on")
    }

    fn pipeline(&self, id: &str) -> Option<&Value> {
        (!id.is_empty())
            .then(|| self.pipelines.iter().find(|p| s(p, "id") == id))
            .flatten()
    }

    /// The entity of an entry's registry with this unique id suffix ("-pipeline").
    fn entity_of(&self, entry: &str, suffix: &str) -> Option<String> {
        self.registry
            .iter()
            .find(|e| s(e, "config_entry_id") == entry && s(e, "unique_id").ends_with(suffix))
            .map(|e| s(e, "entity_id").to_string())
    }

    /// The conversation entity of an agent (a subentry).
    fn agent_entity(&self, sub: &str) -> Option<String> {
        if sub.is_empty() {
            return None;
        }
        self.registry
            .iter()
            .find(|e| {
                s(e, "config_subentry_id") == sub && s(e, "entity_id").starts_with("conversation.")
            })
            .map(|e| s(e, "entity_id").to_string())
    }

    /// The AI integrations: entries that can have conversation agents (not the MCP client).
    fn ais(&self) -> Vec<&Value> {
        self.entries
            .iter()
            .filter(|e| {
                e.pointer("/supported_subentry_types/conversation")
                    .is_some()
                    && s(e, "domain") != "mcp"
                    && s(e, "disabled_by").is_empty()
            })
            .collect()
    }

    /// An entity of an integration's entry in a domain ("stt", "tts", "ai_task").
    fn own(&self, entry: &str, domain: &str) -> Option<String> {
        let prefix = format!("{domain}.");
        self.registry
            .iter()
            .filter(|e| s(e, "config_entry_id") == entry)
            .map(|e| s(e, "entity_id"))
            .find(|id| id.starts_with(&prefix) && self.state(id).is_some())
            .map(String::from)
    }

    /// Every entity of a domain Home Assistant has, by name.
    fn picks(&self, domain: &str) -> Vec<Pick> {
        let prefix = format!("{domain}.");
        let mut v: Vec<Pick> = self
            .states
            .iter()
            .map(|e| s(e, "entity_id"))
            .filter(|id| id.starts_with(&prefix))
            .map(|id| Pick {
                id: id.to_string(),
                name: self.friendly(id),
            })
            .collect();
        v.sort_by_key(|p| p.name.to_lowercase());
        v
    }

    fn friendly(&self, entity: &str) -> String {
        self.state(entity)
            .and_then(|st| st.pointer("/attributes/friendly_name"))
            .and_then(Value::as_str)
            .unwrap_or(entity)
            .to_string()
    }
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn hm(secs: u64) -> String {
    let t = secs as libc::time_t;
    // SAFETY: localtime_r only writes into the struct we pass.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
    }
}

fn read(api: &mut dyn Api) -> Result<Seen, String> {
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
fn entry_state(e: &Value) -> &str {
    s(e, "state")
}

/// The Wyoming entry of this satellite: the one the body made, else one titled with its name
/// that has a satellite.
fn find_wyoming(seen: &Seen, st: &State, body: &Body) -> Option<String> {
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
fn named(seen: &Seen, domain: &str, name: &str) -> Vec<String> {
    let mut v: Vec<&Value> = seen
        .entries
        .iter()
        .filter(|e| s(e, "domain") == domain && s(e, "title") == name)
        .collect();
    v.sort_by_key(|e| entry_state(e) != "loaded");
    v.iter().map(|e| s(e, "entry_id").to_string()).collect()
}

fn find_mcp(seen: &Seen, st: &State, body: &Body) -> Option<String> {
    if seen.entry(&st.mcp_entry).is_some() {
        return Some(st.mcp_entry.clone());
    }
    named(seen, "mcp", &body.name).into_iter().next()
}

/// The AI to use: the one chosen on the screen while it exists, else the one the agent lives
/// under, else the first one.
fn find_ai<'a>(seen: &'a Seen, st: &State, chosen: &str) -> Option<&'a Value> {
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
fn agent_of(seen: &Seen, st: &State, body: &Body) -> Option<String> {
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
fn rooms(api: &mut dyn Api) -> Vec<Pick> {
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
fn follow_room(api: &mut dyn Api, seen: &Seen, st: &mut State, body: &Body) {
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
            .and_then(super::tts::TtsTarget::of_pipeline)
            .map(Box::new),
    }
}

/// What may be chosen on the screen (Home Assistant read once).
pub fn choices(api: &mut dyn Api, st: &State, body: &Body) -> Result<Choices, String> {
    choices_asked(api, st, body, false)
}

/// [`choices`]; `ask`: with the models the agent's form hides ([`model::Model::unread`]).
fn choices_asked(api: &mut dyn Api, st: &State, body: &Body, ask: bool) -> Result<Choices, String> {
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
fn choose_model(api: &mut dyn Api, st: &State, id: &str) -> Result<(), model::Refused> {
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
fn room_wanted(api: &mut dyn Api, st: &State, settings: &crate::settings::Settings) -> bool {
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
        || seen.state(&super::memory::entity_id(name)).is_some()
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
fn new_name(name: &str, before: &str, settings: &crate::settings::Settings) -> String {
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
fn engine_fields(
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
fn voice_to_set(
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
fn pending<'a>(seen: &Seen, chosen: &'a str, applied: &str) -> Option<&'a str> {
    (!chosen.is_empty() && chosen != applied && seen.state(chosen).is_some()).then_some(chosen)
}

/// The agent's current settings, read from its reconfigure form (Home Assistant has no other
/// way to read a subentry's data); the flow is closed again.
fn agent_settings(api: &mut dyn Api, ai: &str, sub: &str) -> Result<Value, String> {
    sub_settings(api, ai, "conversation", sub)
}

/// A subentry's current settings (`kind`: its type, "conversation", "tts", "stt"), read from its
/// reconfigure form; the flow is closed again.
fn sub_settings(api: &mut dyn Api, ai: &str, kind: &str, sub: &str) -> Result<Value, String> {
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
fn mcp_api(entry: &str) -> String {
    format!("mcp-{entry}")
}

fn has_api(settings: &Value, api: &str) -> bool {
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
fn unreachable_rows(error: String) -> Vec<Row> {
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
struct AgentCache {
    settings: Option<Value>,
    model: Option<model::Model>,
}

fn rows_of(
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

/// A step's outcome, for the screen while the setup runs.
pub type Progress<'a> = &'a mut dyn FnMut(&[Row]);

/// What [`repair`] may do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// Everything missing or broken; the user's choices stay (the first setup, "Check and repair").
    Missing,
    /// That row too, even if it is the user's choice ("Repair" on the row).
    Row(String),
    /// Everything "only its own room" needs ([`seal`]), before it is switched on; with it on, every
    /// repair does this too.
    Seal,
}

fn flow(api: &mut dyn Api, handler: &str, data: Value) -> Result<Value, String> {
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

fn select(api: &mut dyn Api, entity: &str, option: &str) -> Result<(), String> {
    api.ws(
        json!({"type": "call_service", "domain": "select", "service": "select_option",
                  "service_data": {"entity_id": entity, "option": option}}),
    )
    .map(|_| ())
}

/// Waits (up to `secs`) for something to appear in Home Assistant after a change.
fn wait_for<T>(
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

fn registry(api: &mut dyn Api) -> Vec<Value> {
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
    let r = address::mcp(api, &seen, st, body, brain);
    save(st);
    r?;
    if let Some(b) = brain() {
        st.tools_hash = b.tools_hash;
        save(st);
    }
    seen = read(api)?;
    progress(&rows_of(api, &seen, st, body, brain, &mut cache));

    // 3. The agent, under the AI (if there is one).
    // Without the tools' integration there is nothing to give it yet: the next run makes it.
    let mut agent: Option<String> = None;
    if let Some(ai) = find_ai(&seen, st, &body.choice.ai)
        .filter(|_| !st.mcp_entry.is_empty())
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
    seen = read(api)?;
    cache = AgentCache::default();
    progress(&rows_of(api, &seen, st, body, brain, &mut cache));

    // 4. The pipeline.
    // Without an AI there is no agent of the body's to bring the pipeline to.
    let seal_pipeline = sealing && agent.is_some();
    let want_agent = agent.unwrap_or_else(|| DEFAULT_AGENT.to_string());
    match seen.pipeline(&st.pipeline).cloned() {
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
    retire_agents(api, &seen, st);
    save(st);
    // The memory jobs' AI task: the chosen AI's, while Home Assistant has none of the user's.
    if !body.choice.ai.is_empty() && !st.ai_entry.is_empty() {
        follow_ai_task(api, &seen, st);
        save(st);
    }
    seen = read(api)?;
    // Another pipeline with the body's pipeline's name (an older setup, a copy): the satellite's
    // select names pipelines, so Home Assistant would take the first of the two. Renamed
    // "<name> (backup)", nothing deleted; a satellite left on it comes back to the body's.
    let renamed = rename_namesakes(api, &seen, st)?;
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
        let pipe_name = seen
            .pipeline(&st.pipeline)
            .map(|p| s(p, "name").to_string())
            .unwrap_or_else(|| body.name.clone());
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
        if let Some(sel) = pipe_sel {
            let first = st.satellite_select.is_empty();
            let on_namesake = renamed.contains(&seen.current(&sel));
            if (first || forced("satellite") || on_namesake || sealing)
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
    match refresh_speech(api, &seen, st, body) {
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

/// The AI task entity of the chosen AI as Home Assistant's preferred one, when there is none
/// or it is the one the body set before; a choice of the user is never changed.
fn follow_ai_task(api: &mut dyn Api, seen: &Seen, st: &mut State) {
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
fn create_agent(api: &mut dyn Api, ai: &str, mcp: &str, body: &Body) -> Result<String, String> {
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

fn drop_flow(api: &mut dyn Api, flow_id: &str) {
    let _ = api.rest(
        "DELETE",
        &format!("/api/config/config_entries/subentries/flow/{flow_id}"),
        None,
    );
}

/// The agent's first form sent with `data`; a further form (the model settings when not
/// recommended) gets its defaults.
fn submit_plain(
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
fn shown(field: &Value) -> Option<&Value> {
    let current = field.pointer("/description/suggested_value");
    current
        .filter(|v| !v.is_null())
        .or_else(|| field.get("default").filter(|v| !v.is_null()))
}

/// A form's data: `ours` first, else what it shows (the current value, its default); web search
/// switches on when `search`.
fn fill(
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

fn has_field(form: &Value, test: impl Fn(&Value) -> bool) -> bool {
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
fn subentries(api: &mut dyn Api, ai: &str) -> Result<Vec<String>, String> {
    Ok(api
        .ws(json!({"type": "config_entries/subentries/list", "entry_id": ai}))?
        .as_array()
        .into_iter()
        .flatten()
        .filter(|x| s(x, "subentry_type") == "conversation")
        .map(|x| s(x, "subentry_id").to_string())
        .collect())
}

/// The body's tools attached to the agent, the rest of its settings kept: "Repair" on its row,
/// or the MCP integration was made again. The tools of MCP integrations that are gone go
/// (`mcps`: the ones there are), or Home Assistant refuses the settings.
fn add_tools(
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

/// The body's tools and no others on the agent, the rest of its settings kept: "only its own room".
/// The others go on purpose: nothing to wait for.
fn set_only_tools(api: &mut dyn Api, ai: &str, sub: &str, mcp: &str) -> Result<(), String> {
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
enum Step {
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
    fn wait_for(&mut self, server: String) {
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
fn agent_to_date(
    api: &mut dyn Api,
    seen: &Seen,
    st: &mut State,
    body: &Body,
    save: &dyn Fn(&State),
) -> Result<(), String> {
    let (ai, sub) = (st.ai_entry.clone(), st.agent_sub.clone());
    if st.retool {
        let mcps: Vec<String> = seen
            .entries
            .iter()
            .filter(|e| s(e, "domain") == "mcp" && s(e, "entry_id") != st.mcp_left)
            .map(|e| mcp_api(s(e, "entry_id")))
            .collect();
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
fn refresh_prompt(api: &mut dyn Api, st: &mut State, body: &Body) -> Result<Step, String> {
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
const OPENAI_STT_DEFAULT: &str =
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
fn refresh_speech(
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
fn put_back(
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

/// "Unlink": the satellite's options back as they were, then what the body made removed (the
/// pipeline, the agent and any left behind by a move, the preferred AI task it set, the MCP and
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
        (st.mcp_ours, &st.mcp_entry, "mcp"),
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
    let path = format!("/api/states/{}", super::memory::entity_id(name));
    match api.rest("DELETE", &path, None) {
        Err(e) if !e.contains("HTTP 404") => note("memory", Err(e)),
        _ => {}
    }
    errors
}

// ---------------------------------------------------------------------------------------------
// Home Assistant for real: one WebSocket connection per run, REST calls beside it.

pub struct HaApi {
    url: String,
    token: String,
    ws: WebSocket<std::net::TcpStream>,
    next_id: u64,
    timeout: Duration,
}

impl HaApi {
    pub fn connect(url: &str, token: &str) -> Result<HaApi, String> {
        let Endpoint { host, port, path } = endpoint(url)?;
        let timeout = Duration::from_secs(30);
        let mut ws = WebSocket::connect(&host, port, &path, Duration::from_secs(10))
            .map_err(|e| format!("{host}:{port}: {e}"))?;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let msg = match ws.read().map_err(|e| e.to_string())? {
                Some(Message::Text(t)) => t,
                Some(Message::Close) => return Err("closed during authentication".into()),
                None if Instant::now() < deadline => continue,
                None => return Err("no answer to the authentication".into()),
            };
            let v: Value = serde_json::from_str(&msg).unwrap_or(Value::Null);
            match s(&v, "type") {
                "auth_required" => ws
                    .send_text(&json!({"type": "auth", "access_token": token}).to_string())
                    .map_err(|e| e.to_string())?,
                "auth_ok" => break,
                "auth_invalid" => return Err(format!("token refused: {}", s(&v, "message"))),
                _ => {}
            }
        }
        Ok(HaApi {
            url: url.to_string(),
            token: token.to_string(),
            ws,
            next_id: 1,
            timeout,
        })
    }
}

impl Drop for HaApi {
    fn drop(&mut self) {
        self.ws.close();
    }
}

impl Api for HaApi {
    fn ws(&mut self, mut msg: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        msg["id"] = json!(id);
        let what = s(&msg, "type").to_string();
        self.ws
            .send_text(&msg.to_string())
            .map_err(|e| e.to_string())?;
        let deadline = Instant::now() + self.timeout;
        loop {
            let t = match self.ws.read().map_err(|e| e.to_string())? {
                Some(Message::Text(t)) => t,
                Some(Message::Close) => return Err("Home Assistant closed the connection".into()),
                None if Instant::now() < deadline => continue,
                None => return Err(format!("{what}: no answer")),
            };
            let v: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
            if v.get("id").and_then(Value::as_u64) != Some(id) || s(&v, "type") != "result" {
                continue;
            }
            if v.get("success") == Some(&json!(true)) {
                return Ok(v.get("result").cloned().unwrap_or(Value::Null));
            }
            let e = v.get("error").cloned().unwrap_or(Value::Null);
            return Err(format!("{what}: {} {}", s(&e, "code"), s(&e, "message")));
        }
    }

    fn rest(
        &mut self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<(u16, Value), String> {
        let bytes = body.map(|b| b.to_string().into_bytes());
        let r = auth::http(
            &self.url,
            method,
            path,
            Some(&self.token),
            bytes.as_deref().map(|b| ("application/json", b)),
            4 << 20,
            self.timeout,
        )
        .map_err(|e| format!("{method} {path}: {e}"))?;
        let v = serde_json::from_str(&r.body).unwrap_or(Value::Null);
        if r.status >= 400 {
            let why = v
                .get("message")
                .and_then(Value::as_str)
                .map(String::from)
                .unwrap_or(r.body.chars().take(200).collect());
            return Err(format!("{method} {path}: HTTP {} {why}", r.status));
        }
        Ok((r.status, v))
    }
}

// ---------------------------------------------------------------------------------------------
// The thread: the UI asks, the rows come back.

/// What the screen asks.
#[derive(Debug, Clone, PartialEq)]
pub enum SetupCmd {
    /// Read-only (the page opened).
    Check,
    /// The first setup ("Set up") or "Check and repair".
    Repair,
    /// "Repair" on a row.
    RepairRow(String),
    /// A choice on the screen: its kind ("ai", "stt", "tts") and what was picked; then a repair.
    /// "room": only the room ([`choose_room`]), no repair; "model": only the agent's model
    /// ([`model`]), then a check.
    Choose(String, String),
    /// The models the agent's form hides, for the choice open on the screen.
    Models,
    /// Remove what the body made, then the link.
    Unlink,
    /// The AI's precise use, when its integration counts it (ha/usage.rs); quiet, no "busy".
    Usage,
    /// The body's own satellite may have another name ([`follow_satellite`]); quiet too.
    Satellite,
    /// Whether the voice is sealed, now ([`Setup::check_seal`]): a check, and its outcome there.
    CheckSeal(SealTo),
    /// A repair up to a sealed voice ([`Setup::repair_seal`]), and the outcome there.
    RepairSeal(SealTo),
}

#[derive(Debug, Clone, PartialEq)]
pub enum SetupEvent {
    /// What the run that starts is for (then `Busy(true)`, and all it has to say up to
    /// `Busy(false)`).
    Started(SetupCmd),
    /// Working (true) or done (false).
    Busy(bool),
    Rows(Vec<Row>),
    /// What may be chosen on the screen, and what is in use.
    Choices(Choices),
    /// A run ended badly: the locale key of the reason, and its error.
    Failed(String),
    /// After a check by itself: something needs the user (a home card).
    Attention(bool),
    /// Nothing was done: the room comes before the first setup.
    AskRoom,
    /// The device has a new name (its room is in it), this one: the body starts again with it.
    Renamed(String),
    /// Done: what the body made is gone, the link too.
    Unlinked,
    /// The AI's precise use (None: its integration does not count it, the body estimates).
    Usage(Option<crate::usage::Precise>),
}

pub struct SetupConfig {
    pub url: String,
    pub auth: Arc<Auth>,
    pub state_file: PathBuf,
    /// The body (its address is looked up when a run starts: it may change with DHCP).
    pub name: String,
    pub wyoming_port: u16,
    pub mcp_port: u16,
    pub prompt: String,
    /// The character's preferred voices ([`Body::voices`]).
    pub voices: Vec<String>,
    /// The character's language ([`Body::language`]).
    pub language: String,
    /// The brain's status (None: it does not answer).
    pub brain: BrainFn,
    /// Home Assistant's addresses as the satellite's server lets them in.
    pub learned: Option<Learned>,
    /// Whether Home Assistant is connected to the satellite (the core tells it).
    pub presence: Presence,
    /// The body's settings: the choices made on the screen ([`Choice`]).
    pub settings: crate::settings::Settings,
}

pub struct Setup {
    pub tx: Sender<SetupCmd>,
    pub rx: Receiver<SetupEvent>,
    _thread: JoinHandle<()>,
}

impl Setup {
    /// Checks now whether the voice reaches the house only through the brain, and what is
    /// missing if not ([`seal`]). Does not wait: the outcome comes on the receiver, in some
    /// seconds; a receiver whose sender is gone = nobody can tell, so not sealed.
    pub fn check_seal(&self) -> Receiver<Seal> {
        self.ask_seal(SetupCmd::CheckSeal)
    }

    /// Repairs until the voice is sealed, whatever the user chose in Home Assistant (the
    /// agent's other tools, another pipeline), and checks: as [`Setup::check_seal`], but it may
    /// take a minute.
    pub fn repair_seal(&self) -> Receiver<Seal> {
        self.ask_seal(SetupCmd::RepairSeal)
    }

    fn ask_seal(&self, cmd: fn(SealTo) -> SetupCmd) -> Receiver<Seal> {
        let (to, outcome) = channel();
        let _ = self.tx.send(cmd(SealTo(to)));
        outcome
    }
}

#[cfg(test)]
impl Setup {
    /// Without the thread: what the screen asks, and a way to answer it.
    pub fn by_hand() -> (Setup, Receiver<SetupCmd>, Sender<SetupEvent>) {
        let (tx, cmds) = channel();
        let (events, rx) = channel();
        let s = Setup {
            tx,
            rx,
            _thread: std::thread::spawn(|| {}),
        };
        (s, cmds, events)
    }
}

/// Starts the thread: it answers the screen, and once a day (and at start, after a minute)
/// checks by itself; at start it also reloads the MCP integration when the tools changed.
pub fn spawn(cfg: SetupConfig, stop: fn() -> bool) -> io::Result<Setup> {
    let (tx, cmd_rx) = channel();
    let (ev_tx, rx) = channel();
    let h = std::thread::Builder::new()
        .name("ha-setup".into())
        .spawn(move || run(cfg, cmd_rx, ev_tx, stop))?;
    Ok(Setup { tx, rx, _thread: h })
}

fn body_of(cfg: &SetupConfig) -> Result<Body, String> {
    let ep = endpoint(&cfg.url)?;
    let host = super::link::local_address(&ep.host, ep.port)
        .map_err(|e| format!("{}: {e}", ep.host))?
        .to_string();
    Ok(Body {
        name: cfg.name.clone(),
        host,
        wyoming_port: cfg.wyoming_port,
        mcp_port: cfg.mcp_port,
        prompt: cfg.prompt.clone(),
        choice: cfg.settings.assistant(),
        room: cfg.settings.room().map(|r| r.id).unwrap_or_default(),
        voices: cfg.voices.clone(),
        language: cfg.language.clone(),
        presence: cfg.presence.clone(),
    })
}

fn connect(cfg: &SetupConfig) -> Result<HaApi, String> {
    let token = cfg.auth.access_token().map_err(|e| e.to_string())?;
    HaApi::connect(&cfg.url, &token)
}

/// The choices to the screen; the pipeline's voice to the reflexes (`tts-target.json` next to
/// the state file), so they need no round trip to Home Assistant to know it.
fn send_choices(cfg: &SetupConfig, ev: &Sender<SetupEvent>, c: Choices) {
    if let Some(dir) = cfg.state_file.parent()
        && let Err(e) = super::tts::TtsTarget::publish(dir, c.speech.as_deref())
    {
        log::warn!(event = "ha_setup"; "{}: {e}", super::tts::TARGET_FILE);
    }
    let _ = ev.send(SetupEvent::Choices(c));
}

/// A check's outcome told to the core, and kept.
fn conclude(cfg: &SetupConfig, st: &mut State, unsaved: &mut Unsaved, seal: Seal) {
    st.set_seal(seal);
    cfg.presence.set_sealed(st.seal.is_sealed());
    unsaved.save(st, &cfg.state_file);
}

/// "Only its own room" is on and the voice is not sealed: the character does not answer, somebody
/// has to repair.
fn voice_off(st: &State) -> bool {
    st.room_locked && !st.seal.is_sealed()
}

fn attention(rows: &[Row]) -> bool {
    rows.iter().any(|r| matches!(r.level, Level::Bad) && r.id != "ai")
        // An AI appeared and the agent is not made yet: "Complete".
        || rows.iter().any(|r| r.id == "agent" && r.key == "ha_agent_missing")
}

/// The checks the thread makes by itself.
struct ByItself {
    started: Instant,
    /// The one at start was due (made only if there was something to check).
    first_done: bool,
    /// The last one of the daily ones: on this process's clock, which no wrong date moves, and
    /// on the system's, which goes on while the device sleeps.
    last: Option<(Instant, u64)>,
    again: seal::Again,
    /// The next try of what waits to be written into the agent.
    agent: seal::Again,
}

impl ByItself {
    /// After the start: Home Assistant may be starting too.
    const FIRST: Duration = Duration::from_secs(60);
    const DAY: u64 = 24 * 3600;

    fn new(started: Instant) -> ByItself {
        ByItself {
            started,
            first_done: false,
            last: None,
            again: Default::default(),
            agent: Default::default(),
        }
    }

    /// The check of the day; `checked_at` = the last one, of an earlier process too.
    fn is_due(&self, checked_at: u64, now: Instant, wall: u64) -> bool {
        match self.last {
            _ if !self.first_done => now.duration_since(self.started) >= Self::FIRST,
            Some((at, then)) => {
                now.duration_since(at).as_secs() >= Self::DAY || wall >= then + Self::DAY
            }
            // Written with the clock ahead: nothing known.
            None => wall < checked_at || wall >= checked_at + Self::DAY,
        }
    }

    /// Nobody asked for anything: a minute after the start, then once a day; with "only its
    /// own room" on also between two ([`seal::Again`]), and with a long-lived token too, since the
    /// voice depends on it. What waits to be written into the agent is tried again meanwhile.
    fn turn(
        &mut self,
        cfg: &SetupConfig,
        st: &mut State,
        unsaved: &mut Unsaved,
        ev: &Sender<SetupEvent>,
        (now, wall): (Instant, u64),
    ) {
        let due = self.is_due(st.checked_at, now, wall);
        let first = !self.first_done;
        self.first_done |= due;
        // Only once configured.
        if due && st.configured && cfg.auth.is_linked() {
            self.last = Some((now, wall));
            background(cfg, st, unsaved, first, ev);
            return;
        }
        if !self.first_done {
            return;
        }
        let away = cfg.presence.is_away();
        let waits = !st.agent_waits.is_empty();
        if self.agent.due(!waits, away, now) && waits && st.configured && cfg.auth.has_token() {
            try_agent_again(cfg, st);
        }
        if !st.room_locked {
            return;
        }
        if !cfg.auth.has_token() {
            // Nothing can be checked any more.
            conclude(cfg, st, unsaved, Seal::default());
        } else if self.again.due(st.seal.is_sealed(), away, now) || due {
            if due {
                self.last = Some((now, wall));
            }
            check_again(cfg, st, unsaved, ev);
        }
    }
}

fn run(cfg: SetupConfig, cmds: Receiver<SetupCmd>, ev: Sender<SetupEvent>, stop: fn() -> bool) {
    let mut by_itself = ByItself::new(Instant::now());
    let mut usage = super::usage::Tracker::default();
    let mut unsaved = Unsaved::default();
    loop {
        if stop() {
            return;
        }
        let cmd = match cmds.recv_timeout(Duration::from_millis(500)) {
            Ok(c) => Some(c),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
            Err(_) => return,
        };
        let mut st = State::load(&cfg.state_file);
        unsaved.put_over(&mut st, &cfg.state_file);
        // At start, and after `home-companion ha-setup` in another process.
        cfg.presence.set_sealed(st.seal.is_sealed());
        let Some(cmd) = cmd else {
            let now = (Instant::now(), auth::now_secs());
            by_itself.turn(&cfg, &mut st, &mut unsaved, &ev, now);
            continue;
        };
        if cmd == SetupCmd::Usage {
            usage_run(&cfg, &st, &mut usage, &ev);
            continue;
        }
        if cmd == SetupCmd::Satellite {
            if st.configured && cfg.auth.is_linked() {
                match connect(&cfg).and_then(|mut api| follow_satellite(&mut api, &mut st)) {
                    Ok(true) => {
                        if let Err(e) = st.save(&cfg.state_file) {
                            log::warn!(event = "ha_setup"; "{}: {e}", cfg.state_file.display());
                        }
                    }
                    Ok(false) => {}
                    Err(e) => log::info!(event = "ha_setup"; "the satellite's name: {e}"),
                }
            }
            continue;
        }
        let _ = ev.send(SetupEvent::Started(cmd.clone()));
        if ev.send(SetupEvent::Busy(true)).is_err() {
            return;
        }
        let brain = cfg.brain;
        let t0 = Instant::now();
        let mut restarting = false;
        // False: it stopped before looking at anything.
        let mut looked = true;
        let result = (|| -> Result<(), String> {
            let mut body = body_of(&cfg)?;
            // Chosen after an earlier setup, since unlinked: not in the name, asked again.
            if !st.configured && cfg.settings.room().is_some_and(|r| r.called.is_empty()) {
                body.room.clear();
            }
            let mut api = match connect(&cfg) {
                Ok(api) => api,
                // Said on the page, in its first row; nothing else is known.
                Err(e) if cmd != SetupCmd::Unlink && e != "not_admin" => {
                    log::warn!(event = "ha_setup"; "{cmd:?}: {e}");
                    conclude(&cfg, &mut st, &mut unsaved, Seal::default());
                    if matches!(&cmd, SetupCmd::Choose(kind, _) if kind == "model") {
                        let _ = ev.send(SetupEvent::Failed(format!("ha_failed_model\u{1f}{e}")));
                    }
                    let _ = ev.send(SetupEvent::Rows(unreachable_rows(e)));
                    return Ok(());
                }
                Err(e) => return Err(e),
            };
            if cmd != SetupCmd::Unlink && learn_addresses(&mut api, &mut st, &cfg.learned) {
                let _ = st.save(&cfg.state_file);
            }
            match &cmd {
                SetupCmd::Choose(kind, id) if kind == "model" => {
                    if let Err(e) = choose_model(&mut api, &st, id) {
                        log::warn!(event = "ha_setup"; "model {id}: {} {}", e.key, e.why);
                        let _ = ev.send(SetupEvent::Failed(format!("{}\u{1f}{}", e.key, e.why)));
                    }
                    check_and_tell(&cfg, &mut api, &mut st, &mut unsaved, &body, &ev);
                }
                SetupCmd::Choose(kind, id) if kind == "room" => {
                    let before = cfg.settings.room().unwrap_or_default().called;
                    let renamed = choose_room(&mut api, &mut st, &mut body, &cfg.settings, id)?;
                    let _ = st.save(&cfg.state_file);
                    restarting = renamed;
                    let _ = ev.send(if renamed {
                        SetupEvent::Renamed(new_name(&body.name, &before, &cfg.settings))
                    } else {
                        SetupEvent::Choices(choices(&mut api, &st, &body)?)
                    });
                }
                SetupCmd::Models => match choices_asked(&mut api, &st, &body, true) {
                    Ok(c) => send_choices(&cfg, &ev, c),
                    Err(e) => log::warn!(event = "ha_setup"; "models: {e}"),
                },
                SetupCmd::Check | SetupCmd::CheckSeal(_) => {
                    let (rows, choices, seal) = check_all(&mut api, &st, &body, brain);
                    conclude(&cfg, &mut st, &mut unsaved, seal);
                    let _ = ev.send(SetupEvent::Attention(
                        st.configured && (attention(&rows) || voice_off(&st)),
                    ));
                    let _ = ev.send(SetupEvent::Rows(rows));
                    if let Some(c) = choices {
                        send_choices(&cfg, &ev, c);
                    }
                }
                SetupCmd::Repair
                | SetupCmd::RepairRow(_)
                | SetupCmd::RepairSeal(_)
                | SetupCmd::Choose(..) => {
                    if let SetupCmd::Choose(kind, id) = &cmd {
                        choose(&mut api, &mut st, &mut body.choice, kind, id)?;
                        cfg.settings.save_assistant(&body.choice);
                        let _ = st.save(&cfg.state_file);
                        log::info!(event = "ha_setup"; "chosen on the screen: {kind} {id}");
                    }
                    if room_wanted(&mut api, &st, &cfg.settings) {
                        let c = choices(&mut api, &st, &body)?;
                        send_choices(&cfg, &ev, c);
                        let _ = ev.send(SetupEvent::AskRoom);
                        looked = false;
                        return Ok(());
                    }
                    let scope = match &cmd {
                        SetupCmd::RepairRow(id) => Scope::Row(id.clone()),
                        SetupCmd::RepairSeal(_) => Scope::Seal,
                        _ => Scope::Missing,
                    };
                    let ev2 = ev.clone();
                    let mut progress = move |rows: &[Row]| {
                        let _ = ev2.send(SetupEvent::Rows(rows.to_vec()));
                    };
                    let rows = repair(
                        &mut api,
                        &mut st,
                        &cfg.state_file,
                        &body,
                        brain,
                        scope,
                        &mut progress,
                    )?;
                    let seal = st.seal.clone();
                    conclude(&cfg, &mut st, &mut unsaved, seal);
                    let not_ok: Vec<&str> = rows
                        .iter()
                        .filter(|r| !matches!(r.level, Level::Ok | Level::Skipped))
                        .map(|r| r.id.as_str())
                        .collect();
                    log::info!(
                        event = "ha_setup", ms = t0.elapsed().as_millis() as u64;
                        "{cmd:?} done in {} ms: {}",
                        t0.elapsed().as_millis(),
                        if not_ok.is_empty() { "all fine".to_string() } else { format!("still to fix: {}", not_ok.join(", ")) }
                    );
                    let _ = ev.send(SetupEvent::Attention(attention(&rows) || voice_off(&st)));
                    if let Ok(c) = choices(&mut api, &st, &body) {
                        send_choices(&cfg, &ev, c);
                    }
                }
                // Answered above, without "busy".
                SetupCmd::Usage | SetupCmd::Satellite => {}
                SetupCmd::Unlink => {
                    // The satellite goes back to the assistant it had before.
                    conclude(&cfg, &mut st, &mut unsaved, Seal::default());
                    let errors = unlink(&mut api, &st, &body.name);
                    if errors.is_empty() {
                        let _ = std::fs::remove_file(&cfg.state_file);
                    }
                    drop(api);
                    if let Some(dir) = cfg.state_file.parent() {
                        let _ = super::tts::TtsTarget::publish(dir, None);
                    }
                    cfg.auth.unlink();
                    let _ = ev.send(SetupEvent::Unlinked);
                }
            }
            Ok(())
        })();
        if let Err(e) = result {
            log::warn!(event = "ha_setup"; "{cmd:?}: {e}");
            // Stopped half way: whatever it left is not known.
            conclude(&cfg, &mut st, &mut unsaved, Seal::default());
            let key = if e == "not_admin" {
                "ha_failed_admin"
            } else {
                "ha_failed"
            };
            let _ = ev.send(SetupEvent::Failed(format!("{key}\u{1f}{e}")));
            if cmd == SetupCmd::Unlink {
                // Home Assistant away: the link goes anyway (what was made stays, listed in
                // the log), so the user is never stuck.
                cfg.auth.unlink();
                let _ = ev.send(SetupEvent::Unlinked);
            }
        }
        if let SetupCmd::CheckSeal(to) | SetupCmd::RepairSeal(to) = &cmd {
            let _ = to.0.send(if looked {
                st.seal.clone()
            } else {
                Seal::default()
            });
        }
        // The name this thread knows is the old one: nothing more until the body starts again.
        if restarting {
            return;
        }
        if ev.send(SetupEvent::Busy(false)).is_err() {
            return;
        }
    }
}

/// The AI's precise use to the screen; nothing sent when Home Assistant does not answer (the
/// screen keeps what it has).
fn usage_run(
    cfg: &SetupConfig,
    st: &State,
    tracker: &mut super::usage::Tracker,
    ev: &Sender<SetupEvent>,
) {
    if !cfg.auth.is_linked() || st.ai_entry.is_empty() {
        let _ = ev.send(SetupEvent::Usage(None));
        return;
    }
    let r = connect(cfg)
        .and_then(|mut api| tracker.refresh(&mut api, &st.ai_entry, auth::now_secs() as i64));
    match r {
        Ok(p) => {
            let _ = ev.send(SetupEvent::Usage(p));
        }
        Err(e) => log::info!(event = "usage"; "precise use: {e}"),
    }
}

/// A check by itself: its outcome to the core, its rows and choices to the screen.
fn check_and_tell(
    cfg: &SetupConfig,
    api: &mut dyn Api,
    st: &mut State,
    unsaved: &mut Unsaved,
    body: &Body,
    ev: &Sender<SetupEvent>,
) {
    let (rows, choices, seal) = check_all(api, st, body, cfg.brain);
    conclude(cfg, st, unsaved, seal);
    let _ = ev.send(SetupEvent::Attention(attention(&rows) || voice_off(st)));
    let _ = ev.send(SetupEvent::Rows(rows));
    if let Some(c) = choices {
        send_choices(cfg, ev, c);
    }
}

/// A check by itself that could not be made; with "only its own room" on it keeps the voice off, so
/// the screen says it.
fn not_checked(
    cfg: &SetupConfig,
    st: &mut State,
    unsaved: &mut Unsaved,
    ev: &Sender<SetupEvent>,
    error: String,
) {
    log::info!(event = "ha_setup"; "check: {error}");
    conclude(cfg, st, unsaved, Seal::default());
    if st.room_locked {
        let _ = ev.send(SetupEvent::Attention(true));
        let _ = ev.send(SetupEvent::Rows(unreachable_rows(error)));
    }
}

/// With "only its own room" on, a check that changes nothing in Home Assistant ([`ByItself`]).
fn check_again(cfg: &SetupConfig, st: &mut State, unsaved: &mut Unsaved, ev: &Sender<SetupEvent>) {
    match body_of(cfg).and_then(|b| connect(cfg).map(|api| (api, b))) {
        Ok((mut api, body)) => check_and_tell(cfg, &mut api, st, unsaved, &body, ev),
        Err(e) => not_checked(cfg, st, unsaved, ev, e),
    }
}

/// The check by itself: at start the tools are read again if they changed; then the rows.
fn background(
    cfg: &SetupConfig,
    st: &mut State,
    unsaved: &mut Unsaved,
    at_start: bool,
    ev: &Sender<SetupEvent>,
) {
    let brain = (cfg.brain)();
    let r = (|| -> Result<(), String> {
        let body = body_of(cfg)?;
        let mut api = connect(cfg)?;
        learn_addresses(&mut api, st, &cfg.learned);
        if at_start
            && let Some(b) = &brain
            && !b.tools_hash.is_empty()
            && b.tools_hash != st.tools_hash
            && !st.mcp_entry.is_empty()
        {
            api.rest(
                "POST",
                &format!("/api/config/config_entries/entry/{}/reload", st.mcp_entry),
                None,
            )?;
            st.tools_hash = b.tools_hash.clone();
            log::info!(event = "ha_setup"; "the tools changed: Home Assistant reads them again");
        }
        if at_start {
            match refresh_prompt(&mut api, st, &body) {
                Ok(Step::Waits(server)) => st.wait_for(server),
                Ok(_) => {}
                Err(e) => log::warn!(event = "ha_setup"; "agent instructions: {e}"),
            }
        }
        if at_start && !st.pipeline.is_empty() {
            match read(&mut api).and_then(|seen| refresh_speech(&mut api, &seen, st, &body)) {
                Ok(true) => {
                    if let Err(e) = st.save(&cfg.state_file) {
                        log::warn!(event = "ha_setup"; "{}: {e}", cfg.state_file.display());
                    }
                }
                Ok(false) => {}
                Err(e) => log::warn!(event = "ha_setup"; "language of the voice: {e}"),
            }
        }
        check_and_tell(cfg, &mut api, st, unsaved, &body, ev);
        Ok(())
    })();
    if let Err(e) = r {
        not_checked(cfg, st, unsaved, ev, e);
    }
    st.checked_at = auth::now_secs();
    if let Err(e) = st.save(&cfg.state_file) {
        log::warn!(event = "ha_setup"; "{}: {e}", cfg.state_file.display());
    }
}

/// What waited for an MCP server ([`State::agent_waits`]), tried again. Quiet: nothing is wrong
/// with the agent, it is only as it was.
fn try_agent_again(cfg: &SetupConfig, st: &mut State) {
    let save = |st: &State| {
        if let Err(e) = st.save(&cfg.state_file) {
            log::warn!(event = "ha_setup"; "{}: {e}", cfg.state_file.display());
        }
    };
    let r = body_of(cfg).and_then(|body| {
        let mut api = connect(cfg)?;
        let seen = read(&mut api)?;
        if agent_of(&seen, st, &body).is_none() {
            // Gone meanwhile: a repair makes another, up to date.
            st.agent_waits.clear();
            save(st);
            return Ok(());
        }
        agent_to_date(&mut api, &seen, st, &body, &save)
    });
    if let Err(e) = r {
        log::info!(event = "ha_setup"; "agent, still to be written: {e}");
    }
}

/// The agent's instructions: the character's persona (`persona.<lang>.md`, comments dropped)
/// and how to use the tools, in the character's language (English if there is none), reading
/// the memory state of the character `name` (ha/memory.rs).
pub fn agent_prompt(character_dir: &Path, language: &str, name: &str) -> String {
    let tools = match language {
        "it" => include_str!("agent-prompt.it.md"),
        "nl" => include_str!("agent-prompt.nl.md"),
        "de" => include_str!("agent-prompt.de.md"),
        _ => include_str!("agent-prompt.en.md"),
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
        .replace("@MEMORY_ENTITY@", &super::memory::entity_id(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instructions_are_ours_until_the_user_edits_them() {
        let ours = agent_prompt(Path::new("/nonexistent"), "en", "Alfred");
        assert!(prompt_is_ours(&ours, &ours));
        assert!(!prompt_is_ours("Be brief.", &ours));
        // Before the body kept a copy: 0.2's template, by its tools and memory sensor; a current
        // one without a copy is not judged the body's (it may be the user's).
        assert!(prompt_is_ours(
            "Usa home_control.\n{{ state_attr('sensor.alfred_memoria', 'profile') }}",
            ""
        ));
        assert!(!prompt_is_ours(&ours, ""));
        assert!(!prompt_is_ours("You are a pirate.", ""));
    }

    #[test]
    fn the_transcriptions_own_prompt_is_told_from_what_is_said() {
        // Each language's of the body, and the integration's own.
        for lang in locale::available(&locale::repo_locales()) {
            let hint = speech_hints(&lang).map_or(OPENAI_STT_DEFAULT, |h| h.1);
            assert!(is_speech_hint(hint), "{lang}");
        }
        assert!(is_speech_hint(
            " trascrivi in italiano, comandi per un assistente di casa in italiano\n"
        ));
        // Its last sentence alone, as it came back on 28/12.
        for hint in [
            "Comandi per un assistente di casa in italiano.",
            "Opdrachten voor een huisassistent in het Nederlands",
            "Befehle für einen Hausassistenten auf Deutsch.",
        ] {
            assert!(is_speech_hint(hint), "{hint}");
        }
        for said in [
            "",
            "...",
            "Trascrivi in italiano.",
            "Trascrivi in italiano la lista della spesa.",
            "Comandi per un assistente di casa",
            "Schreibe auf Deutsch.",
            "Comandi per un assistente di casa in italiano, elencameli.",
            "Trascrivi in italiano. Comandi per un assistente di casa in italiano. Accendi la luce.",
        ] {
            assert!(!is_speech_hint(said), "{said}");
        }
    }

    use std::collections::HashMap;

    /// A small Home Assistant in memory: config entries, subentries, flows, the entity registry,
    /// states and pipelines, enough for the setup's calls.
    #[derive(Default)]
    struct FakeHa {
        admin: bool,
        entries: Vec<Value>,
        subs: HashMap<String, Vec<Value>>,
        registry: Vec<Value>,
        states: Vec<Value>,
        pipelines: Vec<Value>,
        preferred: String,
        flows: HashMap<String, (String, Option<String>)>,
        next: u32,
        reloads: Vec<String>,
        /// States deleted (`DELETE /api/states/…`).
        deleted_states: Vec<String>,
        writes: u32,
        /// How often the whole entity registry was read.
        lists: u32,
        /// The name of the body whose entries are being made (None: "Alfred").
        title: Option<&'static str>,
        areas: Vec<Value>,
        /// The satellite's area, by Wyoming entry.
        in_area: HashMap<String, String>,
        ai_task_pref: Option<String>,
        /// The timbres of a voice engine (`tts/engine/voices`).
        voices: HashMap<String, Vec<&'static str>>,
        /// Where an AI keeps its web search switch: "first" (the first form), "model" (the
        /// model settings, shown when not recommended), "refuse" (first form, refused with
        /// tools attached); none = no switch.
        search: HashMap<String, &'static str>,
        /// A flow on its second form: the first form's data.
        steps: HashMap<String, Value>,
        /// The data of voice and transcription subentries ("tts"/"stt"), by subentry, and
        /// their open reconfigure flows.
        speech: HashMap<String, Value>,
        speech_flows: HashMap<String, String>,
        /// Where each Wyoming ("host:port") and MCP (url) entry points.
        points: HashMap<String, String>,
        /// Another body with the same name, alive at this address.
        other_body: Option<&'static str>,
        /// The body cannot be reached (a firewall, its network).
        body_down: bool,
        /// The Wyoming integration can be reconfigured (Home Assistant 2027).
        reconfigure: bool,
        reconfigure_flows: HashMap<String, String>,
        /// A failed setup says which address it tried.
        says_why: bool,
        /// The body's tools are read by something else during each of the next reloads, whatever
        /// they reload (Home Assistant's own reading, a tool it calls).
        readings: u32,
        /// Home Assistant tells what an MCP server said of itself (2026.11): the servers' names
        /// and one of their tools, by url. None: it does not.
        servers: Option<HashMap<&'static str, (&'static str, &'static str)>>,
    }

    const HERE: &str = "192.0.2.7:10700";
    const HERE_MCP: &str = "http://192.0.2.7:10701/mcp";
    const OLD: &str = "192.0.2.99:10700";
    const OLD_MCP: &str = "http://192.0.2.99:10701/mcp";

    thread_local! {
        /// Whether the fake is connected to the satellite (a test has its own thread), away
        /// for long at first.
        static PRESENCE: Presence = Presence::away_for(super::super::presence::GRACE);
        /// When the body's tools were last read, as its brain says: a count, or the real time.
        static LISTED: std::cell::Cell<u64> = const { std::cell::Cell::new(1_800_000_000) };
        static REAL_TIME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    fn tools_read() {
        let real = REAL_TIME.with(|r| r.get()).then(auth::now_secs);
        LISTED.with(|l| l.set(real.unwrap_or(l.get() + 1)));
    }

    impl FakeHa {
        fn reachable(&self, at: &str) -> bool {
            (!self.body_down && at.contains("192.0.2.7:"))
                || self.other_body.is_some_and(|h| at.contains(h))
        }

        /// Sets an entry up: loaded where its address answers, as the real one.
        fn start_entry(&mut self, id: &str) {
            let Some(at) = self.points.get(id).cloned() else {
                return;
            };
            let up = self.reachable(&at);
            let why = self.says_why;
            let e = self
                .entries
                .iter_mut()
                .find(|e| e["entry_id"] == id)
                .unwrap();
            e["state"] = json!(if up { "loaded" } else { "setup_retry" });
            e["error_reason_translation_placeholders"] = match at.rsplit_once(':') {
                Some((h, p)) if !up && why && e["domain"] == "wyoming" => {
                    json!({"host": h, "port": p})
                }
                _ => Value::Null,
            };
            if up && at == HERE_MCP {
                tools_read();
            }
            self.connect();
        }

        /// Connects to the satellite through any of its entries that works.
        fn connect(&self) {
            let muted = self
                .states
                .iter()
                .any(|e| e["entity_id"] == "switch.alfred_mute" && e["state"] == "on");
            let up = !self.body_down
                && !muted
                && self.entries.iter().any(|e| {
                    e["domain"] == "wyoming"
                        && e["state"] == "loaded"
                        && self.points[e["entry_id"].as_str().unwrap()] == HERE
                });
            PRESENCE.with(|p| {
                if up {
                    p.set(true);
                } else if !p.is_away() {
                    p.set(false);
                    p.backdate(super::super::presence::GRACE);
                }
            });
        }

        /// An integration of an earlier installation, pointing at `at` (the entry's id).
        fn left_behind(&mut self, domain: &str, at: &str) -> String {
            let id = self.id();
            self.entries.push(
                json!({"entry_id": id, "domain": domain, "title": self.title.unwrap_or("Alfred"),
                "state": "loaded", "supports_reconfigure": self.reconfigure && domain == "wyoming"}),
            );
            self.points.insert(id.clone(), at.into());
            if domain == "wyoming" {
                self.add_satellite(&id);
            }
            self.start_entry(&id);
            id
        }

        fn add_satellite(&mut self, entry: &str) {
            self.add_entity(
                entry,
                None,
                "assist_satellite.alfred",
                &format!("{entry}-assist_satellite"),
                json!({}),
            );
            self.add_entity(
                entry,
                None,
                "switch.alfred_mute",
                &format!("{entry}-mute"),
                json!({"state": "off"}),
            );
            let names = self.pipeline_names();
            self.add_entity(
                entry,
                None,
                "select.alfred_assistant",
                &format!("{entry}-pipeline"),
                json!({"state": "preferred", "attributes": {"options": names}}),
            );
            self.add_entity(entry, None, "select.alfred_vad", &format!("{entry}-vad_sensitivity"),
                json!({"state": "default", "attributes": {"options": ["default", "aggressive", "relaxed"]}}));
        }

        fn of_domain(&self, domain: &str) -> Vec<String> {
            self.entries
                .iter()
                .filter(|e| e["domain"] == domain)
                .map(|e| e["entry_id"].as_str().unwrap().to_string())
                .collect()
        }

        fn new() -> FakeHa {
            let mut ha = FakeHa {
                admin: true,
                ..Default::default()
            };
            ha.pipelines.push(
                json!({"id": "pref", "name": "Home Assistant", "language": "it",
                "conversation_engine": DEFAULT_AGENT, "conversation_language": "it",
                "stt_engine": "stt.cloud", "stt_language": "it-IT", "tts_engine": "tts.cloud",
                "tts_language": "it-IT", "tts_voice": "v", "wake_word_entity": null,
                "wake_word_id": null, "prefer_local_intents": true}),
            );
            ha.preferred = "pref".into();
            for e in ["stt.cloud", "tts.cloud"] {
                ha.states
                    .push(json!({"entity_id": e, "state": "unknown", "attributes": {}}));
            }
            ha
        }

        fn id(&mut self) -> String {
            self.next += 1;
            format!("ID{:03}", self.next)
        }

        fn add_entity(
            &mut self,
            entry: &str,
            sub: Option<&str>,
            entity: &str,
            uid: &str,
            state: Value,
        ) {
            self.registry
                .push(json!({"entity_id": entity, "config_entry_id": entry,
                "config_subentry_id": sub, "unique_id": uid}));
            let mut st = json!({"entity_id": entity, "state": "unknown", "attributes": {}});
            if let Value::Object(o) = state {
                for (k, v) in o {
                    st[k] = v;
                }
            }
            self.states.push(st);
        }

        fn add_ai(&mut self) -> String {
            let id = self.id();
            self.entries.push(
                json!({"entry_id": id, "domain": "google_generative_ai_conversation",
                "title": "Google Gemini", "state": "loaded",
                "supported_subentry_types": {"conversation": {}, "ai_task_data": {}}}),
            );
            id
        }

        /// An AI integration of any provider, with its own speech-to-text, voice and AI task
        /// entities (`voice`) or only an AI task (`slug` names its entities).
        fn add_provider(&mut self, domain: &str, title: &str, slug: &str, voice: bool) -> String {
            let id = self.id();
            self.entries
                .push(json!({"entry_id": id, "domain": domain, "title": title,
                "state": "loaded",
                "supported_subentry_types": {"conversation": {}, "ai_task_data": {}}}));
            let mut domains = vec!["ai_task"];
            if voice {
                domains.extend(["stt", "tts"]);
            }
            for d in domains {
                let sub = self.id();
                self.add_entity(
                    &id,
                    Some(&sub),
                    &format!("{d}.{slug}"),
                    &sub,
                    json!({"attributes": {"friendly_name": format!("{title} {d}")}}),
                );
            }
            id
        }

        fn alfred(&self) -> Value {
            self.pipelines
                .iter()
                .find(|p| p["name"] == "Alfred")
                .unwrap()
                .clone()
        }

        fn has_sub(&self, ai: &str, sub: &Value) -> bool {
            self.subs
                .get(ai)
                .is_some_and(|v| v.iter().any(|x| x["subentry_id"] == *sub))
        }

        /// The conversation entities under an AI.
        fn agents(&self, ai: &str) -> Vec<String> {
            self.registry
                .iter()
                .filter(|e| {
                    e["config_entry_id"] == ai
                        && e["entity_id"]
                            .as_str()
                            .unwrap()
                            .starts_with("conversation.")
                })
                .map(|e| e["entity_id"].as_str().unwrap().to_string())
                .collect()
        }

        fn pipeline_names(&self) -> Vec<Value> {
            let mut o = vec![json!("preferred")];
            o.extend(self.pipelines.iter().map(|p| p["name"].clone()));
            o
        }

        fn refresh_options(&mut self) {
            let names = self.pipeline_names();
            for st in self.states.iter_mut() {
                if st["entity_id"].as_str().unwrap().ends_with("_assistant") {
                    st["attributes"]["options"] = Value::Array(names.clone());
                }
            }
        }

        fn remove_entry(&mut self, id: &str) {
            self.entries.retain(|e| e["entry_id"] != id);
            let gone: Vec<String> = self
                .registry
                .iter()
                .filter(|e| e["config_entry_id"] == id)
                .map(|e| e["entity_id"].as_str().unwrap().to_string())
                .collect();
            self.registry.retain(|e| e["config_entry_id"] != id);
            self.states
                .retain(|s| !gone.iter().any(|g| s["entity_id"] == g.as_str()));
            self.points.remove(id);
            self.connect();
        }

        fn current(&self, entity: &str) -> String {
            self.states
                .iter()
                .find(|s| s["entity_id"] == entity)
                .map(|s| s["state"].as_str().unwrap().to_string())
                .unwrap_or_default()
        }

        /// The tools of an MCP server that is not loaded.
        fn is_away(&self, api: &str) -> bool {
            self.entries
                .iter()
                .any(|e| mcp_api(s(e, "entry_id")) == api && entry_state(e) != "loaded")
        }

        /// The user's own MCP server, its tools on the agent beside the body's.
        fn add_server(&mut self, ai: &str) -> String {
            let id = self.id();
            self.entries.push(
                json!({"entry_id": id, "domain": "mcp", "title": "Other", "state": "loaded"}),
            );
            let tools = &mut self.subs.get_mut(ai).unwrap()[0]["data"]["llm_hass_api"];
            tools.as_array_mut().unwrap().push(json!(mcp_api(&id)));
            id
        }

        fn set_state(&mut self, entry: &str, state: &str) {
            let e = self.entries.iter_mut().find(|e| e["entry_id"] == entry);
            e.unwrap()["state"] = json!(state);
        }

        fn agent_form(&self, ai: &str, sub: Option<&str>) -> Value {
            let data = sub
                .and_then(|id| self.subs.get(ai)?.iter().find(|x| x["subentry_id"] == id))
                .map(|x| x["data"].clone())
                .unwrap_or(json!({}));
            let field = |n: &str, req: bool| {
                let mut f = json!({"name": n, "required": req});
                if let Some(v) = data.get(n) {
                    f["description"] = json!({"suggested_value": v});
                }
                f
            };
            // As the integrations do: only the tools that are there are offered, and shown as in use.
            let mut tools = field("llm_hass_api", false);
            let apis: Vec<Value> = std::iter::once("assist".to_string())
                .chain(self.of_domain("mcp").iter().map(|e| mcp_api(e)))
                .filter(|a| !self.is_away(a))
                .map(|a| json!({"value": a, "label": a}))
                .collect();
            tools["selector"] = json!({"select": {"multiple": true, "options": apis}});
            if let Some(Value::Array(shown)) = tools.pointer_mut("/description/suggested_value") {
                shown.retain(|a| !self.is_away(a.as_str().unwrap()));
            }
            let mut form = json!([
                field("name", true),
                field("prompt", false),
                tools,
                field("recommended", false)
            ]);
            if matches!(self.search.get(ai), Some(&"first" | &"refuse")) {
                let mut f = field("enable_google_search_tool", false);
                f["type"] = json!("boolean");
                f["default"] = json!(false);
                form.as_array_mut().unwrap().push(f);
            }
            form
        }

        /// The model settings form (OpenAI's shape): the switch and its refinements.
        fn model_form(data: &Value) -> Value {
            let field = |n: &str, ty: &str, default: Value| {
                let mut f = json!({"name": n, "type": ty, "default": default});
                if let Some(v) = data.get(n) {
                    f["description"] = json!({"suggested_value": v});
                }
                f
            };
            json!([
                field("chat_model", "string", json!("m-best")),
                field("reasoning_effort", "select", json!("low")),
                field("web_search", "boolean", json!(false)),
                field("web_search_context_size", "select", json!("medium")),
                field("web_search_user_location", "boolean", json!(false)),
                field("web_search_inline_citations", "boolean", json!(false))
            ])
        }
    }

    impl Api for FakeHa {
        fn ws(&mut self, msg: Value) -> Result<Value, String> {
            let t = msg["type"].as_str().unwrap().to_string();
            Ok(match t.as_str() {
                "auth/current_user" => json!({"is_admin": self.admin}),
                "network" => json!({"adapters": [
                    {"name": "lo", "enabled": false,
                     "ipv4": [{"address": "127.0.0.1"}], "ipv6": [{"address": "::1"}]},
                    {"name": "eth0", "enabled": true,
                     "ipv4": [{"address": "192.0.2.11"}], "ipv6": [{"address": "fe80::1"}]},
                    {"name": "wlan0", "enabled": false, "ipv4": [{"address": "198.51.100.7"}]}
                ]}),
                "assist_pipeline/pipeline/list" => {
                    json!({"pipelines": self.pipelines, "preferred_pipeline": self.preferred})
                }
                "assist_pipeline/pipeline/create" => {
                    self.writes += 1;
                    let mut p = msg.clone();
                    p.as_object_mut().unwrap().remove("type");
                    p.as_object_mut().unwrap().remove("id");
                    p["id"] = json!(self.id());
                    self.pipelines.push(p.clone());
                    self.refresh_options();
                    p
                }
                "assist_pipeline/pipeline/update" => {
                    self.writes += 1;
                    let id = msg["pipeline_id"].clone();
                    let mut p = msg.clone();
                    for k in ["type", "pipeline_id", "id"] {
                        p.as_object_mut().unwrap().remove(k);
                    }
                    p["id"] = id.clone();
                    // A select shows its pipeline by name: renaming the first one of a name
                    // that a select shows renames it there too (Home Assistant keeps its id).
                    let old = self
                        .pipelines
                        .iter()
                        .find(|x| x["id"] == id)
                        .map(|x| x["name"].clone())
                        .ok_or("no pipeline")?;
                    let first = self
                        .pipelines
                        .iter()
                        .find(|x| x["name"] == old)
                        .map(|x| x["id"].clone());
                    if old != p["name"] && first == Some(id.clone()) {
                        for st in self.states.iter_mut() {
                            if st["state"] == old
                                && st["entity_id"]
                                    .as_str()
                                    .is_some_and(|e| e.starts_with("select."))
                            {
                                st["state"] = p["name"].clone();
                            }
                        }
                    }
                    let slot = self
                        .pipelines
                        .iter_mut()
                        .find(|x| x["id"] == id)
                        .ok_or("no pipeline")?;
                    *slot = p;
                    json!(null)
                }
                "assist_pipeline/pipeline/delete" => {
                    self.pipelines.retain(|p| p["id"] != msg["pipeline_id"]);
                    self.refresh_options();
                    json!(null)
                }
                "config/entity_registry/list" => {
                    self.lists += 1;
                    Value::Array(self.registry.clone())
                }
                "config/entity_registry/get" => self
                    .registry
                    .iter()
                    .find(|e| e["entity_id"] == msg["entity_id"])
                    .cloned()
                    .ok_or("Entity not found")?,
                "config/area_registry/list" => Value::Array(self.areas.clone()),
                "config/device_registry/list" => Value::Array(
                    self.of_domain("wyoming")
                        .iter()
                        .map(|e| {
                            json!({"id": format!("dev-{e}"), "config_entries": [e],
                                        "area_id": self.in_area.get(e)})
                        })
                        .collect(),
                ),
                "config/device_registry/update" => {
                    self.writes += 1;
                    let e = msg["device_id"]
                        .as_str()
                        .unwrap()
                        .trim_start_matches("dev-");
                    let area = msg["area_id"].as_str().unwrap();
                    self.in_area.insert(e.into(), area.into());
                    json!(null)
                }
                "get_states" => Value::Array(self.states.clone()),
                "ai_task/preferences/get" => json!({"gen_data_entity_id": self.ai_task_pref}),
                "ai_task/preferences/set" => {
                    self.writes += 1;
                    self.ai_task_pref = msg["gen_data_entity_id"].as_str().map(String::from);
                    json!({"gen_data_entity_id": self.ai_task_pref})
                }
                "tts/engine/voices" => {
                    assert_eq!(msg["language"], "it-IT");
                    let e = msg["engine_id"].as_str().unwrap();
                    match self.voices.get(e) {
                        Some(v) => json!({"voices": v.iter().map(|id| {
                            let mut name = id.to_string();
                            name[..1].make_ascii_uppercase();
                            json!({"voice_id": id, "name": name})
                        }).collect::<Vec<_>>()}),
                        None => json!({"voices": null}),
                    }
                }
                "stt/engine/list" | "tts/engine/list" => {
                    let kind = &t[..3];
                    assert_eq!(msg["language"], "it");
                    let providers: Vec<Value> = self
                        .states
                        .iter()
                        .map(|e| e["entity_id"].as_str().unwrap())
                        .filter(|e| e.starts_with(&format!("{kind}.")))
                        .map(|e| json!({"engine_id": e, "supported_languages": ["it-IT", "it-CH"]}))
                        .collect();
                    json!({"providers": providers})
                }
                "call_service" => {
                    self.writes += 1;
                    let e = msg["service_data"]["entity_id"].clone();
                    let o = msg["service_data"]["option"].clone();
                    let st = self
                        .states
                        .iter_mut()
                        .find(|s| s["entity_id"] == e)
                        .ok_or("no entity")?;
                    st["state"] = o;
                    json!(null)
                }
                "config_entries/subentries/list" => {
                    let ai = msg["entry_id"].as_str().unwrap();
                    Value::Array(self.subs.get(ai).cloned().unwrap_or_default())
                }
                "config_entries/subentries/delete" => {
                    let (ai, sub) = (
                        msg["entry_id"].as_str().unwrap(),
                        msg["subentry_id"].clone(),
                    );
                    if !self.has_sub(ai, &sub) {
                        return Err(format!("{t}: not_found Config subentry not found"));
                    }
                    self.subs
                        .entry(ai.into())
                        .or_default()
                        .retain(|x| x["subentry_id"] != sub);
                    let gone: Vec<Value> = self
                        .registry
                        .iter()
                        .filter(|e| e["config_subentry_id"] == sub)
                        .map(|e| e["entity_id"].clone())
                        .collect();
                    self.registry.retain(|e| e["config_subentry_id"] != sub);
                    self.states.retain(|s| !gone.contains(&s["entity_id"]));
                    json!(null)
                }
                _ => return Err(format!("fake: {t}")),
            })
        }

        fn rest(
            &mut self,
            method: &str,
            path: &str,
            body: Option<Value>,
        ) -> Result<(u16, Value), String> {
            let body = body.unwrap_or(Value::Null);
            let p: Vec<&str> = path
                .trim_start_matches("/api/config/config_entries/")
                .split('/')
                .collect();
            Ok((
                200,
                match (method, p.as_slice()) {
                    ("GET", ["entry"]) => Value::Array(self.entries.clone()),
                    ("POST", ["flow"]) if body["entry_id"].is_string() => {
                        let entry = body["entry_id"].as_str().unwrap().to_string();
                        let id = self.id();
                        let (h, p) = self.points[&entry].rsplit_once(':').unwrap();
                        let schema = json!([
                            {"name": "host", "description": {"suggested_value": h}},
                            {"name": "port",
                             "description": {"suggested_value": p.parse::<u16>().unwrap()}}
                        ]);
                        self.reconfigure_flows.insert(id.clone(), entry);
                        json!({"type": "form", "flow_id": id, "data_schema": schema})
                    }
                    ("POST", ["flow", id]) if self.reconfigure_flows.contains_key(*id) => {
                        let at = format!("{}:{}", body["host"].as_str().unwrap(), body["port"]);
                        if !self.reachable(&at) {
                            return Ok((
                                200,
                                json!({"type": "form", "errors": {"base": "cannot_connect"}}),
                            ));
                        }
                        let entry = self.reconfigure_flows.remove(*id).unwrap();
                        self.writes += 1;
                        self.points.insert(entry.clone(), at);
                        self.start_entry(&entry);
                        json!({"type": "abort", "reason": "reconfigure_successful"})
                    }
                    ("POST", ["flow"]) => {
                        let id = self.id();
                        let h = body["handler"].as_str().unwrap().to_string();
                        self.flows.insert(id.clone(), (h, None));
                        json!({"type": "form", "flow_id": id})
                    }
                    ("POST", ["flow", id]) => {
                        let (h, _) = self.flows.get(*id).cloned().ok_or("no flow")?;
                        let at = match h.as_str() {
                            "wyoming" if body["host"].is_null() => HERE.to_string(),
                            "wyoming" => {
                                format!("{}:{}", body["host"].as_str().unwrap(), body["port"])
                            }
                            "mcp" => body["url"].as_str().unwrap().to_string(),
                            _ => return Err("fake: handler".into()),
                        };
                        if !self.reachable(&at) {
                            return Ok((
                                200,
                                json!({"type": "form", "errors": {"base": "cannot_connect"}}),
                            ));
                        }
                        self.flows.remove(*id);
                        if h == "mcp" && self.points.values().any(|p| *p == at) {
                            return Ok((
                                200,
                                json!({"type": "abort", "reason": "already_configured"}),
                            ));
                        }
                        self.writes += 1;
                        let entry = self.left_behind(&h, &at);
                        json!({"type": "create_entry", "result": {"entry_id": entry}})
                    }
                    ("DELETE", ["flow", id] | ["subentries", "flow", id]) => {
                        self.flows.remove(*id);
                        self.reconfigure_flows.remove(*id);
                        self.speech_flows.remove(*id);
                        self.steps.remove(*id);
                        json!(null)
                    }
                    ("POST", ["entry", id, "reload"]) => {
                        self.reloads.push(id.to_string());
                        if self.readings > 0 {
                            self.readings -= 1;
                            tools_read();
                        }
                        self.start_entry(id);
                        json!(null)
                    }
                    ("DELETE", ["entry", id]) => {
                        self.remove_entry(id);
                        json!(null)
                    }
                    ("GET", ["", "api", "diagnostics", "config_entry", id]) => {
                        let (name, tool) = self
                            .servers
                            .as_ref()
                            .and_then(|s| s.get(self.points[*id].as_str()))
                            .ok_or("HTTP 404")?;
                        json!({"data": {"server": {"serverInfo": {"name": name}},
                                        "tools": [{"name": tool}]}})
                    }
                    ("DELETE", ["", "api", "states", id]) => {
                        self.deleted_states.push(id.to_string());
                        json!(null)
                    }
                    ("POST", ["subentries", "flow"])
                        if matches!(body["handler"][1].as_str(), Some("tts" | "stt")) =>
                    {
                        let sub = body["subentry_id"].as_str().unwrap().to_string();
                        let data = self.speech.get(&sub).cloned().unwrap_or_else(|| {
                            if body["handler"][1] == "stt" {
                                json!({"prompt": OPENAI_STT_DEFAULT})
                            } else {
                                json!({})
                            }
                        });
                        let mut field = json!({"name": "prompt"});
                        if let Some(p) = data.get("prompt") {
                            field["description"] = json!({"suggested_value": p});
                        }
                        let id = self.id();
                        self.speech_flows.insert(id.clone(), sub);
                        json!({"type": "form", "flow_id": id, "data_schema": [field]})
                    }
                    ("POST", ["subentries", "flow", id]) if self.speech_flows.contains_key(*id) => {
                        let sub = self.speech_flows.remove(*id).unwrap();
                        self.speech.insert(sub, body);
                        self.writes += 1;
                        json!({"type": "abort", "reason": "reconfigure_successful"})
                    }
                    ("POST", ["subentries", "flow"]) => {
                        let ai = body["handler"][0].as_str().unwrap().to_string();
                        let sub = body["subentry_id"].as_str().map(String::from);
                        if sub.is_some() && !self.has_sub(&ai, &body["subentry_id"]) {
                            return Err(format!("{method} {path}: HTTP 404 no such subentry"));
                        }
                        let id = self.id();
                        let form = self.agent_form(&ai, sub.as_deref());
                        self.flows.insert(id.clone(), (ai, sub));
                        json!({"type": "form", "flow_id": id, "data_schema": form})
                    }
                    ("POST", ["subentries", "flow", id]) => {
                        let sent = body["llm_hass_api"].as_array().into_iter().flatten();
                        if let Some(a) = sent.filter_map(Value::as_str).find(|a| self.is_away(a)) {
                            return Err(format!("HTTP 400 not an option: {a}"));
                        }
                        let (ai, sub) = self.flows.remove(*id).ok_or("no flow")?;
                        let mut body = body;
                        let mode = self.search.get(&ai).copied().unwrap_or("");
                        if let Some(mut first) = self.steps.remove(*id) {
                            // The model settings: merged into the first form's data.
                            for (k, v) in body.as_object().unwrap() {
                                first[k] = v.clone();
                            }
                            body = first;
                        } else if mode == "model" && body["recommended"] == false {
                            let old = sub
                                .as_ref()
                                .and_then(|s| {
                                    self.subs[&ai].iter().find(|x| &x["subentry_id"] == s)
                                })
                                .map(|x| x["data"].clone())
                                .unwrap_or(json!({}));
                            self.steps.insert(id.to_string(), body);
                            self.flows.insert(id.to_string(), (ai, sub));
                            return Ok((
                                200,
                                json!({"type": "form", "flow_id": id, "errors": {},
                                "data_schema": FakeHa::model_form(&old)}),
                            ));
                        } else if mode == "refuse"
                            && body["enable_google_search_tool"] == true
                            && body["llm_hass_api"]
                                .as_array()
                                .is_some_and(|a| !a.is_empty())
                        {
                            let form = self.agent_form(&ai, sub.as_deref());
                            self.flows.insert(id.to_string(), (ai, sub));
                            return Ok((
                                200,
                                json!({"type": "form", "flow_id": id, "data_schema": form,
                                "errors": {"enable_google_search_tool": "invalid_google_search_option"}}),
                            ));
                        }
                        self.writes += 1;
                        match sub {
                            Some(sub) => {
                                let x = self
                                    .subs
                                    .get_mut(&ai)
                                    .unwrap()
                                    .iter_mut()
                                    .find(|x| x["subentry_id"] == sub)
                                    .unwrap();
                                x["data"] = body;
                                json!({"type": "abort", "reason": "reconfigure_successful"})
                            }
                            None => {
                                let sub = self.id();
                                let title = body["name"].clone();
                                self.subs
                                    .entry(ai.clone())
                                    .or_default()
                                    .push(json!({"subentry_id": sub,
                                "subentry_type": "conversation", "title": title, "data": body}));
                                // Home Assistant's entity ids are unique: "_2" while the
                                // first is still there.
                                let mut entity = "conversation.alfred".to_string();
                                for n in 2.. {
                                    if !self
                                        .states
                                        .iter()
                                        .any(|s| s["entity_id"] == entity.as_str())
                                    {
                                        break;
                                    }
                                    entity = format!("conversation.alfred_{n}");
                                }
                                self.add_entity(&ai, Some(&sub), &entity, &sub, json!({}));
                                json!({"type": "create_entry"})
                            }
                        }
                    }
                    _ => return Err(format!("fake: {method} {path}")),
                },
            ))
        }
    }

    fn body() -> Body {
        Body {
            name: "Alfred".into(),
            host: "192.0.2.7".into(),
            wyoming_port: 10700,
            mcp_port: 10701,
            prompt: "Sei Alfred.".into(),
            choice: Choice::default(),
            room: String::new(),
            voices: Vec::new(),
            language: "it".into(),
            presence: PRESENCE.with(Clone::clone),
        }
    }

    fn brain() -> Option<BrainInfo> {
        Some(BrainInfo {
            tools_listed_at: LISTED.with(|l| l.get()),
            tools_hash: "abc".into(),
            name: String::new(),
        })
    }

    fn level(rows: &[Row], id: &str) -> (Level, String) {
        let r = rows.iter().find(|r| r.id == id).unwrap();
        (r.level, r.key.clone())
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "home-companion-setup-{name}-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d.join(STATE_FILE)
    }

    fn run(ha: &mut FakeHa, st: &mut State, file: &Path, scope: Scope) -> Vec<Row> {
        repair(ha, st, file, &body(), brain, scope, &mut |_| {}).unwrap()
    }

    /// A choice on the screen, as the thread does it: chosen, then a repair.
    fn pick(ha: &mut FakeHa, st: &mut State, file: &Path, b: &mut Body, kind: &str, id: &str) {
        choose(ha, st, &mut b.choice, kind, id).unwrap();
        repair(ha, st, file, b, brain, Scope::Missing, &mut |_| {}).unwrap();
    }

    /// A second device with the same character: the room is its own, never the first one's, and the
    /// setup leaves the first one's things alone. Two in one room are numbered.
    #[test]
    fn a_second_device_in_its_room_leaves_the_first_alone() {
        let mut ha = FakeHa::new();
        ha.add_ai();
        ha.areas = vec![
            json!({"area_id": "study", "name": "Study"}),
            json!({"area_id": "kitchen", "name": "Kitchen"}),
        ];
        let file = tmp("second");
        let settings = crate::settings::Settings::in_dir(file.parent().unwrap());
        let _ = std::fs::remove_file(&settings.path);
        let set_up = |ha: &mut FakeHa, st: &mut State, b: &Body| {
            repair(ha, st, &file, b, brain, Scope::Missing, &mut |_| {}).unwrap();
        };
        let mut first = State::default();
        set_up(&mut ha, &mut first, &body());
        ha.in_area
            .insert(first.wyoming_entry.clone(), "study".into());
        let entries = ha.entries.clone();
        let pipelines = ha.pipelines.clone();

        // The second one, new: at another address, nobody connected to it.
        PRESENCE.with(|p| p.set(false));
        let mut st = State::default();
        let mut b = Body {
            host: "192.0.2.77".into(),
            ..body()
        };
        assert_eq!(choices(&mut ha, &st, &b).unwrap().current.room, "");
        assert!(choose_room(&mut ha, &mut st, &mut b, &settings, "study").unwrap());
        assert_eq!(settings.room().unwrap().called, "Study");
        b.name = "Alfred Study".into();
        ha.title = Some("Alfred Study");
        set_up(&mut ha, &mut st, &b);
        assert_ne!(st.wyoming_entry, first.wyoming_entry);
        assert_ne!(st.mcp_entry, first.mcp_entry);
        assert_ne!(st.agent_sub, first.agent_sub);
        for e in &entries {
            assert!(ha.entries.contains(e), "{e}");
        }
        for p in &pipelines {
            assert!(ha.pipelines.contains(p), "{p}");
        }

        // A third one in the same room.
        PRESENCE.with(|p| p.set(false));
        let mut third = Body {
            host: "192.0.2.78".into(),
            ..body()
        };
        let _ = std::fs::remove_file(&settings.path);
        assert!(
            choose_room(
                &mut ha,
                &mut State::default(),
                &mut third,
                &settings,
                "study"
            )
            .unwrap()
        );
        assert_eq!(settings.room().unwrap().called, "Study 2");
    }

    /// The first setup does not start before the room is chosen or left out.
    #[test]
    fn the_first_setup_waits_for_the_room() {
        let mut ha = FakeHa::new();
        let file = tmp("room-wanted");
        let settings = crate::settings::Settings::in_dir(file.parent().unwrap());
        let _ = std::fs::remove_file(&settings.path);
        let mut st = State::default();
        assert!(!room_wanted(&mut ha, &st, &settings), "no areas");
        ha.areas = vec![json!({"area_id": "kitchen", "name": "Kitchen"})];
        assert!(room_wanted(&mut ha, &st, &settings));
        settings.save_room_left_out(true);
        assert!(!room_wanted(&mut ha, &st, &settings));
        settings.save_room_left_out(false);
        PRESENCE.with(|p| p.set(false));
        assert!(choose_room(&mut ha, &mut st, &mut body(), &settings, "kitchen").unwrap());
        assert!(!room_wanted(&mut ha, &st, &settings));
        let _ = std::fs::remove_file(&settings.path);
        st.configured = true;
        assert!(!room_wanted(&mut ha, &st, &settings));
    }

    /// Accepted in Home Assistant with the plain name, then given a room: the same entry, not a
    /// second one for the same satellite.
    #[test]
    fn an_entry_from_before_the_room_is_found_by_its_address() {
        let mut ha = FakeHa::new();
        ha.reconfigure = true;
        let b = Body {
            name: "Alfred Kitchen".into(),
            ..body()
        };
        let other = ha.left_behind("wyoming", "192.0.2.77:10700");
        let mine = ha.left_behind("wyoming", &address::satellite_address(&b));
        PRESENCE.with(|p| p.set(true));
        let mut st = State::default();
        let seen = read(&mut ha).unwrap();
        address::wyoming(&mut ha, &seen, &mut st, &b).unwrap();
        assert_eq!(st.wyoming_entry, mine);
        assert!(!st.wyoming_ours);
        assert_eq!(ha.of_domain("wyoming"), [other, mine]);
    }

    /// A device set up in its room.
    #[test]
    fn the_room_names_a_new_device_and_moves_one_set_up() {
        let mut ha = FakeHa::new();
        ha.add_ai();
        ha.areas = vec![
            json!({"area_id": "study", "name": "Study"}),
            json!({"area_id": "kitchen", "name": "Kitchen"}),
        ];
        let file = tmp("room");
        let settings = crate::settings::Settings::in_dir(file.parent().unwrap());
        let _ = std::fs::remove_file(&settings.path);
        let mut st = State::default();
        let mut b = body();
        let c = choices(&mut ha, &st, &b).unwrap();
        assert_eq!(c.room[0].name, "Kitchen", "by name");
        assert_eq!(c.current.room, "");
        // Not set up yet: in the name, nothing written in Home Assistant.
        let writes = ha.writes;
        assert!(choose_room(&mut ha, &mut st, &mut b, &settings, "nowhere").is_err());
        assert!(choose_room(&mut ha, &mut st, &mut b, &settings, "kitchen").unwrap());
        assert_eq!(ha.writes, writes);
        assert_eq!(settings.room().unwrap().called, "Kitchen");
        b.name = "Alfred Kitchen".into();
        ha.title = Some("Alfred Kitchen");
        repair(
            &mut ha,
            &mut st,
            &file,
            &b,
            brain,
            Scope::Missing,
            &mut |_| {},
        )
        .unwrap();
        assert!(st.configured);
        let entry = st.wyoming_entry.clone();
        assert_eq!(ha.in_area[&entry], "kitchen");
        assert!(ha.pipelines.iter().any(|p| p["name"] == "Alfred Kitchen"));
        // Moved in Home Assistant: it stays there, and the screen says so.
        ha.in_area.insert(entry.clone(), "study".into());
        repair(
            &mut ha,
            &mut st,
            &file,
            &b,
            brain,
            Scope::Missing,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(ha.in_area[&entry], "study");
        assert_eq!(choices(&mut ha, &st, &b).unwrap().current.room, "study");
        // Moved on the screen: the area follows, the name stays.
        assert!(!choose_room(&mut ha, &mut st, &mut b, &settings, "kitchen").unwrap());
        assert_eq!(ha.in_area[&entry], "kitchen");
        assert!(!choose_room(&mut ha, &mut st, &mut b, &settings, "study").unwrap());
        let r = settings.room().unwrap();
        assert_eq!((r.name.as_str(), r.called.as_str()), ("Study", "Kitchen"));
    }

    #[test]
    fn the_ai_the_speech_to_text_and_the_voice_are_the_users_choice() {
        let mut ha = FakeHa::new();
        let gemini = ha.add_provider(
            "google_generative_ai_conversation",
            "Google Gemini",
            "gemini",
            true,
        );
        let openai = ha.add_provider("openai_conversation", "OpenAI", "openai", true);
        let claude = ha.add_provider("anthropic", "Claude", "claude", false);
        let file = tmp("choice");
        let mut st = State::default();
        let mut b = body();
        // Nothing chosen: as before, the first AI and the preferred pipeline's voice.
        repair(
            &mut ha,
            &mut st,
            &file,
            &b,
            brain,
            Scope::Missing,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(st.ai_entry, gemini);
        assert_eq!(ha.alfred()["stt_engine"], "stt.cloud");
        assert_eq!(ha.ai_task_pref, None, "no choice, nothing touched");
        let c = choices(&mut ha, &st, &b).unwrap();
        let ids = |v: &[Pick]| v.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&c.ai), [gemini.clone(), openai.clone(), claude.clone()]);
        assert_eq!(
            ids(&c.stt),
            ["stt.gemini", "stt.openai", "stt.cloud"],
            "every stt.* Home Assistant has, by name"
        );
        assert_eq!(c.current.ai, gemini);
        assert_eq!(c.current.stt, "stt.cloud");
        assert_eq!(c.current_name("ai"), "Google Gemini");

        // OpenAI: the agent moves, the pipeline follows with OpenAI's own stt and tts.
        pick(&mut ha, &mut st, &file, &mut b, "ai", &openai);
        assert_eq!(
            b.choice,
            Choice {
                ai: openai.clone(),
                stt: "stt.openai".into(),
                tts: "tts.openai".into(),
                voice: String::new(),
                ..Default::default()
            }
        );
        assert_eq!(st.ai_entry, openai);
        assert!(ha.agents(&gemini).is_empty(), "the old agent is removed");
        assert!(ha.subs[&gemini].is_empty());
        assert!(st.retired_agents.is_empty());
        let agent = ha.agents(&openai);
        assert_eq!(agent.len(), 1);
        let p = ha.alfred();
        assert_eq!(p["conversation_engine"], agent[0].as_str());
        assert_eq!(
            (p["stt_engine"].as_str(), p["stt_language"].as_str()),
            (Some("stt.openai"), Some("it-IT"))
        );
        assert_eq!(p["tts_engine"], "tts.openai");
        assert_eq!(p["tts_voice"], Value::Null, "the engine's default voice");
        assert_eq!(p["prefer_local_intents"], false);
        assert_eq!(ha.ai_task_pref.as_deref(), Some("ai_task.openai"));
        let sub = &ha.subs[&openai][0];
        assert_eq!(sub["data"]["prompt"], "Sei Alfred.");
        assert_eq!(
            sub["data"]["llm_hass_api"],
            json!([format!("mcp-{}", st.mcp_entry)])
        );
        let rows = check(&mut ha, &st, &b, brain);
        for id in ["ai", "agent", "pipeline", "ai_task"] {
            assert_eq!(level(&rows, id).0, Level::Ok, "{id}: {rows:?}");
        }
        assert_eq!(State::load(&file), st);

        // An AI without voices of its own: the agent moves, stt and tts stay.
        pick(&mut ha, &mut st, &file, &mut b, "ai", &claude);
        assert!(ha.agents(&openai).is_empty());
        let p = ha.alfred();
        assert_eq!(p["conversation_engine"], ha.agents(&claude)[0].as_str());
        assert_eq!(p["stt_engine"], "stt.openai");
        assert_eq!(p["tts_engine"], "tts.openai");
        assert_eq!(
            ha.ai_task_pref.as_deref(),
            Some("ai_task.claude"),
            "set by the body: it follows"
        );

        // Back to Gemini.
        pick(&mut ha, &mut st, &file, &mut b, "ai", &gemini);
        assert!(ha.agents(&claude).is_empty());
        let p = ha.alfred();
        assert_eq!(p["conversation_engine"], ha.agents(&gemini)[0].as_str());
        assert_eq!(p["stt_engine"], "stt.gemini");

        // The preferred pipeline's engine: its own language and voice.
        pick(&mut ha, &mut st, &file, &mut b, "tts", "tts.cloud");
        let p = ha.alfred();
        assert_eq!(
            (p["tts_engine"].as_str(), p["tts_voice"].as_str()),
            (Some("tts.cloud"), Some("v"))
        );
        assert_eq!(p["stt_engine"], "stt.gemini", "only the voice changed");

        // A change made later in Home Assistant stays.
        let mut changed = ha.alfred();
        changed["stt_engine"] = json!("stt.cloud");
        changed["type"] = json!("assist_pipeline/pipeline/update");
        changed["pipeline_id"] = changed["id"].clone();
        ha.ws(changed).unwrap();
        repair(
            &mut ha,
            &mut st,
            &file,
            &b,
            brain,
            Scope::Missing,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(ha.alfred()["stt_engine"], "stt.cloud");

        // The user's own AI task stays.
        ha.ai_task_pref = Some("ai_task.openai".into());
        pick(&mut ha, &mut st, &file, &mut b, "ai", &claude);
        assert_eq!(ha.ai_task_pref.as_deref(), Some("ai_task.openai"));
        pick(&mut ha, &mut st, &file, &mut b, "ai", &gemini);

        // Unlink: the user's three AIs, nothing else.
        ha.ai_task_pref = Some(st.ai_task_set.clone());
        assert!(unlink(&mut ha, &st, "Alfred").is_empty());
        assert_eq!(ha.entries.len(), 3);
        assert!(ha.subs.values().all(|v| v.is_empty()));
        assert_eq!(ha.pipelines.len(), 1);
        assert_eq!(ha.ai_task_pref, None);
    }

    #[test]
    fn the_voice_is_chosen_among_the_engines_and_follows_it() {
        let mut ha = FakeHa::new();
        let openai = ha.add_provider("openai_conversation", "OpenAI", "openai", true);
        let gemini = ha.add_provider(
            "google_generative_ai_conversation",
            "Google Gemini",
            "gemini",
            true,
        );
        ha.voices
            .insert("tts.openai".into(), vec!["marin", "cedar", "onyx"]);
        ha.voices
            .insert("tts.gemini".into(), vec!["kore", "charon"]);
        ha.voices.insert("tts.cloud".into(), vec!["v"]);
        let file = tmp("voice");
        let mut st = State::default();
        let mut b = body();
        choose(&mut ha, &mut st, &mut b.choice, "ai", &openai).unwrap();
        repair(
            &mut ha,
            &mut st,
            &file,
            &b,
            brain,
            Scope::Missing,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(ha.alfred()["tts_voice"], Value::Null, "no character voices");

        // The engine's voices, in Home Assistant's order; none chosen = its default.
        let c = choices(&mut ha, &st, &b).unwrap();
        let ids = |v: &[Pick]| v.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&c.voice), ["marin", "cedar", "onyx"]);
        assert_eq!(c.voice[1].name, "Cedar");
        assert_eq!(c.current.voice, "");

        // A voice picked on the screen goes into the pipeline, once.
        pick(&mut ha, &mut st, &file, &mut b, "voice", "onyx");
        assert_eq!(b.choice.voice, "onyx");
        assert_eq!(ha.alfred()["tts_voice"], "onyx");
        assert_eq!(ha.alfred()["tts_engine"], "tts.openai", "the engine stays");
        assert_eq!(
            choices(&mut ha, &st, &b).unwrap().current_name("voice"),
            "Onyx"
        );
        // The reflexes speak with the pipeline's voice.
        let speech = choices(&mut ha, &st, &b).unwrap().speech.unwrap();
        assert_eq!(
            (speech.engine.as_str(), speech.voice.as_str()),
            ("tts.openai", "onyx")
        );
        let mut changed = ha.alfred();
        changed["tts_voice"] = json!("marin");
        changed["type"] = json!("assist_pipeline/pipeline/update");
        changed["pipeline_id"] = changed["id"].clone();
        ha.ws(changed).unwrap();
        repair(
            &mut ha,
            &mut st,
            &file,
            &b,
            brain,
            Scope::Missing,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(
            ha.alfred()["tts_voice"],
            "marin",
            "changed in Home Assistant: stays"
        );

        // Another engine: the voice chosen for the old one is forgotten.
        pick(&mut ha, &mut st, &file, &mut b, "tts", "tts.gemini");
        assert_eq!(b.choice.voice, "");
        let p = ha.alfred();
        assert_eq!(
            (p["tts_engine"].as_str(), p["tts_voice"].as_str()),
            (Some("tts.gemini"), None),
            "the engine's default"
        );
        assert_eq!(
            ids(&choices(&mut ha, &st, &b).unwrap().voice),
            ["kore", "charon"]
        );
        // A voice the engine does not have is not sent.
        pick(&mut ha, &mut st, &file, &mut b, "voice", "onyx");
        assert_eq!(ha.alfred()["tts_voice"], Value::Null);
        assert_eq!(st.applied_voice, "onyx", "tried once");

        // An engine with one voice: nothing to choose.
        pick(&mut ha, &mut st, &file, &mut b, "ai", &gemini);
        pick(&mut ha, &mut st, &file, &mut b, "tts", "tts.cloud");
        assert_eq!(choices(&mut ha, &st, &b).unwrap().voice.len(), 1);
        assert_eq!(State::load(&file), st);
    }

    #[test]
    fn the_characters_voice_when_the_body_sets_the_engine() {
        let mut ha = FakeHa::new();
        let openai = ha.add_provider("openai_conversation", "OpenAI", "openai", true);
        ha.voices
            .insert("tts.openai".into(), vec!["marin", "cedar", "onyx"]);
        ha.voices.insert("tts.cloud".into(), vec!["v", "w"]);
        let file = tmp("voice-character");
        let mut st = State::default();
        let mut b = Body {
            voices: vec!["charon".into(), "onyx".into(), "cedar".into()],
            ..body()
        };
        // The pipeline made with the preferred one's engine: the first of the character's it has
        // (none here: the preferred pipeline's voice stays).
        repair(
            &mut ha,
            &mut st,
            &file,
            &b,
            brain,
            Scope::Missing,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(ha.alfred()["tts_voice"], "v");
        // Another engine put in by the body: the character's.
        pick(&mut ha, &mut st, &file, &mut b, "ai", &openai);
        assert_eq!(ha.alfred()["tts_voice"], "onyx");
        // The user's choice wins.
        pick(&mut ha, &mut st, &file, &mut b, "voice", "marin");
        assert_eq!(ha.alfred()["tts_voice"], "marin");
        // Without a choice and with the pipeline in place, the body leaves the voice alone.
        b.choice.voice.clear();
        st.applied_voice.clear();
        repair(
            &mut ha,
            &mut st,
            &file,
            &b,
            brain,
            Scope::Missing,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(ha.alfred()["tts_voice"], "marin");

        // A new pipeline with an engine that has one of the character's voices.
        let mut ha = FakeHa::new();
        ha.voices.insert("tts.cloud".into(), vec!["v", "cedar"]);
        let mut st = State::default();
        repair(
            &mut ha,
            &mut st,
            &file,
            &b,
            brain,
            Scope::Missing,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(ha.alfred()["tts_voice"], "cedar");
    }

    #[test]
    fn instructions_of_0_2_become_the_memory_ones() {
        // P5: the agent with 0.2's instructions (from before the body kept a copy) gets the new
        // ones, which read sensor.alfred_memory; instructions the user wrote are left alone.
        let file = tmp("prompt-0.2");
        let mut ha = FakeHa::new();
        let ai = ha.add_ai();
        let mut st = State::default();
        run(&mut ha, &mut st, &file, Scope::Missing);
        let old = "Usa home_control.\n{{ state_attr('sensor.alfred_memoria', 'profile') or 'ancora niente' }}";
        ha.subs.get_mut(&ai).unwrap()[0]["data"]["prompt"] = json!(old);
        st.prompt_written.clear();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../characters/alfred");
        let newer = Body {
            prompt: agent_prompt(&dir, "it", "Alfred"),
            ..body()
        };
        assert_eq!(refresh_prompt(&mut ha, &mut st, &newer), Ok(Step::Done));
        let now = ha.subs[&ai][0]["data"]["prompt"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(now.contains("sensor.alfred_memory'"), "{now}");
        // Edited by the user: left.
        ha.subs.get_mut(&ai).unwrap()[0]["data"]["prompt"] = json!("Sei un pirata.");
        assert_eq!(refresh_prompt(&mut ha, &mut st, &newer), Ok(Step::Nothing));
        assert_eq!(ha.subs[&ai][0]["data"]["prompt"], "Sei un pirata.");
    }

    #[test]
    fn newer_instructions_reach_an_agent_with_model_settings() {
        // OpenAI's agent not on the recommended settings: its form has a second page (the
        // model); the newer instructions go through it, the model settings kept.
        let file = tmp("prompt-model");
        let mut ha = FakeHa::new();
        let ai = ha.add_ai();
        ha.search.insert(ai.clone(), "model");
        let mut st = State::default();
        run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(ha.subs[&ai][0]["data"]["recommended"], false);
        let newer = Body {
            prompt: "Sei Alfred, dai del Lei.".into(),
            ..body()
        };
        assert_eq!(refresh_prompt(&mut ha, &mut st, &newer), Ok(Step::Done));
        let d = &ha.subs[&ai][0]["data"];
        assert_eq!(d["prompt"], "Sei Alfred, dai del Lei.");
        assert_eq!(d["reasoning_effort"], "low", "the model page as it was");
        assert_eq!(d["web_search"], true);
        assert!(
            ha.flows.is_empty() && ha.steps.is_empty(),
            "no flow left open"
        );
    }

    /// A form does not show the tools of a server that is not loaded, and what it does not show
    /// would be lost: the instructions wait, and are written when it is back.
    #[test]
    fn newer_instructions_never_cost_the_agent_its_tools() {
        for search in ["", "model"] {
            let file = tmp("prompt-away");
            let mut ha = FakeHa::new();
            let ai = ha.add_ai();
            ha.search.insert(ai.clone(), search);
            let mut st = State::default();
            run(&mut ha, &mut st, &file, Scope::Missing);
            let other = ha.add_server(&ai);
            let newer = Body {
                prompt: "Sei Alfred, dai del Lei.".into(),
                ..body()
            };
            for (away, title) in [(other, "Other"), (st.mcp_entry.clone(), "Alfred")] {
                ha.subs.get_mut(&ai).unwrap()[0]["data"]["prompt"] = json!("Sei Alfred.");
                st.prompt_written = "Sei Alfred.".into();
                let before = ha.subs[&ai][0]["data"].clone();
                ha.set_state(&away, "setup_retry");
                let step = refresh_prompt(&mut ha, &mut st, &newer);
                assert_eq!(step, Ok(Step::Waits(title.into())));
                assert_eq!(ha.subs[&ai][0]["data"], before);
                assert_eq!(st.prompt_written, "Sei Alfred.");
                assert!(ha.flows.is_empty(), "no flow left open");

                ha.set_state(&away, "loaded");
                assert_eq!(refresh_prompt(&mut ha, &mut st, &newer), Ok(Step::Done));
                let mut want = before;
                want["prompt"] = json!(newer.prompt);
                assert_eq!(ha.subs[&ai][0]["data"], want);
                assert_eq!(st.prompt_written, newer.prompt);
            }
        }
    }

    /// The body's tools (after their integration was made again) and the web search wait too; the
    /// repair goes on without them, and whatever comes next finds them still to be done.
    #[test]
    fn a_repair_never_costs_the_agent_its_tools() {
        let (mut ha, mut st, file, ai) = with_ai("agent-away");
        let own = json!(mcp_api(&st.mcp_entry));
        let other = ha.add_server(&ai);
        let both = json!([own, mcp_api(&other)]);
        ha.search.insert(ai.clone(), "model");
        ha.set_state(&other, "setup_retry");

        st.web_search_done = false;
        let before = ha.subs[&ai][0]["data"].clone();
        let rows = run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(level(&rows, "agent").0, Level::Ok, "{rows:?}");
        assert_eq!(ha.subs[&ai][0]["data"], before);
        assert!(!st.web_search_done && st.agent_waits == "Other");
        run(&mut ha, &mut st, &file, Scope::Row("agent".into()));
        assert_eq!(ha.subs[&ai][0]["data"], before);
        assert!(st.retool && State::load(&file) == st);
        assert!(ha.flows.is_empty() && ha.steps.is_empty());

        ha.set_state(&other, "loaded");
        run(&mut ha, &mut st, &file, Scope::Missing);
        let d = &ha.subs[&ai][0]["data"];
        assert_eq!(
            (&d["llm_hass_api"], &d["web_search"]),
            (&both, &json!(true))
        );
        assert!(!st.retool && st.web_search_done && st.agent_waits.is_empty());

        // "Only its own room" takes the others off, there or not.
        ha.set_state(&other, "setup_retry");
        set_only_tools(&mut ha, &ai, &st.agent_sub, &st.mcp_entry).unwrap();
        assert_eq!(ha.subs[&ai][0]["data"]["llm_hass_api"], json!([own]));
    }

    /// The thread tries again by itself what waited, and calls nobody for it.
    #[test]
    fn what_waits_for_a_server_is_written_when_it_is_back() {
        let (ha, url, file, ai) = sealed_on_the_network("agent-again");
        let other = ha.lock().unwrap().add_server(&ai);
        ha.lock().unwrap().set_state(&other, "setup_retry");
        let presence = Presence::default();
        presence.set(true);
        let mut cfg = config_on(&url, &file, &presence);
        cfg.prompt = "Sei Alfred, dai del Lei.".into();
        let (ev, told) = channel();
        let mut st = State::load(&file);
        background(&cfg, &mut st, &mut Unsaved::default(), true, &ev);
        assert_eq!(State::load(&file).agent_waits, "Other");
        let told: Vec<_> = told.try_iter().collect();
        assert!(told.contains(&SetupEvent::Attention(false)), "{told:?}");

        let (ev, told) = channel();
        let (t, wall) = (Instant::now(), auth::now_secs());
        let mut by_itself = ByItself::new(t);
        by_itself.first_done = true;
        let mut turn = |s: u64| {
            let mut st = State::load(&file);
            let now = (t + Duration::from_secs(s), wall + s);
            by_itself.turn(&cfg, &mut st, &mut Unsaved::default(), &ev, now);
            let d = ha.lock().unwrap().subs[&ai][0]["data"].clone();
            (d["prompt"] == cfg.prompt.as_str(), State::load(&file))
        };
        // Tried at 90, and still away.
        for s in [60, 90] {
            let (written, st) = turn(s);
            assert!(!written && st.agent_waits == "Other");
        }
        ha.lock().unwrap().set_state(&other, "loaded");
        assert!(!turn(91).0, "not at every turn");
        let (written, st) = turn(200);
        assert!(written && st.agent_waits.is_empty());
        assert_eq!(st.prompt_written, cfg.prompt);
        let own = mcp_api(&st.mcp_entry);
        assert_eq!(
            ha.lock().unwrap().subs[&ai][0]["data"]["llm_hass_api"],
            json!([own, mcp_api(&other)])
        );
        assert_eq!(told.try_iter().count(), 0);
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn the_model_in_use_is_told_from_the_first_setup_on() {
        let file = tmp("model-told");
        let agent = |rows: &[Row]| rows.iter().find(|r| r.id == "agent").cloned().unwrap();
        let mut ha = FakeHa::new();
        let ai = ha.add_ai();
        // The web search is in the model settings: the setup turns "recommended" off for it,
        // and the model is the one of that day.
        ha.search.insert(ai.clone(), "model");
        let mut st = State::default();
        let rows = run(&mut ha, &mut st, &file, Scope::Missing);
        let told = agent(&rows);
        assert_eq!(told.key, "ha_agent_ok_model");
        assert!(told.args.contains(&("model".into(), "m-best".into())));
        let writes = ha.writes;
        let c = choices(&mut ha, &st, &body()).unwrap();
        let m = c.model.unwrap();
        assert_eq!(
            (m.now.as_str(), m.recommended.as_deref()),
            ("m-best", Some("m-best"))
        );
        assert_eq!(ha.writes, writes, "only read");
        assert!(ha.flows.is_empty() && ha.steps.is_empty());

        // Weeks later Home Assistant recommends another: chosen, the search and the tools stay.
        ha.subs.get_mut(&ai).unwrap()[0]["data"]["chat_model"] = json!("m-old");
        let c = check_all(&mut ha, &st, &body(), brain).1.unwrap();
        assert_eq!(c.current_of("model"), "m-old");
        let before = ha.subs[&ai][0]["data"].clone();
        choose_model(&mut ha, &st, model::RECOMMENDED).unwrap();
        let mut want = before;
        want["chat_model"] = json!("m-best");
        assert_eq!(ha.subs[&ai][0]["data"], want);
        assert_eq!(want["web_search"], true);
        assert!(ha.flows.is_empty() && ha.steps.is_empty());
        // No agent yet, no model.
        let c = choices(&mut ha, &State::default(), &body()).unwrap();
        assert_eq!(c.model, None);
    }

    #[test]
    fn web_search_on_where_the_ai_has_it() {
        let file = tmp("search");
        let data = |ha: &FakeHa, ai: &str| ha.subs[ai][0]["data"].clone();
        // In the model settings (OpenAI's shape): "recommended" off, the switch on, its
        // refinements as they were.
        let mut ha = FakeHa::new();
        let ai = ha.add_ai();
        ha.search.insert(ai.clone(), "model");
        let mut st = State::default();
        run(&mut ha, &mut st, &file, Scope::Missing);
        let d = data(&ha, &ai);
        assert_eq!(d["web_search"], true);
        assert_eq!(d["recommended"], false);
        assert_eq!(d["web_search_user_location"], false);
        assert_eq!(d["web_search_inline_citations"], false);
        assert_eq!(d["reasoning_effort"], "low");
        assert_eq!(d["prompt"], "Sei Alfred.");
        assert!(st.web_search_done);
        assert!(
            ha.flows.is_empty() && ha.steps.is_empty(),
            "no flow left open"
        );

        // In the first form.
        let mut ha = FakeHa::new();
        let ai = ha.add_ai();
        ha.search.insert(ai.clone(), "first");
        let mut st = State::default();
        run(&mut ha, &mut st, &file, Scope::Missing);
        let d = data(&ha, &ai);
        assert_eq!(
            (&d["enable_google_search_tool"], &d["recommended"]),
            (&json!(true), &json!(true))
        );

        // Refused with tools attached: the agent as before.
        let mut ha = FakeHa::new();
        let ai = ha.add_ai();
        ha.search.insert(ai.clone(), "refuse");
        let mut st = State::default();
        run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(ha.subs[&ai].len(), 1);
        let d = data(&ha, &ai);
        assert_ne!(d["enable_google_search_tool"], true);
        assert_eq!(d["llm_hass_api"], json!([format!("mcp-{}", st.mcp_entry)]));
        assert!(ha.flows.is_empty());

        // No switch anywhere: "recommended" stays on.
        let mut ha = FakeHa::new();
        let ai = ha.add_ai();
        let mut st = State::default();
        run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(ha.subs[&ai].len(), 1);
        assert_eq!(data(&ha, &ai)["recommended"], true);

        // An agent the body made before: switched on at the next repair, once.
        let mut ha = FakeHa::new();
        let ai = ha.add_ai();
        let mut st = State::default();
        run(&mut ha, &mut st, &file, Scope::Missing);
        ha.search.insert(ai.clone(), "model");
        st.web_search_done = false;
        run(&mut ha, &mut st, &file, Scope::Missing);
        let d = data(&ha, &ai);
        assert_eq!(
            (&d["web_search"], &d["prompt"]),
            (&json!(true), &json!("Sei Alfred."))
        );
        assert!(st.web_search_done);
        assert!(State::load(&file).web_search_done);
        // Switched off by the user: it stays off.
        ha.subs.get_mut(&ai).unwrap()[0]["data"]["web_search"] = json!(false);
        run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(data(&ha, &ai)["web_search"], false);
        // Not the body's agent: never touched.
        let mut st2 = State {
            web_search_done: false,
            agent_ours: false,
            ..st.clone()
        };
        run(&mut ha, &mut st2, &file, Scope::Missing);
        assert_eq!(data(&ha, &ai)["web_search"], false);
        assert!(!st2.web_search_done);
    }

    #[test]
    fn a_choice_made_before_the_pipeline_exists() {
        let mut ha = FakeHa::new();
        ha.add_provider("anthropic", "Claude", "claude", false);
        let openai = ha.add_provider("openai_conversation", "OpenAI", "openai", true);
        let file = tmp("choice-first");
        let mut st = State::default();
        let mut b = body();
        choose(&mut ha, &mut st, &mut b.choice, "ai", &openai).unwrap();
        repair(
            &mut ha,
            &mut st,
            &file,
            &b,
            brain,
            Scope::Missing,
            &mut |_| {},
        )
        .unwrap();
        let p = ha.alfred();
        assert_eq!(p["stt_engine"], "stt.openai");
        assert_eq!(p["tts_engine"], "tts.openai");
        assert_eq!(p["conversation_engine"], ha.agents(&openai)[0].as_str());
        assert_eq!(st.applied_stt, "stt.openai");
        // A choice that is gone from Home Assistant: the agent's AI, as before.
        b.choice.ai = "gone".into();
        let rows = check(&mut ha, &st, &b, brain);
        assert_eq!(level(&rows, "agent").0, Level::Ok);
    }

    #[test]
    fn home_assistants_addresses_from_its_enabled_adapters() {
        let mut ha = FakeHa::default();
        assert_eq!(ha_addresses(&mut ha), ["192.0.2.11", "fe80::1"]);
        let learned: Learned = Default::default();
        let mut st = State::default();
        assert!(learn_addresses(&mut ha, &mut st, &Some(learned.clone())));
        assert_eq!(st.ha_addresses, ["192.0.2.11", "fe80::1"]);
        assert_eq!(learned.read().unwrap().len(), 2);
        assert!(!learn_addresses(&mut ha, &mut st, &Some(learned)));
    }

    #[test]
    fn a_fresh_home_assistant_without_ai_then_with_one() {
        let mut ha = FakeHa::new();
        let file = tmp("fresh");
        let mut st = State::default();
        let rows = check(&mut ha, &st, &body(), brain);
        assert_eq!(level(&rows, "wyoming").0, Level::Bad);
        assert_eq!(level(&rows, "ai").0, Level::Skipped);
        assert_eq!(ha.writes, 0, "a check writes nothing");

        let rows = run(&mut ha, &mut st, &file, Scope::Missing);
        for id in ["link", "wyoming", "mcp", "pipeline", "satellite", "vad"] {
            assert_eq!(level(&rows, id).0, Level::Ok, "{id}: {rows:?}");
        }
        assert_eq!(level(&rows, "agent").0, Level::Skipped);
        let p = ha
            .pipelines
            .iter()
            .find(|p| p["name"] == "Alfred")
            .unwrap()
            .clone();
        assert_eq!(p["conversation_engine"], DEFAULT_AGENT);
        assert_eq!(p["prefer_local_intents"], false);
        assert_eq!(
            (p["stt_engine"].as_str(), p["tts_voice"].as_str()),
            (Some("stt.cloud"), Some("v"))
        );
        assert_eq!(ha.current("select.alfred_assistant"), "Alfred");
        assert_eq!(ha.current("select.alfred_vad"), "relaxed");
        assert_eq!(State::load(&file), st, "saved as it went");
        assert_eq!(
            (st.satellite_before.as_str(), st.vad_before.as_str()),
            ("preferred", "default")
        );
        assert_eq!(st.satellite, "assist_satellite.alfred");
        assert_eq!(st.tools_hash, "abc");

        // The same again: nothing new.
        let writes = ha.writes;
        run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(ha.writes, writes);
        assert_eq!(ha.pipelines.len(), 2);

        // An AI arrives: the check says so, the repair makes the agent with the tools and the
        // pipeline follows it.
        let ai = ha.add_ai();
        let rows = check(&mut ha, &st, &body(), brain);
        assert_eq!(
            level(&rows, "agent"),
            (Level::Bad, "ha_agent_missing".into())
        );
        assert!(attention(&rows));
        let rows = run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(level(&rows, "agent").0, Level::Ok, "{rows:?}");
        let sub = &ha.subs[&ai][0];
        assert_eq!(
            sub["data"]["llm_hass_api"],
            json!([format!("mcp-{}", st.mcp_entry)])
        );
        assert_eq!(sub["data"]["prompt"], "Sei Alfred.");
        let p = ha.pipelines.iter().find(|p| p["name"] == "Alfred").unwrap();
        assert_eq!(p["conversation_engine"], "conversation.alfred");
        assert!(!attention(&rows));
    }

    /// What the notice of the restart calls the device: the name it will have.
    #[test]
    fn the_name_after_the_restart() {
        let dir = std::env::temp_dir().join(format!("hc-new-name-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = crate::settings::Settings::in_dir(&dir);
        settings
            .save_room(&crate::settings::Room {
                id: "kitchen".into(),
                name: "Kitchen".into(),
                called: "Kitchen 2".into(),
            })
            .unwrap();
        assert_eq!(new_name("Alfred", "", &settings), "Alfred Kitchen 2");
        assert_eq!(
            new_name("Alfred Studio", "Studio", &settings),
            "Alfred Kitchen 2"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The satellite renamed in Home Assistant: the state has its new name, and only its own.
    #[test]
    fn the_satellites_new_name_is_followed() {
        let mut ha = FakeHa::new();
        let file = tmp("satellite-renamed");
        let mut st = State::default();
        assert_eq!(follow_satellite(&mut ha, &mut st), Ok(false), "not set up");
        run(&mut ha, &mut st, &file, Scope::Missing);
        let lists = ha.lists;
        assert_eq!(follow_satellite(&mut ha, &mut st), Ok(false));
        assert_eq!(ha.lists, lists, "the same: the registry is not read");

        // Renamed, and another device takes the name it had.
        let rename = |ha: &mut FakeHa, to: &str| {
            for e in ha.registry.iter_mut().chain(ha.states.iter_mut()) {
                if e["entity_id"] == "assist_satellite.alfred" {
                    e["entity_id"] = json!(to);
                }
            }
        };
        rename(&mut ha, "assist_satellite.study");
        ha.add_entity(
            "OTHER",
            None,
            "assist_satellite.alfred",
            "OTHER-assist_satellite",
            json!({}),
        );
        assert_eq!(follow_satellite(&mut ha, &mut st), Ok(true));
        assert_eq!(st.satellite, "assist_satellite.study");
        assert_eq!(follow_satellite(&mut ha, &mut st), Ok(false));

        // Its entry removed: another device's is never taken for it.
        ha.registry.retain(|e| e["config_entry_id"] == "OTHER");
        assert_eq!(follow_satellite(&mut ha, &mut st), Ok(false));
        assert_eq!(st.satellite, "assist_satellite.study");
    }

    #[test]
    fn a_namesake_pipeline_becomes_a_backup_and_the_satellite_comes_back() {
        let mut ha = FakeHa::new();
        ha.add_ai();
        let file = tmp("namesake");
        let mut st = State::default();
        run(&mut ha, &mut st, &file, Scope::Missing);
        // An older "Alfred" (an earlier setup), listed first: the satellite's select on
        // "Alfred" means that one.
        let mut old = ha
            .pipelines
            .iter()
            .find(|p| p["id"] == st.pipeline)
            .unwrap()
            .clone();
        old["id"] = json!("old");
        old["conversation_engine"] = json!("conversation.old");
        ha.pipelines.insert(0, old);
        ha.ws(json!({"type": "call_service", "service_data": {"entity_id": "select.alfred_assistant", "option": "Alfred"}})).unwrap();

        let rows = run(&mut ha, &mut st, &file, Scope::Missing);
        let names: Vec<String> = ha
            .pipelines
            .iter()
            .map(|p| p["name"].as_str().unwrap().to_string())
            .collect();
        assert!(names.contains(&"Alfred (backup)".to_string()), "{names:?}");
        assert_eq!(names.iter().filter(|n| *n == "Alfred").count(), 1);
        assert_eq!(
            ha.pipelines.iter().find(|p| p["id"] == "old").unwrap()["conversation_engine"],
            "conversation.old",
            "kept"
        );
        assert_eq!(
            ha.current("select.alfred_assistant"),
            "Alfred",
            "back on the body's"
        );
        assert_eq!(level(&rows, "satellite").0, Level::Ok, "{rows:?}");
        // Again: nothing more to do.
        let writes = ha.writes;
        run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(ha.writes, writes);
    }

    #[test]
    fn the_users_choices_stay_until_their_row_is_repaired() {
        let mut ha = FakeHa::new();
        ha.add_ai();
        let file = tmp("choices");
        let mut st = State::default();
        run(&mut ha, &mut st, &file, Scope::Missing);
        // The user picks another pipeline and removes the tools from the agent.
        ha.ws(json!({"type": "call_service", "service_data": {"entity_id": "select.alfred_assistant", "option": "preferred"}})).unwrap();
        let ai = st.ai_entry.clone();
        ha.subs.get_mut(&ai).unwrap()[0]["data"]["llm_hass_api"] = json!(["assist"]);
        let rows = check(&mut ha, &st, &body(), brain);
        assert_eq!(
            level(&rows, "satellite"),
            (Level::Warn, "ha_satellite_changed_preferred".into())
        );
        assert_eq!(
            level(&rows, "agent"),
            (Level::Warn, "ha_agent_no_tools".into())
        );
        assert!(rows.iter().find(|r| r.id == "satellite").unwrap().repair);

        run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(ha.current("select.alfred_assistant"), "preferred", "kept");

        let rows = run(&mut ha, &mut st, &file, Scope::Row("satellite".into()));
        assert_eq!(level(&rows, "satellite").0, Level::Ok);
        let rows = run(&mut ha, &mut st, &file, Scope::Row("agent".into()));
        assert_eq!(level(&rows, "agent").0, Level::Ok);
        let apis = &ha.subs[&ai][0]["data"]["llm_hass_api"];
        assert_eq!(
            apis,
            &json!(["assist", format!("mcp-{}", st.mcp_entry)]),
            "the user's API kept"
        );
        assert_eq!(
            st.satellite_before, "preferred",
            "the first value before, not the user's later one"
        );
    }

    #[test]
    fn unlink_removes_only_what_the_body_made() {
        let mut ha = FakeHa::new();
        let ai = ha.add_ai();
        let file = tmp("unlink");
        let mut st = State::default();
        run(&mut ha, &mut st, &file, Scope::Missing);
        assert!(unlink(&mut ha, &st, "Alfred").is_empty());
        assert_eq!(ha.entries.len(), 1, "only the user's AI is left");
        assert_eq!(ha.entries[0]["entry_id"], ai.as_str());
        assert_eq!(ha.pipelines.len(), 1);
        assert!(ha.subs[&ai].is_empty());
        assert_eq!(ha.deleted_states, vec!["sensor.alfred_memory".to_string()]);
    }

    /// The agent deleted in Home Assistant: "Check and repair" makes it again, and "Unlink" has
    /// nothing to remove there.
    #[test]
    fn an_agent_deleted_in_home_assistant_is_made_again() {
        let mut ha = FakeHa::new();
        let ai = ha.add_ai();
        let file = tmp("deleted-agent");
        let mut st = State::default();
        run(&mut ha, &mut st, &file, Scope::Missing);
        let first = st.agent_sub.clone();
        let delete = |ha: &mut FakeHa, sub: &str| {
            ha.ws(
                json!({"type": "config_entries/subentries/delete", "entry_id": ai,
                         "subentry_id": sub}),
            )
            .unwrap()
        };
        delete(&mut ha, &first);
        let rows = check(&mut ha, &st, &body(), brain);
        assert_eq!(
            level(&rows, "agent"),
            (Level::Bad, "ha_agent_missing".into())
        );
        assert_eq!(level(&rows, "pipeline").0, Level::Bad, "{rows:?}");

        let rows = run(&mut ha, &mut st, &file, Scope::Missing);
        assert!(!attention(&rows), "{rows:?}");
        assert_eq!(level(&rows, "agent").0, Level::Ok, "{rows:?}");
        assert!(st.agent_ours && st.agent_sub != first);
        assert_eq!(ha.subs[&ai].len(), 1);
        assert_eq!(ha.subs[&ai][0]["data"]["prompt"], "Sei Alfred.");
        assert_eq!(
            ha.alfred()["conversation_engine"],
            ha.agents(&ai)[0].as_str()
        );
        assert_eq!(State::load(&file), st);

        // Deleted, and another with his name made by hand there: used, and not the body's.
        let mut by_hand = ha.subs[&ai][0].clone();
        delete(&mut ha, &st.agent_sub);
        by_hand["subentry_id"] = json!("HAND");
        ha.subs.get_mut(&ai).unwrap().push(by_hand);
        ha.add_entity(&ai, Some("HAND"), "conversation.by_hand", "HAND", json!({}));
        run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!((st.agent_sub.as_str(), st.agent_ours), ("HAND", false));
        assert_eq!(ha.alfred()["conversation_engine"], "conversation.by_hand");

        // Deleted, then "Unlink": no error, so nothing is kept of this setup.
        delete(&mut ha, "HAND");
        run(&mut ha, &mut st, &file, Scope::Missing);
        assert!(st.agent_ours);
        delete(&mut ha, &st.agent_sub);
        assert_eq!(unlink(&mut ha, &st, "Alfred"), Vec::<String>::new());
    }

    #[test]
    fn something_made_by_hand_is_used_and_left_alone() {
        let mut ha = FakeHa::new();
        // Wyoming added by hand (the satellite was discovered).
        let f = ha
            .rest(
                "POST",
                "/api/config/config_entries/flow",
                Some(json!({"handler": "wyoming"})),
            )
            .unwrap()
            .1;
        let id = f["flow_id"].as_str().unwrap().to_string();
        ha.rest(
            "POST",
            &format!("/api/config/config_entries/flow/{id}"),
            Some(json!({})),
        )
        .unwrap();
        let file = tmp("byhand");
        let mut st = State::default();
        run(&mut ha, &mut st, &file, Scope::Missing);
        assert!(!st.wyoming_ours && st.mcp_ours);
        assert_eq!(
            ha.entries
                .iter()
                .filter(|e| e["domain"] == "wyoming")
                .count(),
            1
        );
        unlink(&mut ha, &st, "Alfred");
        assert_eq!(
            ha.entries
                .iter()
                .filter(|e| e["domain"] == "wyoming")
                .count(),
            1,
            "not ours"
        );
        assert_eq!(
            ha.current("select.alfred_assistant"),
            "preferred",
            "but put back as it was"
        );
    }

    // ---- the integrations of an earlier installation, or of the body before its address changed

    /// Every open row's level.
    fn wrong(rows: &[Row]) -> Vec<String> {
        rows.iter()
            .filter(|r| !matches!(r.level, Level::Ok | Level::Skipped))
            .map(|r| r.key.clone())
            .collect()
    }

    /// Home Assistant as an earlier installation left it: its agent with its tools, its
    /// pipeline, the integrations moved to `wyoming` and `mcp`. (The AI.)
    fn earlier_installation(ha: &mut FakeHa, wyoming: &str, mcp: &str) -> String {
        let ai = ha.add_ai();
        run(ha, &mut State::default(), &tmp("earlier"), Scope::Missing);
        for (domain, at) in [("wyoming", wyoming), ("mcp", mcp)] {
            let id = ha.of_domain(domain)[0].clone();
            ha.points.insert(id.clone(), at.into());
            ha.start_entry(&id);
        }
        ai
    }

    fn agents_tools(ha: &FakeHa, ai: &str) -> Value {
        assert_eq!(ha.subs[ai].len(), 1, "one agent");
        ha.subs[ai][0]["data"]["llm_hass_api"].clone()
    }

    #[test]
    fn installed_again_both_integrations_at_the_old_address() {
        for reconfigure in [false, true] {
            let mut ha = FakeHa::new();
            ha.reconfigure = reconfigure;
            let ai = earlier_installation(&mut ha, OLD, OLD_MCP);
            let old = (ha.of_domain("wyoming"), ha.of_domain("mcp"));
            let file = tmp("both-stale");
            let mut st = State::default();
            // The check does not call it fine, and writes nothing.
            let writes = ha.writes;
            let rows = check(&mut ha, &st, &body(), brain);
            assert_eq!(level(&rows, "wyoming").0, Level::Bad, "{rows:?}");
            assert_eq!(level(&rows, "mcp").0, Level::Bad);
            assert_eq!(level(&rows, "satellite").1, "ha_satellite_no_satellite");
            assert!(attention(&rows));
            assert_eq!(ha.writes, writes);

            let rows = run(&mut ha, &mut st, &file, Scope::Missing);
            assert_eq!(wrong(&rows), Vec::<String>::new(), "{reconfigure}");
            assert_eq!(level(&rows, "wyoming").1, "ha_wyoming_moved");
            assert_eq!(level(&rows, "mcp").1, "ha_mcp_moved");
            // One of each, here; Wyoming's changed in place where Home Assistant can.
            let now = (ha.of_domain("wyoming"), ha.of_domain("mcp"));
            assert_eq!((now.0.len(), now.1.len()), (1, 1));
            assert_eq!(now.0 == old.0, reconfigure);
            assert_eq!(st.wyoming_ours, !reconfigure);
            assert_ne!(now.1, old.1);
            assert_eq!(ha.points[&now.0[0]], HERE);
            assert_eq!(ha.points[&now.1[0]], HERE_MCP);
            assert!(!body().presence.is_away());
            // What hangs on them: the agent's tools, the satellite's options.
            assert_eq!(agents_tools(&ha, &ai), json!([mcp_api(&now.1[0])]));
            assert_eq!(ha.current("select.alfred_assistant"), "Alfred");
            assert_eq!(ha.current("select.alfred_vad"), "relaxed");
            assert_eq!(st.satellite, "assist_satellite.alfred", "its name kept");

            // Said once; nothing more to do.
            let mut st = State::load(&file);
            let rows = check(&mut ha, &st, &body(), brain);
            assert_eq!(level(&rows, "wyoming"), (Level::Ok, "ha_wyoming_ok".into()));
            let writes = ha.writes;
            run(&mut ha, &mut st, &file, Scope::Missing);
            assert_eq!(ha.writes, writes);
        }
    }

    #[test]
    fn only_the_tools_at_the_old_address() {
        let mut ha = FakeHa::new();
        let ai = earlier_installation(&mut ha, HERE, OLD_MCP);
        let wyoming = ha.of_domain("wyoming");
        let mut st = State::default();
        let file = tmp("mcp-stale");
        let rows = run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(wrong(&rows), Vec::<String>::new());
        assert_eq!(level(&rows, "mcp").1, "ha_mcp_moved");
        assert_eq!(level(&rows, "wyoming").1, "ha_wyoming_ok");
        assert_eq!(ha.of_domain("wyoming"), wyoming, "not touched");
        assert!(!st.wyoming_ours);
        assert_eq!(ha.of_domain("mcp").len(), 1);
        assert_eq!(agents_tools(&ha, &ai), json!([mcp_api(&st.mcp_entry)]));
    }

    #[test]
    fn a_satellite_added_by_hand_with_a_name_that_no_longer_resolves() {
        for says_why in [false, true] {
            let mut ha = FakeHa::new();
            ha.says_why = says_why;
            ha.add_ai();
            let id = ha.left_behind("wyoming", HERE);
            let file = tmp("hostname");
            let mut st = State::default();
            run(&mut ha, &mut st, &file, Scope::Missing);
            assert_eq!(
                (st.wyoming_entry.as_str(), st.wyoming_ours),
                (id.as_str(), false)
            );
            ha.points.insert(id.clone(), "alfred.example:10700".into());
            ha.start_entry(&id);
            let rows = check(&mut ha, &st, &body(), brain);
            let key = if says_why { "elsewhere" } else { "not_loaded" };
            assert_eq!(
                level(&rows, "wyoming"),
                (Level::Bad, format!("ha_wyoming_{key}"))
            );
            let rows = run(&mut ha, &mut st, &file, Scope::Missing);
            assert_eq!(wrong(&rows), Vec::<String>::new());
            assert_eq!(level(&rows, "wyoming").1, "ha_wyoming_moved");
            assert_eq!(ha.points[&st.wyoming_entry], HERE);
            assert_eq!(ha.of_domain("wyoming").len(), 1);
            assert_eq!(ha.current("select.alfred_assistant"), "Alfred");
        }
    }

    #[test]
    fn the_address_changed_while_everything_still_says_loaded() {
        let mut ha = FakeHa::new();
        let ai = ha.add_ai();
        let file = tmp("lease");
        let mut st = State::default();
        run(&mut ha, &mut st, &file, Scope::Missing);
        for (domain, at) in [("wyoming", OLD), ("mcp", OLD_MCP)] {
            let id = ha.of_domain(domain)[0].clone();
            ha.points.insert(id, at.into());
        }
        (st.wyoming_address, st.mcp_address) = (OLD.into(), OLD_MCP.into());
        ha.connect();
        let rows = check(&mut ha, &st, &body(), brain);
        let old = rows.iter().find(|r| r.id == "wyoming").unwrap();
        assert_eq!(old.key, "ha_wyoming_elsewhere");
        assert_eq!(old.detail(|_| "{address}".into()), OLD);
        assert_eq!(level(&rows, "mcp").1, "ha_mcp_elsewhere");
        let rows = run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(wrong(&rows), Vec::<String>::new());
        assert_eq!(agents_tools(&ha, &ai), json!([mcp_api(&st.mcp_entry)]));
        assert_eq!(
            (ha.of_domain("wyoming").len(), ha.of_domain("mcp").len()),
            (1, 1)
        );
    }

    #[test]
    fn loaded_is_not_connected() {
        let mut ha = FakeHa::new();
        ha.add_ai();
        let file = tmp("not-connected");
        let mut st = State::default();
        run(&mut ha, &mut st, &file, Scope::Missing);
        PRESENCE.with(|p| {
            p.set(false);
            p.backdate(super::super::presence::GRACE);
        });
        let rows = check(&mut ha, &st, &body(), brain);
        assert_eq!(
            level(&rows, "wyoming"),
            (Level::Bad, "ha_wyoming_not_connected".into())
        );
        assert!(attention(&rows));
        // The integration started again connects.
        let (entry, writes) = (st.wyoming_entry.clone(), ha.writes);
        let rows = run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(wrong(&rows), Vec::<String>::new());
        assert_eq!((st.wyoming_entry, ha.writes), (entry, writes), "kept");
    }

    #[test]
    fn switched_off_in_home_assistant_is_the_users() {
        let mut ha = FakeHa::new();
        let file = tmp("muted");
        let mut st = State::default();
        run(&mut ha, &mut st, &file, Scope::Missing);
        let sw = ha
            .states
            .iter_mut()
            .find(|e| e["entity_id"] == "switch.alfred_mute")
            .unwrap();
        sw["state"] = json!("on");
        PRESENCE.with(|p| {
            p.set(false);
            p.backdate(super::super::presence::GRACE);
        });
        let entry = st.wyoming_entry.clone();
        let rows = run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(
            level(&rows, "wyoming"),
            (Level::Bad, "ha_wyoming_muted".into())
        );
        assert_eq!(level(&rows, "satellite").0, Level::Ok);
        assert_eq!(st.wyoming_entry, entry);
    }

    #[test]
    fn another_body_with_the_same_name_keeps_its_integrations() {
        let mut ha = FakeHa::new();
        ha.other_body = Some("192.0.2.99:");
        ha.add_ai();
        let theirs = (
            ha.left_behind("wyoming", OLD),
            ha.left_behind("mcp", OLD_MCP),
        );
        let mut st = State::default();
        let rows = run(&mut ha, &mut st, &tmp("twins"), Scope::Missing);
        assert_eq!(level(&rows, "wyoming").0, Level::Ok, "{rows:?}");
        assert_eq!(ha.points[&theirs.0], OLD);
        assert_eq!(ha.points[&theirs.1], OLD_MCP);
        assert_eq!(ha.points[&st.wyoming_entry], HERE);
        assert_eq!(ha.points[&st.mcp_entry], HERE_MCP);
        assert!(st.wyoming_ours && st.mcp_ours);
        // Unlinked, only its own go.
        unlink(&mut ha, &st, "Alfred");
        assert_eq!(ha.of_domain("mcp"), [theirs.1]);
    }

    /// Installed again at the same address, now with its room in the name: Home Assistant has the
    /// tools' entry of before under `title`, and another body's. (The two entries, the body.)
    fn renamed(ha: &mut FakeHa, title: &'static str) -> (String, String, Body) {
        ha.other_body = Some("192.0.2.77:");
        ha.title = Some("Butler Bedroom");
        let theirs = ha.left_behind("mcp", "http://192.0.2.77:10701/mcp");
        ha.title = Some(title);
        let mine = ha.left_behind("mcp", HERE_MCP);
        ha.title = Some("Alfred Kitchen");
        let b = Body {
            name: "Alfred Kitchen".into(),
            ..body()
        };
        (theirs, mine, b)
    }

    #[test]
    fn the_tools_entry_under_an_earlier_name_is_found_by_what_it_reads() {
        for title in ["Alfred", "Jarvis"] {
            for readings in [0, 1] {
                let mut ha = FakeHa::new();
                let ai = ha.add_ai();
                let (theirs, mine, b) = renamed(&mut ha, title);
                ha.readings = readings;
                let file = tmp("renamed");
                let mut st = State::default();
                let rows = repair(
                    &mut ha,
                    &mut st,
                    &file,
                    &b,
                    brain,
                    Scope::Missing,
                    &mut |_| {},
                )
                .unwrap();
                assert_eq!(wrong(&rows), Vec::<String>::new(), "{title}");
                assert_eq!(level(&rows, "mcp").1, "ha_mcp_ok");
                assert_eq!((&st.mcp_entry, st.mcp_ours), (&mine, false));
                assert_eq!(st.mcp_address, HERE_MCP);
                assert_eq!(agents_tools(&ha, &ai), json!([mcp_api(&mine)]));
                // The likely one first: the other body's is not even reloaded.
                assert_eq!(ha.reloads.contains(&theirs), title == "Jarvis");
                assert_eq!(ha.of_domain("mcp"), [theirs.clone(), mine.clone()]);
                // Known from now on, and left there when unlinked.
                let mut st = State::load(&file);
                ha.reloads.clear();
                let seen = read(&mut ha).unwrap();
                address::mcp(&mut ha, &seen, &mut st, &b, brain).unwrap();
                assert_eq!(ha.reloads, [mine.as_str()]);
                unlink(&mut ha, &st, &b.name);
                assert_eq!(ha.of_domain("mcp"), [theirs, mine]);
            }
        }
    }

    #[test]
    fn a_tools_entry_that_cannot_be_told_is_the_users_to_remove() {
        for disabled in [false, true] {
            let mut ha = FakeHa::new();
            let (theirs, mine, b) = renamed(&mut ha, "Alfred");
            // The brain does not answer; or it does, and the entry is switched off.
            let says: BrainFn = if disabled { brain } else { || None };
            if disabled {
                let e = ha
                    .entries
                    .iter_mut()
                    .find(|e| e["entry_id"] == mine.as_str());
                e.unwrap()["disabled_by"] = json!("user");
            }
            let mut st = State::default();
            let file = tmp("taken");
            let rows = repair(
                &mut ha,
                &mut st,
                &file,
                &b,
                says,
                Scope::Missing,
                &mut |_| {},
            )
            .unwrap();
            assert_eq!(level(&rows, "mcp"), (Level::Bad, "ha_mcp_taken".into()));
            let row = rows.iter().find(|r| r.id == "mcp").unwrap();
            // The ones it may be: not the other body's, when it was tried.
            let names = if disabled {
                "Alfred"
            } else {
                "Alfred, Butler Bedroom"
            };
            assert_eq!(
                row.detail(|_| "{address}: {entries}".into()),
                format!("{HERE_MCP}: {names}")
            );
            assert!(attention(&rows));
            // The page opened again says the same.
            let rows = check(&mut ha, &State::load(&file), &b, brain);
            assert_eq!(level(&rows, "mcp").1, "ha_mcp_taken");
            assert!(st.mcp_entry.is_empty() && !st.mcp_ours);
            assert_eq!(ha.of_domain("mcp"), [theirs.clone(), mine.clone()]);
            assert!(!ha.reloads.contains(&mine));
            assert_eq!(ha.reloads.contains(&theirs), disabled);
            // Removed by hand, as the row says: the next run makes its own.
            ha.remove_entry(&mine);
            let rows = check(&mut ha, &State::load(&file), &b, brain);
            assert_eq!(level(&rows, "mcp").1, "ha_mcp_missing");
            let rows = repair(
                &mut ha,
                &mut st,
                &file,
                &b,
                brain,
                Scope::Missing,
                &mut |_| {},
            )
            .unwrap();
            assert_eq!(level(&rows, "mcp").0, Level::Ok);
            assert!(st.mcp_ours && ha.of_domain("mcp").contains(&theirs));
        }
    }

    fn repaired(ha: &mut FakeHa, st: &mut State, b: &Body, brain: BrainFn) -> Vec<Row> {
        repair(
            ha,
            st,
            &tmp(&b.name.replace(' ', "-")),
            b,
            brain,
            Scope::Missing,
            &mut |_| {},
        )
        .unwrap()
    }

    #[test]
    fn a_tool_called_during_the_search_proves_nothing() {
        // Two in a row, one in each reading of the other body's entry: its server has another name.
        let mut ha = FakeHa::new();
        let (theirs, mine, b) = renamed(&mut ha, "Jarvis");
        ha.servers = Some(HashMap::from([
            (HERE_MCP, ("Alfred Kitchen", "remember")),
            (
                "http://192.0.2.77:10701/mcp",
                ("Butler Bedroom", "remember"),
            ),
        ]));
        // The likely one is the one Home Assistant read under the body's name already.
        let mut st = State::default();
        repaired(&mut ha, &mut st, &b, brain);
        assert_eq!(st.mcp_entry, mine);
        assert!(!ha.reloads.contains(&theirs));
        ha.servers.as_mut().unwrap().remove(HERE_MCP);
        ha.readings = 2;
        let named: BrainFn = || {
            Some(BrainInfo {
                name: "Alfred Kitchen".into(),
                ..brain().unwrap()
            })
        };
        let mut st = State::default();
        repaired(&mut ha, &mut st, &b, named);
        assert_eq!((&st.mcp_entry, ha.readings), (&mine, 0));
        assert!(ha.reloads.contains(&theirs));
        // Home Assistant does not tell, and the tools are read all the time: not known.
        ha.servers = None;
        let busy: BrainFn = || {
            tools_read();
            brain()
        };
        let mut st = State::default();
        let rows = repaired(&mut ha, &mut st, &b, busy);
        assert_eq!(level(&rows, "mcp").1, "ha_mcp_taken");
        assert_eq!(ha.of_domain("mcp"), [theirs, mine]);
    }

    #[test]
    fn another_programs_tools_are_not_reloaded_by_the_search() {
        let mut ha = FakeHa::new();
        let (theirs, mine, b) = renamed(&mut ha, "Jarvis");
        ha.servers = Some(HashMap::from([(
            "http://192.0.2.77:10701/mcp",
            ("Search", "web_search"),
        )]));
        let mut st = State::default();
        repaired(&mut ha, &mut st, &b, brain);
        assert_eq!(st.mcp_entry, mine);
        assert!(!ha.reloads.contains(&theirs));
        // Nor named among the ones to remove.
        let mut st = State::default();
        let rows = repaired(&mut ha, &mut st, &b, || None);
        let row = rows.iter().find(|r| r.id == "mcp").unwrap();
        assert_eq!(row.detail(|_| "{entries}".into()), "Jarvis");
    }

    /// The brain counts in seconds: two readings within one are told apart.
    #[test]
    fn the_search_with_the_real_time() {
        REAL_TIME.with(|r| r.set(true));
        let mut ha = FakeHa::new();
        let (_, mine, b) = renamed(&mut ha, "Jarvis");
        let mut st = State::default();
        repaired(&mut ha, &mut st, &b, brain);
        assert_eq!(st.mcp_entry, mine);
    }

    /// The body's own entry is dead at an old address and one from before is found: the dead one
    /// goes, the found one is not the body's to remove.
    #[test]
    fn an_entry_found_is_not_ours_even_after_one_that_was() {
        let mut ha = FakeHa::new();
        let (theirs, mine, b) = renamed(&mut ha, "Jarvis");
        let dead = ha.left_behind("mcp", OLD_MCP);
        let mut st = State {
            mcp_entry: dead,
            mcp_ours: true,
            mcp_address: OLD_MCP.into(),
            ..Default::default()
        };
        let rows = repaired(&mut ha, &mut st, &b, brain);
        assert_eq!(level(&rows, "mcp").1, "ha_mcp_moved");
        assert_eq!((&st.mcp_entry, st.mcp_ours), (&mine, false));
        assert_eq!(ha.of_domain("mcp"), [theirs, mine]);
    }

    /// Another body with this one's name (no room on either) is off: its entry is not deleted
    /// when this one finds its own under another name.
    #[test]
    fn a_namesake_that_is_off_keeps_its_entry() {
        let mut ha = FakeHa::new();
        ha.other_body = Some("192.0.2.77:");
        let theirs = ha.left_behind("mcp", "http://192.0.2.77:10701/mcp");
        ha.other_body = None;
        ha.title = Some("Jarvis");
        let mine = ha.left_behind("mcp", HERE_MCP);
        ha.title = None;
        let mut st = State::default();
        repaired(&mut ha, &mut st, &body(), brain);
        assert_eq!((&st.mcp_entry, st.mcp_ours), (&mine, false));
        assert_eq!(ha.of_domain("mcp"), [theirs, mine]);
    }

    /// The tools of the agent `name`.
    fn tools_of(ha: &FakeHa, ai: &str, name: &str) -> Value {
        let sub = ha.subs[ai].iter().find(|x| x["title"] == name).unwrap();
        sub["data"]["llm_hass_api"].clone()
    }

    /// New leases: the kitchen's body comes where the bedroom's was, that one goes elsewhere.
    /// Repaired in either order, each has its own tools and only them.
    #[test]
    fn two_bodies_whose_addresses_moved_on() {
        for kitchen_first in [true, false] {
            let mut ha = FakeHa::new();
            let ai = ha.add_ai();
            let at = |name: &str, host: &str| Body {
                name: name.into(),
                host: host.into(),
                ..body()
            };
            let (mut k, mut b) = (State::default(), State::default());
            ha.other_body = Some("192.0.2.99:");
            ha.title = Some("Alfred Kitchen");
            repaired(&mut ha, &mut k, &at("Alfred Kitchen", "192.0.2.99"), brain);
            ha.title = Some("Alfred Bedroom");
            repaired(&mut ha, &mut b, &at("Alfred Bedroom", "192.0.2.7"), brain);

            // LISTED is the body's at 192.0.2.7: the kitchen's from now on.
            ha.other_body = Some("192.0.2.77:");
            let quiet: BrainFn = || {
                Some(BrainInfo {
                    tools_listed_at: 1,
                    ..Default::default()
                })
            };
            for kitchen in [kitchen_first, !kitchen_first] {
                if kitchen {
                    ha.title = Some("Alfred Kitchen");
                    repaired(&mut ha, &mut k, &at("Alfred Kitchen", "192.0.2.7"), brain);
                } else {
                    ha.title = Some("Alfred Bedroom");
                    repaired(&mut ha, &mut b, &at("Alfred Bedroom", "192.0.2.77"), quiet);
                }
            }
            assert_eq!(ha.points[&k.mcp_entry], HERE_MCP, "{kitchen_first}");
            assert_eq!(ha.points[&b.mcp_entry], "http://192.0.2.77:10701/mcp");
            assert_eq!(ha.of_domain("mcp").len(), 2);
            for (st, name) in [(&k, "Alfred Kitchen"), (&b, "Alfred Bedroom")] {
                assert_eq!(
                    tools_of(&ha, &ai, name),
                    json!([mcp_api(&st.mcp_entry)]),
                    "{name}, {kitchen_first}"
                );
            }
        }
    }

    #[test]
    fn the_tools_entry_removed_by_hand_is_made_again_and_given_to_the_agent() {
        let mut ha = FakeHa::new();
        let ai = ha.add_ai();
        let file = tmp("by-hand");
        let mut st = State::default();
        run(&mut ha, &mut st, &file, Scope::Missing);
        ha.remove_entry(&st.mcp_entry.clone());
        let rows = run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(wrong(&rows), Vec::<String>::new());
        assert_eq!(agents_tools(&ha, &ai), json!([mcp_api(&st.mcp_entry)]));
    }

    /// Nothing is searched where the name or the number of entries tells.
    #[test]
    fn the_tools_entry_by_name_or_alone_is_taken_as_before() {
        let mut ha = FakeHa::new();
        let (theirs, mine, b) = renamed(&mut ha, "Alfred");
        let none: BrainFn = || None;
        // Alone, under another name.
        ha.remove_entry(&theirs);
        let mut st = State::default();
        let seen = read(&mut ha).unwrap();
        address::mcp(&mut ha, &seen, &mut st, &b, none).unwrap();
        assert_eq!((&st.mcp_entry, st.mcp_ours), (&mine, false));
        assert!(ha.reloads.is_empty() && st.notes.is_empty());
        // By name, among others.
        let mut ha = FakeHa::new();
        let (theirs, mine, b) = renamed(&mut ha, "Alfred Kitchen");
        let mut st = State::default();
        let seen = read(&mut ha).unwrap();
        address::mcp(&mut ha, &seen, &mut st, &b, none).unwrap();
        assert_eq!((&st.mcp_entry, st.mcp_ours), (&mine, false));
        assert!(!ha.reloads.contains(&theirs) && st.notes.is_empty());
    }

    #[test]
    fn a_body_home_assistant_cannot_reach_stays_red_and_says_so() {
        // Nothing there yet.
        let mut ha = FakeHa::new();
        ha.add_ai();
        ha.body_down = true;
        let file = tmp("down");
        let mut st = State::default();
        let rows = run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(
            level(&rows, "wyoming"),
            (Level::Bad, "ha_wyoming_refused".into())
        );
        assert_eq!(level(&rows, "mcp"), (Level::Bad, "ha_mcp_refused".into()));
        assert!(ha.of_domain("mcp").is_empty() && attention(&rows));
        // Reachable again: the next run makes everything.
        ha.body_down = false;
        let rows = run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(wrong(&rows), Vec::<String>::new());
        // Down again: at the right address, nothing is made or removed.
        ha.body_down = true;
        for id in ha.points.clone().keys() {
            ha.start_entry(id);
        }
        let (writes, n) = (ha.writes, ha.entries.len());
        let rows = run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(level(&rows, "wyoming").1, "ha_wyoming_refused");
        assert_eq!(level(&rows, "mcp").1, "ha_mcp_refused");
        assert_eq!((ha.writes, ha.entries.len()), (writes, n));
    }

    #[test]
    fn not_an_administrator() {
        let mut ha = FakeHa::new();
        ha.admin = false;
        let file = tmp("admin");
        let mut st = State::default();
        let rows = check(&mut ha, &st, &body(), brain);
        assert_eq!(
            level(&rows, "link"),
            (Level::Bad, "ha_link_not_admin".into())
        );
        assert_eq!(
            repair(
                &mut ha,
                &mut st,
                &file,
                &body(),
                brain,
                Scope::Missing,
                &mut |_| {}
            ),
            Err("not_admin".into())
        );
        assert_eq!(ha.writes, 0);
    }

    #[test]
    fn the_agents_instructions() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../characters/alfred");
        let it = agent_prompt(&dir, "it", "Alfred");
        assert!(it.starts_with("Sei Alfred"), "{it}");
        assert!(it.contains("home_control") && !it.contains("<!--"));
        assert!(agent_prompt(&dir, "xx", "Alfred").contains("Tools:"));
        // P3: the memory state of the character, and Home Assistant's people.
        for l in ["en", "it", "nl", "de"] {
            let p = agent_prompt(&dir, l, "Alfred");
            assert!(
                p.contains("{{ state_attr('sensor.alfred_memory', 'text') or '"),
                "{l}: {p}"
            );
            assert!(p.contains("{{ states.person | map(attribute='name') | join(', ') or '"));
            assert!(!p.contains('@') && !p.contains("_memoria"), "{l}");
        }
        // An instructions text of 0.2 is still recognized as the body's.
        let old = "Usa home_control.\n{{ state_attr('sensor.alfred_memoria', 'profile') or 'ancora niente' }}";
        assert!(prompt_is_ours(old, ""));
        let nl = agent_prompt(&dir, "nl", "Alfred");
        assert!(nl.starts_with("Je bent Alfred"), "{nl}");
        assert!(
            nl.contains("Hulpmiddelen:") && nl.contains("home_control") && !nl.contains("<!--")
        );
        let de = agent_prompt(&dir, "de", "Alfred");
        assert!(de.starts_with("Du bist Alfred"), "{de}");
        assert!(de.contains("Werkzeuge:") && de.contains("home_control") && !de.contains("<!--"));
    }

    #[test]
    fn rows_say_it_in_the_language() {
        let r = Row::new("mcp", Level::Ok, "ok").arg("time", "15:02");
        assert_eq!(
            r.detail(|k| format!("[{k}] read at {{time}}")),
            "[ha_mcp_ok] read at 15:02"
        );
        assert_eq!(body().mcp_url(), "http://192.0.2.7:10701/mcp");
        let b = Body {
            host: "2001:db8::7".into(),
            ..body()
        };
        assert_eq!(b.mcp_url(), "http://[2001:db8::7]:10701/mcp");
    }

    #[test]
    fn every_row_has_its_words() {
        let dir = locale::repo_locales();
        for lang in ["it", "en", "nl", "de"] {
            let l = locale::load(&dir, lang).unwrap();
            let src = include_str!("setup.rs");
            let src = &src[..src.find("#[cfg(test)]").unwrap()];
            for id in ROWS {
                assert_ne!(
                    l.text(&format!("ha_row_{id}")),
                    format!("ha_row_{id}"),
                    "{lang} ha_row_{id}"
                );
            }
            // Every Row::new("id", Level::…, "what") in this file, the pipeline's base(…, "what")
            // and the satellite's own options.
            let mut keys: Vec<String> = Vec::new();
            for cap in src.split("Row::new(\"").skip(1) {
                let call = cap.split(')').next().unwrap();
                let parts: Vec<&str> = call.split(", ").collect();
                if let [id, lvl, what] = parts.as_slice()
                    && ROWS.contains(&id.trim_end_matches('"'))
                    && lvl.starts_with("Level::")
                    && what.starts_with('"')
                {
                    keys.push(format!(
                        "ha_{}_{}",
                        id.trim_end_matches('"'),
                        what.trim_matches('"')
                    ));
                }
            }
            for cap in src.split("base(Level::").skip(1) {
                let what = cap.split('"').nth(1).unwrap();
                keys.push(format!("ha_pipeline_{what}"));
            }
            for cap in src.split("=> \"changed_").skip(1) {
                keys.push(format!(
                    "ha_satellite_changed_{}",
                    cap.split('"').next().unwrap()
                ));
            }
            keys.retain(|k| {
                !k.starts_with("ha_satellite_changed_d") && !k.starts_with("ha_satellite_changed_a")
            });
            keys.extend(
                [
                    "ha_vad_changed_default",
                    "ha_vad_changed_aggressive",
                    "ha_vad_changed",
                ]
                .map(String::from),
            );
            // What a run did to an address (address.rs).
            for id in ["wyoming", "mcp"] {
                keys.extend(["moved", "refused"].map(|w| format!("ha_{id}_{w}")));
            }
            assert!(keys.len() > 30, "{keys:?}");
            for key in keys {
                assert_ne!(l.text(&key), key, "{lang}: {key}");
            }
        }
    }
    #[test]
    fn the_openai_voice_and_transcription_are_told_the_language() {
        let mut ha = FakeHa::new();
        let openai = ha.add_provider("openai_conversation", "OpenAI", "openai", true);
        let sub_of = |ha: &FakeHa, e: &str| {
            ha.registry.iter().find(|x| x["entity_id"] == e).unwrap()["config_subentry_id"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let (tts, stt) = (sub_of(&ha, "tts.openai"), sub_of(&ha, "stt.openai"));
        let file = tmp("speech-hints");
        let mut st = State::default();
        let b = Body {
            choice: Choice {
                ai: openai.clone(),
                stt: "stt.openai".into(),
                tts: "tts.openai".into(),
                voice: String::new(),
                ..Default::default()
            },
            ..body()
        };
        let run = |ha: &mut FakeHa, st: &mut State, b: &Body| {
            repair(ha, st, &file, b, brain, Scope::Missing, &mut |_| {}).unwrap();
        };
        run(&mut ha, &mut st, &b);
        assert_eq!(ha.alfred()["tts_engine"], "tts.openai");
        let (tts_hint, stt_hint) = speech_hints("it").unwrap();
        assert_eq!(ha.speech[&tts]["prompt"], tts_hint);
        assert_eq!(
            ha.speech[&stt]["prompt"], stt_hint,
            "the English default replaced"
        );
        assert_eq!(st.tts_hint_written, tts_hint);
        // Nothing to write a second time.
        let writes = ha.writes;
        run(&mut ha, &mut st, &b);
        assert_eq!(ha.writes, writes);
        // The user's own instructions stay.
        ha.speech.get_mut(&tts).unwrap()["prompt"] = json!("Voce calma, lenta.");
        run(&mut ha, &mut st, &b);
        assert_eq!(ha.speech[&tts]["prompt"], "Voce calma, lenta.");
        // English: nothing written.
        let mut ha = FakeHa::new();
        let openai = ha.add_provider("openai_conversation", "OpenAI", "openai", true);
        let mut st = State::default();
        let en = Body {
            language: "en".into(),
            choice: Choice {
                ai: openai,
                stt: "stt.openai".into(),
                tts: "tts.openai".into(),
                voice: String::new(),
                ..Default::default()
            },
            ..body()
        };
        run(&mut ha, &mut st, &en);
        assert!(ha.speech.is_empty());
        assert_eq!(speech_hints("it-IT"), speech_hints("it"));
        assert_eq!(speech_hints("en"), None);
        assert_eq!(speech_hints("nl-NL"), speech_hints("nl"));
        assert!(speech_hints("nl").unwrap().1.contains("Nederlands"));
        assert_eq!(speech_hints("de-DE"), speech_hints("de"));
        assert!(speech_hints("de").unwrap().1.contains("Deutsch"));
    }

    #[test]
    fn the_registry_keeps_enabled_entities_and_the_fields_read() {
        let v = json!([
            {"entity_id": "stt.openai", "config_entry_id": "E", "config_subentry_id": "S",
             "unique_id": "u", "platform": "openai_conversation", "disabled_by": null,
             "name": null, "original_name": "OpenAI STT", "options": {"a": 1}, "labels": []},
            {"entity_id": "sensor.unifi_port_7", "config_entry_id": "U", "platform": "unifi",
             "disabled_by": "integration"},
            {"entity_id": "light.soggiorno", "config_entry_id": "H", "platform": "hue"}
        ]);
        let r = slim_registry(v);
        assert_eq!(r.len(), 2, "the disabled one left out");
        assert_eq!(
            r[0],
            json!({"entity_id": "stt.openai", "config_entry_id": "E", "config_subentry_id": "S",
                   "unique_id": "u", "platform": "openai_conversation", "disabled_by": null})
        );
        assert_eq!(r[1]["entity_id"], "light.soggiorno");
        assert!(slim_registry(json!({"x": 1})).is_empty());
    }

    // ---- "only its own room" (seal.rs) ----

    use seal::Gap;
    use std::sync::Mutex;

    fn gaps(ha: &mut FakeHa, st: &State) -> Vec<Gap> {
        let writes = ha.writes;
        let seal = check_all(ha, st, &body(), brain).2;
        assert_eq!(ha.writes, writes, "a check writes nothing");
        seal.gaps().to_vec()
    }

    /// Set up with an AI: the fake, its state, the AI's entry.
    fn with_ai(name: &str) -> (FakeHa, State, PathBuf, String) {
        let mut ha = FakeHa::new();
        let ai = ha.add_ai();
        let file = tmp(name);
        let mut st = State::default();
        run(&mut ha, &mut st, &file, Scope::Missing);
        (ha, st, file, ai)
    }

    fn set_tools(ha: &mut FakeHa, ai: &str, tools: Value) {
        ha.subs.get_mut(ai).unwrap()[0]["data"]["llm_hass_api"] = tools;
    }

    fn set_pipeline(ha: &mut FakeHa, key: &str, v: Value) {
        let p = ha.pipelines.iter_mut().find(|p| p["name"] == "Alfred");
        p.unwrap()[key] = v;
    }

    fn put_satellite_on(ha: &mut FakeHa, option: &str) {
        ha.ws(json!({"type": "call_service", "service_data":
            {"entity_id": "select.alfred_assistant", "option": option}}))
            .unwrap();
    }

    #[test]
    fn sealed_only_with_nothing_around_the_brain() {
        let (mut ha, st, file, ai) = with_ai("sealed");
        assert_eq!(gaps(&mut ha, &st), []);
        assert!(st.seal.is_sealed(), "a repair says it too");
        assert!(State::load(&file).seal.is_sealed(), "and keeps it");

        // The agent's tools.
        let own = format!("mcp-{}", st.mcp_entry);
        for (tools, gap) in [
            (json!(["assist", own]), Gap::OtherTools),
            (json!([own, "mcp-other"]), Gap::OtherTools),
            (json!(["assist"]), Gap::NoTools),
            (json!([]), Gap::NoTools),
            (Value::Null, Gap::NoTools),
        ] {
            set_tools(&mut ha, &ai, tools.clone());
            assert_eq!(gaps(&mut ha, &st), [gap], "{tools}");
        }
        set_tools(&mut ha, &ai, json!([own]));

        // The pipeline: Home Assistant's agent, its local commands first.
        set_pipeline(&mut ha, "conversation_engine", json!(DEFAULT_AGENT));
        assert_eq!(gaps(&mut ha, &st), [Gap::Pipeline]);
        set_pipeline(&mut ha, "conversation_engine", json!("conversation.alfred"));
        for v in [json!(true), Value::Null] {
            set_pipeline(&mut ha, "prefer_local_intents", v);
            assert_eq!(gaps(&mut ha, &st), [Gap::LocalCommands]);
        }
        set_pipeline(&mut ha, "prefer_local_intents", json!(false));

        // The satellite: on another pipeline, or on a name two pipelines have.
        put_satellite_on(&mut ha, "preferred");
        assert_eq!(gaps(&mut ha, &st), [Gap::Satellite]);
        put_satellite_on(&mut ha, "Alfred");
        let mut twin = ha.pipelines[0].clone();
        twin["id"] = json!("twin");
        twin["name"] = json!("Alfred");
        ha.pipelines.insert(0, twin);
        assert_eq!(gaps(&mut ha, &st), [Gap::Satellite]);
        ha.pipelines.remove(0);
        assert_eq!(gaps(&mut ha, &st), []);

        // Its integration, the tools' one, the AI.
        ha.body_down = true;
        for e in [st.wyoming_entry.clone(), st.mcp_entry.clone()] {
            ha.start_entry(&e);
        }
        let now = gaps(&mut ha, &st);
        assert!(
            now.contains(&Gap::Mcp) && now.contains(&Gap::NotConnected),
            "{now:?}"
        );
        ha.body_down = false;
        for e in [st.wyoming_entry.clone(), st.mcp_entry.clone()] {
            ha.start_entry(&e);
        }
        assert_eq!(gaps(&mut ha, &st), []);
        ha.remove_entry(&ai);
        assert_eq!(gaps(&mut ha, &st), [Gap::NoAi, Gap::Pipeline]);
    }

    /// The voice goes to the satellite that connected last: another entry of the same body.
    #[test]
    fn a_second_satellite_of_the_same_name_on_another_assistant() {
        let (mut ha, st, file, _) = with_ai("seal-namesake");
        let second = ha.id();
        ha.entries.push(
            json!({"entry_id": second, "domain": "wyoming", "title": "Alfred",
            "state": "loaded"}),
        );
        ha.points.insert(second.clone(), HERE.into());
        for (entity, uid, state) in [
            ("assist_satellite.alfred_2", "assist_satellite", "idle"),
            ("select.alfred_2_assistant", "pipeline", "preferred"),
        ] {
            let uid = format!("{second}-{uid}");
            ha.add_entity(&second, None, entity, &uid, json!({"state": state}));
        }
        assert_eq!(gaps(&mut ha, &st), [Gap::Namesake]);

        // With the mode on the page says why nobody answers: red, in the satellite's row.
        let key = |ha: &mut FakeHa, st: &State| level(&check(ha, st, &body(), brain), "satellite");
        assert_eq!(key(&mut ha, &st), (Level::Ok, "ha_satellite_ok".into()));
        std::fs::write(file.with_file_name(crate::room_lock::FILE), "{}").unwrap();
        let mut st = State::load(&file);
        let said = (Level::Bad, "seal_namesake".to_string());
        assert_eq!(key(&mut ha, &st), said);
        let rows = run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(
            level(&rows, "satellite"),
            said,
            "no repair helps: still said"
        );
        let _ = std::fs::remove_dir_all(file.parent().unwrap());

        let select = ha.states.last_mut().unwrap();
        select["state"] = json!("Alfred");
        assert_eq!(gaps(&mut ha, &st), []);
    }

    #[test]
    fn without_an_ai_no_repair_seals() {
        let mut ha = FakeHa::new();
        let mut st = State::default();
        run(&mut ha, &mut st, &tmp("seal-no-ai"), Scope::Seal);
        assert_eq!(st.seal.gaps(), [Gap::NoAi, Gap::Pipeline]);
        assert_eq!(gaps(&mut ha, &st), [Gap::NoAi, Gap::Pipeline]);
    }

    /// The user's changes in Home Assistant: a plain repair keeps them with the mode off, undoes
    /// them with it on; so does the repair before switching it on.
    #[test]
    fn with_only_its_room_a_repair_leaves_the_agent_the_bodys_tools_alone() {
        let (mut ha, mut st, file, ai) = with_ai("seal-repair");
        let own = format!("mcp-{}", st.mcp_entry);
        let spoil = |ha: &mut FakeHa| {
            set_tools(ha, &ai, json!(["assist", own]));
            set_pipeline(ha, "prefer_local_intents", json!(true));
            put_satellite_on(ha, "preferred");
        };
        let tools = |ha: &FakeHa| ha.subs[&ai][0]["data"]["llm_hass_api"].clone();
        let all = [Gap::OtherTools, Gap::LocalCommands, Gap::Satellite];
        spoil(&mut ha);

        let rows = run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(st.seal.gaps(), all);
        assert_eq!(level(&rows, "agent").0, Level::Ok, "as before the mode");
        for row in ["agent", "pipeline", "satellite"] {
            run(&mut ha, &mut st, &file, Scope::Row(row.into()));
        }
        assert_eq!(tools(&ha), json!(["assist", own]), "the user's API kept");
        assert_eq!(st.seal.gaps(), [Gap::OtherTools]);

        spoil(&mut ha);
        run(&mut ha, &mut st, &file, Scope::Seal);
        assert_eq!(tools(&ha), json!([own]));
        assert!(st.seal.is_sealed(), "{:?}", st.seal);
        let writes = ha.writes;
        run(&mut ha, &mut st, &file, Scope::Seal);
        assert_eq!(ha.writes, writes, "nothing to do, nothing written");

        // The mode on: the row says it, and any repair puts it right.
        std::fs::write(file.with_file_name(crate::room_lock::FILE), "{}").unwrap();
        st = State::load(&file);
        assert!(st.room_locked);
        spoil(&mut ha);
        let rows = check(&mut ha, &st, &body(), brain);
        let agent = rows.iter().find(|r| r.id == "agent").unwrap();
        assert_eq!(agent.key, "ha_agent_more_tools");
        assert!(agent.repair);
        let rows = run(&mut ha, &mut st, &file, Scope::Missing);
        assert_eq!(tools(&ha), json!([own]));
        assert!(st.seal.is_sealed(), "{:?}", st.seal);
        assert_eq!(level(&rows, "agent").0, Level::Ok);
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    /// With the mode on, whatever keeps the voice off is red on the page, also where the row
    /// alone finds nothing wrong, or a choice of the user's.
    #[test]
    fn with_only_its_room_every_reason_is_a_red_row() {
        let (mut ha, _, file, ai) = with_ai("seal-rows");
        std::fs::write(file.with_file_name(crate::room_lock::FILE), "{}").unwrap();
        let st = State::load(&file);
        let own = json!([format!("mcp-{}", st.mcp_entry)]);
        let red = |ha: &mut FakeHa| {
            check(ha, &st, &body(), brain)
                .iter()
                .filter(|r| r.level != Level::Ok && r.id != "ai_task")
                .map(|r| (r.level, r.key.clone()))
                .collect::<Vec<_>>()
        };
        let bad = |k: &str| vec![(Level::Bad, k.to_string())];
        assert_eq!(red(&mut ha), []);
        set_tools(&mut ha, &ai, json!(["assist", own[0]]));
        assert_eq!(red(&mut ha), bad("ha_agent_more_tools"));
        set_tools(&mut ha, &ai, own);
        set_pipeline(&mut ha, "prefer_local_intents", Value::Null);
        assert_eq!(red(&mut ha), bad("seal_local_commands"));
        set_pipeline(&mut ha, "prefer_local_intents", json!(false));
        put_satellite_on(&mut ha, "preferred");
        assert_eq!(red(&mut ha), bad("ha_satellite_changed_preferred"));
        put_satellite_on(&mut ha, "Alfred");
        // Not of the voice's way: a choice as always.
        ha.ws(json!({"type": "call_service", "service_data":
            {"entity_id": "select.alfred_vad", "option": "default"}}))
            .unwrap();
        assert_eq!(
            red(&mut ha),
            [(Level::Warn, "ha_vad_changed_default".to_string())]
        );
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    // The thread, with the fake Home Assistant on a real socket.

    /// The fake on this machine's network. The body it knows is at 192.0.2.7: the addresses are
    /// changed on the way, both ways.
    fn on_the_network(ha: Arc<Mutex<FakeHa>>) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for s in l.incoming() {
                let ha = ha.clone();
                std::thread::spawn(move || serve(s.unwrap(), &ha));
            }
        });
        url
    }

    fn serve(mut s: std::net::TcpStream, ha: &Mutex<FakeHa>) -> Option<()> {
        use std::io::{Read, Write};
        fn more(s: &mut std::net::TcpStream, buf: &mut Vec<u8>) -> Option<()> {
            let mut c = [0u8; 4096];
            let n = s.read(&mut c).ok().filter(|n| *n > 0)?;
            buf.extend_from_slice(&c[..n]);
            Some(())
        }
        fn send(s: &mut std::net::TcpStream, v: &Value) -> Option<()> {
            let text = v.to_string().replace("192.0.2.7", "127.0.0.1");
            let mut f = vec![0x81u8, 127];
            f.extend_from_slice(&(text.len() as u64).to_be_bytes());
            f.extend_from_slice(text.as_bytes());
            s.write_all(&f).ok()
        }
        let there = |b: &[u8]| -> Value {
            let text = String::from_utf8_lossy(b).replace("127.0.0.1", "192.0.2.7");
            serde_json::from_str(&text).unwrap_or(Value::Null)
        };
        let mut buf = Vec::new();
        let end = loop {
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
            more(&mut s, &mut buf)?;
        };
        let head = String::from_utf8_lossy(&buf[..end]).to_string();
        buf.drain(..end);
        let mut first = head.split(' ');
        let (method, path) = (first.next()?, first.next()?);
        if path == "/api/websocket" {
            s.write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n")
                .ok()?;
            send(&mut s, &json!({"type": "auth_required"}))?;
            let mut known = false;
            loop {
                let Some(f) = super::super::ws::decode_frame(&buf).ok()? else {
                    more(&mut s, &mut buf)?;
                    continue;
                };
                buf.drain(..f.used);
                if f.opcode != 1 {
                    continue;
                }
                let v = there(&f.payload);
                if !std::mem::replace(&mut known, true) {
                    send(&mut s, &json!({"type": "auth_ok"}))?;
                    continue;
                }
                let id = v["id"].clone();
                let r = ha.lock().unwrap().ws(v);
                let mut out = json!({"id": id, "type": "result", "success": r.is_ok()});
                match r {
                    Ok(r) => out["result"] = r,
                    Err(e) => out["error"] = json!({"code": "failed", "message": e}),
                }
                send(&mut s, &out)?;
            }
        }
        let long = head
            .lines()
            .find_map(|l| l.strip_prefix("Content-Length: "));
        let long: usize = long.map_or(0, |n| n.trim().parse().unwrap());
        while buf.len() < long {
            more(&mut s, &mut buf)?;
        }
        let body = (long > 0).then(|| there(&buf));
        let (status, v) = match ha.lock().unwrap().rest(method, path, body) {
            Ok(r) => r,
            Err(e) => (400, json!({"message": e})),
        };
        let text = v.to_string().replace("192.0.2.7", "127.0.0.1");
        let head = format!(
            "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n",
            text.len()
        );
        s.write_all(format!("{head}{text}").as_bytes()).ok()
    }

    /// With a long-lived token (not linked).
    fn config_on(url: &str, file: &Path, presence: &Presence) -> SetupConfig {
        let dir = file.parent().unwrap();
        std::fs::write(dir.join("token"), "test-token").unwrap();
        SetupConfig {
            url: url.into(),
            auth: Arc::new(Auth::new(url, &dir.join("token"), dir)),
            state_file: file.into(),
            name: "Alfred".into(),
            wyoming_port: 10700,
            mcp_port: 10701,
            prompt: "Sei Alfred.".into(),
            voices: Vec::new(),
            language: "it".into(),
            brain,
            learned: None,
            presence: presence.clone(),
            settings: crate::settings::Settings::in_dir(dir),
        }
    }

    /// The thread as the body starts it.
    fn thread_on(url: &str, file: &Path, presence: &Presence) -> Setup {
        spawn(config_on(url, file, presence), || false).unwrap()
    }

    /// Set up at this machine's address and sealed, and on the network.
    fn sealed_on_the_network(name: &str) -> (Arc<Mutex<FakeHa>>, String, PathBuf, String) {
        let (ha, _, file, ai) = with_ai(name);
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text.replace("192.0.2.7", "127.0.0.1")).unwrap();
        let ha = Arc::new(Mutex::new(ha));
        let url = on_the_network(ha.clone());
        (ha, url, file, ai)
    }

    const LONG: Duration = Duration::from_secs(30);

    /// A real check and a real repair by the thread: the outcome to who asked, to the core, to
    /// the file, and the reason to the screen.
    #[test]
    fn the_threads_outcome_reaches_the_core_and_the_screen() {
        let (ha, url, file, ai) = sealed_on_the_network("seal-net");
        std::fs::write(file.with_file_name(crate::room_lock::FILE), "{}").unwrap();
        let own = format!("mcp-{}", State::load(&file).mcp_entry);
        let presence = Presence::default();
        presence.set(true);
        let setup = thread_on(&url, &file, &presence);

        let seal = setup.check_seal().recv_timeout(LONG).unwrap();
        assert_eq!(seal.gaps(), []);
        assert!(presence.sealed());

        set_tools(&mut ha.lock().unwrap(), &ai, json!(["assist", own]));
        let _ = setup.rx.try_iter().count();
        let seal = setup.check_seal().recv_timeout(LONG).unwrap();
        assert_eq!(seal.gaps(), [Gap::OtherTools]);
        assert!(!presence.sealed());
        assert_eq!(State::load(&file).seal, seal);
        let told: Vec<_> = setup.rx.try_iter().collect();
        assert!(told.contains(&SetupEvent::Attention(true)), "{told:?}");
        assert!(
            told.iter().any(|e| matches!(e, SetupEvent::Rows(rows)
                if level(rows, "agent") == (Level::Bad, "ha_agent_more_tools".into()))),
            "{told:?}"
        );

        let seal = setup.repair_seal().recv_timeout(LONG).unwrap();
        assert_eq!(seal.gaps(), []);
        assert!(presence.sealed());
        let tools = ha.lock().unwrap().subs[&ai][0]["data"]["llm_hass_api"].clone();
        assert_eq!(tools, json!([own]));
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn the_check_of_the_day_whatever_the_date_did() {
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        const DAY: u64 = ByItself::DAY;
        let wall = 1_700_000_000;
        let mut b = ByItself::new(t);
        assert!(!b.is_due(0, at(59), wall));
        assert!(b.is_due(wall, at(60), wall), "at every start");
        b.first_done = true;
        // The last one was another process's.
        assert!(!b.is_due(wall - 10, at(61), wall));
        assert!(b.is_due(wall - DAY, at(61), wall));
        assert!(
            b.is_due(wall + 90 * DAY, at(61), wall),
            "the clock was ahead"
        );
        // This one's: the date went back, or did not move, or the device slept.
        b.last = Some((at(60), wall + 90 * DAY));
        assert!(!b.is_due(0, at(70), wall));
        assert!(!b.is_due(0, at(59 + DAY), wall));
        assert!(b.is_due(0, at(60 + DAY), wall));
        assert!(b.is_due(0, at(70), wall + 91 * DAY));
    }

    /// With a long-lived token, "sealed" is not for ever: checked at start and every day, with
    /// the mode on; with it off nothing is asked of Home Assistant, as always.
    #[test]
    fn with_a_long_lived_token_the_voice_is_checked_every_day() {
        let (ha, url, file, ai) = sealed_on_the_network("seal-token");
        let presence = Presence::default();
        presence.set(true);
        let cfg = config_on(&url, &file, &presence);
        assert!(cfg.auth.has_token() && !cfg.auth.is_linked());
        let own = format!("mcp-{}", State::load(&file).mcp_entry);
        let (ev, told) = channel();
        // Both clocks read once: a second that ended in between would make the day's check early.
        let (t, wall) = (Instant::now(), auth::now_secs());
        let mut unsaved = Unsaved::default();
        let mut by_itself = ByItself::new(t);
        let mut turn = |s: u64| {
            let mut st = State::load(&file);
            unsaved.put_over(&mut st, &file);
            let now = (t + Duration::from_secs(s), wall + s);
            by_itself.turn(&cfg, &mut st, &mut unsaved, &ev, now);
            (State::load(&file).seal, told.try_iter().count() > 0)
        };
        let sealed = Seal::of(vec![]);
        let spoiled = Seal::of(vec![Gap::OtherTools]);

        set_tools(&mut ha.lock().unwrap(), &ai, json!(["assist", own]));
        assert_eq!(turn(61), (sealed.clone(), false), "the mode is off");
        std::fs::write(file.with_file_name(crate::room_lock::FILE), "{}").unwrap();
        assert_eq!(turn(62), (spoiled.clone(), true));
        assert!(!presence.sealed());

        // Put right: seen by the check after a while. Then only once a day.
        set_tools(&mut ha.lock().unwrap(), &ai, json!([own]));
        assert_eq!(turn(63), (spoiled.clone(), false));
        assert_eq!(turn(80), (sealed.clone(), true));
        assert!(presence.sealed());
        set_tools(&mut ha.lock().unwrap(), &ai, json!(["assist", own]));
        assert_eq!(turn(61 + ByItself::DAY), (sealed, false));
        assert_eq!(turn(62 + ByItself::DAY), (spoiled, true));
        assert!(!presence.sealed());
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    /// A check by itself that Home Assistant did not answer: the voice goes off, and the screen
    /// says why; not a word with the mode off.
    #[test]
    fn a_check_by_itself_that_fails_is_said_with_the_mode_on() {
        let file = tmp("seal-silent");
        State {
            configured: true,
            seal: Seal::of(vec![]),
            ..Default::default()
        }
        .save(&file)
        .unwrap();
        let presence = Presence::default();
        let cfg = config_on("http://127.0.0.1:1", &file, &presence);
        let (ev, told) = channel();
        for locked in [false, true] {
            if locked {
                std::fs::write(file.with_file_name(crate::room_lock::FILE), "{}").unwrap();
            }
            let mut st = State::load(&file);
            background(&cfg, &mut st, &mut Unsaved::default(), false, &ev);
            assert!(!presence.sealed() && !State::load(&file).seal.is_sealed());
            let told: Vec<_> = told.try_iter().collect();
            assert_eq!(told.contains(&SetupEvent::Attention(true)), locked);
            let rows = told.iter().find_map(|e| match e {
                SetupEvent::Rows(r) => Some(level(r, "link").0),
                _ => None,
            });
            assert_eq!(rows, locked.then_some(Level::Bad), "{told:?}");
        }
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    /// A model chosen while Home Assistant does not answer was not changed, and that is said; each
    /// run says what it is for.
    #[test]
    fn a_model_chosen_with_home_assistant_away() {
        let file = tmp("model-away");
        let setup = thread_on("http://127.0.0.1:1", &file, &Presence::default());
        let choose = SetupCmd::Choose("model".into(), "m-new".into());
        for (cmd, fails) in [(SetupCmd::Check, false), (choose, true)] {
            setup.tx.send(cmd.clone()).unwrap();
            let mut told = Vec::new();
            while told.last() != Some(&SetupEvent::Busy(false)) {
                told.push(setup.rx.recv_timeout(LONG).unwrap());
            }
            assert_eq!(told[0], SetupEvent::Started(cmd));
            let failed = told.iter().any(
                |e| matches!(e, SetupEvent::Failed(why) if why.starts_with("ha_failed_model\u{1f}")),
            );
            assert_eq!(failed, fails, "{told:?}");
        }
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    /// The repair before the first setup stops to ask for the room: whatever an earlier check
    /// said is not its outcome.
    #[test]
    fn a_repair_that_asks_for_the_room_seals_nothing() {
        let mut ha = FakeHa::new();
        ha.areas = vec![json!({"area_id": "kids_room", "name": "Kids room"})];
        let file = tmp("seal-room");
        State {
            seal: Seal::of(vec![]),
            ..Default::default()
        }
        .save(&file)
        .unwrap();
        let presence = Presence::default();
        presence.set(true);
        let url = on_the_network(Arc::new(Mutex::new(ha)));
        let setup = thread_on(&url, &file, &presence);
        let seal = setup.repair_seal().recv_timeout(LONG).unwrap();
        assert!(!seal.is_sealed());
        let told: Vec<_> = setup.rx.try_iter().collect();
        assert!(told.contains(&SetupEvent::AskRoom), "{told:?}");
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    /// The disk is full or read-only: the file still says "sealed" and is read again twice a
    /// second, the last check does not.
    #[test]
    fn an_outcome_that_cannot_be_saved_holds_all_the_same() {
        let file = tmp("seal-unsaved");
        State {
            configured: true,
            seal: Seal::of(vec![]),
            ..Default::default()
        }
        .save(&file)
        .unwrap();
        // Where the new file is written before it takes the old one's place (root writes
        // through any permission, not through this).
        let blocked = file.with_extension("json.tmp");
        std::fs::create_dir(&blocked).unwrap();
        let presence = Presence::default();
        let setup = thread_on("http://127.0.0.1:1", &file, &presence);
        assert!(!setup.check_seal().recv_timeout(LONG).unwrap().is_sealed());
        assert!(State::load(&file).seal.is_sealed(), "not saved");
        let until = Instant::now() + Duration::from_millis(1600);
        while Instant::now() < until {
            assert!(!presence.sealed());
            std::thread::sleep(Duration::from_millis(10));
        }
        // It can be written again: the next check, with the same outcome, does.
        std::fs::remove_dir(&blocked).unwrap();
        assert!(!setup.check_seal().recv_timeout(LONG).unwrap().is_sealed());
        assert!(!State::load(&file).seal.is_sealed());
        // Another process (`home-companion ha-setup repair`) says otherwise: that one holds.
        let mut st = State::load(&file);
        st.seal = Seal::of(vec![]);
        st.save(&file).unwrap();
        let until = Instant::now() + LONG;
        while !presence.sealed() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(presence.sealed());
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    /// The thread: the last outcome is the core's from the start; a check that cannot reach Home
    /// Assistant answers "not sealed", tells the core and keeps it.
    #[test]
    fn a_check_that_cannot_be_made_is_not_sealed() {
        let file = tmp("seal-thread");
        let dir = file.parent().unwrap().to_path_buf();
        State {
            configured: true,
            seal: Seal::of(vec![]),
            ..Default::default()
        }
        .save(&file)
        .unwrap();
        let presence = Presence::default();
        // Nobody listens there.
        let url = "http://127.0.0.1:1";
        let setup = thread_on(url, &file, &presence);
        let until = Instant::now() + Duration::from_secs(10);
        while !presence.sealed() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(presence.sealed(), "as the last check left it");
        let seal = setup.check_seal().recv_timeout(LONG).unwrap();
        assert_eq!(seal.gaps(), [Gap::Unchecked]);
        assert!(!presence.sealed());
        assert!(!State::load(&file).seal.is_sealed());
        let seal = setup.repair_seal().recv_timeout(LONG).unwrap();
        assert!(!seal.is_sealed());
        let _ = std::fs::remove_dir_all(dir);
    }
}
