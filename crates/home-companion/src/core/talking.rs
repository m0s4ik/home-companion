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
        if trigger != Trigger::Announcement {
            self.ui(UiCommand::Conversation {
                state,
                trigger: trigger.name(),
                handled_by,
            });
        }
    }

    /// Music goes down under the character's voice, a ringing timer and the user's, and for a
    /// moment after a wake word almost heard under it (near_wake).
    pub(super) fn duck_music(&self, p: Phase) {
        let duck = ducks(p) || self.near_wake.active();
        if let Some(m) = &self.d.music {
            m.duck(duck);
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
            || self.d.radio.as_ref().is_some_and(|r| r.sounding())
            || self.d.sounds.as_ref().is_some_and(|s| s.sounding())
    }

    /// The wake word almost heard: under music, the music goes down so the next try is heard.
    pub(super) fn on_wake_near(&mut self, mean: f32) {
        let idle = matches!(self.phase, Phase::Home | Phase::Offline | Phase::Error)
            && self.checking.is_none();
        let sounds = self.music_sounds();
        if self.near_wake.near(Instant::now(), sounds, idle) {
            log::info!(
                event = "wake_near_duck", mean = mean as f64, next_s = self.near_wake.every().as_secs_f64();
                "wake word almost heard under music ({mean:.2}): music down for {} s", crate::near_wake::DUCK.as_secs()
            );
            self.duck_music(self.phase);
        }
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
        self.cue("wake");
        self.d.mic.set(MicMode::Stream);
        self.last_recording = None;
        self.conv_started_wall = Some(now_unix() as u64);
        if let Some(r) = &self.d.recorder {
            r.start("utterance");
        }
        log::info!(event = "conversation_start", id = id, trigger = trigger.name(), reflexes = gated, answering = answering.unwrap_or(-1); "conversation {id} started ({}{})", trigger.name(), if gated { ", reflexes first" } else { "" });
        self.conv = Some(c);
        self.tell_home_assistant("started", trigger, None);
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

    /// The stop word listens only while there is something to stop: an answer, a bell, a due
    /// reminder on the screen, the second in which a spoken yes can still be taken back, a
    /// question that waits for the PIN.
    fn stop_wanted(&self, p: Phase) -> bool {
        matches!(p, Phase::Thinking | Phase::Ringing)
            || (p == Phase::Speaking && !self.voice_here)
            || (self.intercom.in_call() && matches!(p, Phase::Home | Phase::Offline))
            || (self.noticing && matches!(p, Phase::Home | Phase::Offline))
            || self.confirming_now().is_some()
            || self.pin_waits(p).is_some()
    }

    /// The question `id` is the open one, and it is whether to cancel something.
    pub(super) fn cancels(&self, id: i64) -> bool {
        self.question_cancels && self.question == Some(id)
    }

    /// The question on the screen that waits for the PIN, with nothing else going on: no
    /// microphone opens for it, so the stop word is its No.
    fn pin_waits(&self, p: Phase) -> Option<i64> {
        self.question
            .filter(|_| self.question_pin && matches!(p, Phase::Home | Phase::Offline))
    }

    /// The stop word detector follows [`Self::stop_wanted`] now.
    pub(super) fn refresh_stop_listening(&self) {
        self.d.mic.set_stop_listening(self.stop_wanted(self.phase));
    }

    /// The question whose spoken yes is in its confirming second, if it still is.
    pub(super) fn confirming_now(&self) -> Option<i64> {
        self.confirming
            .filter(|(_, until)| Instant::now() < *until)
            .map(|(id, _)| id)
    }

    pub(super) fn on_stop_word(&mut self, d: wakeword::Detection) {
        log::info!(event = "stop_word", name = d.name.as_str(), probability = d.probability as f64, phase = self.phase.name(); "stop word {} ({:.3}) in {}", d.name, d.probability, self.phase.name());
        if matches!(self.phase, Phase::Speaking | Phase::Ringing) {
            // What the character is saying, since when, and how long it lasts: its own phrase
            // (a reflex's answer, a ringing timer's words) or Home Assistant's answer.
            let (text, since, len) =
                if !self.speaking_text.is_empty() && self.speaking_since.is_some() {
                    (
                        self.speaking_text.clone(),
                        self.speaking_since,
                        self.speaking_len,
                    )
                } else if let Some(c) = &self.conv {
                    (
                        c.answer.clone(),
                        c.first_sample_at.or(c.audio_start_at),
                        None,
                    )
                } else {
                    (String::new(), None, None)
                };
            if let Some(e) = echo_at(&d.name, &text, since.map(|t| t.elapsed()), len) {
                self.save_echo(&d, &text, &e);
                if e.ignored {
                    log::info!(event = "stop_word_echo", name = d.name.as_str(), word = e.word.as_str(), at_s = e.at_s as f64, heard_s = e.heard_s.unwrap_or(-1.0) as f64; "stop word {} ignored: the body says {:?} near then", d.name, e.word);
                    return;
                }
                log::info!(event = "stop_word_near", name = d.name.as_str(), word = e.word.as_str(), at_s = e.at_s as f64, heard_s = e.heard_s.unwrap_or(-1.0) as f64; "stop word {}: {:?} is said at another time, so it is the user's", d.name, e.word);
            }
        }
        match self.phase {
            // Thinking: a wrong transcript on the screen; the answer is dropped (the pipeline
            // itself cannot be cancelled).
            Phase::Thinking | Phase::Speaking | Phase::Ringing => self.on_stop(),
            _ if self.confirming_now().is_some() => self.on_stop(),
            Phase::Home | Phase::Offline if self.intercom.in_call() => self.on_stop(),
            Phase::Home | Phase::Offline if self.noticing => self.ui(UiCommand::NoticeStop),
            _ => {
                if let Some(id) = self.pin_waits(self.phase) {
                    log::info!(event = "question_answer", id = id, yes = false, via = "stop"; "question {id}: no (stop word)");
                    self.brain_send(crate::brain_link::confirm_answer(
                        id,
                        false,
                        crate::brain_link::Via::Stop,
                    ));
                }
            }
        }
    }

    /// Debug: a stop word met a word like it in the character's phrase (ignored or not): the
    /// microphone's last seconds and what was known, next to the recordings, to check the
    /// estimate of when the word is said.
    fn save_echo(&self, d: &wakeword::Detection, text: &str, e: &Echo) {
        let Some(r) = &self.d.recorder else { return };
        let label = format!(
            "stop-{}-{}",
            if e.ignored { "ignored" } else { "near" },
            d.name
        );
        let Some(path) = r.save_context(&label) else {
            return;
        };
        let info = serde_json::json!({
            "stop_word": d.name,
            "probability": d.probability,
            "ignored": e.ignored,
            "text": text,
            "word": e.word,
            "word_at_s": e.at_s,
            "voice_len_s": e.len_s,
            "len_estimated": e.estimated,
            "heard_at_s": e.heard_s,
            "window_s": [-ECHO_BEFORE_S, ECHO_AFTER_S],
            "audio": "the microphone's last seconds, ending when the stop word was heard",
        });
        let _ = std::fs::write(path.with_extension("json"), info.to_string());
        log::info!(event = "stop_word_saved", path = path.display().to_string().as_str(); "stop word debug: {}", path.display());
    }

    /// "Falso allarme": the conversation stops, and its recording (the 3.5 s before the wake
    /// word, what followed, the reflexes' verdict) is copied to `false-wakes/` beside the
    /// recordings, out of their rotation: negatives to train the wake word again.
    pub(super) fn on_false_wake(&mut self, via: &str) {
        let wake = self.last_wake.clone();
        self.on_stop();
        // The recording of this conversation (stopped just now or at the end of the speech).
        let started = self.conv_started_wall;
        let Some(p) = self.last_recording.clone() else {
            log::info!(event = "false_wake", saved = false; "false alarm: nothing recorded (recording off)");
            return;
        };
        let Some(dir) = p
            .parent()
            .and_then(|d| d.parent())
            .map(|d| d.join("false-wakes"))
        else {
            return;
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            log::warn!("{}: {e}", dir.display());
            return;
        }
        let stem = p
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let mut copied = 0;
        for name in [
            format!("{stem}.wav"),
            format!("{stem}-wake.wav"),
            format!("{stem}.json"),
        ] {
            let from = p.with_file_name(&name);
            if from.exists() && std::fs::copy(&from, dir.join(&name)).is_ok() {
                copied += 1;
            }
        }
        let info = serde_json::json!({
            "false_wake": true,
            // "button" (Falso allarme) or "stop" (Stop while listening): the second may be a
            // real wake the user changed their mind about, to listen to before training.
            "via": via,
            "wake_word": wake.as_ref().map(|w| w.0.clone()),
            "probability": wake.as_ref().map(|w| w.1),
            "conversation_started_unix": started,
            "files": stem,
        });
        let _ = std::fs::write(
            dir.join(format!("{stem}-false.json")),
            format!("{info:#}\n"),
        );
        log::info!(event = "false_wake", saved = true, files = copied, dir = dir.display().to_string().as_str(); "false alarm: {copied} files kept in {}", dir.display());
    }

    pub(super) fn on_wake(&mut self, d: wakeword::Detection, audio: Vec<i16>) {
        if self.mic_off() && self.phase != Phase::Listening {
            // Heard just before the microphone went off; the wake thread streams since then.
            log::info!(event = "wake_word_mic_off", name = d.name.as_str(); "wake word {} with the microphone off: ignored", d.name);
            self.mic_idle();
            self.d.mic.request_reset();
            return;
        }
        self.near_wake.woke();
        log::info!(event = "wake_word", name = d.name.as_str(), probability = d.probability as f64, at_s = d.at.as_secs_f64(); "wake word {} ({:.3})", d.name, d.probability);
        let answers = matches!(
            self.phase,
            Phase::Home | Phase::Offline | Phase::Error | Phase::Ringing
        );
        // The wake check: asked to the reflex helper, the detection waits for its answer
        // (on_wake_checked) with the frames that follow; nothing on the screen meanwhile.
        if answers && self.checking.is_none() {
            let ready = self.d.reflexes.as_ref().is_some_and(|r| r.link.ready());
            if ready
                && !audio.is_empty()
                && let Some((id, until)) = self.ask_check(audio.clone())
            {
                self.checking = Some(WakeChecking {
                    id,
                    det: d,
                    audio,
                    frames: Vec::new(),
                    asked: Instant::now(),
                    until,
                    first: None,
                });
                return;
            }
        }
        self.wake_accepted(d, Vec::new());
    }

    /// The helper asked to check `samples`: the check's id and until when it is waited for.
    fn ask_check(&mut self, samples: Vec<i16>) -> Option<(u64, Instant)> {
        let (r, w) = (self.d.reflexes.as_ref()?, self.cfg.wake_check.as_ref()?);
        let (id, phrase) = (self.next_check_id, w.phrase.clone());
        let asked = ReflexRequest::Verify {
            id,
            phrase,
            samples,
        };
        if !r.link.send(asked) {
            return None;
        }
        self.next_check_id += 1;
        Some((id, Instant::now() + w.timeout))
    }

    /// The wake check's answer (or none in time: `heard` None): the detection stands when the
    /// name is heard, the phrase cannot be checked or the check did not answer. Without the name
    /// the audio is checked once more, louder, and stands with the whole phrase in it; also when
    /// it is the second in a few seconds ([`WAKE_RETRY`]), unless other words were heard.
    pub(super) fn on_wake_checked(&mut self, heard: Option<(&str, bool)>, ms: f64, why: &str) {
        let Some(mut c) = self.checking.take() else {
            return;
        };
        let phrase = self.cfg.wake_check.as_ref().map(|w| w.phrase.clone());
        let phrase = phrase.as_deref().unwrap_or_default();
        let waited_ms = c.asked.elapsed().as_secs_f64() * 1000.0;
        // The louder audio's answer, if any; the first one said no.
        let louder = c.first.is_some().then(|| heard.map_or("", |h| h.0));
        let heard = match &c.first {
            Some(first) => Some((first.as_str(), true)),
            None => heard,
        };
        let (text, known) = heard.unwrap_or(("", false));
        // Under the device's own music the check hears nothing at all where the detector did:
        // no words is then "could not check", not "somebody said something else".
        let covered = known && text.is_empty() && self.music_sounds();
        let mut why = if covered {
            "nothing heard under music"
        } else {
            why
        };
        let mut keep = heard.is_none()
            || !known
            || covered
            || reflex::wake_check::heard_name(phrase, text)
            || louder.is_some_and(|t| reflex::wake_check::heard_phrase(phrase, t));
        if !keep
            && louder.is_none()
            && let Some(l) = reflex::wake_check::louder(phrase, &c.audio)
        {
            // The frames go on being kept meanwhile. A helper gone: the first answer decides.
            let first = text.to_string();
            if let Some((id, until)) = self.ask_check(l) {
                (c.id, c.until, c.first) = (id, until, Some(first));
                self.checking = Some(c);
                return;
            }
        }
        let dropped = self.wake_dropped.take();
        let others = |t| reflex::wake_check::other_words(t);
        if !keep && !others(text) && !louder.is_some_and(others) {
            let retry = self.cfg.wake_check.as_ref().map_or(WAKE_RETRY, |w| w.retry);
            if dropped.is_some_and(|at| c.asked.saturating_duration_since(at) <= retry) {
                keep = true;
                why = "again, soon after a dropped one";
            } else {
                self.wake_dropped = Some(Instant::now());
            }
        }
        log::info!(
            event = "wake_check", kept = keep, heard = text, louder = louder, known = known, why = why,
            probability = c.det.probability as f64, helper_ms = ms, waited_ms = waited_ms;
            "wake check: {} ({why}: {text:?}{}, {waited_ms:.0} ms)",
            if keep { "kept" } else { "dropped" },
            louder.map_or(String::new(), |t| format!(", louder {t:?}"))
        );
        if keep {
            self.wake_accepted(c.det, c.frames);
            return;
        }
        self.save_dropped_wake(&c.det, text, louder);
        self.mic_idle();
        self.d.mic.request_reset();
    }

    /// The microphone went off, or Stop was pressed, while a detection was being checked: no
    /// conversation comes of it, whatever the check hears (its answer finds nothing waiting).
    pub(super) fn cancel_check(&mut self, why: &str) {
        if self.checking.take().is_none() {
            return;
        }
        log::info!(event = "wake_check_cancelled", why = why; "wake check cancelled: {why}");
        self.wake_dropped = None;
        self.mic_idle();
        self.d.mic.request_reset();
    }

    /// Until when the running wake check is waited for.
    pub(super) fn check_deadline(&self) -> Option<Instant> {
        self.checking.as_ref().map(|c| c.until)
    }

    /// A detection dropped by the wake check: the microphone's last seconds (what woke the
    /// character) kept in `false-wakes/` like a "Falso allarme", with `"via": "check"`, for
    /// training the wake word again. Only with the recordings on.
    fn save_dropped_wake(&self, d: &wakeword::Detection, heard: &str, louder: Option<&str>) {
        let Some(path) = self
            .d
            .recorder
            .as_ref()
            .and_then(|r| r.save_context("wake"))
        else {
            return;
        };
        let Some(dir) = path
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.join("false-wakes"))
        else {
            return;
        };
        let stem = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .trim_end_matches("-wake")
            .to_string();
        let to = dir.join(format!("{stem}-wake.wav"));
        let moved = std::fs::create_dir_all(&dir).and_then(|()| {
            std::fs::rename(&path, &to).or_else(|_| {
                std::fs::copy(&path, &to)?;
                std::fs::remove_file(&path)
            })
        });
        if let Err(e) = moved {
            log::warn!("{}: {e}", to.display());
            return;
        }
        let info = serde_json::json!({
            "false_wake": true,
            "via": "check",
            "wake_word": d.name,
            "probability": d.probability,
            "check_heard": heard,
            // What the louder audio gave (null: it was not checked again).
            "louder": louder,
            "conversation_started_unix": serde_json::Value::Null,
            "detected_unix": now_unix(),
            "files": stem,
            "audio": "the microphone's last seconds, ending a moment after the detection",
        });
        let _ = std::fs::write(
            dir.join(format!("{stem}-false.json")),
            format!("{info:#}\n"),
        );
    }

    /// A detection that stands: a conversation, with the frames heard while it was checked.
    pub(super) fn wake_accepted(&mut self, d: wakeword::Detection, frames: Vec<CaptureFrame>) {
        self.last_wake = Some((d.name.clone(), d.probability));
        match self.phase {
            Phase::Home | Phase::Offline | Phase::Error => self.start_conversation(Trigger::Wake),
            Phase::Ringing => {
                self.stop_bell();
                self.start_conversation(Trigger::Wake);
            }
            _ => log::debug!("wake word ignored in {}", self.phase.name()),
        }
        // The wake thread already streams the frames after a detection: back to the detector
        // when no conversation listens to them.
        if self.phase != Phase::Listening {
            self.mic_idle();
            self.d.mic.request_reset();
            return;
        }
        // The cue plays from now: after these frames, or without a wake check after those the wake
        // thread sends with the detection.
        if let Some(g) = self.gate.as_mut().filter(|g| g.buf.is_empty()) {
            let before = frames.len().max(crate::wake_thread::PRE_ROLL_FRAMES);
            g.cue_s = (before * audio::FRAME_MS as usize) as f32 / 1000.0;
        }
        for f in frames {
            self.on_mic(f);
        }
    }

    pub(super) fn on_mic(&mut self, f: CaptureFrame) {
        if self.intercom_mic(&f) {
            return;
        }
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
            return;
        }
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
