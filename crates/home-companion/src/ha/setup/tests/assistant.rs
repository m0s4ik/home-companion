// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! An assistant of the user's on the device, in place of the body's own.

use super::super::other::back_to_own;
use super::*;

impl FakeHa {
    /// An assistant of the user's with an agent of its own under `ai`, with these tools.
    fn add_assistant(&mut self, ai: &str, name: &str, tools: Value) -> String {
        let (sub, id) = (self.id(), self.id());
        let entity = format!("conversation.{}", name.to_lowercase());
        self.subs.entry(ai.into()).or_default().push(json!({
            "subentry_id": sub, "subentry_type": "conversation", "title": name,
            "data": {"name": name, "prompt": "You are a pirate.", "llm_hass_api": tools}}));
        self.add_entity(ai, Some(&sub), &entity, &sub, json!({}));
        let mut p = self.pipelines[0].clone();
        p["id"] = json!(id);
        p["name"] = json!(name);
        p["conversation_engine"] = json!(entity);
        self.pipelines.push(p);
        self.refresh_options();
        id
    }

    fn tools_of(&self, ai: &str, name: &str) -> Value {
        let sub = self.subs[ai].iter().find(|x| x["title"] == name).unwrap();
        sub["data"]["llm_hass_api"].clone()
    }

    fn put_on(&mut self, option: &str) {
        self.ws(json!({"type": "call_service", "service_data":
                {"entity_id": "select.alfred_assistant", "option": option}}))
            .unwrap();
    }

    fn satellite(&self) -> String {
        self.current("select.alfred_assistant")
    }
}

fn fix(ha: &mut FakeHa, st: &mut State, file: &Path, b: &Body, scope: Scope) -> Vec<Row> {
    repair(ha, st, file, b, brain, scope, &mut |_| {}).unwrap()
}

fn all_well(rows: &[Row]) {
    for r in rows {
        assert!(matches!(r.level, Level::Ok | Level::Skipped), "{rows:?}");
    }
}

/// Before the first setup: nothing of the character's is made, and the satellite is on it.
#[test]
fn chosen_before_the_first_setup() {
    let mut ha = FakeHa::new();
    let ai = ha.add_ai();
    let jarvis = ha.add_assistant(&ai, "Jarvis", json!(["assist"]));
    let file = tmp("other-first");
    let (mut st, mut b) = (State::default(), body());
    let c = choices(&mut ha, &st, &b).unwrap();
    let names: Vec<_> = c.assistant.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["", "Home Assistant", "Jarvis"], "first its own");
    assert_eq!(c.current.assistant, "");

    choose(&mut ha, &mut st, &mut b.choice, "assistant", &jarvis).unwrap();
    let pipelines = ha.pipelines.clone();
    let rows = fix(&mut ha, &mut st, &file, &b, Scope::Missing);
    assert_eq!(ha.pipelines, pipelines);
    assert_eq!(ha.subs[&ai].len(), 1, "no agent made");
    assert!(st.agent_sub.is_empty() && st.pipeline.is_empty() && st.configured);
    assert_eq!(ha.satellite(), "Jarvis");
    assert_eq!(ha.current("select.alfred_vad"), "relaxed");
    assert_eq!(
        level(&rows, "satellite"),
        (Level::Ok, "ha_satellite_other_ok".into())
    );
    assert_eq!(
        level(&rows, "pipeline"),
        (Level::Ok, "ha_pipeline_other_ok".into())
    );

    // Its agent has not the body's tools: told, given only with the row's "Repair", beside its own.
    let lacks = (Level::Warn, "ha_agent_other_no_tools".to_string());
    assert_eq!(level(&rows, "agent"), lacks);
    assert!(rows.iter().any(|r| r.id == "agent" && r.repair));
    assert!(!attention(&rows), "a choice, nothing broken");
    fix(&mut ha, &mut st, &file, &b, Scope::Missing);
    assert_eq!(ha.tools_of(&ai, "Jarvis"), json!(["assist"]));
    let rows = fix(&mut ha, &mut st, &file, &b, Scope::Row("agent".into()));
    let ours = format!("mcp-{}", st.mcp_entry);
    assert_eq!(ha.tools_of(&ai, "Jarvis"), json!(["assist", ours]));
    assert_eq!(ha.subs[&ai][0]["data"]["prompt"], "You are a pirate.");
    all_well(&rows);

    // "Unlink": the assistant of the user's stays, and the satellite is where it was.
    assert!(unlink(&mut ha, &st, "Alfred").is_empty());
    assert_eq!(ha.pipelines, pipelines);
    assert_eq!(ha.subs[&ai].len(), 1);
}

/// Afterwards, and back: the character's own agent and pipeline stay as they are meanwhile.
#[test]
fn chosen_afterwards_and_back() {
    let (mut ha, mut st, file, ai) = with_ai("other-later");
    let ours = format!("mcp-{}", st.mcp_entry);
    let jarvis = ha.add_assistant(&ai, "Jarvis", json!([ours]));
    let mut b = body();
    // A newer version's instructions, and an engine chosen, wait for the character's turn.
    b.prompt = "Sei Alfred, nuovo.".into();
    let (pipelines, subs) = (ha.pipelines.clone(), ha.subs.clone());
    pick(&mut ha, &mut st, &file, &mut b, "assistant", &jarvis);
    assert_eq!(ha.satellite(), "Jarvis");
    assert_eq!((&ha.pipelines, &ha.subs), (&pipelines, &subs));
    let writes = ha.writes;
    for _ in 0..2 {
        all_well(&check(&mut ha, &st, &b, brain));
        all_well(&fix(&mut ha, &mut st, &file, &b, Scope::Missing));
    }
    assert_eq!(ha.writes, writes, "nothing more to do");
    let c = choices(&mut ha, &st, &b).unwrap();
    assert_eq!(c.current_of("assistant"), jarvis);
    assert_eq!(c.current_name("assistant"), "Jarvis");
    assert!(c.model.is_none() && c.voice.is_empty());
    assert_eq!(c.speech.unwrap().engine, "tts.cloud");

    // Changed in Home Assistant: the user's, yellow, and back only with "Repair".
    ha.put_on("preferred");
    let rows = fix(&mut ha, &mut st, &file, &b, Scope::Missing);
    let changed = "ha_satellite_other_changed_preferred".to_string();
    assert_eq!(level(&rows, "satellite"), (Level::Warn, changed));
    assert_eq!(ha.satellite(), "preferred");
    fix(&mut ha, &mut st, &file, &b, Scope::Row("satellite".into()));
    assert_eq!(ha.satellite(), "Jarvis");

    // Back: the ones of before, brought up to date.
    pick(&mut ha, &mut st, &file, &mut b, "assistant", "");
    assert_eq!(ha.satellite(), "Alfred");
    assert_eq!(ha.pipelines, pipelines);
    assert_eq!(ha.subs[&ai].len(), 2);
    assert_eq!(ha.subs[&ai][0]["data"]["prompt"], "Sei Alfred, nuovo.");
    assert_eq!(ha.subs[&ai][1]["data"]["prompt"], "You are a pirate.");
    all_well(&check(&mut ha, &st, &b, brain));
}

/// Back to the character's own when it was never made: the normal setup makes it.
#[test]
fn back_to_one_never_made() {
    let mut ha = FakeHa::new();
    let ai = ha.add_ai();
    let file = tmp("other-never");
    let (mut st, mut b) = (State::default(), body());
    pick(&mut ha, &mut st, &file, &mut b, "assistant", "pref");
    assert_eq!(ha.satellite(), "Home Assistant");
    assert!(!ha.subs.contains_key(&ai));
    // Home Assistant's own agent: nowhere to give it tools, so no "Repair".
    let rows = check(&mut ha, &st, &b, brain);
    let agent = rows.iter().find(|r| r.id == "agent").unwrap();
    assert_eq!(
        (agent.key.as_str(), agent.repair),
        ("ha_agent_other_no_tools", false)
    );
    pick(&mut ha, &mut st, &file, &mut b, "assistant", "");
    assert_eq!(ha.satellite(), "Alfred");
    assert_eq!(ha.agents(&ai).len(), 1);
    all_well(&check(&mut ha, &st, &b, brain));
}

/// Deleted in Home Assistant: red, by name, and nothing else put in its place by itself.
#[test]
fn deleted_in_home_assistant() {
    let (mut ha, mut st, file, ai) = with_ai("other-deleted");
    let jarvis = ha.add_assistant(&ai, "Jarvis", json!([]));
    let mut b = body();
    pick(&mut ha, &mut st, &file, &mut b, "assistant", &jarvis);
    ha.ws(json!({"type": "assist_pipeline/pipeline/delete", "pipeline_id": jarvis}))
        .unwrap();
    ha.put_on("preferred");
    for rows in [
        check(&mut ha, &st, &b, brain),
        fix(&mut ha, &mut st, &file, &b, Scope::Missing),
        fix(&mut ha, &mut st, &file, &b, Scope::Row("satellite".into())),
    ] {
        let r = rows.iter().find(|r| r.id == "satellite").unwrap();
        assert_eq!(
            (r.level, r.key.as_str()),
            (Level::Bad, "ha_satellite_other_gone")
        );
        assert_eq!(r.args, [("assistant".to_string(), "Jarvis".to_string())]);
        assert!(attention(&rows));
    }
    assert_eq!(ha.satellite(), "preferred");
    let c = choices(&mut ha, &st, &b).unwrap();
    assert_eq!(c.current_name("assistant"), "Jarvis");
    assert!(c.assistant.iter().all(|p| p.id != jarvis));
    assert!(choose(&mut ha, &mut st, &mut b.choice, "assistant", &jarvis).is_err());
}

/// The satellite knows assistants by name: two of a name are not offered.
#[test]
fn two_of_a_name_are_not_offered() {
    let (mut ha, st, _, ai) = with_ai("other-twins");
    ha.add_assistant(&ai, "Jarvis", json!([]));
    ha.add_assistant(&ai, "Jarvis", json!([]));
    let c = choices(&mut ha, &st, &body()).unwrap();
    let names: Vec<_> = c.assistant.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["", "Home Assistant"]);
}

/// "Only its own room": not with another assistant; its repair goes back to the character's own,
/// and with it on no other may be chosen.
#[test]
fn only_its_own_room_wants_the_bodys_own() {
    let (mut ha, mut st, file, ai) = with_ai("other-seal");
    let ours = format!("mcp-{}", st.mcp_entry);
    let jarvis = ha.add_assistant(&ai, "Jarvis", json!([ours]));
    let mut b = body();
    pick(&mut ha, &mut st, &file, &mut b, "assistant", &jarvis);
    let seal = check_all(&mut ha, &st, &b, brain).2;
    assert_eq!(seal.gaps(), [Gap::OtherAssistant]);
    assert_eq!(st.seal, seal, "a repair says it too");

    assert!(!back_to_own(&mut st, &mut b.choice, &Scope::Missing));
    assert!(back_to_own(&mut st, &mut b.choice, &Scope::Seal));
    assert_eq!(b.choice, Choice::default());
    fix(&mut ha, &mut st, &file, &b, Scope::Seal);
    assert!(st.seal.is_sealed(), "{:?}", st.seal);
    assert_eq!(ha.satellite(), "Alfred");

    st.room_locked = true;
    assert!(choose(&mut ha, &mut st, &mut b.choice, "assistant", &jarvis).is_err());
    assert_eq!(b.choice, Choice::default());
    // A choice written by hand in the settings: any repair goes back.
    b.choice.assistant = jarvis;
    assert!(back_to_own(&mut st, &mut b.choice, &Scope::Missing));
}

/// A state and settings of before: the same rows and the same Home Assistant, and a satellite the
/// user put on another assistant by hand stays yellow until they choose it here.
#[test]
fn an_installation_of_before_is_as_it_was() {
    let (mut ha, st, file, ai) = with_ai("other-before");
    let jarvis = ha.add_assistant(&ai, "Jarvis", json!([]));
    let before = check(&mut ha, &st, &body(), brain);
    let mut old: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    for k in ["applied_assistant", "assistant_name"] {
        assert_eq!(old.as_object_mut().unwrap().remove(k), Some(json!("")));
    }
    std::fs::write(&file, old.to_string()).unwrap();
    let mut st = State::load(&file);
    assert_eq!(check(&mut ha, &st, &body(), brain), before);
    let writes = ha.writes;
    assert_eq!(run(&mut ha, &mut st, &file, Scope::Missing), before);
    assert_eq!(ha.writes, writes);

    ha.put_on("Jarvis");
    let rows = run(&mut ha, &mut st, &file, Scope::Missing);
    assert_eq!(
        level(&rows, "satellite"),
        (Level::Warn, "ha_satellite_changed".into())
    );
    let mut b = body();
    pick(&mut ha, &mut st, &file, &mut b, "assistant", &jarvis);
    let rows = check(&mut ha, &st, &b, brain);
    assert_eq!(level(&rows, "satellite").0, Level::Ok);
}
