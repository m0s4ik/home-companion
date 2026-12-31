// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;
use serde_json::json;

/// Sunday 8 November 2026, 15:00 UTC (the tests run in UTC or near it: noon is far from any
/// midnight).
const NOW: i64 = 1_794_150_000;
const DAY: i64 = 86_400;

fn en() -> Locale {
    locale::load(&locale::repo_locales(), "en").unwrap()
}

fn item(id: &str, more: Value) -> Value {
    let mut v = json!({"id": id, "name": format!("Command {id}"), "when": NOW + DAY,
            "last": null, "repeat": "once", "status": "waiting", "edited": false, "pin": false,
            "room": "Kitchen", "missing": []});
    for (k, x) in more.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

fn with(items: Vec<Value>) -> Scheduled {
    let mut s = Scheduled::default();
    assert!(s.read());
    s.listed(Some(&json!({"ok": true, "items": items})), Instant::now());
    s
}

fn rows(s: &Scheduled) -> Vec<LaterRow> {
    s.view(&en(), "Alfred", NOW).rows
}

fn hm(at: i64) -> String {
    super::super::screen::local_hm(at).0
}

/// The contract's own example is a row.
#[test]
fn the_brains_example_is_a_row() {
    let doc = include_str!("../../../../brain/src/control.rs");
    let doc = doc.lines().find(|l| l.contains("later.list")).unwrap();
    let from = doc.find("{\"ok\":true,\"items\"").unwrap();
    let answer = &doc[from..from + doc[from..].find('`').unwrap()];
    let mut a: Value = serde_json::from_str(answer).unwrap();
    a["items"][0]["id"] = "x".into();
    a["items"][0]["when"] = (NOW + DAY).into();
    let mut s = Scheduled::default();
    s.read();
    s.listed(Some(&a), Instant::now());
    assert_eq!(
        rows(&s),
        [LaterRow {
            id: "x".into(),
            name: "Living room blind to 20%".into(),
            detail: format!("Tomorrow {} · asked in: Kitchen", hm(NOW)),
            note: String::new(),
            bad: false,
            button: "cancel",
        }]
    );
    assert_eq!(s.coming(), 1);
}

#[test]
fn a_row_says_when_how_often_and_what_is_wrong() {
    let l = en();
    let t = hm(NOW);
    let row = |more: Value| {
        let s = with(vec![item("a", more)]);
        let r = rows(&s).remove(0);
        (r.detail, r.note, r.bad)
    };
    let detail = |more: Value| row(more).0;
    assert_eq!(
        detail(json!({"when": NOW + 60, "repeat": "daily", "room": null})),
        format!("Today {} · every day", hm(NOW + 60))
    );
    // 9 November 2026 is a Monday.
    assert_eq!(
        detail(json!({"repeat": "weekly", "room": null})),
        format!("Tomorrow {t} · every Monday")
    );
    assert_eq!(
        detail(json!({"when": NOW + 6 * DAY, "repeat": "weekend", "room": null})),
        format!("14 Nov {t} · Saturday and Sunday")
    );
    // Switched off, it has no next time; a single one has nothing else to tell it by.
    let off = |repeat: &str| detail(json!({"status": "switched_off", "repeat": repeat}));
    assert_eq!(off("weekly"), "Every Monday · asked in: Kitchen");
    assert_eq!(off("once"), format!("Tomorrow {t} · asked in: Kitchen"));
    assert_eq!(
        row(json!({"status": "missed", "last": NOW - DAY, "repeat": "daily"})),
        (
            format!("Tomorrow {t} · every day · asked in: Kitchen"),
            l.text("later_missed")
                .replace("{when}", &format!("yesterday {t}")),
            true
        )
    );
    for (status, key, bad) in [
        ("running", "later_running", false),
        ("switched_off", "later_switched_off", true),
        ("unknown", "later_unknown", false),
        ("new_in_v9", "later_unknown", false),
    ] {
        let (_, note, b) = row(json!({"status": status}));
        assert_eq!((note.as_str(), b), (l.text(key), bad), "{status}");
    }
    let (_, note, bad) = row(json!({"missing": ["light.x"]}));
    assert_eq!((note.as_str(), bad), (l.text("later_missing"), true));
    // Changed by hand: its name, where it is cancelled, and no button.
    let edited = json!({"edited": true, "when": null, "last": null, "repeat": null, "room": null});
    let s = with(vec![item("a", edited)]);
    let r = rows(&s).remove(0);
    assert_eq!((r.detail.as_str(), r.button), ("", ""));
    assert_eq!(r.note, l.text("later_edited"));
    assert_eq!(s.coming(), 0);
}

#[test]
fn cancel_is_asked_twice() {
    let t0 = Instant::now();
    let mut s = with(vec![item("a", json!({})), item("b", json!({}))]);
    let buttons = |s: &Scheduled| rows(s).iter().map(|r| r.button).collect::<Vec<_>>();
    assert_eq!(s.touched("a", t0), Touch::Nothing);
    assert_eq!(buttons(&s), ["sure", "cancel"]);
    // Another row, or time, takes the question back.
    assert_eq!(s.touched("b", t0), Touch::Nothing);
    assert_eq!(buttons(&s), ["cancel", "sure"]);
    assert!(!s.tick(t0 + ARMED_FOR - Duration::from_millis(1)));
    assert!(s.tick(t0 + ARMED_FOR));
    assert_eq!(buttons(&s), ["cancel", "cancel"]);
    s.touched("a", t0);
    assert_eq!(s.touched("a", t0), Touch::Cancel("a".into()));
    assert!(s.cancelling("a", None));
    assert_eq!(buttons(&s), ["busy", "cancel"]);
    assert_eq!(s.touched("a", t0), Touch::Nothing, "on its way");
    assert!(!s.cancelling("a", None));
    assert_eq!(
        s.cancelled("a", Some(&json!({"ok": true})), false),
        Cancelled::Gone
    );
    assert_eq!(rows(&s).len(), 1);
    assert_eq!(s.touched("gone", t0), Touch::Nothing);
    // The pad is a question already; one changed by hand has no button.
    let mut s = with(vec![
        item("a", json!({"pin": true})),
        item("e", json!({"edited": true})),
    ]);
    assert_eq!(
        s.touched("a", t0),
        Touch::Pin("a".into(), "Command a".into())
    );
    assert_eq!(s.touched("e", t0), Touch::Nothing);
}

#[test]
fn a_cancellation_that_fails_says_why() {
    let t0 = Instant::now();
    let l = en();
    let refuse = |code: &str| json!({"ok": false, "code": code, "error": "for the model"});
    for (answer, code) in [
        (Some(refuse("refused")), "refused"),
        (Some(refuse("not_admin")), "not_admin"),
        (Some(json!({"ok": false, "error": "?"})), "refused"),
        (None, "unreachable"),
    ] {
        let mut s = with(vec![item("a", json!({}))]);
        s.cancelling("a", None);
        assert_eq!(s.cancelled("a", answer.as_ref(), true), Cancelled::OnRow);
        let r = rows(&s).remove(0);
        assert_eq!((r.button, r.bad), ("cancel", true), "{code}");
        assert_eq!(r.note, not_cancelled(&l, code));
        assert!(!r.note.contains("model"));
        // The next touch is another try.
        s.touched("a", t0);
        assert_eq!(rows(&s)[0].note, "");
        // From a card: said on a card.
        s.cancelling("a", Some("Lamp off"));
        assert_eq!(
            s.cancelled("a", answer.as_ref(), true),
            Cancelled::Say("Lamp off".into(), code.into())
        );
    }
    // Gone meanwhile is what was wanted; the PIN after the list was read is asked now.
    let mut s = with(vec![item("a", json!({})), item("b", json!({}))]);
    s.cancelling("a", None);
    assert_eq!(
        s.cancelled("a", Some(&refuse("gone")), true),
        Cancelled::Gone
    );
    s.cancelling("b", None);
    assert_eq!(
        s.cancelled("b", Some(&refuse("pin")), true),
        Cancelled::Pin {
            id: "b".into(),
            name: "Command b".into(),
            on_page: true
        }
    );
    assert_eq!(rows(&s).len(), 1);
    // The brain asks for a PIN that the body does not have (the mode is off): no pad.
    s.cancelling("b", None);
    assert_eq!(
        s.cancelled("b", Some(&refuse("pin")), false),
        Cancelled::OnRow
    );
    assert!(rows(&s)[0].note.contains("PIN"));
}

#[test]
fn a_list_that_cannot_be_read_says_why() {
    let l = en();
    let now = Instant::now();
    let view = |answer: Option<Value>| {
        let mut s = with(vec![item("a", json!({}))]);
        s.read();
        assert_eq!(rows(&s).len(), 1, "the old one until the new one is here");
        s.listed(answer.as_ref(), now);
        assert_eq!(s.coming(), 0);
        s.view(&l, "Alfred", NOW)
    };
    let refuse = |code: &str| Some(json!({"ok": false, "code": code, "error": "x"}));
    for (answer, key, retry) in [
        (refuse("unreachable"), "later_unreachable", true),
        (refuse("new_in_v9"), "later_unreachable", true),
        (None, "later_unreachable", true),
        (refuse("not_admin"), "later_not_admin", false),
    ] {
        let v = view(answer);
        assert_eq!(v.note, l.text(key).replace("{name}", "Alfred"));
        assert_eq!((v.retry, v.none, v.rows.len()), (retry, false, 0), "{key}");
    }
    // A brain that does not know them: nothing about them.
    let old = view(Some(
        json!({"ok": false, "error": "unknown command \"later.list\""}),
    ));
    assert_eq!((old.note.as_str(), old.none), ("", true));
    // Trying again is what the page says then.
    let mut s = Scheduled::default();
    assert!(s.view(&l, "Alfred", NOW).reading);
    s.read();
    s.listed(None, now);
    s.read();
    assert!(s.view(&l, "Alfred", NOW).reading);
    // The brain away, then back.
    let mut s = with(vec![item("a", json!({}))]);
    s.brain(true);
    assert_eq!(rows(&s).len(), 1);
    s.brain(false);
    assert!(s.view(&l, "Alfred", NOW).note.contains("Alfred"));
    s.brain(true);
    assert!(s.view(&l, "Alfred", NOW).reading && s.read_for_tile(now));
    // Empty.
    let v = with(vec![]).view(&l, "Alfred", NOW);
    assert_eq!((v.none, v.note.as_str(), v.retry), (true, "", false));
}

/// One request at a time; what changed while it was on its way is read after it.
#[test]
fn the_list_is_read_once_at_a_time() {
    let now = Instant::now();
    let empty = json!({"ok": true, "items": []});
    let mut s = Scheduled::default();
    assert!(s.read_for_tile(now));
    assert!(!s.read_for_tile(now), "on its way");
    assert!(!s.listed(Some(&empty), now), "a tile does not ask twice");
    assert!(!s.read_for_tile(now + TILE_EVERY / 2));
    assert!(s.read_for_tile(now + TILE_EVERY));
    assert!(!s.read());
    assert!(!s.read());
    assert!(s.listed(Some(&empty), now), "again, once");
    assert!(!s.listed(Some(&empty), now));
}

#[test]
fn a_list_is_old_once_a_command_was_due() {
    let t0 = Instant::now();
    let mut s = with(vec![item("a", json!({"when": NOW + 60}))]);
    let at = |s: &Scheduled, secs: u64| s.stale(t0 + Duration::from_secs(secs), NOW + secs as i64);
    assert!(!at(&s, 59));
    assert!(at(&s, 70));
    s.read();
    assert!(!at(&s, 70), "being read");
    s.listed(
        Some(&json!({"ok": true, "items": [item("a", json!({"when": NOW + 60}))]})),
        t0 + Duration::from_secs(70),
    );
    assert!(!at(&s, 90), "read after its time: as Home Assistant says");
}

#[test]
fn every_code_of_the_brain_has_its_words() {
    let src = include_str!("../../../../brain/src/agent/planned/trouble.rs");
    let codes: Vec<&str> = src
        .split("pub fn code(self)")
        .nth(1)
        .and_then(|s| s.split("\n    }\n").next())
        .unwrap()
        .split('"')
        .skip(1)
        .step_by(2)
        .collect();
    assert!(
        codes.contains(&"not_loaded") && codes.len() == 11,
        "{codes:?}"
    );
    for lang in ["en", "it", "de", "nl"] {
        let l = locale::load(&locale::repo_locales(), lang).unwrap();
        for code in &codes {
            assert_ne!(why(&l, code), "", "{lang}: {code}");
        }
        assert_eq!(why(&l, "new_in_v9"), "");
        for which in ["", "few", "sure", "busy", "refused"] {
            let v = demo(&l, which, NOW).view(&l, "Alfred", NOW);
            assert!(
                v.rows.iter().all(|r| !r.name.starts_with("later_")),
                "{lang}"
            );
        }
    }
}
