// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The recipe on the screen, as the core sees it: whether one is open (its reflexes are only for
//! then, else the words go to Home Assistant) and the step to be said. The recipe itself is the
//! screen's (ui/screen/recipe_ui.rs), which goes to another step and asks to have it said.

use super::morning::Line;
use super::*;

/// The voice is asked for once the page has stood still so long: who goes through the steps with
/// one tap after the other does not have each of them made.
const SETTLED: Duration = Duration::from_millis(600);
/// No voice, known within so long from its asking: the done sound says that it was heard. Later
/// it would be a sound for nothing.
const CUE_WITHIN: Duration = Duration::from_secs(8);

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
    words: String,
    step: bool,
    /// When it is asked of the voice.
    at: Instant,
    voice: Voice,
    /// The conversations so far: one that began after it has the word.
    talks: u64,
}

enum Voice {
    ToAsk,
    /// Asked, and then come.
    Asked(Line),
    Missing,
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
            // "Avanti" may be a yes to it.
            Reflex::RecipeNext if self.question.is_some() => Some("a question waits"),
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
    pub(super) fn recipe_say(&mut self, words: String, step: bool) {
        self.recipe_quiet();
        if words.trim().is_empty() {
            return;
        }
        self.recipe.last = words.clone();
        // Said a moment ago ("repeat"): the voice is still here.
        let again = (self.tape.last(Instant::now()))
            .filter(|a| a.text == words && a.duration() < crate::repeat::MAX_AUDIO);
        let voice = match again {
            Some(a) => Voice::Asked(Line {
                voice: u64::MAX,
                words: words.clone(),
                speech: Some(crate::voice::Speech {
                    format: a.format,
                    pcm: a.pcm.clone(),
                }),
            }),
            None => Voice::ToAsk,
        };
        self.recipe.saying = Some(Saying {
            words,
            step,
            at: Instant::now() + SETTLED,
            voice,
            talks: self.next_id,
        });
    }

    /// The step being said, or about to be, is not any more.
    pub(super) fn recipe_quiet(&mut self) {
        self.recipe.saying = None;
        if self.reads_recipe() {
            self.stop_conversation();
        }
    }

    fn reads_recipe(&self) -> bool {
        let reads = |c: &Conversation| c.trigger == Trigger::Recipe;
        self.phase == Phase::Speaking && self.conv.as_ref().is_some_and(reads)
    }

    /// A timer or an alarm is over: it does not wait for the end of a step, which stays written.
    pub(super) fn recipe_gives_way(&mut self) -> bool {
        let reads = self.reads_recipe();
        if reads {
            log::info!(event = "recipe_voice", cut = true; "the step gives way to what rings");
            self.recipe_quiet();
        }
        reads
    }

    /// A voice that came, if it is the step's.
    pub(super) fn recipe_voice(&mut self, r: &crate::voice::VoiceReply) -> bool {
        let Some(s) = &mut self.recipe.saying else {
            return false;
        };
        let Voice::Asked(line) = &mut s.voice else {
            return false;
        };
        if line.voice != r.id {
            return false;
        }
        line.speech = r.speech.clone();
        if line.speech.is_none() {
            s.voice = Voice::Missing;
        }
        true
    }

    pub(super) fn recipe_deadline(&self) -> Option<Instant> {
        let s = self.recipe.saying.as_ref()?;
        matches!(s.voice, Voice::ToAsk).then_some(s.at)
    }

    /// After every event: the step is said as soon as it can be, also late, for it is still the
    /// one on the page. What rings, or a conversation begun meanwhile, leaves it written.
    pub(super) fn recipe_step(&mut self) {
        let Some(s) = &mut self.recipe.saying else {
            return;
        };
        // The microphone opened again by itself after an answer: nobody began anything.
        if (self.conv.as_ref()).is_some_and(|c| c.trigger == Trigger::FollowUp) {
            s.talks = self.next_id;
        }
        if self.next_id != s.talks || self.phase == Phase::Ringing {
            self.recipe.saying = None;
            return;
        }
        if matches!(s.voice, Voice::ToAsk) && Instant::now() >= s.at {
            let (words, keep) = (s.words.clone(), !s.step);
            let line = self.own_line(words, keep);
            if let Some(s) = &mut self.recipe.saying {
                s.voice = line.map_or(Voice::Missing, Voice::Asked);
            }
        }
        let free = matches!(self.phase, Phase::Home | Phase::Offline)
            && !self.speaker_busy()
            && self.checking.is_none();
        let Some(s) = self.recipe.saying.take_if(|s| match &s.voice {
            Voice::ToAsk => false,
            Voice::Asked(l) => free && l.speech.is_some(),
            Voice::Missing => true,
        }) else {
            return;
        };
        match s.voice {
            Voice::Asked(line) => self.say_own(vec![line], Trigger::Recipe),
            _ => {
                log::info!(event = "recipe_voice", voiced = false; "no voice for the recipe's step");
                if free && s.at.elapsed() < CUE_WITHIN {
                    self.cue("done");
                }
            }
        }
    }
}
