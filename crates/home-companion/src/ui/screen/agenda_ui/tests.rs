// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::super::room_lock_ui::tests::{open, turned_on, view_of};
use super::super::tests::{headless_ui_rx, headless_ui_with};
use super::super::{Change, HubCmd, HubMsg, UiCommand, cards};
use super::*;
use crate::ui::bridge::state::by_name::States;
use crate::ui::sw::CompanionWindow;
use slint::Model;
use std::sync::mpsc::Receiver;

type Ui0 = Rc<Ui<CompanionWindow>>;

fn soon(ui: &Ui0, seconds: i64, title: &str) -> AgendaItem {
    let start = ui.now() as i64 + seconds;
    AgendaItem {
        start,
        end: start + 3600,
        title: title.into(),
        calendar: "calendar.family".into(),
        calendar_name: "Family".into(),
        ..Default::default()
    }
}

fn sounds(rx: &Receiver<crate::core::CoreEvent>) -> usize {
    rx.try_iter()
        .filter(|e| matches!(e, crate::core::CoreEvent::Ui(UiEvent::Reminder)))
        .count()
}

/// The notice's place on the home, if it is there.
fn notice(ui: &Ui0) -> Option<usize> {
    let kinds = ui.card_kinds.borrow();
    kinds.iter().position(|k| *k == "hc-calendar")
}

/// The page says why it is empty, then what there is, then from when it is.
#[test]
fn the_page_follows_the_calendars() {
    let (ui, dir, _rx) = headless_ui_rx("agenda-page");
    // At noon: near midnight an hour's appointment is on two days.
    ui.time_for_tests.set(Some(1_798_804_800.0));
    ui.end_loading();
    let w = &ui.screen;
    open(&ui, PAGE);
    let l = ui.locale.borrow().clone();
    assert_eq!(w.agenda().get_note(), l.text("agenda_offline"));
    assert_eq!(
        w.agenda().get_empty(),
        "",
        "not \"nothing\": nobody read it"
    );
    ui.agenda_brain(true);
    ui.agenda_link(true);
    assert_eq!(w.agenda().get_note(), "");
    assert_eq!(w.agenda().get_empty(), l.text("agenda_no_calendars"));
    ui.agenda_read(vec![soon(&ui, 60, "Dentist")], false);
    let rows: Vec<_> = w.agenda().get_rows().iter().collect();
    assert_eq!(rows.len(), 2);
    assert!(!rows[0].day.is_empty() && rows[0].title.is_empty());
    assert!(rows[1].title == "Dentist" && rows[1].calendar == "Family");
    ui.agenda_link(false);
    assert!(w.agenda().get_note() != "");
    assert_eq!(w.agenda().get_rows().row_count(), 2, "it stays");
    ui.agenda_link(true);
    assert_eq!(w.agenda().get_note(), "");
    ui.agenda_brain(false);
    assert!(w.agenda().get_note() != "", "nobody reads the calendars");
    // One whose title the calendar keeps to itself, and more than the page has.
    assert_eq!(w.agenda().get_more(), "");
    ui.agenda_read(vec![soon(&ui, 60, "")], true);
    let title = w.agenda().get_rows().row_data(1).unwrap().title;
    assert_eq!(title, l.text("agenda_busy"));
    assert_eq!(w.agenda().get_more(), l.text("agenda_more"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// By voice it opens over any page; held to its room it is behind the PIN, as every page of what
/// the family has to do, and its keys do nothing for who is not in.
#[test]
fn it_opens_by_voice_or_asks_the_pin() {
    let (ui, dir, _rx) = headless_ui_rx("agenda-voice");
    ui.end_loading();
    let w = &ui.screen;
    ui.apply(UiCommand::Page(PAGE));
    assert_eq!(
        (w.app().get_page().as_str(), w.app().get_dialog().as_str()),
        (PAGE, "")
    );
    assert_eq!(w.app().get_page_back(), "home");
    w.agenda().invoke_notice_step(1);
    assert_eq!(ui.agenda.borrow().lead, 5);
    open(&ui, "home");
    turned_on(&ui);
    w.agenda().invoke_notice_step(1);
    assert_eq!(ui.agenda.borrow().lead, 5, "not without the PIN");
    assert_eq!(model::panel_state(&*ui)["agenda_notice"], "5");
    ui.apply(UiCommand::Page(PAGE));
    assert_eq!(w.app().get_dialog(), "pin");
    assert!(w.app().get_page() != PAGE);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The page's keys write the setting, the panel's reaches the page.
#[test]
fn the_notice_is_chosen_on_the_page() {
    // As it was left, after a restart.
    let (ui, dir, _rx) = headless_ui_with("agenda-setting", true, |d| {
        let s = Settings::in_dir(d);
        assert_eq!(s.agenda_notice(), 0, "off at first");
        model::save(&s, &Change::AgendaNotice(15));
    });
    let w = &ui.screen;
    assert_eq!(w.agenda().get_notice(), "15 min");
    for _ in 0..3 {
        w.agenda().invoke_notice_step(-1);
    }
    let off = ui.locale.borrow().text("agenda_notice_off").to_string();
    assert_eq!(w.agenda().get_notice(), off.as_str());
    w.agenda().invoke_notice_step(1);
    assert_eq!(ui.agenda.borrow().lead, 5);
    let set = |v: &str| model::panel_set(&*ui, "agenda_notice", &json!(v));
    assert_eq!(set("30"), Ok(()));
    assert_eq!(w.agenda().get_notice(), "30 min");
    assert!(set("7").is_err());
    assert_eq!(model::panel_state(&*ui)["agenda_notice"], "30");
    let _ = std::fs::remove_dir_all(&dir);
}

/// One card and one sound, whose OK Home Assistant does not hear of; at night no sound, and none
/// for what was due before anybody looked.
#[test]
fn the_notice_of_an_appointment() {
    let (ui, dir, rx) = headless_ui_rx("agenda-notice");
    ui.end_loading();
    let (hub, fired) = std::sync::mpsc::channel();
    ui.set_hub(hub, Vec::new());
    ui.apply_hub(HubMsg::Link {
        up: true,
        last_seen: 0,
    });
    ui.desk.borrow_mut().night_now = false;
    ui.agenda_notice_set(10);
    // After a restart, already within its ten minutes: the card alone.
    ui.agenda_read(vec![soon(&ui, 300, "Dentist")], false);
    assert!(notice(&ui).is_some());
    assert_eq!(sounds(&rx), 0);
    ui.agenda_look();
    ui.agenda_read(vec![soon(&ui, 300, "Dentist")], false);
    let kinds = |ui: &Ui0| {
        let k = ui.card_kinds.borrow();
        k.iter().filter(|k| cards::HA_KINDS.contains(k)).count()
    };
    assert_eq!(kinds(&ui), 1, "once");
    fired.try_iter().count();
    assert!(ui.ha_card_ok(notice(&ui).unwrap()));
    assert!(notice(&ui).is_none());
    assert!(!fired.try_iter().any(|c| matches!(c, HubCmd::Fire { .. })));
    // Due since a moment ago: as if the last look was a minute back.
    #[allow(clippy::field_reassign_with_default)] // its other fields are its own
    let due = |title: &str| {
        let e = soon(&ui, 599, title);
        let mut a = agenda::Agenda::default();
        a.lead = 10;
        a.items = Some(vec![e]);
        a.items.as_mut().unwrap()[0].start += 60;
        a.look(ui.now() as i64 - 60);
        a.items.as_mut().unwrap()[0].start -= 60;
        *ui.agenda.borrow_mut() = a;
        ui.agenda_look();
        sounds(&rx)
    };
    assert_eq!(due("Haircut"), 1);
    assert!(notice(&ui).is_some());
    ui.desk.borrow_mut().night_now = true;
    assert_eq!(due("Early train"), 0, "at night the card alone");
    assert_eq!(kinds(&ui), 2);
    // Cancelled in the meantime: its card goes with it.
    ui.agenda_read(vec![], false);
    assert_eq!(kinds(&ui), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn only_its_own_cards_are_kept_from_home_assistant() {
    assert!(own_card(&agenda::card_id(1, "a", "calendar.b")));
    assert!(own_card(&format!("{MISSED_ALARM}07:00")));
    assert!(!own_card("agenda-1") && !own_card("washing"));
}

/// With calendars in Home Assistant More's tile and the tabs lead to the agenda; without, all is
/// as it was.
#[test]
fn the_tile_is_the_agendas_with_calendars() {
    let (ui, dir, _rx) = headless_ui_rx("agenda-tile");
    let w = &ui.screen;
    ui.show_later();
    assert!(!w.agenda().get_calendars());
    ui.apply_hub(HubMsg::Entities(crate::ha::hub::Entities {
        todo: vec![],
        calendar: vec![("calendar.family".into(), "Family".into())],
    }));
    assert!(w.agenda().get_calendars());
    assert_eq!(w.agenda().get_tile(), "", "nothing read, nothing said");
    ui.agenda_read(
        vec![soon(&ui, -60, "Dentist"), soon(&ui, 3 * 86400, "Car")],
        false,
    );
    assert_eq!(w.agenda().get_tile(), "1 today");
    ui.agenda_read(vec![], false);
    assert_eq!(w.agenda().get_tile(), "Nothing today");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Asked for while Home Assistant's view covers the screen (by the brain, or by a reflex): the
/// view closes, or the page would be open where nobody sees it.
#[test]
fn the_agenda_comes_in_front_of_the_view() {
    use crate::ui::webview::visible;
    let (ui, dir, _rx) = headless_ui_rx("agenda-over-view");
    let casa = view_of(&ui, &dir);
    casa.open();
    assert!(visible());
    ui.apply(UiCommand::Page(PAGE));
    casa.housekeeping();
    assert!(!visible());
    assert_eq!(ui.screen.app().get_page(), PAGE);
    let _ = std::fs::remove_dir_all(&dir);
}
