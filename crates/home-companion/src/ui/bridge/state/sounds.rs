// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `SoundsState` (ui/state/sounds.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_sounds(&self, p: &sounds_view::SoundsPage) {
            let state = self.global::<$m::SoundsState>();
            let tiles: Vec<$m::SoundTile> = p
                .tiles
                .iter()
                .map(|t| $m::SoundTile {
                    key: t.key.as_str().into(),
                    name: t.name.as_str().into(),
                    on: t.on,
                    level: t.level as i32,
                })
                .collect();
            // Row by row while the sounds are the same (a level bar being dragged keeps
            // its finger: a new model would make its tile again).
            let current = state.get_sounds_tiles();
            if !update_rows(&current, &tiles, |a, b| a.key == b.key) {
                state.set_sounds_tiles(model!(tiles));
            }
            state.set_sounds_on_count(p.on as i32);
            state.set_sounds_bar(p.bar.as_str().into());
            state.set_sounds_timer(p.timer as i32);
        }
        fn set_sounds_notice(&self, line: &str) {
            self.global::<$m::SoundsState>()
                .set_sounds_notice(line.into());
        }
        fn on_sounds_action(&self, f: impl Fn(String, String) + 'static) {
            self.global::<$m::SoundsState>()
                .on_sounds_action(move |a, k| f(a.into(), k.into()))
        }
        fn on_sounds_level(&self, f: impl Fn(String, i32) + 'static) {
            self.global::<$m::SoundsState>()
                .on_sounds_level(move |k, v| f(k.into(), v))
        }
    };
}
pub(in crate::ui::bridge) use methods;
