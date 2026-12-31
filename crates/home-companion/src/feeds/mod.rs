// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The widget's data from the internet: the markets chosen from the browser (Yahoo Finance)
//! and the coins (CoinGecko), the other cities' weather (Open-Meteo). One thread, started the
//! first time something is chosen or searched, asks one thing at a time through `curl`
//! ([`http`]) when [`plan`] says it is due, and only while the page is shown (not at night,
//! not with the screen off). What it got is an [`Snapshot`] the screen reads when [`Feeds::rev`]
//! changes, and `feeds.json` next to settings.toml, so the data is on screen at once after a
//! restart. The screen's thread never waits for the network: searches are asked here and their
//! answers picked up later ([`Feeds::search_status`]).

pub mod cache;
pub mod coingecko;
pub mod http;
pub mod openmeteo;
pub mod plan;
mod worker;
pub mod yahoo;
use worker::Worker;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use http::{Fetch, Host, Outcome};
use plan::{Job, YahooHost};

/// Markets at most.
pub const MAX_QUOTES: usize = 8;
/// Other cities at most.
pub const MAX_CITIES: usize = 4;
/// A name from a source, as the screen and the panel show it: at most this many characters.
pub const MAX_NAME: usize = 40;

/// A price a source may really give: a finite number above zero and under a trillion.
pub fn sane(v: f64) -> bool {
    v.is_finite() && v > 0.0 && v < 1e12
}

/// A temperature a forecast may really give (°C or °F).
pub fn sane_temp(v: f64) -> bool {
    v.is_finite() && (-100.0..=160.0).contains(&v)
}

/// A name from a source or Home Assistant, made safe to show: no control characters, spaces
/// squeezed, at most [`MAX_NAME`] characters.
pub fn clean_name(s: &str) -> String {
    clean_text(s, MAX_NAME)
}

/// The same with another length: at most `max` characters.
pub fn clean_text(s: &str, max: usize) -> String {
    let mut out = String::new();
    let mut space = false;
    for c in s.chars() {
        if c.is_control() || c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        // Bidirectional overrides would turn the rest of a line around.
        if matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}')
        {
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    out.chars()
        .take(max)
        .collect::<String>()
        .trim_end()
        .to_string()
}

/// Where a quote comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Yahoo,
    Coingecko,
}

impl Source {
    pub fn key(self) -> &'static str {
        match self {
            Source::Yahoo => "yahoo",
            Source::Coingecko => "coingecko",
        }
    }
}

/// A market chosen from the browser (settings.toml `[[widgets.quotes]]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuoteChoice {
    pub source: Source,
    /// The Yahoo symbol or the CoinGecko id.
    pub id: String,
    /// As the source named it, cleaned.
    pub name: String,
}

impl QuoteChoice {
    /// "yahoo:AAPL", "coingecko:bitcoin": the key of its data and of the panel's `ref`.
    pub fn key(&self) -> String {
        format!("{}:{}", self.source.key(), self.id)
    }

    /// The id is one the source could have given (checked again on every read of the file).
    pub fn valid(&self) -> bool {
        match self.source {
            Source::Yahoo => yahoo::valid_symbol(&self.id),
            Source::Coingecko => valid_coin(&self.id),
        }
    }
}

/// A CoinGecko id ("bitcoin", "usd-coin").
pub fn valid_coin(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.as_bytes()[0] != b'-'
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A city chosen from the browser (settings.toml `[[widgets.cities]]`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CityChoice {
    /// The geocoding's id.
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub country: String,
    /// Rounded to two decimals (about a kilometre: enough, and it says less).
    pub lat: f64,
    pub lon: f64,
}

impl CityChoice {
    pub fn key(&self) -> String {
        format!("city:{}", self.id)
    }

    pub fn valid(&self) -> bool {
        self.lat.is_finite()
            && self.lon.is_finite()
            && (-90.0..=90.0).contains(&self.lat)
            && (-180.0..=180.0).contains(&self.lon)
    }
}

/// The last price of a market or a coin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Quote {
    /// [`QuoteChoice::key`].
    pub key: String,
    pub price: f64,
    /// Yesterday's close (a coin: 24 hours ago); None: no change.
    pub prev: Option<f64>,
    /// The currency's code ("USD"); "" for an index or a currency pair.
    pub unit: String,
    pub decimals: u8,
    /// The day, at most 32 points (empty: no curve), and its low and high.
    pub points: Vec<f32>,
    pub low: f64,
    pub high: f64,
    /// Its market is open now (Yahoo; coins always).
    pub market_open: bool,
    /// When it was fetched (unix seconds).
    pub at: i64,
}

/// What the feeds have now.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(default)]
    pub quotes: Vec<Quote>,
    #[serde(default)]
    pub cities: Vec<openmeteo::CityWeather>,
}

impl Snapshot {
    pub fn city(&self, id: u64) -> Option<&openmeteo::CityWeather> {
        self.cities.iter().find(|c| c.id == id)
    }

    pub fn quote(&self, key: &str) -> Option<&Quote> {
        self.quotes.iter().find(|q| q.key == key)
    }

    fn put_quote(&mut self, q: Quote) {
        match self.quotes.iter_mut().find(|x| x.key == q.key) {
            Some(x) => *x = q,
            None => self.quotes.push(q),
        }
    }
}

/// What the feeds fetch: the choices and the currency of the coins.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FeedsConfig {
    pub quotes: Vec<QuoteChoice>,
    /// The coins' currency ("usd"; [`coingecko::CURRENCIES`]).
    pub currency: String,
    pub cities: Vec<CityChoice>,
    /// The cities' temperatures in °F (as the home's weather).
    pub fahrenheit: bool,
}

impl FeedsConfig {
    pub fn is_empty(&self) -> bool {
        self.quotes.is_empty() && self.cities.is_empty()
    }
}

/// A search's result: what the panel shows, and the choice it becomes when added.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    /// The `ref` the panel sends back ("yahoo:AAPL").
    pub key: String,
    pub name: String,
    /// "AAPL · NASDAQ · Equity".
    pub detail: String,
}

enum Cmd {
    Config(FeedsConfig),
    /// Whether the markets' page and the cities' may fetch now.
    Active(Active),
    /// A search from the browser panel: its id, what, the words (already checked), the language.
    Search(String, What, String, String),
    Shutdown,
}

/// What a search looks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// Stocks, indices, currencies (Yahoo) and coins (CoinGecko).
    Quote,
    City,
    /// Home Assistant's entities, answered by the screen from the catalogue (ha/widgets.rs),
    /// never by this thread.
    Sensor,
    Player,
    Person,
    /// An entity for a tile of the board (ui/board.rs), of this kind.
    Tile(crate::ui::board::TileKind),
    /// Radio stations by name, answered by the radio's directory thread (crate::radio) through
    /// the core, never by this thread (panel/radio_ops.rs).
    Radio,
}

impl What {
    /// Answered from Home Assistant's catalogue in memory (ha/widgets.rs), not by this thread.
    pub fn from_catalogue(self) -> bool {
        matches!(
            self,
            What::Sensor | What::Player | What::Person | What::Tile(_)
        )
    }
}

/// What a search's hit becomes when it is added.
#[derive(Debug, Clone, PartialEq)]
pub enum Choice {
    Quote(QuoteChoice),
    City(CityChoice),
    /// A Home Assistant entity id.
    Entity(String),
}

/// A search's hit with its choice.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub hit: Hit,
    pub choice: Choice,
}

/// Where a search is.
#[derive(Debug, Clone, PartialEq)]
pub enum SearchState {
    Waiting,
    Done(Vec<Found>),
    Failed,
    /// No such search (never asked, or older than [`SEARCH_KEPT`]).
    Unknown,
}

/// A search's results are kept this long (the panel adds one of them meanwhile).
pub const SEARCH_KEPT: Duration = Duration::from_secs(600);
/// Hits per search at most.
pub const MAX_HITS: usize = 6;

/// The second half of a search: the prices and the weather of its hits, so each shows the row
/// it will become (one request per source).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SearchRows {
    /// By [`Quote::key`] (a hit's key).
    pub quotes: Vec<Quote>,
    /// By the hit's key ("city:<id>").
    pub cities: Vec<(String, openmeteo::CityWeather)>,
}

/// Which pages may fetch now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Active {
    pub quotes: bool,
    pub cities: bool,
}

/// The feeds' thread seen from the screen.
pub struct Feeds {
    tx: Option<Sender<Cmd>>,
    shared: Arc<Shared>,
    cache: Option<PathBuf>,
    /// What the thread was last told (it is told only changes).
    config: FeedsConfig,
    active: Active,
    fetch: Option<Box<dyn Fetch>>,
    /// The longest spread of the requests when the feeds are needed again (20 s; 0 in tests).
    spread: f64,
}

struct Shared {
    snapshot: Mutex<Snapshot>,
    rev: AtomicU64,
    searches: Mutex<HashMap<String, (Instant, SearchState)>>,
    rows: Mutex<HashMap<String, (Instant, SearchRows)>>,
}

impl Feeds {
    /// The feeds with their cache in `dir` (read now: the data shows at once); no thread yet.
    pub fn new(dir: Option<PathBuf>) -> Feeds {
        Feeds::with_fetch(dir, Box::new(http::Curl::default()))
    }

    pub fn with_fetch(dir: Option<PathBuf>, fetch: Box<dyn Fetch>) -> Feeds {
        let cache = dir.map(|d| d.join("feeds.json"));
        let snapshot = cache.as_deref().map(cache::read).unwrap_or_default();
        Feeds {
            tx: None,
            shared: Arc::new(Shared {
                snapshot: Mutex::new(snapshot),
                rev: AtomicU64::new(1),
                searches: Mutex::new(HashMap::new()),
                rows: Mutex::new(HashMap::new()),
            }),
            cache,
            config: FeedsConfig::default(),
            active: Active::default(),
            fetch: Some(fetch),
            spread: 20.0,
        }
    }

    /// Grows each time the data changes.
    pub fn rev(&self) -> u64 {
        self.shared.rev.load(Ordering::Acquire)
    }

    pub fn snapshot(&self) -> Snapshot {
        self.shared
            .snapshot
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default()
    }

    /// The thread, started the first time it is needed.
    fn sender(&mut self) -> Option<&Sender<Cmd>> {
        if self.tx.is_none() {
            let fetch = self.fetch.take()?;
            let (tx, rx) = channel();
            let shared = self.shared.clone();
            let cache = self.cache.clone();
            let spread = self.spread;
            let spawned = std::thread::Builder::new()
                .name("feeds".into())
                .spawn(move || {
                    let mut w = Worker::new(fetch, shared, cache);
                    w.spread = spread;
                    w.run(rx)
                });
            match spawned {
                Ok(_) => {
                    log::info!(event = "feeds"; "feeds: started");
                    self.tx = Some(tx);
                }
                Err(e) => log::warn!(event = "feeds"; "feeds: no thread: {e}"),
            }
        }
        self.tx.as_ref()
    }

    /// The choices changed (or are read at start): the thread starts if there is something to
    /// fetch.
    pub fn configure(&mut self, config: FeedsConfig) {
        if config == self.config {
            return;
        }
        self.config = config.clone();
        if self.tx.is_none() && config.is_empty() {
            return;
        }
        if let Some(tx) = self.sender() {
            let _ = tx.send(Cmd::Config(config));
        }
    }

    /// Starts a search (the thread starts if needed). None: another one is still going.
    pub fn search(&mut self, id: &str, what: What, q: &str, lang: &str) -> Option<()> {
        {
            let mut s = self
                .shared
                .searches
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            s.retain(|_, (at, _)| at.elapsed() < SEARCH_KEPT);
            if s.values().any(|(_, st)| *st == SearchState::Waiting) {
                return None;
            }
            s.insert(id.to_string(), (Instant::now(), SearchState::Waiting));
        }
        let sent = self.sender().map(|tx| {
            tx.send(Cmd::Search(id.into(), what, q.into(), lang.into()))
                .is_ok()
        });
        if sent != Some(true) {
            self.set_search(id, SearchState::Failed);
        }
        Some(())
    }

    /// A search answered elsewhere (Home Assistant's entities): kept like the others.
    pub fn put_search(&self, id: &str, st: SearchState) {
        let mut s = self
            .shared
            .searches
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        s.retain(|_, (at, _)| at.elapsed() < SEARCH_KEPT);
        s.insert(id.to_string(), (Instant::now(), st));
    }

    fn set_search(&self, id: &str, st: SearchState) {
        if let Some(e) = self
            .shared
            .searches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_mut(id)
        {
            e.1 = st;
        }
    }

    pub fn search_state(&self, id: &str) -> SearchState {
        self.shared
            .searches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .filter(|(at, _)| at.elapsed() < SEARCH_KEPT)
            .map_or(SearchState::Unknown, |(_, st)| st.clone())
    }

    /// The rows of search `id`'s hits, once they came (None: not yet, or no such search).
    pub fn search_rows(&self, id: &str) -> Option<SearchRows> {
        self.shared
            .rows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .filter(|(at, _)| at.elapsed() < SEARCH_KEPT)
            .map(|(_, r)| r.clone())
    }

    /// The choice a hit of search `id` becomes (None: not one of its hits).
    pub fn search_choice(&self, id: &str, key: &str) -> Option<Choice> {
        match self.search_state(id) {
            SearchState::Done(found) => found
                .into_iter()
                .find(|f| f.hit.key == key)
                .map(|f| f.choice),
            _ => None,
        }
    }

    /// Whether the markets and the cities may be fetched now (their page on, not the night, the
    /// screen on).
    pub fn set_active(&mut self, on: Active) {
        if on == self.active {
            return;
        }
        self.active = on;
        if let Some(tx) = &self.tx {
            let _ = tx.send(Cmd::Active(on));
        }
    }
}

impl Drop for Feeds {
    fn drop(&mut self) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Cmd::Shutdown);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
