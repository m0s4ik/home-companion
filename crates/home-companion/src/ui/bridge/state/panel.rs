// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `PanelState` (ui/state/panel.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_panel(
            &self,
            on: bool,
            address: &str,
            qr: Option<Image>,
            devices: &[(String, String, String)],
            armed: &str,
            summary: &str,
        ) {
            let state = self.global::<$m::PanelState>();
            state.set_panel_on(on);
            state.set_panel_address(address.into());
            if let Some(q) = qr {
                state.set_panel_qr(q);
            }
            let rows: Vec<$m::PanelDevice> = devices
                .iter()
                .map(|(id, line, detail)| $m::PanelDevice {
                    id: id.as_str().into(),
                    line: line.as_str().into(),
                    detail: detail.as_str().into(),
                })
                .collect();
            state.set_panel_devices(model!(rows));
            state.set_panel_armed(armed.into());
            state.set_panel_summary(summary.into());
        }
        fn set_panel_ask_ready(&self, ready: bool) {
            self.global::<$m::PanelState>().set_panel_ask_ready(ready);
        }
        fn set_panel_ask(&self, line: &str, code: &str) {
            let state = self.global::<$m::PanelState>();
            state.set_panel_ask_line(line.into());
            state.set_panel_ask_code(code.into());
        }
        fn on_panel_toggled(&self, f: impl Fn(bool) + 'static) {
            self.global::<$m::PanelState>().on_panel_toggled(f)
        }
        fn set_remote(&self, on: bool, sign: &str) {
            let state = self.global::<$m::PanelState>();
            state.set_remote_on(on);
            state.set_remote_sign(sign.into());
        }
        fn on_remote_toggled(&self, f: impl Fn(bool) + 'static) {
            self.global::<$m::PanelState>().on_remote_toggled(f)
        }
        fn on_remote_stop(&self, f: impl Fn() + 'static) {
            self.global::<$m::PanelState>().on_remote_stop(f)
        }
        fn set_remote_confirm(&self, on: bool) {
            self.global::<$m::PanelState>().set_remote_confirm(on);
        }
        fn set_remote_ask(&self, line: &str) {
            self.global::<$m::PanelState>()
                .set_remote_ask_line(line.into());
        }
        fn set_remote_ask_ready(&self, ready: bool) {
            self.global::<$m::PanelState>().set_remote_ask_ready(ready);
        }
        fn on_remote_confirm_toggled(&self, f: impl Fn(bool) + 'static) {
            self.global::<$m::PanelState>().on_remote_confirm_toggled(f)
        }
        fn on_remote_answered(&self, f: impl Fn(bool) + 'static) {
            self.global::<$m::PanelState>().on_remote_answered(f)
        }
        fn remote_sign_rect(&self) -> Option<(f32, f32, f32, f32)> {
            if self.global::<$m::PanelState>().get_remote_sign().is_empty() {
                return None;
            }
            Some((
                $m::CompanionWindow::get_remote_sign_x(self),
                $m::CompanionWindow::get_remote_sign_y(self),
                $m::CompanionWindow::get_remote_sign_w(self),
                $m::CompanionWindow::get_remote_sign_h(self),
            ))
        }
        fn on_panel_revoke(&self, f: impl Fn(String) + 'static) {
            self.global::<$m::PanelState>()
                .on_panel_revoke(move |id| f(id.into()))
        }
        fn on_panel_revoke_all(&self, f: impl Fn() + 'static) {
            self.global::<$m::PanelState>().on_panel_revoke_all(f)
        }
        fn on_panel_answered(&self, f: impl Fn(bool) + 'static) {
            self.global::<$m::PanelState>().on_panel_answered(f)
        }
    };
}
pub(in crate::ui::bridge) use methods;
