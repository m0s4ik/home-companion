// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The core's side of the timers for other rooms and of what rings there
//! ([`crate::intercom::Bells`]).

use super::*;
use crate::intercom::{Around, Bell, Button, Do, Peer, Shown, Signal, View};
use crate::timers::{Origin, Timer};

/// Somebody unknown speaks: the rooms are asked again at most this often.
const ROOMS_AGAIN: Duration = Duration::from_secs(20);

/// The words that only ask for silence: "thanks" and "pause" are for something else.
const BARE_STOP: [&str; 15] = [
    "stop", "enough", "silence", "quiet", "ferma", "basta", "silenzio", "zitto", "stopp", "genug",
    "ruhe", "stil", "stilte", "genoeg", "klaar",
];

fn bare_stop(heard: &str) -> bool {
    let w = heard.trim().trim_matches(|c: char| !c.is_alphanumeric());
    BARE_STOP.contains(&w.to_lowercase().as_str())
}

fn new_call() -> String {
    format!("{:016x}", crate::ha::ws::random_u64())
}

impl Core {
    /// The timers of other rooms that were not sure before the program started again.
    pub(super) fn bells_start(&mut self) {
        for (call, o) in self.d.timers.of_others().filter(|(_, o)| !o.sure) {
            (self.bells).unsure(call.to_string(), o.entity.clone(), Instant::now());
        }
    }

    /// What the device knows when a signal comes (`call`: the signal's).
    fn around<'a>(&'a self, me: &'a str, call: &str) -> Around<'a> {
        Around {
            me,
            rooms: self.rooms.as_deref().unwrap_or_default(),
            held: self.d.presence.held(),
            dnd: self.dnd(now_unix()),
            far: self.d.timers.of_others().count(),
            fell_back: self.d.timers.fell_back(call),
        }
    }

    pub(super) fn bells_signal(&mut self, s: &Signal, me: &str, now: Instant) {
        if me.is_empty() || !s.to.iter().any(|t| t == me) {
            return;
        }
        log::info!(event = "intercom_signal", kind = s.kind.as_str(), from = s.from.as_str(); "intercom: {} from {}", s.kind, s.from_name);
        let mut bells = std::mem::take(&mut self.bells);
        let out = bells.signal(s, self.around(me, &s.call), now);
        self.bells = bells;
        self.bells_do(out);
    }

    /// True: it was about a reminder.
    pub(super) fn reminder_signal(&mut self, s: &Signal, me: &str, now: Instant) -> bool {
        let mut reminders = std::mem::take(&mut self.reminders);
        let unix = now_unix() as i64;
        let out = reminders.signal(s, &self.around(me, &s.call), unix, now);
        // Not its own signals, which come back too.
        let late = match s.from == me {
            true => vec![],
            false => reminders.heard(&s.from),
        };
        self.reminders = reminders;
        self.bells_do(late);
        let Some(out) = out else { return false };
        log::info!(event = "intercom_signal", kind = s.kind.as_str(), from = s.from.as_str(); "intercom: {} from {}", s.kind, s.from_name);
        self.bells_do(out);
        true
    }

    /// The satellites of these rooms that were not there before: turned on again.
    pub(super) fn rooms_back(&mut self, rooms: &[Peer]) {
        let all = |r: &[Peer]| -> Vec<String> {
            r.iter().flat_map(|p| p.entities.iter().cloned()).collect()
        };
        let before = all(self.rooms.as_deref().unwrap_or_default());
        for e in all(rooms).iter().filter(|e| !before.contains(e)) {
            let out = self.reminders.heard(e);
            self.bells_do(out);
        }
    }

    /// The screen shows no card now, but for what was asked for from here.
    pub(super) fn bells_unseen(&mut self) {
        self.bells.unseen();
    }

    /// A due reminder of this device's brain, for another room.
    pub(super) fn remind_there(
        &mut self,
        job: i64,
        to: Vec<String>,
        text: &str,
        due: i64,
        now: Instant,
    ) {
        let me = self.d.intercom.as_ref().map(|l| l.me()).unwrap_or_default();
        log::info!(event = "far_reminder", id = job, to = to.len(); "reminder {job} is for another room");
        let out = if me.is_empty() || to.is_empty() || self.d.presence.held() {
            vec![Do::RemindHere { job }]
        } else {
            (self.reminders).remind(job, to, text, (due, now_unix() as i64), now)
        };
        self.bells_do(out);
    }

    /// The brain asks for a timer in another room.
    pub(super) fn bells_ask(
        &mut self,
        id: i64,
        to: Vec<String>,
        seconds: u64,
        name: Option<String>,
        now: Instant,
    ) {
        let me = self.d.intercom.as_ref().map(|l| l.me()).unwrap_or_default();
        log::info!(event = "far_timer", seconds = seconds, to = to.len(); "timer for another room: {seconds} s");
        // Nobody to ask, or no way to: it is this device's.
        if me.is_empty() || to.is_empty() || self.d.presence.held() {
            let call = new_call();
            self.bells_do(vec![
                Do::Here {
                    call,
                    seconds,
                    asked: seconds,
                    name,
                },
                Do::Told { id, there: false },
            ]);
            return;
        }
        let out = (self.bells).ask(id, new_call(), to, seconds, name, now);
        self.bells_do(out);
    }

    pub(super) fn bells_do(&mut self, what: Vec<Do>) {
        for d in what {
            match d {
                Do::Signal {
                    kind,
                    call,
                    to,
                    why,
                    seconds,
                    text,
                } => {
                    if let Some(l) = &self.d.intercom {
                        l.signal(serde_json::json!({"cmd": "intercom.signal", "kind": kind,
                            "call": call, "to": to, "why": why, "seconds": seconds,
                            "text": text}));
                    }
                }
                Do::Take {
                    call,
                    entity,
                    room,
                    seconds,
                    name,
                } => {
                    let origin = Origin {
                        entity,
                        room,
                        sure: false,
                    };
                    self.set_called(call, Some(origin), (seconds, seconds), name);
                }
                Do::Here {
                    call,
                    seconds,
                    asked,
                    name,
                } => self.set_called(call, None, (seconds, asked), name),
                Do::Told { id, there } => {
                    log::info!(event = "far_timer_set", there = there; "the timer for another room is {}", if there { "there" } else { "here" });
                    self.brain_send(crate::intercom::timer_result(id, there));
                }
                Do::Sure { call } => self.d.timers.sure(&call),
                Do::Drop { call } => {
                    let Some(id) = self.d.timers.of_call(&call).map(|t| t.id.clone()) else {
                        continue;
                    };
                    log::info!(event = "timer_cancelled", id = id.as_str(), by = "its room"; "timer {id}: the room that asked has it");
                    if self.ringing.contains(&id) {
                        self.silence_one(&id, "far");
                    } else {
                        self.d.timers.cancel(&id);
                        self.refresh_rows(true);
                    }
                }
                Do::Silence { id } => {
                    if self.ringing.contains(&id) && !self.d.timers.is_alarm(&id) {
                        log::info!(event = "far_stop", id = id.as_str(); "timer {id} stopped from another room");
                        self.silence_one(&id, "far");
                    }
                }
                Do::Show {
                    key,
                    room,
                    text,
                    ago,
                } => self.ui(UiCommand::FarReminder {
                    key,
                    room,
                    text,
                    ago,
                }),
                Do::Hide { key } => self.ui(UiCommand::FarReminderOver(key)),
                Do::RemindHere { job } => {
                    log::info!(event = "far_reminder_here", id = job; "reminder {job}: nobody there, it is here");
                    self.brain_send(serde_json::json!({"cmd": "job.here", "id": job}));
                }
                Do::Done { job, later } => {
                    log::info!(event = "far_reminder_done", id = job, later = later; "reminder {job} answered in its room");
                    self.brain_send(match later {
                        true => serde_json::json!({"cmd": "job.snooze", "id": job, "minutes": 10}),
                        false => serde_json::json!({"cmd": "job.ack", "id": job}),
                    });
                    self.ui(UiCommand::ReminderOver(job));
                }
                Do::AskRooms => {
                    let now = Instant::now();
                    let asked = self.unknown_spoke;
                    if asked.is_none_or(|t| now.saturating_duration_since(t) >= ROOMS_AGAIN)
                        && let Some(l) = &self.d.intercom
                    {
                        self.unknown_spoke = Some(now);
                        l.ask_rooms(true);
                    }
                }
            }
        }
    }

    fn set_called(
        &mut self,
        call: String,
        origin: Option<Origin>,
        (seconds, asked): (u64, u64),
        name: Option<String>,
    ) {
        let now = self.now();
        let id = self.d.timers.start_local(name, seconds, now);
        self.d.timers.is_of(&id, asked);
        let by = if origin.is_some() { "room" } else { "fallback" };
        if origin.is_none() {
            self.d.timers.falls_back(&call);
        }
        self.d.timers.comes_from(&id, Some(call), origin);
        log::info!(event = "timer_started", id = id.as_str(), seconds = seconds, by = by; "timer {id}: {seconds} s ({by})");
        self.refresh_rows(true);
    }

    /// As the screen shows it: one of another room says so.
    pub(super) fn timer_label(&self, t: &Timer) -> String {
        match t.room() {
            "" => t.label(),
            room if self.words.is_none() => format!("{} · {room}", t.label()),
            room => self.reflex_text("timer_from", &[("name", &t.label()), ("room", room)]),
        }
    }

    /// The other rooms hear what rings here, and what does no more; never an alarm.
    pub(super) fn bells_sync(&mut self) {
        let timers = &self.d.timers;
        self.bells.gone(|call| timers.of_call(call).is_some());
        if self.d.presence.held() || self.dnd_until.is_some() && self.dnd(now_unix()) {
            self.bells.hide();
        }
        let Some(rooms) = &self.rooms else { return };
        let bells: Vec<Bell> = (self.ringing.iter())
            .filter_map(|id| timers.get(id).filter(|t| !t.alarm))
            .map(|t| Bell {
                id: t.id.clone(),
                call: t.call.clone(),
                asked_by: t.origin.as_ref().map(|o| o.entity.clone()),
                name: t.name.clone().unwrap_or_default(),
            })
            .collect();
        let out = self.bells.ringing(bells, rooms, new_call);
        self.bells_do(out);
    }

    pub(super) fn bells_deadline(&self) -> Option<Instant> {
        (self.bells.deadline().into_iter())
            .chain(self.reminders.deadline())
            .min()
    }

    pub(super) fn bells_step(&mut self, now: Instant) {
        if self.bells_deadline().is_some_and(|d| now >= d) {
            let mut out = self.bells.tick(now);
            out.extend(self.reminders.tick(now_unix() as i64, now));
            self.bells_do(out);
            self.intercom_sync();
        }
    }

    /// The card of what rings elsewhere; not over a bell of this room.
    pub(super) fn bells_view(&self) -> Option<View> {
        self.bells.view().filter(|_| self.phase != Phase::Ringing)
    }

    pub(super) fn bells_button(&mut self, b: Button, now: Instant) {
        let out = self.bells.button(b, now);
        self.bells_do(out);
    }

    /// "Stop", and nothing else, with nothing that sounds here and the card of another room's
    /// bell on the screen: that one stops.
    pub(super) fn stop_far_bell(&mut self, heard: &str) -> bool {
        let shown = (self.intercom_shown.as_ref()).is_some_and(|v| {
            matches!(
                v.shown,
                Shown::FarBell {
                    stopping: false,
                    ..
                }
            )
        });
        let sounds = self.music_plays() || self.d.sounds.as_ref().is_some_and(|s| s.sounding());
        if !shown || sounds || !self.rang.is_empty() || self.noticing || !bare_stop(heard) {
            return false;
        }
        log::info!(event = "far_stop_said"; "\"{heard}\": the bell of the other room");
        self.bells_button(Button::No, Instant::now());
        true
    }
}
