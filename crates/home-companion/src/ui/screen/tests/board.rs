// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The board: its tiles by touch, its questions.

use super::*;

/// The board follows the finger: pulled in from the home's edge, across its pages and out
/// to the right from its first page. Let go short of a quarter of the screen (slowly), it
/// springs back; past it, it goes on. A drag that starts on a tile never taps it.
#[test]
fn the_board_follows_the_finger() {
    use crate::ui::webview::CasaScreen as _;
    use slint::LogicalPosition;
    use slint::Model;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir) = headless_ui("board-drag");
    let w = &ui.screen;
    let (hub, cmds) = std::sync::mpsc::channel();
    *ui.hub_tx.borrow_mut() = Some(hub);
    ui.show_demo_board(1);
    w.casa_set_edge("bottom");
    let button = PointerEventButton::Left;
    let tick = |ms: u64| {
        std::thread::sleep(Duration::from_millis(ms));
        slint::platform::update_timers_and_animations();
    };
    let at = |p: (f32, f32)| LogicalPosition::new(p.0, p.1);
    // Down, eight moves, `hold` ms still, then up (a slow drag is no flick).
    let press = |from: (f32, f32), to: (f32, f32)| {
        w.window()
            .dispatch_event(WindowEvent::PointerMoved { position: at(from) });
        w.window().dispatch_event(WindowEvent::PointerPressed {
            position: at(from),
            button,
        });
        for i in 1..=8 {
            let f = i as f32 / 8.0;
            let p = (from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f);
            w.window()
                .dispatch_event(WindowEvent::PointerMoved { position: at(p) });
        }
    };
    let lift = |to: (f32, f32)| {
        w.window().dispatch_event(WindowEvent::PointerReleased {
            position: at(to),
            button,
        });
    };
    let slow = |from: (f32, f32), to: (f32, f32)| {
        press(from, to);
        tick(300);
        lift(to);
    };
    let calls = || {
        cmds.try_iter()
            .filter(|c| matches!(c, HubCmd::Call { .. }))
            .count()
    };
    w.set_page("home");
    tick(450);
    // From the home's edge: under the finger while it moves.
    press((1265.0, 400.0), (1065.0, 400.0));
    assert!(w.board().get_board_finger());
    assert_eq!(w.board().get_board_pull(), 200.0);
    assert_eq!(w.get_page(), "home");
    tick(300);
    lift((1065.0, 400.0));
    assert_eq!(w.get_page(), "home", "200 px, slowly: back");
    assert!(!w.board().get_board_finger());
    assert_eq!(w.board().get_board_pull(), 0.0);
    tick(450);
    slow((1265.0, 400.0), (865.0, 400.0));
    assert_eq!(w.get_page(), "board", "400 px: in");
    tick(450);
    let _ = calls();
    // Across the pages, starting on a tile (the floor lamp).
    press((220.0, 340.0), (20.0, 340.0));
    assert_eq!(
        w.board().get_board_slide(),
        -200.0,
        "the pages follow the finger"
    );
    tick(300);
    lift((20.0, 340.0));
    assert_eq!(w.board().get_board_slide(), 0.0, "200 px, slowly: back");
    tick(450);
    assert_eq!(
        (
            w.board().get_board_index(),
            w.board().get_board_title().as_str()
        ),
        (0, "Living room")
    );
    slow((620.0, 340.0), (220.0, 340.0));
    assert_eq!(
        w.board().get_board_slide(),
        -1280.0,
        "on its way to the next page"
    );
    tick(300);
    assert_eq!(w.board().get_board_slide(), 0.0);
    assert_eq!(
        (
            w.board().get_board_index(),
            w.board().get_board_title().as_str()
        ),
        (1, "Night")
    );
    assert_eq!(
        w.board().get_board_prev_tiles().row_count(),
        15,
        "the first page beside it"
    );
    assert_eq!(w.board().get_board_next_tiles().row_count(), 0);
    assert_eq!(calls(), 0, "no tile tapped by a drag");
    // Past the last page: it only gives a little.
    press((620.0, 500.0), (220.0, 500.0));
    assert_eq!(w.board().get_board_slide(), -100.0);
    lift((220.0, 500.0));
    tick(450);
    assert_eq!(w.board().get_board_index(), 1);
    // Back to the first, then out to the right: a short one stays, a long one goes home.
    slow((220.0, 500.0), (620.0, 500.0));
    tick(450);
    assert_eq!(w.board().get_board_index(), 0);
    press((220.0, 500.0), (420.0, 500.0));
    assert_eq!(
        w.board().get_board_back(),
        200.0,
        "the page goes out with the finger"
    );
    assert_eq!(w.board().get_board_slide(), 0.0);
    tick(300);
    lift((420.0, 500.0));
    assert_eq!(w.get_page(), "board", "200 px, slowly: back in");
    assert_eq!(w.board().get_board_back(), 0.0);
    tick(450);
    slow((220.0, 500.0), (620.0, 500.0));
    assert_eq!(w.get_page(), "home", "400 px: home");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A page left alone goes home after a minute; the board stays, like Home Assistant's view.
#[test]
fn the_board_stays_when_left_alone() {
    let (ui, dir) = headless_ui("board-alone");
    let w = &ui.screen;
    let long_ago = Instant::now().checked_sub(PAGE_IDLE + Duration::from_secs(1));
    for (page, after) in [("more", "home"), ("board", "board")] {
        w.set_page(page);
        ui.desk.borrow_mut().touched = long_ago;
        ui.tick_clock();
        assert_eq!(w.get_page(), after, "{page} left alone");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The board's home button: shown by a touch on the board where Home Assistant's view's
/// rests, gone 4 s after the last touch; dragged, it rests on the nearest edge, saved for
/// the view too.
#[test]
fn the_boards_home_button() {
    use crate::ui::webview::{controls::Place, saved_place};
    let (ui, dir) = headless_ui("board-home");
    let w = &ui.screen;
    w.set_page("board");
    ui.wake(WakeSource::Touch);
    assert!(w.get_board_home_shown());
    let (x, y) = Place::default().xy();
    assert_eq!(
        (w.board().get_board_home_x(), w.board().get_board_home_y()),
        (x, y)
    );
    ui.tick_clock();
    assert!(
        w.get_board_home_shown(),
        "still there right after the touch"
    );
    ui.desk.borrow_mut().touched = Instant::now().checked_sub(Duration::from_secs(5));
    ui.tick_clock();
    assert!(!w.get_board_home_shown(), "gone after a while");
    ui.board_home_moved(30.0, 300.0);
    let p = saved_place(&dir);
    assert_eq!((p.edge.name(), p.offset), ("left", 300.0));
    assert_eq!(
        (w.board().get_board_home_x(), w.board().get_board_home_y()),
        p.xy()
    );
    // A touch on another page does not bring it.
    w.set_page("more");
    ui.wake(WakeSource::Touch);
    assert!(!w.get_board_home_shown());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A headless Ui on its own state directory, Home Assistant not linked, no first start.
/// The board on a real (headless) screen: replaced and saved, followed by the hub, a tap
/// sent at once and waiting for its state, a failure shown, a shutter asking first, a
/// level sent at most every 300 ms and when the finger lifts, and one question at a time
/// with the brain's.
/// The empty board explains itself the first time only.
#[test]
fn the_empty_boards_first_time() {
    let (ui, dir) = headless_ui("board-intro");
    let w = &ui.screen;
    w.set_page("board");
    ui.on_page("board");
    assert_eq!(w.get_dialog(), "board-intro");
    w.set_dialog("");
    ui.on_page("home");
    ui.on_page("board");
    assert_eq!(w.get_dialog(), "", "once");
    assert!(Settings::in_dir(&dir).board_intro_seen());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_board_with_tiles_needs_no_introduction() {
    let (ui, dir) = headless_ui("board-intro-tiles");
    let (b, ..) = board_ui::demo_board(false);
    assert!(ui.replace_board(b).is_empty());
    ui.on_page("board");
    assert_eq!(ui.screen.get_dialog(), "");
    assert!(!Settings::in_dir(&dir).board_intro_seen());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_boards_taps_levels_and_question() {
    use board_ui::Place;
    use slint::Model;
    let (ui, dir) = headless_ui("board");
    let w = &ui.screen;
    let (hub, cmds) = std::sync::mpsc::channel();
    *ui.hub_tx.borrow_mut() = Some(hub);
    let (b, states, curves) = board_ui::demo_board(false);
    ui.ha_curves.borrow_mut().extend(curves);
    assert!(ui.replace_board(b).is_empty());
    assert_eq!(Settings::in_dir(&dir).board().pages.len(), 2, "saved");
    assert!(w.board().get_board_handle());
    let want = cmds
        .try_iter()
        .filter_map(|c| match c {
            HubCmd::SetWidgets(w) => Some(w),
            _ => None,
        })
        .last()
        .unwrap();
    assert!(want.tiles.contains(&"cover.living_room".to_string()));
    assert_eq!(
        want.tile_curves,
        [
            "sensor.outdoor_temperature",
            "sensor.power",
            "sensor.indoor_humidity"
        ]
    );
    ui.apply_hub(HubMsg::Tiles(states));
    w.set_page("board");
    ui.render_board(false);
    assert_eq!(w.board().get_board_title(), "Living room");
    assert_eq!(
        (w.board().get_board_index(), w.board().get_board_count()),
        (0, 2)
    );
    let tile = |i: usize| w.board().get_board_tiles().row_data(i).unwrap();
    assert_eq!(w.board().get_board_tiles().row_count(), 15);
    assert_eq!(
        (tile(1).name.as_str(), tile(1).state.as_str()),
        ("Floor lamp", "on")
    );
    // A light: at once, then it waits for its state.
    ui.board_tap(Place::Page(0), 2);
    let sent = |cmds: &std::sync::mpsc::Receiver<HubCmd>| {
        cmds.try_iter()
            .filter_map(|c| match c {
                HubCmd::Call {
                    id,
                    domain,
                    service,
                    entity_id,
                    data,
                } => Some((id, format!("{domain}.{service}"), entity_id, data)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let calls = sent(&cmds);
    assert_eq!(calls.len(), 1);
    assert_eq!(
        (calls[0].1.as_str(), calls[0].2.as_str()),
        ("homeassistant.toggle", "light.ceiling")
    );
    assert_eq!(tile(2).state, "pending");
    // Refused by Home Assistant: the tile says so.
    ui.apply_hub(HubMsg::Called {
        id: calls[0].0,
        ok: false,
        error: Some("no".into()),
    });
    assert_eq!(
        (tile(2).state.as_str(), tile(2).status.as_str()),
        ("failed", "Didn't work")
    );
    // The shutter asks first; No does nothing, Yes sends it.
    ui.board_tap(Place::Page(0), 6);
    assert!(sent(&cmds).is_empty());
    assert!(w.ask().get_ask_shown());
    assert_eq!(w.ask().get_ask_text(), "Close Shutter?");
    assert_eq!(w.ask().get_ask_names(), "Living room");
    assert!(!w.ask().get_ask_icon_path().is_empty());
    ui.board_answer(true, "screen");
    assert!(!w.ask().get_ask_shown());
    let calls = sent(&cmds);
    // What was asked ("Close …?"), not a toggle: a Yes after a wall switch closed it
    // does not open it.
    assert_eq!(
        (calls[0].1.as_str(), calls[0].2.as_str()),
        ("cover.close_cover", "cover.living_room")
    );
    // A level: the first value at once, the next within 300 ms waits, the finger's lift goes.
    ui.board_level(Place::Page(0), 0, 40, false);
    ui.board_level(Place::Page(0), 0, 45, false);
    ui.board_level(Place::Page(0), 0, 55, true);
    let calls = sent(&cmds);
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert_eq!(calls[0].3, json!({"brightness_pct": 40}));
    assert_eq!(calls[1].3, json!({"brightness_pct": 55}));
    // One question at a time: the brain's wins over a tile's, and a tile's waits for none.
    ui.board_tap(Place::Page(0), 6);
    assert!(w.ask().get_ask_shown());
    ui.house.borrow_mut().confirm(
        9,
        "Open the valve?".into(),
        Vec::new(),
        now_unix() as i64 + 30,
        false,
        ui.now(),
    );
    ui.render_house();
    assert_eq!(w.ask().get_ask_text(), "Open the valve?");
    assert_eq!(w.ask().get_ask_icon_path(), "");
    assert!(ui.tile_board.borrow().ask.is_none(), "the tile's is a No");
    ui.board_tap(Place::Page(0), 6);
    assert!(
        ui.tile_board.borrow().ask.is_none(),
        "refused while the brain asks"
    );
    assert_eq!(w.ask().get_ask_text(), "Open the valve?");
    assert!(sent(&cmds).is_empty());
    // Swiping across the pages.
    ui.house.borrow_mut().clear_question();
    ui.render_house();
    w.board().invoke_board_swiped(1);
    assert_eq!(w.board().get_board_title(), "Night");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The board reached with a finger on a real (headless) screen, as on the device: Home
/// Assistant's view hidden, its home button on the right edge, the normal and the compact
/// home. A swipe in from the home's right edge opens the board; there a tap on a tile, a
/// drag on a level's bar and a swipe to the right reach their handlers.
#[test]
fn the_board_by_touch_from_the_right_edge() {
    use crate::ui::webview::CasaScreen as _;
    use slint::LogicalPosition;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir) = headless_ui("board-touch");
    let w = &ui.screen;
    let (hub, cmds) = std::sync::mpsc::channel();
    *ui.hub_tx.borrow_mut() = Some(hub);
    ui.show_demo_board(1);
    assert!(w.board().get_board_handle());
    let button = PointerEventButton::Left;
    let drag = |from: (f32, f32), to: (f32, f32)| {
        let at = |p: (f32, f32)| LogicalPosition::new(p.0, p.1);
        w.window()
            .dispatch_event(WindowEvent::PointerMoved { position: at(from) });
        w.window().dispatch_event(WindowEvent::PointerPressed {
            position: at(from),
            button,
        });
        for i in 1..=8 {
            let f = i as f32 / 8.0;
            let p = (from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f);
            w.window()
                .dispatch_event(WindowEvent::PointerMoved { position: at(p) });
        }
        w.window().dispatch_event(WindowEvent::PointerReleased {
            position: at(to),
            button,
        });
    };
    // The board's page slides in (400 ms): let it come to its place.
    let settle = || {
        std::thread::sleep(Duration::from_millis(450));
        slint::platform::update_timers_and_animations();
    };
    let calls = || {
        cmds.try_iter()
            .filter_map(|c| match c {
                HubCmd::Call { entity_id, .. } => Some(entity_id),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for edge in ["bottom", "right"] {
        w.casa_set_edge(edge);
        for compact in [false, true] {
            w.set_home_compact(compact);
            let case = format!("edge {edge}, compact {compact}");
            w.set_page("home");
            settle();
            // A swipe in from the right edge, even one starting on its outer half. Past a quarter
            // of the screen: a shorter one counts only when quick, and a busy machine is not.
            for x in [1260.0, 1275.0] {
                w.set_page("home");
                settle();
                drag((x, 400.0), (900.0, 400.0));
                assert_eq!(w.get_page(), "board", "{case}, from {x}");
            }
            settle();
            let _ = calls();
            // A tap on a tile (the floor lamp).
            drag((120.0, 340.0), (120.0, 340.0));
            assert_eq!(calls(), ["light.floor_lamp"], "{case}: tap");
            // A drag along a level's bar (the living room's lights, four cells of the
            // first row).
            drag((300.0, 200.0), (700.0, 200.0));
            assert!(
                calls().iter().any(|e| e == "light.living_room"),
                "{case}: level"
            );
            // A swipe to the right on the first page: back home.
            drag((500.0, 700.0), (900.0, 700.0));
            assert_eq!(w.get_page(), "home", "{case}: back");
            // A tap on the edge strip opens nothing (once the board is gone: a tap while it
            // slides away is still on its tiles).
            settle();
            drag((1260.0, 500.0), (1260.0, 500.0));
            assert_eq!(w.get_page(), "home", "{case}: tap");
        }
    }
    // The mirror's own swipe in from the home button's edge (here the right one) goes home.
    w.set_mirror(true, "Phone", 1280, 800);
    w.set_page("mirror");
    settle();
    drag((1270.0, 400.0), (1000.0, 400.0));
    assert_eq!(w.get_page(), "home", "the mirror's edge swipe");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The done card's pop-up and its strip over Home Assistant's view take their touches: the
/// pop-up all of them (its Undo, its ✕, a tap around it), whichever window it comes from;
/// the strip where it is drawn, on a wider layout too.
#[test]
fn the_done_cards_touches_over_home_assistants_view() {
    let (ui, dir) = headless_ui("house-overlay");
    assert!(!ui.house_overlay(640.0, 400.0));
    let now = Instant::now();
    ui.house
        .borrow_mut()
        .changed(1, "Kitchen light: off".into(), true, now);
    assert!(ui.house.borrow().popup());
    for (x, y) in [(640.0, 480.0), (640.0, 60.0), (20.0, 780.0)] {
        assert!(ui.house_overlay(x, y), "the pop-up at {x}, {y}");
    }
    // Its window closed: the strip at the top, its own touches only.
    assert!(ui.house.borrow_mut().close_popup());
    assert!(ui.house_overlay(310.0, 60.0) && ui.house_overlay(970.0, 60.0));
    for (x, y) in [(640.0, 480.0), (300.0, 60.0), (980.0, 60.0), (640.0, 120.0)] {
        assert!(!ui.house_overlay(x, y), "beside the strip at {x}, {y}");
    }
    // The same question's window once it is done (a shutter after its yes).
    ui.house
        .borrow_mut()
        .confirm(2, "Close?".into(), Vec::new(), 100, false, 0.0);
    ui.house.borrow_mut().pending(2, 0);
    ui.house
        .borrow_mut()
        .changed(2, "Blind: closed".into(), true, now);
    ui.house
        .borrow_mut()
        .confirm_done(2, Some(true), "voice", Vec::new(), now);
    assert!(ui.house.borrow().ask.is_none() && ui.house.borrow().popup_from_ask());
    assert!(
        ui.house_overlay(640.0, 480.0),
        "the question's window, done"
    );
    // A panel wider than 16:10 (1600 logical pixels): the strip is centred there.
    ui.house.borrow_mut().close_popup();
    crate::ui::fit::set_layout_width(1600.0);
    let hits = [320.0, 470.0, 1130.0, 1140.0].map(|x| ui.house_overlay(x, 60.0));
    crate::ui::fit::set_layout_width(crate::ui::fit::LAYOUT_W);
    assert_eq!(hits, [false, true, true, false]);
    let _ = std::fs::remove_dir_all(dir);
}

/// A finger on a level's bar keeps it while the board is drawn again under it (its own
/// calls, a state from Home Assistant): the last value goes, and its lift is no tap on the
/// icon (which would switch the light off).
#[test]
fn a_level_keeps_the_finger_while_its_board_changes() {
    use slint::platform::{PointerEventButton, WindowEvent};
    use slint::{LogicalPosition, Model as _};
    let (ui, dir) = headless_ui("board-drag");
    let w = &ui.screen;
    let (hub, cmds) = std::sync::mpsc::channel();
    *ui.hub_tx.borrow_mut() = Some(hub);
    ui.show_demo_board(1);
    w.set_page("board");
    ui.render_board(true);
    std::thread::sleep(Duration::from_millis(450));
    slint::platform::update_timers_and_animations();
    let _ = cmds.try_iter().count();
    let button = PointerEventButton::Left;
    let at = |x: f32| LogicalPosition::new(x, 200.0);
    let moved = |x: f32| {
        w.window()
            .dispatch_event(WindowEvent::PointerMoved { position: at(x) })
    };
    moved(300.0);
    w.window().dispatch_event(WindowEvent::PointerPressed {
        position: at(300.0),
        button,
    });
    for (i, x) in [350.0, 450.0, 550.0, 650.0, 700.0].into_iter().enumerate() {
        moved(x);
        // Home Assistant tells the light's new level meanwhile.
        let mut states = ui.tile_board.borrow().states.clone();
        states
            .by_id
            .get_mut("light.living_room")
            .unwrap()
            .brightness = Some(60.0 + i as f64);
        ui.board_states(states);
    }
    w.window().dispatch_event(WindowEvent::PointerReleased {
        position: at(700.0),
        button,
    });
    let calls: Vec<(String, i64)> = cmds
        .try_iter()
        .filter_map(|c| match c {
            HubCmd::Call {
                domain,
                service,
                entity_id,
                data,
                ..
            } => {
                assert_eq!(entity_id, "light.living_room");
                Some((
                    format!("{domain}.{service}"),
                    data["brightness_pct"].as_i64().unwrap_or(-1),
                ))
            }
            _ => None,
        })
        .collect();
    assert!(
        calls.len() >= 2 && calls.iter().all(|(s, _)| s == "light.turn_on"),
        "{calls:?}"
    );
    let (first, last) = (calls[0].1, calls[calls.len() - 1].1);
    assert!((38..=41).contains(&first), "{calls:?}");
    assert!((83..=86).contains(&last), "where it was let go: {calls:?}");
    // The widget's tiles: the same rows while they are the same tiles, a new model for others.
    let (b, states, curves) = board_ui::demo_board(false);
    let words = crate::ui::board::BoardWords::from_locale(&ui.locale.borrow());
    let icons = crate::ui::board::icons::Icons::default();
    let mut draws = crate::ui::board::draw::draws(
        &crate::ui::board::view(
            &b.widgets[0],
            &states,
            &curves,
            &Default::default(),
            &words,
            Instant::now(),
        ),
        crate::ui::board::draw::widget(),
        &icons,
        false,
    );
    let set = |d: &[crate::ui::board::draw::TileDraw]| {
        super::super::Screen::set_widget_tiles(w, d);
        w.board().get_widget_tiles()
    };
    let before = set(&draws);
    draws[0].state = "pending";
    assert!(set(&draws) == before, "the same tiles: their rows");
    assert_eq!(before.row_data(0).unwrap().state, "pending");
    draws[0].name = "Another".into();
    assert!(set(&draws) != before, "another tile: a new model");
    let _ = std::fs::remove_dir_all(dir);
}
