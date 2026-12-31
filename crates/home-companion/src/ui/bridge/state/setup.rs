// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `SetupState` (ui/state/setup.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_setup(&self, wifi: &str, ha: &str) {
            let state = self.global::<$m::SetupState>();
            state.set_setup_wifi(wifi.into());
            state.set_setup_ha(ha.into());
        }
        fn set_setup_link(&self, qr: Option<Image>, status: &str, linked: bool) {
            let state = self.global::<$m::SetupState>();
            if let Some(q) = qr {
                state.set_setup_qr(q);
            }
            state.set_setup_status(status.into());
            state.set_setup_linked(linked);
        }
        fn set_setup_search(&self, on: bool) {
            self.global::<$m::SetupState>().set_setup_search(on);
        }
        fn on_setup_later(&self, f: impl Fn() + 'static) {
            self.global::<$m::SetupState>().on_setup_later(f)
        }
        fn set_welcome(&self, title: &str, rows: &[(String, String)]) {
            let state = self.global::<$m::SetupState>();
            let v: Vec<$m::WelcomeRow> = rows
                .iter()
                .map(|(c, n)| $m::WelcomeRow {
                    code: c.into(),
                    name: n.into(),
                })
                .collect();
            state.set_welcome_title(title.into());
            state.set_welcome_rows(model!(v));
        }
        fn set_find(&self, state: &str, rows: &[(String, String)], line: &str) {
            let to = self.global::<$m::SetupState>();
            let v: Vec<$m::FindRow> = rows
                .iter()
                .map(|(n, u)| $m::FindRow {
                    name: n.into(),
                    url: u.into(),
                    usable: !u.starts_with("https://"),
                })
                .collect();
            to.set_find_state(state.into());
            to.set_find_rows(model!(v));
            to.set_find_line(line.into());
        }
        fn on_find_search(&self, f: impl Fn() + 'static) {
            self.global::<$m::SetupState>().on_find_search(f)
        }
        fn on_find_pick(&self, f: impl Fn(String) + 'static) {
            self.global::<$m::SetupState>()
                .on_find_pick(move |u| f(u.into()))
        }
    };
}
pub(in crate::ui::bridge) use methods;
