// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Music Assistant's player on a real (headless) screen, touched where a finger would: the switch, who may
//! play here, the question about a new server.

use super::super::room_lock_ui::tests::{open, sent, turned_on, type_pin};
use super::*;
use crate::sendspin::{Approved, Event, FromScreen, Status};
use slint::Model;

type Window = crate::ui::sw::CompanionWindow;

const NO: (f32, f32) = (780.0, 535.0);
const YES: (f32, f32) = (1060.0, 535.0);

fn asks(ui: &Ui<Window>, id: &str) {
    ui.apply(UiCommand::Player(Event::Consent {
        server_id: id.into(),
        name: format!("Music Assistant {id}"),
    }));
}

/// What the core was asked about the player.
fn to_player(rx: &std::sync::mpsc::Receiver<CoreEvent>) -> Vec<FromScreen> {
    let player = |e| match e {
        UiEvent::Player(p) => Some(p),
        _ => None,
    };
    sent(rx).into_iter().filter_map(player).collect()
}

/// The question's buttons answer once it has been there a moment.
fn a_moment() {
    std::thread::sleep(super::super::panel_ui::ASK_READY_AFTER + Duration::from_millis(50));
    slint::platform::update_timers_and_animations();
}

#[test]
fn the_switch_and_who_may_play() {
    let (ui, dir, rx) = headless_ui_rx("player-settings");
    ui.end_loading();
    let w = &ui.screen;
    open(&ui, "settings");
    let off = w.player().get_player_summary();
    open(&ui, "player");
    assert!(!w.player().get_player_on(), "off by default");
    let hint = w.player().get_player_line();
    tap_on(w, 1172.0, 150.0);
    assert_eq!(to_player(&rx), [FromScreen::On(true)]);
    assert!(w.player().get_player_on());
    ui.flush_settings();
    assert_eq!(Settings::in_dir(&dir).music_assistant(), Some(true));
    assert_ne!(w.player().get_player_summary(), off);
    let away = w.player().get_player_line();
    assert_ne!(away, hint);

    let server = |id: &str| Approved {
        server_id: id.into(),
        name: format!("Music Assistant {id}"),
    };
    ui.apply(UiCommand::Player(Event::Status(Status {
        listening: true,
        name: "Kitchen".into(),
        servers: vec![server("a"), server("b")],
    })));
    assert!(w.player().get_player_line().contains("Kitchen"));
    assert_eq!(w.player().get_player_servers().row_count(), 2);
    // Forget, on the second: the first touch only arms it.
    slint::platform::update_timers_and_animations();
    let forget = (1100.0, 432.0);
    tap_on(w, forget.0, forget.1);
    assert_eq!(w.player().get_player_armed(), "b");
    assert_eq!(to_player(&rx), []);
    tap_on(w, forget.0, forget.1);
    assert_eq!(to_player(&rx), [FromScreen::Forget("b".into())]);
    assert_eq!(w.player().get_player_armed(), "");

    ui.apply(UiCommand::Player(Event::Down));
    assert_eq!(w.player().get_player_line(), away);
    tap_on(w, 1172.0, 150.0);
    assert_eq!(to_player(&rx), [FromScreen::On(false)]);
    ui.flush_settings();
    assert_eq!(Settings::in_dir(&dir).music_assistant(), Some(false));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_new_server_is_answered_by_touch() {
    let (ui, dir, rx) = headless_ui_rx("player-ask");
    ui.end_loading();
    let w = &ui.screen;
    let shown = |id: &str, on| FromScreen::Shown(id.into(), on);
    asks(&ui, "a");
    asks(&ui, "b");
    assert_eq!(w.get_dialog(), "player-ask");
    assert_eq!(w.player().get_player_ask_name(), "Music Assistant a");
    // A touch meant for what was there before.
    tap_on(w, YES.0, YES.1);
    assert_eq!(to_player(&rx), [shown("a", true)]);
    a_moment();
    tap_on(w, YES.0, YES.1);
    let yes = FromScreen::Answer("a".into(), true);
    assert_eq!(to_player(&rx), [yes]);
    assert_eq!(w.get_dialog(), "");
    // The next one waits its turn.
    ui.tick_player();
    assert_eq!(w.player().get_player_ask_name(), "Music Assistant b");
    a_moment();
    tap_on(w, NO.0, NO.1);
    let no = FromScreen::Answer("b".into(), false);
    assert_eq!(to_player(&rx), [shown("b", true), no]);
    // Over by itself, or with the player that asked.
    asks(&ui, "c");
    ui.apply(UiCommand::Player(Event::ConsentOver {
        server_id: "c".into(),
    }));
    assert_eq!(w.get_dialog(), "");
    asks(&ui, "d");
    ui.apply(UiCommand::Player(Event::Down));
    ui.tick_player();
    assert_eq!(w.get_dialog(), "");
    w.player().invoke_player_answered(true);
    let asked = to_player(&rx);
    assert_eq!(asked, [shown("c", true), shown("d", true)]);
    let _ = std::fs::remove_dir_all(dir);
}

/// It never covers a conversation, the intercom or Home Assistant's own dialogs, and comes back after.
#[test]
fn the_question_gives_way() {
    let (ui, dir, rx) = headless_ui_rx("player-way");
    ui.end_loading();
    let w = &ui.screen;
    let on = FromScreen::Shown("a".into(), true);
    let away = FromScreen::Shown("a".into(), false);
    ui.apply(UiCommand::View(Phase::Listening));
    asks(&ui, "a");
    assert_eq!((w.get_dialog().as_str(), to_player(&rx).len()), ("", 0));
    ui.apply(UiCommand::View(Phase::Home));
    assert_eq!(w.get_dialog(), "player-ask");
    ui.apply(UiCommand::View(Phase::Ringing));
    assert_eq!(w.get_dialog(), "");
    ui.apply(UiCommand::View(Phase::Home));
    assert_eq!(to_player(&rx), [on.clone(), away.clone(), on.clone()]);
    ui.apply(UiCommand::Intercom(Some(crate::intercom::View {
        shown: crate::intercom::Shown::Incoming,
        name: "Kitchen".into(),
        what: String::new(),
    })));
    assert_eq!(w.get_dialog(), "");
    ui.apply(UiCommand::Intercom(None));
    assert_eq!(w.get_dialog(), "player-ask");
    assert_eq!(to_player(&rx), [away.clone(), on.clone()]);
    // Another dialog in its place.
    w.set_dialog("remote-ask");
    ui.tick_player();
    assert_eq!(w.get_dialog(), "remote-ask");
    assert_eq!(to_player(&rx), [away]);
    let _ = std::fs::remove_dir_all(dir);
}

/// From the remote screen no yes; with the device held to its room, only the PIN's.
#[test]
fn only_a_finger_that_may_says_yes() {
    let (ui, dir, rx) = headless_ui_rx("player-pin");
    ui.end_loading();
    let w = &ui.screen;
    asks(&ui, "a");
    ui.remote.borrow_mut().pressing = true;
    w.player().invoke_player_answered(true);
    ui.remote.borrow_mut().pressing = false;
    assert_eq!(to_player(&rx), [FromScreen::Shown("a".into(), true)]);
    w.player().invoke_player_answered(false);
    to_player(&rx);

    turned_on(&ui);
    asks(&ui, "b");
    assert!(w.panel().get_panel_ask_pin());
    w.player().invoke_player_answered(true);
    type_pin(&ui, "1111");
    assert_eq!(to_player(&rx), [FromScreen::Shown("b".into(), true)]);
    assert_eq!(w.get_dialog(), "player-ask");
    type_pin(&ui, "2580");
    assert_eq!(to_player(&rx), [FromScreen::Answer("b".into(), true)]);
    assert_eq!(w.get_dialog(), "");
    let _ = std::fs::remove_dir_all(dir);
}

/// A key that the server does not take is not there.
#[test]
fn the_music_page_shows_the_keys_that_work() {
    let (ui, dir) = headless_ui("player-keys");
    let now = |no_next| crate::airplay::NowPlaying {
        kind: crate::airplay::MusicSource::Sendspin,
        title: "Song".into(),
        playing: true,
        no_next,
        ..Default::default()
    };
    ui.apply(UiCommand::Music(Some(now(true))));
    assert!(!ui.screen.music().get_music_has_next());
    assert!(ui.screen.music().get_music_has_previous());
    ui.apply(UiCommand::Music(Some(now(false))));
    assert!(ui.screen.music().get_music_has_next());
    let _ = std::fs::remove_dir_all(dir);
}
