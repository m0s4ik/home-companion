// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `HomeState` (ui/state/home.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_weather(&self, w: Option<(&str, &str, &str)>) {
            let state = self.global::<$m::HomeState>();
            state.set_weather_shown(w.is_some());
            if let Some((kind, condition, temperature)) = w {
                state.set_weather_kind(kind.into());
                state.set_weather_condition(condition.into());
                state.set_temperature(temperature.into());
            }
        }
        fn set_weather_page(
            &self,
            icon: &str,
            high: &str,
            low: &str,
            rows: &[weather::ForecastRow],
        ) {
            let state = self.global::<$m::HomeState>();
            state.set_weather_icon(icon.into());
            state.set_weather_high(high.into());
            state.set_weather_low(low.into());
            let v = forecast_rows!($m, rows);
            state.set_forecast_rows(model!(v))
        }
        fn set_briefing(&self, title: &str, text: &str) {
            let state = self.global::<$m::HomeState>();
            state.set_briefing_title(title.into());
            state.set_briefing_text(text.into());
        }
        fn set_cards(&self, cards: &[CardView]) {
            let v: Vec<$m::CardRow> = cards
                .iter()
                .map(|c| $m::CardRow {
                    kind: c.kind.into(),
                    title: c.title.as_str().into(),
                    text: c.text.as_str().into(),
                    left: c.left.as_str().into(),
                    remaining: c.remaining,
                    paused: c.paused,
                    camera: c.camera,
                    tall: c.tall,
                    picture: c.picture,
                    buttons: model!(
                        (c.buttons.iter())
                            .map(|b| b.as_str().into())
                            .collect::<Vec<slint::SharedString>>()
                    ),
                    asked: c.asked.map_or(-1, |n| n as i32),
                })
                .collect();
            let state = self.global::<$m::HomeState>();
            state.set_cards_slots(cards.iter().map(CardView::slots).sum::<usize>() as i32);
            state.set_cards(model!(v))
        }
        fn set_widget(&self, w: &widgets::Shown) {
            let state = self.global::<$m::HomeState>();
            let Some(v) = &w.view else {
                state.set_widget_shown(false);
                return;
            };
            let face = widget_face!($m, v);
            state.set_widget_kind(face.kind);
            state.set_widget_title(face.title);
            state.set_widget_aside(face.aside);
            state.set_widget_rows(face.rows);
            state.set_widget_columns(face.columns);
            state.set_widget_hero(face.hero);
            state.set_widget_slots(w.slots as i32);
            state.set_widget_index(w.index as i32);
            state.set_widget_count(w.count as i32);
            state.set_widget_seq(w.seq as i32);
            state.set_widget_tappable(v.kind.tappable(w.slots));
            state.set_widget_live_shown(face.live_shown);
            state.set_widget_live(face.live);
            state.set_widget_shown(true);
        }
        fn set_widget_beside(&self, w: Option<&widgets::Shown>) {
            let state = self.global::<$m::HomeState>();
            let page = w.and_then(|w| w.view.as_ref().map(|v| (w.index, v)));
            state.set_widget_beside_shown(page.is_some());
            if let Some((index, v)) = page {
                state.set_widget_beside(widget_face!($m, v));
                state.set_widget_beside_index(index as i32);
            }
        }
        fn on_widget_peeked(&self, f: impl Fn(i32) + 'static) {
            self.global::<$m::HomeState>().on_widget_peeked(f)
        }
        fn set_widget_settings(&self, pages: &[widgets::PageSetting], every: u32, summary: &str) {
            let state = self.global::<$m::HomeState>();
            let rows: Vec<$m::WidgetPage> = pages
                .iter()
                .map(|p| $m::WidgetPage {
                    key: p.page.key().into(),
                    label: p.label.as_str().into(),
                    on: p.on,
                    hint: p.hint.as_str().into(),
                })
                .collect();
            state.set_widget_pages(model!(rows));
            state.set_widget_every(every as i32);
            state.set_widget_summary(summary.into());
        }
        fn on_widget_toggled(&self, f: impl Fn(String, bool) + 'static) {
            self.global::<$m::HomeState>()
                .on_widget_toggled(move |k, on| f(k.into(), on))
        }
        fn on_widget_every_stepped(&self, f: impl Fn(i32) + 'static) {
            self.global::<$m::HomeState>().on_widget_every_stepped(f)
        }
        fn on_widget_tapped(&self, f: impl Fn() + 'static) {
            self.global::<$m::HomeState>().on_widget_tapped(f)
        }
        fn on_widget_swiped(&self, f: impl Fn(i32) + 'static) {
            self.global::<$m::HomeState>().on_widget_swiped(f)
        }
        fn on_ready_dismissed(&self, f: impl Fn() + 'static) {
            self.global::<$m::HomeState>().on_ready_dismissed(f)
        }
        fn on_message_ok(&self, f: impl Fn(usize) + 'static) {
            self.global::<$m::HomeState>()
                .on_message_ok(move |i| f(i.max(0) as usize))
        }
        fn on_card_action(&self, f: impl Fn(usize, usize) + 'static) {
            self.global::<$m::HomeState>()
                .on_card_action(move |i, n| f(i.max(0) as usize, n.max(0) as usize))
        }
        fn set_home_compact(&self, on: bool) {
            // (Not on a small panel: its home has three cards, never four.)
            self.global::<$m::Grid>()
                .set_compact(on && !fit::small_panel());
            self.global::<$m::HomeState>().set_home_compact(on);
        }
        fn set_home_bare(&self, on: bool) {
            self.global::<$m::Grid>().set_bare(on);
        }
        fn on_home_bare_changed(&self, f: impl Fn(bool) + 'static) {
            self.global::<$m::HomeState>().on_home_bare_changed(f)
        }
        fn on_home_compact_changed(&self, f: impl Fn(bool) + 'static) {
            self.global::<$m::HomeState>().on_home_compact_changed(f)
        }
    };
}
pub(in crate::ui::bridge) use methods;
