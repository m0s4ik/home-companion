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
