// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;

#[test]
fn a_done_house_command_is_the_first_card() {
    let timers = [];
    let msgs = [("Promemoria".to_string(), "Dentista".to_string())];
    let a = Alive {
        done: Some(("Soggiorno".into(), "spento".into(), true)),
        status: Some(("Offline".into(), "x".into())),
        messages: &msgs,
        timers: &timers,
        ..Default::default()
    };
    let w = CardWords {
        of: &|i, n| format!("{i} di {n}"),
        more_timers: &|n| format!("+{n}"),
        paused: "In pausa",
    };
    let c = pick(&a, &w);
    let kinds: Vec<&str> = c.iter().map(|c| c.kind).collect();
    assert_eq!(kinds, ["done-undo", "status", "reminder"]);
    assert_eq!(
        (c[0].title.as_str(), c[0].text.as_str()),
        ("Soggiorno", "spento")
    );
}

/// The recipe left open comes before its timer, after what asks for attention.
#[test]
fn the_recipe_left_open() {
    let timers = vec![timer("Risotto, step 4", "09:32")];
    let msgs = [("Reminder".to_string(), "Dentist".to_string())];
    let (of, more) = words();
    let w = CardWords {
        of: &of,
        more_timers: &more,
        paused: "Paused",
    };
    let a = Alive {
        messages: &msgs,
        recipe: Some(("Recipe: Risotto".into(), "Step 4 of 8".into())),
        timers: &timers,
        ..Default::default()
    };
    let c = pick(&a, &w);
    assert_eq!(kinds(&c), ["reminder", "recipe", "timer"]);
    assert_eq!(c[1].text, "Step 4 of 8");
}

fn timer(name: &str, left: &str) -> TimerView {
    TimerView {
        id: name.into(),
        name: name.into(),
        left: left.into(),
        fraction: 0.5,
        paused: false,
        due_unix: 0.0,
    }
}

fn words() -> (impl Fn(usize, usize) -> String, impl Fn(usize) -> String) {
    (|i, n| format!("{i} di {n}"), |n| format!("+{n} timer"))
}

fn kinds(v: &[CardView]) -> Vec<&str> {
    v.iter().map(|c| c.kind).collect()
}

#[test]
fn nothing_alive_no_cards() {
    let (of, more) = words();
    let w = CardWords {
        of: &of,
        more_timers: &more,
        paused: "In pausa",
    };
    assert!(pick(&Alive::default(), &w).is_empty());
}

#[test]
fn most_urgent_first_three_at_most() {
    let (of, more) = words();
    let w = CardWords {
        of: &of,
        more_timers: &more,
        paused: "In pausa",
    };
    let msgs = vec![
        ("Lavatrice".to_string(), "Ha finito".to_string()),
        ("Porta".into(), "Aperta".into()),
    ];
    let timers = vec![timer("Uova", "07:42")];
    let a = Alive {
        done: None,
        status: None,
        link: Some(("Home Assistant non risponde".into(), "Riprovo".into())),
        setup: None,
        panel: None,
        cameras: &[],
        buttons: &[],
        asked: &[],
        messages: &msgs,
        mirror: None,
        ready: None,
        recipe: None,
        timers: &timers,
        ha: &[],
        alarm: None,
        upcoming: None,
        upcoming_event: false,
        shopping: None,
        music: Some(("Clair de lune".into(), "Debussy · AirPlay".into(), true)),
        answer: None,
        next_in_widget: false,
        shopping_in_widget: false,
        music_in_widget: false,
    };
    let c = pick(&a, &w);
    assert_eq!(kinds(&c), ["link", "reminder", "timer"]);
    // The compact home: one more.
    let c = pick_n(&a, &w, MAX_CARDS_COMPACT);
    assert_eq!(kinds(&c), ["link", "reminder", "timer", "music"]);
    let a = Alive {
        setup: Some(("Completa".into(), "Tocca".into())),
        messages: &msgs,
        timers: &timers,
        ..Default::default()
    };
    assert_eq!(kinds(&pick(&a, &w)), ["setup", "reminder", "timer"]);
    assert_eq!(c[1].title, "Lavatrice · 1 di 2");
}

#[test]
fn more_than_two_timers_make_one_more_card() {
    let (of, more) = words();
    let w = CardWords {
        of: &of,
        more_timers: &more,
        paused: "In pausa",
    };
    let timers = vec![
        timer("Uova", "01:00"),
        timer("Pasta", "05:00"),
        timer("Pane", "20:00"),
    ];
    let a = Alive {
        timers: &timers,
        ..Default::default()
    };
    let c = pick(&a, &w);
    assert_eq!(kinds(&c), ["timer", "more"]);
    assert_eq!(c[1].title, "+2 timer");
    assert_eq!(c[1].text, "Pasta · Pane");
    let two = &timers[..2];
    let a = Alive {
        timers: two,
        ..Default::default()
    };
    assert_eq!(kinds(&pick(&a, &w)), ["timer", "timer"]);
}

#[test]
fn mirroring_after_messages_before_timers() {
    let (of, more) = words();
    let w = CardWords {
        of: &of,
        more_timers: &more,
        paused: "In pausa",
    };
    let msgs = vec![("Lavatrice".to_string(), "Ha finito".to_string())];
    let timers = vec![timer("Uova", "07:42")];
    let a = Alive {
        messages: &msgs,
        mirror: Some((
            "Duplicazione schermo".into(),
            "iPhone · Tocca per tornare".into(),
        )),
        timers: &timers,
        music: Some(("t".into(), "d".into(), true)),
        ..Default::default()
    };
    assert_eq!(kinds(&pick(&a, &w)), ["reminder", "mirror", "timer"]);
}

#[test]
fn music_and_answer_come_last() {
    let (of, more) = words();
    let w = CardWords {
        of: &of,
        more_timers: &more,
        paused: "In pausa",
    };
    let a = Alive {
        music: Some(("t".into(), "d".into(), false)),
        answer: Some(("Ultima risposta".into(), "…".into())),
        ..Default::default()
    };
    let c = pick(&a, &w);
    assert_eq!(kinds(&c), ["music", "answer"]);
    assert!(c[0].paused);
}

#[test]
fn next_reminder_after_timers_before_shopping() {
    let (of, more) = words();
    let w = CardWords {
        of: &of,
        more_timers: &more,
        paused: "In pausa",
    };
    let timers = [timer("Pasta", "4:00")];
    let a = Alive {
        timers: &timers,
        upcoming: Some(("Promemoria · oggi 15:00".into(), "dentista".into())),
        shopping: Some(("Spesa · 2 da prendere".into(), "pane · latte".into())),
        ..Default::default()
    };
    assert_eq!(kinds(&pick(&a, &w)), ["timer", "upcoming", "shopping"]);
    let b = Alive {
        alarm: Some(("Sveglia · domani 07:00".into(), String::new())),
        upcoming: Some(("Promemoria · oggi 15:00".into(), "dentista".into())),
        ..Default::default()
    };
    assert_eq!(kinds(&pick(&b, &w)), ["alarm", "upcoming"]);
    // An appointment: a tap opens the agenda.
    let c = Alive {
        upcoming_event: true,
        ..b
    };
    assert_eq!(kinds(&pick(&c, &w)), ["alarm", "event"]);
}

#[test]
fn with_the_widget_next_and_shopping_are_its_pages() {
    let (of, more) = words();
    let w = CardWords {
        of: &of,
        more_timers: &more,
        paused: "In pausa",
    };
    let timers = [timer("Pasta", "4:00")];
    let a = Alive {
        timers: &timers,
        upcoming: Some(("Promemoria · oggi 15:00".into(), "dentista".into())),
        shopping: Some(("Spesa · 2 da prendere".into(), "pane · latte".into())),
        next_in_widget: true,
        shopping_in_widget: true,
        ..Default::default()
    };
    assert_eq!(kinds(&pick(&a, &w)), ["timer"]);
    // Only the pages that are on leave the cards.
    let b = Alive {
        shopping_in_widget: false,
        ..a
    };
    assert_eq!(kinds(&pick(&b, &w)), ["timer", "shopping"]);
    // The radio in the widget: no music card.
    let c = Alive {
        music: Some(("Jazz Lane".into(), "Radio".into(), true)),
        ..b
    };
    assert_eq!(kinds(&pick(&c, &w)), ["timer", "shopping", "music"]);
    let d = Alive {
        music_in_widget: true,
        ..c
    };
    assert_eq!(kinds(&pick(&d, &w)), ["timer", "shopping"]);
}

fn ha(id: Option<&str>, text: &str, seconds: Option<u64>) -> CardEvent {
    CardEvent::Show(HaCard {
        id: id.map(String::from),
        text: text.into(),
        seconds,
        ..Default::default()
    })
}

#[test]
fn ha_cards_replace_by_id_and_expire() {
    let t0 = Instant::now();
    let mut c = HaCards::default();
    assert!(c.apply(ha(Some("w"), "Done", Some(60)), t0));
    assert!(c.apply(ha(None, "No id", None), t0));
    assert!(c.apply(ha(None, "No id either", None), t0));
    assert!(c.apply(ha(Some("w"), "Again", Some(10)), t0));
    let v = c.views("Message");
    assert_eq!(v.len(), 3);
    assert_eq!(v[0].1, "Again");
    assert_eq!(v[0].0, "Message");
    // Ten seconds later the replaced card is gone, the ones without a time stay.
    assert!(!c.expire(t0 + Duration::from_secs(5)));
    assert!(c.expire(t0 + Duration::from_secs(11)));
    assert_eq!(c.views("M").len(), 2);
    assert!(!c.expire(t0 + Duration::from_secs(9999)));
}

#[test]
fn ha_cards_pose_of_the_last_card_that_has_one() {
    let t0 = Instant::now();
    let with = |id: &str, pose: Option<&str>| {
        CardEvent::Show(HaCard {
            id: Some(id.into()),
            text: id.into(),
            pose: pose.map(String::from),
            ..Default::default()
        })
    };
    let mut c = HaCards::default();
    assert_eq!(c.pose(), None);
    c.apply(with("laundry", Some("laundry")), t0);
    c.apply(with("note", None), t0);
    assert_eq!(c.pose(), Some("laundry"));
    c.apply(with("bbq", Some("kamado")), t0);
    assert_eq!(c.pose(), Some("kamado"));
    c.apply(CardEvent::Dismiss("bbq".into()), t0);
    assert_eq!(c.pose(), Some("laundry"));
    // Sent again without a pose, the card no longer brings one.
    c.apply(with("laundry", None), t0);
    assert_eq!(c.pose(), None);
}

#[test]
fn ha_cards_dismiss_and_limit() {
    let t0 = Instant::now();
    let mut c = HaCards::default();
    c.apply(ha(Some("a"), "A", None), t0);
    c.apply(ha(Some("b"), "B", None), t0);
    assert!(c.apply(CardEvent::Dismiss("a".into()), t0));
    assert!(!c.apply(CardEvent::Dismiss("a".into()), t0));
    assert!(c.dismiss_nth(0));
    assert!(!c.dismiss_nth(0));
    assert!(c.is_empty());
    // The card taken by its OK comes back, with the id it was sent with.
    c.apply(ha(Some("w"), "Washing", None), t0);
    c.apply(ha(None, "No id", None), t0);
    assert_eq!(c.take_nth(0).and_then(|k| k.id), Some("w".into()));
    assert_eq!(c.take_nth(0).map(|k| k.id), Some(None));
    assert!(c.take_nth(0).is_none());
    for i in 0..MAX_HA_CARDS + 3 {
        c.apply(ha(None, &i.to_string(), None), t0);
    }
    let v = c.views("M");
    assert_eq!(v.len(), MAX_HA_CARDS);
    assert_eq!(v[0].1, "3");
}

#[test]
fn mdi_names_map_to_known_icons() {
    assert_eq!(icon_kind(Some("mdi:cart-outline")), "hc-cart");
    assert_eq!(icon_kind(Some("mdi:washing-machine")), "hc-timer");
    assert_eq!(icon_kind(Some("mdi:alert-circle")), "hc-alert");
    assert_eq!(icon_kind(Some("mdi:bell-ring")), "message");
    assert_eq!(icon_kind(Some("mdi:weather-rainy")), "hc-rain");
    assert_eq!(icon_kind(Some("mdi:something-new")), "message");
    assert_eq!(icon_kind(None), "message");
    for k in [
        "hc-cart", "hc-timer", "hc-alert", "hc-rain", "hc-sun", "hc-music", "hc-check",
    ] {
        assert!(HA_KINDS.contains(&k));
    }
}

/// The notices of appointments have their own places.
#[test]
fn notices_push_out_no_card_of_home_assistant() {
    let t0 = Instant::now();
    let mut c = HaCards::default();
    let mut show = |id: String| {
        c.apply(
            CardEvent::Show(HaCard {
                id: Some(id),
                ..Default::default()
            }),
            t0,
        );
    };
    for i in 0..MAX_HA_CARDS {
        show(format!("ha-{i}"));
    }
    for i in 0..5 {
        show(format!("{}{i}", crate::ui::agenda::CARD));
    }
    let notices = |c: &HaCards| {
        (0..5)
            .filter(|i| c.has(&format!("{}{i}", crate::ui::agenda::CARD)))
            .collect::<Vec<_>>()
    };
    assert!((0..MAX_HA_CARDS).all(|i| c.has(&format!("ha-{i}"))));
    assert_eq!(notices(&c), [2, 3, 4]);
    // Nor does one of Home Assistant's a notice.
    c.apply(
        CardEvent::Show(HaCard {
            id: Some("ha-new".into()),
            ..Default::default()
        }),
        t0,
    );
    assert!(!c.has("ha-0") && c.has("ha-new"));
    assert_eq!(notices(&c), [2, 3, 4]);
}

#[test]
fn ha_cards_come_after_messages() {
    let (of, more) = words();
    let w = CardWords {
        of: &of,
        more_timers: &more,
        paused: "P",
    };
    let msgs = vec![("R".to_string(), "x".to_string())];
    let ha = vec![("Laundry".to_string(), "Done".to_string(), "hc-timer")];
    let a = Alive {
        messages: &msgs,
        ha: &ha,
        ..Default::default()
    };
    assert_eq!(kinds(&pick(&a, &w)), ["reminder", "hc-timer"]);
}

/// Browser access requests stopped: a card after the body's own status, before the rest.
#[test]
fn the_panel_card_comes_after_the_status() {
    let w = CardWords {
        of: &|i, n| format!("{i}/{n}"),
        more_timers: &|n| format!("+{n}"),
        paused: "Paused",
    };
    let a = Alive {
        status: Some(("Offline".into(), "".into())),
        panel: Some(("Requests stopped".into(), "Ten minutes".into())),
        answer: Some(("Last answer".into(), "…".into())),
        ..Default::default()
    };
    let kinds: Vec<&str> = pick(&a, &w).iter().map(|c| c.kind).collect();
    assert_eq!(kinds, ["status", "panel", "answer"]);
}

/// The newest card with a camera comes first, its picture in two places when there are two.
#[test]
fn a_camera_card_takes_two_places() {
    let t0 = Instant::now();
    let door = |id: &str| {
        CardEvent::Show(HaCard {
            id: Some(id.into()),
            text: id.into(),
            camera: Some("camera.front_door".into()),
            ..Default::default()
        })
    };
    let mut c = HaCards::default();
    c.apply(ha(Some("washing"), "washing", None), t0);
    c.apply(door("gate"), t0);
    c.apply(ha(Some("note"), "note", None), t0);
    c.apply(door("door"), t0);
    let texts = |c: &HaCards| -> Vec<String> { c.views("").into_iter().map(|v| v.1).collect() };
    assert_eq!(texts(&c), ["door", "washing", "gate", "note"]);
    assert_eq!(c.cameras(), [true, false, true, false]);

    let (of, more) = words();
    let w = CardWords {
        of: &of,
        more_timers: &more,
        paused: "P",
    };
    let (views, cameras) = (c.views(""), c.cameras());
    let a = Alive {
        ha: &views,
        cameras: &cameras,
        ..Default::default()
    };
    let shown = |a: &Alive, max| -> Vec<(String, bool, bool)> {
        pick_n(a, &w, max)
            .into_iter()
            .map(|c| (c.text, c.camera, c.tall))
            .collect()
    };
    let card = |t: &str, camera, tall| (t.to_string(), camera, tall);
    // One picture at a time: the other camera's card is as any other.
    assert_eq!(
        shown(&a, 4),
        [
            card("door", true, true),
            card("washing", false, false),
            card("gate", true, false)
        ]
    );
    assert_eq!(shown(&a, 3).len(), 2);
    // One place left by what is more urgent: the card without its picture.
    let urgent = Alive {
        status: Some(("s".into(), "s".into())),
        setup: Some(("u".into(), "u".into())),
        ..a
    };
    assert_eq!(shown(&urgent, 3)[2], card("door", true, false));

    // The OK is of the card shown there.
    assert_eq!(c.nth(0).and_then(|k| k.id.as_deref()), Some("door"));
    let gate = c.nth(2).cloned().unwrap();
    assert_eq!(c.position(&gate), Some(2));
    assert_eq!(c.take_nth(0).and_then(|k| k.id), Some("door".into()));
    assert_eq!(texts(&c), ["gate", "washing", "note"]);
    assert_eq!(c.position(&gate), Some(0));
    c.apply(CardEvent::Dismiss("gate".into()), t0);
    assert_eq!(c.position(&gate), None);
}

/// A card with buttons takes two places too, one next to the other; where there is one only it says
/// its words, and has no OK.
#[test]
fn a_card_with_buttons_takes_two_places() {
    let (of, more) = words();
    let w = CardWords {
        of: &of,
        more_timers: &more,
        paused: "P",
    };
    let ha: Vec<_> = (["door", "washing", "note"].iter())
        .map(|t| (String::new(), t.to_string(), "message"))
        .collect();
    let two = |n: &str| vec![n.to_string(); 2];
    let buttons = [two("a"), two("b")];
    let a = Alive {
        ha: &ha,
        cameras: &[true],
        buttons: &buttons,
        ..Default::default()
    };
    let shown = |max| -> Vec<(String, usize, bool, bool)> {
        (pick_n(&a, &w, max).into_iter())
            .map(|c| (c.text, c.buttons.len(), c.picture, c.tall))
            .collect()
    };
    let door = ("door".to_string(), 2, true, true);
    assert_eq!(shown(4), [door.clone(), ("washing".into(), 2, false, true)]);
    assert_eq!(shown(3), [door, ("washing".into(), 2, false, false)]);
}
