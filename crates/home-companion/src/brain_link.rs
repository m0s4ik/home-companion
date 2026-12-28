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
    },
    /// What happened to a house command for later (`later`).
    Later(Later),
    /// The answer to a request about them ([`BrainLink::send_later`]), with the request itself;
    /// `None` = the brain did not answer.
    LaterReply { req: Value, answer: Option<Value> },
    /// Open Home Assistant's view there (`show_view`).
    ShowView(View),
    /// The camera page with its countdown (`take_photo`).
    TakePhoto,
    /// The calendar events for the "next" card, soonest first (`upcoming`).
    Upcoming(Vec<Upcoming>),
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
        "timer" => match v.get("seconds").and_then(Value::as_u64) {
            Some(s) if s > 0 => {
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
        "confirm" => BrainMsg::Confirm {
            id: int_of(&v, "id")?,
            text: str_of(&v, "text")?,
            names: strs_of(&v, "names"),
            expires_at: int_of(&v, "expires_at").unwrap_or(0),
            // Anything it needs that is not known here (a newer brain) is more than a tap.
            needs_pin: v.get("needs").is_some_and(|n| !n.is_null()),
            later: v.get("later").and_then(Value::as_bool).unwrap_or(false),
            cancels: v.get("cancels").and_then(Value::as_bool).unwrap_or(false),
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
        "take_photo" => BrainMsg::TakePhoto,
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
}

/// Requests that must reach the brain in the order they were made (a turn before its end, a
/// question's answers): one thread ("brain-ordered") sends them one at a time, each on a fresh
/// connection, and waits for its answer (2 s at most) before the next. With no socket (the
/// brain is not installed or not running) a request is dropped at once.
pub struct Ordered {
    tx: Mutex<Sender<Value>>,
}

impl Ordered {
    pub fn start(path: PathBuf) -> Ordered {
        let (tx, rx) = channel::<Value>();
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
        Ordered { tx: Mutex::new(tx) }
    }
}

impl BrainPort for Ordered {
    fn send(&self, req: Value) {
        let _ = self.tx.lock().unwrap_or_else(|e| e.into_inner()).send(req);
    }
}

/// How often the body hands its Home Assistant token to the brain (access tokens last 30 min;
/// the body refreshes them a minute before they expire): every minute, so a restarted brain
/// has it again soon (a local message; the refresh itself only when due).
const TOKEN_EVERY: Duration = Duration::from_secs(60);

/// The body's Home Assistant token for the brain (`ha.token`), now and every few minutes, on
/// its own thread: the brain uses the QR link's tokens and needs none of its own. A long-lived
/// token (`token_file`) is passed on as valid for 15 min, so it is handed over again in time.
/// With the token go Home Assistant's address and the satellite the setup found
/// (`<state_dir>/ha-setup.json`), so brain.toml needs neither, and the language in use (the
/// one chosen on the screen, read again each time from `settings`; else `language`).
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
                std::thread::sleep(if sent {
                    TOKEN_EVERY
                } else {
                    Duration::from_secs(10)
                });
            }
        });
}

/// The `ha.token` request: the token with Home Assistant's address, the satellite, the allowed
/// addresses, the language, the lists and calendars the user chose on the screen (empty =
/// all of them) and the device's name (Home Assistant calls its tools so).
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
) -> Value {
    json!({"cmd": "ha.token", "token": token, "expires_at": expires_at, "url": url,
           "satellite_entity": satellite, "allow": allow, "language": language,
           "lists": lists, "calendars": calendars, "name": name})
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
mod tests {
    #[test]
    fn a_timer_from_the_brain_keeps_its_name() {
        use super::{BrainMsg, parse_event};
        use serde_json::json;
        let t = |v| match parse_event(v) {
            Some(BrainMsg::Timer(s, n)) => (s, n),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            t(json!({"event": "timer", "seconds": 60, "name": "pasta"})),
            (60, Some("Pasta".into()))
        );
        assert_eq!(
            t(json!({"event": "timer", "seconds": 60, "name": " tè "})),
            (60, Some("Tè".into()))
        );
        assert_eq!(t(json!({"event": "timer", "seconds": 30})), (30, None));
        assert_eq!(
            t(json!({"event": "timer", "seconds": 30, "name": ""})),
            (30, None)
        );
    }

    #[test]
    fn ha_token_request_carries_the_choices() {
        let r = super::ha_token_request(
            "t",
            1794150000,
            "http://ha.example:8123",
            "assist_satellite.x",
            &["192.0.2.10".to_string()],
            "it",
            &["todo.shopping".to_string(), "todo.bring_home".to_string()],
            &[],
            "Alfred Kitchen",
        );
        // The same shape as the brain's contract (crates/brain/contract).
        let line = include_str!("../../brain/contract/requests.jsonl")
            .lines()
            .find(|l| l.contains("ha.token"))
            .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap());
        if let Some(c) = line {
            assert_eq!(r, c);
        }
        assert_eq!(r["calendars"], serde_json::json!([]));
        assert_eq!(r["lists"][1], "todo.bring_home");
    }
    use super::*;
    use std::os::unix::net::UnixListener;

    fn contract(file: &str) -> Vec<Value> {
        file.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    const OWN: [&str; 3] = ["radio", "sounds", "intercom"];

    const LATER: &str = "home_companion_later_1794150000000_0a1b2c3d";

    /// The brain's examples (crates/brain/contract) parse into what the screen expects.
    #[test]
    fn contract_events_parse() {
        // The radio's, the sounds' and the intercom's events go to their own subscriptions
        // (radio/asks.rs, sounds/asks.rs and intercom.rs test them).
        let got: Vec<BrainMsg> = contract(include_str!("../../brain/contract/events.jsonl"))
            .into_iter()
            .filter(|v| !OWN.iter().any(|e| v["event"] == *e))
            .map(|v| parse_event(v.clone()).unwrap_or_else(|| panic!("{v}")))
            .collect();
        assert_eq!(
            got,
            vec![
                BrainMsg::Changed(Changed {
                    id: 41,
                    entity_id: "light.kitchen".into(),
                    name: "Kitchen light".into(),
                    service: "turn_off".into(),
                    state: Some("off".into()),
                    undo: true,
                }),
                BrainMsg::Confirm {
                    id: 42,
                    text: "Close Living room blind?".into(),
                    names: vec!["Living room blind".into()],
                    expires_at: 1_794_150_000,
                    needs_pin: false,
                    later: false,
                    cancels: false,
                },
                BrainMsg::ConfirmPending {
                    id: 42,
                    until_ms: 1_794_150_001_000,
                },
                BrainMsg::ConfirmDone {
                    id: 42,
                    yes: Some(true),
                    via: "voice_reflex".into(),
                    failed: vec![],
                },
                BrainMsg::ConfirmDone {
                    id: 42,
                    yes: Some(true),
                    via: "screen".into(),
                    failed: vec!["Living room blind".into()],
                },
                BrainMsg::ConfirmDone {
                    id: 43,
                    yes: Some(false),
                    via: "stop".into(),
                    failed: vec![],
                },
                BrainMsg::ConfirmDone {
                    id: 44,
                    yes: None,
                    via: "timeout".into(),
                    failed: vec![],
                },
                BrainMsg::ShowView(View::Path("/lovelace/energy".into())),
                BrainMsg::ShowView(View::Camera("camera.front_door".into())),
                BrainMsg::TakePhoto,
                BrainMsg::Upcoming(vec![Upcoming {
                    start: 1_794_150_000,
                    end: 1_794_153_600,
                    all_day: false,
                    title: "Dentist".into(),
                    calendar: "calendar.family".into(),
                }]),
                BrainMsg::Dnd(Some(Some(60))),
                BrainMsg::Dnd(Some(None)),
                BrainMsg::Dnd(None),
                BrainMsg::Notes(vec![
                    Note {
                        id: 1,
                        text: "The plumber comes on Tuesday".into(),
                        created: 1_794_150_000,
                    },
                    Note {
                        id: 2,
                        text: "Water the plants".into(),
                        created: 1_794_153_600,
                    },
                ]),
                BrainMsg::Confirm {
                    id: 45,
                    text: "To turn off Living room light, the PIN is needed.".into(),
                    names: vec!["Living room light".into()],
                    expires_at: 1_794_150_060,
                    needs_pin: true,
                    later: false,
                    cancels: false,
                },
                BrainMsg::Confirm {
                    id: 46,
                    text: "Tomorrow at 8:00, open Living room blind?".into(),
                    names: vec!["Living room blind".into()],
                    expires_at: 1_794_150_030,
                    needs_pin: false,
                    later: true,
                    cancels: false,
                },
                BrainMsg::Later(Later::Set {
                    id: LATER.into(),
                    name: "Living room blind to 20%".into(),
                    when: 1_794_211_200,
                    repeat: "once".into(),
                    pin: false,
                }),
                BrainMsg::Later(Later::Cancelled { id: LATER.into() }),
                BrainMsg::Later(Later::DidNotRun {
                    id: LATER.into(),
                    name: "Living room blind to 20%".into(),
                    when: 1_794_211_200,
                    failed: false,
                }),
                BrainMsg::Later(Later::DidNotRun {
                    id: LATER.into(),
                    name: "Living room blind to 20%".into(),
                    when: 1_794_211_200,
                    failed: true,
                }),
                BrainMsg::Later(Later::NotSet {
                    name: "Living room blind to 20%".into(),
                    why: "not_loaded".into(),
                }),
                BrainMsg::Confirm {
                    id: 47,
                    text: "Remove Living room blind to 20%, tomorrow at 8:00?".into(),
                    names: vec!["Living room blind to 20% (tomorrow at 8:00)".into()],
                    expires_at: 1_794_150_030,
                    needs_pin: false,
                    later: true,
                    cancels: true,
                },
                BrainMsg::Later(Later::NotCancelled {
                    name: "Living room blind to 20%".into(),
                    why: "gone".into(),
                }),
                BrainMsg::Later(Later::NotAsked {
                    question: "Remove Living room blind to 20%, tomorrow at 8:00".into(),
                }),
            ]
        );
        for unknown in [
            json!({"event": "later", "change": "new_in_v9", "id": LATER}),
            json!({"event": "later", "change": "set", "name": "no id", "when": 1}),
        ] {
            assert_eq!(parse_event(unknown), None);
        }
        assert_eq!(
            parse_event(json!({"event": "show_view", "path": "lovelace"})),
            None
        );
        assert_eq!(
            parse_event(json!({"event": "show_view", "camera": "light.x"})),
            None
        );
        assert_eq!(parse_event(json!({"event": "new_in_v9"})), None);
    }

    #[test]
    fn the_room_of_the_device() {
        assert_eq!(
            room_of(&json!({"ok": true, "area_id": "kids_room", "room": "Kids room"})),
            Some(("kids_room".into(), "Kids room".into()))
        );
        assert_eq!(
            room_of(&json!({"ok": true, "area_id": "kids_room"})),
            Some(("kids_room".into(), "kids_room".into()))
        );
        for none in [
            json!({"ok": false, "code": "no_area", "error": "no area"}),
            json!({"ok": true, "area_id": null}),
            json!({"ok": true, "area_id": ""}),
            json!(null),
        ] {
            assert_eq!(room_of(&none), None, "{none}");
        }
        assert!(no_area(
            &json!({"ok": false, "code": "no_area", "error": "none"})
        ));
        for unknown in [
            json!({"ok": false, "error": "Home Assistant is not configured"}),
            json!({"ok": false}),
            json!(null),
        ] {
            assert!(!no_area(&unknown), "{unknown}");
        }
    }

    #[test]
    fn contract_requests_match() {
        let req = contract(include_str!("../../brain/contract/requests.jsonl"));
        assert_eq!(confirm_answer(42, true, Via::Screen), req[0]);
        assert_eq!(undo(41), req[1]);
        assert_eq!(turn(7, "Close the living room blind.", None, false), req[3]);
        assert_eq!(turn(8, "sì", Some(42), true), req[4]);
        assert_eq!(turn_end(7, "Done."), req[5]);
        assert_eq!(confirm_answer(42, false, Via::Stop), req[6]);
        assert_eq!(confirm_answer(42, true, Via::VoiceReflex), req[7]);
        assert_eq!(json!({"cmd": "notes.list"}), req[8]);
        assert_eq!(note_add("The plumber comes on Tuesday"), req[9]);
        assert_eq!(note_edit(1, "The plumber comes on Wednesday"), req[10]);
        assert_eq!(note_delete(1), req[11]);
        // Then the radio's, the sounds' and the intercom's (tested where they are made).
        assert!(req[12..14].iter().all(|r| r["cmd"] == "radio.result"));
        assert!(req[14..16].iter().all(|r| r["cmd"] == "sounds.result"));
        assert_eq!(req[16]["cmd"], "intercom.result");
        assert_eq!(req[17]["cmd"], "intercom.signal");
        assert_eq!(turn(9, "Tomorrow at nine", None, true), req[18]);
        assert_eq!(room_lock_set(Some("kids_room")), req[19]);
        assert_eq!(room_lock_set(None), req[20]);
        assert_eq!(room_lock_here(), req[21]);
        assert_eq!(confirm_answer(45, true, Via::Pin), req[22]);
        assert_eq!(later_list(), req[23]);
        assert_eq!(later_cancel(LATER, Via::Screen), req[24]);
        assert_eq!(later_cancel(LATER, Via::Pin), req[25]);
        assert_eq!(req.len(), 26);
    }

    /// Home Assistant slow to answer about the commands for later holds up nothing else.
    #[test]
    fn a_slow_list_does_not_hold_up_the_rest() {
        let dir =
            std::env::temp_dir().join(format!("home-companion-brain-later-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("brain.sock");
        let _ = std::fs::remove_file(&path);
        let l = UnixListener::bind(&path).unwrap();
        let (go_tx, go) = channel::<()>();
        std::thread::spawn(move || {
            let mut go = Some(go);
            for c in l.incoming() {
                let mut c = c.unwrap();
                let mut line = String::new();
                BufReader::new(c.try_clone().unwrap())
                    .read_line(&mut line)
                    .unwrap();
                let v: Value = serde_json::from_str(&line).unwrap();
                match v["cmd"].as_str().unwrap() {
                    "subscribe" => {}
                    "later.list" => {
                        let go = go.take().unwrap();
                        std::thread::spawn(move || {
                            let _ = go.recv();
                            let _ = writeln!(c, "{}", json!({"ok": true, "items": []}));
                        });
                    }
                    _ => writeln!(c, "{}", json!({"ok": true})).unwrap(),
                }
            }
        });
        let link = BrainLink::start_at(path);
        link.send_later(later_list());
        link.send(undo(41));
        let next = || {
            for _ in 0..500 {
                match link.try_recv() {
                    Some(BrainMsg::Present(_)) | None => {
                        std::thread::sleep(Duration::from_millis(10))
                    }
                    Some(m) => return m,
                }
            }
            panic!("no answer")
        };
        assert!(matches!(next(), BrainMsg::Reply { cmd, .. } if cmd == "control.undo"));
        go_tx.send(()).unwrap();
        assert_eq!(
            next(),
            BrainMsg::LaterReply {
                req: later_list(),
                answer: Some(json!({"ok": true, "items": []})),
            }
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Requests reach the brain in the order they were made, even when it answers slowly.
    #[test]
    fn ordered_requests_arrive_in_order() {
        let dir = std::env::temp_dir().join(format!(
            "home-companion-brain-ordered-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("brain.sock");
        let _ = std::fs::remove_file(&path);
        let l = UnixListener::bind(&path).unwrap();
        let (got_tx, got_rx) = channel::<i64>();
        std::thread::spawn(move || {
            let mut seed: u64 = 7;
            for c in l.incoming() {
                let mut c = c.unwrap();
                // Every connection answered on its own thread, after a short "random" delay.
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let delay = Duration::from_millis((seed >> 33) % 15);
                let got_tx = got_tx.clone();
                std::thread::spawn(move || {
                    let mut line = String::new();
                    BufReader::new(c.try_clone().unwrap())
                        .read_line(&mut line)
                        .unwrap();
                    let v: Value = serde_json::from_str(&line).unwrap();
                    std::thread::sleep(delay);
                    let _ = got_tx.send(v["n"].as_i64().unwrap());
                    let _ = writeln!(c, "{}", json!({"ok": true}));
                });
            }
        });
        let o = Ordered::start(path);
        for n in 0..20 {
            o.send(json!({"cmd": "turn", "n": n}));
        }
        let got: Vec<i64> = (0..20)
            .map(|_| got_rx.recv_timeout(Duration::from_secs(5)).unwrap())
            .collect();
        assert_eq!(got, (0..20).collect::<Vec<_>>());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_missing_socket_drops_the_request() {
        let o = Ordered::start(PathBuf::from("/nonexistent/brain.sock"));
        o.send(json!({"cmd": "turn"}));
    }

    #[test]
    fn requests_and_events() {
        let dir =
            std::env::temp_dir().join(format!("home-companion-brain-link-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("brain.sock");
        let _ = std::fs::remove_file(&path);
        let l = UnixListener::bind(&path).unwrap();
        std::thread::spawn(move || {
            for c in l.incoming() {
                let mut c = c.unwrap();
                std::thread::spawn(move || {
                    let mut r = BufReader::new(c.try_clone().unwrap());
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    let v: Value = serde_json::from_str(&line).unwrap();
                    match v["cmd"].as_str().unwrap() {
                        "subscribe" => {
                            writeln!(c, "{}", json!({"ok": true})).unwrap();
                            writeln!(c, "{}", json!({"event": "notify", "id": 7, "text": "pane"}))
                                .unwrap();
                            std::thread::sleep(Duration::from_secs(2));
                        }
                        _ => writeln!(c, "{}", json!({"ok": true, "facts": 3})).unwrap(),
                    }
                });
            }
        });
        let link = BrainLink::start_at(path);
        link.ask("status");
        let mut got = Vec::new();
        let until = std::time::Instant::now() + Duration::from_secs(5);
        let done = |got: &[BrainMsg]| {
            got.contains(&BrainMsg::Present(true))
                && got.iter().any(|m| matches!(m, BrainMsg::Notify(_)))
                && got.iter().any(|m| matches!(m, BrainMsg::Reply { .. }))
        };
        while !done(&got) && std::time::Instant::now() < until {
            match link.try_recv() {
                Some(m) => got.push(m),
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        assert!(got.contains(&BrainMsg::Present(true)), "{got:?}");
        assert!(
            got.iter()
                .any(|m| matches!(m, BrainMsg::Notify(v) if v["id"] == 7))
        );
        assert!(got.iter().any(|m| matches!(m, BrainMsg::Reply { cmd, answer: Some(a) } if cmd == "status" && a["facts"] == 3)));
        let _ = std::fs::remove_dir_all(dir);
    }
}
