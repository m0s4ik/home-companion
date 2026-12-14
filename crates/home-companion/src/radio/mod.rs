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
//! - `Event::Tags { request, result }`: the most used genres, for `Command::Tags`.
//! - `Event::Favourites(list)` after every change of the favourites.
//! - `Event::Refused(Refusal)`: a command that could not be done (`FavouritesFull` at
//!   [`MAX_FAVOURITES`], `NoStation` for a toggle with nothing to play, `BadAddress` for an
//!   address that is not http(s), `NotFound` for a uuid Radio Browser does not know).
//!
//! Commands: `Play(uuid)` (a favourite, else looked up in Radio Browser), `PlayStation(station)`
//! (a list's entry as it is), `PlayUrl(url)` (http or https only; the name is the host until the
//! station sends its own), `Toggle` (playing → paused, paused or failed → again, off → the last
//! one played, else the first favourite), `Pause`, `Resume`, `Stop` (off), `Next` / `Previous`
//! (the favourites in their order, around), `Search`, `Tags`, `AddFavourite(station)`,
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
pub mod player;
pub mod playlist;

pub use directory::{DirError, Query};

use crate::feeds::http::Curl;
use directory::Directory;
use serde::{Deserialize, Serialize};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Mutex, Weak};

/// The most favourites kept.
pub const MAX_FAVOURITES: usize = 24;
/// A station's name is cut at this many characters.
pub const MAX_NAME: usize = 80;
/// Lists waiting for the directory thread at most.
const MAX_JOBS: usize = 4;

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
    Tags {
        request: u64,
        limit: usize,
    },
    AddFavourite(Station),
    RemoveFavourite(String),
    MoveFavourite {
        key: String,
        to: usize,
    },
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
    Tags {
        request: u64,
        result: Result<Vec<String>, DirError>,
    },
    Favourites(Vec<Station>),
    Refused(Refusal),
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

struct St {
    status: Option<Status>,
    session: Option<player::Session>,
    /// Every start, pause or stop: reports of an older session are dropped.
    generation: u64,
    ducked: bool,
}

struct Inner {
    player: audio::Player,
    opts: player::Opts,
    duck: f32,
    settings: Option<crate::settings::Settings>,
    events: Box<dyn Fn(Event) + Send + Sync>,
    st: Mutex<St>,
    jobs: Mutex<Option<SyncSender<Job>>>,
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
        let dir = std::thread::Builder::new()
            .name("radio-directory".into())
            .spawn(move || {
                let mut d = Directory::new(curl);
                while let Ok(job) = rx.recv() {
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
            }),
            jobs: Mutex::new(Some(tx)),
            directory: Mutex::new(dir),
        }))
    }

    pub fn status(&self) -> Option<Status> {
        lock(&self.0.st).status.clone()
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
    /// the last one played, else the first favourite; None when there is nothing to play.
    pub fn resume_target(&self) -> Option<Station> {
        self.status().map(|s| s.station).or_else(|| {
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

    /// Lower the radio under the character (or bring it back).
    pub fn duck(&self, on: bool) {
        let mut st = lock(&self.0.st);
        if st.ducked != on {
            st.ducked = on;
            if let Some(s) = &st.session {
                s.set_gain(if on { self.0.duck } else { 1.0 });
            }
        }
    }

    pub fn command(&self, c: Command) {
        match c {
            Command::Play(uuid) => self.play_uuid(&uuid),
            Command::PlayStation(st) => match st.cleaned() {
                Some(st) => self.play(st),
                None => self.emit(Event::Refused(Refusal::BadAddress)),
            },
            Command::PlayUrl(url) => match Station::from_url(&url) {
                Some(st) => self.play(st),
                None => self.emit(Event::Refused(Refusal::BadAddress)),
            },
            Command::Toggle => self.toggle(),
            Command::Pause => self.pause(),
            Command::Resume => match self.status() {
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
            } => {
                let q = query.clone();
                let weak = Arc::downgrade(&self.0);
                let job: Job = Box::new(move |d| {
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
                    self.emit(Event::List {
                        request,
                        query,
                        result: Err(DirError::Busy),
                    });
                }
            }
            Command::Tags { request, limit } => {
                let weak = Arc::downgrade(&self.0);
                let job: Job = Box::new(move |d| {
                    let result = d.tags(limit);
                    if let Some(i) = weak.upgrade() {
                        (i.events)(Event::Tags { request, result });
                    }
                });
                if !self.queue(job) {
                    self.emit(Event::Tags {
                        request,
                        result: Err(DirError::Busy),
                    });
                }
            }
            Command::AddFavourite(st) => match add_favourite(&self.favourites(), st) {
                Ok(l) => self.save_favourites(l),
                Err(r) => self.emit(Event::Refused(r)),
            },
            Command::RemoveFavourite(key) => {
                self.save_favourites(remove_favourite(&self.favourites(), &key))
            }
            Command::MoveFavourite { key, to } => {
                self.save_favourites(move_favourite(&self.favourites(), &key, to))
            }
        }
    }

    /// Stops the station and the directory thread (waits for both).
    pub fn shutdown(&self) {
        let old = lock(&self.0.st).session.take();
        drop(old);
        lock(&self.0.jobs).take();
        if let Some(t) = lock(&self.0.directory).take() {
            let _ = t.join();
        }
    }

    // ---- inside ------------------------------------------------------------------------------

    fn emit(&self, e: Event) {
        (self.0.events)(e);
    }

    fn queue(&self, job: Job) -> bool {
        match lock(&self.0.jobs).as_ref().map(|tx| tx.try_send(job)) {
            Some(Ok(())) => true,
            Some(Err(TrySendError::Full(_))) | Some(Err(TrySendError::Disconnected(_))) | None => {
                false
            }
        }
    }

    fn save_favourites(&self, l: Vec<Station>) {
        if let Some(s) = &self.0.settings {
            s.save_radio_favourites(&l);
        }
        self.emit(Event::Favourites(l));
    }

    /// Ends the current session (outside the lock: its thread may be reporting); a new
    /// status, emitted.
    fn replace(&self, status: Option<Status>) -> u64 {
        let (old, generation) = {
            let mut st = lock(&self.0.st);
            st.generation += 1;
            st.status = status.clone();
            (st.session.take(), st.generation)
        };
        drop(old);
        self.emit(Event::Status(status));
        generation
    }

    fn play(&self, station: Station) {
        log::info!(event = "radio_play", station = station.name.as_str(), codec = station.codec.as_str(), url = playlist::for_log(&station.url).as_str(); "radio: {} ({})", station.name, playlist::for_log(&station.url));
        let generation = self.replace(Some(Status {
            station: station.clone(),
            state: PlayState::Connecting { attempt: 0 },
            artist: String::new(),
            title: String::new(),
        }));
        let weak: Weak<Inner> = Arc::downgrade(&self.0);
        let mut st = lock(&self.0.st);
        if st.generation != generation {
            return;
        }
        let gain = if st.ducked { self.0.duck } else { 1.0 };
        st.session = Some(player::Session::start(
            station.url.clone(),
            self.0.player.clone(),
            self.0.opts.clone(),
            gain,
            move |r| {
                if let Some(i) = weak.upgrade() {
                    Radio(i).on_report(generation, r);
                }
            },
        ));
        drop(st);
        if let Some(s) = &self.0.settings {
            s.save_radio_last(&station);
        }
        if directory::valid_uuid(&station.uuid) {
            let uuid = station.uuid.clone();
            // Radio Browser counts a click per station played (it ranks the lists).
            self.queue(Box::new(move |d| {
                if let Err(e) = d.click(&uuid) {
                    log::info!(event = "radio_click", ok = false; "radio: click not counted: {e}");
                }
            }));
        }
    }

    fn on_report(&self, generation: u64, r: player::Report) {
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
                    }
                    s.state = p;
                }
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
            s.clone()
        };
        self.emit(Event::Status(Some(status)));
    }

    fn pause(&self) {
        let Some(mut s) = self.status() else { return };
        if !s.sounding() {
            return;
        }
        s.state = PlayState::Paused;
        log::info!(event = "radio_pause", station = s.station.name.as_str(); "radio: paused");
        self.replace(Some(s));
    }

    fn stop(&self) {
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
                    None => self.emit(Event::Refused(Refusal::NoStation)),
                }
            }
        }
    }

    fn walk(&self, dir: i32) {
        let favs = self.favourites();
        let cur = self.status().map(|s| s.station.key().to_string());
        match step(&favs, cur.as_deref(), dir) {
            Some(st) => self.play(st.clone()),
            None => self.emit(Event::Refused(Refusal::NoStation)),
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
            return self.emit(Event::Refused(Refusal::NotFound));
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
                None => r.emit(Event::Refused(Refusal::NotFound)),
            }
        });
        if !self.queue(job) {
            self.emit(Event::Refused(Refusal::NotFound));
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
}
