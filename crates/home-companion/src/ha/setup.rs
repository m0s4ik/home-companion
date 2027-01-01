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
//! | `ai_task` | an AI task entity for the memory jobs | no: the user's; "skipped" without, or with the memory off |
//!
//! The user may choose, on the screen, the AI the agent lives under, the speech-to-text and the
//! voice of the pipeline "<name>" ([`Choice`], in the body's settings): whatever Home Assistant
//! has, listed as it lists them ([`Choices`]). Nothing chosen = the AI the agent already lives
//! under (else the first) and the preferred pipeline's speech-to-text and voice. Choosing another
//! AI moves the agent: a new one under it, the pipeline on it, the old one removed (only when the
//! body made it); an AI with speech-to-text or voice entities of its own preselects them. The
//! voice engine's voices (`tts/engine/voices`) may be chosen too; until one is, a voice engine the
//! body puts in speaks with the character's preferred voice when it has one. The model of the
//! agent is chosen too, from its own form ([`model`]). Or another assistant of Home Assistant's
//! answers on the device, and then none of this is made or changed ([`other`]).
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
mod agent;
mod api;
mod check;
mod choices;
pub mod model;
mod other;
mod repair;
pub mod seal;
mod worker;
pub use choices::{choices, choose, choose_room};
use choices::{choices_asked, choices_of, choose_model, engine_voices, new_name, room_wanted};

use agent::{
    Step, agent_to_date, create_agent, fill, follow_ai_task, has_field, put_back, refresh_prompt,
    refresh_speech, set_only_tools, shown, subentries,
};
pub use agent::{agent_prompt, is_speech_hint, prompt_is_ours, speech_hints};
pub use api::HaApi;
use check::{
    AgentCache, agent_of, agent_settings, engine_fields, entry_state, find_ai, find_mcp,
    find_wyoming, follow_room, has_api, mcp_api, named, pending, read, rooms, rows_of,
    satellite_device, sub_settings, unreachable_rows, voice_to_set,
};
pub use check::{BrainFn, check, check_all, follow_satellite};
use repair::{drop_flow, flow, submit_plain, wait_for};
pub use repair::{entity_registry, repair, slim_registry, unlink};
pub use worker::{Setup, SetupCmd, SetupConfig, SetupEvent, spawn};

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

    /// The locale key of its label: with an assistant of the user's the agent's row is about the
    /// device's tools, not about the character.
    pub fn label_key(&self) -> String {
        let other = self.id == "agent" && self.args.iter().any(|(k, _)| k == "assistant");
        format!("ha_row_{}{}", self.id, if other { "_other" } else { "" })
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
    /// The assistant chosen on the screen as last put on the satellite (empty = the body's own):
    /// once, likewise; and its name, for when it is deleted in Home Assistant.
    pub applied_assistant: String,
    pub assistant_name: String,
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
    /// The body's tools given to agents of the user's: taken off when they are not used here any
    /// more, and with "Unlink" ([`other::settle`]).
    pub tools_given: Vec<other::Given>,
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
    /// The pipeline that answers on the device; empty = the body's own, made for it.
    pub assistant: String,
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
    /// The assistants: first the body's own (no id, no name: the screen has words for it).
    pub assistant: Vec<Pick>,
    /// The name of the one chosen, also when it cannot be chosen any more.
    pub assistant_name: String,
    /// The model of the body's agent (None: no agent, or its form tells nothing of one).
    pub model: Option<Box<model::Model>>,
    /// In use: `voice` empty = the engine's default timbre.
    pub current: Choice,
    /// The pipeline's voice as the reflexes ask for it (None: no pipeline or no voice engine).
    pub speech: Option<Box<super::tts::TtsTarget>>,
}

impl Choices {
    /// The options of one kind ("room", "assistant", "ai", "model", "stt", "tts", "voice").
    pub fn of(&self, kind: &str) -> &[Pick] {
        match kind {
            "room" => &self.room,
            "assistant" => &self.assistant,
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
            "assistant" => &self.current.assistant,
            "ai" => &self.current.ai,
            "model" => self.model.as_ref().map_or("", |m| &m.now),
            "stt" => &self.current.stt,
            "voice" => &self.current.voice,
            _ => &self.current.tts,
        }
    }

    /// The name of what is in use of one kind ("" = none; the assistant: the body's own).
    pub fn current_name(&self, kind: &str) -> String {
        if kind == "assistant" {
            return self.assistant_name.clone();
        }
        let id = self.current_of(kind);
        self.of(kind)
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| id.to_string())
    }
}

/// The kinds of choice, in screen order.
pub const CHOICES: [&str; 7] = ["room", "assistant", "ai", "model", "stt", "tts", "voice"];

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
        crate::keep::write(path, &serde_json::to_string_pretty(self)?, false)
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
    /// Another assistant than the body's own was chosen on the screen ([`other`]).
    fn other(&self) -> bool {
        !self.choice.assistant.is_empty()
    }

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
/// hash, the name its MCP server gives, whether the memory is on. None = the brain does not answer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BrainInfo {
    pub tools_listed_at: u64,
    pub tools_hash: String,
    pub name: String,
    /// The memory is on (the switch of the settings, as the brain has it).
    pub memory: bool,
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

// ---------------------------------------------------------------------------------------------
// Home Assistant for real: one WebSocket connection per run, REST calls beside it.

// ---------------------------------------------------------------------------------------------
// The thread: the UI asks, the rows come back.

#[cfg(test)]
mod tests;
