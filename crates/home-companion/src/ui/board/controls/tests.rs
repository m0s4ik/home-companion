// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;
use crate::ha::widgets::LightModes;

fn tile(entity: &str) -> Tile {
    Tile {
        x: 0,
        y: 0,
        w: 1,
        h: 1,
        kind: TileKind::Button,
        entity_id: entity.into(),
        name: String::new(),
        icon: String::new(),
        confirm: None,
        service: None,
        service_data: None,
    }
}

fn st(state: &str) -> State {
    State {
        state: state.into(),
        ..Default::default()
    }
}

fn words() -> BoardWords {
    BoardWords::from_locale(&locale::load(&locale::repo_locales(), "en").unwrap())
}

/// A light that does everything.
fn lamp() -> State {
    State {
        brightness: Some(153.0),
        kelvin: Some(2700.0),
        kelvin_min: Some(2000.0),
        kelvin_max: Some(6500.0),
        light: LightModes {
            dims: true,
            white: true,
            colour: true,
            coloured: false,
        },
        ..st("on")
    }
}

fn call(entity: &str, s: &State, id: &str, arg: i32) -> Option<(String, Value)> {
    control_call(&tile(entity), Some(s), id, arg).map(|c| {
        assert_eq!(c.entity_id, entity);
        assert!(
            allowed(&c.domain, &c.service, entity),
            "{}.{} passes the hub",
            c.domain,
            c.service
        );
        (format!("{}.{}", c.domain, c.service), c.data)
    })
}

fn sent(service: &str, data: Value) -> Option<(String, Value)> {
    Some((service.to_string(), data))
}

#[test]
fn a_lights_controls_are_what_it_can_do() {
    let t = tile("light.desk");
    let ids = |s: &State| offers(&t, Some(s));
    assert_eq!(ids(&lamp()), ["level", "warmth", "colour", "power"]);
    let mut s = lamp();
    s.light.colour = false;
    assert_eq!(ids(&s), ["level", "warmth", "power"], "no colour mode");
    s.light.white = false;
    assert_eq!(ids(&s), ["level", "power"], "no white mode");
    s.light.dims = false;
    s.brightness = None;
    assert_eq!(ids(&s), ["power"], "on and off only");
    let on = json!({});
    assert_eq!(
        call("light.desk", &lamp(), "power", 0),
        sent("homeassistant.toggle", on)
    );
    assert_eq!(
        call("light.desk", &lamp(), "level", 40),
        sent("light.turn_on", json!({"brightness_pct": 40}))
    );
    for (p, k) in [(0, 6500), (100, 2000), (50, 4250), (33, 5020)] {
        assert_eq!(
            call("light.desk", &lamp(), "warmth", p),
            sent("light.turn_on", json!({ "color_temp_kelvin": k })),
            "{p}%"
        );
    }
    assert_eq!(
        call("light.desk", &lamp(), "colour", 3),
        sent("light.turn_on", json!({"hs_color": [120, 100]}))
    );
    for bad in [-1, 8] {
        assert_eq!(call("light.desk", &lamp(), "colour", bad), None);
    }
    assert_eq!(call("light.desk", &s, "colour", 3), None, "not offered");
    assert_eq!(call("light.desk", &lamp(), "open", 0), None);
}

#[test]
fn the_other_domains_controls_and_calls() {
    let none = || json!({});
    let can = |s: State, f: u32| State {
        features: Some(f64::from(f)),
        ..s
    };
    // A fan: its speed when it has one.
    let fan = State {
        percentage: Some(50.0),
        ..st("on")
    };
    assert_eq!(
        offers(&tile("fan.a"), Some(&can(fan.clone(), 49))),
        ["level", "power"]
    );
    assert_eq!(offers(&tile("fan.a"), Some(&can(st("on"), 48))), ["power"]);
    assert_eq!(
        call("fan.a", &fan, "level", 30),
        sent("fan.set_percentage", json!({"percentage": 30}))
    );
    assert_eq!(
        call("fan.a", &fan, "power", 0),
        sent("homeassistant.toggle", none())
    );
    // A player.
    let player = State {
        volume: Some(0.35),
        ..st("playing")
    };
    let all = ["level", "previous", "play", "next"];
    assert_eq!(
        offers(&tile("media_player.a"), Some(&can(player.clone(), 16437))),
        all
    );
    assert_eq!(
        offers(&tile("media_player.a"), Some(&can(player.clone(), 4))),
        ["level"]
    );
    for (id, service) in [
        ("previous", "media_player.media_previous_track"),
        ("play", "media_player.media_play_pause"),
        ("next", "media_player.media_next_track"),
    ] {
        assert_eq!(
            call("media_player.a", &player, id, 0),
            sent(service, none())
        );
    }
    assert_eq!(
        call("media_player.a", &player, "level", 20),
        sent("media_player.volume_set", json!({"volume_level": 0.2}))
    );
    // A cover and a valve.
    let cover = State {
        position: Some(70.0),
        device_class: "shutter".into(),
        ..st("open")
    };
    let all = ["level", "open", "stop", "close"];
    assert_eq!(offers(&tile("cover.a"), Some(&can(cover.clone(), 15))), all);
    assert_eq!(
        offers(&tile("cover.a"), Some(&can(cover.clone(), 3))),
        ["open", "close"],
        "neither stops nor goes to a place"
    );
    for (id, service) in [
        ("open", "cover.open_cover"),
        ("stop", "cover.stop_cover"),
        ("close", "cover.close_cover"),
    ] {
        assert_eq!(call("cover.a", &cover, id, 0), sent(service, none()));
    }
    assert_eq!(
        call("cover.a", &cover, "level", 40),
        sent("cover.set_cover_position", json!({"position": 40}))
    );
    assert_eq!(
        offers(&tile("valve.a"), Some(&st("open"))),
        ["open", "close"]
    );
    assert_eq!(
        call("valve.a", &st("open"), "open", 0),
        sent("valve.open_valve", none())
    );
    assert_eq!(
        call("valve.a", &st("open"), "close", 0),
        sent("valve.close_valve", none())
    );
    assert_eq!(call("valve.a", &st("open"), "stop", 0), None);
    // A number: on its step, within its range.
    let number = State {
        min: Some(5.0),
        max: Some(30.0),
        step: Some(0.1),
        ..st("29.95")
    };
    for (entity, service) in [
        ("number.a", "number.set_value"),
        ("input_number.a", "input_number.set_value"),
    ] {
        assert_eq!(
            offers(&tile(entity), Some(&number)),
            ["less", "level", "more"]
        );
        assert_eq!(
            call(entity, &number, "less", 0),
            sent(service, json!({"value": 29.85}))
        );
        assert_eq!(
            call(entity, &number, "more", 0),
            sent(service, json!({"value": 30.0}))
        );
        assert_eq!(
            call(entity, &number, "level", 0),
            sent(service, json!({"value": 5.0}))
        );
    }
}

#[test]
fn no_controls_where_there_is_nothing_to_do_or_it_is_never_done() {
    let on = st("on");
    for id in [
        "switch.a",
        "input_boolean.a",
        "automation.a",
        "scene.a",
        "script.a",
        "button.a",
        "input_button.a",
        "lock.front",
        "alarm_control_panel.house",
        "cover.garage_door",
        "cover.gate",
    ] {
        assert!(offers(&tile(id), Some(&on)).is_empty(), "{id}");
        for c in ["power", "open", "stop", "level"] {
            assert_eq!(control_call(&tile(id), Some(&on), c, 50), None, "{id} {c}");
        }
    }
    // By its class, whatever it is called.
    let garage = State {
        device_class: "garage".into(),
        ..st("open")
    };
    assert!(offers(&tile("cover.a"), Some(&garage)).is_empty());
    // Not there, not known, or shown as a value.
    assert!(offers(&tile("light.a"), None).is_empty());
    assert!(offers(&tile("light.a"), Some(&st("unavailable"))).is_empty());
    let value = Tile {
        kind: TileKind::Sensor,
        ..tile("number.a")
    };
    assert!(offers(&value, Some(&st("20"))).is_empty());
}

#[test]
fn a_cover_waits_for_its_yes_but_to_stop() {
    for id in ["cover.a", "valve.a"] {
        let confirm = needs_confirm(&tile(id), "", "");
        for c in ["level", "open", "close"] {
            assert!(asks(c, confirm), "{id} {c}");
        }
        assert!(!asks("stop", confirm));
    }
    assert!(!asks("level", needs_confirm(&tile("light.a"), "", "")));
    let sure = Tile {
        confirm: Some(true),
        ..tile("light.a")
    };
    assert!(asks("colour", needs_confirm(&sure, "", "")));
}

#[test]
fn the_sheet_says_what_the_device_is_at() {
    let w = words();
    let c = controls(&tile("light.desk"), Some(&lamp()), &w);
    let get = |id: &str| c.iter().find(|x| x.id == id).unwrap();
    assert_eq!(
        (
            get("level").label.as_str(),
            get("level").value.as_str(),
            get("level").level
        ),
        ("Brightness", "60%", Some(60))
    );
    assert_eq!(
        (get("warmth").value.as_str(), get("warmth").level),
        ("2700 K", Some(84))
    );
    assert_eq!(get("power").label, "Turn off");
    assert!(
        c.iter().filter(|x| x.id == "colour").all(|x| !x.on),
        "a white is on"
    );
    let mut red = lamp();
    red.hue = Some(355.0);
    red.light.coloured = true;
    let c = controls(&tile("light.desk"), Some(&red), &w);
    let on: Vec<i32> = c
        .iter()
        .filter(|x| x.on && x.id == "colour")
        .map(|x| x.arg)
        .collect();
    assert_eq!(on, [0]);
    let off = controls(&tile("light.desk"), Some(&st("off")), &w);
    assert_eq!(off.last().unwrap().label, "Turn on");
}

/// Nothing over anything else, nothing out of the sheet, and it fits the screen with the
/// dialog's icon, title, state and button (362 px).
#[test]
fn the_controls_have_their_places() {
    let w = words();
    let number = State {
        max: Some(30.0),
        ..st("20")
    };
    let cover = State {
        position: Some(1.0),
        ..st("open")
    };
    let player = State {
        volume: Some(0.1),
        ..st("idle")
    };
    for (id, s) in [
        ("light.a", lamp()),
        ("number.a", number),
        ("cover.a", cover),
        ("valve.a", st("open")),
        ("media_player.a", player),
    ] {
        let c = controls(&tile(id), Some(&s), &w);
        let c: Vec<_> = c.into_iter().filter(|c| c.look != Look::Power).collect();
        assert!(
            !c.is_empty() && height(&c) + 362 < 800,
            "{id}: {}",
            height(&c)
        );
        for (i, a) in c.iter().enumerate() {
            assert!(a.x >= 0 && a.x + a.w <= WIDTH, "{id}: {a:?}");
            for b in &c[i + 1..] {
                let apart =
                    a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
                assert!(apart, "{id}: {a:?} over {b:?}");
            }
        }
    }
}

/// What a call does is shown before Home Assistant tells: two quick touches are two steps.
#[test]
fn a_call_is_expected_done() {
    let mut s = State {
        step: Some(0.5),
        ..st("20")
    };
    let t = tile("number.a");
    for want in ["20.5", "21"] {
        let c = control_call(&t, Some(&s), "more", 0).unwrap();
        expect(&mut s, &c);
        assert_eq!(s.state, want);
    }
    let mut l = lamp();
    let t = tile("light.a");
    for (id, arg) in [("level", 25), ("colour", 5)] {
        let c = control_call(&t, Some(&l), id, arg).unwrap();
        expect(&mut l, &c);
    }
    assert_eq!(level_of("light", &l), Some(25));
    assert_eq!((colour_of(&l), warmth_of(&l)), (Some(5), None));
    let c = control_call(&t, Some(&l), "warmth", 100).unwrap();
    expect(&mut l, &c);
    assert_eq!((colour_of(&l), warmth_of(&l)), (None, Some(100)));
}
