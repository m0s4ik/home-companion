// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The turns the tools come in: what was asked, what was answered, whether the user asked for it.

use super::*;

impl Turn {
    /// What was heard, for [`crate::aim`].
    pub(super) fn said(self) -> crate::aim::Said {
        crate::aim::Said {
            text: self.text,
            talk: self.talk,
            follows: self.follows,
        }
    }
}

impl Brain {
    /// The turn going on (Home Assistant's transcript, until its answer).
    pub(super) fn open_turn(&self) -> Option<Turn> {
        lock(&self.turns).open.clone()
    }

    /// Whether the sentence the user just said (the open or last turn, within two minutes) has
    /// one of `words`: the writing tools run only then. Nothing heard (Home Assistant's text
    /// chat, a script): allowed, there is nothing to judge by.
    pub(super) fn asked(&self, words: &[&str]) -> bool {
        self.asked_by(|t| asked_in(t, words))
    }

    /// [`Self::asked`] with a test of its own on the user's sentence.
    pub(super) fn asked_by(&self, test: impl Fn(&str) -> bool) -> bool {
        self.asked_in_turn(|t| test(&t.text))
    }

    /// [`Self::asked`], or one of the sentences this one goes on from has them ("remind me to
    /// call Luca", "when?", "tomorrow at nine"). Only for what an answer completes: a reminder,
    /// a list, a note. What is remembered or forgotten is asked for in its own sentence.
    pub(super) fn asked_going_on(&self, words: &[&str]) -> bool {
        self.asked_in_turn(|t| {
            asked_in(&t.text, words) || t.before.iter().any(|s| asked_in(s, words))
        })
    }

    /// The turn is the one in which nobody said a thing ("…": the transcription wrote its own
    /// prompt back). No sentence names a room there, so that this one would be meant.
    pub(super) fn nobody_spoke(&self) -> bool {
        !self.asked_in_turn(|t| t.text.chars().any(char::is_alphanumeric))
    }

    pub(super) fn asked_in_turn(&self, test: impl Fn(&Turn) -> bool) -> bool {
        let t = {
            let t = lock(&self.turns);
            t.open.clone().or_else(|| t.last.clone())
        };
        match t {
            Some(t) if !t.text.is_empty() && self.now_ms() - t.at_ms < TURN_MS => test(&t),
            _ => true,
        }
    }

    /// Home Assistant's transcript of the body's conversation `id` (`turn`): it becomes the
    /// open turn, which the model's tool calls belong to. With `answers` = the id of a question
    /// still open, the whole sentence is weighed with the yes/no words of the grammar: a
    /// clear yes or no answers it (via voice_ha); anything else does not.
    pub fn turn(&self, id: u64, text: &str, answers: Option<i64>) {
        self.turn_on(id, text, answers, answers.is_some());
    }

    /// [`Self::turn`]; `follows`: the microphone opened by itself after the last answer (a
    /// question of his, conversation mode), so the user goes on from the turn before.
    pub fn turn_on(&self, id: u64, text: &str, answers: Option<i64>, follows: bool) {
        let text = sanitize(text, 500);
        let at_ms = self.now_ms();
        {
            let mut t = lock(&self.turns);
            t.seq += 1;
            let before = match &t.last {
                Some(l) if follows && at_ms - l.at_ms < TURN_MS => std::iter::once(&l.text)
                    .chain(&l.before)
                    .take(TURNS_BEFORE)
                    .cloned()
                    .collect(),
                _ => Vec::new(),
            };
            let talk = match &t.last {
                Some(l) if at_ms - l.at_ms < TURN_MS => [(true, &l.answer), (false, &l.text)]
                    .into_iter()
                    .filter(|(_, s)| !s.is_empty())
                    .map(|(his, s)| (his, s.clone()))
                    .chain(l.talk.iter().cloned())
                    .take(2 * TURNS_BEFORE)
                    .collect(),
                _ => Vec::new(),
            };
            let turn = Turn {
                seq: t.seq,
                id,
                text: text.clone(),
                before,
                talk,
                follows,
                answer: String::new(),
                answers,
                at_ms,
                tools: Vec::new(),
                direct: Vec::new(),
            };
            t.open = Some(turn.clone());
            t.last = Some(turn);
        }
        let Some(q) = answers else { return };
        let open = lock(&self.questions)
            .live
            .as_ref()
            .filter(|x| x.id == q && x.state.answerable())
            .map(|x| x.then.cancels());
        let Some(cancels) = open else { return };
        match self.answer_words(cancels).classify(&text) {
            Some(yes) => {
                let _ = self.answer(q, yes, Via::VoiceHa);
            }
            None => {
                log::info!(event = "brain_gate", gate = "not_an_answer"; "turn {id} does not answer question {q}")
            }
        }
    }

    /// Home Assistant's answer to the turn `id` (`turn.end`): the exchange is kept for the
    /// memory and the turn closes. Another turn's end changes nothing.
    pub fn turn_end(&self, id: u64, said: &str) {
        let turn = {
            let mut t = lock(&self.turns);
            if t.open.as_ref().is_some_and(|o| o.id == id) {
                t.open.take()
            } else {
                None
            }
        };
        let Some(turn) = turn else { return };
        let answer = sanitize(said, 1000);
        if let Some(last) = lock(&self.turns)
            .last
            .as_mut()
            .filter(|l| l.seq == turn.seq)
        {
            last.answer = answer.clone();
        }
        if !self.memory_on() {
            return;
        }
        if answer.is_empty() || turn.text.is_empty() || self.now_ms() - turn.at_ms > TURN_MS {
            return;
        }
        let at = turn.at_ms / 1000;
        let gap = self.cfg.memory.session_gap_minutes as i64 * 60;
        let m = self.mem();
        let session = m.session(gap, at).unwrap_or(0);
        if let Err(e) = m.add_exchange(
            session,
            at,
            &turn.text,
            &answer,
            "home_assistant",
            &turn.tools.join(","),
            0,
            (0, 0),
        ) {
            log::warn!(event = "brain_memory"; "exchange not saved: {e}");
        }
        // "Remember that…" and the agent did not call remember: the end of the conversation
        // stores it.
        // Only when nothing else served the request: "ricordati di spegnere il forno" with
        // schedule is a reminder, not a fact.
        if collect::asks_to_remember(&turn.text)
            && !turn.tools.contains(&"remember")
            && !turn.tools.iter().any(|t| collect::is_action_tool(t))
        {
            let said: String = turn.text.chars().take(300).collect();
            let _ = m.set_meta(&format!("explicit_{session}"), &said);
        }
    }

    /// Deprecated (`heard`): a turn with an id of the brain's own that answers nothing.
    pub fn heard(&self, text: &str) {
        if sanitize(text, 500).trim().is_empty() {
            return;
        }
        let id = LEGACY_TURN | (self.now_ms() as u64 & !LEGACY_TURN);
        self.turn(id, text, None);
    }

    /// Deprecated (`said`): the end of the open turn.
    pub fn said(&self, text: &str) {
        if let Some(t) = self.open_turn() {
            self.turn_end(t.id, text);
        }
    }

    /// The yes/no words of the character's grammar in the language in use (read again when
    /// the language changes); a minimum of them when the file is missing. `cancels`: for the
    /// question whether to cancel something.
    pub(super) fn answer_words(&self, cancels: bool) -> Arc<AnswerWords> {
        let lang = self.language();
        let short = lang.split(['-', '_']).next().unwrap_or("it").to_string();
        let mut cache = lock(&self.answer_words);
        if let Some((l, w)) = cache.as_ref()
            && *l == short
        {
            return w[usize::from(cancels)].clone();
        }
        let path = Path::new(&self.cfg.character_dir).join(format!("grammar/{short}.toml"));
        let file = std::fs::read_to_string(&path).map_err(|e| e.to_string());
        let words = [false, true].map(|cancels| {
            let words = file
                .as_deref()
                .map_err(String::from)
                .and_then(|t| reflex::grammar::answer_words(t, cancels))
                .unwrap_or_else(|e| {
                    log::warn!(event = "brain_answer_words"; "{}: {e}; the built-in minimum", path.display());
                    AnswerWords::minimum()
                });
            Arc::new(words)
        });
        let w = words[usize::from(cancels)].clone();
        *cache = Some((short, words));
        w
    }
}
