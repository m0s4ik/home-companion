// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `StageState` (ui/state/stage.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_pose_place(&self, scale: f32, dx: f32, dy: f32) {
            let state = self.global::<$m::StageState>();
            state.set_pose_scale(scale);
            state.set_pose_dx(dx);
            state.set_pose_dy(dy);
        }
        fn set_scene_page(&self, scale: f32, left: f32, floor: f32) {
            let state = self.global::<$m::StageState>();
            state.set_scene_page_scale(scale);
            state.set_scene_left(left);
            state.set_scene_floor(floor);
        }
        fn get_scene_room(&self) -> stage::Room {
            let state = self.global::<$m::StageState>();
            stage::Room {
                beside: state.get_scene_beside(),
                split: state.get_scene_split(),
                below: state.get_scene_below(),
            }
        }
        fn set_pose(&self, i: Image) {
            self.global::<$m::StageState>().set_pose(i)
        }
        fn set_error_pose(&self, i: Image) {
            self.global::<$m::StageState>().set_error_pose(i)
        }
        fn set_dnd_prop(&self, i: Image) {
            self.global::<$m::StageState>().set_dnd_prop(i)
        }
        fn set_music_prop(&self, i: Image) {
            self.global::<$m::StageState>().set_music_prop(i)
        }
        fn set_frame(&self, i: Image) {
            self.global::<$m::StageState>().set_frame(i)
        }
        fn set_frame_rect(&self, x: f32, y: f32, w: f32, h: f32) {
            let state = self.global::<$m::StageState>();
            state.set_frame_x(x);
            state.set_frame_y(y);
            state.set_frame_width(w);
            state.set_frame_height(h);
        }
        fn set_mouth(&self, x: f32, y: f32, w: f32, h: f32) {
            let state = self.global::<$m::StageState>();
            state.set_mouth_x(x);
            state.set_mouth_y(y);
            state.set_mouth_width(w);
            state.set_mouth_height(h);
        }
        fn set_face(&self, face: Image) {
            self.global::<$m::StageState>().set_face(face)
        }
        fn set_portrait(&self, portrait: Image) {
            self.global::<$m::StageState>().set_portrait(portrait)
        }
        fn get_character_cx(&self) -> f32 {
            self.global::<$m::StageState>().get_character_cx()
        }
        fn get_character_top(&self) -> f32 {
            self.global::<$m::StageState>().get_character_top()
        }
        fn get_character_height(&self) -> f32 {
            self.global::<$m::StageState>().get_character_height()
        }
    };
}
pub(in crate::ui::bridge) use methods;
