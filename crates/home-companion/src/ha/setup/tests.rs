// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

mod assistant;
mod choices;
mod fake_ha;
mod moved;
mod on_the_network;
mod only_its_room;

use super::agent::OPENAI_STT_DEFAULT;
use super::worker::{ByItself, attention, background};
use super::*;
use fake_ha::FakeHa;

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
        memory: true,
    })
}

/// The brain with its memory off: other tools.
fn brain_off() -> Option<BrainInfo> {
    Some(BrainInfo {
        tools_hash: "abd".into(),
        memory: false,
        ..brain()?
    })
}

/// The memory switched off on the screen: Home Assistant reads the tools again, once, and the AI
/// task of the memory is not needed; nothing else of the setup changes.
#[test]
fn the_memory_off() {
    use super::worker::{brain_with_memory, follow_tools};
    let mut ha = FakeHa::new();
    ha.add_ai();
    let file = tmp("memory-off");
    let mut st = State::default();
    let on = run(&mut ha, &mut st, &file, Scope::Missing);
    ha.reloads.clear();
    let wait = Duration::from_secs(20);
    assert!(!follow_tools(&mut ha, &mut st, &brain_with_memory(brain, true, wait)).unwrap());
    assert!(ha.reloads.is_empty());
    let info = brain_with_memory(brain_off, false, wait);
    assert!(follow_tools(&mut ha, &mut st, &info).unwrap());
    assert_eq!(ha.reloads, [st.mcp_entry.as_str()]);
    assert_eq!(st.tools_hash, "abd");
    assert!(!follow_tools(&mut ha, &mut st, &info).unwrap());
    // A brain that does not say it in time, or does not answer.
    let now = Duration::ZERO;
    assert_eq!(brain_with_memory(brain, false, now), brain());
    assert!(!follow_tools(&mut ha, &mut st, &None).unwrap());
    assert_eq!(ha.reloads.len(), 1);
    // A repair has them read anyway; switched while it does, once more.
    run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!((ha.reloads.len(), st.tools_hash.as_str()), (2, "abc"));
    fn touched() -> Option<BrainInfo> {
        let read = LISTED.with(|l| l.get()) != 1_800_000_000;
        if read { brain_off() } else { brain() }
    }
    LISTED.with(|l| l.set(1_800_000_000));
    ha.readings = 1;
    repair(
        &mut ha,
        &mut st,
        &file,
        &body(),
        touched,
        Scope::Missing,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!((ha.reloads.len(), st.tools_hash.as_str()), (4, "abd"));

    let off = check(&mut ha, &st, &body(), brain_off);
    assert_eq!(
        level(&off, "ai_task"),
        (Level::Skipped, "ha_ai_task_off".into())
    );
    for (a, b) in on.iter().zip(&off).filter(|(a, _)| a.id != "ai_task") {
        assert_eq!(a, b);
    }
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
    assert!(nl.contains("Hulpmiddelen:") && nl.contains("home_control") && !nl.contains("<!--"));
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
        let src = concat!(
            include_str!("../setup.rs"),
            include_str!("check.rs"),
            include_str!("choices.rs"),
            include_str!("repair.rs"),
            include_str!("agent.rs"),
        );
        for id in ROWS {
            assert_ne!(
                l.text(&format!("ha_row_{id}")),
                format!("ha_row_{id}"),
                "{lang} ha_row_{id}"
            );
        }
        // Every Row::new("id", Level::…, "what") of the setup, the pipeline's base(…, "what")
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

// The thread, with the fake Home Assistant on a real socket.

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
