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

    // "Unlink": the assistant of the user's stays, without the tools that go.
    assert!(unlink(&mut ha, &st, "Alfred").is_empty());
    assert_eq!(ha.tools_of(&ai, "Jarvis"), json!(["assist"]));
    assert!(ha.of_domain("mcp").is_empty());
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
        (agent.key.as_str(), agent.level, agent.repair),
        ("ha_agent_other_cannot", Level::Skipped, false)
    );
    assert_eq!(agent.label_key(), "ha_row_agent_other");
    all_well(&rows);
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

/// Jarvis on the device, the body's tools given to it with "Repair" beside `tools`.
fn with_tools_given(name: &str, tools: Value) -> (FakeHa, State, PathBuf, String, Body) {
    let (mut ha, mut st, file, ai) = with_ai(name);
    let jarvis = ha.add_assistant(&ai, "Jarvis", tools.clone());
    let mut b = body();
    pick(&mut ha, &mut st, &file, &mut b, "assistant", &jarvis);
    assert_eq!(ha.tools_of(&ai, "Jarvis"), tools);
    assert!(st.tools_given.is_empty());
    fix(&mut ha, &mut st, &file, &b, Scope::Row("agent".into()));
    let mut with = tools.as_array().unwrap().clone();
    with.push(json!(mcp_api(&st.mcp_entry)));
    assert_eq!(ha.tools_of(&ai, "Jarvis"), json!(with));
    assert_eq!(st.tools_given.len(), 1);
    assert_eq!(State::load(&file).tools_given, st.tools_given);
    (ha, st, file, ai, b)
}

/// Another one chosen, or the character's own: the tools leave the one that had them, and the new one
/// gets none unasked.
#[test]
fn the_tools_leave_with_the_choice() {
    for own in [false, true] {
        let (mut ha, mut st, file, ai, mut b) =
            with_tools_given(&format!("other-leaves-{own}"), json!(["assist"]));
        let friday = ha.add_assistant(&ai, "Friday", json!(["assist"]));
        let mcp = st.mcp_entry.clone();
        let to = if own { "" } else { &friday };
        pick(&mut ha, &mut st, &file, &mut b, "assistant", to);
        for name in ["Jarvis", "Friday"] {
            assert_eq!(ha.tools_of(&ai, name), json!(["assist"]), "{name}");
        }
        assert_eq!(ha.tools_of(&ai, "Alfred"), json!([mcp_api(&mcp)]));
        assert!(st.tools_given.is_empty() && st.agent_waits.is_empty());
        let writes = ha.writes;
        fix(&mut ha, &mut st, &file, &b, Scope::Missing);
        assert_eq!(ha.writes, writes);
    }
}

/// The MCP entry made again: the agent names the new one, and not the one that is gone.
#[test]
fn the_tools_follow_the_entry_made_again() {
    let (mut ha, mut st, file, ai, b) = with_tools_given("other-remade", json!(["assist"]));
    let old = st.mcp_entry.clone();
    ha.remove_entry(&old);
    all_well(&fix(&mut ha, &mut st, &file, &b, Scope::Missing));
    assert_ne!(st.mcp_entry, old);
    let now = mcp_api(&st.mcp_entry);
    assert_eq!(ha.tools_of(&ai, "Jarvis"), json!(["assist", now]));
    assert_eq!(st.tools_given[0].api, now);
    assert!(unlink(&mut ha, &st, "Alfred").is_empty());
    assert_eq!(ha.tools_of(&ai, "Jarvis"), json!(["assist"]));
}

/// The entry made again, and Home Assistant refuses the change: the old tools' name is kept, so the next
/// try takes them off.
#[test]
fn the_tools_follow_the_entry_also_after_a_refusal() {
    let (mut ha, mut st, file, ai, b) = with_tools_given("other-refused", json!(["assist"]));
    let old = st.mcp_entry.clone();
    ha.remove_entry(&old);
    ha.refuses = true;
    fix(&mut ha, &mut st, &file, &b, Scope::Missing);
    assert_ne!(st.mcp_entry, old);
    assert_eq!(st.tools_given[0].api, mcp_api(&old));
    assert_eq!(State::load(&file).tools_given, st.tools_given);
    ha.refuses = false;
    fix(&mut ha, &mut st, &file, &b, Scope::Missing);
    let now = mcp_api(&st.mcp_entry);
    assert_eq!(ha.tools_of(&ai, "Jarvis"), json!(["assist", now]));
    assert_eq!(st.tools_given[0].api, now);
}

/// "Unlink" takes the tools off before it deletes the body's agent, which is of the same AI: that one
/// loads again then, and would take nothing.
#[test]
fn the_tools_go_before_the_bodys_agent() {
    let (mut ha, st, _, ai, _) = with_tools_given("other-order", json!(["assist"]));
    assert!(st.agent_ours);
    ha.loads_slowly = true;
    assert_eq!(unlink(&mut ha, &st, "Alfred"), Vec::<String>::new());
    assert!(ha.loading.contains(&ai));
    assert_eq!(ha.tools_of(&ai, "Jarvis"), json!(["assist"]));
    assert!(!ha.of_domain("mcp").contains(&st.mcp_entry));
}

/// The body's tools put there by the user: not the body's to take off, not even after "Repair".
#[test]
fn tools_there_already_are_the_users() {
    let (mut ha, mut st, file, ai) = with_ai("other-users");
    let ours = json!([mcp_api(&st.mcp_entry)]);
    let jarvis = ha.add_assistant(&ai, "Jarvis", ours.clone());
    let mut b = body();
    pick(&mut ha, &mut st, &file, &mut b, "assistant", &jarvis);
    fix(&mut ha, &mut st, &file, &b, Scope::Row("agent".into()));
    assert!(st.tools_given.is_empty());
    pick(&mut ha, &mut st, &file, &mut b, "assistant", "");
    assert_eq!(ha.tools_of(&ai, "Jarvis"), ours);
    unlink(&mut ha, &st, "Alfred");
    assert_eq!(ha.tools_of(&ai, "Jarvis"), ours);
}

/// Another server of the agent's is not loaded, so nothing can be written: "Unlink" says it and
/// leaves the tools' entry, and a choice is caught up with later.
#[test]
fn tools_that_cannot_be_taken_off_yet() {
    let (mut ha, mut st, file, ai, mut b) = with_tools_given("other-stuck", json!([]));
    let server = ha.id();
    (ha.entries).push(
        json!({"entry_id": server, "domain": "mcp", "title": "Other",
        "state": "setup_retry"}),
    );
    let all = json!([mcp_api(&st.mcp_entry), mcp_api(&server)]);
    let sub = (ha.subs.get_mut(&ai).unwrap().iter_mut()).find(|x| x["title"] == "Jarvis");
    sub.unwrap()["data"]["llm_hass_api"] = all.clone();

    pick(&mut ha, &mut st, &file, &mut b, "assistant", "");
    assert_eq!(ha.tools_of(&ai, "Jarvis"), all);
    assert_eq!(
        (st.tools_given.len(), st.agent_waits.as_str()),
        (1, "Other")
    );
    let mut unlinked = st.clone();
    unlinked.agent_ours = false;
    let errors = unlink(&mut ha, &unlinked, "Alfred");
    assert!(errors.iter().any(|e| e.contains("Other")), "{errors:?}");
    assert!(ha.of_domain("mcp").contains(&st.mcp_entry));

    ha.set_state(&server, "loaded");
    fix(&mut ha, &mut st, &file, &b, Scope::Missing);
    assert_eq!(ha.tools_of(&ai, "Jarvis"), json!([mcp_api(&server)]));
    assert!(st.tools_given.is_empty() && st.agent_waits.is_empty());
}

/// The body's server not loaded (its brain is away): the agent's form does not show its tools, but the
/// agent still names them.
#[test]
fn the_tools_go_also_while_their_server_is_away() {
    let (mut ha, st, _, ai, _) = with_tools_given("other-away", json!(["assist"]));
    ha.set_state(&st.mcp_entry, "setup_retry");
    assert!(super::super::other::take_all_back(&mut ha, &st).is_empty());
    assert_eq!(ha.tools_of(&ai, "Jarvis"), json!(["assist"]));
}

/// Deleted in Home Assistant, the agent or its whole AI: nothing to take off, no error.
#[test]
fn an_assistant_deleted_with_the_tools() {
    for whole in [false, true] {
        let (mut ha, st, _, ai, _) =
            with_tools_given(&format!("other-gone-{whole}"), json!(["assist"]));
        if whole {
            ha.remove_entry(&ai);
            ha.subs.remove(&ai);
        } else {
            (ha.subs.get_mut(&ai).unwrap()).retain(|x| x["title"] != "Jarvis");
        }
        assert!(super::super::other::take_all_back(&mut ha, &st).is_empty());
    }
}

/// Two devices on one assistant: each puts and takes its own tools, also those at an address that
/// was this one's.
#[test]
fn another_devices_tools_stay() {
    let (mut ha, mut st, file, ai) = with_ai("other-two");
    let second = ha.left_behind("mcp", OLD_MCP);
    ha.set_state(&second, "loaded");
    st.mcp_left = second.clone();
    let jarvis = ha.add_assistant(&ai, "Jarvis", json!([mcp_api(&second)]));
    let mut b = body();
    pick(&mut ha, &mut st, &file, &mut b, "assistant", &jarvis);
    fix(&mut ha, &mut st, &file, &b, Scope::Row("agent".into()));
    let both = json!([mcp_api(&second), mcp_api(&st.mcp_entry)]);
    assert_eq!(ha.tools_of(&ai, "Jarvis"), both);
    pick(&mut ha, &mut st, &file, &mut b, "assistant", "");
    assert_eq!(ha.tools_of(&ai, "Jarvis"), json!([mcp_api(&second)]));
}

/// A pipeline of the user's with the body's own agent: its tools are never taken off.
#[test]
fn the_bodys_own_agent_under_another_pipeline() {
    let (mut ha, mut st, file, ai) = with_ai("other-same");
    let jarvis = ha.add_assistant(&ai, "Jarvis", json!([]));
    let own = (ha
        .pipelines
        .iter()
        .find(|p| p["id"] == st.pipeline.as_str()))
    .unwrap()["conversation_engine"]
        .clone();
    ha.pipelines.last_mut().unwrap()["conversation_engine"] = own;
    let mut b = body();
    pick(&mut ha, &mut st, &file, &mut b, "assistant", &jarvis);
    all_well(&fix(
        &mut ha,
        &mut st,
        &file,
        &b,
        Scope::Row("agent".into()),
    ));
    assert!(st.tools_given.is_empty());
    pick(&mut ha, &mut st, &file, &mut b, "assistant", "");
    assert_eq!(ha.tools_of(&ai, "Alfred"), json!([mcp_api(&st.mcp_entry)]));
}
