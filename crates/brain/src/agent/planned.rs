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
//!   whichever device made it. With the room lock on, taking away one that is not wholly about
//!   the room's devices needs the PIN. One changed by hand into something else is shown by its
//!   name and never touched.
//! - Home Assistant's "ok" to a new automation proves nothing (it answers so also when it does
//!   not load `automations.yaml`): it is made when it is among the states, switched on. Until
//!   then its id is kept as half made, and whatever is left of it is deleted: the user was told
//!   that it was not set, so that it is looked for every minute until it is gone.
//! - A single command that ran is deleted by the first device that sees it: the one that made it
//!   looks right after its time ([`Brain::later_pass`]), any other when it reads the list. One
//!   that did not run stays in the list for a week, and the device that made it says so once.

use std::sync::{MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use super::{
    Brain, NEVER_NOTE, PIN_NOTE, Pass, Sorted, asked_json, jobs, local_time_text, lock, sanitize,
};
use crate::clock;
use crate::events::Change;
use crate::ha::{Entity, Ha, Rest};
use crate::house::{Action, Lang};
use crate::later::{self, Later, Repeat, Seen, Status, Timing, Unreadable};
use crate::llm::ToolSpec;
use crate::question::{Needs, SAY_NOTHING, Then};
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

/// Why a command for later was not made, read or taken away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The user behind the token may not make automations.
    NotAdmin,
    /// Home Assistant takes the automation and does not load it.
    NotLoaded,
    /// Home Assistant's time zone is another one.
    TimeZone,
    /// [`MAX_WAITING`].
    Limit,
    /// Its time went by before the answer.
    Past,
    /// The PIN of the room lock is needed.
    Pin,
    /// Never controlled by voice.
    Never,
    /// Changed by hand in Home Assistant.
    Edited,
    /// Not there: it ran, or somebody cancelled it; for a device, not exposed any more.
    Gone,
    /// Home Assistant said no.
    Refused,
    /// Home Assistant did not answer, or cannot be read.
    Unreachable,
}

impl Why {
    /// The `code` of an answer to the body, the `why` of its event: the body has the words.
    pub fn code(self) -> &'static str {
        match self {
            Why::NotAdmin => "not_admin",
            Why::NotLoaded => "not_loaded",
            Why::TimeZone => "time_zone",
            Why::Limit => "limit",
            Why::Past => "past",
            Why::Pin => "pin",
            Why::Never => "never",
            Why::Edited => "edited",
            Why::Gone => "gone",
            Why::Refused => "refused",
            Why::Unreachable => "unreachable",
        }
    }
}

/// [`Why`], with what the model reads (and says in the user's language).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble {
    pub why: Why,
    pub text: String,
}

fn trouble(why: Why, text: impl Into<String>) -> Trouble {
    Trouble {
        why,
        text: text.into(),
    }
}

fn not_admin() -> Trouble {
    trouble(
        Why::NotAdmin,
        "nothing was done: commands for later are automations of Home Assistant, and only an \
         administrator may make, read or delete them. This device is linked to Home Assistant with \
         a user who is not one: tell the user to link it again as an administrator",
    )
}

fn unreachable(e: impl std::fmt::Display) -> Trouble {
    trouble(Why::Unreachable, format!("{e}"))
}

fn starting() -> Trouble {
    unreachable("nothing was done: Home Assistant is still starting, in a minute it will answer")
}

fn never() -> Trouble {
    trouble(Why::Never, NEVER_NOTE)
}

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
                      spegni la luce', 'every weekday at 7 open the blinds', 'turn the heating to 18 \
                      at eleven tonight'. Same arguments as home_control, plus when and repeat. Home \
                      Assistant runs it at that time, also with this device off. NOT for now \
                      (home_control), NOT to be reminded of something (schedule), NOT to ring (timer, \
                      alarm). It cannot wait for something to happen (sunset, somebody coming home, a \
                      temperature): say so. Only an exact result: turn_on, turn_off, a position, a \
                      temperature; no toggle, no 'by 30% more', since nobody knows the state at that \
                      time. The rules are home_control's, applied now: locks, alarms, doors, gates and \
                      garage doors never. If the result has asked, say nothing: the question, with day \
                      and time, is on the screen and the device hears the answer. If it has scheduled, \
                      say back what, the day and the time (in_words). One call for one time; to change \
                      one, cancel_job and a new call. list_jobs shows them, cancel_job takes one away.",
        parameters: json!({"type": "object", "properties": {
            "entity_id": {"type": "string", "description": "the device's name as the user said it, or its entity id"},
            "entity_ids": {"type": "array", "items": {"type": "string"}, "description": "several devices at once"},
            "area": {"type": "string", "description": "every device of this area (with domain)"},
            "domain": {"type": "string", "description": "with area: light, switch, cover… (default light)"},
            "service": {"type": "string", "description": "as in home_control: turn_off, open_cover, set_cover_position…"},
            "data": {"type": "object", "description": "the service's fields, only those needed",
                "properties": {
                    "brightness_pct": {"type": "integer"},
                    "color_temp_kelvin": {"type": "integer"},
                    "position": {"type": "integer"},
                    "temperature": {"type": "number"},
                    "hvac_mode": {"type": "string"},
                    "percentage": {"type": "integer"},
                    "volume_level": {"type": "number"}
                }},
            "when": {"type": "string", "description": "RFC 3339 on this home's clock, e.g. 2026-11-05T18:00:00+01:00, worked out from 'Now' in your context: the hour as the user said it ('alle 8' = 08:00, 'le 8 di sera' = 20:00), today if it is still to come, else tomorrow. With repeat: the first time"},
            "repeat": {"type": "string", "enum": ["once", "daily", "weekly", "weekdays", "weekend"],
                "description": "once (default); daily; weekly (the weekday of when); weekdays (Monday to Friday); weekend (Saturday and Sunday). Nothing else: for other days, one weekly call each"}
        }, "required": ["service", "when"]}),
    }
}

/// Whether a sentence says a time or a while: a number, or one of these words (Italian, English,
/// Dutch, German). Loose on purpose: it only stops a model that plans what nobody asked for.
fn names_a_time(text: &str) -> bool {
    const WORDS: [&str; 4] = [
        // Italian
        "domani dopodomani oggi stasera stanotte stamattina stamani mattina mattino \
         pomeriggio sera notte mezzogiorno mezzanotte mezz mezza mezzora ore minuto minuti \
         secondi tra fra ogni giorno giorni settimana feriali dopo tardi lunedì lunedi \
         martedì martedi mercoledì mercoledi giovedì giovedi venerdì venerdi sabato \
         domenica",
        // English
        "tomorrow today tonight morning afternoon evening night noon midnight clock hour \
         hours minute minutes seconds half quarter later after every day daily week weekly \
         weekday weekdays weekend monday tuesday wednesday thursday friday saturday sunday",
        // Dutch
        "morgen overmorgen vandaag vanavond vannacht vanochtend vanmiddag ochtend ochtends \
         middag avond avonds nacht middernacht uur uren minuut minuten seconden kwartier \
         straks elke iedere dag dagelijks over werkdagen doordeweeks maandag dinsdag \
         woensdag donderdag vrijdag zaterdag zondag",
        // German
        "heute übermorgen abend abends nachts früh morgens vormittag nachmittag mittag \
         mittags mitternacht uhr stunde stunden sekunden halbe halben viertelstunde später \
         jeden jede tag täglich woche werktags wochentags wochenende montag dienstag \
         mittwoch donnerstag freitag samstag sonntag",
    ];
    let t = text.to_lowercase();
    let words: Vec<&str> = t
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let said = |w: &str| {
        w.bytes().any(|b| b.is_ascii_digit())
            || WORDS.iter().any(|l| l.split(' ').any(|k| k == w))
            || {
                use reflex::slots::{de_number, en_number, it_number, nl_number};
                // Not "one", which is also an article.
                (2..=24).any(|n| {
                    w == it_number(n) || w == en_number(n) || w == nl_number(n) || w == de_number(n)
                })
            }
    };
    words.iter().any(|w| said(w))
        || words.windows(2).any(|w| {
            matches!(
                w,
                ["all", "una"] | ["at", "one"] | ["om", "één" | "een"] | ["um", "eins"]
            )
        })
}

/// A number that differs between two commands made in the same millisecond, here or on another
/// device: the standard library's own random keys.
fn salt() -> u32 {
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
    /// Whether the user's sentence (or one it goes on from) says when. In a language without
    /// words here there is nothing to judge by.
    pub(super) fn asked_for_later(&self) -> bool {
        let code = self.language();
        let known = ["it", "en", "nl", "de"];
        if !known.contains(&code.split(['-', '_']).next().unwrap_or("")) {
            return true;
        }
        self.asked_in_turn(|t| names_a_time(&t.text) || t.before.iter().any(|s| names_a_time(s)))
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
        let exposed = self.exposed(true).map_err(unreachable)?;
        let actions =
            crate::house::plan(&exposed, args, &|e| self.gate_of(e) == Gate::Never).map_err(bad)?;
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
            let (id, text) = self.ask_then(confirm, needs, then, text, None);
            r["asked"] = asked_json(&text, id, needs);
            r["say"] = json!(SAY_NOTHING);
        }
        Ok(r)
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
                Err(e) => Err(unreachable(e)),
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
                json!({"id": j.id.to_string(), "when": local_time_text(j.due_at), "text": j.text,
                    "repeat": j.repeat, "how": j.how})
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

    /// `cancel_job`: a reminder (a number) or a command for later (its id). A command that is
    /// not wholly about this room, with the room lock on, is a question with the PIN.
    pub(super) fn cancel_planned(&self, id: &Value) -> Result<Value, String> {
        let id = match id {
            Value::String(s) => s.trim().to_string(),
            other => other.to_string(),
        };
        if let Ok(n) = id.parse::<i64>() {
            return match jobs::cancel(self.mem().db(), n) {
                Ok(1) => Ok(json!(format!("reminder {n} cancelled"))),
                Ok(_) => Err(format!("no reminder {n} to cancel")),
                Err(e) => Err(e.to_string()),
            };
        }
        let (ha, now, p) = self.find(&id).map_err(|e| e.text)?;
        if !p.pin {
            self.cancel(ha, &p).map_err(|e| e.text)?;
            return Ok(json!({"cancelled": p.name}));
        }
        let then = Then::Cancel(p.id.clone());
        if let Some(known) = self.known_question(&[], Needs::Pin, &then) {
            return Ok(known);
        }
        let lang = Lang::of(&self.language());
        let when = p.command.as_ref().filter(|_| p.next.is_some());
        let when = when.map_or(String::new(), |c| {
            crate::house::when_text(&c.timing, now, &zone, lang)
        });
        let text = crate::house::cancel_pin_text(&p.name, &when, lang);
        let (question, text) = self.ask_then(Vec::new(), Needs::Pin, then, text, Some(p.name));
        Ok(
            json!({"cancelled": null, "asked": asked_json(&text, question, Needs::Pin),
            "say": SAY_NOTHING}),
        )
    }

    /// `later.list`: the commands for later of the whole house, the next one first.
    pub fn later_list(&self) -> Result<Vec<Planned>, Trouble> {
        let ha = self
            .ha()
            .ok_or_else(|| unreachable("Home Assistant is not configured"))?;
        self.look(ha)?.known().map(|b| b.items)
    }

    /// `later.cancel`: takes away the command `id`. With the room lock on, one that is not wholly
    /// about this room only after the PIN (`unlocked`: the body checked it).
    pub fn later_cancel(&self, id: &str, unlocked: bool) -> Result<(), Trouble> {
        let (ha, _, p) = self.find(id)?;
        if p.pin && !unlocked {
            log::info!(event = "brain_gate", gate = "pin"; "{id}: cancelling it needs the PIN");
            return Err(trouble(Why::Pin, PIN_NOTE));
        }
        self.cancel(ha, &p)
    }

    /// The command `id`, as it is now, if it is one to take away.
    fn find(&self, id: &str) -> Result<(&Ha, i64, Planned), Trouble> {
        let gone = || {
            trouble(
                Why::Gone,
                "no such command for later: it ran, or was cancelled already (list_jobs says what \
                 there is)",
            )
        };
        if !later::is_our_id(id) {
            return Err(gone());
        }
        let ha = self
            .ha()
            .ok_or_else(|| unreachable("Home Assistant is not configured"))?;
        let board = self.look(ha)?;
        if !board.admin && !board.items.is_empty() {
            return Err(not_admin());
        }
        let running = board.running;
        let p = board.items.into_iter().find(|p| p.id == id);
        let p = p.ok_or_else(|| if running { gone() } else { starting() })?;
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
        Ok((ha, board.now, p))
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

    /// The turn to make commands ([`Making`]).
    fn making(&self) -> Result<Making<'_>, Trouble> {
        let until = Instant::now() + TURN;
        loop {
            if let Some(m) = self.try_making() {
                return Ok(m);
            }
            if Instant::now() >= until {
                return Err(unreachable(
                    "nothing was set: Home Assistant is slow, another command is still being made",
                ));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn try_making(&self) -> Option<Making<'_>> {
        match self.later_making.try_lock() {
            Ok(m) => Some(m),
            Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    /// Our automations now, after tidying up ([`Brain::settle`]).
    fn look(&self, ha: &Ha) -> Result<Board, Trouble> {
        self.look_as(ha, None)
    }

    /// The same, by who is about to make one.
    fn look_as(&self, ha: &Ha, making: Option<&Making>) -> Result<Board, Trouble> {
        let mut b = self.read(ha)?;
        self.settle(ha, &mut b, making);
        b.items
            .sort_by_key(|p| (p.next.is_none(), p.next, p.last.map(|t| -t), p.id.clone()));
        if let Some(next) = b.items.iter().filter_map(|p| p.next).min() {
            self.look_before(next + self.now_ms() / 1000 - b.now + LOOK_AFTER);
        }
        Ok(b)
    }

    fn read(&self, ha: &Ha) -> Result<Board, Trouble> {
        // Not the one that is being made now: it may be ready before this is over.
        let mine = self.mine(|m| {
            m.iter()
                .filter(|(_, v)| v["half"] != true)
                .map(|(id, _)| id.clone())
                .collect()
        });
        let mut r = ha
            .call_many(
                vec![
                    json!({"type": "auth/current_user"}),
                    json!({"type": "get_config"}),
                    json!({"type": "get_states"}),
                    json!({"type": "config/entity_registry/list_for_display"}),
                    json!({"type": "config/device_registry/list"}),
                ],
                ASK,
            )
            .map_err(unreachable)?
            .into_iter();
        let mut next = || r.next().unwrap_or_else(|| Err("no answer".into()));
        let user = next().map_err(unreachable)?;
        // One that does not say is taken to be up.
        let running = next().is_ok_and(|c| c["state"].as_str().is_none_or(|s| s == "RUNNING"));
        let states = next().map_err(unreachable)?;
        // Without the registries no device is known to be in a room.
        let registry = next().unwrap_or(Value::Null);
        let devices = next().unwrap_or(Value::Null);
        let mut board = Board {
            admin: user["is_admin"] == true,
            running,
            now: self.their_clock(ha)?,
            items: Vec::new(),
            mine,
        };
        let seen = later::find_ours(&states);
        if seen.is_empty() {
            return Ok(board);
        }
        if !board.admin {
            return Err(not_admin());
        }
        let configs = ha
            .call_many(
                seen.iter()
                    .map(|s| json!({"type": "automation/config", "entity_id": s.entity_id}))
                    .collect(),
                ASK,
            )
            .map_err(unreachable)?;
        let now = board.now;
        let mut found: Vec<Found> = seen
            .into_iter()
            .zip(configs)
            .map(|(s, c)| {
                let c = match c {
                    Ok(v) => later::from_automation(&v["config"]).map_err(Some),
                    Err(_) => Err(None),
                };
                // Read by its entity: the id in it must be the one of the states.
                let c = match c {
                    Ok(c) if c.id != s.id => Err(None),
                    c => c,
                };
                let status = match &c {
                    Ok(c) => later::status(&c.timing, &s, now, &zone),
                    Err(_) if s.running => Status::Running,
                    Err(Some(_)) if s.state == "on" => Status::Waiting,
                    Err(Some(_)) if s.state == "off" => Status::SwitchedOff,
                    Err(_) => Status::Unknown,
                };
                (s, c, status)
            })
            .collect();
        self.ask_the_logbook(ha, &mut found, now);

        let ids: Map<String, Value> = found
            .iter()
            .filter_map(|(_, c, _)| c.as_ref().ok())
            .flat_map(|c| c.entity_ids.iter())
            .map(|e| (e.clone(), json!({"conversation": true})))
            .collect();
        // Their devices, exposed to the voice assistant or not: where they are is the question.
        let there = crate::ha::entities_from(
            &json!({"exposed_entities": ids}),
            &states,
            &registry,
            &devices,
            &Value::Null,
        );
        let locked = self.room_lock().is_some();
        board.items = found
            .into_iter()
            .map(|(s, c, status)| {
                let edited = matches!(c, Err(Some(_)));
                let c = c.ok();
                let elsewhere = c.as_ref().is_none_or(|c| {
                    c.entity_ids.iter().any(|id| {
                        there
                            .iter()
                            .find(|e| e.entity_id == *id)
                            .is_none_or(|e| self.needs_pin(e))
                    })
                });
                Planned {
                    name: self.shown_name(c.as_ref().map_or(&s.name, |c| &c.name)),
                    id: s.id,
                    edited,
                    status,
                    next: c.as_ref().and_then(|c| c.timing.next(now, &zone)),
                    last: c.as_ref().and_then(|c| c.timing.last(now, &zone)),
                    pin: locked && elsewhere,
                    missing: c
                        .as_ref()
                        .map(|c| c.missing(&states).iter().map(|e| e.to_string()).collect())
                        .unwrap_or_default(),
                    command: c,
                }
            })
            .collect();
        Ok(board)
    }

    /// What the states alone cannot tell: after a crash Home Assistant forgets up to 15 minutes
    /// of them, and a command that ran looks missed; one that failed and was switched off by
    /// hand looks done. Its logbook remembers. Without it, a missed one is not said to be.
    fn ask_the_logbook(&self, ha: &Ha, found: &mut [Found], now: i64) {
        let doubtful = |s: Status| matches!(s, Status::Done | Status::Missed | Status::Failed);
        let ids: Vec<&str> = found
            .iter()
            .filter(|(_, _, s)| doubtful(*s))
            .map(|(s, _, _)| s.entity_id.as_str())
            .collect();
        let since = found
            .iter()
            .filter(|(_, _, s)| doubtful(*s))
            .flat_map(|(s, c, _)| {
                [
                    s.last_triggered,
                    c.as_ref().ok().and_then(|c| c.timing.last(now, &zone)),
                ]
            })
            .flatten()
            .min();
        let Some(since) = since.filter(|_| !ids.is_empty()) else {
            return;
        };
        let events = ha.call(
            json!({"type": "logbook/get_events", "entity_ids": ids,
                "start_time": later::utc_text(since - 120)}),
            ASK,
        );
        for (s, c, status) in found.iter_mut().filter(|(_, _, s)| doubtful(*s)) {
            let Ok(c) = c else { continue };
            match &events {
                Ok(e) => {
                    *s = std::mem::take(s).with_logbook(e);
                    *status = later::status(&c.timing, s, now, &zone);
                }
                Err(e) => {
                    log::warn!(event = "brain_later"; "Home Assistant's logbook: {e}");
                    if *status == Status::Missed {
                        *status = Status::Unknown;
                    }
                }
            }
        }
    }

    /// Tidies up after a look: what is left of a command that was never made, the single ones
    /// that ran (and, after a week, the ones that did not) are deleted; the ones this device made
    /// that did not run are told, once. Only commands we can read: one changed by hand stays.
    fn settle(&self, ha: &Ha, b: &mut Board, making: Option<&Making>) {
        // Home Assistant is still starting: its automations are not all there yet.
        if !b.running || !b.admin {
            return;
        }
        // Nobody else is making one right now: what is half made will not be finished.
        let mine = making.is_none().then(|| self.try_making()).flatten();
        if making.is_some() || mine.is_some() {
            for id in self.half_made() {
                match self.delete(ha, &id) {
                    Ok(_) => {
                        log::info!(event = "brain_later"; "{id}: never confirmed, deleted");
                        self.mine(|m| m.remove(&id));
                        b.items.retain(|p| p.id != id);
                    }
                    Err(e) => {
                        log::warn!(event = "brain_later", why = e.why.code(); "{id}: never confirmed, not deleted: {}", e.text);
                    }
                }
            }
        }
        drop(mine);
        let now = b.now;
        b.items.retain(|p| {
            let old = p.last.is_some_and(|t| t + KEPT < now);
            if !p.over() || !(p.status == Status::Done || old) {
                return true;
            }
            match self.delete(ha, &p.id) {
                Ok(_) => {
                    log::info!(event = "brain_later", status = p.status.name(); "{}: over, deleted", p.id);
                    false
                }
                Err(e) => {
                    log::warn!(event = "brain_later"; "{}: not deleted: {}", p.id, e.text);
                    true
                }
            }
        });
        // The ones that went, whoever took them away.
        let gone: Vec<&String> = b
            .mine
            .iter()
            .filter(|id| !b.items.iter().any(|p| p.id == **id))
            .collect();
        self.mine(|m| {
            for id in gone {
                m.remove(id);
            }
        });
        for p in &b.items {
            let (Some(last), Some(c)) = (p.last, &p.command) else {
                continue;
            };
            if !matches!(p.status, Status::Missed | Status::Failed)
                || !self.mine(|m| {
                    m.get(&p.id)
                        .is_some_and(|v| v["told"].as_i64().unwrap_or(0) < last)
                })
            {
                continue;
            }
            self.broadcast(&[crate::events::later(Change::DidNotRun {
                id: &p.id,
                name: &p.name,
                failed: p.status == Status::Failed,
                when: last,
                repeat: c.timing.repeat(),
            })]);
            // A body that went away is known only by writing to it: told if somebody is left,
            // else again at the next look.
            if self.hub.get().is_some_and(|h| h.subscribers() > 0) {
                log::info!(event = "brain_later", status = p.status.name(); "{}: did not run", p.id);
                self.mine(|m| {
                    if let Some(v) = m.get_mut(&p.id) {
                        v["told"] = json!(last);
                    }
                });
            }
        }
    }

    /// The ids this device made (see [`MINE`]).
    fn mine<T>(&self, f: impl FnOnce(&mut Map<String, Value>) -> T) -> T {
        let m = self.mem();
        let old = m
            .meta(MINE)
            .and_then(|s| serde_json::from_str::<Map<String, Value>>(&s).ok())
            .unwrap_or_default();
        let mut new = old.clone();
        let r = f(&mut new);
        if new != old
            && let Err(e) = m.set_meta(MINE, &Value::Object(new).to_string())
        {
            log::warn!(event = "brain_later"; "the commands for later made here were not saved: {e}");
        }
        r
    }

    /// The ids of the ones that were never seen loaded, or that are being made now.
    fn half_made(&self) -> Vec<String> {
        self.mine(|m| {
            m.iter()
                .filter(|(_, v)| v["half"] == true)
                .map(|(id, _)| id.clone())
                .collect()
        })
    }

    /// The command of one group, under a new id.
    fn command(&self, group: &[Action], timing: Timing, room: &str) -> Later {
        let lang = Lang::of(&self.language());
        let first = group.first();
        Later {
            id: later::new_id(self.now_ms(), salt()),
            // As Home Assistant's own list shows it, among the user's automations.
            name: format!("{}: {}", self.name(), crate::house::title(group, lang)),
            entity_ids: group.iter().map(|a| a.entity.entity_id.clone()).collect(),
            service: first.map_or(String::new(), |a| a.service.clone()),
            data: first.map_or(json!({}), |a| a.data.clone()),
            timing,
            room: Some(room.to_string()),
        }
    }

    /// The name in our own list: without who made it.
    fn shown_name(&self, name: &str) -> String {
        let own = format!("{}: ", self.name());
        sanitize(name.strip_prefix(own.as_str()).unwrap_or(name), 120)
    }

    /// Home Assistant's clock: the one that starts the automations. Never this device's in its
    /// place: if that is wrong, a command that is to come looks missed, and is deleted.
    fn their_clock(&self, ha: &Ha) -> Result<i64, Trouble> {
        ha.rest("GET", "/api/", None, ASK)
            .map_err(unreachable)?
            .date
            .ok_or_else(|| unreachable("Home Assistant did not say what time it is"))
    }

    /// The offset of Home Assistant's time zone at `at`. For a repeating command also half a year
    /// later: two zones may agree in winter only.
    fn their_zone(&self, ha: &Ha, at: i64, repeat: Repeat) -> Result<i64, Trouble> {
        let half_year = at + 182 * 86_400;
        let mut moments = vec![at];
        if repeat != Repeat::Once {
            moments.push(half_year);
        }
        let ask: Vec<String> = moments.iter().map(|t| later::zone_question(*t)).collect();
        let r = ha
            .rest(
                "POST",
                "/api/template",
                Some(&json!({"template": ask.join(" ")})),
                ASK,
            )
            .map_err(unreachable)?;
        if r.status != 200 {
            return Err(refused(&r));
        }
        let theirs: Option<Vec<i64>> = r.text.split_whitespace().map(later::zone_answer).collect();
        let theirs = theirs.filter(|v| v.len() == moments.len()).ok_or_else(|| {
            unreachable("nothing was set: Home Assistant did not say its time zone")
        })?;
        for (t, o) in moments.iter().zip(&theirs) {
            if zone(*t) != *o {
                log::warn!(event = "brain_later", ours = zone(*t), theirs = *o; "the time zones differ");
                return Err(trouble(
                    Why::TimeZone,
                    format!(
                        "nothing was set: this device's time zone ({}) is not Home Assistant's ({}), \
                         and the command would run at the wrong hour. Tell the user to set the same \
                         time zone on both",
                        clock::offset_text(zone(*t)),
                        clock::offset_text(*o)
                    ),
                ));
            }
        }
        Ok(theirs[0])
    }

    /// Makes one automation and sees that Home Assistant loaded it, switched on. The last check
    /// before it: `group` is `c`'s devices as they are now, and nobody looks again later.
    fn make(
        &self,
        ha: &Ha,
        c: &Later,
        group: &[Action],
        pass: Pass,
        now: i64,
        _making: &Making,
    ) -> Result<(), Trouble> {
        for a in group {
            if self.gate_of(&a.entity) == Gate::Never {
                log::warn!(event = "brain_gate", gate = "never"; "{} became never", a.entity.entity_id);
                return Err(never());
            }
            if pass != Pass::Pin && self.needs_pin(&a.entity) {
                log::warn!(event = "brain_gate", gate = "pin"; "{} on {} later needs the PIN", a.service, a.entity.entity_id);
                return Err(trouble(Why::Pin, PIN_NOTE));
            }
        }
        if matches!(c.timing, Timing::Once { at, .. } if at < now + later::MIN_LEAD) {
            return Err(trouble(
                Why::Past,
                "its time went by before the answer: nothing was set",
            ));
        }
        let config = later::to_automation(c).map_err(|e| trouble(Why::Refused, e))?;
        self.mine(|m| m.insert(c.id.clone(), json!({"half": true, "told": 0})));
        let made = self.load(ha, &c.id, &config);
        match &made {
            Ok(()) => {
                self.mine(|m| m.insert(c.id.clone(), json!({"half": false, "told": 0})));
            }
            // Gone for sure, or never there: else the next look deletes it.
            Err(_) if self.delete(ha, &c.id).is_ok() => {
                self.mine(|m| m.remove(&c.id));
            }
            Err(_) => self.look_before(self.now_ms() / 1000),
        }
        made?;
        log::info!(event = "brain_later", devices = c.entity_ids.len(), repeat = c.timing.repeat().name(); "{} set", c.id);
        let next = c.timing.next(now, &zone);
        if let Some(t) = next {
            self.look_before(t + self.now_ms() / 1000 - now + LOOK_AFTER);
        }
        self.broadcast(&[crate::events::later(Change::Set {
            id: &c.id,
            name: &self.shown_name(&c.name),
            when: next.unwrap_or(now),
            repeat: c.timing.repeat(),
            pin: pass == Pass::Pin,
        })]);
        Ok(())
    }

    fn load(&self, ha: &Ha, id: &str, config: &Value) -> Result<(), Trouble> {
        let path = format!("{CONFIG}{id}");
        match ha.rest("POST", &path, Some(config), ASK) {
            Ok(r) if r.status == 200 => {}
            Ok(r) => return Err(refused(&r)),
            // The answer was lost, maybe not the request: read it back, never send it again.
            Err(e) => match ha.rest("GET", &path, None, ASK) {
                Ok(r) if r.status == 200 => {
                    log::info!(event = "brain_later"; "{id}: {e}; it is there all the same");
                }
                _ => {
                    return Err(unreachable(format!(
                        "nothing was set: Home Assistant did not answer ({e})"
                    )));
                }
            },
        }
        let until = Instant::now() + LOADED_WITHIN;
        let mut wait = Duration::from_millis(100);
        let mut last: Option<Seen> = None;
        let mut read = false;
        let mut switched_on = false;
        while Instant::now() < until {
            std::thread::sleep(wait);
            wait = (wait * 2).min(Duration::from_secs(1));
            let Ok(states) = ha.call(json!({"type": "get_states"}), ASK) else {
                continue;
            };
            read = true;
            last = later::find_ours(&states).into_iter().find(|s| s.id == id);
            match &last {
                Some(s) if s.armed() => return Ok(()),
                // Born switched off (an older Home Assistant gives it the state of a deleted
                // one with the same name): switched on, and looked at again.
                Some(s) if s.state == "off" && !switched_on => {
                    switched_on = true;
                    let on = ha.control(&s.entity_id, "turn_on", &json!({}), ASK);
                    log::info!(event = "brain_later", ok = on.is_ok(); "{id} was off: switched on");
                }
                _ => {}
            }
        }
        Err(match last {
            _ if !read => unreachable("nothing was set: Home Assistant stopped answering"),
            Some(s) => trouble(
                Why::Refused,
                format!(
                    "nothing was set: Home Assistant does not switch the automation on (it is {})",
                    sanitize(&s.state, 40)
                ),
            ),
            None => trouble(
                Why::NotLoaded,
                "nothing was set: this Home Assistant does not load the automations made from \
                 outside. Its configuration.yaml needs the line `automation: !include \
                 automations.yaml` (Home Assistant's own editor needs it too). Tell the user",
            ),
        })
    }

    /// Deletes one of our automations: false when it was not there.
    fn delete(&self, ha: &Ha, id: &str) -> Result<bool, Trouble> {
        if !later::is_our_id(id) {
            return Err(trouble(Why::Refused, "not one of our automations"));
        }
        let path = format!("{CONFIG}{id}");
        match ha.rest("DELETE", &path, None, ASK) {
            Ok(r) if r.status == 200 => Ok(true),
            // 400 is what Home Assistant 2026.12 says of an id it does not have.
            Ok(r) if r.status == 404 => Ok(false),
            Ok(r) if r.status == 400 && r.message().contains("not found") => Ok(false),
            Ok(r) => Err(refused(&r)),
            Err(e) => match ha.rest("GET", &path, None, ASK) {
                Ok(r) if r.status == 404 => Ok(true),
                _ => Err(unreachable(format!(
                    "Home Assistant did not answer ({e}): it may still be there"
                ))),
            },
        }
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
        ] {
            assert!(!names_a_time(no), "{no}");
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
        assert_ne!((salt(), salt()), (salt(), salt()));
    }
}
