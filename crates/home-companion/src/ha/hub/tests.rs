// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;
use events::HaCard;
use std::io::{Read, Write};
use std::net::TcpListener;

/// The next message, the link's up and down left out.
fn next(rx: &Receiver<HubMsg>) -> HubMsg {
    loop {
        match rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            HubMsg::Link { .. } => {}
            m => return m,
        }
    }
}

/// The first message `f` takes, the others (and the link's) left out.
fn wait<T>(rx: &Receiver<HubMsg>, f: impl Fn(HubMsg) -> Option<T>) -> T {
    loop {
        if let Some(t) = f(next(rx)) {
            return t;
        }
    }
}

fn named(v: &[(&str, &str)]) -> Vec<Named> {
    v.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

/// The widget's side: too big is remembered, a curve unanswered is given up after a
/// minute, none while quiet, the data at most every 1.5 s.
#[test]
fn the_widget_side_remembers_and_waits() {
    let want = super::super::widgets::Want {
        sensors: vec!["sensor.a".into(), "sensor.b".into()],
        ..Default::default()
    };
    let mut wd = WidgetSide {
        catalog: Some(vec![]),
        ..Default::default()
    };
    let mut n = 0u64;
    let mut take = || {
        n += 1;
        n
    };
    assert!(wd.catalog_due(&want));
    wd.catalog_id = Some(99);
    let first = wd.next_curve(&want, &mut take).unwrap();
    assert!(first.contains("sensor.a"));
    assert!(wd.next_curve(&want, &mut take).is_none(), "one at a time");
    // A message too big: the catalogue and the curve given up, remembered.
    assert_eq!(wd.dropped(), ["sensor.a"]);
    assert!(wd.blocked() && !wd.catalog_due(&want));
    assert!(wd.no_curve.contains_key("sensor.a"));
    wd.connected();
    assert!(
        !wd.catalog_due(&want),
        "a new connection does not ask again"
    );
    // An unanswered curve is given up after a minute.
    wd.last_curve = None;
    let id = take();
    wd.curve_pending.insert(
        id,
        ("sensor.b".into(), Instant::now() - Duration::from_secs(61)),
    );
    wd.curve_asked.insert(
        "sensor.b".into(),
        Instant::now() - Duration::from_secs(3600),
    );
    assert!(
        wd.next_curve(&want, &mut take)
            .unwrap()
            .contains("sensor.b")
    );
    // Quiet: nothing.
    wd.curve_pending.clear();
    wd.curve_asked.clear();
    wd.last_curve = None;
    wd.quiet = true;
    assert!(wd.next_curve(&want, &mut take).is_none());
    // The data: the first at once, the next after 1.5 s.
    let (tx, rx) = channel();
    wd.pending = Some(Default::default());
    assert!(wd.flush(&tx));
    assert!(rx.try_recv().is_ok());
    wd.pending = Some(super::super::widgets::WidgetsData {
        check: vec![],
        people: vec![crate::ui::widgets::Person {
            name: "x".into(),
            place: crate::ui::widgets::Place::Home,
        }],
        ..Default::default()
    });
    assert!(wd.flush(&tx));
    assert!(rx.try_recv().is_err());
    wd.last_sent = Some(Instant::now() - WIDGETS_EVERY);
    assert!(wd.flush(&tx));
    assert!(rx.try_recv().is_ok());
}

#[test]
fn card_subscriptions_are_one_per_event_type() {
    let [a, b] = card_subscriptions(7);
    let (a, b): (Value, Value) = (
        serde_json::from_str(&a).unwrap(),
        serde_json::from_str(&b).unwrap(),
    );
    assert_eq!(
        a,
        json!({"id": 7, "type": "subscribe_events", "event_type": "home_companion_card"})
    );
    assert_eq!(
        b,
        json!({"id": 8, "type": "subscribe_events",
                   "event_type": "home_companion_card_dismiss"})
    );
}

#[test]
fn entities_from_a_string_or_a_list() {
    let list = json!([{"id": "todo.shopping", "name": "Shopping"},
                          {"id": "calendar.family", "name": "Family"},
                          {"id": "todo.bring", "name": "bring"},
                          {"id": "calendar.work", "name": " "}]);
    let want = Entities {
        todo: named(&[("todo.bring", "bring"), ("todo.shopping", "Shopping")]),
        calendar: named(&[
            ("calendar.work", "calendar.work"),
            ("calendar.family", "Family"),
        ]),
    };
    let as_list = json!({"id": 1, "type": "event", "event": {"result": list}});
    assert_eq!(parse_entities(&as_list), Some(want.clone()));
    let as_text = json!({"id": 1, "type": "event", "event": {"result": list.to_string()}});
    assert_eq!(parse_entities(&as_text), Some(want));
    assert_eq!(parse_entities(&json!({"event": {"error": "x"}})), None);
    assert_eq!(
        parse_entities(&json!({"event": {"result": "not json"}})),
        None
    );
}

#[test]
fn active_lists_choice_default_and_unknown() {
    let k = Entities {
        todo: named(&[("todo.a", "A"), ("todo.b", "B"), ("todo.c", "C")]),
        calendar: vec![],
    };
    assert_eq!(active_lists(&[], Some(&k)), k.todo);
    assert_eq!(
        active_lists(
            &["todo.c".into(), "todo.a".into(), "todo.gone".into()],
            Some(&k)
        ),
        named(&[("todo.c", "C"), ("todo.a", "A")])
    );
    assert_eq!(
        active_lists(&["todo.a".into()], None),
        named(&[("todo.a", "todo.a")])
    );
    assert!(active_lists(&[], None).is_empty());
}

#[test]
fn reconcile_subscribes_and_unsubscribes() {
    let mut n = 10;
    let mut id = || {
        n += 1;
        n
    };
    let mut s = Subs::default();
    let m = s.reconcile(&named(&[("todo.a", "A"), ("todo.b", "B")]), &mut id);
    assert_eq!(m.len(), 2);
    assert_eq!(m[0]["type"], "todo/item/subscribe");
    assert_eq!(s.list_of(11), Some("todo.a"));
    assert_eq!(s.list_of(12), Some("todo.b"));
    // Nothing changes: nothing is sent.
    assert!(
        s.reconcile(&named(&[("todo.a", "A"), ("todo.b", "B")]), &mut id)
            .is_empty()
    );
    // b goes, c comes.
    let m = s.reconcile(&named(&[("todo.a", "A"), ("todo.c", "C")]), &mut id);
    assert_eq!(m.len(), 2);
    assert_eq!(
        m[0],
        json!({"id": 13, "type": "unsubscribe_events", "subscription": 12})
    );
    assert_eq!(m[1]["entity_id"], "todo.c");
    assert_eq!(s.list_of(12), None);
    assert_eq!(s.list_of(14), Some("todo.c"));
}

#[test]
fn tick_is_todo_update_item() {
    let m = tick_message(9, "todo.a", "u1");
    assert_eq!(m["service"], "update_item");
    assert_eq!(
        m["service_data"],
        json!({"item": "u1", "status": "completed"})
    );
    assert_eq!(m["target"]["entity_id"], "todo.a");
}

fn read_frame(s: &mut TcpStream, buf: &mut Vec<u8>) -> Value {
    loop {
        if let Some(fr) = super::super::ws::decode_frame(buf).unwrap() {
            buf.drain(..fr.used);
            if fr.opcode == 1 {
                return serde_json::from_slice(&fr.payload).unwrap();
            }
            continue;
        }
        let mut c = [0u8; 4096];
        let n = s.read(&mut c).unwrap();
        assert!(n > 0, "client closed");
        buf.extend_from_slice(&c[..n]);
    }
}

fn send(s: &mut TcpStream, v: &Value) {
    let text = v.to_string();
    let p = text.as_bytes();
    let mut f = vec![0x81u8];
    if p.len() < 126 {
        f.push(p.len() as u8);
    } else {
        f.push(126);
        f.extend_from_slice(&(p.len() as u16).to_be_bytes());
    }
    f.extend_from_slice(p);
    s.write_all(&f).unwrap();
}

fn no_stop() -> bool {
    false
}

#[test]
fn cards_lists_and_a_tick_over_a_connection() {
    let dir = std::env::temp_dir().join(format!("home-companion-hub-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    std::fs::write(dir.join("ha-token"), "tok\n").unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let auth = Arc::new(auth::Auth::new(&url, &dir.join("ha-token"), &dir));
    let cfg = HubConfig {
        url,
        auth,
        device: "Alfred".into(),
        lists: vec![],
    };
    let (rx, tx, _) = spawn(cfg, no_stop).unwrap();
    let (mut s, _) = l.accept().unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut buf = Vec::new();
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let mut c = [0u8; 1024];
        let n = s.read(&mut c).unwrap();
        buf.extend_from_slice(&c[..n]);
    }
    s.write_all(
        b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
    )
    .unwrap();
    let mut buf = Vec::new();
    send(&mut s, &json!({"type": "auth_required"}));
    assert_eq!(read_frame(&mut s, &mut buf)["access_token"], "tok");
    send(&mut s, &json!({"type": "auth_ok"}));
    let t = read_frame(&mut s, &mut buf);
    assert_eq!(t["type"], "render_template");
    let c1 = read_frame(&mut s, &mut buf);
    assert_eq!(c1["event_type"], "home_companion_card");
    let c2 = read_frame(&mut s, &mut buf);
    assert_eq!(c2["event_type"], "home_companion_card_dismiss");
    let c3 = read_frame(&mut s, &mut buf);
    assert_eq!(c3["event_type"], "home_companion_screen");
    let c4 = read_frame(&mut s, &mut buf);
    assert_eq!(c4["event_type"], "home_companion_intercom");
    let registries = crate::intercom::REGISTRY_EVENTS.map(|t| {
        let c = read_frame(&mut s, &mut buf);
        assert_eq!(c["event_type"], t);
        c["id"].clone()
    });
    // Home Assistant tells what exists: every todo list is subscribed (nothing chosen).
    send(
        &mut s,
        &json!({"id": t["id"], "type": "event", "event": {"result": [
                {"id": "todo.spesa", "name": "Spesa"}, {"id": "todo.casa", "name": "Casa"},
                {"id": "calendar.famiglia", "name": "Famiglia"}]}}),
    );
    let mut sub_ids = BTreeMap::new();
    for _ in 0..2 {
        let m = read_frame(&mut s, &mut buf);
        assert_eq!(m["type"], "todo/item/subscribe");
        sub_ids.insert(
            m["entity_id"].as_str().unwrap().to_string(),
            m["id"].as_u64().unwrap(),
        );
    }
    let mut got = Vec::new();
    // First the empty list of lists (nothing known yet), then what exists, then the lists;
    // the link's "up" comes once the subscriptions are made.
    while got.len() < 3 {
        match rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            HubMsg::Link { up, last_seen } => {
                assert!(up && last_seen > 0);
            }
            m => got.push(m),
        }
    }
    assert!(
        got.iter()
            .any(|m| matches!(m, HubMsg::Entities(e) if e.calendar.len() == 1))
    );
    let lists = got.iter().find_map(|m| match m {
        HubMsg::Lists(l) if !l.is_empty() => Some(l.clone()),
        _ => None,
    });
    assert_eq!(
        lists,
        Some(named(&[("todo.casa", "Casa"), ("todo.spesa", "Spesa")]))
    );
    // Items of one list, and a card.
    send(
        &mut s,
        &json!({"id": sub_ids["todo.spesa"], "type": "event", "event": {"items": [
                {"uid": "a", "summary": "Pane", "status": "needs_action"}]}}),
    );
    assert_eq!(
        next(&rx),
        HubMsg::Items {
            list: "todo.spesa".into(),
            items: vec![("a".into(), "Pane".into())]
        }
    );
    send(
        &mut s,
        &json!({"id": c1["id"], "type": "event", "event": {"event_type": "home_companion_card",
                    "data": {"id": "w", "text": "Done"}}}),
    );
    assert_eq!(
        next(&rx),
        HubMsg::Card(CardEvent::Show(HaCard {
            id: Some("w".into()),
            text: "Done".into(),
            ..Default::default()
        }))
    );
    // The screen is asked to sleep, and to wake.
    for (state, want) in [("off", false), ("on", true)] {
        send(
            &mut s,
            &json!({"id": c3["id"], "type": "event", "event": {
                    "event_type": "home_companion_screen", "data": {"state": state}}}),
        );
        assert_eq!(next(&rx), HubMsg::Screen(want));
    }
    // A satellite removed; a light's change says nothing.
    for id in ["light.x", "assist_satellite.old"] {
        send(
            &mut s,
            &json!({"id": registries[0], "type": "event", "event": {
                    "event_type": "entity_registry_updated",
                    "data": {"action": "remove", "entity_id": id}}}),
        );
    }
    assert_eq!(next(&rx), HubMsg::RoomsChanged);
    // An event for Home Assistant's bus, with this device's name; a refusal is not fatal.
    tx.send(HubCmd::Fire {
        event_type: "home_companion_conversation".into(),
        data: json!({"state": "started", "trigger": "wake"}),
    })
    .unwrap();
    let fire = read_frame(&mut s, &mut buf);
    assert_eq!(fire["type"], "fire_event");
    assert_eq!(fire["event_type"], "home_companion_conversation");
    assert_eq!(
        fire["event_data"],
        json!({"state": "started", "trigger": "wake", "device": "Alfred"})
    );
    send(
        &mut s,
        &json!({"id": fire["id"], "type": "result", "success": false,
                    "error": {"code": "unauthorized", "message": "Unauthorized"}}),
    );
    tx.send(HubCmd::Fire {
        event_type: "home_companion_conversation".into(),
        data: json!({"state": "ended", "trigger": "wake", "handled_by": "reflex"}),
    })
    .unwrap();
    let fire2 = read_frame(&mut s, &mut buf);
    assert_eq!(fire2["event_data"]["handled_by"], "reflex");
    // A tick on the screen.
    tx.send(HubCmd::Done {
        list: "todo.spesa".into(),
        uid: "a".into(),
    })
    .unwrap();
    let call = read_frame(&mut s, &mut buf);
    assert_eq!(call["type"], "call_service");
    assert_eq!(call["target"]["entity_id"], "todo.spesa");
    // The user chooses one list: the other is unsubscribed.
    tx.send(HubCmd::SetLists(vec!["todo.casa".into()])).unwrap();
    let m = read_frame(&mut s, &mut buf);
    assert_eq!(m["type"], "unsubscribe_events");
    assert_eq!(m["subscription"], sub_ids["todo.spesa"]);
    assert_eq!(next(&rx), HubMsg::Lists(named(&[("todo.casa", "Casa")])));
    // The widget: the catalogue (read without a JSON value of the whole), one subscription
    // for what is wanted, the data when it changes.
    let fx = |n: &str| {
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures/ha")
                .join(n),
        )
        .unwrap()
    };
    tx.send(HubCmd::SetWidgets(super::super::widgets::Want {
        sensors: vec!["sensor.outdoor_temperature".into()],
        player: String::new(),
        people: None,
        openings: true,
        batteries: false,
        ..Default::default()
    }))
    .unwrap();
    let get = read_frame(&mut s, &mut buf);
    assert_eq!(get["type"], "get_states");
    let mut states: Value = serde_json::from_str(&fx("widgets-get-states.json")).unwrap();
    states["id"] = get["id"].clone();
    send(&mut s, &states);
    let sub = read_frame(&mut s, &mut buf);
    assert_eq!(sub["type"], "subscribe_entities");
    assert_eq!(
        sub["entity_ids"],
        json!([
            "binary_sensor.front_door",
            "binary_sensor.kitchen_window",
            "sensor.outdoor_temperature"
        ])
    );
    assert!(
        matches!(next(&rx), HubMsg::Catalog(c) if c.iter().all(|e| !e.id.starts_with("lock.")))
    );
    assert_eq!(next(&rx), HubMsg::Widgets(Default::default()));
    let first: Value = serde_json::from_str(
        fx("widgets-subscribe-entities.jsonl")
            .lines()
            .next()
            .unwrap(),
    )
    .unwrap();
    send(
        &mut s,
        &json!({"id": sub["id"], "type": "event", "event": first["event"]}),
    );
    match next(&rx) {
        HubMsg::Widgets(d) => {
            assert_eq!(d.sensors.len(), 1);
            assert_eq!(d.check.len(), 1, "the kitchen window");
        }
        m => panic!("{m:?}"),
    }
    let _ = std::fs::remove_dir_all(dir);
}

fn board_want() -> super::super::widgets::Want {
    super::super::widgets::Want {
        tiles: vec![
            "light.living_room".into(),
            "cover.living_room".into(),
            "cover.garage".into(),
            "script.good_night".into(),
            "lock.front".into(),
            "climate.a".into(),
        ],
        advanced: vec![("script.good_night".into(), "script.turn_off".into())],
        ..Default::default()
    }
}

#[test]
fn a_tiles_call_only_from_the_closed_list() {
    use super::super::widgets::{State, States};
    let w = board_want();
    let mut s = States::default();
    s.by_id.insert(
        "cover.garage".into(),
        State {
            device_class: "garage".into(),
            ..Default::default()
        },
    );
    let obj = json!({});
    let mut group = s.clone();
    let all = State {
        barred: true,
        ..Default::default()
    };
    group.by_id.insert("cover.living_room".into(), all);
    for v in ["toggle", "close_cover", "stop_cover", "set_cover_position"] {
        let no = check_call(&w, &group, "cover", v, "cover.living_room", &obj);
        assert!(no.is_err(), "{v} on a group that holds a garage door");
    }
    let ok = |d: &str, v: &str, e: &str| check_call(&w, &s, d, v, e, &obj);
    assert_eq!(ok("homeassistant", "toggle", "light.living_room"), Ok(()));
    assert_eq!(ok("light", "turn_on", "light.living_room"), Ok(()));
    assert_eq!(
        ok("cover", "set_cover_position", "cover.living_room"),
        Ok(())
    );
    assert_eq!(
        ok("script", "turn_off", "script.good_night"),
        Ok(()),
        "its Advanced service"
    );
    assert!(
        ok("script", "turn_off", "light.living_room").is_err(),
        "not this tile's"
    );
    assert!(
        ok("light", "turn_off", "light.living_room").is_err(),
        "not in the list"
    );
    assert!(
        ok("homeassistant", "toggle", "light.kitchen").is_err(),
        "not on the board"
    );
    assert!(
        ok("cover", "toggle", "cover.garage").is_err(),
        "a garage door, by its class"
    );
    assert!(ok("lock", "unlock", "lock.front").is_err());
    assert!(ok("homeassistant", "toggle", "lock.front").is_err());
    let mut sneaky = board_want();
    sneaky
        .advanced
        .push(("light.living_room".into(), "script.open_gate".into()));
    assert!(
        check_call(
            &sneaky,
            &s,
            "script",
            "open_gate",
            "light.living_room",
            &obj
        )
        .is_err(),
        "another script by Advanced: its gate was never looked at"
    );
    assert_eq!(ok("cover", "close_cover", "cover.living_room"), Ok(()));
    // The controls of a long press: each on its own domain only.
    for v in ["set_temperature", "turn_on", "turn_off"] {
        assert_eq!(ok("climate", v, "climate.a"), Ok(()), "{v}");
    }
    assert_eq!(ok("cover", "stop_cover", "cover.living_room"), Ok(()));
    for (d, v, e) in [
        ("cover", "stop_cover", "light.living_room"),
        ("cover", "stop_cover", "cover.garage"),
        ("media_player", "media_next_track", "light.living_room"),
        ("media_player", "media_previous_track", "cover.living_room"),
        ("light", "turn_on", "cover.living_room"),
        ("homeassistant", "toggle", "cover.living_room"),
        ("cover", "stop_cover_tilt", "cover.living_room"),
        ("media_player", "play_media", "light.living_room"),
        ("climate", "set_temperature", "light.living_room"),
        ("climate", "turn_off", "cover.living_room"),
        ("climate", "set_hvac_mode", "climate.a"),
        ("homeassistant", "toggle", "climate.a"),
    ] {
        assert!(ok(d, v, e).is_err(), "{d}.{v} on {e}");
    }
    assert!(check_call(&w, &s, "light", "turn_on", "light.living_room", &json!([1])).is_err());
    for key in crate::ui::board::TARGET_KEYS {
        let redirect = json!({ key: "lock.front", "variables": {} });
        assert!(
            check_call(&w, &s, "script", "turn_off", "script.good_night", &redirect).is_err(),
            "{key} redirects the call"
        );
    }
    assert_eq!(
        check_call(
            &w,
            &s,
            "script",
            "turn_off",
            "script.good_night",
            &json!({"variables": {"entity_id": "x"}})
        ),
        Ok(()),
        "only the data's own keys are a target"
    );
    assert_eq!(
        call_message(
            5,
            "light",
            "turn_on",
            "light.living_room",
            &json!({"brightness_pct": 40})
        ),
        json!({"id": 5, "type": "call_service", "domain": "light", "service": "turn_on",
                   "service_data": {"brightness_pct": 40},
                   "target": {"entity_id": "light.living_room"}})
    );
}

#[test]
fn a_call_while_offline_fails_at_once_and_the_rest_waits() {
    let (cmd_tx, cmd_rx) = channel();
    let (tx, rx) = channel();
    cmd_tx.send(HubCmd::Quiet(true)).unwrap();
    cmd_tx
        .send(HubCmd::Call {
            id: 3,
            domain: "homeassistant".into(),
            service: "toggle".into(),
            entity_id: "light.a".into(),
            data: json!({}),
        })
        .unwrap();
    let ask = |id| HubCmd::Ask {
        id,
        event_type: "home_companion_card_action".into(),
        data: json!({}),
        until: Instant::now() + Duration::from_secs(4),
    };
    cmd_tx.send(ask(4)).unwrap();
    cmd_tx.send(HubCmd::Catalog).unwrap();
    let mut backlog = VecDeque::new();
    assert!(drain_offline(&cmd_rx, &mut backlog, &tx));
    assert!(matches!(
        rx.try_recv(),
        Ok(HubMsg::Called {
            id: 3,
            ok: false,
            ..
        })
    ));
    let done = Err(events::NotFired::Away);
    assert_eq!(rx.try_recv(), Ok(HubMsg::Fired { id: 4, done }));
    assert_eq!(backlog, [HubCmd::Quiet(true), HubCmd::Catalog]);
    drop(cmd_tx);
    assert!(
        !drain_offline(&cmd_rx, &mut backlog, &tx),
        "the screen is gone"
    );
}

/// What is news only now goes at once with the link up, waits for it a while, and too late is thrown
/// away: the rest that waited is sent.
#[test]
fn an_event_too_late_is_not_sent() {
    let dir = std::env::temp_dir().join(format!("home-companion-hub-late-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    std::fs::write(dir.join("ha-token"), "tok\n").unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let auth = Arc::new(auth::Auth::new(&url, &dir.join("ha-token"), &dir));
    let (rx, tx, _) = spawn(
        HubConfig {
            url,
            auth,
            device: "Alfred".into(),
            lists: vec![],
        },
        no_stop,
    )
    .unwrap();
    let fresh = |state: &str, seconds: i64| {
        let now = Instant::now();
        HubCmd::FireFresh {
            event_type: "home_companion_alarm".into(),
            data: json!({"state": state}),
            until: match u64::try_from(seconds) {
                Ok(s) => now + Duration::from_secs(s),
                Err(_) => now - Duration::from_millis(1),
            },
        }
    };
    // Before Home Assistant answers: an old one, a missed alarm, one just now.
    tx.send(fresh("ringing", -1)).unwrap();
    tx.send(HubCmd::Fire {
        event_type: "home_companion_alarm".into(),
        data: json!({"state": "missed"}),
    })
    .unwrap();
    tx.send(fresh("stopped", 60)).unwrap();
    let (mut s, mut buf) = accept_ha(&l);
    let mut fired = || {
        loop {
            let m = read_frame(&mut s, &mut buf);
            if m["type"] == "fire_event" {
                break m["event_data"].clone();
            }
        }
    };
    assert_eq!(fired(), json!({"state": "missed", "device": "Alfred"}));
    assert_eq!(fired(), json!({"state": "stopped", "device": "Alfred"}));
    // The link up.
    tx.send(fresh("ringing", -1)).unwrap();
    tx.send(fresh("snoozed", 60)).unwrap();
    assert_eq!(fired()["state"], "snoozed");

    // A card's button: whoever asked is told, too late too, and then it is not sent.
    let ask = |id, late: bool| HubCmd::Ask {
        id,
        event_type: "home_companion_card_action".into(),
        data: json!({"id": "washing", "action": id}),
        until: match late {
            true => Instant::now() - Duration::from_millis(1),
            false => Instant::now() + Duration::from_secs(4),
        },
    };
    let answer = || {
        loop {
            let m = rx.recv_timeout(Duration::from_secs(10)).unwrap();
            if let HubMsg::Fired { id, done } = m {
                break (id, done);
            }
        }
    };
    tx.send(ask(1, true)).unwrap();
    assert_eq!(answer(), (1, Err(events::NotFired::Away)));
    for (n, success, done) in [
        (2, true, Ok(())),
        (3, false, Err(events::NotFired::Refused)),
    ] {
        tx.send(ask(n, false)).unwrap();
        let m = loop {
            let m = read_frame(&mut s, &mut buf);
            if m["type"] == "fire_event" {
                break m;
            }
        };
        let data = json!({"id": "washing", "action": n, "device": "Alfred"});
        assert_eq!(m["event_data"], data);
        let error = json!({"code": "unauthorized", "message": "Unauthorized"});
        send(
            &mut s,
            &json!({"id": m["id"], "type": "result", "success": success, "error": error}),
        );
        assert_eq!(answer(), (n, done));
    }
    drop((tx, rx));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The fake Home Assistant's side up to the first subscriptions (render_template, the
/// card and screen events).
fn accept_ha(l: &TcpListener) -> (TcpStream, Vec<u8>) {
    let (mut s, _) = l.accept().unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut buf = Vec::new();
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let mut c = [0u8; 1024];
        let n = s.read(&mut c).unwrap();
        buf.extend_from_slice(&c[..n]);
    }
    s.write_all(
        b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n",
    )
    .unwrap();
    let mut buf = Vec::new();
    send(&mut s, &json!({"type": "auth_required"}));
    assert_eq!(read_frame(&mut s, &mut buf)["access_token"], "tok");
    send(&mut s, &json!({"type": "auth_ok"}));
    for _ in 0..4 {
        read_frame(&mut s, &mut buf);
    }
    (s, buf)
}

#[test]
fn tiles_are_followed_and_called_over_a_connection() {
    let dir = std::env::temp_dir().join(format!("home-companion-hub-tiles-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    std::fs::write(dir.join("ha-token"), "tok\n").unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let auth = Arc::new(auth::Auth::new(&url, &dir.join("ha-token"), &dir));
    let cfg = HubConfig {
        url,
        auth,
        device: "Alfred".into(),
        lists: vec![],
    };
    let (rx, tx, _) = spawn(cfg, no_stop).unwrap();
    // A call before the board is known (or the link is up): refused, never sent.
    tx.send(HubCmd::Call {
        id: 1,
        domain: "homeassistant".into(),
        service: "toggle".into(),
        entity_id: "light.living_room".into(),
        data: json!({}),
    })
    .unwrap();
    let (mut s, mut buf) = accept_ha(&l);
    assert!(matches!(
        wait(&rx, |m| matches!(m, HubMsg::Called { .. }).then_some(m)),
        HubMsg::Called {
            id: 1,
            ok: false,
            error: Some(_)
        }
    ));
    let want = super::super::widgets::Want {
        tiles: vec!["light.living_room".into(), "cover.living_room".into()],
        ..Default::default()
    };
    tx.send(HubCmd::SetWidgets(want)).unwrap();
    // The catalogue first, then one subscription with the tiles' entities.
    let get = loop {
        let m = read_frame(&mut s, &mut buf);
        if m["type"] == "get_states" {
            break m;
        }
    };
    send(
        &mut s,
        &json!({"id": get["id"], "type": "result", "success": true, "result": [
                {"entity_id": "light.living_room", "state": "off",
                 "attributes": {"friendly_name": "Living room"}}]}),
    );
    let sub = read_frame(&mut s, &mut buf);
    assert_eq!(sub["type"], "subscribe_entities");
    assert_eq!(
        sub["entity_ids"],
        json!(["cover.living_room", "light.living_room"])
    );
    send(
        &mut s,
        &json!({"id": sub["id"], "type": "event", "event": {"a": {
                "light.living_room": {"s": "off", "a": {"friendly_name": "Living room"}},
                "cover.living_room": {"s": "open", "a": {"device_class": "shutter",
                                                         "current_position": 100}}}}}),
    );
    // (First the empty states of the new subscription, then the event's, 300 ms later.)
    let tiles = wait(&rx, |m| match m {
        HubMsg::Tiles(t) if !t.by_id.is_empty() => Some(t),
        _ => None,
    });
    assert_eq!(tiles.by_id["cover.living_room"].position, Some(100.0));
    // A tap: call_service, Home Assistant says yes; a refused one says why.
    for (id, ok) in [(7u64, true), (8, false)] {
        tx.send(HubCmd::Call {
            id,
            domain: "light".into(),
            service: "turn_on".into(),
            entity_id: "light.living_room".into(),
            data: json!({"brightness_pct": 40}),
        })
        .unwrap();
        let call = read_frame(&mut s, &mut buf);
        assert_eq!(call["type"], "call_service");
        assert_eq!(call["service_data"], json!({"brightness_pct": 40}));
        assert_eq!(call["target"]["entity_id"], "light.living_room");
        let answer = if ok {
            json!({"id": call["id"], "type": "result", "success": true, "result": {}})
        } else {
            json!({"id": call["id"], "type": "result", "success": false,
                       "error": {"code": "not_found", "message": "Service not found"}})
        };
        send(&mut s, &answer);
        let got = wait(&rx, |m| matches!(m, HubMsg::Called { .. }).then_some(m));
        let error = (!ok).then(|| "Service not found".to_string());
        assert_eq!(got, HubMsg::Called { id, ok, error });
    }
    // Not on the closed list: refused here, never sent.
    tx.send(HubCmd::Call {
        id: 9,
        domain: "light".into(),
        service: "turn_off".into(),
        entity_id: "light.living_room".into(),
        data: json!({}),
    })
    .unwrap();
    assert!(matches!(
        wait(&rx, |m| matches!(m, HubMsg::Called { .. }).then_some(m)),
        HubMsg::Called {
            id: 9,
            ok: false,
            ..
        }
    ));
    // The new state comes within TILES_EVERY.
    send(
        &mut s,
        &json!({"id": sub["id"], "type": "event", "event": {"c": {
                "light.living_room": {"+": {"s": "on", "a": {"brightness": 102}}}}}}),
    );
    let at = Instant::now();
    let t = wait(&rx, |m| match m {
        HubMsg::Tiles(t) => Some(t),
        _ => None,
    });
    assert_eq!(t.by_id["light.living_room"].brightness, Some(102.0));
    assert!(at.elapsed() < Duration::from_secs(1));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn add_and_remove_messages() {
    assert_eq!(
        add_message(4, "todo.shopping", "Eggs"),
        json!({"id": 4, "type": "call_service", "domain": "todo", "service": "add_item",
                   "service_data": {"item": "Eggs"}, "target": {"entity_id": "todo.shopping"}})
    );
    assert_eq!(
        remove_message(5, "todo.shopping", "u1")["service_data"],
        json!({"item": "u1"})
    );
}
