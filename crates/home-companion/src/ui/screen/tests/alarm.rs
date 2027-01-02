// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What the alarms are on the screen.

use super::*;
use crate::ha::hub::{HubCmd, HubMsg};
use crate::ui::sw;

/// What the screen asked of the core.
fn asked(rx: &std::sync::mpsc::Receiver<CoreEvent>) -> Vec<UiEvent> {
    rx.try_iter()
        .filter_map(|e| match e {
            CoreEvent::Ui(e) => Some(e),
            _ => None,
        })
        .collect()
}

/// Suspend, confirmed: the core first learns when the next reminder is due, not one that passed.
#[test]
fn suspend_tells_the_next_reminder() {
    let (ui, dir, rx) = headless_ui_rx("suspend-reminder");
    let now = now_unix() as i64;
    ui.desk.borrow_mut().upcoming = vec![(now - 30, "Bin".into()), (now + 900, "Oven".into())];
    asked(&rx);
    ui.screen.settings().invoke_suspend_confirmed();
    let e = asked(&rx);
    assert!(
        matches!(e[..], [UiEvent::NextReminder(Some(t)), UiEvent::Suspend] if t == now + 900),
        "{e:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Timers and alarms, the page's list, as the screen has it.
fn rows(ui: &Ui<crate::ui::sw::CompanionWindow>) -> Vec<(String, String, String)> {
    use slint::Model;
    (ui.screen.timers().get_alarm_rows().iter())
        .map(|r| (r.time.into(), r.days.into(), r.snoozed.into()))
        .collect()
}

/// New alarm: the bell, or one of the favourite stations; the row and the ringing page name it.
#[test]
fn a_new_alarm_wakes_with_a_station() {
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir, rx) = headless_ui_rx("alarm-station");
    let tap = |x: f32, y: f32| {
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        let w = ui.screen.window();
        w.dispatch_event(WindowEvent::PointerPressed { position, button });
        w.dispatch_event(WindowEvent::PointerReleased { position, button });
        slint::platform::update_timers_and_animations();
    };
    let saved = || {
        (asked(&rx).into_iter()).find_map(|e| match e {
            UiEvent::AlarmSave(.., sound) => Some(sound),
            _ => None,
        })
    };
    let open = || {
        ui.screen.set_dialog("");
        slint::platform::update_timers_and_animations();
        ui.screen.set_dialog("new-alarm");
        slint::platform::update_timers_and_animations();
    };
    let favs = samples::radio_favourites(&ui.locale.borrow());
    ui.on_radio_event(crate::radio::Event::Favourites(favs.clone()));
    open();
    tap(976.0, 595.0);
    assert_eq!(saved(), Some(AlarmSound::Bell));
    open();
    tap(776.0, 487.0);
    tap(976.0, 595.0);
    let jazz = favs[0].clone();
    assert_eq!(saved(), Some(AlarmSound::Station(Box::new(jazz.clone()))));
    // The favourites change under the dialog (the browser panel): the one chosen stays, whatever
    // its place; one that is gone is the bell.
    for (now, want) in [
        (
            favs.iter().rev().cloned().collect::<Vec<_>>(),
            AlarmSound::Station(Box::new(jazz.clone())),
        ),
        (favs[1..].to_vec(), AlarmSound::Bell),
    ] {
        ui.on_radio_event(crate::radio::Event::Favourites(favs.clone()));
        open();
        tap(776.0, 487.0);
        ui.on_radio_event(crate::radio::Event::Favourites(now));
        tap(976.0, 595.0);
        assert_eq!(saved(), Some(want));
    }
    ui.on_radio_event(crate::radio::Event::Favourites(favs.clone()));
    // The next one starts from the bell.
    open();
    tap(976.0, 595.0);
    assert_eq!(saved(), Some(AlarmSound::Bell));

    let mut all = crate::alarms::Alarms::in_memory();
    all.add_with(7, 0, 31, Some(jazz.clone()));
    ui.apply(UiCommand::Alarms(all.list().to_vec()));
    ui.refresh_timers();
    assert!(rows(&ui)[0].1.ends_with(&format!(" · {}", jazz.name)));
    let t = ui.screen.timers();
    let wakes = |bell| {
        ui.apply(UiCommand::WakesWith(Some(crate::core::WakesWith {
            station: jazz.name.clone(),
            bell,
        })));
        (
            t.get_ringing_radio().to_string(),
            t.get_ringing_radio_plays(),
        )
    };
    assert_eq!(wakes(false), (jazz.name.clone(), true));
    let failed = format!("{} cannot be heard: the bell", jazz.name);
    assert_eq!(wakes(true), (failed, false));
    ui.apply(UiCommand::WakesWith(None));
    assert_eq!(t.get_ringing_radio(), "");
    let _ = std::fs::remove_dir_all(dir);
}

/// What rings says on its button when it rings again, and the button asks for it.
#[test]
fn the_ringing_page_says_how_long_the_snooze_is() {
    let (ui, dir, rx) = headless_ui_rx("snooze-button");
    let label = || ui.screen.timers().get_snooze_label().to_string();
    let ring = |name: &str, kind: &str| {
        ui.apply(UiCommand::Messages(vec![(name.into(), kind.into())]));
        ui.apply(UiCommand::View(Phase::Ringing));
    };
    ring("07:00", "alarm");
    assert_eq!(label(), "Snooze 10 min");
    asked(&rx);
    ui.screen.timers().invoke_snoozed();
    assert_eq!(asked(&rx), [UiEvent::Snooze]);
    // Another choice, on the page of the alarms: kept, told to the core, on the button.
    let step = |by| ui.screen.timers().invoke_snooze_step(by);
    step(1);
    step(1);
    assert_eq!(ui.screen.timers().get_snooze_text(), "15 min");
    let fifteen = Manner {
        snooze: 15,
        ..Default::default()
    };
    assert_eq!(asked(&rx).last(), Some(&UiEvent::Alarms(fifteen)));
    ring("07:00", "alarm");
    assert_eq!(label(), "Snooze 15 min");
    ui.flush_settings();
    assert_eq!(Settings::in_dir(&dir).alarms(), fifteen);
    step(-1);
    step(-1);
    step(-1);
    assert_eq!(ui.screen.timers().get_snooze_text(), "5 min");
    // A timer has its one more minute.
    ring("Pasta", "timer");
    assert_eq!(label(), "+1 minute");
    let _ = std::fs::remove_dir_all(dir);
}

/// A snoozed alarm: first in the list with its new time, on the home and on the night's line; its
/// cross calls it off, with the time to think again.
#[test]
fn a_snoozed_alarm_is_shown_where_the_alarms_are() {
    let (ui, dir, rx) = headless_ui_rx("snoozed-shown");
    let due_unix = now_unix() + 600.0;
    let again = local_hm(due_unix as i64).0;
    let alarm = Alarm {
        id: 3,
        hour: 7,
        minute: 0,
        days: crate::alarms::EVERY_DAY,
        on: true,
        rung_minute: 0,
        since: 0,
        skip: 0,
        station: None,
    };
    ui.apply(UiCommand::Alarms(vec![alarm]));
    assert_eq!(rows(&ui).len(), 1);
    ui.apply(UiCommand::Snoozed(vec![crate::timers::Snoozed {
        id: "local-4".into(),
        time: "07:00".into(),
        due_unix,
    }]));
    let text = format!("Snoozed until {again}");
    let first = ("07:00".to_string(), text.clone(), "local-4".to_string());
    assert_eq!(rows(&ui)[0], first);
    assert_eq!((rows(&ui).len(), &rows(&ui)[1].2[..]), (2, ""));
    assert!(ui.card_kinds.borrow().contains(&"alarm"));
    ui.desk.borrow_mut().night_shown = true;
    ui.refresh_night_line();
    assert_eq!(ui.screen.app().get_night_line(), again.as_str());
    // The row's cross.
    asked(&rx);
    ui.screen.timers().invoke_timer_cancel("local-4".into());
    assert_eq!(rows(&ui).len(), 1);
    assert_eq!(ui.screen.timers().get_undo_text(), "Alarm deleted");
    assert!(asked(&rx).is_empty(), "not before the five seconds");
    ui.screen.timers().invoke_undo_clicked();
    assert_eq!(rows(&ui).len(), 2);
    ui.screen.timers().invoke_timer_cancel("local-4".into());
    ui.remove_later(Undo::Alarm(9));
    assert_eq!(asked(&rx), [UiEvent::TimerCancel("local-4".into())]);
    let _ = std::fs::remove_dir_all(dir);
}

/// An alarm that skips a time says which, in its row, and a touch there takes it back; so does the
/// chip after the command by voice, for one that is gone too. Neither asks anything by itself.
#[test]
fn a_skipped_alarm_says_so_and_can_be_taken_back() {
    use crate::alarms::{Alarms, Now, Undo as Back};
    use slint::Model;
    let (ui, dir, rx) = headless_ui_rx("skipped");
    let now = now_unix() as i64;
    let at = Now::at(now + 3 * 86_400);
    let mut a = Alarms::in_memory();
    let id = a.add(at.hour as u8, at.minute as u8, crate::alarms::EVERY_DAY);
    a.quiet(id, now);
    let said = |a: &Alarms| {
        ui.apply(UiCommand::Alarms(a.list().to_vec()));
        let rows = ui.screen.timers().get_alarm_rows();
        rows.row_data(0).unwrap().skipped.to_string()
    };
    let day = Now::at(a.list()[0].skipped(now).unwrap()).weekday;
    let names = ui.locale.borrow().days.clone();
    assert_eq!(said(&a), format!("Skipped {}", names[(day + 1) % 7]));
    asked(&rx);
    ui.screen.timers().invoke_alarm_unskip(id as i32);
    let back = Back {
        skipped: vec![id],
        gone: vec![],
    };
    assert_eq!(asked(&rx), [UiEvent::AlarmsBack(back.clone())]);
    a.unskip(id);
    assert_eq!(said(&a), "");
    // The chip.
    let undo = || ui.screen.timers().get_undo_text().to_string();
    ui.apply(UiCommand::AlarmsQuiet(back.clone()));
    assert_eq!(undo(), "Alarm skipped");
    ui.screen.timers().invoke_undo_clicked();
    assert_eq!(
        (undo(), asked(&rx)),
        (String::new(), vec![UiEvent::AlarmsBack(back)])
    );
    let gone = Back {
        skipped: vec![],
        gone: a.list().to_vec(),
    };
    ui.apply(UiCommand::AlarmsQuiet(gone));
    assert_eq!(undo(), "Alarm deleted");
    // Another takes its place: what was done stays done.
    ui.remove_later(Undo::Alarm(id));
    assert!(asked(&rx).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

/// The switch of the sound that rises: kept, and told to the core.
#[test]
fn the_rising_sound_can_be_switched_off() {
    let (ui, dir, rx) = headless_ui_rx("rising");
    assert!(ui.screen.timers().get_rising());
    asked(&rx);
    ui.screen.timers().invoke_rising_toggled(false);
    let flat = Manner {
        rising: false,
        ..Default::default()
    };
    assert_eq!(asked(&rx), [UiEvent::Alarms(flat)]);
    assert!(!ui.screen.timers().get_rising());
    ui.flush_settings();
    assert_eq!(Settings::in_dir(&dir).alarms(), flat);
    let _ = std::fs::remove_dir_all(dir);
}

/// A touch on the good morning's card opens it whole, its cross closes it.
#[test]
fn the_good_morning_opens() {
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir) = headless_demo("good-morning");
    let tap = |x: f32, y: f32| {
        slint::platform::update_timers_and_animations();
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        let w = ui.screen.window();
        w.dispatch_event(WindowEvent::PointerPressed { position, button });
        w.dispatch_event(WindowEvent::PointerReleased { position, button });
        slint::platform::update_timers_and_animations();
    };
    tap(700.0, 356.0);
    assert_eq!(ui.screen.get_dialog(), "briefing");
    assert_eq!(ui.screen.get_page(), "home");
    let text = ui.desk.borrow().reminders[0].2.clone();
    let shown = slint::ComponentHandle::global::<crate::ui::sw::HomeState>(&ui.screen);
    assert_eq!(shown.get_briefing_text(), text.as_str());
    tap(1160.0, 338.0);
    assert_eq!(ui.screen.get_dialog(), "");
    let _ = std::fs::remove_dir_all(dir);
}

/// "Good morning after the alarm": off until chosen; its card takes the place of the brain's summary,
/// with a sound only when he does not say it.
#[test]
fn good_morning_is_chosen_and_shown() {
    let (ui, dir, rx) = headless_ui_rx("good-morning");
    assert!(!ui.screen.timers().get_morning());
    ui.screen.timers().invoke_morning_toggled(true);
    let on = Manner {
        morning: true,
        ..Default::default()
    };
    assert_eq!(asked(&rx).last(), Some(&UiEvent::Alarms(on)));
    ui.flush_settings();
    assert_eq!(Settings::in_dir(&dir).alarms(), on);
    let title = ui.locale.borrow().text("briefing_title").to_string();
    ui.desk.borrow_mut().reminders = vec![(4, title.clone(), "Cloudy.".into())];
    asked(&rx);
    for (text, said) in [("Sunny.", true), ("Rain.", false)] {
        let text = text.to_string();
        ui.apply(UiCommand::Morning {
            text: text.clone(),
            said,
        });
        assert_eq!(ui.desk.borrow().reminders, [(-1, title.clone(), text)]);
        assert_eq!(asked(&rx).contains(&UiEvent::Reminder), !said);
    }
    // Said aloud, its words are his last answer too: they are on the home once.
    let long = "Rain all day. ".repeat(20);
    ui.end_loading();
    let kinds = || ui.card_kinds.borrow().clone();
    ui.apply(UiCommand::Answer(long.clone()));
    ui.refresh_home();
    assert!(kinds().contains(&"answer"), "{:?}", kinds());
    ui.apply(UiCommand::Morning {
        text: long,
        said: true,
    });
    ui.refresh_home();
    assert!(kinds().contains(&"briefing") && !kinds().contains(&"answer"));
    let _ = std::fs::remove_dir_all(dir);
}

type Made = (
    Rc<Ui<crate::ui::sw::CompanionWindow>>,
    PathBuf,
    std::sync::mpsc::Receiver<CoreEvent>,
);
type Dawn = (i64, Rc<Ui<crate::ui::sw::CompanionWindow>>, PathBuf);

/// 07:00 of a Monday, local time, and a screen at 06:29 of it with the alarms given and a sunrise
/// of half an hour. (The hour stays noon: no night mode.)
fn before_dawn(test: &str, alarms: &[(u8, u8, u8)]) -> Dawn {
    dawn_of(|| headless_ui_rx(test), alarms)
}

/// The same with the screen that `new` makes.
fn dawn_of(new: impl FnOnce() -> Made, alarms: &[(u8, u8, u8)]) -> Dawn {
    let (ui, dir, _) = new();
    let mut seven = 1_800_000_000 / 60 * 60;
    let at = |t| crate::alarms::Now::at(t);
    while (at(seven).weekday, at(seven).hour, at(seven).minute) != (0, 7, 0) {
        seven += 60;
    }
    let mut list = crate::alarms::Alarms::in_memory();
    for (h, m, days) in alarms {
        list.add(*h, *m, *days);
    }
    ui.apply(UiCommand::Alarms(list.list().to_vec()));
    let m = Manner {
        sunrise: 30,
        ..Default::default()
    };
    ui.show_alarm_manner(m);
    ui.motion.borrow_mut().loading_until = None;
    ui.motion.borrow_mut().awake = super::super::Awake::new(0.0);
    ui.apply(UiCommand::View(Phase::Home));
    look(&ui, seven - 31 * 60);
    assert_eq!(light(&ui), None, "too early");
    (seven, ui, dir)
}

/// The second that is `t`.
fn look(ui: &Ui<crate::ui::sw::CompanionWindow>, t: i64) {
    ui.time_for_tests.set(Some(t as f64));
    ui.tick_clock();
}

/// How light it is: what the screen draws and the backlight, or None for no sunrise.
fn light(ui: &Ui<crate::ui::sw::CompanionWindow>) -> Option<(f32, u32)> {
    let at = ui.sunrise.at()?;
    assert_eq!(ui.screen.app().get_sunrise(), at);
    assert!(ui.screen.app().get_night(), "the night's layout");
    Some((at, ui.backlight_level().unwrap()))
}

const MINUTE: i64 = 60;

/// From dim to full, also with the screen put to sleep, by night and with do not disturb; the
/// full light stays while the alarm rings and is over with it. The alarm is a weekday's.
#[test]
fn the_sunrise_ends_in_the_alarm() {
    let (seven, ui, dir) = before_dawn("sunrise", &[(7, 0, crate::alarms::WEEKDAYS)]);
    let full = ui.opts.screen.levels.active;
    ui.hour_for_tests.set(Some(6));
    ui.set_dnd(Some(now_unix() as u64 + 3600));
    ui.sleep();
    assert_eq!(ui.backlight_level(), Some(0));
    look(&ui, seven - 30 * MINUTE);
    let dim = ui.opts.screen.night_levels.idle;
    assert_eq!(light(&ui), Some((0.0, dim)));
    let mut last = dim;
    for m in 1..=30 {
        look(&ui, seven - (30 - m) * MINUTE);
        let (_, l) = light(&ui).unwrap();
        assert!(l > last, "minute {m}: {l} after {last}");
        last = l;
    }
    assert_eq!(light(&ui), Some((1.0, full)));
    ui.apply(UiCommand::View(Phase::Ringing));
    look(&ui, seven + 2);
    assert_eq!(ui.backlight_level(), Some(full), "no darker for the alarm");
    assert!(!ui.screen.app().get_night());
    ui.apply(UiCommand::View(Phase::Home));
    look(&ui, seven + 5);
    assert_eq!(light(&ui), None);
    assert_eq!(ui.screen.app().get_sunrise(), 0.0);
    // Tuesday's.
    look(&ui, seven + 1440 * MINUTE - 15 * MINUTE);
    assert_eq!(light(&ui).map(|l| l.0), Some(0.5));
    let _ = std::fs::remove_dir_all(dir);
}

/// Somebody is up: over for this morning's alarms, not for tomorrow's.
fn up(test: &str, how: impl Fn(&Ui<crate::ui::sw::CompanionWindow>)) {
    let (seven, ui, dir) = before_dawn(test, &[(7, 0, 127), (7, 10, 0)]);
    look(&ui, seven - 10 * MINUTE);
    assert!(light(&ui).is_some());
    how(&ui);
    for t in [-10 * MINUTE + 1, 0, 9 * MINUTE] {
        look(&ui, seven + t);
        assert_eq!(light(&ui), None, "{t}");
        assert_eq!(ui.screen.app().get_sunrise(), 0.0);
    }
    look(&ui, seven + 1440 * MINUTE - 10 * MINUTE);
    assert!(light(&ui).is_some());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_touch_ends_the_sunrise() {
    up("sunrise-touch", |ui| ui.wake(WakeSource::Touch));
}

#[test]
fn a_key_ends_the_sunrise() {
    up("sunrise-key", |ui| ui.wake(WakeSource::Key(115)));
}

#[test]
fn a_screen_put_to_sleep_ends_the_sunrise() {
    up("sunrise-sleep", |ui| ui.sleep());
}

/// The alarm deleted or moved meanwhile, a conversation, a page: the light goes, and comes back
/// where it would be.
#[test]
fn the_sunrise_follows_what_happens() {
    let (seven, ui, dir) = before_dawn("sunrise-follows", &[(7, 0, 0)]);
    let t = seven - 15 * MINUTE;
    look(&ui, t);
    assert_eq!(light(&ui).map(|l| l.0), Some(0.5));
    ui.apply(UiCommand::View(Phase::Listening));
    assert!(!ui.screen.app().get_night());
    ui.apply(UiCommand::View(Phase::Home));
    look(&ui, t + 60);
    assert!(light(&ui).unwrap().0 > 0.5);
    ui.screen.set_page("timers");
    look(&ui, t + 61);
    assert_eq!(light(&ui), None);
    ui.screen.set_page("home");
    look(&ui, t + 62);
    assert!(light(&ui).is_some());
    // Moved an hour later, then deleted.
    let mut list = ui.desk.borrow().alarms.clone();
    list[0].hour = 8;
    ui.apply(UiCommand::Alarms(list));
    look(&ui, t + 63);
    assert_eq!(light(&ui), None);
    look(&ui, t + 63 + 60 * MINUTE);
    assert!(light(&ui).is_some());
    ui.apply(UiCommand::Alarms(Vec::new()));
    look(&ui, t + 64 + 60 * MINUTE);
    assert_eq!(light(&ui), None);
    // Back to the light of the day before it.
    assert_eq!(ui.backlight_level(), Some(ui.opts.screen.levels.idle));
    let _ = std::fs::remove_dir_all(dir);
}

/// A suspended device woken for the sunrise stays dark until it begins; woken otherwise, bright.
#[test]
fn a_device_woken_for_the_sunrise_stays_dim() {
    let (seven, ui, dir) = before_dawn("sunrise-resume", &[(7, 0, 0)]);
    let full = ui.opts.screen.levels.active;
    ui.motion.borrow_mut().awake = super::super::Awake::new(60.0);
    let resumed = |t: i64| {
        ui.apply(UiCommand::Suspending);
        ui.time_for_tests.set(Some(t as f64));
        ui.apply(UiCommand::Resumed);
        ui.tick_clock();
        ui.backlight_level().unwrap()
    };
    assert_eq!(
        resumed(seven - 30 * MINUTE - 10),
        ui.opts.screen.levels.idle
    );
    look(&ui, seven - 29 * MINUTE);
    assert!(light(&ui).is_some());
    assert_eq!(resumed(seven - 60 * MINUTE), full);
    let _ = std::fs::remove_dir_all(dir);
}

/// Off, 15 or 30 minutes: off unless chosen, kept, told to the core.
#[test]
fn the_sunrise_is_chosen() {
    let (ui, dir, rx) = headless_ui_rx("sunrise-chosen");
    let text = || ui.screen.timers().get_sunrise_text().to_string();
    assert_eq!(text(), "Off");
    asked(&rx);
    ui.screen.timers().invoke_sunrise_step(1);
    assert_eq!(text(), "15 min");
    ui.screen.timers().invoke_sunrise_step(1);
    let m = Manner {
        sunrise: 30,
        ..Default::default()
    };
    assert_eq!(asked(&rx).last(), Some(&UiEvent::Alarms(m)));
    ui.flush_settings();
    assert_eq!(Settings::in_dir(&dir).alarms(), m);
    let _ = std::fs::remove_dir_all(dir);
}

/// The landscape is behind everything, or nothing of it is: a figure cut out on the plain ground,
/// or one on its dark plate before the landscape, is never seen. True: it is there.
fn landscape(ui: &Ui<crate::ui::sw::CompanionWindow>) -> bool {
    let dawn = ui.screen.app().get_dawn().size().width > 0;
    let frame = slint::ComponentHandle::global::<crate::ui::sw::StageState>(&ui.screen).get_frame();
    let corner = frame.to_rgba8().map(|f| f.as_slice()[0].a);
    if dawn {
        assert_eq!(corner, Some(0), "cut out");
    } else {
        assert_ne!(corner, Some(0), "whole");
    }
    dawn
}

/// Cut out on the screen, and the clips of the night all come from their thread.
fn all_read(ui: &Ui<crate::ui::sw::CompanionWindow>) -> bool {
    let clips = &ui.motion.borrow().clips;
    ui.sunrise.cut_out().is_some() && clips.contains_key("wake_from_sleep")
}

/// 06:45 of an alarm at seven, the animations on and read.
fn at_dawn(test: &str) -> Dawn {
    let alfred = character::load(&character::repo_characters().join("alfred")).unwrap();
    let new = || headless_ui_of(test, alfred, true, true, None, |_| {});
    let (seven, ui, dir) = dawn_of(new, &[(7, 0, 127)]);
    let t = seven - 15 * MINUTE;
    let until = Instant::now() + Duration::from_secs(120);
    while !(all_read(&ui) && landscape(&ui)) {
        assert!(Instant::now() < until, "nothing cut out");
        std::thread::sleep(Duration::from_millis(20));
        ui.poll();
        look(&ui, t);
        landscape(&ui);
    }
    (seven, ui, dir)
}

/// Behind the night's clock, painted again every five seconds; behind the alarm it has come up
/// for, with the character waking up; gone with what comes after it.
#[test]
fn the_landscape_stays_while_the_alarm_rings() {
    let (seven, ui, dir) = at_dawn("dawn-rings");
    let picture = |ui: &Ui<crate::ui::sw::CompanionWindow>| {
        ui.screen
            .app()
            .get_dawn()
            .to_rgb8()
            .unwrap()
            .as_slice()
            .as_ptr()
    };
    let t = seven - 5 * MINUTE;
    look(&ui, t);
    let first = picture(&ui);
    look(&ui, t + 3);
    assert_eq!(picture(&ui), first, "nothing new for three seconds");
    look(&ui, t + 5);
    assert_ne!(picture(&ui), first);
    for after in [
        Phase::Home,
        Phase::Listening,
        Phase::Speaking,
        Phase::Offline,
    ] {
        look(&ui, seven - 1);
        assert!(landscape(&ui), "before {after:?}");
        ui.apply(UiCommand::View(Phase::Ringing));
        look(&ui, seven);
        assert!(landscape(&ui));
        assert!(!ui.screen.app().get_night(), "the alarm's page");
        assert!(matches!(
            ui.motion.borrow().shown,
            Show::Frame {
                clip: "wake_from_sleep",
                ..
            }
        ));
        look(&ui, seven + 40);
        assert!(landscape(&ui), "while it rings");
        ui.apply(UiCommand::View(after));
        assert!(!landscape(&ui), "{after:?}");
        look(&ui, seven + 41);
        assert!(!landscape(&ui), "{after:?}");
        // An alarm not understood rings on, on the plain ground.
        ui.apply(UiCommand::View(Phase::Ringing));
        look(&ui, seven + 42);
        assert!(!landscape(&ui));
        ui.apply(UiCommand::View(Phase::Home));
        look(&ui, seven + 43);
        assert!(!landscape(&ui) && ui.sunrise.at().is_none());
        assert!(ui.sunrise.empty(), "let go");
        // The next morning again.
        ui.sunrise.forget();
        let until = Instant::now() + Duration::from_secs(120);
        while !all_read(&ui) {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(20));
            ui.poll();
            look(&ui, seven - 2);
            // The frame timer's.
            ui.step();
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A touch, a key, the screen put to sleep, a page: the landscape goes in the same picture.
#[test]
fn the_landscape_goes_with_the_sunrise() {
    let (seven, ui, dir) = at_dawn("dawn-over");
    let t = seven - 14 * MINUTE;
    ui.screen.set_page("timers");
    look(&ui, t);
    assert!(!landscape(&ui));
    ui.screen.set_page("home");
    look(&ui, t + 1);
    look(&ui, t + 2);
    // Also a timer that rings in the middle of it, and after it the light goes on or not, whole.
    ui.wake(WakeSource::Touch);
    assert!(!landscape(&ui));
    look(&ui, t + 6);
    assert!(!landscape(&ui) && ui.sunrise.at().is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// Of the window's size, also when the window gets it after the first look: never a few pixels
/// stretched over the panel.
#[test]
fn the_landscape_has_the_size_of_the_window() {
    let (seven, ui, dir) = before_dawn("dawn-size", &[(7, 0, 127)]);
    let window = slint::ComponentHandle::window(&ui.screen);
    let dawn = || ui.screen.app().get_dawn().size();
    window.set_size(slint::PhysicalSize::new(0, 0));
    look(&ui, seven - MINUTE);
    assert_eq!(dawn().width, 0, "nothing without a size");
    // The same moment of the sunrise: only the size is new.
    for (w, h) in [(1280, 800), (960, 480)] {
        window.set_size(slint::PhysicalSize::new(w, h));
        look(&ui, seven - MINUTE);
        assert_eq!((dawn().width, dawn().height), (w, h));
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A character without a cut-out, or still: on its plate, the landscape beside it.
#[test]
fn a_sunrise_without_a_cut_out() {
    let (seven, ui, dir) = before_dawn("dawn-plate", &[(7, 0, 127)]);
    look(&ui, seven - MINUTE);
    let b = ui.screen.app().get_dawn().to_rgb8().unwrap();
    let plate = ui.character.background;
    let (first, last) = (b.as_slice()[0], b.as_slice()[b.width() as usize - 1]);
    assert_eq!([first.r, first.g, first.b], [plate.0, plate.1, plate.2]);
    assert!(last.b > 100, "{last:?}");
    ui.apply(UiCommand::View(Phase::Ringing));
    look(&ui, seven);
    assert!(ui.screen.app().get_dawn().size().width > 0);
    ui.apply(UiCommand::View(Phase::Home));
    assert_eq!(ui.screen.app().get_dawn().size().width, 0);
    let _ = std::fs::remove_dir_all(dir);
}

/// What the core says of the alarms goes to Home Assistant: the news for two minutes at most, the
/// next alarm at every connection, as it is then.
#[test]
fn home_assistant_hears_of_the_alarms() {
    use crate::ha::events::{ALARM_EVENT, NEXT_ALARM_EVENT, next_alarm_data};
    let (ui, dir) = headless_ui("alarm-events");
    let (hub, fired) = std::sync::mpsc::channel();
    ui.set_hub(hub, Vec::new());
    let told = |event_type, data: &serde_json::Value, fresh| {
        ui.apply(UiCommand::AlarmEvent {
            event_type,
            data: data.clone(),
            fresh,
        })
    };
    let link = |up| ui.apply_hub(HubMsg::Link { up, last_seen: 0 });
    let sent = || -> Vec<(String, serde_json::Value, Option<Duration>)> {
        (fired.try_iter())
            .filter_map(|c| match c {
                HubCmd::Fire { event_type, data } => Some((event_type, data, None)),
                HubCmd::FireFresh {
                    event_type,
                    data,
                    until,
                } => Some((event_type, data, Some(until - Instant::now()))),
                _ => None,
            })
            .collect()
    };
    // No Home Assistant yet: the next alarm waits, the last one only.
    let next = |t: &str, at| next_alarm_data(Some((t, at)));
    told(NEXT_ALARM_EVENT, &next("07:00", 1), false);
    told(NEXT_ALARM_EVENT, &next("08:00", 2), false);
    assert!(sent().is_empty());
    let is_next = |d| vec![(NEXT_ALARM_EVENT.to_string(), d, None)];
    link(true);
    assert_eq!(sent(), is_next(next("08:00", 2)));
    told(NEXT_ALARM_EVENT, &next_alarm_data(None), false);
    assert_eq!(sent(), is_next(next_alarm_data(None)));
    link(false);
    link(true);
    assert_eq!(sent(), is_next(next_alarm_data(None)));
    // The alarm itself, connected or not.
    link(false);
    let data = serde_json::json!({"state": "ringing"});
    told(ALARM_EVENT, &data, true);
    told(ALARM_EVENT, &data, false);
    let s = sent();
    let left = s[0].2.expect("for now only").as_secs();
    assert!((118..=120).contains(&left), "{left}");
    assert_eq!((s.len(), &s[1].2), (2, &None));
    let _ = std::fs::remove_dir_all(dir);
}

/// Settings → Volume: every control of his voice and of the night's limit reaches the core and the
/// page, and stops at its ends.
#[test]
fn the_volume_page_is_heard() {
    let (ui, dir, rx) = headless_ui_rx("volume-page");
    let page = || ui.screen.settings();
    asked(&rx);
    for _ in 0..5 {
        page().invoke_volume_voice_step(1);
    }
    let up = asked(&rx);
    assert_eq!(up[..3], [1, 2, 3].map(UiEvent::VoiceOffset));
    assert!(
        !up.iter()
            .any(|e| matches!(e, UiEvent::VoiceOffset(n) if *n > 3))
    );
    assert_eq!(page().get_volume_more().voice, "+3");
    page().invoke_volume_voice_test();
    assert!(matches!(&asked(&rx)[..], [UiEvent::SayAnyway(s)] if s.contains("voice")));

    page().invoke_volume_cap_on(true);
    page().invoke_volume_cap_step(-1);
    page().invoke_volume_cap_step(-1);
    let caps: Vec<_> = (asked(&rx).into_iter())
        .filter_map(|e| match e {
            UiEvent::NightCap(p) => Some(p),
            _ => None,
        })
        .collect();
    assert_eq!(caps[..2], [30, 20]);
    let more = page().get_volume_more();
    assert_eq!(more.cap, 20);
    assert_eq!(more.summary, " · voice +3 · night max 20%");
    // When the limit holds, and that it does not with night mode off.
    let note = || page().get_volume_more().note.to_string();
    crate::settings_model::commit(&*ui, crate::settings_model::Change::Night(true, 22, 7));
    assert!(note().contains("from 22:00 to 07:00"), "{}", note());
    crate::settings_model::commit(&*ui, crate::settings_model::Change::Night(false, 22, 7));
    assert!(note().contains("while night mode is off"), "{}", note());
    crate::settings_model::commit(&*ui, crate::settings_model::Change::Night(true, 22, 7));
    // Lifted, and it says until when.
    ui.apply(UiCommand::NightCapLifted(true));
    assert!(page().get_volume_more().note.contains("until morning"));
    page().invoke_volume_cap_on(false);
    assert_eq!(page().get_volume_more().cap, 0);
    let _ = std::fs::remove_dir_all(dir);
}

/// What the screen of a small panel asked of the core, the sound of a touch aside.
fn said(s: &layout::Small) -> Vec<UiEvent> {
    let mut all = asked(&s.rx);
    all.retain(|e| *e != UiEvent::Tap);
    all
}

/// What rings stops wherever it is touched but on the character: a grid over the whole panel and
/// its edges, over the sunrise too. Its first action, and that alone, asks for later.
#[test]
fn what_rings_stops_at_any_touch_on_a_small_panel() {
    for state in [
        "ringing",
        "ringing-from-room",
        "ringing-alarm",
        "ringing-alarm-radio",
        "sunrise-ringing",
    ] {
        layout::apart(move || {
            let s = headless_small(state);
            assert!(s.is_small(), "{state}");
            let dawn = state.starts_with("sunrise");
            assert_eq!(s.ui.screen.app().get_dawn_shown(), dawn, "{state}");
            said(&s);
            let mut wrong = Vec::new();
            let xs = (255..960).step_by(45).chain([959]);
            for (x, y) in xs.flat_map(|x| (0..480).step_by(32).chain([479]).map(move |y| (x, y))) {
                let at = (x as f32, y as f32);
                s.press(at);
                s.lift(at);
                let later = (808..936).contains(&x) && y < 160;
                let want = if later {
                    UiEvent::Snooze
                } else {
                    UiEvent::Stop
                };
                let got = said(&s);
                if got != [want] {
                    wrong.push((x, y, got));
                }
            }
            assert!(wrong.is_empty(), "{state}: {wrong:?}");
        });
    }
}

/// It can be stopped from its first frame, whatever was there before: a page of the small layout, one
/// scaled, a dialog, the control center; the board once it has slid away; with a finger already down too.
#[test]
fn what_rings_over_a_page_can_be_stopped() {
    use slint::ComponentHandle as _;
    let befores = [
        "timers",
        "home",
        "settings",
        "dialog",
        "control center",
        "board",
        "finger",
        "question",
        "question with its PIN",
        "intercom",
        "done",
    ];
    let mut wrong = Vec::new();
    for before in befores {
        wrong.extend(layout::apart(move || {
            let mut s = headless_small("timers");
            match before {
                "dialog" => s.ui.screen.set_dialog("new-alarm"),
                "control center" => s.ui.screen.control().set_control_open(true),
                "timers" | "finger" => {}
                "question" => s.ui.screen.global::<sw::AskState>().set_ask_shown(true),
                "question with its PIN" => {
                    let ask = s.ui.screen.global::<sw::AskState>();
                    ask.set_ask_needs_pin(true);
                    ask.set_ask_shown(true);
                }
                "intercom" => (s.ui.screen.global::<sw::IntercomState>()).set_intercom_shown(true),
                "done" => {
                    let ask = s.ui.screen.global::<sw::AskState>();
                    ask.set_done_popup(true);
                    ask.set_done_shown(true);
                }
                page => s.ui.screen.set_page(page),
            }
            s.settle();
            if before == "finger" {
                s.press((600.0, 240.0));
            }
            let alarm = ("07:00".to_string(), "alarm".to_string());
            // (Not by a command: a demo takes none.)
            s.ui.desk.borrow_mut().ringing = vec![alarm];
            s.ui.show(Phase::Ringing);
            s.round();
            if before == "finger" {
                s.lift((600.0, 240.0));
                s.round();
            }
            if before == "board" {
                // It slides away first (400 ms), and a finger on it is still its own.
                s.settle();
            }
            let mut wrong = Vec::new();
            let places = [
                (872.0, 240.0),
                (600.0, 300.0),
                (400.0, 100.0),
                (872.0, 400.0),
            ];
            for (n, (x, y)) in places.into_iter().cycle().take(12).enumerate() {
                said(&s);
                s.tap(x, y);
                let got = said(&s);
                if got != [UiEvent::Stop] {
                    let app = s.ui.screen.app();
                    let now = (
                        app.get_state().to_string(),
                        s.ui.screen.get_page(),
                        s.is_small(),
                    );
                    wrong.push(format!("{before}, tap {n} at {x}, {y}: {got:?}, {now:?}"));
                }
            }
            s.settle();
            if !s.is_small() {
                wrong.push(format!("{before}: not the small layout"));
            }
            wrong
        }));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The page of the timers on a small panel: every target of its rows and its actions.
#[test]
fn the_timers_on_a_small_panel() {
    let mut s = headless_small("timers");
    assert!(s.is_small());
    let dialog = |s: &layout::Small| s.ui.screen.get_dialog().to_string();
    let undo = |s: &layout::Small| s.ui.screen.timers().get_undo_text().to_string();
    said(&s);
    s.tap(872.0, 240.0);
    assert_eq!(said(&s), [UiEvent::Talk]);
    for (y, name) in [(80.0, "new-timer"), (400.0, "new-alarm")] {
        s.tap(872.0, y);
        assert_eq!(dialog(&s), name);
        assert!(s.is_small(), "{name}");
        // "Cancel".
        s.tap(452.0, 416.0);
        assert_eq!(dialog(&s), "");
    }
    assert_eq!(said(&s), []);
    // The first timer's pause, then its cross and "Undo".
    s.tap(684.0, 176.0);
    assert!(matches!(said(&s)[..], [UiEvent::TimerPause(_)]));
    assert_eq!(undo(&s), "");
    s.tap(756.0, 176.0);
    assert_ne!(undo(&s), "");
    // The pill is at the right end of the chip, centred on the contents.
    let mut x = 592.0;
    while !undo(&s).is_empty() && x < 800.0 {
        s.tap(x, 432.0);
        x += 20.0;
    }
    assert_eq!(undo(&s), "", "nothing took it back");
    // The first alarm's switch and its cross.
    s.tap(680.0, 436.0);
    assert!(matches!(said(&s)[..], [UiEvent::AlarmToggle(..)]));
    s.tap(760.0, 436.0);
    assert_ne!(undo(&s), "");
    // Back.
    s.tap(270.0, 40.0);
    assert_eq!(s.ui.screen.get_page(), "altro");
}

/// A new timer on a small panel: the usual times, one minute at a time, start.
#[test]
fn a_new_timer_on_a_small_panel() {
    let mut s = headless_small("timers");
    let (start, minus, plus) = ((740.0, 416.0), (444.0, 116.0), (748.0, 116.0));
    let open = |s: &mut layout::Small| {
        s.tap(872.0, 80.0);
        assert_eq!(s.ui.screen.get_dialog(), "new-timer");
        said(s);
    };
    let started = |s: &mut layout::Small| {
        s.tap(start.0, start.1);
        assert_eq!(s.ui.screen.get_dialog(), "");
        match said(s)[..] {
            [UiEvent::TimerStart(seconds, None)] => seconds / 60,
            ref other => panic!("{other:?}"),
        }
    };
    for (i, minutes) in [1, 3, 5, 10, 15, 30].into_iter().enumerate() {
        open(&mut s);
        s.tap(
            408.0 + (i % 3) as f32 * 188.0,
            204.0 + (i / 3) as f32 * 76.0,
        );
        assert_eq!(started(&mut s), minutes);
    }
    open(&mut s);
    s.tap(plus.0, plus.1);
    s.tap(plus.0, plus.1);
    s.tap(minus.0, minus.1);
    // A touch outside is nobody's, and what is chosen stays when the layout changes under it.
    s.tap(100.0, 240.0);
    s.tap(945.0, 240.0);
    s.ui.screen.control().set_control_open(true);
    s.settle();
    assert!(!s.is_small());
    s.ui.screen.control().set_control_open(false);
    s.settle();
    assert!(s.is_small());
    assert_eq!(started(&mut s), 6);
    // The next one starts from five again.
    open(&mut s);
    assert_eq!(started(&mut s), 5);
}

/// A new alarm on a small panel: hour, minutes, each day, what it wakes with; with no station the
/// rows stand elsewhere.
#[test]
fn a_new_alarm_on_a_small_panel() {
    for (state, steppers, days) in [
        ("new-alarm", 140.0, 260.0),
        ("new-alarm-radio", 116.0, 196.0),
    ] {
        layout::apart(move || {
            let mut s = headless_small(state);
            if state == "new-alarm" {
                let none: [(String, String); 0] = [];
                s.ui.screen.set_alarm_sounds(&none);
                s.settle();
            }
            assert!(s.is_small(), "{state}");
            said(&s);
            for x in [540.0, 540.0, 380.0, 812.0, 812.0, 652.0] {
                s.tap(x, steppers);
            }
            for day in 0..7 {
                s.tap(356.0 + day as f32 * 80.0, days);
            }
            if state == "new-alarm-radio" {
                s.tap(500.0, 308.0);
            }
            s.tap(740.0, 416.0);
            assert_eq!(s.ui.screen.get_dialog(), "");
            match &said(&s)[..] {
                [UiEvent::AlarmSave(8, 5, 0b110_0000, sound)] => {
                    let station = matches!(sound, AlarmSound::Station(_));
                    assert_eq!(station, state == "new-alarm-radio");
                }
                other => panic!("{state}: {other:?}"),
            }
        });
    }
}
