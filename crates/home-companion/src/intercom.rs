// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The intercom on the body's side: messages in the user's own voice and calls between two
//! companions of the same house, one speaking at a time.
//!
//! Nothing goes from one device to the other directly: the brain sends a recording through
//! Home Assistant (`assist_satellite.announce`), and the signals (who sends, ringing, accepted,
//! over) are `home_companion_intercom` events on Home Assistant's bus (crates/brain/src/intercom.rs).
//! A room whose satellite is not a companion still hears a message.
//!
//! [`Intercom`] is the whole logic, pure: what happens goes in (a request, a signal, a button,
//! a recording, the time), what to do comes out ([`Act`]); the core carries it out
//! (core/intercom.rs). A call:
//!
//! ```text
//! caller   ring ──────────► ringing (card, sound, "Call from …")     callee
//!               ◄────────── ringing
//!               ◄────────── accept   (touched, or "answer")
//!          speaks: talk + its recording, played there
//!               ◄── speaks: talk + its recording, played here ──
//!          …a silent turn is a `pass`; two in a row, `hangup` from either, or a voice that
//!          cannot be played end it
//! ```
//!
//! The microphone of the called room never opens before someone there accepts.

mod bells;
mod link;
mod reminders;
mod signals;
mod sound;

pub use bells::{Around, Bell, Bells, Do, FAR_MAX};
pub use link::{BrainWay, Link, parse_rooms};
pub use reminders::Reminders;
pub use signals::{
    Action, EVENT, Peer, REGISTRY_EVENTS, Signal, moves_rooms, parse_ask, parse_far_timer,
    parse_reminder, parse_signal, result_request, rooms_changed, timer_result,
};
pub use sound::{begins_with_chime, chime, hear, levels, prepare};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// The other companion shows that it rings within this long, else it is not there.
const REACH: Duration = Duration::from_secs(6);
/// A call rings this long.
const RING: Duration = Duration::from_secs(40);
/// Between two sounds of the ringing.
const RING_EVERY: Duration = Duration::from_secs(4);
/// The other's turn: its longest recording, the way here and its playing.
const THEIRS: Duration = Duration::from_secs(100);
/// A message received can be answered, and its card stays, this long.
const ANSWERABLE: Duration = Duration::from_secs(600);
/// A message waits this long at the most for the voice of the device to be free, and so many
/// of them.
pub const QUEUE_FOR: Duration = Duration::from_secs(300);
pub const QUEUE_MAX: usize = 6;
/// What becomes of a message is awaited this long after it was sent: what is queued there, and
/// what was sent there and played (its `queued` may come a moment after).
const QUEUED_THERE: Duration = Duration::from_secs(480);
const SETTLED: Duration = Duration::from_secs(20);
/// A card that only tells how it went.
const TOLD: Duration = Duration::from_secs(6);
/// The microphone asked for that never opened (the device was busy).
const OPENS: Duration = Duration::from_secs(60);
/// An announcement that ended this long before its `talk` signal came is that turn's.
const LATE_SIGNAL: Duration = Duration::from_secs(4);
/// How long after its signal a voice is still taken for it.
const COMES_WITHIN: Duration = Duration::from_secs(15);

/// The buttons of the intercom's window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    /// Answer, Reply, Send, Over.
    Yes,
    /// Decline, Cancel, Hang up; on a message, Repeat.
    No,
    /// The card's cross.
    Close,
}

/// Why something did not go through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Nobody took the call.
    NoAnswer,
    Declined,
    Busy,
    /// Do not disturb is on there.
    Dnd,
    /// Queued there, and never played: it waited too long, or the device started again.
    Late,
    /// The other device did not answer, or Home Assistant could not play the voice there.
    Unreachable,
    /// The microphone heard nobody.
    Silence,
}

/// The intercom's window on the screen, by what it says; `name` is always the other room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    Sending,
    Sent,
    /// The other room's voice is in use: the message is queued there.
    Queued,
    Failed(Why),
    /// A message came while the voice of this device is in use: it plays in a moment.
    Waits,
    /// A message came (heard, or not: do not disturb, a conversation was on). `again`: its voice
    /// is kept, and Repeat plays it.
    Message {
        heard: bool,
        again: bool,
    },
    MissedCall,
    /// The microphone is about to open, or listens, for a message.
    Record {
        listening: bool,
    },
    Calling {
        rings: bool,
    },
    Incoming,
    /// The call is on: the user speaks (or is about to).
    Mine {
        listening: bool,
    },
    /// The user's words are on their way.
    Passing,
    /// The other room speaks, or is about to.
    Theirs,
    Ended,
    /// Something rings in the other room ([`Bells`]).
    FarBell {
        /// The timer was asked for from this device.
        asked: bool,
        stopping: bool,
    },
}

impl Shown {
    /// A call or a recording is on, or rings: not a card that only tells how it went.
    pub fn live(self) -> bool {
        match self {
            Shown::Record { .. }
            | Shown::Calling { .. }
            | Shown::Incoming
            | Shown::Mine { .. }
            | Shown::Passing
            | Shown::Theirs => true,
            Shown::Sending
            | Shown::Sent
            | Shown::Queued
            | Shown::Waits
            | Shown::Failed(_)
            | Shown::Message { .. }
            | Shown::MissedCall
            | Shown::FarBell { .. }
            | Shown::Ended => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub shown: Shown,
    pub name: String,
    /// The name of the timer that rings there.
    pub what: String,
}

/// What the core does for the intercom.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// A signal through the brain.
    Signal {
        kind: &'static str,
        call: String,
        to: Vec<String>,
        why: &'static str,
    },
    /// The recording through the brain; [`Intercom::sent`] when it was played there.
    Send {
        kind: &'static str,
        /// Which message it is (0: a turn of a call).
        id: u64,
        call: String,
        to: Vec<String>,
        pcm: Vec<i16>,
    },
    /// Said aloud in the pipeline's voice: a key of the locales, with {name}.
    Say {
        key: &'static str,
        name: String,
    },
    Cue(&'static str),
    /// The last message's voice again (or, while it plays, silence).
    Listen,
}

/// What the device is doing when something comes in.
#[derive(Debug, Clone, Copy, Default)]
pub struct Situation {
    /// Do not disturb.
    pub dnd: bool,
    /// A conversation is on, or the intercom's microphone. For a message: anything uses the
    /// voice of the device (it waits in the queue).
    pub talking: bool,
    /// The queue of the messages is full.
    pub full: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Turn {
    Mine,
    Sending,
    Theirs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Idle,
    /// The microphone for a message.
    Record {
        to: Peer,
        since: Instant,
    },
    Calling {
        call: String,
        to: Peer,
        since: Instant,
        rings: bool,
    },
    Incoming {
        call: String,
        from: Peer,
        since: Instant,
        rung: Instant,
    },
    Call {
        call: String,
        with: Peer,
        turn: Turn,
        since: Instant,
        /// Turns in a row in which nobody spoke.
        silent: u8,
        /// Their voice is coming: the announcement that ends next is it.
        talk: bool,
    },
}

/// A window that only tells, until then.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Card {
    view: View,
    until: Instant,
}

/// A message sent, until it is known what became of it everywhere.
#[derive(Debug)]
struct Out {
    id: u64,
    to: Peer,
    at: Instant,
    /// Home Assistant said how it went.
    sent: bool,
    /// Refused somewhere (do not disturb…): said already.
    refused: bool,
    /// The satellites it is queued on, and their rooms.
    waits: Vec<(String, String)>,
}

/// The intercom of this device.
#[derive(Debug)]
pub struct Intercom {
    state: State,
    card: Option<Card>,
    /// The messages on their way, or queued there, oldest first.
    out: Vec<Out>,
    /// The number of the last one sent.
    sent_id: u64,
    /// Who wrote or called last: "reply" goes there.
    last: Option<(Peer, Instant)>,
    /// The microphone records for the intercom (told by the core).
    listening: bool,
    announced: Option<Instant>,
    /// A voice of ours is about to play here since then (its signal came).
    coming: Option<Instant>,
}

impl Default for Intercom {
    fn default() -> Self {
        Intercom {
            state: State::Idle,
            card: None,
            out: Vec::new(),
            sent_id: 0,
            last: None,
            listening: false,
            announced: None,
            coming: None,
        }
    }
}

fn signal(kind: &'static str, call: &str, to: &Peer) -> Act {
    Act::Signal {
        kind,
        call: call.to_string(),
        to: to.entities.clone(),
        why: "",
    }
}

impl Intercom {
    /// Nothing is on (a card that only tells does not count).
    pub fn idle(&self) -> bool {
        self.state == State::Idle
    }

    /// A call is on, ringing here or there.
    pub fn in_call(&self) -> bool {
        matches!(
            self.state,
            State::Calling { .. } | State::Incoming { .. } | State::Call { .. }
        )
    }

    /// The microphone should record for the intercom now (as soon as the device is free).
    pub fn wants_mic(&self) -> bool {
        matches!(
            self.state,
            State::Record { .. }
                | State::Call {
                    turn: Turn::Mine,
                    ..
                }
        )
    }

    /// The recording is a call's turn (its pauses are shorter than a message's).
    pub fn mic_for_call(&self) -> bool {
        matches!(self.state, State::Call { .. })
    }

    /// "Reply" has someone to go to.
    pub fn can_reply(&self, now: Instant) -> bool {
        matches!(self.state, State::Incoming { .. })
            || (self.idle() && self.last_peer(now).is_some())
    }

    /// The announcement that starts now is a person's voice (any word may be in it).
    pub fn voice_starts(&mut self, now: Instant) -> bool {
        self.coming
            .take()
            .is_some_and(|t| now.saturating_duration_since(t) < COMES_WITHIN)
    }

    /// The voice about to play here is a message (not a turn of a call).
    pub fn message_comes(&self, now: Instant) -> bool {
        self.coming
            .is_some_and(|t| now.saturating_duration_since(t) < COMES_WITHIN)
            && !matches!(self.state, State::Call { talk: true, .. })
    }

    /// The voice about to play here is a turn of the call.
    pub fn turn_comes(&self) -> bool {
        self.coming.is_some() && matches!(self.state, State::Call { talk: true, .. })
    }

    /// An announcement with no signal yet may be the other room's turn: it is awaited, and its
    /// signal may still be on its way (Home Assistant sends the two on different ways).
    pub fn may_be_theirs(&self) -> bool {
        matches!(
            self.state,
            State::Call {
                turn: Turn::Theirs,
                talk: false,
                ..
            }
        )
    }

    /// The announcement that came last is held until its signal comes, or is a message: the next
    /// turn's signal is not its own, come late.
    pub fn not_theirs(&mut self) {
        self.announced = None;
    }

    fn message_heard(&mut self, on: bool) {
        if let Some(Card { view, .. }) = &mut self.card
            && let Shown::Message { heard, .. } = &mut view.shown
        {
            *heard = on;
        }
    }

    /// The last message is played again: whoever asked for it hears it now.
    pub fn heard_again(&mut self) {
        self.message_heard(true);
    }

    /// The last message can be played again now, or not (told by the core): its window has
    /// Repeat only then.
    pub fn can_play_again(&mut self, on: bool) {
        if let Some(Card { view, .. }) = &mut self.card
            && let Shown::Message { again, .. } = &mut view.shown
        {
            *again = on;
        }
    }

    /// The turn that is about to play here was announced then.
    pub fn turn_since(&self) -> Option<Instant> {
        self.coming.filter(|_| self.turn_comes())
    }

    /// The message that came last waits for the voice of this device: its sender is told.
    pub fn queued(&mut self, from: &Peer, now: Instant) -> Vec<Act> {
        self.tell(Shown::Waits, &from.name, now, ANSWERABLE);
        vec![signal("queued", "", from)]
    }

    /// A message that waited plays now: the window is its own, and "reply" goes to its sender.
    pub fn plays(&mut self, from: &Peer, now: Instant) {
        self.last = Some((from.clone(), now));
        let shown = Shown::Message {
            heard: true,
            again: false,
        };
        self.tell(shown, &from.name, now, ANSWERABLE);
    }

    /// A message that waited was played: its sender is told.
    pub fn played(&self, from: &Peer) -> Vec<Act> {
        vec![signal("played", "", from)]
    }

    /// A message that waited is not played after all: do not disturb went on ("dnd"), or it
    /// waited too long ("late"). `last`: it is the one the window shows.
    pub fn not_played(
        &mut self,
        from: &Peer,
        why: &'static str,
        last: bool,
        now: Instant,
    ) -> Vec<Act> {
        if last {
            let shown = Shown::Message {
                heard: false,
                again: false,
            };
            self.tell(shown, &from.name, now, ANSWERABLE);
        }
        vec![Act::Signal {
            kind: "missed",
            call: String::new(),
            to: from.entities.clone(),
            why,
        }]
    }

    /// That satellite's call rings here (a new one from it takes its place).
    fn rung_by(&self, entity: &str) -> bool {
        matches!(&self.state, State::Incoming { from, .. } if from.entities[0] == entity)
    }

    fn last_peer(&self, now: Instant) -> Option<Peer> {
        self.last
            .as_ref()
            .filter(|(_, at)| now.saturating_duration_since(*at) < ANSWERABLE)
            .map(|(p, _)| p.clone())
    }

    fn tell(&mut self, shown: Shown, name: &str, now: Instant, for_: Duration) {
        self.card = Some(Card {
            view: View {
                shown,
                name: name.to_string(),
                what: String::new(),
            },
            until: now + for_,
        });
    }

    /// How a message of ours goes: not over one that came meanwhile, which has its answer there.
    fn tell_of_ours(&mut self, shown: Shown, name: &str, now: Instant) {
        let theirs = |c: &Card| {
            matches!(
                c.view.shown,
                Shown::Message { .. } | Shown::Waits | Shown::MissedCall
            )
        };
        if !self.card.as_ref().is_some_and(theirs) {
            self.tell(shown, name, now, TOLD);
        }
    }

    fn fail(&mut self, why: Why, name: &str, now: Instant) -> Vec<Act> {
        self.tell(Shown::Failed(why), name, now, TOLD);
        let key = match why {
            Why::NoAnswer => "intercom_no_answer",
            Why::Declined => "intercom_declined",
            Why::Busy => "intercom_busy",
            Why::Dnd => "intercom_dnd",
            Why::Late => "intercom_unplayed",
            Why::Unreachable => "intercom_unreachable",
            Why::Silence => "intercom_nothing_heard",
        };
        vec![Act::Say {
            key,
            name: name.to_string(),
        }]
    }

    /// The window to show now (None: none).
    pub fn view(&self) -> Option<View> {
        let v = |shown, name: &str| {
            Some(View {
                shown,
                name: name.to_string(),
                what: String::new(),
            })
        };
        let listening = self.listening;
        match &self.state {
            State::Record { to, .. } => v(Shown::Record { listening }, &to.name),
            State::Calling { to, rings, .. } => v(Shown::Calling { rings: *rings }, &to.name),
            State::Incoming { from, .. } => v(Shown::Incoming, &from.name),
            State::Call { with, turn, .. } => v(
                match turn {
                    Turn::Mine => Shown::Mine { listening },
                    Turn::Sending => Shown::Passing,
                    Turn::Theirs => Shown::Theirs,
                },
                &with.name,
            ),
            State::Idle => self.card.as_ref().map(|c| c.view.clone()),
        }
    }

    // ---- requests ------------------------------------------------------------------------

    /// The brain's tool. `voice`: the user's words just said, for [`Action::Message`]. The
    /// answer names the room, or says why not.
    pub fn ask(
        &mut self,
        action: Action,
        to: Peer,
        voice: Option<Vec<i16>>,
        new_call: String,
        now: Instant,
    ) -> (Result<String, &'static str>, Vec<Act>) {
        let name = to.name.clone();
        match action {
            Action::Reply => return self.reply(now),
            Action::HangUp => return self.hang_up(now),
            _ if self.in_call() => return (Err("busy"), vec![]),
            Action::Message => {
                let Some(pcm) = voice.filter(|v| !v.is_empty()) else {
                    return (Err("no_voice"), vec![]);
                };
                self.state = State::Idle;
                return (Ok(name), self.send_message(to, pcm, now));
            }
            Action::Record => {
                self.card = None;
                self.state = State::Record { to, since: now };
            }
            Action::Call => {
                self.card = None;
                let act = signal("ring", &new_call, &to);
                self.state = State::Calling {
                    call: new_call,
                    to,
                    since: now,
                    rings: false,
                };
                return (Ok(name), vec![act]);
            }
        }
        (Ok(name), vec![])
    }

    fn send_message(&mut self, to: Peer, pcm: Vec<i16>, now: Instant) -> Vec<Act> {
        self.tell(Shown::Sending, &to.name, now, Duration::from_secs(120));
        self.sent_id += 1;
        let act = Act::Send {
            kind: "message",
            id: self.sent_id,
            call: String::new(),
            to: to.entities.clone(),
            pcm,
        };
        self.out.push(Out {
            id: self.sent_id,
            to,
            at: now,
            sent: false,
            refused: false,
            waits: Vec::new(),
        });
        vec![act]
    }

    /// "Answer", "reply": takes the call that rings, else opens the microphone for an answer to
    /// whoever wrote or called last.
    pub fn reply(&mut self, now: Instant) -> (Result<String, &'static str>, Vec<Act>) {
        if let State::Incoming { call, from, .. } = &self.state {
            let (call, with) = (call.clone(), from.clone());
            let act = signal("accept", &call, &with);
            let name = with.name.clone();
            self.state = State::Call {
                call,
                with,
                turn: Turn::Theirs,
                since: now,
                silent: 0,
                talk: false,
            };
            return (Ok(name), vec![act]);
        }
        if !self.idle() {
            return (Err("busy"), vec![]);
        }
        match self.last_peer(now) {
            Some(to) => {
                let name = to.name.clone();
                self.card = None;
                self.state = State::Record { to, since: now };
                (Ok(name), vec![])
            }
            None => (Err("nobody"), vec![]),
        }
    }

    /// "Hang up": closes the call, refuses the one that rings, or drops the recording.
    pub fn hang_up(&mut self, now: Instant) -> (Result<String, &'static str>, Vec<Act>) {
        match std::mem::replace(&mut self.state, State::Idle) {
            State::Idle => (Err("no_call"), vec![]),
            State::Record { to, .. } => (Ok(to.name), vec![Act::Cue("cancelled")]),
            State::Calling { call, to, .. } => {
                let act = signal("hangup", &call, &to);
                (Ok(to.name), vec![act, Act::Cue("cancelled")])
            }
            State::Incoming { call, from, .. } => {
                let act = signal("decline", &call, &from);
                (Ok(from.name), vec![act, Act::Cue("cancelled")])
            }
            State::Call { call, with, .. } => {
                let act = signal("hangup", &call, &with);
                self.tell(Shown::Ended, &with.name, now, TOLD);
                (Ok(with.name), vec![act, Act::Cue("cancelled")])
            }
        }
    }

    /// A button of the window. `Yes` while the microphone listens is the core's (it ends the
    /// recording): nothing to do here.
    pub fn button(&mut self, b: Button, now: Instant) -> Vec<Act> {
        if b == Button::No
            && self.idle()
            && let Some(Shown::Message { again, .. }) = self.card.as_ref().map(|c| c.view.shown)
        {
            // Repeat: the window stays. Gone under the finger (something else plays): nothing.
            return again.then_some(Act::Listen).into_iter().collect();
        }
        match (b, &self.state) {
            (Button::Close | Button::No, State::Idle) => {
                self.card = None;
                vec![]
            }
            (Button::Yes, State::Idle | State::Incoming { .. }) => self.reply(now).1,
            (Button::Yes, _) => vec![],
            (Button::No | Button::Close, _) => self.hang_up(now).1,
        }
    }

    // ---- signals ----------------------------------------------------------------------------

    /// A signal for this device (`me`: its own satellite).
    pub fn signal(&mut self, s: &Signal, me: &str, is: Situation, now: Instant) -> Vec<Act> {
        if s.from == me || !s.to.iter().any(|t| t == me) {
            return vec![];
        }
        let from = Peer {
            entities: vec![s.from.clone()],
            name: s.from_name.clone(),
        };
        let back = |kind, why| Act::Signal {
            kind,
            call: s.call.clone(),
            to: vec![s.from.clone()],
            why,
        };
        // Of the call that is on, from its other side.
        let ours = match &self.state {
            State::Calling { call, to, .. } => *call == s.call && to.entities.contains(&s.from),
            State::Incoming { call, from, .. } => *call == s.call && from.entities[0] == s.from,
            State::Call { call, with, .. } => *call == s.call && with.entities.contains(&s.from),
            _ => false,
        };
        match s.kind.as_str() {
            "message" => {
                self.last = Some((from.clone(), now));
                self.coming = (!is.talking).then_some(now);
                if is.dnd {
                    return self.not_played(&from, "dnd", true, now);
                }
                if is.talking && is.full {
                    return self.not_played(&from, "busy", true, now);
                }
                if is.talking {
                    return self.queued(&from, now);
                }
                self.plays(&from, now);
                vec![]
            }
            // What became of a message sent there: the last one first queued, the oldest first
            // played.
            "queued" => {
                let of = |o: &&mut Out| o.to.entities.contains(&s.from);
                if let Some(o) = self.out.iter_mut().rev().find(of) {
                    o.waits.push((s.from.clone(), s.from_name.clone()));
                    let rooms: Vec<&str> = o.waits.iter().map(|w| w.1.as_str()).collect();
                    let rooms = rooms.join(", ");
                    self.tell_of_ours(Shown::Queued, &rooms, now);
                }
                vec![]
            }
            "played" => {
                let Some((i, w)) = self.waits_there(&s.from) else {
                    return vec![];
                };
                let o = &mut self.out[i];
                o.waits.remove(w);
                // The whole of it is heard, or this room of several.
                let whole = o.waits.is_empty() && !o.refused;
                let name = if whole { &o.to.name } else { &s.from_name }.clone();
                self.tell_of_ours(Shown::Sent, &name, now);
                if whole {
                    vec![Act::Cue("done")]
                } else {
                    vec![]
                }
            }
            "missed" => {
                let why = match s.why.as_str() {
                    "dnd" => Why::Dnd,
                    "late" => Why::Late,
                    _ => Why::Busy,
                };
                let i = match self.waits_there(&s.from) {
                    Some((i, w)) => {
                        self.out[i].waits.remove(w);
                        i
                    }
                    None => {
                        let of = |o: &Out| o.to.entities.contains(&s.from);
                        match self.out.iter().rposition(of) {
                            Some(i) => i,
                            None => return vec![],
                        }
                    }
                };
                self.out[i].refused = true;
                self.fail(why, &s.from_name, now)
            }
            "ring" if is.dnd => {
                self.last = Some((from, now));
                self.tell(Shown::MissedCall, &s.from_name, now, ANSWERABLE);
                vec![back("busy", "dnd")]
            }
            // Both rooms called each other: one call, that of the first in the alphabet (both
            // sides reach the same choice).
            "ring" if matches!(&self.state, State::Calling { to, .. } if to.entities.contains(&s.from)) =>
            {
                if me < s.from.as_str() {
                    return vec![];
                }
                self.state = State::Incoming {
                    call: s.call.clone(),
                    from,
                    since: now,
                    rung: now,
                };
                self.reply(now).1
            }
            "ring" if (!self.idle() && !self.rung_by(&s.from)) || is.talking => {
                self.last = Some((from, now));
                if self.idle() {
                    self.tell(Shown::MissedCall, &s.from_name, now, ANSWERABLE);
                }
                vec![back("busy", "busy")]
            }
            "ring" => {
                self.last = Some((from.clone(), now));
                self.card = None;
                self.state = State::Incoming {
                    call: s.call.clone(),
                    from,
                    since: now,
                    rung: now,
                };
                vec![
                    back("ringing", ""),
                    Act::Cue("reminder"),
                    Act::Say {
                        key: "intercom_call_from",
                        name: s.from_name.clone(),
                    },
                ]
            }
            // Of a call that is over here (this device started again meanwhile): the other side
            // must not wait for it.
            "accept" | "talk" | "pass" if !ours => vec![back("hangup", "")],
            _ if !ours => vec![],
            "ringing" => {
                if let State::Calling { rings, .. } = &mut self.state {
                    *rings = true;
                }
                vec![]
            }
            "accept" => match &self.state {
                State::Calling { call, to, .. } => {
                    self.state = State::Call {
                        call: call.clone(),
                        // The room as it is called here, the satellite that answered.
                        with: Peer {
                            entities: vec![s.from.clone()],
                            name: to.name.clone(),
                        },
                        turn: Turn::Mine,
                        since: now,
                        silent: 0,
                        talk: false,
                    };
                    vec![]
                }
                _ => vec![],
            },
            "decline" | "busy" => match &self.state {
                State::Calling { to, .. } => {
                    let name = to.name.clone();
                    self.state = State::Idle;
                    let why = match (s.kind.as_str(), s.why.as_str()) {
                        ("decline", _) => Why::Declined,
                        (_, "dnd") => Why::Dnd,
                        _ => Why::Busy,
                    };
                    self.fail(why, &name, now)
                }
                _ => vec![],
            },
            "talk" => {
                let late = self
                    .announced
                    .is_some_and(|t| now.saturating_duration_since(t) < LATE_SIGNAL);
                if let State::Call {
                    turn, talk, silent, ..
                } = &mut self.state
                    && *turn == Turn::Theirs
                {
                    *talk = true;
                    *silent = 0;
                    self.coming = (!late).then_some(now);
                    if late {
                        // The voice was faster than its signal, and is over.
                        return self.announcement_over(now);
                    }
                }
                vec![]
            }
            "pass" => self.their_turn_over(true, now),
            "hangup" => match std::mem::replace(&mut self.state, State::Idle) {
                State::Incoming { from, .. } => {
                    self.tell(Shown::MissedCall, &from.name, now, ANSWERABLE);
                    vec![]
                }
                State::Call { with, .. } => {
                    self.tell(Shown::Ended, &with.name, now, TOLD);
                    vec![
                        Act::Cue("cancelled"),
                        Act::Say {
                            key: "intercom_ended",
                            name: with.name,
                        },
                    ]
                }
                _ => vec![],
            },
            _ => vec![],
        }
    }

    /// The oldest message still queued on that satellite: which one, and where among its rooms.
    fn waits_there(&self, entity: &str) -> Option<(usize, usize)> {
        self.out.iter().enumerate().find_map(|(i, o)| {
            let w = o.waits.iter().position(|w| w.0 == entity)?;
            Some((i, w))
        })
    }

    fn their_turn_over(&mut self, passed: bool, now: Instant) -> Vec<Act> {
        if let State::Call {
            turn,
            since,
            silent,
            talk,
            ..
        } = &mut self.state
            && *turn == Turn::Theirs
        {
            *turn = Turn::Mine;
            *since = now;
            *talk = false;
            if passed {
                *silent += 1;
            }
        }
        vec![]
    }

    /// An announcement ended (played, or swallowed): their turn, if it was their voice.
    pub fn announcement_over(&mut self, now: Instant) -> Vec<Act> {
        self.announced = Some(now);
        if matches!(self.state, State::Call { talk: true, .. }) {
            self.announced = None;
            return self.their_turn_over(false, now);
        }
        vec![]
    }

    // ---- the microphone ---------------------------------------------------------------------

    /// The microphone opened (true) or closed for the intercom.
    pub fn listening(&mut self, on: bool, now: Instant) {
        self.listening = on;
        if let State::Record { since, .. } | State::Call { since, .. } = &mut self.state
            && on
        {
            *since = now;
        }
    }

    /// The recording is over: the voice, or None when nobody spoke.
    pub fn recorded(&mut self, pcm: Option<Vec<i16>>, now: Instant) -> Vec<Act> {
        self.listening = false;
        match (&mut self.state, pcm) {
            (State::Record { to, .. }, Some(pcm)) => {
                let to = to.clone();
                self.state = State::Idle;
                self.send_message(to, pcm, now)
            }
            (State::Record { to, .. }, None) => {
                let name = to.name.clone();
                self.state = State::Idle;
                self.fail(Why::Silence, &name, now)
            }
            (
                State::Call {
                    call,
                    with,
                    turn,
                    since,
                    silent,
                    ..
                },
                pcm,
            ) if *turn == Turn::Mine => {
                *since = now;
                match pcm {
                    Some(pcm) => {
                        *silent = 0;
                        *turn = Turn::Sending;
                        vec![Act::Send {
                            kind: "talk",
                            id: 0,
                            call: call.clone(),
                            to: with.entities.clone(),
                            pcm,
                        }]
                    }
                    None if *silent >= 1 => {
                        log::info!(event = "intercom_silent"; "nobody speaks on either side: the call ends");
                        self.hang_up(now).1
                    }
                    None => {
                        *silent += 1;
                        *turn = Turn::Theirs;
                        vec![signal("pass", call, with)]
                    }
                }
            }
            _ => vec![],
        }
    }

    /// The recording sent was played there, or not (`call`: the turn's, "" for the message
    /// `id`; two messages may end in any order).
    pub fn sent(&mut self, call: &str, id: u64, ok: bool, now: Instant) -> Vec<Act> {
        if call.is_empty() {
            let Some(o) = self.out.iter_mut().find(|o| o.id == id && !o.sent) else {
                return vec![];
            };
            o.sent = true;
            // What came back later than this is awaited from now on.
            o.at = o.at.max(now);
            let name = o.to.name.clone();
            if o.refused {
                return vec![];
            }
            if !ok {
                o.refused = true;
                return self.fail(Why::Unreachable, &name, now);
            }
            if !o.waits.is_empty() {
                // There, and still to be heard: `played` says when.
                return vec![];
            }
            if self.idle() {
                self.tell_of_ours(Shown::Sent, &name, now);
            }
            return vec![Act::Cue("done")];
        }
        match &mut self.state {
            State::Call {
                call: c,
                turn,
                since,
                ..
            } if c == call && *turn == Turn::Sending => {
                if ok {
                    *turn = Turn::Theirs;
                    *since = now;
                    return vec![];
                }
            }
            _ => return vec![],
        }
        let State::Call { call, with, .. } = std::mem::replace(&mut self.state, State::Idle) else {
            return vec![];
        };
        let mut acts = vec![signal("hangup", &call, &with)];
        acts.extend(self.fail(Why::Unreachable, &with.name, now));
        acts
    }

    /// Once a second.
    pub fn tick(&mut self, now: Instant) -> Vec<Act> {
        if self.card.as_ref().is_some_and(|c| now >= c.until) {
            self.card = None;
        }
        let after = |t: &Instant, d: Duration| now.saturating_duration_since(*t) >= d;
        self.out
            .retain(|o| !(o.sent && o.waits.is_empty() && after(&o.at, SETTLED)));
        if let Some(i) = self.out.iter().position(|o| after(&o.at, QUEUED_THERE)) {
            // Queued, and nothing since: that device started again, and lost it.
            let o = self.out.remove(i);
            if let Some((_, room)) = o.waits.first()
                && self.idle()
            {
                return self.fail(Why::Late, &room.clone(), now);
            }
        }
        match &mut self.state {
            State::Idle => vec![],
            State::Record { to, since } => {
                if !self.listening && after(since, OPENS) {
                    let name = to.name.clone();
                    self.state = State::Idle;
                    return self.fail(Why::Silence, &name, now);
                }
                vec![]
            }
            State::Calling {
                call,
                to,
                since,
                rings,
            } => {
                let why = if !*rings && after(since, REACH) {
                    Why::Unreachable
                } else if after(since, RING) {
                    Why::NoAnswer
                } else {
                    return vec![];
                };
                let (act, name) = (signal("hangup", call, to), to.name.clone());
                self.state = State::Idle;
                let mut acts = vec![act];
                acts.extend(self.fail(why, &name, now));
                acts
            }
            State::Incoming {
                from, since, rung, ..
            } => {
                if after(since, RING + REACH) {
                    // The caller's `hangup` never came.
                    let name = from.name.clone();
                    self.state = State::Idle;
                    self.tell(Shown::MissedCall, &name, now, ANSWERABLE);
                } else if after(rung, RING_EVERY) {
                    *rung = now;
                    return vec![Act::Cue("reminder")];
                }
                vec![]
            }
            State::Call {
                call,
                with,
                turn,
                since,
                ..
            } => {
                let limit = match turn {
                    Turn::Mine if self.listening => return vec![],
                    Turn::Mine => OPENS,
                    _ => THEIRS,
                };
                if !after(since, limit) {
                    return vec![];
                }
                let (act, name) = (signal("hangup", call, with), with.name.clone());
                self.state = State::Idle;
                let mut acts = vec![act];
                acts.extend(self.fail(Why::Unreachable, &name, now));
                acts
            }
        }
    }
}

// ---- the recording ----------------------------------------------------------------------------

// ---- the way out ----------------------------------------------------------------------------

/// What the core hears about the intercom.
#[derive(Debug, Clone, PartialEq)]
pub enum Cmd {
    /// The brain's tool; the answer goes back with this id.
    Ask { id: i64, action: Action, to: Peer },
    /// A signal on Home Assistant's bus (the hub).
    Signal(Signal),
    /// The window's buttons (the screen).
    Button(Button),
    /// The recording was played there, or not ([`Act::Send`]'s `call` and `id`).
    Sent { call: String, id: u64, ok: bool },
    /// The other rooms with a voice satellite (the brain, now and then).
    Rooms(Vec<Peer>),
    /// They may have changed (more changes may follow), or someone is looking at them (`now`):
    /// ask again.
    AskRooms { now: bool },
    /// The widget's buttons.
    Press(Press),
    /// The brain's `timer` event for another room; `timer.result` goes back with this id.
    Timer {
        id: i64,
        to: Vec<String>,
        seconds: u64,
        name: Option<String>,
    },
    /// A due reminder of this device's brain, for another room.
    Remind {
        job: i64,
        to: Vec<String>,
        text: String,
        due: i64,
    },
    /// The card of another room's bell was not shown: it is night, or the screen is off on purpose.
    FarUnseen,
    /// A reminder of another room shown here ([`Do::Show`]) was answered: OK, or `later`.
    Reminded { key: String, later: bool },
}

/// A button of the widget (ui/intercom_view.rs); a room by its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Press {
    Call(String),
    /// Opens the microphone for a message to that room.
    Message(String),
    /// The same for every other room.
    All,
    /// Plays the last message again; while it plays, stops it.
    Listen,
    /// Opens the microphone for an answer to the last message, however old.
    Reply,
}

/// The last message received, as the widget shows it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LastMessage {
    /// The room it came from.
    pub from: String,
    /// When (unix seconds).
    pub at: i64,
    /// It was played here (when it came, or later with [`Press::Listen`]).
    pub heard: bool,
    /// Its voice is kept: it can be played again.
    pub voice: bool,
}

/// What the widget shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Home {
    /// The other rooms; None before the brain said them.
    pub rooms: Option<Vec<String>>,
    pub last: Option<LastMessage>,
}

#[cfg(test)]
mod tests;
