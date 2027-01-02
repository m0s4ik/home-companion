// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;

fn plan2(h: &[Entity], args: &Value) -> Result<Vec<Action>, String> {
    plan3(h, args, &|_| false)
}

/// Without a sentence.
fn plan3(
    h: &[Entity],
    args: &Value,
    never: &dyn Fn(&Entity) -> bool,
) -> Result<Vec<Action>, String> {
    let mut rooms: Vec<crate::ha::Room> = Vec::new();
    for e in h.iter().filter(|e| !e.area.is_empty()) {
        if !rooms.iter().any(|r| r.id == e.area_id) {
            rooms.push(crate::ha::Room {
                id: e.area_id.clone(),
                names: vec![e.area.clone()],
                floor: Vec::new(),
            });
        }
    }
    let aim = Aim {
        exposed: h,
        rooms: &rooms,
        here: "",
        said: None,
    };
    plan(&aim, args, never)
}

fn ent(id: &str, name: &str, area: &str) -> Entity {
    Entity {
        entity_id: id.into(),
        name: name.into(),
        device: String::new(),
        area: area.into(),
        area_id: area.to_lowercase().replace(' ', "_"),
        state: "on".into(),
        device_class: String::new(),
        attributes: json!({}),
        members: Vec::new(),
        reach: Vec::new(),
        holds: Vec::new(),
    }
}

fn house() -> Vec<Entity> {
    let mut group = ent("light.office", "Office", "Office");
    group.members = vec!["light.office_left".into(), "light.office_right".into()];
    vec![
        ent("light.kitchen", "Kitchen light", "Kitchen"),
        ent("light.office_left", "Office left", "Office"),
        ent("light.office_right", "Office right", "Office"),
        group,
        ent("cover.living_left", "Living left", "Living room"),
        ent("cover.living_right", "Living right", "Living room"),
        ent("valve.garden", "Garden water", ""),
        ent("media_player.tv", "TV", "Living room"),
    ]
}

fn ids(a: &[Action]) -> Vec<(&str, &str)> {
    a.iter()
        .map(|a| (a.entity.entity_id.as_str(), a.service.as_str()))
        .collect()
}

#[test]
fn targets_by_id_list_or_area() {
    let h = house();
    let p = plan2(
        &h,
        &json!({"entity_id": "cover.living_left", "service": "close"}),
    )
    .unwrap();
    assert_eq!(ids(&p), [("cover.living_left", "close_cover")]);
    let p = plan2(
        &h,
        &json!({"area": "living room", "domain": "cover", "service": "chiudi"}),
    )
    .unwrap();
    assert_eq!(p.len(), 2);
    let p = plan2(&h, &json!({"area": "Office", "service": "spegni"})).unwrap();
    assert_eq!(
        ids(&p),
        [
            ("light.office_left", "turn_off"),
            ("light.office_right", "turn_off")
        ]
    );
    // A group alone stays a group; duplicates go.
    let p = plan2(
        &h,
        &json!({"entity_ids": ["light.office", "light.office"], "service": "on"}),
    )
    .unwrap();
    assert_eq!(ids(&p), [("light.office", "turn_on")]);
    // Names instead of ids.
    let p = plan2(
        &h,
        &json!({"entity_id": "light.kitchen_light", "service": "off"}),
    )
    .unwrap();
    assert_eq!(ids(&p), [("light.kitchen", "turn_off")]);
    let e = plan2(&h, &json!({"area": "Attic", "service": "off"})).unwrap_err();
    assert!(e.contains("Kitchen") && e.contains("Office"), "{e}");
    let e = plan2(&h, &json!({"service": "off"})).unwrap_err();
    assert!(e.contains("which devices"), "{e}");
    assert!(plan2(&h, &json!({"entity_id": "light.nope", "service": "off"})).is_err());
}

#[test]
fn the_service_table() {
    let h = house();
    let e = plan2(
        &h,
        &json!({"entity_id": "cover.living_left", "service": "toggle"}),
    )
    .unwrap_err();
    assert!(
        e.contains("open_cover, close_cover, stop_cover, set_cover_position"),
        "{e}"
    );
    assert!(
        plan2(
            &h,
            &json!({"entity_id": "cover.living_left", "service": "set_cover_tilt_position"})
        )
        .is_err()
    );
    let p = plan2(
        &h,
        &json!({"entity_id": "valve.garden", "service": "set_position", "data": {"position": 0}}),
    )
    .unwrap();
    assert_eq!(ids(&p), [("valve.garden", "set_valve_position")]);
    assert_eq!(p[0].data, json!({"position": 0}));
    let p = plan2(
        &h,
        &json!({"entity_id": "media_player.tv", "service": "stop"}),
    )
    .unwrap();
    assert_eq!(ids(&p), [("media_player.tv", "media_stop")]);
    let e = plan2(&h,
            &json!({"entity_id": "cover.living_left", "service": "close_cover", "data": {"brightness_pct": 10}}),
        )
        .unwrap_err();
    assert!(e.contains("takes no data"), "{e}");
    let e = plan2(
        &h,
        &json!({"entity_id": "light.kitchen", "service": "turn_on", "data": {"position": 10}}),
    )
    .unwrap_err();
    assert!(e.contains("brightness_pct"), "{e}");
    assert!(plan2(&h, &json!({"entity_id": "light.kitchen", "service": "turn_on", "data": {"brightness_pct": 101}})).is_err());
    let p = plan2(&h,
            &json!({"entity_id": "light.kitchen", "service": "turn_on", "data": {"brightness_pct": 30, "entity_id": "light.x"}}),
        )
        .unwrap();
    assert_eq!(p[0].data, json!({"brightness_pct": 30}));
    // Every target must take the service.
    assert!(
        plan2(
            &h,
            &json!({"entity_ids": ["light.kitchen", "cover.living_left"], "service": "turn_off"})
        )
        .is_err()
    );
    assert!(canonical("lock", "unlock").is_err());
    // A device never controlled by voice comes back as asked, to be refused.
    let mut h = h;
    h.push(ent("lock.front", "Front door", ""));
    let never = |e: &Entity| e.domain() == "lock";
    let p = plan3(
        &h,
        &json!({"entity_ids": ["light.kitchen", "lock.front"], "service": "turn_off"}),
        &never,
    )
    .unwrap();
    assert_eq!(
        ids(&p),
        [("light.kitchen", "turn_off"), ("lock.front", "turn_off")]
    );
    assert!(
        plan3(
            &h,
            &json!({"entity_id": "lock.front", "service": "unlock"}),
            &|_: &Entity| false
        )
        .is_err()
    );
}

#[test]
fn questions_in_the_user_words() {
    let q = confirm_question;
    assert_eq!(
        q("Tapparella salone", "close_cover", &json!({}), Lang::It),
        "Chiudo Tapparella salone?"
    );
    assert_eq!(
        q("Living blind", "open_cover", &json!({}), Lang::En),
        "Open Living blind?"
    );
    assert_eq!(
        q(
            "Tapparella salone",
            "set_cover_position",
            &json!({"position": 30}),
            Lang::It
        ),
        "Sposto Tapparella salone al 30%?"
    );
    assert_eq!(
        q("X", "set_cover_position", &json!({"position": 0}), Lang::It),
        "Chiudo X?"
    );
    assert_eq!(
        q(
            "X",
            "set_valve_position",
            &json!({"position": 100}),
            Lang::En
        ),
        "Open X?"
    );
    assert_eq!(
        q("X", "set_foo", &json!({}), Lang::It),
        "X (set foo): confermi?"
    );
    let h = house();
    let two = plan2(
        &h,
        &json!({"area": "Living room", "domain": "cover", "service": "close"}),
    )
    .unwrap();
    assert_eq!(
        question_text(&two, Lang::It),
        "Chiudo Living left e Living right?"
    );
    assert_eq!(
        question_text(&two, Lang::En),
        "Close Living left and Living right?"
    );
    let mut five = two.clone();
    for i in 0..3 {
        let mut a = two[0].clone();
        a.entity.entity_id = format!("cover.x{i}");
        five.push(a);
    }
    assert_eq!(
        question_text(&five, Lang::It),
        "Chiudo 5 tapparelle in Living room?"
    );
    assert_eq!(
        question_text(&five, Lang::En),
        "Close 5 blinds in Living room?"
    );
    let mut spread = five.clone();
    spread[4].entity.area = "Office".into();
    assert_eq!(question_text(&spread, Lang::It), "Chiudo 5 tapparelle?");
    let mut kinds = five.clone();
    kinds[4].entity.entity_id = "light.x".into();
    assert_eq!(
        question_text(&kinds, Lang::It),
        "Chiudo 5 dispositivi in Living room?"
    );
    let mut mixed = two.clone();
    mixed[1].service = "open_cover".into();
    assert_eq!(question_text(&mixed, Lang::It), "Confermo 2 comandi?");
    assert_eq!(question_text(&mixed, Lang::En), "Confirm 2 commands?");
    // Dutch: the verb last, as an infinitive.
    assert_eq!(
        q("Rolluik woonkamer", "close_cover", &json!({}), Lang::Nl),
        "Rolluik woonkamer sluiten?"
    );
    assert_eq!(
        q("Keukenlamp", "turn_on", &json!({}), Lang::Nl),
        "Keukenlamp aanzetten?"
    );
    assert_eq!(
        q(
            "X",
            "set_cover_position",
            &json!({"position": 30}),
            Lang::Nl
        ),
        "X naar 30% zetten?"
    );
    assert_eq!(
        q("X", "set_foo", &json!({}), Lang::Nl),
        "X (set foo): bevestigen?"
    );
    assert_eq!(
        question_text(&two, Lang::Nl),
        "Living left en Living right sluiten?"
    );
    assert_eq!(
        question_text(&five, Lang::Nl),
        "5 rolluiken in Living room sluiten?"
    );
    assert_eq!(
        question_text(&kinds, Lang::Nl),
        "5 apparaten in Living room sluiten?"
    );
    assert_eq!(question_text(&mixed, Lang::Nl), "2 opdrachten bevestigen?");
    assert_eq!(Lang::of("nl-NL"), Lang::Nl);
    assert_eq!(Lang::of("it"), Lang::It);
    // German: the verb last, as an infinitive.
    assert_eq!(
        q("Rollladen Wohnzimmer", "close_cover", &json!({}), Lang::De),
        "Rollladen Wohnzimmer schließen?"
    );
    assert_eq!(
        q("Küchenlampe", "turn_on", &json!({}), Lang::De),
        "Küchenlampe einschalten?"
    );
    assert_eq!(
        q(
            "X",
            "set_cover_position",
            &json!({"position": 30}),
            Lang::De
        ),
        "X auf 30% stellen?"
    );
    assert_eq!(
        q("X", "set_foo", &json!({}), Lang::De),
        "X (set foo): bestätigen?"
    );
    assert_eq!(
        question_text(&two, Lang::De),
        "Living left und Living right schließen?"
    );
    assert_eq!(
        question_text(&five, Lang::De),
        "5 Rollläden in Living room schließen?"
    );
    assert_eq!(
        question_text(&kinds, Lang::De),
        "5 Geräte in Living room schließen?"
    );
    assert_eq!(question_text(&mixed, Lang::De), "2 Befehle bestätigen?");
    assert_eq!(Lang::of("de-DE"), Lang::De);
    assert_eq!(Lang::of("fr"), Lang::En);
}

#[test]
fn the_pin_says_what_it_is_for() {
    let one = |id: &str, name: &str, service: &str, data: Value| {
        vec![Action {
            entity: ent(id, name, "Living room"),
            service: service.into(),
            data,
        }]
    };
    let light = one(
        "light.living",
        "Living room light",
        "turn_off",
        json!({"transition": 2}),
    );
    for (lang, text) in [
        (Lang::It, "Per spegnere Living room light serve il PIN."),
        (
            Lang::En,
            "To turn off Living room light, the PIN is needed.",
        ),
        (
            Lang::Nl,
            "Om Living room light uit te zetten is de pincode nodig.",
        ),
        (
            Lang::De,
            "Um Living room light auszuschalten, ist die PIN nötig.",
        ),
    ] {
        assert_eq!(pin_text(&light, lang), text);
    }
    let it = |a: &[Action]| pin_text(a, Lang::It);
    let at = |p: i64| {
        one(
            "cover.x",
            "Tenda",
            "set_cover_position",
            json!({"position": p}),
        )
    };
    assert_eq!(it(&at(0)), "Per chiudere Tenda serve il PIN.");
    assert_eq!(it(&at(100)), "Per aprire Tenda serve il PIN.");
    assert_eq!(it(&at(30)), "Per spostare Tenda al 30% serve il PIN.");
    let warm = one(
        "climate.x",
        "Termostato",
        "set_temperature",
        json!({"temperature": 21.5}),
    );
    assert_eq!(it(&warm), "Per portare Termostato a 21,5° serve il PIN.");
    assert_eq!(
        pin_text(&warm, Lang::En),
        "To set Termostato to 21.5°, the PIN is needed."
    );
    for (id, service, text) in [
        ("scene.x", "turn_on", "Per attivare X serve il PIN."),
        ("script.x", "turn_on", "Per avviare X serve il PIN."),
        ("button.x", "press", "Per premere X serve il PIN."),
        ("valve.x", "open_valve", "Per aprire X serve il PIN."),
        // No verb for it: the device alone.
        ("media_player.x", "volume_up", "Per X serve il PIN."),
        // No position, no temperature to say.
        ("cover.x", "set_cover_position", "Per X serve il PIN."),
        ("climate.x", "set_temperature", "Per X serve il PIN."),
    ] {
        assert_eq!(it(&one(id, "X", service, json!({}))), text);
    }
    // Several: by name up to three, then by kind and room; mixed services: only the devices.
    let mut two = light.clone();
    two.extend(one("switch.tv", "TV", "turn_off", json!({"transition": 2})));
    assert_eq!(
        it(&two),
        "Per spegnere Living room light e TV serve il PIN."
    );
    two[1].service = "toggle".into();
    for (lang, text) in [
        (Lang::It, "Per Living room light e TV serve il PIN."),
        (Lang::En, "For Living room light and TV, the PIN is needed."),
        (
            Lang::Nl,
            "Voor Living room light en TV is de pincode nodig.",
        ),
        (Lang::De, "Für Living room light und TV ist die PIN nötig."),
    ] {
        assert_eq!(pin_text(&two, lang), text);
    }
    let four = vec![light[0].clone(); 4];
    assert_eq!(
        it(&four),
        "Per spegnere 4 luci in Living room serve il PIN."
    );
    assert_eq!(it(&[]), "");
}

#[test]
fn a_command_for_later_has_a_name() {
    let named = |id: &str, service: &str, data: Value| {
        let a = [Action {
            entity: ent(id, "X", "Study"),
            service: service.into(),
            data,
        }];
        [Lang::It, Lang::En, Lang::Nl, Lang::De].map(|l| title(&a, l))
    };
    for (id, service, data, texts) in [
        (
            "light.x",
            "turn_off",
            json!({"transition": 2}),
            ["Spegni X", "Turn off X", "X uitzetten", "X ausschalten"],
        ),
        (
            "light.x",
            "turn_on",
            json!({"brightness_pct": 30}),
            [
                "Accendi X al 30%",
                "Turn on X at 30%",
                "X aanzetten op 30%",
                "X auf 30% einschalten",
            ],
        ),
        (
            "cover.x",
            "set_cover_position",
            json!({"position": 20}),
            ["X al 20%", "X to 20%", "X naar 20%", "X auf 20%"],
        ),
        (
            "valve.x",
            "set_valve_position",
            json!({"position": 0}),
            ["Chiudi X", "Close X", "X sluiten", "X schließen"],
        ),
        (
            "climate.x",
            "set_temperature",
            json!({"temperature": 20.5}),
            ["X a 20,5°", "X to 20.5°", "X op 20,5°", "X auf 20,5°"],
        ),
        (
            "script.x",
            "turn_on",
            json!({}),
            ["Avvia X", "Run X", "X starten", "X starten"],
        ),
        (
            "media_player.x",
            "media_pause",
            json!({}),
            [
                "X: media pause",
                "X: media pause",
                "X: media pause",
                "X: media pause",
            ],
        ),
    ] {
        assert_eq!(named(id, service, data), texts);
    }
    assert_eq!(title(&[], Lang::It), "");
}

#[test]
fn when_it_runs_in_words() {
    use crate::later::Repeat;
    let ts = |s: &str| crate::clock::parse_rfc3339(s).unwrap();
    let zone = |_: i64| 3600;
    // Thursday 31 December 2026.
    let now = ts("2026-12-31T21:00:00+01:00");
    let when = |at: &str, repeat| {
        let t = Timing::new(ts(at), repeat, now, &zone, 3600).unwrap();
        [Lang::It, Lang::En, Lang::Nl, Lang::De].map(|l| when_text(&t, now, &zone, l))
    };
    for (at, repeat, texts) in [
        (
            "2026-12-31T21:30:00+01:00",
            Repeat::Once,
            [
                "Oggi alle 21:30",
                "Today at 21:30",
                "Vandaag om 21:30",
                "Heute um 21:30 Uhr",
            ],
        ),
        (
            "2027-01-01T01:05:00+01:00",
            Repeat::Once,
            [
                "Domani all'1:05",
                "Tomorrow at 1:05",
                "Morgen om 1:05",
                "Morgen um 1:05 Uhr",
            ],
        ),
        (
            "2027-01-04T08:00:00+01:00",
            Repeat::Once,
            [
                "Lunedì alle 8:00",
                "On Monday at 8:00",
                "Maandag om 8:00",
                "Am Montag um 8:00 Uhr",
            ],
        ),
        (
            "2027-01-08T08:00:00+01:00",
            Repeat::Once,
            [
                "L'8 gennaio 2027 alle 8:00",
                "On January 8, 2027 at 8:00",
                "Op 8 januari 2027 om 8:00",
                "Am 8. Januar 2027 um 8:00 Uhr",
            ],
        ),
        (
            "2027-01-01T08:00:00+01:00",
            Repeat::Daily,
            [
                "Ogni giorno alle 8:00",
                "Every day at 8:00",
                "Elke dag om 8:00",
                "Jeden Tag um 8:00 Uhr",
            ],
        ),
        (
            "2027-02-01T08:00:00+01:00",
            Repeat::Daily,
            [
                "Ogni giorno alle 8:00 dal 1° febbraio 2027",
                "Every day at 8:00 from February 1, 2027",
                "Elke dag om 8:00 vanaf 1 februari 2027",
                "Jeden Tag um 8:00 Uhr ab dem 1. Februar 2027",
            ],
        ),
        (
            "2027-01-04T08:00:00+01:00",
            Repeat::Weekly,
            [
                "Ogni lunedì alle 8:00",
                "Every Monday at 8:00",
                "Elke maandag om 8:00",
                "Jeden Montag um 8:00 Uhr",
            ],
        ),
        (
            "2027-01-01T07:30:00+01:00",
            Repeat::Weekdays,
            [
                "Dal lunedì al venerdì alle 7:30",
                "Monday to Friday at 7:30",
                "Maandag tot en met vrijdag om 7:30",
                "Montag bis Freitag um 7:30 Uhr",
            ],
        ),
        (
            "2027-01-11T09:00:00+01:00",
            Repeat::Weekend,
            [
                "Sabato e domenica alle 9:00 dal 16 gennaio 2027",
                "Saturday and Sunday at 9:00 from January 16, 2027",
                "Zaterdag en zondag om 9:00 vanaf 16 januari 2027",
                "Samstag und Sonntag um 9:00 Uhr ab dem 16. Januar 2027",
            ],
        ),
    ] {
        assert_eq!(when(at, repeat), texts);
    }
    // This year has no year; the first Saturday to come is not "from".
    let june = ts("2027-06-01T12:00:00+01:00");
    let t = Timing::new(
        ts("2027-06-11T08:00:00+01:00"),
        Repeat::Once,
        june,
        &zone,
        3600,
    );
    assert_eq!(
        when_text(&t.unwrap(), june, &zone, Lang::It),
        "L'11 giugno alle 8:00"
    );
    let t = Timing::new(
        ts("2027-06-02T08:00:00+01:00"),
        Repeat::Weekend,
        june,
        &zone,
        3600,
    );
    assert_eq!(
        when_text(&t.unwrap(), june, &zone, Lang::En),
        "Saturday and Sunday at 8:00"
    );
}

#[test]
fn the_question_says_when() {
    let a = |service: &str, data: Value| {
        vec![Action {
            entity: ent("cover.x", "Blind", "Study"),
            service: service.into(),
            data,
        }]
    };
    let close = a("close_cover", json!({}));
    for (lang, when, question, pin) in [
        (
            Lang::It,
            "Domani alle 8:00",
            "Domani alle 8:00 chiudo Blind?",
            "Domani alle 8:00: per chiudere Blind serve il PIN.",
        ),
        (
            Lang::En,
            "Tomorrow at 8:00",
            "Tomorrow at 8:00, close Blind?",
            "Tomorrow at 8:00: to close Blind, the PIN is needed.",
        ),
        (
            Lang::Nl,
            "Morgen om 8:00",
            "Morgen om 8:00 Blind sluiten?",
            "Morgen om 8:00: om Blind te sluiten is de pincode nodig.",
        ),
        (
            Lang::De,
            "Morgen um 8:00 Uhr",
            "Morgen um 8:00 Uhr Blind schließen?",
            "Morgen um 8:00 Uhr: Um Blind zu schließen, ist die PIN nötig.",
        ),
    ] {
        assert_eq!(later_question(&close, when, lang), question);
        assert_eq!(later_pin_text(&close, when, lang), pin);
    }
    // A service without a verb: the device's name keeps its capital.
    let other = a("fan_only", json!({}));
    assert_eq!(
        later_question(&other, "Domani alle 8:00", Lang::It),
        "Domani alle 8:00 Blind (fan only): confermi?"
    );
    for (lang, when, text) in [
        (
            Lang::It,
            "Domani alle 8:00",
            "Per annullare «Chiudi X» (domani alle 8:00) serve il PIN.",
        ),
        (Lang::It, "", "Per annullare «Chiudi X» serve il PIN."),
        (
            Lang::En,
            "Monday to Friday at 8:00",
            "To cancel “Chiudi X” (Monday to Friday at 8:00), the PIN is needed.",
        ),
        (
            Lang::En,
            "On Monday at 8:00",
            "To cancel “Chiudi X” (on Monday at 8:00), the PIN is needed.",
        ),
        (
            Lang::De,
            "Montag bis Freitag um 8:00 Uhr",
            "Um „Chiudi X“ (Montag bis Freitag um 8:00 Uhr) abzubrechen, ist die PIN nötig.",
        ),
    ] {
        assert_eq!(
            cancel_pin_text(&[("Chiudi X".into(), when.into())], lang),
            text
        );
    }
}

#[test]
fn taking_away_says_which_and_when() {
    let items = |n: usize, when: &str| -> Vec<(String, String)> {
        (["A", "B", "C", "D", "E"][..n].iter())
            .map(|x| (x.to_string(), when.to_string()))
            .collect()
    };
    for (lang, when, one, two, five) in [
        (
            Lang::It,
            "Dal lunedì al venerdì alle 7:00",
            "Tolgo A, dal lunedì al venerdì alle 7:00?",
            "Tolgo A, dal lunedì al venerdì alle 7:00; e B, dal lunedì al venerdì alle 7:00?",
            "Tolgo 5 comandi: A, dal lunedì al venerdì alle 7:00; B, dal lunedì al venerdì \
                 alle 7:00; e altri 3?",
        ),
        (
            Lang::En,
            "Every day at 7:00",
            "Remove A, every day at 7:00?",
            "Remove A, every day at 7:00; and B, every day at 7:00?",
            "Remove 5 commands: A, every day at 7:00; B, every day at 7:00; and 3 more?",
        ),
        (
            Lang::Nl,
            "Morgen om 7:00",
            "Verwijderen: A, morgen om 7:00?",
            "Verwijderen: A, morgen om 7:00; en B, morgen om 7:00?",
            "5 opdrachten verwijderen: A, morgen om 7:00; B, morgen om 7:00; en nog 3?",
        ),
        (
            Lang::De,
            "Jeden Tag um 7:00 Uhr",
            "Löschen: A, jeden Tag um 7:00 Uhr?",
            "Löschen: A, jeden Tag um 7:00 Uhr; und B, jeden Tag um 7:00 Uhr?",
            "5 Befehle löschen: A, jeden Tag um 7:00 Uhr; B, jeden Tag um 7:00 Uhr; und 3 \
                 weitere?",
        ),
    ] {
        assert_eq!(cancel_question(&items(1, when), lang), one);
        assert_eq!(cancel_question(&items(2, when), lang), two);
        assert_eq!(cancel_question(&items(5, when), lang), five);
    }
    assert_eq!(cancel_question(&items(1, ""), Lang::It), "Tolgo A?");
    assert_eq!(
        cancel_pin_text(&items(3, ""), Lang::It),
        "Per annullare «A», «B» e «C» serve il PIN."
    );
    assert_eq!(
        reminders_gone(&items(1, "Domani alle 8:00"), Lang::It),
        "Promemoria tolto: «A», domani alle 8:00."
    );
}

#[test]
fn keys_ignore_the_order() {
    let h = house();
    let a = plan2(
        &h,
        &json!({"entity_ids": ["cover.living_left", "cover.living_right"], "service": "close"}),
    )
    .unwrap();
    let b = plan2(&h, &json!({"entity_ids": ["cover.living_right", "cover.living_left"], "service": "close_cover"})).unwrap();
    assert_eq!(key_of(&a), key_of(&b));
    let c = plan2(
        &h,
        &json!({"entity_ids": ["cover.living_right"], "service": "close_cover"}),
    )
    .unwrap();
    assert_ne!(key_of(&a), key_of(&c));
}
