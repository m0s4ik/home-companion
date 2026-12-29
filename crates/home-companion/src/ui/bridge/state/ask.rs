// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `AskState` (ui/state/ask.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_ask_needs_pin(&self, on: bool) {
            self.global::<$m::AskState>().set_ask_needs_pin(on);
        }
        fn set_done(&self, shown: bool, line: &str, undo: bool) {
            let state = self.global::<$m::AskState>();
            state.set_done_line(line.into());
            state.set_done_undo(undo);
            state.set_done_shown(shown);
        }
        fn set_done_later(&self, on: bool) {
            self.global::<$m::AskState>().set_done_later(on)
        }
        fn set_done_popup(&self, popup: bool, left: f32) {
            let state = self.global::<$m::AskState>();
            state.set_done_left(left);
            state.set_done_popup(popup);
        }
        fn set_done_parts(&self, name: &str, state: &str) {
            let to = self.global::<$m::AskState>();
            to.set_done_name(name.into());
            to.set_done_state(state.into());
        }
        fn set_ask(&self, shown: bool, title: &str, text: &str, left: f32) {
            let state = self.global::<$m::AskState>();
            state.set_ask_text(title.into());
            state.set_ask_names(text.into());
            state.set_ask_left(left);
            state.set_ask_shown(shown);
        }
        fn set_ask_left(&self, left: f32) {
            self.global::<$m::AskState>().set_ask_left(left)
        }
        fn set_ask_working(&self, on: bool, title: &str, cancelled: bool) {
            let state = self.global::<$m::AskState>();
            state.set_ask_working_title(title.into());
            state.set_ask_cancelled(cancelled);
            state.set_ask_working(on)
        }
        fn set_done_from_ask(&self, on: bool) {
            self.global::<$m::AskState>().set_done_from_ask(on)
        }
        fn on_done_undo(&self, f: impl Fn() + 'static) {
            self.global::<$m::AskState>().on_done_undo_clicked(f)
        }
        fn on_done_ok(&self, f: impl Fn() + 'static) {
            self.global::<$m::AskState>().on_done_ok_clicked(f)
        }
        fn on_ask_answered(&self, f: impl Fn(bool) + 'static) {
            self.global::<$m::AskState>().on_ask_answered(f)
        }
        fn on_ask_cancel(&self, f: impl Fn() + 'static) {
            self.global::<$m::AskState>().on_ask_cancel(f)
        }
        fn set_ask_icon(&self, path: &str) {
            self.global::<$m::AskState>().set_ask_icon_path(path.into())
        }
    };
}
pub(in crate::ui::bridge) use methods;
