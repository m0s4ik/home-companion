// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The recipe on the screen, as the core sees it: whether one is open (its reflexes are only for
//! then, else the words go to Home Assistant) and the step to be said. The recipe itself is the
//! screen's (ui/screen/recipe_ui.rs), which goes to another step and asks to have it said.

use super::morning::Line;
use super::*;

/// The voice of a step is waited for so long (a long step takes the cloud a few seconds); then
/// the step is only on the screen, with the done sound.
const SAID_WITHIN: Duration = Duration::from_secs(8);

#[derive(Default)]
pub(super) struct Recipe {
    open: bool,
    /// The step shown has minutes to wait.
    timer: bool,
    saying: Option<Saying>,
    /// The words said last: "repeat" is about them.
    last: String,
}

struct Saying {
    /// None: there is no voice.
    line: Option<Line>,
    until: Instant,
}

impl Core {
    pub(super) fn recipe_state(&mut self, open: bool, timer: bool) {
        (self.recipe.open, self.recipe.timer) = (open, timer);
        if !open {
            self.recipe.saying = None;
            self.recipe.last.clear();
        }
    }

    /// Why the reflex is not the recipe's now: its words are for Home Assistant.
    pub(super) fn not_for_recipe(&self, cmd: &Reflex) -> Option<&'static str> {
        match cmd {
            Reflex::RecipeNext
            | Reflex::RecipeBack
            | Reflex::RecipeTimer
            | Reflex::RecipeIngredients
            | Reflex::RecipeClose
                if !self.recipe.open =>
            {
                Some("no recipe")
            }
            Reflex::RecipeTimer if !self.recipe.timer => Some("no minutes in this step"),
            _ => None,
        }
    }

    /// "Repeat" with a recipe open is the step's, unless something else was said after it.
    pub(super) fn repeats_recipe(&self) -> bool {
        self.recipe.open
            && (self.tape.last(Instant::now())).is_none_or(|a| a.text == self.recipe.last)
    }

    /// The screen shows a step: said, instead of the one being said.
    pub(super) fn recipe_say(&mut self, words: String) {
        self.recipe_quiet();
        if words.trim().is_empty() {
            return;
        }
        self.recipe.last = words.clone();
        let line = self.own_line(words);
        self.recipe.saying = Some(Saying {
            line,
            until: Instant::now() + SAID_WITHIN,
        });
    }

    /// The step being said, or about to be, is not any more.
    pub(super) fn recipe_quiet(&mut self) {
        self.recipe.saying = None;
        let reads = |c: &Conversation| c.trigger == Trigger::Recipe;
        if self.phase == Phase::Speaking && self.conv.as_ref().is_some_and(reads) {
            self.stop_conversation();
        }
    }

    /// A voice that came, if it is the step's.
    pub(super) fn recipe_voice(&mut self, r: &crate::voice::VoiceReply) -> bool {
        let Some(s) = &mut self.recipe.saying else {
            return false;
        };
        let Some(line) = s.line.as_mut().filter(|l| l.voice == r.id) else {
            return false;
        };
        line.speech = r.speech.clone();
        if line.speech.is_none() {
            s.line = None;
        }
        true
    }

    pub(super) fn recipe_deadline(&self) -> Option<Instant> {
        self.recipe.saying.as_ref().map(|s| s.until)
    }

    /// After every event: the step is said as soon as it can be. Whatever else has the speaker (a
    /// question, a bell) goes first, and a step it kept waiting too long stays written.
    pub(super) fn recipe_step(&mut self) {
        let Some(s) = &self.recipe.saying else { return };
        let free = matches!(self.phase, Phase::Home | Phase::Offline)
            && !self.speaker_busy()
            && self.checking.is_none();
        let ready = s.line.as_ref().is_some_and(|l| l.speech.is_some());
        let late = Instant::now() >= s.until || s.line.is_none();
        if free && ready {
            let line = self.recipe.saying.take().and_then(|s| s.line);
            self.say_own(line.into_iter().collect(), Trigger::Recipe);
        } else if late {
            self.recipe.saying = None;
            log::info!(event = "recipe_voice", voiced = false; "no voice for the recipe's step");
            if free {
                self.cue("done");
            }
        }
    }
}
