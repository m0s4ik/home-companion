// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;

const HOUR: i64 = 3600;

fn ts(s: &str) -> i64 {
    crate::clock::parse_rfc3339(s).unwrap()
}

#[test]
fn near_is_a_few_minutes() {
    let once = |at| Timing::Once { at, offset: HOUR };
    let every = |days, from, second| Timing::Every { days, from, second };
    assert!(once(1000).near(&once(1000 + NEAR)) && once(1000 + NEAR).near(&once(1000)));
    assert!(!once(1000).near(&once(1001 + NEAR)));
    assert!(every(Days::All, 5, 28_800).near(&every(Days::All, 6, 28_860)));
    assert!(!every(Days::All, 5, 28_800).near(&every(Days::All, 5, 32_400)));
    assert!(!every(Days::All, 5, 28_800).near(&every(Days::Weekdays, 5, 28_800)));
    assert!(!every(Days::All, 0, 1000).near(&once(1000)));
}

/// Central European time in 2027: summer time from 28 March to 31 October, 01:00 UTC.
fn cet(t: i64) -> i64 {
    let summer = ts("2027-03-28T01:00:00Z")..ts("2027-10-31T01:00:00Z");
    if summer.contains(&t) { 2 * HOUR } else { HOUR }
}

fn timing(at: &str, repeat: Repeat) -> Timing {
    Timing::new(ts(at), repeat, ts(at) - HOUR, &cet, cet(ts(at))).unwrap()
}

fn blind(t: Timing) -> Later {
    Later {
        id: new_id(1_800_000_000_123, 7),
        name: "Alfred: Blind to 20%".into(),
        entity_ids: vec!["cover.blind".into()],
        service: "set_cover_position".into(),
        data: json!({"position": 20}),
        timing: t,
        room: Some("Kids room".into()),
    }
}

fn edited(v: &Value) -> bool {
    matches!(from_automation(v), Err(Unreadable::Edited { .. }))
}

#[test]
fn the_automation_home_assistant_was_tried_with() {
    let c = blind(timing("2027-01-02T08:00:00+01:00", Repeat::Once));
    assert_eq!(
        to_automation(&c).unwrap(),
        json!({
            "id": "home_companion_later_1800000000123_00000007",
            "alias": "Alfred: Blind to 20%",
            "description": "home-companion; room: Kids room",
            "triggers": [{"trigger": "time", "at": "08:00:00"}],
            "conditions": [{"condition": "template",
                "value_template": "{{ now().strftime('%Y-%m-%d %z') == '2027-01-02 +0100' }}"}],
            "actions": [
                {"action": "cover.set_cover_position",
                 "target": {"entity_id": ["cover.blind"]}, "data": {"position": 20}},
                {"action": "automation.turn_off",
                 "target": {"entity_id": "{{ this.entity_id }}"},
                 "data": {"stop_actions": false}}],
            "mode": "single",
        })
    );
    // Weekly: the day of the week of its first time (2 January 2027 is a Saturday).
    let c = blind(timing("2027-01-02T08:00:00+01:00", Repeat::Weekly));
    let a = to_automation(&c).unwrap();
    assert_eq!(
        a["conditions"],
        json!([
                {"condition": "template",
                 "value_template": "{{ now().strftime('%Y-%m-%d') >= '2027-01-02' }}"},
                {"condition": "time", "weekday": ["sat"]}])
    );
    assert_eq!(a["actions"].as_array().unwrap().len(), 1);
}

#[test]
fn the_first_time_is_the_hour_the_user_said() {
    // Thursday 25 March 2027, 15:00: winter time until Sunday.
    let now = ts("2027-03-25T15:00:00+01:00");
    let first = |when: &str, repeat| first_time(when, repeat, now, &cet);
    let at = |when: &str, repeat| {
        let f = first(when, repeat).unwrap();
        (f.at, f.moved)
    };
    let is = |s: &str, moved| (ts(s), moved);
    // Still to come, with the right offset or none.
    for when in [
        "2027-03-25T21:00:00+01:00",
        "2027-03-25T21:00",
        " 2027-03-25 21:00:00+0100 ",
    ] {
        assert_eq!(
            at(when, Repeat::Once),
            is("2027-03-25T21:00:00+01:00", false),
            "{when}"
        );
    }
    // Past today: the next day that has it.
    for (repeat, next) in [
        (Repeat::Once, "2027-03-26T08:00:00+01:00"),
        (Repeat::Daily, "2027-03-26T08:00:00+01:00"),
        (Repeat::Weekdays, "2027-03-26T08:00:00+01:00"),
        // Eight o'clock in summer time.
        (Repeat::Weekly, "2027-04-01T08:00:00+02:00"),
    ] {
        assert_eq!(
            at("2027-03-25T08:00:00+01:00", repeat),
            is(next, true),
            "{repeat:?}"
        );
    }
    // Next Monday at eight, with the offset of the model's "Now": eight, not nine.
    for when in [
        "2027-03-29T08:00:00+01:00",
        "2027-03-29T08:00:00+02:00",
        "2027-03-29T08:00:00",
    ] {
        assert_eq!(
            at(when, Repeat::Once),
            is("2027-03-29T08:00:00+02:00", false),
            "{when}"
        );
    }
    let no = |when: &str| first(when, Repeat::Once).unwrap_err();
    // UTC is no home's hour here: which one was said?
    assert!(no("2027-03-29T08:00:00Z").contains("+02:00"));
    assert!(no("2027-03-25T21:00:00Z").contains("+01:00"));
    // The hour that is not there, whichever way it is written.
    for when in ["2027-03-28T02:30:00+01:00", "2027-03-28T02:30"] {
        assert!(no(when).contains("skip"), "{when}");
    }
    // The hour that is there twice: the first, or the one asked.
    let october = ts("2027-10-30T12:00:00+02:00");
    for (when, is) in [
        ("2027-10-31T02:30", "2027-10-31T02:30:00+02:00"),
        ("2027-10-31T02:30+02:00", "2027-10-31T02:30:00+02:00"),
        ("2027-10-31T02:30+01:00", "2027-10-31T02:30:00+01:00"),
    ] {
        let f = first_time(when, Repeat::Once, october, &cet).unwrap();
        assert_eq!(f.at, ts(is), "{when}");
    }
    // Just passed: tomorrow is not what "in ten seconds" meant.
    for when in [
        "2027-03-25T15:00:04+01:00",
        "2027-03-25T15:00:00+01:00",
        "2027-03-25T14:51:00+01:00",
    ] {
        assert!(no(when).contains("15:00:00"), "{when}: {}", no(when));
    }
    assert_eq!(
        at("2027-03-25T14:50:00+01:00", Repeat::Once),
        is("2027-03-26T14:50:00+01:00", true)
    );
    assert!(no("2027-03-24T23:00:00+01:00").contains("past"));
    assert!(no("2026-03-25T21:00:00+01:00").contains("past"));
    for when in [
        "",
        "tomorrow at eight",
        "21:00",
        "2027-02-30T08:00:00+01:00",
    ] {
        assert!(no(when).contains("RFC 3339"), "{when}");
    }
    // Today's time was past, and tomorrow the clocks skip it.
    let saturday = ts("2027-03-27T15:00:00+01:00");
    let e = first_time("2027-03-27T02:30:00+01:00", Repeat::Once, saturday, &cet);
    assert!(e.unwrap_err().contains("skip"));
}

#[test]
fn a_moment_for_the_logbook() {
    assert_eq!(
        utc_text(ts("2027-01-02T00:30:00+01:00")),
        "2027-01-01T23:30:00+00:00"
    );
}

#[test]
fn there_and_back_for_every_repeat() {
    for r in ["once", "daily", "weekly", "weekdays", "weekend"] {
        let repeat = Repeat::parse(r).unwrap();
        assert_eq!(repeat.name(), r);
        for at in [
            "2027-01-02T08:00:00+01:00",
            "2027-07-05T23:59:59+02:00",
            "2028-02-29T00:00:00+01:00",
        ] {
            let mut c = blind(timing(at, repeat));
            c.entity_ids.push("cover.blind_2".into());
            let back = from_automation(&to_automation(&c).unwrap()).unwrap();
            assert_eq!(back, c, "{r} {at}");
            assert_eq!(back.timing.repeat(), repeat);
            assert!(back.timing.next(ts(at) - 1, &cet).unwrap() >= ts(at));
        }
    }
    assert_eq!(Repeat::parse("hourly"), None);
    // No room, no data, a zone with a half hour behind UTC.
    let mut c = blind(Timing::Once {
        at: ts("2027-05-01T12:00:00Z"),
        offset: -(3 * HOUR + 1800),
    });
    c.room = None;
    c.service = "close_cover".into();
    c.data = json!({});
    let a = to_automation(&c).unwrap();
    assert_eq!(a["triggers"][0]["at"], "08:30:00");
    assert_eq!(a["description"], "home-companion");
    assert_eq!(from_automation(&a).unwrap(), c);
}

#[test]
fn times_that_are_refused() {
    let now = ts("2027-01-02T08:00:00Z");
    let new = |at| Timing::new(at, Repeat::Once, now, &cet, HOUR);
    assert!(new(now - 1).is_err());
    assert!(new(now + 1).is_err());
    assert!(new(now + MIN_LEAD).is_ok());
    assert!(new(now + 365 * DAY).is_ok());
    assert!(new(now + 400 * DAY).is_err());
    assert!(Timing::new(now + 60, Repeat::Once, now, &|_| 1234, 1234).is_err());
}

/// A device left in UTC, a house in central Europe: "every morning at eight" would be seven.
#[test]
fn a_device_in_another_time_zone_makes_nothing() {
    let utc = |_: i64| 0;
    let at = ts("2027-01-02T08:00:00+01:00");
    for r in ["once", "daily", "weekly", "weekdays", "weekend"] {
        let r = Repeat::parse(r).unwrap();
        let why = Timing::new(at, r, at - HOUR, &utc, HOUR).unwrap_err();
        assert!(why.contains("+00:00") && why.contains("+01:00"), "{why}");
        assert!(Timing::new(at, r, at - HOUR, &cet, HOUR).is_ok());
    }
    // Asked in winter for a summer day: what counts is the offset then.
    let (now, at) = (ts("2027-01-02T08:00:00Z"), ts("2027-07-05T08:00:00+02:00"));
    assert!(Timing::new(at, Repeat::Daily, now, &|_| HOUR, 2 * HOUR).is_err());
    assert!(Timing::new(at, Repeat::Daily, now, &cet, 2 * HOUR).is_ok());
}

#[test]
fn asking_home_assistant_for_its_zone() {
    assert_eq!(
        zone_question(1_800_000_000),
        "{% set t = 1800000000 %}{{ t | timestamp_custom('%z', true) }}"
    );
    for (s, o) in [
        ("+0100", HOUR),
        (" -0330\n", -(3 * HOUR + 1800)),
        ("+0000", 0),
        ("+1400", 14 * HOUR),
    ] {
        assert_eq!(zone_answer(s), Some(o), "{s}");
    }
    for s in [
        "",
        "0100",
        "+01:00",
        "+01000",
        "+2400",
        "+0160",
        "+01è",
        "Europe/Rome",
    ] {
        assert_eq!(zone_answer(s), None, "{s}");
    }
}

#[test]
fn names_are_shown_never_evaluated() {
    let mut c = blind(timing("2027-01-02T08:00:00+01:00", Repeat::Once));
    c.name = "Alfred: {{ states('x') }} \"è\"\n- id: 'x' #!secret \u{202e}\u{1f4a1}".into();
    c.room = Some("{% set x %}\r\nRoom".into());
    let a = to_automation(&c).unwrap();
    assert_eq!(
        a["alias"],
        "Alfred: {{ states('x') }} \"è\" - id: 'x' #!secret \u{1f4a1}"
    );
    assert_eq!(a["description"], "home-companion; room: {% set x %} Room");
    // Nowhere else, and it comes back.
    for k in ["triggers", "conditions", "actions"] {
        let s = a[k].to_string();
        assert!(!s.contains("states(") && !s.contains("set x"), "{s}");
    }
    let back = from_automation(&a).unwrap();
    assert_eq!(to_automation(&back).unwrap(), a);
    c.name = " \n ".into();
    c.room = Some("\t".into());
    let a = to_automation(&c).unwrap();
    assert_eq!(a["alias"], "home-companion");
    assert_eq!(from_automation(&a).unwrap().room, None);
    c.name = "è".repeat(500);
    let a = to_automation(&c).unwrap();
    assert_eq!(a["alias"].as_str().unwrap().chars().count(), 120);
}

#[test]
fn nothing_evaluated_takes_free_text() {
    let ok = blind(timing("2027-01-02T08:00:00+01:00", Repeat::Once));
    let bad = |f: &dyn Fn(&mut Later)| {
        let mut c = ok.clone();
        f(&mut c);
        to_automation(&c).unwrap_err()
    };
    for e in [
        "",
        "all",
        "cover.",
        ".blind",
        "cover.blind.x",
        "cover.Blind",
        "cover.bli nd",
        "cover._blind",
        "cover.blind_",
        "cover.{{ 1 }}",
        "{{ states('cover.x') }}",
        "cover.blind\n",
        "cover.blìnd",
        "light.desk",
        "lock.front_door",
        "automation.other",
    ] {
        bad(&|c| c.entity_ids = vec![e.into()]);
    }
    bad(&|c| c.entity_ids.clear());
    bad(&|c| c.entity_ids.push("cover.blind".into()));
    bad(&|c| c.entity_ids.push("light.desk".into()));
    bad(&|c| c.entity_ids = (0..=MAX_ENTITIES).map(|i| format!("cover.b{i}")).collect());
    for s in [
        "",
        "open",
        "toggle",
        "nope",
        "Open_cover",
        "open_cover ",
        "{{ x }}",
        "cover.open_cover",
    ] {
        bad(&|c| {
            c.service = s.into();
            c.data = json!({});
        });
    }
    for d in [
        json!({}),
        json!(null),
        json!({"position": "{{ 20 }}"}),
        json!({"position": 101}),
        json!({"position": 20, "entity_id": "cover.other"}),
        json!({"position": 20, "{{ x }}": 1}),
    ] {
        bad(&|c| c.data = d.clone());
    }
    for id in [
        "",
        "123",
        "home_companion_later_",
        "home_companion_later_../x",
        "home_companion_later_a b",
    ] {
        bad(&|c| c.id = id.into());
    }
    // Texts and lists of the services that take them.
    let mut light = ok.clone();
    light.entity_ids = vec!["light.desk".into()];
    light.service = "turn_on".into();
    for good in [
        json!({"effect": "Rainbow #2: 'slow'"}),
        json!({"rgb_color": [255, 0, 10], "transition": 2.5}),
    ] {
        light.data = good;
        let a = to_automation(&light).unwrap();
        assert_eq!(from_automation(&a).unwrap(), light);
    }
    for evil in [
        json!({"effect": "{{ x }}"}),
        json!({"effect": "{% x %}"}),
        json!({"effect": "{# x #}"}),
        json!({"effect": "a\nb"}),
        json!({"effect": ""}),
        json!({"effect": "x".repeat(101)}),
        json!({"effect": null}),
        json!({"effect": {"a": 1}}),
        json!({"rgb_color": ["{{ x }}", 0, 0]}),
        json!({"rgb_color": [[1], 0, 0]}),
    ] {
        light.data = evil.clone();
        assert!(to_automation(&light).is_err(), "{evil}");
    }
}

#[test]
fn nothing_that_depends_on_the_state_then() {
    for (e, s) in [
        ("light.desk", "toggle"),
        ("switch.plug", "toggle"),
        ("fan.study", "toggle"),
        ("input_boolean.guests", "toggle"),
        ("media_player.tv", "volume_up"),
        ("media_player.tv", "volume_down"),
        ("media_player.tv", "media_play_pause"),
        ("media_player.tv", "media_next_track"),
        ("media_player.tv", "media_previous_track"),
    ] {
        let mut c = blind(timing("2027-01-02T08:00:00+01:00", Repeat::Once));
        c.entity_ids = vec![e.into()];
        c.data = json!({});
        c.service = "turn_off".into();
        let mut a = to_automation(&c).unwrap();
        // Asked, and written by hand into an automation of ours.
        c.service = s.into();
        let why = to_automation(&c).unwrap_err();
        assert!(why.contains("depends on the state"), "{e} {s}: {why}");
        a["actions"][0]["action"] = json!(format!("{}.{s}", domain_of(e).unwrap()));
        match from_automation(&a) {
            Err(Unreadable::Edited { why: w, .. }) => assert_eq!(w, why),
            other => panic!("{e} {s}: {other:?}"),
        }
    }
}

/// Home Assistant takes any data when an automation is made, and refuses it at the time.
#[test]
fn values_home_assistant_would_refuse_then() {
    let try_ = |e: &str, s: &str, data: Value| {
        let mut c = blind(timing("2027-01-02T08:00:00+01:00", Repeat::Once));
        c.entity_ids = vec![e.into()];
        c.service = s.into();
        c.data = data;
        to_automation(&c)
    };
    for (e, s, good, bad) in [
        (
            "media_player.tv",
            "volume_set",
            json!({"volume_level": 0.3}),
            vec![
                json!({}),
                json!({"volume_level": 5}),
                json!({"volume_level": "0.3"}),
            ],
        ),
        (
            "media_player.tv",
            "volume_mute",
            json!({"is_volume_muted": true}),
            vec![
                json!({"is_volume_muted": "yes"}),
                json!({"is_volume_muted": 1}),
            ],
        ),
        (
            "light.desk",
            "turn_on",
            json!({"brightness": 255, "rgb_color": [255, 0, 10], "transition": 2.5}),
            vec![
                json!({"brightness": 256}),
                json!({"brightness": -1}),
                json!({"transition": "soon"}),
                json!({"transition": -1}),
                json!({"color_temp_kelvin": 0}),
                json!({"color_temp_kelvin": true}),
                json!({"color_name": 3}),
                json!({"rgb_color": [255, 0]}),
                json!({"rgb_color": [255, 0, 10, 0]}),
                json!({"rgb_color": [255, 0, 256]}),
                json!({"rgb_color": 255}),
            ],
        ),
        (
            "climate.study",
            "set_temperature",
            json!({"temperature": 20.5, "hvac_mode": "heat"}),
            vec![
                json!({"temperature": [1, 2]}),
                json!({"temperature": "warm"}),
                json!({"temperature": 20, "hvac_mode": "hot"}),
            ],
        ),
        (
            "input_number.level",
            "set_value",
            json!({"value": -3}),
            vec![json!({"value": "abc"}), json!({"value": false})],
        ),
        (
            "input_select.scene",
            "select_option",
            json!({"option": "Evening"}),
            vec![json!({"option": 3}), json!({"option": true})],
        ),
    ] {
        assert!(try_(e, s, good.clone()).is_ok(), "{s} {good}");
        for b in bad {
            assert!(try_(e, s, b.clone()).is_err(), "{s} {b}");
        }
    }
}

#[test]
fn every_field_has_its_kind() {
    for (domain, services) in crate::house::SERVICES {
        for f in services.iter().flat_map(|(_, fields)| *fields) {
            assert!(FIELDS.iter().any(|(k, _)| k == f), "{domain}: {f}");
        }
    }
}

#[test]
fn times_no_automation_can_have() {
    let once = |at, offset| Timing::Once { at, offset };
    let every = |days, from, second| Timing::Every { days, from, second };
    let at = ts("2027-01-02T08:00:00+01:00");
    for good in [once(at, 0), every(Days::One(6), 20_000, 86_399)] {
        assert_eq!(check(&blind(good)), Ok(()), "{good:?}");
    }
    for bad in [
        once(at, 61),
        once(at, DAY),
        once(at, -DAY),
        once(0, 0),
        once(-at, 0),
        once(i64::MAX, 0),
        every(Days::One(7), 20_000, 0),
        every(Days::One(9), 20_000, 0),
        every(Days::All, 20_000, 86_400),
        every(Days::All, 0, 0),
        every(Days::All, i64::MAX, 0),
    ] {
        assert_eq!(
            to_automation(&blind(bad)),
            Err("when: not a time".into()),
            "{bad:?}"
        );
    }
}

#[test]
fn the_users_automations_are_not_ours() {
    let mut a = to_automation(&blind(timing("2027-01-02T08:00:00+01:00", Repeat::Once))).unwrap();
    for id in [
        json!("1700000000000"),
        json!("my_home_companion_later_1"),
        json!("HOME_COMPANION_LATER_1"),
        // Our prefix, but no id of ours: written by hand. In a URL these would be another path.
        json!("home_companion_later_"),
        json!("home_companion_later_x/../1700000000000"),
        json!("home_companion_later_x?y"),
        json!("home_companion_later_A b"),
        json!(format!("home_companion_later_{}", "1".repeat(41))),
        json!(5),
        Value::Null,
    ] {
        a["id"] = id;
        assert_eq!(from_automation(&a), Err(Unreadable::NotOurs));
    }
    assert_eq!(from_automation(&json!({})), Err(Unreadable::NotOurs));
    assert_eq!(from_automation(&json!("x")), Err(Unreadable::NotOurs));
}

#[test]
fn changed_by_hand() {
    let once = to_automation(&blind(timing("2027-01-02T08:00:00+01:00", Repeat::Once))).unwrap();
    // Still a command: another time, value, name; what the editor adds.
    let mut a = once.clone();
    a["triggers"][0]["at"] = json!("09:30");
    a["alias"] = json!("Blind at half past nine");
    a["actions"][0]["data"]["position"] = json!(40);
    a["actions"][0]["metadata"] = json!({});
    a["actions"][1]["metadata"] = json!({});
    a["actions"][0]["target"]["entity_id"] = json!("cover.blind");
    let c = from_automation(&a).unwrap();
    assert_eq!(c.timing, timing("2027-01-02T09:30:00+01:00", Repeat::Once));
    assert_eq!(c.name, "Blind at half past nine");
    assert_eq!(c.data, json!({"position": 40}));
    // Another description: the room is not known any more.
    a["description"] = json!("mine now");
    assert_eq!(from_automation(&a).unwrap().room, None);

    let change = |path: &str, v: Value| {
        let mut a = once.clone();
        *a.pointer_mut(path).unwrap() = v;
        a
    };
    for (path, v) in [
        ("/triggers", json!([])),
        ("/triggers/0/trigger", json!("sunset")),
        ("/triggers/0/at", json!("input_datetime.x")),
        ("/triggers/0/at", json!("08:00:00Z")),
        ("/triggers/0/at", json!("24:00:00")),
        ("/triggers/0/at", json!(28800)),
        ("/conditions", json!([])),
        ("/conditions/0/value_template", json!("{{ true }}")),
        (
            "/conditions/0/value_template",
            json!("{{ now().strftime('%Y-%m-%d %z') == '2027-02-30 +0100' }}"),
        ),
        (
            "/conditions/0/value_template",
            json!("{{ now().strftime('%Y-%m-%d %z') == '2027-01-02 +0100' or 'a' == 'a' }}"),
        ),
        ("/actions", json!([])),
        ("/actions/0/action", json!("light.turn_on")),
        ("/actions/0/action", json!("cover.toggle")),
        ("/actions/0/target", json!({"area_id": "study"})),
        ("/actions/0/target/entity_id", json!("{{ x }}")),
        ("/actions/0/data/position", json!("{{ x }}")),
        ("/actions/1/data/stop_actions", json!(true)),
        ("/mode", json!("parallel")),
    ] {
        assert!(edited(&change(path, v.clone())), "{path} {v}");
    }
    // A field or a step more.
    for (path, k) in [
        ("", "variables"),
        ("/triggers/0", "weekday"),
        ("/actions/0", "enabled"),
    ] {
        let mut a = once.clone();
        a.pointer_mut(path).unwrap()[k] = json!({"x": 1});
        assert!(edited(&a), "{path} {k}");
    }
    let mut a = once.clone();
    a["actions"]
        .as_array_mut()
        .unwrap()
        .push(json!({"delay": 5}));
    assert_eq!(
        from_automation(&a),
        Err(Unreadable::Edited {
            name: "Alfred: Blind to 20%".into(),
            why: "actions".into()
        })
    );
    // Without its last step a single one would be read as a repeating one: it is not.
    let mut a = once.clone();
    a["actions"].as_array_mut().unwrap().pop();
    assert!(edited(&a));
    // Days that are none of our repeats.
    let mut a =
        to_automation(&blind(timing("2027-01-02T08:00:00+01:00", Repeat::Weekend))).unwrap();
    a["conditions"][1]["weekday"] = json!(["mon", "wed"]);
    assert!(edited(&a));
    a["conditions"][1]["weekday"] = json!("wed");
    let c = from_automation(&a).unwrap();
    assert_eq!(c.timing.repeat(), Repeat::Weekly);
    assert_eq!(
        c.timing.next(ts("2027-01-02T00:00:00Z"), &cet),
        Some(ts("2027-01-06T08:00:00+01:00"))
    );
}

#[test]
fn next_and_last_times() {
    let t = |s: &str| ts(s);
    let d = timing("2027-01-04T08:00:00+01:00", Repeat::Weekdays); // a Monday
    assert_eq!(d.last(t("2027-01-04T07:59:59+01:00"), &cet), None);
    assert_eq!(
        d.next(t("2027-01-01T00:00:00Z"), &cet),
        Some(t("2027-01-04T08:00:00+01:00"))
    );
    let friday = t("2027-01-08T08:00:00+01:00");
    assert_eq!(d.last(friday, &cet), Some(friday));
    assert_eq!(d.next(friday, &cet), Some(friday + 3 * DAY));
    assert_eq!(d.last(friday + 2 * DAY, &cet), Some(friday));
    // Asked for a Monday "at the weekend": from the next Saturday.
    let w = timing("2027-01-04T10:00:00+01:00", Repeat::Weekend);
    assert_eq!(
        w.next(t("2027-01-04T00:00:00Z"), &cet),
        Some(t("2027-01-09T10:00:00+01:00"))
    );
}

#[test]
fn when_the_clocks_change() {
    let t = |s: &str| ts(s);
    // Every day at eight stays at eight.
    let d = timing("2027-03-27T08:00:00+01:00", Repeat::Daily);
    assert_eq!(
        d.next(t("2027-03-27T12:00:00Z"), &cet),
        Some(t("2027-03-28T08:00:00+02:00"))
    );
    // The hour that is skipped: not that day, as Home Assistant does, and not missed.
    let d = timing("2027-03-27T02:30:00+01:00", Repeat::Daily);
    let after = t("2027-03-28T12:00:00+02:00");
    assert_eq!(d.last(after, &cet), Some(t("2027-03-27T02:30:00+01:00")));
    assert_eq!(d.next(after, &cet), Some(t("2027-03-29T02:30:00+02:00")));
    let w = timing("2027-03-21T02:30:00+01:00", Repeat::Weekly);
    assert_eq!(
        w.next(t("2027-03-21T12:00:00Z"), &cet),
        Some(t("2027-04-04T02:30:00+02:00"))
    );
    // The hour that comes twice: a repeating one counts from the first of the two.
    let d = timing("2027-10-30T02:30:00+02:00", Repeat::Daily);
    assert_eq!(
        d.next(t("2027-10-30T12:00:00Z"), &cet),
        Some(t("2027-10-31T02:30:00+02:00"))
    );
    // A single one runs in its own of the two: the date carries the offset.
    let first = blind(timing("2027-10-31T02:30:00+02:00", Repeat::Once));
    let second = blind(timing("2027-10-31T02:30:00+01:00", Repeat::Once));
    let (a, b) = (
        to_automation(&first).unwrap(),
        to_automation(&second).unwrap(),
    );
    assert_eq!(a["triggers"], b["triggers"]);
    assert_ne!(a["conditions"], b["conditions"]);
    assert_eq!(from_automation(&a).unwrap(), first);
    assert_eq!(from_automation(&b).unwrap(), second);
}

#[test]
fn ours_among_the_states() {
    let states = json!([
        {"entity_id": "light.desk", "state": "on", "attributes": {}},
        {"entity_id": "automation.night", "state": "on",
         "attributes": {"id": "1700000000000", "friendly_name": "home_companion_later_1"}},
        {"entity_id": "automation.by_hand", "state": "on",
         "attributes": {"id": "home_companion_later_x/../1700000000000"}},
        {"entity_id": "automation.yaml_only", "state": "on", "attributes": {}},
        {"entity_id": "automation.alfred_blind", "state": "off",
         "attributes": {"id": "home_companion_later_1", "friendly_name": "Alfred: Blind",
            "last_triggered": "2027-01-02T07:00:00.216300+00:00", "current": 0, "mode": "single"}},
        {"entity_id": "automation.alfred_lamp", "state": "on",
         "attributes": {"id": "home_companion_later_2", "friendly_name": "Alfred: Lamp",
            "last_triggered": null, "current": 1}},
    ]);
    let ours = find_ours(&states);
    assert_eq!(ours.len(), 2);
    assert_eq!(ours[0].entity_id, "automation.alfred_blind");
    assert_eq!(ours[0].last_triggered, Some(ts("2027-01-02T07:00:00Z")));
    assert!(!ours[0].armed() && !ours[0].running);
    assert!(ours[1].armed() && ours[1].running);
    assert_eq!(ours[1].last_triggered, None);
    assert!(find_ours(&Value::Null).is_empty());
}

#[test]
fn devices_that_are_gone() {
    let mut c = blind(timing("2027-01-02T08:00:00+01:00", Repeat::Once));
    c.entity_ids.push("cover.blind_2".into());
    let states = json!([
        {"entity_id": "cover.blind", "state": "unavailable", "attributes": {}},
        {"entity_id": "cover.blind_20", "state": "open", "attributes": {}},
    ]);
    assert_eq!(c.missing(&states), ["cover.blind_2"]);
    assert_eq!(c.missing(&json!([])).len(), 2);
    c.entity_ids.pop();
    assert!(c.missing(&states).is_empty());
}

/// As Home Assistant 2026.12 gives them back: `automation/config` answers with the
/// configuration that was posted, its keys in Home Assistant's order.
#[test]
fn read_from_home_assistant() {
    let read = |s: &str| from_automation(&serde_json::from_str(s).unwrap()).unwrap();
    let c = read(
        r#"{"id": "home_companion_later_1800000000123_00000007", "alias": "Alfred: Blind to 20%",
                "description": "home-companion; room: Kids room",
                "triggers": [{"trigger": "time", "at": "08:00:00"}],
                "conditions": [{"condition": "template",
                    "value_template": "{{ now().strftime('%Y-%m-%d %z') == '2027-01-02 +0100' }}"}],
                "actions": [{"action": "cover.set_cover_position",
                        "target": {"entity_id": ["cover.blind"]}, "data": {"position": 20}},
                    {"action": "automation.turn_off",
                        "target": {"entity_id": "{{ this.entity_id }}"},
                        "data": {"stop_actions": false}}],
                "mode": "single"}"#,
    );
    assert_eq!(c, blind(timing("2027-01-02T08:00:00+01:00", Repeat::Once)));
    // Weekly, saved again from the editor: `metadata`, and a text for a list of one.
    let c = read(
        r#"{"id": "home_companion_later_1800000000123_00000007", "alias": "Alfred: Blind to 20%",
                "description": "home-companion; room: Kids room",
                "triggers": [{"trigger": "time", "at": "08:00:00"}],
                "conditions": [{"condition": "template",
                    "value_template": "{{ now().strftime('%Y-%m-%d') >= '2027-01-02' }}"},
                    {"condition": "time", "weekday": "sat"}],
                "actions": [{"action": "cover.set_cover_position", "metadata": {},
                    "target": {"entity_id": "cover.blind"}, "data": {"position": 20}}],
                "mode": "single"}"#,
    );
    assert_eq!(
        c,
        blind(timing("2027-01-02T08:00:00+01:00", Repeat::Weekly))
    );
}

#[test]
fn how_a_single_command_went() {
    let at = ts("2027-01-02T08:00:00+01:00");
    let once = timing("2027-01-02T08:00:00+01:00", Repeat::Once);
    let see = |state: &str, last: Option<i64>| Seen {
        entity_id: "automation.alfred_blind".into(),
        state: state.into(),
        last_triggered: last,
        ..Seen::default()
    };
    let st = |s: &Seen, now| status(&once, s, now, &cet);
    assert_eq!(st(&see("on", None), at - 60), Status::Waiting);
    assert_eq!(st(&see("on", None), at + 30), Status::Waiting);
    assert_eq!(st(&see("on", None), at + GRACE), Status::Missed);
    assert_eq!(st(&see("off", Some(at)), at + 5), Status::Done);
    assert_eq!(st(&see("on", Some(at)), at + 5), Status::Failed);
    assert_eq!(st(&see("off", None), at - 60), Status::SwitchedOff);
    assert_eq!(st(&see("off", None), at + 600), Status::SwitchedOff);
    // Run by hand before its time: done; failed by hand, it still waits.
    assert_eq!(st(&see("off", Some(at - 900)), at - 60), Status::Done);
    assert_eq!(st(&see("on", Some(at - 900)), at - 60), Status::Waiting);
    assert_eq!(st(&see("on", Some(at - 900)), at + 600), Status::Missed);
    for s in ["unavailable", "unknown", ""] {
        assert_eq!(st(&see(s, None), at), Status::Unknown);
    }
    let mut s = see("on", Some(at));
    s.running = true;
    assert_eq!(st(&s, at + 5), Status::Running);
    // Home Assistant crashed after it ran: only the logbook knows.
    let t = at as f64;
    let log = |rows: Value| {
        let mut s = see("on", None);
        s.id = "home_companion_later_1".into();
        s.with_logbook(&rows)
    };
    let started = json!({"entity_id": "automation.alfred_blind", "message": "triggered by time",
            "item_id": "home_companion_later_1", "domain": "automation", "when": t + 0.4});
    let off = json!({"entity_id": "automation.alfred_blind", "state": "off", "when": t + 0.5});
    let on = json!({"entity_id": "automation.alfred_blind", "state": "on", "when": t + 300.0});
    let ran = log(json!([started, off, on]));
    assert_eq!(st(&ran, at + 600), Status::Done);
    assert_eq!(st(&log(json!([started, on])), at + 600), Status::Failed);
    assert_eq!(st(&log(json!([on])), at + 600), Status::Missed);
    assert_eq!(st(&log(Value::Null), at + 600), Status::Missed);
    // An older Home Assistant does not say which automation in `item_id`: the entity does.
    let mut old = started.clone();
    old.as_object_mut().unwrap().remove("item_id");
    assert_eq!(st(&log(json!([old, off, on])), at + 600), Status::Done);
    assert_eq!(st(&log(json!([old])), at + 600), Status::Failed);
    // Under this entity id there was another automation; a note somebody wrote about it.
    let mut before = started.clone();
    before["item_id"] = json!("1700000000000");
    assert_eq!(st(&log(json!([before])), at + 600), Status::Missed);
    let mut note = old.clone();
    note["message"] = json!("was looked at");
    assert_eq!(st(&log(json!([note])), at + 600), Status::Missed);
    // Another automation's rows say nothing.
    let mut other = started.clone();
    other["entity_id"] = json!("automation.night");
    assert_eq!(st(&log(json!([other])), at + 600), Status::Missed);
}

#[test]
fn a_failed_command_switched_off_by_hand_is_not_done() {
    let at = ts("2027-01-02T08:00:00+01:00");
    let once = timing("2027-01-02T08:00:00+01:00", Repeat::Once);
    let went = |state: &str, last: Option<i64>, rows: Value| {
        let s = Seen {
            entity_id: "automation.alfred_blind".into(),
            id: "home_companion_later_1".into(),
            state: state.into(),
            last_triggered: last,
            ..Seen::default()
        };
        status(&once, &s.with_logbook(&rows), at + 2 * HOUR, &cet)
    };
    let started = json!({"entity_id": "automation.alfred_blind", "message": "triggered by time",
            "item_id": "home_companion_later_1", "domain": "automation", "when": at as f64 + 0.4});
    let off = |after: i64| {
        json!({"entity_id": "automation.alfred_blind", "state": "off",
                "when": (at + after) as f64 + 0.5})
    };
    // Refused at eight, switched off by somebody at nine.
    let rows = json!([started, off(HOUR)]);
    assert_eq!(went("off", Some(at), rows.clone()), Status::Failed);
    assert_eq!(went("on", None, rows), Status::Failed);
    // By itself, at once; what comes later (a restart, somebody) changes nothing.
    for rows in [
        json!([started, off(0)]),
        json!([started, off(0), off(HOUR)]),
        json!([off(HOUR), off(0), started]),
        json!([off(-HOUR), started, off(20)]),
    ] {
        assert_eq!(went("off", Some(at), rows.clone()), Status::Done, "{rows}");
        assert_eq!(went("on", None, rows.clone()), Status::Done, "{rows}");
    }
    // Without the logbook the states cannot tell the two apart.
    assert_eq!(went("off", Some(at), Value::Null), Status::Done);
}

#[test]
fn how_a_repeating_command_goes() {
    let at = ts("2027-01-04T08:00:00+01:00");
    let daily = timing("2027-01-04T08:00:00+01:00", Repeat::Daily);
    let st = |state: &str, last: Option<i64>, now| {
        let s = Seen {
            state: state.into(),
            last_triggered: last,
            ..Seen::default()
        };
        status(&daily, &s, now, &cet)
    };
    assert_eq!(st("on", None, at - 60), Status::Waiting);
    assert_eq!(st("on", None, at + 30), Status::Waiting);
    assert_eq!(st("on", None, at + 90), Status::Missed);
    assert_eq!(st("on", Some(at), at + 90), Status::Waiting);
    assert_eq!(st("on", Some(at), at + DAY + 30), Status::Waiting);
    assert_eq!(st("on", Some(at), at + DAY + 90), Status::Missed);
    assert_eq!(st("off", Some(at), at + 90), Status::SwitchedOff);
    assert_eq!(st("unavailable", None, at), Status::Unknown);
}

#[test]
fn dates() {
    for (day, s) in [
        (0, "1970-01-01"),
        (20_762, "2026-11-05"),
        (21_244, "2028-03-01"),
        (21_243, "2028-02-29"),
    ] {
        assert_eq!(date(day), s);
        assert_eq!(ts(&format!("{s}T00:00:00Z")), day * DAY);
    }
    assert_eq!(weekday(20_762), 3, "a Thursday");
    assert_eq!(time(8 * HOUR + 65), "08:01:05");
}
