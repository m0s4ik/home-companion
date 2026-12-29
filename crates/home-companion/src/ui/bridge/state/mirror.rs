// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `MirrorState` (ui/state/mirror.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_mirror(&self, active: bool, source: &str, width: u32, height: u32) {
            let state = self.global::<$m::MirrorState>();
            state.set_mirror_active(active);
            state.set_mirror_source(source.into());
            if width > 0 && height > 0 {
                state.set_mirror_frame_width(width as f32);
                state.set_mirror_frame_height(height as f32);
            }
        }
        fn set_mirror_frame(&self, frame: Image) {
            self.global::<$m::MirrorState>().set_mirror_frame(frame)
        }
        fn set_mirror_freeze(&self, t: f32) {
            self.global::<$m::MirrorState>().set_mirror_freeze(t)
        }
        fn set_mirror_chrome(&self, shown: bool) {
            self.global::<$m::MirrorState>().set_mirror_chrome(shown)
        }
        fn on_mirror_poked(&self, f: impl Fn() + 'static) {
            self.global::<$m::MirrorState>().on_mirror_poked(f)
        }
        fn on_mirror_stop(&self, f: impl Fn() + 'static) {
            self.global::<$m::MirrorState>().on_mirror_stop(f)
        }
    };
}
pub(in crate::ui::bridge) use methods;
