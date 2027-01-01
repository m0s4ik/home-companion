// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The events the brain sends to the body on a `subscribe` connection (control.rs), one JSON
//! object per line. This file is the contract: the brain builds every event here, the body
//! parses them in crates/home-companion/src/brain_link.rs, and both test against the same
//! examples in `contract/events.jsonl`.
//!
//! | event | fields | what the body does |
//! |---|---|---|
//! | `notify` | `id`, `kind`, `how`, `late`, `text`, `due_at`; for another room also `to` (`assist_satellite.*` entities) and `room` | a reminder card (agent/upkeep.rs builds it); with `to` the body has it shown in that room, and says `job.here` when nobody there does |
//! | `timer` | `seconds`, `name` (optional); for another room also `id`, `to` (`assist_satellite.*` entities), `room` (what it is called) | a local timer; with `to` one in that room, answered with `timer.result` (intercom.rs) |
//! | `timer_cancel` | `all` | stops the last timer, or all |
//! | `dnd` | `on`, `minutes` (optional) | do not disturb on for `minutes`, or until the body's default (an hour by day, the morning at night); off when `on` is false |
//! | `alarm` | `hour`, `minute`, `days` | a local alarm (days: bit 0 = Monday; 0 = once) |
//! | `changed` | `id`, `entity_id`, `name`, `service`, `state` (or null), `undo` | a card "done" for a house command, with "Undo" when `undo` |
//! | `confirm` | `id`, `text`, `names` (the full name of each device), `expires_at` (unix s, asked + 30 s; 45 s for an appointment, 60 s with `needs`), `needs` (`pin`; absent = a yes), `later` (true; absent = false), `cancels` (true; absent = false), `undo` (false; absent = true) | a Yes/No card; the answer goes back as `confirm.answer` (or as a `turn` that `answers` it). With `needs` = `pin` the card asks the PIN: only a right one, checked by the body, answers yes (`confirm.answer` with `via` = `pin`); any other yes is ignored, a no closes it from anywhere. `later`: it is about a command for later, or a new appointment, whose yes may take Home Assistant up to 40 s before its `confirm_done`. `undo` false: what its yes does cannot be put back, so once it is being carried out there is no Cancel. `cancels`: it is whether to take commands for later away: "cancel" said to it is a yes |
//! | `confirm_pending` | `id`, `until_ms` (unix ms) | a spoken yes was heard: the commands run at `until_ms` unless a no (or the stop word) comes first |
//! | `confirm_done` | `id`, `yes` (true/false; null = nobody answered), `via` (`screen`, `pin`, `voice_reflex`, `voice_ha`, `stop`, `timeout`, `replaced`: another question took its place, or the room lock was turned on or off), `failed` (names of the devices that did not do it), `unsure` (true; absent = false) | the question is over, exactly once per question; after a yes its `changed` events come first. `unsure`: Home Assistant did not answer, and what is in `failed` (an appointment) may have been done all the same |
//! | `later` | `change`: `set` (`id`, `name`, `when`, `repeat`, `pin`), `cancelled` (`id`, `name`), `missed` and `failed` (`id`, `name`, `when`, `repeat`), `not_set` and `not_cancelled` (`name`, `why`), `not_asked` (`name`) | a house command for later (agent/planned.rs). `set`: a card with its time and "Cancel" (`later.cancel`; it asks the PIN when `pin`). `cancelled`: that card, and the row of the list, go. `missed`, `failed`: a card without a sound: at `when` it did not run (Home Assistant was off), or Home Assistant refused it; told once, by the device that made it. `not_set`: after a yes, it was not made; `why` is one of the `code`s of `later.list` and `later.cancel` (control.rs), and the `confirm_done` that follows names its devices in `failed`. `not_cancelled`: the same for one that was to be taken away. `not_asked`: a question (`name`: its words) that was never asked, because another one was waiting for its answer: the user is told to ask again. With any of them, a list that is open is read again (`later.list`). What other devices make or cancel is not told |
//! | `show_view` | `path` (a Home Assistant path) or `camera` (a `camera.*` entity) | opens Home Assistant's view there |
//! | `show_agenda` | (none) | opens the agenda's page (behind the PIN on a device held to its room) |
//! | `take_photo` | (none) | the camera page with its countdown, then a photo kept on the device |
//! | `upcoming` | `items`: `start`, `end` (unix s), `all_day`, `title`, `calendar` | the calendar events for the "next" card, soonest first; sent on subscribe and when they change |
//! | `agenda` | `items`: `start`, `end` (unix s), `all_day`, `title`, `calendar`, `calendar_name`; `more` (true; absent = false) | the same for the agenda's page: today and the six days after it, at most 40 (`more`: there are others); a `title` may be empty; sent on subscribe and when they change |
//! | `notes` | `items`: `id`, `text`, `created` (unix s) | the board's notes, all of them, oldest first; sent on subscribe and at every change (notes.rs) |
//! | `radio` | `id`, `action` (`play`, `news`, `stop`, `status`, `timer`), `name` (with `play`, optional), `minutes` (with `timer`) | only to subscriptions that asked for it (`"only":["radio"]`): the body plays, stops or tells, and answers with `radio.result` (radio.rs) |
//! | `sounds` | `id`, `action` (`list`, `on`, `off`, `all_off`, `level`, `timer`), `sound` (with on, off, level), `level`, `minutes` | only to subscriptions that asked for it (`"only":["sounds"]`): the body's background sounds, answered with `sounds.result` (sounds.rs) |
//! | `timer_change` | `id`, `action` (`add`, `take`, `pause`, `resume`), `seconds` (with add, take), `name` (optional) | only to subscriptions that asked for it: a timer of the body's is changed, answered with `alarms.result` (alarms.rs) |
//! | `alarms` | `id`, `action` (`list`, `cancel`, `skip_next`, `skip_tomorrow`, `stop`, `snooze`), `time` (`HH:MM`, with cancel), `minutes` (with snooze, optional) | only to subscriptions that asked for it: the body's alarms, answered with `alarms.result` (alarms.rs) |
//! | `intercom` | `id`, `action` (`message`, `record`, `call`, `reply`, `hang_up`), `to` (`assist_satellite.*` entities; with message, record, call), `room` (what they are called) | only to subscriptions that asked for it (`"only":["intercom"]`): a message in the user's voice, a call, an answer; answered with `intercom.result` (intercom.rs) |
//! | `recipe` | `action` (`show`, `next`, `back`, `close`); with `show`: `title`, `servings` (optional), `ingredients` (`name`, `amount` optional), `steps` (`text`, `minutes` optional) | the recipe's page, the step after or before the one shown (nothing without a recipe), or that page closed. The text is plain and within the limits of agent/recipe.rs; the body checks them again |

use serde_json::{Value, json};

use crate::later::Repeat;
use crate::question::{Needs, Then};

/// A timer of `seconds`, with what it is for ("pasta") when the user said it.
pub fn timer(seconds: i64, name: Option<&str>) -> Value {
    match name.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => json!({"event": "timer", "seconds": seconds, "name": n}),
        None => json!({"event": "timer", "seconds": seconds}),
    }
}

/// The same for another room, whose satellites are `to`: the body asks them, and answers `id` with
/// `timer.result`.
pub fn timer_there(id: i64, seconds: i64, name: Option<&str>, to: &[String], room: &str) -> Value {
    let mut v = timer(seconds, name);
    v["id"] = json!(id);
    v["to"] = json!(to);
    v["room"] = json!(room);
    v
}

pub fn timer_cancel(all: bool) -> Value {
    json!({"event": "timer_cancel", "all": all})
}

/// Do not disturb on (for `minutes`, or the body's default when None) or off.
pub fn dnd(on: bool, minutes: Option<i64>) -> Value {
    match (on, minutes) {
        (true, Some(m)) => json!({"event": "dnd", "on": true, "minutes": m}),
        _ => json!({"event": "dnd", "on": on}),
    }
}

/// The day ahead in words, asked with `briefing.now` and this id.
pub fn briefing(id: i64, text: &str) -> Value {
    json!({"event": "briefing", "id": id, "text": text})
}

/// A recipe as agent/recipe.rs cleaned it, for the screen.
pub fn recipe_show(mut recipe: Value) -> Value {
    recipe["event"] = json!("recipe");
    recipe["action"] = json!("show");
    recipe
}

/// `go`: "next" or "back", from the step shown.
pub fn recipe_go(go: &str) -> Value {
    json!({"event": "recipe", "action": go})
}

pub fn recipe_close() -> Value {
    json!({"event": "recipe", "action": "close"})
}

pub fn alarm(hour: u8, minute: u8, days: u8) -> Value {
    json!({"event": "alarm", "hour": hour, "minute": minute, "days": days})
}

/// A house command went through: `state` is the entity's state afterwards when known.
pub fn changed(
    id: i64,
    entity_id: &str,
    name: &str,
    service: &str,
    state: Option<&str>,
    undo: bool,
) -> Value {
    json!({"event": "changed", "id": id, "entity_id": entity_id, "name": name,
           "service": service, "state": state, "undo": undo})
}

/// All that the sentence of the turn `id` (the body's) asked for is done, without the model: there
/// is nothing to wait for. After the `changed` of each device.
pub fn sentence_done(id: u64) -> Value {
    json!({"event": "sentence_done", "id": id})
}

/// House commands wait for a yes, or for the PIN: the question as the screen shows it, the
/// devices' names; `then`: what the yes does.
pub fn confirm(
    id: i64,
    text: &str,
    names: &[String],
    expires_at: i64,
    needs: Needs,
    then: &Then,
) -> Value {
    let mut v = json!({"event": "confirm", "id": id, "text": text, "names": names, "expires_at": expires_at});
    if let Some(n) = needs.name() {
        v["needs"] = json!(n);
    }
    if then.takes_long() {
        v["later"] = json!(true);
    }
    if then.cancels() {
        v["cancels"] = json!(true);
    }
    if !then.undoable(needs) {
        v["undo"] = json!(false);
    }
    v
}

/// A spoken yes to question `id`: the commands run at `until_ms` unless a no comes first.
pub fn confirm_pending(id: i64, until_ms: i64) -> Value {
    json!({"event": "confirm_pending", "id": id, "until_ms": until_ms})
}

/// The question `id` is over: `Some(answer)`, or `None` when nobody answered (timeout) or
/// another question took its place; `via` as in question.rs; `failed`: the devices that did
/// not do it after a yes.
pub fn confirm_done(id: i64, yes: Option<bool>, via: &str, failed: &[String]) -> Value {
    json!({"event": "confirm_done", "id": id, "yes": yes, "via": via, "failed": failed})
}

/// [`confirm_done`] after a yes, when Home Assistant did not say whether it did it.
pub fn confirm_unsure(id: i64, via: &str, failed: &[String]) -> Value {
    let mut v = confirm_done(id, Some(true), via, failed);
    v["unsure"] = json!(true);
    v
}

/// What happened to a house command for later.
pub enum Change<'a> {
    /// Made: `when` it runs (first), and whether cancelling it takes the PIN.
    Set {
        id: &'a str,
        name: &'a str,
        when: i64,
        repeat: Repeat,
        pin: bool,
    },
    Cancelled {
        id: &'a str,
        name: &'a str,
    },
    /// It should have run at `when`: Home Assistant was off, or refused it (`failed`).
    DidNotRun {
        id: &'a str,
        name: &'a str,
        failed: bool,
        when: i64,
        repeat: Repeat,
    },
    /// Not made, after a yes: `why` as in agent/planned.rs.
    NotSet {
        name: &'a str,
        why: &'a str,
    },
    /// Not taken away: the same.
    NotCancelled {
        name: &'a str,
        why: &'a str,
    },
    /// A question that would have taken the place of another one, by its words.
    NotAsked {
        question: &'a str,
    },
}

pub fn later(change: Change) -> Value {
    match change {
        Change::Set {
            id,
            name,
            when,
            repeat,
            pin,
        } => json!({"event": "later", "change": "set", "id": id, "name": name, "when": when,
            "repeat": repeat.name(), "pin": pin}),
        Change::Cancelled { id, name } => {
            json!({"event": "later", "change": "cancelled", "id": id, "name": name})
        }
        Change::DidNotRun {
            id,
            name,
            failed,
            when,
            repeat,
        } => json!({"event": "later", "change": if failed { "failed" } else { "missed" },
            "id": id, "name": name, "when": when, "repeat": repeat.name()}),
        Change::NotSet { name, why } => {
            json!({"event": "later", "change": "not_set", "name": name, "why": why})
        }
        Change::NotCancelled { name, why } => {
            json!({"event": "later", "change": "not_cancelled", "name": name, "why": why})
        }
        Change::NotAsked { question } => {
            json!({"event": "later", "change": "not_asked", "name": question})
        }
    }
}

/// What to open in Home Assistant's view.
pub enum View<'a> {
    /// A dashboard path ("/lovelace/energy").
    Path(&'a str),
    /// A `camera.*` entity.
    Camera(&'a str),
}

pub fn show_view(view: View) -> Value {
    match view {
        View::Path(p) => json!({"event": "show_view", "path": p}),
        View::Camera(c) => json!({"event": "show_view", "camera": c}),
    }
}

/// "Show my agenda" through Home Assistant: the body's own page.
pub fn show_agenda() -> Value {
    json!({"event": "show_agenda"})
}

/// "Fammi una foto" through Home Assistant: the body's camera page with its countdown.
pub fn take_photo() -> Value {
    json!({"event": "take_photo"})
}

/// One calendar event for the "next" card.
pub struct Upcoming<'a> {
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub title: &'a str,
    pub calendar: &'a str,
}

pub fn upcoming(items: &[Upcoming]) -> Value {
    let items: Vec<Value> = items
        .iter()
        .map(|u| {
            json!({"start": u.start, "end": u.end, "all_day": u.all_day,
                   "title": u.title, "calendar": u.calendar})
        })
        .collect();
    json!({"event": "upcoming", "items": items})
}

/// The agenda: today and the six days after it, soonest first. `more`: there are others, left out.
pub fn agenda(items: &[crate::calendar::Event], more: bool) -> Value {
    let items: Vec<Value> = items
        .iter()
        .map(|e| {
            json!({"start": e.start, "end": e.end, "all_day": e.all_day, "title": e.title,
                   "calendar": e.calendar, "calendar_name": e.calendar_name})
        })
        .collect();
    let mut v = json!({"event": "agenda", "items": items});
    if more {
        v["more"] = json!(true);
    }
    v
}

/// The intercom tool's question to the body (intercom.rs): it answers with `intercom.result`.
pub fn intercom(id: i64, action: &str, to: &[String], room: &str) -> Value {
    json!({"event": "intercom", "id": id, "action": action, "to": to, "room": room})
}

/// The other rooms may not be the ones last told (this device's satellite is another): the body
/// asks `intercom.rooms` again. No answer.
pub fn intercom_rooms() -> Value {
    json!({"event": "intercom", "action": "rooms"})
}

/// The board's notes, all of them.
pub fn notes(items: &[crate::notes::Note]) -> Value {
    json!({"event": "notes", "items": items})
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The builders produce exactly the contract's examples (the body parses the same lines).
    #[test]
    fn builders_match_the_contract() {
        let built = [
            changed(
                41,
                "light.kitchen",
                "Kitchen light",
                "turn_off",
                Some("off"),
                true,
            ),
            sentence_done(7),
            confirm(
                42,
                "Close Living room blind?",
                &["Living room blind".to_string()],
                1_794_150_000,
                Needs::Yes,
                &Then::Do,
            ),
            confirm_pending(42, 1_794_150_001_000),
            confirm_done(42, Some(true), "voice_reflex", &[]),
            confirm_done(42, Some(true), "screen", &["Living room blind".to_string()]),
            confirm_done(43, Some(false), "stop", &[]),
            confirm_done(44, None, "timeout", &[]),
            show_view(View::Path("/lovelace/energy")),
            show_view(View::Camera("camera.front_door")),
            show_agenda(),
            take_photo(),
            upcoming(&[Upcoming {
                start: 1_794_150_000,
                end: 1_794_153_600,
                all_day: false,
                title: "Dentist",
                calendar: "calendar.family",
            }]),
            dnd(true, Some(60)),
            dnd(true, None),
            dnd(false, Some(5)),
            notes(&[
                crate::notes::Note {
                    id: 1,
                    text: "The plumber comes on Tuesday".into(),
                    created: 1_794_150_000,
                },
                crate::notes::Note {
                    id: 2,
                    text: "Water the plants".into(),
                    created: 1_794_153_600,
                },
            ]),
            crate::radio::Action::Play(Some("Jazz Example".into())).event(7),
            crate::radio::Action::Play(None).event(8),
            crate::radio::Action::Stop.event(9),
            crate::radio::Action::Status.event(10),
            crate::sounds::Action::On("rain".into()).event(11),
            crate::sounds::Action::Timer(30).event(12),
            crate::sounds::Action::List.event(13),
            intercom(14, "call", &["assist_satellite.kitchen".into()], "Kitchen"),
            intercom(15, "hang_up", &[], ""),
            intercom_rooms(),
            confirm(
                45,
                "To turn off Living room light, the PIN is needed.",
                &["Living room light".to_string()],
                1_794_150_060,
                Needs::Pin,
                &Then::Do,
            ),
            confirm(
                46,
                "Tomorrow at 8:00, open Living room blind?",
                &["Living room blind".to_string()],
                1_794_150_030,
                Needs::Yes,
                &Then::Schedule(crate::later::Timing::Once {
                    at: 1_794_211_200,
                    offset: 0,
                }),
            ),
            later(Change::Set {
                id: "home_companion_later_1794150000000_0a1b2c3d",
                name: "Living room blind to 20%",
                when: 1_794_211_200,
                repeat: Repeat::Once,
                pin: false,
            }),
            later(Change::Cancelled {
                id: "home_companion_later_1794150000000_0a1b2c3d",
                name: "Living room blind to 20%",
            }),
            later(Change::DidNotRun {
                id: "home_companion_later_1794150000000_0a1b2c3d",
                name: "Living room blind to 20%",
                failed: false,
                when: 1_794_211_200,
                repeat: Repeat::Weekdays,
            }),
            later(Change::DidNotRun {
                id: "home_companion_later_1794150000000_0a1b2c3d",
                name: "Living room blind to 20%",
                failed: true,
                when: 1_794_211_200,
                repeat: Repeat::Once,
            }),
            later(Change::NotSet {
                name: "Living room blind to 20%",
                why: "not_loaded",
            }),
            confirm(
                47,
                "Remove Living room blind to 20%, tomorrow at 8:00?",
                &["Living room blind to 20% (tomorrow at 8:00)".to_string()],
                1_794_150_030,
                Needs::Yes,
                &Then::Cancel(Vec::new()),
            ),
            later(Change::NotCancelled {
                name: "Living room blind to 20%",
                why: "gone",
            }),
            later(Change::NotAsked {
                question: "Remove Living room blind to 20%, tomorrow at 8:00",
            }),
            crate::alarms::Action::Timer {
                change: "add",
                seconds: Some(300),
                name: Some("Pasta".into()),
            }
            .event(14),
            crate::alarms::Action::Timer {
                change: "pause",
                seconds: None,
                name: None,
            }
            .event(15),
            crate::alarms::Action::List.event(16),
            crate::alarms::Action::Cancel(7, 0).event(17),
            crate::alarms::Action::SkipNext.event(18),
            crate::alarms::Action::Snooze(Some(20)).event(19),
            crate::alarms::Action::Snooze(None).event(20),
            crate::radio::Action::Timer(45).event(21),
            crate::radio::Action::News.event(46),
            crate::alarms::Action::SetRadio(7, 0, 31).event(22),
            briefing(23, "Sunny, up to 24 degrees. The dentist at 15:00."),
            crate::alarms::Action::Stop.event(24),
            crate::alarms::Action::SkipTomorrow.event(25),
            agenda(
                &[crate::calendar::Event {
                    start: 1_794_150_000,
                    end: 1_794_153_600,
                    all_day: false,
                    title: "Dentist".into(),
                    calendar: "calendar.family".into(),
                    calendar_name: "Family".into(),
                }],
                false,
            ),
            changed(
                48,
                "calendar.family",
                "Dentist",
                "create_event",
                None,
                false,
            ),
            confirm(
                49,
                "Add \"Dentist\" on Thursday, January 7 at 15:00 to the calendar Family?",
                &["Dentist".to_string()],
                1_794_150_045,
                Needs::Yes,
                &Then::Event(crate::calendar::NewEvent {
                    calendar: "calendar.family".into(),
                    calendar_name: "Family".into(),
                    title: "Dentist".into(),
                    span: crate::calendar::Span::Days { first: 0, last: 0 },
                }),
            ),
            confirm_unsure(49, "screen", &["Dentist".to_string()]),
            agenda(&[], true),
            recipe_show(json!({
                "title": "Risotto",
                "servings": "4 people",
                "ingredients": [{"name": "Rice", "amount": "320 g"}, {"name": "Salt"}],
                "steps": [{"text": "Toast the rice.", "minutes": 2}, {"text": "Serve."}]
            })),
            recipe_close(),
            recipe_go("next"),
            recipe_go("back"),
            timer_there(
                31,
                600,
                Some("pasta"),
                &["assist_satellite.kitchen".into()],
                "Kitchen",
            ),
        ];
        let lines: Vec<Value> = include_str!("../contract/events.jsonl")
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(built.len(), lines.len());
        for (b, l) in built.iter().zip(&lines) {
            assert_eq!(b, l);
        }
    }
}
