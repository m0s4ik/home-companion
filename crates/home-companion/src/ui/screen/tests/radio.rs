// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The radio's pages, its widget and its volume.

use super::*;

/// The radio's controls on a real (headless) screen reach the core: the widget's disc and
/// chips, a tap elsewhere opens the Radio page, its favourites and All stations, the
/// Stations page's rows, hearts and chips; the turn holds on the radio while it plays.
#[test]
fn radio_controls_reach_the_core() {
    use crate::radio::{Command, Event};
    use slint::LogicalPosition;
    use slint::Model;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir, rx) = headless_ui_rx("radio-taps");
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
                CoreEvent::Ui(UiEvent::Radio(c)) => Some(c),
                _ => None,
            })
            .collect()
    };
    let l = ui.locale.borrow().clone();
    let favs = samples::radio_favourites(&l);
    // Home Assistant there (no status card): the widget has the three slots.
    ui.view.set(Phase::Home);
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Next.into(), WidgetKind::Radio.into()];
    ui.desk.borrow_mut().upcoming = vec![(now_unix() as i64 + 3600, "Dentist".into())];
    ui.on_radio_event(Event::Favourites(favs.clone()));
    ui.refresh_home();
    // Silent: a page of the turn among the others.
    assert_eq!(w.home().get_widget_count(), 2);
    // A station starts: the turn goes to the radio and stays.
    ui.on_radio_event(Event::Status(Some(samples::radio_status(&l))));
    assert_eq!(ui.widget.borrow().kind(), Some(WidgetKind::Radio));
    assert!(w.home().get_widget_live_shown());
    assert_eq!(w.home().get_widget_live().note, "playing");
    assert!(ui.radio.borrow().on());
    assert_eq!(
        (w.home().get_widget_slots(), ui.card_kinds.borrow().len()),
        (3, 0)
    );
    let _ = sent();
    // The disc, the second chip.
    tap(1100.0, 442.0);
    assert_eq!(sent(), [Command::Toggle]);
    tap(731.0, 540.0);
    assert_eq!(sent(), [Command::PlayStation(favs[1].clone())]);
    assert_eq!(w.get_page(), "home");
    // The widget's volume keys, right of the chips: a step down and a step up of the device
    // volume, and the home stays.
    let volume = || -> Vec<crate::volume::VolumeRequest> {
        rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Volume(r) => Some(r),
                _ => None,
            })
            .collect()
    };
    let at = w.control().get_volume();
    tap(1104.0, 540.0);
    assert_eq!(
        volume(),
        [crate::volume::VolumeRequest::Set((at - 5) as u8)]
    );
    tap(1176.0, 540.0);
    assert_eq!(
        volume(),
        [crate::volume::VolumeRequest::Set((at + 5) as u8)]
    );
    assert_eq!(w.get_page(), "home");
    // Elsewhere: the Radio page.
    tap(700.0, 420.0);
    assert_eq!(w.get_page(), "radio");
    ui.on_page("radio");
    assert_eq!(w.radio().get_radio_now().name, favs[0].name.as_str());
    assert_eq!(w.radio().get_radio_favourites().row_count(), 6);
    // The second favourite's tile.
    tap(1021.0, 398.0);
    assert_eq!(sent(), [Command::PlayStation(favs[1].clone())]);
    w.radio().invoke_radio_action("next".into(), "".into());
    assert_eq!(sent(), [Command::Next]);
    // The bar's stop key: off for good (the toggle only pauses).
    tap(932.0, 708.0);
    assert_eq!(sent(), [Command::Stop]);
    // All stations: the favourites' chip first.
    tap(1150.0, 334.0);
    assert_eq!(w.get_page(), "stations");
    ui.on_page("stations");
    assert_eq!(w.radio().get_stations_state(), "ready");
    assert_eq!(w.radio().get_stations_rows().row_count(), 6);
    // The first row's heart: a favourite, removed; the second row: played.
    tap(1180.0, 314.0);
    assert_eq!(sent(), [Command::RemoveFavourite(favs[0].key().into())]);
    tap(700.0, 406.0);
    assert_eq!(sent(), [Command::PlayStation(favs[1].clone())]);
    // A genre: asked for, its answer drawn; an older answer dropped.
    w.radio().invoke_radio_action("chip".into(), "2".into());
    let asked = sent();
    let [Command::Search { request, .. }] = asked[..] else {
        panic!("{asked:?}")
    };
    assert_eq!(w.radio().get_stations_state(), "loading");
    ui.on_radio_event(Event::List {
        request: request - 1,
        query: crate::radio::Query::Tag("jazz".into()),
        result: Ok(Vec::new()),
    });
    assert_eq!(w.radio().get_stations_state(), "loading");
    ui.on_radio_event(Event::List {
        request,
        query: crate::radio::Query::Tag("jazz".into()),
        result: Ok(samples::radio_list(&l)),
    });
    assert_eq!(w.radio().get_stations_state(), "ready");
    assert_eq!(
        w.radio().get_stations_rows().row_data(1).unwrap().name,
        "Smooth Corner"
    );
    assert!(!w.radio().get_stations_rows().row_data(1).unwrap().favourite);
    tap(1180.0, 406.0);
    assert!(matches!(&sent()[..], [Command::AddFavourite(st)] if st.name == "Smooth Corner"));
    // The news: their row opens their page; a source is chosen, Listen asks for them, and while
    // they are on the same key stops them.
    tap(640.0, 218.0);
    assert_eq!(w.get_page(), "news");
    ui.on_page("news");
    assert_eq!(w.radio().get_news_source(), "NPR News Now");
    let rows = w.radio().get_news_rows();
    assert!(rows.row_data(0).unwrap().on);
    w.radio()
        .invoke_radio_action("news-source".into(), rows.row_data(1).unwrap().key);
    let Some(Command::NewsSource(rnz)) = sent().pop() else {
        panic!("no source")
    };
    ui.on_radio_event(Event::NewsSource(Some(rnz)));
    assert_eq!(w.radio().get_news_source(), "RNZ News");
    let key = (580.0, 708.0);
    tap(key.0, key.1);
    assert_eq!(sent(), [Command::News]);
    ui.on_radio_event(Event::Status(samples::news_status(&l)));
    assert!(w.radio().get_news_on());
    assert_ne!(
        ui.radio.borrow().last,
        ui.radio.borrow().status.as_ref().map(|s| s.station.clone())
    );
    tap(key.0, key.1);
    assert_eq!(sent(), [Command::Stop]);
    w.set_page("stations");
    // 24 favourites at most: a short line.
    ui.on_radio_event(Event::Refused(crate::radio::Refusal::FavouritesFull));
    assert!(!w.radio().get_radio_notice().is_empty());
    // The panel hears of it too (its answer had come before the radio did the change).
    assert_eq!(
        ui.radio.borrow().refused(std::time::Instant::now()),
        Some("list_full")
    );
    // The music's ways lead to the Radio page while the radio is what plays.
    assert!(w.radio().get_radio_on());
    // Settings' row Widgets says it.
    ui.refresh_tiles();
    assert!(
        w.settings().get_tile_widgets().contains("Radio on air"),
        "{}",
        w.settings().get_tile_widgets()
    );
    // Stopped: the turn goes on.
    ui.on_radio_event(Event::Status(None));
    assert!(!w.radio().get_radio_on());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The Radio page with a station on: its bar (x 448..1208, y 664..752) holds the volume.
fn radio_page_on(
    name: &str,
) -> (
    Rc<Ui<crate::ui::sw::CompanionWindow>>,
    PathBuf,
    std::sync::mpsc::Receiver<CoreEvent>,
) {
    use crate::radio::Event;
    let (ui, dir, rx) = headless_ui_rx(name);
    ui.show(Phase::Home);
    let l = ui.locale.borrow().clone();
    ui.on_radio_event(Event::Favourites(samples::radio_favourites(&l)));
    ui.on_radio_event(Event::Status(Some(samples::radio_status(&l))));
    ui.screen.set_page("radio");
    ui.on_page("radio");
    slint::platform::update_timers_and_animations();
    (ui, dir, rx)
}

/// A tap and a drag on the Radio page's volume bar set the device volume, as the control
/// centre's bar does (the same request the core snaps, saves and shows).
#[test]
fn radio_volume_reaches_the_core() {
    use crate::volume::VolumeRequest;
    use slint::LogicalPosition;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir, rx) = radio_page_on("radio-volume");
    let w = &ui.screen;
    assert!(!w.radio().get_radio_empty());
    let _ = rx.try_iter().count();
    let sent = || -> Vec<VolumeRequest> {
        rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Volume(r) => Some(r),
                _ => None,
            })
            .collect()
    };
    let button = PointerEventButton::Left;
    let win = w.window();
    // The bar: x 456..884 (a quarter in: 25%), y 672..744.
    let at = |x: f32| LogicalPosition::new(x, 708.0);
    win.dispatch_event(WindowEvent::PointerPressed {
        position: at(563.0),
        button,
    });
    win.dispatch_event(WindowEvent::PointerReleased {
        position: at(563.0),
        button,
    });
    slint::platform::update_timers_and_animations();
    assert_eq!(sent(), [VolumeRequest::Set(25)]);
    // A drag to three quarters.
    win.dispatch_event(WindowEvent::PointerPressed {
        position: at(563.0),
        button,
    });
    win.dispatch_event(WindowEvent::PointerMoved {
        position: at(670.0),
    });
    win.dispatch_event(WindowEvent::PointerMoved {
        position: at(777.0),
    });
    win.dispatch_event(WindowEvent::PointerReleased {
        position: at(777.0),
        button,
    });
    slint::platform::update_timers_and_animations();
    assert_eq!(sent().last(), Some(&VolumeRequest::Set(75)));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A volume changed elsewhere (the Vol± keys, a reflex) moves the Radio page's bar while it
/// is open: the fill reaches past the middle only at the higher level.
#[test]
fn radio_volume_follows_the_device() {
    let (ui, dir, _rx) = radio_page_on("radio-volume-follows");
    let w = &ui.screen;
    // Three quarters along the bar, in its fill's row (clear of the icon and the figure).
    let probe = || {
        let snap = w.window().take_snapshot().unwrap();
        let (x, y) = (456 + 428 * 3 / 4, 690);
        let p = snap.as_slice()[y * snap.width() as usize + x];
        (p.r, p.g, p.b)
    };
    ui.apply(UiCommand::VolumeNow(20));
    slint::platform::update_timers_and_animations();
    let low = probe();
    ui.apply(UiCommand::Volume(90));
    slint::platform::update_timers_and_animations();
    let high = probe();
    assert_ne!(low, high, "the bar did not follow the volume");
    ui.apply(UiCommand::VolumeNow(20));
    slint::platform::update_timers_and_animations();
    assert_eq!(probe(), low);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Stations opened from Settings → Widgets goes back to Widgets, from the Radio page back to
/// the Radio page; a page's own `page-back` is not touched (M2 of the review).
#[test]
fn back_from_stations_goes_where_it_came_from() {
    use slint::Model;
    let (ui, dir, _rx) = headless_ui_rx("stations-back");
    let w = &ui.screen;
    let l = ui.locale.borrow().clone();
    ui.on_radio_event(crate::radio::Event::Favourites(samples::radio_favourites(
        &l,
    )));
    ui.show(Phase::Home);
    // The Radio row first: on the screen without scrolling.
    ui.widget_order
        .borrow_mut()
        .sort_by_key(|p| p.kind != WidgetKind::Radio);
    ui.refresh_widget_settings();
    w.set_page_back("altro");
    w.set_page("widgets");
    ui.on_page("widgets");
    slint::platform::update_timers_and_animations();
    // The Radio row: the second group starts at 220 px, rows of 76 px (104 with a hint).
    let pages = w.home().get_widget_pages();
    let i = (0..pages.row_count())
        .find(|i| pages.row_data(*i).unwrap().key == "radio")
        .unwrap();
    let top: f32 = (0..i)
        .map(|k| {
            if pages.row_data(k).unwrap().hint.is_empty() {
                76.0
            } else {
                104.0
            }
        })
        .sum();
    tap_on(w, 600.0, 220.0 + top + 38.0);
    assert_eq!(w.get_page(), "stations");
    ui.on_page("stations");
    tap_on(w, 440.0, 64.0);
    assert_eq!(w.get_page(), "widgets", "back to Widgets");
    assert_eq!(w.app().get_page_back(), "altro", "page-back untouched");
    // From the Radio page: All stations, then back to the Radio page.
    w.set_page("radio");
    ui.on_page("radio");
    tap_on(w, 1150.0, 334.0);
    assert_eq!(w.get_page(), "stations");
    tap_on(w, 440.0, 64.0);
    assert_eq!(w.get_page(), "radio");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Few favourites: the tiles of the widget and of the Radio page fill the room down to the
/// bottom (a tap low on a lone one plays it), and an odd one has beside it the place for one
/// more, which opens the Stations page; back goes where it came from. On air too, in the
/// widget's chips.
#[test]
fn few_favourites_fill_the_room_and_offer_one_more() {
    use crate::radio::{Command, Event};
    let (ui, dir, rx) = headless_ui_rx("radio-few");
    let w = &ui.screen;
    let l = ui.locale.borrow().clone();
    let favs = samples::radio_favourites(&l);
    let sent = || -> Vec<Command> {
        rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Ui(UiEvent::Radio(c)) => Some(c),
                _ => None,
            })
            .collect()
    };
    let opens_stations = |x: f32, y: f32, back: &str| {
        tap_on(w, x, y);
        assert_eq!(w.get_page(), "stations", "{x} {y}");
        ui.on_page("stations");
        // On a list to choose from, not on the favourites already there.
        assert_eq!(w.radio().get_stations_chosen(), 1);
        tap_on(w, 440.0, 64.0);
        assert_eq!(w.get_page(), back);
        ui.on_page(back);
    };
    // Home Assistant there, also after a page: no status card, the widget has the three slots.
    ui.show(Phase::Home);
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Radio.into()];
    ui.on_radio_event(Event::Favourites(favs[..1].to_vec()));
    ui.refresh_home();
    w.set_page("home");
    // Silent, one: its tile down to the widget's bottom, the place for one more beside it.
    let _ = sent();
    tap_on(w, 640.0, 570.0);
    assert_eq!(sent(), [Command::PlayStation(favs[0].clone())]);
    opens_stations(1020.0, 480.0, "home");
    // Asked for once, by the tap; the page's opening does not ask again.
    assert!(matches!(&sent()[..], [Command::Search { .. }]));
    // Three: the fourth place.
    ui.on_radio_event(Event::Favourites(favs[..3].to_vec()));
    opens_stations(1020.0, 540.0, "home");
    // On air with one: its chip and the place for one more share the row.
    ui.on_radio_event(Event::Favourites(favs[..1].to_vec()));
    ui.on_radio_event(Event::Status(Some(samples::radio_status(&l))));
    assert!(w.home().get_widget_live_shown());
    opens_stations(920.0, 534.0, "home");
    // The Radio page: one, then none (the place takes the whole row).
    w.set_page("radio");
    ui.on_page("radio");
    let _ = sent();
    tap_on(w, 640.0, 610.0);
    assert_eq!(sent(), [Command::PlayStation(favs[0].clone())]);
    opens_stations(1020.0, 610.0, "radio");
    ui.on_radio_event(Event::Favourites(Vec::new()));
    opens_stations(640.0, 480.0, "radio");
    // A genre left chosen stays: it is a list to choose from too.
    w.radio().invoke_radio_action("chip".into(), "2".into());
    w.radio().invoke_radio_action("add".into(), "".into());
    assert_eq!(w.radio().get_stations_chosen(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// No favourite yet: the widget's Radio page invites, and a tap on it opens the Stations
/// page; back goes home.
#[test]
fn the_empty_radio_widget_opens_the_stations() {
    let (ui, dir, _rx) = headless_ui_rx("radio-invite");
    let w = &ui.screen;
    ui.show(Phase::Home);
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Radio.into()];
    ui.refresh_home();
    assert_eq!(ui.widget.borrow().kind(), Some(WidgetKind::Radio));
    assert_eq!(w.home().get_widget_title(), "Radio");
    assert!(!w.home().get_widget_live_shown());
    let rows = w.home().get_widget_rows();
    assert_eq!(slint::Model::row_count(&rows), 1);
    assert_eq!(
        slint::Model::row_data(&rows, 0).unwrap().text,
        "Choose a station"
    );
    w.set_page("home");
    tap_on(w, 800.0, 500.0);
    assert_eq!(w.get_page(), "stations");
    ui.on_page("stations");
    tap_on(w, 440.0, 64.0);
    assert_eq!(w.get_page(), "home");
    // Its row in Settings → Widgets says the same.
    ui.refresh_widget_settings();
    let pages = w.home().get_widget_pages();
    let radio = (0..slint::Model::row_count(&pages))
        .map(|i| slint::Model::row_data(&pages, i).unwrap())
        .find(|p| p.key == "radio")
        .unwrap();
    assert_eq!(radio.hint, "Choose a station · Tap here");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `[radio] enabled = false` with favourites saved before: no Radio page in the widget's
/// turn nor in Widgets, the radio's pages are never shown (M3 of the review).
#[test]
fn the_radio_turned_off_is_nowhere_on_the_screen() {
    use slint::Model;
    let favs = samples::radio_favourites(&locale::load(&locale::repo_locales(), "en").unwrap());
    let (ui, dir, rx) = headless_ui_with("radio-off", false, |d| {
        crate::settings::Settings::in_dir(d).save_radio_favourites(&favs);
    });
    let w = &ui.screen;
    ui.view.set(Phase::Home);
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Next.into(), WidgetKind::Radio.into()];
    ui.desk.borrow_mut().upcoming = vec![(now_unix() as i64 + 3600, "Dentist".into())];
    ui.refresh_home();
    assert_eq!(w.home().get_widget_count(), 1, "only Next in the turn");
    ui.refresh_widget_settings();
    let pages = w.home().get_widget_pages();
    assert!((0..pages.row_count()).all(|i| pages.row_data(i).unwrap().key != "radio"));
    assert_eq!(pages.row_count(), WidgetKind::ALL.len() - 1);
    for p in ["radio", "stations"] {
        w.set_page(p);
        ui.on_page(p);
        assert_eq!(w.get_page(), "home", "{p}");
    }
    assert!(
        !rx.try_iter()
            .any(|e| matches!(e, CoreEvent::Ui(UiEvent::Radio(_))))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Off after a while: the Radio page's chips (the one lit cancels), what is left with its cross,
/// there and on the Music page.
#[test]
fn the_music_s_timer_on_the_radio_and_music_pages() {
    use crate::core::MusicOff;
    use slint::LogicalPosition;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir, rx) = headless_ui_rx("music-timer");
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
                CoreEvent::Ui(UiEvent::MusicTimer(m)) => Some(m),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let (chip_60, pill, header) = ((796.0, 268.0), (960.0, 268.0), (828.0, 64.0));
    ui.show(Phase::Home);
    w.set_page("radio");
    ui.on_page("radio");
    assert_eq!(tap(chip_60.0, chip_60.1), [], "the radio is off: no timer");
    let l = ui.locale.borrow().clone();
    ui.on_radio_event(crate::radio::Event::Status(Some(samples::radio_status(&l))));
    assert_eq!(tap(chip_60.0, chip_60.1), [Some(60)]);
    assert_eq!(tap(pill.0, pill.1), [], "nothing to take away");
    let left = |minutes, left| ui.show_music_timer(Some(MusicOff { minutes, left }));
    left(60, 42);
    assert_eq!(w.music().get_music_timer_text(), "Off in 42 min");
    assert_eq!(tap(chip_60.0, chip_60.1), [None], "the one lit");
    assert_eq!(tap(pill.0, pill.1), [None]);
    left(45, 45);
    assert_eq!(
        tap(chip_60.0, chip_60.1),
        [Some(60)],
        "set by voice: another"
    );
    // The Music page: only while there is one.
    w.set_page("music");
    ui.on_page("music");
    assert_eq!(tap(header.0, header.1), [None]);
    ui.show_music_timer(None);
    assert_eq!(tap(header.0, header.1), []);
    let _ = std::fs::remove_dir_all(dir);
}

/// The page of a silent radio shows the station its play key plays: the last one heard, not one
/// that never opened.
#[test]
fn a_station_that_never_played_is_not_the_last_one() {
    use crate::radio::{Event, Failure, PlayState};
    let (ui, dir, _rx) = headless_ui_rx("radio-last");
    let heard = samples::radio_status(&ui.locale.borrow().clone());
    let mut dead = heard.clone();
    dead.station.name = "Example Dead".into();
    for state in [
        PlayState::Connecting { attempt: 0 },
        PlayState::Failed(Failure::Http(451)),
    ] {
        ui.on_radio_event(Event::Status(Some(heard.clone())));
        dead.state = state;
        ui.on_radio_event(Event::Status(Some(dead.clone())));
        ui.on_radio_event(Event::Status(None));
        assert_eq!(ui.radio.borrow().last.as_ref(), Some(&heard.station));
    }
    drop(ui);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- The small layout (960x480), a finger on the panel's own pixels.

/// What the radio was asked for since the last time.
fn asked(s: &layout::Small) -> Vec<crate::radio::Command> {
    s.rx.try_iter()
        .filter_map(|e| match e {
            CoreEvent::Ui(UiEvent::Radio(c)) => Some(c),
            _ => None,
        })
        .collect()
}

/// A tap on a small page, and what it asked of the radio.
fn asks(s: &mut layout::Small, x: f32, y: f32) -> Vec<crate::radio::Command> {
    let _ = asked(s);
    s.tap(x, y);
    asked(s)
}

#[test]
fn small_radio_every_target() {
    use crate::radio::{Command, Event};
    let mut s = headless_small("radio");
    assert!(s.is_small());
    let page = |s: &layout::Small| s.ui.screen.get_page();
    let favs = samples::radio_favourites(&s.ui.locale.borrow().clone());
    // The actions' column, the stop key beside the volume.
    assert_eq!(asks(&mut s, 872.0, 60.0), [Command::Previous]);
    assert_eq!(asks(&mut s, 872.0, 216.0), [Command::Toggle]);
    assert_eq!(asks(&mut s, 872.0, 380.0), [Command::Next]);
    assert_eq!(asks(&mut s, 768.0, 440.0), [Command::Stop]);
    // Three favourites and, last, the way to all.
    for (i, at) in [(390.0, 280.0), (666.0, 280.0), (390.0, 360.0)]
        .into_iter()
        .enumerate()
    {
        let wanted = Command::PlayStation(favs[i].clone());
        assert_eq!(asks(&mut s, at.0, at.1), [wanted], "{i}");
    }
    s.tap(666.0, 360.0);
    assert_eq!(page(&s), "stations");
    assert!(s.is_small());
    s.tap(290.0, 40.0);
    assert_eq!(page(&s), "radio");
    // Sounds has the desk's layout, scaled; its tab Radio comes back here.
    s.tap(608.0, 40.0);
    assert_eq!(page(&s), "sounds");
    assert!(!s.is_small());
    s.tap(544.0, 38.0);
    assert_eq!(page(&s), "radio");
    assert!(s.is_small());
    // With fewer favourites the way to all comes up in their place.
    for (n, at) in [
        (1, (666.0, 280.0)),
        (2, (390.0, 360.0)),
        (0, (390.0, 280.0)),
    ] {
        s.ui.on_radio_event(Event::Favourites(favs[..n].to_vec()));
        s.settle();
        s.tap(at.0, at.1);
        assert_eq!(page(&s), "stations", "{n} favourites");
        s.tap(290.0, 40.0);
    }
    s.ui.screen.radio().set_radio_back("home".into());
    s.tap(290.0, 40.0);
    assert_eq!(page(&s), "home");
}

#[test]
fn small_radio_volume_and_timer() {
    use crate::core::MusicOff;
    use crate::volume::VolumeRequest;
    let mut s = headless_small("radio");
    let volumes = |s: &layout::Small| -> Vec<VolumeRequest> {
        s.rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Volume(r) => Some(r),
                _ => None,
            })
            .collect()
    };
    let _ = volumes(&s);
    // The bar: x 256..720. A quarter of it, then a drag to three.
    s.tap(372.0, 440.0);
    assert_eq!(volumes(&s), [VolumeRequest::Set(25)]);
    s.drag((372.0, 440.0), (604.0, 440.0));
    assert_eq!(volumes(&s).last(), Some(&VolumeRequest::Set(75)));
    // The choices; while one is set, what is left takes their place, and gives it back.
    let timers = |s: &layout::Small| -> Vec<Option<u32>> {
        s.rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Ui(UiEvent::MusicTimer(m)) => Some(m),
                _ => None,
            })
            .collect()
    };
    for (x, minutes) in [(468.0, 30), (540.0, 60), (612.0, 90)] {
        s.tap(x, 204.0);
        assert_eq!(timers(&s), [Some(minutes)]);
    }
    s.ui.show_music_timer(Some(MusicOff {
        minutes: 60,
        left: 42,
    }));
    s.settle();
    s.tap(540.0, 204.0);
    assert_eq!(timers(&s), [None]);
    s.ui.show_music_timer(None);
    s.settle();
    s.tap(540.0, 204.0);
    assert_eq!(timers(&s), [Some(60)]);
}

/// Nothing to play: a station is asked for by voice, or chosen.
#[test]
fn small_radio_empty() {
    let mut s = headless_small("radio-empty");
    assert!(s.is_small());
    assert_eq!(asks(&mut s, 872.0, 380.0), []);
    s.tap(872.0, 216.0);
    let talk = |e| matches!(e, CoreEvent::Ui(UiEvent::Talk));
    assert!(s.rx.try_iter().any(talk));
    // (Out of the conversation that the tap began, which the core would.)
    s.tap(390.0, 280.0);
    assert_eq!(s.ui.screen.get_page(), "stations");
    // On a list to choose from.
    assert_eq!(s.ui.screen.radio().get_stations_chosen(), 1);
}

#[test]
fn small_stations_every_target() {
    use crate::radio::{Command, DirError, Event, Query, Refusal};
    let mut s = headless_small("stations");
    assert!(s.is_small());
    let page = |s: &layout::Small| s.ui.screen.get_page();
    let list = samples::radio_list(&s.ui.locale.borrow().clone());
    let play = |i: usize| vec![Command::PlayStation(list[i].clone())];
    // The boxes, two a row; their hearts.
    assert_eq!(asks(&mut s, 380.0, 190.0), play(0));
    assert_eq!(asks(&mut s, 650.0, 190.0), play(1));
    assert_eq!(asks(&mut s, 380.0, 290.0), play(2));
    let gone = Command::RemoveFavourite(list[0].key().into());
    assert_eq!(asks(&mut s, 492.0, 192.0), [gone]);
    let kept = Command::AddFavourite(list[1].clone());
    assert_eq!(asks(&mut s, 768.0, 192.0), [kept]);
    // Scrolled to its end, the last of the seven has come up; a drag plays nothing.
    let _ = asked(&s);
    s.drag((400.0, 420.0), (400.0, 200.0));
    s.settle();
    assert_eq!(asked(&s), []);
    assert_eq!(asks(&mut s, 380.0, 420.0), play(6));
    // The news, and back.
    s.tap(872.0, 60.0);
    assert_eq!(page(&s), "news");
    assert!(s.is_small());
    s.tap(290.0, 40.0);
    assert_eq!(page(&s), "stations");
    // By voice.
    s.tap(872.0, 216.0);
    let talk = |e| matches!(e, CoreEvent::Ui(UiEvent::Talk));
    assert!(s.rx.try_iter().any(talk));
    // The lists: the first one in view, then one that was past the edge.
    s.tap(300.0, 108.0);
    assert_eq!(s.ui.screen.radio().get_stations_chosen(), 0);
    s.drag((700.0, 108.0), (300.0, 108.0));
    s.settle();
    s.tap(700.0, 108.0);
    let far = s.ui.screen.radio().get_stations_chosen();
    assert!(far > 4, "{far}");
    // No network: asked again, by its key in the middle.
    let search = asked(&s).pop();
    let Some(Command::Search { request, query, .. }) = search else {
        panic!("{search:?}")
    };
    s.ui.on_radio_event(Event::List {
        request,
        query,
        result: Err(DirError::Unreachable("down".into())),
    });
    s.settle();
    assert_eq!(s.ui.screen.radio().get_stations_state(), "offline");
    let again = asks(&mut s, 528.0, 366.0);
    let [Command::Search { request, .. }] = again[..] else {
        panic!("{again:?}")
    };
    s.ui.on_radio_event(Event::List {
        request,
        query: Query::Tag("pop".into()),
        result: Ok(list.clone()),
    });
    // What it refused is over the list, for a moment.
    s.ui.on_radio_event(Event::Refused(Refusal::FavouritesFull));
    s.settle();
    assert!(!s.ui.screen.radio().get_radio_notice().is_empty());
}

#[test]
fn small_news_every_target() {
    use crate::radio::{Command, Event};
    let mut s = headless_small("news");
    assert!(s.is_small());
    let rows = s.ui.screen.radio().get_news_rows();
    let key = |i: usize| slint::Model::row_data(&rows, i).unwrap().key.to_string();
    let chosen = |got: Vec<Command>| match &got[..] {
        [Command::NewsSource(n)] => n.key.clone(),
        _ => panic!("{got:?}"),
    };
    for i in [0, 1, 3] {
        let got = asks(&mut s, 400.0, 174.0 + 68.0 * i as f32);
        assert_eq!(chosen(got), key(i));
    }
    // To the end of the list: its last row is whole over the bottom.
    let _ = asked(&s);
    for _ in 0..3 {
        s.drag((400.0, 440.0), (400.0, 180.0));
        s.settle();
    }
    assert_eq!(asked(&s), []);
    let last = slint::Model::row_count(&rows) - 1;
    assert_eq!(chosen(asks(&mut s, 400.0, 436.0)), key(last));
    // Listen, and Stop in its place.
    assert_eq!(asks(&mut s, 872.0, 216.0), [Command::News]);
    let news = samples::news_status(&s.ui.locale.borrow().clone());
    s.ui.on_radio_event(Event::Status(news));
    s.settle();
    assert_eq!(asks(&mut s, 872.0, 216.0), [Command::Stop]);
    s.tap(290.0, 40.0);
    assert_eq!(s.ui.screen.get_page(), "stations");
}
