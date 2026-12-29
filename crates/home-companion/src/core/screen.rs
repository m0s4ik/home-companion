// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What the screen asks, and the brain's questions on it.

use super::*;

impl Core {
    pub(super) fn on_ui(&mut self, e: UiEvent) {
        log::debug!("ui: {e:?}");
        match e {
            UiEvent::Talk if self.mic_switch_off => {
                // It would listen to silence: the card says why.
                self.ui(UiCommand::MicSwitch(false));
            }
            UiEvent::Talk => match self.phase {
                Phase::Home | Phase::Offline | Phase::Error => {
                    self.start_conversation(Trigger::Talk)
                }
                Phase::Ringing => {
                    self.stop_bell();
                    self.start_conversation(Trigger::Talk);
                }
                _ => {}
            },
            UiEvent::Stop => {
                let trigger = self.conv.as_ref().map(|c| c.trigger);
                if stop_is_a_false_wake(self.phase, trigger) {
                    // Andrea, 2026-11-15: Stop right after the wake word means it woke by mistake.
                    log::info!(event = "false_wake", via = "stop"; "Stop while listening after the wake word: a false alarm");
                    self.on_false_wake("stop");
                } else {
                    self.on_stop();
                }
            }
            UiEvent::FalseWake => self.on_false_wake("button"),
            UiEvent::Intercom(c) => self.on_intercom(c),
            UiEvent::Question(id, text) => self.on_question(id, text, false, false),
            UiEvent::PinQuestion(id, text) => self.on_question(id, text, true, false),
            UiEvent::CancelQuestion { id, text, pin } => self.on_question(id, text, pin, true),
            UiEvent::QuestionAnswer { id, yes } => {
                self.on_question_answer(id, yes, crate::brain_link::Via::Screen)
            }
            UiEvent::PinAnswer(id) => {
                self.on_question_answer(id, true, crate::brain_link::Via::Pin)
            }
            UiEvent::QuestionPending(id, until_ms) => self.on_question_pending(id, until_ms),
            UiEvent::QuestionClosed { id, yes, via } => self.on_question_closed(id, yes, &via),
            UiEvent::MessageOk(_) => {
                if !self.ringing.is_empty() {
                    log::info!(event = "bell_stopped", by = "ok"; "bell stopped (OK)");
                    self.stop_bell();
                }
            }
            UiEvent::Language(code) => {
                if let Some(s) = &self.d.settings {
                    s.save_language(&code);
                }
                self.words = load_words(&self.cfg.locales_dir, &code);
                if let Some(r) = &mut self.d.reflexes {
                    r.set_language(&code);
                }
            }
            UiEvent::HomeAssistant => log::info!("Home Assistant button: dashboards are M6"),
            UiEvent::Suspend => self.suspend(),
            UiEvent::WakeSensitivity(s) => {
                if let Some(st) = &self.d.settings {
                    st.save_wake_sensitivity(s);
                }
                self.d.mic.set_wake_sensitivity(s);
            }
            UiEvent::ConversationMode(on) => {
                log::info!(event = "conversation_mode", on = on; "conversation mode {}", if on { "on" } else { "off" });
                self.conversation_mode = on;
            }
            UiEvent::ConversationMax(n) => {
                log::info!(event = "conversation_max", times = n; "conversation mode: {n} in a row at most");
                self.follow_up_max = n;
            }
            UiEvent::ControlTile(k) => self.on_control_tile(&k),
            UiEvent::MusicToggle if self.radio_is_music() => {
                self.radio_command(crate::radio::Command::Toggle)
            }
            UiEvent::MusicNext if self.radio_is_music() => {
                self.radio_command(crate::radio::Command::Next)
            }
            UiEvent::MusicPrevious if self.radio_is_music() => {
                self.radio_command(crate::radio::Command::Previous)
            }
            UiEvent::Radio(c) => self.radio_command(c),
            UiEvent::Sounds(c) => self.sounds_command(c),
            UiEvent::MusicToggle => self.on_music_toggle(),
            UiEvent::MusicNext => self.music_remote(crate::airplay::Remote::Next),
            UiEvent::HouseDone => self.on_house_done(),
            UiEvent::LaterSet => {
                if let Some(c) = &mut self.conv {
                    c.for_later = true;
                }
                self.on_house_done();
            }
            UiEvent::LaterNotSet(text) if self.question.is_some() => {
                self.after_question.push(text);
            }
            UiEvent::LaterNotSet(text) => {
                if self.phase != Phase::Ringing && !self.dnd(now_unix()) {
                    self.cue("error");
                }
                self.notice(&text);
            }
            UiEvent::MirrorStop => {
                if let Some(m) = &self.d.music {
                    m.drop_session();
                }
            }
            UiEvent::MusicPrevious => self.music_remote(crate::airplay::Remote::Previous),
            // The screen's tile: as the reflex would (the core's side of it, the sounds, is
            // the reflexes'; the screen hears it back as UiCommand::DoNotDisturb).
            UiEvent::DoNotDisturb(until) => {
                log::info!(event = "dnd", on = until.is_some(), by = "control"; "do not disturb {}", if until.is_some() { "on" } else { "off" });
                self.set_dnd(until);
                self.ui(UiCommand::DoNotDisturb(until));
            }
            UiEvent::TimerStart(secs, name) => {
                let id = self.d.timers.start_local(name, secs, now_unix());
                log::info!(event = "timer_started", id = id.as_str(), seconds = secs, by = "touch"; "timer {id}: {secs} s (touch)");
                self.refresh_rows(true);
            }
            UiEvent::TimerPause(id) => {
                self.d.timers.toggle_pause(&id, now_unix());
                self.refresh_rows(true);
            }
            UiEvent::TimerCancel(id) => {
                if self.d.timers.cancel(&id).is_some() {
                    log::info!(event = "timer_cancelled", id = id.as_str(), by = "touch"; "timer {id} cancelled (touch)");
                }
                self.refresh_rows(true);
            }
            UiEvent::Snooze => {
                if self.phase == Phase::Ringing {
                    let name = self
                        .ringing
                        .first()
                        .and_then(|id| self.d.timers.get(id))
                        .map(|t| t.label());
                    self.stop_bell();
                    let id = self.d.timers.start_local(name, 60, now_unix());
                    log::info!(event = "timer_snoozed", id = id.as_str(); "one more minute: {id}");
                    self.refresh_rows(true);
                }
            }
            UiEvent::AlarmSave(h, m, days) => {
                let id = self.d.alarms.add(h, m, days);
                log::info!(event = "alarm_set", id = id, days = days; "alarm {h:02}:{m:02} set");
                self.ui(UiCommand::Alarms(self.d.alarms.list().to_vec()));
            }
            UiEvent::AlarmToggle(id, on) => {
                self.d.alarms.set_on(id, on);
                self.ui(UiCommand::Alarms(self.d.alarms.list().to_vec()));
            }
            UiEvent::Notice(on) => {
                self.noticing = on;
                self.refresh_stop_listening();
            }
            UiEvent::AlarmDelete(id) => {
                self.d.alarms.remove(id);
                self.ui(UiCommand::Alarms(self.d.alarms.list().to_vec()));
            }
            UiEvent::CountdownTick => {
                if !self.speaker_busy() {
                    self.cue("tick");
                }
            }
            UiEvent::Tap => {
                // Not over an answer, the bell or a stream (the speaker is busy then), and not
                // with do not disturb (the buttons are silent then, as the cards).
                if !self.speaker_busy()
                    && !matches!(self.phase, Phase::Speaking | Phase::Ringing)
                    && !self.dnd(now_unix())
                {
                    self.cue("tap");
                }
            }
            UiEvent::Home => {
                if !self.speaker_busy()
                    && !matches!(self.phase, Phase::Speaking | Phase::Ringing)
                    && !self.dnd(now_unix())
                {
                    self.cue("home");
                }
            }
            UiEvent::Say(text) => {
                if !self.speaker_busy() && !matches!(self.phase, Phase::Speaking | Phase::Ringing) {
                    self.cue("success");
                }
                if let Some(v) = &self.d.voice
                    && !self.dnd(now_unix())
                {
                    let id = self.next_voice_id;
                    self.next_voice_id += 1;
                    v.say(id, &text, self.ha.is_connected());
                    self.say_wait = Some((id, Instant::now() + Duration::from_secs(6)));
                }
            }
            UiEvent::Failed => {
                if !self.speaker_busy()
                    && !matches!(self.phase, Phase::Speaking | Phase::Ringing)
                    && !self.dnd(now_unix())
                {
                    self.cue("error");
                }
            }
            UiEvent::Success => {
                if !self.speaker_busy() && !matches!(self.phase, Phase::Speaking | Phase::Ringing) {
                    self.cue("success");
                }
            }
            UiEvent::Reminder => {
                if self.dnd(now_unix()) {
                    log::info!("card sound muted (do not disturb)");
                } else if !self.speaker_busy() {
                    self.cue("reminder");
                }
            }
            UiEvent::Screenshot => {
                let ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0);
                // Keep the last 20 (SIGUSR2 on the device can be sent at any time).
                if let Ok(rd) = std::fs::read_dir(&self.cfg.screenshot_dir) {
                    let mut old: Vec<PathBuf> = rd
                        .flatten()
                        .map(|e| e.path())
                        .filter(|p| {
                            p.file_name()
                                .is_some_and(|n| n.to_string_lossy().starts_with("home-companion-"))
                        })
                        .collect();
                    old.sort();
                    let extra = old.len().saturating_sub(19);
                    for p in old.into_iter().take(extra) {
                        let _ = std::fs::remove_file(p);
                    }
                }
                self.ui(UiCommand::Screenshot(
                    self.cfg
                        .screenshot_dir
                        .join(format!("home-companion-{ms}.png")),
                ));
            }
        }
    }

    /// The whole device to sleep (suspend.rs), from the home screen only. Blocks the core
    /// until the device is back: nothing runs while it sleeps anyway.
    pub(super) fn suspend(&mut self) {
        if !matches!(self.phase, Phase::Home | Phase::Offline) {
            log::info!("suspend: not now ({})", self.phase.name());
            return;
        }
        let now = now_unix();
        let next = crate::suspend::next_ring(&self.d.timers, &self.d.alarms, now);
        let alarm = crate::suspend::alarm_in(now, next);
        let dry = crate::suspend::dry_run();
        log::info!(
            event = "suspend", rtc_alarm_s = alarm.map_or(-1, |a| a as i64), dry_run = dry;
            "suspend: going to sleep{}{}",
            alarm.map_or(String::new(), |a| format!(", RTC alarm in {a} s for the next timer or alarm")),
            if dry { " (dry run)" } else { "" }
        );
        self.summary.suspends.push(alarm);
        self.ui(UiCommand::Suspending);
        // Let the screen go dark first.
        std::thread::sleep(Duration::from_millis(400));
        match crate::suspend::suspend(alarm, dry) {
            Ok(slept) => {
                log::info!(event = "resume", slept_s = slept.as_secs_f64(); "resume: slept {:.0} s", slept.as_secs_f64())
            }
            Err(e) => log::error!("suspend: {e}"),
        }
        if dry {
            std::thread::sleep(Duration::from_secs(2));
        }
        // The key that woke the device is not a volume step.
        crate::ui::keycombo::resumed_shared();
        self.ui(UiCommand::Resumed);
        self.refresh_rows(true);
    }

    /// The brain's question `id` is on the screen. While the character works on the request
    /// that asked it (thinking, or saying it), the spoken question is dropped (the screen shows
    /// it) and the microphone opens at once for "sì" or "no": a new conversation answering
    /// `id`. Any other time (home, a bell, an announcement) only the pop-up. One that needs the
    /// PIN is said, and then nothing listens.
    fn on_question(&mut self, id: i64, text: String, pin: bool, cancels: bool) {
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

    /// A notice about the question said aloud ("Chiudo la tapparella.", "Va bene, lascio
    /// stare."), never with do not disturb (the cues are enough there).
    pub(super) fn notice(&mut self, text: &str) {
        if text.is_empty() || self.dnd(now_unix()) {
            return;
        }
        if let Some(v) = &self.d.voice {
            let id = self.next_voice_id;
            self.next_voice_id += 1;
            v.say(id, text, self.ha.is_connected());
            self.notice_wait = Some((id, Instant::now() + Duration::from_secs(4)));
        }
    }

    /// Yes or No touched: the answer goes to the brain; the conversation that waited for it
    /// (or the one that asked it) ends without a word.
    fn on_question_answer(&mut self, id: i64, yes: bool, via: crate::brain_link::Via) {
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
    fn on_question_pending(&mut self, id: i64, until_ms: u64) {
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
    fn on_question_closed(&mut self, id: i64, yes: Option<bool>, via: &str) {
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

    /// Stop (the button, the stop word, "Falso allarme"). In the conversation opened to hear
    /// the answer to the brain's question, or in the second a spoken yes can be taken back, it
    /// is a No; never otherwise (a question open on the screen stays).
    pub(super) fn on_stop(&mut self) {
        log::info!(event = "stop", phase = self.phase.name(); "Stop pressed in {}", self.phase.name());
        self.cancel_check("stop");
        if self.intercom_stop() {
            return;
        }
        if let Some(a) = self.asking_voice.take() {
            // "No" or "stop" over the question being said: a No.
            log::info!(event = "question_answer", id = a.id, yes = false, via = "stop"; "question {}: no (stop over the question)", a.id);
            if let Some(s) = a.stream {
                s.abort();
            }
            self.brain_send(crate::brain_link::confirm_answer(
                a.id,
                false,
                crate::brain_link::Via::Stop,
            ));
            self.go_idle();
            return;
        }
        let answering = self
            .conv
            .as_ref()
            .and_then(|c| c.answering)
            .filter(|_| self.phase.in_conversation());
        let confirming = self.confirming_now();
        if let Some(id) = answering.or(confirming) {
            log::info!(event = "question_answer", id = id, yes = false, via = "stop"; "question {id}: no (stop)");
            self.brain_send(crate::brain_link::confirm_answer(
                id,
                false,
                crate::brain_link::Via::Stop,
            ));
            if let Some(c) = self.conv.as_mut().filter(|c| c.answering == Some(id)) {
                c.answering = None;
            }
            if answering.is_none() && matches!(self.phase, Phase::Home | Phase::Offline) {
                return;
            }
        }
        self.stop_conversation();
    }

    /// What Stop does to what is going on (no answer to the brain's question).
    pub(super) fn stop_conversation(&mut self) {
        if self.phase == Phase::Listening && self.gate.is_some() {
            // Held back for the reflexes: Home Assistant never heard of it.
            if let (Some(g), Some(r)) = (self.gate.take(), &self.d.reflexes) {
                if g.st.is_some() && g.want.is_none() {
                    r.link.send(ReflexRequest::End(g.id));
                }
            }
            self.mic_idle();
            self.d.mic.request_reset();
            self.stop_recorder();
            self.close("stopped");
            self.listen_deadline = None;
            self.go_idle();
            return;
        }
        if self.phase == Phase::Speaking && self.local_until.take().is_some() {
            if let Some(s) = self.replay.take() {
                s.abort();
            }
            self.voice_wait = None;
            self.close("stopped");
            self.go_idle();
            return;
        }
        match self.phase {
            Phase::Listening => {
                self.mic_idle();
                self.d.mic.request_reset();
                // Home Assistant ends speech-to-text ("Client requested pipeline to stop").
                self.send(&Message::AudioStop { timestamp: None });
                self.stop_recorder();
                if let Some(c) = &mut self.conv {
                    c.swallow(Swallow::Stopped);
                    c.audio_stop_sent = true;
                }
                self.silence_turn();
                self.listen_deadline = None;
                self.think_deadline = Some(Instant::now() + self.cfg.think_timeout);
                self.go_idle();
            }
            Phase::Thinking => {
                // The pipeline cannot be cancelled (design section 3): the answer is swallowed.
                // Before the transcript, our microphone stream is also ended formally with
                // `audio-stop` (Home Assistant ignores it once its own end of speech came).
                self.end_stream();
                if let Some(c) = &mut self.conv {
                    c.swallow(Swallow::Stopped);
                }
                self.silence_turn();
                self.go_idle();
            }
            Phase::Speaking => {
                if let Some(c) = &mut self.conv {
                    if let Some(s) = c.stream.take() {
                        s.abort();
                    }
                }
                self.send_played();
                self.close("stopped");
                self.go_idle();
            }
            Phase::Ringing => self.stop_bell(),
            Phase::Home | Phase::Offline => {
                // Stop at home silences what sounds: the music first (paused), else the
                // background sounds (off, with their fade). In a conversation it touches neither.
                if let Some(r) = self.d.radio.as_ref().filter(|r| r.sounding()) {
                    r.command(crate::radio::Command::Pause);
                } else if let Some(m) = self.d.music.as_ref().filter(|m| m.playing()) {
                    m.mute();
                } else if let Some(s) = self.d.sounds.as_ref().filter(|s| s.sounding()) {
                    log::info!(event = "sounds_stop", by = "stop"; "Stop at home: the background sounds off");
                    s.command(crate::sounds::Command::AllOff);
                }
            }
            _ => {}
        }
    }

    /// The current conversation's answer will not be heard: its turn ends now with nothing
    /// said (or, before the transcript, when Home Assistant's words come).
    fn silence_turn(&mut self) {
        let Some(id) = self.conv.as_ref().map(|c| c.id) else {
            return;
        };
        self.turn_of(id).silenced = true;
        self.end_turn_unheard(id);
    }

    /// The microphone is off, on the screen or by the device's switch.
    pub(super) fn mic_off(&self) -> bool {
        self.mic_muted || self.mic_switch_off
    }

    /// Back to waiting for the wake word, or to nothing while the microphone is switched off.
    pub(super) fn mic_idle(&self) {
        self.d.mic.set(if self.mic_off() {
            MicMode::Off
        } else {
            MicMode::Wake
        });
    }
}
