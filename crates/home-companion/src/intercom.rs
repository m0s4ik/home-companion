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

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// The event of the signals (the brain fires it, the hub subscribes to it).
pub const EVENT: &str = "home_companion_intercom";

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
/// The rooms are asked again when something says that they changed ([`Link::ask_rooms`]), this
/// often all the same (one switched off tells nobody), and while the brain does not know them
/// yet.
const ROOMS_EVERY: Duration = Duration::from_secs(600);
const ROOMS_RETRY: Duration = Duration::from_secs(20);
/// Once more this long after a change: a Home Assistant that has just started (the power came
/// back) has the other satellites a while after itself.
const ROOMS_AGAIN: Duration = Duration::from_secs(60);
/// Changes come in a row (an integration added: its device, its entities, its area): the rooms
/// are asked this long after one.
const ROOMS_SETTLE: Duration = Duration::from_secs(2);
/// An announcement that ended this long before its `talk` signal came is that turn's.
const LATE_SIGNAL: Duration = Duration::from_secs(4);
/// How long after its signal a voice is still taken for it.
const COMES_WITHIN: Duration = Duration::from_secs(15);

/// The other side: its satellites, and what its room is called.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Peer {
    pub entities: Vec<String>,
    pub name: String,
}

/// A signal received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signal {
    pub kind: String,
    pub call: String,
    pub from: String,
    pub from_name: String,
    pub to: Vec<String>,
    pub why: String,
    /// How long a message's voice is, its chime included (0: not said, by an older companion).
    pub length_ms: u64,
}

/// An event of the hub's subscription as a signal (None: another event, or malformed).
pub fn parse_signal(msg: &Value) -> Option<Signal> {
    let ev = msg.get("event")?;
    if ev.get("event_type")?.as_str()? != EVENT {
        return None;
    }
    let d = ev.get("data")?;
    let s = |k: &str, max: usize| {
        crate::feeds::clean_text(d.get(k).and_then(Value::as_str).unwrap_or(""), max)
    };
    let sat = |e: &str| e.starts_with("assist_satellite.") && e.len() <= 255;
    let from = s("from", 255);
    let to: Vec<String> = d
        .get("to")?
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .filter(|e| sat(e))
        .take(32)
        .map(String::from)
        .collect();
    if !sat(&from) || to.is_empty() {
        return None;
    }
    let name = s("from_name", 60);
    Some(Signal {
        kind: s("kind", 20),
        call: s("call", 40),
        from_name: if name.is_empty() { from.clone() } else { name },
        from,
        to,
        why: s("why", 20),
        length_ms: d.get("length_ms").and_then(Value::as_u64).unwrap_or(0),
    })
}

/// What the brain's `intercom` tool asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// The words just said are the message.
    Message,
    /// The message is still to be said.
    Record,
    Call,
    Reply,
    HangUp,
}

/// The brain's `intercom` event: its id, what it asks and of whom.
pub fn parse_ask(v: &Value) -> Option<(i64, Action, Peer)> {
    if v.get("event").and_then(Value::as_str) != Some("intercom") {
        return None;
    }
    let action = match v.get("action").and_then(Value::as_str)? {
        "message" => Action::Message,
        "record" => Action::Record,
        "call" => Action::Call,
        "reply" => Action::Reply,
        "hang_up" => Action::HangUp,
        _ => return None,
    };
    let entities: Vec<String> = v
        .get("to")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(String::from)
        .collect();
    if entities.is_empty() && !matches!(action, Action::Reply | Action::HangUp) {
        return None;
    }
    let name = crate::feeds::clean_text(v.get("room").and_then(Value::as_str).unwrap_or(""), 80);
    Some((v.get("id")?.as_i64()?, action, Peer { entities, name }))
}

/// The brain says that the other rooms may have changed: to be asked again.
pub fn rooms_changed(v: &Value) -> bool {
    v["event"] == "intercom" && v["action"] == "rooms"
}

/// The events on Home Assistant's bus after which a room may have a satellite more or less, or
/// another name (any user may follow them).
pub const REGISTRY_EVENTS: [&str; 3] = [
    "entity_registry_updated",
    "device_registry_updated",
    "area_registry_updated",
];

/// One of [`REGISTRY_EVENTS`] that may change the rooms: a satellite added, removed or changed,
/// a device moved to another area, an area renamed or removed.
pub fn moves_rooms(msg: &Value) -> bool {
    let ev = &msg["event"];
    let d = &ev["data"];
    let changed = |k: &str| d["changes"].get(k).is_some();
    match ev["event_type"].as_str() {
        Some("entity_registry_updated") => d["entity_id"]
            .as_str()
            .is_some_and(|e| e.starts_with("assist_satellite.")),
        Some("device_registry_updated") => changed("area_id") || changed("name_by_user"),
        Some("area_registry_updated") => d["action"] == "update" || d["action"] == "remove",
        _ => false,
    }
}

/// The answer to the brain's `intercom` event.
pub fn result_request(id: i64, r: Result<String, &'static str>) -> Value {
    let result = match r {
        Ok(to) => json!({ "to": to }),
        Err(e) => json!({ "error": e }),
    };
    json!({"cmd": "intercom.result", "id": id, "result": result})
}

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
            | Shown::Ended => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub shown: Shown,
    pub name: String,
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

/// Silence kept around the speech (samples).
const KEEP: usize = 16_000 / 4;
/// The loud parts of a voice are brought to this level (dBFS), at most 18 dB up.
const LOUD_DB: f32 = -17.0;
const MAX_GAIN: f32 = 8.0;

/// Under this a frame is the room, not a voice (dBFS): in a quiet room the detector takes any
/// rustle for speech, and a turn would never end. Real sentences across a room are over -55.
const VOICE_DB: f32 = -56.0;

/// Feeds the speech detector with a recording, the frames too quiet to be a voice as silence.
pub fn hear(vad: &mut reflex::vad::Vad, samples: &[i16]) {
    for f in samples.chunks(reflex::vad::FRAME) {
        if levels(f).0 < VOICE_DB {
            vad.push(&[0; reflex::vad::FRAME][..f.len()]);
        } else {
            vad.push(f);
        }
    }
}

/// How loud a recording is, in dBFS: its loud parts and its quiet ones (90th and 10th
/// percentile of the 20 ms frames).
pub fn levels(pcm: &[i16]) -> (f32, f32) {
    let mut frames: Vec<f32> = pcm
        .chunks(reflex::vad::FRAME)
        .map(|f| {
            let e = f.iter().map(|s| (*s as f32).powi(2)).sum::<f32>() / f.len() as f32;
            20.0 * (e.sqrt() / 32768.0).max(1e-5).log10()
        })
        .collect();
    if frames.is_empty() {
        return (-100.0, -100.0);
    }
    frames.sort_by(f32::total_cmp);
    (frames[frames.len() * 9 / 10], frames[frames.len() / 10])
}

/// A recording ready to be played in another room: the silence around the speech cut, the voice
/// brought to a good level (a microphone across a room records it low). None: nobody spoke.
pub fn prepare(pcm: &[i16]) -> Option<Vec<i16>> {
    let mut v = reflex::vad::Vad::new();
    hear(&mut v, pcm);
    let (a, b) = v.span()?;
    if v.speech_ms() < reflex::vad::Vad::MIN_SPEECH_MS {
        return None;
    }
    let from = ((a * 16_000.0) as usize).saturating_sub(KEEP);
    let to = (((b * 16_000.0) as usize) + KEEP).min(pcm.len());
    let cut = &pcm[from.min(to)..to];
    let loud = 10f32.powf(levels(cut).0 / 20.0);
    let gain = (10f32.powf(LOUD_DB / 20.0) / loud).clamp(1.0, MAX_GAIN);
    Some(
        cut.iter()
            .map(|s| {
                // A soft knee instead of clipping the few peaks.
                let x = *s as f32 / 32768.0 * gain;
                let y = if x.abs() > 0.7 {
                    x.signum() * (0.7 + 0.28 * ((x.abs() - 0.7) / 0.28).tanh())
                } else {
                    x
                };
                (y * 32767.0) as i16
            })
            .collect(),
    )
}

/// Two soft notes before a message, so the room looks up before the words.
pub fn chime() -> Vec<i16> {
    let mut out = Vec::new();
    for (hz, ms) in [(659.3f32, 160usize), (880.0, 260)] {
        let n = ms * 16;
        for i in 0..n {
            let t = i as f32 / 16_000.0;
            let env = (i as f32 / 160.0).min(1.0) * ((n - i) as f32 / n as f32);
            out.push(((t * hz * std::f32::consts::TAU).sin() * env * 0.22 * 32767.0) as i16);
        }
    }
    out.extend(std::iter::repeat_n(0, 16_000 / 4));
    out
}

/// Whether a voice begins with [`chime`]'s two notes: every message does, and nothing else Home
/// Assistant plays here (its answers, its announcements, a turn of a call). None: not enough of
/// it yet; what is no message is mostly known after 60 ms.
pub fn begins_with_chime(pcm: &[u8], rate: u32, width: u16, channels: u16) -> Option<bool> {
    if width != 2 || rate == 0 {
        return Some(false);
    }
    let frame = 2 * channels.max(1) as usize;
    for (hz, from, to) in [(659.3f32, 0.01f32, 0.06f32), (880.0, 0.18, 0.26)] {
        let at = |s: f32| (s * rate as f32) as usize * frame;
        let part = pcm.get(at(from)..at(to))?;
        let (mut sin, mut cos, mut all) = (0f32, 0f32, 0f32);
        for (i, s) in part.chunks_exact(frame).enumerate() {
            let x = i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0;
            let a = i as f32 * hz / rate as f32 * std::f32::consts::TAU;
            sin += x * a.sin();
            cos += x * a.cos();
            all += x * x;
        }
        let n = (part.len() / frame).max(1) as f32;
        // Under -40 dBFS it is silence; a note alone has all of its energy at its pitch.
        if all / n < 1e-4 || 2.0 * (sin * sin + cos * cos) / n < 0.9 * all {
            return Some(false);
        }
    }
    Some(true)
}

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

/// The brain's `intercom.rooms` answer.
pub fn parse_rooms(v: &Value) -> Option<Vec<Peer>> {
    Some(
        v.get("rooms")?
            .as_array()?
            .iter()
            .filter_map(|r| {
                let name = crate::feeds::clean_text(r.get("name")?.as_str()?, 60);
                let entities: Vec<String> = r
                    .get("entities")?
                    .as_array()?
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|e| e.starts_with("assist_satellite.") && e.len() <= 255)
                    .map(String::from)
                    .collect();
                (!name.is_empty() && !entities.is_empty()).then_some(Peer { entities, name })
            })
            .take(32)
            .collect(),
    )
}

/// How the core reaches the other rooms (the brain; a recorder in tests).
pub trait Link: Send {
    /// This device's own satellite in Home Assistant ("" = not known yet).
    fn me(&self) -> String;
    /// A signal, in order with the others.
    fn signal(&self, req: Value);
    /// A recording; [`Cmd::Sent`] once it was played there, with the request's `call` and `id`.
    fn send(&self, req: Value, pcm: Vec<i16>);
    /// The other rooms again, `now` or once the changes are over: [`Cmd::Rooms`] when they are
    /// known.
    fn ask_rooms(&self, now: bool);
}

/// Through home-companion-brain's control socket.
pub struct BrainWay {
    socket: PathBuf,
    /// The setup's state, where the satellite's entity is.
    setup: PathBuf,
    signals: std::sync::mpsc::Sender<Value>,
    rooms: std::sync::mpsc::Sender<bool>,
    on: Arc<dyn Fn(Cmd) + Send + Sync>,
}

impl BrainWay {
    /// Also listens to the brain's `intercom` events. `on`: to the core.
    pub fn start(
        socket: PathBuf,
        setup: PathBuf,
        on: impl Fn(Cmd) + Send + Sync + 'static,
    ) -> BrainWay {
        let on: Arc<dyn Fn(Cmd) + Send + Sync> = Arc::new(on);
        let asks = on.clone();
        let (ask_rooms, rooms_asked) = std::sync::mpsc::channel::<bool>();
        let changed = ask_rooms.clone();
        crate::brain_link::subscribe_only(socket.clone(), &["intercom"], move |v| {
            if let Some((id, action, to)) = parse_ask(&v) {
                asks(Cmd::Ask { id, action, to });
            } else if rooms_changed(&v) {
                let _ = changed.send(true);
            }
        });
        let (path, rooms) = (socket.clone(), on.clone());
        let _ = std::thread::Builder::new()
            .name("intercom-rooms".into())
            .spawn(move || {
                let mut told = String::new();
                let mut again = true;
                loop {
                    let r = ask_brain(
                        &path,
                        &json!({"cmd": "intercom.rooms"}),
                        &[],
                        Duration::from_secs(15),
                    );
                    let why = match r.map(|v| parse_rooms(&v)) {
                        Ok(Some(l)) => {
                            rooms(Cmd::Rooms(l));
                            String::new()
                        }
                        Ok(None) => "no rooms in the answer".into(),
                        Err(e) => e,
                    };
                    if why != told && !why.is_empty() {
                        log::info!(event = "intercom_rooms"; "intercom: the other rooms are not known: {why}");
                    }
                    let wait = rooms_wait(why.is_empty(), &mut again);
                    told = why;
                    match wait_to_ask(&rooms_asked, wait, ROOMS_SETTLE) {
                        Some(asked) => again |= asked,
                        None => return,
                    }
                }
            });
        let (tx, rx) = std::sync::mpsc::channel::<Value>();
        let path = socket.clone();
        let _ = std::thread::Builder::new()
            .name("intercom-signals".into())
            .spawn(move || {
                for req in rx {
                    let kind = req["kind"].as_str().unwrap_or("");
                    match send_to_brain(&path, &req, &[], Duration::from_secs(12)) {
                        Ok(()) => {
                            log::info!(event = "intercom_signal", sent = kind; "intercom: {kind} sent")
                        }
                        Err(e) => {
                            log::warn!(event = "intercom_signal", sent = kind; "intercom: {kind} not sent: {e}")
                        }
                    }
                }
            });
        BrainWay {
            socket,
            setup,
            signals: tx,
            rooms: ask_rooms,
            on,
        }
    }
}

impl Link for BrainWay {
    fn me(&self) -> String {
        crate::ha::setup::State::load(&self.setup).satellite
    }

    fn signal(&self, req: Value) {
        let _ = self.signals.send(req);
    }

    fn ask_rooms(&self, now: bool) {
        let _ = self.rooms.send(now);
    }

    fn send(&self, mut req: Value, pcm: Vec<i16>) {
        let (path, on) = (self.socket.clone(), self.on.clone());
        let call = req["call"].as_str().unwrap_or("").to_string();
        // Ours: the brain has no use for it.
        let id = req.as_object_mut().and_then(|r| r.remove("id"));
        let id = id.and_then(|v| v.as_u64()).unwrap_or(0);
        let r = std::thread::Builder::new()
            .name("intercom-send".into())
            .spawn(move || {
                let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
                req["cmd"] = json!("intercom.send");
                req["bytes"] = json!(bytes.len());
                let seconds = pcm.len() as f64 / 16_000.0;
                let t = Instant::now();
                // The brain tries again while Home Assistant plays something else there.
                let tries = if call.is_empty() { 200.0 } else { 30.0 };
                let within = Duration::from_secs_f64(seconds + 30.0 + tries);
                let r = send_to_brain(&path, &req, &bytes, within);
                match &r {
                    Ok(()) => log::info!(event = "intercom_sent", ok = true, seconds = seconds, took_s = t.elapsed().as_secs_f64(); "intercom: {seconds:.1} s of voice played there, after {:.1} s", t.elapsed().as_secs_f64()),
                    Err(e) => log::warn!(event = "intercom_sent", ok = false; "intercom: the voice was not played: {e}"),
                }
                on(Cmd::Sent {
                    call,
                    id,
                    ok: r.is_ok(),
                });
            });
        if let Err(e) = r {
            log::warn!("intercom thread: {e}");
        }
    }
}

/// How long until the rooms are asked by themselves; `again`: they changed, so once more soon
/// after they are known.
fn rooms_wait(known: bool, again: &mut bool) -> Duration {
    if !known {
        ROOMS_RETRY
    } else if std::mem::take(again) {
        ROOMS_AGAIN
    } else {
        ROOMS_EVERY
    }
}

/// Until the rooms are to be asked again: `wait` from now (false), or at a request (true): at
/// once for one that says now, else `settle` after the first (the ones that come meanwhile are
/// the same one). None: nobody can ask any more.
fn wait_to_ask(
    asked: &std::sync::mpsc::Receiver<bool>,
    wait: Duration,
    settle: Duration,
) -> Option<bool> {
    use std::sync::mpsc::RecvTimeoutError::{Disconnected, Timeout};
    match asked.recv_timeout(wait) {
        Ok(mut now) => {
            let until = Instant::now() + settle;
            while !now {
                match asked.recv_timeout(until.saturating_duration_since(Instant::now())) {
                    Ok(n) => now = n,
                    Err(_) => break,
                }
            }
            while asked.try_recv().is_ok() {}
            Some(true)
        }
        Err(Timeout) => Some(false),
        Err(Disconnected) => None,
    }
}

/// One request on a connection of its own, the samples after it.
fn send_to_brain(
    path: &std::path::Path,
    req: &Value,
    bytes: &[u8],
    within: Duration,
) -> Result<(), String> {
    ask_brain(path, req, bytes, within).map(|_| ())
}

/// The same, with the answer.
fn ask_brain(
    path: &std::path::Path,
    req: &Value,
    bytes: &[u8],
    within: Duration,
) -> Result<Value, String> {
    use std::io::{BufRead, Write};
    let io = |e: std::io::Error| e.to_string();
    let mut s = std::os::unix::net::UnixStream::connect(path).map_err(io)?;
    s.set_read_timeout(Some(within)).map_err(io)?;
    s.set_write_timeout(Some(Duration::from_secs(10)))
        .map_err(io)?;
    writeln!(s, "{req}").map_err(io)?;
    s.write_all(bytes).map_err(io)?;
    let mut line = String::new();
    std::io::BufReader::new(s)
        .read_line(&mut line)
        .map_err(io)?;
    let a: Value = serde_json::from_str(line.trim()).map_err(|_| "no answer".to_string())?;
    if a["ok"] == true {
        Ok(a)
    } else {
        Err(a["error"].as_str().unwrap_or("refused").to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "assist_satellite.here";
    const THERE: &str = "assist_satellite.there";
    const FREE: Situation = Situation {
        dnd: false,
        talking: false,
        full: false,
    };

    fn there() -> Peer {
        Peer {
            entities: vec![THERE.into()],
            name: "Kitchen".into(),
        }
    }

    fn sig(kind: &str, call: &str) -> Signal {
        Signal {
            kind: kind.into(),
            call: call.into(),
            from: THERE.into(),
            from_name: "Kitchen".into(),
            to: vec![ME.into()],
            why: String::new(),
            length_ms: 0,
        }
    }

    fn kinds(acts: &[Act]) -> Vec<String> {
        acts.iter()
            .map(|a| match a {
                Act::Signal { kind, why: "", .. } => kind.to_string(),
                Act::Signal { kind, why, .. } => format!("{kind}:{why}"),
                Act::Send { kind, .. } => format!("send {kind}"),
                Act::Say { key, .. } => format!("say {key}"),
                Act::Cue(c) => format!("cue {c}"),
                Act::Listen => "listen".into(),
            })
            .collect()
    }

    fn shown(i: &Intercom) -> Option<Shown> {
        i.view().map(|v| v.shown)
    }

    fn s(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    fn calling(t: Instant) -> Intercom {
        let mut i = Intercom::default();
        let (r, a) = i.ask(Action::Call, there(), None, "c1".into(), t);
        assert_eq!((r, kinds(&a)), (Ok("Kitchen".into()), vec!["ring".into()]));
        i
    }

    #[test]
    fn a_call_from_the_caller_s_side() {
        let t = Instant::now();
        let mut i = calling(t);
        assert_eq!(shown(&i), Some(Shown::Calling { rings: false }));
        assert!(!i.wants_mic());
        i.signal(&sig("ringing", "c1"), ME, FREE, t);
        assert_eq!(shown(&i), Some(Shown::Calling { rings: true }));
        // Another call's signal, or one for someone else: nothing.
        let a = i.signal(&sig("accept", "zz"), ME, FREE, t);
        assert_eq!(kinds(&a), ["hangup"], "told that it is over");
        let mut other = sig("accept", "c1");
        other.to = vec!["assist_satellite.x".into()];
        i.signal(&other, ME, FREE, t);
        assert!(!i.wants_mic());
        i.signal(&sig("accept", "c1"), ME, FREE, t);
        assert!(i.wants_mic() && i.mic_for_call());
        i.listening(true, t);
        assert_eq!(shown(&i), Some(Shown::Mine { listening: true }));
        assert_eq!(kinds(&i.recorded(Some(vec![1; 100]), t)), ["send talk"]);
        assert_eq!(shown(&i), Some(Shown::Passing));
        assert!(i.sent("c1", 0, true, t).is_empty());
        assert_eq!(shown(&i), Some(Shown::Theirs));
        // Their voice: its signal, then the announcement ends. A third room's message in
        // between is not theirs.
        assert!(i.may_be_theirs() && !i.turn_comes(), "its signal is late");
        let mut third = sig("message", "");
        third.from = "assist_satellite.x".into();
        i.signal(&third, ME, FREE, t);
        assert!(i.message_comes(t) && !i.turn_comes());
        assert!(i.voice_starts(t));
        i.signal(&sig("talk", "c1"), ME, FREE, t);
        assert!(i.turn_comes() && !i.may_be_theirs());
        assert!(!i.wants_mic());
        i.announcement_over(t);
        assert!(i.wants_mic() && !i.may_be_theirs());
        assert_eq!(kinds(&i.hang_up(t).1), ["hangup", "cue cancelled"]);
        assert!(!i.may_be_theirs() && !i.turn_comes());
        assert_eq!(shown(&i), Some(Shown::Ended));
        assert!(i.tick(t + s(7)).is_empty());
        assert_eq!(shown(&i), None);
    }

    #[test]
    fn a_call_from_the_called_side() {
        let t = Instant::now();
        let mut i = Intercom::default();
        let a = i.signal(&sig("ring", "c1"), ME, FREE, t);
        assert_eq!(
            kinds(&a),
            ["ringing", "cue reminder", "say intercom_call_from"]
        );
        assert_eq!(shown(&i), Some(Shown::Incoming));
        assert!(!i.wants_mic(), "closed until someone accepts");
        assert_eq!(kinds(&i.tick(t + s(4))), ["cue reminder"]);
        assert!(i.can_reply(t));
        assert_eq!(kinds(&i.button(Button::Yes, t)), ["accept"]);
        assert_eq!(shown(&i), Some(Shown::Theirs));
        assert!(!i.wants_mic(), "the caller speaks first");
        // An announcement of something else is not their turn.
        i.announcement_over(t);
        assert!(!i.wants_mic());
        // The voice was over before its signal came.
        i.signal(&sig("talk", "c1"), ME, FREE, t + s(1));
        assert!(i.wants_mic());
        // Nobody speaks here, then nobody there: over.
        assert_eq!(kinds(&i.recorded(None, t)), ["pass"]);
        i.signal(&sig("pass", "c1"), ME, FREE, t);
        assert!(i.wants_mic());
        assert_eq!(kinds(&i.recorded(None, t)), ["hangup", "cue cancelled"]);
        assert!(i.idle());
    }

    #[test]
    fn calls_that_do_not_go_through() {
        let t = Instant::now();
        // Nobody there: its companion never says that it rings.
        let mut i = calling(t);
        assert!(i.tick(t + s(5)).is_empty());
        assert_eq!(
            kinds(&i.tick(t + s(6))),
            ["hangup", "say intercom_unreachable"]
        );
        assert_eq!(shown(&i), Some(Shown::Failed(Why::Unreachable)));
        // Rings, nobody takes it.
        let mut i = calling(t);
        i.signal(&sig("ringing", "c1"), ME, FREE, t);
        assert!(i.tick(t + s(30)).is_empty());
        assert_eq!(
            kinds(&i.tick(t + s(40))),
            ["hangup", "say intercom_no_answer"]
        );
        for (kind, why, key) in [
            ("decline", "", "say intercom_declined"),
            ("busy", "busy", "say intercom_busy"),
            ("busy", "dnd", "say intercom_dnd"),
        ] {
            let mut i = calling(t);
            let mut x = sig(kind, "c1");
            x.why = why.into();
            assert_eq!(kinds(&i.signal(&x, ME, FREE, t)), [key]);
            assert!(i.idle());
        }
        // The caller gives up: a missed call, which can be answered with a message.
        let mut i = Intercom::default();
        i.signal(&sig("ring", "c1"), ME, FREE, t);
        i.signal(&sig("hangup", "c1"), ME, FREE, t);
        assert_eq!(shown(&i), Some(Shown::MissedCall));
        i.button(Button::Yes, t);
        assert_eq!(shown(&i), Some(Shown::Record { listening: false }));
        // Do not disturb, a conversation, another call: refused at once, without a sound.
        for (is, back) in [
            (Situation { dnd: true, ..FREE }, "busy:dnd"),
            (
                Situation {
                    talking: true,
                    ..FREE
                },
                "busy:busy",
            ),
        ] {
            let mut i = Intercom::default();
            assert_eq!(kinds(&i.signal(&sig("ring", "c1"), ME, is, t)), [back]);
            assert!(i.idle());
        }
        let mut i = calling(t);
        let mut other = sig("ring", "c2");
        other.from = "assist_satellite.x".into();
        assert_eq!(kinds(&i.signal(&other, ME, FREE, t)), ["busy:busy"]);
        assert_eq!(shown(&i), Some(Shown::Calling { rings: false }));
        // Its caller started again and calls anew: the new call rings.
        let mut again = Intercom::default();
        again.signal(&sig("ring", "c1"), ME, FREE, t);
        assert_eq!(
            kinds(&again.signal(&sig("ring", "c2"), ME, FREE, t))[0],
            "ringing"
        );
        // Both called at once: here waits, there answers, in the call of the first.
        let mut here = calling(t);
        assert!(here.signal(&sig("ring", "c2"), ME, FREE, t).is_empty());
        let mut there = calling(t);
        let mut ring = sig("ring", "c0");
        (ring.from, ring.to) = (THERE.into(), vec!["assist_satellite.zz".into()]);
        let a = there.signal(&ring, "assist_satellite.zz", FREE, t);
        assert_eq!(kinds(&a), ["accept"]);
        assert_eq!(shown(&there), Some(Shown::Theirs));
        // A turn that could not be played ends the call.
        i.signal(&sig("accept", "c1"), ME, FREE, t);
        i.recorded(Some(vec![1]), t);
        assert_eq!(
            kinds(&i.sent("c1", 0, false, t)),
            ["hangup", "say intercom_unreachable"]
        );
        // The other side vanished in its turn.
        let mut i = calling(t);
        i.signal(&sig("accept", "c1"), ME, FREE, t);
        i.recorded(None, t);
        assert!(i.tick(t + s(90)).is_empty());
        assert_eq!(kinds(&i.tick(t + s(100)))[0], "hangup");
    }

    #[test]
    fn a_message_there_and_its_answer() {
        let t = Instant::now();
        let mut i = Intercom::default();
        let none = i.ask(Action::Message, there(), None, String::new(), t);
        assert_eq!(none, (Err("no_voice"), vec![]));
        let (r, a) = i.ask(Action::Message, there(), Some(vec![1; 9]), String::new(), t);
        assert_eq!(
            (r, kinds(&a)),
            (Ok("Kitchen".into()), vec!["send message".into()])
        );
        assert_eq!(shown(&i), Some(Shown::Sending));
        assert_eq!(kinds(&i.sent("", 1, true, t)), ["cue done"]);
        assert_eq!(shown(&i), Some(Shown::Sent));
        // Not heard there: said, whatever the announcement's end says after.
        let (r, _) = i.ask(Action::Message, there(), Some(vec![1; 9]), String::new(), t);
        assert!(r.is_ok());
        let mut m = sig("missed", "");
        m.why = "dnd".into();
        assert_eq!(kinds(&i.signal(&m, ME, FREE, t)), ["say intercom_dnd"]);
        assert!(i.sent("", 2, true, t).is_empty());
        assert_eq!(shown(&i), Some(Shown::Failed(Why::Dnd)));

        // The other side: the card says who, "reply" records and goes back.
        let mut i = Intercom::default();
        assert_eq!(i.reply(t).0, Err("nobody"));
        assert!(i.signal(&sig("message", ""), ME, FREE, t).is_empty());
        assert_eq!(shown(&i), message(true, false));
        assert_eq!(i.reply(t + s(60)).0, Ok("Kitchen".into()));
        assert!(i.wants_mic() && !i.mic_for_call());
        assert_eq!(kinds(&i.recorded(None, t)), ["say intercom_nothing_heard"]);
        assert!(i.reply(t).0.is_ok());
        match &i.recorded(Some(vec![1; 9]), t)[0] {
            Act::Send { kind, to, .. } => assert_eq!((*kind, &to[0][..]), ("message", THERE)),
            a => panic!("{a:?}"),
        }
        assert!(!i.can_reply(t + s(601)));
        let mut i = Intercom::default();
        let dnd = Situation { dnd: true, ..FREE };
        assert_eq!(
            kinds(&i.signal(&sig("message", ""), ME, dnd, t)),
            ["missed:dnd"]
        );
        assert_eq!(shown(&i), message(false, false));
        // Said to be heard, but the microphone opened before its voice came.
        i.signal(&sig("message", ""), ME, FREE, t);
        assert_eq!(shown(&i), message(true, false));
        assert_eq!(kinds(&i.queued(&there(), t)), ["queued"]);
        assert_eq!(shown(&i), Some(Shown::Waits));
        i.button(Button::Close, t);
        assert_eq!(shown(&i), None);
        assert!(i.can_reply(t), "the card closed, not the answer");
    }

    /// A message for a device whose voice is in use: queued, never refused, unless do not
    /// disturb is on or the queue is full.
    #[test]
    fn a_message_waits_for_the_voice() {
        let t = Instant::now();
        let mut i = Intercom::default();
        let busy = Situation {
            talking: true,
            ..FREE
        };
        let m = sig("message", "");
        assert_eq!(kinds(&i.signal(&m, ME, busy, t)), ["queued"]);
        assert_eq!(shown(&i), Some(Shown::Waits));
        assert!(i.idle() && !i.wants_mic());
        i.plays(&there(), t);
        assert_eq!(shown(&i), message(true, false));
        assert_eq!(kinds(&i.played(&there())), ["played"]);
        // Do not disturb went on, or it waited too long: the window says so if it is its own.
        i.queued(&there(), t);
        let a = i.not_played(&there(), "late", false, t);
        assert_eq!(
            (kinds(&a), shown(&i)),
            (vec!["missed:late".into()], Some(Shown::Waits))
        );
        i.not_played(&there(), "dnd", true, t);
        assert_eq!(shown(&i), message(false, false));
        for (is, back) in [
            (Situation { full: true, ..busy }, "missed:busy"),
            (Situation { dnd: true, ..busy }, "missed:dnd"),
        ] {
            assert_eq!(kinds(&i.signal(&m, ME, is, t)), [back]);
        }
    }

    /// The sender of a message to everyone: where it is queued, and when it was heard there.
    #[test]
    fn what_became_of_a_message_sent() {
        let t = Instant::now();
        let from = |kind: &str, entity: &str, name: &str, why: &str| Signal {
            from: entity.into(),
            from_name: name.into(),
            why: why.into(),
            ..sig(kind, "")
        };
        const ATTIC: &str = "assist_satellite.attic";
        let everyone = Peer {
            entities: vec![THERE.into(), ATTIC.into()],
            name: "everyone".into(),
        };
        let send = |i: &mut Intercom| {
            i.ask(
                Action::Message,
                everyone.clone(),
                Some(vec![1; 9]),
                String::new(),
                t,
            )
        };
        let says = |i: &Intercom| i.view().map(|v| (v.shown, v.name));
        let is = |shown, name: &str| Some((shown, name.to_string()));
        let mut i = Intercom::default();
        send(&mut i).0.unwrap();
        assert!(
            i.signal(&from("queued", ATTIC, "Attic", ""), ME, FREE, t)
                .is_empty()
        );
        assert_eq!(says(&i), is(Shown::Queued, "Attic"));
        // Home Assistant is done: heard in one room, and not yet in the other.
        assert!(i.sent("", 1, true, t).is_empty());
        assert_eq!(says(&i), is(Shown::Queued, "Attic"));
        let played = from("played", ATTIC, "Attic", "");
        assert_eq!(kinds(&i.signal(&played, ME, FREE, t)), ["cue done"]);
        assert_eq!(says(&i), is(Shown::Sent, "everyone"));
        assert!(i.signal(&played, ME, FREE, t).is_empty(), "once");
        // The signal comes after Home Assistant's answer; one room refuses in the end.
        send(&mut i).0.unwrap();
        i.sent("", 2, true, t);
        i.signal(&from("queued", ATTIC, "Attic", ""), ME, FREE, t);
        i.signal(&from("queued", THERE, "Kitchen", ""), ME, FREE, t);
        assert_eq!(says(&i), is(Shown::Queued, "Attic, Kitchen"));
        let dnd = from("missed", THERE, "Kitchen", "dnd");
        assert_eq!(kinds(&i.signal(&dnd, ME, FREE, t)), ["say intercom_dnd"]);
        assert!(i.signal(&played, ME, FREE, t).is_empty());
        assert_eq!(says(&i), is(Shown::Sent, "Attic"));
        // Two messages to the same room: the first one queued is the first one heard.
        i.tick(t + s(30));
        for id in 3..5 {
            i.ask(
                Action::Message,
                there(),
                Some(vec![1; 9]),
                String::new(),
                t + s(30),
            )
            .0
            .unwrap();
            i.signal(&from("queued", THERE, "Kitchen", ""), ME, FREE, t + s(30));
            i.sent("", id, true, t + s(30));
        }
        let heard = from("played", THERE, "Kitchen", "");
        assert_eq!(kinds(&i.signal(&heard, ME, FREE, t + s(60))), ["cue done"]);
        // Of the other nothing comes: that device started again and lost it.
        assert!(i.tick(t + s(500)).is_empty());
        assert_eq!(kinds(&i.tick(t + s(520))), ["say intercom_unplayed"]);
        assert!(i.tick(t + s(530)).is_empty());
    }

    /// Two messages on their way: the second one is heard first (the first one's room was playing
    /// something, and its brain tried again), and each outcome is its own.
    #[test]
    fn the_outcomes_of_two_messages_in_any_order() {
        let t = Instant::now();
        let mut i = Intercom::default();
        let study = Peer {
            entities: vec!["assist_satellite.study".into()],
            name: "Study".into(),
        };
        let mut ids = Vec::new();
        for to in [there(), study] {
            let (r, a) = i.ask(Action::Message, to, Some(vec![1; 9]), String::new(), t);
            r.unwrap();
            ids.extend(a.iter().map(|a| match a {
                Act::Send { id, .. } => *id,
                a => panic!("{a:?}"),
            }));
        }
        let says = |i: &Intercom| i.view().map(|v| (v.shown, v.name));
        assert_eq!(kinds(&i.sent("", ids[1], true, t)), ["cue done"]);
        assert_eq!(says(&i), Some((Shown::Sent, "Study".into())));
        let late = i.sent("", ids[0], false, t + s(180));
        assert_eq!(kinds(&late), ["say intercom_unreachable"]);
        assert_eq!(
            says(&i),
            Some((Shown::Failed(Why::Unreachable), "Kitchen".into()))
        );
        assert!(i.sent("", ids[0], true, t + s(181)).is_empty(), "once");
    }

    #[test]
    fn a_message_is_told_by_its_chime() {
        let bytes = |s: &[i16]| s.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>();
        // As Home Assistant sends it: 22050 Hz.
        let at_22050 = |s: &[i16]| -> Vec<i16> {
            (0..s.len() * 22_050 / 16_000 - 2)
                .map(|i| {
                    let x = i as f32 * 16_000.0 / 22_050.0;
                    let (n, f) = (x as usize, x.fract());
                    (s[n] as f32 * (1.0 - f) + s[(n + 1).min(s.len() - 1)] as f32 * f) as i16
                })
                .collect()
        };
        let is = |s: &[i16], rate| begins_with_chime(&bytes(s), rate, 2, 1);
        let c = chime();
        assert_eq!(is(&c, 16_000), Some(true));
        assert_eq!(is(&at_22050(&c), 22_050), Some(true));
        assert_eq!(is(&c[..16 * 50], 16_000), None);
        assert_eq!(is(&c[..16 * 200], 16_000), None, "one note is not it yet");
        let two: Vec<i16> = c.iter().flat_map(|s| [*s, *s]).collect();
        assert_eq!(begins_with_chime(&bytes(&two), 16_000, 2, 2), Some(true));
        // Silence, another tone, the first note held, a buzz as rich as a voice.
        let tone = |hz: f32| -> Vec<i16> {
            (0..8_000)
                .map(|i| ((i as f32 * hz / 16_000.0 * std::f32::consts::TAU).sin() * 7e3) as i16)
                .collect()
        };
        assert_eq!(is(&[0; 16 * 60], 16_000), Some(false));
        assert_eq!(is(&tone(440.0)[..16 * 60], 16_000), Some(false));
        assert_eq!(is(&tone(660.0), 16_000), Some(false));
        let buzz: Vec<i16> = (0..960).map(|i| (i % 107 * 200) as i16 - 10_700).collect();
        assert_eq!(is(&buzz, 16_000), Some(false));
        assert_eq!(begins_with_chime(&[0; 4_000], 16_000, 4, 1), Some(false));
    }

    fn message(heard: bool, again: bool) -> Option<Shown> {
        Some(Shown::Message { heard, again })
    }

    #[test]
    fn a_message_is_repeated_from_its_window() {
        let t = Instant::now();
        let mut i = Intercom::default();
        let dnd = Situation { dnd: true, ..FREE };
        i.signal(&sig("message", ""), ME, dnd, t);
        // Its voice is not here (yet): no Repeat, and a touch where it was does nothing.
        assert!(i.button(Button::No, t).is_empty());
        assert_eq!(shown(&i), message(false, false));
        i.can_play_again(true);
        assert_eq!(shown(&i), message(false, true));
        assert_eq!(i.button(Button::No, t), [Act::Listen]);
        i.heard_again();
        assert_eq!(shown(&i), message(true, true), "the window stays");
        assert_eq!(i.button(Button::No, t), [Act::Listen], "as often as wanted");
        // Its cross, and a tap around it, close it.
        assert!(i.button(Button::Close, t).is_empty());
        assert_eq!(shown(&i), None);
        // Any other window is not a message's: No is still a no.
        i.can_play_again(true);
        i.signal(&sig("ring", "c1"), ME, FREE, t);
        i.can_play_again(true);
        assert_eq!(
            kinds(&i.button(Button::No, t)),
            ["decline", "cue cancelled"]
        );
    }

    #[test]
    fn signals_and_requests_from_outside() {
        let ev =
            |data: Value| json!({"type": "event", "event": {"event_type": EVENT, "data": data}});
        let ok = parse_signal(&ev(json!({"kind": "ring", "call": "c", "from": THERE,
            "from_name": "Kit\u{202e}chen", "to": [ME, "light.x"]})))
        .unwrap();
        assert_eq!((ok.from_name.as_str(), ok.to.len()), ("Kitchen", 1));
        assert_eq!(ok.length_ms, 0, "an older companion does not say it");
        let said = json!({"kind": "message", "from": THERE, "to": [ME], "length_ms": 3125});
        assert_eq!(parse_signal(&ev(said)).unwrap().length_ms, 3125);
        assert!(
            parse_signal(&ev(json!({"kind": "ring", "from": "light.x", "to": [ME]}))).is_none()
        );
        assert!(parse_signal(&ev(json!({"kind": "ring", "from": THERE, "to": []}))).is_none());
        assert!(parse_signal(&json!({"event": {"event_type": "x", "data": {}}})).is_none());
        // The brain's contract.
        let lines: Vec<Value> = include_str!("../../brain/contract/events.jsonl")
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let asks: Vec<_> = lines.iter().filter_map(parse_ask).collect();
        assert_eq!(asks.len(), 2);
        assert_eq!(
            (asks[0].0, asks[0].1, asks[0].2.name.as_str()),
            (14, Action::Call, "Kitchen")
        );
        assert_eq!(asks[1].1, Action::HangUp);
        assert_eq!(lines.iter().filter(|l| rooms_changed(l)).count(), 1);
        let req: Vec<Value> = include_str!("../../brain/contract/requests.jsonl")
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert!(req.contains(&result_request(14, Ok("Kitchen".into()))));
        assert_eq!(result_request(1, Err("busy"))["result"]["error"], "busy");
    }

    #[test]
    fn the_rooms_of_the_widget() {
        let r = parse_rooms(&json!({"ok": true, "rooms": [
            {"name": "Kitchen", "entities": [THERE, "light.x"]},
            {"name": "", "entities": [THERE]},
            {"name": "Attic", "entities": []},
        ]}));
        assert_eq!(r, Some(vec![there()]));
        assert_eq!(parse_rooms(&json!({"ok": true, "rooms": []})), Some(vec![]));
        assert_eq!(parse_rooms(&json!({"ok": true})), None);
    }

    #[test]
    fn what_changes_the_rooms() {
        let ev =
            |t: &str, data: Value| moves_rooms(&json!({"event": {"event_type": t, "data": data}}));
        let entity = "entity_registry_updated";
        assert!(ev(entity, json!({"action": "remove", "entity_id": THERE})));
        assert!(ev(entity, json!({"action": "create", "entity_id": THERE})));
        assert!(!ev(
            entity,
            json!({"action": "create", "entity_id": "light.x"})
        ));
        let device = "device_registry_updated";
        let to = json!({"action": "update", "device_id": "d", "changes": {"area_id": null}});
        assert!(ev(device, to), "from no area to one");
        let version = json!({"action": "update", "device_id": "d", "changes": {"sw_version": "1"}});
        assert!(!ev(device, version));
        let area = "area_registry_updated";
        assert!(ev(area, json!({"action": "update", "area_id": "kitchen"})));
        assert!(!ev(area, json!({"action": "create", "area_id": "kitchen"})));
        assert!(!ev(EVENT, json!({"kind": "ring"})));
    }

    #[test]
    fn the_rooms_are_asked_once_for_changes_in_a_row() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (long, short) = (Duration::from_secs(60), Duration::from_millis(20));
        let t = Instant::now();
        for _ in 0..3 {
            tx.send(false).unwrap();
        }
        assert_eq!(wait_to_ask(&rx, long, short), Some(true));
        assert!(
            t.elapsed() < Duration::from_secs(30),
            "at once, not in a minute"
        );
        assert!(rx.try_recv().is_err(), "the three are one");
        assert_eq!(
            wait_to_ask(&rx, short, short),
            Some(false),
            "nobody asked: the time is over"
        );
        // Someone looks at them: no wait for more changes, also while it waits for them.
        tx.send(true).unwrap();
        assert_eq!(wait_to_ask(&rx, long, long), Some(true));
        tx.send(false).unwrap();
        tx.send(true).unwrap();
        assert_eq!(wait_to_ask(&rx, long, long), Some(true));
        assert!(t.elapsed() < Duration::from_secs(30));
        drop(tx);
        assert_eq!(wait_to_ask(&rx, long, short), None);
    }

    /// Home Assistant started again: it answers, but the other satellites come after it.
    #[test]
    fn after_a_change_the_rooms_are_asked_once_more_soon() {
        let mut again = true;
        assert_eq!(rooms_wait(false, &mut again), ROOMS_RETRY);
        assert_eq!(rooms_wait(true, &mut again), ROOMS_AGAIN);
        assert_eq!(rooms_wait(true, &mut again), ROOMS_EVERY);
    }

    #[test]
    fn a_recording_is_cut_and_brought_up() {
        let mut pcm = vec![0i16; 32_000];
        pcm.extend((0..16_000).map(|i| ((i as f32 * 0.2).sin() * 1_200.0) as i16));
        pcm.extend(vec![0i16; 32_000]);
        let out = prepare(&pcm).unwrap();
        let secs = out.len() as f32 / 16_000.0;
        assert!((1.4..1.7).contains(&secs), "{secs}");
        let peak = out.iter().map(|s| s.unsigned_abs()).max().unwrap();
        assert!(peak > 5_000 && peak < 32_700, "{peak}");
        assert!(prepare(&vec![0; 48_000]).is_none());
        // A quiet room's rustle (-60 dBFS) is nobody.
        let rustle = |i: usize| if i / 1600 % 2 == 0 { 45.0 } else { 15.0 };
        let room: Vec<i16> = (0..64_000)
            .map(|i| ((i as f32 * 0.3).sin() * rustle(i)) as i16)
            .collect();
        assert!(prepare(&room).is_none(), "{:?}", levels(&room));
        assert!(chime().len() > 8_000);
    }
}
