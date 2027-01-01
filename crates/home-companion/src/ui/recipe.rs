// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! A recipe read one step at a time, without a screen: its limits, where the reader is, its file.
//! The text comes from a model through the brain, which refuses what is over the limits
//! (crates/brain/src/agent/recipe.rs); here they are checked again, and a recipe that breaks one is
//! not taken at all.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::{Value, json};

pub const MAX_TITLE: usize = 60;
pub const MAX_SERVINGS: usize = 20;
pub const MAX_INGREDIENTS: usize = 30;
pub const MAX_NAME: usize = 60;
pub const MAX_AMOUNT: usize = 24;
pub const MAX_STEPS: usize = 24;
pub const MAX_STEP: usize = 400;
pub const MAX_MINUTES: u64 = 600;
/// The recipe's file, and the event it comes in.
pub const MAX_BYTES: usize = 20 * 1024;
/// A recipe nobody touched for so long (seconds) is over.
pub const KEPT_FOR: i64 = 12 * 3600;
/// One that was finished goes this soon.
pub const FINISHED_FOR: i64 = 600;
/// Its reflexes are only for this long after it was used, or while its page is shown.
pub const IN_USE_FOR: i64 = 2 * 3600;
/// Its timers are named after it, with so much of its title.
const TIMER_TITLE: usize = 20;

pub const FILE: &str = "recipe.json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ingredient {
    pub name: String,
    /// "" = not said.
    pub amount: String,
}

impl Ingredient {
    /// On the shopping list: "Rice (320 g)".
    pub fn to_buy(&self) -> String {
        match self.amount.as_str() {
            "" => self.name.clone(),
            a => format!("{} ({a})", self.name),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeStep {
    pub text: String,
    /// How long one waits in it.
    pub minutes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipe {
    pub title: String,
    /// "" = not said.
    pub servings: String,
    pub ingredients: Vec<Ingredient>,
    pub steps: Vec<RecipeStep>,
}

/// One line of plain text of at most `max` characters; None: it is not.
fn line(v: Option<&Value>, max: usize) -> Option<String> {
    let s = v?.as_str()?;
    // Control characters, and those that hide or turn the text around.
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{E0000}'..='\u{E007F}')
    };
    let good = !s.trim().is_empty() && s.chars().count() <= max && !s.chars().any(hidden);
    good.then(|| s.to_string())
}

/// The same for what may be left out ("").
fn line_or_none(v: Option<&Value>, max: usize) -> Option<String> {
    match v {
        None | Some(Value::Null) => Some(String::new()),
        v => line(v, max),
    }
}

fn list(v: Option<&Value>, max: usize) -> Option<&Vec<Value>> {
    v?.as_array().filter(|l| (1..=max).contains(&l.len()))
}

impl Recipe {
    /// The brain's `recipe` event with `action` = `show`, or the recipe of the file. None: something
    /// in it is not as it must be.
    pub fn from_event(v: &Value) -> Option<Recipe> {
        if v.to_string().len() > MAX_BYTES {
            return None;
        }
        Some(Recipe {
            title: line(v.get("title"), MAX_TITLE)?,
            servings: line_or_none(v.get("servings"), MAX_SERVINGS)?,
            ingredients: list(v.get("ingredients"), MAX_INGREDIENTS)?
                .iter()
                .map(|i| {
                    Some(Ingredient {
                        name: line(i.get("name"), MAX_NAME)?,
                        amount: line_or_none(i.get("amount"), MAX_AMOUNT)?,
                    })
                })
                .collect::<Option<_>>()?,
            steps: list(v.get("steps"), MAX_STEPS)?
                .iter()
                .map(|s| {
                    let minutes = match s.get("minutes") {
                        None | Some(Value::Null) => None,
                        Some(m) => Some(m.as_u64().filter(|m| (1..=MAX_MINUTES).contains(m))?),
                    };
                    Some(RecipeStep {
                        text: line(s.get("text"), MAX_STEP)?,
                        minutes,
                    })
                })
                .collect::<Option<_>>()?,
        })
    }

    fn to_json(&self) -> Value {
        let ingredients = self.ingredients.iter();
        json!({
            "title": self.title,
            "servings": (!self.servings.is_empty()).then_some(&self.servings),
            "ingredients": ingredients
                .map(|i| json!({"name": i.name, "amount": (!i.amount.is_empty()).then_some(&i.amount)}))
                .collect::<Vec<_>>(),
            "steps": self.steps.iter()
                .map(|s| json!({"text": s.text, "minutes": s.minutes}))
                .collect::<Vec<_>>(),
        })
    }
}

/// What the brain asks (the `recipe` event).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    Show(Recipe),
    Next,
    Back,
    Close,
}

/// What the page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum At {
    Ingredients,
    /// A step, from 0.
    Step(usize),
    /// Past the last step.
    Finished,
}

/// The recipe that is open and where its reader is.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub recipe: Recipe,
    /// The step reached, from 0; as many as the steps are: finished.
    step: usize,
    /// The ingredients are shown, whatever the step.
    listing: bool,
    /// The ingredients put on the shopping list.
    added: BTreeSet<usize>,
    /// The timers of its steps that run, by step: their ids.
    timers: BTreeMap<usize, String>,
    /// When it came, and the last time it was used (seconds since the epoch).
    opened: i64,
    touched: i64,
}

impl Reading {
    pub fn new(recipe: Recipe, now: i64) -> Reading {
        Reading {
            recipe,
            step: 0,
            listing: true,
            added: BTreeSet::new(),
            timers: BTreeMap::new(),
            opened: now,
            touched: now,
        }
    }

    /// The model sent again the recipe that is open (asked twice, or by mistake to change step):
    /// the reader stays where he is, what was added stays added. False: it is another one, or
    /// this one was finished.
    pub fn again(&mut self, r: &Recipe, now: i64) -> bool {
        let same = r.title == self.recipe.title && r.steps == self.recipe.steps;
        if !same || self.step >= self.recipe.steps.len() {
            return false;
        }
        let had: BTreeSet<&str> = (self.added.iter())
            .filter_map(|i| Some(self.recipe.ingredients.get(*i)?.name.as_str()))
            .collect();
        let now_there = r.ingredients.iter().enumerate();
        self.added = now_there
            .filter(|(_, x)| had.contains(x.name.as_str()))
            .map(|(i, _)| i)
            .collect();
        self.recipe = r.clone();
        self.touch(now);
        true
    }

    pub fn at(&self) -> At {
        if self.listing {
            At::Ingredients
        } else if self.step < self.recipe.steps.len() {
            At::Step(self.step)
        } else {
            At::Finished
        }
    }

    /// Some steps were read already: the ingredients lead back to where one was.
    pub fn begun(&self) -> bool {
        self.step > 0
    }

    /// The step reached, from 1 ("Step 3 of 8"), also while the ingredients are shown.
    pub fn number(&self) -> usize {
        (self.step + 1).min(self.recipe.steps.len())
    }

    /// The step shown.
    pub fn shown(&self) -> Option<&RecipeStep> {
        match self.at() {
            At::Step(i) => self.recipe.steps.get(i),
            _ => None,
        }
    }

    /// From the ingredients to the step reached; past the last step it is finished.
    pub fn next(&mut self) {
        if !std::mem::take(&mut self.listing) {
            self.step = (self.step + 1).min(self.recipe.steps.len());
        }
    }

    /// Before the first step there are the ingredients, and nothing before them.
    pub fn back(&mut self) {
        match self.step {
            _ if self.listing => {}
            0 => self.listing = true,
            n => self.step = n - 1,
        }
    }

    pub fn list(&mut self) {
        self.listing = true;
    }

    pub fn added(&self, i: usize) -> bool {
        self.added.contains(&i)
    }

    /// The ingredient `i` goes on the shopping list: its words there, once only.
    pub fn add(&mut self, i: usize) -> Option<String> {
        let words = self.recipe.ingredients.get(i)?.to_buy();
        self.added.insert(i).then_some(words)
    }

    /// The id of the step's timer, if it runs.
    pub fn timer(&self, step: usize) -> Option<&str> {
        self.timers.get(&step).map(String::as_str)
    }

    pub fn timer_started(&mut self, step: usize, id: String) {
        self.timers.insert(step, id);
    }

    /// Those that are over are forgotten: their ids go to other timers. Whether any was.
    pub fn timers_left(&mut self, runs: impl Fn(&str) -> bool) -> bool {
        let before = self.timers.len();
        self.timers.retain(|_, id| runs(id));
        self.timers.len() != before
    }

    pub fn touch(&mut self, now: i64) {
        self.touched = now;
    }

    /// Nobody used it for [`KEPT_FOR`], or for [`FINISHED_FOR`] past its last step. A clock gone
    /// back (not set yet at start) is no reason.
    pub fn over(&self, now: i64) -> bool {
        let kept = match self.at() {
            At::Finished => FINISHED_FOR,
            _ => KEPT_FOR,
        };
        now.saturating_sub(self.touched) >= kept
    }

    /// Used in the last [`IN_USE_FOR`].
    pub fn in_use(&self, now: i64) -> bool {
        now.saturating_sub(self.touched) < IN_USE_FOR
    }

    /// Of its title, what its timers are named with.
    pub fn short_title(&self) -> String {
        let t = &self.recipe.title;
        if t.chars().count() <= TIMER_TITLE {
            return t.clone();
        }
        let cut: String = t.chars().take(TIMER_TITLE).collect();
        cut.trim_end().to_string()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let v = json!({
            "recipe": self.recipe.to_json(), "step": self.step, "listing": self.listing,
            "added": self.added, "timers": self.timers, "opened": self.opened, "touched": self.touched,
        });
        crate::keep::write(path, &v.to_string(), true)
    }

    /// The one kept in the file: None when there is none, or none that can be read, or it is over.
    pub fn load(path: &Path, now: i64) -> Option<Reading> {
        let size = std::fs::metadata(path).ok()?.len();
        if size > 2 * MAX_BYTES as u64 {
            return None;
        }
        let v: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
        let recipe = Recipe::from_event(v.get("recipe")?)?;
        let ingredients = recipe.ingredients.len();
        let r = Reading {
            step: (v.get("step")?.as_u64()? as usize).min(recipe.steps.len()),
            listing: v.get("listing")?.as_bool()?,
            added: (v.get("added")?.as_array()?.iter())
                .filter_map(|i| Some(i.as_u64()? as usize))
                .filter(|i| *i < ingredients)
                .collect(),
            timers: serde_json::from_value(v.get("timers")?.clone()).ok()?,
            opened: v.get("opened")?.as_i64()?,
            touched: v.get("touched")?.as_i64()?,
            recipe,
        };
        (!r.over(now)).then_some(r)
    }
}

/// The recipe of the demos and the tests, from the locale's sample: title, servings, "name=amount|…",
/// "text=minutes|…".
pub fn sample(title: &str, servings: &str, ingredients: &str, steps: &str) -> Recipe {
    let pair = |s: &str| match s.split_once('=') {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (s.to_string(), String::new()),
    };
    Recipe {
        title: title.into(),
        servings: servings.into(),
        ingredients: (ingredients.split('|').map(pair))
            .map(|(name, amount)| Ingredient { name, amount })
            .collect(),
        steps: (steps.split('|').map(pair))
            .map(|(text, m)| RecipeStep {
                text,
                minutes: m.parse().ok(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn risotto() -> Recipe {
        sample(
            "Risotto",
            "4 people",
            "Rice=320 g|Salt",
            "Toast the rice.=2|Add the broth.=16|Serve.",
        )
    }

    /// The event is the contract's; each limit broken throws the whole recipe away.
    #[test]
    fn the_limits_are_checked_again() {
        let good = risotto().to_json();
        assert_eq!(Recipe::from_event(&good), Some(risotto()));
        let bad = |path: &str, v: Value| {
            let mut e = good.clone();
            *e.pointer_mut(path).unwrap() = v;
            assert_eq!(Recipe::from_event(&e), None, "{path}");
        };
        let long = |n: usize| json!("x".repeat(n));
        bad("/title", long(61));
        bad("/title", json!(" "));
        bad("/title", json!("Ri\u{202E}sotto"));
        bad("/servings", long(21));
        bad("/ingredients", json!([]));
        bad("/ingredients", json!(vec![json!({"name": "Salt"}); 31]));
        bad("/ingredients/0/name", long(61));
        bad("/ingredients/0/amount", long(25));
        bad("/steps", json!(vec![json!({"text": "Stir."}); 25]));
        bad("/steps/0/text", long(401));
        bad("/steps/0/text", json!("Stir.\nServe."));
        bad("/steps/0/minutes", json!(0));
        bad("/steps/0/minutes", json!(601));
        let mut e = good.clone();
        e["notes"] = long(MAX_BYTES);
        assert_eq!(Recipe::from_event(&e), None);
    }

    #[test]
    fn next_and_back_stop_at_the_edges() {
        let mut r = Reading::new(risotto(), 0);
        r.back();
        assert_eq!((r.at(), r.begun()), (At::Ingredients, false));
        for want in [
            At::Step(0),
            At::Step(1),
            At::Step(2),
            At::Finished,
            At::Finished,
        ] {
            r.next();
            assert_eq!(r.at(), want);
        }
        assert_eq!(r.number(), 3);
        r.back();
        assert_eq!(r.at(), At::Step(2));
        // The ingredients in the middle: back to the same step.
        r.list();
        assert_eq!((r.at(), r.number()), (At::Ingredients, 3));
        r.next();
        assert_eq!(r.at(), At::Step(2));
        for want in [At::Step(1), At::Step(0), At::Ingredients, At::Ingredients] {
            r.back();
            assert_eq!(r.at(), want);
        }
    }

    #[test]
    fn an_ingredient_is_added_once() {
        let mut r = Reading::new(risotto(), 0);
        assert_eq!(r.add(0).as_deref(), Some("Rice (320 g)"));
        assert_eq!(r.add(1).as_deref(), Some("Salt"));
        assert_eq!((r.add(0), r.add(9)), (None, None));
        assert!(r.added(0) && !r.added(9));
    }

    #[test]
    fn kept_twelve_hours_and_only_if_whole() {
        let dir = std::env::temp_dir().join(format!("hc-recipe-{}", std::process::id()));
        let path = dir.join(FILE);
        let mut r = Reading::new(risotto(), 1000);
        r.next();
        r.next();
        r.add(1);
        r.timer_started(1, "local-3".into());
        r.touch(2000);
        r.save(&path).unwrap();
        assert_eq!(Reading::load(&path, 2000 + KEPT_FOR - 1), Some(r.clone()));
        assert_eq!(Reading::load(&path, 2000 + KEPT_FOR), None);
        // The clock not set yet at start.
        assert_eq!(Reading::load(&path, 0), Some(r));
        // Times nobody could have written: no sum of theirs goes over.
        for touched in [i64::MIN, i64::MAX] {
            let mut far = Reading::new(risotto(), 0);
            far.touch(touched);
            far.save(&path).unwrap();
            let _ = (Reading::load(&path, i64::MAX), Reading::load(&path, -2));
            let _ = far.in_use(i64::MAX);
        }
        // The largest recipe there may be still fits its file.
        let big = Recipe {
            steps: vec![
                RecipeStep {
                    text: "x".repeat(MAX_STEP),
                    minutes: Some(MAX_MINUTES)
                };
                MAX_STEPS
            ],
            ..risotto()
        };
        Reading::new(big, 0).save(&path).unwrap();
        assert!(Reading::load(&path, 0).is_some());
        assert!(std::fs::metadata(&path).unwrap().len() <= MAX_BYTES as u64);
        for broken in ["", "{\"recipe\":", "[]", &"x".repeat(3 * MAX_BYTES)] {
            std::fs::write(&path, broken).unwrap();
            assert_eq!(Reading::load(&path, 0), None);
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(Reading::load(&path, 0), None);
    }

    #[test]
    fn finished_it_goes_sooner_and_unused_its_words_are_free() {
        let mut r = Reading::new(risotto(), 0);
        assert!(r.in_use(IN_USE_FOR - 1) && !r.in_use(IN_USE_FOR));
        assert!(!r.over(IN_USE_FOR));
        for _ in 0..4 {
            r.next();
        }
        assert_eq!(r.at(), At::Finished);
        assert!(!r.over(FINISHED_FOR - 1) && r.over(FINISHED_FOR));
    }

    #[test]
    fn the_same_recipe_again_keeps_its_place() {
        let mut r = Reading::new(risotto(), 0);
        r.next();
        r.next();
        r.add(0);
        let mut same = risotto();
        // The model wrote the ingredients in another order.
        same.ingredients.reverse();
        assert!(r.again(&same, 5));
        assert_eq!(r.at(), At::Step(1));
        assert!(r.added(1) && !r.added(0));
        let mut other = risotto();
        other.steps[0].text = "Toast the rice well.".into();
        assert!(!r.again(&other, 6));
        // Finished: cooked again from the start.
        r.next();
        r.next();
        assert!(!r.again(&same, 7));
    }

    #[test]
    fn a_step_knows_its_timer_by_its_id() {
        let mut r = Reading::new(risotto(), 0);
        r.timer_started(0, "local-0".into());
        r.timer_started(1, "local-1".into());
        assert_eq!((r.timer(1), r.timer(2)), (Some("local-1"), None));
        assert!(!r.timers_left(|_| true));
        assert!(r.timers_left(|id| id == "local-1"));
        assert_eq!((r.timer(0), r.timer(1)), (None, Some("local-1")));
    }

    #[test]
    fn its_timers_have_a_short_name() {
        let mut long = risotto();
        long.title = "Risotto alla milanese con ossobuco".into();
        assert_eq!(Reading::new(long, 0).short_title(), "Risotto alla milanes");
        assert_eq!(Reading::new(risotto(), 0).short_title(), "Risotto");
    }
}
