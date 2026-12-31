// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `PinState` (ui/state/pin.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_pin(&self, p: &PinView) {
            let state = self.global::<$m::PinState>();
            state.set_pin_dots(p.dots as i32);
            state.set_pin_message(p.message.as_str().into());
            state.set_pin_message_bad(p.bad);
            state.set_pin_closed(p.closed.is_some());
            let (big, text) = p.closed.clone().unwrap_or_default();
            state.set_pin_closed_big(big.into());
            state.set_pin_closed_text(text.into());
            state.set_pin_why_title(p.why.0.as_str().into());
            state.set_pin_why_text(p.why.1.as_str().into());
        }
        fn on_pin_key(&self, f: impl Fn(String) + 'static) {
            self.global::<$m::PinState>()
                .on_pin_key(move |k| f(k.into()))
        }
        fn set_room_lock_page(&self, p: &RoomLockView) {
            let state = self.global::<$m::PinState>();
            state.set_room_lock_view(p.view.into());
            state.set_room_lock_name(p.room.as_str().into());
            state.set_room_lock_trouble(p.trouble.as_str().into());
            state.set_room_lock_trouble_bad(p.trouble_bad);
            state.set_room_lock_can_turn_on(p.can_turn_on);
            state.set_room_lock_can_repair(p.can_repair);
            state.set_room_lock_can_retry(p.can_retry);
            state.set_room_lock_pin_title(p.pin_title.as_str().into());
            state.set_room_lock_summary(p.summary.as_str().into());
        }
        fn on_room_lock_action(&self, f: impl Fn(String) + 'static) {
            self.global::<$m::PinState>()
                .on_room_lock_action(move |a| f(a.into()))
        }
    };
}
pub(in crate::ui::bridge) use methods;
