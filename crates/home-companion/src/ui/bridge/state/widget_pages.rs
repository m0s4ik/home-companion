// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `WidgetPagesState` (ui/state/widget-pages.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_trends(&self, title: &str, cards: &[widgets::TrendCard], footer: &str) {
            let state = self.global::<$m::WidgetPagesState>();
            let rows: Vec<$m::TrendRow> = cards
                .iter()
                .map(|c| $m::TrendRow {
                    name: c.name.as_str().into(),
                    detail: c.detail.as_str().into(),
                    value: c.value.as_str().into(),
                    change: c.change.as_str().into(),
                    trend: c.trend as i32,
                    // The width companion.slint gives it (520 at 1280).
                    curve: widgets::curve_path_in(&c.curve, fit::layout_width() - 760.0, 96.0)
                        .into(),
                    low: c.low.as_str().into(),
                    high: c.high.as_str().into(),
                })
                .collect();
            state.set_trends_title(title.into());
            state.set_trend_rows(model!(rows));
            state.set_trends_footer(footer.into());
        }
        fn get_trends_kind(&self) -> String {
            self.global::<$m::WidgetPagesState>()
                .get_trends_kind()
                .into()
        }
        fn set_trends_kind(&self, kind: &str) {
            self.global::<$m::WidgetPagesState>()
                .set_trends_kind(kind.into())
        }
        fn set_city(&self, v: &weather::CityView) {
            let state = self.global::<$m::WidgetPagesState>();
            let (title, names, index, text, condition, rows, footer) = (
                v.title,
                v.names,
                v.index,
                v.text,
                v.condition,
                v.rows,
                v.footer,
            );
            let names: Vec<slint::SharedString> = names.iter().map(|n| n.as_str().into()).collect();
            state.set_city_title(title.into());
            state.set_city_names(model!(names));
            state.set_city_index(index as i32);
            state.set_city_icon(text.icon.into());
            state.set_city_temperature(text.temperature.as_str().into());
            state.set_city_condition(condition.into());
            state.set_city_high(text.high.as_str().into());
            state.set_city_low(text.low.as_str().into());
            let v = forecast_rows!($m, rows);
            state.set_city_rows(model!(v));
            state.set_city_footer(footer.into());
        }
        fn get_city_index(&self) -> i32 {
            self.global::<$m::WidgetPagesState>().get_city_index()
        }
        fn on_city_chosen(&self, f: impl Fn(i32) + 'static) {
            self.global::<$m::WidgetPagesState>().on_city_chosen(f)
        }
    };
}
pub(in crate::ui::bridge) use methods;
