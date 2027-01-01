// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `BrainState` (ui/state/brain.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_notes(&self, rows: &[(i64, String, String)], words: [&str; 3]) {
            let state = self.global::<$m::BrainState>();
            let v: Vec<$m::JobRow> = rows
                .iter()
                .map(|(id, t, w)| $m::JobRow {
                    id: *id as i32,
                    text: t.as_str().into(),
                    when: w.as_str().into(),
                })
                .collect();
            state.set_note_rows(model!(v));
            state.set_notes_title(words[0].into());
            state.set_notes_hint(words[1].into());
            state.set_notes_empty(words[2].into());
        }
        fn set_to_check(&self, openings: &[(String, String)], batteries: &[(String, String)]) {
            let state = self.global::<$m::BrainState>();
            let rows = |v: &[(String, String)]| -> Vec<$m::WidgetRow> {
                v.iter()
                    .map(|(name, right)| $m::WidgetRow {
                        text: name.as_str().into(),
                        right: right.as_str().into(),
                        ..Default::default()
                    })
                    .collect()
            };
            state.set_check_openings(model!(rows(openings)));
            state.set_check_batteries(model!(rows(batteries)));
        }
        fn on_note_delete(&self, f: impl Fn(i64) + 'static) {
            self.global::<$m::BrainState>()
                .on_note_delete(move |id| f(id as i64))
        }
        fn set_later(&self, v: &later::LaterView) {
            let state = self.global::<$m::BrainState>();
            let rows: Vec<$m::LaterRow> = v
                .rows
                .iter()
                .map(|r| $m::LaterRow {
                    id: r.id.as_str().into(),
                    name: r.name.as_str().into(),
                    detail: r.detail.as_str().into(),
                    note: r.note.as_str().into(),
                    bad: r.bad,
                    button: r.button.into(),
                })
                .collect();
            state.set_later_rows(model!(rows));
            state.set_later_note(v.note.as_str().into());
            state.set_later_reading(v.reading);
            state.set_later_retry(v.retry);
            state.set_later_none(v.none);
        }
        fn on_later_touched(&self, f: impl Fn(String) + 'static) {
            self.global::<$m::BrainState>()
                .on_later_touched(move |id| f(id.into()))
        }
        fn on_later_again(&self, f: impl Fn() + 'static) {
            self.global::<$m::BrainState>().on_later_again(f)
        }
        fn set_scheduled_at_end(&self, on: bool) {
            self.global::<$m::BrainState>().set_scheduled_at_end(on)
        }
        fn set_memories(&self, m: &MemoriesView) {
            self.global::<$m::BrainState>().set_brain_present(m.present);
            self.global::<$m::SettingsState>()
                .set_tile_memories(m.tile.as_str().into());
            self.global::<$m::SettingsState>()
                .set_tile_reminders(m.reminders_tile.as_str().into());
            self.global::<$m::BrainState>()
                .set_memories_status(m.status.as_str().into());
            self.global::<$m::BrainState>()
                .set_memories_sent(m.sent.as_str().into());
            self.global::<$m::BrainState>()
                .set_memories_more(m.more.as_str().into());
            self.global::<$m::BrainState>()
                .set_memories_off(m.off.as_str().into());
            let rows = |v: &[MemoryLine]| -> Vec<$m::MemoryRow> {
                v.iter()
                    .map(|f| $m::MemoryRow {
                        id: f.id as i32,
                        text: f.text.as_str().into(),
                        date: f.date.as_str().into(),
                        dim: f.dim,
                    })
                    .collect()
            };
            self.global::<$m::BrainState>()
                .set_memory_rows(model!(rows(&m.facts)));
            self.global::<$m::BrainState>()
                .set_confirm_rows(model!(rows(&m.confirm)));
            let j: Vec<$m::JobRow> = m
                .jobs
                .iter()
                .map(|(id, w, t)| $m::JobRow {
                    id: *id as i32,
                    when: w.into(),
                    text: t.into(),
                })
                .collect();
            self.global::<$m::BrainState>().set_job_rows(model!(j));
            let e: Vec<$m::JobRow> = m
                .events
                .iter()
                .enumerate()
                .map(|(i, (w, t))| $m::JobRow {
                    id: -(i as i32) - 1,
                    when: w.into(),
                    text: t.into(),
                })
                .collect();
            self.global::<$m::BrainState>().set_event_rows(model!(e));
        }
        fn on_memory_delete(&self, f: impl Fn(i64) + 'static) {
            self.global::<$m::BrainState>()
                .on_memory_delete(move |id| f(id as i64))
        }
        fn on_memory_confirm(&self, f: impl Fn(i64) + 'static) {
            self.global::<$m::BrainState>()
                .on_memory_confirm(move |id| f(id as i64))
        }
        fn on_memories_forget(&self, f: impl Fn() + 'static) {
            self.global::<$m::BrainState>().on_memories_forget(f)
        }
        fn on_job_cancel(&self, f: impl Fn(i64) + 'static) {
            self.global::<$m::BrainState>()
                .on_job_cancel(move |id| f(id as i64))
        }
    };
}
pub(in crate::ui::bridge) use methods;
