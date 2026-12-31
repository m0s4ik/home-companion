// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;
use std::sync::Mutex as StdMutex;

pub fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/feeds")
            .join(name),
    )
    .unwrap()
}

/// Answers by URL, and remembers what was asked.
#[derive(Clone, Default)]
pub struct FakeFetch {
    pub asked: Arc<StdMutex<Vec<String>>>,
    pub answers: Arc<StdMutex<Vec<(String, Outcome)>>>,
}

impl FakeFetch {
    pub fn answer(&self, url_part: &str, o: Outcome) {
        self.answers.lock().unwrap().insert(0, (url_part.into(), o));
    }
    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Fetch for FakeFetch {
    fn get(&mut self, url: &http::Url) -> Outcome {
        self.asked.lock().unwrap().push(url.as_str().to_string());
        self.answers
            .lock()
            .unwrap()
            .iter()
            .find(|(p, _)| url.as_str().contains(p.as_str()))
            .map(|(_, o)| o.clone())
            .unwrap_or(Outcome::Http(404, None))
    }
}

const QUOTES: Active = Active {
    quotes: true,
    cities: false,
};

fn worker(f: &FakeFetch) -> Worker {
    Worker::new(
        Box::new(f.clone()),
        Arc::new(Shared {
            snapshot: Mutex::new(Snapshot::default()),
            rev: AtomicU64::new(1),
            searches: Mutex::new(HashMap::new()),
            rows: Mutex::new(HashMap::new()),
        }),
        None,
    )
}

fn yahoo(id: &str) -> QuoteChoice {
    QuoteChoice {
        source: Source::Yahoo,
        id: id.into(),
        name: id.into(),
    }
}

#[test]
fn names_are_cleaned() {
    assert_eq!(clean_name("  Apple\n\tInc.\u{0}  "), "Apple Inc.");
    assert_eq!(clean_name("a\u{202e}b"), "ab");
    assert_eq!(clean_name(&"x".repeat(41)).len(), 40);
    assert_eq!(clean_name("Zürich 🌧"), "Zürich 🌧");
    assert_eq!(clean_name("\u{7}"), "");
}

#[test]
fn nothing_is_asked_while_not_shown_then_one_at_a_time() {
    let f = FakeFetch::default();
    f.answer("chart/AAPL", Outcome::Ok(fixture("yahoo-chart-aapl.json")));
    f.answer(
        "chart/%5EGSPC",
        Outcome::Ok(fixture("yahoo-chart-gspc.json")),
    );
    let mut w = worker(&f);
    w.configure(
        FeedsConfig {
            quotes: vec![yahoo("AAPL"), yahoo("^GSPC")],
            ..Default::default()
        },
        0.0,
    );
    // Not shown: nothing.
    assert!(!w.step(100.0, 1_795_198_800));
    assert!(w.next(100.0).is_none());
    w.set_active(QUOTES, 100.0);
    // Overdue: within 20 s, never at once for all.
    let first = w.next(100.0).unwrap();
    assert!((100.0..=120.0).contains(&first), "{first}");
    for (id, due) in [("yahoo:AAPL", 105.0), ("yahoo:^GSPC", 110.0)] {
        assert!((100.0..=120.0).contains(&w.yahoo[id].due), "{id}");
        // Which goes first was random: AAPL first, so that its next due is known below.
        w.yahoo.get_mut(id).unwrap().due = due;
    }
    assert!(w.step(130.0, 1_795_198_800));
    // Three seconds between two Yahoo requests.
    assert!(!w.step(131.0, 1_795_198_800));
    assert!(w.step(133.0, 1_795_198_800));
    assert!(!w.step(140.0, 1_795_198_800));
    assert_eq!(f.asked().len(), 2);
    let s = w.shared.snapshot.lock().unwrap().clone();
    assert_eq!(s.quotes.len(), 2);
    assert_eq!(s.quote("yahoo:AAPL").unwrap().price, 345.49);
    assert!(w.shared.rev.load(Ordering::Acquire) >= 3);
    // Open market: the next one in 15 minutes ±10%.
    let due = w.yahoo["yahoo:AAPL"].due;
    assert!((130.0 + 810.0..=130.0 + 990.0).contains(&due), "{due}");
    // A symbol removed leaves the data.
    w.configure(
        FeedsConfig {
            quotes: vec![yahoo("AAPL")],
            ..Default::default()
        },
        200.0,
    );
    assert_eq!(w.shared.snapshot.lock().unwrap().quotes.len(), 1);
}

#[test]
fn errors_back_off_and_yahoo_falls_back_to_its_second_host() {
    let f = FakeFetch::default();
    f.answer("query1.finance.yahoo.com", Outcome::Http(429, Some(120)));
    f.answer(
        "query2.finance.yahoo.com/v8/finance/chart/AAPL",
        Outcome::Ok(fixture("yahoo-chart-aapl.json")),
    );
    let mut w = worker(&f);
    w.configure(
        FeedsConfig {
            quotes: vec![yahoo("AAPL")],
            ..Default::default()
        },
        0.0,
    );
    w.set_active(QUOTES, 0.0);
    assert!(w.step(30.0, 0));
    // Refused: Retry-After (120 s) is shorter than the interval: the interval.
    let due = w.yahoo["yahoo:AAPL"].due;
    assert!((30.0 + 810.0..=30.0 + 990.0).contains(&due), "{due}");
    assert!(w.host.second(31.0));
    assert!(w.step(due, 0));
    let asked = f.asked();
    assert!(asked[0].starts_with("https://query1.finance.yahoo.com/"));
    assert!(asked[1].starts_with("https://query2.finance.yahoo.com/"));
    assert_eq!(w.yahoo["yahoo:AAPL"].errors, 0);
    // Garbage is an error, never half a quote.
    let g = FakeFetch::default();
    g.answer("chart/AAPL", Outcome::Ok(b"<html>".to_vec()));
    let mut w = worker(&g);
    w.configure(
        FeedsConfig {
            quotes: vec![yahoo("AAPL")],
            ..Default::default()
        },
        0.0,
    );
    w.set_active(QUOTES, 0.0);
    assert!(w.step(30.0, 0));
    assert!(w.shared.snapshot.lock().unwrap().quotes.is_empty());
    assert_eq!(w.yahoo["yahoo:AAPL"].errors, 1);
}

#[test]
fn the_coins_in_one_request_and_again_in_another_currency() {
    let f = FakeFetch::default();
    f.answer(
        "coins/markets",
        Outcome::Ok(fixture("coingecko-markets-eur.json")),
    );
    let mut w = worker(&f);
    let coin = |id: &str| QuoteChoice {
        source: Source::Coingecko,
        id: id.into(),
        name: id.into(),
    };
    let mut c = FeedsConfig {
        quotes: vec![coin("bitcoin"), coin("ethereum"), yahoo("AAPL")],
        currency: "eur".into(),
        ..Default::default()
    };
    w.configure(c.clone(), 0.0);
    w.set_active(QUOTES, 0.0);
    assert!(w.step(25.0, 9));
    assert!(f.asked()[0].contains("vs_currency=eur&ids=bitcoin%2Cethereum&sparkline=true"));
    assert_eq!(w.shared.snapshot.lock().unwrap().quotes.len(), 2);
    // Ten minutes, whatever Yahoo does meanwhile.
    assert!((25.0 + 540.0..=25.0 + 660.0).contains(&w.coins.due));
    // Another currency: the coins' data goes and they are due at once.
    c.currency = "usd".into();
    w.configure(c, 30.0);
    assert!(w.shared.snapshot.lock().unwrap().quotes.is_empty());
    assert!(w.coins.due <= 50.0, "within the 20 s of a wake");
}

#[test]
fn the_cities_in_one_request_only_while_their_page_is_shown() {
    let f = FakeFetch::default();
    f.answer(
        "v1/forecast",
        Outcome::Ok(fixture("openmeteo-forecast-two.json")),
    );
    let mut w = worker(&f);
    let city = |id: u64, lat: f64, lon: f64| CityChoice {
        id,
        name: "x".into(),
        region: String::new(),
        country: String::new(),
        lat,
        lon,
    };
    let c = FeedsConfig {
        cities: vec![city(1, 52.52, 13.41), city(2, 39.8, -89.64)],
        ..Default::default()
    };
    w.configure(c.clone(), 0.0);
    w.set_active(QUOTES, 0.0);
    assert!(!w.step(100.0, 0), "the markets' page is not the cities'");
    w.set_active(
        Active {
            quotes: false,
            cities: true,
        },
        100.0,
    );
    assert!(w.step(125.0, 0));
    assert_eq!(w.shared.snapshot.lock().unwrap().cities.len(), 2);
    assert!((125.0 + 1620.0..=125.0 + 1980.0).contains(&w.weather.due));
    // In °F: the °C data goes, asked again.
    w.configure(
        FeedsConfig {
            fahrenheit: true,
            ..c
        },
        130.0,
    );
    assert!(w.shared.snapshot.lock().unwrap().cities.is_empty());
    assert!(w.weather.due <= 150.0);
}

#[test]
fn searches_answer_later_and_only_their_own_hits_are_choices() {
    let f = FakeFetch::default();
    f.answer(
        "v1/finance/search",
        Outcome::Ok(fixture("yahoo-search-apple.json")),
    );
    f.answer(
        "api/v3/search",
        Outcome::Ok(fixture("coingecko-search-bitcoin.json")),
    );
    f.answer(
        "geocoding-api",
        Outcome::Ok(fixture("openmeteo-geocoding-springfield.json")),
    );
    let mut feeds = Feeds::with_fetch(None, Box::new(f.clone()));
    assert_eq!(feeds.search_state("nope"), SearchState::Unknown);
    feeds.search("s1", What::Quote, "apple", "en").unwrap();
    let t0 = Instant::now();
    while feeds.search_state("s1") == SearchState::Waiting && t0.elapsed() < Duration::from_secs(5)
    {
        std::thread::sleep(Duration::from_millis(20));
    }
    let SearchState::Done(found) = feeds.search_state("s1") else {
        panic!("no answer");
    };
    assert!(found.len() <= MAX_HITS);
    assert_eq!(found[0].hit.key, "yahoo:AAPL");
    assert!(found.iter().any(|x| x.hit.key == "coingecko:bitcoin"));
    assert_eq!(
        feeds.search_choice("s1", "yahoo:AAPL"),
        Some(Choice::Quote(QuoteChoice {
            source: Source::Yahoo,
            id: "AAPL".into(),
            name: "Apple Inc.".into()
        }))
    );
    assert!(feeds.search_choice("s1", "yahoo:MSFT").is_none());
    assert!(feeds.search_choice("s2", "yahoo:AAPL").is_none());
    feeds.search("s2", What::City, "Springfield", "it").unwrap();
    let t0 = Instant::now();
    while feeds.search_state("s2") == SearchState::Waiting && t0.elapsed() < Duration::from_secs(5)
    {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(matches!(
        feeds.search_choice("s2", "city:4250542"),
        Some(Choice::City(_))
    ));
    assert!(
        f.asked()
            .iter()
            .any(|u| u.contains("name=Springfield&count=6&language=it"))
    );
    // Nothing answered: failed.
    let g = FakeFetch::default();
    let mut feeds = Feeds::with_fetch(None, Box::new(g));
    feeds.search("s3", What::City, "x", "en").unwrap();
    let t0 = Instant::now();
    while feeds.search_state("s3") == SearchState::Waiting && t0.elapsed() < Duration::from_secs(5)
    {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(feeds.search_state("s3"), SearchState::Failed);
}

#[test]
fn choices_are_checked() {
    assert!(yahoo("AAPL").valid());
    assert!(!yahoo("../x").valid());
    let c = QuoteChoice {
        source: Source::Coingecko,
        id: "bitcoin".into(),
        name: "Bitcoin".into(),
    };
    assert!(c.valid());
    assert_eq!(c.key(), "coingecko:bitcoin");
    assert!(!valid_coin("Bit coin") && !valid_coin("-x") && !valid_coin(""));
}

/// The thread itself: started on the first choice, quiet until shown, data out, stopped
/// when dropped.
#[test]
fn the_thread_end_to_end() {
    let f = FakeFetch::default();
    f.answer("chart/AAPL", Outcome::Ok(fixture("yahoo-chart-aapl.json")));
    let dir = std::env::temp_dir().join(format!("hc-feeds-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut feeds = Feeds::with_fetch(Some(dir.clone()), Box::new(f.clone()));
    feeds.spread = 0.0;
    feeds.configure(FeedsConfig::default());
    assert!(feeds.tx.is_none(), "nothing chosen: no thread");
    feeds.configure(FeedsConfig {
        quotes: vec![yahoo("AAPL")],
        ..Default::default()
    });
    assert!(feeds.tx.is_some());
    std::thread::sleep(Duration::from_millis(100));
    assert!(f.asked().is_empty());
    let rev = feeds.rev();
    feeds.set_active(QUOTES);
    let t0 = Instant::now();
    while feeds.rev() == rev && t0.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(feeds.snapshot().quote("yahoo:AAPL").is_some());
    // The cache, read by a new one.
    let again = Feeds::with_fetch(Some(dir.clone()), Box::new(FakeFetch::default()));
    assert!(again.snapshot().quote("yahoo:AAPL").is_some());
    drop(feeds);
    let _ = std::fs::remove_dir_all(&dir);
}
