// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `HaState` (ui/state/ha.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_ha_page(&self, v: &HaPageView) {
            let state = self.global::<$m::HaState>();
            let rows = |v: &[HaLine]| -> Vec<$m::HaRow> {
                v.iter()
                    .map(|r| $m::HaRow {
                        id: r.id.as_str().into(),
                        label: r.label.as_str().into(),
                        detail: r.detail.as_str().into(),
                        level: r.level,
                        repair: r.repair,
                    })
                    .collect()
            };
            state.set_ha_urgent(model!(rows(&v.urgent)));
            state.set_ha_rows(model!(rows(&v.rows)));
            state.set_ha_line(v.status.as_str().into());
            state.set_ha_summary_level(v.summary_level);
            state.set_ha_summary_title(v.summary_title.as_str().into());
            state.set_ha_summary_text(v.summary_text.as_str().into());
            state.set_ha_to_repair(v.to_repair);
            state.set_ha_busy(v.busy);
            state.set_ha_step(v.step.as_str().into());
            state.set_ha_popup(v.popup);
            state.set_ha_configured(v.configured);
            state.set_ha_done(v.done);
            let picks: Vec<$m::PickRow> = v
                .picks
                .iter()
                .map(|(id, label, value)| $m::PickRow {
                    id: id.as_str().into(),
                    label: label.as_str().into(),
                    value: value.as_str().into(),
                })
                .collect();
            state.set_ha_picks(model!(picks));
            state.set_assistant_fixed(v.assistant_fixed);
        }
        fn set_ha_pick(&self, title: &str, hint: &str, rows: &[(String, String, bool)]) {
            let state = self.global::<$m::HaState>();
            let v: Vec<$m::ChoiceRow> = rows
                .iter()
                .map(|(i, n, on)| $m::ChoiceRow {
                    id: i.as_str().into(),
                    name: n.as_str().into(),
                    on: *on,
                })
                .collect();
            state.set_ha_pick_title(title.into());
            state.set_ha_pick_hint(hint.into());
            state.set_ha_pick_rows(model!(v));
        }
        fn on_ha_pick(&self, f: impl Fn(String) + 'static) {
            self.global::<$m::HaState>()
                .on_ha_pick(move |id| f(id.into()))
        }
        fn on_ha_picked(&self, f: impl Fn(String) + 'static) {
            self.global::<$m::HaState>()
                .on_ha_picked(move |id| f(id.into()))
        }
        fn set_ha_linked(&self, linked: bool) {
            self.global::<$m::HaState>().set_ha_linked(linked)
        }
        fn on_ha_fix(&self, f: impl Fn() + 'static) {
            self.global::<$m::HaState>().on_ha_fix(f)
        }
        fn on_ha_check(&self, f: impl Fn() + 'static) {
            self.global::<$m::HaState>().on_ha_check(f)
        }
        fn on_ha_repair(&self, f: impl Fn(String) + 'static) {
            self.global::<$m::HaState>()
                .on_ha_repair(move |id| f(id.into()))
        }
        fn on_ha_unlink(&self, f: impl Fn() + 'static) {
            self.global::<$m::HaState>().on_ha_unlink(f)
        }
        fn set_usage(&self, v: &UsageView) {
            let state = self.global::<$m::HaState>();
            state.set_usage_label(v.label.as_str().into());
            state.set_usage_line(v.line.as_str().into());
            state.set_usage_today_label(v.today_label.as_str().into());
            state.set_usage_today(v.today.as_str().into());
            state.set_usage_month(v.month.as_str().into());
            state.set_usage_detail(v.detail.as_str().into());
            state.set_usage_chart_label(v.chart_label.as_str().into());
            state.set_usage_max(v.max.as_str().into());
            state.set_usage_note(v.note.as_str().into());
            state.set_usage_precise(v.precise);
            let bars: Vec<$m::UsageBar> = v
                .bars
                .iter()
                .map(|(label, h, cost)| $m::UsageBar {
                    label: label.as_str().into(),
                    height: *h,
                    cost: cost.as_str().into(),
                })
                .collect();
            state.set_usage_bars(model!(bars));
        }
        fn on_ha_dismiss(&self, f: impl Fn() + 'static) {
            self.global::<$m::HaState>().on_ha_dismiss(f)
        }
        fn on_ha_ok(&self, f: impl Fn() + 'static) {
            self.global::<$m::HaState>().on_ha_ok(f)
        }
    };
}
pub(in crate::ui::bridge) use methods;
