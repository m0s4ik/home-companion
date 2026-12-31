// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Home Assistant's side of a conversation: its messages, the answer's words and audio, its errors.

use super::*;

impl Core {
    /// Home Assistant's side of the satellite changed: told before the screen redraws.
    fn set_ha(&mut self, ha: HaLink) {
        self.ha = ha;
        self.d.presence.set(self.ha_ready());
    }

    pub(super) fn on_server(&mut self, e: ServerEvent) {
        match e {
            ServerEvent::Connected(peer) => {
                self.set_ha(HaLink::Connected {
                    paused: false,
                    ready: false,
                });
                log::info!(event = "connected", peer = peer.to_string().as_str(); "connected from {peer}");
            }
            ServerEvent::Disconnected(peer, reason) => {
                let was_ready = matches!(self.ha, HaLink::Connected { ready: true, .. });
                self.set_ha(HaLink::Disconnected);
                let reason = match reason {
                    Disconnect::Io(s) => format!("io: {s}"),
                    r => format!("{r:?}").to_lowercase(),
                };
                if was_ready || self.conv.is_some() {
                    log::info!(event = "disconnected", peer = peer.to_string().as_str(), reason = reason.as_str(); "{peer} disconnected ({reason})");
                } else {
                    log::debug!("{peer} disconnected ({reason}) before run-satellite (a probe)");
                }
                self.stray_audio = false;
                self.late.clear();
                self.opening = None;
                self.intercom_drop();
                if let Some(r) = self.run.clone() {
                    self.end_turn(r.conv, "");
                    self.run = None;
                }
                if self.gate.as_ref().is_some_and(|g| g.want.is_some()) {
                    // Held for Home Assistant: it is gone.
                    self.release_waiting();
                    return;
                }
                if self.gate.is_some() || self.local_until.is_some() {
                    // A reflex in progress does not need Home Assistant.
                    return;
                }
                if self.conv.is_some() {
                    self.stop_recorder();
                    self.close("disconnected");
                }
                self.go_idle();
            }
            ServerEvent::Rejected(peer) => log::debug!("rejected {peer}: not in satellite.allowed"),
            ServerEvent::Message(m) => self.on_message(m),
        }
    }

    fn on_message(&mut self, m: Message) {
        let pipeline = matches!(
            m,
            Message::Transcript(_)
                | Message::Synthesize(_)
                | Message::AudioStart { .. }
                | Message::AudioChunk { .. }
                | Message::AudioStop { .. }
                | Message::VoiceStarted { .. }
                | Message::VoiceStopped { .. }
                | Message::Error { .. }
        );
        if pipeline && self.open_audio(&m) {
            return;
        }
        self.dispatch(m, pipeline);
    }

    /// A message, once what it belongs to can be told (`pipeline`: of a run, or an announcement).
    pub(super) fn dispatch(&mut self, m: Message, pipeline: bool) {
        if pipeline {
            let audio = matches!(
                m,
                Message::AudioStart { .. } | Message::AudioChunk { .. } | Message::AudioStop { .. }
            );
            // A message for the queue, also in the middle of a run.
            let start = matches!(m, Message::AudioStart { .. });
            let stray = audio && (self.stray_audio || (start && self.message_waits_here()));
            if !stray && self.late_takes(&m) {
                return;
            }
            if let Some(r) = &mut self.run {
                r.last_heard = Instant::now();
                r.answered |= matches!(m, Message::Synthesize(_));
                r.understood |= matches!(m, Message::Transcript(_) | Message::Synthesize(_));
            }
            let conv = self.conv.as_ref().map(|c| (c.id, c.trigger));
            if stray {
                return self.on_stray_audio(m);
            }
            if let Some(r) = &mut self.run {
                r.voice = late::next_timestamp(r.voice, &m);
            }
            match (&self.run, conv) {
                // The current conversation's run.
                (Some(r), Some((id, _))) if r.conv == id => {}
                // A run whose conversation is gone or replaced.
                (Some(_), _) => return self.on_previous_run(m),
                // Audio with no run: an announcement (or its end), unless a conversation of
                // ours is on (held back for the reflexes): then it is swallowed.
                (None, Some((_, t))) if t != Trigger::Announcement && audio => {
                    return self.on_stray_audio(m);
                }
                (None, None) if (self.stray_audio || self.rec.is_some()) && audio => {
                    return self.on_stray_audio(m);
                }
                (None, _) if audio => {}
                // Its words after its audio (Home Assistant may send them in either order).
                (None, Some((id, _))) if self.last_run_conv == Some(id) => {}
                (None, _) => {
                    log::debug!("{} with no run open: ignored", m.kind());
                    return;
                }
            }
        }
        match m {
            Message::Describe | Message::Ping { .. } | Message::Pong { .. } | Message::Info(_) => {
                log::trace!("{}", m.kind())
            }
            Message::RunSatellite => {
                if let HaLink::Connected { .. } = self.ha {
                    self.set_ha(HaLink::Connected {
                        paused: false,
                        ready: true,
                    });
                }
                log::info!(event = "run_satellite"; "run-satellite");
                if matches!(self.phase, Phase::Offline | Phase::Home) {
                    self.go_idle();
                }
            }
            Message::PauseSatellite => {
                if let HaLink::Connected { ready, .. } = self.ha {
                    self.set_ha(HaLink::Connected {
                        paused: true,
                        ready,
                    });
                }
                log::info!(event = "pause_satellite"; "pause-satellite");
                self.intercom_drop();
                if self.conv.is_some() {
                    self.stop_recorder();
                    self.close("paused");
                }
                self.go_idle();
            }
            Message::Transcribe { language } => {
                // Its speech-to-text started: no retry for a missing provider any more, the
                // audio kept for one is not needed.
                let current = self.run.as_ref().map(|r| r.conv);
                if let Some(r) = &mut self.run {
                    r.transcribed = true;
                }
                if let Some(c) = self.conv.as_mut().filter(|c| Some(c.id) == current) {
                    c.no_retry = true;
                    c.sent = Vec::new();
                }
                log::info!(event = "transcribe", language = language.as_deref().unwrap_or(""); "pipeline language {}", language.as_deref().unwrap_or("?"))
            }
            Message::VoiceStarted { .. } => log::debug!("voice-started"),
            Message::VoiceStopped { .. } => {
                log::debug!("voice-stopped");
                if self.phase == Phase::Listening
                    && self.conv.as_ref().is_some_and(|c| !c.policy.swallows())
                {
                    self.end_listening();
                }
            }
            Message::Transcript(t) => self.on_transcript(t.text),
            Message::Synthesize(s) => {
                let mut quiet = false;
                if let Some(id) = self.conv.as_ref().map(|c| c.id) {
                    self.end_turn(id, &s.text);
                }
                if let Some(c) = &mut self.conv {
                    c.synth_at = Some(Instant::now());
                    if !c.policy.swallows() {
                        c.answer = s.text.clone();
                        quiet = c.policy == AnswerPolicy::AfterCommand
                            && !c.for_later
                            && quiet_after_command(&s.text);
                        if !quiet {
                            self.ui(UiCommand::Answer(s.text));
                        }
                    }
                }
                if quiet {
                    self.end_quietly("short answer after a house command: not spoken");
                }
            }
            Message::AudioStart { format, .. } => self.on_audio_start(format),
            Message::AudioChunk { audio, .. } => self.on_audio_chunk(&audio),
            Message::AudioStop { .. } => {
                self.on_audio_stop();
                self.run_over("audio-stop");
            }
            Message::Error { text, code } => {
                self.on_error(text, code);
                self.run_over("error");
            }
            Message::TimerStarted(t) => {
                let now = self.now();
                self.d.timers.start(&t, now);
                log::info!(event = "timer_started", id = t.id.as_str(), seconds = t.total_seconds, name = t.name.as_deref().unwrap_or(""); "timer {} started: {} s", t.id, t.total_seconds);
                self.refresh_rows(true);
            }
            Message::TimerUpdated(u) => {
                let now = self.now();
                let created = self.d.timers.update(&u, now);
                log::info!(event = "timer_updated", id = u.id.as_str(), seconds = u.total_seconds, active = u.is_active, created = created; "timer {} updated: {} s left{}", u.id, u.total_seconds, if u.is_active { "" } else { " (paused)" });
                self.refresh_rows(true);
            }
            Message::TimerCancelled { id } => {
                let removed = self.d.timers.remove(&id).is_some();
                log::info!(event = "timer_cancelled", id = id.as_str(), known = removed; "timer {id} cancelled");
                if let Some(i) = self.ringing.iter().position(|r| *r == id) {
                    self.ringing.remove(i);
                    if self.ringing.is_empty() {
                        self.stop_bell();
                        if self.phase == Phase::Ringing {
                            self.go_idle();
                        }
                    } else {
                        self.show_ringing();
                    }
                }
                self.refresh_rows(true);
            }
            // Paused or made longer here: Home Assistant went on with the old one.
            Message::TimerFinished { id } if self.d.timers.ends_elsewhere(&id, self.now()) => {
                log::info!(event = "timer_finished", id = id.as_str(), changed_here = true; "timer {id} finished by Home Assistant, but it was changed here: it goes on");
            }
            Message::TimerFinished { id } => {
                if self.d.timers.was_rung(&id) {
                    if !self.ringing.contains(&id) {
                        self.d.timers.remove(&id);
                    }
                    log::info!(event = "timer_finished", id = id.as_str(), rung_locally = true; "timer {id} finished by Home Assistant after the local ring");
                } else {
                    log::info!(event = "timer_finished", id = id.as_str(), rung_locally = false; "timer {id} finished by Home Assistant: ringing");
                    if self.d.timers.get(&id).is_none() {
                        let t = wyoming::TimerStarted {
                            id: id.clone(),
                            total_seconds: 0,
                            name: None,
                            start_hours: None,
                            start_minutes: None,
                            start_seconds: None,
                        };
                        let now = self.now();
                        self.d.timers.start(&t, now);
                    }
                    if self.phase.in_conversation() {
                        // Rung by the next tick after the conversation (due now).
                    } else {
                        self.ring(vec![id]);
                    }
                }
                self.refresh_rows(true);
            }
            Message::Played => log::debug!("played from Home Assistant (ignored)"),
            Message::Unknown(e) => log::debug!("ignored message {}", e.kind),
            other => log::debug!("ignored message {}", other.kind()),
        }
    }

    /// The transcript of a run that ends with it ([`Run::words_only`]): a plain yes is the yes the
    /// reflexes missed. Anything else answers nothing: the question stays on the screen.
    pub(super) fn on_answer_words(&mut self, text: &str) {
        self.run_over("transcript");
        let Some(c) = &self.conv else { return };
        let working = matches!(self.phase, Phase::Listening | Phase::Thinking);
        if c.policy.swallows() {
            self.close("stopped");
            if working {
                self.go_idle();
            }
            return;
        }
        let open = c.answering.is_some() && c.answering == self.question && !self.question_pin;
        let cancels = c.answering.is_some_and(|q| self.cancels(q));
        let grammar = self.d.reflexes.as_ref().and_then(|r| r.grammar.as_ref());
        let clear = grammar.map_or_else(
            || reflex::grammar::plain_yes(text),
            |g| g.clear_yes(text, cancels),
        );
        let yes = working && open && clear;
        log::info!(event = "answer_words", text = text, yes = yes; "no words for the reflexes, Home Assistant heard {text:?}: {}", if yes { "yes" } else { "no answer" });
        if yes {
            self.reflex(Reflex::Yes, text);
        } else {
            self.nobody_spoke();
        }
    }

    pub(super) fn on_transcript(&mut self, text: String) {
        if self.run.as_ref().is_some_and(|r| r.words_only) {
            self.on_answer_words(&text);
            return;
        }
        let Some(c) = &mut self.conv else {
            log::debug!("transcript with no conversation");
            return;
        };
        if crate::ha::setup::is_speech_hint(&text) {
            // Home Assistant's agent answers it all the same: as a stopped conversation's.
            log::info!(event = "no_speech", code = "prompt"; "the transcription wrote its own prompt: no words");
            let (id, swallowed) = (c.id, c.policy.swallows());
            if !swallowed && !self.phase.in_conversation() {
                // A timer rings over it: that stays.
                c.swallow(Swallow::Stopped);
            }
            // Before the conversation closes: the turn lasts as long as its run.
            self.start_turn(id, &text, None, false);
            if !swallowed && self.phase.in_conversation() {
                self.nobody_spoke();
            }
            return;
        }
        c.transcript_at = Some(Instant::now());
        c.heard = text.clone();
        log::info!(event = "transcript", text = text.as_str(); "heard: {text}");
        let (id, answering, swallowed) = (c.id, c.answering, c.policy.swallows());
        let follows = c.trigger == Trigger::FollowUp;
        self.start_turn(id, &text, answering, follows);
        if swallowed {
            return;
        }
        if self.phase == Phase::Listening {
            self.end_listening();
        }
        if self.phase == Phase::Thinking && !text.trim().is_empty() {
            self.heard_cue();
        }
        // Heard: the answer's words come within seconds (a web search included). An empty
        // answer (the model said nothing) or a model that hangs sends nothing at all: the
        // conversation ends then, not after the whole think timeout.
        let after = Instant::now() + AFTER_TRANSCRIPT;
        if self.think_deadline.is_none_or(|t| t > after) {
            self.think_deadline = Some(after);
        }
        // An empty transcript is followed by an `error`: wait for it.
        self.ui(UiCommand::Heard(text));
    }

    /// A message of Home Assistant's previous run (its conversation stopped, replaced, or the
    /// question's asking request): never shown nor played; its turn still reaches the brain,
    /// its `audio-stop` is acknowledged with `played` and its end lets a waiting utterance go.
    pub(super) fn on_previous_run(&mut self, m: Message) {
        let Some(r) = self.run.clone() else { return };
        match m {
            Message::Transcript(_) if r.words_only => {
                log::info!(event = "previous_run_over", conversation = r.conv; "conversation {}'s run ended with its transcript: swallowed", r.conv);
                self.run_over("transcript");
            }
            Message::Transcript(t) => {
                log::info!(event = "previous_run", conversation = r.conv, text = t.text.as_str(); "transcript of conversation {}'s run: {}", r.conv, t.text);
                self.start_turn(r.conv, &t.text, r.answering, r.follows);
            }
            Message::Synthesize(s) => {
                log::info!(event = "previous_run", conversation = r.conv, answer = s.text.as_str(); "answer of conversation {}'s run: swallowed", r.conv);
                self.end_turn(r.conv, &s.text);
            }
            Message::AudioStop { .. } => {
                if !r.played {
                    self.send(&Message::Played);
                }
                log::info!(event = "previous_run_over", conversation = r.conv; "conversation {}'s run ended: swallowed", r.conv);
                self.run_over("audio-stop");
            }
            Message::Error { text, .. } => {
                log::info!(event = "previous_run_over", conversation = r.conv, error = text.as_str(); "conversation {}'s run ended with an error: swallowed", r.conv);
                self.run_over("error");
            }
            other => log::trace!(
                "{} of conversation {}'s run: swallowed",
                other.kind(),
                r.conv
            ),
        }
    }

    /// Audio from Home Assistant with no run open while a conversation of ours is on (an
    /// announcement over it): swallowed, acknowledged with `played` at its end. A message of
    /// the intercom is kept for its widget.
    fn on_stray_audio(&mut self, m: Message) {
        match m {
            Message::AudioStart { format, .. } => {
                log::info!(event = "announcement", muted = true; "announcement during a conversation: swallowed");
                self.stray_audio = true;
                self.voice_swallowed(StreamFormat {
                    rate: format.rate,
                    width: format.width,
                    channels: format.channels,
                });
            }
            Message::AudioChunk { audio, .. } if self.stray_audio => {
                if let Some(v) = &mut self.voice {
                    v.push(&audio);
                }
            }
            Message::AudioStop { .. } if self.stray_audio => {
                self.stray_audio = false;
                let message = self.voice.as_ref().is_some_and(|v| v.message);
                // A run opened while it came is not the one Home Assistant left for it.
                let left = |at: Instant| self.run.as_ref().is_some_and(|r| r.opened < at);
                let cancelled = self.voice.as_ref().is_some_and(|v| left(v.at));
                self.voice_done();
                self.send(&Message::Played);
                if cancelled {
                    self.run_cancelled();
                }
                if !message {
                    let acts = self.intercom.announcement_over(Instant::now());
                    self.intercom_do(acts);
                }
            }
            _ => {}
        }
    }

    /// Home Assistant cancels the run it is in to announce something, and says nothing about it.
    /// What was being said here goes to it again, from its start, unless it was understood
    /// already (its command may have been carried out: not twice): then the conversation ends
    /// here, as no answer comes any more.
    pub(super) fn run_cancelled(&mut self) {
        let Some(r) = self.run.clone() else { return };
        // An answer that has its words is on its way all the same.
        let coming = |c: &Conversation| c.audio_start_at.is_some();
        if r.answered
            || self
                .conv
                .as_ref()
                .is_some_and(|c| c.id == r.conv && coming(c))
        {
            return;
        }
        let id = r.conv;
        let Some(c) = self.conv.as_mut().filter(|c| c.id == id) else {
            self.run_over("an announcement");
            return;
        };
        if c.policy.swallows() || c.transcript_at.is_some() {
            log::info!(event = "pipeline_left", conversation = id; "Home Assistant left conversation {id} for an announcement: over");
            // Someone waits for these words: the sound says that they do not come.
            let awaited =
                c.policy == AnswerPolicy::Play && !c.wordless && self.phase == Phase::Thinking;
            let stopped = c.policy.swallows();
            self.close(if stopped { "stopped" } else { "announcement" });
            self.run_over("an announcement");
            if awaited {
                self.cue("cancelled");
            }
            if self.phase.in_conversation() {
                self.go_idle();
            }
            return;
        }
        if !matches!(self.phase, Phase::Listening | Phase::Thinking) {
            return;
        }
        if c.wordless {
            // Sent once, whatever comes of it.
            log::info!(event = "pipeline_left", conversation = id; "Home Assistant left conversation {id}, which had no words, for an announcement: over");
            self.nobody_spoke();
            self.run_over("an announcement");
            return;
        }
        log::info!(event = "pipeline_again", conversation = id; "Home Assistant left conversation {id} for an announcement: its run again");
        c.no_retry = true;
        c.sent = self.said.clone();
        let at = Instant::now() + ANNOUNCED_AFTER;
        c.retry_at = Some(at);
        if self.phase == Phase::Thinking {
            self.think_deadline = Some(at + self.cfg.think_timeout);
        }
        self.run_over("an announcement");
    }

    fn on_audio_start(&mut self, format: AudioFormat) {
        if self.held.is_some()
            && self
                .conv
                .as_ref()
                .is_some_and(|c| c.audio_stop_at.is_some())
        {
            // Another announcement: the one held was not what it waited for.
            self.close("stopped");
        }
        let sf = StreamFormat {
            rate: format.rate,
            width: format.width,
            channels: format.channels,
        };
        match &mut self.conv {
            Some(c) if c.policy.swallows() => {
                c.audio_start_at = Some(Instant::now());
                c.answer_format = Some(format);
                self.tape.cancel();
                log::debug!("answer of a stopped conversation: swallowed");
            }
            Some(c) if c.trigger != Trigger::Announcement => {
                if c.stream.is_some() {
                    log::debug!("second audio-start in one answer: ignored");
                    return;
                }
                c.audio_start_at = Some(Instant::now());
                c.answer_format = Some(format);
                c.stream = Some(self.d.player.open_stream(sf));
                self.tape.start(sf);
                self.mic_idle();
                self.listen_deadline = None;
                self.think_deadline = None;
                if self.phase == Phase::Listening {
                    self.stop_recorder();
                }
                self.wave.clear();
                self.set_phase(Phase::Speaking);
                if self.checking.is_some() {
                    // Called while he thought: silent until that is known.
                    self.voice_down(true);
                }
            }
            Some(_) => log::debug!("audio-start during an announcement: ignored"),
            None => {
                // An announcement (audio outside a pipeline).
                let id = self.next_id;
                self.next_id += 1;
                let mut c = Conversation::new(id, Trigger::Announcement);
                c.audio_start_at = Some(Instant::now());
                c.answer_format = Some(format);
                self.voice_comes(sf);
                c.message = self.voice.as_ref().is_some_and(|v| v.message);
                // The other room of a call is heard all the same: someone here is in it.
                if self.dnd(now_unix()) && !self.intercom.turn_comes() {
                    self.intercom.voice_starts(Instant::now());
                    if self.intercom.may_be_theirs() && !c.message {
                        self.hold_voice();
                    }
                    // Swallowed like a stopped answer: `played` at its audio-stop.
                    c.policy = AnswerPolicy::Swallow(Swallow::Stopped);
                    log::info!(event = "announcement", id = id, muted = true; "announcement {id}: muted (do not disturb)");
                    self.conv = Some(c);
                    return;
                }
                c.stream = Some(self.d.player.open_stream(sf));
                self.tape.start(sf);
                log::info!(event = "announcement", id = id; "announcement {id}");
                self.conv = Some(c);
                self.announcement_plays();
            }
        }
    }

    /// The announcement in `conv` is heard from now on.
    pub(super) fn announcement_plays(&mut self) {
        self.voice_here = self.intercom.voice_starts(Instant::now());
        self.ui(UiCommand::Announcing(true));
        self.ui(UiCommand::Heard(String::new()));
        self.ui(UiCommand::Answer(String::new()));
        if self.phase != Phase::Ringing {
            self.wave.clear();
            self.set_phase(Phase::Speaking);
        }
    }

    fn on_audio_chunk(&mut self, pcm: &[u8]) {
        let Some(c) = &mut self.conv else {
            self.answer_dropped += 1;
            log::debug!(
                "audio-chunk with no answer: dropped ({} so far)",
                self.answer_dropped
            );
            return;
        };
        c.answer_bytes += pcm.len() as u64;
        if c.trigger == Trigger::Announcement
            && let Some(v) = &mut self.voice
        {
            v.push(pcm);
        }
        let Some(s) = &c.stream else { return };
        self.tape.push(pcm);
        if let Err(e) = s.push(pcm) {
            log::warn!("answer audio: {e}");
        }
        // Playback starts once 100 ms are buffered (the audio crate's rule).
        if c.first_sample_at.is_none() && c.answer_seconds() >= 0.1 {
            c.first_sample_at = Some(Instant::now());
        }
    }

    pub(super) fn on_audio_stop(&mut self) {
        if self
            .conv
            .as_ref()
            .is_some_and(|c| c.trigger == Trigger::Announcement)
        {
            self.voice_done();
        }
        let Some(c) = &mut self.conv else {
            log::debug!("audio-stop with no answer");
            return;
        };
        let now = Instant::now();
        c.audio_stop_at = Some(now);
        if self.held.is_some() {
            // All here, and still not known whose it is: `played` once it is.
            return;
        }
        if c.policy.swallows() || c.stream.is_none() {
            self.tape.cancel();
        } else {
            self.tape.commit(&c.answer, now);
        }
        if c.first_sample_at.is_none() && c.answer_bytes > 0 {
            c.first_sample_at = Some(now);
        }
        match &c.stream {
            Some(s) => {
                s.finish();
                // Finished normally comes when the last sample left the card; this is the
                // fallback if it never does.
                self.speak_deadline = Some(now + s.queued() + Duration::from_secs(3));
            }
            None => {
                // Swallowed (Stop was pressed) or no audio-start: acknowledge at once.
                let discard = c.policy.swallows();
                self.send_played();
                self.close(if discard { "stopped" } else { "played" });
                if self.phase.in_conversation() {
                    self.go_idle();
                }
            }
        }
    }

    fn on_error(&mut self, text: String, code: Option<String>) {
        let code = code.unwrap_or_else(|| "error".into());
        log::warn!(event = "pipeline_error", code = code.as_str(), text = text.as_str(); "Home Assistant: {text} ({code})");
        match &self.conv {
            Some(c) if c.policy.swallows() => self.close("stopped"),
            Some(c)
                if code == STT_PROVIDER_MISSING
                    && !c.no_retry
                    && matches!(self.phase, Phase::Listening | Phase::Thinking) =>
            {
                // Its speech-to-text is not there for a moment: the setup has just written the
                // agent's instructions, and the AI integration (which often gives the
                // speech-to-text too) reloads. Once more in a moment, with the same audio.
                log::warn!(event = "pipeline_retry", code = code.as_str(), after_s = PROVIDER_RETRY_AFTER.as_secs_f64(); "speech-to-text missing: trying the run again in {:.0} s", PROVIDER_RETRY_AFTER.as_secs_f32());
                let at = Instant::now() + PROVIDER_RETRY_AFTER;
                if let Some(c) = &mut self.conv {
                    c.no_retry = true;
                    c.retry_at = Some(at);
                }
                if self.phase == Phase::Thinking {
                    self.think_deadline = Some(at + self.cfg.think_timeout);
                }
            }
            Some(c) if c.window && code == NO_TEXT_RECOGNIZED && self.phase.in_conversation() => {
                // A cough or the television in a conversation mode window: Home Assistant
                // found no words in it. Nobody asked for the window, so it ends as one nobody
                // spoke in, not as a failed request.
                log::info!(event = "follow_up_window_closed", heard = true; "conversation mode: no words in what was heard, back to the wake word");
                self.nobody_spoke();
            }
            Some(c)
                if c.after_pause.is_some()
                    && (code == NO_TEXT_RECOGNIZED || code == STT_STREAM_FAILED)
                    && matches!(self.phase, Phase::Listening | Phase::Thinking) =>
            {
                // Two sounds with a pause between them, and no words: Home Assistant may have
                // closed the command at the first (the cue, a noise). What followed, alone.
                log::info!(event = "pipeline_after_pause", code = code.as_str(); "no words up to a pause: what was said after it, alone");
                if let Some(c) = &mut self.conv {
                    c.no_retry = true;
                    c.sent = c.after_pause.take().unwrap_or_default();
                    c.retry_at = Some(Instant::now());
                }
            }
            Some(c)
                if c.no_words
                    && (code == NO_TEXT_RECOGNIZED || code == STT_STREAM_FAILED)
                    && self.phase.in_conversation() =>
            {
                // The wake word and then nothing: the body heard no words either. Some
                // speech-to-text engines answer an empty text with a failure (OpenAI's:
                // `stt-stream-failed`). Nobody asked anything, so nothing failed.
                log::info!(event = "no_speech", code = code.as_str(); "no words after the wake word: back to it, no error shown");
                self.nobody_spoke();
            }
            // Another device sent the same wake word to Home Assistant just before: it answers.
            // Not with the run tried again, which may be a duplicate of its own first try.
            Some(c)
                if self.nearest.is_some()
                    && code == DUPLICATE_WAKE_UP
                    && c.trigger == Trigger::Wake
                    && !c.no_retry
                    && self.phase.in_conversation() =>
            {
                log::info!(event = "wake_elsewhere", why = "duplicate"; "Home Assistant has this wake word from another device: back to it, no error shown");
                self.end_silently("elsewhere");
            }
            Some(_) if self.phase.in_conversation() || self.phase == Phase::Ringing => {
                let outcome = format!("error:{code}");
                self.fail(&outcome);
            }
            _ => {}
        }
    }

    /// The conversation had no words in it: it ends without a sound, back to the wake word.
    pub(super) fn nobody_spoke(&mut self) {
        self.end_silently("no speech");
    }

    fn end_silently(&mut self, outcome: &str) {
        self.mic_idle();
        self.d.mic.request_reset();
        self.stop_recorder();
        self.close(outcome);
        self.listen_deadline = None;
        self.think_deadline = None;
        self.wave.clear();
        self.go_idle();
    }
}

/// "Non disturbare" without a duration: in the evening and at night (21:00-07:00) until the
/// morning, as one says it before going to bed; by day for an hour, so it is not forgotten on.
/// The answer ends with a question that waits for one: "A che ora?" yes, a closing courtesy
/// ("Sono le 18:32. Ha bisogno d'altro?") no — that one would open the microphone on whoever
/// talks in the room.
/// The live stream's end of speech: the reflexes' detector, with a longer silence than theirs
/// (a pause inside a sentence, "metti una sveglia alle… sette", must not cut it).
pub(super) fn live_speech_over(v: &Vad) -> bool {
    v.speech_ms() >= Vad::MIN_SPEECH_MS && v.silence_ms() >= LIVE_END_SILENCE_MS
}

/// See [`live_speech_over`].
const LIVE_END_SILENCE_MS: u32 = 1_500;

/// What follows an answer once it has been spoken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AfterAnswer {
    /// Back to the wake word.
    Nothing,
    /// He asked something: a whole listening turn.
    Question,
    /// Conversation mode: a short window in case the user goes on.
    Window,
}

/// `window`: conversation mode's listening time when a window may open now (the mode is on and
/// fewer than the most in a row were opened); an answer with nothing to say (no letter or
/// digit) and a window of zero seconds open none.
pub(super) fn after_answer(answer: &str, window: Option<Duration>) -> AfterAnswer {
    if asks_for_answer(answer) {
        AfterAnswer::Question
    } else if window.is_some_and(|w| !w.is_zero()) && answer.chars().any(char::is_alphanumeric) {
        AfterAnswer::Window
    } else {
        AfterAnswer::Nothing
    }
}

pub(super) fn asks_for_answer(answer: &str) -> bool {
    let a = answer.trim_end();
    if !a.ends_with('?') {
        return false;
    }
    // The last sentence only.
    let body = &a[..a.len() - 1];
    let last = body
        .rfind(['.', '!', '?', '\n'])
        .map_or(body, |i| &body[i + 1..])
        .to_lowercase();
    const COURTESY: &[&str] = &[
        "posso aiutar",
        "posso assister",
        "posso fare altro",
        "posso esserle utile",
        "posso esserti utile",
        "ulteriore aiuto",
        "bisogno d'altro",
        "bisogno di altro",
        "serve altro",
        "c'è altro",
        "c'è qualcos'altro",
        "altro in cui",
        "desidera altro",
        "vuole altro",
        "vuoi altro",
        "qualcos'altro",
        "in altro modo",
        "anything else",
        "can i help",
        "help with anything",
        "something else",
    ];
    !COURTESY.iter().any(|c| last.contains(c))
}

/// The conversation that ends so understood what was said (over an alarm: nothing else keeps it
/// stopped, [`Core::rang_is_over`]). Home Assistant does not tell a request done from one its agent
/// did not understand: only the words of the answer do. In doubt, no: the alarm rings again.
pub(super) fn understood(outcome: &str, c: &Conversation) -> bool {
    if c.trigger == Trigger::Announcement || c.voice_off || c.policy.swallows() {
        return false;
    }
    c.policy == AnswerPolicy::AfterCommand
        || (matches!(outcome, "played" | "stopped") && says_understood(&c.answer))
}

/// An answer that is neither an apology nor a question back.
fn says_understood(answer: &str) -> bool {
    const NOT_UNDERSTOOD: &[&str] = &[
        "non ho capito",
        "non capisco",
        "non ho compreso",
        "non ho sentito",
        "non sono riuscit",
        "non riesco",
        "non conosco nessun",
        "può ripetere",
        "puoi ripetere",
        "errore",
        "c'è stato un problema",
        "couldn't understand",
        "could not understand",
        "didn't understand",
        "did not understand",
        "don't understand",
        "didn't catch",
        "didn't get that",
        "not aware of any",
        "say that again",
        "repeat that",
        "an error",
        "unexpected error",
        "there was a problem",
    ];
    let a = answer.to_lowercase().replace('’', "'");
    a.chars().any(char::is_alphanumeric)
        && !asks_for_answer(&a)
        && !NOT_UNDERSTOOD.iter().any(|w| a.contains(w))
}

/// Home Assistant's error code for speech-to-text that found no words in the audio.
const NO_TEXT_RECOGNIZED: &str = "stt-no-text-recognized";

/// Home Assistant's speech-to-text gave no result: a real failure, or (OpenAI's) an empty text.
const STT_STREAM_FAILED: &str = "stt-stream-failed";

/// Home Assistant's code for a pipeline whose speech-to-text entity is not there (yet).
const STT_PROVIDER_MISSING: &str = "stt-provider-missing";

/// Home Assistant's code for a wake word it had from another device in the last 2 s.
const DUPLICATE_WAKE_UP: &str = "duplicate_wake_up_detected";

/// How long after an `stt-provider-missing` the run is tried again (an integration reload).
const PROVIDER_RETRY_AFTER: Duration = Duration::from_secs(3);

/// Home Assistant is done with an announcement this long after its `played`.
const ANNOUNCED_AFTER: Duration = Duration::from_millis(300);

/// How long the answer's words may take after the transcript (see `on_transcript`).
pub(super) const AFTER_TRANSCRIPT: Duration = Duration::from_secs(20);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_apology_or_a_question_back_is_not_understood() {
        for yes in [
            "Sole, fino a 24 gradi.",
            "Sono le 7:01. Ha bisogno d'altro?",
            "I turned on the light.",
        ] {
            assert!(says_understood(yes), "{yes}");
        }
        for no in [
            "",
            "…",
            "Mi dispiace, non ho capito",
            "Sorry, I couldn’t understand that",
            "Sorry, I am not aware of any device called kitchen",
            "Si è verificato un errore imprevisto",
            "Quale luce?",
        ] {
            assert!(!says_understood(no), "{no}");
        }
    }
}
