// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `ListsState` (ui/state/lists.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_choices(
            &self,
            todo: &[(String, String, bool)],
            calendars: &[(String, String, bool)],
        ) {
            let state = self.global::<$m::ListsState>();
            let rows = |v: &[(String, String, bool)]| -> Vec<$m::ChoiceRow> {
                v.iter()
                    .map(|(i, n, on)| $m::ChoiceRow {
                        id: i.as_str().into(),
                        name: n.as_str().into(),
                        on: *on,
                    })
                    .collect()
            };
            state.set_choice_todo(model!(rows(todo)));
            state.set_choice_calendars(model!(rows(calendars)))
        }
        fn on_choice_toggled(&self, f: impl Fn(String) + 'static) {
            self.global::<$m::ListsState>()
                .on_choice_toggled(move |id| f(id.into()))
        }
        fn set_shopping(&self, on: bool, items: &[(String, String, bool)], tile: &str) {
            self.global::<$m::ListsState>().set_shopping_on(on);
            self.global::<$m::SettingsState>()
                .set_tile_shopping(tile.into());
            let v: Vec<$m::ShopRow> = items
                .iter()
                .map(|(u, t, k)| $m::ShopRow {
                    uid: u.into(),
                    text: t.into(),
                    ticked: *k,
                })
                .collect();
            self.global::<$m::ListsState>().set_shop_rows(model!(v));
        }
        fn on_shop_done(&self, f: impl Fn(String) + 'static) {
            self.global::<$m::ListsState>()
                .on_shop_done(move |u| f(u.into()))
        }
    };
}
pub(in crate::ui::bridge) use methods;
