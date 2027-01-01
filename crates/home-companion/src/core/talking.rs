// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! A conversation from the wake word to the run opened: the microphone, the audio sent, the run tried again,
//! the stop word.

use super::*;

impl Core {
    /// `home_companion_conversation` for Home Assistant's bus (an automation may duck a speaker, dim
    /// a light…). Not for announcements: nothing listens then. A channel send: the conversation
    /// never waits for Home Assistant.
    pub(super) fn tell_home_assistant(
        &self,
        state: &'static str,
        trigger: Trigger,
        handled_by: Option<&'static str>,
    ) {
        if !matches!(
            trigger,
            Trigger::Announcement | Trigger::Morning | Trigger::Recipe
        ) {
            self.ui(UiCommand::Conversation {
                state,
                trigger: trigger.name(),
                handled_by,
            });
        }
    }

    /// Music goes down under the character's voice (a notice too), a ringing timer and the user's, and for a
    /// moment after a wake word almost heard under it (near_wake).
    pub(super) fn duck_music(&self, p: Phase) {
        let duck = ducks(p) || self.near_wake.active() || self.notice_until.is_some();
        if let Some(m) = &self.d.music {
            m.duck(duck);
        }
        if let Some(s) = &self.d.sendspin {
            s.duck(duck);
        }
        if let Some(r) = &self.d.radio {
            r.duck(duck);
        }
        if let Some(s) = &self.d.sounds {
            s.duck(duck);
        }
    }

    /// Something of the device's own comes out of the speaker and can cover a voice.
    pub(super) fn music_sounds(&self) -> bool {
        self.d.music.as_ref().is_some_and(|m| m.playing())
            || self.sendspin_sounds()
            || self.d.radio.as_ref().is_some_and(|r| r.sounding())
            || self.d.sounds.as_ref().is_some_and(|s| s.sounding())
    }

    pub(super) fn set_phase(&mut self, p: Phase) {
        if p == Phase::Error {
            self.error_until = Some(Instant::now() + self.cfg.error_show);
        }
        let stop = self.stop_wanted(p);
        self.d.mic.set_stop_listening(stop);
        self.duck_music(p);
        if p != self.phase {
            log::info!(event = "phase", phase = p.name(), from = self.phase.name(); "phase {} -> {}", self.phase.name(), p.name());
            if self.phase == Phase::Speaking {
                self.spoke_at = Some(Instant::now());
            }
            self.phase = p;
            self.summary.phases.push(p);
            if p.in_conversation() && self.wave.is_empty() {
                self.wave_t0 = Instant::now();
            }
        }
        // Always re-sent: a flash of the offline pose may be on screen.
        self.ui(UiCommand::View(p));
    }

    pub(super) fn ha_ready(&self) -> bool {
        matches!(
            self.ha,
            HaLink::Connected {
                paused: false,
                ready: true
            }
        )
    }

    pub(super) fn start_conversation(&mut self, trigger: Trigger) {
        self.start_conversation_for(trigger, None);
    }

    /// A new conversation; `answering`: the brain's question it hears the answer to.
    pub(super) fn start_conversation_for(&mut self, trigger: Trigger, answering: Option<i64>) {
        // Talk pressed while a detection was being checked: the button wins.
        self.checking = None;
        self.wake_dropped = None;
        if trigger != Trigger::Wake {
            self.nearest_step(Instant::now(), crate::nearest::In::Cancelled);
        }
        // Nothing opens the microphone once it is off, not even a question of the brain's (it
        // stays on the screen). Only Talk does, with the tile off: that touch asks for it.
        if self.mic_switch_off || (self.mic_muted && trigger != Trigger::Talk) {
            log::info!(event = "conversation_refused", trigger = trigger.name(), mic_off = true; "{}: the microphone is off, not listening", trigger.name());
            self.follow_window = false;
            self.go_idle();
            return;
        }
        // With the reflex helper up, the utterance is held back and decoded locally first; Home
        // Assistant is not needed for a reflex (Wi-Fi off, Home Assistant down).
        self.speaking_text.clear();
        self.speaking_since = None;
        self.speaking_len = None;
        // A conversation mode window listens for a shorter time. The count of windows starts
        // again only when the user starts (the wake word, a touch): a follow-up of any kind keeps
        // it, so an answer to noise ("Can you repeat?") cannot run past the most in a row.
        let window = std::mem::take(&mut self.follow_window);
        if trigger != Trigger::FollowUp {
            self.follow_ups = 0;
            self.wordless_sent = false;
        }
        self.window_vad = window.then(Vad::new);
        let id = self.next_id;
        let gated = self.d.reflexes.as_ref().is_some_and(|r| {
            // The answer to a question: decoded against the answers only (a short "no" is
            // lost against the whole grammar).
            let start = match answering {
                Some(q) if self.cancels(q) => ReflexRequest::StartCancelAnswer(id),
                Some(_) => ReflexRequest::StartAnswer(id),
                None => ReflexRequest::Start(id),
            };
            r.usable() && r.link.send(start)
        });
        if !self.ha_ready() && !gated {
            log::info!(event = "no_home_assistant", trigger = trigger.name(); "{} with no Home Assistant", trigger.name());
            self.cue("error");
            self.flash_until = Some(Instant::now() + self.cfg.offline_flash);
            self.ui(UiCommand::View(Phase::Offline));
            return;
        }
        if self.conv.is_some() {
            // A stopped conversation still waiting for its late answer.
            self.close("stopped");
        }
        self.local_until = None;
        self.sidecar = None;
        self.said = Vec::new();
        self.next_id += 1;
        let mut c = Conversation::new(id, trigger);
        c.detection_at = Some(Instant::now());
        c.answering = answering;
        c.window = window;
        let cued = self.listen_cue(trigger);
        self.d.mic.set(MicMode::Stream);
        self.last_recording = None;
        self.conv_started_wall = Some(now_unix() as u64);
        if let Some(r) = &self.d.recorder {
            r.start("utterance");
        }
        log::info!(event = "conversation_start", id = id, trigger = trigger.name(), reflexes = gated, answering = answering.unwrap_or(-1); "conversation {id} started ({}{})", trigger.name(), if gated { ", reflexes first" } else { "" });
        self.conv = Some(c);
        self.tell_home_assistant("started", trigger, None);
        self.brain_send(crate::brain_link::listening());
        self.live_vad = None;
        self.ui(UiCommand::Heard(String::new()));
        self.ui(UiCommand::Answer(String::new()));
        let ok = if gated {
            self.gate = Some(Gate::new(id, true));
            true
        } else if window {
            // A conversation mode window without the reflexes: held until its own detector
            // hears speech (`on_mic_gated`). Opening the pipeline at once would have Home
            // Assistant transcribe the room, and run its agent on any words it finds there,
            // for every window nobody speaks in.
            self.gate = Some(Gate::new(id, false));
            true
        } else if self.run.is_some() {
            // Home Assistant's previous run is still open: the speech is held until it ends.
            self.gate = Some(Gate::new(id, false));
            self.release(false, NO_REFLEXES);
            true
        } else {
            self.gate = None;
            self.open_pipeline()
        };
        if !ok {
            self.not_opened();
            return;
        }
        if let Some(g) = &mut self.gate {
            g.cue_s = cued.then_some(0.0);
        }
        let listen = if window {
            self.cfg.follow_up_window
        } else {
            self.cfg.listen_timeout
        };
        self.listen_deadline = Some(Instant::now() + listen);
        self.wave.clear();
        self.set_phase(Phase::Listening);
    }

    /// Starts Home Assistant's pipeline for the current conversation (detection, run-pipeline,
    /// audio-start); false if the connection failed, or if the speech may not go there
    /// ([`Self::voice_off`]): then [`Self::not_opened`]. Only with no run open (see [`Run`]).
    pub(super) fn open_pipeline(&mut self) -> bool {
        if self.voice_off() {
            return false;
        }
        let detection = Message::Detection(wyoming::Detection {
            name: Some(self.cfg.wake_name.clone()),
            timestamp: None,
            speaker: None,
        });
        // Sound without words over the brain's question: only a plain yes counts, and the agent
        // must not answer what a transcription makes up.
        let words_only = self
            .conv
            .as_ref()
            .is_some_and(|c| c.wordless && c.answering.is_some());
        let stages = if words_only {
            wyoming::RunPipeline::asr_only()
        } else {
            wyoming::RunPipeline::asr_to_tts()
        };
        let ok = self.send(&detection)
            && self.send(&Message::RunPipeline(stages))
            && self.send(&Message::AudioStart {
                format: AudioFormat::MIC,
                timestamp: Some(0),
            });
        if let Some(c) = &mut self.conv {
            c.run_pipeline_at = Some(Instant::now());
            self.run = Some(Run {
                conv: c.id,
                opened: Instant::now(),
                answering: c.answering,
                follows: c.trigger == Trigger::FollowUp,
                played: false,
                last_heard: Instant::now(),
                asked_at: None,
                understood: false,
                words_only,
                answered: false,
                transcribed: false,
                voice: None,
            });
        }
        self.summary.detections_sent += 1;
        ok
    }

    /// "Only its own room" is on and Home Assistant's pipeline is not known to answer only through
    /// the brain (`ha/setup/seal.rs`), or the brain not known to hold the device to its room
    /// (`ui/screen/room_lock_ui.rs`): no speech goes there. The reflexes stay.
    pub(super) fn voice_off(&self) -> bool {
        let dir = self.d.settings.as_ref().and_then(|s| s.path.parent());
        dir.is_some_and(crate::room_lock::is_on)
            && !(self.d.presence.sealed() && self.d.presence.held())
    }

    /// The conversation whose pipeline did not open ends: said and shown that it takes an
    /// adult if the voice is off, quietly if the connection failed.
    pub(super) fn not_opened(&mut self) {
        self.mic_idle();
        self.d.mic.request_reset();
        self.stop_recorder();
        self.listen_deadline = None;
        self.think_deadline = None;
        if !self.voice_off() {
            self.close("disconnected");
            self.go_idle();
            return;
        }
        let (sealed, held) = (self.d.presence.sealed(), self.d.presence.held());
        log::warn!(event = "voice_off", sealed = sealed, held = held; "only its own room: nothing sent to Home Assistant (only through the brain: {sealed}; the brain holds the room: {held})");
        let text = self.reflex_text("reflex_adult_needed", &[]);
        self.speaking_text = text.clone();
        let clip = self.clip("error");
        match (&self.d.voice, clip) {
            (Some(v), Some(cue)) if !self.dnd(now_unix()) => {
                let id = self.next_voice_id;
                v.say(id, &text, self.ha.is_connected());
                self.next_voice_id += 1;
                self.voice_wait = Some(VoiceWait {
                    id,
                    cue,
                    text: text.clone(),
                    deadline: Instant::now() + crate::voice::VOICE_WAIT,
                });
            }
            _ => self.cue("error"),
        }
        if let Some(c) = &mut self.conv {
            c.answer = text.clone();
            c.voice_off = true;
        }
        self.ui(UiCommand::Answer(text));
        self.wave.clear();
        self.local_until = Some(Instant::now() + LOCAL_ANSWER);
        self.set_phase(Phase::Speaking);
    }

    /// The run that failed, once more (`stt-provider-missing`, or no words up to a pause): the
    /// pipeline again, the audio kept for it in one burst, then `audio-stop` if the speech is over or the live stream.
    pub(super) fn retry_run(&mut self) {
        let Some(c) = self.conv.as_mut() else { return };
        c.retry_at = None;
        let sent = std::mem::take(&mut c.sent);
        if c.policy.swallows() || !matches!(self.phase, Phase::Listening | Phase::Thinking) {
            // Stopped meanwhile: nothing to try again.
            return;
        }
        if self.run.is_some() || !self.ha_ready() {
            log::warn!(event = "pipeline_retry_failed", run_open = self.run.is_some(); "the run cannot be tried again");
            self.fail("error:stt-provider-missing");
            return;
        }
        let t = Instant::now();
        let mut ok = self.open_pipeline();
        let mut frames = 0u64;
        if ok {
            (ok, frames) = self.send_burst(&sent);
        }
        log::info!(event = "pipeline_retry_sent", audio_s = sent.len() as f64 / 16_000.0, over = self.phase == Phase::Thinking, burst_ms = t.elapsed().as_secs_f64() * 1000.0; "the run again: {:.1} s of audio", sent.len() as f64 / 16_000.0);
        if let Some(c) = &mut self.conv {
            c.frames_sent += frames;
            c.first_frame = None;
            c.live_offset = frames;
        }
        if !ok {
            self.not_opened();
            return;
        }
        if self.phase == Phase::Thinking {
            // The speech ended while waiting.
            self.send(&Message::AudioStop { timestamp: None });
            if let Some(c) = &mut self.conv {
                c.audio_stop_sent = true;
            }
            self.think_deadline = Some(Instant::now() + self.cfg.think_timeout);
        }
    }

    /// Audio kept until now, to Home Assistant in one go, stamped from 0: whether it all went, and
    /// the frames sent.
    pub(super) fn send_burst(&mut self, audio: &[i16]) -> (bool, u64) {
        let mut frames = 0u64;
        for (i, chunk) in audio.chunks(reflex::vad::FRAME).enumerate() {
            self.chunk_buf.clear();
            for s in chunk {
                self.chunk_buf.extend_from_slice(&s.to_le_bytes());
            }
            let ts = (i * audio::FRAME_MS as usize) as i64;
            let sent = self
                .d
                .sender
                .send_chunk(&AudioFormat::MIC, Some(ts), &self.chunk_buf);
            frames += 1;
            if sent.is_err() {
                return (false, frames);
            }
        }
        (true, frames)
    }

    /// The microphone's stream ended formally (`audio-stop`), if it is still open and nothing was
    /// understood yet (Home Assistant ignores it once its own end of speech came).
    pub(super) fn end_stream(&mut self) {
        let Some(c) = &mut self.conv else { return };
        if !c.audio_stop_sent && c.transcript_at.is_none() {
            c.audio_stop_sent = true;
            self.send(&Message::AudioStop { timestamp: None });
        }
    }

    /// End of the user's speech (voice-stopped or transcript): stop streaming.
    pub(super) fn end_listening(&mut self) {
        self.live_vad = None;
        self.mic_idle();
        self.d.mic.request_reset();
        self.stop_recorder();
        self.listen_deadline = None;
        self.think_deadline = Some(Instant::now() + self.cfg.think_timeout);
        self.set_phase(Phase::Thinking);
        // Without words of our own recognizer it may be a noise: the transcript will tell.
        if self.conv.as_ref().is_some_and(|c| c.words) {
            self.heard_cue();
        }
    }

    /// "I heard you", once a conversation: the answer takes seconds, and until then only the
    /// screen says so. Not for a sound without words, nor for the answer to a question of the
    /// brain's, which has its own.
    pub(super) fn heard_cue(&mut self) {
        let Some(c) = &mut self.conv else { return };
        if c.heard_cue || c.wordless || c.answering.is_some() || c.policy != AnswerPolicy::Play {
            return;
        }
        c.heard_cue = true;
        self.cue("heard");
    }

    pub(super) fn fail(&mut self, outcome: &str) {
        if self.conv.as_ref().is_some_and(|c| c.wordless) {
            log::info!(event = "no_speech", code = outcome; "a sound without words after a question: closed, no error shown ({outcome})");
            self.nobody_spoke();
            return;
        }
        self.mic_idle();
        self.d.mic.request_reset();
        self.stop_recorder();
        self.cue("error");
        self.close(outcome);
        self.listen_deadline = None;
        self.wave.clear();
        self.set_phase(Phase::Error);
    }

    pub(super) fn on_mic(&mut self, f: CaptureFrame) {
        if self.intercom_mic(&f) {
            return;
        }
        // What the device itself plays is not what was said (`[audio] echo_filter`).
        let f = f.without_echo();
        if let Some(c) = &mut self.checking {
            if c.frames.len() < CHECK_FRAMES {
                c.frames.push(f);
            }
            return;
        }
        if self.phase != Phase::Listening {
            return;
        }
        if self.d.intercom.is_some() && self.said.len() < RETRY_KEEP_MAX * 2 {
            self.said.extend_from_slice(&f.samples);
        }
        if self.gate.is_some() {
            self.on_mic_gated(&f);
            if self.phase == Phase::Listening {
                self.wait_for_cue(&f.samples);
            }
            return;
        }
        self.wait_for_cue(&f.samples);
        let Some(c) = &mut self.conv else { return };
        if let Some(rest) = &mut c.after_pause
            && rest.len() < RETRY_KEEP_MAX
        {
            rest.extend_from_slice(&f.samples);
        }
        // Waiting to try the run again (`stt-provider-missing`): kept, sent with the retry.
        let waiting = c.retry_at.is_some();
        if waiting || !c.no_retry {
            c.sent.extend_from_slice(&f.samples);
            if c.sent.len() > RETRY_KEEP_MAX && !waiting {
                // Its speech-to-text never said it started: no retry rather than more memory.
                c.no_retry = true;
                c.sent = Vec::new();
            }
        }
        if !waiting {
            let first = *c.first_frame.get_or_insert(f.index);
            let ts =
                ((f.index.saturating_sub(first) + c.live_offset) * audio::FRAME_MS as u64) as i64;
            self.chunk_buf.clear();
            for s in f.samples.iter() {
                self.chunk_buf.extend_from_slice(&s.to_le_bytes());
            }
            if self
                .d
                .sender
                .send_chunk(&AudioFormat::MIC, Some(ts), &self.chunk_buf)
                .is_ok()
            {
                c.frames_sent += 1;
                c.first_chunk_at.get_or_insert_with(Instant::now);
            }
        }
        if self.wave.len() == BARS / 2 {
            self.wave.pop_back();
        }
        self.wave.push_front(level_to_bar(f.level.rms_dbfs));
        if let Some(v) = &mut self.window_vad {
            v.push(&f.samples);
        }
        let over = self.live_vad.as_mut().is_some_and(|v| {
            v.push(&f.samples);
            live_speech_over(v)
        });
        if over {
            self.live_vad = None;
            if waiting {
                // The retry sends the speech and its end.
                log::info!(event = "live_end", retry = true; "end of speech heard by the body: audio-stop with the retry");
            } else {
                log::info!(event = "live_end"; "end of speech heard by the body: audio-stop to Home Assistant");
                self.send(&Message::AudioStop { timestamp: None });
                if let Some(c) = &mut self.conv {
                    c.audio_stop_sent = true;
                }
            }
            self.end_listening();
        }
    }

    /// A frame of an utterance held back: buffered, fed to the helper and to the speech
    /// detector, then the verdict (reflex::verdict) on time passing. Waiting for the previous
    /// run: buffered only (live speech), or dropped (the speech is over).
    fn on_mic_gated(&mut self, f: &CaptureFrame) {
        if self.wave.len() == BARS / 2 {
            self.wave.pop_back();
        }
        self.wave.push_front(level_to_bar(f.level.rms_dbfs));
        let Some(g) = &mut self.gate else { return };
        if let Some(w) = g.want {
            if !w.over {
                g.buf.extend_from_slice(&f.samples);
            }
            self.release_waiting();
            return;
        }
        g.buf.extend_from_slice(&f.samples);
        g.vad.push(&f.samples);
        if g.st.is_none() {
            // A conversation mode window held without the reflexes: to Home Assistant, live,
            // once someone speaks; the window's end closes it quietly otherwise.
            if g.vad.speech_ms() >= Vad::MIN_SPEECH_MS {
                self.release(false, "speech in the window");
            }
            return;
        }
        let fed = self
            .d
            .reflexes
            .as_ref()
            .is_some_and(|r| r.link.send(ReflexRequest::Audio(f.samples.to_vec())));
        self.judge(if fed { Seen::Tick } else { Seen::Lost });
    }
}

impl Core {
    /// Stop (the button, the stop word, "Falso allarme"). In the conversation opened to hear
    /// the answer to the brain's question, or in the second a spoken yes can be taken back, it
    /// is a No; never otherwise (a question open on the screen stays).
    pub(super) fn on_stop(&mut self, by: &'static str) {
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
        match self.phase {
            Phase::Ringing => self.stop_ringing(by),
            _ => self.stop_conversation(),
        }
    }

    /// What Stop does to what is going on (no answer to the brain's question).
    pub(super) fn stop_conversation(&mut self) {
        if self.phase == Phase::Listening && self.gate.is_some() {
            self.drop_held("stopped");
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
                // Its voice still comes: `played` at its end (on_previous_run, core/late.rs).
                let id = self.conv.as_ref().map(|c| c.id);
                let comes = |r: &Run| Some(r.conv) == id && r.voice.is_some();
                if !self.run.as_ref().is_some_and(comes) {
                    self.send_played();
                }
                self.close("stopped");
                self.go_idle();
            }
            Phase::Ringing => self.stop_ringing(by::VOICE),
            Phase::Home | Phase::Offline => {
                // Stop at home silences what sounds: the music first (paused), else the
                // background sounds (off, with their fade). In a conversation it touches neither.
                if let Some(r) = self.d.radio.as_ref().filter(|r| r.sounding()) {
                    r.command(crate::radio::Command::Pause);
                } else if self.quiet_music() {
                    log::info!(event = "music_stop", by = "stop"; "Stop at home: the music is silent");
                } else if let Some(s) = self.d.sounds.as_ref().filter(|s| s.sounding()) {
                    log::info!(event = "sounds_stop", by = "stop"; "Stop at home: the background sounds off");
                    s.command(crate::sounds::Command::AllOff);
                }
            }
            _ => {}
        }
    }

    /// Ends a conversation held back for the reflexes: Home Assistant never heard of it.
    pub(super) fn drop_held(&mut self, outcome: &str) {
        if let (Some(g), Some(r)) = (self.gate.take(), &self.d.reflexes) {
            if g.st.is_some() && g.want.is_none() {
                r.link.send(ReflexRequest::End(g.id));
            }
        }
        self.mic_idle();
        self.d.mic.request_reset();
        self.stop_recorder();
        self.close(outcome);
        self.listen_deadline = None;
        self.go_idle();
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

    /// Back to waiting for the wake word, or to nothing while the microphone is switched off. With a
    /// wake word being checked the frames still come here: they are the conversation's, if it stands
    /// (the answer it was said over may end meanwhile).
    pub(super) fn mic_idle(&self) {
        self.d.mic.set(if self.mic_off() {
            MicMode::Off
        } else if self.checking.is_some() {
            MicMode::Stream
        } else {
            MicMode::Wake
        });
    }
}

/// At most this much audio (samples, 30 s) is kept for that retry.
const RETRY_KEEP_MAX: usize = 16_000 * 30;
