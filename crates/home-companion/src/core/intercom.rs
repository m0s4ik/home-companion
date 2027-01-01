// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The core's side of the intercom ([`crate::intercom`]): the microphone for a message or a
//! turn of a call, the recording sent, the sounds and words of what happens. After every event
//! [`Core::intercom_sync`] makes the screen and the microphone follow the intercom's state.

use super::*;
use crate::intercom::{
    Act, Action, Button, Cmd, Home, LastMessage, Peer, Press, QUEUE_FOR, QUEUE_MAX, Situation, View,
};

/// The room still rings with the wake cue this long after its end (samples).
const CUE_TAIL: usize = 16_000 * 15 / 100;
/// The words of a message may pause longer than a call's.
const MESSAGE_SILENCE_MS: u32 = 1_600;
const TURN_SILENCE_MS: u32 = 1_100;
/// Speech needed before a silence ends the recording.
const SPEECH_MS: u32 = 240;
const NOBODY_MS: u32 = 7_000;
/// The longest recording (the brain takes 65 s).
const LONGEST_S: usize = 60;
/// How long the reflex helper may take to say whether the words were "hang up".
const VERDICT_WAIT: Duration = Duration::from_millis(700);

/// The microphone recording for the intercom.
pub(super) struct Rec {
    /// The utterance's number for the reflex helper (None: no helper).
    helper: Option<u64>,
    pcm: Vec<i16>,
    /// Samples of the wake cue still to come: not speech, and not for the other room.
    skip: usize,
    vad: Vad,
    opened: Instant,
    /// The speech is over: waiting for the helper's verdict since then.
    over: Option<Instant>,
}

/// The last message is kept this long: until then the widget shows it (only its time is
/// written there, no day) and plays it again. In memory only.
const KEPT_FOR: i64 = 12 * 3600;
/// The longest voice kept (a message is a minute at the most, and its two notes).
const KEPT_S: usize = 65;

/// The last message received.
pub(super) struct Kept {
    id: u64,
    from: Peer,
    /// Unix seconds.
    at: i64,
    heard: bool,
    /// It waits in the queue for the voice of the device.
    waits: bool,
    /// How long its voice is (0: not known).
    length_ms: u64,
    /// Its voice as Home Assistant sent it, once it is all here.
    voice: Option<(audio::StreamFormat, Vec<u8>)>,
}

/// A message that came while the voice of the device was in use (a conversation, a call, another
/// message, a bell): played as soon as it is free.
pub(super) struct Waiting {
    id: u64,
    from: Peer,
    /// Unix seconds.
    at: i64,
    since: Instant,
    length_ms: u64,
    /// Not here yet: Home Assistant plays one announcement at a time, and the brain of the
    /// sender tries again.
    voice: Option<(audio::StreamFormat, Vec<u8>)>,
}

/// An announcement as it comes: the signal that says it is a message may be a moment later
/// (Home Assistant sends the two on different ways).
pub(super) struct Voice {
    format: audio::StreamFormat,
    pcm: Vec<u8>,
    pub(super) at: Instant,
    /// It is a message's.
    pub(super) message: bool,
    /// It begins as one: its signal may be on its way.
    chime: bool,
    /// Which one's.
    id: u64,
    done: bool,
    /// Not played: the microphone was open.
    swallowed: bool,
}

/// The audio that Home Assistant has just begun to send, until it is known whether it is a
/// message's ([`crate::intercom::begins_with_chime`]).
pub(super) struct Opening {
    start: Message,
    format: AudioFormat,
    chunks: Vec<Message>,
    pcm: Vec<u8>,
}

/// Two voices are the same one if their lengths are this near.
const SAME_MS: u64 = 100;
/// How much later than its voice a signal may come.
const LATE: Duration = Duration::from_secs(2);
/// How much earlier than its voice it may come (seconds).
const EARLY: i64 = 15;

impl Voice {
    pub(super) fn push(&mut self, pcm: &[u8]) {
        let f = &self.format;
        let second = f.rate as usize * f.width as usize * f.channels.max(1) as usize;
        let room = (KEPT_S * second).saturating_sub(self.pcm.len());
        self.pcm.extend_from_slice(&pcm[..pcm.len().min(room)]);
    }

    fn length_ms(&self) -> u64 {
        let f = &self.format;
        let second = f.rate as u64 * f.width as u64 * f.channels.max(1) as u64;
        self.pcm.len() as u64 * 1000 / second.max(1)
    }
}

impl Core {
    pub(super) fn on_intercom(&mut self, c: Cmd) {
        let now = Instant::now();
        let acts = match c {
            Cmd::Ask { id, action, to } => {
                let (r, acts) = self.intercom_ask(action, to, now);
                log::info!(event = "intercom_ask", action = format!("{action:?}").as_str(), ok = r.is_ok(); "intercom: {action:?} → {r:?}");
                self.brain_send(crate::intercom::result_request(id, r));
                acts
            }
            Cmd::Signal(s) => {
                let me = self.d.intercom.as_ref().map(|l| l.me()).unwrap_or_default();
                if self.reminder_signal(&s, &me, now) {
                    return;
                }
                if crate::intercom::Bells::theirs(&s.kind) {
                    self.bells_signal(&s, &me, now);
                    return;
                }
                let message = s.kind == "message" && s.from != me;
                let dnd = self.dnd(now_unix());
                let is = Situation {
                    dnd,
                    // The intercom's own microphone too: what comes now is not played.
                    talking: self.conv.as_ref().is_some_and(|c| {
                        c.trigger != Trigger::Announcement && !c.policy.swallows()
                    }) || self.checking.is_some()
                        || self.rec.is_some()
                        || self.intercom.wants_mic()
                        || (message
                            && (self.voice_just_swallowed(now)
                                || (!dnd && self.message_must_wait(now)))),
                    full: self.queue.len() >= QUEUE_MAX,
                };
                if me.is_empty() || !s.to.contains(&me) {
                    return;
                }
                if message {
                    let waits = is.talking && !is.dnd && !is.full;
                    self.message_id += 1;
                    self.kept = Some(Kept {
                        id: self.message_id,
                        from: Peer {
                            entities: vec![s.from.clone()],
                            name: s.from_name.clone(),
                        },
                        at: now_unix() as i64,
                        heard: !is.dnd && !is.talking,
                        waits,
                        length_ms: s.length_ms,
                        voice: None,
                    });
                    if waits {
                        self.enqueue(now);
                    }
                }
                log::info!(event = "intercom_signal", kind = s.kind.as_str(), from = s.from.as_str(), why = s.why.as_str(); "intercom: {} from {}", s.kind, s.from_name);
                let acts = self.intercom.signal(&s, &me, is, now);
                if message {
                    self.message_told(now);
                }
                acts
            }
            Cmd::Button(b) if self.intercom.view().is_none() => {
                self.bells_button(b, now);
                return;
            }
            Cmd::Button(b) => {
                if b == Button::Yes && self.rec.is_some() {
                    // "Send", "Over": what was said so far goes.
                    self.intercom_recorded();
                    return;
                }
                self.intercom.button(b, now)
            }
            Cmd::Sent { call, id, ok } => self.intercom.sent(&call, id, ok, now),
            Cmd::Rooms(r) => {
                if self.rooms.as_ref() != Some(&r) {
                    log::info!(event = "intercom_rooms", rooms = r.len(); "intercom: {} other rooms", r.len());
                }
                self.rooms_back(&r);
                self.rooms = Some(r);
                return;
            }
            Cmd::AskRooms { now } => {
                if let Some(l) = &self.d.intercom {
                    l.ask_rooms(now);
                }
                return;
            }
            Cmd::Press(p) => self.intercom_press(p, now),
            Cmd::Timer {
                id,
                to,
                seconds,
                name,
            } => {
                self.bells_ask(id, to, seconds, name, now);
                return;
            }
            Cmd::Remind { job, to, text, due } => {
                self.remind_there(job, to, &text, due, now);
                return;
            }
            Cmd::FarUnseen => {
                self.bells_unseen();
                return;
            }
            Cmd::Reminded { key, later } => {
                let out = self.reminders.answered(&key, later);
                self.bells_do(out);
                return;
            }
        };
        self.intercom_do(acts);
    }

    fn intercom_ask(
        &mut self,
        action: Action,
        to: Peer,
        now: Instant,
    ) -> (Result<String, &'static str>, Vec<Act>) {
        let needs_mic = matches!(action, Action::Record | Action::Call | Action::Reply);
        if needs_mic && self.mic_off() {
            return (Err("mic_off"), vec![]);
        }
        let voice = (action == Action::Message)
            .then(|| crate::intercom::prepare(&self.said))
            .flatten();
        let call = format!("{:x}-{}", now_unix_ms(), self.next_id);
        self.intercom.ask(action, to, voice, call, now)
    }

    /// A button of the widget.
    fn intercom_press(&mut self, p: Press, now: Instant) -> Vec<Act> {
        let room = |rooms: &Option<Vec<Peer>>, name: &str| {
            rooms.iter().flatten().find(|p| p.name == name).cloned()
        };
        let (action, to) = match &p {
            Press::Listen => {
                self.intercom_listen();
                return vec![];
            }
            Press::Call(r) => (Action::Call, room(&self.rooms, r)),
            Press::Message(r) => (Action::Record, room(&self.rooms, r)),
            Press::All => {
                let entities: Vec<String> = self
                    .rooms
                    .iter()
                    .flatten()
                    .flat_map(|p| p.entities.clone())
                    .collect();
                let name = self.reflex_text("intercom_everyone", &[]);
                let to = (!entities.is_empty()).then_some(Peer { entities, name });
                (Action::Record, to)
            }
            Press::Reply => (Action::Record, self.kept.as_ref().map(|k| k.from.clone())),
        };
        let (r, acts) = match to {
            Some(to) => self.intercom_ask(action, to, now),
            None => (Err("nobody"), vec![]),
        };
        log::info!(event = "intercom_press", action = format!("{action:?}").as_str(), ok = r.is_ok(); "intercom: {action:?} touched on the widget → {r:?}");
        match r {
            // The same words as when the microphone is needed anywhere else.
            Err("mic_off") => self.ui(UiCommand::MicSwitch(false)),
            Err(_) if !self.speaker_busy() => self.cue("error"),
            _ => {}
        }
        acts
    }

    /// Home Assistant's audio is looked at before anything is done with it, for as long as its
    /// first notes take: only they tell a message from the answer it was working on, whichever
    /// of the two comes first. True: `m` was taken, and comes back with the rest.
    pub(super) fn open_audio(&mut self, m: &Message) -> bool {
        match m {
            Message::AudioStart { format, .. } if self.d.intercom.is_some() => {
                self.audio_opened(true);
                self.opening = Some(Opening {
                    start: m.clone(),
                    format: *format,
                    chunks: Vec::new(),
                    pcm: Vec::new(),
                });
                true
            }
            Message::AudioChunk { audio, .. } => {
                let Some(o) = &mut self.opening else {
                    return false;
                };
                o.pcm.extend_from_slice(audio);
                o.chunks.push(m.clone());
                self.audio_opened(false);
                true
            }
            _ => {
                self.audio_opened(true);
                false
            }
        }
    }

    /// Goes on with the audio held once it is known what it is, or nothing more of it comes.
    fn audio_opened(&mut self, over: bool) {
        let chime = match &self.opening {
            Some(o) => {
                let f = &o.format;
                crate::intercom::begins_with_chime(&o.pcm, f.rate, f.width, f.channels)
            }
            None => return,
        };
        let Some(chime) = chime.or(over.then_some(false)) else {
            return;
        };
        if let Some(o) = self.opening.take() {
            self.chime = chime;
            self.dispatch(o.start, true);
            for c in o.chunks {
                self.dispatch(c, true);
            }
        }
    }

    /// The messages queued whose voice is still to come.
    fn voiceless(&self) -> usize {
        self.queue.iter().filter(|w| w.voice.is_none()).count()
    }

    /// An announcement starts (not a turn of a call): its voice is kept if it is a message.
    pub(super) fn voice_comes(&mut self, format: audio::StreamFormat) {
        self.voice = None;
        if self.intercom.turn_comes() {
            return;
        }
        let now = Instant::now();
        let mut message = self.intercom.message_comes(now);
        if !message
            && self.chime
            && let Some(i) = self.queue.iter().position(|w| w.voice.is_none())
        {
            // The one queued whose voice could not come until now.
            if let Some(w) = self.queue.remove(i) {
                self.now_plays(w);
            }
            message = true;
        }
        self.voice = Some(Voice {
            format,
            pcm: Vec::new(),
            at: now,
            message,
            chime: self.chime,
            id: self.kept.as_ref().map_or(0, |k| k.id),
            done: false,
            swallowed: false,
        });
    }

    /// An announcement starts and is not played (the voice of the device is in use): a message
    /// is kept, and waits in the queue unless do not disturb is on. One that was to be heard,
    /// its signal come before the microphone opened, waits as well: its sender is told.
    pub(super) fn voice_swallowed(&mut self, format: audio::StreamFormat) {
        self.voice = None;
        let turn = self.intercom.turn_comes();
        if turn && !self.chime {
            return;
        }
        let now = Instant::now();
        if !turn {
            self.intercom.voice_starts(now);
        }
        let due = self
            .kept
            .as_mut()
            .filter(|k| k.voice.is_none() && !k.waits && now_unix() as i64 - k.at < EARLY);
        let id = match due {
            Some(k) => {
                let id = k.id;
                if k.heard {
                    k.heard = false;
                    k.waits = true;
                    let from = k.from.clone();
                    self.enqueue(now);
                    let acts = self.intercom.queued(&from, now);
                    self.intercom_do(acts);
                }
                Some(id)
            }
            None => {
                // An automation's announcement is not the one that waits for its voice.
                let soon = Duration::from_secs(EARLY as u64);
                let mut q = self.queue.iter();
                q.find(|w| w.voice.is_none() && (self.chime || w.since.elapsed() < soon))
                    .map(|w| w.id)
            }
        };
        self.voice = Some(Voice {
            format,
            pcm: Vec::new(),
            at: now,
            message: id.is_some(),
            chime: self.chime,
            id: id.unwrap_or(0),
            done: false,
            swallowed: true,
        });
    }

    // ---- the queue --------------------------------------------------------------------------

    /// The last message waits for the voice of the device.
    fn enqueue(&mut self, now: Instant) {
        if let Some(k) = &self.kept {
            log::info!(event = "intercom_queued", from = k.from.name.as_str(), before = self.queue.len(); "intercom: the voice is in use, the message of {} waits", k.from.name);
            self.queue.push_back(Waiting {
                id: k.id,
                from: k.from.clone(),
                at: k.at,
                since: now,
                length_ms: k.length_ms,
                voice: None,
            });
        }
    }

    /// Nothing speaks, listens, rings or is about to: a message can be played. Music, the radio
    /// and the background sounds do not count, they are ducked under it.
    fn voice_free(&self) -> bool {
        matches!(self.phase, Phase::Home | Phase::Offline)
            && !self.speaker_busy()
            && self.conv.is_none()
            && self.rec.is_none()
            && self.checking.is_none()
            && self.asking_voice.is_none()
            && self.voice_wait.is_none()
            && self.ringing.is_empty()
            && !self.intercom.wants_mic()
            && !self.intercom.in_call()
    }

    /// A message whose signal comes now cannot be heard at once.
    fn message_must_wait(&self, now: Instant) -> bool {
        // Its own voice, faster than the signal, plays already.
        let plays = self.voice.as_ref().is_some_and(|v| {
            v.chime && !v.swallowed && !v.message && now.saturating_duration_since(v.at) < LATE
        });
        // One queued without its voice yet: the voice that comes next may be either's.
        !plays && (!self.voice_free() || !self.queue.is_empty())
    }

    /// The announcement that starts now is a message's that has to wait: Home Assistant sends
    /// it over anything, its own answer to someone here included.
    pub(super) fn message_waits_here(&self) -> bool {
        let plays = |c: &Conversation| c.trigger == Trigger::Announcement;
        if self.conv.as_ref().is_some_and(plays) {
            return false;
        }
        if self.chime {
            // With several voices awaited its length says whose it is: once it is all here.
            return !self.voice_free() || self.run.is_some() || self.voiceless() > 1;
        }
        // Not a message, or not one known by its chime: an answer, once there may be one.
        if self.run.as_ref().is_some_and(|r| r.understood) || self.voice_free() {
            return false;
        }
        let turn = self.intercom.turn_since();
        let first = |since: Instant| turn.is_none_or(|t| since < t && since.elapsed() < LATE);
        let kept = self.kept.as_ref().is_some_and(|k| {
            // Also one that is not to be heard (do not disturb).
            k.voice.is_none() && now_unix() as i64 - k.at < EARLY && turn.is_none()
        });
        kept || self
            .queue
            .iter()
            .any(|w| w.voice.is_none() && first(w.since))
    }

    /// This message is the one on the screen, on the widget and in the air.
    fn now_plays(&mut self, w: Waiting) {
        self.intercom.plays(&w.from, Instant::now());
        self.plays = Some(w.from.clone());
        self.kept = Some(Kept {
            id: w.id,
            from: w.from,
            at: w.at,
            heard: true,
            waits: false,
            length_ms: w.length_ms,
            voice: w.voice,
        });
    }

    /// The queue follows what the device does: the sender of the message that played is told,
    /// the ones nobody can hear any more go, and the next one plays once the voice is free.
    fn queue_sync(&mut self) {
        let now = Instant::now();
        let message = |c: &Conversation| c.trigger == Trigger::Announcement && c.message;
        let on = (self.replay.is_some() && self.local_until.is_some())
            || self.conv.as_ref().is_some_and(message);
        if !on && let Some(from) = self.plays.take() {
            self.voice_here = false;
            let acts = self.intercom.played(&from);
            self.intercom_do(acts);
        }
        let dnd = self.dnd(now_unix());
        let gone = |w: &Waiting| dnd || now.saturating_duration_since(w.since) >= QUEUE_FOR;
        while self.queue.front().is_some_and(gone) {
            let Some(w) = self.queue.pop_front() else {
                break;
            };
            let why = if dnd { "dnd" } else { "late" };
            log::info!(event = "intercom_unqueued", from = w.from.name.as_str(), why = why; "intercom: the message of {} is not played ({why})", w.from.name);
            // The last one that came, also when an older one plays just now.
            let is_last = self.kept.as_ref().is_none_or(|k| k.id <= w.id);
            let acts = self.intercom.not_played(&w.from, why, is_last, now);
            if is_last {
                self.kept = Some(Kept {
                    id: w.id,
                    from: w.from,
                    at: w.at,
                    heard: false,
                    waits: false,
                    length_ms: w.length_ms,
                    voice: w.voice,
                });
            }
            self.intercom_do(acts);
        }
        if self.queue.is_empty() || !self.voice_free() {
            return;
        }
        let ready = self.queue.iter().position(|w| w.voice.is_some());
        if let Some(w) = ready.and_then(|i| self.queue.remove(i)) {
            log::info!(event = "intercom_dequeued", from = w.from.name.as_str(), waited_s = w.since.elapsed().as_secs_f64(), left = self.queue.len(); "intercom: the message of {} plays, after {:.1} s", w.from.name, w.since.elapsed().as_secs_f64());
            self.now_plays(w);
            self.play_kept();
            // Someone's own words: none of them is a command, nor "stop".
            self.voice_here = true;
            self.refresh_stop_listening();
        }
    }

    /// The voice that a message's signal coming now belongs to was not played.
    fn voice_just_swallowed(&self, now: Instant) -> bool {
        self.voice.as_ref().is_some_and(|v| {
            v.chime && v.swallowed && !v.message && now.saturating_duration_since(v.at) < LATE
        })
    }

    /// The announcement that starts, muted by do not disturb, may be the other room's voice.
    pub(super) fn hold_voice(&mut self) {
        self.intercom.not_theirs();
        self.held = Some(Instant::now() + LATE);
    }

    /// The announcement held is all here: nothing but its signal, or this moment, ends the wait.
    pub(super) fn held_deadline(&self) -> Option<Instant> {
        self.conv.as_ref()?.audio_stop_at?;
        self.held
    }

    /// The announcement held is played from its start once the signal says that it is the other
    /// room's; else it stays silent, as any with do not disturb on.
    fn held_sync(&mut self) {
        let Some(until) = self.held else { return };
        let now = Instant::now();
        let held = |c: &&Conversation| c.trigger == Trigger::Announcement && c.policy.swallows();
        let Some(c) = self.conv.as_ref().filter(held) else {
            self.held = None;
            return;
        };
        let ended = c.audio_stop_at.is_some();
        if c.message {
            // A message after all: it stays silent, and the turn's signal is another voice's.
            if ended {
                self.close("stopped");
            }
            self.held = None;
        } else if self.intercom.turn_comes() {
            self.held = None;
            let (Some(v), Some(c)) = (self.voice.take(), &mut self.conv) else {
                return;
            };
            let s = self.d.player.open_stream(v.format);
            self.tape.start(v.format);
            self.tape.push(&v.pcm);
            if let Err(e) = s.push(&v.pcm) {
                log::warn!("announcement: {e}");
            }
            c.policy = AnswerPolicy::Play;
            c.stream = Some(s);
            log::info!(event = "announcement", id = c.id, held_s = v.at.elapsed().as_secs_f64(); "announcement {}: the other room's voice, played", c.id);
            self.announcement_plays();
            if ended {
                self.on_audio_stop();
            }
        } else if ended && (now >= until || !self.intercom.may_be_theirs()) {
            self.close("stopped");
        }
    }

    /// The announcement is all here.
    pub(super) fn voice_done(&mut self) {
        if let Some(v) = &mut self.voice {
            v.done = true;
        }
        self.keep_voice();
    }

    fn keep_voice(&mut self) {
        if let Some(v) = self.voice.take_if(|v| v.message && v.done)
            && !v.pcm.is_empty()
        {
            let id = self.whose(&v);
            let voice = Some((v.format, v.pcm));
            if let Some(w) = self.queue.iter_mut().find(|w| w.id == id) {
                w.voice = voice;
            } else if let Some(k) = self.kept.as_mut().filter(|k| k.id == id) {
                k.voice = voice;
            }
        }
    }

    /// Whose voice it is, of the messages that wait for theirs: the one as long as it (the
    /// senders try again each on its own, so the first that comes may be the second one's).
    fn whose(&self, v: &Voice) -> u64 {
        if !v.swallowed {
            return v.id;
        }
        let ms = v.length_ms();
        let queued = self.queue.iter().filter(|w| w.voice.is_none());
        let kept = self.kept.iter().filter(|k| k.voice.is_none() && !k.waits);
        queued
            .map(|w| (w.id, w.length_ms))
            .chain(kept.map(|k| (k.id, k.length_ms)))
            .filter(|(_, l)| *l > 0 && l.abs_diff(ms) <= SAME_MS)
            .min_by_key(|(id, l)| (l.abs_diff(ms), *id != v.id))
            .map_or(v.id, |(id, _)| id)
    }

    /// A message's signal came: its voice may have started already.
    fn message_told(&mut self, now: Instant) {
        if let Some(v) = &mut self.voice
            && v.chime
            && !v.message
            && now.saturating_duration_since(v.at) < LATE
        {
            v.message = true;
            v.id = self.message_id;
            // Not the next announcement, then.
            let here = self.intercom.voice_starts(now);
            self.voice_here = here && !v.done;
            self.intercom.not_theirs();
            if let Some(c) = &mut self.conv
                && c.trigger == Trigger::Announcement
            {
                c.message = true;
            }
        }
        self.keep_voice();
    }

    /// The last message again (Listen on the widget, Repeat on its window); touched while it
    /// plays, it stops. Also with do not disturb on: someone here asks for it.
    fn intercom_listen(&mut self) {
        if self.replay.is_some() && self.local_until.is_some() {
            self.on_stop(by::TOUCH);
            return;
        }
        let free = matches!(self.phase, Phase::Home | Phase::Offline)
            && !self.speaker_busy()
            && self.conv.is_none()
            && self.rec.is_none();
        let Some(k) = self.kept.as_mut().filter(|k| k.voice.is_some() && free) else {
            if !self.speaker_busy() {
                self.cue("error");
            }
            return;
        };
        k.heard = true;
        self.intercom.heard_again();
        self.play_kept();
    }

    /// The last message's voice, in the device's own time.
    fn play_kept(&mut self) {
        let Some((format, pcm)) = self.kept.as_ref().and_then(|k| k.voice.clone()) else {
            return;
        };
        let second = format.rate as usize * format.width as usize * format.channels.max(1) as usize;
        let long = Duration::from_secs_f64(pcm.len() as f64 / second.max(1) as f64);
        let s = self.d.player.open_stream(format);
        if let Err(e) = s.push(&pcm) {
            log::warn!("intercom: {e}");
        }
        s.finish();
        log::info!(event = "intercom_listen_again", seconds = long.as_secs_f64(); "intercom: the last message plays ({:.1} s)", long.as_secs_f64());
        self.replay = Some(s);
        self.local_until = Some(Instant::now() + long + Duration::from_secs(2));
        self.ui(UiCommand::Heard(String::new()));
        self.ui(UiCommand::Answer(String::new()));
        self.wave.clear();
        self.set_phase(Phase::Speaking);
    }

    /// What the intercom wants done.
    pub(super) fn intercom_do(&mut self, acts: Vec<Act>) {
        for a in acts {
            match a {
                Act::Signal {
                    kind,
                    call,
                    to,
                    why,
                } => {
                    if let Some(l) = &self.d.intercom {
                        l.signal(serde_json::json!({"cmd": "intercom.signal", "kind": kind,
                            "call": call, "to": to, "why": why}));
                    }
                }
                Act::Send {
                    kind,
                    id,
                    call,
                    to,
                    mut pcm,
                } => {
                    if kind == "message" {
                        let mut with = crate::intercom::chime();
                        with.append(&mut pcm);
                        pcm = with;
                    }
                    if let Some(l) = &self.d.intercom {
                        let req =
                            serde_json::json!({"kind": kind, "id": id, "call": call, "to": to});
                        l.send(req, pcm);
                    }
                }
                Act::Say { key, name } => {
                    let text = self.reflex_text(key, &[("name", &name)]);
                    if text != key {
                        self.notice(&text);
                    }
                }
                Act::Cue(name) => {
                    if !self.speaker_busy() {
                        self.cue(name);
                    }
                }
                Act::Listen => self.intercom_listen(),
            }
        }
    }

    /// The screen and the microphone follow the intercom.
    pub(super) fn intercom_sync(&mut self) {
        self.held_sync();
        if self.rec.is_some() && !self.intercom.wants_mic() {
            self.intercom_mic_close();
        }
        if self.rec.is_none() && self.intercom.wants_mic() {
            self.intercom_mic_open();
        }
        self.queue_sync();
        let home = Home {
            rooms: self
                .rooms
                .as_ref()
                .map(|r| r.iter().map(|p| p.name.clone()).collect()),
            last: self.kept.as_ref().map(|k| LastMessage {
                from: k.from.name.clone(),
                at: k.at,
                heard: k.heard,
                voice: k.voice.is_some(),
            }),
        };
        if home != self.intercom_home {
            self.intercom_home = home.clone();
            self.ui(UiCommand::IntercomHome(home));
        }
        // Not while it plays the first time, nor in a conversation: a touch would do nothing.
        let again = self.kept.as_ref().is_some_and(|k| k.voice.is_some()) && self.conv.is_none();
        self.intercom.can_play_again(again);
        self.bells_sync();
        let v: Option<View> = self.intercom.view().or_else(|| self.bells_view());
        if v != self.intercom_shown {
            self.intercom_shown = v.clone();
            self.refresh_stop_listening();
            self.ui(UiCommand::Intercom(v));
        }
    }

    /// The microphone opens for the intercom once the device is free.
    fn intercom_mic_open(&mut self) {
        if self.mic_off() {
            log::info!(event = "intercom_mic_off"; "intercom: the microphone is off");
            self.ui(UiCommand::MicSwitch(false));
            let acts = self.intercom.hang_up(Instant::now()).1;
            self.intercom_do(acts);
            return;
        }
        if !matches!(self.phase, Phase::Home | Phase::Offline)
            || self.checking.is_some()
            || self.asking_voice.is_some()
            || self.bell.is_some()
            || self.radio_wakes()
            || self.ring_speech.is_some()
        {
            return;
        }
        if self.conv.as_ref().is_some_and(|c| c.policy.swallows()) {
            self.close("stopped");
        }
        if self.conv.is_some() {
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        let helper = self
            .d
            .reflexes
            .as_ref()
            .is_some_and(|r| r.usable() && r.link.send(ReflexRequest::Start(id)));
        // At the microphone's rate.
        let cue = self.clip("wake").map_or(0, |c| {
            c.samples.len() * 16_000 / audio::OUTPUT_RATE as usize
        });
        self.cue("wake");
        self.d.mic.set(MicMode::Stream);
        self.rec = Some(Rec {
            helper: helper.then_some(id),
            pcm: Vec::with_capacity(16_000 * 8),
            skip: cue + CUE_TAIL,
            vad: Vad::new(),
            opened: Instant::now(),
            over: None,
        });
        self.intercom.listening(true, Instant::now());
        log::info!(event = "intercom_listen", call = self.intercom.mic_for_call(), reflexes = helper; "intercom: the microphone is open");
        self.ui(UiCommand::Heard(String::new()));
        self.ui(UiCommand::Answer(String::new()));
        self.wave.clear();
        self.set_phase(Phase::Listening);
    }

    /// The microphone back to the wake word, whatever it recorded thrown away.
    fn intercom_mic_close(&mut self) -> Option<Rec> {
        let r = self.rec.take()?;
        if let (Some(id), None, Some(x)) = (r.helper, r.over, &self.d.reflexes) {
            x.link.send(ReflexRequest::End(id));
        }
        self.intercom.listening(false, Instant::now());
        if self.phase == Phase::Listening {
            self.go_idle();
        }
        Some(r)
    }

    /// The recording is over: sent if someone spoke.
    fn intercom_recorded(&mut self) {
        let Some(r) = self.intercom_mic_close() else {
            return;
        };
        let voice = crate::intercom::prepare(&r.pcm);
        let (loud, quiet) = crate::intercom::levels(&r.pcm);
        log::info!(event = "intercom_recorded", loud_db = loud as f64, quiet_db = quiet as f64, seconds = r.pcm.len() as f64 / 16_000.0, speech_ms = r.vad.speech_ms(), sent = voice.is_some(); "intercom: {:.1} s recorded, {} ms of speech, {loud:.0} dB over {quiet:.0}", r.pcm.len() as f64 / 16_000.0, r.vad.speech_ms());
        let acts = self.intercom.recorded(voice, Instant::now());
        self.intercom_do(acts);
    }

    /// Home Assistant went away, or paused the satellite: nothing can be sent.
    pub(super) fn intercom_drop(&mut self) {
        if self.rec.is_some() {
            self.intercom_mic_close();
            let acts = self.intercom.recorded(None, Instant::now());
            self.intercom_do(acts);
        }
    }

    /// A microphone frame: true when it was the intercom's.
    pub(super) fn intercom_mic(&mut self, f: &CaptureFrame) -> bool {
        let Some(r) = &mut self.rec else {
            return false;
        };
        if self.wave.len() == BARS / 2 {
            self.wave.pop_back();
        }
        self.wave.push_front(level_to_bar(f.level.rms_dbfs));
        if r.skip > 0 {
            r.skip = r.skip.saturating_sub(f.samples.len());
            return true;
        }
        if r.over.is_none() {
            r.pcm.extend_from_slice(&f.samples);
            crate::intercom::hear(&mut r.vad, &f.samples);
            if let (Some(_), Some(x)) = (r.helper, &self.d.reflexes)
                && !x.link.send(ReflexRequest::Audio(f.samples.to_vec()))
            {
                r.helper = None;
            }
            let silence = if self.intercom.mic_for_call() {
                TURN_SILENCE_MS
            } else {
                MESSAGE_SILENCE_MS
            };
            let spoke = r.vad.speech_ms() >= SPEECH_MS;
            let over = (spoke && r.vad.silence_ms() >= silence)
                || (!spoke && r.vad.heard_ms() >= NOBODY_MS)
                || r.pcm.len() >= LONGEST_S * 16_000;
            if !over {
                return true;
            }
            r.over = Some(Instant::now());
            if let (Some(id), Some(x), true) = (r.helper, &self.d.reflexes, spoke) {
                x.link.send(ReflexRequest::End(id));
                return true;
            }
        } else if r.helper.is_some() && r.over.is_some_and(|t| t.elapsed() < VERDICT_WAIT) {
            return true;
        }
        self.intercom_recorded();
        true
    }

    /// The reflex helper on the intercom's recording: only "hang up" (and, for a message not
    /// sent yet, "no", "enough") is for this device; every other word is for the other room.
    /// True when the event was the recording's.
    pub(super) fn intercom_reflex(&mut self, e: &ReflexEvent) -> bool {
        let Some(r) = &mut self.rec else {
            return false;
        };
        match e {
            ReflexEvent::Lost => {
                r.helper = None;
                if r.over.is_some() {
                    self.intercom_recorded();
                }
                false
            }
            ReflexEvent::Partial { id, .. } => r.helper == Some(*id),
            ReflexEvent::Result {
                id, text, words, ..
            } if r.helper == Some(*id) => {
                let d = self.d.reflexes.as_ref().and_then(|x| {
                    let g = x.grammar.as_ref()?;
                    Some(g.decide_covered(text, words, x.threshold, &r.vad))
                });
                log::debug!(event = "intercom_reflex", words = words.len(); "intercom: the reflexes heard {} words: {d:?}", words.len());
                let end = match d {
                    Some(reflex::grammar::Decision::Accept(Reflex::IntercomHangUp)) => true,
                    Some(reflex::grammar::Decision::Accept(Reflex::Silence | Reflex::No)) => {
                        !self.intercom.mic_for_call()
                    }
                    _ => false,
                };
                if end {
                    log::info!(event = "intercom_hang_up", heard = text.as_str(); "intercom: {text:?}");
                    self.intercom_mic_close();
                    let acts = self.intercom.hang_up(Instant::now()).1;
                    self.intercom_do(acts);
                } else if r.over.is_some() {
                    self.intercom_recorded();
                } else {
                    // Its one result is out and the words go on: nothing more to wait for.
                    r.helper = None;
                }
                true
            }
            _ => false,
        }
    }

    /// Stop (the button, the stop word) with the intercom on: true when it was for it.
    pub(super) fn intercom_stop(&mut self) -> bool {
        let ours = self
            .conv
            .as_ref()
            .is_none_or(|c| c.trigger == Trigger::Announcement || c.policy.swallows());
        if !ours || self.phase == Phase::Ringing || (self.rec.is_none() && !self.intercom.in_call())
        {
            return false;
        }
        let acts = self.intercom.hang_up(Instant::now()).1;
        self.intercom_mic_close();
        if self.phase == Phase::Speaking {
            self.stop_conversation();
        }
        self.intercom_do(acts);
        true
    }

    pub(super) fn intercom_tick(&mut self, now: Instant) {
        // The frames stopped coming (the microphone's thread died, its mode changed).
        if self
            .rec
            .as_ref()
            .is_some_and(|r| r.opened.elapsed() > Duration::from_secs(LONGEST_S as u64 + 10))
        {
            self.intercom_recorded();
        }
        if self
            .kept
            .as_ref()
            .is_some_and(|k| now_unix() as i64 - k.at >= KEPT_FOR)
        {
            self.kept = None;
        }
        let acts = self.intercom.tick(now);
        self.intercom_do(acts);
    }
}
