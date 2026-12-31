// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The agenda: the appointments of today and the six days after, as the brain read them in Home
//! Assistant's calendars (`BrainMsg::Agenda`), and the notice before one begins. Pure: the days
//! and the hours are whatever `local` says.

use locale::Locale;

use super::next::to_come;
use super::screen::short_date;
use crate::brain_link::AgendaItem;

/// Today and the six days after.
pub const DAYS: i64 = 7;

/// The notice before an appointment, in minutes; 0: none, as it is at first.
pub const LEADS: [u32; 6] = [0, 5, 10, 15, 30, 60];

/// The notice's card stays this long after the appointment has begun.
const AFTER_S: i64 = 5 * 60;

/// The body's own cards among Home Assistant's ([`super::cards::HaCards`]): their id.
pub const CARD: &str = "home-companion-agenda-";

/// A unix time as the wall says it: ("14:25", the local day's number).
type Local<'a> = &'a dyn Fn(i64) -> (String, i64);

/// The lead `d` steps after `lead` in [`LEADS`].
pub fn step(lead: u32, d: i32) -> u32 {
    let i = LEADS.iter().position(|l| *l == lead).unwrap_or(0) as i32;
    LEADS[(i + d).clamp(0, LEADS.len() as i32 - 1) as usize]
}

/// The lead's key in the settings' table ("off", "10").
pub fn lead_key(lead: u32) -> String {
    match lead {
        0 => "off".into(),
        m => m.to_string(),
    }
}

pub fn lead_from_key(key: &str) -> Option<u32> {
    LEADS.into_iter().find(|l| lead_key(*l) == key)
}

/// The lead in words ("Off", "10 min").
pub fn lead_text(lead: u32, off: &str) -> String {
    match lead {
        0 => off.to_string(),
        m => format!("{m} min"),
    }
}

/// The appointments still to come, each with the day it is shown on (0 today, at most 6): what
/// has begun is today's. The day's whole ones first, then by the hour.
fn by_day<'a>(items: &'a [AgendaItem], now: i64, local: Local) -> Vec<(i64, &'a AgendaItem)> {
    let today = local(now).1;
    let mut v: Vec<(i64, &AgendaItem)> = items
        .iter()
        .filter(|e| to_come(e.all_day, e.start, e.end, now))
        .map(|e| ((local(e.start).1 - today).max(0), e))
        .filter(|(d, _)| *d < DAYS)
        .collect();
    v.sort_by_key(|(d, e)| (*d, !e.all_day, e.start));
    v
}

/// How many are left today.
pub fn left_today(items: &[AgendaItem], now: i64, local: Local) -> usize {
    by_day(items, now, local)
        .iter()
        .filter(|(d, _)| *d == 0)
        .count()
}

/// A row of the page: a day's title (`day`), or an appointment.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Row {
    pub day: String,
    pub when: String,
    pub title: String,
    pub calendar: String,
}

/// When an appointment shown on day `offset` from today is.
fn when(e: &AgendaItem, offset: i64, now: i64, l: &Locale, local: Local) -> String {
    let shown = local(now).1 + offset;
    // The end is not of it: midnight belongs to the day before.
    let last = e.end.max(e.start + 1) - 1;
    let until = |word: &str, t: &str| l.text(word).replace("{t}", t);
    if local(last).1 > shown && (e.all_day || local(e.start).1 < shown) {
        until("agenda_until_day", &short_date(l, last))
    } else if e.all_day {
        l.text("calendar_all_day").to_string()
    } else if local(e.start).1 < shown {
        until("agenda_until", &local(e.end).0)
    } else {
        local(e.start).0
    }
}

fn day_title(offset: i64, e: &AgendaItem, now: i64, l: &Locale, local: Local) -> String {
    match offset {
        0 => l.text("today").to_string(),
        1 => l.text("agenda_tomorrow").to_string(),
        _ => {
            // 1970-01-01 was a Thursday; the locale's days start on Sunday.
            let day = &l.days[(local(now).1 + offset + 4).rem_euclid(7) as usize];
            let mut c = day.chars();
            let first: String = c.next().into_iter().flat_map(char::to_uppercase).collect();
            format!("{first}{} {}", c.as_str(), short_date(l, e.start))
        }
    }
}

/// The page's rows.
pub fn rows(items: &[AgendaItem], now: i64, l: &Locale, local: Local) -> Vec<Row> {
    let mut out = Vec::new();
    let mut day = None;
    for (offset, e) in by_day(items, now, local) {
        if day.replace(offset) != Some(offset) {
            out.push(Row {
                day: day_title(offset, e, now, l, local),
                ..Row::default()
            });
        }
        out.push(Row {
            day: String::new(),
            when: when(e, offset, now, l, local),
            title: e.title.clone(),
            calendar: e.calendar_name.clone(),
        });
    }
    out
}

/// An appointment's card: the same for the same appointment, another when it is moved.
pub fn card_id(start: i64, title: &str, calendar: &str) -> String {
    // FNV-1a: the title does not go into the log with the id.
    let h = title
        .bytes()
        .chain([0])
        .chain(calendar.bytes())
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
        });
    format!("{CARD}{start}-{:08x}", h as u32)
}

/// A notice to show now.
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub id: String,
    pub start: i64,
    pub title: String,
    /// The card goes away in so many seconds.
    pub seconds: u64,
    /// It is due just now. Not one that was already due the last time anybody looked (after a
    /// restart, for an appointment made at the last moment, with a longer notice): a card, no
    /// sound.
    pub sounds: bool,
}

/// The notices due at `now`, `lead` minutes before: once each (`told`: their ids), never for a
/// whole day, never for what has begun. `last`: when they were looked at before.
pub fn notices_due(
    items: &[AgendaItem],
    now: i64,
    lead: u32,
    last: Option<i64>,
    told: &[String],
) -> Vec<Notice> {
    if lead == 0 {
        return Vec::new();
    }
    let due = |e: &AgendaItem| e.start - lead as i64 * 60;
    items
        .iter()
        .filter(|e| !e.all_day && due(e) <= now && now < e.start)
        .map(|e| Notice {
            id: card_id(e.start, &e.title, &e.calendar),
            start: e.start,
            title: e.title.clone(),
            seconds: (e.start + AFTER_S - now) as u64,
            sounds: last.is_some_and(|t| due(e) > t),
        })
        .filter(|n| !told.contains(&n.id))
        .collect()
}

/// What the screen knows of the agenda.
#[derive(Debug, Default)]
pub struct Agenda {
    /// None: not read since the start (nothing of it is kept on disk).
    pub items: Option<Vec<AgendaItem>>,
    /// Minutes before an appointment ([`LEADS`]).
    pub lead: u32,
    /// Home Assistant answers; when it stopped, if it ever did.
    pub up: bool,
    pub lost: Option<i64>,
    /// The notices given (their cards), and when they were last looked for.
    told: Vec<String>,
    looked: Option<i64>,
}

impl Agenda {
    /// Home Assistant's connection came or went.
    pub fn link(&mut self, up: bool, now: i64) {
        if self.up && !up {
            self.lost = Some(now);
        }
        self.up = up;
    }

    /// The notices due now, and the cards of appointments that are not there any more.
    pub fn look(&mut self, now: i64) -> (Vec<Notice>, Vec<String>) {
        let Some(items) = &self.items else {
            return (Vec::new(), Vec::new());
        };
        let due = notices_due(items, now, self.lead, self.looked.replace(now), &self.told);
        // The brain leaves out what is over: only those still to begin can have been cancelled.
        let gone: Vec<String> = self
            .told
            .iter()
            .filter(|id| {
                let start = id[CARD.len()..]
                    .split('-')
                    .next()
                    .and_then(|s| s.parse().ok());
                start.is_some_and(|s: i64| s > now)
                    && !items
                        .iter()
                        .any(|e| card_id(e.start, &e.title, &e.calendar) == **id)
            })
            .cloned()
            .collect();
        self.told.retain(|id| !gone.contains(id));
        self.told.extend(due.iter().map(|n| n.id.clone()));
        // Far more than a day has: no list that grows for months.
        let old = self.told.len().saturating_sub(100);
        self.told.drain(..old);
        (due, gone)
    }

    /// The line over the page: from when it is, while Home Assistant does not answer.
    pub fn note(&self, l: &Locale, local: Local) -> String {
        match (&self.items, self.up, self.lost) {
            (Some(_), false, Some(t)) => l.text("agenda_as_of").replace("{t}", &local(t).0),
            (Some(_), false, None) | (None, false, _) => l.text("agenda_offline").to_string(),
            _ => String::new(),
        }
    }

    /// What the page says without a row; "nothing" only when it was read. `calendars`: Home
    /// Assistant has some.
    pub fn empty(&self, l: &Locale, calendars: bool) -> String {
        let key = match (&self.items, self.up) {
            (_, true) if !calendars => "agenda_no_calendars",
            (Some(_), _) => "agenda_empty",
            (None, true) => "agenda_reading",
            (None, false) => return String::new(),
        };
        l.text(key).to_string()
    }
}

#[cfg(test)]
mod tests;
