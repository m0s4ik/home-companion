// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Entries made before: addresses that moved, namesakes, two bodies in a house.

use super::*;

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
        p.backdate(crate::ha::presence::GRACE);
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
        p.backdate(crate::ha::presence::GRACE);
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
