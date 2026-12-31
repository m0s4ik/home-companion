// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The recipe's page: the one the brain sent, its steps by touch and by voice, their timers, the
//! ingredients that go on the shopping list, its card on the home. The recipe is here, not in the
//! conversation: a question in the middle leaves it at the same step. It is kept in a file at every
//! step, so a restart leaves its card.

use super::*;
use crate::core::RecipeDo;
use crate::ui::RecipeView;
use crate::ui::recipe::{self, At, Reading, Recipe};

pub(super) const PAGE: &str = "recipe";

/// The page stays, and bright, this long after the last touch or step; then it is as any other.
pub(super) const RECIPE_LIT: Duration = Duration::from_secs(2 * 3600);

#[derive(Default)]
pub(super) struct RecipeUi {
    open: Option<Reading>,
    /// What the core was last told (UiEvent::RecipeState).
    told: (bool, bool),
}

impl<S: Screen> Ui<S> {
    pub(super) fn wire_recipe(self: &Rc<Self>) {
        let ui = Rc::downgrade(self);
        self.screen.on_recipe_action(move |a| {
            let Some(ui) = ui.upgrade() else { return };
            match a.as_str() {
                "next" => ui.recipe_go(Reading::next),
                "back" => ui.recipe_go(Reading::back),
                "ingredients" => {
                    ui.recipe_go(Reading::list);
                }
                "repeat" => ui.recipe_say(),
                "stop" => ui.send(UiEvent::RecipeSay(String::new())),
                "timer" => ui.recipe_timer(false),
                "close" => ui.recipe_close(),
                a => log::warn!("recipe: unknown action {a:?}"),
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_ingredient_tapped(move |i| {
            if let Some(ui) = ui.upgrade() {
                ui.recipe_buy(i);
            }
        });
    }

    fn recipe_path(&self) -> Option<PathBuf> {
        let dir = self.opts.state_dir.as_ref()?;
        Some(dir.join(recipe::FILE))
    }

    /// At the start: the recipe left open, as a card on the home; the screen stays as it is.
    pub(super) fn recipe_load(&self) {
        let Some(path) = self.recipe_path() else {
            return;
        };
        let kept = Reading::load(&path, now_unix() as i64);
        if kept.is_none() {
            let _ = std::fs::remove_file(&path);
        }
        self.recipe.borrow_mut().open = kept;
        self.recipe_changed(false);
    }

    /// The brain's event: a recipe takes the place of the one open; None: the page closes.
    pub(super) fn recipe_event(&self, r: Option<Recipe>) {
        let Some(r) = r else {
            self.recipe_close();
            return;
        };
        log::info!(event = "recipe", steps = r.steps.len(), ingredients = r.ingredients.len(); "a recipe from the brain");
        self.send(UiEvent::RecipeSay(String::new()));
        self.drop_recipe_undo();
        self.recipe.borrow_mut().open = Some(Reading::new(r, self.now() as i64));
        self.recipe_changed(true);
        self.recipe_page();
    }

    /// What a voice asked.
    pub(super) fn recipe_do(&self, what: RecipeDo) {
        if self.recipe.borrow().open.is_none() {
            return;
        }
        match what {
            RecipeDo::Reading => {
                if self.screen.get_page() == PAGE {
                    self.screen.set_reading(true);
                } else {
                    // Another page was opened meanwhile: said as any answer.
                    self.screen.set_heard("");
                    let words = self.recipe_words();
                    self.screen.set_answer(&words);
                }
                return;
            }
            RecipeDo::Close => {
                self.recipe_close();
                return;
            }
            _ => {}
        }
        self.recipe_page();
        match what {
            RecipeDo::Next => self.recipe_go(Reading::next),
            RecipeDo::Back => {
                self.recipe_go(Reading::back);
                // Nothing changes without a word: also in front of the ingredients.
                if self.recipe_at() == Some(At::Ingredients) {
                    self.recipe_say();
                }
            }
            RecipeDo::Ingredients => self.recipe_go(Reading::list),
            RecipeDo::Timer => self.recipe_timer(true),
            _ => self.recipe_say(),
        }
    }

    fn recipe_at(&self) -> Option<At> {
        self.recipe.borrow().open.as_ref().map(Reading::at)
    }

    /// The page, in front of whatever is on the screen.
    fn recipe_page(&self) {
        if super::super::webview::visible() {
            super::super::webview::request_home();
        }
        self.wake(WakeSource::Conversation);
        self.screen.set_control_open(false);
        self.desk.borrow_mut().touched = Some(Instant::now());
        if self.screen.get_page() != PAGE {
            self.screen.set_recipe_back("home");
            self.screen.set_page(PAGE);
            if let Some(me) = self.this.borrow().upgrade() {
                me.on_page(PAGE);
            }
        }
    }

    /// Another step (or the ingredients): shown, kept and said.
    fn recipe_go(&self, to: impl FnOnce(&mut Reading)) {
        {
            let mut r = self.recipe.borrow_mut();
            let Some(open) = r.open.as_mut() else { return };
            to(open);
            open.touch(self.now() as i64);
        }
        self.desk.borrow_mut().touched = Some(Instant::now());
        self.recipe_changed(true);
        if self.recipe_at() == Some(At::Ingredients) {
            // They are read, not heard; a step still being said is not on the page any more.
            self.send(UiEvent::RecipeSay(String::new()));
        } else {
            self.recipe_say();
        }
    }

    /// The words of what the page shows.
    fn recipe_words(&self) -> String {
        let r = self.recipe.borrow();
        let l = self.locale.borrow();
        let Some(open) = &r.open else {
            return String::new();
        };
        match (open.at(), open.shown()) {
            (_, Some(step)) => step.text.clone(),
            (At::Finished, _) => l.text("recipe_finished").to_string(),
            _ => l.text("recipe_here").to_string(),
        }
    }

    fn recipe_say(&self) {
        self.send(UiEvent::RecipeSay(self.recipe_words()));
    }

    /// The name of the shown step's timer ("Risotto, step 3"), and its minutes.
    fn recipe_step_timer(&self) -> Option<(String, u64)> {
        let r = self.recipe.borrow();
        let open = r.open.as_ref()?;
        let minutes = open.shown()?.minutes?;
        let name = (self.locale.borrow().text("recipe_timer_name"))
            .replace("{i}", &open.number().to_string())
            .replace("{title}", &open.short_title());
        Some((name, minutes))
    }

    /// The timer of the step shown: started, or (it runs already) the timers' page; by voice the
    /// answer is said.
    fn recipe_timer(&self, by_voice: bool) {
        let Some((name, minutes)) = self.recipe_step_timer() else {
            return;
        };
        let left = (self.desk.borrow().timers.iter())
            .find(|t| t.name == name)
            .map(|t| t.left.clone());
        let l = self.locale.borrow();
        let said = match (&left, minutes) {
            (Some(left), _) => (l.text("reflex_timer_left_named"))
                .replace("{name}", &name)
                .replace("{left}", left),
            (None, 1) => l.text("recipe_timer_said_one").to_string(),
            (None, n) => (l.text("recipe_timer_said")).replace("{n}", &n.to_string()),
        };
        drop(l);
        if left.is_none() {
            self.send(UiEvent::TimerStart(minutes * 60, Some(name)));
        } else if !by_voice {
            self.screen.set_page("timers");
        }
        if by_voice {
            self.send(UiEvent::RecipeSay(said));
        }
    }

    /// A tap on an ingredient: on the first shopping list, once. Home Assistant away, it waits in
    /// the hub.
    fn recipe_buy(&self, i: usize) {
        let list = (self.desk.borrow().shopping.as_ref())
            .and_then(|v| v.first())
            .map(|l| l.entity.clone());
        let hub = self.hub_tx.borrow();
        let (Some(list), Some(hub)) = (list, hub.as_ref()) else {
            return;
        };
        let text = {
            let mut r = self.recipe.borrow_mut();
            let Some(open) = r.open.as_mut() else { return };
            open.touch(self.now() as i64);
            open.add(i)
        };
        if let Some(text) = text {
            let _ = hub.send(HubCmd::Add { list, text });
            self.recipe_changed(true);
        }
    }

    /// Put away: the file goes, "Undo" brings it back for a few seconds.
    pub(super) fn recipe_close(&self) {
        let Some(open) = self.recipe.borrow_mut().open.take() else {
            return;
        };
        log::info!(event = "recipe_closed"; "the recipe is closed");
        if let Some(p) = self.recipe_path() {
            let _ = std::fs::remove_file(p);
        }
        self.send(UiEvent::RecipeSay(String::new()));
        self.recipe_changed(false);
        if self.screen.get_page() == PAGE {
            self.screen.set_page("home");
        }
        self.offer_undo(Undo::Recipe(Box::new(open)), brain_ui::UNDO);
    }

    /// "Undo": the recipe again, where it was.
    pub(super) fn recipe_reopen(&self, open: Reading) {
        self.recipe.borrow_mut().open = Some(open);
        self.recipe_changed(true);
        self.recipe_page();
    }

    /// A new recipe is not to be replaced by the "Undo" of the one before.
    fn drop_recipe_undo(&self) {
        let was = matches!(self.desk.borrow().undo, Some(Undo::Recipe(_)));
        if was {
            self.desk.borrow_mut().undo = None;
            self.undo_timer.stop();
            self.screen.set_undo("");
        }
    }

    /// After every change: kept, drawn, told to the core.
    fn recipe_changed(&self, save: bool) {
        if save
            && let (Some(p), Some(open)) = (self.recipe_path(), &self.recipe.borrow().open)
            && let Err(e) = open.save(&p)
        {
            log::warn!("recipe: {}: {e}", p.display());
        }
        self.render_recipe();
        self.refresh_home();
        let now = (
            self.recipe.borrow().open.is_some(),
            self.recipe_step_timer().is_some(),
        );
        if std::mem::replace(&mut self.recipe.borrow_mut().told, now) != now {
            let (open, timer) = now;
            self.send(UiEvent::RecipeState { open, timer });
        }
    }

    pub(super) fn render_recipe(&self) {
        let timer = self.recipe_step_timer();
        let r = self.recipe.borrow();
        let l = self.locale.borrow();
        let tile = r.open.as_ref().map(|open| {
            (l.text("tile_recipe"))
                .replace("{step}", &recipe_count(&l, open))
                .replace("{title}", &open.recipe.title)
        });
        self.screen.set_recipe_tile(&tile.unwrap_or_default());
        let Some(open) = &r.open else { return };
        let d = self.desk.borrow();
        let left = (timer.as_ref())
            .and_then(|(name, _)| d.timers.iter().find(|t| t.name == *name))
            .map(|t| t.left.clone());
        let total = open.recipe.steps.len();
        let at = open.at();
        let text = match (at, open.shown()) {
            (_, Some(s)) => s.text.clone(),
            (At::Finished, _) => l.text("recipe_finished").to_string(),
            _ => String::new(),
        };
        let ingredients = open.recipe.ingredients.iter().enumerate();
        self.screen.set_recipe(&RecipeView {
            title: open.recipe.title.clone(),
            view: match at {
                At::Ingredients => "ingredients",
                At::Step(_) => "step",
                At::Finished => "finished",
            },
            servings: open.recipe.servings.clone(),
            rows: ingredients
                .map(|(i, x)| (x.name.clone(), x.amount.clone(), open.added(i)))
                .collect(),
            can_add: d.shopping.as_ref().is_some_and(|v| !v.is_empty()),
            begun: open.begun(),
            count: recipe_count(&l, open),
            text,
            progress: open.number() as f32 / total as f32,
            last: at == At::Step(total - 1),
            timer_runs: left.is_some(),
            timer: match (left, timer) {
                (Some(left), _) => left,
                (None, Some((_, n))) => l.text("recipe_timer").replace("{n}", &n.to_string()),
                _ => String::new(),
            },
        });
    }

    /// The card on the home: "Recipe: Risotto", "Step 3 of 8".
    pub(super) fn recipe_card(&self) -> Option<(String, String)> {
        let r = self.recipe.borrow();
        let open = r.open.as_ref()?;
        let l = self.locale.borrow();
        let title = (l.text("recipe_card")).replace("{title}", &open.recipe.title);
        Some((title, recipe_count(&l, open)))
    }

    /// The page is on the screen, and somebody used it in the last [`RECIPE_LIT`].
    pub(super) fn recipe_lit(&self, now: Instant) -> bool {
        let touched = self.desk.borrow().touched;
        self.screen.get_page() == PAGE
            && touched.is_some_and(|t| now.duration_since(t) < RECIPE_LIT)
    }

    /// Once a second: one nobody touched for hours goes away.
    pub(super) fn tick_recipe(&self) {
        let now = self.now() as i64;
        let over = (self.recipe.borrow().open.as_ref()).is_some_and(|r| r.over(now));
        if !over {
            return;
        }
        log::info!(event = "recipe_over"; "the recipe was left alone: closed");
        self.recipe.borrow_mut().open = None;
        if let Some(p) = self.recipe_path() {
            let _ = std::fs::remove_file(p);
        }
        self.recipe_changed(false);
        if self.screen.get_page() == PAGE {
            self.screen.set_page("home");
        }
    }

    /// Another page: a step being said belongs to the one that was left.
    pub(super) fn recipe_left(&self) {
        if self.screen.get_reading() {
            self.send(UiEvent::RecipeSay(String::new()));
        }
    }

    /// The demos' recipe at `step` (0: the ingredients), whatever the state's files say.
    pub(super) fn recipe_demo(&self, r: Recipe, step: usize) {
        let mut open = Reading::new(r, self.now() as i64);
        open.add(1);
        for _ in 0..step {
            open.next();
        }
        self.recipe.borrow_mut().open = Some(open);
        self.render_recipe();
        self.refresh_home();
    }
}

/// "Step 3 of 8".
fn recipe_count(l: &Locale, r: &Reading) -> String {
    l.text("recipe_step")
        .replace("{i}", &r.number().to_string())
        .replace("{n}", &r.recipe.steps.len().to_string())
}
