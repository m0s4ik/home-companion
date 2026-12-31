// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The wake word and the stop word: heard, checked, taken or dropped.

use super::reflexes::{one_letter_away, word_spans};
use super::*;

impl Core {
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

    /// The stop word listens only while there is something to stop: an answer, a bell, a due
    /// reminder on the screen, the second in which a spoken yes can still be taken back, a
    /// question that waits for the PIN.
    pub(super) fn stop_wanted(&self, p: Phase) -> bool {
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

    /// What the character is saying, since when, and how long it lasts: its own phrase (a reflex's
    /// answer, a ringing timer's words) or Home Assistant's answer.
    fn saying(&self) -> (String, Option<Instant>, Option<Duration>) {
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
        }
    }

    pub(super) fn on_stop_word(&mut self, d: wakeword::Detection) {
        log::info!(event = "stop_word", name = d.name.as_str(), probability = d.probability as f64, phase = self.phase.name(); "stop word {} ({:.3}) in {}", d.name, d.probability, self.phase.name());
        if matches!(self.phase, Phase::Speaking | Phase::Ringing) {
            let (text, since, len) = self.saying();
            if let Some(e) = echo_at(&d.name, &text, since.map(|t| t.elapsed()), len) {
                self.save_echo(&d, &text, &e);
                if e.ignored {
                    log::info!(event = "stop_word_echo", name = d.name.as_str(), word = e.word.as_str(), at_s = e.at_s as f64, heard_s = e.heard_s.unwrap_or(-1.0) as f64; "stop word {} ignored: the body says {:?} near then", d.name, e.word);
                    return;
                }
                log::info!(event = "stop_word_near", name = d.name.as_str(), word = e.word.as_str(), at_s = e.at_s as f64, heard_s = e.heard_s.unwrap_or(-1.0) as f64; "stop word {}: {:?} is said at another time, so it is the user's", d.name, e.word);
            }
        }
        if self.phase.in_conversation() {
            self.rang_heard(by::STOP_WORD);
        }
        match self.phase {
            Phase::Ringing if self.radio_wakes() => self.snooze_the_station("stop word"),
            // Thinking: a wrong transcript on the screen; the answer is dropped (the pipeline
            // itself cannot be cancelled).
            Phase::Thinking | Phase::Speaking | Phase::Ringing => self.on_stop(by::STOP_WORD),
            _ if self.confirming_now().is_some() => self.on_stop(by::STOP_WORD),
            Phase::Home | Phase::Offline if self.intercom.in_call() => self.on_stop(by::STOP_WORD),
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

    /// A wake word may stop what goes on: the user's own request being thought about, or its answer.
    /// Not an announcement, a call, or a question that waits for a yes (being said, on the screen,
    /// or answered a moment ago): the stop word and the screen's buttons are for those.
    pub(super) fn interruptible(&self) -> bool {
        matches!(self.phase, Phase::Thinking | Phase::Speaking)
            && self.asking_voice.is_none()
            && self.question.is_none()
            && self.confirming_now().is_none()
            && !self.intercom.in_call()
            && self.conv.as_ref().is_some_and(|c| {
                c.trigger != Trigger::Announcement && c.answering.is_none() && !c.policy.swallows()
            })
    }

    /// The character speaks, and the wake word may be his own voice: his name is in what he says,
    /// anywhere (when it is said is only an estimate, and a wrong one would have him wake himself),
    /// or his words are not here yet.
    fn may_say_his_name(&self) -> bool {
        let phrase = self.cfg.wake_check.as_ref().map(|w| w.phrase.as_str());
        let text = self.saying().0;
        text.is_empty() || says_name(phrase.unwrap_or_default(), &text)
    }

    /// His voice silent while a wake word heard over it is checked: the microphone then hears only
    /// who called, who may go straight on. It comes back if the check drops the detection.
    pub(super) fn voice_down(&self, down: bool) {
        let answer = self.conv.as_ref().and_then(|c| c.stream.as_ref());
        for s in answer.into_iter().chain(&self.replay) {
            s.set_gain(if down { 0.0 } else { 1.0 });
        }
    }

    /// Nothing comes of a detection: the detector listens again.
    pub(super) fn wake_over(&mut self) {
        self.voice_down(false);
        self.mic_idle();
        self.d.mic.request_reset();
    }

    /// The wake word over the user's own request, or its answer: that ends as with the stop word,
    /// and he listens. What waits for the end of a conversation (a bell) waits for the new one's.
    fn interrupt(&mut self) {
        let was = self.phase;
        log::info!(event = "interrupted", phase = was.name(); "the wake word in {}: stopped, listening", was.name());
        self.interrupting = true;
        self.stop_conversation();
        self.interrupting = false;
        self.start_conversation(Trigger::Wake);
        if self.phase == was && self.local_until.is_none() {
            // It could not start (no Home Assistant).
            self.go_idle();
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
        self.on_stop(by::TOUCH);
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

    /// How clearly the wake word was heard (nearest::measure): for now only written down, in the
    /// journal and next to the recordings, to compare the devices of a house.
    fn score_wake(&mut self, audio: &[i16], room: Option<f32>) {
        self.wake_score = (!audio.is_empty()).then(|| {
            crate::nearest::measure::score(audio, room, self.sounding(), &self.cfg.mic_cal)
        });
        if let Some(s) = self.wake_score {
            log::info!(
                event = "wake_score", db = s.db() as f64, word_dbfs = s.word as f64, now_dbfs = s.now as f64,
                room_dbfs = s.room as f64, room_known = room.is_some(), flags = s.flags;
                "wake word heard {:.1} dB over the room (word {:.1}, under it {:.1}, room {:.1} dBFS)",
                s.db(), s.word, s.now, s.room
            );
        }
    }

    pub(super) fn on_wake(&mut self, d: wakeword::Detection, audio: Vec<i16>, room: Option<f32>) {
        if self.mic_off() && self.phase != Phase::Listening {
            // Heard just before the microphone went off; the wake thread streams since then.
            log::info!(event = "wake_word_mic_off", name = d.name.as_str(); "wake word {} with the microphone off: ignored", d.name);
            self.mic_idle();
            self.d.mic.request_reset();
            return;
        }
        self.near_wake.woke();
        log::info!(event = "wake_word", name = d.name.as_str(), probability = d.probability as f64, at_s = d.at.as_secs_f64(); "wake word {} ({:.3})", d.name, d.probability);
        self.score_wake(&audio, room);
        let heard = Instant::now();
        let interrupts = self.interruptible();
        let answers = interrupts
            || matches!(
                self.phase,
                Phase::Home | Phase::Offline | Phase::Error | Phase::Ringing
            );
        // Over a request or its answer a detection needs the check, and over his voice to be
        // somebody else's. Without any helper he can still be called while he thinks.
        let over_voice = interrupts && self.phase == Phase::Speaking;
        let own_voice = over_voice && self.may_say_his_name();
        // The wake check: asked to the reflex helper, the detection waits for its answer
        // (on_wake_checked) with the frames that follow; nothing on the screen meanwhile.
        if answers && self.checking.is_none() && !own_voice {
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
                    kept: false,
                    interrupts,
                    over_voice,
                });
                self.voice_down(over_voice);
                self.nearest_detected(heard, false, true);
                return;
            }
        }
        let checks = self.d.reflexes.is_some() && self.cfg.wake_check.is_some();
        if over_voice || (interrupts && checks) {
            log::info!(event = "wake_word_ignored", own_voice = own_voice; "wake word over an answer ignored: {}", if own_voice { "it may be his own voice" } else { "it cannot be checked" });
            self.nearest_busy(heard);
            self.wake_over();
            return;
        }
        self.nearest_unchecked(heard, d, answers);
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
    /// it is the second in a few seconds ([`WAKE_RETRY`]), unless other words were heard. Where it
    /// would throw an answer away only the name heard, or the phrase louder, will do; over the
    /// character's own voice, only the phrase.
    pub(super) fn on_wake_checked(&mut self, heard: Option<(&str, bool)>, ms: f64, why: &str) {
        let Some(mut c) = self.checking.take_if(|c| !c.kept) else {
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
        let unsure = heard.is_none() || !known || covered;
        let mut keep = (unsure && !c.interrupts)
            || if c.over_voice {
                reflex::wake_check::holds_phrase(phrase, text)
            } else {
                reflex::wake_check::heard_name(phrase, text)
            }
            || louder.is_some_and(|t| reflex::wake_check::heard_phrase(phrase, t));
        if !keep
            && known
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
        if !keep && !c.interrupts && !others(text) && !louder.is_some_and(others) {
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
            if c.over_voice {
                from_the_name_on(&mut c.frames);
            }
            self.nearest_kept(c);
            return;
        }
        self.nearest_step(Instant::now(), crate::nearest::In::Checked { kept: false });
        self.save_dropped_wake(&c.det, text, louder);
        self.wake_over();
    }

    /// The microphone went off, or Stop was pressed, while a detection was being checked: no
    /// conversation comes of it, whatever the check hears (its answer finds nothing waiting).
    pub(super) fn cancel_check(&mut self, why: &str) {
        if self.checking.take().is_none() {
            return;
        }
        log::info!(event = "wake_check_cancelled", why = why; "wake check cancelled: {why}");
        self.wake_dropped = None;
        self.nearest_step(Instant::now(), crate::nearest::In::Cancelled);
        self.wake_over();
    }

    /// Until when the running wake check is waited for.
    pub(super) fn check_deadline(&self) -> Option<Instant> {
        self.checking.as_ref().filter(|c| !c.kept).map(|c| c.until)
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
            "wake_score": self.wake_score.map(|s| s.json()),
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
            Phase::Ringing => self.talk_over_the_bell(Trigger::Wake),
            _ if self.interruptible() => self.interrupt(),
            _ => log::debug!("wake word ignored in {}", self.phase.name()),
        }
        // The wake thread already streams the frames after a detection: back to the detector
        // when no conversation listens to them.
        if self.phase != Phase::Listening {
            self.wake_over();
            return;
        }
        if let Some(s) = self.wake_score.take() {
            self.sidecar = Some(serde_json::json!({ "wake_score": s.json() }));
        }
        // The cue plays from now: after these frames, or without a wake check after those the wake
        // thread sends with the detection.
        if let Some(g) = self.gate.as_mut().filter(|g| g.buf.is_empty()) {
            let before = frames.len().max(crate::wake_thread::PRE_ROLL_FRAMES);
            let at = (before * audio::FRAME_MS as usize) as f32 / 1000.0;
            g.cue_s = g.cue_s.map(|_| at);
        }
        for f in frames {
            self.on_mic(f);
        }
    }
}

/// A word like a stop word in what the character says, and when.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Echo {
    pub(super) word: String,
    /// When the word is said, from the start of the voice (seconds), and the voice's length
    /// (known, or estimated from the text).
    pub(super) at_s: f32,
    pub(super) len_s: f32,
    pub(super) estimated: bool,
    /// When the stop word was heard, from the same start (None: no start known).
    pub(super) heard_s: Option<f32>,
    /// Inside the window around the word: the detection is ignored.
    pub(super) ignored: bool,
}

/// Around the moment a word like a stop word is said, its detection is the character's own
/// voice: from this long before (an early estimate) to this long after (the detector answers
/// at the word's end, with its window).
pub(super) const ECHO_BEFORE_S: f32 = 2.0;

pub(super) const ECHO_AFTER_S: f32 = 3.0;

/// Of the frames from before a detection, those that may hold words said right after the name: the
/// detector fires up to 0.1 s after it.
const AFTER_NAME_FRAMES: usize = 5;

/// The frames from a detection over his voice, without those from before the end of the name: they
/// hold his voice, not yet silent, and nothing of what the user goes on to say.
pub(super) fn from_the_name_on(frames: &mut Vec<CaptureFrame>) {
    let his = crate::wake_thread::PRE_ROLL_FRAMES - AFTER_NAME_FRAMES;
    frames.drain(..his.min(frames.len()));
}

/// The character's name (the last word of `phrase`, the wake phrase) can be heard in `text` said
/// aloud: its beginning, in a word or across words ("al fresco", "al freddo" for "alfred"), or a word
/// one letter away; or the phrase's, two words that begin as its two ("ok, alle tre").
pub(super) fn says_name(phrase: &str, text: &str) -> bool {
    let letters = |s: &str| -> String {
        let s = s.to_lowercase();
        s.chars().filter(|c| c.is_alphanumeric()).collect()
    };
    let start = |s: &str, n: usize| s.chars().take(n).collect::<String>();
    let name = letters(&reflex::wake_check::name(phrase));
    let stem = start(&name, name.chars().count().saturating_sub(2).max(4));
    let words: Vec<_> = word_spans(text).iter().map(|(_, w)| letters(w)).collect();
    let first = phrase.split_whitespace().rev().nth(1).map(letters);
    letters(text).contains(&stem)
        || words.iter().any(|w| one_letter_away(w, &name))
        || first.is_some_and(|f| {
            let begin = |w: &str, as_: &str| w.starts_with(&start(as_, 2));
            words
                .windows(2)
                .any(|w| begin(&w[0], &f) && begin(&w[1], &name))
        })
}

/// Frames kept while a wake check runs (3 s; its two decodings take less than one together).
pub(super) const CHECK_FRAMES: usize = 150;
