// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The body's control socket (`control_socket`, a Unix socket; mode 0660, the directory's group
//! `home-companion-brain`, which the body's user `home-companion` is in). One JSON object per line each way, one answer
//! per request:
//!
//! | request | answer |
//! |---|---|
//! | `{"cmd":"status"}` | `{"ok":true,"key":…,"provider":…,"model":…,"facts":N,"memory":B,"jobs":N,"tidy":{…}\|null}` |
//! | `{"cmd":"memory.list"}` | `{"ok":true,"facts":[{id,text,kind,importance,created,updated,status,origin}],"shown":N,"profile":"","notes":""}`: the active facts in the order the agent reads them (the first `shown` fit in its instructions), then the candidates (`status` = `candidate`); `profile`/`notes` always empty (kept for an older body) |
//! | `{"cmd":"memory.context"}` | `{"ok":true,"text":"- …\n- …","shown":N,"active":N,"rev":N}`: what the agent always knows; the body publishes `text` in Home Assistant when `rev` changes |
//! | `{"cmd":"memory.confirm","id":N}` | `{"ok":true,"confirmed":0\|1}`: "Right" on the screen |
//! | `{"cmd":"memory.delete","id":N}` | `{"ok":true,"deleted":0\|1}`: deleted or "Wrong" on the screen; the fact is kept as rejected so it is not learned again |
//! | `{"cmd":"memory.forget_all","confirm":true}` | `{"ok":true}` (without `confirm`: an error) |
//! | `{"cmd":"jobs.list"}` | `{"ok":true,"jobs":[{id,due_at,repeat,text,how,status,source,late}]}` |
//! | `{"cmd":"jobs.cancel","id":N}` / `{"cmd":"job.ack","id":N}` | `{"ok":true,"changed":0\|1}` |
//! | `{"cmd":"job.here","id":N}` | `{"ok":true,"changed":0\|1}`: the reminder was for another room and nobody there took it: it is this device's from now on, and comes again as a `notify` event without `to` |
//! | `{"cmd":"job.snooze","id":N,"minutes":M}` | `{"ok":true,"id":N\|null}`: acknowledged, the same words again in M minutes (default 10) |
//! | `{"cmd":"notes.list"}` | `{"ok":true,"notes":[{id,text,created}]}`: the board (notes.rs), oldest first |
//! | `{"cmd":"notes.add","text":…}` / `{"cmd":"notes.edit","id":N,"text":…}` / `{"cmd":"notes.delete","id":N}` | `{"ok":true,"notes":[…]}`; errors `invalid` (empty, longer than 280), `full` (20 notes), `unknown note`; every change is also a `notes` event |
//! | `{"cmd":"subscribe"}` | `{"ok":true}`, then the reminders delivered and not yet touched, then every new event (events.rs) on this connection, except the ones sent only on request (`radio`, `sounds`, `intercom`, `timer_change`, `alarms`, `briefing`) |
//! | `{"cmd":"subscribe","only":[…]}` | `{"ok":true}`, then only the events named (no replay): the body's radio asks for `["radio"]`, its background sounds for `["sounds"]` |
//! | `{"cmd":"radio.result","id":N,"result":{…}}` | `{"ok":true,"taken":B}`: the body's answer to the `radio` event `id` (radio.rs); `taken` false when nobody waits for it any more |
//! | `{"cmd":"sounds.result","id":N,"result":{…}}` | `{"ok":true,"taken":B}`: the same for the `sounds` event `id` (sounds.rs) |
//! | `{"cmd":"alarms.result","id":N,"result":{…}}` | `{"ok":true,"taken":B}`: the same for the `timer_change` or `alarms` event `id` (alarms.rs) |
//! | `{"cmd":"briefing.now","id":N,"weather":"weather.home"}` | `{"ok":true}`: the day ahead (today's reminders, the weather, the calendars) in a few sentences that neither greet nor say the time; they come later, as the `briefing` event `id`. `weather`: the entity to use when brain.toml has none |
//! | `{"cmd":"briefing.done"}` | `{"ok":true}`: the body gave them: the summary of `[briefing] at` does not come again today |
//! | `{"cmd":"intercom.result","id":N,"result":{…}}` | `{"ok":true,"taken":B}`: the same for the `intercom` event `id` (intercom.rs) |
//! | `{"cmd":"timer.result","id":N,"result":{"set":"there"\|"here"}}` | `{"ok":true,"taken":B}`: the same for the `timer` event `id` of another room: set there, or on this device because nobody there took it |
//! | `{"cmd":"intercom.rooms"}` | `{"ok":true,"rooms":[{"name":"Kitchen","entities":["assist_satellite.…"]}]}`: the other rooms with a voice satellite, for the widget. An error while this device's own satellite is not known (or not in Home Assistant any more); the `intercom` event with `action` `rooms` says when to ask again |
//! | `{"cmd":"intercom.signal","kind":K,"call":C,"to":[…],"why":…}` (a timer's also `seconds` and `text`, its name) | `{"ok":true}`: a signal to the companions of those satellites, an event on Home Assistant's bus (intercom.rs) |
//! | `{"cmd":"intercom.send","kind":K,"call":C,"to":[…],"bytes":N}`, then N bytes (16 kHz mono 16-bit samples) | `{"ok":true}` once those satellites have played them: the user's recorded voice (at most 65 s), after the signal `kind` (`message`, `talk`) |
//! | `{"cmd":"ha.token","token":…,"expires_at":…,"url":…,"satellite_entity":…,"allow":[…],"language":…,"lists":[…],"calendars":[…],"name":…,"memory":B,"own_agent":B}` | `{"ok":true}`: the body's Home Assistant link; `name` = the device's name, which Home Assistant calls the tools' entry by (absent = the character's); `lists`/`calendars` are the `todo.*`/`calendar.*` entities chosen on the screen (absent = unchanged, empty = all); `memory` = the memory's switch on the screen (absent = unchanged): false, nothing is kept or recalled, the facts stay, `memory.context` says only that it is off. Kept in the database: a brain that starts has it off at once; `own_agent` = false while an assistant of the user's answers on the device: no command is done without it (true until said, absent = unchanged) |
//! | `{"cmd":"listening"}` | `{"ok":true}`: a conversation began on the body: the brain reads the house from Home Assistant, after the answer, to have it ready for the command |
//! | `{"cmd":"turn","id":N,"text":…,"answers":Q\|null,"follows":true}` | `{"ok":true}`: Home Assistant's transcript of the body's conversation `id` (the body's counter, used only to pair `turn.end`); it becomes the open turn, which the model's tool calls belong to. With `answers` = the id of a question still waiting, a whole-sentence yes or no answers it (via `voice_ha`). `follows` (absent = false; `answers` implies it): the microphone opened by itself after the last answer, so the sentence goes on from the turn before. A sentence that is only "turn on" or "turn off" and one sure target is carried out at once (agent/direct.rs): a `changed` event, as for the model's own commands |
//! | `{"cmd":"turn.end","id":N,"said":…}` | `{"ok":true}`: Home Assistant's answer to the open turn `id`: the exchange is kept for the memory and the turn closes (another id: nothing) |
//! | `{"cmd":"heard","text":…}` / `{"cmd":"said","text":…}` | `{"ok":true}`: **deprecated**: `heard` = a `turn` with an id of the brain's own that answers nothing, `said` = the `turn.end` of the open turn |
//! | `{"cmd":"confirm.answer","id":N,"yes":B,"via":V}` | `{"ok":true,"state":"open\|confirming\|executing\|yes\|no\|expired"}`: the answer to the `confirm` event `id`; `via` = `screen` (default), `pin` (the right PIN was typed, checked by the body), `voice_reflex`, `stop`. Open + yes on the screen: carried out at once; a spoken yes: `confirm_pending`, carried out a second later unless a no comes first; a no (any via): closed. A question with `needs` = `pin` takes only `pin` for a yes, carried out at once: any other yes changes nothing. A late or repeated answer changes nothing and says the state; an unknown id is an error. Never waits for Home Assistant |
//! | `{"cmd":"control.undo","id":N}` | `{"ok":true}`: the screen's "Undo" on the `changed` event `id`; an error when it is too late, and with the room lock on for a device that is not in the room any more |
//! | `{"cmd":"room_lock.set","area_id":"kids_room"}` | `{"ok":true}`: the room lock on: a command on anything not wholly in that area (its own or its device's; a group with all its members) and on every scene, script and button is a question with `needs` = `pin`. `area_id` null = off; without the key: an error. Kept in the database: a brain that starts is limited at once. The same again changes nothing; a change closes the question still open (`confirm_done`, `replaced`) and forgets the undos |
//! | `{"cmd":"room_lock.here"}` | `{"ok":true,"area_id":"kids_room","room":"Kids room"}`: the area this device's satellite is in now; an error when it has none (then with `"code":"no_area"`), when the satellite is not known yet, or Home Assistant does not answer |
//! | `{"cmd":"later.list"}` | `{"ok":true,"items":[{"id":"home_companion_later_…","name":"Living room blind to 20%","when":1794211200,"last":null,"repeat":"once","status":"waiting","edited":false,"pin":false,"room":"Kitchen","missing":[]}]}`: the house commands for later, of the whole house and from any device (agent/planned.rs), the next one first. `when`: when it runs next, `last`: when it was last due (unix s, or null); `repeat`: `once`, `daily`, `weekly`, `weekdays`, `weekend`; `status`: `waiting`, `running`, `done` (rare: a single one that ran is deleted at this very request), `missed` (it did not run at `last`: Home Assistant was off), `failed` (Home Assistant refused it), `switched_off` (by hand, there), `unknown`; `edited`: changed by hand in Home Assistant into something else: only its name is known (`repeat`, `room`, `when`, `last` null) and it cannot be cancelled from here; `pin`: cancelling it takes the PIN; `room`: where it was asked, null = unknown; `missing`: the entity ids that Home Assistant does not have any more. Errors have a `code`: see `later.cancel` |
//! | `{"cmd":"later.cancel","id":"home_companion_later_…","via":V}` | `{"ok":true}`: deleted in Home Assistant (also a `later` event, `cancelled`). `via` = `screen` (default), or `pin` (the right PIN was typed, checked by the body). Errors, with `"code"`: `pin` (with the room lock on, it is not wholly about this room: again with `via` = `pin`), `gone` (it ran, or somebody cancelled it: read the list again), `edited`, `not_admin` (the Home Assistant user of this device is not an administrator), `refused`, `unreachable` (Home Assistant does not answer). Both requests wait for Home Assistant: a second as a rule, up to 30 when it does not answer |
//!
//! The examples both sides test against: `contract/requests.jsonl` and `contract/events.jsonl`.
//!
//! Errors: `{"ok":false,"error":"…"}`. Nothing else is exposed (no TCP, no other commands).

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use crate::agent::Brain;
use crate::question::Via;

/// Events a subscription gets only when it names them in `only`.
pub const ON_REQUEST: &[&str] = &[
    "radio",
    "sounds",
    "intercom",
    "timer_change",
    "alarms",
    "briefing",
];

/// One subscription: everything but [`ON_REQUEST`] (None), or only the events named.
struct Subscriber {
    stream: UnixStream,
    only: Option<Vec<String>>,
}

impl Subscriber {
    fn wants(&self, event: &str) -> bool {
        match &self.only {
            None => !ON_REQUEST.contains(&event),
            Some(names) => names.iter().any(|n| n == event),
        }
    }
}

/// The connections that asked for events.
#[derive(Default)]
pub struct Hub {
    subscribers: Mutex<Vec<Subscriber>>,
}

impl Hub {
    /// Sends each event to every subscriber that wants it; a subscriber that cannot take one
    /// is dropped.
    pub fn broadcast(&self, events: &[Value]) {
        if events.is_empty() {
            return;
        }
        // One write for a line: in pieces, a few events fill the socket of a body busy elsewhere.
        let lines: Vec<(&str, String)> = events
            .iter()
            .map(|e| {
                let name = e.get("event").and_then(Value::as_str).unwrap_or("");
                (name, format!("{e}\n"))
            })
            .collect();
        let mut subs = self.subscribers.lock().unwrap_or_else(|e| e.into_inner());
        subs.retain_mut(|s| {
            lines
                .iter()
                .all(|(name, line)| !s.wants(name) || s.stream.write_all(line.as_bytes()).is_ok())
        });
    }

    /// A subscriber added by hand (tests: one end of a `UnixStream::pair`).
    #[doc(hidden)]
    pub fn add_subscriber(&self, s: UnixStream) {
        self.add(s, None);
    }

    /// The same for a subscription to the events named only.
    #[doc(hidden)]
    pub fn add_subscriber_only(&self, s: UnixStream, only: &[&str]) {
        self.add(s, Some(only.iter().map(|n| n.to_string()).collect()));
    }

    fn add(&self, stream: UnixStream, only: Option<Vec<String>>) {
        self.subscribers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Subscriber { stream, only });
    }

    /// The body's full subscriptions (its screen).
    pub fn subscribers(&self) -> usize {
        self.subscribers
            .lock()
            .map_or(0, |s| s.iter().filter(|s| s.only.is_none()).count())
    }

    /// The subscriptions that asked for `event` by name (the body's radio for `radio`).
    pub fn subscribers_of(&self, event: &str) -> usize {
        self.subscribers.lock().map_or(0, |s| {
            s.iter()
                .filter(|s| {
                    s.only
                        .as_ref()
                        .is_some_and(|o| o.iter().any(|n| n == event))
                })
                .count()
        })
    }
}

/// One request → its answer (and whether the connection now subscribes).
pub fn answer(brain: &Brain, req: &Value) -> (Value, bool) {
    let id = req.get("id").and_then(Value::as_i64).unwrap_or(0);
    let ok = |mut v: Value| {
        v["ok"] = json!(true);
        v
    };
    let err = |e: String| json!({"ok": false, "error": e});
    let r = match req.get("cmd").and_then(Value::as_str).unwrap_or("") {
        "status" => ok(brain.status()),
        "memory.list" => ok(brain.memory_list()),
        "memory.context" => ok(brain.memory_context()),
        "memory.confirm" => brain
            .memory_confirm(id)
            .map_or_else(err, |n| json!({"ok": true, "confirmed": n})),
        "memory.delete" => brain
            .delete_fact(id)
            .map_or_else(err, |n| json!({"ok": true, "deleted": n})),
        "memory.forget_all" => {
            if req.get("confirm").and_then(Value::as_bool) == Some(true) {
                brain
                    .forget_everything()
                    .map_or_else(err, |_| json!({"ok": true}))
            } else {
                err("confirm: true is required".into())
            }
        }
        "jobs.list" => json!({"ok": true, "jobs": brain.jobs_list()}),
        "jobs.cancel" => brain
            .cancel_job(id)
            .map_or_else(err, |n| json!({"ok": true, "changed": n})),
        "job.ack" => brain
            .ack_job(id)
            .map_or_else(err, |n| json!({"ok": true, "changed": n})),
        "job.here" => brain
            .job_here(id)
            .map_or_else(err, |n| json!({"ok": true, "changed": n})),
        "job.snooze" => brain
            .snooze_job(id, req.get("minutes").and_then(Value::as_i64).unwrap_or(10))
            .map_or_else(err, |n| json!({"ok": true, "id": n})),
        "ha.token" => match (
            req.get("token").and_then(Value::as_str),
            req.get("expires_at").and_then(Value::as_u64),
        ) {
            (Some(t), Some(exp)) if !t.is_empty() => {
                if let Some(a) = req.get("allow").and_then(Value::as_array) {
                    let a: Vec<String> = a
                        .iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect();
                    brain.set_learned_allow(&a);
                }
                if let Some(l) = req.get("language").and_then(Value::as_str) {
                    brain.set_language(l);
                }
                if let Some(n) = req.get("name").and_then(Value::as_str) {
                    brain.set_device_name(n);
                }
                let entities = |k: &str| {
                    req.get(k).and_then(Value::as_array).map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect::<Vec<_>>()
                    })
                };
                brain.set_chosen(entities("lists"), entities("calendars"));
                if let Some(on) = req.get("memory").and_then(Value::as_bool) {
                    brain.set_memory(on);
                }
                if let Some(own) = req.get("own_agent").and_then(Value::as_bool) {
                    brain.set_own_agent(own);
                }
                brain
                    .set_ha_token(
                        t.to_string(),
                        exp,
                        req.get("url").and_then(Value::as_str),
                        req.get("satellite_entity").and_then(Value::as_str),
                    )
                    .map_or_else(err, |_| json!({"ok": true}))
            }
            _ => err("token and expires_at are required".into()),
        },
        // What it does comes after the answer ([`serve`]).
        "listening" | "briefing.now" => json!({"ok": true}),
        "briefing.done" => {
            brain.briefing_done();
            json!({"ok": true})
        }
        "turn" => match req.get("id").and_then(Value::as_u64) {
            Some(turn) => {
                let answers = req.get("answers").and_then(Value::as_i64);
                brain.turn_on(
                    turn,
                    req.get("text").and_then(Value::as_str).unwrap_or(""),
                    answers,
                    answers.is_some() || req.get("follows").and_then(Value::as_bool) == Some(true),
                );
                json!({"ok": true})
            }
            None => err("id: the conversation's number is required".into()),
        },
        "turn.end" => match req.get("id").and_then(Value::as_u64) {
            Some(turn) => {
                brain.turn_end(turn, req.get("said").and_then(Value::as_str).unwrap_or(""));
                json!({"ok": true})
            }
            None => err("id: the conversation's number is required".into()),
        },
        // Deprecated: `turn` and `turn.end`.
        "heard" => {
            brain.heard(req.get("text").and_then(Value::as_str).unwrap_or(""));
            json!({"ok": true})
        }
        "said" => {
            brain.said(req.get("text").and_then(Value::as_str).unwrap_or(""));
            json!({"ok": true})
        }
        "confirm.answer" => {
            let via = match req.get("via").and_then(Value::as_str) {
                None => Some(Via::Screen),
                Some(v) => Via::parse(v),
            };
            match (req.get("yes").and_then(Value::as_bool), via) {
                (Some(yes), Some(via)) => brain
                    .answer(id, yes, via)
                    .map_or_else(err, |state| json!({"ok": true, "state": state})),
                (None, _) => err("yes: true or false is required".into()),
                (_, None) => err("via: screen, pin, voice_reflex or stop".into()),
            }
        }
        "control.undo" => brain
            .undo_control(id)
            .map_or_else(err, |_| json!({"ok": true})),
        // Off only when it says so: a request without `area_id` (or with something else in it)
        // must not turn the lock off.
        "room_lock.set" => match req.get("area_id") {
            Some(Value::Null) => brain.set_room_lock(None),
            Some(Value::String(area)) => brain.set_room_lock(Some(area)),
            _ => Err("area_id: an area's id, or null to turn the room lock off".into()),
        }
        .map_or_else(err, |_| json!({"ok": true})),
        "room_lock.here" => match brain.room_lock_here() {
            Ok(Some((area, room))) => json!({"ok": true, "area_id": area, "room": room}),
            // The one the user can do something about: told apart by its code, not its words.
            Ok(None) => json!({"ok": false, "code": "no_area",
                "error": "this device has no area in Home Assistant"}),
            Err(e) => err(e),
        },
        "later.list" => match brain.later_list() {
            Ok(items) => {
                let items: Vec<Value> = items.iter().map(|p| p.to_json()).collect();
                json!({"ok": true, "items": items})
            }
            Err(e) => json!({"ok": false, "code": e.why.code(), "error": e.text}),
        },
        "later.cancel" => {
            let id = req.get("id").and_then(Value::as_str).unwrap_or("");
            match req.get("via").and_then(Value::as_str) {
                None | Some("screen") => Some(false),
                Some("pin") => Some(true),
                Some(_) => None,
            }
            .map_or_else(
                || err("via: screen or pin".into()),
                |pin| match brain.later_cancel(id, pin) {
                    Ok(()) => json!({"ok": true}),
                    Err(e) => json!({"ok": false, "code": e.why.code(), "error": e.text}),
                },
            )
        }
        "notes.list" => json!({"ok": true, "notes": brain.notes_list()}),
        "notes.add" | "notes.edit" | "notes.delete" => {
            let text = req.get("text").and_then(Value::as_str).unwrap_or("");
            let r = match req.get("cmd").and_then(Value::as_str).unwrap_or("") {
                "notes.add" => brain.note_add(text).map(|_| ()),
                "notes.edit" => brain.note_edit(id, text),
                _ => brain.note_delete(id),
            };
            match r {
                Ok(()) => json!({"ok": true, "notes": brain.notes_list()}),
                Err(e) => err(e.key()),
            }
        }
        "radio.result" => {
            let taken = brain.radio_result(id, req.get("result").cloned().unwrap_or(Value::Null));
            json!({"ok": true, "taken": taken})
        }
        "sounds.result" => {
            let taken = brain.sounds_result(id, req.get("result").cloned().unwrap_or(Value::Null));
            json!({"ok": true, "taken": taken})
        }
        "alarms.result" => {
            let taken = brain.alarms_result(id, req.get("result").cloned().unwrap_or(Value::Null));
            json!({"ok": true, "taken": taken})
        }
        "intercom.result" => {
            let r = req.get("result").cloned().unwrap_or(Value::Null);
            json!({"ok": true, "taken": brain.intercom_result(id, r)})
        }
        "timer.result" => {
            let r = req.get("result").cloned().unwrap_or(Value::Null);
            json!({"ok": true, "taken": brain.timer_result(id, r)})
        }
        "intercom.rooms" => brain
            .intercom_rooms()
            .map_or_else(err, |r| json!({"ok": true, "rooms": r})),
        "intercom.signal" => brain
            .intercom_signal(req)
            .map_or_else(err, |_| json!({"ok": true})),
        "subscribe" => return (json!({"ok": true}), true),
        other => err(format!("unknown command {other:?}")),
    };
    (r, false)
}

/// The samples after an `intercom.send` line, played on the satellites it names.
fn take_voice(
    brain: &Brain,
    req: &Value,
    r: &mut BufReader<std::io::Take<UnixStream>>,
) -> std::io::Result<Value> {
    let err = |e: String| Ok(json!({"ok": false, "error": e}));
    let n = req.get("bytes").and_then(Value::as_u64).unwrap_or(0) as usize;
    if n == 0 || n % 2 != 0 || n > crate::intercom::MAX_CLIP {
        return err(format!(
            "bytes: 16-bit samples, at most {}",
            crate::intercom::MAX_CLIP
        ));
    }
    r.get_mut().set_limit(n as u64);
    let mut pcm = vec![0u8; n];
    r.read_exact(&mut pcm)?;
    match brain.intercom_send(req, &pcm) {
        Ok(()) => Ok(json!({"ok": true})),
        Err(e) => {
            log::warn!(event = "brain_intercom"; "voice not sent: {e}");
            err(e)
        }
    }
}

fn serve(brain: &Brain, hub: &Hub, stream: UnixStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut w = stream.try_clone()?;
    let mut r = BufReader::new(stream.try_clone()?.take(64 * 1024));
    let mut line = String::new();
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let req: Value = match serde_json::from_str(line.trim()) {
            Ok(v) => v,
            Err(e) => {
                writeln!(
                    w,
                    "{}",
                    json!({"ok": false, "error": format!("bad JSON: {e}")})
                )?;
                continue;
            }
        };
        if req.get("cmd").and_then(Value::as_str) == Some("intercom.send") {
            let a = take_voice(brain, &req, &mut r)?;
            writeln!(w, "{a}")?;
            // One voice a connection: its reading limit was made for it.
            return Ok(());
        }
        let (a, subscribe) = answer(brain, &req);
        writeln!(w, "{a}")?;
        // After the answer: the body's next request does not wait for Home Assistant.
        match req.get("cmd").and_then(Value::as_str) {
            Some("listening") => brain.listening(),
            Some("briefing.now") => {
                let id = req.get("id").and_then(Value::as_i64).unwrap_or(0);
                let weather = req.get("weather").and_then(Value::as_str).unwrap_or("");
                hub.broadcast(&[brain.briefing_now(id, weather)]);
            }
            Some("turn") => {
                if let Some(turn) = req.get("id").and_then(Value::as_u64) {
                    brain.do_directly(turn);
                }
            }
            _ => {}
        }
        if subscribe {
            let only: Option<Vec<String>> = req.get("only").and_then(Value::as_array).map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(String::from)
                    .take(8)
                    .collect()
            });
            // The reminders and the board are for the full subscription (the screen).
            if only.is_none() {
                for e in brain.replay() {
                    writeln!(w, "{e}")?;
                }
            }
            // From now on the connection only receives; the body keeps it open.
            stream.set_read_timeout(None)?;
            hub.add(w, only);
            return Ok(());
        }
    }
}

/// Binds the socket (replacing a stale one) and serves it on its own threads.
pub fn start(brain: Arc<Brain>, hub: Arc<Hub>, path: &str) -> std::io::Result<()> {
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660))?;
    log::info!("control socket {path}");
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(stream) = conn else { continue };
            let (b, h) = (brain.clone(), hub.clone());
            std::thread::spawn(move || {
                if let Err(e) = serve(&b, &h, stream) {
                    log::debug!("control connection: {e}");
                }
            });
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every request of the contract is known (an unfinished one may still answer an error,
    /// never "unknown command"), and `ha.token` with lists and calendars is accepted.
    #[test]
    fn contract_requests_are_known() {
        let dir = std::env::temp_dir().join(format!(
            "home-companion-brain-control-{}",
            std::process::id()
        ));
        let mut cfg = crate::config::Config::default();
        cfg.memory.dir = dir.display().to_string();
        let brain = Brain::new(cfg).unwrap();
        for line in include_str!("../contract/requests.jsonl").lines() {
            if line.trim().is_empty() {
                continue;
            }
            let req: Value = serde_json::from_str(line).unwrap();
            let (a, subscribe) = answer(&brain, &req);
            assert!(!subscribe);
            let error = a["error"].as_str().unwrap_or("");
            assert!(!error.starts_with("unknown command"), "{line}: {a}");
            if matches!(
                req["cmd"].as_str(),
                Some(
                    "ha.token"
                        | "radio.result"
                        | "sounds.result"
                        | "alarms.result"
                        | "intercom.result"
                        | "timer.result"
                        | "room_lock.set"
                )
            ) {
                assert_eq!(a["ok"], true, "{a}");
            }
        }
        let (a, _) = answer(&brain, &json!({"cmd": "confirm.answer", "id": 1}));
        assert_eq!(a["ok"], false);
        // A radio result nobody waits for: taken by no one.
        let (a, _) = answer(
            &brain,
            &json!({"cmd": "radio.result", "id": 99, "result": {}}),
        );
        assert_eq!(
            (a["ok"].clone(), a["taken"].clone()),
            (json!(true), json!(false))
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The radio's events go only to the subscription that asked for them; the screen's gets
    /// everything else.
    #[test]
    fn subscriptions_by_event() {
        use std::io::Read;
        let hub = Hub::default();
        let (mut screen, theirs) = UnixStream::pair().unwrap();
        hub.add_subscriber(theirs);
        let (mut radio, theirs) = UnixStream::pair().unwrap();
        hub.add_subscriber_only(theirs, &["radio"]);
        assert_eq!((hub.subscribers(), hub.subscribers_of("radio")), (1, 1));
        hub.broadcast(&[
            crate::events::timer(60, None),
            crate::radio::Action::Stop.event(3),
        ]);
        drop(hub);
        let mut got = String::new();
        screen.read_to_string(&mut got).unwrap();
        assert!(got.contains("\"timer\"") && !got.contains("radio"), "{got}");
        got.clear();
        radio.read_to_string(&mut got).unwrap();
        assert!(got.contains("\"radio\"") && !got.contains("timer"), "{got}");
    }
}
