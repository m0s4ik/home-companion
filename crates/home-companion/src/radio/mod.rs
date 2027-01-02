// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Internet radio: stations from Radio Browser, played through the mixer like AirPlay's music.
//!
//! # The contract (for the screen, the browser panel and the brain)
//!
//! **Types.** [`Station`] (uuid from Radio Browser or "" for an address typed by hand, name,
//! url, codec, bitrate, tags, country code) is what lists hold and what is saved.
//! [`Status`] is what plays: the station, a [`PlayState`] (`Connecting { attempt }`, `Playing`,
//! `Paused`, `Failed(Failure)`) and the StreamTitle split into `artist` / `title` ("" when the
//! station sends none). No status = the radio is off.
//!
//! **Commands in, events out.** Everything goes to the core as
//! `CoreEvent::Ui(UiEvent::Radio(radio::Command))` (the screen, the panel and the brain send
//! the same thing); the core hands it to [`Radio::command`], which never blocks on the network:
//! a station starts on a thread of its own, lists are fetched on the radio's directory thread.
//! What comes back is a [`radio::Event`](Event), delivered to the core as
//! `CoreEvent::Radio(event)` and forwarded to the screen as `UiCommand::Radio(event)`:
//!
//! - `Event::Status(Option<Status>)` at every change (connecting, playing, a new title, paused,
//!   failed, off). The core also turns it into the music road the AirPlay page already uses:
//!   `UiCommand::Music(Some(NowPlaying { kind: MusicSource::Radio, source: <station name>,
//!   title, artist, playing, .. }))`, so the Music page, the More tile and the home card show the
//!   radio with no change of their own.
//! - `Event::List { request, query, result }`: the answer to `Command::Search { request, query,
//!   limit }`; `request` is the asker's own number, to drop stale answers (a page that moved on).
//!   `result` is `Ok(stations)` (at most `limit`, only playable ones) or `Err(DirError)`:
//!   `BadQuery` (an empty text, a country code that is not two letters), `Unreachable(reason)`
//!   (no network: show "offline"), `BadAnswer`, `Busy` (more than four lists waiting: try later).
//! - `Event::Favourites(list)` after every change of the favourites.
//! - `Event::Refused(Refusal)`: a command that could not be done (`FavouritesFull` at
//!   [`MAX_FAVOURITES`], `NoStation` for a toggle with nothing to play, `BadAddress` for an
//!   address that is not http(s), `NotFound` for a uuid Radio Browser does not know,
//!   `NotSaved` when the favourites could not be written); always followed by
//!   `Event::Favourites` with what is really saved.
//!
//! Commands: `Play(uuid)` (a favourite, else looked up in Radio Browser), `PlayStation(station)`
//! (a list's entry as it is), `PlayUrl(url)` (http or https only; the name is the host until the
//! station sends its own), `Toggle` (playing → paused, paused or failed → again, off → the last
//! one played, else the first favourite), `Pause`, `Resume`, `Stop` (off), `Next` / `Previous`
//! (the favourites in their order, around), `Search`, `AddFavourite(station)`,
//! `RemoveFavourite(key)`, `MoveFavourite { key, to }` (a station's key is its uuid, or its url
//! when it has none: [`Station::key`]).
//!
//! **Where things live.** Favourites and the last station played are in `settings.toml` under
//! `[radio]` (`[[radio.stations]]`, `[radio.last]`; read with
//! [`crate::settings::Settings::radio_favourites`], written by the radio itself; at most
//! [`MAX_FAVOURITES`]). After a restart the radio is silent until asked.
//!
//! **One music at a time.** The core stops the radio when an AirPlay session starts and drops
//! the AirPlay session when the radio starts; the radio's stream is ducked exactly where
//! AirPlay's is (listening, thinking, speaking, ringing). The music reflexes (pause, play, next,
//! previous) and the Music page's buttons act on the radio while it is the source. Night and do
//! not disturb leave it playing.
//!
//! **The news** ([`news`]). `Command::News` reads the chosen feed on the directory thread and
//! plays its newest bulletin as a file (`Status::news`); whatever plays goes on until the
//! bulletin is found. At its end the station that was sounding when it began plays again, else
//! the radio is off; stopped, paused or replaced, nothing comes back. No bulletin (the feed or
//! its file does not answer, or nothing sounds within [`NEWS_LIMIT`]): `Refusal::NoNews`; the
//! newest is over a day old: `Refusal::OldNews`; and that station again. Cut halfway, it is over:
//! it never starts again. It is never the last station played. `Command::NewsSource` chooses the feed, answered by `Event::NewsSource`.
//!
//! **By voice.** The reflexes ("radio", "cambia stazione", "spegni la radio": core.rs,
//! `radio_plan`) use [`Radio::resume_target`] / [`Radio::next_target`] to say what will play;
//! the brain's `radio` tool asks the body through [`asks`] (a subscription of its own to the
//! brain, [`Radio::lookup`] for a search by name outside the screen's lists).
//!
//! Formats (measured, see the commit): MP3, AAC-LC, Ogg Vorbis, FLAC; never HLS, never HE-AAC
//! (AAC+: symphonia has no SBR) or Opus. Lists leave those out; a station that turns out to be
//! one of them fails with `Failure::Unsupported`.

pub mod asks;
pub mod directory;
pub mod icy;
pub mod news;
pub mod player;
pub mod playlist;

pub use directory::{DirError, Query};

use crate::feeds::http::{Cancel, Curl};
use directory::Directory;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Mutex, Weak};

/// The most favourites kept.
pub const MAX_FAVOURITES: usize = 24;
/// A station's name is cut at this many characters.
pub const MAX_NAME: usize = 80;
/// Jobs waiting for the directory thread at most (a list per asker, the brain's lookups, the
/// uuids to play, the clicks).
const MAX_JOBS: usize = 4;
/// A station paused or failed this long turns the radio off: it is not "the music" for ever.
pub const IDLE_OFF: std::time::Duration = std::time::Duration::from_secs(5 * 60);
/// The panel numbers its requests from here (crate::panel::radio_ops), the screen from 1.
const PANEL_REQUESTS: u64 = 1 << 48;

/// `[radio]` of home-companion.toml.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RadioCfg {
    /// Off: no radio at all (no directory, no stations).
    pub enabled: bool,
    /// The radio's level while the character listens, thinks, speaks or rings (0..1).
    pub duck: f32,
}

impl Default for RadioCfg {
    fn default() -> Self {
        RadioCfg {
            enabled: true,
            duck: 0.15,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Station {
    /// Radio Browser's station uuid; "" for an address given by hand.
    pub uuid: String,
    pub name: String,
    pub url: String,
    /// As Radio Browser names it ("MP3", "AAC", "OGG", "FLAC"); "" unknown.
    pub codec: String,
    /// kbit/s, 0 unknown.
    pub bitrate: u32,
    pub tags: Vec<String>,
    /// ISO 3166-1 alpha-2, "" unknown.
    pub country: String,
}

impl Station {
    /// An http(s) address, a name, a uuid in Radio Browser's form or none.
    pub fn valid(&self) -> bool {
        playlist::http_url(&self.url)
            && !self.name.is_empty()
            && (self.uuid.is_empty() || directory::valid_uuid(&self.uuid))
    }

    /// What identifies it in the favourites: the uuid, else the address.
    pub fn key(&self) -> &str {
        if self.uuid.is_empty() {
            &self.url
        } else {
            &self.uuid
        }
    }

    /// A station from a bare address (named after its host until it says its name).
    pub fn from_url(url: &str) -> Option<Station> {
        let url = url.trim();
        playlist::http_url(url).then(|| Station {
            name: playlist::host(url),
            url: url.to_string(),
            ..Station::default()
        })
    }

    /// As read back from settings.toml: cleaned, or None when not usable.
    pub fn cleaned(mut self) -> Option<Station> {
        self.name = crate::feeds::clean_text(&self.name, MAX_NAME);
        self.uuid = self.uuid.trim().to_ascii_lowercase();
        self.codec = self.codec.trim().to_ascii_uppercase();
        self.country = self.country.trim().to_ascii_uppercase();
        if self.country.len() != 2 {
            self.country.clear();
        }
        self.tags = directory::tags_of(&self.tags.join(","));
        self.valid().then_some(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The network or the server, after three more attempts (curl's reason, "stalled").
    Network(String),
    /// An HTTP status that will not change by asking again (404, 403...).
    Http(u16),
    /// The answer is not audio (a web page).
    NotAudio,
    /// Audio this body does not decode ("HE-AAC", "HLS", an Opus stream...).
    Unsupported(String),
    /// A playlist without a usable entry.
    Playlist,
    /// Not an http(s) address.
    BadAddress,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayState {
    /// Opening the stream; `attempt` 0 the first time, 1 to 3 when reconnecting.
    Connecting {
        attempt: u8,
    },
    Playing,
    Paused,
    Failed(Failure),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub station: Station,
    pub state: PlayState,
    /// The station's StreamTitle split at " - " ("" when it sends none).
    pub artist: String,
    pub title: String,
    /// The news' bulletin (`title`), not a station; `station` has its source's name.
    pub news: bool,
    /// When that bulletin is from (seconds since 1970), if it is not a fresh one
    /// ([`news::OLD`]): told and shown.
    pub from: Option<i64>,
}

impl Status {
    /// Playing or about to: sound is (or will soon be) coming out.
    pub fn sounding(&self) -> bool {
        matches!(
            self.state,
            PlayState::Playing | PlayState::Connecting { .. }
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    FavouritesFull,
    NoStation,
    BadAddress,
    NotFound,
    /// The favourites (or the news' source) could not be written (settings.toml).
    NotSaved,
    /// The news could not be had: the feed or its bulletin did not come.
    NoNews,
    /// Their source's newest bulletin is over a day old: not played.
    OldNews,
    /// No source of news chosen, and none for the device's language.
    NoNewsSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Play(String),
    PlayStation(Station),
    PlayUrl(String),
    Toggle,
    Pause,
    Resume,
    Stop,
    Next,
    Previous,
    Search {
        request: u64,
        query: Query,
        limit: usize,
    },
    AddFavourite(Station),
    RemoveFavourite(String),
    MoveFavourite {
        key: String,
        to: usize,
    },
    /// The newest bulletin of the news' source.
    News,
    NewsSource(news::Source),
}

impl Command {
    /// Starts sound (the core drops an AirPlay session first).
    pub fn starts_playing(&self) -> bool {
        matches!(
            self,
            Command::Play(_)
                | Command::PlayStation(_)
                | Command::PlayUrl(_)
                | Command::Resume
                | Command::Next
                | Command::Previous
                | Command::News
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Status(Option<Status>),
    List {
        request: u64,
        query: Query,
        result: Result<Vec<Station>, DirError>,
    },
    Favourites(Vec<Station>),
    /// Where the news come from, after every change (None: to choose).
    NewsSource(Option<news::Source>),
    Refused(Refusal),
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

// ---- the favourites, pure -------------------------------------------------------------------

/// Adds at the end (already there: unchanged).
pub fn add_favourite(list: &[Station], st: Station) -> Result<Vec<Station>, Refusal> {
    let Some(st) = st.cleaned() else {
        return Err(Refusal::BadAddress);
    };
    let mut l = list.to_vec();
    if l.iter().any(|s| s.key() == st.key()) {
        return Ok(l);
    }
    if l.len() >= MAX_FAVOURITES {
        return Err(Refusal::FavouritesFull);
    }
    l.push(st);
    Ok(l)
}

pub fn remove_favourite(list: &[Station], key: &str) -> Vec<Station> {
    list.iter().filter(|s| s.key() != key).cloned().collect()
}

/// Moves a station to position `to` (clamped).
pub fn move_favourite(list: &[Station], key: &str, to: usize) -> Vec<Station> {
    let mut l = list.to_vec();
    if let Some(i) = l.iter().position(|s| s.key() == key) {
        let s = l.remove(i);
        l.insert(to.min(l.len()), s);
    }
    l
}

/// The next (`dir` > 0) or previous favourite from `current`, around; the first one when
/// `current` is not a favourite.
pub fn step<'a>(list: &'a [Station], current: Option<&str>, dir: i32) -> Option<&'a Station> {
    let n = list.len();
    if n == 0 {
        return None;
    }
    let Some(i) = current.and_then(|k| list.iter().position(|s| s.key() == k)) else {
        return list.first();
    };
    let j = if dir > 0 {
        (i + 1) % n
    } else {
        (i + n - 1) % n
    };
    list.get(j)
}

// ---- the handle ------------------------------------------------------------------------------

type Job = Box<dyn FnOnce(&mut Directory<Curl>) + Send>;

/// The news sound within this of being asked, or they are not had: their feed answers in 10 s at
/// most, then their bulletin has to start.
pub const NEWS_LIMIT: std::time::Duration = std::time::Duration::from_secs(15);

/// A bulletin to play.
struct OnAir {
    title: String,
    /// [`Status::from`].
    from: Option<i64>,
    /// [`player::Opts::secure`].
    secure: bool,
    /// What plays when it is over.
    after: Option<Station>,
}

struct St {
    status: Option<Status>,
    session: Option<player::Session>,
    /// Every start, pause or stop: reports of an older session are dropped.
    generation: u64,
    ducked: bool,
    /// How loud it is under its own level as its timer runs out (1 = as it is).
    fade: f32,
    /// Since when the status is paused or failed.
    idle_since: Option<std::time::Instant>,
    /// The station that was sounding when the news began: it plays again after them.
    after: Option<Station>,
    /// The news' feed being read, by number; any other command forgets it.
    reading: Option<u64>,
    /// How many times the news were asked, and how many they did not come.
    news_asked: u64,
    news_failed: u64,
    /// Why the last ones did not come.
    news_why: Option<Refusal>,
    /// The news asked sound by then, or are given up.
    news_until: Option<std::time::Instant>,
    /// The device's language, when the settings have none.
    language: String,
}

impl St {
    /// The session's gain, with `duck` the one under the character's voice.
    fn gain(&self, duck: f32) -> f32 {
        self.fade * if self.ducked { duck } else { 1.0 }
    }

    /// Keeps `idle_since` with the state: set when it becomes paused or failed, gone otherwise.
    fn note_idle(&mut self) {
        let idle = self
            .status
            .as_ref()
            .is_some_and(|s| matches!(s.state, PlayState::Paused | PlayState::Failed(_)));
        match (idle, self.idle_since) {
            (true, None) => self.idle_since = Some(std::time::Instant::now()),
            (false, _) => self.idle_since = None,
            _ => {}
        }
    }
}

/// Who asked a list: each one has at most one waiting, the newest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Asker {
    Screen,
    Panel,
}

impl Asker {
    fn of(request: u64) -> Asker {
        if request >= PANEL_REQUESTS {
            Asker::Panel
        } else {
            Asker::Screen
        }
    }
}

struct Inner {
    player: audio::Player,
    opts: player::Opts,
    duck: f32,
    settings: Option<crate::settings::Settings>,
    events: Box<dyn Fn(Event) + Send + Sync>,
    st: Mutex<St>,
    jobs: Mutex<Option<SyncSender<Job>>>,
    /// Jobs queued and not started yet.
    waiting: Arc<AtomicUsize>,
    /// The list each asker waits for (its job takes it when it runs).
    lists: Mutex<HashMap<Asker, (u64, Query, usize)>>,
    /// Shutdown: no job starts, the curl running is killed.
    cancel: Arc<Cancel>,
    directory: Mutex<Option<std::thread::JoinHandle<()>>>,
}

/// The radio: cheap to clone, every method returns at once.
#[derive(Clone)]
pub struct Radio(Arc<Inner>);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Radio {
    /// The radio and its directory thread; `events` gets what to show (from any thread).
    pub fn start(
        cfg: &RadioCfg,
        player: audio::Player,
        settings: Option<crate::settings::Settings>,
        events: impl Fn(Event) + Send + Sync + 'static,
    ) -> Radio {
        Radio::with_parts(
            cfg,
            player,
            settings,
            player::Opts::default(),
            Curl::default(),
            events,
        )
    }

    /// The same with another curl for the streams and the lists (the tests' fake ones).
    pub fn with_parts(
        cfg: &RadioCfg,
        player: audio::Player,
        settings: Option<crate::settings::Settings>,
        opts: player::Opts,
        curl: Curl,
        events: impl Fn(Event) + Send + Sync + 'static,
    ) -> Radio {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Job>(MAX_JOBS);
        let cancel = Arc::new(Cancel::default());
        let waiting = Arc::new(AtomicUsize::new(0));
        let (c, w) = (cancel.clone(), waiting.clone());
        let curl = curl.with_cancel(cancel.clone());
        let dir = std::thread::Builder::new()
            .name("radio-directory".into())
            .spawn(move || {
                let mut d = Directory::new(curl);
                while let Ok(job) = rx.recv() {
                    w.fetch_sub(1, Ordering::Relaxed);
                    // Stopping: what is still queued is dropped (its askers see the channel
                    // close), never fetched.
                    if c.closing() {
                        break;
                    }
                    job(&mut d);
                }
            })
            .map_err(|e| log::warn!(event = "radio_error"; "radio: directory thread: {e}"))
            .ok();
        Radio(Arc::new(Inner {
            player,
            opts,
            duck: cfg.duck.clamp(0.0, 1.0),
            settings,
            events: Box::new(events),
            st: Mutex::new(St {
                status: None,
                session: None,
                generation: 0,
                ducked: false,
                fade: 1.0,
                idle_since: None,
                after: None,
                reading: None,
                news_asked: 0,
                news_failed: 0,
                news_why: None,
                news_until: None,
                language: locale::DEFAULT.to_string(),
            }),
            jobs: Mutex::new(Some(tx)),
            waiting,
            lists: Mutex::new(HashMap::new()),
            cancel,
            directory: Mutex::new(dir),
        }))
    }

    pub fn status(&self) -> Option<Status> {
        lock(&self.0.st).status.clone()
    }

    /// Counts every start, pause and stop: a status seen after it grew is newer than a command
    /// given before.
    pub fn changes(&self) -> u64 {
        lock(&self.0.st).generation
    }

    /// The status and the [`Radio::changes`] it belongs to, of the same moment.
    pub fn status_and_changes(&self) -> (Option<Status>, u64) {
        let st = lock(&self.0.st);
        (st.status.clone(), st.generation)
    }

    /// The language of the configuration: the news' default source, unless the settings have one.
    pub fn set_language(&self, language: &str) {
        lock(&self.0.st).language = language.to_string();
    }

    /// Where the news come from; None: to choose ([`news::source`]).
    pub fn news_source(&self) -> Option<news::Source> {
        let s = self.0.settings.as_ref();
        let language = s
            .and_then(|s| s.language())
            .unwrap_or_else(|| lock(&self.0.st).language.clone());
        news::source(s.and_then(|s| s.news_source()), &language)
    }

    /// The news are what plays (or what is being looked for, with nothing else on).
    pub fn news_on(&self) -> bool {
        lock(&self.0.st).status.as_ref().is_some_and(|s| s.news)
    }

    /// How many times the news could not be had: it grows at each ([`asks`]).
    pub fn news_failures(&self) -> u64 {
        lock(&self.0.st).news_failed
    }

    /// Why the last ones were not had.
    pub fn news_refusal(&self) -> Option<Refusal> {
        lock(&self.0.st).news_why.clone()
    }

    /// A station is current (playing, connecting, paused or failed): the radio is the music.
    pub fn is_on(&self) -> bool {
        lock(&self.0.st).status.is_some()
    }

    /// Sound is coming (or about to).
    pub fn sounding(&self) -> bool {
        lock(&self.0.st)
            .status
            .as_ref()
            .is_some_and(Status::sounding)
    }

    pub fn favourites(&self) -> Vec<Station> {
        self.0
            .settings
            .as_ref()
            .map(|s| s.radio_favourites())
            .unwrap_or_default()
    }

    /// The station `Command::Resume` (and `Toggle` from off) would play: the current one, else
    /// the last one played, else the first favourite; None when there is nothing to play. Under
    /// the news, the station they interrupted stands for the current one.
    pub fn resume_target(&self) -> Option<Station> {
        let current = {
            let st = lock(&self.0.st);
            match &st.status {
                Some(s) if s.news => st.after.clone(),
                s => s.as_ref().map(|s| s.station.clone()),
            }
        };
        current.or_else(|| {
            self.0
                .settings
                .as_ref()
                .and_then(|s| s.radio_last())
                .or_else(|| self.favourites().into_iter().next())
        })
    }

    /// The station `Command::Next` would play (the favourite after the current one, around).
    pub fn next_target(&self) -> Option<Station> {
        let cur = self.status().map(|s| s.station.key().to_string());
        step(&self.favourites(), cur.as_deref(), 1).cloned()
    }

    /// A list from the directory for whoever asked it outside the screen (the brain's radio
    /// tool): the answer comes on the returned channel, not as an [`Event::List`]; `Busy` at
    /// once when the directory thread has too much waiting.
    pub fn lookup(
        &self,
        query: Query,
        limit: usize,
    ) -> std::sync::mpsc::Receiver<Result<Vec<Station>, DirError>> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let t = tx.clone();
        let job: Job = Box::new(move |d| {
            let _ = t.try_send(d.stations(&query, limit));
        });
        if !self.queue(job) {
            let _ = tx.try_send(Err(DirError::Busy));
        }
        rx
    }

    /// Called now and then (the core's clock): a station paused or failed for [`IDLE_OFF`] is
    /// turned off (its card, tile and the music reflexes are released). True if it did.
    pub fn expire(&self, now: std::time::Instant) -> bool {
        let due = lock(&self.0.st)
            .idle_since
            .is_some_and(|t| now.duration_since(t) >= IDLE_OFF);
        if due {
            log::info!(event = "radio_stop", by = "idle"; "radio: off after {} min paused or failed", IDLE_OFF.as_secs() / 60);
            self.stop();
        }
        due
    }

    /// Lower the radio under the character (or bring it back).
    pub fn duck(&self, on: bool) {
        let mut st = lock(&self.0.st);
        if st.ducked != on {
            st.ducked = on;
            if let Some(s) = &st.session {
                s.set_gain(st.gain(self.0.duck));
            }
        }
    }

    /// Softer as its timer runs out (the core's): 1 as it is, 0 silent. The next station too.
    pub fn fade(&self, level: f32) {
        let mut st = lock(&self.0.st);
        if st.fade != level {
            st.fade = level;
            if let Some(s) = &st.session {
                s.set_gain(st.gain(self.0.duck));
            }
        }
    }

    pub fn command(&self, c: Command) {
        match c {
            Command::Play(uuid) => self.play_uuid(&uuid),
            Command::PlayStation(st) => match st.cleaned() {
                Some(st) => self.play(st),
                None => self.refuse(Refusal::BadAddress),
            },
            Command::PlayUrl(url) => match Station::from_url(&url) {
                Some(st) => self.play(st),
                None => self.refuse(Refusal::BadAddress),
            },
            Command::Toggle => self.toggle(),
            Command::Pause => self.pause(),
            Command::Resume => match self.status() {
                Some(s) if s.news => match self.resume_target() {
                    Some(st) => self.play(st),
                    None => self.refuse(Refusal::NoStation),
                },
                Some(s) if !s.sounding() => self.play(s.station),
                Some(_) => {}
                None => self.toggle(),
            },
            Command::Stop => self.stop(),
            Command::Next => self.walk(1),
            Command::Previous => self.walk(-1),
            Command::Search {
                request,
                query,
                limit,
            } => self.search(request, query, limit),
            Command::AddFavourite(st) => match add_favourite(&self.favourites(), st) {
                Ok(l) => self.save_favourites(l),
                Err(r) => self.refuse(r),
            },
            Command::RemoveFavourite(key) => {
                self.save_favourites(remove_favourite(&self.favourites(), &key))
            }
            Command::MoveFavourite { key, to } => {
                self.save_favourites(move_favourite(&self.favourites(), &key, to))
            }
            Command::News => self.news(),
            Command::NewsSource(s) => {
                let saved = (self.0.settings.as_ref()).is_some_and(|f| f.save_news_source(&s));
                if !saved {
                    self.emit(Event::Refused(Refusal::NotSaved));
                }
                self.emit(Event::NewsSource(self.news_source()));
            }
        }
    }

    /// Stops the station and the directory thread: the curl running is killed, what is queued
    /// is dropped (stopping never waits on the network).
    pub fn shutdown(&self) {
        let old = lock(&self.0.st).session.take();
        drop(old);
        self.0.cancel.cancel();
        lock(&self.0.jobs).take();
        if let Some(t) = lock(&self.0.directory).take() {
            let _ = t.join();
        }
    }

    // ---- inside ------------------------------------------------------------------------------

    fn emit(&self, e: Event) {
        (self.0.events)(e);
    }

    /// A list for its asker: one waiting per asker, a newer request replacing the older one
    /// (answered `Busy`: its page has moved on) instead of being refused behind it.
    fn search(&self, request: u64, query: Query, limit: usize) {
        let asker = Asker::of(request);
        let replaced = lock(&self.0.lists).insert(asker, (request, query.clone(), limit));
        if let Some((r, q, _)) = replaced {
            // Its job is still queued: it will fetch this one.
            return self.emit(Event::List {
                request: r,
                query: q,
                result: Err(DirError::Busy),
            });
        }
        let weak = Arc::downgrade(&self.0);
        let job: Job = Box::new(move |d| {
            let Some(i) = weak.upgrade() else { return };
            let Some((request, q, limit)) = lock(&i.lists).remove(&asker) else {
                return;
            };
            drop(i);
            let result = d.stations(&q, limit);
            if let Some(i) = weak.upgrade() {
                (i.events)(Event::List {
                    request,
                    query: q,
                    result,
                });
            }
        });
        if !self.queue(job) {
            lock(&self.0.lists).remove(&asker);
            self.emit(Event::List {
                request,
                query,
                result: Err(DirError::Busy),
            });
        }
    }

    fn queue(&self, job: Job) -> bool {
        let sent = lock(&self.0.jobs).as_ref().map(|tx| {
            // Counted before it is sent: the thread may take it at once.
            self.0.waiting.fetch_add(1, Ordering::Relaxed);
            let r = tx.try_send(job);
            if r.is_err() {
                self.0.waiting.fetch_sub(1, Ordering::Relaxed);
            }
            r
        });
        match sent {
            Some(Ok(())) => true,
            Some(Err(TrySendError::Full(_))) | Some(Err(TrySendError::Disconnected(_))) | None => {
                false
            }
        }
    }

    /// Writes the favourites and tells what is really saved (a failed write: the old list,
    /// so a screen or panel that drew the change ahead goes back to the truth).
    fn save_favourites(&self, l: Vec<Station>) {
        match &self.0.settings {
            Some(s) => {
                if !s.save_radio_favourites(&l) {
                    self.emit(Event::Refused(Refusal::NotSaved));
                }
                self.emit(Event::Favourites(s.radio_favourites()));
            }
            None => self.emit(Event::Favourites(l)),
        }
    }

    /// A refusal, then the favourites as saved (a change drawn ahead of the radio's answer is
    /// put right).
    fn refuse(&self, r: Refusal) {
        self.emit(Event::Refused(r));
        self.emit(Event::Favourites(self.favourites()));
    }

    /// Ends the current session (outside the lock: its thread may be reporting); a new
    /// status, emitted.
    fn replace(&self, status: Option<Status>) -> u64 {
        self.replace_then(status, None)
    }

    /// The same, with what plays after the news.
    fn replace_then(&self, status: Option<Status>, after: Option<Station>) -> u64 {
        let (old, generation) = {
            let mut st = lock(&self.0.st);
            st.generation += 1;
            st.status = status.clone();
            st.after = after;
            st.reading = None;
            st.note_idle();
            (st.session.take(), st.generation)
        };
        drop(old);
        self.emit(Event::Status(status));
        generation
    }

    fn play(&self, station: Station) {
        self.start_playing(station, None);
    }

    /// `news`: `station` is this bulletin.
    fn start_playing(&self, station: Station, news: Option<OnAir>) {
        log::info!(event = "radio_play", station = station.name.as_str(), codec = station.codec.as_str(), url = playlist::for_log(&station.url).as_str(); "radio: {} ({})", station.name, playlist::for_log(&station.url));
        let status = Status {
            station: station.clone(),
            state: PlayState::Connecting { attempt: 0 },
            artist: String::new(),
            title: news.as_ref().map_or(String::new(), |n| n.title.clone()),
            news: news.is_some(),
            from: news.as_ref().and_then(|n| n.from),
        };
        let mut opts = self.0.opts.clone();
        if let Some(n) = &news {
            opts.once = true;
            opts.secure = n.secure;
            // Nobody waits half a minute for the news: a file is there or it is not.
            let soon = std::time::Duration::from_secs(1);
            opts.waits = opts.waits.map(|w| w.min(soon));
            opts.connect_deadline = opts.connect_deadline.min(soon * 10);
        }
        let generation = self.replace_then(Some(status), news.and_then(|n| n.after));
        let weak: Weak<Inner> = Arc::downgrade(&self.0);
        let mut st = lock(&self.0.st);
        if st.generation != generation {
            return;
        }
        let gain = st.gain(self.0.duck);
        st.session = Some(player::Session::start(
            station.url.clone(),
            self.0.player.clone(),
            opts,
            gain,
            move |r| {
                if let Some(i) = weak.upgrade() {
                    Radio(i).on_report(generation, r);
                }
            },
        ));
        drop(st);
        // Radio Browser counts a click per station played (it ranks the lists): best effort,
        // never queued in front of a list someone waits for.
        if directory::valid_uuid(&station.uuid) && self.0.waiting.load(Ordering::Relaxed) == 0 {
            let uuid = station.uuid.clone();
            self.queue(Box::new(move |d| {
                if let Err(e) = d.click(&uuid) {
                    log::info!(event = "radio_click", ok = false; "radio: click not counted: {e}");
                }
            }));
        }
    }

    /// The news: the feed is read on the directory thread. What plays goes on meanwhile; with
    /// nothing on, the source is shown connecting.
    fn news(&self) {
        let Some(source) = self.news_source() else {
            return self.emit(Event::Refused(Refusal::NoNewsSource));
        };
        log::info!(event = "radio_news", source = source.name.as_str(), url = playlist::for_log(&source.url).as_str(); "radio: the news from {}", source.name);
        if !self.sounding() {
            self.replace(Some(Status {
                station: Station {
                    name: source.name.clone(),
                    url: source.url.clone(),
                    ..Station::default()
                },
                state: PlayState::Connecting { attempt: 0 },
                artist: String::new(),
                title: String::new(),
                news: true,
                from: None,
            }));
        }
        let asked = {
            let mut st = lock(&self.0.st);
            st.news_asked += 1;
            st.reading = Some(st.news_asked);
            st.news_until = Some(std::time::Instant::now() + NEWS_LIMIT);
            st.news_asked
        };
        let weak = Arc::downgrade(&self.0);
        let job: Job = Box::new(move |d| {
            // Asked to stop, or for something else, while it waited.
            let wanted = |i: &Arc<Inner>| lock(&i.st).reading == Some(asked);
            if !weak.upgrade().is_some_and(|i| wanted(&i)) {
                return;
            }
            let found = news::fetch(d.fetcher(), &source);
            let Some(i) = weak.upgrade().filter(wanted) else {
                return;
            };
            match found {
                Ok(b) if b.date.is_some_and(|d| unix_now() - d > news::TOO_OLD) => {
                    log::info!(event = "radio_news", ok = false, reason = "old"; "radio: the newest bulletin of {} is over a day old", source.name);
                    Radio(i).no_news(Refusal::OldNews, false);
                }
                Ok(b) => Radio(i).bulletin(source, b),
                Err(e) => {
                    log::info!(event = "radio_news", ok = false, reason = e.as_str(); "radio: no news from {}: {e}", source.name);
                    Radio(i).no_news(Refusal::NoNews, false);
                }
            }
        });
        if !self.queue(job) {
            self.no_news(Refusal::NoNews, false);
        }
    }

    /// The newest bulletin, found: it plays.
    fn bulletin(&self, mut source: news::Source, b: news::Bulletin) {
        // A feed given by its address is called as it calls itself, once that is known.
        if !source.is_built_in()
            && !b.feed.is_empty()
            && source.name == playlist::host(&source.url)
            && let Some(named) = news::Source::by_hand(&source.url, &b.feed)
        {
            source = named;
            let same = |s: &crate::settings::Settings| {
                s.news_source().is_some_and(|now| now.key == source.key)
            };
            if let Some(s) = self.0.settings.as_ref().filter(|s| same(s)) {
                s.save_news_source(&source);
                self.emit(Event::NewsSource(Some(source.clone())));
            }
        }
        let after = {
            let st = lock(&self.0.st);
            match &st.status {
                // Asked again during the news: still the station before them.
                Some(s) if s.news => st.after.clone(),
                s => (s.as_ref().filter(|s| s.sounding())).map(|s| s.station.clone()),
            }
        };
        let on_air = OnAir {
            title: b.title,
            from: b.date.filter(|d| unix_now() - d > news::OLD),
            secure: source.is_built_in(),
            after,
        };
        let station = Station {
            name: source.name,
            url: b.url,
            ..Station::default()
        };
        self.start_playing(station, Some(on_air));
    }

    /// News asked and not sounding by now ([`NEWS_LIMIT`]; the core's clock) are given up: whoever
    /// asked is told. True if they were.
    pub fn news_late(&self, now: std::time::Instant) -> bool {
        let late = lock(&self.0.st).news_until.is_some_and(|t| now >= t);
        late && self.give_up_news()
    }

    /// The news that were asked and do not sound yet are not had.
    pub(crate) fn give_up_news(&self) -> bool {
        let waiting = {
            let mut st = lock(&self.0.st);
            st.news_until = None;
            let silent = |s: &Status| s.news && s.state != PlayState::Playing;
            st.reading.is_some() || st.status.as_ref().is_some_and(silent)
        };
        if waiting {
            log::info!(event = "radio_news", ok = false, reason = "late"; "radio: no news in time");
            self.no_news(Refusal::NoNews, true);
        }
        waiting
    }

    /// The news did not come: what they stopped plays again (a feed that did not answer stopped
    /// nothing). `late`: a bulletin that is there and silent is given up too.
    fn no_news(&self, why: Refusal, late: bool) {
        let (news, goes_on, after) = {
            let mut st = lock(&self.0.st);
            st.news_failed += 1;
            st.news_why = Some(why.clone());
            st.reading = None;
            let on = st.status.as_ref().filter(|s| s.news);
            let sounds = on.is_some_and(|s| s.state == PlayState::Playing);
            // Asked again during the news and not had: these go on.
            let goes_on = st.session.is_some() && (sounds || !late);
            (on.is_some(), goes_on, st.after.clone())
        };
        self.emit(Event::Refused(why));
        if news && !goes_on {
            self.after_news(after);
        }
    }

    /// The news are over: the station before them again, else off.
    fn after_news(&self, after: Option<Station>) {
        match after {
            Some(st) => self.play(st),
            None => {
                self.replace(None);
            }
        }
    }

    fn on_report(&self, generation: u64, r: player::Report) {
        let over = matches!(
            r,
            player::Report::Ended | player::Report::State(PlayState::Failed(_))
        );
        if over {
            let news = {
                let st = lock(&self.0.st);
                let news =
                    st.generation == generation && st.status.as_ref().is_some_and(|s| s.news);
                news.then(|| st.after.clone())
            };
            if let Some(after) = news {
                if r != player::Report::Ended {
                    let mut st = lock(&self.0.st);
                    st.news_failed += 1;
                    st.news_why = Some(Refusal::NoNews);
                    drop(st);
                    self.emit(Event::Refused(Refusal::NoNews));
                }
                return self.after_news(after);
            }
        }
        if r == player::Report::Ended {
            // A file played to its end: off (from the session's own thread: its drop does
            // not join itself).
            let old = {
                let mut st = lock(&self.0.st);
                if st.generation != generation || st.status.is_none() {
                    return;
                }
                st.generation += 1;
                st.status = None;
                st.session.take()
            };
            drop(old);
            self.emit(Event::Status(None));
            return;
        }
        let mut heard = false;
        let status = {
            let mut st = lock(&self.0.st);
            if st.generation != generation {
                return;
            }
            let Some(s) = st.status.as_mut() else { return };
            match r {
                player::Report::State(p) => {
                    if p == s.state {
                        return;
                    }
                    if p == PlayState::Playing && s.state != PlayState::Playing {
                        log::info!(event = "radio_playing", station = s.station.name.as_str(); "radio: playing {}", s.station.name);
                        heard = true;
                    }
                    s.state = p;
                }
                // The news are called as their feed says.
                player::Report::Title(_) | player::Report::Name(_) if s.news => return,
                player::Report::Title(t) => {
                    let (a, t) = icy::artist_title(&t);
                    if (a.as_str(), t.as_str()) == (s.artist.as_str(), s.title.as_str()) {
                        return;
                    }
                    log::info!(event = "radio_title", artist = a.as_str(), title = t.as_str(); "radio: \"{t}\" {a}");
                    s.artist = a;
                    s.title = t;
                }
                player::Report::Name(n) => {
                    // A bare address is named after its host: the station's own name instead.
                    if !s.station.uuid.is_empty()
                        || s.station.name != playlist::host(&s.station.url)
                    {
                        return;
                    }
                    s.station.name = n.chars().take(MAX_NAME).collect();
                }
                player::Report::Ended => return,
            }
            let s = s.clone();
            st.note_idle();
            s
        };
        // The last one heard: one that never played would fail again at every "turn on the radio".
        if heard
            && !status.news
            && let Some(s) = &self.0.settings
        {
            s.save_radio_last(&status.station);
        }
        self.emit(Event::Status(Some(status)));
    }

    fn pause(&self) {
        let Some(mut s) = self.status() else { return };
        if s.news {
            // Not taken up again halfway: over.
            return self.stop();
        }
        if !s.sounding() {
            return;
        }
        s.state = PlayState::Paused;
        log::info!(event = "radio_pause", station = s.station.name.as_str(); "radio: paused");
        self.replace(Some(s));
    }

    fn stop(&self) {
        lock(&self.0.st).reading = None;
        if self.is_on() {
            log::info!(event = "radio_stop"; "radio: off");
            self.replace(None);
        }
    }

    fn toggle(&self) {
        match self.status() {
            Some(s) if s.sounding() => self.pause(),
            Some(s) => self.play(s.station),
            None => {
                let last = self.0.settings.as_ref().and_then(|s| s.radio_last());
                match last.or_else(|| self.favourites().into_iter().next()) {
                    Some(st) => self.play(st),
                    None => self.refuse(Refusal::NoStation),
                }
            }
        }
    }

    fn walk(&self, dir: i32) {
        let favs = self.favourites();
        let cur = self.status().map(|s| s.station.key().to_string());
        match step(&favs, cur.as_deref(), dir) {
            Some(st) => self.play(st.clone()),
            None => self.refuse(Refusal::NoStation),
        }
    }

    fn play_uuid(&self, uuid: &str) {
        let uuid = uuid.trim().to_ascii_lowercase();
        let known = self
            .favourites()
            .into_iter()
            .chain(self.0.settings.as_ref().and_then(|s| s.radio_last()))
            .find(|s| s.uuid == uuid);
        if let Some(st) = known {
            return self.play(st);
        }
        if !directory::valid_uuid(&uuid) {
            return self.refuse(Refusal::NotFound);
        }
        let asked_at = lock(&self.0.st).generation;
        let weak = Arc::downgrade(&self.0);
        let job: Job = Box::new(move |d| {
            let found = d.stations(&Query::Uuid(uuid), 1);
            let Some(i) = weak.upgrade() else { return };
            let r = Radio(i);
            // Something else was asked meanwhile: that wins.
            if lock(&r.0.st).generation != asked_at {
                return;
            }
            match found.ok().and_then(|l| l.into_iter().next()) {
                Some(st) => r.play(st),
                None => r.refuse(Refusal::NotFound),
            }
        });
        if !self.queue(job) {
            self.refuse(Refusal::NotFound);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(n: u32) -> Station {
        Station {
            uuid: format!("0a1b2c3d-0000-4000-8000-{n:012}"),
            name: format!("Example {n}"),
            url: format!("https://radio.example/{n}"),
            codec: "MP3".into(),
            ..Station::default()
        }
    }

    #[test]
    fn favourites() {
        let mut l = Vec::new();
        for n in 0..MAX_FAVOURITES as u32 {
            l = add_favourite(&l, st(n)).unwrap();
        }
        assert_eq!(add_favourite(&l, st(99)), Err(Refusal::FavouritesFull));
        assert_eq!(
            add_favourite(&l, st(3)).unwrap().len(),
            MAX_FAVOURITES,
            "already there"
        );
        let bad = Station {
            url: "file:///x".into(),
            ..st(1)
        };
        assert_eq!(add_favourite(&[], bad), Err(Refusal::BadAddress));
        let l = remove_favourite(&l[..3], st(1).key());
        assert_eq!(l, [st(0), st(2)]);
        let l = move_favourite(&[st(0), st(1), st(2)], st(2).key(), 0);
        assert_eq!(l, [st(2), st(0), st(1)]);
        let l = move_favourite(&l, st(2).key(), 99);
        assert_eq!(l, [st(0), st(1), st(2)]);
        let by_hand = Station::from_url("http://radio.example:8000/live").unwrap();
        assert_eq!(by_hand.name, "radio.example");
        assert_eq!(by_hand.key(), "http://radio.example:8000/live");
        assert!(Station::from_url("ftp://radio.example").is_none());
    }

    #[test]
    fn next_and_previous_go_around() {
        let l = [st(0), st(1), st(2)];
        assert_eq!(step(&l, Some(st(0).key()), 1), Some(&st(1)));
        assert_eq!(step(&l, Some(st(2).key()), 1), Some(&st(0)));
        assert_eq!(step(&l, Some(st(0).key()), -1), Some(&st(2)));
        assert_eq!(step(&l, Some("elsewhere"), 1), Some(&st(0)));
        assert_eq!(step(&l, None, -1), Some(&st(0)));
        assert_eq!(step(&[], None, 1), None);
    }

    /// A radio whose fake curl runs `script`; its events collected.
    fn radio_on(
        tag: &str,
        script: &str,
    ) -> (
        Radio,
        audio::Audio,
        std::path::PathBuf,
        Arc<Mutex<Vec<Event>>>,
    ) {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("hc-radio-mod-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let prog = dir.join("curl");
        std::fs::write(
            &prog,
            format!("#!/bin/sh\necho $$ >> '{}/pids'\n{script}\n", dir.display()),
        )
        .unwrap();
        std::fs::set_permissions(&prog, std::fs::Permissions::from_mode(0o755)).unwrap();
        let prog = prog.to_str().unwrap().to_string();
        let a = audio::Audio::start(
            &audio::AudioConfig {
                backend: audio::Backend::Null,
                realtime: false,
                ..Default::default()
            },
            Box::new(|_| {}),
        )
        .unwrap();
        let got = Arc::new(Mutex::new(Vec::new()));
        let g = got.clone();
        let r = Radio::with_parts(
            &RadioCfg::default(),
            a.player(),
            Some(crate::settings::Settings::in_dir(&dir)),
            player::Opts {
                program: prog.clone(),
                ..Default::default()
            },
            Curl::with_program(&prog),
            move |e| lock(&g).push(e),
        );
        (r, a, dir, got)
    }

    fn search(request: u64, text: &str) -> Command {
        Command::Search {
            request,
            query: Query::Name(text.into()),
            limit: 10,
        }
    }

    /// Wi-Fi up, no internet: every request hangs. Stopping the body does not wait for the
    /// lists queued behind the one in flight (M4 of the review).
    #[test]
    fn shutdown_does_not_wait_on_the_directory() {
        let (r, _audio, dir, _got) = radio_on("shutdown", "exec sleep 30");
        r.command(search(1, "a"));
        r.command(search(PANEL_REQUESTS, "b"));
        for _ in 0..3 {
            let _ = r.lookup(Query::Name("c".into()), 5);
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        let t0 = std::time::Instant::now();
        r.shutdown();
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(2),
            "{:?}",
            t0.elapsed()
        );
        let pids = std::fs::read_to_string(dir.join("pids")).unwrap_or_default();
        assert_eq!(pids.lines().count(), 1, "only the request in flight ran");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// On a slow network the screen taps five genres: the one on screen is fetched, the
    /// stale ones in between answered Busy, never the newest (m4 of the review).
    #[test]
    fn the_newest_list_wins_over_older_waiting_ones() {
        let slow = "sleep 0.3; printf '[]\\n200 '";
        let (r, _audio, dir, got) = radio_on("newest", slow);
        for n in 1..=5 {
            r.command(search(n, &format!("genre {n}")));
        }
        // A panel search meanwhile has its own place.
        r.command(search(PANEL_REQUESTS + 1, "panel"));
        let t0 = std::time::Instant::now();
        let done = |g: &[Event], req: u64| {
            g.iter()
                .any(|e| matches!(e, Event::List { request, .. } if *request == req))
        };
        while t0.elapsed() < std::time::Duration::from_secs(10)
            && !(done(&lock(&got), 5) && done(&lock(&got), PANEL_REQUESTS + 1))
        {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let g = lock(&got).clone();
        let result = |req: u64| {
            g.iter().find_map(|e| match e {
                Event::List {
                    request, result, ..
                } if *request == req => Some(result.clone()),
                _ => None,
            })
        };
        assert_eq!(result(5), Some(Ok(Vec::new())), "{g:?}");
        assert_eq!(result(PANEL_REQUESTS + 1), Some(Ok(Vec::new())), "{g:?}");
        // Every request is answered: the one in flight and the newest fetched, the ones that
        // waited in between replaced (Busy).
        let fetched = (1..=4)
            .filter(|n| result(*n) == Some(Ok(Vec::new())))
            .count();
        assert!((1..=4).all(|n| result(n).is_some()), "{g:?}");
        assert!(fetched <= 1, "{g:?}");
        r.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A change the radio refuses, or a write that fails: the favourites told afterwards are
    /// what the file holds (m12 of the review).
    #[test]
    fn what_is_told_is_what_is_saved() {
        let (r, audio, dir, got) = radio_on("saved", "exit 7");
        for n in 0..MAX_FAVOURITES as u32 {
            r.command(Command::AddFavourite(st(n)));
        }
        lock(&got).clear();
        r.command(Command::AddFavourite(st(99)));
        let g = lock(&got).clone();
        assert_eq!(g[0], Event::Refused(Refusal::FavouritesFull));
        assert!(
            matches!(&g[1], Event::Favourites(l) if l.len() == MAX_FAVOURITES && !l.contains(&st(99))),
            "{g:?}"
        );
        r.shutdown();
        // The same settings where they can be read but not written: the old list is told. The
        // file's name is so long that the temporary file's is over the 255 bytes of a name,
        // which stops root too (a directory without permissions does not).
        let long = dir.join(format!("{}.toml", "s".repeat(245)));
        std::fs::copy(dir.join("settings.toml"), &long).unwrap();
        lock(&got).clear();
        let g = got.clone();
        let r = Radio::with_parts(
            &RadioCfg::default(),
            audio.player(),
            Some(crate::settings::Settings::in_file(long)),
            player::Opts::default(),
            Curl::default(),
            move |e| lock(&g).push(e),
        );
        r.command(Command::RemoveFavourite(st(0).key().to_string()));
        let g = lock(&got).clone();
        assert!(
            matches!(&g[..], [Event::Refused(Refusal::NotSaved), Event::Favourites(l)]
                if l.len() == MAX_FAVOURITES && l[0] == st(0)),
            "the write failed: still all of them, {g:?}"
        );
        r.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The status and its count are of the same moment, whatever another thread starts
    /// meanwhile: an old status with a new count would pass for the new start's.
    #[test]
    fn a_status_comes_with_its_own_count() {
        let (r, _audio, dir, _got) = radio_on("count", "exit 7");
        let numbered = |n: u64| Status {
            station: st(1),
            state: PlayState::Paused,
            artist: String::new(),
            title: n.to_string(),
            news: false,
            from: None,
        };
        const CHANGES: u64 = 20_000;
        let w = r.clone();
        let writer = std::thread::spawn(move || {
            for n in 1..=CHANGES {
                assert_eq!(w.replace(Some(numbered(n))), n);
            }
        });
        loop {
            let (s, n) = r.status_and_changes();
            assert_eq!(s, (n > 0).then(|| numbered(n)));
            if n == CHANGES || writer.is_finished() {
                break;
            }
        }
        writer.join().unwrap();
        r.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Paused (or failed) and left alone: off after five minutes, not before; playing never.
    #[test]
    fn a_paused_radio_turns_itself_off() {
        let (r, _audio, dir, got) = radio_on("idle", "exec sleep 30");
        let t0 = std::time::Instant::now();
        r.command(Command::PlayStation(st(1)));
        assert!(!r.expire(t0 + IDLE_OFF * 2), "connecting is not idle");
        r.command(Command::Pause);
        assert!(!r.expire(std::time::Instant::now() + IDLE_OFF / 2));
        assert!(r.is_on());
        assert!(r.expire(std::time::Instant::now() + IDLE_OFF));
        assert!(!r.is_on());
        assert_eq!(lock(&got).last(), Some(&Event::Status(None)));
        // Back on and playing: no clock runs.
        r.command(Command::Resume);
        assert!(!r.expire(std::time::Instant::now() + IDLE_OFF * 2));
        r.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_saved_station_is_cleaned() {
        let s = Station {
            uuid: " 0A1B2C3D-0000-4000-8000-000000000001 ".into(),
            name: " Example\u{202e}  FM ".into(),
            country: "ita".into(),
            tags: vec!["Jazz".into(), "jazz".into()],
            ..st(1)
        };
        let c = s.cleaned().unwrap();
        assert_eq!(c.uuid, "0a1b2c3d-0000-4000-8000-000000000001");
        assert_eq!(c.name, "Example FM");
        assert_eq!(c.country, "");
        assert_eq!(c.tags, ["jazz"]);
        assert!(
            Station {
                name: "".into(),
                ..st(1)
            }
            .cleaned()
            .is_none()
        );
        assert!(
            Station {
                uuid: "x".into(),
                ..st(1)
            }
            .cleaned()
            .is_none()
        );
    }

    /// A curl that gives a feed (`feed` of its address), a bulletin that ends (`bulletin`), and a
    /// station that goes on. `bulletin`: what the bulletin's request does instead.
    fn news_curl(bulletin: Option<&str>) -> String {
        let tone = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/radio/tone.ogg");
        let (size, t) = (std::fs::metadata(&tone).unwrap().len(), tone.display());
        let head = r"printf 'HTTP/1.1 200 OK\r\nContent-Type: audio/ogg\r\n";
        let file = format!("{head}Content-Length: {size}\\r\\n\\r\\n'; cat '{t}'; exit 0");
        let bulletin = bulletin.unwrap_or(&file);
        format!(
            r#"case "$*" in
*gone.example*) exit 22 ;;
*radio-browser*) exit 7 ;;
*news.example/feed*) echo '<rss><channel><title>Example News</title><item><title>Nine</title>'
  echo '<enclosure url="https://news.example/bulletin.ogg?a=1&amp;b=2" type="audio/ogg"/></item>'
  exec sleep 30 ;;
*"bulletin.ogg?a=1&b=2"*) {bulletin} ;;
*) {head}\r\n'; cat '{t}' '{t}'; exec sleep 30 ;;
esac"#
        )
    }

    fn until(what: &str, mut f: impl FnMut() -> bool) {
        let t0 = std::time::Instant::now();
        while !f() {
            assert!(t0.elapsed().as_secs() < 15, "{what}");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// The station that is heard (not the news).
    fn heard(r: &Radio) -> Option<Station> {
        r.status()
            .filter(|s| s.state == PlayState::Playing && !s.news)
            .map(|s| s.station)
    }

    fn from_feed(r: &Radio, url: &str) {
        let source = news::Source::by_hand(url, "").unwrap();
        r.command(Command::NewsSource(source));
    }

    /// The news play from their feed (read no further than the bulletin: this one never ends),
    /// then the station before them comes back; with none, silence. They are not the last
    /// station, and the feed's own name is kept.
    #[test]
    fn the_news_then_the_station_again() {
        let (r, _audio, dir, got) = radio_on("news", &news_curl(None));
        let settings = crate::settings::Settings::in_dir(&dir);
        from_feed(&r, "https://news.example/feed");
        assert_eq!(r.news_source().unwrap().name, "news.example");
        r.command(Command::News);
        assert!(r.news_on(), "looked for, and Stop has something to stop");
        until("the news end", || !r.is_on());
        assert_eq!(settings.radio_last(), None);
        assert_eq!(r.news_source().unwrap().name, "Example News");
        let statuses = |got: &Arc<Mutex<Vec<Event>>>| -> Vec<(String, String, bool)> {
            let mut v: Vec<_> = (lock(got).iter())
                .filter_map(|e| match e {
                    Event::Status(Some(s)) if s.state == PlayState::Playing => {
                        Some((s.station.name.clone(), s.title.clone(), s.news))
                    }
                    _ => None,
                })
                .collect();
            v.dedup();
            v
        };
        let news = ("Example News".to_string(), "Nine".to_string(), true);
        assert_eq!(statuses(&got), std::slice::from_ref(&news));

        // Over a station: it sounds until the bulletin is there, and again after it.
        lock(&got).clear();
        r.command(Command::PlayStation(st(1)));
        until("a station", || heard(&r).is_some());
        r.command(Command::News);
        assert_eq!(r.status().unwrap().station, st(1), "it goes on meanwhile");
        until("the station again", || statuses(&got).len() == 3);
        let played = statuses(&got);
        assert_eq!((&played[1], played[2].0.as_str()), (&news, "Example 1"));
        assert_eq!(settings.radio_last(), Some(st(1)));
        assert!(
            !lock(&got)
                .iter()
                .any(|e| matches!(e, Event::Status(None) | Event::Refused(_))),
            "no silence between them"
        );
        r.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every way of stopping ends the news for good: the station before them stays off.
    #[test]
    fn the_news_stopped() {
        let tone = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/radio/tone.ogg");
        let long = format!(
            r"printf 'HTTP/1.1 200 OK\r\nContent-Type: audio/ogg\r\n\r\n'; cat '{t}' '{t}'; exec sleep 30",
            t = tone.display()
        );
        let (r, _audio, dir, got) = radio_on("news-stop", &news_curl(Some(&long)));
        from_feed(&r, "https://news.example/feed");
        for stop in [Command::Stop, Command::Pause, Command::Toggle] {
            r.command(Command::PlayStation(st(1)));
            until("a station", || heard(&r).is_some());
            r.command(Command::News);
            until("the news", || {
                r.status()
                    .is_some_and(|s| s.news && s.state == PlayState::Playing)
            });
            // "Radio" and Resume would give the station back.
            assert_eq!(r.resume_target(), Some(st(1)));
            r.command(stop.clone());
            assert_eq!(r.status(), None, "{stop:?}");
            std::thread::sleep(std::time::Duration::from_millis(60));
            assert_eq!(r.status(), None, "{stop:?}");
        }
        // Stopped while their feed is read: nothing plays when it comes.
        r.command(Command::News);
        r.command(Command::Stop);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(r.status(), None);
        // Another station, or the next favourite, during the news: no way back to the first.
        r.command(Command::AddFavourite(st(2)));
        r.command(Command::PlayStation(st(1)));
        until("a station", || heard(&r).is_some());
        r.command(Command::News);
        until("the news", || r.news_on());
        r.command(Command::Next);
        assert_eq!(r.status().unwrap().station, st(2));
        assert_eq!(lock(&r.0.st).after, None);
        // The news asked during the news: still the station before both.
        r.command(Command::News);
        until("the news", || r.news_on());
        let n = lock(&r.0.st).generation;
        r.command(Command::News);
        until("once more", || lock(&r.0.st).generation > n);
        assert_eq!(lock(&r.0.st).after, Some(st(2)));
        // Resume gives it back at once.
        r.command(Command::Resume);
        assert_eq!(r.status().unwrap().station, st(2));
        assert!(!lock(&got).iter().any(|e| matches!(e, Event::Refused(_))));
        r.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// News that do not come: said once, and what was sounding goes on (the feed), or comes back
    /// (the bulletin's file); no source: refused at once.
    #[test]
    fn the_news_that_do_not_come() {
        let (r, _audio, dir, got) = radio_on("news-gone", &news_curl(Some("exit 22")));
        let refused = || {
            let mut l = lock(&got);
            let v: Vec<Refusal> = (l.iter())
                .filter_map(|e| match e {
                    Event::Refused(r) => Some(r.clone()),
                    _ => None,
                })
                .collect();
            l.clear();
            v
        };
        r.set_language("fr");
        assert_eq!(r.news_source(), None);
        r.command(Command::News);
        assert_eq!(refused(), [Refusal::NoNewsSource]);
        assert_eq!(r.status(), None);
        r.set_language("it");
        assert_eq!(r.news_source().unwrap().key, "builtin:sky-tg24");
        // The feed, with nothing on, then over a station.
        from_feed(&r, "https://gone.example/feed");
        r.command(Command::News);
        until("no feed", || r.news_failures() == 1 && !r.is_on());
        assert_eq!(refused(), [Refusal::NoNews]);
        r.command(Command::PlayStation(st(1)));
        until("a station", || heard(&r).is_some());
        let n = lock(&r.0.st).generation;
        r.command(Command::News);
        until("no feed", || r.news_failures() == 2);
        assert_eq!(lock(&r.0.st).generation, n, "the station never stopped");
        // The bulletin's file.
        from_feed(&r, "https://news.example/feed");
        refused();
        r.command(Command::News);
        until("no file", || r.news_failures() == 3);
        until("the station", || heard(&r) == Some(st(1)));
        assert_eq!(refused(), [Refusal::NoNews]);
        r.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A bulletin with no length (`bulletin`) that ends, or is cut, is over: one request for it,
    /// and the station again.
    #[test]
    fn the_news_cut_halfway() {
        let tone = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/radio/tone.ogg");
        let t = tone.display();
        let head = r"printf 'HTTP/1.1 200 OK\r\nContent-Type: audio/ogg\r\n";
        for (tag, end) in [
            ("end", format!(r"{head}\r\n'; cat '{t}'; exit 0")),
            (
                "cut",
                format!(r"{head}Content-Length: 999999\r\n\r\n'; cat '{t}'; exit 18"),
            ),
        ] {
            let count = std::env::temp_dir().join(format!("hc-news-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_file(&count);
            let end = format!("echo >> '{}'; {end}", count.display());
            let (r, _audio, dir, got) = radio_on(&format!("news-{tag}"), &news_curl(Some(&end)));
            from_feed(&r, "https://news.example/feed");
            r.command(Command::PlayStation(st(1)));
            until("a station", || heard(&r).is_some());
            r.command(Command::News);
            // Told, not seen: here they last a few milliseconds.
            until("the news", || {
                (lock(&got).iter()).any(|e| matches!(e, Event::Status(Some(s)) if s.news))
            });
            until("the station again", || heard(&r) == Some(st(1)));
            std::thread::sleep(std::time::Duration::from_millis(200));
            assert_eq!(heard(&r), Some(st(1)), "{tag}");
            assert_eq!(std::fs::read_to_string(&count).unwrap().lines().count(), 1);
            assert!(!lock(&got).iter().any(|e| matches!(e, Event::Refused(_))));
            r.shutdown();
            let _ = std::fs::remove_dir_all(&dir);
            let _ = std::fs::remove_file(&count);
        }
    }

    /// How old the newest bulletin is: told past six hours, not played past a day.
    #[test]
    fn the_age_of_the_news() {
        let months = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        for (hours, plays, told) in [(1, true, false), (7, true, true), (25, false, false)] {
            let at = unix_now() - hours * 3600;
            let (y, m, d) = crate::logger::civil_from_days(at.div_euclid(86400));
            let s = at.rem_euclid(86400);
            let date = format!(
                "{d} {} {y} {:02}:{:02}:{:02} GMT",
                months[m as usize - 1],
                s / 3600,
                s / 60 % 60,
                s % 60
            );
            let script = news_curl(None).replace(
                "<title>Nine</title>",
                &format!("<title>Nine</title><pubDate>{date}</pubDate>"),
            );
            let (r, _audio, dir, got) = radio_on(&format!("news-age-{hours}"), &script);
            from_feed(&r, "https://news.example/feed");
            r.command(Command::News);
            until("the news end", || !r.is_on());
            let l = lock(&got).clone();
            let from = l.iter().find_map(|e| match e {
                Event::Status(Some(s)) if s.state == PlayState::Playing => Some(s.from),
                _ => None,
            });
            assert_eq!(from, plays.then_some(told.then_some(at)), "{hours} h");
            let old = l.contains(&Event::Refused(Refusal::OldNews));
            assert_eq!(old, !plays, "{hours} h");
            r.shutdown();
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// News that do not sound in time are given up: a feed that hangs leaves the station on, a
    /// silent bulletin gives it back; news that sound go on.
    #[test]
    fn the_news_that_are_late() {
        let (r, _audio, dir, got) = radio_on("news-late", &news_curl(Some("exec sleep 30")));
        let late = || r.news_late(std::time::Instant::now() + NEWS_LIMIT);
        let refused = || {
            let n = (lock(&got).iter())
                .filter(|e| **e == Event::Refused(Refusal::NoNews))
                .count();
            lock(&got).clear();
            n
        };
        assert!(!late(), "not asked");
        r.command(Command::PlayStation(st(1)));
        until("a station", || heard(&r).is_some());
        let n = lock(&r.0.st).generation;
        // This feed never says a bulletin.
        from_feed(&r, "https://radio.example/feed");
        r.command(Command::News);
        assert!(!r.news_late(std::time::Instant::now()), "not yet");
        assert!(late() && !late(), "once");
        assert_eq!((refused(), lock(&r.0.st).generation), (1, n));
        r.shutdown();
        let _ = std::fs::remove_dir_all(&dir);

        let (r, _audio, dir, got) = radio_on("news-mute", &news_curl(Some("exec sleep 30")));
        from_feed(&r, "https://news.example/feed");
        r.command(Command::PlayStation(st(1)));
        until("a station", || heard(&r).is_some());
        r.command(Command::News);
        until("the bulletin", || r.news_on());
        assert!(r.news_late(std::time::Instant::now() + NEWS_LIMIT));
        until("the station", || heard(&r) == Some(st(1)));
        assert!(lock(&got).contains(&Event::Refused(Refusal::NoNews)));
        r.shutdown();
        let _ = std::fs::remove_dir_all(&dir);

        // These do not end while they are looked at: the fake speaker takes a whole bulletin in
        // a few milliseconds.
        let tone = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/radio/tone.ogg");
        let going_on = format!(
            r"printf 'HTTP/1.1 200 OK\r\nContent-Type: audio/ogg\r\n\r\n'; cat '{0}' '{0}'; exec sleep 30",
            tone.display()
        );
        let (r, _audio, dir, _got) = radio_on("news-there", &news_curl(Some(&going_on)));
        from_feed(&r, "https://news.example/feed");
        r.command(Command::News);
        until("the news", || {
            r.status().is_some_and(|s| s.state == PlayState::Playing)
        });
        assert!(!r.news_late(std::time::Instant::now() + NEWS_LIMIT));
        assert!(r.news_on());
        r.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
