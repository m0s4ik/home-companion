// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `TimersState` (ui/state/timers.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_day_letters(&self, letters: &[String]) {
            let v: Vec<slint::SharedString> = letters.iter().map(|s| s.into()).collect();
            self.global::<$m::TimersState>().set_day_letters(model!(v))
        }
        fn set_ringing(&self, name: &str, since: &str, alarm: bool, snooze: &str) {
            let state = self.global::<$m::TimersState>();
            state.set_ringing_name(name.into());
            state.set_ringing_since(since.into());
            state.set_ringing_alarm(alarm);
            state.set_snooze_label(snooze.into());
        }
        fn set_ringing_radio(&self, text: &str, plays: bool) {
            let state = self.global::<$m::TimersState>();
            state.set_ringing_radio(text.into());
            state.set_ringing_radio_plays(plays);
        }
        fn set_alarm_sounds(&self, stations: &[(String, String)]) {
            let state = self.global::<$m::TimersState>();
            let v: Vec<$m::AlarmSoundRow> = (stations.iter())
                .map(|(key, name)| $m::AlarmSoundRow {
                    key: key.into(),
                    name: name.into(),
                })
                .collect();
            // At every change of the radio: the chips stay as they are under a finger.
            if slint::Model::iter(&state.get_alarm_sounds()).eq(v.iter().cloned()) {
                return;
            }
            state.set_alarm_sounds(model!(v));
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
                    snoozed: r.snoozed.as_str().into(),
                    skipped: r.skipped.as_str().into(),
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
        fn on_alarm_save(&self, f: impl Fn(u8, u8, u8, &str) + 'static) {
            self.global::<$m::TimersState>()
                .on_alarm_save(move |h, m, d, sound| {
                    f(
                        h.clamp(0, 23) as u8,
                        m.clamp(0, 59) as u8,
                        d.clamp(0, 127) as u8,
                        &sound,
                    )
                })
        }
        fn on_alarm_toggled(&self, f: impl Fn(u32, bool) + 'static) {
            self.global::<$m::TimersState>()
                .on_alarm_toggled(move |id, on| f(id.max(0) as u32, on))
        }
        fn on_alarm_unskip(&self, f: impl Fn(u32) + 'static) {
            self.global::<$m::TimersState>()
                .on_alarm_unskip(move |id| f(id.max(0) as u32))
        }
        fn on_alarm_delete(&self, f: impl Fn(u32) + 'static) {
            self.global::<$m::TimersState>()
                .on_alarm_delete(move |id| f(id.max(0) as u32))
        }
        fn set_timers_at_end(&self, end: bool) {
            self.global::<$m::TimersState>().set_timers_at_end(end)
        }
        fn on_snoozed(&self, f: impl Fn() + 'static) {
            self.global::<$m::TimersState>().on_snoozed(f)
        }
        fn set_alarm_manner(&self, m: crate::alarms::Manner, snooze: &str, sunrise: &str) {
            let state = self.global::<$m::TimersState>();
            state.set_snooze(m.snooze as i32);
            state.set_snooze_text(snooze.into());
            state.set_rising(m.rising);
            state.set_morning(m.morning);
            state.set_sunrise(m.sunrise as i32);
            state.set_sunrise_text(sunrise.into());
        }
        fn get_alarm_manner(&self) -> crate::alarms::Manner {
            let state = self.global::<$m::TimersState>();
            crate::alarms::Manner {
                snooze: state.get_snooze().max(0) as u32,
                rising: state.get_rising(),
                morning: state.get_morning(),
                sunrise: state.get_sunrise().max(0) as u32,
            }
        }
        fn on_morning_toggled(&self, f: impl Fn(bool) + 'static) {
            self.global::<$m::TimersState>().on_morning_toggled(f)
        }
        fn on_sunrise_step(&self, f: impl Fn(i32) + 'static) {
            self.global::<$m::TimersState>().on_sunrise_step(f)
        }
        fn on_rising_toggled(&self, f: impl Fn(bool) + 'static) {
            self.global::<$m::TimersState>().on_rising_toggled(f)
        }
        fn on_snooze_step(&self, f: impl Fn(i32) + 'static) {
            self.global::<$m::TimersState>().on_snooze_step(f)
        }
    };
}
pub(in crate::ui::bridge) use methods;
