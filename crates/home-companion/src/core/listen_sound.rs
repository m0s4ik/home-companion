// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The sound that says he listens (`Settings::listen_sound`): always, never, or after the wake word
//! only to who stops there. The screen says it at once in all three. That a sound over the words of
//! who goes on is no use is the idea of echo-dot-assist (docs/credits.md).

use super::*;

/// The listening sound waited with: is somebody going on after the wake word?
pub(super) struct CueWait {
    /// The utterance's samples so far.
    heard: usize,
    vad: Vad,
}

impl CueWait {
    pub(super) fn new() -> CueWait {
        CueWait {
            heard: 0,
            vad: Vad::new(),
        }
    }

    /// The utterance goes on with these samples. Some(true): a pause, as long as the one that ends
    /// a sentence and so after it is judged; Some(false): somebody speaks. The first
    /// [`reflex::vad::WAKE_TAIL_S`] may be the end of the name and do not count.
    pub(super) fn push(&mut self, samples: &[i16]) -> Option<bool> {
        let tail = (reflex::vad::WAKE_TAIL_S * 16_000.0) as usize;
        let skip = tail.saturating_sub(self.heard).min(samples.len());
        self.heard += samples.len();
        self.vad.push(&samples[skip..]);
        if self.vad.speech_ms() >= Vad::MIN_SPEECH_MS {
            Some(false)
        } else {
            (self.vad.silence_ms() >= Vad::END_SILENCE_MS).then_some(true)
        }
    }
}

impl Core {
    /// A conversation begins: its listening sound now, later ([`Self::wait_for_cue`]) or not at all.
    /// True: it played. Only the wake word is waited with: when he opens the microphone himself, or
    /// for Talk, nobody has begun to speak, and the sound says when to. Nor with the device's own music
    /// on, also lowered: it is a sound that goes on, and would be taken for somebody who does.
    pub(super) fn listen_cue(&mut self, trigger: Trigger) -> bool {
        let waits = self.listen_sound == ListenSound::Auto
            && trigger == Trigger::Wake
            && !self.music_sounds();
        self.cue_wait = waits.then(CueWait::new);
        let now = !waits && self.listen_sound != ListenSound::Never;
        if now {
            self.cue("wake");
        }
        now
    }

    /// The next samples of the utterance, once the reflexes have had them. After more than the end of
    /// the name, a short word maybe, they are asked what it was: until they answer the pause goes on.
    pub(super) fn wait_for_cue(&mut self, samples: &[i16]) {
        let Some(pause) = self.cue_wait.as_mut().and_then(|w| w.push(samples)) else {
            return;
        };
        let asked = |g: &Gate| {
            let sound = g
                .vad
                .span()
                .is_some_and(|(_, b)| b > reflex::vad::WAKE_TAIL_S);
            sound && g.want.is_none() && g.st.as_ref().is_some_and(|st| st.end_sent())
        };
        if pause && self.gate.as_ref().is_some_and(asked) {
            return;
        }
        self.cue_wait = None;
        // Sent already, its speech over: nobody is listened to any more.
        let over = |g: &Gate| g.want.is_some_and(|w| w.over);
        if !pause || self.gate.as_ref().is_some_and(over) {
            return;
        }
        log::info!(event = "listen_sound"; "nothing said after the wake word: the listening sound");
        self.cue("wake");
        if let Some(g) = &mut self.gate {
            g.cue_s = Some(g.buf.len() as f32 / 16_000.0);
        }
    }
}
