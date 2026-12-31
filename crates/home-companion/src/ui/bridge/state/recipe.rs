// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `RecipeState` (ui/state/recipe.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_recipe(&self, v: &RecipeView) {
            let state = self.global::<$m::RecipeState>();
            state.set_title(v.title.as_str().into());
            state.set_view(v.view.into());
            state.set_servings(v.servings.as_str().into());
            state.set_can_add(v.can_add);
            state.set_begun(v.begun);
            state.set_count(v.count.as_str().into());
            state.set_text(v.text.as_str().into());
            state.set_progress(v.progress);
            state.set_last(v.last);
            state.set_timer(v.timer.as_str().into());
            state.set_timer_runs(v.timer_runs);
            let rows: Vec<$m::RecipeRow> = (v.rows.iter())
                .map(|(name, amount, added)| $m::RecipeRow {
                    name: name.as_str().into(),
                    amount: amount.as_str().into(),
                    added: *added,
                })
                .collect();
            if let Some(m) = rewrite(&state.get_rows(), rows) {
                state.set_rows(m);
            }
        }
        fn set_recipe_tile(&self, line: &str) {
            self.global::<$m::RecipeState>().set_tile(line.into())
        }
        fn set_recipe_back(&self, page: &str) {
            self.global::<$m::RecipeState>()
                .set_recipe_back(page.into())
        }
        fn on_recipe_action(&self, f: impl Fn(String) + 'static) {
            self.global::<$m::RecipeState>()
                .on_recipe_action(move |a| f(a.into()))
        }
        fn on_ingredient_tapped(&self, f: impl Fn(usize) + 'static) {
            self.global::<$m::RecipeState>()
                .on_ingredient_tapped(move |i| f(i.max(0) as usize))
        }
        fn set_reading(&self, on: bool) {
            self.global::<$m::AppState>().set_reading(on)
        }
        fn get_reading(&self) -> bool {
            self.global::<$m::AppState>().get_reading()
        }
    };
}
pub(in crate::ui::bridge) use methods;
