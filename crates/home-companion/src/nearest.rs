// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! When several devices hear the wake word, only the one that heard it best answers.
//!
//! Every device that hears the word says so at once, with how clearly ([`measure`]), while its
//! wake check still runs: when that ends, what the others said is already here. The best one says
//! "I answer" and does; the others hear that and keep silent.
//!
//! The devices talk over Home Assistant's event bus ([`wire`]), as the intercom does: it crosses
//! the networks of the house, and needs no new port, key or dependency ([`ping`] measures it).
//!
//! **In doubt, answer.** Two answers are a nuisance, none is a deaf device. So:
//! - a device keeps silent only when a better one has said "I answer", never for a mere claim;
//! - who waits for a better one stops waiting at [`CONFIRM`], and answers;
//! - who has answered already gives way only to a better one that answers too. "Better" is a
//!   total order ([`Rank`]): of those that answer, the best never gives way.
//!
//! No two clocks are compared, but a message says how long after its sender's detection it left.
//! So two of one device that come closer together than they left were held up on the way, and are
//! about a word said before ([`HELD_UP`]): an "I answer" that travels for seconds does not silence
//! a device when the word is said again.
//!
//! This is the state machine alone, without clocks, threads or network: [`Nearest::step`] takes
//! what happened and when, and says what to do. The core drives it (`core/nearest.rs`), and
//! [`link`] carries the messages; both only with `[wake_word] nearest_only`, off by default.
//!
//! The ideas are those of echo-dot-assist by Julian Imhof (MIT,
//! github.com/Gamer92000/echo-dot-assist, `src/hassmic/arb.c`): the claim at the detection, "I
//! answer", ending early when all have spoken, no wait for a device alone, one's own music taken
//! out of the measure. The word's loudest frames over a low percentile is how Kiosk Satellite's
//! score is described too. No code of either is here.

pub mod link;
pub mod measure;
pub mod ping;
pub mod wire;

#[cfg(test)]
mod tests;

use std::cmp::Reverse;
use std::time::{Duration, Instant};

use measure::{BUSY, Score};
use wire::{Kind, MIC_OFF, Msg, NOT_TAKING_PART};

/// How long after its detection a device waits for the others' claims, when its wake check (which
/// takes longer) does not run.
pub const WINDOW: Duration = Duration::from_millis(250);
/// What was first heard this long before a detection is about the same word.
pub const LOOK_BACK: Duration = Duration::from_secs(1);
/// A claim held up on the way for longer than this counts for nothing, nor does what follows it:
/// more than the network's own delay, less than a device takes to decide ([`WINDOW`]).
pub const HELD_UP: Duration = Duration::from_millis(150);
/// How long after its detection a device waits for a better one to say that it answers.
pub const CONFIRM: Duration = Duration::from_millis(1500);
/// How long after it began to answer a device still gives way to a better one.
pub const RETHINK: Duration = Duration::from_secs(1);
/// Added to the score (tenths of a dB) of a device that rings, asked something, has just spoken
/// or is busy: it wins, unless another hears clearly better.
pub const BONUS: i16 = 60;
/// A device counts as there for this long after its last word (it says "here" every 10 minutes).
pub const PRESENT: Duration = Duration::from_secs(25 * 60);
pub const PEERS_MAX: usize = 16;
/// "I am here", this often.
pub const HERE_EVERY: Duration = Duration::from_secs(10 * 60);
/// And no more often than this, whoever is new.
pub const HERE_LEAST: Duration = Duration::from_secs(2);

/// Who wins: the higher score, then the lower id. A total order, the same seen from any device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Rank(i32, Reverse<u64>);

impl Rank {
    fn of(m: &Msg) -> Rank {
        Rank(m.score as i32 + m.bonus as i32, Reverse(m.from))
    }
}

/// What another device said of its last detection.
#[derive(Debug, Clone, Copy)]
struct Rival {
    round: u16,
    rank: Rank,
    /// The word was heard there no later than this: when its first message came, less the time it
    /// says it left after.
    heard: Instant,
    /// Its first message: when it came, and how long after the detection it had left.
    first: (Instant, Duration),
    /// Held up on the way ([`HELD_UP`]): about an earlier word.
    old: bool,
    won: bool,
    out: bool,
}

#[derive(Debug, Clone)]
struct Peer {
    id: u64,
    seen: Instant,
    /// It takes part, and its microphone is on.
    listens: bool,
    said: Option<Rival>,
}

/// The other devices that listen for the same word.
#[derive(Debug, Default)]
pub struct Peers(Vec<Peer>);

impl Peers {
    /// A message of another device: true when that device was not known (it wants a "here" back).
    fn heard(&mut self, m: &Msg, now: Instant) -> bool {
        let known = self.0.iter().position(|p| p.id == m.from);
        let i = known.unwrap_or_else(|| {
            let new = Peer {
                id: m.from,
                seen: now,
                listens: true,
                said: None,
            };
            if self.0.len() < PEERS_MAX {
                self.0.push(new);
                return self.0.len() - 1;
            }
            // The one not heard of for longest makes room: a device has a new id at every start.
            let (i, _) = (self.0.iter().enumerate())
                .min_by_key(|(_, p)| p.seen)
                .expect("PEERS_MAX is not 0");
            self.0[i] = new;
            i
        });
        let p = &mut self.0[i];
        p.seen = now;
        if m.kind == Kind::Here {
            p.listens = m.flags & (NOT_TAKING_PART | MIC_OFF) == 0;
            return known.is_none();
        }
        p.listens = true;
        let ahead = p.said.map_or(1, |s| m.round.wrapping_sub(s.round) as i16);
        // Its earlier rounds come too late to count.
        if ahead < 0 {
            return known.is_none();
        }
        if ahead > 0 {
            p.said = None;
        }
        let age = Duration::from_millis(m.age_ms as u64);
        let s = p.said.get_or_insert(Rival {
            round: m.round,
            rank: Rank::of(m),
            heard: now.checked_sub(age).unwrap_or(now),
            first: (now, age),
            old: false,
            won: false,
            out: false,
        });
        // The first one took at least this much longer than this one.
        let (came, left) = s.first;
        let held = age
            .saturating_sub(left)
            .saturating_sub(now.saturating_duration_since(came));
        s.old |= held > HELD_UP;
        // Whatever the order they come in: what was said once stays.
        s.won |= m.kind == Kind::Won;
        s.out |= m.kind == Kind::Out;
        known.is_none()
    }

    /// The devices there now.
    fn present(&self, now: Instant) -> impl Iterator<Item = &Peer> {
        self.0
            .iter()
            .filter(move |p| p.listens && now.saturating_duration_since(p.seen) <= PRESENT)
    }

    /// What was said about the word detected here at `t0`.
    fn rivals(&self, t0: Instant) -> impl Iterator<Item = &Rival> {
        self.0
            .iter()
            .filter_map(|p| p.said.as_ref())
            .filter(move |s| s.about(t0))
    }
}

impl Rival {
    fn about(&self, t0: Instant) -> bool {
        !self.old && self.heard + LOOK_BACK >= t0
    }
}

/// A detection of this device.
#[derive(Debug, Clone, Copy)]
pub struct Detected {
    pub score: Score,
    /// [`BONUS`] or 0.
    pub bonus: i16,
    /// The device thinks or speaks: it is in a conversation, and goes on with that.
    pub busy: bool,
    /// The wake check runs: [`In::Checked`] will come.
    pub checking: bool,
}

/// What happened.
#[derive(Debug, Clone)]
pub enum In {
    /// The way to the other devices is there, or not any more (at first it is not).
    Link(bool),
    Msg(Msg),
    Detected(Detected),
    /// The wake check's end (its timeout too: kept).
    Checked {
        kept: bool,
    },
    /// What came of [`Out::Answer`]: the device listens, or could not (it speaks, or has no Home
    /// Assistant). Only now the others are told, so that one of them answers instead.
    Started(bool),
    /// [`Nearest::deadline`] has come.
    Tick,
    /// Stop, the microphone off, Talk pressed; or something was done already: too late to give way.
    Cancelled,
}

/// What to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Out {
    Send(Msg),
    /// Answer now, and say with [`In::Started`] whether it did; `late`: a better one had claimed,
    /// and did not say it answers.
    Answer {
        late: bool,
    },
    /// No answer from here.
    Quiet(Why),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The wake check did not hear the name.
    Dropped,
    /// Another device answers.
    Elsewhere,
    /// Another, better one answers: this one stops listening.
    GaveWay,
    /// The conversation that goes on here takes the word.
    Busy,
}

/// This device's detection, until it is known who answers and a moment after.
#[derive(Debug)]
struct Round {
    t0: Instant,
    /// The claim: `won` and `out` repeat it.
    claim: Msg,
    claimed: bool,
    busy: bool,
    checking: bool,
    answered: Option<Instant>,
}

/// This device among the others.
#[derive(Debug)]
pub struct Nearest {
    id: u64,
    word: String,
    link: bool,
    peers: Peers,
    rounds: u16,
    round: Option<Round>,
    /// The last "I am here": when, and whether the microphone was off.
    told: Option<(Instant, bool)>,
    /// One is due: the link came up, a device is new.
    tell: bool,
}

impl Nearest {
    /// `id`: made up at every start. `word`: the wake word's model.
    pub fn new(id: u64, word: &str) -> Nearest {
        Nearest {
            id,
            word: word.into(),
            link: false,
            peers: Peers::default(),
            rounds: 0,
            round: None,
            told: None,
            tell: false,
        }
    }

    pub fn is_mine(&self, m: &Msg) -> bool {
        m.from == self.id
    }

    /// How long a message of its own took to come back from Home Assistant (None: not of the word
    /// that is being decided).
    pub fn echo(&self, m: &Msg, now: Instant) -> Option<Duration> {
        let r = self.round.as_ref()?;
        (self.is_mine(m) && m.kind != Kind::Here && m.round == r.claim.round).then(|| {
            now.saturating_duration_since(r.t0)
                .saturating_sub(Duration::from_millis(m.age_ms as u64))
        })
    }

    /// The "I am here" to send now, if one is due: to ask after every step and once a second.
    pub fn introduce(&mut self, now: Instant, mic_off: bool) -> Option<Msg> {
        if !self.link {
            return None;
        }
        if let Some((at, was_off)) = self.told {
            let since = now.saturating_duration_since(at);
            let due = self.tell || was_off != mic_off || since >= HERE_EVERY;
            if !due || since < HERE_LEAST {
                return None;
            }
        }
        (self.told, self.tell) = (Some((now, mic_off)), false);
        Some(self.here(true, mic_off))
    }

    /// The other devices there now (0 without the link).
    pub fn others(&self, now: Instant) -> usize {
        self.peers.present(now).filter(|_| self.link).count()
    }

    fn here(&self, takes_part: bool, mic_off: bool) -> Msg {
        let mut flags = 0;
        if !takes_part {
            flags |= NOT_TAKING_PART;
        }
        if mic_off {
            flags |= MIC_OFF;
        }
        Msg {
            kind: Kind::Here,
            from: self.id,
            round: self.rounds,
            word: self.word.clone(),
            score: 0,
            bonus: 0,
            age_ms: 0,
            flags,
        }
    }

    /// When to come back with [`In::Tick`], if nothing else happens first.
    pub fn deadline(&self) -> Option<Instant> {
        let r = self.round.as_ref()?;
        if r.answered.is_some() || r.checking {
            return None;
        }
        let wait = if self.beaten(r, false) {
            CONFIRM
        } else {
            WINDOW
        };
        Some(r.t0 + wait)
    }

    /// `out`: what to do, in order.
    pub fn step(&mut self, now: Instant, what: In, out: &mut Vec<Out>) {
        match what {
            In::Link(up) => {
                self.link = up;
                self.told = None;
            }
            In::Msg(m) => {
                if !self.link || m.from == self.id || m.word != self.word {
                    return;
                }
                self.tell |= self.peers.heard(&m, now);
            }
            In::Detected(d) => return self.detected(now, d, out),
            In::Checked { kept } => {
                let Some(r) = self.round.as_mut().filter(|r| r.checking) else {
                    return;
                };
                r.checking = false;
                if !kept {
                    self.withdraw(now, out);
                    out.push(Out::Quiet(Why::Dropped));
                    return;
                }
            }
            In::Started(listens) => {
                let Some(r) = self.round.as_ref().filter(|r| r.answered.is_some()) else {
                    return;
                };
                if self.others(now) > 0 {
                    let kind = if listens { Kind::Won } else { Kind::Out };
                    self.say(r, kind, now, out);
                }
                if !listens {
                    self.round = None;
                }
                return;
            }
            In::Tick => {}
            In::Cancelled => return self.withdraw(now, out),
        }
        self.decide(now, out);
    }

    fn detected(&mut self, now: Instant, d: Detected, out: &mut Vec<Out>) {
        self.withdraw(now, out);
        self.rounds = self.rounds.wrapping_add(1);
        // Somebody has answered this word already: who detects late keeps silent.
        if self.link && self.peers.rivals(now).any(|s| s.won) {
            out.push(Out::Quiet(Why::Elsewhere));
            return;
        }
        let busy = if d.busy { BUSY } else { 0 };
        let r = Round {
            t0: now,
            claim: Msg {
                kind: Kind::Claim,
                from: self.id,
                round: self.rounds,
                word: self.word.clone(),
                score: d.score.db10,
                bonus: d.bonus,
                age_ms: 0,
                flags: d.score.flags | busy,
            },
            claimed: self.others(now) > 0,
            busy: d.busy,
            checking: d.checking,
            answered: None,
        };
        if r.claimed {
            out.push(Out::Send(r.claim.clone()));
        }
        self.round = Some(r);
        self.decide(now, out);
    }

    /// The round given up: the others need not wait for this device.
    fn withdraw(&mut self, now: Instant, out: &mut Vec<Out>) {
        if let Some(r) = self.round.take()
            && r.claimed
            && r.answered.is_none()
        {
            self.say(&r, Kind::Out, now, out);
        }
    }

    fn say(&self, r: &Round, kind: Kind, now: Instant, out: &mut Vec<Out>) {
        if self.link {
            let age = now.saturating_duration_since(r.t0).as_millis();
            out.push(Out::Send(Msg {
                kind,
                age_ms: age.min(60_000) as u32,
                ..r.claim.clone()
            }));
        }
    }

    /// A better one claims (`won`: says that it answers).
    fn beaten(&self, r: &Round, won: bool) -> bool {
        let mine = Rank::of(&r.claim);
        self.link
            && self
                .peers
                .rivals(r.t0)
                .any(|s| s.rank > mine && if won { s.won } else { !s.out })
    }

    fn decide(&mut self, now: Instant, out: &mut Vec<Out>) {
        let Some(r) = &self.round else { return };
        if let Some(at) = r.answered {
            if now.saturating_duration_since(at) > RETHINK {
                self.round = None;
            } else if self.beaten(r, true) {
                self.round = None;
                out.push(Out::Quiet(Why::GaveWay));
            }
            return;
        }
        if self.beaten(r, true) {
            self.round = None;
            out.push(Out::Quiet(Why::Elsewhere));
            return;
        }
        if r.checking {
            return;
        }
        let beaten = self.beaten(r, false);
        let since = now.saturating_duration_since(r.t0);
        if beaten {
            if since < CONFIRM {
                return;
            }
        } else if since < WINDOW && !self.all_spoke(r.t0, now) {
            return;
        }
        if r.busy {
            // It does not answer the word: it says so only when it is the best, never in doubt.
            if beaten {
                self.withdraw(now, out);
                out.push(Out::Quiet(Why::Elsewhere));
                return;
            }
            if self.others(now) > 0 {
                self.say(r, Kind::Won, now, out);
            }
            self.round = None;
            out.push(Out::Quiet(Why::Busy));
            return;
        }
        if let Some(r) = &mut self.round {
            r.answered = Some(now);
        }
        out.push(Out::Answer { late: beaten });
    }

    /// Nobody is left to wait for (also when there is nobody, or no way to hear them).
    fn all_spoke(&self, t0: Instant, now: Instant) -> bool {
        !self.link
            || self
                .peers
                .present(now)
                .all(|p| p.said.as_ref().is_some_and(|s| s.about(t0)))
    }
}
