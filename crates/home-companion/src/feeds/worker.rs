// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The thread that asks: one request at a time, only for what is shown.

use super::*;

/// The thread's state: the jobs and what it fetched.
pub(super) struct Worker {
    fetch: Box<dyn Fetch>,
    pub(super) shared: Arc<Shared>,
    cache: Option<PathBuf>,
    config: FeedsConfig,
    active: Active,
    /// One job per Yahoo symbol, by the choice's key.
    pub(super) yahoo: HashMap<String, Job>,
    /// All the coins in one request.
    pub(super) coins: Job,
    /// All the cities in one request.
    pub(super) weather: Job,
    pub(super) host: YahooHost,
    /// The last Yahoo request (requests are [`plan::YAHOO_GAP`] apart).
    last_yahoo: f64,
    start: Instant,
    pub(super) spread: f64,
}

impl Worker {
    pub(super) fn new(
        fetch: Box<dyn Fetch>,
        shared: Arc<Shared>,
        cache: Option<PathBuf>,
    ) -> Worker {
        Worker {
            fetch,
            shared,
            cache,
            config: FeedsConfig::default(),
            active: Active::default(),
            yahoo: HashMap::new(),
            coins: Job::new(),
            weather: Job::new(),
            host: YahooHost::default(),
            last_yahoo: f64::NEG_INFINITY,
            start: Instant::now(),
            spread: 20.0,
        }
    }

    /// Waits until Yahoo may be asked again (three seconds after the last time) and takes the turn:
    /// the host in use.
    fn yahoo_turn(&mut self) -> Host {
        let wait = self.last_yahoo + plan::YAHOO_GAP - self.clock();
        if wait > 0.0 && wait.is_finite() {
            std::thread::sleep(Duration::from_secs_f64(wait.min(plan::YAHOO_GAP)));
        }
        let now = self.clock();
        self.last_yahoo = now;
        if self.host.second(now) {
            Host::Yahoo2
        } else {
            Host::Yahoo
        }
    }

    fn clock(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    pub(super) fn run(mut self, rx: Receiver<Cmd>) {
        loop {
            let now = self.clock();
            let wait = self
                .next(now)
                .map_or(3600.0, |t| (t - now).clamp(0.05, 3600.0));
            match rx.recv_timeout(Duration::from_secs_f64(wait)) {
                Ok(Cmd::Config(c)) => self.configure(c, self.clock()),
                Ok(Cmd::Active(on)) => self.set_active(on, self.clock()),
                Ok(Cmd::Search(id, what, q, lang)) => {
                    let st = self.search(what, &q, &lang);
                    let found = match &st {
                        SearchState::Done(f) if !f.is_empty() => Some(f.clone()),
                        _ => None,
                    };
                    if let Some(e) = self
                        .shared
                        .searches
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .get_mut(&id)
                    {
                        e.1 = st;
                    }
                    // The names are out; then the prices or the weather of the hits.
                    if let Some(found) = found {
                        let rows = self.search_rows(&found);
                        let mut r = self.shared.rows.lock().unwrap_or_else(|e| e.into_inner());
                        r.retain(|_, (at, _)| at.elapsed() < SEARCH_KEPT);
                        r.insert(id, (Instant::now(), rows));
                    }
                }
                Ok(Cmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            let now = self.clock();
            self.step(now, now_unix());
        }
    }

    pub(super) fn configure(&mut self, c: FeedsConfig, now: f64) {
        let keys: Vec<String> = c
            .quotes
            .iter()
            .filter(|q| q.source == Source::Yahoo)
            .map(|q| q.key())
            .collect();
        self.yahoo.retain(|k, _| keys.contains(k));
        for k in &keys {
            self.yahoo.entry(k.clone()).or_default();
        }
        // A new coin or another currency: the coins at once.
        let coins = |c: &FeedsConfig| -> Vec<String> {
            c.quotes
                .iter()
                .filter(|q| q.source == Source::Coingecko)
                .map(|q| q.key())
                .collect()
        };
        let new_currency = c.currency != self.config.currency;
        if new_currency || coins(&c).iter().any(|k| !coins(&self.config).contains(k)) {
            self.coins = Job::new();
        }
        // What is no longer chosen (and the coins in another currency) leaves the data and the
        // cache.
        let all: Vec<String> = c
            .quotes
            .iter()
            .filter(|q| !(new_currency && q.source == Source::Coingecko))
            .map(|q| q.key())
            .collect();
        // Another city or another unit: the cities at once.
        if c.cities != self.config.cities || c.fahrenheit != self.config.fahrenheit {
            self.weather = Job::new();
        }
        let ids: Vec<u64> = c.cities.iter().map(|x| x.id).collect();
        let unit = if c.fahrenheit { "°F" } else { "°C" };
        let changed = {
            let mut s = self
                .shared
                .snapshot
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let before = (s.quotes.len(), s.cities.len());
            s.quotes.retain(|q| all.contains(&q.key));
            s.cities.retain(|w| ids.contains(&w.id) && w.unit == unit);
            (s.quotes.len(), s.cities.len()) != before
        };
        self.config = c;
        if changed {
            self.publish();
        }
        self.wake(now);
    }

    pub(super) fn set_active(&mut self, on: Active, now: f64) {
        self.active = on;
        self.wake(now);
    }

    /// Back to work: what is overdue goes within 20 s, spread.
    fn wake(&mut self, now: f64) {
        let spread = self.spread;
        for j in self
            .yahoo
            .values_mut()
            .chain(std::iter::once(&mut self.coins))
        {
            j.wake(now, (plan::jitter() + 1.0) / 2.0 * spread);
        }
    }

    /// The chosen coins' ids.
    fn coin_ids(&self) -> Vec<String> {
        self.config
            .quotes
            .iter()
            .filter(|q| q.source == Source::Coingecko)
            .map(|q| q.id.clone())
            .collect()
    }

    /// The next time something is due (None: nothing to do).
    pub(super) fn next(&self, now: f64) -> Option<f64> {
        let q = self.active.quotes;
        let coins = (q && !self.coin_ids().is_empty()).then_some(self.coins.due);
        let weather =
            (self.active.cities && !self.config.cities.is_empty()).then_some(self.weather.due);
        self.yahoo
            .values()
            .filter(|_| q)
            .map(|j| j.due.max(self.last_yahoo + plan::YAHOO_GAP))
            .chain(coins)
            .chain(weather)
            .fold(None, |a: Option<f64>, t| Some(a.map_or(t, |a| a.min(t))))
            .map(|t| t.max(now))
    }

    /// Does at most one request that is due. `unix` dates the data.
    pub(super) fn step(&mut self, now: f64, unix: i64) -> bool {
        if self.active.cities && self.weather.is_due(now) && !self.config.cities.is_empty() {
            self.fetch_weather(now, unix);
            return true;
        }
        if !self.active.quotes {
            return false;
        }
        if self.coins.is_due(now) && !self.coin_ids().is_empty() {
            self.fetch_coins(now, unix);
            return true;
        }
        if now < self.last_yahoo + plan::YAHOO_GAP {
            return false;
        }
        let due = self
            .yahoo
            .iter()
            .filter(|(_, j)| j.is_due(now))
            .min_by(|a, b| a.1.due.total_cmp(&b.1.due))
            .map(|(k, _)| k.clone());
        let Some(key) = due else {
            return false;
        };
        self.fetch_yahoo(&key, now, unix);
        true
    }

    fn fetch_yahoo(&mut self, key: &str, now: f64, unix: i64) {
        let symbol = key.trim_start_matches("yahoo:");
        let host = if self.host.second(now) {
            Host::Yahoo2
        } else {
            Host::Yahoo
        };
        self.last_yahoo = now;
        let outcome = self.fetch.get(&yahoo::chart_url(host, symbol));
        let (result, retry, refused) = match outcome {
            Outcome::Ok(body) => (yahoo::parse_chart(&body, key, unix), None, false),
            Outcome::Http(code, retry) => (
                Err(format!("HTTP {code}")),
                retry.map(|r| r as f64),
                matches!(code, 401 | 403 | 429),
            ),
            Outcome::Timeout => (Err("timeout".into()), None, false),
            Outcome::Failed(e) => (Err(e), None, false),
        };
        let ok = result.is_ok();
        if self.host.answer(now, ok, refused) {
            log::warn!(event = "feeds", source = "yahoo"; "feeds: Yahoo's first host refused us: its second one for six hours");
        }
        let Some(job) = self.yahoo.get_mut(key) else {
            return;
        };
        match result {
            Ok(q) => {
                let interval = if q.market_open {
                    plan::YAHOO_OPEN
                } else {
                    plan::YAHOO_CLOSED
                };
                job.success(now, interval, plan::jitter());
                log::debug!(event = "feeds", source = "yahoo"; "feeds: {key} {}", q.price);
                let mut s = self
                    .shared
                    .snapshot
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                s.put_quote(q);
                drop(s);
                self.publish();
            }
            Err(e) => {
                job.failure(now, plan::YAHOO_OPEN, retry, plan::jitter());
                log::info!(event = "feeds", source = "yahoo", errors = job.errors; "feeds: {key}: {e}");
            }
        }
    }

    fn fetch_coins(&mut self, now: f64, unix: i64) {
        let ids = self.coin_ids();
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let currency = self.config.currency.clone();
        let (result, retry) = match self.fetch.get(&coingecko::markets_url(&ids, &currency)) {
            Outcome::Ok(body) => (coingecko::parse_markets(&body, &ids, &currency, unix), None),
            Outcome::Http(code, retry) => (Err(format!("HTTP {code}")), retry.map(|r| r as f64)),
            Outcome::Timeout => (Err("timeout".into()), None),
            Outcome::Failed(e) => (Err(e), None),
        };
        match result {
            Ok(quotes) => {
                self.coins.success(now, plan::COINGECKO, plan::jitter());
                let mut s = self
                    .shared
                    .snapshot
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                for q in quotes {
                    s.put_quote(q);
                }
                drop(s);
                self.publish();
            }
            Err(e) => {
                self.coins
                    .failure(now, plan::COINGECKO, retry, plan::jitter());
                log::info!(event = "feeds", source = "coingecko", errors = self.coins.errors; "feeds: coins: {e}");
            }
        }
    }

    fn fetch_weather(&mut self, now: f64, unix: i64) {
        let cities = self.config.cities.clone();
        let url = openmeteo::forecast_url(&cities, self.config.fahrenheit);
        let (result, retry) = match self.fetch.get(&url) {
            Outcome::Ok(body) => (openmeteo::parse_forecast(&body, &cities, unix), None),
            Outcome::Http(code, retry) => (Err(format!("HTTP {code}")), retry.map(|r| r as f64)),
            Outcome::Timeout => (Err("timeout".into()), None),
            Outcome::Failed(e) => (Err(e), None),
        };
        match result {
            Ok(list) => {
                self.weather.success(now, plan::OPENMETEO, plan::jitter());
                let mut s = self
                    .shared
                    .snapshot
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                for w in list {
                    match s.cities.iter_mut().find(|x| x.id == w.id) {
                        Some(x) => *x = w,
                        None => s.cities.push(w),
                    }
                }
                drop(s);
                self.publish();
            }
            Err(e) => {
                self.weather
                    .failure(now, plan::OPENMETEO, retry, plan::jitter());
                log::info!(event = "feeds", source = "openmeteo", errors = self.weather.errors; "feeds: cities: {e}");
            }
        }
    }

    /// A search, done now: the markets (Yahoo, then the biggest coins) or the cities.
    fn search(&mut self, what: What, q: &str, lang: &str) -> SearchState {
        let mut found: Vec<Found> = Vec::new();
        let mut answered = false;
        match what {
            What::Quote => {
                // Three seconds after the last Yahoo request (waited here: a search is rare),
                // on the host in use.
                {
                    let host = self.yahoo_turn();
                    if let Outcome::Ok(b) = self.fetch.get(&yahoo::search_url(host, q))
                        && let Ok(hits) = yahoo::parse_search(&b)
                    {
                        answered = true;
                        found.extend(hits.into_iter().take(4).filter_map(|hit| {
                            let id = hit.key.strip_prefix("yahoo:")?.to_string();
                            Some(Found {
                                choice: Choice::Quote(QuoteChoice {
                                    source: Source::Yahoo,
                                    id,
                                    name: hit.name.clone(),
                                }),
                                hit,
                            })
                        }));
                    }
                }
                if let Outcome::Ok(b) = self.fetch.get(&coingecko::search_url(q))
                    && let Ok(hits) = coingecko::parse_search(&b, "Crypto")
                {
                    answered = true;
                    found.extend(hits.into_iter().filter_map(|hit| {
                        let id = hit.key.strip_prefix("coingecko:")?.to_string();
                        Some(Found {
                            choice: Choice::Quote(QuoteChoice {
                                source: Source::Coingecko,
                                id,
                                name: hit.name.clone(),
                            }),
                            hit,
                        })
                    }));
                }
            }
            What::Sensor | What::Player | What::Person | What::Tile(_) | What::Radio => {}
            What::City => {
                let lang = if lang.len() == 2 && lang.bytes().all(|b| b.is_ascii_lowercase()) {
                    lang
                } else {
                    "en"
                };
                if let Outcome::Ok(b) = self.fetch.get(&openmeteo::search_url(q, lang))
                    && let Ok(hits) = openmeteo::parse_search(&b)
                {
                    answered = true;
                    found.extend(hits.into_iter().map(|(hit, c)| Found {
                        hit,
                        choice: Choice::City(c),
                    }));
                }
            }
        }
        found.truncate(MAX_HITS);
        log::info!(event = "feeds", search = if what == What::City { "city" } else { "quote" }, hits = found.len(); "feeds: a search from the browser, {} hits", found.len());
        if answered {
            SearchState::Done(found)
        } else {
            SearchState::Failed
        }
    }

    /// The prices of a search's markets (Yahoo's spark, CoinGecko's markets) or the weather of
    /// its cities (one forecast for all): one request per source, after the names.
    fn search_rows(&mut self, found: &[Found]) -> SearchRows {
        let unix = now_unix();
        let mut rows = SearchRows::default();
        let symbols: Vec<&str> = found
            .iter()
            .filter_map(|f| match &f.choice {
                Choice::Quote(q) if q.source == Source::Yahoo && q.valid() => Some(q.id.as_str()),
                _ => None,
            })
            .collect();
        if !symbols.is_empty() {
            let host = self.yahoo_turn();
            if let Outcome::Ok(b) = self.fetch.get(&yahoo::spark_url(host, &symbols))
                && let Ok(q) = yahoo::parse_spark(&b, &symbols, unix)
            {
                rows.quotes.extend(q);
            }
        }
        let coins: Vec<&str> = found
            .iter()
            .filter_map(|f| match &f.choice {
                Choice::Quote(q) if q.source == Source::Coingecko && q.valid() => {
                    Some(q.id.as_str())
                }
                _ => None,
            })
            .collect();
        if !coins.is_empty() {
            let currency = if coingecko::valid_currency(&self.config.currency) {
                self.config.currency.clone()
            } else {
                "usd".to_string()
            };
            if let Outcome::Ok(b) = self.fetch.get(&coingecko::markets_url(&coins, &currency))
                && let Ok(q) = coingecko::parse_markets(&b, &coins, &currency, unix)
            {
                rows.quotes.extend(q);
            }
        }
        let cities: Vec<(String, CityChoice)> = found
            .iter()
            .filter_map(|f| match &f.choice {
                Choice::City(c) if c.valid() => Some((f.hit.key.clone(), c.clone())),
                _ => None,
            })
            .collect();
        if !cities.is_empty() {
            let list: Vec<CityChoice> = cities.iter().map(|(_, c)| c.clone()).collect();
            let url = openmeteo::forecast_url(&list, self.config.fahrenheit);
            if let Outcome::Ok(b) = self.fetch.get(&url)
                && let Ok(w) = openmeteo::parse_forecast(&b, &list, unix)
            {
                for w in w {
                    if let Some((k, _)) = cities.iter().find(|(_, c)| c.id == w.id) {
                        rows.cities.push((k.clone(), w));
                    }
                }
            }
        }
        rows
    }

    /// New data: the revision grows and the cache is written.
    fn publish(&self) {
        self.shared.rev.fetch_add(1, Ordering::AcqRel);
        if let Some(path) = &self.cache {
            let s = self
                .shared
                .snapshot
                .lock()
                .map(|s| s.clone())
                .unwrap_or_default();
            cache::write(path, &s);
        }
    }
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
