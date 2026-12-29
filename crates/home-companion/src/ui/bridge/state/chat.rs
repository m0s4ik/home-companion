// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `ChatState` (ui/state/chat.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_chat(&self, rows: &[(String, String)]) {
            let v: Vec<$m::ChatRow> = rows
                .iter()
                .map(|(k, t)| $m::ChatRow {
                    kind: k.into(),
                    text: t.into(),
                })
                .collect();
            self.global::<$m::ChatState>().set_chat(model!(v))
        }
        fn on_chat_new(&self, f: impl Fn() + 'static) {
            self.global::<$m::ChatState>().on_chat_new(f)
        }
        fn on_chat_clear(&self, f: impl Fn() + 'static) {
            self.global::<$m::ChatState>().on_chat_clear(f)
        }
        fn on_save_chat_toggled(&self, f: impl Fn(bool) + 'static) {
            self.global::<$m::ChatState>().on_save_chat_toggled(f)
        }
    };
}
pub(in crate::ui::bridge) use methods;
