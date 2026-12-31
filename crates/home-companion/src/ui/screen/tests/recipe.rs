// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The recipe's page, its card and what they tell the core.

use std::sync::mpsc::Receiver;

use super::*;
use crate::core::RecipeDo;
use crate::ui::recipe::{Asked, FILE, Reading, Recipe, sample};
use crate::ui::screen::recipe_ui::{PAGE, RECIPE_LIT};

type Shown = Rc<Ui<crate::ui::sw::CompanionWindow>>;

fn risotto() -> Recipe {
    sample(
        "Risotto",
        "4 people",
        "Rice=320 g|Salt",
        "Toast the rice.|Add the broth.=16|Serve.",
    )
}

/// What the core was told of the recipe since the last time.
fn told(rx: &Receiver<CoreEvent>) -> Vec<UiEvent> {
    rx.try_iter()
        .filter_map(|e| match e {
            CoreEvent::Ui(
                e @ (UiEvent::RecipeSay { .. }
                | UiEvent::RecipeQuiet
                | UiEvent::RecipeState { .. }
                | UiEvent::RecipeTimer { .. }
                | UiEvent::TimerStart(..)),
            ) => Some(e),
            _ => None,
        })
        .collect()
}

const QUIET: UiEvent = UiEvent::RecipeQuiet;

/// A step, said and then forgotten by the voice's cache.
fn say(s: &str) -> UiEvent {
    UiEvent::RecipeSay {
        words: s.into(),
        step: true,
    }
}

/// A phrase of the character's.
fn phrase(s: &str) -> UiEvent {
    UiEvent::RecipeSay {
        words: s.into(),
        step: false,
    }
}

fn touch(ui: &Shown, action: &str) {
    ui.screen.recipe().invoke_recipe_action(action.into());
}

fn count(ui: &Shown) -> String {
    ui.screen.recipe().get_count().into()
}

fn opened(name: &str) -> (Shown, PathBuf, Receiver<CoreEvent>) {
    let (ui, dir, rx) = headless_ui_rx(name);
    ui.apply(UiCommand::View(Phase::Home));
    ui.recipe_event(Asked::Show(risotto()));
    let _ = told(&rx);
    (ui, dir, rx)
}

#[test]
fn the_event_opens_the_page_and_each_step_is_said() {
    let (ui, dir, rx) = headless_ui_rx("recipe-steps");
    ui.apply(UiCommand::View(Phase::Home));
    ui.recipe_event(Asked::Show(risotto()));
    assert_eq!(ui.screen.get_page(), PAGE);
    assert_eq!(ui.screen.recipe().get_view(), "ingredients");
    let open = |timer| UiEvent::RecipeState { open: true, timer };
    assert_eq!(told(&rx), [QUIET, open(false)]);
    touch(&ui, "next");
    assert_eq!(told(&rx), [say("Toast the rice.")]);
    assert_eq!(count(&ui), "Step 1 of 3");
    // By voice the same.
    ui.apply(UiCommand::Recipe(RecipeDo::Next));
    assert_eq!(told(&rx), [open(true), say("Add the broth.")]);
    ui.apply(UiCommand::Recipe(RecipeDo::Repeat));
    assert_eq!(told(&rx), [say("Add the broth.")]);
    touch(&ui, "next");
    assert!(ui.screen.recipe().get_last());
    touch(&ui, "next");
    assert_eq!(ui.screen.recipe().get_view(), "finished");
    let end = "That was the last step: it is ready. Enjoy your meal!";
    assert_eq!(told(&rx), [open(false), say("Serve."), phrase(end)]);
    // Before the first step there are the ingredients: shown, and by voice not in silence.
    for _ in 0..3 {
        touch(&ui, "back");
    }
    let _ = told(&rx);
    ui.apply(UiCommand::Recipe(RecipeDo::Back));
    assert_eq!(ui.screen.recipe().get_view(), "ingredients");
    let here = "Here are the ingredients. Say \"next step\" to go on.";
    assert_eq!(told(&rx), [QUIET, phrase(here)]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_ingredient_goes_on_the_first_list_once() {
    let (ui, dir, _rx) = opened("recipe-buy");
    let (tx, hub) = std::sync::mpsc::channel();
    *ui.hub_tx.borrow_mut() = Some(tx);
    // No list: nothing to tap.
    assert!(!ui.screen.recipe().get_can_add());
    ui.screen.recipe().invoke_ingredient_tapped(0);
    assert!(hub.try_recv().is_err());
    let list = |e: &str| ShopList {
        entity: e.into(),
        name: e.into(),
        items: Vec::new(),
    };
    ui.desk.borrow_mut().shopping = Some(vec![list("todo.food"), list("todo.other")]);
    ui.render_recipe();
    assert!(ui.screen.recipe().get_can_add());
    for i in [0, 0, 7] {
        ui.screen.recipe().invoke_ingredient_tapped(i);
    }
    let sent: Vec<HubCmd> = hub.try_iter().collect();
    assert!(
        matches!(&sent[..], [HubCmd::Add { list, text }]
            if list == "todo.food" && text == "Rice (320 g)"),
        "{}",
        sent.len()
    );
    // Which list, when there are more.
    let about = ui.screen.recipe().get_about();
    assert_eq!(
        about,
        "4 people · tap what you are missing: it goes on \"todo.food\""
    );
    let ticked = slint::Model::row_data(&ui.screen.recipe().get_rows(), 0);
    assert!(ticked.is_some_and(|r| r.added));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_timer_of_a_step() {
    let (ui, dir, rx) = opened("recipe-timer");
    touch(&ui, "next");
    // Nothing to wait for in this one.
    touch(&ui, "timer");
    assert_eq!(told(&rx), [say("Toast the rice.")]);
    touch(&ui, "next");
    assert_eq!(ui.screen.recipe().get_timer(), "Timer 16 min");
    let _ = told(&rx);
    touch(&ui, "timer");
    let name = "Risotto, step 2";
    let start = UiEvent::RecipeTimer {
        step: 1,
        seconds: 16 * 60,
        name: name.into(),
    };
    assert_eq!(told(&rx), [start]);
    // Again before the core answered: one timer only.
    ui.apply(UiCommand::Recipe(RecipeDo::Timer));
    assert_eq!(told(&rx), [phrase("Timer for 16 minutes started.")]);
    let row = |id: &str, left: &str| TimerView {
        id: id.into(),
        name: name.into(),
        left: left.into(),
        fraction: 1.0,
        paused: false,
        due_unix: 0.0,
    };
    // One of the same name that is not its own.
    ui.apply(UiCommand::Timers(vec![row("local-7", "15:59")]));
    assert!(!ui.screen.recipe().get_timer_runs());
    ui.apply(UiCommand::RecipeTimer {
        step: 1,
        id: "local-0".into(),
    });
    ui.apply(UiCommand::Timers(vec![row("local-0", "15:59")]));
    assert_eq!(ui.screen.recipe().get_timer(), "15:59");
    assert!(ui.screen.recipe().get_timer_runs());
    ui.apply(UiCommand::Recipe(RecipeDo::Timer));
    assert_eq!(told(&rx), [phrase("Risotto, step 2: 15:59 left.")]);
    // The id is in the file: after a restart it is still this step's.
    let kept = Reading::load(&dir.join(FILE), now_unix() as i64).unwrap();
    assert_eq!(kept.timer(1), Some("local-0"));
    // On another page the seconds go by without a word to it.
    touch(&ui, "timer");
    assert_eq!(ui.screen.get_page(), "timers");
    ui.on_page("timers");
    assert_eq!(told(&rx), [QUIET]);
    ui.apply(UiCommand::Timers(vec![row("local-0", "15:58")]));
    assert_eq!(ui.screen.recipe().get_timer(), "15:59");
    ui.screen.set_page(PAGE);
    ui.on_page(PAGE);
    assert_eq!(ui.screen.recipe().get_timer(), "15:58");
    // Over: the id may go to another timer, which is not the step's.
    ui.apply(UiCommand::Timers(vec![]));
    ui.apply(UiCommand::Timers(vec![row("local-0", "03:00")]));
    assert_eq!(ui.screen.recipe().get_timer(), "Timer 16 min");
    let _ = std::fs::remove_dir_all(dir);
}

/// The brain's own "next" and "back" (words the reflexes do not know, other languages), and the
/// same recipe sent again.
#[test]
fn the_brain_turns_the_page() {
    let (ui, dir, rx) = opened("recipe-brain");
    ui.recipe_event(Asked::Next);
    ui.recipe_event(Asked::Next);
    assert_eq!(count(&ui), "Step 2 of 3");
    ui.recipe_event(Asked::Back);
    assert_eq!(count(&ui), "Step 1 of 3");
    touch(&ui, "next");
    ui.recipe_event(Asked::Show(risotto()));
    assert_eq!(count(&ui), "Step 2 of 3");
    assert_eq!(ui.screen.recipe().get_view(), "step");
    ui.recipe_event(Asked::Close);
    let _ = told(&rx);
    // None open: nothing.
    ui.recipe_event(Asked::Next);
    assert_eq!(
        (ui.screen.get_page().as_str(), told(&rx).len()),
        ("home", 0)
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Its words are for the AI again two hours after the last use, unless the page is there; the
/// card stays. Finished: not a bright page, and gone in ten minutes.
#[test]
fn its_words_and_its_end() {
    let (ui, dir, rx) = opened("recipe-in-use");
    let open = |open| UiEvent::RecipeState { open, timer: false };
    let start = now_unix();
    ui.time_for_tests.set(Some(start));
    touch(&ui, "next");
    ui.screen.set_page("home");
    ui.on_page("home");
    let _ = told(&rx);
    ui.time_for_tests.set(Some(start + 2.0 * 3600.0 + 5.0));
    ui.tick_clock();
    assert_eq!(told(&rx), [open(false)]);
    assert!(ui.recipe_card().is_some());
    ui.screen.set_page(PAGE);
    ui.on_page(PAGE);
    assert_eq!(told(&rx), [open(true)]);
    for _ in 0..3 {
        touch(&ui, "next");
    }
    assert_eq!(ui.screen.recipe().get_view(), "finished");
    assert!(!ui.recipe_lit(Instant::now()));
    ui.time_for_tests.set(Some(start + 2.0 * 3600.0 + 700.0));
    ui.tick_clock();
    assert!(ui.recipe_card().is_none() && !dir.join(FILE).exists());
    let _ = std::fs::remove_dir_all(dir);
}

/// A question in the middle: the same step after it, and nothing said again. The step being read
/// keeps its page; a conversation takes the desk.
#[test]
fn a_conversation_leaves_it_where_it_was() {
    let (ui, dir, rx) = opened("recipe-talk");
    touch(&ui, "next");
    touch(&ui, "next");
    let _ = told(&rx);
    ui.apply(UiCommand::Recipe(RecipeDo::Reading));
    ui.apply(UiCommand::View(Phase::Speaking));
    assert!(ui.screen.app().get_reading() && ui.screen.app().get_desk());
    ui.apply(UiCommand::View(Phase::Home));
    assert!(!ui.screen.app().get_reading());
    for p in [Phase::Listening, Phase::Thinking, Phase::Speaking] {
        ui.apply(UiCommand::View(p));
        assert!(ui.screen.app().get_conversation(), "{p:?}");
    }
    ui.apply(UiCommand::Answer("A long answer. ".repeat(20)));
    ui.apply(UiCommand::View(Phase::Home));
    assert!(ui.screen.app().get_desk());
    assert_eq!(
        (ui.screen.get_page().as_str(), count(&ui)),
        (PAGE, "Step 2 of 3".into())
    );
    assert_eq!(told(&rx), []);
    // Another page: the step being said stops, or the one whose voice is still to come.
    ui.screen.set_page("home");
    ui.on_page("home");
    assert_eq!(told(&rx), [QUIET]);
    let _ = std::fs::remove_dir_all(dir);
}

/// The page left alone stays, and bright, also at night; two hours later it goes home.
#[test]
fn it_stays_and_stays_bright() {
    let (ui, dir, _rx) = opened("recipe-lit");
    let bright = ui.opts.screen.levels.active;
    let ago = |d: Duration| Instant::now().checked_sub(d);
    let Some(hour) = ago(Duration::from_secs(3600)) else {
        return; // a machine just started
    };
    ui.motion.borrow_mut().awake = Awake::new(0.0);
    ui.hour_for_tests.set(Some(2));
    ui.desk.borrow_mut().touched = Some(hour);
    ui.tick_clock();
    ui.step();
    assert_eq!(ui.screen.get_page(), PAGE);
    assert!(ui.recipe_lit(Instant::now()));
    let shown = ui.fade.get().map(|f| f.to).or(ui.backlight_level());
    assert_eq!(shown, Some(bright));
    if let Some(long) = ago(RECIPE_LIT) {
        ui.desk.borrow_mut().touched = Some(long);
        ui.tick_clock();
        assert_eq!(ui.screen.get_page(), "home");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn after_a_restart_there_is_its_card() {
    let mut r = Reading::new(risotto(), now_unix() as i64);
    r.next();
    r.next();
    let (ui, dir, rx) = headless_ui_with("recipe-restart", true, |dir| {
        r.save(&dir.join(FILE)).unwrap();
    });
    assert_eq!(ui.screen.get_page(), "home");
    assert_eq!(
        ui.recipe_card(),
        Some(("Recipe: Risotto".into(), "Step 2 of 3".into()))
    );
    assert!(ui.card_kinds.borrow().contains(&"recipe"));
    assert_eq!(ui.screen.recipe().get_tile(), "Step 2 of 3 · Risotto");
    let state = UiEvent::RecipeState {
        open: true,
        timer: true,
    };
    assert_eq!(told(&rx), [state]);
    // "Next" from the home opens the page.
    ui.apply(UiCommand::Recipe(RecipeDo::Next));
    assert_eq!(
        (ui.screen.get_page().as_str(), count(&ui)),
        (PAGE, "Step 3 of 3".into())
    );
    // Hours later it goes by itself.
    ui.time_for_tests.set(Some(now_unix() + 13.0 * 3600.0));
    ui.tick_clock();
    assert_eq!(ui.screen.recipe().get_tile(), "");
    assert!(ui.recipe_card().is_none() && !dir.join(FILE).exists());
    assert_eq!(ui.screen.get_page(), "home");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn closed_and_taken_back() {
    let (ui, dir, rx) = opened("recipe-close");
    touch(&ui, "next");
    let _ = told(&rx);
    assert!(dir.join(FILE).exists());
    ui.apply(UiCommand::Recipe(RecipeDo::Close));
    assert_eq!(ui.screen.get_page(), "home");
    assert!(!dir.join(FILE).exists());
    let closed = UiEvent::RecipeState {
        open: false,
        timer: false,
    };
    assert_eq!(told(&rx), [QUIET, closed]);
    assert_eq!(ui.screen.timers().get_undo_text(), "Recipe closed");
    ui.screen.timers().invoke_undo_clicked();
    assert_eq!(
        (ui.screen.get_page().as_str(), count(&ui)),
        (PAGE, "Step 1 of 3".into())
    );
    assert!(dir.join(FILE).exists());
    // A new one while the last is waiting for its Undo: no way back over it.
    touch(&ui, "close");
    ui.recipe_event(Asked::Show(risotto()));
    assert_eq!(ui.screen.timers().get_undo_text(), "");
    // Closed by the model.
    ui.recipe_event(Asked::Close);
    assert_eq!(ui.screen.get_page(), "home");
    let _ = std::fs::remove_dir_all(dir);
}

/// The samples of the screenshots are within the limits too, the long step nearly at its own.
#[test]
fn the_samples_are_recipes() {
    for lang in ["en", "it"] {
        let l = locale::load(&locale::repo_locales(), lang).unwrap();
        let long = l.sample("recipe_long").chars().count();
        assert!((380..=400).contains(&long), "{lang}: {long}");
        let s = |k| l.sample(k);
        let r = sample(
            s("recipe_title"),
            s("recipe_servings"),
            s("recipe_items"),
            s("recipe_steps"),
        );
        assert_eq!((r.ingredients.len(), r.steps.len()), (10, 8));
        assert!(r.steps.iter().all(|s| s.text.chars().count() <= 400));
    }
}
