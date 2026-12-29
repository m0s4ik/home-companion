// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `ControlState` (ui/state/control.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_control(
            &self,
            open: bool,
            tiles: &[control::ControlTileView],
            brightness: u8,
            auto: bool,
            auto_label: &str,
        ) {
            let state = self.global::<$m::ControlState>();
            use $m::ControlRow;
            let rows: Vec<ControlRow> = tiles
                .iter()
                .map(|t| ControlRow {
                    key: t.key.into(),
                    label: t.label.as_str().into(),
                    status: t.status.as_str().into(),
                    on: t.on,
                    enabled: t.enabled,
                    tappable: t.tappable,
                })
                .collect();
            state.set_control_tiles(model!(rows));
            state.set_brightness(brightness as i32);
            state.set_brightness_auto(auto);
            state.set_brightness_label(auto_label.into());
            state.set_control_open(open);
        }
        fn set_control_open(&self, open: bool) {
            self.global::<$m::ControlState>().set_control_open(open)
        }
        fn get_control_open(&self) -> bool {
            self.global::<$m::ControlState>().get_control_open()
        }
        fn on_control_tile(&self, f: impl Fn(String) + 'static) {
            self.global::<$m::ControlState>()
                .on_control_tile(move |k| f(k.into()))
        }
        fn on_control_opened(&self, f: impl Fn() + 'static) {
            self.global::<$m::ControlState>().on_control_opened(f)
        }
        fn on_control_volume(&self, f: impl Fn(i32) + 'static) {
            self.global::<$m::ControlState>().on_control_volume(f)
        }
        fn on_control_brightness(&self, f: impl Fn(i32) + 'static) {
            self.global::<$m::ControlState>().on_control_brightness(f)
        }
        fn on_control_brightness_auto(&self, f: impl Fn() + 'static) {
            self.global::<$m::ControlState>()
                .on_control_brightness_auto(f)
        }
        fn set_volume(&self, percent: u8, shown: bool) {
            let state = self.global::<$m::ControlState>();
            state.set_volume(percent as i32);
            state.set_volume_shown(shown);
        }
        fn on_volume_key(&self, f: impl Fn(i32) + 'static) {
            self.global::<$m::ControlState>().on_volume_key(f)
        }
        fn set_dnd(&self, on: bool, line: &str) {
            let state = self.global::<$m::ControlState>();
            state.set_dnd_line(line.into());
            state.set_dnd(on);
        }
        fn set_mic_off(&self, on: bool, line: &str) {
            let state = self.global::<$m::ControlState>();
            state.set_mic_off_line(line.into());
            state.set_mic_off(on);
        }
        fn set_mic_hud(&self, shown: bool, on: bool, text: &str) {
            let state = self.global::<$m::ControlState>();
            state.set_mic_hud_text(text.into());
            state.set_mic_hud_on(on);
            state.set_mic_hud_shown(shown);
        }
    };
}
pub(in crate::ui::bridge) use methods;
