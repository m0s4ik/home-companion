// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `TimersState` (ui/state/timers.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_day_letters(&self, letters: &[String]) {
            let v: Vec<slint::SharedString> = letters.iter().map(|s| s.into()).collect();
            self.global::<$m::TimersState>().set_day_letters(model!(v))
        }
        fn set_ringing(&self, name: &str, since: &str, alarm: bool) {
            let state = self.global::<$m::TimersState>();
            state.set_ringing_name(name.into());
            state.set_ringing_since(since.into());
            state.set_ringing_alarm(alarm);
        }
        fn set_timer_rows(&self, rows: &[TimerLineView]) {
            let v: Vec<$m::TimerRow> = rows
                .iter()
                .map(|r| $m::TimerRow {
                    id: r.id.as_str().into(),
                    name: r.name.as_str().into(),
                    detail: r.detail.as_str().into(),
                    left: r.left.as_str().into(),
                    remaining: r.remaining,
                    paused: r.paused,
                })
                .collect();
            self.global::<$m::TimersState>().set_timer_rows(model!(v))
        }
        fn set_alarm_rows(&self, rows: &[AlarmLineView]) {
            let v: Vec<$m::AlarmRow> = rows
                .iter()
                .map(|r| $m::AlarmRow {
                    id: r.id as i32,
                    time: r.time.as_str().into(),
                    days: r.days.as_str().into(),
                    on: r.on,
                })
                .collect();
            self.global::<$m::TimersState>().set_alarm_rows(model!(v))
        }
        fn set_undo(&self, text: &str) {
            self.global::<$m::TimersState>().set_undo_text(text.into())
        }
        fn on_timer_start(&self, f: impl Fn(u32) + 'static) {
            self.global::<$m::TimersState>()
                .on_timer_start(move |m| f(m.max(1) as u32))
        }
        fn on_timer_pause(&self, f: impl Fn(String) + 'static) {
            self.global::<$m::TimersState>()
                .on_timer_pause(move |id| f(id.into()))
        }
        fn on_timer_cancel(&self, f: impl Fn(String) + 'static) {
            self.global::<$m::TimersState>()
                .on_timer_cancel(move |id| f(id.into()))
        }
        fn on_undo_clicked(&self, f: impl Fn() + 'static) {
            self.global::<$m::TimersState>().on_undo_clicked(f)
        }
        fn on_alarm_save(&self, f: impl Fn(u8, u8, u8) + 'static) {
            self.global::<$m::TimersState>()
                .on_alarm_save(move |h, m, d| {
                    f(
                        h.clamp(0, 23) as u8,
                        m.clamp(0, 59) as u8,
                        d.clamp(0, 127) as u8,
                    )
                })
        }
        fn on_alarm_toggled(&self, f: impl Fn(u32, bool) + 'static) {
            self.global::<$m::TimersState>()
                .on_alarm_toggled(move |id, on| f(id.max(0) as u32, on))
        }
        fn on_alarm_delete(&self, f: impl Fn(u32) + 'static) {
            self.global::<$m::TimersState>()
                .on_alarm_delete(move |id| f(id.max(0) as u32))
        }
        fn on_snooze(&self, f: impl Fn() + 'static) {
            self.global::<$m::TimersState>().on_snooze(f)
        }
    };
}
pub(in crate::ui::bridge) use methods;
