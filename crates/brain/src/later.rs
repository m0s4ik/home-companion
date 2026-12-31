// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! House commands for later ("turn the light off in half an hour"), as Home Assistant
//! automations: Home Assistant carries them out, with every device of ours switched off. This
//! module is the pure part: a command to an automation's configuration ([`to_automation`]) and
//! back ([`from_automation`]), and how a command went ([`status`]). No Home Assistant, no clock,
//! no gates here: whoever calls has passed the command through `safety` first.
//!
//! The automation (tried on Home Assistant 2026.12.3):
//!
//! - a `time` trigger at the local time;
//! - a condition on the date. Once: the full date with the year and the UTC offset, so it never
//!   runs on another day (Home Assistant off at that time = missed, never late) nor in the wrong
//!   one of the two hours when the clocks go back. Repeating: from the first date on, and the
//!   days of the week;
//! - the command;
//! - once: as the last step the automation switches itself off. Off = it ran to the end; still
//!   on after running = the command failed; on and never ran = missed.
//!
//! Home Assistant evaluates strings with `{{` or `{%` in conditions, targets and data. The two
//! templates here are written by this module around digits of its own; entity ids, services and
//! values are checked by strict rules ([`check`]), both before writing and after reading. The
//! name and the room are free text and go only where nothing is evaluated (`alias`,
//! `description`).
//!
//! For the callers:
//!
//! - an id is used once: an automation made again under an old id starts switched off when the
//!   old one had ended. After creating, wait for the automation in the states ([`find_ours`]) and
//!   see that it is on ([`Seen::armed`]): Home Assistant answers "ok" also when its configuration
//!   does not load `automations.yaml`, and older versions may give a new automation the state of
//!   a deleted one with the same name;
//! - a Home Assistant that crashed forgets up to 15 minutes of states: a command that ran may
//!   look missed. Before saying so, read its logbook ([`Seen::with_logbook`]);
//! - Home Assistant's trigger is on its own clock and in its own time zone, and nothing makes the
//!   device's the same. [`Timing::new`] wants to know what Home Assistant's zone says
//!   ([`zone_question`]). `now` is Home Assistant's clock everywhere here (the `Date` of its HTTP
//!   answers will do): with a device a minute ahead, a command that is about to start would look
//!   missed.

use serde_json::{Map, Value, json};

/// What every id starts with. Which automations are ours says [`is_our_id`], nothing else: the
/// others are the user's and never touched.
pub const ID_PREFIX: &str = "home_companion_later_";
/// How long after its time a command may still be starting, before it counts as missed (s).
pub const GRACE: i64 = 60;
/// Switched off within this long of its start, a single command ended by itself (s): commands to
/// devices take seconds. Later, somebody switched off one that had failed.
pub const ENDS_WITHIN: i64 = 120;
/// A command is made at least this long before its time: Home Assistant has to load it (s).
pub const MIN_LEAD: i64 = 5;
/// And at most this long (s): a year.
pub const MAX_LEAD: i64 = 366 * DAY;
/// Devices in one command.
pub const MAX_ENTITIES: usize = 50;

/// "At eight" said this long after eight, or less, is not tomorrow for sure (s): nothing is made,
/// the user is asked.
pub const JUST_PASSED: i64 = 600;

/// "In half an hour" worked out twice, before a question and in the turn of its answer, comes this
/// near to itself (s): the question waits a minute at most, and the model's clock has no seconds.
pub const NEAR: i64 = 180;

const DAY: i64 = 86_400;
const NAME_MAX: usize = 120;
const TEXT_MAX: usize = 100;
const ROOM: &str = "home-companion; room: ";
const NO_ROOM: &str = "home-companion";
const ONCE: (&str, &str) = ("{{ now().strftime('%Y-%m-%d %z') == '", "' }}");
const FROM: (&str, &str) = ("{{ now().strftime('%Y-%m-%d') >= '", "' }}");
const WEEK: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// Services whose effect depends on the state they find: at a later time nobody knows it.
const RELATIVE: &[&str] = &[
    "toggle",
    "volume_up",
    "volume_down",
    "media_play_pause",
    "media_next_track",
    "media_previous_track",
];

/// What a field takes. Home Assistant checks the data only when it runs the command: a wrong one
/// would be found out at the time, with nobody there.
#[derive(Debug, Clone, Copy)]
enum Kind {
    /// A number from, to.
    Number(f64, f64),
    /// Any number: what the device allows, only Home Assistant knows.
    AnyNumber,
    Flag,
    /// Three numbers from 0 to 255.
    Rgb,
    /// One of these.
    Word(&'static [&'static str]),
    /// A short text without braces.
    Text,
}

/// Every field of `house::SERVICES`, with Home Assistant's own limits (2026.12.3).
const FIELDS: &[(&str, Kind)] = &[
    ("position", Kind::Number(0.0, 100.0)),
    ("brightness_pct", Kind::Number(0.0, 100.0)),
    ("percentage", Kind::Number(0.0, 100.0)),
    ("humidity", Kind::Number(0.0, 100.0)),
    ("brightness", Kind::Number(0.0, 255.0)),
    ("volume_level", Kind::Number(0.0, 1.0)),
    ("transition", Kind::Number(0.0, 6553.0)),
    ("color_temp_kelvin", Kind::Number(1.0, 100_000.0)),
    ("temperature", Kind::AnyNumber),
    ("target_temp_high", Kind::AnyNumber),
    ("target_temp_low", Kind::AnyNumber),
    ("value", Kind::AnyNumber),
    ("is_volume_muted", Kind::Flag),
    ("rgb_color", Kind::Rgb),
    (
        "hvac_mode",
        Kind::Word(&[
            "off",
            "heat",
            "cool",
            "heat_cool",
            "auto",
            "dry",
            "fan_only",
        ]),
    ),
    ("color_name", Kind::Text),
    ("effect", Kind::Text),
    ("fan_mode", Kind::Text),
    ("preset_mode", Kind::Text),
    ("option", Kind::Text),
];

impl Kind {
    fn check(self, v: &Value) -> Result<(), String> {
        let within = |v: &Value, a, b| v.as_f64().is_some_and(|n| (a..=b).contains(&n));
        let (ok, what) = match self {
            Kind::Number(a, b) => (within(v, a, b), format!("a number from {a} to {b}")),
            Kind::AnyNumber => (v.is_number(), "a number".into()),
            Kind::Flag => (v.is_boolean(), "true or false".into()),
            Kind::Rgb => (
                v.as_array()
                    .is_some_and(|c| c.len() == 3 && c.iter().all(|n| within(n, 0.0, 255.0))),
                "three numbers from 0 to 255".into(),
            ),
            Kind::Word(words) => (
                v.as_str().is_some_and(|w| words.contains(&w)),
                format!("one of {}", words.join(", ")),
            ),
            Kind::Text => (v.as_str().is_some_and(plain), "a short plain text".into()),
        };
        if ok { Ok(()) } else { Err(what) }
    }
}

/// The word of the tool for how often.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    Once,
    Daily,
    Weekly,
    Weekdays,
    Weekend,
}

impl Repeat {
    pub fn parse(s: &str) -> Option<Repeat> {
        Some(match s {
            "" | "once" => Repeat::Once,
            "daily" => Repeat::Daily,
            "weekly" => Repeat::Weekly,
            "weekdays" => Repeat::Weekdays,
            "weekend" => Repeat::Weekend,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Repeat::Once => "once",
            Repeat::Daily => "daily",
            Repeat::Weekly => "weekly",
            Repeat::Weekdays => "weekdays",
            Repeat::Weekend => "weekend",
        }
    }
}

/// The days of a repeating command (0 = Monday).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Days {
    All,
    One(u8),
    Weekdays,
    Weekend,
}

impl Days {
    fn has(self, day: i64) -> bool {
        let w = weekday(day);
        match self {
            Days::All => true,
            Days::One(d) => w == d,
            Days::Weekdays => w < 5,
            Days::Weekend => w >= 5,
        }
    }

    /// The names in Home Assistant's time condition (none for every day: no condition).
    fn names(self) -> &'static [&'static str] {
        match self {
            Days::All => &[],
            Days::One(d) => &WEEK[(d as usize % 7)..=(d as usize % 7)],
            Days::Weekdays => &WEEK[..5],
            Days::Weekend => &WEEK[5..],
        }
    }

    fn of(names: &[&str]) -> Option<Days> {
        let mut at: Vec<usize> = names
            .iter()
            .map(|n| WEEK.iter().position(|w| w == n))
            .collect::<Option<_>>()?;
        at.sort_unstable();
        match at.as_slice() {
            [d] => Some(Days::One(*d as u8)),
            [0, 1, 2, 3, 4] => Some(Days::Weekdays),
            [5, 6] => Some(Days::Weekend),
            [0, 1, 2, 3, 4, 5, 6] => Some(Days::All),
            _ => None,
        }
    }
}

/// When: a moment, or a local time on some days of the week.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Timing {
    Once {
        /// Seconds since the epoch.
        at: i64,
        /// Home Assistant's local time then: seconds east of UTC, whole minutes.
        offset: i64,
    },
    Every {
        days: Days,
        /// The first local day it may run (days since 1970-01-01).
        from: i64,
        /// Seconds after local midnight.
        second: u32,
    },
}

/// Seconds east of UTC at a moment, in the device's time zone (`clock::local(t).offset`), which
/// must be Home Assistant's. If it were not, a single command would never run (its date has the
/// offset), but a repeating one would run every day at the wrong hour: its trigger is a local
/// time and nothing else. So [`Timing::new`] refuses. A zone changed afterwards does not move the
/// automations, only what [`Timing::next`] and [`status`] say of the repeating ones.
pub type Zone<'a> = &'a dyn Fn(i64) -> i64;

/// What to ask Home Assistant before making a command for the moment `at`: a template (POST to
/// `/api/template`) whose answer [`zone_answer`] reads. At that moment, not now: until then the
/// clocks may change, and two zones may agree today only. The moment goes through a variable: an
/// expression of constants only Home Assistant works out once, and gives the same answer again
/// after its time zone was changed.
pub fn zone_question(at: i64) -> String {
    format!("{{% set t = {at} %}}{{{{ t | timestamp_custom('%z', true) }}}}")
}

/// `+0100` as seconds east of UTC. None: not an answer to the question, make nothing.
pub fn zone_answer(text: &str) -> Option<i64> {
    let t = text.trim();
    let digits = t.strip_prefix(['+', '-'])?;
    if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (h, m): (i64, i64) = (digits[..2].parse().ok()?, digits[2..].parse().ok()?);
    let s = h * 3600 + m * 60;
    (h < 24 && m < 60).then_some(if t.starts_with('-') { -s } else { s })
}

/// The first time of a new command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct First {
    pub at: i64,
    /// Today's time was already past: this is the next day that has it.
    pub moved: bool,
}

/// `when` as the model wrote it (RFC 3339) to a moment, on this home's clock. What counts is the
/// hour the user said:
///
/// - with no offset, or with today's offset on a day that has the other one (the model copies the
///   one of its "Now", and the clocks change before that day), it is that hour of that day. Any
///   other wrong offset is refused: which hour was meant, nobody can tell;
/// - an hour that the clocks skip on that day is refused;
/// - an hour already past today is the next one (tomorrow; a week later for a weekly one), unless
///   it has just passed ([`JUST_PASSED`]). A day before today is refused.
pub fn first_time(when: &str, repeat: Repeat, now: i64, zone: Zone) -> Result<First, String> {
    let at = said_time("when", when, now, zone)?;
    let on_this_clock = |wall: i64| at_wall(wall, zone).ok_or_else(|| skipped("when"));
    if at >= now + MIN_LEAD {
        return Ok(First { at, moved: false });
    }
    if at > now - JUST_PASSED {
        return Err(format!(
            "when: that time is now, or has just passed (it is {}): to do it now use \
             home_control, else ask the user which day",
            time(now + zone(now))
        ));
    }
    let day = |t: i64| (t + zone(t)).div_euclid(DAY);
    if day(at) != day(now) {
        return Err("when: that day is past".into());
    }
    let days = if repeat == Repeat::Weekly { 7 } else { 1 };
    let at = on_this_clock(at + zone(at) + days * DAY)?;
    Ok(First { at, moved: true })
}

fn skipped(field: &str) -> String {
    format!(
        "{field}: that day the clocks go forward and skip that hour: ask the user for another one"
    )
}

/// The time a model wrote in `field` of its call, on this home's clock (the first two rules of
/// [`first_time`]), wherever it is.
pub fn said_time(field: &str, when: &str, now: i64, zone: Zone) -> Result<i64, String> {
    let (wall, offset) = crate::clock::as_written(when.trim()).ok_or_else(|| {
        format!("{field}: an RFC 3339 time on this home's clock, e.g. 2026-11-05T18:00:00+01:00")
    })?;
    match offset {
        Some(o) if zone(wall - o) == o => Ok(wall - o),
        Some(o) if o != zone(now) => Err(format!(
            "{field}: write the hour the user said with this home's offset at that time, {}",
            crate::clock::offset_text(zone(wall - o))
        )),
        _ => at_wall(wall, zone).ok_or_else(|| skipped(field)),
    }
}

/// The moment the local clock shows `wall` (seconds, as if it were UTC): None when the clocks
/// skip it, the first of the two when they go back over it.
fn at_wall(wall: i64, zone: Zone) -> Option<i64> {
    [zone(wall - DAY), zone(wall + DAY)]
        .into_iter()
        .filter(|o| zone(wall - o) == *o)
        .map(|o| wall - o)
        .min()
}

impl Timing {
    /// The time of a new command asked at `now`: `at` is its (first) time, `theirs` the offset
    /// Home Assistant has then ([`zone_answer`]).
    pub fn new(
        at: i64,
        repeat: Repeat,
        now: i64,
        zone: Zone,
        theirs: i64,
    ) -> Result<Timing, String> {
        if at < now + MIN_LEAD {
            return Err("when: that time is already past".into());
        }
        if at > now + MAX_LEAD {
            return Err("when: at most a year from now".into());
        }
        let offset = zone(at);
        if offset % 60 != 0 || offset.abs() >= DAY {
            return Err("when: this time zone is not supported".into());
        }
        if offset != theirs {
            return Err(format!(
                "when: this device's time zone ({}) is not Home Assistant's ({}): they must be the \
                 same",
                crate::clock::offset_text(offset),
                crate::clock::offset_text(theirs)
            ));
        }
        let day = (at + offset).div_euclid(DAY);
        let days = match repeat {
            Repeat::Once => return Ok(Timing::Once { at, offset }),
            Repeat::Daily => Days::All,
            Repeat::Weekly => Days::One(weekday(day)),
            Repeat::Weekdays => Days::Weekdays,
            Repeat::Weekend => Days::Weekend,
        };
        Ok(Timing::Every {
            days,
            from: day,
            second: (at + offset).rem_euclid(DAY) as u32,
        })
    }

    pub fn repeat(&self) -> Repeat {
        match self {
            Timing::Once { .. } => Repeat::Once,
            Timing::Every { days, .. } => match days {
                Days::All => Repeat::Daily,
                Days::One(_) => Repeat::Weekly,
                Days::Weekdays => Repeat::Weekdays,
                Days::Weekend => Repeat::Weekend,
            },
        }
    }

    /// The same, give or take [`NEAR`]. For a repeating one, from whatever day.
    pub fn near(&self, other: &Timing) -> bool {
        match (*self, *other) {
            (Timing::Once { at: a, .. }, Timing::Once { at: b, .. }) => (a - b).abs() <= NEAR,
            (
                Timing::Every {
                    days: a, second: x, ..
                },
                Timing::Every {
                    days: b, second: y, ..
                },
            ) => a == b && (x as i64 - y as i64).abs() <= NEAR,
            _ => false,
        }
    }

    /// The next time it is due after `now` (None: a single one that is past).
    pub fn next(&self, now: i64, zone: Zone) -> Option<i64> {
        match *self {
            Timing::Once { at, .. } => (at > now).then_some(at),
            Timing::Every { from, .. } => {
                let today = (now + zone(now)).div_euclid(DAY).max(from);
                // Two weeks: a weekly one whose day has no such hour runs the week after.
                (today..=today + 14)
                    .filter_map(|d| self.on(d, zone))
                    .find(|t| *t > now)
            }
        }
    }

    /// The last time it was due, up to `now`.
    pub fn last(&self, now: i64, zone: Zone) -> Option<i64> {
        match *self {
            Timing::Once { at, .. } => (at <= now).then_some(at),
            Timing::Every { from, .. } => {
                let today = (now + zone(now)).div_euclid(DAY);
                (from.max(today - 14)..=today)
                    .rev()
                    .filter_map(|d| self.on(d, zone))
                    .find(|t| *t <= now)
            }
        }
    }

    /// When a repeating command is due on a local day: None on the other days, and on the day
    /// whose clocks skip that hour (Home Assistant does not run it then). On the day that has
    /// the hour twice Home Assistant runs it twice (the same absolute command): the first.
    fn on(&self, day: i64, zone: Zone) -> Option<i64> {
        let Timing::Every { days, from, second } = *self else {
            return None;
        };
        if day < from || !days.has(day) {
            return None;
        }
        at_wall(day * DAY + second as i64, zone)
    }
}

/// One command for later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Later {
    /// [`new_id`]'s, prefix included.
    pub id: String,
    /// What the user reads in our list and in Home Assistant's ("Alfred: Blind to 20%").
    pub name: String,
    /// One kind of device (one domain): several kinds are several commands.
    pub entity_ids: Vec<String>,
    /// Without the domain: `turn_off`.
    pub service: String,
    /// An object, `{}` when the service takes nothing.
    pub data: Value,
    pub timing: Timing,
    /// The room it was asked from: text for the list, that anybody may change in Home Assistant.
    /// It does not say where the devices are: whether a command is "of this room" is told by the
    /// rooms of all its `entity_ids`. None: unknown.
    pub room: Option<String>,
}

impl Later {
    /// Its devices that are not among the states (`get_states`) any more: removed, or with
    /// another entity id. Home Assistant runs the command all the same, without an error.
    pub fn missing(&self, states: &Value) -> Vec<&str> {
        let there = |e: &str| {
            states
                .as_array()
                .into_iter()
                .flatten()
                .any(|s| s.get("entity_id").and_then(Value::as_str) == Some(e))
        };
        self.entity_ids
            .iter()
            .map(String::as_str)
            .filter(|e| !there(e))
            .collect()
    }
}

/// Why an automation is not a command of ours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unreadable {
    /// The user's: its id is not one of ours ([`is_our_id`]). Never shown, changed or deleted.
    NotOurs,
    /// Ours by its id, changed by hand into something we cannot tell: it goes on in Home
    /// Assistant; in the list it has only its name.
    Edited { name: String, why: String },
}

/// A new id: the time in milliseconds and any number that differs between two devices asking in
/// the same one.
pub fn new_id(now_ms: i64, tail: u32) -> String {
    format!("{ID_PREFIX}{}_{tail:08x}", now_ms.max(0))
}

/// Ours: the prefix, then 1 to 40 of `a-z 0-9 _`. It goes into the URL that deletes as it is: the
/// prefix alone is not enough (`…later_x/../1700000000000` would be another automation).
pub fn is_our_id(id: &str) -> bool {
    id.strip_prefix(ID_PREFIX)
        .is_some_and(|r| (1..=40).contains(&r.len()) && r.bytes().all(slug_byte))
}

/// Everything Home Assistant would evaluate, before it is written and after it is read:
///
/// - the id is one of ours;
/// - entity ids: `domain.object`, only `a-z 0-9 _`, `object` not empty, not starting or ending
///   with `_`, all of one domain, none twice, 1 to [`MAX_ENTITIES`] (no `all`, no templates);
/// - the service is one `home_control` knows for that domain, by its own name, and absolute (no
///   `toggle`, no `volume_up`);
/// - data: only the fields of that service, each with a value of its kind and within its limits;
///   a text has up to 100 characters, no braces and no control characters; a service that sets
///   something says what.
pub fn check(c: &Later) -> Result<(), String> {
    if !is_our_id(&c.id) {
        return Err("id: not one of ours".into());
    }
    let first = c.entity_ids.first().ok_or("entity_ids: which devices?")?;
    if c.entity_ids.len() > MAX_ENTITIES {
        return Err(format!("entity_ids: at most {MAX_ENTITIES} devices"));
    }
    let domain = domain_of(first)?;
    for (i, e) in c.entity_ids.iter().enumerate() {
        if domain_of(e)? != domain {
            return Err("entity_ids: one kind of device per command".into());
        }
        if c.entity_ids[..i].contains(e) {
            return Err(format!("entity_ids: {e} is there twice"));
        }
    }
    let service = c.service.as_str();
    let (known, fields) = crate::house::canonical(domain, service)?;
    if known != service {
        return Err(format!("service: use {known}"));
    }
    if RELATIVE.contains(&service) {
        return Err(format!(
            "{service} depends on the state at that time: use an exact command"
        ));
    }
    let data = c.data.as_object().ok_or("data: an object")?;
    let sets = service.starts_with("set_")
        || matches!(service, "select_option" | "volume_set" | "volume_mute");
    if sets && data.is_empty() {
        return Err(format!("{service} needs data: {}", fields.join(", ")));
    }
    for (k, v) in data {
        if !fields.contains(&k.as_str()) {
            return Err(format!("{service} does not take this field"));
        }
        let (_, kind) = FIELDS
            .iter()
            .find(|(f, _)| f == k)
            .ok_or_else(|| format!("{k}: not for later"))?;
        kind.check(v).map_err(|what| format!("{k}: {what}"))?;
    }
    match c.timing {
        Timing::Once { at, offset } => {
            // 1970..9999, as `clock::parse_rfc3339` reads them.
            let ok = (DAY..=253_402_000_000).contains(&at);
            if !ok || offset % 60 != 0 || offset.abs() >= DAY {
                return Err("when: not a time".into());
            }
        }
        Timing::Every { days, from, second } => {
            let one = !matches!(days, Days::One(d) if d > 6);
            if !one || !(1..=2_932_000).contains(&from) || second as i64 >= DAY {
                return Err("when: not a time".into());
            }
        }
    }
    Ok(())
}

/// The configuration to POST to `/api/config/automation/config/<id>`.
pub fn to_automation(c: &Later) -> Result<Value, String> {
    check(c)?;
    let domain = domain_of(&c.entity_ids[0])?;
    let mut actions = vec![json!({
        "action": format!("{domain}.{}", c.service),
        "target": {"entity_id": c.entity_ids},
        "data": c.data,
    })];
    let (second, conditions) = match c.timing {
        Timing::Once { at, offset } => {
            actions.push(switch_itself_off());
            let wall = at + offset;
            let day = format!("{} {}", date(wall.div_euclid(DAY)), offset_text(offset));
            (wall.rem_euclid(DAY), vec![on_date(ONCE, &day)])
        }
        Timing::Every { days, from, second } => {
            let mut v = vec![on_date(FROM, &date(from))];
            if days != Days::All {
                v.push(json!({"condition": "time", "weekday": days.names()}));
            }
            (second as i64, v)
        }
    };
    Ok(json!({
        "id": c.id,
        "alias": name_of(&c.name),
        "description": match c.room.as_deref().map(|r| tidy(r, NAME_MAX)) {
            Some(r) if !r.is_empty() => format!("{ROOM}{r}"),
            _ => NO_ROOM.into(),
        },
        "triggers": [{"trigger": "time", "at": time(second)}],
        "conditions": conditions,
        "actions": actions,
        "mode": "single",
    }))
}

/// A configuration read from Home Assistant (the `config` of the WebSocket command
/// `automation/config`) back to the command. What was changed by hand and is still one of our
/// commands (another time, date, value, name) is read as it is now; anything else is
/// [`Unreadable::Edited`].
pub fn from_automation(config: &Value) -> Result<Later, Unreadable> {
    let id = config.get("id").and_then(Value::as_str).unwrap_or("");
    if !is_our_id(id) {
        return Err(Unreadable::NotOurs);
    }
    let name = name_of(config.get("alias").and_then(Value::as_str).unwrap_or(""));
    read(config, id, &name).map_err(|why| Unreadable::Edited { name, why })
}

fn read(config: &Value, id: &str, name: &str) -> Result<Later, String> {
    let c = object(
        config,
        "automation",
        &[
            "id",
            "alias",
            "description",
            "triggers",
            "conditions",
            "actions",
            "mode",
        ],
    )?;
    if c.get("mode").is_some_and(|m| m != "single") {
        return Err("mode".into());
    }
    let [trigger] = list(c, "triggers") else {
        return Err("triggers".into());
    };
    let t = object(trigger, "trigger", &["trigger", "at"])?;
    if text(t, "trigger")? != "time" {
        return Err("trigger".into());
    }
    let clock = text(t, "at")?;

    let (exec, once) = match list(c, "actions") {
        [a] => (a, false),
        [a, off] if without_metadata(off) == switch_itself_off() => (a, true),
        _ => return Err("actions".into()),
    };
    let conditions = list(c, "conditions");
    let timing = if once {
        let [d] = conditions else {
            return Err("conditions".into());
        };
        let day = date_in(d, ONCE)?;
        let (day, offset) = day.split_once(' ').ok_or("date")?;
        let at = moment(day, clock, offset)?;
        let wall = moment(day, clock, "Z")?;
        Timing::Once {
            at,
            offset: wall - at,
        }
    } else {
        let (d, days) = match conditions {
            [d] => (d, Days::All),
            [d, w] => {
                let w = object(w, "condition", &["condition", "weekday"])?;
                if text(w, "condition")? != "time" {
                    return Err("condition".into());
                }
                let names = strings(w.get("weekday")).ok_or("weekday")?;
                (d, Days::of(&names).ok_or("weekday")?)
            }
            _ => return Err("conditions".into()),
        };
        let from = date_in(d, FROM)?;
        Timing::Every {
            days,
            from: moment(from, "00:00:00", "Z")?.div_euclid(DAY),
            second: moment("2000-01-01", clock, "Z")?.rem_euclid(DAY) as u32,
        }
    };

    let exec = without_metadata(exec);
    let e = object(&exec, "action", &["action", "target", "data"])?;
    let (domain, service) = text(e, "action")?.split_once('.').ok_or("action")?;
    let target = object(
        e.get("target").unwrap_or(&Value::Null),
        "target",
        &["entity_id"],
    )?;
    let ids = strings(target.get("entity_id")).ok_or("target")?;
    let later = Later {
        id: id.into(),
        name: name.into(),
        entity_ids: ids.into_iter().map(str::to_string).collect(),
        service: service.into(),
        data: e.get("data").cloned().unwrap_or_else(|| json!({})),
        timing,
        room: c
            .get("description")
            .and_then(Value::as_str)
            .and_then(|d| d.strip_prefix(ROOM))
            .map(|r| tidy(r, NAME_MAX))
            .filter(|r| !r.is_empty()),
    };
    check(&later)?;
    if domain_of(&later.entity_ids[0])? != domain {
        return Err("the service is not of these devices".into());
    }
    Ok(later)
}

/// An automation as Home Assistant's states show it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Seen {
    pub entity_id: String,
    /// Our id (the state's attribute `id`).
    pub id: String,
    pub name: String,
    /// "on", "off", "unavailable" (its configuration has an error, or is no longer loaded).
    pub state: String,
    /// When its actions last started (also by hand, with Home Assistant's "Run").
    pub last_triggered: Option<i64>,
    /// Its actions are running now.
    pub running: bool,
    /// When it first switched off after its last start, from the logbook if that was read.
    pub off_at: Option<i64>,
}

impl Seen {
    /// Loaded by Home Assistant and switched on: what a command just created must become.
    pub fn armed(&self) -> bool {
        self.state == "on"
    }

    /// Adds what Home Assistant's logbook (`logbook/get_events` with this `entity_ids`, from
    /// before the due time) tells: it survives a crash, the states do not.
    ///
    /// "It started" is a row of the automation without a state ("triggered by time"). Which
    /// automation is in its `item_id`, but not in every version of Home Assistant (2026.12.3 has
    /// it): without it, the entity id and the text have to do.
    pub fn with_logbook(mut self, events: &Value) -> Seen {
        let mut offs = Vec::new();
        for e in events.as_array().into_iter().flatten() {
            if e.get("entity_id").and_then(Value::as_str) != Some(self.entity_id.as_str()) {
                continue;
            }
            let Some(when) = e.get("when").and_then(Value::as_f64).map(|t| t as i64) else {
                continue;
            };
            let field = |k: &str| e.get(k).and_then(Value::as_str);
            let started = match field("item_id") {
                Some(id) => id == self.id,
                None => {
                    field("domain") == Some("automation")
                        && field("message").is_some_and(|m| m.starts_with("triggered"))
                }
            };
            if field("state") == Some("off") {
                offs.push(when);
            } else if started {
                self.last_triggered = self.last_triggered.max(Some(when));
            }
        }
        // Not the last one: it may have been switched on and off again since.
        if let Some(start) = self.last_triggered {
            self.off_at = offs.into_iter().filter(|o| *o >= start).min();
        }
        self
    }

    /// It ran to its last step: None if the logbook was not read, or does not have it.
    fn ended(&self) -> Option<bool> {
        Some(self.off_at? - self.last_triggered? <= ENDS_WITHIN)
    }
}

/// Our automations among the states (`get_states`): only by their id ([`is_our_id`]), never by
/// their name.
pub fn find_ours(states: &Value) -> Vec<Seen> {
    states
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            let entity_id = s.get("entity_id")?.as_str()?;
            let id = s.pointer("/attributes/id")?.as_str()?;
            if !entity_id.starts_with("automation.") || !is_our_id(id) {
                return None;
            }
            Some(Seen {
                entity_id: entity_id.into(),
                id: id.into(),
                name: name_of(
                    s.pointer("/attributes/friendly_name")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                ),
                state: s.get("state").and_then(Value::as_str).unwrap_or("").into(),
                last_triggered: s
                    .pointer("/attributes/last_triggered")
                    .and_then(Value::as_str)
                    .and_then(crate::clock::parse_rfc3339),
                running: s
                    .pointer("/attributes/current")
                    .and_then(Value::as_i64)
                    .is_some_and(|n| n > 0),
                off_at: None,
            })
        })
        .collect()
}

/// How a command is going.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Its time has not come (a repeating one: its last time went well, or is to come).
    Waiting,
    Running,
    /// Once: its actions ran to the end. Home Assistant sent the command; a device that does not
    /// answer, or an entity that is gone ([`Later::missing`]), still ends here: never "the light
    /// is off". By the states alone also one that failed and was then switched off by hand: read
    /// the logbook ([`Seen::with_logbook`]) before saying "done".
    Done,
    /// Its time passed and it did not run: Home Assistant was off, or it crashed right after
    /// (see [`Seen::with_logbook`]). Once: it never will. Repeating: only the last time.
    Missed,
    /// Once: it started and Home Assistant refused the command. (For a repeating one the states
    /// do not tell: `Waiting`.)
    Failed,
    /// Switched off by hand in Home Assistant: it does not run.
    SwitchedOff,
    /// Home Assistant does not load it, or shows it in a way we do not know.
    Unknown,
}

impl Status {
    /// The word for it in the tool's answer and on the wire (`later.list`).
    pub fn name(self) -> &'static str {
        match self {
            Status::Waiting => "waiting",
            Status::Running => "running",
            Status::Done => "done",
            Status::Missed => "missed",
            Status::Failed => "failed",
            Status::SwitchedOff => "switched_off",
            Status::Unknown => "unknown",
        }
    }
}

pub fn status(timing: &Timing, seen: &Seen, now: i64, zone: Zone) -> Status {
    let once = matches!(timing, Timing::Once { .. });
    // The due time that is over: a second's slack, the two clocks are not the same.
    let due = timing.last(now - GRACE, zone).map(|t| t - 1);
    let started = |t: i64| seen.last_triggered.is_some_and(|l| l >= t);
    match seen.state.as_str() {
        "on" | "off" if seen.running => Status::Running,
        "off" if once && seen.last_triggered.is_some() => match seen.ended() {
            Some(false) => Status::Failed,
            _ => Status::Done,
        },
        "off" => Status::SwitchedOff,
        "on" if once => match *timing {
            // On again after it ran to the end: Home Assistant crashed before keeping its state.
            Timing::Once { at, .. } if started(at - 1) => {
                if seen.ended() == Some(true) {
                    Status::Done
                } else {
                    Status::Failed
                }
            }
            _ if due.is_some() => Status::Missed,
            _ => Status::Waiting,
        },
        "on" => match due {
            Some(t) if !started(t) => Status::Missed,
            _ => Status::Waiting,
        },
        _ => Status::Unknown,
    }
}

// ------------------------------------------------------------ pieces

/// The last step of a single command. `this` is the automation itself: its entity id is Home
/// Assistant's choice, and the user may rename it.
fn switch_itself_off() -> Value {
    json!({
        "action": "automation.turn_off",
        "target": {"entity_id": "{{ this.entity_id }}"},
        "data": {"stop_actions": false},
    })
}

fn on_date((before, after): (&str, &str), day: &str) -> Value {
    json!({"condition": "template", "value_template": format!("{before}{day}{after}")})
}

fn date_in<'a>(v: &'a Value, (before, after): (&str, &str)) -> Result<&'a str, String> {
    let c = object(v, "condition", &["condition", "value_template"])?;
    if text(c, "condition")? != "template" {
        return Err("condition".into());
    }
    text(c, "value_template")?
        .strip_prefix(before)
        .and_then(|t| t.strip_suffix(after))
        .ok_or_else(|| "date".into())
}

/// `2027-01-02`, `08:00` or `08:00:00`, `+0100` or `Z`: nothing else.
fn moment(day: &str, time: &str, offset: &str) -> Result<i64, String> {
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit() || b == b':');
    if day.len() != 10 || !matches!(time.len(), 5 | 8) || !digits(time) || time.ends_with(":60") {
        return Err("time".into());
    }
    if offset != "Z" && (offset.len() != 5 || !offset.starts_with(['+', '-'])) {
        return Err("time".into());
    }
    crate::clock::parse_rfc3339(&format!("{day}T{time}{offset}")).ok_or_else(|| "time".into())
}

fn time(second: i64) -> String {
    let s = second.rem_euclid(DAY);
    format!("{:02}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
}

/// `+0100`, as Python's `%z`.
fn offset_text(offset: i64) -> String {
    crate::clock::offset_text(offset).replace(':', "")
}

/// Monday is 0 (1970-01-01 was a Thursday).
fn weekday(day: i64) -> u8 {
    (day + 3).rem_euclid(7) as u8
}

/// A moment for Home Assistant's commands: `2027-01-02T07:00:00+00:00`.
pub fn utc_text(ts: i64) -> String {
    format!("{}T{}+00:00", date(ts.div_euclid(DAY)), time(ts))
}

/// `2027-01-02` from days since 1970-01-01.
pub(crate) fn date(day: i64) -> String {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn slug_byte(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'
}

fn domain_of(entity_id: &str) -> Result<&str, String> {
    entity_id
        .split_once('.')
        .filter(|(d, o)| {
            entity_id.len() <= 255
                && !d.is_empty()
                && !o.is_empty()
                && d.bytes().all(slug_byte)
                && o.bytes().all(slug_byte)
                && !o.starts_with('_')
                && !o.ends_with('_')
        })
        .map(|(d, _)| d)
        .ok_or_else(|| "entity_ids: an entity id like light.desk".into())
}

/// A text that Home Assistant takes as it is.
fn plain(s: &str) -> bool {
    !s.trim().is_empty()
        && s.chars().count() <= TEXT_MAX
        && !s.chars().any(|c| c.is_control() || c == '{' || c == '}')
}

/// Free text for a place that is only shown: one line, no control or direction characters.
fn tidy(s: &str, max: usize) -> String {
    let clean: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .filter(|c| !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .collect();
    let line = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars()
        .take(max)
        .collect::<String>()
        .trim_end()
        .to_string()
}

fn name_of(s: &str) -> String {
    let n = tidy(s, NAME_MAX);
    if n.is_empty() { NO_ROOM.into() } else { n }
}

/// An object with no field besides `known`: whatever else is there was added by hand.
fn object<'a>(v: &'a Value, what: &str, known: &[&str]) -> Result<&'a Map<String, Value>, String> {
    v.as_object()
        .filter(|o| o.keys().all(|k| known.contains(&k.as_str())))
        .ok_or_else(|| what.to_string())
}

fn text<'a>(o: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    o.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| key.to_string())
}

fn list<'a>(o: &'a Map<String, Value>, key: &str) -> &'a [Value] {
    o.get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// One text or a list of them, as Home Assistant's editor writes either.
fn strings(v: Option<&Value>) -> Option<Vec<&str>> {
    match v? {
        Value::String(s) => Some(vec![s]),
        Value::Array(a) => a.iter().map(Value::as_str).collect(),
        _ => None,
    }
}

/// Home Assistant's editor adds an empty `metadata` to the steps it saves.
fn without_metadata(v: &Value) -> Value {
    let mut v = v.clone();
    if let Some(o) = v.as_object_mut() {
        if o.get("metadata") == Some(&json!({})) {
            o.remove("metadata");
        }
    }
    v
}

#[cfg(test)]
mod tests;
