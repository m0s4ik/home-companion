// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `CameraState` (ui/state/camera.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_photo(&self, photo: Image, caption: &str) {
            let state = self.global::<$m::CameraState>();
            state.set_photo(photo);
            state.set_photo_caption(caption.into());
        }
        fn on_photo_delete(&self, f: impl Fn() + 'static) {
            self.global::<$m::CameraState>().on_photo_delete(f)
        }
        fn set_camera(&self, frame: Option<Image>, state: &str, count: &str) {
            let to = self.global::<$m::CameraState>();
            if let Some(f) = frame {
                to.set_camera_frame(f);
            }
            to.set_camera_state(state.into());
            to.set_camera_count(count.into());
        }
        fn set_camera_caption(&self, caption: &str) {
            self.global::<$m::CameraState>()
                .set_camera_caption(caption.into())
        }
        fn set_photo_thumbs(&self, thumbs: Vec<Image>) {
            self.global::<$m::CameraState>()
                .set_photo_thumbs(model!(thumbs))
        }
        fn on_camera_shoot(&self, f: impl Fn() + 'static) {
            self.global::<$m::CameraState>().on_camera_shoot(f)
        }
        fn on_photo_open(&self, f: impl Fn(usize) + 'static) {
            self.global::<$m::CameraState>()
                .on_photo_open(move |i| f(i.max(0) as usize))
        }
    };
}
pub(in crate::ui::bridge) use methods;
