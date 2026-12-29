// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::super::room_lock_ui::house;
use super::super::room_lock_ui::tests::{
    open, open_board, pin_by_touch, sent, tap_down, turned_on, type_pin, view_of,
};
use super::super::tests::{headless_ui_rx, headless_ui_with};
use super::*;
use crate::timers::now_unix;
use crate::ui::bridge::state::by_name::States;
use crate::ui::sw::CompanionWindow;
use serde_json::json;
use slint::Model;
use std::time::Duration;

type Screen = Rc<Ui<CompanionWindow>>;

/// The page's rows: (name, note, button).
fn rows(ui: &Screen) -> Vec<(String, String, String)> {
    ui.screen
        .brain()
        .get_later_rows()
        .iter()
        .map(|r| (r.name.into(), r.note.into(), r.button.into()))
        .collect()
}

fn set(id: &str, name: &str, pin: bool) -> Later {
    Later::Set {
        id: id.into(),
        name: name.into(),
        when: now_unix() as i64 + 3600,
        repeat: "daily".into(),
        pin,
    }
}

fn list(items: &[(&str, &str, bool)]) -> Value {
    let items: Vec<Value> = items
        .iter()
        .map(|(id, name, pin)| {
            json!({"id": id, "name": name, "when": now_unix() as i64 + 3600, "last": null,
                    "repeat": "once", "status": "waiting", "edited": false, "pin": pin,
                    "room": null, "missing": []})
        })
        .collect();
    json!({"ok": true, "items": items})
}

/// The list as the brain answers it.
fn listed(ui: &Screen, items: &[(&str, &str, bool)]) {
    ui.later_reply(&brain_link::later_list(), Some(&list(items)));
}

/// The card of one just made says what and when, with a "Cancel"; the core hears of the first
/// only, and of an ordinary command as always.
#[test]
fn the_card_of_a_command_for_later() {
    let (ui, dir, rx) = headless_ui_rx("later-card");
    ui.end_loading();
    let w = &ui.screen;
    sent(&rx);
    ui.later_event(set("a", "Turn off Living room light", false));
    assert_eq!(sent(&rx), [UiEvent::LaterSet]);
    assert!(w.ask().get_done_shown() && w.ask().get_done_popup() && w.ask().get_done_undo());
    assert!(w.ask().get_done_later());
    assert_eq!(w.ask().get_done_name(), "Turn off Living room light");
    assert!(w.ask().get_done_state().contains("every day"));
    ui.later_event(set("b", "Living room blind to 20%", false));
    assert_eq!(sent(&rx), [], "one card, one sound");
    // Cancelled from somewhere else: the card says what is left, then goes.
    ui.later_event(Later::Cancelled { id: "a".into() });
    assert_eq!(w.ask().get_done_name(), "Living room blind to 20%");
    ui.later_event(Later::Cancelled { id: "b".into() });
    assert!(!w.ask().get_done_shown());
    let _ = std::fs::remove_dir_all(&dir);
}

/// On a device held to its room: cancelling what is about another room takes the PIN, from
/// the row and from the card, each time, and opens nothing else.
#[test]
fn held_to_its_room_cancelling_takes_the_pin() {
    let (ui, dir, _rx) = headless_ui_rx("later-pin");
    ui.end_loading();
    turned_on(&ui);
    let w = &ui.screen;
    // The page itself is free.
    open(&ui, PAGE);
    assert_eq!(
        (w.app().get_page().as_str(), w.app().get_dialog().as_str()),
        (PAGE, "")
    );
    listed(
        &ui,
        &[("a", "Kids lamp", false), ("b", "Living room blind", true)],
    );
    w.brain().invoke_later_touched("b".into());
    assert_eq!(w.app().get_dialog(), "pin");
    assert!(w.pin().get_pin_why_title().contains("Living room blind"));
    type_pin(&ui, "0000");
    assert_eq!(w.app().get_dialog(), "pin");
    assert_eq!(rows(&ui)[1].2, "cancel", "nothing left yet");
    type_pin(&ui, "2580");
    assert_eq!(w.app().get_dialog(), "");
    assert_eq!(rows(&ui)[1].2, "busy");
    assert_eq!(w.app().get_page(), PAGE);
    // Not the PIN's pages: that one was for the blind.
    open(&ui, "settings");
    assert_eq!(w.app().get_dialog(), "pin");
    w.pin().invoke_pin_key("cancel".into());

    // Its own room's: a second touch is enough.
    open(&ui, PAGE);
    listed(&ui, &[("a", "Kids lamp", false)]);
    w.brain().invoke_later_touched("a".into());
    assert_eq!(
        (w.app().get_dialog().as_str(), rows(&ui)[0].2.as_str()),
        ("", "sure")
    );
    w.brain().invoke_later_touched("a".into());
    assert_eq!(rows(&ui)[0].2, "busy");

    // From the card: it stays until the command is gone.
    ui.later_event(set("c", "Living room light", true));
    w.ask().invoke_done_undo_clicked();
    assert_eq!(w.app().get_dialog(), "pin");
    assert!(w.ask().get_done_shown() && !w.ask().get_done_popup());
    w.pin().invoke_pin_key("cancel".into());
    assert!(w.ask().get_done_shown(), "given up: it still runs");
    w.ask().invoke_done_undo_clicked();
    type_pin(&ui, "2580");
    assert!(w.ask().get_done_shown());
    ui.later_event(Later::Cancelled { id: "c".into() });
    assert!(!w.ask().get_done_shown());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The card of a command whose cancelling takes the PIN, over a full view: its Cancel, then
/// the pad, with a finger.
fn cancel_by_touch(ui: &Screen) {
    listed(ui, &[("a", "Living room light", true)]);
    ui.later_event(set("a", "Living room light", true));
    assert!(tap_down(ui, 640.0, 400.0), "the card's Cancel");
    assert_eq!(ui.screen.app().get_dialog(), "pin");
    assert_eq!(pin_by_touch(ui, 640.0), 4);
    assert_eq!(ui.screen.app().get_dialog(), "");
    assert_eq!(rows(ui)[0].2, "busy", "its cancelling is on its way");
}

#[test]
fn the_cards_cancel_by_touch_over_the_board() {
    let (ui, dir, _rx) = headless_ui_rx("later-pin-board");
    ui.end_loading();
    turned_on(&ui);
    ui.show_demo_board(1);
    open_board(&ui);
    cancel_by_touch(&ui);
    assert_eq!(ui.screen.app().get_page(), "board");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_cards_cancel_by_touch_over_home_assistants_view() {
    let (ui, dir, _rx) = headless_ui_rx("later-pin-view");
    ui.end_loading();
    turned_on(&ui);
    ui.view.set(crate::core::Phase::Home);
    let casa = view_of(&ui, &dir);
    casa.open();
    type_pin(&ui, "2580");
    casa.open();
    assert!(crate::ui::webview::visible());
    cancel_by_touch(&ui);
    assert!(crate::ui::webview::visible());
    // The page has its touches again.
    assert!(!ui.house_overlay(640.0, 400.0));
    let _ = std::fs::remove_dir_all(&dir);
}

/// What goes wrong is said where it was touched; what did not run is a card that waits for
/// its OK, without a word; what was not made after a yes is told aloud too.
#[test]
fn what_goes_wrong_is_said() {
    let (ui, dir, rx) = headless_ui_rx("later-wrong");
    ui.end_loading();
    let w = &ui.screen;
    open(&ui, PAGE);
    listed(&ui, &[("a", "Kids lamp", false)]);
    let cancel = brain_link::later_cancel("a", Via::Screen);
    w.brain().invoke_later_touched("a".into());
    w.brain().invoke_later_touched("a".into());
    sent(&rx);
    ui.later_reply(&cancel, Some(&json!({"ok": false, "code": "refused"})));
    assert_eq!(sent(&rx), [UiEvent::Failed]);
    let l = locale::load(&locale::repo_locales(), "en").unwrap();
    assert_eq!(rows(&ui)[0].1, later::not_cancelled(&l, "refused"));
    // From a card: on a card.
    let cards = || -> Vec<(String, String)> {
        let d = ui.desk.borrow();
        d.reminders
            .iter()
            .map(|r| (r.1.clone(), r.2.clone()))
            .collect()
    };
    ui.cancel_later("b", Some("Kids fan"), Via::Screen);
    ui.later_reply(&brain_link::later_cancel("b", Via::Screen), None);
    let why = later::not_cancelled(&l, "unreachable");
    assert_eq!(cards(), [("Kids fan".to_string(), why)]);
    assert_eq!(sent(&rx), [UiEvent::Failed]);

    ui.later_event(Later::DidNotRun {
        id: "a".into(),
        name: "Kids lamp".into(),
        when: now_unix() as i64 - 60,
        failed: false,
    });
    assert_eq!(sent(&rx), [], "no sound for what is over");
    assert!(cards()[1].1.starts_with("Missed "), "{:?}", cards()[1]);
    ui.later_event(Later::NotSet {
        name: "Kids fan".into(),
        why: "limit".into(),
    });
    let text = later::not_set(&l, "limit");
    assert_eq!(
        sent(&rx),
        [UiEvent::LaterNotSet(format!("Kids fan: {text}"))]
    );
    assert_eq!(cards()[2], ("Kids fan".to_string(), text));
    // Still there after the yes to "Remove …?", and a question that was never asked.
    ui.later_event(Later::NotCancelled {
        name: "Kids fan".into(),
        why: "gone".into(),
    });
    ui.later_event(Later::NotAsked {
        question: "Remove Kids fan, today at 9:00".into(),
    });
    let gone = later::not_cancelled(&l, "gone");
    let not_asked = l.text("later_not_asked");
    assert_eq!(
        sent(&rx),
        [
            UiEvent::LaterNotSet(format!("Kids fan: {gone}")),
            UiEvent::LaterNotSet(format!("Remove Kids fan, today at 9:00: {not_asked}")),
        ]
    );
    assert_eq!(cards()[3..].len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every way for the list not to be there has its words; a brain away takes the list, not
/// the reminders' page.
#[test]
fn a_page_without_its_list_says_why() {
    let (ui, dir, _rx) = headless_ui_rx("later-none");
    ui.end_loading();
    let w = &ui.screen;
    let l = locale::load(&locale::repo_locales(), "en").unwrap();
    let said = |key: &str| l.text(key).replace("{name}", "Alfred");
    open(&ui, PAGE);
    listed(&ui, &[("a", "Kids lamp", false)]);
    assert_eq!(
        (rows(&ui).len(), w.brain().get_later_note().as_str()),
        (1, "")
    );
    ui.later_reply(
        &brain_link::later_list(),
        Some(&json!({"ok": false, "code": "not_admin"})),
    );
    assert_eq!(w.brain().get_later_note(), said("later_not_admin"));
    assert!(rows(&ui).is_empty() && !w.brain().get_later_retry() && !w.brain().get_later_none());
    ui.later_reply(&brain_link::later_list(), None);
    assert_eq!(w.brain().get_later_note(), said("later_unreachable"));
    assert!(w.brain().get_later_retry());
    ui.later_brain(false);
    ui.later_reply(&brain_link::later_list(), None);
    assert_eq!(
        w.brain().get_later_note(),
        said("brain_off"),
        "not Home Assistant's"
    );
    listed(&ui, &[]);
    assert!(w.brain().get_later_none() && w.brain().get_later_note().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The screen, the brain itself and the fake Home Assistant: a command made by voice is on
/// the page, cancelled by touch it is not in Home Assistant any more; with the device held to
/// its room another room's goes only with the PIN.
#[test]
fn with_the_brain_from_the_voice_to_the_page() {
    let home = house::Fake {
        exposed: house::exposed(&[
            ("light.living", "Living room light", ""),
            ("light.kids", "Kids lamp", ""),
        ]),
        areas: vec![
            ("light.living", "Living room"),
            ("light.kids", "Kids room"),
            ("assist_satellite.kids", "Kids room"),
        ],
        states: vec![("assist_satellite.kids", "Alfred Kids")],
        ..house::Fake::default()
    };
    let (mut cfg, brain_dir) = house::setup("later-screen", &house::fake_ha(home.clone()));
    cfg.language = "en".into();
    cfg.jobs.satellite_entity = "assist_satellite.kids".into();
    let b = std::sync::Arc::new(brain::agent::Brain::new(cfg).unwrap());
    let (ui, dir, _rx) = headless_ui_with("later-brain", true, |dir| {
        let hub = std::sync::Arc::new(brain::control::Hub::default());
        b.set_hub(hub.clone());
        let sock = dir.join("brain.sock").display().to_string();
        brain::control::start(b.clone(), hub, &sock).unwrap();
    });
    ui.end_loading();
    let w = &ui.screen;
    let until = |what: &str, done: &dyn Fn() -> bool| {
        for _ in 0..1000 {
            b.poll_questions();
            ui.poll_brain();
            ui.poll_later();
            ui.tick_room_lock(Instant::now(), false);
            if done() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!(
            "never: {what}; {:?} {:?}",
            rows(&ui),
            w.brain().get_later_note()
        );
    };
    let make = |entity: &str| {
        // In two hours, on the minute.
        let when = (now_unix() as i64 + 7200) / 60 * 60;
        // The hour of the clock where the test runs, as the agent gives it.
        let offset = brain::clock::local(when).offset;
        let when = house::rfc3339(when + offset).replace('Z', &brain::clock::offset_text(offset));
        let r = b.mcp_call(
            "home_later",
            &json!({"entity_id": entity, "service": "turn_off", "when": when}),
        );
        assert_eq!(r.0["scheduled"].as_array().map(Vec::len), Some(1), "{r:?}");
    };
    let names = || rows(&ui).into_iter().map(|r| r.0).collect::<Vec<_>>();

    until("the brain", &|| ui.desk.borrow().memories.present);
    open(&ui, PAGE);
    until("an empty list", &|| w.brain().get_later_none());
    make("light.living");
    until("its card", &|| {
        w.ask().get_done_shown() && w.ask().get_done_later()
    });
    until("its row", &|| rows(&ui).len() == 1);
    assert_eq!(names(), ["Turn off Living room light"]);
    assert_eq!(home.automations().len(), 1);
    let id = home.automations()[0].id.clone();
    w.brain().invoke_later_touched(id.as_str().into());
    assert_eq!(home.automations().len(), 1, "asked twice");
    w.brain().invoke_later_touched(id.as_str().into());
    until("it is gone", &|| w.brain().get_later_none());
    assert!(home.automations().is_empty());
    assert!(!w.ask().get_done_shown(), "nor its card");

    // Two more, then the device is held to its room.
    make("light.living");
    make("light.kids");
    turned_on(&ui);
    // The next minute: the brain is told.
    ui.tick_room_lock(Instant::now(), true);
    until("the brain held to it", &|| b.room_lock().is_some());
    ui.read_later();
    until("the living room's behind the PIN", &|| {
        let s = ui.scheduled.borrow();
        s.behind_the_pin() == 1 && rows(&ui).len() == 2
    });
    let id_of = |name: &str| {
        let all = home.automations();
        let a = all
            .iter()
            .find(|a| a.config["alias"].as_str().unwrap().contains(name));
        a.map(|a| a.id.clone()).unwrap_or_default()
    };
    w.brain()
        .invoke_later_touched(id_of("Living room").as_str().into());
    assert_eq!(w.app().get_dialog(), "pin");
    assert_eq!(home.automations().len(), 2);
    type_pin(&ui, "2580");
    until("only the room's", &|| {
        names() == ["Turn off Kids lamp"] && home.automations().len() == 1
    });
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&brain_dir);
}
