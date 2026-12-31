// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The home's widget: its turns, its taps, its settings.

use super::*;

/// The widget on a real (headless) screen: it turns every 20 s on the home and only there,
/// writes nothing between two turns, and with no page on the home is as before.
#[test]
fn widget_turns_on_the_home_only() {
    let (ui, dir) = headless_ui("widget");
    let w = &ui.screen;
    let now = now_unix() as i64;
    {
        let mut d = ui.desk.borrow_mut();
        d.upcoming = vec![(now + 3600, "Dentist".into())];
        d.shopping = Some(vec![ShopList {
            entity: "todo.shopping".into(),
            name: "Shopping".into(),
            items: vec![("1".into(), "Bread".into()), ("2".into(), "Milk".into())],
        }]);
    }
    // No page on: cards as before, no widget.
    ui.widget_on.borrow_mut().clear();
    ui.refresh_home();
    assert!(!w.home().get_widget_shown());
    // (Home Assistant is not linked: its status card is first.)
    assert_eq!(*ui.card_kinds.borrow(), ["link", "upcoming", "shopping"]);
    // All pages on: those two cards become the widget's pages, in the two slots left
    // (the radio's invitation left out: a third page).
    *ui.widget_on.borrow_mut() = WidgetPage::all()
        .into_iter()
        .filter(|p| p.kind != WidgetKind::Radio)
        .collect();
    ui.refresh_home();
    assert_eq!(*ui.card_kinds.borrow(), ["link"]);
    assert!(w.home().get_widget_shown());
    assert_eq!(w.home().get_widget_kind(), "next");
    // Two slots free: the one-line size (never a shorter full widget, widgets::size).
    assert_eq!(
        (w.home().get_widget_slots(), w.home().get_widget_count()),
        (1, 2)
    );
    let seq = w.home().get_widget_seq();
    let t0 = Instant::now();
    let at = |s: u64| t0 + Duration::from_secs(s);
    for s in 1..20 {
        ui.tick_widget(at(s), false);
        assert_eq!(
            (
                w.home().get_widget_kind().as_str(),
                w.home().get_widget_seq()
            ),
            ("next", seq)
        );
    }
    ui.tick_widget(at(20), false);
    assert_eq!(w.home().get_widget_kind(), "shopping");
    assert_eq!(w.home().get_widget_seq(), seq + 1);
    // Another page: the turn stands still.
    w.set_page("altro");
    for s in 21..120 {
        ui.tick_widget(at(s), s % 60 == 0);
    }
    assert_eq!(w.home().get_widget_kind(), "shopping");
    // Back home: a whole interval, then the next page.
    w.set_page("home");
    ui.tick_widget(at(120), false);
    ui.tick_widget(at(139), false);
    assert_eq!(w.home().get_widget_kind(), "shopping");
    ui.tick_widget(at(140), false);
    assert_eq!(w.home().get_widget_kind(), "next");
    // A timer card: one slot left.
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
    let _ = std::fs::remove_dir_all(&dir);
}

/// A tap on the markets' widget opens their page with a card each; on the cities' widget,
/// the city page, whose chips change the city; on now playing, nothing.
#[test]
fn widget_taps_open_their_pages() {
    use slint::LogicalPosition;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir) = headless_ui("widget-taps");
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
    // Under the card "Home Assistant is not answering", with the cards' own gap: one line.
    let show = |kind: WidgetKind| {
        *ui.widget_on.borrow_mut() = vec![kind.into()];
        ui.refresh_home();
        assert_eq!(ui.widget.borrow().kind(), Some(kind));
        w.set_page("home");
    };
    ui.widget_data.borrow_mut().quotes = demo_quotes()
        .into_iter()
        .map(|mut t| {
            t.at = now_unix() as i64;
            t
        })
        .collect();
    let choice = |t: &widgets::Trend| crate::feeds::QuoteChoice {
        source: crate::feeds::Source::Yahoo,
        id: t.key["yahoo:".len()..].to_string(),
        name: t.name.clone(),
    };
    let demo: Vec<_> = demo_quotes().iter().map(choice).collect();
    *ui.widget_quotes.borrow_mut() = Lists::one(demo.clone());
    show(WidgetKind::Quotes);
    tap(800.0, 456.0);
    assert_eq!(w.get_page(), "trends");
    assert_eq!(w.get_trends_kind(), "quotes");
    ui.on_page("trends");
    assert_eq!(
        slint::Model::row_count(&w.widget_pages().get_trend_rows()),
        5
    );
    // A second markets' page with its own two: its own page in the turn, and a tap on it
    // opens its own markets.
    let second = WidgetPage::new(WidgetKind::Quotes, 2);
    ui.widget_order.borrow_mut().push(second);
    ui.widget_quotes.borrow_mut().set(1, demo[..3].to_vec());
    ui.widget_quotes.borrow_mut().set(2, demo[3..].to_vec());
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Quotes.into(), second];
    w.set_page("home");
    ui.refresh_home();
    assert_eq!(w.home().get_widget_count(), 2);
    if ui.widget.borrow().page() != Some(second) {
        let s = ui.widget.borrow_mut().swipe(1, Instant::now()).unwrap();
        ui.screen.set_widget(&s);
    }
    assert_eq!(ui.widget.borrow().page(), Some(second));
    assert_eq!(w.home().get_widget_title(), "Markets 2");
    tap(800.0, 456.0);
    assert_eq!(w.get_page(), "trends");
    ui.on_page("trends");
    assert_eq!(
        slint::Model::row_count(&w.widget_pages().get_trend_rows()),
        2
    );
    assert_eq!(w.widget_pages().get_trends_title(), "Markets 2");
    ui.widget_order.borrow_mut().retain(|p| *p != second);
    let (choices, mut weather) = demo_cities();
    for c in &mut weather {
        c.at = now_unix() as i64;
    }
    *ui.widget_cities.borrow_mut() = Lists::one(choices);
    *ui.city_weather.borrow_mut() = weather;
    show(WidgetKind::Cities);
    tap(800.0, 456.0);
    assert_eq!(w.get_page(), "city");
    ui.on_page("city");
    assert_eq!(w.widget_pages().get_city_title(), "Berlin");
    // The second chip: Tokyo.
    tap(796.0, 144.0);
    assert_eq!(w.widget_pages().get_city_title(), "Tokyo");
    // What to check: the windows and the batteries, each in its group.
    ui.widget_data.borrow_mut().check = demo_ha(&ui.locale.borrow().clone()).0.check;
    show(WidgetKind::Check);
    tap(800.0, 456.0);
    assert_eq!(w.get_page(), "to-check");
    ui.on_page("to-check");
    assert_eq!(slint::Model::row_count(&w.brain().get_check_openings()), 1);
    let low = slint::Model::row_data(&w.brain().get_check_batteries(), 0).unwrap();
    assert!(low.right.ends_with('%'), "{}", low.right);
    // The board: its page from the widget, a note removed waits for Undo.
    *ui.board.borrow_mut() = vec![
        brain_link::Note {
            id: 4,
            text: "Water the plants".into(),
            created: 1,
        },
        brain_link::Note {
            id: 5,
            text: "Call the plumber".into(),
            created: 2,
        },
    ];
    ui.refresh_notes();
    show(WidgetKind::Notes);
    tap(800.0, 456.0);
    assert_eq!(w.get_page(), "notes");
    assert_eq!(slint::Model::row_count(&w.brain().get_note_rows()), 2);
    ui.remove_later(Undo::Note(4));
    assert_eq!(slint::Model::row_count(&w.brain().get_note_rows()), 1);
    assert_eq!(w.timers().get_undo_text(), "Note removed");
    ui.undo_timer.stop();
    ui.desk.borrow_mut().undo = None;
    ui.refresh_notes();
    assert_eq!(slint::Model::row_count(&w.brain().get_note_rows()), 2);
    ui.widget_data.borrow_mut().playing = Some(widgets::Playing {
        title: "Song".into(),
        artist: "Band".into(),
        player: "Speaker".into(),
    });
    show(WidgetKind::Playing);
    assert!(!w.home().get_widget_tappable());
    tap(800.0, 456.0);
    assert_eq!(w.get_page(), "home");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The other cities follow the home's unit when Home Assistant's weather tells it.
#[test]
fn cities_follow_the_home_s_unit() {
    let (ui, dir) = headless_ui("cities-unit");
    assert!(!ui.fahrenheit.get());
    let mut w = Weather::sample();
    w.unit = "°F".into();
    ui.set_weather(Some(w));
    assert!(ui.fahrenheit.get());
    ui.set_weather(None);
    assert!(ui.fahrenheit.get(), "a weather gone keeps the unit");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Home Assistant's data reaches the widget: each page from its message, a sensor's curve
/// when it comes; only what the pages that are on show is asked.
#[test]
fn home_assistant_data_in_the_widget() {
    let (ui, dir) = headless_ui("widget-ha");
    let (data, curves) = demo_ha(&ui.locale.borrow());
    ui.apply_hub(HubMsg::Widgets(data));
    {
        let d = ui.widget_data.borrow();
        assert_eq!(d.sensors.len(), 4);
        assert!(d.sensors[0].points.is_empty() && d.sensors[0].prev.is_none());
        assert_eq!(d.check.len(), 2);
        assert!(d.playing.is_some());
    }
    let (k, c) = curves
        .into_iter()
        .find(|(k, _)| k == "sensor.outdoor")
        .unwrap();
    let first = c.first;
    ui.apply_hub(HubMsg::Curve(k, Some(c)));
    let d = ui.widget_data.borrow();
    assert_eq!(d.sensors[0].prev, Some(first));
    assert!(!d.sensors[0].points.is_empty());
    drop(d);
    *ui.widget_ha.borrow_mut() = crate::ha::widgets::Want {
        sensors: vec!["sensor.a".into()],
        player: "media_player.b".into(),
        people: Some(vec![]),
        openings: true,
        batteries: true,
        ..Default::default()
    };
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Sensors.into()];
    let w = ui.widget_want();
    assert_eq!(w.sensors, ["sensor.a"]);
    assert!(w.player.is_empty() && w.people.is_none() && !w.openings && !w.batteries);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Settings → Widgets, touched where a finger would: each switch takes its page
/// out of the turn (and Next and Shopping back to cards), the stepper changes the interval,
/// both saved.
#[test]
fn widget_settings_switches_do_something() {
    use slint::LogicalPosition;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir) = headless_ui("widget-settings");
    let w = &ui.screen;
    let tap = |x: f32, y: f32| {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        w.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        w.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    ui.desk.borrow_mut().shopping = Some(vec![ShopList {
        entity: "todo.shopping".into(),
        name: "Shopping".into(),
        items: vec![("1".into(), "Bread".into())],
    }]);
    ui.refresh_home();
    assert!(!ui.card_kinds.borrow().contains(&"shopping"));
    use slint::Model;
    w.set_page("widgets");
    ui.refresh_settings();
    let on = |i: usize| w.home().get_widget_pages().row_data(i).unwrap().on;
    let key = |i: usize| {
        w.home()
            .get_widget_pages()
            .row_data(i)
            .unwrap()
            .key
            .to_string()
    };
    assert_eq!(
        w.home().get_widget_pages().row_count(),
        WidgetKind::ALL.len()
    );
    assert_eq!(
        (key(0), key(1), key(2), key(3), key(12)),
        (
            "next".into(),
            "weather".into(),
            "radio".into(),
            "sounds".into(),
            "home".into()
        )
    );
    assert!((0..4).all(on) && !on(12));
    assert_eq!(w.home().get_widget_summary(), "13 on");
    // The pages chosen from the browser say so under their switch.
    assert_eq!(key(10), "quotes");
    assert_eq!(
        w.home().get_widget_pages().row_data(10).unwrap().hint,
        "0 chosen · in Settings > Access from the browser"
    );
    // The first switch: Next off, a card again.
    tap(1172.0, 258.0);
    assert!(!on(0));
    assert!(!ui.widget_on.borrow().contains(&WidgetKind::Next.into()));
    assert_eq!(w.home().get_widget_summary(), "12 on");
    // The weather and the radio (a taller row).
    tap(1172.0, 334.0);
    tap(1172.0, 424.0);
    assert!(!on(1) && !on(2));
    assert_eq!(
        ui.widget_on.borrow()[..2],
        [WidgetKind::Sounds, WidgetKind::Intercom]
    );
    tap(1172.0, 334.0);
    assert!(on(1));
    assert_eq!(ui.widget_on.borrow()[0], WidgetKind::Weather);
    // "Change every": + to 30 s, 1 min, by hand (and no further), − back.
    assert_eq!(w.home().get_widget_every(), 20);
    tap(1184.0, 166.0);
    assert_eq!(w.home().get_widget_every(), 30);
    tap(1184.0, 166.0);
    tap(1184.0, 166.0);
    tap(1184.0, 166.0);
    assert_eq!(w.home().get_widget_every(), 0);
    assert_eq!(ui.widget_every.get(), None);
    tap(960.0, 166.0);
    assert_eq!(w.home().get_widget_every(), 60);
    // Saved.
    ui.flush_settings();
    let saved = Settings::in_dir(&dir).widgets();
    assert_eq!(saved.1, 60);
    assert_eq!(saved.0[0], WidgetKind::Weather);
    assert!(
        !saved.0.contains(&WidgetKind::Next.into()) && !saved.0.contains(&WidgetKind::Home.into())
    );
    let _ = std::fs::remove_dir_all(&dir);
}
