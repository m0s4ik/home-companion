// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `PlayerState` (ui/state/player.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_player(&self, p: &PlayerView) {
            let state = self.global::<$m::PlayerState>();
            state.set_player_on(p.on);
            state.set_player_summary(p.summary.as_str().into());
            state.set_player_line(p.line.as_str().into());
            let rows: Vec<$m::PlayerServer> = p
                .servers
                .iter()
                .map(|s| $m::PlayerServer {
                    id: s.server_id.as_str().into(),
                    name: s.name.as_str().into(),
                })
                .collect();
            state.set_player_servers(model!(rows));
            state.set_player_armed(p.armed.as_str().into());
        }
        fn set_player_ask(&self, name: &str) {
            self.global::<$m::PlayerState>()
                .set_player_ask_name(name.into());
        }
        fn set_player_ask_ready(&self, ready: bool) {
            self.global::<$m::PlayerState>().set_player_ask_ready(ready);
        }
        fn on_player_toggled(&self, f: impl Fn(bool) + 'static) {
            self.global::<$m::PlayerState>().on_player_toggled(f)
        }
        fn on_player_forget(&self, f: impl Fn(String) + 'static) {
            self.global::<$m::PlayerState>()
                .on_player_forget(move |id| f(id.into()))
        }
        fn on_player_answered(&self, f: impl Fn(bool) + 'static) {
            self.global::<$m::PlayerState>().on_player_answered(f)
        }
    };
}
pub(in crate::ui::bridge) use methods;
