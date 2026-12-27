// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! "Only its room": whether the voice reaches the house only through the brain, where the
//! commands on other rooms wait for the PIN. Home Assistant's pipeline is the user's to change,
//! and an agent with Home Assistant's own tools ("Assist"), another agent or its local commands
//! would control everything it exposes without the brain ever hearing of it. So with the mode on
//! the core sends no speech to a pipeline that is not sealed ([`Presence::sealed`]).
//!
//! **Sealed** ([`sealed`], pure, over what a check read) is all of this:
//!
//! - an AI, and under it the body's agent with the brain's tools **and no others**
//!   (`llm_hass_api == ["mcp-<ours>"]`);
//! - the body's pipeline on that agent, Home Assistant's local commands off;
//! - the satellite connected and on that pipeline, and no other satellite of the same name on
//!   another one (the last integration that connects gets the voice);
//! - the MCP integration working.
//!
//! What cannot be read is not sealed. The outcome is kept in the setup's state and holds until
//! the next check: at start and once a day, after every repair, whenever the screen's page asks
//! for one ([`Setup::check_seal`]); with the mode on also when Home Assistant connects again and,
//! while not sealed, every now and then ([`Again`]), so that a check made while Home Assistant
//! was starting does not keep the voice off. With the mode on the setup's rows say what is
//! missing, in red ([`explain`]).
//!
//! [`Presence::sealed`]: crate::ha::presence::Presence::sealed
//! [`Setup::check_seal`]: super::Setup::check_seal

use std::io;
use std::path::Path;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    Body, Level, Row, Seen, State, agent_of, entry_state, find_ai, find_wyoming, has_api, mcp_api,
    named, s,
};

/// The mode's own file, in the body's state directory.
const ROOM_LOCK_FILE: &str = "room-lock.json";

/// "Only its room" is on: its file is there, readable or not. Only a file that certainly is not
/// there is "off".
pub fn room_lock_on(state_dir: &Path) -> bool {
    match std::fs::symlink_metadata(state_dir.join(ROOM_LOCK_FILE)) {
        Ok(_) => true,
        Err(e) => e.kind() != io::ErrorKind::NotFound,
    }
}

/// One thing that keeps the voice from being sealed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gap {
    /// No AI in Home Assistant: its own assistant answers.
    NoAi,
    /// The body's agent is not there.
    Agent,
    /// The agent does not have the brain's tools (or its settings cannot be read).
    NoTools,
    /// The agent has other tools too.
    OtherTools,
    /// The brain's tools: their integration is missing or does not work.
    Mcp,
    /// The body's pipeline is missing or on another agent.
    Pipeline,
    /// Home Assistant tries its own commands before the agent.
    LocalCommands,
    /// Home Assistant is not connected to the satellite: what it uses cannot be told.
    NotConnected,
    /// The satellite uses another pipeline.
    Satellite,
    /// Another satellite of the same name uses another pipeline.
    Namesake,
    /// Not checked yet, or Home Assistant could not be read; also a reason written by a later
    /// version.
    #[serde(other)]
    Unchecked,
}

impl Gap {
    /// Every one, for the words' test.
    pub const ALL: [Gap; 11] = [
        Gap::Unchecked,
        Gap::NoAi,
        Gap::Agent,
        Gap::NoTools,
        Gap::OtherTools,
        Gap::Mcp,
        Gap::Pipeline,
        Gap::LocalCommands,
        Gap::NotConnected,
        Gap::Satellite,
        Gap::Namesake,
    ];

    /// The locale key of its sentence, for the adult at the screen (`{name}` = the character's).
    pub fn key(self) -> &'static str {
        match self {
            Gap::Unchecked => "seal_unchecked",
            Gap::NoAi => "seal_no_ai",
            Gap::Agent => "seal_agent",
            Gap::NoTools => "seal_no_tools",
            Gap::OtherTools => "seal_other_tools",
            Gap::Mcp => "seal_mcp",
            Gap::Pipeline => "seal_pipeline",
            Gap::LocalCommands => "seal_local_commands",
            Gap::NotConnected => "seal_not_connected",
            Gap::Satellite => "seal_satellite",
            Gap::Namesake => "seal_namesake",
        }
    }
}

/// A check's outcome: what is missing, nothing = sealed. Not checked at first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Seal {
    gaps: Vec<Gap>,
}

impl Default for Seal {
    fn default() -> Seal {
        Seal {
            gaps: vec![Gap::Unchecked],
        }
    }
}

impl Seal {
    pub fn of(gaps: Vec<Gap>) -> Seal {
        Seal { gaps }
    }

    pub fn is_sealed(&self) -> bool {
        self.gaps.is_empty()
    }

    /// What is missing, in the order to say it.
    pub fn gaps(&self) -> &[Gap] {
        &self.gaps
    }
}

/// Where the thread sends the outcome of a check asked by the screen.
#[derive(Debug, Clone)]
pub struct SealTo(pub Sender<Seal>);

/// Commands are compared for what they ask, not for who waits.
impl PartialEq for SealTo {
    fn eq(&self, _: &SealTo) -> bool {
        true
    }
}

/// The agent has this LLM API and nothing else.
pub(super) fn only_api(settings: &Value, api: &str) -> bool {
    has_api(settings, api)
        && settings
            .get("llm_hass_api")
            .and_then(Value::as_array)
            .is_none_or(|a| a.iter().all(|v| v.as_str() == Some(api)))
}

/// The outcome of a check: its rows, what it read (`seen`) and the agent's settings (None: not
/// read).
pub(super) fn sealed(
    rows: &[Row],
    seen: &Seen,
    st: &State,
    body: &Body,
    settings: Option<&Value>,
) -> Seal {
    let ok = |id: &str| rows.iter().any(|r| r.id == id && r.level == Level::Ok);
    let mut gaps = Vec::new();

    let agent = agent_of(seen, st, body);
    let ours = mcp_api(&st.mcp_entry);
    match (&agent, settings) {
        (None, _) if find_ai(seen, st, &body.choice.ai).is_none() => gaps.push(Gap::NoAi),
        (None, _) => gaps.push(Gap::Agent),
        (Some(_), Some(v)) if only_api(v, &ours) => {}
        (Some(_), Some(v)) if has_api(v, &ours) => gaps.push(Gap::OtherTools),
        (Some(_), _) => gaps.push(Gap::NoTools),
    }
    if seen.entry(&st.mcp_entry).is_none() || !ok("mcp") {
        gaps.push(Gap::Mcp);
    }

    let pipeline = seen.pipeline(&st.pipeline);
    if pipeline.is_none_or(|p| agent.as_deref() != Some(s(p, "conversation_engine"))) {
        gaps.push(Gap::Pipeline);
    }
    if pipeline.is_some_and(|p| p.get("prefer_local_intents") != Some(&json!(false))) {
        gaps.push(Gap::LocalCommands);
    }

    // The satellites' selects name the pipeline: a name two pipelines have tells nothing.
    let name = pipeline.map_or("", |p| s(p, "name"));
    let named_so = seen.pipelines.iter().filter(|p| s(p, "name") == name);
    if !ok("wyoming") {
        gaps.push(Gap::NotConnected);
    } else if !ok("satellite") || named_so.count() != 1 {
        gaps.push(Gap::Satellite);
    }
    let own = find_wyoming(seen, st, body);
    let elsewhere = named(seen, "wyoming", &body.name)
        .into_iter()
        .filter(|id| Some(id) != own.as_ref())
        .filter(|id| seen.entry(id).is_some_and(|e| entry_state(e) == "loaded"))
        .filter_map(|id| seen.entity_of(&id, "-pipeline"))
        .any(|select| seen.current(&select) != name);
    if elsewhere {
        gaps.push(Gap::Namesake);
    }
    Seal::of(gaps)
}

/// With the mode on, the rows say why the voice is off: the row of each reason red, with its own
/// words if it has some, else with the reason's (what is a choice of the user's otherwise, or
/// nothing wrong at all, keeps the character silent now).
pub(super) fn explain(rows: &mut [Row], seal: &Seal) {
    for gap in seal.gaps() {
        let id = match gap {
            Gap::Unchecked => "link",
            Gap::NoAi => "ai",
            Gap::Agent | Gap::NoTools | Gap::OtherTools => "agent",
            Gap::Mcp => "mcp",
            // Nothing to say of it before there is an agent to bring it to.
            Gap::Pipeline
                if seal
                    .gaps()
                    .iter()
                    .any(|g| matches!(g, Gap::NoAi | Gap::Agent)) =>
            {
                continue;
            }
            Gap::Pipeline | Gap::LocalCommands => "pipeline",
            Gap::NotConnected => "wyoming",
            Gap::Satellite | Gap::Namesake => "satellite",
        };
        let Some(r) = rows.iter_mut().find(|r| r.id == id) else {
            continue;
        };
        // "No voice" is another matter.
        let says_why =
            r.level == Level::Bad || (r.level == Level::Warn && r.key != "ha_pipeline_no_voice");
        if !says_why {
            r.key = gap.key().into();
        }
        r.level = Level::Bad;
    }
}

/// The last outcome while the state's file does not hold it (a full or read-only disk): the
/// file, read again twice a second, would bring the one before back.
#[derive(Debug, Default)]
pub(super) struct Unsaved(Option<(Option<SystemTime>, Seal)>);

impl Unsaved {
    /// Over a state just read, until somebody writes the file.
    pub(super) fn put_over(&mut self, st: &mut State, file: &Path) {
        match &self.0 {
            Some((then, seal)) if *then == written(file) => st.seal = seal.clone(),
            _ => self.0 = None,
        }
    }

    /// The outcome in `st` into the file, unless it is there.
    pub(super) fn save(&mut self, st: &State, file: &Path) {
        self.0 = None;
        if State::load(file).seal == st.seal {
            return;
        }
        if let Err(e) = st.save(file) {
            log::warn!(event = "ha_setup"; "{}: {e}", file.display());
            self.0 = Some((written(file), st.seal.clone()));
        }
    }
}

fn written(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).and_then(|m| m.modified()).ok()
}

/// When to check again by itself, with the mode on: as soon as Home Assistant is connected again
/// (its integration may have been made anew, on another pipeline) and, while not sealed, after
/// 15 s, then at longer and longer times. Never while it is away: no speech goes there.
#[derive(Debug, Default)]
pub(super) struct Again {
    away: bool,
    wait: Duration,
    at: Option<Instant>,
}

impl Again {
    const FIRST: Duration = Duration::from_secs(15);
    const MOST: Duration = Duration::from_secs(30 * 60);

    pub(super) fn due(&mut self, sealed: bool, away: bool, now: Instant) -> bool {
        let back = std::mem::replace(&mut self.away, away) && !away;
        if away || back || sealed {
            self.at = None;
            self.wait = Self::FIRST;
            return back;
        }
        let wait = self.wait.max(Self::FIRST);
        match self.at {
            Some(at) if now < at => false,
            Some(_) => {
                self.wait = (wait * 2).min(Self::MOST);
                self.at = Some(now + self.wait);
                true
            }
            None => {
                self.at = Some(now + wait);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mode_is_on_when_its_file_is_there_whatever_it_holds() {
        let dir = std::env::temp_dir().join(format!("home-companion-seal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!room_lock_on(&dir), "not even the directory");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!room_lock_on(&dir));
        let file = dir.join(ROOM_LOCK_FILE);
        std::fs::write(&file, "not json").unwrap();
        assert!(room_lock_on(&dir));
        std::fs::remove_file(&file).unwrap();
        // Something there that cannot be read as a file, or leads nowhere.
        std::fs::create_dir(&file).unwrap();
        assert!(room_lock_on(&dir));
        std::fs::remove_dir(&file).unwrap();
        std::os::unix::fs::symlink(dir.join("gone"), &file).unwrap();
        assert!(room_lock_on(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nothing_known_is_not_sealed() {
        assert!(!Seal::default().is_sealed());
        // A state file from before, or without the list.
        let st: State = serde_json::from_str("{}").unwrap();
        assert_eq!(st.seal, Seal::default());
        let st: State = serde_json::from_str(r#"{"seal": {}}"#).unwrap();
        assert!(!st.seal.is_sealed());
        // A reason of a later version, after going back to this one: still not sealed, and what
        // the body made in Home Assistant is not forgotten with it.
        let text = r#"{"configured": true, "seal": {"gaps": ["of_tomorrow"]}}"#;
        let st: State = serde_json::from_str(text).unwrap();
        assert!(st.configured && !st.seal.is_sealed());
        // Kept as it was.
        for seal in [Seal::of(vec![]), Seal::of(Gap::ALL.to_vec())] {
            let st = State {
                seal,
                ..Default::default()
            };
            let back: State = serde_json::from_str(&serde_json::to_string(&st).unwrap()).unwrap();
            assert_eq!(back.seal, st.seal);
        }
    }

    #[test]
    fn only_these_tools() {
        let only = |v: Value| only_api(&json!({"llm_hass_api": v}), "mcp-x");
        assert!(only(json!(["mcp-x"])));
        assert!(only(json!("mcp-x")), "the older form, one name");
        assert!(!only(json!(["assist", "mcp-x"])));
        assert!(!only(json!(["mcp-x", 3])));
        assert!(!only(json!(["mcp-y"])));
        assert!(!only(json!([])));
        assert!(!only(json!("assist")));
        assert!(!only(Value::Null));
        assert!(!only_api(&json!({}), "mcp-x"));
    }

    #[test]
    fn checked_again_soon_then_seldom_and_when_home_assistant_is_back() {
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        let mut a = Again::default();
        assert!(!a.due(true, false, t), "sealed: nothing to do");
        // Not sealed: after 15 s, then 30, 60…
        assert!(!a.due(false, false, at(1)));
        assert!(!a.due(false, false, at(15)));
        assert!(a.due(false, false, at(16)));
        assert!(!a.due(false, false, at(17)));
        assert!(!a.due(false, false, at(45)));
        assert!(a.due(false, false, at(46)));
        assert!(!a.due(false, false, at(105)));
        assert!(a.due(false, false, at(106)));
        // Never more than half an hour apart.
        let mut now = 106;
        for _ in 0..20 {
            now += 1800;
            assert!(a.due(false, false, at(now)));
        }
        // Away: never; back: at once, sealed or not, and once.
        assert!(!a.due(false, true, at(now + 4000)));
        assert!(a.due(true, false, at(now + 4001)));
        assert!(!a.due(true, false, at(now + 4002)));
        assert!(!a.due(false, false, at(now + 4003)));
        assert!(a.due(false, false, at(now + 4018)), "from 15 s again");
    }

    #[test]
    fn every_gap_has_its_words() {
        for lang in ["en", "it", "nl", "de"] {
            let l = locale::load(&locale::repo_locales(), lang).unwrap();
            for g in Gap::ALL {
                assert_ne!(l.text(g.key()), g.key(), "{lang}: {}", g.key());
            }
            assert_ne!(l.text("reflex_adult_needed"), "reflex_adult_needed");
            if lang == "en" {
                assert_eq!(l.text("reflex_adult_needed"), crate::core::ADULT_NEEDED);
            }
        }
    }
}
