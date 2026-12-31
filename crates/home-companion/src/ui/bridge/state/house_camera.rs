// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `HouseCameraState` (ui/state/house-camera.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_house_camera(&self, picture: Option<Image>, note: &str) {
            let state = self.global::<$m::HouseCameraState>();
            state.set_shown(picture.is_some());
            state.set_picture(picture.unwrap_or_default());
            state.set_note(note.into());
        }
        fn set_house_camera_page(&self, title: &str, has_card: bool) {
            let state = self.global::<$m::HouseCameraState>();
            state.set_title(title.into());
            state.set_has_card(has_card);
        }
        fn house_camera_frame(&self, page: bool) -> (f32, f32) {
            let state = self.global::<$m::HouseCameraState>();
            if page {
                (state.get_page_width(), state.get_page_height())
            } else {
                (state.get_card_width(), state.get_card_height())
            }
        }
        fn on_house_camera_open(&self, f: impl Fn(usize) + 'static) {
            self.global::<$m::HouseCameraState>()
                .on_open(move |i| f(i.max(0) as usize))
        }
        fn on_house_camera_ok(&self, f: impl Fn() + 'static) {
            self.global::<$m::HouseCameraState>().on_ok(f)
        }
    };
}
pub(in crate::ui::bridge) use methods;
