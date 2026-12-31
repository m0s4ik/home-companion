// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! "Only its own room": when the brain is sealed, and what a repair leaves alone.

use super::*;

fn gaps(ha: &mut FakeHa, st: &State) -> Vec<Gap> {
    let writes = ha.writes;
    let seal = check_all(ha, st, &body(), brain).2;
    assert_eq!(ha.writes, writes, "a check writes nothing");
    seal.gaps().to_vec()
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
