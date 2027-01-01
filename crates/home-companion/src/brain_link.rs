// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The body's side of home-companion-brain's control socket (crates/brain/src/control.rs): one JSON line
//! per request and answer. Threads of its own, never the UI thread: one sends the requests the UI
//! queues (a fresh connection each, 5 s at most), one those about the commands for later, that
//! wait for Home Assistant ([`LATER_WAIT`]), one keeps a `subscribe` connection open for
//! the reminder cards (`notify` events), reconnecting every 10 s while the brain is away. The UI
//! reads what came back with [`BrainLink::try_recv`] from its own loop. What must reach the brain
//! in order (the turns of a conversation, the answers to a question) goes through [`Ordered`].

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use serde_json::{Value, json};

pub const SOCKET: &str = "/run/home-companion-brain/brain.sock";

/// What the brain said.
#[derive(Debug, Clone, PartialEq)]
pub enum BrainMsg {
    /// The answer to a request (`cmd` as sent); `None` = the brain did not answer.
    Reply { cmd: String, answer: Option<Value> },
    /// A `notify` event (a reminder, the morning summary, missed reminders).
    Notify(Value),
    /// A `timer` event: start a local timer of this many seconds (asked by voice through the brain).
    /// Seconds and what it is for ("Pasta"), when said.
    Timer(u64, Option<String>),
    /// A `timer_cancel` event: stop the timer set last (false) or every timer (true).
    TimerCancel(bool),
    /// A `dnd` event: do not disturb on for so many minutes (`Some(None)`: the default
    /// length), or off (`None`).
    Dnd(Option<Option<u64>>),
    /// An `alarm` event: a local alarm (hour, minute, days as in alarms.rs; 0 = once).
    Alarm(u8, u8, u8),
    /// A house command went through (`changed`): a "done" card, with "Undo" when `undo`.
    Changed(Changed),
    /// A `sentence_done` event: all that the sentence of this conversation asked for is done, and
    /// Home Assistant's answer has nothing to add.
    SentenceDone(u64),
    /// House commands wait for a yes (`confirm`): a Yes/No card until `expires_at` (unix s);
    /// `names` = the full name of each device. `needs_pin`: outside the room the device is held
    /// to ([`crate::room_lock`]): only the PIN typed on the screen is a yes. `later`: about a
    /// command for later, whose yes takes many seconds.
    Confirm {
        id: i64,
        text: String,
        names: Vec<String>,
        expires_at: i64,
        needs_pin: bool,
        later: bool,
        /// Whether to cancel commands for later: "cancel" said to it is a yes.
        cancels: bool,
        /// What its yes does can be put back: false, no Cancel once it is being carried out.
        undo: bool,
    },
    /// A spoken yes to question `id` (`confirm_pending`): the commands run at `until_ms` (unix
    /// ms) unless a no comes first.
    ConfirmPending { id: i64, until_ms: i64 },
    /// The question `id` is over (`confirm_done`): answered (`Some`) or not (`None`: timeout,
    /// replaced); `via` as the brain names it ("screen", "voice_reflex", "voice_ha", "stop",
    /// "timeout", "replaced"); `failed` = the devices that did not do it after a yes.
    ConfirmDone {
        id: i64,
        yes: Option<bool>,
        via: String,
        failed: Vec<String>,
        /// Home Assistant did not answer: what failed may have been done all the same.
        unsure: bool,
    },
    /// What happened to a house command for later (`later`).
    Later(Later),
    /// The answer to a request about them ([`BrainLink::send_later`]), with the request itself;
    /// `None` = the brain did not answer.
    LaterReply { req: Value, answer: Option<Value> },
    /// Open Home Assistant's view there (`show_view`).
    ShowView(View),
    /// Open the agenda's page (`calendar_read`).
    ShowAgenda,
    /// The camera page with its countdown (`take_photo`).
    TakePhoto,
    /// A recipe to read one step at a time, or something of the one open (`recipe`).
    Recipe(crate::ui::recipe::Asked),
    /// The calendar events for the "next" card, soonest first (`upcoming`).
    Upcoming(Vec<Upcoming>),
    /// The same events of the next seven days, for the agenda's page (`agenda`).
    /// `more`: there are others, left out.
    Agenda { items: Vec<AgendaItem>, more: bool },
    /// The board's notes, all of them, oldest first (`notes`).
    Notes(Vec<Note>),
    /// The subscription is up (true) or lost (false).
    Present(bool),
}

/// A house command the brain carried out (BrainMsg::Changed).
#[derive(Debug, Clone, PartialEq)]
pub struct Changed {
    pub id: i64,
    pub entity_id: String,
    pub name: String,
    pub service: String,
    /// The entity's state afterwards, when Home Assistant had it already.
    pub state: Option<String>,
    pub undo: bool,
}

/// A house command for later was made, cancelled, not carried out or not made (BrainMsg::Later).
#[derive(Debug, Clone, PartialEq)]
pub enum Later {
    /// Made: it runs at `when` (unix s); cancelling it takes the PIN when `pin`.
    Set {
        id: String,
        name: String,
        when: i64,
        repeat: String,
        pin: bool,
    },
    Cancelled {
        id: String,
    },
    /// It did not run at `when`: Home Assistant refused it (`failed`) or was off.
    DidNotRun {
        id: String,
        name: String,
        when: i64,
        failed: bool,
    },
    /// After a yes, it was not made; `why` as the `code`s of `later.cancel`.
    NotSet {
        name: String,
        why: String,
    },
    /// One that was to be cancelled is still there: the same.
    NotCancelled {
        name: String,
        why: String,
    },
    /// This question was not asked: another one waited for its answer.
    NotAsked {
        question: String,
    },
}

/// Where to open Home Assistant's view (BrainMsg::ShowView).
#[derive(Debug, Clone, PartialEq)]
pub enum View {
    /// A dashboard path ("/lovelace/energy").
    Path(String),
    /// A `camera.*` entity.
    Camera(String),
}

/// One calendar event (BrainMsg::Upcoming).
#[derive(Debug, Clone, PartialEq)]
pub struct Upcoming {
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub title: String,
    pub calendar: String,
}

/// One appointment of the agenda (BrainMsg::Agenda). Whoever can write in a calendar wrote the
/// title and the names: words to show, nothing else.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AgendaItem {
    pub start: i64,
    /// 0: Home Assistant did not say.
    pub end: i64,
    pub all_day: bool,
    pub title: String,
    /// The calendar's entity and its name.
    pub calendar: String,
    pub calendar_name: String,
}

/// As many as the brain sends, checked here too.
const MAX_AGENDA: usize = 40;

/// Somebody else's words on one line, at most `max` characters.
fn one_line(s: &str, max: usize) -> String {
    let words: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    words.trim().chars().take(max).collect()
}

/// A note of the board (BrainMsg::Notes).
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub id: i64,
    pub text: String,
    pub created: i64,
}

/// Where an answer to the brain's question comes from (`confirm.answer`'s `via`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    /// Yes or No touched on the screen.
    Screen,
    /// "Sì" / "no" heard by the reflexes.
    VoiceReflex,
    /// "Sì" / "no" in Home Assistant's transcript (the brain names it itself, see `turn`).
    VoiceHa,
    /// The PIN typed on the screen, checked by the body (only ever a yes).
    Pin,
    /// The stop word (always a no).
    Stop,
    /// Nobody answered in time (the brain names it itself).
    Timeout,
}

impl Via {
    pub fn as_str(self) -> &'static str {
        match self {
            Via::Screen => "screen",
            Via::VoiceReflex => "voice_reflex",
            Via::VoiceHa => "voice_ha",
            Via::Pin => "pin",
            Via::Stop => "stop",
            Via::Timeout => "timeout",
        }
    }
}

/// A Yes or No on the brain's question `id` (send it in order, [`Ordered`]).
pub fn confirm_answer(id: i64, yes: bool, via: Via) -> Value {
    json!({"cmd": "confirm.answer", "id": id, "yes": yes, "via": via.as_str()})
}

/// The room the device is held to (None: the mode is off). The brain keeps it across its own
/// restarts; the body says it again at every new connection ([`crate::room_lock`]).
pub fn room_lock_set(area_id: Option<&str>) -> Value {
    json!({"cmd": "room_lock.set", "area_id": area_id})
}

/// Which room is the device in now, for Home Assistant.
pub fn room_lock_here() -> Value {
    json!({"cmd": "room_lock.here"})
}

/// The answer to [`room_lock_here`]: (area_id, its name). None: none ([`no_area`]), or not known.
pub fn room_of(answer: &Value) -> Option<(String, String)> {
    if answer.get("ok") != Some(&Value::Bool(true)) {
        return None;
    }
    let area = answer.get("area_id")?.as_str().filter(|a| !a.is_empty())?;
    let room = answer
        .get("room")
        .and_then(Value::as_str)
        .filter(|r| !r.is_empty())
        .unwrap_or(area);
    Some((area.into(), room.into()))
}

/// An answer to [`room_lock_here`] says that the device has no area in Home Assistant. Any other
/// error: the brain cannot tell now.
pub fn no_area(answer: &Value) -> bool {
    answer["code"] == "no_area"
}

/// The brain's answer to a request it does not know: an older version.
pub fn unknown_command(answer: &Value) -> bool {
    answer["error"]
        .as_str()
        .is_some_and(|e| e.starts_with("unknown command"))
}

/// Home Assistant's transcript of the body's conversation `id`; `answers` = the id of the
/// question open on the screen when the user spoke (None: it answers nothing). `follows`: the
/// microphone opened by itself after an answer (his question, conversation mode), so the user
/// goes on from the turn before; an `answers` says it already.
pub fn turn(id: u64, text: &str, answers: Option<i64>, follows: bool) -> Value {
    let mut v = json!({"cmd": "turn", "id": id, "text": text, "answers": answers});
    if follows && answers.is_none() {
        v["follows"] = true.into();
    }
    v
}

/// A conversation began: the brain gets the house ready for the command.
pub fn listening() -> Value {
    json!({"cmd": "listening"})
}

/// The turn of the conversation `id` in which nobody said a thing, though Home Assistant's agent has
/// words to act on (the transcription's own prompt): it asks for nothing, so that the brain's
/// tools refuse what only the user may ask for, answers no question and goes on from nothing.
/// Its text is not the prompt, whose words may be a request's ("trascrivi" has "scrivi" in it), nor
/// empty, which the brain takes for a call it has nothing to judge by.
pub fn nobodys_turn(id: u64) -> Value {
    turn(id, "…", None, false)
}

/// Home Assistant's answer to the conversation `id`: the turn is over.
pub fn turn_end(id: u64, said: &str) -> Value {
    json!({"cmd": "turn.end", "id": id, "said": said})
}

/// The screen's "Undo" on the house command `id`.
pub fn undo(id: i64) -> Value {
    json!({"cmd": "control.undo", "id": id})
}

/// The day ahead in words: they come as a `briefing` event with this id (crate::alarm_asks).
pub fn briefing_now(id: i64, weather: &str) -> Value {
    json!({"cmd": "briefing.now", "id": id, "weather": weather})
}

/// They were given: the brain's own summary does not come again today.
pub fn briefing_done() -> Value {
    json!({"cmd": "briefing.done"})
}

/// The house commands for later, of the whole house ([`BrainLink::send_later`]).
pub fn later_list() -> Value {
    json!({"cmd": "later.list"})
}

/// "Cancel" on the command for later `id`, `via` the screen or the PIN typed on it
/// ([`BrainLink::send_later`]).
pub fn later_cancel(id: &str, via: Via) -> Value {
    json!({"cmd": "later.cancel", "id": id, "via": via.as_str()})
}

/// The board: write a note, change one, remove one (the answers carry the whole list, and a
/// `notes` event follows).
pub fn note_add(text: &str) -> Value {
    json!({"cmd": "notes.add", "text": text})
}

pub fn note_edit(id: i64, text: &str) -> Value {
    json!({"cmd": "notes.edit", "id": id, "text": text})
}

pub fn note_delete(id: i64) -> Value {
    json!({"cmd": "notes.delete", "id": id})
}

/// One event line of the subscription (crates/brain/src/events.rs is the other side; both
/// test against crates/brain/contract/events.jsonl). None: unknown or malformed, skipped.
pub fn parse_event(v: Value) -> Option<BrainMsg> {
    let str_of = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(String::from);
    let int_of = |v: &Value, k: &str| v.get(k).and_then(Value::as_i64);
    let strs_of = |v: &Value, k: &str| -> Vec<String> {
        v.get(k)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(String::from)
            .collect()
    };
    Some(match v.get("event").and_then(Value::as_str)? {
        "notify" => BrainMsg::Notify(v),
        // One for another room is the core's ([`crate::intercom::parse_far_timer`]).
        "timer" => match v.get("seconds").and_then(Value::as_u64) {
            Some(s) if s > 0 && v.get("to").is_none() => {
                BrainMsg::Timer(s, timer_name(v.get("name").and_then(Value::as_str)))
            }
            _ => return None,
        },
        "timer_cancel" => {
            BrainMsg::TimerCancel(v.get("all").and_then(Value::as_bool).unwrap_or(false))
        }
        "dnd" => match v.get("on").and_then(Value::as_bool)? {
            true => BrainMsg::Dnd(Some(
                v.get("minutes").and_then(Value::as_u64).filter(|m| *m > 0),
            )),
            false => BrainMsg::Dnd(None),
        },
        "alarm" => {
            let n = |k: &str| v.get(k).and_then(Value::as_u64).map(|x| x as u8);
            match (n("hour"), n("minute")) {
                (Some(h), Some(m)) if h < 24 && m < 60 => {
                    BrainMsg::Alarm(h, m, n("days").unwrap_or(0))
                }
                _ => return None,
            }
        }
        "changed" => BrainMsg::Changed(Changed {
            id: int_of(&v, "id")?,
            entity_id: str_of(&v, "entity_id")?,
            name: str_of(&v, "name").unwrap_or_default(),
            service: str_of(&v, "service").unwrap_or_default(),
            state: str_of(&v, "state"),
            undo: v.get("undo").and_then(Value::as_bool).unwrap_or(false),
        }),
        "sentence_done" => BrainMsg::SentenceDone(v.get("id").and_then(Value::as_u64)?),
        "confirm" => BrainMsg::Confirm {
            id: int_of(&v, "id")?,
            text: str_of(&v, "text")?,
            names: strs_of(&v, "names"),
            expires_at: int_of(&v, "expires_at").unwrap_or(0),
            // Anything it needs that is not known here (a newer brain) is more than a tap.
            needs_pin: v.get("needs").is_some_and(|n| !n.is_null()),
            later: v.get("later").and_then(Value::as_bool).unwrap_or(false),
            cancels: v.get("cancels").and_then(Value::as_bool).unwrap_or(false),
            undo: v.get("undo").and_then(Value::as_bool).unwrap_or(true),
        },
        "confirm_pending" => BrainMsg::ConfirmPending {
            id: int_of(&v, "id")?,
            until_ms: int_of(&v, "until_ms")?,
        },
        "confirm_done" => BrainMsg::ConfirmDone {
            id: int_of(&v, "id")?,
            yes: v.get("yes").and_then(Value::as_bool),
            via: str_of(&v, "via").unwrap_or_default(),
            failed: strs_of(&v, "failed"),
            unsure: v.get("unsure").and_then(Value::as_bool).unwrap_or(false),
        },
        "later" => {
            let name = str_of(&v, "name").unwrap_or_default();
            BrainMsg::Later(match v.get("change").and_then(Value::as_str)? {
                "set" => Later::Set {
                    id: str_of(&v, "id")?,
                    name,
                    when: int_of(&v, "when")?,
                    repeat: str_of(&v, "repeat").unwrap_or_default(),
                    // Not said (it always is): asking for a PIN not needed is the lesser harm.
                    pin: v.get("pin").and_then(Value::as_bool).unwrap_or(true),
                },
                "cancelled" => Later::Cancelled {
                    id: str_of(&v, "id")?,
                },
                change @ ("missed" | "failed") => Later::DidNotRun {
                    id: str_of(&v, "id")?,
                    name,
                    when: int_of(&v, "when")?,
                    failed: change == "failed",
                },
                "not_set" => Later::NotSet {
                    name,
                    why: str_of(&v, "why").unwrap_or_default(),
                },
                "not_cancelled" => Later::NotCancelled {
                    name,
                    why: str_of(&v, "why").unwrap_or_default(),
                },
                "not_asked" => Later::NotAsked { question: name },
                _ => return None,
            })
        }
        "show_view" => match (str_of(&v, "path"), str_of(&v, "camera")) {
            (Some(p), _) if p.starts_with('/') => BrainMsg::ShowView(View::Path(p)),
            (_, Some(c)) if c.starts_with("camera.") => BrainMsg::ShowView(View::Camera(c)),
            _ => return None,
        },
        "show_agenda" => BrainMsg::ShowAgenda,
        "take_photo" => BrainMsg::TakePhoto,
        "recipe" => match str_of(&v, "action")?.as_str() {
            "show" => match crate::ui::recipe::Recipe::from_event(&v) {
                Some(r) => BrainMsg::Recipe(crate::ui::recipe::Asked::Show(r)),
                None => {
                    log::warn!(event = "recipe"; "a recipe that is not as it must be: not shown");
                    return None;
                }
            },
            "next" => BrainMsg::Recipe(crate::ui::recipe::Asked::Next),
            "back" => BrainMsg::Recipe(crate::ui::recipe::Asked::Back),
            "close" => BrainMsg::Recipe(crate::ui::recipe::Asked::Close),
            _ => return None,
        },
        "upcoming" => BrainMsg::Upcoming(
            v.get("items")?
                .as_array()?
                .iter()
                .filter_map(|i| {
                    Some(Upcoming {
                        start: int_of(i, "start")?,
                        end: int_of(i, "end").unwrap_or(0),
                        all_day: i.get("all_day").and_then(Value::as_bool).unwrap_or(false),
                        title: str_of(i, "title")?,
                        calendar: str_of(i, "calendar").unwrap_or_default(),
                    })
                })
                .collect(),
        ),
        "agenda" => BrainMsg::Agenda {
            more: v.get("more").and_then(Value::as_bool).unwrap_or(false),
            items: v
                .get("items")?
                .as_array()?
                .iter()
                .filter_map(|i| {
                    let name = |k, max| one_line(&str_of(i, k).unwrap_or_default(), max);
                    Some(AgendaItem {
                        start: int_of(i, "start")?,
                        end: int_of(i, "end").unwrap_or(0),
                        all_day: i.get("all_day").and_then(Value::as_bool).unwrap_or(false),
                        title: name("title", 80),
                        calendar: str_of(i, "calendar").unwrap_or_default(),
                        calendar_name: name("calendar_name", 40),
                    })
                })
                .take(MAX_AGENDA)
                .collect(),
        },
        "notes" => BrainMsg::Notes(
            v.get("items")?
                .as_array()?
                .iter()
                .filter_map(|i| {
                    Some(Note {
                        id: int_of(i, "id")?,
                        text: str_of(i, "text")?,
                        created: int_of(i, "created").unwrap_or(0),
                    })
                })
                .take(20)
                .collect(),
        ),
        _ => return None,
    })
}

pub struct BrainLink {
    requests: Sender<Value>,
    later: Sender<Value>,
    incoming: Receiver<BrainMsg>,
}

/// The requests about the commands for later wait for Home Assistant: a second as a rule, up to
/// 30 when it does not answer (control.rs). They have a thread of their own, so that nothing else
/// (an undo, the room lock) waits behind them.
const LATER_WAIT: Duration = Duration::from_secs(40);

/// The socket: `HOME_COMPANION_BRAIN_SOCKET` (tests, the simulator) or [`SOCKET`].
pub fn socket_path() -> PathBuf {
    std::env::var_os("HOME_COMPANION_BRAIN_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(SOCKET))
}

/// One request on a fresh connection.
pub fn request(path: &std::path::Path, req: &Value) -> Option<Value> {
    request_within(path, req, Duration::from_secs(5))
}

/// One request on a fresh connection, waiting `wait` at most for its answer.
pub fn request_within(path: &std::path::Path, req: &Value, wait: Duration) -> Option<Value> {
    let mut s = UnixStream::connect(path).ok()?;
    s.set_read_timeout(Some(wait)).ok()?;
    s.set_write_timeout(Some(Duration::from_secs(2))).ok()?;
    writeln!(s, "{req}").ok()?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).ok()?;
    serde_json::from_str(line.trim()).ok()
}

impl BrainLink {
    pub fn start_at(path: PathBuf) -> BrainLink {
        let (req_tx, req_rx) = channel::<Value>();
        let (tx, rx) = channel::<BrainMsg>();
        let (p, t) = (path.clone(), tx.clone());
        std::thread::Builder::new()
            .name("brain-req".into())
            .spawn(move || {
                for r in req_rx {
                    let cmd = r
                        .get("cmd")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let answer = request(&p, &r);
                    if t.send(BrainMsg::Reply { cmd, answer }).is_err() {
                        break;
                    }
                }
            })
            .ok();
        let (later_tx, later_rx) = channel::<Value>();
        let (p, t) = (path.clone(), tx.clone());
        std::thread::Builder::new()
            .name("brain-later".into())
            .spawn(move || {
                for req in later_rx {
                    let answer = request_within(&p, &req, LATER_WAIT);
                    if t.send(BrainMsg::LaterReply { req, answer }).is_err() {
                        break;
                    }
                }
            })
            .ok();
        std::thread::Builder::new()
            .name("brain-sub".into())
            .spawn(move || subscribe_loop(&path, &tx))
            .ok();
        BrainLink {
            requests: req_tx,
            later: later_tx,
            incoming: rx,
        }
    }

    pub fn send(&self, req: Value) {
        let _ = self.requests.send(req);
    }

    pub fn ask(&self, cmd: &str) {
        self.send(json!({"cmd": cmd}));
    }

    /// A request about the commands for later ([`later_list`], [`later_cancel`]): its answer is a
    /// [`BrainMsg::LaterReply`].
    pub fn send_later(&self, req: Value) {
        let _ = self.later.send(req);
    }

    pub fn try_recv(&self) -> Option<BrainMsg> {
        self.incoming.try_recv().ok()
    }
}

/// Something that takes requests for the brain (the real socket, or a test's recorder).
pub trait BrainPort: Send + Sync {
    /// Queues one request; never blocks the caller.
    fn send(&self, req: Value);
    /// The brain is on this device.
    fn there(&self) -> bool {
        true
    }
}

/// Requests that must reach the brain in the order they were made (a turn before its end, a
/// question's answers): one thread ("brain-ordered") sends them one at a time, each on a fresh
/// connection, and waits for its answer (2 s at most) before the next. With no socket (the
/// brain is not installed or not running) a request is dropped at once.
pub struct Ordered {
    tx: Mutex<Sender<Value>>,
    path: PathBuf,
}

impl Ordered {
    pub fn start(path: PathBuf) -> Ordered {
        let (tx, rx) = channel::<Value>();
        let there = path.clone();
        let _ = std::thread::Builder::new()
            .name("brain-ordered".into())
            .spawn(move || {
                for req in rx {
                    if !path.exists() {
                        continue;
                    }
                    if request_within(&path, &req, Duration::from_secs(2)).is_none() {
                        log::debug!("brain: no answer to {}", req["cmd"]);
                    }
                }
            });
        Ordered {
            tx: Mutex::new(tx),
            path: there,
        }
    }
}

impl BrainPort for Ordered {
    fn there(&self) -> bool {
        self.path.exists()
    }
    fn send(&self, req: Value) {
        let _ = self.tx.lock().unwrap_or_else(|e| e.into_inner()).send(req);
    }
}

/// How often the body hands its Home Assistant token to the brain (access tokens last 30 min;
/// the body refreshes them two minutes before they expire): every minute, so a restarted brain
/// has it again soon (a local message; the refresh itself only when due).
const TOKEN_EVERY: Duration = Duration::from_secs(60);

/// Wakes a thread of its own before its time.
pub struct Bell {
    rung: Mutex<bool>,
    cv: std::sync::Condvar,
}

impl Bell {
    pub const fn new() -> Bell {
        Bell {
            rung: Mutex::new(false),
            cv: std::sync::Condvar::new(),
        }
    }

    pub fn ring(&self) {
        *self.rung.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.cv.notify_all();
    }

    /// Until it is rung (also before this call), at most `most`. True: it was.
    pub fn wait(&self, most: Duration) -> bool {
        let rung = self.rung.lock().unwrap_or_else(|e| e.into_inner());
        let (mut rung, _) = self
            .cv
            .wait_timeout_while(rung, most, |r| !*r)
            .unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *rung)
    }
}

impl Default for Bell {
    fn default() -> Bell {
        Bell::new()
    }
}

/// The settings have something new for the brain: [`feed_ha_token`] hands it over at once.
pub static TOKEN_NOW: Bell = Bell::new();

/// The body's Home Assistant token for the brain (`ha.token`), now and every few minutes, on
/// its own thread: the brain uses the QR link's tokens and needs none of its own. A long-lived
/// token (`token_file`) is passed on as valid for 15 min, so it is handed over again in time.
/// With the token go Home Assistant's address and the satellite the setup found
/// (`<state_dir>/ha-setup.json`), so brain.toml needs neither, and the language in use (the
/// one chosen on the screen, read again each time from `settings`; else `language`). The memory's
/// switch and who answers go with it, as soon as they change ([`TOKEN_NOW`]).
pub fn feed_ha_token(
    path: PathBuf,
    auth: std::sync::Arc<crate::ha::auth::Auth>,
    url: String,
    setup_state: PathBuf,
    settings: crate::settings::Settings,
    language: String,
    name: String,
) {
    let _ = std::thread::Builder::new()
        .name("brain-token".into())
        .spawn(move || {
            let mut told = None;
            let mut handed = None;
            let mut last_exp = 0u64;
            loop {
                let token = match auth.linked_tokens() {
                    Ok(Some(t)) => {
                        if t.expires_at != last_exp {
                            last_exp = t.expires_at;
                            log::info!(event = "brain_token", expires_in_s = t.expires_at as i64 - now_secs() as i64; "brain: Home Assistant token for the next {} s", t.expires_at as i64 - now_secs() as i64);
                        }
                        Ok((t.access_token, t.expires_at))
                    }
                    Ok(None) => auth.access_token().map(|t| (t, now_secs() + 900)),
                    Err(e) => Err(e),
                };
                let (memory, own_agent) = settings.for_the_brain();
                let sent = match token {
                    Ok((token, expires_at)) => request(&path, &{
                        let st = crate::ha::setup::State::load(&setup_state);
                        let lang = settings.language().unwrap_or_else(|| language.clone());
                        ha_token_request(
                            &token,
                            expires_at,
                            &url,
                            &st.satellite,
                            &st.ha_addresses,
                            &lang,
                            &settings.lists(),
                            &settings.calendars(),
                            &name,
                            memory,
                            own_agent,
                        )
                    })
                    .is_some_and(|a| a.get("ok") == Some(&Value::Bool(true))),
                    Err(e) => {
                        log::warn!(event = "brain_token"; "brain token: {e}");
                        false
                    }
                };
                if told != Some(sent) {
                    if sent {
                        log::info!("brain: Home Assistant token handed over");
                    }
                    told = Some(sent);
                }
                if sent && handed != memory {
                    handed = memory;
                    // What the agent always knows is another thing now.
                    crate::ha::memory::CONTEXT_NOW.ring();
                }
                TOKEN_NOW.wait(if sent {
                    TOKEN_EVERY
                } else {
                    Duration::from_secs(10)
                });
            }
        });
}

/// The `ha.token` request: the token with Home Assistant's address, the satellite, the allowed
/// addresses, the language, the lists and calendars the user chose on the screen (empty =
/// all of them), the device's name (Home Assistant calls its tools so), the memory's switch and
/// whether the device's own agent answers (None = not known: not said, the brain keeps what it has).
#[allow(clippy::too_many_arguments)]
pub fn ha_token_request(
    token: &str,
    expires_at: u64,
    url: &str,
    satellite: &str,
    allow: &[String],
    language: &str,
    lists: &[String],
    calendars: &[String],
    name: &str,
    memory: Option<bool>,
    own_agent: Option<bool>,
) -> Value {
    let mut r = json!({"cmd": "ha.token", "token": token, "expires_at": expires_at, "url": url,
           "satellite_entity": satellite, "allow": allow, "language": language,
           "lists": lists, "calendars": calendars, "name": name});
    for (k, v) in [("memory", memory), ("own_agent", own_agent)] {
        if let Some(v) = v {
            r[k] = json!(v);
        }
    }
    r
}

/// What the brain says about its tools (Settings → Home Assistant): None = it does not answer.
pub fn brain_info() -> Option<crate::ha::setup::BrainInfo> {
    let st = request(&socket_path(), &json!({"cmd": "status"}))?;
    (st.get("ok") == Some(&Value::Bool(true))).then(|| crate::ha::setup::BrainInfo {
        tools_listed_at: st
            .get("tools_listed_at")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        tools_hash: st
            .get("tools_hash")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        name: st
            .get("mcp_name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        // A brain from before the switch: on.
        memory: st.get("memory").and_then(Value::as_bool).unwrap_or(true),
    })
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn subscribe_loop(path: &std::path::Path, tx: &Sender<BrainMsg>) {
    let mut present = None;
    loop {
        let up = (|| -> std::io::Result<()> {
            let mut s = UnixStream::connect(path)?;
            writeln!(s, "{}", json!({"cmd": "subscribe"}))?;
            let mut r = BufReader::new(s);
            let mut line = String::new();
            r.read_line(&mut line)?;
            let ok: Value = serde_json::from_str(line.trim()).unwrap_or(Value::Null);
            if ok.get("ok") != Some(&Value::Bool(true)) {
                return Err(std::io::Error::other("subscribe refused"));
            }
            if present != Some(true) {
                present = Some(true);
                let _ = tx.send(BrainMsg::Present(true));
            }
            loop {
                line.clear();
                if r.read_line(&mut line)? == 0 {
                    return Ok(());
                }
                let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
                    continue;
                };
                let Some(msg) = parse_event(v) else {
                    continue;
                };
                if tx.send(msg).is_err() {
                    return Ok(());
                }
            }
        })();
        if let Err(e) = up {
            log::debug!("brain link: {e}");
        }
        if present != Some(false) {
            present = Some(false);
            if tx.send(BrainMsg::Present(false)).is_err() {
                return;
            }
        }
        std::thread::sleep(Duration::from_secs(10));
    }
}

/// A subscription to the events named only (`{"cmd":"subscribe","only":[…]}`), on a thread of
/// its own, reconnecting every 10 s while the brain is away: each event goes to `on` as it
/// comes (the body's radio answers the brain's `radio` events this way, radio/asks.rs).
pub fn subscribe_only(path: PathBuf, only: &[&str], on: impl Fn(Value) + Send + 'static) {
    let names: Vec<String> = only.iter().map(|n| n.to_string()).collect();
    let _ = std::thread::Builder::new()
        .name("brain-sub-only".into())
        .spawn(move || {
            loop {
                let up = (|| -> std::io::Result<()> {
                    let mut s = UnixStream::connect(&path)?;
                    writeln!(s, "{}", json!({"cmd": "subscribe", "only": names}))?;
                    let mut r = BufReader::new(s);
                    let mut line = String::new();
                    r.read_line(&mut line)?;
                    let ok: Value = serde_json::from_str(line.trim()).unwrap_or(Value::Null);
                    if ok.get("ok") != Some(&Value::Bool(true)) {
                        return Err(std::io::Error::other("subscribe refused"));
                    }
                    loop {
                        line.clear();
                        if r.read_line(&mut line)? == 0 {
                            return Ok(());
                        }
                        // An older brain sends every event: only the ones asked for.
                        if let Ok(v) = serde_json::from_str::<Value>(line.trim())
                            && v.get("event")
                                .and_then(Value::as_str)
                                .is_some_and(|e| names.iter().any(|n| n == e))
                        {
                            on(v);
                        }
                    }
                })();
                if let Err(e) = up {
                    log::debug!("brain link ({names:?}): {e}");
                }
                std::thread::sleep(Duration::from_secs(10));
            }
        });
}

/// A timer's name as the screen shows the reflexes' ones: trimmed, first letter capital
/// ("pasta" → "Pasta"); None when empty.
pub fn timer_name(n: Option<&str>) -> Option<String> {
    let n = n?.trim();
    let mut c = n.chars();
    let first = c.next()?;
    Some(first.to_uppercase().chain(c).collect())
}

#[cfg(test)]
mod tests;
