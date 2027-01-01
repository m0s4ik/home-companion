// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! One conversation (or announcement) and its latencies. Every conversation ends with one
//! `conversation` log line (target `home_companion::conversation`) carrying them (design section 13:
//! "added latency measured").

use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Wake,
    Talk,
    Announcement,
    /// The answer was a question: the microphone opens again by itself (Home Assistant's
    /// `continue_conversation` never reaches a Wyoming satellite).
    FollowUp,
    /// Not a conversation: he says good morning (core/morning.rs).
    Morning,
    /// A step of the recipe on the screen.
    Recipe,
}

impl Trigger {
    pub fn name(self) -> &'static str {
        match self {
            Trigger::Wake => "wake",
            Trigger::Talk => "talk",
            Trigger::Announcement => "announcement",
            Trigger::FollowUp => "follow_up",
            Trigger::Morning => "morning",
            Trigger::Recipe => "recipe",
        }
    }
}

/// What happens to Home Assistant's answer (its words, its voice) in a conversation. Set in one
/// place each (core.rs); read wherever the answer arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerPolicy {
    /// Shown and spoken.
    Play,
    /// The brain carried out a house command here (its "done" card is up, the success sound
    /// played): a short answer is not spoken ([`Swallow::HouseQuiet`]) unless a command for later
    /// is what it tells ([`Conversation::for_later`]), a silent Home Assistant
    /// ends the conversation quietly ("house_done_silent"), not as an error.
    AfterCommand,
    /// Never shown nor spoken; its audio, when it comes, is acknowledged with `played`.
    Swallow(Swallow),
}

/// Why an answer is swallowed (the conversation's outcome says it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Swallow {
    /// Stop pressed (or do not disturb on an announcement).
    Stopped,
    /// A short answer after a house command: the success sound already said it.
    HouseQuiet,
    /// The brain's Yes/No question was asked or answered in this conversation: the screen and
    /// the brain say what follows, Home Assistant's words would repeat it.
    Asked,
}

impl AnswerPolicy {
    pub fn swallows(self) -> bool {
        matches!(self, AnswerPolicy::Swallow(_))
    }
}

pub struct Conversation {
    pub id: u64,
    pub trigger: Trigger,
    pub started_at: Instant,
    pub detection_at: Option<Instant>,
    pub run_pipeline_at: Option<Instant>,
    pub first_chunk_at: Option<Instant>,
    pub transcript_at: Option<Instant>,
    pub synth_at: Option<Instant>,
    pub audio_start_at: Option<Instant>,
    pub first_sample_at: Option<Instant>,
    pub audio_stop_at: Option<Instant>,
    pub played_at: Option<Instant>,
    /// Capture frame index of the first chunk sent (chunk timestamps start at 0).
    pub first_frame: Option<u64>,
    /// Frames sent in one burst before the live ones (held back for the reflexes): the live
    /// chunks' timestamps go on from there.
    pub live_offset: u64,
    pub frames_sent: u64,
    pub heard: String,
    pub answer: String,
    /// Bytes of answer audio received and their format.
    pub answer_bytes: u64,
    pub answer_format: Option<wyoming::AudioFormat>,
    /// What happens to Home Assistant's answer in this conversation ([`AnswerPolicy`]).
    pub policy: AnswerPolicy,
    /// A house command for later was made in it: its answer says what and when, so that it is
    /// spoken however short ([`AnswerPolicy::AfterCommand`]).
    pub for_later: bool,
    /// The brain's Yes/No question this conversation was opened to hear the answer to (the
    /// microphone opened by itself when the question appeared): its id.
    pub answering: Option<i64>,
    /// We ended our microphone stream with `audio-stop` (the Stop button).
    pub audio_stop_sent: bool,
    /// Opened by conversation mode after an answer, not by the user: nobody asked for it, so
    /// with nothing understood in it it ends without the error's sound and face.
    pub window: bool,
    /// The answer's audio stream, while it plays.
    pub stream: Option<audio::Stream>,
    /// The audio sent to Home Assistant in this conversation's run, kept until its
    /// speech-to-text starts (`transcribe`): the run may fail before it with
    /// `stt-provider-missing` (an integration reloading) and is then tried once more with it.
    pub sent: Vec<i16>,
    /// Home Assistant's speech-to-text started (`sent` is no longer kept), or the run was
    /// already tried again: no second try.
    pub no_retry: bool,
    /// The body's own recognizer found no words in what was sent to Home Assistant (the
    /// reflexes let it go as "no words yet").
    pub no_words: bool,
    /// What was sent, but for its first sound and the pause after it: sent once more, alone, if
    /// Home Assistant finds no words, having closed the command at that sound. None: no such
    /// pause, or sent already.
    pub after_pause: Option<Vec<i16>>,
    /// Heard after a question of the character's and sent to Home Assistant though the body's own
    /// recognizer found no words in it: a "sì" too short for it, or a cough. Whatever goes wrong
    /// with it is not shown nor heard, and to the brain's question it is a yes only if it is a
    /// plain one ([`reflex::grammar::plain_yes`]).
    pub wordless: bool,
    /// The body's own recognizer found words in it.
    pub words: bool,
    /// The "I heard you" sound was made.
    pub heard_cue: bool,
    /// The run is tried again then (`stt-provider-missing`); meanwhile the microphone's audio
    /// is kept, not sent.
    pub retry_at: Option<Instant>,
    /// An announcement that is a message of the intercom, not the other room's turn in a call.
    pub message: bool,
    /// "Only its own room": its speech could not go to Home Assistant, an adult was asked for. That
    /// is its outcome ("voice_off"), however it ends.
    pub voice_off: bool,
}

/// The fields of the `conversation` line, kept for tests.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub id: u64,
    pub trigger: &'static str,
    pub outcome: String,
    pub detect_to_run_pipeline_ms: Option<f64>,
    pub audio_stop_to_played_ms: Option<f64>,
    pub audio_start_to_first_sample_ms: Option<f64>,
    pub audio_seconds_sent: f64,
    pub answer_seconds: f64,
    pub heard: String,
    pub answer: String,
}

fn ms(a: Option<Instant>, b: Option<Instant>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) if b >= a => Some((b - a).as_secs_f64() * 1e3),
        _ => None,
    }
}

impl Conversation {
    pub fn new(id: u64, trigger: Trigger) -> Conversation {
        Conversation {
            id,
            trigger,
            started_at: Instant::now(),
            detection_at: None,
            run_pipeline_at: None,
            first_chunk_at: None,
            transcript_at: None,
            synth_at: None,
            audio_start_at: None,
            first_sample_at: None,
            audio_stop_at: None,
            played_at: None,
            first_frame: None,
            live_offset: 0,
            frames_sent: 0,
            heard: String::new(),
            answer: String::new(),
            answer_bytes: 0,
            answer_format: None,
            policy: AnswerPolicy::Play,
            for_later: false,
            answering: None,
            audio_stop_sent: false,
            window: false,
            stream: None,
            sent: Vec::new(),
            no_retry: false,
            no_words: false,
            words: false,
            heard_cue: false,
            after_pause: None,
            wordless: false,
            retry_at: None,
            message: false,
            voice_off: false,
        }
    }

    /// Its answer is swallowed for `why`, unless it already is (the first reason stays).
    pub fn swallow(&mut self, why: Swallow) {
        if !self.policy.swallows() {
            self.policy = AnswerPolicy::Swallow(why);
        }
    }

    pub fn answer_seconds(&self) -> f64 {
        match &self.answer_format {
            Some(f) if f.rate > 0 => {
                self.answer_bytes as f64
                    / (f.rate as f64 * f.width.max(1) as f64 * f.channels.max(1) as f64)
            }
            _ => 0.0,
        }
    }

    pub fn record(&self, outcome: &str) -> Record {
        Record {
            id: self.id,
            trigger: self.trigger.name(),
            outcome: outcome.to_string(),
            detect_to_run_pipeline_ms: ms(self.detection_at, self.run_pipeline_at),
            audio_stop_to_played_ms: ms(self.audio_stop_at, self.played_at),
            audio_start_to_first_sample_ms: ms(self.audio_start_at, self.first_sample_at),
            audio_seconds_sent: self.frames_sent as f64 * audio::FRAME_MS as f64 / 1000.0,
            answer_seconds: self.answer_seconds(),
            heard: self.heard.clone(),
            answer: self.answer.clone(),
        }
    }

    /// Writes the `conversation` line and returns its record.
    pub fn log(&self, outcome: &str) -> Record {
        let r = self.record(outcome);
        let o = |v: Option<f64>| v.map_or(-1.0, |x| (x * 10.0).round() / 10.0);
        log::info!(
            target: "home_companion::conversation",
            event = "conversation",
            id = self.id,
            trigger = r.trigger,
            detect_to_run_pipeline_ms = o(r.detect_to_run_pipeline_ms),
            run_pipeline_to_first_chunk_ms = o(ms(self.run_pipeline_at, self.first_chunk_at)),
            first_chunk_to_transcript_ms = o(ms(self.first_chunk_at, self.transcript_at)),
            transcript_to_audio_start_ms = o(ms(self.transcript_at, self.audio_start_at)),
            audio_start_to_first_sample_ms = o(r.audio_start_to_first_sample_ms),
            audio_stop_to_played_ms = o(r.audio_stop_to_played_ms),
            total_ms = o(ms(Some(self.started_at), Some(Instant::now()))),
            audio_seconds_sent = r.audio_seconds_sent,
            answer_seconds = (r.answer_seconds * 1000.0).round() / 1000.0,
            heard = r.heard.as_str(),
            answer = r.answer.as_str(),
            outcome = outcome;
            "conversation {} ({}) ended: {outcome}", self.id, r.trigger
        );
        r
    }
}
