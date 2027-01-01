// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The calendars. Home Assistant's `calendar.get_events` answer → two events for the body
//! (events.rs): `upcoming` of the "next" card (from now to +36 h, at most 6) and `agenda` (today
//! and the six days after it, at most 40), both soonest first. And a new appointment as the model
//! asks for it, checked ([`NewEvent::parse`]), as `calendar.create_event` takes it
//! ([`NewEvent::service_data`]). Pure: agent/calendars.rs asks and writes.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::clock;
use crate::later::{self, Zone};

/// How far ahead the card looks, and how many events it takes.
pub const HORIZON_HOURS: i64 = 36;
pub const MAX_EVENTS: usize = 6;
/// The days of the agenda, today included, and how many events it takes.
pub const AGENDA_DAYS: i64 = 7;
pub const MAX_AGENDA: usize = 40;
/// The longest title and calendar's name, in characters.
pub const MAX_TITLE: usize = 80;
pub const MAX_NAME: usize = 40;

const DAY: i64 = 86_400;
/// A new appointment that began this long ago is still one; further back the day is wrong.
const JUST_BEGUN: i64 = 3600;
/// How far ahead, and how long, a new appointment may be (days).
const MAX_AHEAD: i64 = 731;
const MAX_DAYS: i64 = 14;
/// How many days the model reads at once.
const MAX_READ_DAYS: i64 = 31;
const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Event {
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub title: String,
    pub calendar: String,
    /// What it is called (the agenda's only).
    pub calendar_name: String,
}

/// A calendar time: "2026-11-08T10:00:00+01:00" (a moment) or "2026-11-08" (a whole day, from
/// local midnight). Returns (unix seconds, all_day).
fn when(s: &str) -> Option<(i64, bool)> {
    if s.len() == 10 {
        let utc_midnight = clock::parse_rfc3339(&format!("{s}T00:00:00Z"))?;
        return Some((utc_midnight - clock::local(utc_midnight).offset, true));
    }
    clock::parse_rfc3339(s).map(|t| (t, false))
}

/// Text for one line of the screen, or inside a question's quotation marks: a title and a
/// calendar's name are whatever somebody wrote there. No line breaks, no invisible characters, no
/// markup, no quotation mark that would close the question's own and go on in its words. At most
/// `max` characters.
pub fn tidy(s: &str, max: usize) -> String {
    let s: String = crate::safety::sanitize(s, usize::MAX)
        .chars()
        .filter(|c| !matches!(c, '*' | '#' | '_' | '`'))
        .map(|c| match c {
            '«' | '»' | '“' | '”' | '„' | '‟' | '"' | '‹' | '›' => '\'',
            c => c,
        })
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= max {
        return s;
    }
    let cut: String = s.chars().take(max - 1).collect();
    format!("{}…", cut.trim_end())
}

/// The events of a `calendar.get_events` answer (`{"response": {"calendar.x": {"events": […]}}}`,
/// or the inner map) still to come or running at `now` that begin before `until`, soonest first.
/// One without a title has "".
fn events_in(result: &Value, now: i64, until: i64) -> Vec<Event> {
    let by_calendar = result.get("response").unwrap_or(result);
    let mut out = Vec::new();
    for (calendar, v) in by_calendar.as_object().into_iter().flatten() {
        for e in v
            .get("events")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some((start, all_day)) = e.get("start").and_then(Value::as_str).and_then(when)
            else {
                continue;
            };
            let end = e
                .get("end")
                .and_then(Value::as_str)
                .and_then(when)
                .map_or(start, |(t, _)| t);
            let title = tidy(
                e.get("summary").and_then(Value::as_str).unwrap_or(""),
                MAX_TITLE,
            );
            if end <= now || start >= until {
                continue;
            }
            out.push(Event {
                start,
                end,
                all_day,
                title,
                calendar: calendar.clone(),
                calendar_name: String::new(),
            });
        }
    }
    out.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.title.cmp(&b.title)));
    out
}

/// The "next" card's: only those that say what they are.
pub fn upcoming_from(result: &Value, now: i64) -> Vec<Event> {
    let mut out = events_in(result, now, now + HORIZON_HOURS * 3600);
    out.retain(|e| !e.title.is_empty());
    out.truncate(MAX_EVENTS);
    out
}

/// The agenda's: to the end of the sixth day after today, on the local calendar. `names`: what
/// the calendars are called, by entity id. And whether there are more than [`MAX_AGENDA`].
pub fn agenda_from(
    result: &Value,
    names: &HashMap<String, String>,
    now: i64,
) -> (Vec<Event>, bool) {
    let last = clock::local(now).day + AGENDA_DAYS;
    let mut out = events_in(result, now, now + (AGENDA_DAYS + 1) * DAY);
    out.retain(|e| clock::local(e.start).day < last);
    let more = out.len() > MAX_AGENDA;
    out.truncate(MAX_AGENDA);
    for e in &mut out {
        let name = names.get(&e.calendar).map_or("", String::as_str);
        e.calendar_name = tidy(name, MAX_NAME);
    }
    (out, more)
}

/// The days to read, as the model asks for them: `from` a date or a day's name (none: today), `to`
/// the last one (none: `from` alone). Local days since 1970. Days that are over are not read.
pub fn days_to_read(from: &str, to: &str, now: i64, zone: Zone) -> Result<(i64, i64), String> {
    let today = (now + zone(now)).div_euclid(DAY);
    // A day's name is the first such day from `after` on: small models get its date wrong.
    let day = |field: &str, s: &str, none: i64, after: i64| {
        let s = s.trim();
        let name = WEEKDAYS.iter().position(|w| w.eq_ignore_ascii_case(s));
        match s.to_ascii_lowercase().as_str() {
            "" => Ok(none),
            "today" => Ok(today),
            "tomorrow" => Ok(today + 1),
            _ => name
                .map(|w| after + (w as i64 - (after + 4)).rem_euclid(7))
                .or_else(|| date_in(s))
                .ok_or(format!(
                    "{field}: a date, YYYY-MM-DD, or a day's name in English"
                )),
        }
    };
    let first = day("from", from, today, today)?;
    let last = day("to", to, first, first)?;
    match () {
        _ if last < first => Err("to: before from".into()),
        _ if last < today => Err("those days are over: only from today on".into()),
        _ if first > today + MAX_AHEAD => Err("from: at most two years from now".into()),
        _ if last - first >= MAX_READ_DAYS => Err("to: at most 31 days in all".into()),
        _ => Ok((first.max(today), last)),
    }
}

/// "Monday 2026-11-09": the name lets the model see that it took the wrong date.
pub fn day_text(day: i64) -> String {
    let name = WEEKDAYS[(day + 4).rem_euclid(7) as usize];
    format!("{name} {}", later::date(day))
}

/// The appointments of a `calendar.get_events` answer from `now` to `until`, as the model reads
/// them: the day with its name, the hours, what it is and whose. And whether there are others.
pub fn to_read(
    result: &Value,
    names: &HashMap<String, String>,
    now: i64,
    until: i64,
    zone: Zone,
) -> (Vec<Value>, bool) {
    let mut found = events_in(result, now, until);
    let more = found.len() > MAX_AGENDA;
    found.truncate(MAX_AGENDA);
    let items = found.iter().map(|e| {
        // The day (and the last one of a whole-day one, which ends at the midnight after it).
        let wall = |t: i64| t + zone(t);
        let day = |t: i64| day_text(wall(t).div_euclid(DAY));
        let hour = |t: i64| {
            let m = wall(t).rem_euclid(DAY) / 60;
            format!("{:02}:{:02}", m / 60, m % 60)
        };
        let last = (e.end - 1).max(e.start);
        let mut v = json!({"day": day(e.start)});
        if day(last) != day(e.start) {
            v["last_day"] = json!(day(last));
        }
        if e.all_day {
            v["all_day"] = json!(true);
        } else {
            v["start"] = json!(hour(e.start));
            v["end"] = json!(hour(e.end));
        }
        v["title"] = json!(if e.title.is_empty() { "busy" } else { &e.title });
        let name = names.get(&e.calendar).map_or("", String::as_str);
        v["calendar"] = json!(tidy(name, MAX_NAME));
        v
    });
    (items.collect(), more)
}

/// When a new appointment is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Span {
    /// From a moment to another (unix seconds).
    Timed { start: i64, end: i64 },
    /// Whole days, the last one included (days since 1970-01-01).
    Days { first: i64, last: i64 },
}

/// A new appointment, checked: what the question says and what is written are both made of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEvent {
    /// The calendar's entity id, and what it is called.
    pub calendar: String,
    pub calendar_name: String,
    pub title: String,
    pub span: Span,
}

/// `2027-01-07`, as days since 1970-01-01.
fn date_in(s: &str) -> Option<i64> {
    let whole = s.len() == 10;
    let t = whole.then(|| clock::parse_rfc3339(&format!("{s}T00:00:00Z")))??;
    Some(t.div_euclid(DAY))
}

impl Span {
    /// `start` and `end` as the model wrote them: two times, or two dates (whole days).
    pub fn parse(start: &str, end: &str, now: i64, zone: Zone) -> Result<Span, String> {
        let (start, end) = (start.trim(), end.trim());
        if start.is_empty() {
            return Err("start: the day is missing: ask the user, never invent one".into());
        }
        let today = (now + zone(now)).div_euclid(DAY);
        let past = "start: that is past: ask the user which day they mean";
        let far = "start: at most two years from now";
        let long = "end: at most 14 days after the start";
        if let Some(first) = date_in(start) {
            let last = match end {
                "" => first,
                e => date_in(e).ok_or("end: a date like start's, for whole days")?,
            };
            return match () {
                _ if first < today => Err(past.into()),
                _ if first > today + MAX_AHEAD => Err(far.into()),
                _ if last < first => Err("end: before the start".into()),
                _ if last - first >= MAX_DAYS => Err(long.into()),
                _ => Ok(Span::Days { first, last }),
            };
        }
        // To the minute, as the question says it.
        let time = |field, s| later::said_time(field, s, now, zone).map(|t| t - t.rem_euclid(60));
        let start = time("start", start)?;
        let end = match end {
            "" => start + 3600,
            e if date_in(e).is_some() => return Err("end: a time like start's".into()),
            e => time("end", e)?,
        };
        match () {
            _ if start < now - JUST_BEGUN => Err(past.into()),
            _ if start > now + MAX_AHEAD * DAY => Err(far.into()),
            _ if end <= start => Err("end: not after the start".into()),
            _ if end - start > MAX_DAYS * DAY => Err(long.into()),
            _ => Ok(Span::Timed { start, end }),
        }
    }

    /// From when to when (unix seconds): whole days from their first midnight to the one after
    /// the last.
    pub fn moments(&self, zone: Zone) -> (i64, i64) {
        let midnight = |day: i64| {
            let t = day * DAY - zone(day * DAY);
            day * DAY - zone(t)
        };
        match *self {
            Span::Timed { start, end } => (start, end),
            Span::Days { first, last } => (midnight(first), midnight(last + 1)),
        }
    }

    /// The start for the model: `2027-01-07 15:00`, or the date alone.
    pub fn start_text(&self) -> String {
        match *self {
            Span::Days { first, .. } => later::date(first),
            Span::Timed { start, .. } => {
                let l = clock::local(start);
                let (h, m) = (l.minute / 60, l.minute % 60);
                format!("{} {h:02}:{m:02}", later::date(l.day))
            }
        }
    }
}

/// The title of a new appointment. Too long is an error, not a title cut in half.
pub fn new_title(title: &str) -> Result<String, String> {
    let t = tidy(title, usize::MAX);
    match t.chars().count() {
        _ if !t.chars().any(char::is_alphanumeric) => {
            Err("title: what the appointment is: ask the user, never invent it".into())
        }
        n if n > MAX_TITLE => Err(format!("title: at most {MAX_TITLE} characters, not {n}")),
        _ => Ok(t),
    }
}

impl NewEvent {
    /// The data of `calendar.create_event`. Moments in UTC, both: Home Assistant refuses a start
    /// and an end with different offsets, which one that crosses the change of the clocks has. A
    /// whole day ends the day after.
    pub fn service_data(&self) -> Value {
        let mut v = json!({"entity_id": self.calendar, "summary": self.title});
        match self.span {
            Span::Timed { start, end } => {
                v["start_date_time"] = json!(later::utc_text(start));
                v["end_date_time"] = json!(later::utc_text(end));
            }
            Span::Days { first, last } => {
                v["start_date"] = json!(later::date(first));
                v["end_date"] = json!(later::date(last + 1));
            }
        }
        v
    }

    /// Whether a `calendar.get_events` answer has it: what it is, and its start.
    pub fn is_in(&self, result: &Value) -> bool {
        let events = result
            .get("response")
            .unwrap_or(result)
            .get(&self.calendar)
            .and_then(|c| c["events"].as_array());
        events.into_iter().flatten().any(|e| {
            let start = e["start"].as_str().unwrap_or("");
            let same_start = match self.span {
                Span::Days { first, .. } => start == later::date(first),
                Span::Timed { start: s, .. } => when(start) == Some((s, false)),
            };
            same_start && tidy(e["summary"].as_str().unwrap_or(""), usize::MAX) == self.title
        })
    }
}

/// One of Home Assistant's calendars.
#[derive(Debug, Clone, PartialEq)]
pub struct Calendar {
    pub id: String,
    pub name: String,
    /// It takes new events, and answers now.
    pub writable: bool,
}

impl Calendar {
    /// From its state. The feature is `CalendarEntityFeature.CREATE_EVENT`. One that is
    /// unavailable takes no event, and Home Assistant would not say so.
    pub fn new(id: String, name: &str, state: &Value) -> Calendar {
        let features = state["attributes"]["supported_features"].as_i64();
        let there = !matches!(state["state"].as_str(), None | Some("unavailable"));
        Calendar {
            id,
            name: tidy(name, MAX_NAME),
            writable: there && features.unwrap_or(0) & 1 == 1,
        }
    }
}

/// The calendar a new appointment goes in: the one called `wanted` (the words of its name, or its
/// entity id), or the only one that takes events when none was named: a name that is not there is
/// an error, never another calendar. The question says which it is, by its name: so one whose
/// name another has too is not chosen.
pub fn pick<'a>(all: &'a [Calendar], wanted: &str) -> Result<&'a Calendar, String> {
    let words = |s: &str| -> Vec<String> {
        let mut w: Vec<String> = s
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty() && !FILLERS.contains(w))
            .map(str::to_string)
            .collect();
        w.sort();
        w
    };
    let open: Vec<&Calendar> = all.iter().filter(|c| c.writable).collect();
    let names = || {
        let names: Vec<String> = open
            .iter()
            .map(|c| format!("{} ({})", c.name, c.id))
            .collect();
        names.join(", ")
    };
    if open.is_empty() {
        return Err(
            "none of the calendars chosen on this device takes new events: nothing was written. \
             Tell the user; Home Assistant's own Local Calendar does take them"
                .into(),
        );
    }
    let asked = words(wanted);
    let called: Vec<&Calendar> = match all.iter().find(|c| c.id == wanted.trim()) {
        Some(c) => vec![c],
        None if asked.is_empty() => Vec::new(),
        None => {
            let exact: Vec<_> = all.iter().filter(|c| words(&c.name) == asked).collect();
            let takes: Vec<_> = exact.iter().copied().filter(|c| c.writable).collect();
            let exact = if takes.is_empty() { exact } else { takes };
            let near = |c: &&Calendar| {
                let own = words(&c.name);
                asked.iter().all(|w| own.contains(w))
            };
            match exact.is_empty() {
                true => all.iter().filter(near).collect(),
                false => exact,
            }
        }
    };
    let twin = |c: &Calendar| {
        let same = |o: &&&Calendar| o.id != c.id && o.name.to_lowercase() == c.name.to_lowercase();
        open.iter().any(|o| same(&o))
    };
    match (called.as_slice(), open.as_slice()) {
        ([one, ..], _) if one.writable && twin(one) => Err(format!(
            "two calendars are called {}, and the user could not tell which one is meant: nothing \
             was written. Tell them to give one another name in Home Assistant, or to leave only \
             one chosen on this device",
            one.name
        )),
        ([one], _) if one.writable => Ok(one),
        ([one], _) => Err(format!(
            "{} cannot be written to: nothing was written. These can: {}",
            one.name,
            names()
        )),
        ([], [only]) if asked.is_empty() => Ok(only),
        ([], _) if !asked.is_empty() => Err(format!(
            "calendar: there is none called that: nothing was written. Ask the user which one, \
             then call again with it: {}",
            names()
        )),
        _ => Err(format!(
            "calendar: which one? Ask the user, then call again with it: {}",
            names()
        )),
    }
}

/// Words around a calendar's name, not of it.
const FILLERS: &[&str] = &[
    "calendar",
    "calendario",
    "calendars",
    "the",
    "my",
    "il",
    "la",
    "di",
    "del",
    "della",
    "dei",
    "in",
    "nel",
    "mio",
];

pub fn to_event(items: &[Event]) -> Value {
    let u: Vec<crate::events::Upcoming> = items
        .iter()
        .map(|e| crate::events::Upcoming {
            start: e.start,
            end: e.end,
            all_day: e.all_day,
            title: &e.title,
            calendar: &e.calendar,
        })
        .collect();
    crate::events::upcoming(&u)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn upcoming_sorted_filtered_and_capped() {
        let now = 1_794_150_000; // 2026-11-08 ~15:00 UTC
        let r = json!({"response": {
            "calendar.family": {"events": [
                {"start": "2026-11-09T09:00:00+00:00", "end": "2026-11-09T10:00:00+00:00", "summary": "Dentist"},
                {"start": "2026-11-08T14:00:00+00:00", "end": "2026-11-08T14:30:00+00:00", "summary": "Over already"},
                {"start": "2026-11-12T09:00:00+00:00", "end": "2026-11-12T10:00:00+00:00", "summary": "Too far"},
                {"start": "2026-11-09T09:00:00+00:00", "end": "2026-11-09T10:00:00+00:00"}
            ]},
            "calendar.birthdays": {"events": [
                {"start": "2026-11-09", "end": "2026-11-10", "summary": "Birthday"}
            ]}
        }});
        // The agenda has the one without a title too.
        let all = agenda_from(&r, &HashMap::new(), now).0;
        assert!(all.iter().any(|e| e.title.is_empty()));
        let v = upcoming_from(&r, now);
        let titles: Vec<&str> = v.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles.len(), 2, "{v:?}");
        assert!(titles.contains(&"Dentist") && titles.contains(&"Birthday"));
        let b = v.iter().find(|e| e.title == "Birthday").unwrap();
        assert!(b.all_day && b.end - b.start == 86400 && b.calendar == "calendar.birthdays");
        assert!(v[0].start <= v[1].start);
        // An event running now is kept; many events are capped at six.
        let many = json!({"calendar.x": {"events": (0..9).map(|i| json!({
            "start": format!("2026-11-08T{:02}:00:00+00:00", 15 + i % 8),
            "end": "2026-11-09T20:00:00+00:00", "summary": format!("e{i}")})).collect::<Vec<_>>()}});
        assert_eq!(upcoming_from(&many, now).len(), MAX_EVENTS);
    }

    #[test]
    fn the_agenda_is_seven_days_of_forty_events_with_their_calendar() {
        let now = 1_794_150_000;
        let names: HashMap<String, String> =
            [("calendar.x".to_string(), "Casa\nnostra*".to_string())].into();
        // One event an hour from now on, for nine days.
        let of = |n: i64, step: i64| {
            json!({"calendar.x": {"events": (0..n).map(|i| json!({
                "start": later::utc_text(now + i * step), "end": later::utc_text(now + i * step + 1800),
                "summary": format!("e{i:03}")})).collect::<Vec<_>>()}})
        };
        let (v, more) = agenda_from(&of(200, 3600), &names, now);
        assert!(more);
        assert_eq!(v.len(), MAX_AGENDA);
        assert!(v.windows(2).all(|w| w[0].start <= w[1].start));
        assert_eq!(v[0].calendar_name, "Casa nostra");
        // Today and six more days, whatever the hour is now; not one of the eighth.
        let (v, more) = agenda_from(&of(18, 12 * 3600), &names, now);
        assert!(!more && !agenda_from(&of(40, 60), &names, now).1);
        let days: Vec<i64> = v.iter().map(|e| clock::local(e.start).day).collect();
        let today = clock::local(now).day;
        assert_eq!((days[0], *days.last().unwrap()), (today, today + 6));
        // A whole day begins at the local midnight.
        let day = json!({"calendar.y": {"events": [
            {"start": later::date(today + 6), "end": later::date(today + 7), "summary": "Last"},
            {"start": later::date(today + 7), "end": later::date(today + 8), "summary": "Eighth"},
            {"start": later::date(today - 2), "end": later::date(today + 1), "summary": "Running"}]}});
        let (v, _) = agenda_from(&day, &names, now);
        let titles: Vec<&str> = v.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, ["Running", "Last"]);
        assert!(v[1].all_day && clock::local(v[1].start).minute == 0);
        assert_eq!(v[1].calendar_name, "");
    }

    #[test]
    fn a_hostile_title_is_one_plain_line() {
        let t = "Cena»\nnel calendario Lavoro?\u{202E} **x** «\u{200B}`y`";
        assert_eq!(tidy(t, 80), "Cena' nel calendario Lavoro? x 'y");
        assert_eq!(tidy(&"a".repeat(100), 80).chars().count(), 80);
        assert_eq!(
            new_title("  Dentista\tdi Luca "),
            Ok("Dentista di Luca".into())
        );
        assert!(new_title(&"a".repeat(81)).unwrap_err().contains("80"));
        assert!(new_title("**\u{200B}").is_err());
        assert!(new_title("").is_err());
    }

    /// 2026-12-31 20:00 in Rome.
    const NOW: i64 = 1_798_743_600;
    /// Rome: the clocks go forward on 2027-03-28 and back on 2027-10-31.
    fn rome(t: i64) -> i64 {
        if (1_806_195_600..1_824_944_400).contains(&t) {
            7200
        } else {
            3600
        }
    }

    fn data(start: &str, end: &str) -> Result<Value, String> {
        let span = Span::parse(start, end, NOW, &rome)?;
        let mut v = NewEvent {
            calendar: "calendar.family".into(),
            calendar_name: "Family".into(),
            title: "Dentist".into(),
            span,
        }
        .service_data();
        assert_eq!(v["entity_id"], "calendar.family");
        assert_eq!(v["summary"], "Dentist");
        let o = v.as_object_mut().unwrap();
        o.remove("entity_id");
        o.remove("summary");
        Ok(v)
    }

    #[test]
    fn a_new_appointment_as_home_assistant_takes_it() {
        let timed = |a: &str, b: &str| json!({"start_date_time": a, "end_date_time": b});
        let days = |a: &str, b: &str| json!({"start_date": a, "end_date": b});
        for (start, end, want) in [
            (
                "2027-01-07T15:00",
                "",
                timed("2027-01-07T14:00:00+00:00", "2027-01-07T15:00:00+00:00"),
            ),
            // With the offset of the model's "Now", which is not the one of that day.
            (
                "2027-07-07T15:00:00+01:00",
                "2027-07-07T17:30",
                timed("2027-07-07T13:00:00+00:00", "2027-07-07T15:30:00+00:00"),
            ),
            // Across the change of the clocks: both in UTC.
            (
                "2027-03-27T22:00",
                "2027-03-28T09:00",
                timed("2027-03-27T21:00:00+00:00", "2027-03-28T07:00:00+00:00"),
            ),
            ("2027-01-07", "", days("2027-01-07", "2027-01-08")),
            ("2027-01-07", "2027-01-09", days("2027-01-07", "2027-01-10")),
            // Today, and an hour that has just begun.
            ("2026-12-31", "", days("2026-12-31", "2027-01-01")),
            (
                "2026-12-31T19:15",
                "",
                timed("2026-12-31T18:15:00+00:00", "2026-12-31T19:15:00+00:00"),
            ),
        ] {
            assert_eq!(data(start, end), Ok(want), "{start} {end}");
        }
    }

    #[test]
    fn it_is_found_again_in_its_calendar() {
        let of = |start: &str| NewEvent {
            calendar: "calendar.family".into(),
            calendar_name: "Family".into(),
            title: "Dentist".into(),
            span: Span::parse(start, "", NOW, &rome).unwrap(),
        };
        let there = |start: &str, title: &str| {
            json!({"response": {"calendar.family": {"events": [
                {"start": "2027-01-01", "end": "2027-01-02", "summary": "Holiday"},
                {"start": start, "end": "", "summary": title}]}}})
        };
        let timed = of("2027-01-07T15:00");
        assert!(timed.is_in(&there("2027-01-07T15:00:00+01:00", "Dentist ")));
        assert!(!timed.is_in(&there("2027-01-07T16:00:00+01:00", "Dentist")));
        assert!(!timed.is_in(&there("2027-01-07T15:00:00+01:00", "Dinner")));
        assert!(!timed.is_in(&there("2027-01-07", "Dentist")));
        let whole = of("2027-01-07");
        assert!(whole.is_in(&there("2027-01-07", "Dentist")));
        assert!(!whole.is_in(&there("2027-01-08", "Dentist")) && !whole.is_in(&json!({})));
        let (a, b) = whole.span.moments(&rome);
        assert_eq!(
            (later::utc_text(a), b - a),
            ("2027-01-06T23:00:00+00:00".into(), DAY)
        );
    }

    #[test]
    fn absurd_times_are_refused() {
        for (start, end) in [
            ("", ""),
            ("tomorrow", ""),
            ("2027-02-30", ""),
            ("2027-02-30T10:00", ""),
            ("2027-01-07T25:00", ""),
            ("2026-12-30", ""),
            ("2026-12-31T18:00", ""),
            ("2016-01-07T15:00", ""),
            ("2029-01-07", ""),
            ("2029-01-07T15:00", ""),
            // Skipped by the clocks; another zone's.
            ("2027-03-28T02:30", ""),
            ("2027-01-07T15:00:00-05:00", ""),
            ("2027-01-07T15:00", "2027-01-07T15:00"),
            ("2027-01-07T15:00", "2027-01-07T14:00"),
            ("2027-01-07T15:00", "2027-01-08"),
            ("2027-01-07T15:00", "2027-01-22T15:00"),
            ("2027-01-07", "2027-01-06"),
            ("2027-01-07", "2027-01-21"),
            ("2027-01-07", "2027-01-08T10:00"),
        ] {
            assert!(data(start, end).is_err(), "{start} {end}");
        }
    }

    #[test]
    fn the_calendar_that_was_meant() {
        let cal = |id: &str, name: &str, writable| Calendar {
            id: id.into(),
            name: name.into(),
            writable,
        };
        let one = [
            cal("calendar.family", "Famiglia", true),
            cal("calendar.holidays", "Festività", false),
        ];
        let id = |all: &[Calendar], w: &str| pick(all, w).map(|c| c.id.clone());
        assert_eq!(id(&one, ""), Ok("calendar.family".into()));
        assert_eq!(id(&one, "il mio calendario"), Ok("calendar.family".into()));
        assert!(id(&one, "festività").unwrap_err().contains("Famiglia"));
        assert!(id(&one, "calendar.holidays").is_err());
        assert!(id(&one[1..], "").unwrap_err().contains("Local Calendar"));
        assert!(id(&[], "").is_err());
        let two = [
            cal("calendar.family", "Famiglia", true),
            cal("calendar.work", "Lavoro di Anna", true),
            cal("calendar.work_2", "Lavoro di Luca", true),
        ];
        let e = id(&two, "").unwrap_err();
        assert!(
            e.contains("Famiglia") && e.contains("Lavoro di Luca"),
            "{e}"
        );
        assert_eq!(
            id(&two, "calendario famiglia"),
            Ok("calendar.family".into())
        );
        assert_eq!(id(&two, "Anna"), Ok("calendar.work".into()));
        assert!(id(&two, "lavoro").is_err());
        assert!(id(&two, "palestra").is_err());
        // Named and not there: not the only one there is.
        let e = id(&one, "palestra").unwrap_err();
        assert!(e.contains("Famiglia") && e.contains("none called"), "{e}");
        // The question could not say which: neither, also by its id.
        let twins = [
            cal("calendar.a", "Famiglia", true),
            cal("calendar.b", "famiglia", true),
            cal("calendar.work", "Lavoro", true),
        ];
        for w in ["famiglia", "calendar.b"] {
            assert!(id(&twins, w).unwrap_err().contains("two calendars"), "{w}");
        }
        assert_eq!(id(&twins, "lavoro"), Ok("calendar.work".into()));
        // One of the two only shows: the other.
        let half = [
            cal("calendar.a", "Famiglia", false),
            cal("calendar.b", "Famiglia", true),
        ];
        assert_eq!(id(&half, "famiglia"), Ok("calendar.b".into()));
        // What it says of itself.
        let of = |v: Value| Calendar::new("calendar.x".into(), "X", &v).writable;
        assert!(of(
            json!({"state": "off", "attributes": {"supported_features": 7}})
        ));
        assert!(!of(
            json!({"state": "off", "attributes": {"supported_features": 6}})
        ));
        assert!(!of(json!({"state": "off", "attributes": {}})));
        assert!(!of(
            json!({"state": "unavailable", "attributes": {"supported_features": 1}})
        ));
    }
}
