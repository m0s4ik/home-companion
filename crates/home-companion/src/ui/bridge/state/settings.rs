// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `SettingsState` (ui/state/settings.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_languages(&self, rows: &[(String, String, bool)]) {
            let v: Vec<$m::LanguageRow> = rows
                .iter()
                .map(|(c, n, s)| $m::LanguageRow {
                    code: c.into(),
                    name: n.into(),
                    selected: *s,
                })
                .collect();
            self.global::<$m::SettingsState>().set_languages(model!(v))
        }
        fn set_tile_widgets(&self, line: &str) {
            self.global::<$m::SettingsState>()
                .set_tile_widgets(line.into());
        }
        fn set_suspend_shown(&self, shown: bool) {
            self.global::<$m::SettingsState>().set_suspend_shown(shown);
        }
        fn set_tiles(&self, chat: &str, timers: &str, settings: &str) {
            let state = self.global::<$m::SettingsState>();
            state.set_tile_chat(chat.into());
            state.set_tile_timers(timers.into());
            state.set_tile_settings(settings.into());
        }
        fn set_settings_values(&self, v: &SettingsView) {
            self.global::<$m::SettingsState>()
                .set_language_name(v.language_name.as_str().into());
            self.global::<$m::SettingsState>()
                .set_voice_summary(v.voice_summary.as_str().into());
            self.global::<$m::SettingsState>()
                .set_brains(v.brains.as_str().into());
            self.global::<$m::HaState>()
                .set_ha_status(v.ha_status.as_str().into());
            self.global::<$m::SettingsState>()
                .set_version(v.version.as_str().into());
            self.global::<$m::AppState>()
                .set_screen_status(v.screen_status.as_str().into());
            self.global::<$m::ChatState>().set_save_chat(v.save_chat);
            self.global::<$m::SettingsState>().set_night_on(v.night_on);
            self.global::<$m::SettingsState>()
                .set_night_start(v.night_start as i32);
            self.global::<$m::SettingsState>()
                .set_night_end(v.night_end as i32);
        }
        fn on_language_chosen(&self, f: impl Fn(&Self, String) + 'static) {
            let weak = self.as_weak();
            self.global::<$m::SettingsState>()
                .on_language_chosen(move |s| {
                    if let Some(app) = weak.upgrade() {
                        f(&app, s.into());
                    }
                })
        }
        fn on_suspend_confirmed(&self, f: impl Fn() + 'static) {
            self.global::<$m::SettingsState>().on_suspend_confirmed(f)
        }
        fn on_night_changed(&self, f: impl Fn(bool, u32, u32) + 'static) {
            self.global::<$m::SettingsState>()
                .on_night_changed(move |on, a, b| {
                    f(on, a.rem_euclid(24) as u32, b.rem_euclid(24) as u32)
                })
        }
        fn set_volume_more(&self, v: &VolumeMoreView) {
            self.global::<$m::SettingsState>()
                .set_volume_more($m::VolumeMore {
                    voice_label: v.voice_label.as_str().into(),
                    voice: v.voice.as_str().into(),
                    test_label: v.test_label.as_str().into(),
                    test: v.test.as_str().into(),
                    cap_label: v.cap_label.as_str().into(),
                    cap_to: v.cap_to.as_str().into(),
                    cap: v.cap as i32,
                    note: v.note.as_str().into(),
                    summary: v.summary.as_str().into(),
                })
        }
        fn on_volume_voice_step(&self, f: impl Fn(i32) + 'static) {
            self.global::<$m::SettingsState>().on_volume_voice_step(f)
        }
        fn on_volume_voice_test(&self, f: impl Fn() + 'static) {
            self.global::<$m::SettingsState>().on_volume_voice_test(f)
        }
        fn on_volume_cap_on(&self, f: impl Fn(bool) + 'static) {
            self.global::<$m::SettingsState>().on_volume_cap_on(f)
        }
        fn on_volume_cap_step(&self, f: impl Fn(i32) + 'static) {
            self.global::<$m::SettingsState>().on_volume_cap_step(f)
        }
        fn get_wake_step(&self) -> i32 {
            self.global::<$m::SettingsState>().get_wake_step()
        }
        fn set_wake_step(&self, step: i32) {
            self.global::<$m::SettingsState>().set_wake_step(step);
        }
        fn on_wake_step_changed(&self, f: impl Fn(i32) + 'static) {
            self.global::<$m::SettingsState>().on_wake_step_changed(f)
        }
        fn get_listen_step(&self) -> i32 {
            self.global::<$m::SettingsState>().get_listen_step()
        }
        fn set_listen_step(&self, step: i32) {
            self.global::<$m::SettingsState>().set_listen_step(step);
        }
        fn on_listen_step_changed(&self, f: impl Fn(i32) + 'static) {
            self.global::<$m::SettingsState>().on_listen_step_changed(f)
        }
        fn set_memory_on(&self, on: bool) {
            self.global::<$m::SettingsState>().set_memory_on(on);
        }
        fn on_memory_toggled(&self, f: impl Fn(bool) + 'static) {
            self.global::<$m::SettingsState>().on_memory_toggled(f)
        }
        fn set_conversation_mode(&self, on: bool) {
            self.global::<$m::SettingsState>().set_conversation_mode(on);
        }
        fn get_conversation_mode(&self) -> bool {
            self.global::<$m::SettingsState>().get_conversation_mode()
        }
        fn on_conversation_mode_changed(&self, f: impl Fn(bool) + 'static) {
            self.global::<$m::SettingsState>()
                .on_conversation_mode_changed(f)
        }
        fn set_conversation_max(&self, times: u32) {
            self.global::<$m::SettingsState>()
                .set_conversation_max(times as i32);
        }
        fn get_conversation_max(&self) -> u32 {
            self.global::<$m::SettingsState>()
                .get_conversation_max()
                .max(0) as u32
        }
        fn on_conversation_max_changed(&self, f: impl Fn(i32) + 'static) {
            self.global::<$m::SettingsState>()
                .on_conversation_max_changed(f)
        }
        fn set_what(&self, rows: &[(String, String, String)]) {
            let v: Vec<$m::WhatRow> = rows
                .iter()
                .map(|(i, t, e)| $m::WhatRow {
                    icon: i.into(),
                    title: t.into(),
                    examples: e.into(),
                })
                .collect();
            self.global::<$m::SettingsState>().set_what_rows(model!(v))
        }
    };
}
pub(in crate::ui::bridge) use methods;
