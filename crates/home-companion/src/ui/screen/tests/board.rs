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

/// A finger on a headless screen, and the calls that leave it for the hub.
struct Hand {
    ui: Rc<Ui<crate::ui::sw::CompanionWindow>>,
    cmds: std::sync::mpsc::Receiver<HubCmd>,
    dir: PathBuf,
}

impl Hand {
    /// The demo board's first page, in place.
    fn on_the_board(name: &str) -> Hand {
        let (ui, dir) = headless_ui(name);
        let (hub, cmds) = std::sync::mpsc::channel();
        *ui.hub_tx.borrow_mut() = Some(hub);
        ui.show_demo_board(1);
        ui.screen.set_page("board");
        let h = Hand { ui, cmds, dir };
        h.wait(450);
        h.calls();
        h
    }
    fn wait(&self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
        slint::platform::update_timers_and_animations();
    }
    fn send(&self, kind: crate::ui::touch::TouchKind, (x, y): (f32, f32)) {
        use crate::ui::touch::TouchKind;
        use slint::platform::{PointerEventButton, WindowEvent};
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        let w = self.ui.screen.window();
        w.dispatch_event(WindowEvent::PointerMoved { position });
        match kind {
            TouchKind::Down => w.dispatch_event(WindowEvent::PointerPressed { position, button }),
            TouchKind::Up => w.dispatch_event(WindowEvent::PointerReleased { position, button }),
            TouchKind::Move => {}
        }
    }
    fn down(&self, at: (f32, f32)) {
        self.send(crate::ui::touch::TouchKind::Down, at);
    }
    fn go(&self, at: (f32, f32)) {
        self.send(crate::ui::touch::TouchKind::Move, at);
    }
    fn up(&self, at: (f32, f32)) {
        self.send(crate::ui::touch::TouchKind::Up, at);
    }
    fn tap(&self, at: (f32, f32)) {
        self.down(at);
        self.up(at);
    }
    fn hold(&self, at: (f32, f32)) {
        self.down(at);
        self.wait(560);
        self.up(at);
    }
    /// [`Self::hold`], and the controls deaf to touches no more.
    fn open(&self, at: (f32, f32)) {
        self.hold(at);
        self.hear();
    }
    /// The sheet drawn (its 400 ms begin), then those over.
    fn hear(&self) {
        self.go((640.0, 790.0));
        self.wait(20);
        self.wait(420);
    }
    fn dialog(&self) -> String {
        self.ui.screen.get_dialog()
    }
    fn calls(&self) -> Vec<(String, String, serde_json::Value)> {
        self.cmds
            .try_iter()
            .filter_map(|c| match c {
                HubCmd::Call {
                    domain,
                    service,
                    entity_id,
                    data,
                    ..
                } => Some((format!("{domain}.{service}"), entity_id, data)),
                _ => None,
            })
            .collect()
    }
    /// Where the sheet draws the control `id` (the `n`th of them), by the dialog's own places.
    fn control(&self, id: &str, n: usize) -> (f32, f32) {
        use slint::Model;
        let b = self.ui.screen.board();
        let c = b
            .get_sheet_controls()
            .iter()
            .filter(|c| c.id == id)
            .nth(n)
            .unwrap_or_else(|| panic!("no {id}"));
        let (x, y) = self.sheet_at();
        (x + c.x + c.w / 2.0, y + c.y + c.h / 2.0)
    }
    /// The sheet's content on the screen: its top left, from the heights of Dialog
    /// (design/dialogs.slint), one line of title and one of state.
    fn sheet_at(&self) -> (f32, f32) {
        let b = self.ui.screen.board();
        let content = b.get_sheet_height();
        let power = if b.get_sheet_power().is_empty() {
            8.0
        } else {
            124.0
        };
        let (title, state) = (41.0, 32.0);
        let body = 104.0 + title + 8.0 + state;
        let tall = body + 32.0 + content + 24.0 + power;
        (640.0 - 384.0, (800.0 - tall) / 2.0 + body + 24.0)
    }
    /// The on/off button.
    fn power(&self) -> (f32, f32) {
        let (_, y) = self.sheet_at();
        (
            640.0,
            y + self.ui.screen.board().get_sheet_height() + 32.0 + 44.0,
        )
    }
}

impl Drop for Hand {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const LAMPS: (f32, f32) = (300.0, 120.0);
const LAMPS_BAR: (f32, f32) = (500.0, 200.0);
const FLOOR_LAMP: (f32, f32) = (120.0, 340.0);
const SHUTTER: (f32, f32) = (540.0, 510.0);
const MOVIE: (f32, f32) = (740.0, 340.0);

/// A tile held opens its controls and is not tapped too; a short press, a drag, a level's drag
/// and a tile without controls are what they were.
#[test]
fn a_tile_held_opens_its_controls() {
    let h = Hand::on_the_board("board-hold");
    h.tap(FLOOR_LAMP);
    assert_eq!((h.calls().len(), h.dialog().as_str()), (1, ""), "a tap");
    h.down(FLOOR_LAMP);
    h.wait(560);
    assert_eq!(h.dialog(), "tile", "while the finger is still down");
    assert_eq!(h.ui.screen.board().get_sheet_name(), "Floor lamp");
    h.up(FLOOR_LAMP);
    assert!(h.calls().is_empty(), "the lift is no tap");
    assert_eq!(h.dialog(), "tile", "nor a touch outside");
    h.hear();
    h.tap((60.0, 700.0));
    assert_eq!(h.dialog(), "", "a tap outside closes");
    assert!(h.calls().is_empty(), "and reaches no tile");
    // A level: on its name and on its bar; there the lift sets nothing.
    for at in [LAMPS, LAMPS_BAR] {
        h.hold(at);
        assert_eq!(h.dialog(), "tile", "{at:?}");
        assert!(h.calls().is_empty(), "{at:?}");
        h.ui.screen.set_dialog("");
    }
    // A finger that moves: the page's swipe, the bar's drag.
    h.down(FLOOR_LAMP);
    h.go((FLOOR_LAMP.0 - 20.0, FLOOR_LAMP.1));
    h.wait(560);
    assert_eq!(h.dialog(), "");
    assert_eq!(
        h.ui.screen.board().get_board_slide(),
        -20.0,
        "the pages follow"
    );
    h.up((FLOOR_LAMP.0 - 20.0, FLOOR_LAMP.1));
    h.wait(300);
    assert!(h.calls().is_empty());
    h.down(LAMPS_BAR);
    h.go((LAMPS_BAR.0 + 60.0, LAMPS_BAR.1));
    h.wait(560);
    assert_eq!(h.dialog(), "");
    h.up((LAMPS_BAR.0 + 60.0, LAMPS_BAR.1));
    assert!(h.calls().iter().all(|(s, ..)| s == "light.turn_on"));
    // No controls: however long, the tap it is.
    h.hold(MOVIE);
    assert_eq!(h.dialog(), "");
    assert_eq!(h.calls()[0].0, "scene.turn_on");
}

/// Every control of a light sends its call by touch.
#[test]
fn a_lights_controls_by_touch() {
    let h = Hand::on_the_board("board-sheet-light");
    h.open(LAMPS);
    let one = || {
        let c = h.calls();
        assert_eq!(c.len(), 1, "{c:?}");
        assert_eq!(c[0].1, "light.living_room");
        (c[0].0.clone(), c[0].2.clone())
    };
    h.tap(h.control("level", 0));
    assert_eq!(
        one(),
        ("light.turn_on".into(), json!({"brightness_pct": 50}))
    );
    h.tap(h.control("warmth", 0));
    assert_eq!(
        one(),
        ("light.turn_on".into(), json!({"color_temp_kelvin": 4250}))
    );
    let value = |id: &str| {
        use slint::Model;
        let rows = h.ui.screen.board().get_sheet_controls();
        rows.iter().find(|c| c.id == id).unwrap().value.to_string()
    };
    assert_eq!(
        (value("level"), value("warmth")),
        ("50%".into(), "4250 K".into())
    );
    h.tap(h.control("colour", 5));
    assert_eq!(
        one(),
        ("light.turn_on".into(), json!({"hs_color": [225, 100]}))
    );
    h.tap(h.power());
    assert_eq!(one(), ("homeassistant.toggle".into(), json!({})));
    h.wait(320);
    // A drag: the first value at once, the lift's last; the bar stays under the finger.
    let (x, y) = h.control("level", 0);
    h.down((x, y));
    h.go((x + 40.0, y));
    h.go((x + 80.0, y));
    h.up((x + 192.0, y));
    let c = h.calls();
    assert_eq!(c.first().unwrap().2, json!({"brightness_pct": 55}));
    assert_eq!(c.last().unwrap().2, json!({"brightness_pct": 75}));
    assert_eq!(value("level"), "75%");
    // Home Assistant says no: the sheet says so and goes back to what is.
    let last = h.ui.tile_board.borrow().next_id;
    h.ui.board_called(last, false, None);
    assert_eq!(value("level"), "60%");
    assert_eq!(h.ui.screen.board().get_sheet_status(), "Didn't work");
}

/// A cover moves only after the yes, whatever control is used; it stops at once.
#[test]
fn a_covers_controls_ask_but_stop() {
    let h = Hand::on_the_board("board-sheet-cover");
    h.open(SHUTTER);
    for (id, title, service, data) in [
        ("open", "Open Shutter?", "cover.open_cover", json!({})),
        ("close", "Close Shutter?", "cover.close_cover", json!({})),
        (
            "level",
            "Set Shutter to 50%?",
            "cover.set_cover_position",
            json!({"position": 50}),
        ),
    ] {
        h.tap(h.control(id, 0));
        assert!(h.calls().is_empty(), "{id} waits");
        assert!(h.ui.screen.ask().get_ask_shown(), "{id}");
        assert_eq!(h.ui.screen.ask().get_ask_text(), title);
        h.ui.board_answer(false, "screen");
        assert!(h.calls().is_empty(), "{id}: no");
        h.hear();
        h.tap(h.control(id, 0));
        h.ui.board_answer(true, "screen");
        assert_eq!(
            h.calls(),
            [(service.into(), "cover.living_room".into(), data)]
        );
        assert_eq!(h.dialog(), "tile", "back after the answer, for Stop");
        h.hear();
    }
    // A drag sends and asks nothing until the finger lifts.
    let (x, y) = h.control("level", 0);
    h.down((x, y));
    h.go((x + 192.0, y));
    assert!(h.calls().is_empty() && !h.ui.screen.ask().get_ask_shown());
    h.up((x + 192.0, y));
    assert_eq!(h.ui.screen.ask().get_ask_text(), "Set Shutter to 75%?");
    h.ui.board_answer(false, "screen");
    h.hear();
    // Still, Stop asks too: some motors would move.
    h.tap(h.control("stop", 0));
    assert!(h.calls().is_empty());
    assert_eq!(h.ui.screen.ask().get_ask_text(), "Stop Shutter?");
    assert!(
        h.ui.screen
            .ask()
            .get_ask_names()
            .starts_with("It is not moving")
    );
    h.ui.board_answer(false, "screen");
    h.hear();
    let mut s = h.ui.tile_board.borrow().states.clone();
    s.by_id.get_mut("cover.living_room").unwrap().state = "closing".into();
    h.ui.board_states(s);
    h.tap(h.control("stop", 0));
    assert!(!h.ui.screen.ask().get_ask_shown());
    assert_eq!(
        h.calls(),
        [(
            "cover.stop_cover".into(),
            "cover.living_room".into(),
            json!({})
        )]
    );
}

/// A cover that does not ask gets one position, where the finger lifts: from its controls and
/// from a tile with its bar.
#[test]
fn a_covers_position_goes_at_the_lift() {
    let h = Hand::on_the_board("board-cover-lift");
    let mut board = h.ui.tile_board.borrow().board.clone();
    let t = &mut board.pages[0].tiles;
    t[6].confirm = Some(false);
    t[0].entity_id = "cover.living_room".into();
    t[0].confirm = Some(false);
    h.ui.apply_board(board);
    let to = |p: i32| {
        let data = json!({ "position": p });
        let service = "cover.set_cover_position".to_string();
        (service, "cover.living_room".to_string(), data)
    };
    h.open(SHUTTER);
    let (x, y) = h.control("level", 0);
    h.down((x, y));
    for dx in [20.0, 60.0, 120.0] {
        h.go((x + dx, y));
        h.wait(320);
    }
    assert!(h.calls().is_empty());
    h.up((x + 192.0, y));
    assert_eq!(h.calls(), [to(75)]);
    h.ui.screen.set_dialog("");
    for (v, done) in [(20, false), (30, false), (40, true)] {
        h.ui.board_level(board_ui::Place::Page(0), 0, v, done);
        h.wait(320);
    }
    assert_eq!(h.calls(), [to(40)]);
}

/// A touch that begins in the controls' first 400 ms does nothing, lifted later too; a press
/// that did not begin on a bar sets nothing there.
#[test]
fn the_controls_are_deaf_at_first() {
    let h = Hand::on_the_board("board-sheet-deaf");
    h.hold(LAMPS);
    h.go((640.0, 790.0));
    h.wait(20);
    let (bar, off) = (h.control("level", 0), h.power());
    h.tap(bar);
    h.tap(off);
    h.tap((60.0, 700.0));
    assert!(h.calls().is_empty());
    assert_eq!(h.dialog(), "tile", "nor does it close");
    h.down(bar);
    h.wait(420);
    h.go((bar.0 + 60.0, bar.1));
    h.up((bar.0 + 60.0, bar.1));
    assert!(h.calls().is_empty(), "it began too early");
    // From outside onto the bar.
    h.down((bar.0, bar.1 - 60.0));
    h.go(bar);
    h.up(bar);
    assert!(h.calls().is_empty(), "it began elsewhere");
    h.tap(bar);
    assert_eq!(h.calls().len(), 1);
}

/// Nothing opens over a dialog or a question; from the remote screen, not what asks first.
#[test]
fn what_keeps_the_controls_closed() {
    let h = Hand::on_the_board("board-sheet-not");
    let ui = &h.ui;
    let hold = |i| ui.board_hold(board_ui::Place::Page(0), i);
    ui.screen.set_dialog("new-timer");
    hold(0);
    assert_eq!(h.dialog(), "new-timer");
    ui.screen.set_dialog("");
    ui.board_tap(board_ui::Place::Page(0), 6);
    hold(0);
    assert_eq!(h.dialog(), "", "under a tile's question");
    ui.board_answer(false, "screen");
    ui.house.borrow_mut().confirm(
        7,
        "Close the shutter?".into(),
        Vec::new(),
        now_unix() as i64 + 30,
        false,
        ui.now(),
    );
    hold(0);
    assert_eq!(h.dialog(), "", "under the house's");
    ui.house.borrow_mut().clear_question();
    ui.press_starts(true);
    hold(6);
    assert_eq!(h.dialog(), "", "the remote screen, a shutter");
    assert!(ui.tile_board.borrow().sheet.is_none());
    hold(0);
    assert_eq!(h.dialog(), "tile", "a light");
    ui.screen.set_dialog("");
    ui.press_starts(false);
    hold(6);
    assert_eq!(h.dialog(), "tile", "a finger");
}

/// The controls close left alone, with a page, a conversation or a bell, when Home Assistant
/// goes, when their device does and when the board changes; a question over them keeps them.
#[test]
fn the_controls_close_by_themselves() {
    let h = Hand::on_the_board("board-sheet-close");
    let ui = &h.ui;
    let open = || {
        ui.board_hold(board_ui::Place::Page(0), 6);
        assert_eq!(h.dialog(), "tile");
    };
    let gone = |why: &str| {
        slint::platform::update_timers_and_animations();
        ui.sheet_tick(Instant::now());
        assert_eq!(h.dialog(), "", "{why}");
        assert!(ui.tile_board.borrow().sheet.is_none(), "{why}");
    };
    open();
    ui.sheet_tick(Instant::now() + Duration::from_secs(19));
    assert_eq!(h.dialog(), "tile");
    ui.sheet_act("open", 0, true);
    ui.sheet_tick(Instant::now() + Duration::from_secs(25));
    assert_eq!(h.dialog(), "tile", "its question is open");
    ui.board_answer(false, "screen");
    // An act, a drag's too, starts the 20 s again.
    for (id, v, done) in [("level", 40, false), ("level", -1, true)] {
        let long = Instant::now().checked_sub(Duration::from_secs(19)).unwrap();
        ui.tile_board.borrow_mut().sheet.as_mut().unwrap().since = long;
        ui.sheet_act(id, v, done);
        ui.sheet_tick(Instant::now() + Duration::from_secs(5));
        assert_eq!(h.dialog(), "tile", "{id} {v}");
    }
    ui.sheet_tick(Instant::now() + Duration::from_secs(21));
    gone("left alone");
    open();
    ui.board_link(false);
    gone("Home Assistant away");
    ui.board_hold(board_ui::Place::Page(0), 6);
    assert_eq!(h.dialog(), "", "nothing opens while it is away");
    ui.board_link(true);
    open();
    let mut s = ui.tile_board.borrow().states.clone();
    let before = s.clone();
    s.by_id.get_mut("cover.living_room").unwrap().state = "unavailable".into();
    ui.board_states(s);
    gone("its device unavailable");
    ui.board_states(before);
    open();
    ui.apply_board(board_ui::demo_board(false).0);
    gone("another board");
    for (state, why) in [("listening", "a conversation"), ("ringing", "a bell")] {
        open();
        ui.screen.set_state(state);
        gone(why);
        ui.screen.set_state("home");
        slint::platform::update_timers_and_animations();
    }
    open();
    ui.screen.set_page("home");
    gone("another page");
    // A scene, a switch, a sensor: nothing to open.
    for i in [4, 9, 10] {
        ui.board_hold(board_ui::Place::Page(0), i);
        assert_eq!(h.dialog(), "", "{i}");
    }
}

/// From the home's widget too; and in Italian.
#[test]
fn the_widgets_tiles_open_their_controls() {
    let h = Hand::on_the_board("board-sheet-widget");
    *h.ui.locale.borrow_mut() = locale::load(&locale::repo_locales(), "it").unwrap();
    h.ui.board_hold(board_ui::Place::Widget(0), 0);
    assert_eq!(h.dialog(), "tile");
    assert_eq!(h.ui.screen.board().get_sheet_power(), "Spegni");
    h.ui.sheet_act("power", 0, true);
    assert_eq!(h.calls()[0].1, "light.floor_lamp");
}

/// A thermostat: a tap opens the controls as a hold does; quick touches of + add up and are
/// sent at most every 300 ms.
#[test]
fn a_thermostats_controls_by_touch() {
    let h = Hand::on_the_board("board-sheet-climate");
    h.ui.show_demo_board(12);
    assert_eq!(h.dialog(), "tile", "by a tap");
    assert!(h.calls().is_empty());
    let b = h.ui.screen.board();
    assert_eq!(
        (b.get_sheet_name().as_str(), b.get_sheet_status().as_str()),
        ("Heating", "Heat · now 20.3°")
    );
    h.hear();
    for _ in 0..3 {
        h.tap(h.control("more", 0));
    }
    let temperature = |t: f64| {
        let data = json!({ "temperature": t });
        (
            "climate.set_temperature".to_string(),
            "climate.living_room".to_string(),
            data,
        )
    };
    assert_eq!(h.calls(), [temperature(21.5)]);
    h.wait(320);
    assert_eq!(h.calls(), [temperature(22.5)]);
    h.wait(320);
    h.tap(h.control("less", 0));
    assert_eq!(h.calls(), [temperature(22.0)]);
    h.tap(h.power());
    assert_eq!(h.calls()[0].0, "climate.turn_off");
    // A level that waited for its turn is dropped by what comes after it.
    h.wait(320);
    h.tap(h.control("more", 0));
    h.tap(h.control("more", 0));
    h.tap(h.power());
    let c: Vec<_> = h.calls().into_iter().map(|c| c.0).collect();
    assert_eq!(c, ["climate.set_temperature", "climate.turn_off"]);
    h.wait(320);
    assert!(h.calls().is_empty());
    // One that asks first says what it will set.
    h.ui.screen.set_dialog("");
    let mut board = h.ui.tile_board.borrow().board.clone();
    board.pages[0].tiles[10].confirm = Some(true);
    h.ui.apply_board(board);
    h.ui.board_hold(board_ui::Place::Page(0), 10);
    h.hear();
    h.ui.sheet_act("more", 0, true);
    assert!(h.calls().is_empty());
    assert_eq!(h.ui.screen.ask().get_ask_text(), "Set Heating to 21.5°?");
}

/// The controls opened in the same moment as the board stay; those of another page go.
#[test]
fn the_controls_belong_to_their_page() {
    let h = Hand::on_the_board("board-sheet-page");
    let b = &h.ui.screen;
    b.set_page("home");
    h.wait(20);
    b.set_page("board");
    h.ui.board_hold(board_ui::Place::Page(0), 0);
    h.wait(20);
    assert_eq!(h.dialog(), "tile");
    b.set_page("home");
    h.wait(20);
    assert_eq!(h.dialog(), "");
}

/// The question says what changes and to what: a number its own value, in every language.
#[test]
fn a_question_names_what_it_changes() {
    let h = Hand::on_the_board("board-ask-words");
    let mut board = h.ui.tile_board.borrow().board.clone();
    let t = &mut board.pages[0].tiles;
    t[0].confirm = Some(true);
    (t[1].entity_id, t[1].kind) = ("input_number.limit".into(), t[0].kind);
    (t[1].name, t[1].confirm) = ("Limit".into(), Some(true));
    let mut s = h.ui.tile_board.borrow().states.clone();
    let limit = crate::ha::widgets::State {
        state: "20".into(),
        unit: "°C".into(),
        min: Some(10.0),
        max: Some(30.0),
        step: Some(0.5),
        ..Default::default()
    };
    s.by_id.insert("input_number.limit".into(), limit);
    h.ui.apply_board(board);
    h.ui.board_states(s);
    let asked = || {
        let text = h.ui.screen.ask().get_ask_text().to_string();
        h.ui.board_answer(false, "screen");
        text
    };
    let number = || {
        h.ui.board_level(board_ui::Place::Page(0), 1, 60, true);
        asked()
    };
    assert_eq!(number(), "Set Limit to 22.0°C?");
    h.ui.board_hold(board_ui::Place::Page(0), 0);
    h.ui.sheet_act("warmth", 50, true);
    assert_eq!(
        asked(),
        "Set the colour temperature of Living room lights to 4250 K?"
    );
    h.ui.sheet_act("colour", 2, true);
    assert_eq!(asked(), "Change the colour of Living room lights?");
    for (lang, text) in [
        ("it", "Porto Limit a 22,0°C?"),
        ("de", "Limit auf 22,0°C stellen?"),
    ] {
        *h.ui.locale.borrow_mut() = locale::load(&locale::repo_locales(), lang).unwrap();
        assert_eq!(number(), text);
    }
    assert!(h.calls().is_empty());
}
