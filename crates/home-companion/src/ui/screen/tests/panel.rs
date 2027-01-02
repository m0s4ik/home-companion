// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The access from the browser and the remote screen.

use super::*;

/// The browser panel on a real (headless) screen, touched where a finger would: the switch,
/// a request with its dialog (Allow, Refuse), the QR code's ticket, Revoke (twice), and the
/// cases where nothing may be asked.
#[test]
fn panel_access_from_the_screen() {
    use slint::LogicalPosition;
    use slint::Model;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir) = headless_ui("panel");
    let w = &ui.screen;
    let tap = |x: f32, y: f32| {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        w.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        w.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    let ask = |peer: &str| {
        ui.panel_sessions.borrow_mut().skip_pause();
        ui.panel_call(&json!({"op": "pair.request", "peer": peer,
                "agent": {"browser": "Chrome", "os": "macOS"}}))
    };
    // Off by default: nothing is asked.
    assert_eq!(ask("192.0.2.24")["error"], "off");
    assert_eq!(w.get_dialog(), "");
    // Settings → Access from the browser → the switch.
    w.set_page("panel");
    ui.refresh_settings();
    assert!(!w.panel().get_panel_on());
    tap(1172.0, 150.0);
    assert!(w.panel().get_panel_on());
    ui.flush_settings();
    assert!(Settings::in_dir(&dir).panel_on());
    assert!(w.panel().get_panel_address().starts_with("http://"));
    // A request: the dialog with the code; Allow lets the browser in.
    let r = ask("192.0.2.24");
    assert_eq!(w.get_dialog(), "panel-ask");
    assert_eq!(w.panel().get_panel_ask_code(), r["code"].as_str().unwrap());
    assert_eq!(
        w.panel().get_panel_ask_line(),
        "Chrome on macOS · 192.0.2.24"
    );
    // A second one while it waits: busy, the dialog stays the first's.
    assert_eq!(ask("192.0.2.25")["error"], "busy");
    // Just appeared: a tap does not answer it yet (700 ms, a timer in the real loop).
    tap(975.0, 572.0);
    assert_eq!(w.get_dialog(), "panel-ask");
    w.set_panel_ask_ready(true);
    tap(975.0, 572.0);
    assert_eq!(w.get_dialog(), "");
    let st = ui.panel_call(&json!({"op": "pair.status", "id": r["id"]}));
    assert_eq!(st["status"], "allowed");
    let token = st["token"].as_str().unwrap().to_string();
    let hello = ui.panel_call(&json!({"op": "hello", "token": token}));
    assert_eq!(hello["session"], true);
    ui.poll_panel();
    assert_eq!(w.panel().get_panel_devices().row_count(), 1);
    // Refuse (the page closed: with it open, requests are let through again).
    w.set_page("settings");
    let r = ask("192.0.2.26");
    w.set_panel_ask_ready(true);
    tap(680.0, 572.0);
    assert_eq!(w.get_dialog(), "");
    let st = ui.panel_call(&json!({"op": "pair.status", "id": r["id"]}));
    assert_eq!(st["status"], "refused");
    // Unanswered: the dialog goes when the minute is over.
    let r = ask("192.0.2.27");
    assert_eq!(w.get_dialog(), "panel-ask");
    ui.panel_sessions
        .borrow_mut()
        .expire(crate::panel::sessions::Now::system().plus(Duration::from_secs(61)));
    ui.tick_panel();
    assert_eq!(w.get_dialog(), "");
    let st = ui.panel_call(&json!({"op": "pair.status", "id": r["id"]}));
    assert_eq!(st["status"], "expired");
    // Two failures, then a third: requests stop and the home has a card.
    ui.panel.borrow_mut().blocked = false;
    let r = ask("192.0.2.28");
    assert!(r["ok"].as_bool().unwrap());
    w.set_panel_ask_ready(true);
    tap(680.0, 572.0);
    ui.tick_panel();
    assert!(ui.panel.borrow().blocked);
    assert!(ui.card_kinds.borrow().contains(&"panel"));
    assert_eq!(ask("192.0.2.29")["error"], "blocked");
    // Opening the page lets requests through again.
    w.set_page("panel");
    ui.tick_panel();
    assert!(!ui.panel.borrow().blocked);
    // The QR code's ticket lets in once.
    w.set_page("panel");
    ui.refresh_panel();
    let ticket = ui.panel.borrow().ticket_shown.clone().unwrap();
    let q = ui.panel_call(&json!({"op": "pair.qr", "ticket": ticket, "peer": "192.0.2.40"}));
    assert_eq!(q["ok"], true);
    let again = ui.panel_call(&json!({"op": "pair.qr", "ticket": ticket, "peer": "192.0.2.41"}));
    assert_eq!(again["error"], "bad_ticket");
    ui.poll_panel();
    assert_eq!(w.panel().get_panel_devices().row_count(), 2);
    // A new ticket on the next tick.
    ui.tick_panel();
    assert_ne!(
        ui.panel.borrow().ticket_shown.as_deref(),
        Some(ticket.as_str())
    );
    // Revoke: the first touch arms it, the second revokes.
    let first = w
        .panel()
        .get_panel_devices()
        .row_data(0)
        .unwrap()
        .id
        .to_string();
    w.panel().invoke_panel_revoke(first.clone().into());
    assert_eq!(w.panel().get_panel_armed(), first.as_str());
    assert_eq!(w.panel().get_panel_devices().row_count(), 2);
    w.panel().invoke_panel_revoke(first.into());
    assert_eq!(w.panel().get_panel_devices().row_count(), 1);
    // Switched off: everything answers off, the devices stay.
    tap(1172.0, 150.0);
    assert!(!w.panel().get_panel_on());
    assert_eq!(
        ui.panel_call(&json!({"op": "state", "token": token}))["error"],
        "off"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A browser asks to come in, then for the screen, while the board is on it: both questions
/// are over the board and answered with a finger; with the device held to its room too.
#[test]
fn a_browsers_questions_by_touch_over_the_board() {
    use room_lock_ui::tests::{open_board, pin_by_touch, tap_down, turned_on};
    let (ui, dir) = headless_ui("ask-board");
    let w = &ui.screen;
    ui.end_loading();
    crate::settings_model::commit(&*ui, Change::Panel(true));
    crate::settings_model::commit(&*ui, Change::PanelScreen(true));
    ui.show_demo_board(1);
    open_board(&ui);
    let ask_in = || {
        ui.panel_sessions.borrow_mut().skip_pause();
        let r = ui.panel_call(&json!({"op": "pair.request", "peer": "192.0.2.24",
                "agent": {"browser": "Chrome", "os": "macOS"}}));
        assert_eq!(w.get_dialog(), "panel-ask", "{r}");
        assert!(ui.house_overlay(640.0, 400.0));
        r["id"].clone()
    };
    let status = |id: &serde_json::Value| ui.panel_call(&json!({"op": "pair.status", "id": id}));
    // Allow is the button on the right, once the question takes touches.
    let id = ask_in();
    w.set_panel_ask_ready(true);
    assert!(tap_down(&ui, 800.0, 400.0), "Allow of the access");
    let r = status(&id);
    assert_eq!(r["status"], "allowed");
    let token = r["token"].as_str().unwrap().to_string();

    let start = json!({"op": "screen.start", "token": token, "peer": "192.0.2.24"});
    assert_eq!(ui.panel_call(&start)["waiting"], true);
    assert_eq!(w.get_dialog(), "remote-ask");
    w.set_remote_ask_ready(true);
    assert!(tap_down(&ui, 800.0, 400.0), "Allow of the screen");
    assert_eq!(w.panel().get_remote_sign(), "Controlled by Chrome on macOS");
    ui.remote_end(crate::panel::remote::End::Screen);

    turned_on(&ui);
    let id = ask_in();
    ui.render_pin();
    std::thread::sleep(panel_ui::ASK_READY_AFTER);
    assert_eq!(pin_by_touch(&ui, 640.0), 4);
    assert_eq!(status(&id)["status"], "allowed");
    assert_eq!(w.get_page(), "board");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The remote screen: its switch on the panel's page, the sign while a device is in
/// control, Stop on the screen, touches back into the loop, private pages never sent.
#[test]
fn remote_screen_from_the_screen() {
    use slint::LogicalPosition;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir) = headless_ui("remote");
    let w = &ui.screen;
    let tap = |x: f32, y: f32| {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        w.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        w.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    let rx = crate::ui::remote_input::TouchQueue::default();
    ui.set_remote_io(
        crate::ui::capture::Capture::unavailable("renderer"),
        rx.clone(),
    );
    crate::settings_model::commit(&*ui, Change::Panel(true));
    ui.panel_sessions.borrow_mut().skip_pause();
    let r = ui.panel_call(&json!({"op": "pair.request", "peer": "192.0.2.24",
            "agent": {"browser": "Chrome", "os": "macOS"}}));
    ui.panel_answered_for_test(true);
    w.set_dialog("");
    let token = ui.panel_call(&json!({"op": "pair.status", "id": r["id"]}))["token"]
        .as_str()
        .unwrap()
        .to_string();
    let call = |op: &str, extra: serde_json::Value| {
        let mut r = json!({"op": op, "token": token, "peer": "192.0.2.24"});
        for (k, v) in extra.as_object().unwrap() {
            r[k] = v.clone();
        }
        ui.panel_call(&r)
    };
    // Off by default.
    assert_eq!(call("screen.start", json!({}))["error"], "screen_off");
    // The switch under the panel's.
    w.set_page("panel");
    ui.refresh_settings();
    assert!(!w.panel().get_remote_on());
    tap(1172.0, 234.0);
    assert!(w.panel().get_remote_on());
    ui.flush_settings();
    assert!(Settings::in_dir(&dir).panel_screen());
    // Asked on the screen first (on unless switched off): the question, no sign yet,
    // nothing sent nor touched; the question itself is never sent.
    assert!(w.panel().get_remote_confirm());
    assert_eq!(call("screen.start", json!({}))["waiting"], true);
    assert_eq!(w.get_dialog(), "remote-ask");
    assert_eq!(
        w.panel().get_remote_ask_line(),
        "Chrome on macOS · 192.0.2.24"
    );
    assert_eq!(w.panel().get_remote_sign(), "");
    assert_eq!(call("screen.frame", json!({}))["waiting"], true);
    // Deny: gone, and the browser is told.
    w.panel().invoke_remote_answered(false);
    assert_eq!(call("screen.frame", json!({}))["error"], "screen_denied");
    assert_eq!(call("screen.start", json!({}))["error"], "screen_denied");
    ui.panel_sessions.borrow_mut().remote = Default::default();
    // Allow: in control.
    assert_eq!(call("screen.start", json!({}))["waiting"], true);
    w.set_dialog("");
    w.panel().invoke_remote_answered(true);
    // The panel's page is never sent (its QR code lets in).
    assert_eq!(w.panel().get_remote_sign(), "Controlled by Chrome on macOS");
    // Where the sign is, for the real finger's Stop over Home Assistant's view.
    let (sx, sy, sw, sh) = w.remote_sign_rect().unwrap();
    assert!(sw > 200.0 && sh >= 56.0, "{sw}x{sh}");
    assert!(ui.remote_sign_hit(sx + sw - 20.0, sy + sh / 2.0));
    assert!(!ui.remote_sign_hit(sx - 5.0, sy + sh / 2.0));
    assert!(!ui.remote_sign_hit(sx + 10.0, sy + sh + 5.0));
    assert_eq!(call("screen.frame", json!({}))["hidden"], "code");
    assert_eq!(
        call(
            "screen.input",
            json!({"events": [{"k": "d", "x": 0.5, "y": 0.5}]})
        )["error"],
        "screen_hidden"
    );
    // Not off the access page (its Revoke waits for a second touch of whoever is there)...
    assert_eq!(call("screen.home", json!({}))["error"], "screen_home_here");
    assert_eq!(w.get_page(), "panel");
    // ...nor over a finger on the device, nor twice in a row.
    w.set_page("camera");
    ui.remote_real_touch();
    assert_eq!(call("screen.home", json!({}))["error"], "screen_in_use");
    ui.remote.borrow_mut().real_touch = None;
    assert_eq!(call("screen.home", json!({}))["ok"], true);
    assert_eq!(w.get_page(), "home");
    w.set_page("camera");
    assert_eq!(call("screen.home", json!({}))["error"], "slow_down");
    ui.remote.borrow_mut().home_at = None;
    w.set_page("home");
    // Home: frames (none on this renderer), touches into the loop in logical pixels.
    assert_eq!(
        call("screen.frame", json!({}))["error"],
        "screen_unavailable"
    );
    assert_eq!(
        call(
            "screen.input",
            json!({"events": [{"k": "d", "x": 0.5, "y": 0.25}]})
        )["ok"],
        true
    );
    let (epoch, t) = rx.pop().unwrap();
    assert_eq!((t.x, t.y), (640.0, 200.0));
    assert!(ui.remote_accepts(epoch));
    // The queue toward the loop is bounded: a request that does not fit is refused whole.
    let moves = json!({"events": vec![json!({"k": "m", "x": 0.5, "y": 0.5}); 32]});
    assert_eq!(call("screen.input", moves.clone())["ok"], true);
    assert_eq!(call("screen.input", moves.clone())["ok"], true);
    assert_eq!(call("screen.input", moves)["error"], "slow_down");
    assert_eq!(rx.len(), 64);
    while rx.pop().is_some() {}
    // The confirmations of an update and of Home Assistant's unlink: not sent, not touched,
    // and a touch queued before the dialog opened is not dispatched.
    // So are the other confirmations (forget, clear, suspend, a photo, revoking every
    // device): only the dialogs named as allowed are sent and touched.
    for d in [
        "update",
        "unlink",
        "forget",
        "clear",
        "suspend",
        "photo-delete",
        "panel-revoke-all",
        "a-dialog-added-later",
    ] {
        w.set_dialog(d);
        assert_eq!(call("screen.frame", json!({}))["hidden"], "confirm", "{d}");
        assert!(!ui.remote_accepts(epoch), "{d}");
    }
    w.set_dialog("new-timer");
    assert!(ui.remote_accepts(epoch));
    w.set_dialog("");
    assert!(ui.remote_accepts(epoch));
    // A Yes/No question of the house, a board tile's or the brain's: not sent, not touched
    // (a remote finger never answers it).
    let (b, states, _) = board_ui::demo_board(false);
    ui.tile_board.borrow_mut().states = states;
    ui.apply_board(b);
    // The controls of a tile: a light's are seen and touched from there, a shutter's are not
    // (each of them asks first).
    for (tile, hidden) in [(0, None), (6, Some("confirm"))] {
        ui.board_hold(board_ui::Place::Page(0), tile);
        assert_eq!(w.get_dialog(), "tile");
        assert_eq!(ui.remote_hidden_now(), hidden, "{tile}");
        assert_eq!(ui.remote_accepts(epoch), hidden.is_none(), "{tile}");
        w.set_dialog("");
    }
    ui.board_tap(board_ui::Place::Page(0), 6);
    assert!(w.ask().get_ask_shown());
    assert_eq!(call("screen.frame", json!({}))["hidden"], "confirm");
    assert!(!ui.remote_accepts(epoch));
    ui.board_answer(false, "screen");
    assert!(!w.ask().get_ask_shown());
    assert!(ui.remote_accepts(epoch));
    ui.house.borrow_mut().confirm(
        7,
        "Close the shutter?".into(),
        Vec::new(),
        now_unix() as i64 + 30,
        false,
        ui.now(),
    );
    ui.render_house();
    assert!(w.ask().get_ask_shown());
    assert_eq!(call("screen.frame", json!({}))["hidden"], "confirm");
    assert!(!ui.remote_accepts(epoch));
    ui.house.borrow_mut().clear_question();
    ui.render_house();
    assert!(ui.remote_accepts(epoch));
    // The intercom ringing, listening or in a call: the room's microphone, only for who is
    // there.
    use crate::intercom::{Shown, View};
    let window = |shown| {
        ui.apply(UiCommand::Intercom(Some(View {
            shown,
            name: "Kitchen".into(),
            what: String::new(),
        })))
    };
    for shown in [
        Shown::Incoming,
        Shown::Calling { rings: true },
        Shown::Record { listening: true },
        Shown::Mine { listening: false },
        Shown::Theirs,
    ] {
        window(shown);
        assert_eq!(call("screen.frame", json!({}))["hidden"], "confirm");
        assert_eq!(
            call(
                "screen.input",
                json!({"events": [{"k": "d", "x": 0.5, "y": 0.5}]})
            )["error"],
            "screen_hidden"
        );
        assert!(!ui.remote_accepts(epoch));
    }
    // One that only tells (a message stays ten minutes) does not hide the screen.
    for shown in [
        Shown::Message {
            heard: false,
            again: true,
        },
        Shown::MissedCall,
        Shown::Sent,
    ] {
        window(shown);
        assert!(ui.remote_accepts(epoch), "{shown:?}");
    }
    ui.apply(UiCommand::Intercom(None));
    assert!(ui.remote_accepts(epoch));
    // The memories, the conversations and the agenda: read only on the device.
    for page in ["memories", "chat", "agenda"] {
        w.set_page(page);
        assert_eq!(
            call("screen.frame", json!({}))["hidden"],
            "private",
            "{page}"
        );
        assert!(!ui.remote_accepts(epoch), "{page}");
    }
    // Installing an update and Home Assistant's link: in front of the device only.
    for (page, why) in [("update", "update"), ("ha", "ha_setup")] {
        w.set_page(page);
        assert_eq!(call("screen.frame", json!({}))["hidden"], why, "{page}");
        assert!(!ui.remote_accepts(epoch), "{page}");
    }
    w.set_page("board");
    assert!(ui.remote_accepts(epoch));
    w.set_page("home");
    assert!(ui.remote_accepts(epoch));
    // Touches still queued when a session ends go with it (the next one starts empty).
    let tap_ev =
        json!({"events": [{"k": "d", "x": 0.5, "y": 0.5}, {"k": "u", "x": 0.5, "y": 0.5}]});
    assert_eq!(call("screen.input", tap_ev)["ok"], true);
    assert_eq!(rx.len(), 2);
    // Ended while the sessions were busy answering: no sign, no frame, then the tick ends it.
    {
        let _busy = ui.panel_sessions.borrow_mut();
        ui.remote_end(crate::panel::remote::End::Screen);
    }
    assert_eq!(w.panel().get_remote_sign(), "");
    assert!(
        !ui.remote_accepts(epoch),
        "touches of the old session dropped"
    );
    assert_eq!(ui.remote_hidden_now(), Some("ended"));
    assert!(rx.is_empty(), "the ended session's touches are dropped");
    assert!(ui.panel_sessions.borrow().remote.active());
    ui.tick_remote();
    assert!(!ui.panel_sessions.borrow().remote.active());
    assert_eq!(call("screen.start", json!({}))["error"], "screen_stopped");
    ui.panel_sessions.borrow_mut().remote = Default::default();
    assert_eq!(call("screen.start", json!({}))["ok"], true);
    // Stop on the sign: gone at once, and nobody may start for a while.
    w.panel().invoke_remote_stop();
    assert_eq!(w.panel().get_remote_sign(), "");
    assert_eq!(call("screen.start", json!({}))["error"], "screen_stopped");
    // The switch off ends a session too.
    ui.panel_sessions.borrow_mut().remote = Default::default();
    assert_eq!(call("screen.start", json!({}))["ok"], true);
    crate::settings_model::commit(&*ui, Change::PanelScreen(false));
    assert_eq!(w.panel().get_remote_sign(), "");
    assert!(!ui.panel_sessions.borrow().remote.active());
    // Ask first: switched off only through the warning; then a start is in control at once.
    crate::settings_model::commit(&*ui, Change::PanelScreen(true));
    w.set_page("panel");
    ui.refresh_settings();
    w.set_dialog("");
    tap(1172.0, 318.0);
    assert_eq!(w.get_dialog(), "remote-confirm-off");
    assert!(
        w.panel().get_remote_confirm(),
        "not before the warning is confirmed"
    );
    // The warning is the screen's own: never sent, never touched.
    assert!(!remote_ui::remote_dialog_allowed(&w.get_dialog()));
    w.set_dialog("");
    w.panel().invoke_remote_confirm_toggled(false);
    assert!(!w.panel().get_remote_confirm());
    ui.flush_settings();
    assert!(!Settings::in_dir(&dir).panel_screen_confirm());
    ui.panel_sessions.borrow_mut().remote = Default::default();
    w.set_page("home");
    assert_eq!(call("screen.start", json!({}))["ok"], true);
    assert!(call("screen.start", json!({})).get("waiting").is_none());
    assert_eq!(w.panel().get_remote_sign(), "Controlled by Chrome on macOS");
    // On again at once.
    crate::settings_model::commit(&*ui, Change::PanelScreenConfirm(true));
    assert!(w.panel().get_remote_confirm());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Nothing is asked at night, with do not disturb, during a conversation or over a dialog.
#[test]
fn panel_asks_only_when_it_may() {
    let (ui, dir) = headless_ui("panel-quiet");
    assert!(ui.screen.settings().get_suspend_shown());
    crate::settings_model::commit(&*ui, Change::Panel(true));
    let ask = |peer: &str| ui.panel_call(&json!({"op": "pair.request", "peer": peer}));
    ui.desk.borrow_mut().night_now = true;
    assert_eq!(ask("192.0.2.1")["error"], "cannot_ask");
    ui.desk.borrow_mut().night_now = false;
    ui.view.set(Phase::Speaking);
    assert_eq!(ask("192.0.2.1")["error"], "cannot_ask");
    ui.view.set(Phase::Home);
    ui.screen.set_dialog("suspend");
    assert_eq!(ask("192.0.2.1")["error"], "cannot_ask");
    ui.screen.set_dialog("");
    ui.set_dnd(Some(now_unix() as u64 + 600));
    assert_eq!(ask("192.0.2.1")["error"], "cannot_ask");
    ui.set_dnd(None);
    // Put to sleep with Vol+ and Vol−: nothing lights it up until it wakes.
    ui.panel.borrow_mut().keys_asleep = true;
    assert_eq!(ask("192.0.2.1")["error"], "cannot_ask");
    ui.panel.borrow_mut().keys_asleep = false;
    let r = ask("192.0.2.1");
    assert_eq!(r["ok"], true);
    assert_eq!(ui.screen.get_dialog(), "panel-ask");
    // Switched off while it waits: the dialog goes, the browser hears no, nobody counted.
    crate::settings_model::commit(&*ui, Change::Panel(false));
    assert_eq!(ui.screen.get_dialog(), "");
    crate::settings_model::commit(&*ui, Change::Panel(true));
    let st = ui.panel_call(&json!({"op": "pair.status", "id": r["id"]}));
    assert_eq!(st["status"], "refused");
    ui.panel_sessions.borrow_mut().skip_pause();
    assert_eq!(ask("192.0.2.1")["ok"], true);
    let _ = std::fs::remove_dir_all(&dir);
}
