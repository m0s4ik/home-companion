// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What the alarms are on the screen.

use super::*;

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
