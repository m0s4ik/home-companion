// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Reminders for another room: [`Reminders`], pure as [`super::Bells`] and with the same [`Do`].
//! A reminder stays in the brain of the device where it was asked for, its owner; when it is due:
//!
//! ```text
//! owner     remind ────────► shown, with its chime      the other room
//!                  ◄──────── remind_shown
//!           …none in time: it is shown by the owner, and ring_over ──► closes a late one
//!                  ◄──────── stop     its OK ("later": in ten minutes)
//!           ring_over ─────► done: closed wherever it is still shown
//! ```
//!
//! The owner asks again now and then until it is done: a room that started again shows it again,
//! and one whose `stop` was lost says it again. Home Assistant may keep every signal: the words
//! are only in the first `remind` and its two retries, and for a room that answers `remind_what`. A room that showed
//! it may be away for a while ([`MISSES`]) before the owner takes it back; what was given up is
//! remembered, and closed there as soon as that room is heard.

use super::bells::{Around, Calls, FAR_MAX, signal};
use super::*;

/// The other room shows it within this long, else it is shown here.
const ANSWERS: Duration = Duration::from_secs(5);
const ASK_AGAIN: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(4)];
/// Whether it is still there is asked this often in its first minutes, then more rarely.
const STILL: Duration = Duration::from_secs(60);
const STILL_FOR: Duration = Duration::from_secs(300);
const STILL_LATER: Duration = Duration::from_secs(300);
/// A room that showed it may miss so many of those, a [`STILL`] apart (it starts again, its
/// network is away), before it is shown here: two at once are worse than one that waits.
const MISSES: usize = 5;
/// The words of a reminder in a signal.
pub const WORDS: usize = 200;

/// A reminder of this device that another room shows.
struct Away {
    job: i64,
    call: String,
    to: Vec<String>,
    text: String,
    due: i64,
    since: Instant,
    /// When it was last asked for, and how often since then without an answer.
    asked: Instant,
    again: usize,
    /// The last time the room said that it shows it.
    shown: Option<Instant>,
    /// How many times in a row it did not, and whether the next is still to come.
    missed: usize,
    rests: bool,
}

impl Away {
    fn waits(&self) -> bool {
        !self.rests && self.shown.is_none_or(|t| t < self.asked)
    }

    fn next(&self) -> Instant {
        if self.waits() {
            return self.asked + ASK_AGAIN.get(self.again).copied().unwrap_or(ANSWERS);
        }
        let young = self.asked.saturating_duration_since(self.since) < STILL_FOR;
        self.asked
            + if young || self.rests {
                STILL
            } else {
                STILL_LATER
            }
    }

    fn signal(&self, unix: i64, words: bool) -> Do {
        Do::Signal {
            kind: "remind",
            call: self.call.clone(),
            to: self.to.clone(),
            why: "",
            // How long ago it was due.
            seconds: unix.saturating_sub(self.due).max(0) as u64,
            text: match words {
                true => self.text.clone(),
                false => String::new(),
            },
        }
    }
}

/// A reminder that this device took back, by its call: the satellites not heard since then.
#[derive(Clone)]
struct Back {
    job: i64,
    to: Vec<String>,
    owed: Vec<String>,
}

/// What became of a reminder that another device had shown here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fate {
    Shown,
    Done {
        later: bool,
    },
    /// Its owner closed it, or has it itself.
    Over,
}

/// See the module.
#[derive(Default)]
pub struct Reminders {
    away: Vec<Away>,
    back: Calls<Back>,
    /// By [`key`].
    here: Calls<Fate>,
}

/// A reminder shown here, for the screen: whose it is, and its call.
fn key(owner: &str, call: &str) -> String {
    format!("{owner} {call}")
}

fn done(owner: &str, call: &str, later: bool) -> Do {
    let Do::Signal { kind, call, to, .. } = signal("stop", call, vec![owner.to_string()]) else {
        unreachable!("a signal");
    };
    Do::Signal {
        kind,
        call,
        to,
        why: if later { "later" } else { "" },
        seconds: 0,
        text: String::new(),
    }
}

impl Reminders {
    /// The reminder `job` of this device's brain is due, for the room of these satellites. Said
    /// again by a brain that (re)connects, it changes nothing.
    pub fn remind(
        &mut self,
        job: i64,
        to: Vec<String>,
        text: &str,
        (due, unix): (i64, i64),
        now: Instant,
    ) -> Vec<Do> {
        if self.away.iter().any(|a| a.job == job) {
            return vec![];
        }
        let a = Away {
            job,
            // The same after a restart: the room knows it again.
            call: format!("reminder-{job}-{due}"),
            to,
            text: crate::feeds::clean_text(text, WORDS),
            due,
            since: now,
            asked: now,
            again: 0,
            shown: None,
            missed: 0,
            rests: false,
        };
        let out = vec![a.signal(unix, true)];
        self.away.push(a);
        out
    }

    /// `entity` is there again: what it may still show of ours is over.
    pub fn heard(&mut self, entity: &str) -> Vec<Do> {
        let mut out = vec![];
        for (call, b) in self.back.iter_mut() {
            if let Some(i) = b.owed.iter().position(|e| e == entity) {
                b.owed.remove(i);
                out.push(signal("ring_over", call, vec![entity.to_string()]));
            }
        }
        out
    }

    /// A signal about reminders: None when it is not (`stop` and `ring_over` are also the bells').
    pub fn signal(&mut self, s: &Signal, is: &Around, unix: i64, now: Instant) -> Option<Vec<Do>> {
        let ours = (self.away.iter()).position(|a| a.call == s.call && a.to.contains(&s.from));
        let back = (self.back.get(&s.call)).filter(|b| b.to.contains(&s.from));
        let back = back.map(|b| b.job);
        let k = key(&s.from, &s.call);
        match s.kind.as_str() {
            "remind" | "remind_shown" | "remind_what" => {}
            "stop" if ours.is_some() || back.is_some() => {}
            "ring_over" if self.here.get(&k).is_some() => {}
            _ => return None,
        }
        if s.from == is.me || s.call.is_empty() || !s.to.iter().any(|t| t == is.me) {
            return Some(vec![]);
        }
        let Some(room) = is.room(&s.from) else {
            return Some(vec![Do::AskRooms]);
        };
        let shown = || signal("remind_shown", &s.call, vec![s.from.clone()]);
        Some(match s.kind.as_str() {
            "remind" => match self.here.get(&k) {
                Some(Fate::Shown) => vec![shown()],
                Some(Fate::Done { later }) => vec![done(&s.from, &s.call, *later)],
                Some(Fate::Over) => vec![],
                None if self.shown_here() >= FAR_MAX => vec![],
                // This device has started again: its words, please.
                None if s.text.is_empty() => {
                    vec![signal("remind_what", &s.call, vec![s.from.clone()])]
                }
                None => {
                    let show = Do::Show {
                        key: k.clone(),
                        room: room.name.clone(),
                        text: s.text.clone(),
                        ago: s.seconds,
                    };
                    self.here.put(k, Fate::Shown);
                    vec![show, shown()]
                }
            },
            "remind_shown" => match ours {
                Some(i) => {
                    let a = &mut self.away[i];
                    (a.shown, a.again) = (Some(now), 0);
                    (a.missed, a.rests) = (0, false);
                    vec![]
                }
                // Too late, or done meanwhile.
                None => vec![signal("ring_over", &s.call, vec![s.from.clone()])],
            },
            "remind_what" => match ours {
                Some(i) => {
                    let Do::Signal {
                        kind,
                        call,
                        why,
                        seconds,
                        text,
                        ..
                    } = self.away[i].signal(unix, true)
                    else {
                        unreachable!("a signal");
                    };
                    let to = vec![s.from.clone()];
                    vec![Do::Signal {
                        kind,
                        call,
                        to,
                        why,
                        seconds,
                        text,
                    }]
                }
                None => vec![],
            },
            "stop" => {
                let later = s.why == "later";
                let (job, to) = match ours {
                    Some(i) => {
                        let a = self.away.remove(i);
                        (a.job, a.to)
                    }
                    // It was shown there all the same: done for good.
                    None => (back?, self.back.take(&s.call)?.to),
                };
                vec![Do::Done { job, later }, signal("ring_over", &s.call, to)]
            }
            _ => {
                let on = self.here.get(&k) == Some(&Fate::Shown);
                self.here.put(k.clone(), Fate::Over);
                if on {
                    vec![Do::Hide { key: k }]
                } else {
                    vec![]
                }
            }
        })
    }

    fn shown_here(&self) -> usize {
        self.here.values().filter(|f| **f == Fate::Shown).count()
    }

    /// Its OK was touched on this screen, or "in ten minutes" (`later`).
    pub fn answered(&mut self, key: &str, later: bool) -> Vec<Do> {
        if self.here.get(key) != Some(&Fate::Shown) {
            return vec![];
        }
        self.here.put(key.to_string(), Fate::Done { later });
        match key.split_once(' ') {
            Some((owner, call)) => vec![done(owner, call, later)],
            None => vec![],
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.away.iter().map(Away::next).min()
    }

    pub fn tick(&mut self, unix: i64, now: Instant) -> Vec<Do> {
        let mut out = vec![];
        let mut i = 0;
        while i < self.away.len() {
            let a = &mut self.away[i];
            if now < a.next() {
                i += 1;
                continue;
            }
            let once = a.shown.is_some();
            if !a.waits() {
                (a.asked, a.again, a.rests) = (now, 0, false);
                out.push(a.signal(unix, false));
            } else if now < a.asked + ANSWERS {
                a.again += 1;
                out.push(a.signal(unix, !once));
            } else if once && a.missed + 1 < MISSES {
                a.missed += 1;
                a.rests = true;
            } else {
                let a = self.away.remove(i);
                out.push(Do::RemindHere { job: a.job });
                out.push(signal("ring_over", &a.call, a.to.clone()));
                let back = Back {
                    job: a.job,
                    owed: a.to.clone(),
                    to: a.to,
                };
                self.back.put(a.call, back);
                continue;
            }
            i += 1;
        }
        out
    }
}

#[cfg(test)]
mod tests;
