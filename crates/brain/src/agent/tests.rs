// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

#[test]
fn writing_tools_only_when_asked() {
    assert!(!asked_in("Quanti gradi ci sono a Roma adesso?", ASK_ADD));
    assert!(!asked_in("Quanti gradi ci sono a Roma adesso?", ASK_REMIND));
    assert!(asked_in("Aggiungi il latte alla spesa", ASK_ADD));
    assert!(asked_in("metti le uova nella lista", ASK_ADD));
    assert!(asked_in(
        "scrivi sulla bacheca che arriva il tecnico",
        ASK_NOTE
    ));
    assert!(asked_in("Leave a note on the board", ASK_NOTE));
    assert!(!asked_in("lasciami in pace", ASK_NOTE));
    assert!(!asked_in("segna il tempo", ASK_NOTE));
    assert!(!asked_in("hai notato la pioggia?", ASK_NOTE));
    assert!(asked_in(
        "Ricordami domani alle 9 di chiamare Luca",
        ASK_REMIND
    ));
    assert!(asked_in("Togli il pane dalla lista", ASK_REMOVE));
    assert!(asked_in("Add milk to the shopping list", ASK_ADD));
    assert!(asked_in("Remind me at 5 to call mum", ASK_REMIND));
    assert!(asked_in(
        "Don't let me forget to call mum at five",
        ASK_REMIND
    ));
    assert!(asked_in("Laat me niet vergeten mama te bellen", ASK_REMIND));
    assert!(asked_in(
        "Lass mich nicht vergessen, Mama anzurufen",
        ASK_REMIND
    ));
    assert!(!asked_in("What's the weather in Rome?", ASK_ADD));
    // Dutch
    assert!(asked_in("Zet melk op de boodschappenlijst", ASK_ADD));
    assert!(asked_in("Voeg eieren toe aan het lijstje", ASK_ADD));
    assert!(asked_in("We hebben brood nodig", ASK_ADD));
    assert!(asked_in("Haal de melk van de lijst", ASK_REMOVE));
    assert!(asked_in("Vink de eieren af", ASK_REMOVE));
    assert!(asked_in("De kaas is gekocht", ASK_REMOVE));
    assert!(asked_in(
        "Schrijf op het prikbord dat de loodgieter komt",
        ASK_NOTE
    ));
    assert!(asked_in(
        "Maak een notitie dat de kat eten heeft gehad",
        ASK_NOTE
    ));
    assert!(asked_in(
        "Herinner me er morgen om 9 uur aan Jan te bellen",
        ASK_REMIND
    ));
    assert!(asked_in("Geef me om vijf uur een seintje", ASK_REMIND));
    assert!(!asked_in("Hoe warm is het nu in Amsterdam?", ASK_ADD));
    assert!(!asked_in("Hoe warm is het nu in Amsterdam?", ASK_REMIND));
    assert!(!asked_in("Hoe warm is het nu in Amsterdam?", ASK_NOTE));
    assert!(!asked_in("Wat staat er op het prikbord?", ASK_REMIND));
    // German
    assert!(asked_in("Setz Milch auf die Einkaufsliste", ASK_ADD));
    assert!(asked_in("Füge Eier hinzu", ASK_ADD));
    assert!(asked_in("Streich das Brot von der Liste", ASK_REMOVE));
    assert!(asked_in(
        "Schreib an die Pinnwand, dass der Klempner kommt",
        ASK_NOTE
    ));
    assert!(asked_in(
        "Erinnere mich morgen um 9, Anna anzurufen",
        ASK_REMIND
    ));
    assert!(!asked_in("Wie warm ist es gerade in Berlin?", ASK_ADD));
    assert!(!asked_in("Wie warm ist es gerade in Berlin?", ASK_REMIND));
    assert!(!asked_in("Wie warm ist es gerade in Berlin?", ASK_NOTE));
}

use super::*;

/// A group that holds a garage door, also in a group of its own, is never controlled by voice;
/// what the user chose for the door counts.
#[test]
fn a_group_is_as_safe_as_what_it_holds() {
    let ids = ["cover.all", "cover.back", "cover.shutters", "scene.night"];
    let exposed: serde_json::Map<String, Value> = ids
        .iter()
        .map(|id| (id.to_string(), json!({"conversation": true})))
        .collect();
    let e = |id: &str, a: Value| json!({"entity_id": id, "state": "open", "attributes": a});
    let states = json!([
        e("cover.all", json!({"entity_id": ["cover.back", "cover.a"]})),
        e("cover.back", json!({"entity_id": ["cover.b", "cover.all"]})),
        e("cover.shutters", json!({"entity_id": ["cover.a"]})),
        e("cover.a", json!({"device_class": "shutter"})),
        e("cover.b", json!({"device_class": "garage"})),
        e("scene.night", json!({"entity_id": ["cover.b"]})),
    ]);
    let all = crate::ha::entities_from(
        &json!({ "exposed_entities": exposed }),
        &states,
        &json!({}),
        &json!([]),
        &json!([]),
    );
    let cfg = crate::safety::SafetyCfg::default();
    let gates = |choices: Value| -> Vec<Gate> {
        let gate = |e| house_tools::gate_with(&choices, &cfg, e);
        all.iter().map(gate).collect()
    };
    use Gate::{Allow, Confirm, Never};
    assert_eq!(gates(Value::Null), [Never, Never, Confirm, Allow]);
    let yes = json!({"cover.all": "allow"});
    assert_eq!(gates(yes)[0], Never, "chosen for the group: not for the door");
    let door = json!({"cover.b": "confirm"});
    assert_eq!(gates(door), [Confirm, Confirm, Confirm, Allow]);
}

#[test]
fn made_up_entity_ids_resolve_by_name() {
    let ent = |id: &str, name: &str, device: &str| crate::ha::Entity {
        entity_id: id.into(),
        name: name.into(),
        device: device.into(),
        area: "Office".into(),
        state: "on".into(),
        device_class: String::new(),
        attributes: json!({}),
        members: Vec::new(),
        area_id: "office".into(),
        reach: Vec::new(),
        holds: Vec::new(),
    };
    let all = vec![
        ent("light.office", "Office", ""),
        ent("light.lightstrip_3", "Strip Office Right", ""),
        ent("light.canvas_c887", "Lampada", "Canvas"),
        ent("light.desk_a", "Desk", ""),
        ent("switch.desk", "Desk", ""),
        ent("light.desk_b", "Desk", ""),
    ];
    assert_eq!(
        resolve_entity(&all, "light.office").unwrap().entity_id,
        "light.office"
    );
    assert_eq!(
        resolve_entity(&all, "light.strip_office_right")
            .unwrap()
            .entity_id,
        "light.lightstrip_3"
    );
    assert_eq!(
        resolve_entity(&all, "light.canvas_lampada")
            .unwrap()
            .entity_id,
        "light.canvas_c887"
    );
    assert_eq!(
        resolve_entity(&all, "switch.desk").unwrap().entity_id,
        "switch.desk"
    );
    let e = resolve_entity(&all, "light.desk").unwrap_err();
    assert!(
        e.contains("ambiguous") && e.contains("light.desk_a") && !e.contains("switch.desk"),
        "{e}"
    );
    let e = resolve_entity(&all, "light.kitchen").unwrap_err();
    assert!(e.contains("not a permission problem"), "{e}");
    // By words, in any order, without "di", the room as a word of the name.
    let mut blinds = vec![
        ent("cover.prova", "Tapparella prova", ""),
        ent("cover.ss", "Tapparella salone sinistra", ""),
        ent("cover.sd", "Tapparella salone destra", ""),
    ];
    blinds[0].area = "Stanza di prova".into();
    assert_eq!(
        resolve_entity(&blinds, "tapparella di prova")
            .unwrap()
            .entity_id,
        "cover.prova"
    );
    assert_eq!(
        resolve_entity(&blinds, "cover.tapparella_di_prova")
            .unwrap()
            .entity_id,
        "cover.prova"
    );
    assert_eq!(
        resolve_entity(&blinds, "tapparella sinistra del salone")
            .unwrap()
            .entity_id,
        "cover.ss"
    );
    assert_eq!(
        resolve_entity(&blinds, "Tapparella prova")
            .unwrap()
            .entity_id,
        "cover.prova"
    );
    let e = resolve_entity(&blinds, "tapparella salone").unwrap_err();
    assert!(
        e.contains("ambiguous") && e.contains("cover.ss") && e.contains("cover.sd"),
        "{e}"
    );
    assert!(resolve_entity(&blinds, "tapparella cucina").is_err());
}

#[test]
fn speakable_text() {
    assert_eq!(speakable("**Ciao!**\n\n- uno\n- due"), "Ciao! uno due");
    assert_eq!(
        speakable("1. Vedi [qui](https://x.y) 😀 https://example.com\n2) fine"),
        "Vedi qui fine"
    );
}

#[test]
fn ops_from_model_text() {
    let v = json_in("```json\n{\"summary\": \"s\", \"ops\": [{\"op\":\"add\",\"text\":\"a\",\"importance\":7,\"quote\":\"q q\"},\
                         {\"op\":\"delete\",\"id\":3},{\"op\":\"update\",\"text\":\"no id\"},\
                         {\"op\":\"confirm\",\"id\":4},{\"op\":\"merge\",\"id\":5}]}\n```").unwrap();
    let ops = parse_ops(&v);
    assert_eq!(ops.len(), 3);
    assert_eq!(
        ops[0],
        FactOp::Add {
            text: "a".into(),
            kind: String::new(),
            importance: 7,
            quote: "q q".into()
        }
    );
    assert_eq!(ops[1], FactOp::Delete { id: 3 });
    assert_eq!(
        ops[2],
        FactOp::Confirm {
            id: 4,
            quote: String::new()
        }
    );
}

#[test]
fn date_formats() {
    assert_eq!(
        local_now().len(),
        "2026-11-05 Thursday 18:42".len() - "Thursday".len()
            + local_now().split(' ').nth(1).unwrap().len()
    );
    assert_eq!(date_of(0).len(), 10);
}
