// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! House commands for later ("at eight set the blind to 20%"): the brain's side with Home
//! Assistant of the automations of later.rs.
//!
//! - Everything is decided when it is asked. The command goes through the gates of
//!   `home_control` ([`Brain::sort_out`]): what is never done by voice is not done later either,
//!   what takes a yes, or the PIN of the room lock, takes it now, with the day and the time in
//!   the question. Nothing is asked when its time comes, and Home Assistant carries it out with
//!   every device of ours switched off. A permission given holds: the room lock turned on
//!   afterwards does not take it back (the command is in the list, and can be cancelled).
//! - The list is one for the house: every automation with our id ([`later::is_our_id`]),
//!   whichever device made it. By voice, taking some away is always one question that says which
//!   and when ([`Brain::cancel_planned`]): the model may have picked the one at seven for "the
//!   blind at ten", and only the user can tell. With the room lock on, one that is not wholly about
//!   the room's devices makes it the question with the PIN. One changed by hand into something else
//!   is shown by its name and never touched.
//! - Home Assistant's "ok" to a new automation proves nothing (it answers so also when it does
//!   not load `automations.yaml`): it is made when it is among the states, switched on. Until
//!   then its id is kept as half made, and whatever is left of it is deleted: the user was told
//!   that it was not set, so that it is looked for every minute until it is gone.
//! - A single command that ran is deleted by the first device that sees it: the one that made it
//!   looks right after its time ([`Brain::later_pass`]), any other when it reads the list. One
//!   that did not run stays in the list for a week, and the device that made it says so once.

mod automations;
mod said;
mod trouble;
use said::{asks_to_cancel, names_a_time};
pub(crate) use said::{is_number, is_time};
use std::collections::HashSet;
use std::sync::{LazyLock, MutexGuard, TryLockError};
use std::time::{Duration, Instant};
pub use trouble::{Trouble, Why};
use trouble::{gone, never, not_admin, starting, trouble, unreachable};

use serde_json::{Map, Value, json};

use super::{
    Brain, NEVER_NOTE, PIN_NOTE, Pass, Sorted, jobs, local_time_text, lock, note_asked, now,
    sanitize,
};
use crate::clock;
use crate::events::Change;
use crate::ha::{Entity, Ha, Rest};
use crate::house::{Action, Lang};
use crate::later::{self, Later, Repeat, Seen, Status, Timing, Unreadable};
use crate::llm::ToolSpec;
use crate::question::{Needs, State, Then};
use crate::safety::Gate;

/// Commands waiting in the whole house, whoever made them.
pub const MAX_WAITING: usize = 20;
/// A single command that did not run stays in the list this long (s).
const KEPT: i64 = 7 * 86_400;
/// With nothing due, the automations are looked at this often (s): one connection.
const LOOK_EVERY: i64 = 3600;
/// After a look at a Home Assistant that is away or still starting, and after the due time of a
/// command (it needs `later::GRACE`).
const LOOK_AGAIN: i64 = 300;
const LOOK_AFTER: i64 = later::GRACE + 10;
/// A new automation is among the states within this (Home Assistant 2026.12.3: about 40 ms).
const LOADED_WITHIN: Duration = Duration::from_secs(5);
/// One request to Home Assistant. The tool has 30 s in all (Home Assistant's MCP client).
const ASK: Duration = Duration::from_secs(8);
/// A command waits this long for the one that is being made (a second or less, as a rule).
const TURN: Duration = Duration::from_secs(10);
/// Where the ids this device made are kept (`meta` in the database): `{"<id>": {"half": bool,
/// "told": seconds}}`; `half`: not known to be made, to be deleted; `told`: the due time last
/// said to be missed.
const MINE: &str = "later_mine";
const CONFIG: &str = "/api/config/automation/config/";

/// What the model is told when nobody said when.
pub(super) const NO_TIME_SAID: &str = "the user did not say a time: nothing was set. To do it now \
     call home_control; if the time is missing, ask for it";
/// What the model is told when nobody asked to take a command away.
const NOT_ASKED_OFF: &str = "the user did not ask to cancel or change one: nothing was cancelled. If \
     they may want it, ask them which one to cancel";

/// What the model is told in Home Assistant's text chat, where no device asks the question.
const NOT_FROM_CHAT: &str = "nothing was cancelled: a command for later goes only after the device has \
     asked the user which one, and in the text chat it cannot ask. Tell the user to cancel it on the \
     device: by voice, or on the screen under More, Scheduled";

/// One of our automations, as the list has it.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    pub id: String,
    pub name: String,
    /// None: changed by hand (`edited`), or not readable.
    pub command: Option<Later>,
    pub edited: bool,
    pub status: Status,
    /// When it runs next, and when it was last due (seconds).
    pub next: Option<i64>,
    pub last: Option<i64>,
    /// With the room lock on: it is not wholly about this room.
    pub pin: bool,
    /// Its devices that Home Assistant does not have any more.
    pub missing: Vec<String>,
}

impl Planned {
    fn once(&self) -> bool {
        self.command
            .as_ref()
            .is_some_and(|c| matches!(c.timing, Timing::Once { .. }))
    }

    /// A single command that will not run any more, whether it did or not.
    fn over(&self) -> bool {
        self.once()
            && (self.status == Status::Done
                || (self.next.is_none()
                    && !matches!(self.status, Status::Waiting | Status::Running)))
    }

    /// It will do just this, at the same time or up to `apart` seconds from it.
    fn is(&self, group: &[Action], timing: &Timing, now: i64, apart: i64) -> bool {
        let Some(c) = &self.command else { return false };
        let mut ids: Vec<&str> = group.iter().map(|a| a.entity.entity_id.as_str()).collect();
        let mut theirs: Vec<&str> = c.entity_ids.iter().map(String::as_str).collect();
        ids.sort_unstable();
        theirs.sort_unstable();
        !self.over()
            && !matches!(self.status, Status::SwitchedOff | Status::Unknown)
            && ids == theirs
            && group
                .iter()
                .all(|a| a.service == c.service && a.data == c.data)
            && c.timing.repeat() == timing.repeat()
            && self
                .next
                .zip(timing.next(now, &zone))
                .is_some_and(|(a, b)| (a - b).abs() <= apart)
    }

    /// As `later.list` gives it to the body (control.rs).
    pub fn to_json(&self) -> Value {
        let c = self.command.as_ref();
        json!({
            "id": self.id,
            "name": self.name,
            "when": self.next,
            "last": self.last,
            "repeat": c.map(|c| c.timing.repeat().name()),
            "status": self.status.name(),
            "edited": self.edited,
            "pin": self.pin,
            "room": c.and_then(|c| c.room.as_deref()),
            "missing": self.missing,
        })
    }
}

/// Held from the count of the commands there are until the new ones are loaded: two asked for at
/// the same moment would both take the last place, or be the same one twice.
type Making<'a> = MutexGuard<'a, ()>;

/// One of our automations while it is read: its command (None: not readable now), its status.
type Found = (Seen, Result<Later, Option<Unreadable>>, Status);

/// Our automations in Home Assistant now.
struct Board {
    /// The user behind the token is an administrator.
    admin: bool,
    /// Home Assistant is up: what is not there is not there, not still to come.
    running: bool,
    /// Home Assistant's clock.
    now: i64,
    items: Vec<Planned>,
    /// The ids this device had made, all of them loaded, before this was read.
    mine: Vec<String>,
}

impl Board {
    /// Commands may be made: by this user, now.
    fn open(&self) -> Result<(), Trouble> {
        if !self.admin {
            return Err(not_admin());
        }
        if !self.running {
            return Err(starting());
        }
        Ok(())
    }

    /// There is room for this many more ([`MAX_WAITING`]).
    fn room_for(&self, new: usize) -> Result<(), Trouble> {
        let waiting = self.items.iter().filter(|p| !p.over()).count();
        if new == 0 || waiting + new <= MAX_WAITING {
            return Ok(());
        }
        Err(trouble(
            Why::Limit,
            format!(
                "nothing was set: {waiting} commands are already waiting in the house and the \
                 limit is {MAX_WAITING}: ask the user which one to cancel (list_jobs)"
            ),
        ))
    }

    /// The command `id`, if it is one to take away.
    fn to_cancel(&self, id: &str) -> Result<&Planned, Trouble> {
        if !self.admin && !self.items.is_empty() {
            return Err(not_admin());
        }
        let p = self.items.iter().find(|p| p.id == id);
        let p = p.ok_or_else(|| if self.running { gone() } else { starting() })?;
        if p.edited {
            return Err(trouble(
                Why::Edited,
                "nothing was done: somebody changed this one in Home Assistant, and it is changed \
                 or deleted only there (Settings, Automations)",
            ));
        }
        if p.command.is_none() {
            return Err(unreachable(
                "nothing was done: Home Assistant does not say what this command is",
            ));
        }
        Ok(p)
    }

    /// An empty list says something only when Home Assistant is up.
    fn known(self) -> Result<Board, Trouble> {
        if self.items.is_empty() && !self.running {
            return Err(starting());
        }
        Ok(self)
    }
}

/// Seconds east of UTC on this device's clock.
pub(super) fn zone(t: i64) -> i64 {
    clock::local(t).offset
}

/// The actions that are one automation: one kind of device, one service, the same data.
fn groups(actions: &[Action]) -> Vec<Vec<Action>> {
    let mut out: Vec<Vec<Action>> = Vec::new();
    for a in actions {
        let same = out.iter_mut().find(|g| {
            g.first().is_some_and(|b| {
                b.entity.domain() == a.entity.domain() && b.service == a.service && b.data == a.data
            })
        });
        match same {
            Some(g) => g.push(a.clone()),
            None => out.push(vec![a.clone()]),
        }
    }
    out
}

/// The tool, as MCP lists it.
pub(super) fn spec() -> ToolSpec {
    ToolSpec {
        name: "home_later",
        description: "Do something on a device of the house LATER, at a time or after a while, once \
                      or repeating: 'alle 8 metti la tapparella della camera al 20%', 'tra mezz'ora \
                      spegni la luce', 'every weekday at 7 open the blinds'. Same arguments as \
                      home_control (a device they named ALWAYS in entity_id, also in place_words), plus when and repeat. NOT for now \
                      (home_control), NOT to be reminded of something (schedule), NOT to ring (timer, \
                      alarm). It cannot wait for something to happen (sunset, somebody coming home, a \
                      temperature): say so. Only an exact result: turn_on, turn_off, a position, a \
                      temperature; no toggle, no 'by 30% more', since nobody knows the state at that \
                      time. The rules are home_control's, applied now. If the result has asked, say \
                      nothing: the question, with day and time, is on the screen and the device hears the answer. If it has scheduled, \
                      say back what, the day and the time (in_words). One call for one time; to change \
                      one, a new call, then cancel_job for the old one. list_jobs shows them.",
        parameters: json!({"type": "object", "properties": {
            "entity_id": {"type": "string", "description": super::ENTITY_ID},
            "entity_ids": {"type": "array", "items": {"type": "string"}, "description": "several devices at once"},
            "place_words": {"type": "string", "description": super::PLACE_WORDS},
            "area": {"type": "string", "description": super::AREA},
            "except": {"type": "array", "items": {"type": "string"}, "description": super::EXCEPT},
            "domain": {"type": "string", "description": "light, switch, cover… when no entity_id is given (default light)"},
            "service": {"type": "string", "description": "as in home_control: turn_off, open_cover, set_cover_position…"},
            "data": super::data_fields(),
            "when": {"type": "string", "description": "RFC 3339 on this home's clock, e.g. 2026-11-05T18:00:00+01:00, worked out from 'Now' in your context: with a day or a repeat the hour as the user said it ('domani alle 8' = 08:00, 'alle 8 di sera' = 20:00); with neither, and no morning or evening ('alle otto'), the next time that hour comes: at 18:00 it is 20:00 today, at 21:00 08:00 tomorrow; in doubt, say in the answer which you took. With repeat: the first time"},
            "repeat": {"type": "string", "enum": ["once", "daily", "weekly", "weekdays", "weekend"],
                "description": "once (default); daily; weekly (the weekday of when); weekdays (Monday to Friday: 'ogni giorno feriale', 'every weekday' is NOT daily); weekend (Saturday and Sunday). Nothing else: for other days, one weekly call each"},
            "repeat_words": {"type": "string", "description": "with any repeat but once: the user's exact words for how often ('ogni giorno feriale', 'every Monday')"}
        }, "required": ["service", "when", "place_words"]}),
    }
}

/// A number that differs between two commands made in the same millisecond, here or on another
/// device: the standard library's own random keys.
fn any_number() -> u32 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish() as u32
}

/// What Home Assistant answered to a request it did not carry out.
fn refused(r: &Rest) -> Trouble {
    match r.status {
        401 | 403 => not_admin(),
        s if s >= 500 => unreachable(format!("Home Assistant: {}", sanitize(&r.message(), 200))),
        _ => trouble(
            Why::Refused,
            format!("Home Assistant refused it: {}", sanitize(&r.message(), 200)),
        ),
    }
}

impl Brain {
    /// Whether the user's sentence (or one it goes on from) says when.
    pub(super) fn asked_for_later(&self) -> bool {
        !self.has_words()
            || self.asked_in_turn(|t| {
                names_a_time(&t.text) || t.before.iter().any(|s| names_a_time(s))
            })
    }

    /// The same for taking one away, or changing it; or a yes to what the agent asked; or
    /// anything but a no when that was "shall I cancel it?": the device's own question comes
    /// after it.
    fn asked_to_cancel(&self) -> bool {
        !self.has_words()
            || self.asked_in_turn(|t| {
                asks_to_cancel(&t.text)
                    || t.before.iter().any(|s| asks_to_cancel(s))
                    || (!t.before.is_empty()
                        && self.answer_words(false).classify(&t.text) == Some(true))
                    || (t
                        .talk
                        .first()
                        .is_some_and(|(his, s)| *his && s.contains('?') && asks_to_cancel(s))
                        && self.answer_words(false).classify(&t.text) != Some(false))
            })
    }

    /// The language spoken here has its words above: in another there is nothing to judge by.
    fn has_words(&self) -> bool {
        let code = self.language();
        ["it", "en", "nl", "de"].contains(&code.split(['-', '_']).next().unwrap_or(""))
    }

    /// `home_later`: the plan and the gates of `home_control`, on the devices as they are in
    /// Home Assistant this moment (nobody looks again when the time comes). What may be done at
    /// once is made now; what needs a yes, or the PIN, is one question that says the day and the
    /// time. Whatever would stop it (not an administrator, another time zone, too many) is told
    /// before asking. The result always has scheduled, asked, refused, failed.
    pub(super) fn home_later(&self, args: &Value) -> Result<Value, String> {
        self.set_later(args).map_err(|e| {
            log::info!(event = "brain_later", why = e.why.code(); "command for later: {}", e.text);
            e.text
        })
    }

    fn set_later(&self, args: &Value) -> Result<Value, Trouble> {
        let bad = |e: String| trouble(Why::Refused, e);
        let get = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").trim();
        let repeat = Repeat::parse(get("repeat"))
            .ok_or_else(|| bad("repeat: once, daily, weekly, weekdays or weekend".into()))?;
        if get("when").is_empty() {
            return Err(bad(
                "when: the time is missing: ask the user, never invent one".into(),
            ));
        }
        let ha = self
            .ha()
            .ok_or_else(|| unreachable("Home Assistant is not configured"))?;
        if repeat != Repeat::Once
            && let Some(said) = self.heard_now()
        {
            let quote = get("repeat_words");
            said.repeats(repeat == Repeat::Daily, quote, self.has_words())
                .map_err(bad)?;
        }
        let home = self.home(true).map_err(|e| self.why_not_exposed(ha, e))?;
        let actions = self.aimed(&home, args).map_err(bad)?;
        let Sorted {
            allow,
            confirm,
            never,
            needs,
        } = self.sort_out(actions);
        let refused: Vec<String> = never.iter().map(|a| a.entity.full_name()).collect();
        let mut r = json!({"scheduled": [], "asked": null, "refused": refused, "failed": []});
        if !refused.is_empty() {
            log::info!(event = "brain_gate", gate = "never", devices = refused.len(); "command for later refused");
            r["note"] = json!(NEVER_NOTE);
        }
        if allow.is_empty() && confirm.is_empty() {
            return Ok(r);
        }

        // Who, how many, when: all before the question.
        let making = self.making()?;
        let board = self.look_as(ha, Some(&making))?;
        board.open()?;
        let first = later::first_time(get("when"), repeat, board.now, &zone).map_err(bad)?;
        let theirs = self.their_zone(ha, first.at, repeat)?;
        let timing = Timing::new(first.at, repeat, board.now, &zone, theirs).map_err(|e| {
            let why = if theirs != zone(first.at) {
                Why::TimeZone
            } else {
                Why::Refused
            };
            trouble(why, e)
        })?;
        let room = self.own_room();
        for g in groups(&allow).iter().chain(&groups(&confirm)) {
            later::check(&self.command(g, timing, &room)).map_err(bad)?;
        }
        let then = Then::Schedule(timing);
        if !confirm.is_empty()
            && let Some(known) = self.known_question(&confirm, needs, &then)
        {
            for (k, v) in known.as_object().into_iter().flatten() {
                r[k] = v.clone();
            }
            return Ok(r);
        }
        let lang = Lang::of(&self.language());
        let in_words = |t: &Timing| crate::house::when_text(t, board.now, &zone, lang);
        let words = in_words(&timing);
        let entry = |id: &str, name: &str, t: &Timing| {
            json!({"id": id, "what": name, "in_words": in_words(t), "repeat": repeat.name(),
                "when": t.next(board.now, &zone).map(local_time_text)})
        };
        // The same command twice (the model calls again, or somebody else asked for it): one.
        // Not one that is about to be deleted.
        let half = self.half_made();
        let apart = self.answered().map_or(0, |_| later::NEAR);
        let mut scheduled = Vec::new();
        let mut new = |g: &Vec<Action>| {
            let there = board
                .items
                .iter()
                .find(|p| p.is(g, &timing, board.now, apart) && !half.contains(&p.id));
            if let Some(p) = there {
                let theirs = p.command.as_ref().map_or(timing, |c| c.timing);
                let mut e = entry(&p.id, &p.name, &theirs);
                e["already"] = json!("it was set before: nothing new was made");
                scheduled.push(e);
            }
            there.is_none()
        };
        let allow: Vec<Vec<Action>> = groups(&allow).into_iter().filter(&mut new).collect();
        let confirm: Vec<Vec<Action>> = groups(&confirm).into_iter().filter(&mut new).collect();
        let new = allow.len() + confirm.len();
        let confirm = confirm.concat();
        board.room_for(new)?;

        if first.moved {
            let note = "that time had already passed today: it is for the day in in_words, or in \
                        the question; say the day";
            r["time_note"] = json!(note);
        }
        let mut failed = Vec::new();
        for g in &allow {
            let c = self.command(g, timing, &room);
            match self.make(ha, &c, g, Pass::Asked, board.now, &making) {
                Ok(()) => scheduled.push(entry(&c.id, &self.shown_name(&c.name), &timing)),
                Err(e) => failed.push(format!("{}: {}", self.shown_name(&c.name), e.text)),
            }
        }
        log::info!(event = "brain_later", set = scheduled.len(), failed = failed.len(), asked = confirm.len(), refused = never.len(), repeat = repeat.name(); "command for later");
        r["scheduled"] = json!(scheduled);
        r["failed"] = json!(failed);
        if !confirm.is_empty() {
            let text = match needs {
                Needs::Yes => crate::house::later_question(&confirm, &words, lang),
                Needs::Pin => crate::house::later_pin_text(&confirm, &words, lang),
            };
            let asked = self.ask_then(confirm, needs, then, text, Vec::new());
            note_asked(&mut r, asked, needs);
        }
        Ok(r)
    }

    /// Why the exposed devices could not be read: Home Assistant tells them to administrators
    /// only, and to anybody else says no more than "Unauthorized".
    fn why_not_exposed(&self, ha: &Ha, e: String) -> Trouble {
        match ha.call(json!({"type": "auth/current_user"}), ASK) {
            Ok(user) if user["is_admin"] == false => not_admin(),
            _ => unreachable(e),
        }
    }

    /// The question of a command for later was answered yes (or with its PIN): it is made, if
    /// it still may be and there is still room. The names of the devices whose command was not; why, the body hears in a
    /// `later` event.
    pub(super) fn later_answered(
        &self,
        ha: &Ha,
        exposed: Result<Vec<Entity>, String>,
        actions: &[Action],
        timing: Timing,
        pass: Pass,
    ) -> Vec<String> {
        let room = self.own_room();
        let groups = groups(actions);
        // Since the question others may have been made, here or from another device.
        let ready = self.making().and_then(|making| {
            let board = self.look_as(ha, Some(&making))?;
            board.open()?;
            board.room_for(groups.len())?;
            Ok((making, board.now))
        });
        let mut failed = Vec::new();
        for g in groups {
            // Its devices as they are now: exposed, not "never", in the room or with the PIN.
            let fresh: Result<Vec<Action>, Trouble> = match &exposed {
                // Not an administrator any more: `ready` says it better.
                Err(e) => Err((ready.as_ref().err().cloned()).unwrap_or_else(|| unreachable(e))),
                Ok(all) => g
                    .iter()
                    .map(|a| {
                        all.iter()
                            .find(|e| e.entity_id == a.entity.entity_id)
                            .map(|e| Action {
                                entity: e.clone(),
                                ..a.clone()
                            })
                            .ok_or_else(|| {
                                let id = &a.entity.entity_id;
                                trouble(Why::Gone, format!("{id} is not exposed any more"))
                            })
                    })
                    .collect(),
            };
            let c = self.command(&g, timing, &room);
            let made = fresh.and_then(|g| {
                let (making, now) = ready.as_ref().map_err(Clone::clone)?;
                self.make(ha, &c, &g, pass, *now, making)
            });
            if let Err(e) = made {
                log::warn!(event = "brain_later", why = e.why.code(); "{}: not made: {}", c.id, e.text);
                self.broadcast(&[crate::events::later(Change::NotSet {
                    name: &self.shown_name(&c.name),
                    why: e.why.code(),
                })]);
                failed.extend(g.iter().map(|a| a.entity.full_name()));
            }
        }
        failed
    }

    /// `list_jobs`: the reminders of this device and the commands for later of the house. Home
    /// Assistant out of reach, the reminders are there all the same, and why the rest is not.
    pub(super) fn planned(&self) -> Result<Value, String> {
        let reminders: Vec<Value> = jobs::pending(self.mem().db())
            .map_err(|e| e.to_string())?
            .iter()
            .map(|j| {
                let mut v = json!({"id": j.id.to_string(), "when": local_time_text(j.due_at),
                    "text": j.text, "repeat": j.repeat, "how": j.how});
                if !j.room.is_empty() {
                    v["room"] = json!(j.room);
                }
                v
            })
            .collect();
        let mut r = json!({"reminders": reminders, "commands": []});
        let Some(ha) = self.ha() else {
            return Ok(r);
        };
        match self.look(ha).and_then(Board::known) {
            Ok(b) => {
                let lang = Lang::of(&self.language());
                let commands: Vec<Value> = b
                    .items
                    .iter()
                    .map(|p| {
                        let mut v = json!({"id": p.id, "what": p.name, "status": p.status.name()});
                        if let Some(c) = &p.command {
                            v["repeat"] = json!(c.timing.repeat().name());
                            if p.next.is_some() {
                                v["in_words"] =
                                    json!(crate::house::when_text(&c.timing, b.now, &zone, lang));
                            }
                        }
                        if let Some(t) = p.next {
                            v["when"] = json!(local_time_text(t));
                        }
                        if let Some(t) = p
                            .last
                            .filter(|_| matches!(p.status, Status::Missed | Status::Failed))
                        {
                            v["was_due"] = json!(local_time_text(t));
                        }
                        if p.edited {
                            v["edited"] =
                                json!("changed in Home Assistant: to be changed or removed there");
                        }
                        if !p.missing.is_empty() {
                            v["devices_not_found"] = json!(p.missing);
                        }
                        v
                    })
                    .collect();
                r["commands"] = json!(commands);
            }
            Err(e) => {
                log::warn!(event = "brain_later", why = e.why.code(); "the commands for later: {}", e.text);
                r["commands"] = Value::Null;
                r["commands_error"] = json!(format!(
                    "the commands for later cannot be read now (say so): {}",
                    e.text
                ));
            }
        }
        Ok(r)
    }

    /// `cancel_job`: reminders (numbers) go at once; commands for later (their ids) after one
    /// question for all of them, which says which they are and when. The model picked them, and
    /// nothing here weighs its choice against the user's words: whoever hears the question can.
    /// With the room lock on, one that is not wholly about this room makes it the question with
    /// the PIN. No question, no cancelling: not in the text chat, where no device asks it.
    pub(super) fn cancel_planned(&self, args: &Value) -> Result<Value, String> {
        let text = |v: &Value| match v {
            Value::String(s) => s.trim().to_string(),
            other => other.to_string(),
        };
        let given = args.get("ids").or(args.get("id")).unwrap_or(&Value::Null);
        let mut ids: Vec<String> = match given {
            Value::Null => Vec::new(),
            Value::Array(all) => all.iter().map(text).collect(),
            one => vec![text(one)],
        };
        let mut seen = HashSet::new();
        ids.retain(|id| !id.is_empty() && seen.insert(id.clone()));
        if ids.is_empty() {
            return Err("ids: the ids to cancel, as list_jobs gives them".into());
        }
        let (reminders, commands): (Vec<String>, Vec<String>) =
            ids.into_iter().partition(|id| id.parse::<i64>().is_ok());
        if !commands.is_empty() {
            if self.heard_now().is_none() {
                return Err(NOT_FROM_CHAT.into());
            }
            // Asked in a turn before and answered with neither a yes nor a no: asked again, or
            // nobody would hear anything.
            let known = self.known(|q, turn| match &q.then {
                Then::Cancel(asked) => {
                    (q.state != State::Open || q.turn == Some(turn))
                        && commands.iter().all(|id| asked.iter().any(|c| c.id == *id))
                }
                _ => false,
            });
            if let Some(known) = known {
                return Ok(known);
            }
            if !self.asked_to_cancel() {
                return Err(NOT_ASKED_OFF.into());
            }
        }
        let mut failed = Vec::new();
        let lang = Lang::of(&self.language());
        let mut removed: Vec<(String, String)> = Vec::new();
        for id in &reminders {
            match self.cancel_reminder(id, lang) {
                Ok(r) => removed.push(r),
                Err(e) => failed.push(e),
            }
        }
        let mut r = json!({"cancelled": null});
        if !removed.is_empty() {
            let said = removed
                .iter()
                .map(|(t, w)| json!({"what": t, "in_words": w}));
            r["cancelled"] = said.collect();
            r["say"] = json!("say what was cancelled: its text and its time (in_words)");
        }
        let mut found: Vec<Later> = Vec::new();
        let mut items: Vec<(String, String)> = Vec::new();
        let mut changed: Vec<String> = Vec::new();
        let mut needs = Needs::Yes;
        let board = (!commands.is_empty()).then(|| {
            let ha = self.ha().ok_or("Home Assistant is not configured")?;
            self.look(ha).map_err(|e| e.text)
        });
        match board {
            Some(Err(e)) => failed.push(e),
            Some(Ok(b)) => {
                for id in &commands {
                    let (p, c) = match b.to_cancel(id) {
                        Ok(p) => (p, p.command.as_ref()),
                        Err(e) => {
                            if e.why == Why::Edited {
                                let name = b.items.iter().find(|p| p.id == *id).map(|p| &p.name);
                                changed.extend(name.cloned());
                            }
                            failed.push(format!("{id}: {}", e.text));
                            continue;
                        }
                    };
                    let when = c.filter(|_| p.next.is_some()).map_or(String::new(), |c| {
                        crate::house::when_text(&c.timing, b.now, &zone, lang)
                    });
                    if p.pin {
                        needs = Needs::Pin;
                    }
                    items.push((p.name.clone(), when));
                    found.extend(c.cloned());
                }
            }
            None => {}
        }
        // One that nobody hears named may be one too many.
        let most = crate::house::most_to_cancel(needs == Needs::Pin);
        if found.len() > most {
            failed.push(format!(
                "none of these {} commands was cancelled: the device names each one in its question, \
                 at most {most} at a time. Tell the user, and ask which to cancel first; or they cancel \
                 them on the screen, under More, Scheduled",
                found.len()
            ));
            found.clear();
        }
        if !failed.is_empty() {
            r["failed"] = json!(failed);
        }
        if !found.is_empty() {
            let mut text = match needs {
                Needs::Yes => crate::house::cancel_question(&items, lang),
                Needs::Pin => crate::house::cancel_pin_text(&items, lang),
            };
            // From here on the user hears the device, not the model.
            if !removed.is_empty() {
                text = format!("{} {text}", crate::house::reminders_gone(&removed, lang));
            }
            let names = (items.iter())
                .map(|(name, when)| crate::house::cancel_name(name, when, lang))
                .collect();
            let asked = self.ask_then(Vec::new(), needs, Then::Cancel(found), text, names);
            for name in &changed {
                self.not_cancelled(name, Why::Edited);
            }
            if removed.is_empty() {
                asked.as_ref().map_err(Clone::clone)?;
            }
            note_asked(&mut r, asked, needs);
        } else if removed.is_empty() {
            return Err(failed.join("; "));
        }
        Ok(r)
    }

    /// Takes the reminder `id` away: its text, and when it was for.
    fn cancel_reminder(&self, id: &str, lang: Lang) -> Result<(String, String), String> {
        let n = id.parse().map_err(|_| format!("no reminder {id}"))?;
        let m = self.mem();
        let j = jobs::get(m.db(), n).map_err(|e| e.to_string())?;
        let gone = jobs::cancel(m.db(), n).map_err(|e| e.to_string())?;
        let j = j
            .filter(|_| gone == 1)
            .ok_or_else(|| format!("no reminder {n} to cancel"))?;
        let repeat = Repeat::parse(&j.repeat).unwrap_or(Repeat::Once);
        // As if it had just been asked for: one already delivered has a time too.
        let before = j.due_at - 3600;
        let when = Timing::new(j.due_at, repeat, before, &zone, zone(j.due_at)).map_or_else(
            |_| local_time_text(j.due_at),
            |t| crate::house::when_text(&t, now(), &zone, lang),
        );
        Ok((j.text, when))
    }

    fn not_cancelled(&self, name: &str, why: Why) {
        self.broadcast(&[crate::events::later(Change::NotCancelled {
            name,
            why: why.code(),
        })]);
    }

    /// The question whether to take `commands` away was answered yes (or with its PIN): those
    /// that are still what it said go. The names (`names`: theirs, in the question) of the others;
    /// why, the body hears in a `later` event for each.
    pub(super) fn cancel_answered(
        &self,
        commands: &[Later],
        names: &[String],
        pass: Pass,
    ) -> Vec<String> {
        let ha = self
            .ha()
            .ok_or_else(|| unreachable("Home Assistant is not configured"));
        let now = ha.and_then(|ha| Ok((ha, self.look(ha)?)));
        let mut failed = Vec::new();
        for (c, name) in commands.iter().zip(names) {
            let done = now.as_ref().map_err(Clone::clone).and_then(|(ha, b)| {
                let p = b.to_cancel(&c.id)?;
                if p.command.as_ref() != Some(c) {
                    return Err(trouble(Why::Edited, "it was changed after the question"));
                }
                if p.pin && pass != Pass::Pin {
                    return Err(trouble(Why::Pin, PIN_NOTE));
                }
                self.cancel(ha, p)
            });
            if let Err(e) = done {
                log::warn!(event = "brain_later", why = e.why.code(); "{}: not cancelled: {}", c.id, e.text);
                self.not_cancelled(&self.shown_name(&c.name), e.why);
                failed.push(name.clone());
            }
        }
        failed
    }

    /// `later.list`: the commands for later of the whole house, the next one first. An error for
    /// a user who may not make them, also when there are none: the page says what is missing.
    pub fn later_list(&self) -> Result<Vec<Planned>, Trouble> {
        let ha = self
            .ha()
            .ok_or_else(|| unreachable("Home Assistant is not configured"))?;
        let board = self.look(ha)?;
        if !board.admin {
            return Err(not_admin());
        }
        board.known().map(|b| b.items)
    }

    /// `later.cancel`: takes away the command `id`. With the room lock on, one that is not wholly
    /// about this room only after the PIN (`unlocked`: the body checked it).
    pub fn later_cancel(&self, id: &str, unlocked: bool) -> Result<(), Trouble> {
        let (ha, p) = self.find(id)?;
        if p.pin && !unlocked {
            log::info!(event = "brain_gate", gate = "pin"; "{id}: cancelling it needs the PIN");
            return Err(trouble(Why::Pin, PIN_NOTE));
        }
        self.cancel(ha, &p)
    }

    /// The command `id`, as it is now, if it is one to take away.
    fn find(&self, id: &str) -> Result<(&Ha, Planned), Trouble> {
        if !later::is_our_id(id) {
            return Err(gone());
        }
        let ha = self
            .ha()
            .ok_or_else(|| unreachable("Home Assistant is not configured"))?;
        let p = self.look(ha)?.to_cancel(id)?.clone();
        Ok((ha, p))
    }

    fn cancel(&self, ha: &Ha, p: &Planned) -> Result<(), Trouble> {
        if !self.delete(ha, &p.id)? {
            return Err(trouble(
                Why::Gone,
                "it was not there any more: it ran, or was cancelled already",
            ));
        }
        self.mine(|m| m.remove(&p.id));
        log::info!(event = "brain_later"; "{} cancelled", p.id);
        self.broadcast(&[crate::events::later(Change::Cancelled {
            id: &p.id,
            name: &p.name,
        })]);
        Ok(())
    }

    /// Looks at the commands for later when it is time to: just after one was due, else once an
    /// hour, and soon after the body (re)connects; every minute while there is one half made to
    /// delete. Finished ones are deleted, the ones this device made that did not run are told
    /// (`later` events). Called once a minute from main; nothing is asked of Home Assistant in
    /// between.
    pub fn later_pass(&self) {
        let Some(ha) = self.ha().filter(|h| h.has_token()) else {
            return;
        };
        let at = self.now_ms() / 1000;
        {
            let mut next = lock(&self.later_look_at);
            // Further than any look is ever set: the clock was put back.
            if at < *next && *next - at <= LOOK_EVERY {
                return;
            }
            *next = at + LOOK_EVERY;
        }
        let soon = match self.look(ha) {
            Ok(b) => !b.running,
            Err(e) => {
                log::debug!("commands for later: {}", e.text);
                e.why == Why::Unreachable
            }
        };
        if !self.half_made().is_empty() {
            self.look_before(at);
        } else if soon {
            self.look_before(at + LOOK_AGAIN);
        }
    }

    fn look_before(&self, at: i64) {
        let mut next = lock(&self.later_look_at);
        *next = at.min(*next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_that_says_when() {
        for yes in [
            "alle 8 metti la tapparella al 20%",
            "alle otto metti giù la tapparella",
            "tra mezz'ora spegni la luce",
            "all'una spegni tutto",
            "spegni la luce più tardi",
            "ogni mattina alza la tapparella",
            "Turn the light off at eleven",
            "Close the blinds tomorrow",
            "open it in half an hour",
            "at one turn off the fan",
            "Doe om acht uur het rolluik dicht",
            "zet de lamp straks uit",
            "Schalte das Licht um elf aus",
            "Mach den Rollladen übermorgen auf",
            // The hour in other ways.
            "spegni la luce verso le 8 di sera",
            "domattina alza la tapparella",
            "tra un’ora spegni la luce",
            "accendi la ventola per un'ora",
            "fra un quarto d'ora chiudi",
            "chiudi le tapparelle ogni sera",
            "spegnila dopo",
            "metti il riscaldamento a 21 gradi alle 7",
            "20:30 luce spenta",
            "turn on the lamp at 8pm",
            "lamp off by eight",
            "turn it off in ten",
            "doe de lamp uit om 20u30",
            "at half past ten close the blinds",
            "set the lamp to 20% at 8",
            "every night turn off the lights",
            "Doe het licht om half acht uit",
            "elke avond de rolluiken dicht",
            "Mach das Licht um halb acht aus",
            "jeden Abend die Rollläden zu",
            "am Abend das Licht an",
            "viertel nach acht das Licht aus",
            // The answer to "when?".
            "alle otto",
            "otto e mezza",
            "le 8 e 30",
            "eight",
            "half past eight",
            "halb neun",
            "half negen",
        ] {
            assert!(names_a_time(yes), "{yes}");
        }
        for no in [
            "",
            "spegni la luce",
            "spegni ora la luce della camera",
            "accendi una luce colorata",
            "turn off one of the lights",
            "close the blind in the kitchen",
            "doe het licht uit in de keuken",
            "mach das Licht in der Küche aus",
            // A number is not a time.
            "metti la luce del soggiorno al 20%",
            "metti la tapparella al venti per cento",
            "accendi due luci",
            "accendi le 2 luci del bagno",
            "metti il riscaldamento a 21 gradi",
            "set the light to 20 percent",
            "put the blind at 20%",
            "set the heating at 21 degrees",
            "turn on the two lamps",
            "zet de lamp op 20 procent",
            "zet de verwarming op 21 graden",
            "Stell die Heizung auf 21 Grad",
            "Dimm das Licht auf 20%",
            "schalte zwei Lampen ein",
            // Nor are these words, by themselves.
            "spegni le luci della zona giorno e della zona notte",
            "spegni ogni luce",
            "accendi la luce tra il divano e la finestra",
            "metti la tapparella a mezza altezza",
            "turn on the night light",
            "turn off every light",
            "open the blind half way",
            "turn off the lights all over the house",
            "elke lamp uit",
            "jede Lampe aus",
        ] {
            assert!(!names_a_time(no), "{no}");
        }
    }

    #[test]
    fn a_sentence_that_cancels() {
        for yes in [
            "Annulla quello delle 8",
            "togli il comando della tapparella",
            "non chiudere più le tapparelle la sera",
            "sposta la tapparella alle nove",
            "anzi, alle nove",
            "Cancel the light tomorrow",
            "don't close the blinds tonight",
            "make it nine",
            "move the blind to nine",
            "Annuleer het licht van morgen",
            "Laat maar, het rolluik hoeft niet dicht",
            "Sag den Rollladen um acht ab.",
            "Lösch das von acht Uhr",
            "Doch lieber um neun",
        ] {
            assert!(asks_to_cancel(yes), "{yes}");
        }
        for no in [
            "Che comandi ho in programma?",
            "cosa c'è in programma domani?",
            "a che ora si chiudono le tapparelle?",
            "What is scheduled?",
            "what will you do at eight?",
            "Wat staat er gepland voor morgen?",
            "Was ist für heute geplant?",
            "Sag mir, was ab acht geplant ist",
        ] {
            assert!(!asks_to_cancel(no), "{no}");
        }
    }

    #[test]
    fn one_automation_for_what_is_alike() {
        let a = |id: &str, service: &str, data: Value| Action {
            entity: Entity {
                entity_id: id.into(),
                name: id.into(),
                device: String::new(),
                area: String::new(),
                area_id: String::new(),
                state: "on".into(),
                device_class: String::new(),
                attributes: json!({}),
                members: Vec::new(),
                reach: Vec::new(),
                holds: Vec::new(),
            },
            service: service.into(),
            data,
        };
        let g = groups(&[
            a("light.a", "turn_off", json!({})),
            a("switch.b", "turn_off", json!({})),
            a("light.c", "turn_off", json!({})),
            a("light.d", "turn_on", json!({})),
            a("light.e", "turn_on", json!({"brightness_pct": 20})),
        ]);
        let ids: Vec<Vec<&str>> = g
            .iter()
            .map(|g| g.iter().map(|a| a.entity.entity_id.as_str()).collect())
            .collect();
        assert_eq!(
            ids,
            [
                vec!["light.a", "light.c"],
                vec!["switch.b"],
                vec!["light.d"],
                vec!["light.e"]
            ]
        );
    }

    #[test]
    fn two_salts_differ() {
        assert_ne!((any_number(), any_number()), (any_number(), any_number()));
    }
}
