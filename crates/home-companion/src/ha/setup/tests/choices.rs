// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The AI, the voices and the instructions: what the user chooses and what stays.

use super::*;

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
