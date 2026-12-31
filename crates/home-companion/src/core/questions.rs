// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The brain's yes or no questions: said aloud, listened to, answered, closed.

use super::*;

impl Core {
    /// The brain's question `id` is on the screen. While the character works on the request
    /// that asked it (thinking, or saying it), the spoken question is dropped (the screen shows
    /// it) and the microphone opens at once for "sì" or "no": a new conversation answering
    /// `id`. Any other time (home, a bell, an announcement) only the pop-up. One that needs the
    /// PIN is said, and then nothing listens.
    pub(super) fn on_question(&mut self, id: i64, text: String, pin: bool, cancels: bool) {
        if self.question == Some(id) {
            // The brain's replay after a new subscription.
            return;
        }
        self.question = Some(id);
        self.question_text = text;
        self.question_pin = pin;
        self.question_cancels = cancels;
        self.refresh_stop_listening();
        if let Some(r) = &mut self.run {
            let now = Instant::now();
            r.asked_at = Some(now);
            r.last_heard = now;
        }
        let asked_here = self
            .conv
            .as_ref()
            .is_some_and(|c| c.trigger != Trigger::Announcement);
        if !asked_here || !matches!(self.phase, Phase::Thinking | Phase::Speaking) {
            log::info!(event = "question", id = id, listening = false, phase = self.phase.name(); "question {id} on the screen");
            return;
        }
        match self.phase {
            Phase::Thinking => {
                self.end_stream();
                if let Some(c) = &mut self.conv {
                    c.policy = AnswerPolicy::Swallow(Swallow::Asked);
                }
            }
            _ => {
                if let Some(c) = &mut self.conv {
                    c.policy = AnswerPolicy::Swallow(Swallow::Asked);
                    if let Some(s) = c.stream.take() {
                        s.abort();
                    }
                }
                self.send_played();
                self.close("question");
            }
        }
        self.ask_aloud(id);
    }

    /// The question said aloud (the brain's own words, not the model's), then the microphone
    /// opens for the answer. Without a voice (offline, do not disturb, no voice in time) the
    /// microphone opens at once, the pop-up shows the question.
    fn ask_aloud(&mut self, id: i64) {
        let quiet = self.dnd(now_unix());
        match &self.d.voice {
            Some(v) if !quiet && !self.question_text.is_empty() => {
                let voice = self.next_voice_id;
                self.next_voice_id += 1;
                v.say(voice, &self.question_text, self.ha.is_connected());
                // What may be said right after the answer, ready in the cache by then (else a
                // yes's "Chiudo la tapparella." comes 1.5 s into its two seconds to take it back).
                if self.ha.is_connected() {
                    if !self.question_pin {
                        v.prepare(&self.yes_notice());
                    }
                    v.prepare(&self.reflex_text("question_no", &[]));
                }
                self.asking_voice = Some(AskVoice {
                    id,
                    voice,
                    deadline: Instant::now() + ASK_VOICE_WAIT,
                    stream: None,
                });
                self.speaking_text = self.question_text.clone();
                self.set_phase(Phase::Speaking);
                self.refresh_stop_listening();
                log::info!(event = "question_ask", id = id; "question {id}: said aloud, then listening");
            }
            _ => self.listen_for_question(id),
        }
    }

    /// The microphone opens for the answer to question `id` (never for one that needs the PIN:
    /// back home, the pad waits on the screen).
    pub(super) fn listen_for_question(&mut self, id: i64) {
        self.asking_voice = None;
        if self.question != Some(id) {
            // Answered (touched) or closed while it was being said.
            self.go_idle();
            return;
        }
        if self.question_pin {
            log::info!(event = "question_pin", id = id; "question {id}: waits for the PIN on the screen");
            self.go_idle();
            return;
        }
        log::info!(event = "question_listen", id = id; "question {id}: listening for the answer now");
        self.start_conversation_for(Trigger::FollowUp, Some(id));
    }

    /// The question's voice came: played, or (none) listening at once.
    pub(super) fn on_ask_voice(&mut self, sp: Option<crate::voice::Speech>) {
        let Some(a) = &mut self.asking_voice else {
            return;
        };
        let id = a.id;
        match sp {
            Some(sp) if a.stream.is_none() => {
                let s = self.d.player.open_stream(sp.format);
                if let Err(e) = s.push(&sp.pcm) {
                    log::warn!("question voice: {e}");
                }
                s.finish();
                self.speaking_since = Some(Instant::now());
                self.speaking_len = Some(sp.duration());
                // Fallback if the end of the stream is never reported.
                a.deadline = Instant::now() + sp.duration() + Duration::from_secs(1);
                a.stream = Some(s);
            }
            _ => self.listen_for_question(id),
        }
    }

    /// Yes or No touched: the answer goes to the brain; the conversation that waited for it
    /// (or the one that asked it) ends without a word.
    pub(super) fn on_question_answer(&mut self, id: i64, yes: bool, via: crate::brain_link::Via) {
        let by_pin = via == crate::brain_link::Via::Pin;
        if yes && self.question == Some(id) && self.question_pin != by_pin {
            log::warn!(event = "question_answer", id = id, yes = yes, via = via.as_str(); "question {id}: a yes without its PIN is no answer");
            return;
        }
        log::info!(event = "question_answer", id = id, yes = yes, via = via.as_str(); "question {id}: {} (touched)", if yes { "yes" } else { "no" });
        self.brain_send(crate::brain_link::confirm_answer(id, yes, via));
        let ours = self.conv.as_mut().is_some_and(|c| {
            let ours = c.answering == Some(id) || c.policy == AnswerPolicy::Swallow(Swallow::Asked);
            if ours {
                // Answered: its ending says nothing more to the brain.
                c.answering = None;
                c.policy = AnswerPolicy::Swallow(Swallow::Asked);
            }
            ours
        });
        if ours && self.phase.in_conversation() {
            self.stop_conversation();
        }
    }

    /// "Chiudo la tapparella?" → "Chiudo la tapparella.": what is about to happen after a yes.
    fn yes_notice(&self) -> String {
        format!(
            "{}.",
            self.question_text.trim().trim_end_matches('?').trim()
        )
    }

    /// A spoken yes was received: the success sound now (once for this question), the stop
    /// word listens until its commands run, and Home Assistant's words about it are swallowed.
    pub(super) fn on_question_pending(&mut self, id: i64, until_ms: u64) {
        let left = until_ms.saturating_sub(now_unix_ms()).min(5_000);
        self.confirming = Some((id, Instant::now() + Duration::from_millis(left)));
        self.refresh_stop_listening();
        log::info!(event = "question_pending", id = id, left_ms = left; "question {id}: yes received, carried out in {left} ms");
        if self.dinged != Some(id) {
            self.dinged = Some(id);
            self.success_cue();
            let said = self.yes_notice();
            self.notice(&said);
        }
        let with_ha = self.gate.is_none() && self.phase.in_conversation();
        if let Some(c) = self.conv.as_mut().filter(|c| c.answering == Some(id)) {
            if with_ha {
                c.policy = AnswerPolicy::Swallow(Swallow::Asked);
            }
        }
    }

    /// The question is off the screen. Its answering conversation still held for the reflexes
    /// (nothing said yet) ends without a sound; one with Home Assistant goes on, its answer
    /// swallowed when the question was answered (the brain heard it in its transcript).
    pub(super) fn on_question_closed(&mut self, id: i64, yes: Option<bool>, via: &str) {
        log::info!(event = "question_closed", id = id, answered = yes.is_some(), via = via; "question {id} closed ({via})");
        if self.question == Some(id) {
            self.question = None;
        }
        if self.confirming.is_some_and(|(c, _)| c == id) {
            self.confirming = None;
        }
        self.refresh_stop_listening();
        if self.dinged == Some(id) {
            self.dinged = None;
        }
        if let Some(a) = self.asking_voice.take_if(|a| a.id == id) {
            // Answered on the screen while it was being said.
            if let Some(s) = a.stream {
                s.abort();
            }
            if self.phase == Phase::Speaking {
                self.go_idle();
            }
        }
        let mut words = match (yes, via) {
            (Some(false), _) => self.reflex_text("question_no", &[]),
            // Unanswered: the brain's timeout, or the screen's own safety net a moment before it
            // (never a question replaced by a newer one).
            (None, v) if v != "replaced" => self.reflex_text("question_expired", &[]),
            _ => String::new(),
        };
        if self.question.is_none() && via != "replaced" && !self.after_question.is_empty() {
            for text in self.after_question.drain(..) {
                words = format!("{words} {text}");
            }
            if self.phase != Phase::Ringing && !self.dnd(now_unix()) {
                self.cue("error");
            }
        }
        self.notice(words.trim());
        let held = self.gate.as_ref().is_some_and(|g| g.want.is_none());
        let Some(c) = self.conv.as_mut().filter(|c| c.answering == Some(id)) else {
            return;
        };
        c.answering = None;
        // One without words was sent for this question alone.
        let held = self.phase == Phase::Listening && held
            || c.wordless && matches!(self.phase, Phase::Listening | Phase::Thinking);
        if held {
            log::info!(event = "question_window_over", id = id; "question {id} over: its listening ends");
            if c.policy == AnswerPolicy::Play {
                c.policy = AnswerPolicy::Swallow(Swallow::Asked);
            }
            self.stop_conversation();
        } else if yes.is_some() && self.phase.in_conversation() {
            c.policy = AnswerPolicy::Swallow(Swallow::Asked);
        }
    }
}

/// How long the question's voice may take to come before listening starts without it.
const ASK_VOICE_WAIT: Duration = Duration::from_millis(2500);
