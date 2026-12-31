// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What a run given up still sends. Home Assistant cancels a run when a new one is asked for, but not
//! the voice of its answer, which goes on by itself on the same connection up to its `audio-stop`,
//! mixed with the messages of the new run. Nothing on the wire says whose a message is. Told apart
//! here by their order (nothing of the new run's answer comes before its own transcript) and, with
//! two voices at once, by the timestamps, which each counts from its own start.

use super::*;

/// A voice silent this long, or that has not begun, does not come any more.
const LATE_QUIET: Duration = Duration::from_secs(10);

/// A run given up ([`PREVIOUS_RUN_CAP`], or quiet), as long as something of it may come.
pub(super) struct Late {
    conv: u64,
    /// Its transcript had come: the next one is not its own.
    understood: bool,
    /// Its answer's words came: a voice follows them.
    answered: bool,
    /// Its voice is coming: the timestamp its next chunk will have.
    voice: Option<i64>,
    /// `played` sent already, when it was stopped.
    played: bool,
    last_heard: Instant,
}

impl Late {
    /// Something of it is known to come, whatever the new run does.
    fn sure(&self) -> bool {
        self.answered || self.voice.is_some()
    }
}

/// The timestamp after this one's audio, for the next chunk or the end of a voice.
pub(super) fn next_timestamp(voice: Option<i64>, m: &Message) -> Option<i64> {
    match m {
        Message::AudioStart { timestamp, .. } => Some(timestamp.unwrap_or(0)),
        Message::AudioChunk {
            format,
            timestamp,
            audio,
        } => {
            let at = timestamp.or(voice)?;
            Some(at + format.millis(audio.len()))
        }
        Message::AudioStop { .. } => None,
        _ => voice,
    }
}

impl Core {
    /// The run in progress is not waited for any more: what it still sends is swallowed.
    pub(super) fn give_up_run(&mut self, why: &str) {
        if let Some(r) = &self.run {
            self.late.push(Late {
                conv: r.conv,
                understood: r.understood,
                answered: r.answered,
                voice: r.voice,
                played: r.played,
                last_heard: Instant::now(),
            });
        }
        self.run_over(why);
    }

    /// `m` is of a run given up: swallowed. A voice is acknowledged at its end, as Home Assistant
    /// waits for that. Never waited for: without its end the new conversation goes on the same.
    pub(super) fn late_takes(&mut self, m: &Message) -> bool {
        self.late.retain(|l| l.last_heard.elapsed() < LATE_QUIET);
        if self.late.is_empty() {
            return false;
        }
        let run = self.run.as_ref();
        let (transcribed, mine) = run.map_or((true, None), |r| (r.transcribed, r.voice));
        // The new run's own transcript has not come: no answer can be its own.
        let before = run.is_some_and(|r| !r.understood);
        let near =
            |a: Option<i64>, b: Option<i64>| a.zip(b).is_some_and(|(a, b)| a.abs_diff(b) <= 1);
        let i = match m {
            Message::VoiceStarted { .. } | Message::VoiceStopped { .. } => {
                return !transcribed && self.late.iter().any(|l| !l.understood);
            }
            Message::Transcript(_) => {
                if !transcribed && self.late.iter().any(|l| !l.understood) {
                    log::info!(event = "late_run", what = "transcript"; "transcript of a run given up: swallowed");
                    return true;
                }
                // What had not begun by now was cancelled with its run.
                self.late.retain(Late::sure);
                return false;
            }
            Message::Synthesize(s) => {
                if !before {
                    // The new answer's words: a voice not begun yet is theirs.
                    self.late.retain(|l| l.voice.is_some());
                    return false;
                }
                log::info!(event = "late_run", what = "synthesize", answer = s.text.as_str(); "answer of a run given up: swallowed");
                if let Some(l) = self.late.iter_mut().find(|l| !l.answered) {
                    (l.answered, l.last_heard) = (true, Instant::now());
                }
                return true;
            }
            Message::AudioStart { .. } => {
                let waits = |l: &Late| l.voice.is_none();
                let i = (self.late.iter().position(|l| waits(l) && l.answered))
                    .or_else(|| self.late.iter().position(|l| waits(l) && before));
                if let Some(i) = i {
                    log::info!(event = "late_run", what = "voice", conversation = self.late[i].conv; "voice of conversation {}, given up: swallowed", self.late[i].conv);
                }
                i
            }
            Message::AudioChunk { timestamp, .. } | Message::AudioStop { timestamp } => {
                if near(*timestamp, mine) {
                    return false;
                }
                let theirs = self.late.iter().position(|l| near(*timestamp, l.voice));
                // Out of step: of the new voice, if there is one.
                theirs.or_else(|| {
                    let other = mine.is_some() || (run.is_none() && self.conv.is_some());
                    self.late.iter().position(|l| !other && l.voice.is_some())
                })
            }
            _ => None,
        };
        let Some(i) = i else { return false };
        let l = &mut self.late[i];
        l.voice = next_timestamp(l.voice, m);
        l.last_heard = Instant::now();
        if let Message::AudioStop { timestamp } = m {
            let l = self.late.remove(i);
            if !l.played {
                self.send(&Message::Played);
            }
            log::info!(event = "late_run", what = "over", conversation = l.conv; "the voice of conversation {} ended", l.conv);
            if timestamp.is_none() {
                // It was an announcement, and the new run was left for it.
                self.run_cancelled();
            }
        }
        true
    }
}
