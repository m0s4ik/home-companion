// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The intercom's window and page.

use super::*;

/// The intercom's buttons pressed from the remote screen: none that opens the room's
/// microphone, from its widget or from a message's window; what only listens or closes, yes.
#[test]
fn the_remote_screen_never_opens_the_intercoms_microphone() {
    use crate::intercom::{Button, Cmd, Press, Shown, View};
    let (ui, dir, rx) = headless_ui_rx("remote-intercom");
    let w = &ui.screen;
    let sent = || -> Vec<Cmd> {
        rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Ui(UiEvent::Intercom(c)) => Some(c),
                _ => None,
            })
            .collect()
    };
    let press = || {
        for (action, room) in [
            ("call", "Kitchen"),
            ("message", "Kitchen"),
            ("all", ""),
            ("reply", ""),
            ("listen", ""),
        ] {
            w.intercom()
                .invoke_intercom_action(action.into(), room.into());
        }
        ui.apply(UiCommand::Intercom(Some(View {
            shown: Shown::Message {
                heard: true,
                again: true,
            },
            name: "Kitchen".into(),
            what: String::new(),
        })));
        w.intercom().invoke_intercom_answered(true);
        w.intercom().invoke_intercom_answered(false);
        w.intercom().invoke_intercom_closed();
    };
    ui.press_starts(true);
    press();
    // The widget's Listen, the window's Repeat (it only plays) and its cross.
    let listen = Cmd::Press(Press::Listen);
    let (again, close) = (Cmd::Button(Button::No), Cmd::Button(Button::Close));
    assert_eq!(sent(), [listen, again, close]);
    // The finger of someone in the room: all of them.
    ui.press_starts(false);
    press();
    assert_eq!(sent().len(), 8);
    drop(ui);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The intercom's window over Home Assistant's view takes every touch, as its dialog does
/// anywhere else: its buttons, and a tap around a card that only tells, which closes it.
#[test]
fn the_intercoms_touches_over_home_assistants_view() {
    use crate::intercom::{Shown, View};
    let (ui, dir) = headless_ui("intercom-overlay");
    for shown in [
        Shown::Incoming,
        Shown::Theirs,
        Shown::Message {
            heard: false,
            again: true,
        },
        Shown::MissedCall,
    ] {
        ui.show_intercom(Some(&View {
            shown,
            name: "Kitchen".into(),
            what: String::new(),
        }));
        for (x, y) in [(640.0, 480.0), (450.0, 520.0), (20.0, 780.0)] {
            assert!(ui.house_overlay(x, y), "{shown:?} at {x}, {y}");
        }
        ui.show_intercom(None);
        assert!(!ui.house_overlay(640.0, 480.0), "{shown:?} closed");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Every button of the intercom's page, touched on a real (headless) screen, asks the core.
#[test]
fn intercom_buttons_reach_the_core() {
    use crate::intercom::{Cmd, Press};
    use slint::LogicalPosition;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir, rx) = headless_ui_rx("intercom-taps");
    let w = &ui.screen;
    let tap = |x: f32, y: f32| {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        w.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        w.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
        slint::platform::update_timers_and_animations();
        rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Ui(UiEvent::Intercom(Cmd::Press(p))) => Some(p),
                _ => None,
            })
            .collect::<Vec<Press>>()
    };
    ui.show(Phase::Home);
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Next.into(), WidgetKind::Intercom.into()];
    ui.desk.borrow_mut().upcoming = vec![(now_unix() as i64 + 3600, "Dentist".into())];
    ui.refresh_home();
    assert_eq!(
        w.home().get_widget_count(),
        1,
        "the rooms are not known yet"
    );
    let home = |rooms, last| {
        let h = samples::intercom_home(&ui.locale.borrow(), rooms, last);
        ui.apply(UiCommand::IntercomHome(h));
    };
    home(2, None);
    assert_eq!(w.home().get_widget_count(), 2);
    let shown = ui.widget.borrow_mut().swipe(1, Instant::now()).unwrap();
    ui.show_widget(&shown);
    assert_eq!(w.home().get_widget_kind(), "intercom");
    let (a, b) = ("Kitchen".to_string(), "Living room".to_string());
    // The header, then the two tiles' keys at the bottom of the panel (y 312..584).
    assert_eq!(tap(1060.0, 348.0), [Press::All]);
    assert_eq!(tap(538.0, 530.0), [Press::Message(a.clone())]);
    assert_eq!(tap(723.0, 530.0), [Press::Call(a.clone())]);
    assert_eq!(tap(932.0, 530.0), [Press::Message(b.clone())]);
    assert_eq!(tap(1117.0, 530.0), [Press::Call(b)]);
    // A room's name, the title: nothing.
    assert_eq!(tap(500.0, 420.0), []);
    assert_eq!(tap(500.0, 340.0), []);
    // One room under the last message.
    home(1, Some(false));
    assert_eq!(tap(934.0, 416.0), [Press::Listen]);
    assert_eq!(tap(1126.0, 416.0), [Press::Reply]);
    assert_eq!(tap(940.0, 512.0), [Press::Message(a.clone())]);
    assert_eq!(tap(1120.0, 512.0), [Press::Call(a)]);
    // Nobody else: nothing to touch.
    home(0, None);
    assert_eq!(tap(1060.0, 348.0), []);
    assert_eq!(w.get_page(), "home");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The widget's one line, touched away from its key, opens the Intercom page: every room,
/// the same buttons; back and a minute alone go home. The full size opens nothing.
#[test]
fn the_intercoms_line_opens_its_page() {
    use crate::intercom::{Cmd, Press};
    let (ui, dir, rx) = headless_ui_rx("intercom-page");
    let w = &ui.screen;
    let asked = || {
        rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Ui(UiEvent::Intercom(c)) => Some(c),
                _ => None,
            })
            .collect::<Vec<Cmd>>()
    };
    let home = |rooms, last| {
        let h = samples::intercom_home(&ui.locale.borrow(), rooms, last);
        ui.apply(UiCommand::IntercomHome(h));
    };
    ui.show(Phase::Home);
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Intercom.into()];
    home(2, None);
    assert_eq!(
        (w.home().get_widget_slots(), w.home().get_widget_kind()),
        (3, "intercom".into())
    );
    assert!(!w.home().get_widget_tappable());
    tap_on(w, 500.0, 420.0);
    assert_eq!((w.get_page(), asked()), ("home".into(), vec![]));
    // A timer's card: one line is left, at y 412.
    ui.desk.borrow_mut().timers = vec![TimerView {
        id: "a".into(),
        name: "Eggs".into(),
        left: "07:42".into(),
        fraction: 0.5,
        paused: false,
        due_unix: 0.0,
    }];
    ui.refresh_home();
    assert_eq!(w.home().get_widget_slots(), 1);
    // Its key still acts by itself.
    tap_on(w, 1090.0, 456.0);
    assert_eq!(
        (w.get_page(), asked()),
        ("home".into(), vec![Cmd::Press(Press::All)])
    );
    let open = || {
        tap_on(w, 600.0, 456.0);
        assert_eq!(w.get_page(), "intercom");
        assert_eq!(asked(), [Cmd::AskRooms { now: true }], "as they are now");
    };
    open();
    assert_eq!(
        ui.widget_opened.get(),
        Some(WidgetPage::from(WidgetKind::Intercom))
    );
    assert_eq!(w.intercom().get_intercom_page_title(), "Intercom");
    let rooms = || slint::Model::row_count(&w.intercom().get_intercom_rooms());
    assert_eq!(
        (rooms(), w.intercom().get_intercom_last_shown()),
        (2, false)
    );
    let press = |x: f32, y: f32| {
        tap_on(w, x, y);
        asked()
    };
    let (a, b) = ("Kitchen".to_string(), "Living room".to_string());
    assert_eq!(press(600.0, 148.0), [Cmd::Press(Press::All)]);
    assert_eq!(press(538.0, 346.0), [Cmd::Press(Press::Message(a.clone()))]);
    assert_eq!(press(1117.0, 346.0), [Cmd::Press(Press::Call(b))]);
    assert_eq!(press(500.0, 230.0), [], "a room's name");
    assert_eq!(w.get_page(), "intercom", "it stays, as the other pages do");
    // It follows what happens: a message comes, a room goes.
    home(1, Some(false));
    assert_eq!((rooms(), w.intercom().get_intercom_last_shown()), (1, true));
    assert_eq!(press(934.0, 216.0), [Cmd::Press(Press::Listen)]);
    assert_eq!(press(1126.0, 216.0), [Cmd::Press(Press::Reply)]);
    // More rooms than the widget holds: all of them.
    home(7, Some(true));
    assert_eq!(rooms(), 7);
    tap_on(w, 440.0, 64.0);
    assert_eq!(w.get_page(), "home");
    // The line of the last message opens it too, away from Listen and Reply.
    open();
    ui.desk.borrow_mut().touched = Instant::now().checked_sub(PAGE_IDLE + Duration::from_secs(1));
    ui.tick_clock();
    assert_eq!(w.get_page(), "home", "left alone");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Home Assistant says that its satellites changed, or is back (they may have changed
/// meanwhile): the rooms are asked again, and this device's own satellite looked for.
#[test]
fn a_change_in_home_assistant_asks_the_rooms_again() {
    use crate::ha::setup::{Setup, SetupCmd};
    let (ui, dir, rx) = headless_ui_rx("intercom-rooms");
    let (setup, cmds, _events) = Setup::by_hand();
    ui.set_ha_setup(setup);
    let link = |up| HubMsg::Link { up, last_seen: 0 };
    for (msg, asked) in [
        (HubMsg::RoomsChanged, true),
        (link(false), false),
        (link(true), true),
    ] {
        let what = format!("{msg:?}");
        ui.apply_hub(msg);
        let rooms = rx.try_iter().any(|e| {
            matches!(
                e,
                CoreEvent::Ui(UiEvent::Intercom(crate::intercom::Cmd::AskRooms {
                    now: false
                }))
            )
        });
        let own = cmds.try_iter().any(|c| c == SetupCmd::Satellite);
        assert_eq!((rooms, own), (asked, asked), "{what}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A message's window, touched on a real (headless) screen: Repeat only where its voice is
/// kept, and with it the window still closes, by its cross and by a tap around it.
#[test]
fn a_messages_window_repeats_and_closes() {
    use crate::intercom::{Button, Cmd, Shown, View};
    use slint::LogicalPosition;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir, rx) = headless_ui_rx("intercom-message-taps");
    let w = &ui.screen;
    let tap = |x: f32, y: f32| {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        w.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        w.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
        slint::platform::update_timers_and_animations();
        rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Ui(UiEvent::Intercom(Cmd::Button(b))) => Some(b),
                _ => None,
            })
            .collect::<Vec<Button>>()
    };
    ui.show(Phase::Home);
    let window = |heard, again| {
        ui.apply(UiCommand::Intercom(Some(View {
            shown: Shown::Message { heard, again },
            name: "Kitchen".into(),
            what: String::new(),
        })))
    };
    let (left, right) = ((646.0, 489.0), (938.0, 489.0));
    let (cross, around) = ((1118.0, 279.0), (830.0, 120.0));
    for heard in [true, false] {
        window(heard, true);
        assert_eq!(w.intercom().get_intercom_no(), "Repeat");
        assert_eq!(w.intercom().get_intercom_text().contains("Repeat"), !heard);
        assert_eq!(tap(left.0, left.1), [Button::No]);
        assert_eq!(tap(right.0, right.1), [Button::Yes]);
        assert_eq!(tap(cross.0, cross.1), [Button::Close]);
        assert_eq!(tap(around.0, around.1), [Button::Close]);
        // No voice to play: Reply alone, on the whole width.
        window(heard, false);
        assert_eq!(w.intercom().get_intercom_no(), "");
        assert!(!w.intercom().get_intercom_text().contains("Repeat"));
        assert_eq!(tap(left.0, left.1), [Button::Yes]);
        assert_eq!(tap(cross.0, cross.1), [Button::Close]);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// What rings in another room: the card says it, by name if it is known, and its Stop reaches the core, also from the remote screen (it opens no microphone).
#[test]
fn a_bell_of_another_room_is_stopped_from_its_card() {
    use crate::intercom::{Button, Cmd, Shown, View};
    let (ui, dir, rx) = headless_ui_rx("far-bell");
    let w = &ui.screen;
    let show = |stopping: bool, name: &str| {
        ui.apply(UiCommand::Intercom(Some(View {
            shown: Shown::FarBell {
                asked: false,
                stopping,
            },
            name: "Kitchen".into(),
            what: name.into(),
        })));
        let i = w.intercom();
        (
            i.get_intercom_title().to_string(),
            i.get_intercom_no().to_string(),
            i.get_intercom_closable(),
        )
    };
    let stop = |t: &str| (t.to_string(), "Stop".to_string(), true);
    assert_eq!(show(false, "Pasta"), stop("Kitchen: Pasta is ringing"));
    assert_eq!(show(false, ""), stop("A timer in Kitchen"));
    let hint = w.intercom().get_intercom_text().to_string();
    assert_eq!(hint, "Touch Stop, or say «Okay Alfred, stop»");
    while rx.try_recv().is_ok() {}
    for remote in [true, false] {
        ui.press_starts(remote);
        w.intercom().invoke_intercom_answered(false);
    }
    let sent: Vec<Cmd> = (rx.try_iter())
        .filter_map(|e| match e {
            CoreEvent::Ui(UiEvent::Intercom(c)) => Some(c),
            _ => None,
        })
        .collect();
    assert_eq!(sent, [Cmd::Button(Button::No), Cmd::Button(Button::No)]);
    // On its way: nothing to press twice.
    assert_eq!(show(true, "Pasta").1, "");
    drop(ui);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A reminder of another room: full screen like one of this device's, with where it comes from;
/// its OK, or ten minutes more, goes back there, and it goes when that room closes it.
#[test]
fn a_reminder_of_another_room_is_answered_to_it() {
    let (ui, dir, rx) = headless_ui_rx("far-reminder");
    let answers = || -> Vec<(String, bool)> {
        (rx.try_iter())
            .filter_map(|e| match e {
                CoreEvent::Ui(UiEvent::Intercom(crate::intercom::Cmd::Reminded { key, later })) => {
                    Some((key, later))
                }
                _ => None,
            })
            .collect()
    };
    let show = |key: &str| {
        ui.apply(UiCommand::FarReminder {
            key: key.into(),
            room: "Hall".into(),
            text: "The oven".into(),
            ago: 3,
        });
        assert!(ui.noticing(), "{key}");
        let d = ui.desk.borrow();
        assert_eq!(d.reminders[0].1, "Reminder · from Hall");
        assert_eq!(d.reminders[0].2, "The oven");
    };
    show("a");
    ui.notice_done(false);
    show("b");
    ui.notice_done(true);
    show("c");
    assert!(ui.ack_reminder(), "the card of the home");
    let all = [("a", false), ("b", true), ("c", false)];
    assert_eq!(answers(), all.map(|(k, l)| (k.to_string(), l)));
    show("d");
    ui.apply(UiCommand::FarReminderOver("d".into()));
    assert!(!ui.noticing() && ui.desk.borrow().reminders.is_empty());
    assert!(answers().is_empty());
    drop(ui);
    let _ = std::fs::remove_dir_all(&dir);
}

/// No card of another room's bell in the night, nor on a screen put to sleep on purpose; the one
/// asked for from here is there, and wakes only the night's.
#[test]
fn a_bell_of_another_room_lights_up_no_dark_screen() {
    use crate::intercom::{Cmd, Shown, View};
    let (ui, dir, rx) = headless_ui_rx("far-dark");
    let show = |asked: bool| {
        ui.apply(UiCommand::Intercom(Some(View {
            shown: Shown::FarBell {
                asked,
                stopping: false,
            },
            name: "Kitchen".into(),
            what: String::new(),
        })));
        let on = ui.intercom_window.get();
        ui.apply(UiCommand::Intercom(None));
        let unseen = (rx.try_iter())
            .filter(|e| matches!(e, CoreEvent::Ui(UiEvent::Intercom(Cmd::FarUnseen))))
            .count();
        (on, unseen)
    };
    let asleep = || ui.motion.borrow().awake.is_asleep();
    assert_eq!(show(false), (true, 0));
    ui.desk.borrow_mut().night_now = true;
    assert_eq!(show(false), (false, 1));
    assert_eq!(show(true), (true, 0));
    ui.desk.borrow_mut().night_now = false;
    for (asked, seen) in [(false, (false, 1)), (true, (true, 0))] {
        ui.sleep();
        assert!(asleep());
        assert_eq!(show(asked), seen);
        assert!(asleep(), "asked {asked}: it stays dark");
    }
    drop(ui);
    let _ = std::fs::remove_dir_all(&dir);
}

/// This device took a reminder back, and it was answered in its room after all: its card goes.
#[test]
fn a_reminder_done_in_its_room_goes_from_here() {
    let (ui, dir, _rx) = headless_ui_rx("far-done");
    (ui.desk.borrow_mut().reminders).push((5, "Reminder".into(), "The oven".into()));
    ui.apply(UiCommand::ReminderOver(4));
    assert_eq!(ui.desk.borrow().reminders.len(), 1);
    ui.apply(UiCommand::ReminderOver(5));
    assert!(ui.desk.borrow().reminders.is_empty());
    drop(ui);
    let _ = std::fs::remove_dir_all(&dir);
}
