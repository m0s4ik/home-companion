// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The background sounds.

use super::*;

/// The background sounds' controls on a real (headless) screen reach the core: the widget's
/// pads and All off, a tap elsewhere opens the Sounds page, its tiles, a level bar, the
/// sleep timer (the choice lit cancels it) and All off; the status that comes back lights
/// them; a fifth sound refused says so.
/// The turn goes to the sounds' page and holds there when one comes on (the radio's pin).
#[test]
fn the_widget_holds_on_the_sounds_while_one_is_on() {
    use crate::sounds::Event;
    let (ui, dir, _rx) = headless_ui_rx("sounds-pin");
    ui.view.set(Phase::Home);
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Next.into(), WidgetKind::Sounds.into()];
    ui.desk.borrow_mut().upcoming = vec![(now_unix() as i64 + 3600, "Dentist".into())];
    ui.refresh_home();
    ui.on_sounds_event(Event::Status(samples::sounds_status(false)));
    assert_eq!(ui.widget.borrow().kind(), Some(WidgetKind::Next));
    ui.on_sounds_event(Event::Status(samples::sounds_status(true)));
    assert_eq!(ui.widget.borrow().kind(), Some(WidgetKind::Sounds));
    // The radio sounding with its page turned off: the sounds' page still holds the turn.
    let l = ui.locale.borrow().clone();
    ui.on_radio_event(crate::radio::Event::Status(Some(samples::radio_status(&l))));
    ui.refresh_home();
    assert_eq!(ui.widget.borrow().kind(), Some(WidgetKind::Sounds));
    // Held there: the turn does not go on (after a swipe's hold it comes back).
    let t0 = Instant::now();
    let every = Some(Duration::from_secs(10));
    for k in 1..4u64 {
        ui.widget
            .borrow_mut()
            .tick(t0 + Duration::from_secs(600 * k), false, every, false);
        assert_eq!(ui.widget.borrow().kind(), Some(WidgetKind::Sounds), "{k}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A pad stays under the finger that lights it; the ones on go first when the pads come back
/// on screen (another page, the turn, the screen asleep, a conversation).
#[test]
fn the_sounds_pads_move_only_out_of_sight() {
    use crate::sounds::Event;
    use slint::Model;
    let (ui, dir, _rx) = headless_ui_rx("sounds-pads");
    let w = &ui.screen;
    let status = |on: &[&str]| {
        let mut s = samples::sounds_status(false);
        for x in &mut s.sounds {
            x.on = on.contains(&x.key.as_str());
        }
        s.on = on.len();
        ui.on_sounds_event(Event::Status(s));
        ui.poll();
    };
    // The first three pads on screen, and how many of the six are lit.
    let pads = || {
        let rows: Vec<_> = w.home().get_widget_rows().iter().collect();
        let first: Vec<String> = rows[..3].iter().map(|r| r.key.to_string()).collect();
        (
            first.join(" "),
            rows.iter().filter(|r| r.trend == 1).count(),
        )
    };
    let is = |first: &str, lit: usize| assert_eq!(pads(), (first.to_string(), lit));
    ui.show(Phase::Home);
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Next.into(), WidgetKind::Sounds.into()];
    ui.desk.borrow_mut().upcoming = vec![(now_unix() as i64 + 3600, "Dentist".into())];
    ui.refresh_home();
    let turn = |dir: i32| {
        let shown = ui.widget.borrow_mut().swipe(dir, Instant::now()).unwrap();
        ui.show_widget(&shown);
        ui.poll();
    };
    status(&[]);
    turn(1);
    is("rain fireplace storm", 0);
    // The third pad on: still the third, also at a new minute.
    status(&["storm"]);
    is("rain fireplace storm", 1);
    ui.refresh_widget();
    is("rain fireplace storm", 1);
    // The browser's preview has the same order.
    let views = crate::panel::protocol::PanelHost::widget_views(&*ui, "en");
    let v = views.iter().find(|x| x.0.kind == WidgetKind::Sounds);
    let rows = &v.unwrap().1.as_ref().unwrap().rows;
    assert_eq!((rows[2].key.as_str(), rows[2].trend), ("storm", 1));
    // The control centre over the home is not leaving it.
    w.set_control_open(true);
    ui.poll();
    w.set_control_open(false);
    ui.poll();
    is("rain fireplace storm", 1);
    // Another page and back: first. Then off: it stays there.
    w.set_page("altro");
    ui.poll();
    w.set_page("home");
    ui.poll();
    is("storm rain fireplace", 1);
    status(&[]);
    is("storm rain fireplace", 0);
    // The turn goes on and comes back.
    turn(1);
    turn(-1);
    is("rain fireplace storm", 0);
    // The screen asleep, then awake.
    status(&["fireplace"]);
    is("rain fireplace storm", 1);
    ui.motion.borrow_mut().awake.sleep(Instant::now());
    ui.poll();
    ui.motion.borrow_mut().awake.end_sleep();
    ui.poll();
    is("fireplace rain storm", 1);
    // Turned off and another one on during a conversation (by voice).
    ui.show(Phase::Listening);
    ui.poll();
    status(&["storm"]);
    ui.show(Phase::Home);
    ui.poll();
    is("storm rain fireplace", 1);
    // One without a pad, with the pads on screen: it comes.
    status(&["storm", "pink-noise"]);
    is("storm pink-noise rain", 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sounds_controls_reach_the_core() {
    use crate::sounds::{Command, Event, Refusal};
    use slint::LogicalPosition;
    use slint::Model;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir, rx) = headless_ui_rx("sounds-taps");
    let w = &ui.screen;
    let tap = |x: f32, y: f32| {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        w.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        w.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
        slint::platform::update_timers_and_animations();
    };
    let sent = || -> Vec<Command> {
        rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Ui(UiEvent::Sounds(c)) => Some(c),
                _ => None,
            })
            .collect()
    };
    // Home Assistant there (no status card): the widget has the three slots.
    ui.show(Phase::Home);
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Next.into(), WidgetKind::Sounds.into()];
    ui.desk.borrow_mut().upcoming = vec![(now_unix() as i64 + 3600, "Dentist".into())];
    ui.refresh_home();
    // Before the first status there is nothing to show.
    assert_eq!(w.home().get_widget_count(), 1);
    ui.on_sounds_event(Event::Status(samples::sounds_status(false)));
    assert_eq!(w.home().get_widget_count(), 2);
    let shown = ui.widget.borrow_mut().swipe(1, Instant::now()).unwrap();
    ui.show_widget(&shown);
    assert_eq!(ui.widget.borrow().kind(), Some(WidgetKind::Sounds));
    assert_eq!(w.home().get_widget_rows().row_count(), 6);
    assert!(!w.home().get_widget_live_shown());
    let _ = sent();
    // The panel from y 318: the first pad, the second.
    tap(506.0, 428.0);
    assert_eq!(sent(), [Command::Toggle("rain".into())]);
    tap(635.0, 428.0);
    assert_eq!(sent(), [Command::Toggle("fireplace".into())]);
    assert_eq!(w.get_page(), "home");
    // The status that comes back lights the pads, says what is on, offers All off.
    ui.on_sounds_event(Event::Status(samples::sounds_status(true)));
    let rows = w.home().get_widget_rows();
    assert_eq!(
        (0..6)
            .map(|i| rows.row_data(i).unwrap().trend)
            .collect::<Vec<_>>(),
        [1, 1, 0, 0, 0, 0]
    );
    assert!(w.home().get_widget_live_shown());
    assert_eq!(w.home().get_widget_aside(), "2 on · off in 42 min");
    tap(1150.0, 546.0);
    assert_eq!(sent(), [Command::AllOff]);
    // A fifth sound: refused, a short line says so.
    ui.on_sounds_event(Event::Refused(Refusal::TooMany));
    assert!(!w.sounds().get_sounds_notice().is_empty());
    // Elsewhere on the widget: the Sounds page.
    tap(700.0, 350.0);
    assert_eq!(w.get_page(), "sounds");
    ui.on_page("sounds");
    assert_eq!(w.sounds().get_sounds_tiles().row_count(), 12);
    assert!(w.sounds().get_sounds_tiles().row_data(0).unwrap().on);
    assert!(!w.sounds().get_sounds_tiles().row_data(2).unwrap().on);
    assert_eq!(w.sounds().get_sounds_bar(), "Rain, Fireplace · 42 min");
    // The second tile's glyph; the first tile's level bar, a quarter in.
    tap(870.0, 152.0);
    assert_eq!(sent(), [Command::Toggle("fireplace".into())]);
    tap(604.5, 152.0);
    assert_eq!(
        sent(),
        [Command::Level {
            key: "rain".into(),
            level: 25
        }]
    );
    // The same level again (a drag within one step): nothing more is sent; set elsewhere
    // since, it is sent again.
    tap(604.5, 152.0);
    assert!(sent().is_empty());
    ui.on_sounds_event(Event::Status(samples::sounds_status(true)));
    tap(604.5, 152.0);
    assert_eq!(sent().len(), 1);
    // The sleep timer: 60 min, then 60 again (lit) cancels it; All off.
    let mut st = samples::sounds_status(true);
    st.timer = None;
    st.timer_minutes = None;
    ui.on_sounds_event(Event::Status(st));
    assert_eq!(w.sounds().get_sounds_timer(), 0);
    tap(940.0, 708.0);
    assert_eq!(sent(), [Command::Timer(Some(60))]);
    ui.on_sounds_event(Event::Status(samples::sounds_status(true)));
    assert_eq!(w.sounds().get_sounds_timer(), 60);
    tap(940.0, 708.0);
    assert_eq!(sent(), [Command::Timer(None)]);
    // A timer set by voice (half an hour) lights its own choice; 60 then starts 60.
    let mut st = samples::sounds_status(true);
    st.timer_minutes = Some(30);
    ui.on_sounds_event(Event::Status(st));
    assert_eq!(w.sounds().get_sounds_timer(), 30);
    tap(940.0, 708.0);
    assert_eq!(sent(), [Command::Timer(Some(60))]);
    tap(1148.0, 708.0);
    assert_eq!(sent(), [Command::AllOff]);
    // A level that comes back moves the bar without making the tiles again.
    let before = w.sounds().get_sounds_tiles();
    let mut st = samples::sounds_status(true);
    st.sounds[0].level = 25;
    ui.on_sounds_event(Event::Status(st));
    assert_eq!(w.sounds().get_sounds_tiles().row_data(0).unwrap().level, 25);
    assert!(
        before.row_data(0).unwrap().level == 25,
        "the same model, row by row"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
