// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `IntercomState` (ui/state/intercom.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_intercom_page(&self, s: &intercom_view::IntercomSource) {
            let state = self.global::<$m::IntercomState>();
            let row = |r: &widgets::WidgetRow| $m::WidgetRow {
                key: r.key.as_str().into(),
                text: r.text.as_str().into(),
                right: r.right.as_str().into(),
                note: r.note.as_str().into(),
                trend: r.trend as i32,
                ..Default::default()
            };
            let rooms: Vec<$m::WidgetRow> = s.rooms.iter().map(row).collect();
            state.set_intercom_page_title(s.title.as_str().into());
            state.set_intercom_rooms(model!(rooms));
            state.set_intercom_last_shown(s.last.is_some());
            state.set_intercom_last(s.last.as_ref().map(row).unwrap_or_default());
        }
        fn on_intercom_action(&self, f: impl Fn(String, String) + 'static) {
            self.global::<$m::IntercomState>()
                .on_intercom_action(move |a, k| f(a.into(), k.into()))
        }
        fn set_intercom(&self, v: Option<&IntercomWindow>) {
            let state = self.global::<$m::IntercomState>();
            if let Some(v) = v {
                state.set_intercom_title(v.title.as_str().into());
                state.set_intercom_text(v.text.as_str().into());
                state.set_intercom_icon_path(v.icon.into());
                state.set_intercom_no(v.no.as_str().into());
                state.set_intercom_yes(v.yes.as_str().into());
                state.set_intercom_small_no(v.small_no);
                state.set_intercom_closable(v.closable);
                state.set_intercom_busy(v.busy);
            }
            state.set_intercom_shown(v.is_some());
        }
        fn on_intercom_answered(&self, f: impl Fn(bool) + 'static) {
            self.global::<$m::IntercomState>().on_intercom_answered(f)
        }
        fn on_intercom_closed(&self, f: impl Fn() + 'static) {
            self.global::<$m::IntercomState>().on_intercom_closed(f)
        }
    };
}
pub(in crate::ui::bridge) use methods;
