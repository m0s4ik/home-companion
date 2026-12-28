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
mod tests {
    use super::*;
    use serde_json::json;

    /// Sunday 8 November 2026, 15:00 UTC (the tests run in UTC or near it: noon is far from any
    /// midnight).
    const NOW: i64 = 1_794_150_000;
    const DAY: i64 = 86_400;

    fn en() -> Locale {
        locale::load(&locale::repo_locales(), "en").unwrap()
    }

    fn item(id: &str, more: Value) -> Value {
        let mut v = json!({"id": id, "name": format!("Command {id}"), "when": NOW + DAY,
            "last": null, "repeat": "once", "status": "waiting", "edited": false, "pin": false,
            "room": "Kitchen", "missing": []});
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    }

    fn with(items: Vec<Value>) -> Scheduled {
        let mut s = Scheduled::default();
        assert!(s.read());
        s.listed(Some(&json!({"ok": true, "items": items})), Instant::now());
        s
    }

    fn rows(s: &Scheduled) -> Vec<LaterRow> {
        s.view(&en(), "Alfred", NOW).rows
    }

    fn hm(at: i64) -> String {
        super::super::screen::local_hm(at).0
    }

    /// The contract's own example is a row.
    #[test]
    fn the_brains_example_is_a_row() {
        let doc = include_str!("../../../brain/src/control.rs");
        let doc = doc.lines().find(|l| l.contains("later.list")).unwrap();
        let from = doc.find("{\"ok\":true,\"items\"").unwrap();
        let answer = &doc[from..from + doc[from..].find('`').unwrap()];
        let mut a: Value = serde_json::from_str(answer).unwrap();
        a["items"][0]["id"] = "x".into();
        a["items"][0]["when"] = (NOW + DAY).into();
        let mut s = Scheduled::default();
        s.read();
        s.listed(Some(&a), Instant::now());
        assert_eq!(
            rows(&s),
            [LaterRow {
                id: "x".into(),
                name: "Living room blind to 20%".into(),
                detail: format!("Tomorrow {} · asked in: Kitchen", hm(NOW)),
                note: String::new(),
                bad: false,
                button: "cancel",
            }]
        );
        assert_eq!(s.coming(), 1);
    }

    #[test]
    fn a_row_says_when_how_often_and_what_is_wrong() {
        let l = en();
        let t = hm(NOW);
        let row = |more: Value| {
            let s = with(vec![item("a", more)]);
            let r = rows(&s).remove(0);
            (r.detail, r.note, r.bad)
        };
        let detail = |more: Value| row(more).0;
        assert_eq!(
            detail(json!({"when": NOW + 60, "repeat": "daily", "room": null})),
            format!("Today {} · every day", hm(NOW + 60))
        );
        // 9 November 2026 is a Monday.
        assert_eq!(
            detail(json!({"repeat": "weekly", "room": null})),
            format!("Tomorrow {t} · every Monday")
        );
        assert_eq!(
            detail(json!({"when": NOW + 6 * DAY, "repeat": "weekend", "room": null})),
            format!("14 Nov {t} · Saturday and Sunday")
        );
        // Switched off, it has no next time; a single one has nothing else to tell it by.
        let off = |repeat: &str| detail(json!({"status": "switched_off", "repeat": repeat}));
        assert_eq!(off("weekly"), "Every Monday · asked in: Kitchen");
        assert_eq!(off("once"), format!("Tomorrow {t} · asked in: Kitchen"));
        assert_eq!(
            row(json!({"status": "missed", "last": NOW - DAY, "repeat": "daily"})),
            (
                format!("Tomorrow {t} · every day · asked in: Kitchen"),
                l.text("later_missed")
                    .replace("{when}", &format!("yesterday {t}")),
                true
            )
        );
        for (status, key, bad) in [
            ("running", "later_running", false),
            ("switched_off", "later_switched_off", true),
            ("unknown", "later_unknown", false),
            ("new_in_v9", "later_unknown", false),
        ] {
            let (_, note, b) = row(json!({"status": status}));
            assert_eq!((note.as_str(), b), (l.text(key), bad), "{status}");
        }
        let (_, note, bad) = row(json!({"missing": ["light.x"]}));
        assert_eq!((note.as_str(), bad), (l.text("later_missing"), true));
        // Changed by hand: its name, where it is cancelled, and no button.
        let edited =
            json!({"edited": true, "when": null, "last": null, "repeat": null, "room": null});
        let s = with(vec![item("a", edited)]);
        let r = rows(&s).remove(0);
        assert_eq!((r.detail.as_str(), r.button), ("", ""));
        assert_eq!(r.note, l.text("later_edited"));
        assert_eq!(s.coming(), 0);
    }

    #[test]
    fn cancel_is_asked_twice() {
        let t0 = Instant::now();
        let mut s = with(vec![item("a", json!({})), item("b", json!({}))]);
        let buttons = |s: &Scheduled| rows(s).iter().map(|r| r.button).collect::<Vec<_>>();
        assert_eq!(s.touched("a", t0), Touch::Nothing);
        assert_eq!(buttons(&s), ["sure", "cancel"]);
        // Another row, or time, takes the question back.
        assert_eq!(s.touched("b", t0), Touch::Nothing);
        assert_eq!(buttons(&s), ["cancel", "sure"]);
        assert!(!s.tick(t0 + ARMED_FOR - Duration::from_millis(1)));
        assert!(s.tick(t0 + ARMED_FOR));
        assert_eq!(buttons(&s), ["cancel", "cancel"]);
        s.touched("a", t0);
        assert_eq!(s.touched("a", t0), Touch::Cancel("a".into()));
        assert!(s.cancelling("a", None));
        assert_eq!(buttons(&s), ["busy", "cancel"]);
        assert_eq!(s.touched("a", t0), Touch::Nothing, "on its way");
        assert!(!s.cancelling("a", None));
        assert_eq!(
            s.cancelled("a", Some(&json!({"ok": true})), false),
            Cancelled::Gone
        );
        assert_eq!(rows(&s).len(), 1);
        assert_eq!(s.touched("gone", t0), Touch::Nothing);
        // The pad is a question already; one changed by hand has no button.
        let mut s = with(vec![
            item("a", json!({"pin": true})),
            item("e", json!({"edited": true})),
        ]);
        assert_eq!(
            s.touched("a", t0),
            Touch::Pin("a".into(), "Command a".into())
        );
        assert_eq!(s.touched("e", t0), Touch::Nothing);
    }

    #[test]
    fn a_cancellation_that_fails_says_why() {
        let t0 = Instant::now();
        let l = en();
        let refuse = |code: &str| json!({"ok": false, "code": code, "error": "for the model"});
        for (answer, code) in [
            (Some(refuse("refused")), "refused"),
            (Some(refuse("not_admin")), "not_admin"),
            (Some(json!({"ok": false, "error": "?"})), "refused"),
            (None, "unreachable"),
        ] {
            let mut s = with(vec![item("a", json!({}))]);
            s.cancelling("a", None);
            assert_eq!(s.cancelled("a", answer.as_ref(), true), Cancelled::OnRow);
            let r = rows(&s).remove(0);
            assert_eq!((r.button, r.bad), ("cancel", true), "{code}");
            assert_eq!(r.note, not_cancelled(&l, code));
            assert!(!r.note.contains("model"));
            // The next touch is another try.
            s.touched("a", t0);
            assert_eq!(rows(&s)[0].note, "");
            // From a card: said on a card.
            s.cancelling("a", Some("Lamp off"));
            assert_eq!(
                s.cancelled("a", answer.as_ref(), true),
                Cancelled::Say("Lamp off".into(), code.into())
            );
        }
        // Gone meanwhile is what was wanted; the PIN after the list was read is asked now.
        let mut s = with(vec![item("a", json!({})), item("b", json!({}))]);
        s.cancelling("a", None);
        assert_eq!(
            s.cancelled("a", Some(&refuse("gone")), true),
            Cancelled::Gone
        );
        s.cancelling("b", None);
        assert_eq!(
            s.cancelled("b", Some(&refuse("pin")), true),
            Cancelled::Pin {
                id: "b".into(),
                name: "Command b".into(),
                on_page: true
            }
        );
        assert_eq!(rows(&s).len(), 1);
        // The brain asks for a PIN that the body does not have (the mode is off): no pad.
        s.cancelling("b", None);
        assert_eq!(
            s.cancelled("b", Some(&refuse("pin")), false),
            Cancelled::OnRow
        );
        assert!(rows(&s)[0].note.contains("PIN"));
    }

    #[test]
    fn a_list_that_cannot_be_read_says_why() {
        let l = en();
        let now = Instant::now();
        let view = |answer: Option<Value>| {
            let mut s = with(vec![item("a", json!({}))]);
            s.read();
            assert_eq!(rows(&s).len(), 1, "the old one until the new one is here");
            s.listed(answer.as_ref(), now);
            assert_eq!(s.coming(), 0);
            s.view(&l, "Alfred", NOW)
        };
        let refuse = |code: &str| Some(json!({"ok": false, "code": code, "error": "x"}));
        for (answer, key, retry) in [
            (refuse("unreachable"), "later_unreachable", true),
            (refuse("new_in_v9"), "later_unreachable", true),
            (None, "later_unreachable", true),
            (refuse("not_admin"), "later_not_admin", false),
        ] {
            let v = view(answer);
            assert_eq!(v.note, l.text(key).replace("{name}", "Alfred"));
            assert_eq!((v.retry, v.none, v.rows.len()), (retry, false, 0), "{key}");
        }
        // A brain that does not know them: nothing about them.
        let old = view(Some(
            json!({"ok": false, "error": "unknown command \"later.list\""}),
        ));
        assert_eq!((old.note.as_str(), old.none), ("", true));
        // Trying again is what the page says then.
        let mut s = Scheduled::default();
        assert!(s.view(&l, "Alfred", NOW).reading);
        s.read();
        s.listed(None, now);
        s.read();
        assert!(s.view(&l, "Alfred", NOW).reading);
        // The brain away, then back.
        let mut s = with(vec![item("a", json!({}))]);
        s.brain(true);
        assert_eq!(rows(&s).len(), 1);
        s.brain(false);
        assert!(s.view(&l, "Alfred", NOW).note.contains("Alfred"));
        s.brain(true);
        assert!(s.view(&l, "Alfred", NOW).reading && s.read_for_tile(now));
        // Empty.
        let v = with(vec![]).view(&l, "Alfred", NOW);
        assert_eq!((v.none, v.note.as_str(), v.retry), (true, "", false));
    }

    /// One request at a time; what changed while it was on its way is read after it.
    #[test]
    fn the_list_is_read_once_at_a_time() {
        let now = Instant::now();
        let empty = json!({"ok": true, "items": []});
        let mut s = Scheduled::default();
        assert!(s.read_for_tile(now));
        assert!(!s.read_for_tile(now), "on its way");
        assert!(!s.listed(Some(&empty), now), "a tile does not ask twice");
        assert!(!s.read_for_tile(now + TILE_EVERY / 2));
        assert!(s.read_for_tile(now + TILE_EVERY));
        assert!(!s.read());
        assert!(!s.read());
        assert!(s.listed(Some(&empty), now), "again, once");
        assert!(!s.listed(Some(&empty), now));
    }

    #[test]
    fn a_list_is_old_once_a_command_was_due() {
        let t0 = Instant::now();
        let mut s = with(vec![item("a", json!({"when": NOW + 60}))]);
        let at =
            |s: &Scheduled, secs: u64| s.stale(t0 + Duration::from_secs(secs), NOW + secs as i64);
        assert!(!at(&s, 59));
        assert!(at(&s, 70));
        s.read();
        assert!(!at(&s, 70), "being read");
        s.listed(
            Some(&json!({"ok": true, "items": [item("a", json!({"when": NOW + 60}))]})),
            t0 + Duration::from_secs(70),
        );
        assert!(!at(&s, 90), "read after its time: as Home Assistant says");
    }

    #[test]
    fn every_code_of_the_brain_has_its_words() {
        let src = include_str!("../../../brain/src/agent/planned.rs");
        let codes: Vec<&str> = src
            .split("pub fn code(self)")
            .nth(1)
            .and_then(|s| s.split("\n    }\n").next())
            .unwrap()
            .split('"')
            .skip(1)
            .step_by(2)
            .collect();
        assert!(
            codes.contains(&"not_loaded") && codes.len() == 11,
            "{codes:?}"
        );
        for lang in ["en", "it", "de", "nl"] {
            let l = locale::load(&locale::repo_locales(), lang).unwrap();
            for code in &codes {
                assert_ne!(why(&l, code), "", "{lang}: {code}");
            }
            assert_eq!(why(&l, "new_in_v9"), "");
            for which in ["", "few", "sure", "busy", "refused"] {
                let v = demo(&l, which, NOW).view(&l, "Alfred", NOW);
                assert!(
                    v.rows.iter().all(|r| !r.name.starts_with("later_")),
                    "{lang}"
                );
            }
        }
    }
}
