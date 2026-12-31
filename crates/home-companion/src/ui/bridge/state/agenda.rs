// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `AgendaState` (ui/state/agenda.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_agenda(&self, rows: &[agenda::Row], note: &str, empty: &str, more: &str) {
            let state = self.global::<$m::AgendaState>();
            let rows: Vec<$m::AgendaRow> = rows
                .iter()
                .map(|r| $m::AgendaRow {
                    day: r.day.as_str().into(),
                    when: r.when.as_str().into(),
                    title: r.title.as_str().into(),
                    calendar: r.calendar.as_str().into(),
                })
                .collect();
            state.set_rows(model!(rows));
            state.set_note(note.into());
            state.set_empty(empty.into());
            state.set_more(more.into());
        }
        fn set_agenda_notice(&self, text: &str) {
            self.global::<$m::AgendaState>().set_notice(text.into())
        }
        fn on_agenda_notice_step(&self, f: impl Fn(i32) + 'static) {
            self.global::<$m::AgendaState>().on_notice_step(f)
        }
        fn set_agenda_tile(&self, calendars: bool, text: &str) {
            let state = self.global::<$m::AgendaState>();
            state.set_calendars(calendars);
            state.set_tile(text.into());
        }
        fn set_agenda_at_end(&self, on: bool) {
            self.global::<$m::AgendaState>().set_at_end(on)
        }
    };
}
pub(in crate::ui::bridge) use methods;
