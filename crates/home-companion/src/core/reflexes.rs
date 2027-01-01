// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The commands the body understands by itself: judged, held or sent on, and done.

use super::by_voice::Which;
use super::*;

/// The words of `language` in `dir` (None: no such folder, the keys are said; tests).
pub(super) fn load_words(dir: &std::path::Path, language: &str) -> Option<locale::Locale> {
    locale::load_or_english(dir, language).ok()
}

/// The stop word's name ("stop_alfred" → "stop") against the words of `text`: a word that sounds
/// like it (the same, one letter away like "pasta" for "basta", or holding it like
/// "abbastanza"), placed in time by its position in the text; `elapsed` since the voice began,
/// `len` its length when known. The closest such word, or None.
pub(super) fn echo_at(
    stop_word: &str,
    text: &str,
    elapsed: Option<Duration>,
    len: Option<Duration>,
) -> Option<Echo> {
    let name = stop_word
        .split('_')
        .next()
        .unwrap_or(stop_word)
        .to_lowercase();
    if name.chars().count() < 4 {
        return None;
    }
    let total = text.chars().count().max(1) as f32;
    let (len_s, estimated) = match len {
        Some(d) => (d.as_secs_f32(), false),
        None => (total / VOICE_CHARS_PER_S, true),
    };
    let heard_s = elapsed.map(|d| d.as_secs_f32());
    let mut best: Option<Echo> = None;
    for (start, w) in word_spans(text) {
        let lw = w.to_lowercase();
        if !(one_letter_away(&lw, &name) || lw.contains(&name)) {
            continue;
        }
        let mid = start as f32 + w.chars().count() as f32 / 2.0;
        let at_s = mid / total * len_s;
        let ignored = heard_s.is_none_or(|h| h >= at_s - ECHO_BEFORE_S && h <= at_s + ECHO_AFTER_S);
        let e = Echo {
            word: w.to_string(),
            at_s,
            len_s,
            estimated,
            heard_s,
            ignored,
        };
        let closer = |a: &Echo| heard_s.map_or(0.0, |h| (h - a.at_s).abs());
        if best.as_ref().is_none_or(|b| {
            (e.ignored && !b.ignored) || (e.ignored == b.ignored && closer(&e) < closer(b))
        }) {
            best = Some(e);
        }
    }
    best
}

/// The words of `text` with their first character's index.
pub(super) fn word_spans(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start: Option<(usize, usize)> = None;
    for (ci, (bi, c)) in text.char_indices().enumerate() {
        if c.is_alphanumeric() {
            if start.is_none() {
                start = Some((ci, bi));
            }
        } else if let Some((sc, sb)) = start.take() {
            out.push((sc, &text[sb..bi]));
        }
    }
    if let Some((sc, sb)) = start {
        out.push((sc, &text[sb..]));
    }
    out
}

/// Equal, or one letter changed, added or removed.
pub(super) fn one_letter_away(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (short, long) = if a.len() <= b.len() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    if long.len() - short.len() > 1 {
        return false;
    }
    let pre = short
        .iter()
        .zip(long.iter())
        .take_while(|(x, y)| x == y)
        .count();
    if pre == short.len() {
        return true;
    }
    if short.len() == long.len() {
        short[pre + 1..] == long[pre + 1..]
    } else {
        short[pre..] == long[pre + 1..]
    }
}

impl Core {
    pub(super) fn on_reflex(&mut self, e: ReflexEvent) {
        if self.intercom_reflex(&e) {
            return;
        }
        let ours = |g: &Gate, id: u64| g.id == id && g.want.is_none() && g.st.is_some();
        match e {
            ReflexEvent::Ready { .. } => {}
            ReflexEvent::Lost => {
                self.on_wake_checked(None, 0.0, "helper lost");
                self.judge(Seen::Lost);
            }
            ReflexEvent::Verify {
                id,
                text,
                known,
                ms,
            } => {
                if self.checking.as_ref().is_some_and(|c| c.id == id) {
                    let why = if known {
                        "checked"
                    } else {
                        "phrase not in the vocabulary"
                    };
                    self.on_wake_checked(Some((&text, known)), ms, why);
                }
            }
            ReflexEvent::Partial { id, text, audio_s } => {
                let Some(g) = self.gate.as_mut().filter(|g| ours(g, id)) else {
                    return;
                };
                log::debug!("reflex partial at {audio_s:.2} s: {text:?}");
                g.partial = Some((text.clone(), audio_s));
                self.judge(Seen::Partial(text, audio_s));
            }
            ReflexEvent::Result {
                id,
                endpoint,
                text,
                words,
                ms,
            } => {
                let Some(g) = self.gate.as_mut().filter(|g| ours(g, id)) else {
                    return;
                };
                g.heard = text.clone();
                let min = reflex::grammar::min_conf(&words);
                let heard_s = g.vad.heard_ms() as f32 / 1000.0;
                let after_speech = g.vad.span().map_or(0.0, |(_, b)| heard_s - b);
                let speech_ms = g.vad.speech_ms();
                let threshold = self.d.reflexes.as_ref().map_or(1.0, |r| r.threshold);
                let (v, why) = self.judge(Seen::Final(text.clone(), words.clone(), endpoint));
                let verdict = format!("{v:?}");
                log::info!(
                    event = "reflex", text = text.as_str(), min_conf = min as f64, verdict = verdict.as_str(), why = why,
                    vosk_end = endpoint, decided_after_speech_s = after_speech as f64, helper_ms = ms;
                    "reflex: {text:?} (min {min:.2}) {verdict} ({why}), {after_speech:.2} s after the speech"
                );
                let command = match &v {
                    Verdict::Act(c) => serde_json::to_value(c).ok(),
                    _ => None,
                };
                let side = serde_json::json!({
                    "text": text,
                    "words": words,
                    "min_conf": min,
                    "threshold": threshold,
                    "verdict": verdict,
                    "why": why,
                    "command": command,
                    "vosk_end": endpoint,
                    "speech_ms": speech_ms,
                    "decided_after_speech_s": after_speech,
                });
                // The last result is the one that decided (an empty one may come first).
                match self.sidecar.as_mut() {
                    Some(j) => j["reflex"] = side,
                    None => self.sidecar = Some(serde_json::json!({ "reflex": side })),
                }
            }
        }
    }

    /// The microphone opened by itself, and not for a conversation mode window: the character
    /// asked something.
    pub(super) fn asked(&self) -> bool {
        self.conv
            .as_ref()
            .is_some_and(|c| c.trigger == Trigger::FollowUp && !c.window)
    }

    /// Held after a question, and the reflexes found no words in it.
    pub(super) fn held_without_words(&self) -> bool {
        self.asked()
            && self.gate.as_ref().is_some_and(|g| {
                g.want.is_none() && g.st.as_ref().is_some_and(|st| !st.heard_words())
            })
    }

    /// One event of the held utterance through the verdict, and what it says done. Returns the
    /// verdict and why.
    pub(super) fn judge(&mut self, seen: Seen) -> (Verdict, &'static str) {
        let answers = self.conv.as_ref().and_then(|c| c.answering);
        let answering = answers.is_some();
        let cancels = answers.is_some_and(|q| self.cancels(q));
        let asked = self.asked();
        let Some(g) = self.gate.as_mut().filter(|g| g.want.is_none()) else {
            return (Verdict::Hold, "");
        };
        let Some(st) = g.st.as_mut() else {
            return (Verdict::Hold, "");
        };
        let Some((r, grammar)) = self
            .d
            .reflexes
            .as_ref()
            .and_then(|r| r.grammar.as_ref().map(|gr| (r, gr)))
        else {
            self.release(false, NO_REFLEXES);
            return (Verdict::Release { live: true }, NO_REFLEXES);
        };
        let ctx = rv::Ctx {
            grammar,
            threshold: r.threshold,
            rule: rv::Rule::default(),
            limits: rv::Limits {
                max_listen_s: r.max_listen.as_secs_f32(),
                ..rv::Limits::default()
            },
            vad: &g.vad,
            answering,
            cancels,
            asked,
            cue_s: g.cue_s,
            // The utterance's audio: the helper's and the detector's clock.
            elapsed_s: g.buf.len() as f32 / 16_000.0,
        };
        let v = match &seen {
            Seen::Tick => rv::verdict(st, &ctx, rv::Event::Tick),
            Seen::Lost => rv::verdict(st, &ctx, rv::Event::HelperLost),
            Seen::Partial(text, audio_s) => rv::verdict(
                st,
                &ctx,
                rv::Event::Partial {
                    text,
                    audio_s: *audio_s,
                },
            ),
            Seen::Final(text, words, endpoint) => rv::verdict(
                st,
                &ctx,
                rv::Event::Final {
                    text,
                    words,
                    endpoint: *endpoint,
                },
            ),
        };
        let why = st.why();
        let by_partial = st.released_by_partial();
        let (id, heard) = (g.id, g.heard.clone());
        let partial = g.partial.clone();
        match v.clone() {
            Verdict::Hold => {}
            Verdict::Flush => {
                if let Some(r) = &self.d.reflexes {
                    r.link.send(ReflexRequest::End(id));
                }
            }
            Verdict::Release { live } => {
                if by_partial {
                    if let Some((text, audio_s)) = &partial {
                        let j = self.sidecar.get_or_insert_with(|| serde_json::json!({}));
                        j["partial"] = serde_json::json!({
                            "text": text,
                            "audio_s": audio_s,
                            "verdict": format!("{v:?}"),
                            "why": why,
                        });
                    }
                }
                self.release(!live, why);
            }
            Verdict::Act(c) => self.reflex(c, &heard),
            Verdict::Quiet => self.no_speech(),
        }
        (v, why)
    }

    /// Nobody spoke after the wake word (or after a question back: then quietly).
    pub(super) fn no_speech(&mut self) {
        self.gate = None;
        self.mic_idle();
        self.d.mic.request_reset();
        self.stop_recorder();
        if self
            .conv
            .as_ref()
            .is_none_or(|c| c.trigger != Trigger::FollowUp)
        {
            self.cue("not_understood");
        }
        self.close("no speech");
        self.listen_deadline = None;
        self.go_idle();
    }

    /// A reflex the verdict accepted. "Sì", "no" and "basta" answer the brain's question when
    /// this conversation was opened for it; any other time "sì" is for Home Assistant and "no"
    /// or "basta" end the conversation (and close a question that waits for the PIN).
    pub(super) fn reflex(&mut self, cmd: Reflex, heard: &str) {
        let answering = self.conv.as_ref().and_then(|c| c.answering);
        // The one that needs the PIN opens no microphone for its answer: a "no" said after the
        // wake word is its No all the same (a "yes" never is anything to it).
        let refused = self.question.filter(|_| {
            self.question_pin
                && matches!(cmd, Reflex::No | Reflex::Silence)
                && !self.asks_to_cancel(heard)
        });
        match (&cmd, answering.or(refused)) {
            (Reflex::Yes | Reflex::No | Reflex::Silence, Some(id)) => {
                let yes = cmd == Reflex::Yes;
                log::info!(event = "question_answer", id = id, yes = yes, via = "voice_reflex"; "question {id}: {} (said)", if yes { "yes" } else { "no" });
                self.brain_send(crate::brain_link::confirm_answer(
                    id,
                    yes,
                    crate::brain_link::Via::VoiceReflex,
                ));
                if let Some(c) = &mut self.conv {
                    c.answering = None;
                }
                self.act(cmd, heard);
            }
            (Reflex::Yes, None) => self.release(true, "yes without a question"),
            // "Annulla" to "Tolgo la tapparella?" after the wake word is not the usual no: words
            // for Home Assistant.
            (Reflex::No, None) if self.asks_to_cancel(heard) => {
                self.release(true, "cancel to a question whether to cancel")
            }
            // The background sounds turned off on the device: their phrases are no reflex.
            (
                Reflex::SoundOn { .. }
                | Reflex::SoundOff { .. }
                | Reflex::SoundsOff
                | Reflex::SoundsTimer { .. },
                _,
            ) if self.d.sounds.is_none() => self.release(true, "sounds not enabled"),
            // The radio turned off on the device: the news are asked of Home Assistant, as before
            // they were a reflex.
            (Reflex::News, _) if self.d.radio.is_none() => self.release(true, "radio not enabled"),
            // Without the brain a "buongiorno" is for Home Assistant's agent.
            (Reflex::GoodMorning | Reflex::AgendaShow, _)
                if !self.d.brain.as_ref().is_some_and(|b| b.there()) =>
            {
                self.release(true, "no brain")
            }
            // Nothing was ringing: "rimanda" is about something else.
            (Reflex::Snooze { .. }, _) if self.rang.is_empty() => {
                self.release(true, "nothing was ringing")
            }
            // Nobody to answer, no call to close: the words are for Home Assistant.
            (Reflex::IntercomReply, _) if !self.intercom.can_reply(Instant::now()) => {
                self.release(true, "nobody to answer")
            }
            (Reflex::IntercomHangUp, _) if !self.intercom.in_call() => {
                self.release(true, "no call")
            }
            _ => match self.not_for_recipe(&cmd) {
                Some(why) => self.release(true, why),
                None => self.act(cmd, heard),
            },
        }
    }

    /// The open question is whether to cancel something, and `heard` has a word for it ("annulla").
    fn asks_to_cancel(&self, heard: &str) -> bool {
        let grammar = self.d.reflexes.as_ref().and_then(|r| r.grammar.as_ref());
        self.question.is_some_and(|q| self.cancels(q))
            && grammar.is_some_and(|g| g.names_cancel(heard))
    }

    /// The utterance goes to Home Assistant (`over`: the speech is over, else live after the
    /// buffer). With Home Assistant's previous run still open it waits, buffering, for that
    /// run's end ([`Self::release_waiting`]).
    ///
    /// After a question, one in which the reflexes found no words goes only if it may be an
    /// answer (not the listening cue's echo), and once in a row: a room that makes noise, and a
    /// speech-to-text that hears words in it, must not keep the microphone open. To the brain's
    /// question it goes all the same: only its transcript comes back ([`Run::words_only`]), so
    /// the agent asks nothing more and the microphone stays closed after it.
    ///
    /// With the reflexes lost meanwhile nobody can say that it has no words (who speaks may not
    /// even have begun): it goes as any other.
    pub(super) fn release(&mut self, over: bool, why: &'static str) {
        let lost = matches!(why, rv::WHY_LOST | NO_REFLEXES);
        let wordless = !lost && self.held_without_words();
        let again = self.wordless_sent && self.conv.as_ref().is_some_and(|c| c.answering.is_none());
        let Some(g) = &mut self.gate else { return };
        if g.want.is_some() {
            return;
        }
        if !over && g.st.is_some() {
            // The helper stops: the speech goes on to Home Assistant.
            if let Some(r) = &self.d.reflexes {
                r.link.send(ReflexRequest::End(g.id));
            }
        }
        if wordless && (again || !rv::may_answer(&g.vad, g.cue_s)) {
            log::info!(event = "wordless", sent = false, again = again; "no words after a question ({why}): nothing sent");
            self.no_speech();
            return;
        }
        if let Some(c) = &mut self.conv {
            c.wordless = wordless;
            // Tried once: nothing is kept for another run.
            c.no_retry |= wordless;
        }
        // The reflexes sent it on: someone spoke, and gets a whole turn. A gate that only waits
        // for the previous run decided nothing: the window's time runs on.
        if g.st.is_some() {
            self.window_vad = None;
        }
        g.want = Some(Want {
            over,
            why,
            since: Instant::now(),
        });
        if let Some(r) = self.run.as_ref().filter(|r| !r.quiet(Instant::now())) {
            log::info!(event = "previous_run_wait", conversation = r.conv, why = why; "to Home Assistant ({why}) when its previous run ends");
        }
        self.release_waiting();
    }

    /// A release waiting for the previous run goes now if that run is over, or after
    /// [`PREVIOUS_RUN_CAP`] anyway.
    pub(super) fn release_waiting(&mut self) {
        let Some(w) = self.gate.as_ref().and_then(|g| g.want) else {
            return;
        };
        if let Some(r) = self.run.as_ref().filter(|r| r.quiet(Instant::now())) {
            let conv = r.conv;
            log::info!(event = "previous_run_quiet", conversation = conv, quiet_s = r.last_heard.elapsed().as_secs_f64(), asked = r.asked_at.is_some(); "Home Assistant's run of conversation {conv} is quiet: over");
            self.give_up_run("quiet");
            return;
        }
        if let Some(r) = &self.run {
            if w.since.elapsed() < PREVIOUS_RUN_CAP {
                return;
            }
            let conv = r.conv;
            log::warn!(event = "previous_run_cap", conversation = conv, waited_s = w.since.elapsed().as_secs_f64(); "Home Assistant's run of conversation {conv} never ended: a new one anyway");
            self.end_turn(conv, "");
            // Its end calls this again.
            self.give_up_run("cap");
            return;
        }
        let Some(g) = self.gate.take() else { return };
        self.send_release(g, w.over, w.why);
    }

    /// The pipeline starts, the buffered audio follows in one burst, then `audio-stop` (`over`)
    /// or the live stream (still speaking). Without the listening cue and with short pauses, or
    /// Home Assistant would end the command there ([`rv::GateState::said`]).
    fn send_release(&mut self, g: Gate, over: bool, why: &str) {
        let wordless = self.conv.as_ref().is_some_and(|c| c.wordless);
        if wordless && (!self.ha_ready() || self.voice_off()) {
            log::info!(event = "wordless", sent = false; "no words after a question ({why}) and no Home Assistant for them: closed");
            self.nobody_spoke();
            return;
        }
        if g.st.is_some() {
            self.wordless_sent = wordless;
        }
        if !self.ha_ready() {
            log::info!(event = "no_home_assistant", why = why; "not a reflex ({why}) and no Home Assistant");
            self.mic_idle();
            self.d.mic.request_reset();
            self.stop_recorder();
            self.cue("not_understood");
            self.close("no_home_assistant");
            self.listen_deadline = None;
            self.go_idle();
            self.flash_until = Some(Instant::now() + self.cfg.offline_flash);
            self.ui(UiCommand::View(Phase::Offline));
            return;
        }
        let (held, decided) = (g.buf.len(), g.st.is_some());
        // A sound without words over a question is sent once, whatever comes of it.
        let after_pause = (g.st.as_ref())
            .filter(|_| why == rv::WHY_NO_WORDS && !wordless)
            .and_then(|st| st.said_after_a_pause(&g.buf));
        let said = match &g.st {
            Some(st) => st.said(&g.buf),
            None => g.buf,
        };
        let left_out_s = (held - said.len()) as f64 / 16_000.0;
        let t = Instant::now();
        let mut ok = self.open_pipeline();
        let mut frames = 0u64;
        if ok {
            (ok, frames) = self.send_burst(&said);
        }
        if let Some(c) = &mut self.conv {
            if !c.no_retry {
                c.sent.extend_from_slice(&said);
            }
            c.frames_sent += frames;
            c.no_words = why == rv::WHY_NO_WORDS;
            c.words = decided && !matches!(why, rv::WHY_NO_WORDS | rv::WHY_LOST);
            c.after_pause = after_pause;
            c.first_chunk_at.get_or_insert(t);
            // The live frames go on from the buffer's end (timestamps from 0, as without it).
            c.first_frame = None;
            c.live_offset = frames;
        }
        log::info!(
            event = "reflex_release", why = why, audio_s = said.len() as f64 / 16_000.0, left_out_s = left_out_s, over = over, live = !over, burst_ms = t.elapsed().as_secs_f64() * 1000.0;
            "to Home Assistant ({why}): {:.1} s of audio in {:.0} ms{}",
            said.len() as f64 / 16_000.0,
            t.elapsed().as_secs_f64() * 1000.0,
            if over { ", speech over" } else { ", then live" }
        );
        if !ok {
            self.not_opened();
            return;
        }
        if over {
            self.send(&Message::AudioStop { timestamp: None });
            if let Some(c) = &mut self.conv {
                c.audio_stop_sent = true;
            }
            self.end_listening();
        } else {
            // Home Assistant listens on, live; our detector (it has heard everything so far)
            // ends it at the user's silence, Home Assistant's own end of speech otherwise.
            if self.window_vad.is_some() {
                // A conversation mode window that waited for the previous run: still a window,
                // its time counted from its start, with what was heard while it waited.
                self.window_vad = Some(g.vad.clone());
            } else {
                self.listen_deadline = Some(Instant::now() + self.cfg.listen_timeout);
            }
            self.live_vad = Some(g.vad);
        }
    }

    /// A reflex: done by the body, answered on the screen with the done sound.
    fn act(&mut self, cmd: Reflex, heard: &str) {
        self.gate = None;
        self.rang_heard(by::VOICE);
        self.mic_idle();
        self.d.mic.request_reset();
        self.listen_deadline = None;
        let now = self.now();
        // Sent after the conversation ends, so they are the screen's last word ("spegni lo
        // schermo" after the view went back home).
        let mut after: Vec<UiCommand> = Vec::new();
        // "Ripeti": how long the replay plays (the answer stays on screen as long).
        let mut replay_for: Option<Duration> = None;
        // The words said aloud when they differ from the screen's ("5 minuti" for "05:00").
        let mut spoken: Option<String> = None;
        let repeat_step = cmd == Reflex::Repeat && self.repeats_recipe();
        let answer = match &cmd {
            Reflex::Time => {
                let n = crate::alarms::Now::at(self.now() as i64);
                let time = format!("{:02}:{:02}", n.hour, n.minute);
                self.reflex_text("reflex_time", &[("time", &time)])
            }
            Reflex::TimerStart { seconds, name } => {
                let seconds = *seconds;
                let id = self.d.timers.start_local(name.clone(), seconds, now);
                log::info!(event = "timer_started", id = id.as_str(), seconds = seconds, name = name.as_deref().unwrap_or(""), by = "reflex"; "timer {id}: {seconds} s (reflex)");
                self.refresh_rows(true);
                let d = crate::timers::format_left(seconds as f64);
                let said = self.said_duration(seconds as f64);
                let (key, mut args) = match name {
                    Some(n) => ("reflex_timer_set_named", vec![("name", n.as_str())]),
                    None => ("reflex_timer_set", vec![]),
                };
                args.push(("duration", &said));
                spoken = Some(self.reflex_text(key, &args));
                args.pop();
                args.push(("duration", &d));
                self.reflex_text(key, &args)
            }
            Reflex::TimerCancel { name } => {
                let ids: Vec<String> = match name {
                    Some(n) => self.d.timers.named(n),
                    None => self.d.timers.rows(now).into_iter().map(|t| t.id).collect(),
                };
                for id in &ids {
                    self.d.timers.cancel(id);
                    log::info!(event = "timer_cancelled", id = id.as_str(), by = "reflex"; "timer {id} cancelled (reflex)");
                }
                self.refresh_rows(true);
                match (ids.len(), name) {
                    (0, Some(n)) => self.reflex_text("reflex_no_timer_named", &[("name", n)]),
                    (0, None) => self.reflex_text("reflex_no_timer", &[]),
                    (1, Some(n)) => {
                        self.reflex_text("reflex_timer_cancelled_named", &[("name", n)])
                    }
                    (1, None) => self.reflex_text("reflex_timer_cancelled", &[]),
                    (n, _) => self.reflex_text("reflex_timers_cancelled", &[("n", &n.to_string())]),
                }
            }
            Reflex::TimerLeft { name: None } => match self.d.timers.next_timer() {
                Some(due) => {
                    let left = crate::timers::format_left(due - now);
                    let said = self.said_duration(due - now);
                    spoken = Some(self.reflex_text("reflex_timer_left", &[("left", &said)]));
                    self.reflex_text("reflex_timer_left", &[("left", &left)])
                }
                None => self.reflex_text("reflex_no_timer", &[]),
            },
            Reflex::TimerLeft { name: Some(n) } => {
                let left = self
                    .d
                    .timers
                    .named(n)
                    .iter()
                    .filter_map(|id| self.d.timers.get(id))
                    .map(|t| t.remaining(now))
                    .min_by(f64::total_cmp);
                match left {
                    Some(l) => {
                        let left = crate::timers::format_left(l);
                        let said = self.said_duration(l);
                        spoken = Some(self.reflex_text(
                            "reflex_timer_left_named",
                            &[("name", n), ("left", &said)],
                        ));
                        self.reflex_text("reflex_timer_left_named", &[("name", n), ("left", &left)])
                    }
                    None => self.reflex_text("reflex_no_timer_named", &[("name", n)]),
                }
            }
            Reflex::TimerList => {
                let rows = self.d.timers.rows(now);
                if rows.is_empty() {
                    self.reflex_text("reflex_no_timer", &[])
                } else {
                    let item = |r: &TimerView, left: &str| {
                        let key = if r.paused {
                            "reflex_timer_item_paused"
                        } else {
                            "reflex_timer_item"
                        };
                        self.reflex_text(key, &[("name", &r.name), ("left", left)])
                    };
                    let items: Vec<String> = rows.iter().map(|r| item(r, &r.left)).collect();
                    let said: Vec<String> = rows
                        .iter()
                        .map(|r| {
                            let left = self.d.timers.get(&r.id).map(|t| t.remaining(now));
                            item(r, &left.map_or(r.left.clone(), |l| self.said_duration(l)))
                        })
                        .collect();
                    spoken = Some(format!("{}.", said.join("; ")));
                    format!("{}.", items.join("; "))
                }
            }
            Reflex::TimerAdd { .. } | Reflex::TimerPause { .. } | Reflex::TimerResume { .. } => {
                use crate::timers::Change;
                let (change, name) = match &cmd {
                    Reflex::TimerAdd { seconds, name } => (Change::Add(*seconds), name),
                    Reflex::TimerPause { name } => (Change::Pause, name),
                    Reflex::TimerResume { name } => (Change::Resume, name),
                    _ => unreachable!(),
                };
                let (words, said) = self.timer_reflex(change, name.as_deref());
                spoken = said;
                words
            }
            Reflex::AlarmSet { hour, minute } => {
                let (hour, minute) = (*hour, *minute);
                self.set_alarm((hour, minute), 0, AlarmSound::Bell, "reflex");
                let time = format!("{hour:02}:{minute:02}");
                self.reflex_text("reflex_alarm_set", &[("time", &time)])
            }
            Reflex::AlarmSetRadio { hour, minute } => self.radio_alarm_reflex(*hour, *minute),
            Reflex::AlarmCancel => self.quiet_reflex(Which::Next),
            Reflex::AlarmCancelAt { hour, minute } => self.quiet_reflex(Which::At(*hour, *minute)),
            Reflex::AlarmSkip => self.quiet_reflex(Which::Coming),
            Reflex::AlarmSkipTomorrow => self.quiet_reflex(Which::Tomorrow),
            Reflex::AlarmList => self.alarm_list_reflex(),
            Reflex::Snooze { minutes } => self.snooze_reflex(*minutes),
            Reflex::VolumeUp | Reflex::VolumeDown => {
                let dir = if cmd == Reflex::VolumeUp { 1 } else { -1 };
                // Two steps: a spoken "alza" should be heard.
                for _ in 0..2 {
                    self.on_volume(VolumeRequest::Step { dir, repeat: true });
                }
                let p = self.d.volume.as_ref().map_or(0, |v| v.percent());
                self.reflex_text("reflex_volume", &[("percent", &p.to_string())])
            }
            Reflex::VolumeSet { percent } => {
                let percent = *percent;
                self.on_volume(VolumeRequest::Set(percent.max(5)));
                let p = self.d.volume.as_ref().map_or(percent, |v| v.percent());
                self.reflex_text("reflex_volume", &[("percent", &p.to_string())])
            }
            // Nothing sounds here: what rings in the other room, if it is on the screen.
            Reflex::Silence | Reflex::MusicPause if self.stop_far_bell(heard) => String::new(),
            // The answer to the brain's question went with `reflex`; otherwise nothing to do.
            Reflex::Silence | Reflex::No | Reflex::Yes => String::new(),
            Reflex::MusicPause | Reflex::MusicPlay | Reflex::MusicNext | Reflex::MusicPrevious => {
                use crate::airplay::Remote;
                let (remote, key) = match cmd {
                    Reflex::MusicPause => (Remote::Pause, "reflex_music_pause"),
                    Reflex::MusicPlay => (Remote::Play, "reflex_music_play"),
                    Reflex::MusicNext => (Remote::Next, "reflex_music_next"),
                    _ => (Remote::Previous, "reflex_music_previous"),
                };
                // A bare "stop" silences what sounds, as the Stop key at home: the music first,
                // else the background sounds (all off, their own confirmation).
                if remote == Remote::Pause
                    && !self.music_plays()
                    && self.d.sounds.as_ref().is_some_and(|s| s.sounding())
                {
                    log::info!(event = "sounds_stop", by = "reflex"; "\"stop\" with only the background sounds: all off");
                    self.sounds_reflex(&Reflex::SoundsOff)
                } else if self.radio_is_music() {
                    // The radio is the music: pause closes the stream, play opens it again,
                    // next and previous walk the favourites.
                    self.radio_command(match remote {
                        Remote::Pause => crate::radio::Command::Pause,
                        Remote::Play => crate::radio::Command::Resume,
                        Remote::Next => crate::radio::Command::Next,
                        _ => crate::radio::Command::Previous,
                    });
                    self.reflex_text(key, &[])
                } else if self.sendspin_is_music() {
                    let done = self.sendspin_remote(remote);
                    self.reflex_text(if done { key } else { "reflex_no_music" }, &[])
                } else {
                    match self.d.music.as_ref().filter(|m| m.session()) {
                        Some(m) => {
                            // "Play" after Alfred's own Stop: the local mute goes too.
                            if remote == Remote::Play && m.muted() {
                                m.toggle_mute();
                            }
                            m.remote(remote);
                            self.reflex_text(key, &[])
                        }
                        None => self.reflex_text("reflex_no_music", &[]),
                    }
                }
            }
            Reflex::RadioOn | Reflex::RadioNext | Reflex::RadioOff | Reflex::News => {
                self.radio_reflex(&cmd)
            }
            Reflex::MusicTimer { minutes } => {
                let key = match (self.set_music_timer(*minutes), minutes) {
                    (false, _) => "reflex_no_music",
                    (true, Some(_)) => "reflex_music_timer",
                    (true, None) => "reflex_music_stays",
                };
                let minutes = minutes.unwrap_or(0).to_string();
                self.reflex_text(key, &[("minutes", &minutes)])
            }
            Reflex::SoundOn { .. }
            | Reflex::SoundOff { .. }
            | Reflex::SoundsOff
            | Reflex::SoundsTimer { .. } => self.sounds_reflex(&cmd),
            Reflex::IntercomReply | Reflex::IntercomHangUp => {
                let now = Instant::now();
                let (_, acts) = if cmd == Reflex::IntercomReply {
                    self.intercom.reply(now)
                } else {
                    self.intercom.hang_up(now)
                };
                self.intercom_do(acts);
                String::new()
            }
            // The screen goes to the step and asks to have it said.
            Reflex::RecipeNext
            | Reflex::RecipeBack
            | Reflex::RecipeTimer
            | Reflex::RecipeIngredients
            | Reflex::RecipeClose => {
                after.push(UiCommand::Recipe(match &cmd {
                    Reflex::RecipeNext => RecipeDo::Next,
                    Reflex::RecipeBack => RecipeDo::Back,
                    Reflex::RecipeTimer => RecipeDo::Timer,
                    Reflex::RecipeIngredients => RecipeDo::Ingredients,
                    _ => RecipeDo::Close,
                }));
                String::new()
            }
            Reflex::Repeat if repeat_step => {
                after.push(UiCommand::Recipe(RecipeDo::Repeat));
                String::new()
            }
            Reflex::Repeat => match self.tape.last(Instant::now()) {
                Some(a) => {
                    let s = self.d.player.open_stream(a.format);
                    if let Err(e) = s.push(&a.pcm) {
                        log::warn!("repeat: {e}");
                    }
                    s.finish();
                    replay_for = Some(a.duration());
                    log::info!(event = "repeat", seconds = a.duration().as_secs_f64(); "repeating the last answer ({:.1} s)", a.duration().as_secs_f64());
                    let text = a.text.clone();
                    self.replay = Some(s);
                    text
                }
                None => self.reflex_text("reflex_nothing_to_repeat", &[]),
            },
            Reflex::ScreenOff => {
                after.push(UiCommand::ScreenOff);
                String::new()
            }
            Reflex::TakePhoto => {
                after.push(UiCommand::TakePhoto);
                self.reflex_text("reflex_photo", &[])
            }
            Reflex::DoNotDisturb { .. } | Reflex::DoNotDisturbMorning | Reflex::GoodNight => {
                let local = local_seconds_of_day(now as i64);
                let until = match &cmd {
                    Reflex::DoNotDisturb { seconds: Some(s) } => now as u64 + s,
                    Reflex::DoNotDisturb { seconds: None } => dnd_default_until(now as i64, local),
                    _ => next_morning(now as i64, local),
                };
                self.set_dnd(Some(until));
                after.push(UiCommand::DoNotDisturb(Some(until)));
                if cmd == Reflex::GoodNight {
                    after.push(UiCommand::ScreenOff);
                    String::new()
                } else {
                    let n = crate::alarms::Now::at(until as i64);
                    let time = format!("{:02}:{:02}", n.hour, n.minute);
                    self.reflex_text("reflex_dnd_on", &[("time", &time)])
                }
            }
            Reflex::GoodMorning => {
                // The alarm he was greeted over is stopped: he gives no second good morning for it.
                for r in self.rang.iter().filter(|r| r.alarm) {
                    let time = r.name.as_deref().unwrap_or("");
                    self.tell_alarm(time, AlarmFact::Stopped { by: by::VOICE });
                }
                if self.rang.iter().any(|r| r.alarm) {
                    self.awake_at_night();
                }
                self.morning_by_voice();
                self.good_morning()
            }
            Reflex::AgendaShow => {
                after.push(UiCommand::Page("agenda"));
                String::new()
            }
            Reflex::DoNotDisturbOff => {
                self.set_dnd(None);
                after.push(UiCommand::DoNotDisturb(None));
                self.reflex_text("reflex_dnd_off", &[])
            }
        };
        self.stop_recorder();
        log::info!(event = "reflex_done", heard = heard, answer = answer.as_str(); "reflex done: {heard:?} → {answer:?}");
        // A nod, but not for the photo's countdown nor for a yes to the house (its card answers).
        if !matches!(cmd, Reflex::TakePhoto | Reflex::Yes) {
            after.push(UiCommand::ReflexDone);
        }
        // Each reflex has its own sound: it is clear the body did it (Home Assistant answers aloud).
        let cue_name: Option<&'static str> = match &cmd {
            Reflex::Time | Reflex::GoodMorning => Some("time"),
            Reflex::TimerStart { .. } | Reflex::TimerAdd { .. } => Some("timer_set"),
            Reflex::AlarmSet { .. } | Reflex::AlarmSetRadio { .. } => Some("alarm_set"),
            Reflex::Snooze { .. } => Some("alarm_set"),
            Reflex::AlarmList | Reflex::AgendaShow => Some("done"),
            Reflex::TimerCancel { .. }
            | Reflex::AlarmCancel
            | Reflex::AlarmCancelAt { .. }
            | Reflex::AlarmSkip
            | Reflex::AlarmSkipTomorrow => Some("cancelled"),
            // Soft and low: the screen goes dark, the evening goes quiet.
            Reflex::Silence | Reflex::No | Reflex::ScreenOff | Reflex::GoodNight => Some("silence"),
            // The countdown ticks on the camera page.
            Reflex::TakePhoto => None,
            // The house card shows what follows (done, with Undo).
            Reflex::Yes => None,
            Reflex::TimerPause { .. } | Reflex::TimerResume { .. } => Some("done"),
            Reflex::TimerLeft { .. } | Reflex::TimerList => Some("done"),
            Reflex::DoNotDisturb { .. } | Reflex::DoNotDisturbMorning | Reflex::DoNotDisturbOff => {
                Some("done")
            }
            Reflex::MusicPause | Reflex::MusicPlay | Reflex::MusicNext | Reflex::MusicPrevious => {
                Some("done")
            }
            Reflex::RadioOn
            | Reflex::RadioNext
            | Reflex::RadioOff
            | Reflex::News
            | Reflex::MusicTimer { .. } => Some("done"),
            // The intercom has its own.
            Reflex::IntercomReply | Reflex::IntercomHangUp => None,
            Reflex::SoundOn { .. }
            | Reflex::SoundOff { .. }
            | Reflex::SoundsOff
            | Reflex::SoundsTimer { .. } => Some("done"),
            // The voice itself is the answer; with nothing to repeat, the done sound.
            Reflex::Repeat if replay_for.is_some() || repeat_step => None,
            Reflex::RecipeNext | Reflex::RecipeBack | Reflex::RecipeTimer => None,
            Reflex::RecipeIngredients | Reflex::RecipeClose => Some("done"),
            Reflex::Repeat => Some("done"),
            // The volume keys' own tick already plays at the new level.
            Reflex::VolumeUp | Reflex::VolumeDown | Reflex::VolumeSet { .. } => None,
        };
        let cue = cue_name.and_then(|n| self.clip(n));
        // Said aloud in Home Assistant's voice when it comes in time; else the sound, as
        // offline (never both).
        let say = spoken.unwrap_or_else(|| answer.clone());
        // Do not disturb is quiet, but the answer to the command that just switched it on is
        // said: the user asked and waits for it.
        let just_asked_quiet = matches!(
            cmd,
            Reflex::DoNotDisturb { .. }
                | Reflex::DoNotDisturbMorning
                | Reflex::GoodNight
                | Reflex::GoodMorning
        );
        let quiet = self.dnd(now_unix()) && !just_asked_quiet;
        let voiced = cue
            .as_ref()
            .filter(|_| crate::voice::speak_reflex(true, &answer, self.d.voice.is_some(), quiet));
        let id = self.next_voice_id;
        let online = self.ha.is_connected();
        self.speaking_text = say.clone();
        if let (Some(c), Some(v)) = (voiced, &self.d.voice) {
            v.say(id, &say, online);
            self.next_voice_id += 1;
            self.voice_wait = Some(VoiceWait {
                id,
                cue: c.clone(),
                text: say,
                deadline: Instant::now() + crate::voice::VOICE_WAIT,
            });
        } else if let Some(n) = cue_name {
            self.cue(n);
        }
        if let Some(c) = &mut self.conv {
            c.heard = heard.to_string();
            c.answer = answer.clone();
            c.transcript_at = Some(Instant::now());
        }
        if answer.is_empty() && replay_for.is_none() {
            self.close("reflex");
            self.go_idle();
            for c in after {
                self.ui(c);
            }
            return;
        }
        self.ui(UiCommand::Heard(heard.to_string()));
        self.ui(UiCommand::Answer(answer));
        self.wave.clear();
        // A replay ends the view when it has played (AudioEvent::Finished); this is the
        // fallback.
        self.local_until =
            Some(Instant::now() + replay_for.map_or(LOCAL_ANSWER, |d| d + Duration::from_secs(2)));
        self.set_phase(Phase::Speaking);
        for c in after {
            self.ui(c);
        }
    }

    /// "Radio", "cambia stazione", "spegni la radio": the radio's reflexes ([`radio_plan`]), and
    /// the answer they show and say.
    fn radio_reflex(&mut self, cmd: &Reflex) -> String {
        let Some(r) = self.d.radio.clone() else {
            return self.reflex_text("reflex_radio_unavailable", &[]);
        };
        // The news are no station: "radio" during them goes back to one.
        let playing = r
            .status()
            .filter(|s| s.sounding() && !s.news)
            .map(|s| s.station);
        let target = match cmd {
            Reflex::RadioNext => r.next_target(),
            Reflex::News => r.news_source().map(|s| crate::radio::Station {
                name: s.name,
                url: s.url,
                ..Default::default()
            }),
            _ => r.resume_target(),
        };
        match radio_plan(cmd, r.is_on(), playing.as_ref(), target.as_ref()) {
            RadioPlan::Do(c, key, station) => {
                if c == crate::radio::Command::News {
                    self.news_asked = super::media::NewsAsked::by_voice();
                }
                self.radio_command(c);
                self.reflex_text(key, &[("station", &station)])
            }
            RadioPlan::Say(key, station) => self.reflex_text(key, &[("station", &station)]),
        }
    }

    /// "Metti la pioggia", "togli il camino", "spegni i suoni", "spegni i suoni fra mezz'ora":
    /// the background sounds' reflexes ([`sounds_plan`]); the command takes the screen's road
    /// ([`Self::sounds_command`]), so a refusal reaches the screen as the engine's own.
    fn sounds_reflex(&mut self, cmd: &Reflex) -> String {
        let Some(s) = self.d.sounds.clone() else {
            // Not offered with the sounds off (`reflex` sends these to Home Assistant).
            return String::new();
        };
        let plan = sounds_plan(cmd, &s.status());
        let (key, sound, minutes) = match &plan {
            SoundsPlan::Do(_, key, sound, minutes) | SoundsPlan::Say(key, sound, minutes) => {
                (*key, sound.clone(), minutes.to_string())
            }
        };
        let name = if sound.is_empty() {
            String::new()
        } else {
            self.reflex_text(&sound_name_key(&sound), &[])
        };
        if let SoundsPlan::Do(c, ..) = plan {
            self.sounds_command(c);
        }
        self.reflex_text(key, &[("sound", &name), ("minutes", &minutes)])
    }

    /// A command for the background sounds, from the screen, the panel or a reflex.
    pub(super) fn sounds_command(&mut self, c: crate::sounds::Command) {
        match &self.d.sounds {
            Some(s) => s.command(c),
            None => {
                log::info!(event = "sounds_off"; "sounds: not enabled, {c:?} refused");
                self.ui(UiCommand::Sounds(crate::sounds::Event::Refused(
                    crate::sounds::Refusal::Disabled,
                )));
            }
        }
    }

    /// The reflex's answer still on screen (not stopped, not replaced by a new conversation).
    fn reflex_showing(&self) -> bool {
        self.phase == Phase::Speaking && self.local_until.is_some()
    }

    /// The voice of a reflex's answer: played if still awaited, else (late) dropped.
    pub(super) fn on_voice(&mut self, r: crate::voice::VoiceReply) {
        if self.morning_voice(&r) || self.recipe_voice(&r) {
            return;
        }
        if self.asking_voice.as_ref().is_some_and(|a| a.voice == r.id) {
            self.on_ask_voice(r.speech);
            return;
        }
        if let Some((id, until)) = self.notice_wait
            && id == r.id
        {
            self.notice_wait = None;
            if let Some(sp) = r.speech
                && Instant::now() < until
                && self.phase != Phase::Ringing
            {
                let s = self.d.player.open_stream(sp.format);
                if let Err(e) = s.push(&sp.pcm) {
                    log::warn!("question notice: {e}");
                }
                s.finish();
                self.notice_until = Some(Instant::now() + sp.duration());
                self.duck_music(self.phase);
                log::info!(event = "question_notice", seconds = sp.duration().as_secs_f64(); "question notice said aloud");
            }
            return;
        }
        // The words of a timer that rang: said, then the bell.
        if let Some((id, until)) = self.ring_wait
            && id == r.id
        {
            self.ring_wait = None;
            let mut after = Duration::ZERO;
            if let Some(sp) = r.speech
                && Instant::now() < until
                && self.phase == Phase::Ringing
            {
                let s = self.ring_player().open_stream(sp.format);
                if let Err(e) = s.push(&sp.pcm) {
                    log::warn!("ring voice: {e}");
                }
                s.finish();
                after = sp.duration() + Duration::from_millis(400);
                self.speaking_since = Some(Instant::now());
                self.speaking_len = Some(sp.duration());
                log::info!(event = "ring_voice", seconds = sp.duration().as_secs_f64(); "the ringing said aloud: {:?}", self.speaking_text);
                self.ring_speech = Some(s);
            }
            if self.phase == Phase::Ringing {
                self.bell_at = Some(Instant::now() + after);
            }
            return;
        }
        // Words of a UiEvent::Say: played if they came in time and nothing else speaks.
        if let Some((id, until)) = self.say_wait
            && id == r.id
        {
            self.say_wait = None;
            if let Some(sp) = r.speech
                && Instant::now() < until
                && !self.speaker_busy()
                && matches!(self.phase, Phase::Home | Phase::Offline)
            {
                let s = self.d.player.open_stream(sp.format);
                if let Err(e) = s.push(&sp.pcm) {
                    log::warn!("say: {e}");
                }
                s.finish();
                log::info!(event = "say", seconds = sp.duration().as_secs_f64(); "said aloud");
            }
            return;
        }
        let Some(w) = self.voice_wait.take_if(|w| w.id == r.id) else {
            log::debug!("voice {}: too late, not played", r.id);
            return;
        };
        if !self.reflex_showing() {
            return;
        }
        let Some(sp) = r.speech else {
            log::info!(event = "reflex_voice", voiced = false; "no voice for {:?}: the sound", w.text);
            self.d.player.play(&w.cue);
            return;
        };
        self.play_own(std::slice::from_ref(&sp), &w.text);
    }

    /// Words of his own, in one voice, played as an answer of his: the view ends with them.
    pub(super) fn play_own(&mut self, speech: &[crate::voice::Speech], text: &str) {
        let Some(format) = speech.first().map(|s| s.format) else {
            return;
        };
        let s = self.d.player.open_stream(format);
        // "Ripeti" repeats it as it repeats Home Assistant's answers.
        self.tape.start(format);
        let mut dur = Duration::ZERO;
        // One voice has one format.
        for sp in speech.iter().filter(|s| s.format == format) {
            if let Err(e) = s.push(&sp.pcm) {
                log::warn!("reflex voice: {e}");
            }
            self.tape.push(&sp.pcm);
            dur += sp.duration();
        }
        s.finish();
        self.tape.commit(text, Instant::now());
        self.speaking_since = Some(Instant::now());
        self.speaking_len = Some(dur);
        log::info!(event = "reflex_voice", voiced = true, seconds = dur.as_secs_f64(); "reflex answer said aloud ({:.1} s)", dur.as_secs_f64());
        if let Some(old) = self.replay.replace(s) {
            old.abort();
        }
        // The view ends when it has played (AudioEvent::Finished, as a replay); the fallback.
        self.local_until = Some(Instant::now() + dur + Duration::from_secs(2));
    }

    /// The voice did not come in time: the reflex's sound, as offline.
    pub(super) fn voice_late(&mut self) {
        if let Some(w) = self.voice_wait.take() {
            log::info!(event = "reflex_voice", voiced = false, late = true; "the voice is late for {:?}: the sound", w.text);
            if self.reflex_showing() {
                self.d.player.play(&w.cue);
            }
        }
    }

    /// "Non disturbare" on until then, or off.
    pub(super) fn set_dnd(&mut self, until: Option<u64>) {
        self.dnd_until = until;
        log::info!(event = "do_not_disturb", until = until.map_or(-1, |u| u as i64); "do not disturb {}", until.map_or("off".to_string(), |u| format!("until {u}")));
    }

    pub(super) fn dnd(&self, now: f64) -> bool {
        self.dnd_until.is_some_and(|u| now < u as f64)
    }

    /// Night hours of Settings → Screen, now.
    pub(super) fn night(&self) -> bool {
        self.d.settings.as_ref().is_some_and(|s| {
            let (on, start, end) = s.night();
            crate::ui::screen::is_night(
                crate::alarms::Now::at(self.now() as i64).hour,
                on,
                start,
                end,
            )
        })
    }

    /// A duration as words to say ("5 minuti e 30 secondi"), not as the screen's "05:30".
    pub(super) fn said_duration(&self, secs: f64) -> String {
        let parts: Vec<String> = duration_parts(secs)
            .into_iter()
            .map(|(unit, n)| {
                let key = format!("say_{unit}{}", if n == 1 { "" } else { "s" });
                self.reflex_text(&key, &[("n", &n.to_string())])
            })
            .collect();
        match parts.split_last() {
            Some((last, rest)) if !rest.is_empty() => {
                let and = self.reflex_text("say_and", &[]);
                format!("{} {and} {last}", rest.join(", "))
            }
            Some((last, _)) => last.clone(),
            None => self.reflex_text("say_seconds", &[("n", "0")]),
        }
    }

    /// Words of the body's own (locales/<lang>.toml) with `{x}` replaced: the reflexes' answers,
    /// and what is said with the reflexes off too (a question's end, a ringing alarm).
    pub(super) fn reflex_text(&self, key: &str, args: &[(&str, &str)]) -> String {
        let mut t = self.words.as_ref().map_or(key, |l| l.text(key)).to_string();
        for (k, v) in args {
            t = t.replace(&format!("{{{k}}}"), v);
        }
        t
    }
}

/// The radio's reflexes: `on` = a station is current, `playing` = the one sounding, `target` =
/// what the command would play (the radio's [`crate::radio::Radio::resume_target`] or
/// `next_target`). "Radio" while a station plays changes nothing (no restart of its stream);
/// with nothing to play (no favourite, none played yet) it says where to choose them; "spegni
/// la radio" leaves AirPlay's music alone. For the news `target` is their source.
pub fn radio_plan(
    cmd: &Reflex,
    on: bool,
    playing: Option<&crate::radio::Station>,
    target: Option<&crate::radio::Station>,
) -> RadioPlan {
    use crate::radio::Command;
    let say = |key| RadioPlan::Say(key, String::new());
    match cmd {
        Reflex::RadioOff if on => RadioPlan::Do(Command::Stop, "reflex_radio_off", String::new()),
        Reflex::RadioOff => say("reflex_radio_not_on"),
        Reflex::News => match target {
            Some(t) => RadioPlan::Do(Command::News, "reflex_news", t.name.clone()),
            None => say("reflex_news_none"),
        },
        _ => {
            let next = *cmd == Reflex::RadioNext;
            match (target, playing) {
                (None, _) => say("reflex_radio_none"),
                (Some(t), Some(p)) if !next || t.key() == p.key() => {
                    RadioPlan::Say("reflex_radio_already", p.name.clone())
                }
                (Some(t), _) => RadioPlan::Do(
                    if next { Command::Next } else { Command::Resume },
                    "reflex_radio_on",
                    t.name.clone(),
                ),
            }
        }
    }
}

/// What a background sounds' reflex does: a command and the answer's key, or only an answer;
/// with the sound's key (for `{sound}`, "" for none) and the timer's minutes (`{minutes}`).
#[derive(Debug, Clone, PartialEq)]
pub enum SoundsPlan {
    Do(crate::sounds::Command, &'static str, String, u32),
    Say(&'static str, String, u32),
}

/// The background sounds' reflexes against what is on now. A sound already on, or off when it
/// is turned off, changes nothing; a fifth sound still goes to the sounds (they refuse it, and
/// the screen shows their refusal) and the answer is the screen's words for it; a sleep timer
/// with nothing on is only said.
pub fn sounds_plan(cmd: &Reflex, st: &crate::sounds::Status) -> SoundsPlan {
    use crate::sounds::{Command, MAX_ON};
    let say = |key, sound: &str| SoundsPlan::Say(key, sound.to_string(), 0);
    let is_on = |k: &str| st.sounds.iter().find(|s| s.key == k).map(|s| s.on);
    match cmd {
        Reflex::SoundOn { sound } => match is_on(sound) {
            None => say("reflex_sound_missing", ""),
            Some(true) => say("reflex_sound_already", sound),
            Some(false) => SoundsPlan::Do(
                Command::On(sound.clone()),
                if st.on >= MAX_ON {
                    "sounds_too_many"
                } else {
                    "reflex_sound_on"
                },
                sound.clone(),
                0,
            ),
        },
        Reflex::SoundOff { sound } => match is_on(sound) {
            None => say("reflex_sound_missing", ""),
            Some(true) => SoundsPlan::Do(
                Command::Off(sound.clone()),
                "reflex_sound_off",
                sound.clone(),
                0,
            ),
            Some(false) => say("reflex_sound_not_on", sound),
        },
        Reflex::SoundsOff if st.on > 0 => {
            SoundsPlan::Do(Command::AllOff, "reflex_sounds_off", String::new(), 0)
        }
        Reflex::SoundsOff => say("reflex_sounds_none_on", ""),
        Reflex::SoundsTimer { minutes } if st.on > 0 => SoundsPlan::Do(
            Command::Timer(Some(*minutes)),
            "reflex_sounds_timer",
            String::new(),
            *minutes,
        ),
        Reflex::SoundsTimer { .. } => say("reflex_sounds_timer_nothing", ""),
        _ => say("", ""),
    }
}

/// The locale key of a sound's name ("summer-night" → "sound_summer_night").
pub fn sound_name_key(key: &str) -> String {
    format!("sound_{}", key.replace('-', "_"))
}

/// The next 07:00 after `now`, given the local time of day `local` (seconds since midnight).
/// A daylight saving change that night moves it by an hour: harmless for "until the morning".
pub(super) fn next_morning(now: i64, local: i64) -> u64 {
    let at = now - local + MORNING_HOUR * 3600;
    (if at <= now { at + 86_400 } else { at }) as u64
}

/// A duration in whole hours, minutes and seconds (rounded up, as the screen shows it), the
/// units that are not zero: [("hour", 1), ("second", 5)].
pub(super) fn duration_parts(secs: f64) -> Vec<(&'static str, u64)> {
    let s = secs.max(0.0).ceil() as u64;
    [
        ("hour", s / 3600),
        ("minute", s / 60 % 60),
        ("second", s % 60),
    ]
    .into_iter()
    .filter(|(_, n)| *n > 0)
    .collect()
}

pub(super) fn quiet_after_command(text: &str) -> bool {
    let t = text.trim();
    !t.is_empty() && !t.ends_with('?') && t.split_whitespace().count() <= QUIET_MAX_WORDS
}

/// Stop pressed (the button) while listening in a conversation the wake word opened: the
/// wake word heard something else, so its recording is kept as a false alarm (like the
/// "Falso allarme" button).
pub fn stop_is_a_false_wake(phase: Phase, trigger: Option<crate::conversation::Trigger>) -> bool {
    phase == Phase::Listening && trigger == Some(crate::conversation::Trigger::Wake)
}

/// What a radio reflex does: a command for the radio and the answer's key, or only an answer
/// (with the station's name for `{station}`).
#[derive(Debug, Clone, PartialEq)]
pub enum RadioPlan {
    Do(crate::radio::Command, &'static str, String),
    Say(&'static str, String),
}

/// After a house command that went through, an answer this short only confirms it ("Fatto.",
/// "Ho acceso la luce del soggiorno."): not spoken. A question or a longer answer (something
/// failed, or the user also asked something) still is.
const QUIET_MAX_WORDS: usize = 8;

/// The morning do not disturb lasts until (local time).
pub(super) const MORNING_HOUR: i64 = 7;

/// The voice's pace when the length of a phrase is not known yet (Home Assistant's answer still
/// arriving): characters a second.
const VOICE_CHARS_PER_S: f32 = 14.0;
