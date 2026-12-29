// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `PosesState` (ui/state/poses.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_pose_rows(&self, rows: &[PoseRowData]) {
            let v: Vec<$m::PoseRow> = rows
                .iter()
                .map(|(n, l, v, on, busy)| $m::PoseRow {
                    name: n.into(),
                    label: l.into(),
                    value: v.into(),
                    on: *on,
                    busy: *busy,
                })
                .collect();
            self.global::<$m::PosesState>().set_pose_rows(model!(v))
        }
        fn set_poses_state(&self, s: &str) {
            self.global::<$m::PosesState>().set_poses_state(s.into())
        }
        fn set_poses_busy(&self, busy: bool) {
            self.global::<$m::PosesState>().set_poses_busy(busy)
        }
        fn set_poses_value(&self, s: &str) {
            self.global::<$m::PosesState>().set_poses_value(s.into())
        }
        fn on_pose_toggled(&self, f: impl Fn(String, bool) + 'static) {
            self.global::<$m::PosesState>()
                .on_pose_toggled(move |n, on| f(n.into(), on))
        }
        fn on_poses_check(&self, f: impl Fn() + 'static) {
            self.global::<$m::PosesState>().on_poses_check(f)
        }
    };
}
pub(in crate::ui::bridge) use methods;
