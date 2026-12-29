// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The house commands for later ("at eight set the blind to 20%") on the page "Scheduled": the
//! brain's list (`later.list`: they live in Home Assistant, whatever device they were asked to),
//! and "Cancel" on each, asked twice. Pure: the screen feeds it answers, touches and times, and
//! draws what [`Scheduled::view`] says (screen/later_ui.rs).
//!
//! The list is Home Assistant's, never the screen's: it is read when the page opens, after
//! anything that changes it and when the next one was due, and when it cannot be read nothing of
//! an older one stays on screen as if it were still so.

use std::time::{Duration, Instant};

use locale::Locale;
use serde_json::Value;

use crate::brain_link;

/// "Sure?" goes back to "Cancel" by itself.
pub const ARMED_FOR: Duration = Duration::from_secs(5);
/// The page More asks for the count of its tile at most this often.
pub const TILE_EVERY: Duration = Duration::from_secs(60);
/// A command whose time has come is looked at again this many seconds later.
const RAN_AFTER_S: i64 = 5;

/// How it stands (`status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Waiting,
    Running,
    Done,
    Missed,
    Failed,
    SwitchedOff,
    Unknown,
}

/// A command for later (an item of `later.list`).
#[derive(Debug, Clone, PartialEq)]
struct Command {
    id: String,
    name: String,
    when: Option<i64>,
    last: Option<i64>,
    /// `once`, `daily`, `weekly`, `weekdays`, `weekend`; "" not known.
    repeat: String,
    status: Status,
    /// Changed by hand in Home Assistant: only its name is known, and it is cancelled there.
    edited: bool,
    /// Cancelling it takes the PIN.
    pin: bool,
    /// Where it was asked.
    room: Option<String>,
    /// Home Assistant does not have one of its devices any more.
    missing: bool,
}

impl Command {
    fn of(v: &Value) -> Option<Command> {
        let text = |k: &str| v[k].as_str().filter(|s| !s.is_empty()).map(String::from);
        Some(Command {
            id: text("id")?,
            name: text("name")?,
            when: v["when"].as_i64(),
            last: v["last"].as_i64(),
            repeat: text("repeat").unwrap_or_default(),
            status: match v["status"].as_str() {
                Some("waiting") => Status::Waiting,
                Some("running") => Status::Running,
                Some("done") => Status::Done,
                Some("missed") => Status::Missed,
                Some("failed") => Status::Failed,
                Some("switched_off") => Status::SwitchedOff,
                _ => Status::Unknown,
            },
            edited: v["edited"] == true,
            // Not said (it always is): asking for a PIN not needed is the lesser harm.
            pin: v["pin"] != false,
            room: text("room"),
            missing: v["missing"].as_array().is_some_and(|m| !m.is_empty()),
        })
    }

    /// It is still to run.
    fn coming(&self) -> bool {
        self.when.is_some() && !matches!(self.status, Status::Done | Status::SwitchedOff)
    }
}

/// What the brain said of the list.
#[derive(Debug, Clone, Default, PartialEq)]
enum List {
    /// Not yet.
    #[default]
    Unread,
    Known(Vec<Command>),
    /// The user behind the device's link may not see nor make them.
    NotAdmin,
    /// Home Assistant (or the brain) does not answer.
    Unreachable,
    /// The brain is not running.
    NoBrain,
    /// A brain that does not know them: nothing of them is shown.
    Old,
}

impl List {
    fn of(answer: Option<&Value>) -> List {
        let Some(a) = answer else {
            return List::Unreachable;
        };
        if let Some(items) = a["items"].as_array() {
            return List::Known(items.iter().filter_map(Command::of).collect());
        }
        if a["code"] == "not_admin" {
            List::NotAdmin
        } else if brain_link::unknown_command(a) {
            List::Old
        } else {
            List::Unreachable
        }
    }
}

/// A cancellation on its way to Home Assistant.
#[derive(Debug, Clone, PartialEq)]
struct Leaving {
    id: String,
    name: String,
    /// Touched on the page: what goes wrong is said on its row. From the card: on a card.
    on_page: bool,
}

/// What a touch on a row's button asks the screen to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Touch {
    /// Cancel it ([`Scheduled::cancelling`] first).
    Cancel(String),
    /// Ask for the PIN first: its id and name.
    Pin(String, String),
    /// Only draw the row again, or nothing.
    Nothing,
}

/// What the brain's answer to a cancellation asks the screen to do. The list is read again in any
/// case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cancelled {
    /// It is not there any more (cancelled now, or already).
    Gone,
    /// It takes the PIN (the device was held to its room after the list was read).
    Pin {
        id: String,
        name: String,
        on_page: bool,
    },
    /// It was not cancelled, and the row says why.
    OnRow,
    /// The same, for one touched on a card: its name and why.
    Say(String, String),
}

#[derive(Debug, Clone, Default)]
pub struct Scheduled {
    list: List,
    /// `later.list` is on its way, and whether it is worth asking again once it is here.
    reading: Option<bool>,
    read_at: Option<Instant>,
    /// "Cancel" touched once: "Sure?" until then.
    armed: Option<(String, Instant)>,
    leaving: Vec<Leaving>,
    /// Why the last cancellation of a row failed: its id, and the code.
    trouble: Option<(String, String)>,
}

/// A row as the screen draws it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LaterRow {
    pub id: String,
    pub name: String,
    /// "Tomorrow 08:00 · every day · asked in: Kitchen".
    pub detail: String,
    /// What is wrong with it ("" nothing), in red when `bad`.
    pub note: String,
    pub bad: bool,
    /// Its button: "cancel", "sure", "busy", "" (none: cancelled in Home Assistant only).
    pub button: &'static str,
}

/// The commands' part of the page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LaterView {
    pub rows: Vec<LaterRow>,
    /// Why there are no rows ("" there are, or there is nothing to say).
    pub note: String,
    pub reading: bool,
    /// Reading again may help.
    pub retry: bool,
    /// The list is known and empty, or not there at all: with no reminders either, the page says
    /// what can be asked.
    pub none: bool,
}

impl Scheduled {
    /// The list is wanted. True: ask for it now; false: it is on its way, and is asked again when
    /// that is here (it may be older than what just changed).
    pub fn read(&mut self) -> bool {
        match &mut self.reading {
            Some(again) => {
                *again = true;
                false
            }
            None => {
                self.reading = Some(false);
                true
            }
        }
    }

    /// The same for the count on a tile: not if it was read a moment ago.
    pub fn read_for_tile(&mut self, now: Instant) -> bool {
        let fresh = self
            .read_at
            .is_some_and(|t| now.saturating_duration_since(t) < TILE_EVERY);
        !fresh && self.reading.is_none() && self.read()
    }

    /// The list came (None: the brain did not answer). True: ask for it once more.
    pub fn listed(&mut self, answer: Option<&Value>, now: Instant) -> bool {
        let again = self.reading.take().unwrap_or(false);
        self.read_at = Some(now);
        // The brain is not running: that it did not answer is not Home Assistant's doing.
        if self.list != List::NoBrain || answer.is_some() {
            self.list = List::of(answer);
        }
        self.forget_gone();
        again && self.read()
    }

    /// The page opened: nothing half asked, or said of the last try, stays.
    pub fn opened(&mut self) {
        self.armed = None;
        self.trouble = None;
    }

    /// The list is not what it was: whoever shows it next reads it.
    pub fn outdated(&mut self) {
        self.read_at = None;
    }

    /// The brain is there or not. What it knew is read again: nothing of it stays.
    pub fn brain(&mut self, present: bool) {
        if !present {
            self.list = List::NoBrain;
            self.armed = None;
            self.trouble = None;
        } else if self.list == List::NoBrain {
            self.list = List::Unread;
            self.read_at = None;
        }
    }

    /// What is said of a row that is not there any more means nothing.
    fn forget_gone(&mut self) {
        let List::Known(rows) = &self.list else {
            self.armed = None;
            return;
        };
        let there = |id: &str| rows.iter().any(|c| c.id == id);
        self.armed.take_if(|(id, _)| !there(id));
        self.trouble.take_if(|(id, _)| !there(id));
    }

    fn command(&self, id: &str) -> Option<&Command> {
        match &self.list {
            List::Known(rows) => rows.iter().find(|c| c.id == id),
            _ => None,
        }
    }

    fn is_leaving(&self, id: &str) -> bool {
        self.leaving.iter().any(|l| l.id == id)
    }

    /// The button of the row `id` was touched.
    pub fn touched(&mut self, id: &str, now: Instant) -> Touch {
        let Some(c) = self.command(id).filter(|c| !c.edited).cloned() else {
            return Touch::Nothing;
        };
        if self.is_leaving(id) {
            return Touch::Nothing;
        }
        self.trouble = None;
        // The pad is a question already.
        if c.pin {
            self.armed = None;
            return Touch::Pin(c.id, c.name);
        }
        if self.armed.take().is_some_and(|(a, _)| a == id) {
            return Touch::Cancel(c.id);
        }
        self.armed = Some((c.id, now + ARMED_FOR));
        Touch::Nothing
    }

    /// The cancellation of `id` leaves for Home Assistant, touched on its row or on a `card` that
    /// calls it so. False: it left already.
    pub fn cancelling(&mut self, id: &str, card: Option<&str>) -> bool {
        if self.is_leaving(id) {
            return false;
        }
        let name = match card {
            Some(n) => n.to_string(),
            None => self.command(id).map(|c| c.name.clone()).unwrap_or_default(),
        };
        self.armed = None;
        self.trouble = None;
        self.leaving.push(Leaving {
            id: id.into(),
            name,
            on_page: card.is_none(),
        });
        true
    }

    /// The brain's answer to the cancellation of `id` (None: it did not answer). `locked`: the
    /// device is held to its room, so that there is a PIN to ask for.
    pub fn cancelled(&mut self, id: &str, answer: Option<&Value>, locked: bool) -> Cancelled {
        let Some(i) = self.leaving.iter().position(|l| l.id == id) else {
            return Cancelled::Gone;
        };
        let l = self.leaving.remove(i);
        let code = match answer {
            Some(a) if a["ok"] == true => "gone",
            Some(a) => a["code"].as_str().unwrap_or("refused"),
            None => "unreachable",
        };
        match code {
            "gone" => {
                self.gone(id);
                Cancelled::Gone
            }
            "pin" if locked => Cancelled::Pin {
                id: l.id,
                name: l.name,
                on_page: l.on_page,
            },
            code if l.on_page => {
                self.trouble = Some((l.id, code.into()));
                Cancelled::OnRow
            }
            code => Cancelled::Say(l.name, code.into()),
        }
    }

    /// The command `id` is not there any more.
    pub fn gone(&mut self, id: &str) {
        if let List::Known(rows) = &mut self.list {
            rows.retain(|c| c.id != id);
        }
        self.forget_gone();
    }

    /// Time passes. True: draw again ("Sure?" is over).
    pub fn tick(&mut self, now: Instant) -> bool {
        self.armed.take_if(|(_, until)| now >= *until).is_some()
    }

    /// One of the commands was due after the list was read: the page on screen is old.
    pub fn stale(&self, now: Instant, now_unix: i64) -> bool {
        let Some(read) = self.read_at.filter(|_| self.reading.is_none()) else {
            return false;
        };
        let read_unix = now_unix - now.saturating_duration_since(read).as_secs() as i64;
        match &self.list {
            List::Known(rows) => rows.iter().filter_map(|c| c.when).any(|w| {
                let look = w + RAN_AFTER_S;
                now_unix >= look && read_unix < look
            }),
            _ => false,
        }
    }

    /// How many are still to run, for the tile.
    pub fn coming(&self) -> usize {
        match &self.list {
            List::Known(rows) => rows.iter().filter(|c| c.coming()).count(),
            _ => 0,
        }
    }

    /// How many take the PIN to be cancelled.
    #[cfg(test)]
    pub fn behind_the_pin(&self) -> usize {
        match &self.list {
            List::Known(rows) => rows.iter().filter(|c| c.pin).count(),
            _ => 0,
        }
    }

    /// The page's part as it is now, in the words of `l`; `name` is the character's.
    pub fn view(&self, l: &Locale, name: &str, now_unix: i64) -> LaterView {
        let note = |key: &str, retry| LaterView {
            note: l.text(key).replace("{name}", name),
            retry,
            ..Default::default()
        };
        match &self.list {
            List::Unread => LaterView {
                note: l.text("later_reading").into(),
                reading: true,
                ..Default::default()
            },
            // Asked again after an error: that it is being read is the news.
            List::Unreachable if self.reading.is_some() => LaterView {
                note: l.text("later_reading").into(),
                reading: true,
                ..Default::default()
            },
            List::NotAdmin => note("later_not_admin", false),
            List::Unreachable => note("later_unreachable", true),
            List::NoBrain => note("brain_off", false),
            List::Old => LaterView {
                none: true,
                ..Default::default()
            },
            List::Known(rows) => LaterView {
                rows: rows.iter().map(|c| self.row(c, l, now_unix)).collect(),
                none: rows.is_empty(),
                ..Default::default()
            },
        }
    }

    fn row(&self, c: &Command, l: &Locale, now: i64) -> LaterRow {
        let button = if self.is_leaving(&c.id) {
            "busy"
        } else if c.edited {
            ""
        } else if self.armed.as_ref().is_some_and(|(id, _)| *id == c.id) {
            "sure"
        } else {
            "cancel"
        };
        let trouble = self
            .trouble
            .as_ref()
            .filter(|(id, _)| *id == c.id)
            .map(|(_, code)| not_cancelled(l, code));
        let (note, bad) = match trouble {
            Some(t) => (t, true),
            None => state_note(c, l, now),
        };
        LaterRow {
            id: c.id.clone(),
            name: c.name.clone(),
            detail: detail(c, l, now),
            note,
            bad,
            button,
        }
    }
}

/// "Tomorrow 08:00 · every day · asked in: Kitchen", without what is not known.
fn detail(c: &Command, l: &Locale, now: i64) -> String {
    let repeat = repeat_words(l, &c.repeat, c.when.or(c.last));
    // Switched off, its next time is none: how often it would run says which one it is.
    let off = c.status == Status::SwitchedOff && repeat.is_some();
    let when = c.when.filter(|_| !off).map(|w| when_words(l, w, now));
    let room = c
        .room
        .as_ref()
        .map(|r| l.text("later_asked_in").replace("{room}", r));
    let all: Vec<String> = [when, repeat, room].into_iter().flatten().collect();
    capital(&all.join(" · "))
}

/// What there is to know of a command that is not simply waiting, and whether it is a trouble.
fn state_note(c: &Command, l: &Locale, now: i64) -> (String, bool) {
    if c.edited {
        return (l.text("later_edited").into(), false);
    }
    match (c.status, c.last) {
        (Status::Missed, Some(t)) => return (not_run(l, t, false, now), true),
        (Status::Failed, Some(t)) => return (not_run(l, t, true, now), true),
        (Status::Done, Some(t)) => {
            let when = when_words(l, t, now);
            return (l.text("later_done").replace("{when}", &when), false);
        }
        _ => {}
    }
    match c.status {
        Status::SwitchedOff => (l.text("later_switched_off").into(), true),
        // It will not do (all of) what it says, whatever its time.
        _ if c.missing => (l.text("later_missing").into(), true),
        Status::Running => (l.text("later_running").into(), false),
        Status::Waiting => (String::new(), false),
        // (Missed, failed or done with no time: the brain always gives it.)
        _ => (l.text("later_unknown").into(), false),
    }
}

/// Why a cancellation did not go through (`code` of `later.cancel`).
pub fn not_cancelled(l: &Locale, code: &str) -> String {
    let why = why(l, code);
    format!("{} {why}", l.text("later_not_cancelled"))
        .trim()
        .to_string()
}

/// After a yes, it was not made (`why` of `not_set`).
pub fn not_set(l: &Locale, code: &str) -> String {
    let why = why(l, code);
    format!("{} {why}", l.text("later_not_set"))
        .trim()
        .to_string()
}

/// At `when` it was not carried out: Home Assistant refused it (`failed`), or was off. Short: a
/// card on the home has one line for it, and the reason is at its end.
pub fn not_run(l: &Locale, when: i64, failed: bool, now: i64) -> String {
    let key = if failed {
        "later_failed"
    } else {
        "later_missed"
    };
    capital(&l.text(key).replace("{when}", &when_words(l, when, now)))
}

/// Why, as a sentence of its own: the brain's `code`s and `why`s (planned.rs); "" for one that is
/// not known here.
pub fn why(l: &Locale, code: &str) -> String {
    let key = format!("later_why_{code}");
    let said = l.text(&key);
    if said == key {
        String::new()
    } else {
        said.into()
    }
}

/// When a command runs, for a card: "tomorrow 08:00 · every day".
pub fn when_line(l: &Locale, when: i64, repeat: &str, now: i64) -> String {
    let mut s = when_words(l, when, now);
    if let Some(r) = repeat_words(l, repeat, Some(when)) {
        s = format!("{s} · {r}");
    }
    s
}

/// "every day", "every Monday" (the day of `at`), "Monday to Friday"; None: once, or not known.
fn repeat_words(l: &Locale, repeat: &str, at: Option<i64>) -> Option<String> {
    let key = match repeat {
        "daily" => "later_daily",
        "weekdays" => "later_weekdays",
        "weekend" => "later_weekend",
        "weekly" => {
            let (_, day) = super::screen::local_hm(at?);
            // The day 0 of the epoch was a Thursday; the locale's names start on Sunday.
            let name = l.days.get((day + 4).rem_euclid(7) as usize)?;
            return Some(l.text("later_weekly").replace("{day}", name));
        }
        _ => return None,
    };
    Some(l.text(key).into())
}

/// "today 21:30", "tomorrow 08:00", "yesterday 08:00", "13 nov 08:00".
pub fn when_words(l: &Locale, at: i64, now: i64) -> String {
    let (hm, day) = super::screen::local_hm(at);
    let key = match day - super::screen::local_hm(now).1 {
        0 => "when_today",
        1 => "when_tomorrow",
        -1 => "when_yesterday",
        _ => {
            return l
                .text("when_day")
                .replace("{d}", &super::screen::short_date(l, at))
                .replace("{t}", &hm);
        }
    };
    l.text(key).replace("{t}", &hm)
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// Sample answers of the brain, for the pictures (`--state scheduled…`).
pub fn demo(l: &Locale, which: &str, now: i64) -> Scheduled {
    let mut s = Scheduled::default();
    s.read();
    let at = Instant::now();
    match which {
        "reading" => return s,
        "offline" => {
            s.listed(
                Some(&serde_json::json!({"ok": false, "code": "unreachable"})),
                at,
            );
            return s;
        }
        "not-admin" => {
            s.listed(
                Some(&serde_json::json!({"ok": false, "code": "not_admin"})),
                at,
            );
            return s;
        }
        "empty" => {
            s.listed(Some(&serde_json::json!({"ok": true, "items": []})), at);
            return s;
        }
        _ => {}
    }
    let day = 86_400;
    // 21:30 of the demo's day (13:24, UTC), and tomorrow at eight.
    let midnight = now - now.rem_euclid(day);
    let (evening, eight) = (midnight + 77_400, midnight + day + 28_800);
    let item = |id: &str, name: &str, when: Option<i64>, repeat: &str, status: &str| {
        serde_json::json!({"id": id, "name": l.sample(name), "when": when, "last": null,
            "repeat": repeat, "status": status, "edited": false, "pin": false,
            "room": l.sample("later_room"), "missing": []})
    };
    let mut items = vec![
        item("a", "later_light", Some(evening), "once", "waiting"),
        item("b", "later_blind", Some(eight), "weekdays", "waiting"),
    ];
    if which != "few" {
        let mut long = item("c", "later_long", Some(eight), "daily", "waiting");
        long["room"] = l.sample("later_room_long").into();
        let mut missed = item("d", "later_heating", Some(eight + 3600), "daily", "missed");
        missed["last"] = (eight + 3600 - 2 * day).into();
        let mut edited = item("e", "later_fan", None, "", "waiting");
        edited["edited"] = true.into();
        edited["room"] = Value::Null;
        let mut off = item(
            "f",
            "later_light",
            Some(eight + 2 * day),
            "weekly",
            "switched_off",
        );
        off["missing"] = serde_json::json!([]);
        items.extend([long, missed, edited, off]);
    }
    s.listed(Some(&serde_json::json!({"ok": true, "items": items})), at);
    match which {
        "sure" => {
            s.touched("b", at);
        }
        "busy" => {
            s.cancelling("b", None);
        }
        "refused" => {
            s.cancelling("b", None);
            s.cancelled("b", None, false);
        }
        _ => {}
    }
    s
}

#[cfg(test)]
mod tests;
