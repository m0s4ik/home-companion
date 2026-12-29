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
    let (wall, offset) = crate::clock::as_written(when.trim())
        .ok_or("when: an RFC 3339 time on this home's clock, e.g. 2026-11-05T18:00:00+01:00")?;
    let on_this_clock = |wall: i64| {
        at_wall(wall, zone).ok_or_else(|| {
            "when: that day the clocks go forward and skip that hour: ask the user for another one"
                .to_string()
        })
    };
    let at = match offset {
        Some(o) if zone(wall - o) == o => wall - o,
        Some(o) if o != zone(now) => {
            return Err(format!(
                "when: write the hour the user said with this home's offset at that time, {}",
                crate::clock::offset_text(zone(wall - o))
            ));
        }
        _ => on_this_clock(wall)?,
    };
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
mod tests {
    use super::*;

    const HOUR: i64 = 3600;

    fn ts(s: &str) -> i64 {
        crate::clock::parse_rfc3339(s).unwrap()
    }

    #[test]
    fn near_is_a_few_minutes() {
        let once = |at| Timing::Once { at, offset: HOUR };
        let every = |days, from, second| Timing::Every { days, from, second };
        assert!(once(1000).near(&once(1000 + NEAR)) && once(1000 + NEAR).near(&once(1000)));
        assert!(!once(1000).near(&once(1001 + NEAR)));
        assert!(every(Days::All, 5, 28_800).near(&every(Days::All, 6, 28_860)));
        assert!(!every(Days::All, 5, 28_800).near(&every(Days::All, 5, 32_400)));
        assert!(!every(Days::All, 5, 28_800).near(&every(Days::Weekdays, 5, 28_800)));
        assert!(!every(Days::All, 0, 1000).near(&once(1000)));
    }

    /// Central European time in 2027: summer time from 28 March to 31 October, 01:00 UTC.
    fn cet(t: i64) -> i64 {
        let summer = ts("2027-03-28T01:00:00Z")..ts("2027-10-31T01:00:00Z");
        if summer.contains(&t) { 2 * HOUR } else { HOUR }
    }

    fn timing(at: &str, repeat: Repeat) -> Timing {
        Timing::new(ts(at), repeat, ts(at) - HOUR, &cet, cet(ts(at))).unwrap()
    }

    fn blind(t: Timing) -> Later {
        Later {
            id: new_id(1_800_000_000_123, 7),
            name: "Alfred: Blind to 20%".into(),
            entity_ids: vec!["cover.blind".into()],
            service: "set_cover_position".into(),
            data: json!({"position": 20}),
            timing: t,
            room: Some("Kids room".into()),
        }
    }

    fn edited(v: &Value) -> bool {
        matches!(from_automation(v), Err(Unreadable::Edited { .. }))
    }

    #[test]
    fn the_automation_home_assistant_was_tried_with() {
        let c = blind(timing("2027-01-02T08:00:00+01:00", Repeat::Once));
        assert_eq!(
            to_automation(&c).unwrap(),
            json!({
                "id": "home_companion_later_1800000000123_00000007",
                "alias": "Alfred: Blind to 20%",
                "description": "home-companion; room: Kids room",
                "triggers": [{"trigger": "time", "at": "08:00:00"}],
                "conditions": [{"condition": "template",
                    "value_template": "{{ now().strftime('%Y-%m-%d %z') == '2027-01-02 +0100' }}"}],
                "actions": [
                    {"action": "cover.set_cover_position",
                     "target": {"entity_id": ["cover.blind"]}, "data": {"position": 20}},
                    {"action": "automation.turn_off",
                     "target": {"entity_id": "{{ this.entity_id }}"},
                     "data": {"stop_actions": false}}],
                "mode": "single",
            })
        );
        // Weekly: the day of the week of its first time (2 January 2027 is a Saturday).
        let c = blind(timing("2027-01-02T08:00:00+01:00", Repeat::Weekly));
        let a = to_automation(&c).unwrap();
        assert_eq!(
            a["conditions"],
            json!([
                {"condition": "template",
                 "value_template": "{{ now().strftime('%Y-%m-%d') >= '2027-01-02' }}"},
                {"condition": "time", "weekday": ["sat"]}])
        );
        assert_eq!(a["actions"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn the_first_time_is_the_hour_the_user_said() {
        // Thursday 25 March 2027, 15:00: winter time until Sunday.
        let now = ts("2027-03-25T15:00:00+01:00");
        let first = |when: &str, repeat| first_time(when, repeat, now, &cet);
        let at = |when: &str, repeat| {
            let f = first(when, repeat).unwrap();
            (f.at, f.moved)
        };
        let is = |s: &str, moved| (ts(s), moved);
        // Still to come, with the right offset or none.
        for when in [
            "2027-03-25T21:00:00+01:00",
            "2027-03-25T21:00",
            " 2027-03-25 21:00:00+0100 ",
        ] {
            assert_eq!(
                at(when, Repeat::Once),
                is("2027-03-25T21:00:00+01:00", false),
                "{when}"
            );
        }
        // Past today: the next day that has it.
        for (repeat, next) in [
            (Repeat::Once, "2027-03-26T08:00:00+01:00"),
            (Repeat::Daily, "2027-03-26T08:00:00+01:00"),
            (Repeat::Weekdays, "2027-03-26T08:00:00+01:00"),
            // Eight o'clock in summer time.
            (Repeat::Weekly, "2027-04-01T08:00:00+02:00"),
        ] {
            assert_eq!(
                at("2027-03-25T08:00:00+01:00", repeat),
                is(next, true),
                "{repeat:?}"
            );
        }
        // Next Monday at eight, with the offset of the model's "Now": eight, not nine.
        for when in [
            "2027-03-29T08:00:00+01:00",
            "2027-03-29T08:00:00+02:00",
            "2027-03-29T08:00:00",
        ] {
            assert_eq!(
                at(when, Repeat::Once),
                is("2027-03-29T08:00:00+02:00", false),
                "{when}"
            );
        }
        let no = |when: &str| first(when, Repeat::Once).unwrap_err();
        // UTC is no home's hour here: which one was said?
        assert!(no("2027-03-29T08:00:00Z").contains("+02:00"));
        assert!(no("2027-03-25T21:00:00Z").contains("+01:00"));
        // The hour that is not there, whichever way it is written.
        for when in ["2027-03-28T02:30:00+01:00", "2027-03-28T02:30"] {
            assert!(no(when).contains("skip"), "{when}");
        }
        // The hour that is there twice: the first, or the one asked.
        let october = ts("2027-10-30T12:00:00+02:00");
        for (when, is) in [
            ("2027-10-31T02:30", "2027-10-31T02:30:00+02:00"),
            ("2027-10-31T02:30+02:00", "2027-10-31T02:30:00+02:00"),
            ("2027-10-31T02:30+01:00", "2027-10-31T02:30:00+01:00"),
        ] {
            let f = first_time(when, Repeat::Once, october, &cet).unwrap();
            assert_eq!(f.at, ts(is), "{when}");
        }
        // Just passed: tomorrow is not what "in ten seconds" meant.
        for when in [
            "2027-03-25T15:00:04+01:00",
            "2027-03-25T15:00:00+01:00",
            "2027-03-25T14:51:00+01:00",
        ] {
            assert!(no(when).contains("15:00:00"), "{when}: {}", no(when));
        }
        assert_eq!(
            at("2027-03-25T14:50:00+01:00", Repeat::Once),
            is("2027-03-26T14:50:00+01:00", true)
        );
        assert!(no("2027-03-24T23:00:00+01:00").contains("past"));
        assert!(no("2026-03-25T21:00:00+01:00").contains("past"));
        for when in [
            "",
            "tomorrow at eight",
            "21:00",
            "2027-02-30T08:00:00+01:00",
        ] {
            assert!(no(when).contains("RFC 3339"), "{when}");
        }
        // Today's time was past, and tomorrow the clocks skip it.
        let saturday = ts("2027-03-27T15:00:00+01:00");
        let e = first_time("2027-03-27T02:30:00+01:00", Repeat::Once, saturday, &cet);
        assert!(e.unwrap_err().contains("skip"));
    }

    #[test]
    fn a_moment_for_the_logbook() {
        assert_eq!(
            utc_text(ts("2027-01-02T00:30:00+01:00")),
            "2027-01-01T23:30:00+00:00"
        );
    }

    #[test]
    fn there_and_back_for_every_repeat() {
        for r in ["once", "daily", "weekly", "weekdays", "weekend"] {
            let repeat = Repeat::parse(r).unwrap();
            assert_eq!(repeat.name(), r);
            for at in [
                "2027-01-02T08:00:00+01:00",
                "2027-07-05T23:59:59+02:00",
                "2028-02-29T00:00:00+01:00",
            ] {
                let mut c = blind(timing(at, repeat));
                c.entity_ids.push("cover.blind_2".into());
                let back = from_automation(&to_automation(&c).unwrap()).unwrap();
                assert_eq!(back, c, "{r} {at}");
                assert_eq!(back.timing.repeat(), repeat);
                assert!(back.timing.next(ts(at) - 1, &cet).unwrap() >= ts(at));
            }
        }
        assert_eq!(Repeat::parse("hourly"), None);
        // No room, no data, a zone with a half hour behind UTC.
        let mut c = blind(Timing::Once {
            at: ts("2027-05-01T12:00:00Z"),
            offset: -(3 * HOUR + 1800),
        });
        c.room = None;
        c.service = "close_cover".into();
        c.data = json!({});
        let a = to_automation(&c).unwrap();
        assert_eq!(a["triggers"][0]["at"], "08:30:00");
        assert_eq!(a["description"], "home-companion");
        assert_eq!(from_automation(&a).unwrap(), c);
    }

    #[test]
    fn times_that_are_refused() {
        let now = ts("2027-01-02T08:00:00Z");
        let new = |at| Timing::new(at, Repeat::Once, now, &cet, HOUR);
        assert!(new(now - 1).is_err());
        assert!(new(now + 1).is_err());
        assert!(new(now + MIN_LEAD).is_ok());
        assert!(new(now + 365 * DAY).is_ok());
        assert!(new(now + 400 * DAY).is_err());
        assert!(Timing::new(now + 60, Repeat::Once, now, &|_| 1234, 1234).is_err());
    }

    /// A device left in UTC, a house in central Europe: "every morning at eight" would be seven.
    #[test]
    fn a_device_in_another_time_zone_makes_nothing() {
        let utc = |_: i64| 0;
        let at = ts("2027-01-02T08:00:00+01:00");
        for r in ["once", "daily", "weekly", "weekdays", "weekend"] {
            let r = Repeat::parse(r).unwrap();
            let why = Timing::new(at, r, at - HOUR, &utc, HOUR).unwrap_err();
            assert!(why.contains("+00:00") && why.contains("+01:00"), "{why}");
            assert!(Timing::new(at, r, at - HOUR, &cet, HOUR).is_ok());
        }
        // Asked in winter for a summer day: what counts is the offset then.
        let (now, at) = (ts("2027-01-02T08:00:00Z"), ts("2027-07-05T08:00:00+02:00"));
        assert!(Timing::new(at, Repeat::Daily, now, &|_| HOUR, 2 * HOUR).is_err());
        assert!(Timing::new(at, Repeat::Daily, now, &cet, 2 * HOUR).is_ok());
    }

    #[test]
    fn asking_home_assistant_for_its_zone() {
        assert_eq!(
            zone_question(1_800_000_000),
            "{% set t = 1800000000 %}{{ t | timestamp_custom('%z', true) }}"
        );
        for (s, o) in [
            ("+0100", HOUR),
            (" -0330\n", -(3 * HOUR + 1800)),
            ("+0000", 0),
            ("+1400", 14 * HOUR),
        ] {
            assert_eq!(zone_answer(s), Some(o), "{s}");
        }
        for s in [
            "",
            "0100",
            "+01:00",
            "+01000",
            "+2400",
            "+0160",
            "+01è",
            "Europe/Rome",
        ] {
            assert_eq!(zone_answer(s), None, "{s}");
        }
    }

    #[test]
    fn names_are_shown_never_evaluated() {
        let mut c = blind(timing("2027-01-02T08:00:00+01:00", Repeat::Once));
        c.name = "Alfred: {{ states('x') }} \"è\"\n- id: 'x' #!secret \u{202e}\u{1f4a1}".into();
        c.room = Some("{% set x %}\r\nRoom".into());
        let a = to_automation(&c).unwrap();
        assert_eq!(
            a["alias"],
            "Alfred: {{ states('x') }} \"è\" - id: 'x' #!secret \u{1f4a1}"
        );
        assert_eq!(a["description"], "home-companion; room: {% set x %} Room");
        // Nowhere else, and it comes back.
        for k in ["triggers", "conditions", "actions"] {
            let s = a[k].to_string();
            assert!(!s.contains("states(") && !s.contains("set x"), "{s}");
        }
        let back = from_automation(&a).unwrap();
        assert_eq!(to_automation(&back).unwrap(), a);
        c.name = " \n ".into();
        c.room = Some("\t".into());
        let a = to_automation(&c).unwrap();
        assert_eq!(a["alias"], "home-companion");
        assert_eq!(from_automation(&a).unwrap().room, None);
        c.name = "è".repeat(500);
        let a = to_automation(&c).unwrap();
        assert_eq!(a["alias"].as_str().unwrap().chars().count(), 120);
    }

    #[test]
    fn nothing_evaluated_takes_free_text() {
        let ok = blind(timing("2027-01-02T08:00:00+01:00", Repeat::Once));
        let bad = |f: &dyn Fn(&mut Later)| {
            let mut c = ok.clone();
            f(&mut c);
            to_automation(&c).unwrap_err()
        };
        for e in [
            "",
            "all",
            "cover.",
            ".blind",
            "cover.blind.x",
            "cover.Blind",
            "cover.bli nd",
            "cover._blind",
            "cover.blind_",
            "cover.{{ 1 }}",
            "{{ states('cover.x') }}",
            "cover.blind\n",
            "cover.blìnd",
            "light.desk",
            "lock.front_door",
            "automation.other",
        ] {
            bad(&|c| c.entity_ids = vec![e.into()]);
        }
        bad(&|c| c.entity_ids.clear());
        bad(&|c| c.entity_ids.push("cover.blind".into()));
        bad(&|c| c.entity_ids.push("light.desk".into()));
        bad(&|c| c.entity_ids = (0..=MAX_ENTITIES).map(|i| format!("cover.b{i}")).collect());
        for s in [
            "",
            "open",
            "toggle",
            "nope",
            "Open_cover",
            "open_cover ",
            "{{ x }}",
            "cover.open_cover",
        ] {
            bad(&|c| {
                c.service = s.into();
                c.data = json!({});
            });
        }
        for d in [
            json!({}),
            json!(null),
            json!({"position": "{{ 20 }}"}),
            json!({"position": 101}),
            json!({"position": 20, "entity_id": "cover.other"}),
            json!({"position": 20, "{{ x }}": 1}),
        ] {
            bad(&|c| c.data = d.clone());
        }
        for id in [
            "",
            "123",
            "home_companion_later_",
            "home_companion_later_../x",
            "home_companion_later_a b",
        ] {
            bad(&|c| c.id = id.into());
        }
        // Texts and lists of the services that take them.
        let mut light = ok.clone();
        light.entity_ids = vec!["light.desk".into()];
        light.service = "turn_on".into();
        for good in [
            json!({"effect": "Rainbow #2: 'slow'"}),
            json!({"rgb_color": [255, 0, 10], "transition": 2.5}),
        ] {
            light.data = good;
            let a = to_automation(&light).unwrap();
            assert_eq!(from_automation(&a).unwrap(), light);
        }
        for evil in [
            json!({"effect": "{{ x }}"}),
            json!({"effect": "{% x %}"}),
            json!({"effect": "{# x #}"}),
            json!({"effect": "a\nb"}),
            json!({"effect": ""}),
            json!({"effect": "x".repeat(101)}),
            json!({"effect": null}),
            json!({"effect": {"a": 1}}),
            json!({"rgb_color": ["{{ x }}", 0, 0]}),
            json!({"rgb_color": [[1], 0, 0]}),
        ] {
            light.data = evil.clone();
            assert!(to_automation(&light).is_err(), "{evil}");
        }
    }

    #[test]
    fn nothing_that_depends_on_the_state_then() {
        for (e, s) in [
            ("light.desk", "toggle"),
            ("switch.plug", "toggle"),
            ("fan.study", "toggle"),
            ("input_boolean.guests", "toggle"),
            ("media_player.tv", "volume_up"),
            ("media_player.tv", "volume_down"),
            ("media_player.tv", "media_play_pause"),
            ("media_player.tv", "media_next_track"),
            ("media_player.tv", "media_previous_track"),
        ] {
            let mut c = blind(timing("2027-01-02T08:00:00+01:00", Repeat::Once));
            c.entity_ids = vec![e.into()];
            c.data = json!({});
            c.service = "turn_off".into();
            let mut a = to_automation(&c).unwrap();
            // Asked, and written by hand into an automation of ours.
            c.service = s.into();
            let why = to_automation(&c).unwrap_err();
            assert!(why.contains("depends on the state"), "{e} {s}: {why}");
            a["actions"][0]["action"] = json!(format!("{}.{s}", domain_of(e).unwrap()));
            match from_automation(&a) {
                Err(Unreadable::Edited { why: w, .. }) => assert_eq!(w, why),
                other => panic!("{e} {s}: {other:?}"),
            }
        }
    }

    /// Home Assistant takes any data when an automation is made, and refuses it at the time.
    #[test]
    fn values_home_assistant_would_refuse_then() {
        let try_ = |e: &str, s: &str, data: Value| {
            let mut c = blind(timing("2027-01-02T08:00:00+01:00", Repeat::Once));
            c.entity_ids = vec![e.into()];
            c.service = s.into();
            c.data = data;
            to_automation(&c)
        };
        for (e, s, good, bad) in [
            (
                "media_player.tv",
                "volume_set",
                json!({"volume_level": 0.3}),
                vec![
                    json!({}),
                    json!({"volume_level": 5}),
                    json!({"volume_level": "0.3"}),
                ],
            ),
            (
                "media_player.tv",
                "volume_mute",
                json!({"is_volume_muted": true}),
                vec![
                    json!({"is_volume_muted": "yes"}),
                    json!({"is_volume_muted": 1}),
                ],
            ),
            (
                "light.desk",
                "turn_on",
                json!({"brightness": 255, "rgb_color": [255, 0, 10], "transition": 2.5}),
                vec![
                    json!({"brightness": 256}),
                    json!({"brightness": -1}),
                    json!({"transition": "soon"}),
                    json!({"transition": -1}),
                    json!({"color_temp_kelvin": 0}),
                    json!({"color_temp_kelvin": true}),
                    json!({"color_name": 3}),
                    json!({"rgb_color": [255, 0]}),
                    json!({"rgb_color": [255, 0, 10, 0]}),
                    json!({"rgb_color": [255, 0, 256]}),
                    json!({"rgb_color": 255}),
                ],
            ),
            (
                "climate.study",
                "set_temperature",
                json!({"temperature": 20.5, "hvac_mode": "heat"}),
                vec![
                    json!({"temperature": [1, 2]}),
                    json!({"temperature": "warm"}),
                    json!({"temperature": 20, "hvac_mode": "hot"}),
                ],
            ),
            (
                "input_number.level",
                "set_value",
                json!({"value": -3}),
                vec![json!({"value": "abc"}), json!({"value": false})],
            ),
            (
                "input_select.scene",
                "select_option",
                json!({"option": "Evening"}),
                vec![json!({"option": 3}), json!({"option": true})],
            ),
        ] {
            assert!(try_(e, s, good.clone()).is_ok(), "{s} {good}");
            for b in bad {
                assert!(try_(e, s, b.clone()).is_err(), "{s} {b}");
            }
        }
    }

    #[test]
    fn every_field_has_its_kind() {
        for (domain, services) in crate::house::SERVICES {
            for f in services.iter().flat_map(|(_, fields)| *fields) {
                assert!(FIELDS.iter().any(|(k, _)| k == f), "{domain}: {f}");
            }
        }
    }

    #[test]
    fn times_no_automation_can_have() {
        let once = |at, offset| Timing::Once { at, offset };
        let every = |days, from, second| Timing::Every { days, from, second };
        let at = ts("2027-01-02T08:00:00+01:00");
        for good in [once(at, 0), every(Days::One(6), 20_000, 86_399)] {
            assert_eq!(check(&blind(good)), Ok(()), "{good:?}");
        }
        for bad in [
            once(at, 61),
            once(at, DAY),
            once(at, -DAY),
            once(0, 0),
            once(-at, 0),
            once(i64::MAX, 0),
            every(Days::One(7), 20_000, 0),
            every(Days::One(9), 20_000, 0),
            every(Days::All, 20_000, 86_400),
            every(Days::All, 0, 0),
            every(Days::All, i64::MAX, 0),
        ] {
            assert_eq!(
                to_automation(&blind(bad)),
                Err("when: not a time".into()),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn the_users_automations_are_not_ours() {
        let mut a =
            to_automation(&blind(timing("2027-01-02T08:00:00+01:00", Repeat::Once))).unwrap();
        for id in [
            json!("1700000000000"),
            json!("my_home_companion_later_1"),
            json!("HOME_COMPANION_LATER_1"),
            // Our prefix, but no id of ours: written by hand. In a URL these would be another path.
            json!("home_companion_later_"),
            json!("home_companion_later_x/../1700000000000"),
            json!("home_companion_later_x?y"),
            json!("home_companion_later_A b"),
            json!(format!("home_companion_later_{}", "1".repeat(41))),
            json!(5),
            Value::Null,
        ] {
            a["id"] = id;
            assert_eq!(from_automation(&a), Err(Unreadable::NotOurs));
        }
        assert_eq!(from_automation(&json!({})), Err(Unreadable::NotOurs));
        assert_eq!(from_automation(&json!("x")), Err(Unreadable::NotOurs));
    }

    #[test]
    fn changed_by_hand() {
        let once =
            to_automation(&blind(timing("2027-01-02T08:00:00+01:00", Repeat::Once))).unwrap();
        // Still a command: another time, value, name; what the editor adds.
        let mut a = once.clone();
        a["triggers"][0]["at"] = json!("09:30");
        a["alias"] = json!("Blind at half past nine");
        a["actions"][0]["data"]["position"] = json!(40);
        a["actions"][0]["metadata"] = json!({});
        a["actions"][1]["metadata"] = json!({});
        a["actions"][0]["target"]["entity_id"] = json!("cover.blind");
        let c = from_automation(&a).unwrap();
        assert_eq!(c.timing, timing("2027-01-02T09:30:00+01:00", Repeat::Once));
        assert_eq!(c.name, "Blind at half past nine");
        assert_eq!(c.data, json!({"position": 40}));
        // Another description: the room is not known any more.
        a["description"] = json!("mine now");
        assert_eq!(from_automation(&a).unwrap().room, None);

        let change = |path: &str, v: Value| {
            let mut a = once.clone();
            *a.pointer_mut(path).unwrap() = v;
            a
        };
        for (path, v) in [
            ("/triggers", json!([])),
            ("/triggers/0/trigger", json!("sunset")),
            ("/triggers/0/at", json!("input_datetime.x")),
            ("/triggers/0/at", json!("08:00:00Z")),
            ("/triggers/0/at", json!("24:00:00")),
            ("/triggers/0/at", json!(28800)),
            ("/conditions", json!([])),
            ("/conditions/0/value_template", json!("{{ true }}")),
            (
                "/conditions/0/value_template",
                json!("{{ now().strftime('%Y-%m-%d %z') == '2027-02-30 +0100' }}"),
            ),
            (
                "/conditions/0/value_template",
                json!("{{ now().strftime('%Y-%m-%d %z') == '2027-01-02 +0100' or 'a' == 'a' }}"),
            ),
            ("/actions", json!([])),
            ("/actions/0/action", json!("light.turn_on")),
            ("/actions/0/action", json!("cover.toggle")),
            ("/actions/0/target", json!({"area_id": "study"})),
            ("/actions/0/target/entity_id", json!("{{ x }}")),
            ("/actions/0/data/position", json!("{{ x }}")),
            ("/actions/1/data/stop_actions", json!(true)),
            ("/mode", json!("parallel")),
        ] {
            assert!(edited(&change(path, v.clone())), "{path} {v}");
        }
        // A field or a step more.
        for (path, k) in [
            ("", "variables"),
            ("/triggers/0", "weekday"),
            ("/actions/0", "enabled"),
        ] {
            let mut a = once.clone();
            a.pointer_mut(path).unwrap()[k] = json!({"x": 1});
            assert!(edited(&a), "{path} {k}");
        }
        let mut a = once.clone();
        a["actions"]
            .as_array_mut()
            .unwrap()
            .push(json!({"delay": 5}));
        assert_eq!(
            from_automation(&a),
            Err(Unreadable::Edited {
                name: "Alfred: Blind to 20%".into(),
                why: "actions".into()
            })
        );
        // Without its last step a single one would be read as a repeating one: it is not.
        let mut a = once.clone();
        a["actions"].as_array_mut().unwrap().pop();
        assert!(edited(&a));
        // Days that are none of our repeats.
        let mut a =
            to_automation(&blind(timing("2027-01-02T08:00:00+01:00", Repeat::Weekend))).unwrap();
        a["conditions"][1]["weekday"] = json!(["mon", "wed"]);
        assert!(edited(&a));
        a["conditions"][1]["weekday"] = json!("wed");
        let c = from_automation(&a).unwrap();
        assert_eq!(c.timing.repeat(), Repeat::Weekly);
        assert_eq!(
            c.timing.next(ts("2027-01-02T00:00:00Z"), &cet),
            Some(ts("2027-01-06T08:00:00+01:00"))
        );
    }

    #[test]
    fn next_and_last_times() {
        let t = |s: &str| ts(s);
        let d = timing("2027-01-04T08:00:00+01:00", Repeat::Weekdays); // a Monday
        assert_eq!(d.last(t("2027-01-04T07:59:59+01:00"), &cet), None);
        assert_eq!(
            d.next(t("2027-01-01T00:00:00Z"), &cet),
            Some(t("2027-01-04T08:00:00+01:00"))
        );
        let friday = t("2027-01-08T08:00:00+01:00");
        assert_eq!(d.last(friday, &cet), Some(friday));
        assert_eq!(d.next(friday, &cet), Some(friday + 3 * DAY));
        assert_eq!(d.last(friday + 2 * DAY, &cet), Some(friday));
        // Asked for a Monday "at the weekend": from the next Saturday.
        let w = timing("2027-01-04T10:00:00+01:00", Repeat::Weekend);
        assert_eq!(
            w.next(t("2027-01-04T00:00:00Z"), &cet),
            Some(t("2027-01-09T10:00:00+01:00"))
        );
    }

    #[test]
    fn when_the_clocks_change() {
        let t = |s: &str| ts(s);
        // Every day at eight stays at eight.
        let d = timing("2027-03-27T08:00:00+01:00", Repeat::Daily);
        assert_eq!(
            d.next(t("2027-03-27T12:00:00Z"), &cet),
            Some(t("2027-03-28T08:00:00+02:00"))
        );
        // The hour that is skipped: not that day, as Home Assistant does, and not missed.
        let d = timing("2027-03-27T02:30:00+01:00", Repeat::Daily);
        let after = t("2027-03-28T12:00:00+02:00");
        assert_eq!(d.last(after, &cet), Some(t("2027-03-27T02:30:00+01:00")));
        assert_eq!(d.next(after, &cet), Some(t("2027-03-29T02:30:00+02:00")));
        let w = timing("2027-03-21T02:30:00+01:00", Repeat::Weekly);
        assert_eq!(
            w.next(t("2027-03-21T12:00:00Z"), &cet),
            Some(t("2027-04-04T02:30:00+02:00"))
        );
        // The hour that comes twice: a repeating one counts from the first of the two.
        let d = timing("2027-10-30T02:30:00+02:00", Repeat::Daily);
        assert_eq!(
            d.next(t("2027-10-30T12:00:00Z"), &cet),
            Some(t("2027-10-31T02:30:00+02:00"))
        );
        // A single one runs in its own of the two: the date carries the offset.
        let first = blind(timing("2027-10-31T02:30:00+02:00", Repeat::Once));
        let second = blind(timing("2027-10-31T02:30:00+01:00", Repeat::Once));
        let (a, b) = (
            to_automation(&first).unwrap(),
            to_automation(&second).unwrap(),
        );
        assert_eq!(a["triggers"], b["triggers"]);
        assert_ne!(a["conditions"], b["conditions"]);
        assert_eq!(from_automation(&a).unwrap(), first);
        assert_eq!(from_automation(&b).unwrap(), second);
    }

    #[test]
    fn ours_among_the_states() {
        let states = json!([
            {"entity_id": "light.desk", "state": "on", "attributes": {}},
            {"entity_id": "automation.night", "state": "on",
             "attributes": {"id": "1700000000000", "friendly_name": "home_companion_later_1"}},
            {"entity_id": "automation.by_hand", "state": "on",
             "attributes": {"id": "home_companion_later_x/../1700000000000"}},
            {"entity_id": "automation.yaml_only", "state": "on", "attributes": {}},
            {"entity_id": "automation.alfred_blind", "state": "off",
             "attributes": {"id": "home_companion_later_1", "friendly_name": "Alfred: Blind",
                "last_triggered": "2027-01-02T07:00:00.216300+00:00", "current": 0, "mode": "single"}},
            {"entity_id": "automation.alfred_lamp", "state": "on",
             "attributes": {"id": "home_companion_later_2", "friendly_name": "Alfred: Lamp",
                "last_triggered": null, "current": 1}},
        ]);
        let ours = find_ours(&states);
        assert_eq!(ours.len(), 2);
        assert_eq!(ours[0].entity_id, "automation.alfred_blind");
        assert_eq!(ours[0].last_triggered, Some(ts("2027-01-02T07:00:00Z")));
        assert!(!ours[0].armed() && !ours[0].running);
        assert!(ours[1].armed() && ours[1].running);
        assert_eq!(ours[1].last_triggered, None);
        assert!(find_ours(&Value::Null).is_empty());
    }

    #[test]
    fn devices_that_are_gone() {
        let mut c = blind(timing("2027-01-02T08:00:00+01:00", Repeat::Once));
        c.entity_ids.push("cover.blind_2".into());
        let states = json!([
            {"entity_id": "cover.blind", "state": "unavailable", "attributes": {}},
            {"entity_id": "cover.blind_20", "state": "open", "attributes": {}},
        ]);
        assert_eq!(c.missing(&states), ["cover.blind_2"]);
        assert_eq!(c.missing(&json!([])).len(), 2);
        c.entity_ids.pop();
        assert!(c.missing(&states).is_empty());
    }

    /// As Home Assistant 2026.12 gives them back: `automation/config` answers with the
    /// configuration that was posted, its keys in Home Assistant's order.
    #[test]
    fn read_from_home_assistant() {
        let read = |s: &str| from_automation(&serde_json::from_str(s).unwrap()).unwrap();
        let c = read(
            r#"{"id": "home_companion_later_1800000000123_00000007", "alias": "Alfred: Blind to 20%",
                "description": "home-companion; room: Kids room",
                "triggers": [{"trigger": "time", "at": "08:00:00"}],
                "conditions": [{"condition": "template",
                    "value_template": "{{ now().strftime('%Y-%m-%d %z') == '2027-01-02 +0100' }}"}],
                "actions": [{"action": "cover.set_cover_position",
                        "target": {"entity_id": ["cover.blind"]}, "data": {"position": 20}},
                    {"action": "automation.turn_off",
                        "target": {"entity_id": "{{ this.entity_id }}"},
                        "data": {"stop_actions": false}}],
                "mode": "single"}"#,
        );
        assert_eq!(c, blind(timing("2027-01-02T08:00:00+01:00", Repeat::Once)));
        // Weekly, saved again from the editor: `metadata`, and a text for a list of one.
        let c = read(
            r#"{"id": "home_companion_later_1800000000123_00000007", "alias": "Alfred: Blind to 20%",
                "description": "home-companion; room: Kids room",
                "triggers": [{"trigger": "time", "at": "08:00:00"}],
                "conditions": [{"condition": "template",
                    "value_template": "{{ now().strftime('%Y-%m-%d') >= '2027-01-02' }}"},
                    {"condition": "time", "weekday": "sat"}],
                "actions": [{"action": "cover.set_cover_position", "metadata": {},
                    "target": {"entity_id": "cover.blind"}, "data": {"position": 20}}],
                "mode": "single"}"#,
        );
        assert_eq!(
            c,
            blind(timing("2027-01-02T08:00:00+01:00", Repeat::Weekly))
        );
    }

    #[test]
    fn how_a_single_command_went() {
        let at = ts("2027-01-02T08:00:00+01:00");
        let once = timing("2027-01-02T08:00:00+01:00", Repeat::Once);
        let see = |state: &str, last: Option<i64>| Seen {
            entity_id: "automation.alfred_blind".into(),
            state: state.into(),
            last_triggered: last,
            ..Seen::default()
        };
        let st = |s: &Seen, now| status(&once, s, now, &cet);
        assert_eq!(st(&see("on", None), at - 60), Status::Waiting);
        assert_eq!(st(&see("on", None), at + 30), Status::Waiting);
        assert_eq!(st(&see("on", None), at + GRACE), Status::Missed);
        assert_eq!(st(&see("off", Some(at)), at + 5), Status::Done);
        assert_eq!(st(&see("on", Some(at)), at + 5), Status::Failed);
        assert_eq!(st(&see("off", None), at - 60), Status::SwitchedOff);
        assert_eq!(st(&see("off", None), at + 600), Status::SwitchedOff);
        // Run by hand before its time: done; failed by hand, it still waits.
        assert_eq!(st(&see("off", Some(at - 900)), at - 60), Status::Done);
        assert_eq!(st(&see("on", Some(at - 900)), at - 60), Status::Waiting);
        assert_eq!(st(&see("on", Some(at - 900)), at + 600), Status::Missed);
        for s in ["unavailable", "unknown", ""] {
            assert_eq!(st(&see(s, None), at), Status::Unknown);
        }
        let mut s = see("on", Some(at));
        s.running = true;
        assert_eq!(st(&s, at + 5), Status::Running);
        // Home Assistant crashed after it ran: only the logbook knows.
        let t = at as f64;
        let log = |rows: Value| {
            let mut s = see("on", None);
            s.id = "home_companion_later_1".into();
            s.with_logbook(&rows)
        };
        let started = json!({"entity_id": "automation.alfred_blind", "message": "triggered by time",
            "item_id": "home_companion_later_1", "domain": "automation", "when": t + 0.4});
        let off = json!({"entity_id": "automation.alfred_blind", "state": "off", "when": t + 0.5});
        let on = json!({"entity_id": "automation.alfred_blind", "state": "on", "when": t + 300.0});
        let ran = log(json!([started, off, on]));
        assert_eq!(st(&ran, at + 600), Status::Done);
        assert_eq!(st(&log(json!([started, on])), at + 600), Status::Failed);
        assert_eq!(st(&log(json!([on])), at + 600), Status::Missed);
        assert_eq!(st(&log(Value::Null), at + 600), Status::Missed);
        // An older Home Assistant does not say which automation in `item_id`: the entity does.
        let mut old = started.clone();
        old.as_object_mut().unwrap().remove("item_id");
        assert_eq!(st(&log(json!([old, off, on])), at + 600), Status::Done);
        assert_eq!(st(&log(json!([old])), at + 600), Status::Failed);
        // Under this entity id there was another automation; a note somebody wrote about it.
        let mut before = started.clone();
        before["item_id"] = json!("1700000000000");
        assert_eq!(st(&log(json!([before])), at + 600), Status::Missed);
        let mut note = old.clone();
        note["message"] = json!("was looked at");
        assert_eq!(st(&log(json!([note])), at + 600), Status::Missed);
        // Another automation's rows say nothing.
        let mut other = started.clone();
        other["entity_id"] = json!("automation.night");
        assert_eq!(st(&log(json!([other])), at + 600), Status::Missed);
    }

    #[test]
    fn a_failed_command_switched_off_by_hand_is_not_done() {
        let at = ts("2027-01-02T08:00:00+01:00");
        let once = timing("2027-01-02T08:00:00+01:00", Repeat::Once);
        let went = |state: &str, last: Option<i64>, rows: Value| {
            let s = Seen {
                entity_id: "automation.alfred_blind".into(),
                id: "home_companion_later_1".into(),
                state: state.into(),
                last_triggered: last,
                ..Seen::default()
            };
            status(&once, &s.with_logbook(&rows), at + 2 * HOUR, &cet)
        };
        let started = json!({"entity_id": "automation.alfred_blind", "message": "triggered by time",
            "item_id": "home_companion_later_1", "domain": "automation", "when": at as f64 + 0.4});
        let off = |after: i64| {
            json!({"entity_id": "automation.alfred_blind", "state": "off",
                "when": (at + after) as f64 + 0.5})
        };
        // Refused at eight, switched off by somebody at nine.
        let rows = json!([started, off(HOUR)]);
        assert_eq!(went("off", Some(at), rows.clone()), Status::Failed);
        assert_eq!(went("on", None, rows), Status::Failed);
        // By itself, at once; what comes later (a restart, somebody) changes nothing.
        for rows in [
            json!([started, off(0)]),
            json!([started, off(0), off(HOUR)]),
            json!([off(HOUR), off(0), started]),
            json!([off(-HOUR), started, off(20)]),
        ] {
            assert_eq!(went("off", Some(at), rows.clone()), Status::Done, "{rows}");
            assert_eq!(went("on", None, rows.clone()), Status::Done, "{rows}");
        }
        // Without the logbook the states cannot tell the two apart.
        assert_eq!(went("off", Some(at), Value::Null), Status::Done);
    }

    #[test]
    fn how_a_repeating_command_goes() {
        let at = ts("2027-01-04T08:00:00+01:00");
        let daily = timing("2027-01-04T08:00:00+01:00", Repeat::Daily);
        let st = |state: &str, last: Option<i64>, now| {
            let s = Seen {
                state: state.into(),
                last_triggered: last,
                ..Seen::default()
            };
            status(&daily, &s, now, &cet)
        };
        assert_eq!(st("on", None, at - 60), Status::Waiting);
        assert_eq!(st("on", None, at + 30), Status::Waiting);
        assert_eq!(st("on", None, at + 90), Status::Missed);
        assert_eq!(st("on", Some(at), at + 90), Status::Waiting);
        assert_eq!(st("on", Some(at), at + DAY + 30), Status::Waiting);
        assert_eq!(st("on", Some(at), at + DAY + 90), Status::Missed);
        assert_eq!(st("off", Some(at), at + 90), Status::SwitchedOff);
        assert_eq!(st("unavailable", None, at), Status::Unknown);
    }

    #[test]
    fn dates() {
        for (day, s) in [
            (0, "1970-01-01"),
            (20_762, "2026-11-05"),
            (21_244, "2028-03-01"),
            (21_243, "2028-02-29"),
        ] {
            assert_eq!(date(day), s);
            assert_eq!(ts(&format!("{s}T00:00:00Z")), day * DAY);
        }
        assert_eq!(weekday(20_762), 3, "a Thursday");
        assert_eq!(time(8 * HOUR + 65), "08:01:05");
    }
}
