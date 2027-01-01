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
    assert!(ids(&s).is_empty(), "on and off only: its tap's");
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
    assert!(offers(&tile("fan.a"), Some(&can(st("on"), 48))).is_empty());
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
            sent(service, json!({"value": 29.9}))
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

fn heating() -> State {
    State {
        target: Some(21.0),
        current: Some(20.3),
        target_min: Some(7.0),
        target_max: Some(30.0),
        target_step: Some(0.5),
        features: Some(385.0),
        ..st("heat")
    }
}

#[test]
fn a_thermostats_target_and_power() {
    let t = tile("climate.a");
    let ids = |s: &State| offers(&t, Some(s));
    assert_eq!(ids(&heating()), ["less", "more", "power"]);
    let target = |s: &State, id| call("climate.a", s, id, 0).map(|(_, d)| d["temperature"].clone());
    assert_eq!(
        call("climate.a", &heating(), "more", 0),
        sent("climate.set_temperature", json!({"temperature": 21.5}))
    );
    assert_eq!(target(&heating(), "less"), Some(json!(20.5)));
    let mut s = heating();
    s.target = Some(29.8);
    assert_eq!(target(&s, "more"), Some(json!(30.0)), "within its range");
    // Without a step of its own: half a degree, one in Fahrenheit.
    s.target_step = None;
    assert_eq!(target(&s, "less"), Some(json!(29.5)));
    (s.target, s.target_min, s.target_max) = (Some(68.0), Some(45.0), Some(95.0));
    assert_eq!(target(&s, "more"), Some(json!(69.0)));
    for (state, service) in [
        ("heat", "climate.turn_off"),
        ("heat_cool", "climate.turn_off"),
        ("off", "climate.turn_on"),
    ] {
        let s = State {
            state: state.into(),
            ..heating()
        };
        assert_eq!(call("climate.a", &s, "power", 0), sent(service, json!({})));
    }
    // Between two temperatures: no single target. One that cannot be switched off: no button.
    let mut s = heating();
    s.target = None;
    assert_eq!(ids(&s), ["power"]);
    s.features = Some(2.0);
    assert!(ids(&s).is_empty());
    // What it says: the target large, the reading under the name.
    let w = words();
    let c = controls(&t, Some(&heating()), &w);
    let v = c.iter().find(|c| c.look == Look::Value).unwrap();
    assert_eq!((v.value.as_str(), v.label.as_str()), ("21°", "Target"));
    assert_eq!(status(&t, Some(&heating()), "x", &w), "Heat · now 20.3°");
    assert_eq!(status(&t, Some(&heating()), &w.failed, &w), "Didn't work");
    let mut s = heating();
    let c = control_call(&t, Some(&s), "more", 0).unwrap();
    expect(&mut s, &c);
    assert_eq!(target(&s, "more"), Some(json!(22.0)), "two quick touches");
}

/// − and + go to the scale's own steps, and nowhere past its ends.
#[test]
fn a_step_lands_on_the_scale() {
    let number = |v: &str, min: f64, max: f64, step: f64| State {
        min: Some(min),
        max: Some(max),
        step: Some(step),
        ..st(v)
    };
    let to = |s: &State, id| call("number.a", s, id, 0).map(|(_, d)| d["value"].as_f64().unwrap());
    for (v, less, more) in [
        ("1", None, Some(4.0)),
        ("2", Some(1.0), Some(4.0)),
        ("4", Some(1.0), Some(7.0)),
        ("7", Some(4.0), None),
        ("8", Some(7.0), None),
    ] {
        let s = number(v, 1.0, 9.0, 3.0);
        assert_eq!((to(&s, "less"), to(&s, "more")), (less, more), "{v}");
    }
    let s = number("0.30000000000000004", 0.0, 1.0, 0.1);
    assert_eq!((to(&s, "less"), to(&s, "more")), (Some(0.2), Some(0.4)));
    // A thermostat at its ends; a minimum converted to Fahrenheit does not move the steps.
    let target = |t: f64, min: f64, max: f64, id| {
        let s = State {
            target: Some(t),
            target_min: Some(min),
            target_max: Some(max),
            target_step: None,
            ..heating()
        };
        call("climate.a", &s, id, 0).map(|(_, d)| d["temperature"].as_f64().unwrap())
    };
    assert_eq!(target(30.0, 7.0, 30.0, "more"), None);
    assert_eq!(target(7.0, 7.0, 30.0, "less"), None);
    assert_eq!(target(68.0, 44.6, 95.0, "more"), Some(69.0));
}

/// Stop asks nothing only while the cover moves.
#[test]
fn a_still_covers_stop_asks() {
    for s in ["opening", "closing"] {
        assert!(!asks("stop", true, s) && asks("close", true, s), "{s}");
    }
    for s in ["open", "closed", "unknown", ""] {
        assert!(asks("stop", true, s) && !asks("stop", false, s), "{s}");
    }
}

/// A group that holds a garage door: no tap, no bar, no controls.
#[test]
fn a_barred_group_has_nothing() {
    let s = State {
        position: Some(50.0),
        barred: true,
        ..st("open")
    };
    let mut t = tile("cover.all");
    assert!(offers(&t, Some(&s)).is_empty() && action_for(&t, Some(&s)).is_none());
    t.kind = TileKind::Level;
    assert!(set_level(&t, Some(&s), 20).is_none());
}

/// Its tile: how warm it is, and a tap that opens the controls (no toggle of its own).
#[test]
fn a_thermostats_tile() {
    let t = tile("climate.a");
    assert_eq!(action_for(&t, Some(&heating())), None);
    assert!(opens_controls(&t));
    let own = Tile {
        service: Some("climate.set_hvac_mode".into()),
        service_data: Some(json!({"hvac_mode": "heat"})),
        ..t.clone()
    };
    assert!(!opens_controls(&own) && action_for(&own, Some(&heating())).is_some());
    let canvas = Canvas {
        tiles: vec![t],
        ..Default::default()
    };
    let view = |s: State| {
        let states = States {
            by_id: [("climate.a".to_string(), s)].into(),
        };
        let none = Pending::default();
        super::super::view(
            &canvas,
            &states,
            &HashMap::new(),
            &none,
            &words(),
            Instant::now(),
        )
        .remove(0)
    };
    let v = view(heating());
    assert_eq!(
        (v.status.as_str(), v.state),
        ("20.3° · Heat", TileState::On)
    );
    assert!(v.tappable && v.holds);
    assert_eq!(v.icon, "thermostat");
    let v = view(State {
        state: "off".into(),
        ..heating()
    });
    assert_eq!(
        (v.status.as_str(), v.state),
        ("20.3° · Off", TileState::Off)
    );
    assert!(!view(st("unavailable")).tappable);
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
            assert!(asks(c, confirm, "open"), "{id} {c}");
        }
        assert!(!asks("stop", confirm, "closing"));
    }
    assert!(!asks("level", needs_confirm(&tile("light.a"), "", ""), ""));
    let sure = Tile {
        confirm: Some(true),
        ..tile("light.a")
    };
    assert!(asks("colour", needs_confirm(&sure, "", ""), ""));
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
    let off = State {
        state: "off".into(),
        ..lamp()
    };
    let off = controls(&tile("light.desk"), Some(&off), &w);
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
        ("climate.a", heating()),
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
