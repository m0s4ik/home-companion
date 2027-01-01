// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The `recipe` tool: the model writes a recipe, the device shows it one step at a time and reads
//! the steps aloud. The text is a model's: what is over a limit is refused with the limit, never
//! cut (half a step is worse than none), and the body checks the same limits again.

use serde_json::{Value, json};

use super::{Brain, NOBODY_SPOKE};
use crate::events;
use crate::house::Lang;
use crate::safety::sanitize;

pub const MAX_TITLE: usize = 60;
pub const MAX_SERVINGS: usize = 20;
pub const MAX_INGREDIENTS: usize = 30;
pub const MAX_NAME: usize = 60;
pub const MAX_AMOUNT: usize = 24;
pub const MAX_STEPS: usize = 24;
pub const MAX_STEP: usize = 400;
pub const MAX_MINUTES: i64 = 600;
/// The arguments of one call, as JSON.
pub const MAX_BYTES: usize = 16 * 1024;

impl Brain {
    /// The `recipe` tool: a new recipe on the screen, another step of the one there, or it closed.
    /// Which step it is at is the screen's: with no recipe open, `next` and `back` do nothing there.
    pub(super) fn recipe(&self, args: &Value) -> Result<Value, String> {
        if args.to_string().len() > MAX_BYTES {
            return Err(format!(
                "the recipe is too long: at most {} KB in all. Shorten it and call again",
                MAX_BYTES / 1024
            ));
        }
        let (event, answer) = match args.get("action").and_then(Value::as_str) {
            Some("close") => (events::recipe_close(), json!({"closed": true})),
            Some("show") if self.nobody_spoke() => return Err(NOBODY_SPOKE.into()),
            Some("show") => {
                let r = clean(args)?;
                let steps = r["steps"].as_array().map_or(0, Vec::len);
                let say = Lang::of(&self.language()).recipe_shown();
                (
                    events::recipe_show(r),
                    json!({"shown": true, "steps": steps, "say": say}),
                )
            }
            Some("next" | "back") if self.nobody_spoke() => return Err(NOBODY_SPOKE.into()),
            Some(go @ ("next" | "back")) => {
                let say = Lang::of(&self.language()).recipe_step();
                (events::recipe_go(go), json!({"done": true, "say": say}))
            }
            _ => return Err("action: show, next, back or close".into()),
        };
        match self.hub.get() {
            Some(h) if h.subscribers() > 0 => {
                h.broadcast(&[event]);
                log::info!(event = "recipe"; "recipe: {}", answer);
                Ok(answer)
            }
            _ => Err("the device's screen is not connected: nothing was shown".into()),
        }
    }
}

/// One line of text as the screen shows it: no invisible characters, line breaks or Markdown.
/// Over `max` characters it is an error that names `what`.
fn text(v: Option<&Value>, what: &str, max: usize) -> Result<String, String> {
    let raw = match v {
        None | Some(Value::Null) => return Ok(String::new()),
        // "servings": 4, "amount": 2: a number is as good as its digits.
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(_) => return Err(format!("{what}: a text")),
    };
    let plain: String = sanitize(&raw, usize::MAX)
        .chars()
        .filter(|c| !matches!(c, '*' | '#' | '_' | '`'))
        .collect();
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    match plain.chars().count() {
        n if n > max => Err(format!(
            "{what}: {n} characters, at most {max}. Shorten it and call again"
        )),
        _ => Ok(plain),
    }
}

fn needed(v: Option<&Value>, what: &str, max: usize) -> Result<String, String> {
    match text(v, what, max)? {
        t if t.is_empty() => Err(format!("{what}: missing")),
        t => Ok(t),
    }
}

fn list<'a>(args: &'a Value, key: &str, max: usize) -> Result<&'a [Value], String> {
    match args.get(key).and_then(Value::as_array) {
        Some(l) if l.is_empty() || l.len() > max => {
            Err(format!("{key}: {} given, from 1 to {max}", l.len()))
        }
        Some(l) => Ok(l),
        None => Err(format!("{key}: a list, from 1 to {max}")),
    }
}

/// The recipe as the event carries it, or what is wrong with it for the model to put right.
fn clean(args: &Value) -> Result<Value, String> {
    let mut out = json!({"title": needed(args.get("title"), "title", MAX_TITLE)?});
    let servings = text(args.get("servings"), "servings", MAX_SERVINGS)?;
    if !servings.is_empty() {
        out["servings"] = json!(servings);
    }
    let mut ingredients = Vec::new();
    for (i, v) in list(args, "ingredients", MAX_INGREDIENTS)?
        .iter()
        .enumerate()
    {
        let what = format!("ingredient {}", i + 1);
        let mut one = json!({"name": needed(v.get("name"), &format!("{what}, name"), MAX_NAME)?});
        let amount = text(v.get("amount"), &format!("{what}, amount"), MAX_AMOUNT)?;
        if !amount.is_empty() {
            one["amount"] = json!(amount);
        }
        ingredients.push(one);
    }
    let mut steps = Vec::new();
    for (i, v) in list(args, "steps", MAX_STEPS)?.iter().enumerate() {
        let what = format!("step {}", i + 1);
        let mut one = json!({"text": needed(v.get("text"), &format!("{what}, text"), MAX_STEP)?});
        // Asked of every step, 0 for none: left to choose, the models leave it out of them all.
        match v.get("minutes") {
            None | Some(Value::Null) => {}
            Some(m) => match m.as_i64() {
                Some(0) => {}
                Some(m) if (1..=MAX_MINUTES).contains(&m) => one["minutes"] = json!(m),
                _ => {
                    return Err(format!(
                        "{what}, minutes: a whole number up to {MAX_MINUTES}, 0 for none"
                    ));
                }
            },
        }
        steps.push(one);
    }
    out["ingredients"] = json!(ingredients);
    out["steps"] = json!(steps);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recipe() -> Value {
        json!({"action": "show", "title": "Risotto", "servings": "4 people",
               "ingredients": [{"name": "Rice", "amount": "320 g"}, {"name": "Salt"}],
               "steps": [{"text": "Toast the rice.", "minutes": 2}, {"text": "Serve."}]})
    }

    fn refused(change: impl Fn(&mut Value), says: &str) {
        let mut r = recipe();
        change(&mut r);
        let e = clean(&r).unwrap_err();
        assert!(e.contains(says), "{e}");
    }

    #[test]
    fn a_good_one_passes_as_it_is() {
        let mut want = recipe();
        want.as_object_mut().unwrap().remove("action");
        assert_eq!(clean(&recipe()).unwrap(), want);
        // 0 minutes are no timer, as none.
        let mut zero = recipe();
        zero["steps"][1]["minutes"] = json!(0);
        assert_eq!(clean(&zero).unwrap(), want);
    }

    #[test]
    fn each_limit_is_told_and_nothing_is_cut() {
        refused(|r| r["title"] = json!("x".repeat(61)), "at most 60");
        refused(|r| r["title"] = json!(" "), "title: missing");
        refused(|r| r["servings"] = json!("x".repeat(21)), "at most 20");
        let many = |n: usize, v: Value| json!(vec![v; n]);
        let one = json!({"name": "Salt"});
        refused(|r| r["ingredients"] = many(31, one.clone()), "from 1 to 30");
        refused(|r| r["ingredients"] = json!([]), "from 1 to 30");
        refused(
            |r| r["ingredients"][1]["name"] = json!("x".repeat(61)),
            "ingredient 2, name",
        );
        refused(
            |r| r["ingredients"][0]["amount"] = json!("x".repeat(25)),
            "at most 24",
        );
        let one = json!({"text": "Stir."});
        refused(|r| r["steps"] = many(25, one.clone()), "from 1 to 24");
        refused(|r| r["steps"] = json!("Stir."), "from 1 to 24");
        refused(
            |r| r["steps"][1]["text"] = json!("x".repeat(401)),
            "step 2, text: 401",
        );
        for bad in [json!(-1), json!(601), json!(1.5), json!("ten")] {
            refused(
                |r| r["steps"][0]["minutes"] = bad.clone(),
                "up to 600, 0 for none",
            );
        }
        // Exactly at the limits it passes.
        let mut r = recipe();
        r["title"] = json!("x".repeat(60));
        r["ingredients"] = many(
            30,
            json!({"name": "x".repeat(60), "amount": "x".repeat(24)}),
        );
        r["steps"] = many(24, json!({"text": "è".repeat(400), "minutes": 600}));
        assert!(clean(&r).is_ok());
    }

    #[test]
    fn the_answer_is_in_the_users_language() {
        let say = |code| Lang::of(code).recipe_shown();
        assert!(say("it").contains("«avanti»"));
        assert!(say("en-GB").contains("\"next step\""));
        assert_eq!(say("fr"), say("en"));
    }

    #[test]
    fn hidden_characters_and_markdown_go() {
        let mut r = recipe();
        r["steps"][0]["text"] = json!("**Toast**\n\tthe `rice`\u{200B}\u{E0041} #1_");
        r["servings"] = json!(4);
        let c = clean(&r).unwrap();
        assert_eq!(c["steps"][0]["text"], "Toast the rice 1");
        assert_eq!(c["servings"], "4");
        // A step of marks alone is an empty one.
        r["steps"][0]["text"] = json!("***");
        assert!(clean(&r).unwrap_err().contains("step 1, text: missing"));
    }
}
