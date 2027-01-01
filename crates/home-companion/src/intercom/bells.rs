// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Timers for another room, and what rings there: [`Bells`], the whole logic, pure. What happens
//! goes in (a request, a signal, a touch, the time), what to do comes out ([`Do`]); the core
//! carries it out (core/bells.rs). The signals go the intercom's way:
//!
//! ```text
//! asking device   timer ─────────► its timer, not sure yet        the other room
//!                       ◄───────── timer_set   (again until it is answered)
//!                 kept  ─────────► sure: it is that room's
//!                 …no timer_set in time: the timer is set here
//!                 timer_cancel ──► dropped there, whenever its timer_set comes
//! a room where a timer rings:  rings ──► a card on all the others (its name only to who asked
//!                                        for it); ring_over ──► gone
//! a card's Stop:               stop  ──► that bell, if it is announced and still rings
//! ```
//!
//! One timer rings on one device: the other room's is unsure, and asks, until the asking device
//! has said whose it is; that one never changes its mind. With the two cut off from each other
//! for good the timer rings rather than being lost.

use std::collections::VecDeque;

use super::*;

/// The other room takes the timer within this long, else it is set here.
const ANSWERS: Duration = Duration::from_secs(5);
/// It is asked again after so long: twice, for several timers asked at once ([`BETWEEN`]).
const ASK_AGAIN: [Duration; 2] = [Duration::from_millis(2_200), Duration::from_millis(4_400)];
/// A timer whose owner is not sure asks after so long, then each [`SURE_EVERY`].
const SURE_AGAIN: [Duration; 3] = [
    Duration::from_secs(3),
    Duration::from_secs(10),
    Duration::from_secs(30),
];
const SURE_EVERY: Duration = Duration::from_secs(60);
/// So many timers of other rooms at a time, and no two new ones nearer than this.
pub const FAR_MAX: usize = 8;
const BETWEEN: Duration = Duration::from_secs(2);
/// A timer's length, in seconds.
pub const LONGEST: u64 = 86_400;
/// So many calls are remembered.
const KEPT: usize = 32;
/// A card does not outlive this, should its `ring_over` be lost.
const CARD: Duration = Duration::from_secs(600);
/// A stop is sent again after this long, and given up after that.
const STOP_AGAIN: Duration = Duration::from_secs(2);
const STOP_GIVEN_UP: Duration = Duration::from_secs(6);
/// A timer's name in a signal.
pub const TEXT: usize = 40;

/// `why` of a `rings` for the room that asked for that timer: the only one that hears its name.
const ASKED: &str = "asked";

/// What the core does for the bells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Do {
    Signal {
        kind: &'static str,
        call: String,
        to: Vec<String>,
        why: &'static str,
        seconds: u64,
        text: String,
    },
    /// A timer of another room starts here.
    Take {
        call: String,
        entity: String,
        room: String,
        seconds: u64,
        name: Option<String>,
    },
    /// The other room did not take it: the timer starts here, `seconds` from now, and is still
    /// the one of `asked` seconds.
    Here {
        call: String,
        seconds: u64,
        asked: u64,
        name: Option<String>,
    },
    /// The brain's question `id` has its answer: set there, or (false) here.
    Told { id: i64, there: bool },
    /// The timer of this call is this room's.
    Sure { call: String },
    /// The timer of this call is not, rings or not.
    Drop { call: String },
    /// What is ringing here under this id stops.
    Silence { id: String },
    /// Somebody unknown spoke: the rooms may have changed.
    AskRooms,
    // ---- reminders ([`Reminders`])
    /// A reminder of another room is shown here, due so many seconds ago.
    Show {
        key: String,
        room: String,
        text: String,
        ago: u64,
    },
    /// It is over.
    Hide { key: String },
    /// The other room shows nothing: this device does.
    RemindHere { job: i64 },
    /// Done there, or to come again in ten minutes; should this device show it too, no more.
    Done { job: i64, later: bool },
}

/// What the device knows when something comes in.
#[derive(Debug, Clone, Copy)]
pub struct Around<'a> {
    pub me: &'a str,
    pub rooms: &'a [Peer],
    /// Kept to its own room: it says nothing to the others but what it is asked.
    pub held: bool,
    pub dnd: bool,
    /// The timers of other rooms here now, and whether the timer of a call was set here because
    /// the other room did not answer.
    pub far: usize,
    pub fell_back: bool,
}

impl Around<'_> {
    pub(super) fn room(&self, entity: &str) -> Option<&Peer> {
        let of = |p: &&Peer| p.entities.iter().any(|e| e == entity);
        self.rooms.iter().find(of)
    }
}

/// A timer that rings here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bell {
    pub id: String,
    /// Of one that another room asked for: its call, and that satellite.
    pub call: Option<String>,
    pub asked_by: Option<String>,
    pub name: String,
}

struct Ask {
    id: i64,
    call: String,
    to: Vec<String>,
    seconds: u64,
    name: Option<String>,
    since: Instant,
    again: usize,
}

impl Ask {
    fn left(&self, now: Instant) -> u64 {
        let gone = now.saturating_duration_since(self.since).as_secs();
        self.seconds.saturating_sub(gone).max(1)
    }

    fn signal(&self, now: Instant) -> Do {
        Do::Signal {
            kind: "timer",
            call: self.call.clone(),
            to: self.to.clone(),
            why: "",
            seconds: self.left(now),
            text: self.name.clone().unwrap_or_default(),
        }
    }

    fn next(&self) -> Instant {
        self.since + ASK_AGAIN.get(self.again).copied().unwrap_or(ANSWERS)
    }
}

/// A timer of another room whose owner has not said yet that it is ours.
struct Unsure {
    call: String,
    entity: String,
    again: usize,
    next: Instant,
}

struct Announced {
    bell: Bell,
    call: String,
    to: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Rings,
    Stopping { since: Instant, again: bool },
    Failed { since: Instant },
}

struct Card {
    call: String,
    entity: String,
    room: String,
    /// The timer was asked for here; its name, known only then.
    asked: bool,
    text: String,
    since: Instant,
    stage: Stage,
}

impl Card {
    fn until(&self) -> Instant {
        match self.stage {
            Stage::Failed { since } => since + TOLD,
            _ => self.since + CARD,
        }
    }
}

/// The last [`KEPT`] calls, with what became of each.
pub(super) struct Calls<T>(VecDeque<(String, T)>);

impl<T> Default for Calls<T> {
    fn default() -> Self {
        Self(VecDeque::new())
    }
}

impl<T> Calls<T> {
    pub(super) fn values(&self) -> impl Iterator<Item = &T> {
        self.0.iter().map(|(_, t)| t)
    }

    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = (&str, &mut T)> {
        self.0.iter_mut().map(|(c, t)| (c.as_str(), t))
    }

    pub(super) fn take(&mut self, call: &str) -> Option<T> {
        let i = self.0.iter().position(|(c, _)| c == call)?;
        self.0.remove(i).map(|(_, t)| t)
    }

    pub(super) fn get(&self, call: &str) -> Option<&T> {
        self.0.iter().find(|(c, _)| c == call).map(|(_, t)| t)
    }

    pub(super) fn put(&mut self, call: String, t: T) {
        self.0.retain(|(c, _)| *c != call);
        self.0.push_back((call, t));
        if self.0.len() > KEPT {
            self.0.pop_front();
        }
    }
}

pub(super) fn signal(kind: &'static str, call: &str, to: Vec<String>) -> Do {
    Do::Signal {
        kind,
        call: call.to_string(),
        to,
        why: "",
        seconds: 0,
        text: String::new(),
    }
}

/// See the module.
#[derive(Default)]
pub struct Bells {
    asks: Vec<Ask>,
    /// Timers asked from here: the satellite that took it (None: it was set here).
    given: Calls<Option<String>>,
    /// Timers asked of this device, by satellite and call: taken, or (false) called off.
    asked: Calls<bool>,
    unsure: Vec<Unsure>,
    /// When the last timer of another room was taken.
    took: Option<Instant>,
    announced: Vec<Announced>,
    /// What rings in the other rooms, the newest last.
    cards: Vec<Card>,
}

impl Bells {
    // ---- a timer for another room -----------------------------------------------------------

    /// The brain asks for a timer in the room of these satellites.
    pub fn ask(
        &mut self,
        id: i64,
        call: String,
        to: Vec<String>,
        seconds: u64,
        name: Option<String>,
        now: Instant,
    ) -> Vec<Do> {
        let name = name
            .map(|n| crate::feeds::clean_text(&n, TEXT))
            .filter(|n| !n.is_empty());
        let ask = Ask {
            id,
            call,
            to,
            seconds: seconds.clamp(1, LONGEST),
            name,
            since: now,
            again: 0,
        };
        let out = vec![ask.signal(now)];
        self.asks.push(ask);
        out
    }

    /// `entity` has the timer of this call: whose it is now.
    fn taken(&mut self, call: &str, entity: &str, is: Around) -> Vec<Do> {
        let mut out = vec![];
        if let Some(i) =
            (self.asks.iter()).position(|a| a.call == call && a.to.iter().any(|t| t == entity))
        {
            let a = self.asks.remove(i);
            // Another satellite of that room may have started it too.
            let others: Vec<String> = a.to.into_iter().filter(|t| t != entity).collect();
            if !others.is_empty() {
                out.push(signal("timer_cancel", call, others));
            }
            self.given.put(call.to_string(), Some(entity.to_string()));
            out.push(Do::Told {
                id: a.id,
                there: true,
            });
        }
        let theirs = match self.given.get(call) {
            Some(who) => who.as_deref() == Some(entity),
            // Asked before this device started again.
            None => !is.fell_back,
        };
        let kind = if theirs { "kept" } else { "timer_cancel" };
        out.push(signal(kind, call, vec![entity.to_string()]));
        out
    }

    // ---- signals ----------------------------------------------------------------------------

    /// One of these signals (the others are the intercom's).
    pub fn theirs(kind: &str) -> bool {
        matches!(
            kind,
            "timer" | "timer_set" | "timer_cancel" | "kept" | "rings" | "ring_over" | "stop"
        )
    }

    pub fn signal(&mut self, s: &Signal, is: Around, now: Instant) -> Vec<Do> {
        if s.from == is.me || s.call.is_empty() || !s.to.iter().any(|t| t == is.me) {
            return vec![];
        }
        let Some(peer) = is.room(&s.from) else {
            return vec![Do::AskRooms];
        };
        match s.kind.as_str() {
            "timer" => self.asked_here(s, &peer.name, is, now),
            "timer_set" => self.taken(&s.call, &s.from, is),
            "timer_cancel" => {
                // Also before its `timer`, should that one be late.
                let of = |u: &Unsure| u.call == s.call && u.entity == s.from;
                let key = format!("{} {}", s.from, s.call);
                match self.unsure.iter().position(of) {
                    Some(i) => {
                        self.unsure.remove(i);
                        self.asked.put(key, false);
                        vec![Do::Drop {
                            call: s.call.clone(),
                        }]
                    }
                    None => {
                        if self.asked.get(&key).is_none() {
                            self.asked.put(key, false);
                        }
                        vec![]
                    }
                }
            }
            "kept" => {
                let n = self.unsure.len();
                (self.unsure).retain(|u| !(u.call == s.call && u.entity == s.from));
                if self.unsure.len() == n {
                    return vec![];
                }
                vec![Do::Sure {
                    call: s.call.clone(),
                }]
            }
            "rings" => self.rings_there(s, &peer.name, is, now),
            "ring_over" => {
                (self.cards).retain(|c| !(c.call == s.call && c.entity == s.from));
                vec![]
            }
            "stop" => match self.announced.iter().find(|a| a.call == s.call) {
                // It is over once it is silent here ([`Bells::ringing`]).
                Some(a) => vec![Do::Silence {
                    id: a.bell.id.clone(),
                }],
                None => vec![signal("ring_over", &s.call, vec![s.from.clone()])],
            },
            _ => vec![],
        }
    }

    fn asked_here(&mut self, s: &Signal, room: &str, is: Around, now: Instant) -> Vec<Do> {
        let set = || signal("timer_set", &s.call, vec![s.from.clone()]);
        let key = format!("{} {}", s.from, s.call);
        match self.asked.get(&key) {
            Some(true) => return vec![set()],
            Some(false) => return vec![],
            None => {}
        }
        let soon = (self.took).is_some_and(|t| now.saturating_duration_since(t) < BETWEEN);
        if !(1..=LONGEST).contains(&s.seconds) || is.far >= FAR_MAX || soon {
            return vec![];
        }
        self.took = Some(now);
        self.asked.put(key, true);
        self.unsure(s.call.clone(), s.from.clone(), now);
        vec![
            Do::Take {
                call: s.call.clone(),
                entity: s.from.clone(),
                room: room.to_string(),
                seconds: s.seconds,
                name: Some(s.text.clone()).filter(|t| !t.is_empty()),
            },
            set(),
        ]
    }

    /// The timer of this call, taken from `entity`, is not sure to be ours (also after a restart).
    pub fn unsure(&mut self, call: String, entity: String, now: Instant) {
        self.unsure.push(Unsure {
            call,
            entity,
            again: 0,
            next: now + SURE_AGAIN[0],
        });
    }

    fn rings_there(&mut self, s: &Signal, room: &str, is: Around, now: Instant) -> Vec<Do> {
        // A timer asked from here: its `timer_set` was lost, or it is not that room's.
        let asked = self.asks.iter().any(|a| a.call == s.call)
            || self.given.get(&s.call).is_some()
            || is.fell_back;
        let out = if asked {
            self.taken(&s.call, &s.from, is)
        } else {
            vec![]
        };
        let not_theirs = |d: &Do| matches!(d, Do::Signal { kind: "timer_cancel", to, .. } if to.contains(&s.from));
        if is.held || is.dnd || out.iter().any(not_theirs) {
            return out;
        }
        if !(self.cards.iter()).any(|c| c.call == s.call && c.entity == s.from) {
            self.cards.push(Card {
                call: s.call.clone(),
                entity: s.from.clone(),
                room: room.to_string(),
                asked: s.why == ASKED,
                text: s.text.clone(),
                since: now,
                stage: Stage::Rings,
            });
            if self.cards.len() > FAR_MAX {
                self.cards.remove(0);
            }
        }
        out
    }

    // ---- what rings here --------------------------------------------------------------------

    /// What rings on this device now (no alarm): the other rooms are told what changed. `id` makes
    /// a new call.
    pub fn ringing(
        &mut self,
        bells: Vec<Bell>,
        rooms: &[Peer],
        mut id: impl FnMut() -> String,
    ) -> Vec<Do> {
        let mut out = vec![];
        self.announced.retain(|a| {
            let on = bells.iter().any(|b| b.id == a.bell.id);
            if !on && !a.to.is_empty() {
                out.push(signal("ring_over", &a.call, a.to.clone()));
            }
            on
        });
        for bell in bells {
            if self.announced.iter().any(|a| a.bell.id == bell.id) {
                continue;
            }
            let call = bell.call.clone().unwrap_or_else(&mut id);
            let to: Vec<String> = rooms.iter().flat_map(|p| p.entities.clone()).collect();
            // Every event stays in Home Assistant's history: its name only where it is known.
            let (who, others): (Vec<String>, Vec<String>) =
                (to.iter().cloned()).partition(|t| Some(t) == bell.asked_by.as_ref());
            if !who.is_empty() {
                out.push(Do::Signal {
                    kind: "rings",
                    call: call.clone(),
                    to: who,
                    why: ASKED,
                    seconds: 0,
                    text: crate::feeds::clean_text(&bell.name, TEXT),
                });
            }
            if !others.is_empty() {
                out.push(signal("rings", &call, others));
            }
            self.announced.push(Announced { bell, call, to });
        }
        out
    }

    // ---- the card ---------------------------------------------------------------------------

    /// The card to show (None: nothing rings elsewhere).
    pub fn view(&self) -> Option<View> {
        let c = self.cards.last()?;
        let shown = match c.stage {
            Stage::Failed { .. } => Shown::Failed(Why::Unreachable),
            stage => Shown::FarBell {
                asked: c.asked,
                stopping: matches!(stage, Stage::Stopping { .. }),
            },
        };
        Some(View {
            shown,
            name: c.room.clone(),
            what: c.text.clone(),
        })
    }

    /// A button of the card: No is Stop; the cross only closes it here.
    pub fn button(&mut self, b: Button, now: Instant) -> Vec<Do> {
        match (b, self.cards.last_mut()) {
            (Button::No, Some(c)) if c.stage == Stage::Rings => {
                c.stage = Stage::Stopping {
                    since: now,
                    again: false,
                };
                vec![signal("stop", &c.call, vec![c.entity.clone()])]
            }
            (Button::Close, Some(_))
            | (
                _,
                Some(Card {
                    stage: Stage::Failed { .. },
                    ..
                }),
            ) => {
                self.cards.pop();
                vec![]
            }
            _ => vec![],
        }
    }

    /// Do not disturb, or kept to its room, since now: nothing of the others is shown.
    pub fn hide(&mut self) {
        self.cards.clear();
    }

    /// The screen is dark for the night, or on purpose: only what was asked for from here stays.
    pub fn unseen(&mut self) {
        self.cards.retain(|c| c.asked);
    }

    // ---- time -------------------------------------------------------------------------------

    /// When [`Bells::tick`] has something to do.
    pub fn deadline(&self) -> Option<Instant> {
        let asks = self.asks.iter().map(Ask::next);
        let unsure = self.unsure.iter().map(|u| u.next);
        let cards = self.cards.iter().map(|c| match c.stage {
            Stage::Stopping {
                since,
                again: false,
            } => since + STOP_AGAIN,
            Stage::Stopping { since, again: true } => since + STOP_GIVEN_UP,
            _ => c.until(),
        });
        asks.chain(unsure).chain(cards).min()
    }

    pub fn tick(&mut self, now: Instant) -> Vec<Do> {
        let mut out = vec![];
        let mut i = 0;
        while i < self.asks.len() {
            let a = &mut self.asks[i];
            if now < a.next() {
                i += 1;
            } else if now < a.since + ANSWERS {
                a.again += 1;
                out.push(a.signal(now));
                i += 1;
            } else {
                let a = self.asks.remove(i);
                self.given.put(a.call.clone(), None);
                out.push(Do::Here {
                    call: a.call.clone(),
                    seconds: a.left(now),
                    asked: a.seconds,
                    name: a.name,
                });
                out.push(signal("timer_cancel", &a.call, a.to));
                out.push(Do::Told {
                    id: a.id,
                    there: false,
                });
            }
        }
        for u in self.unsure.iter_mut().filter(|u| now >= u.next) {
            u.again += 1;
            u.next = now + SURE_AGAIN.get(u.again).copied().unwrap_or(SURE_EVERY);
            out.push(signal("timer_set", &u.call, vec![u.entity.clone()]));
        }
        for c in &mut self.cards {
            if let Stage::Stopping { since, again } = c.stage {
                if now >= since + STOP_GIVEN_UP {
                    c.stage = Stage::Failed { since: now };
                } else if !again && now >= since + STOP_AGAIN {
                    c.stage = Stage::Stopping { since, again: true };
                    out.push(signal("stop", &c.call, vec![c.entity.clone()]));
                }
            }
        }
        self.cards.retain(|c| now < c.until());
        out
    }

    /// The timer of this call is gone here (deleted, or it rang): nothing to be sure of.
    pub fn gone(&mut self, still: impl Fn(&str) -> bool) {
        self.unsure.retain(|u| still(&u.call));
    }
}

#[cfg(test)]
mod tests;
