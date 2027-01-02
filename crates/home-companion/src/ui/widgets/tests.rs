// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::pages::check_page;
use super::*;

const DAY: i64 = 86400;
const NOW: i64 = 20 * DAY + 10 * 3600;

fn local(t: i64) -> (String, i64) {
    let s = t.rem_euclid(DAY);
    (
        format!("{:02}:{:02}", s / 3600, s % 3600 / 60),
        t.div_euclid(DAY),
    )
}

fn words() -> Words<'static> {
    Words {
        next: "Next",
        weather: "Weather",
        shopping: "Shopping",
        today: "today",
        tomorrow: "tomorrow",
        to_buy: "{n} to buy",
        quotes: "Markets",
        cities: "Cities",
        notes: "Notes",
        sensors: "Sensors",
        check: "To check",
        playing: "Now playing",
        home: "At home",
        data_from: "data from {t}",
        window: "{a}-{b} of {n}",
        open: "open",
        battery: "battery {p} %",
        openings: "Doors and windows open",
        batteries: "Low batteries",
        at_home: "home",
        away: "away",
        radio: "Radio",
        radio_invite: "Choose a station",
        radio_invite_text: "Tap here",
        decimal: '.',
        group: ',',
    }
}

fn item(at: i64, all_day: bool, text: &str) -> NextItem {
    NextItem {
        at,
        all_day,
        text: text.into(),
        event: true,
        calendar: String::new(),
    }
}

fn view(kind: Kind, rows: usize) -> WidgetView {
    WidgetView {
        kind,
        n: 1,
        title: kind.key().into(),
        aside: String::new(),
        rows: (0..rows)
            .map(|i| WidgetRow {
                text: format!("{} {i}", kind.key()),
                ..Default::default()
            })
            .collect(),
        columns: false,
        line: None,
        window: String::new(),
        hero: None,
        live: None,
    }
}

fn shop(items: &[&str]) -> Vec<ShopList> {
    vec![ShopList {
        entity: "todo.shopping".into(),
        name: "Shopping".into(),
        items: items
            .iter()
            .map(|t| (t.to_string(), t.to_string()))
            .collect(),
    }]
}

#[test]
fn next_has_today_and_tomorrow_only() {
    let day = NOW - NOW % DAY;
    let items = vec![
        item(day, true, "Holiday"),
        item(day + 15 * 3600 + 1800, false, "Dentist"),
        item(day + DAY + 9 * 3600, false, "Car service"),
        item(day + DAY, true, "Birthday"),
        item(day + 2 * DAY + 3600, false, "Too far"),
    ];
    let s = Sources {
        next: &items,
        ..Default::default()
    };
    let p = pages(&s, &Kind::ALL, &words(), NOW, &local);
    assert_eq!(p.len(), 1);
    let r: Vec<(&str, &str, &str)> = p[0]
        .rows
        .iter()
        .map(|r| (r.left.as_str(), r.text.as_str(), r.right.as_str()))
        .collect();
    assert_eq!(
        r,
        [
            ("today", "Holiday", ""),
            ("15:30", "Dentist", ""),
            ("tomorrow", "Car service", "09:00"),
            ("tomorrow", "Birthday", ""),
        ]
    );
    // One slot: the first row, and how many more.
    let one = fit(&p[0], 1, 0).unwrap();
    assert_eq!(one.rows.len(), 1);
    assert_eq!(one.rows[0].text, "Holiday");
    assert_eq!(one.rows[0].right, "+3");
}

#[test]
fn empty_pages_are_left_out_and_disabled_ones_too() {
    let empty = shop(&[]);
    let s = Sources {
        shopping: Some(&empty),
        ..Default::default()
    };
    assert!(pages(&s, &Kind::ALL, &words(), NOW, &local).is_empty());
    let full = shop(&["Bread", "Milk", "Eggs", "Rice"]);
    let s = Sources {
        shopping: Some(&full),
        weather: vec![WidgetRow {
            left: "15:00".into(),
            text: "14°".into(),
            note: "sunny".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let p = pages(&s, &Kind::ALL, &words(), NOW, &local);
    let kinds: Vec<Kind> = p.iter().map(|v| v.kind).collect();
    assert_eq!(kinds, [Kind::Weather, Kind::Shopping]);
    assert_eq!(p[1].aside, "4 to buy");
    let one = fit(&p[1], 1, 0).unwrap();
    assert_eq!(one.rows[0].text, "Bread · Milk · Eggs …");
    assert_eq!(one.rows[0].right, "4 to buy");
    let p = pages(&s, &[Kind::Shopping], &words(), NOW, &local);
    assert_eq!(p.len(), 1);
    assert!(pages::<Page>(&s, &[], &words(), NOW, &local).is_empty());
}

#[test]
fn pages_of_a_kind_have_their_keys() {
    let q2 = Page::new(Kind::Quotes, 2);
    assert_eq!(Page::from(Kind::Quotes).key(), "quotes");
    assert_eq!(q2.key(), "quotes-2");
    for (key, page) in [
        ("quotes", Some(Kind::Quotes.into())),
        ("quotes-2", Some(q2)),
        ("sensors-4", Some(Page::new(Kind::Sensors, 4))),
        ("cities-3", Some(Page::new(Kind::Cities, 3))),
    ] {
        assert_eq!(Page::from_key(key), page, "{key}");
    }
    for bad in [
        "quotes-1",
        "quotes-5",
        "quotes-02",
        "next-2",
        "weather-2",
        "quotes-",
        "-2",
        "stocks",
    ] {
        assert_eq!(Page::from_key(bad), None, "{bad}");
    }
    assert_eq!(q2.label("Markets", ""), "Markets 2");
    assert_eq!(Page::from(Kind::Quotes).label("Markets", ""), "Markets");
    assert_eq!(q2.label("Markets", " Crypto "), "Crypto");
    let order = vec![Kind::Quotes.into(), Page::new(Kind::Quotes, 3)];
    assert_eq!(Page::next_free(Kind::Quotes, &order), Some(q2));
    let full: Vec<Page> = (1..=MAX_SAME).map(|n| Page::new(Kind::Quotes, n)).collect();
    assert_eq!(Page::next_free(Kind::Quotes, &full), None);
    assert!(Kind::Quotes.repeats() && Kind::Cities.repeats() && Kind::Sensors.repeats());
    assert!(!Kind::Next.repeats() && !Kind::Weather.repeats() && !Kind::Home.repeats());
}

/// Each custom widget is a page of its own: "custom" the canvas w1, "custom-2" w2; one without
/// tiles is not in the turn; their order and switches are the user's.
#[test]
fn custom_widgets_are_pages_of_their_own() {
    let c2 = Page::new(Kind::Custom, 2);
    assert_eq!(Page::from_key("custom-2"), Some(c2));
    assert_eq!(c2.key(), "custom-2");
    assert!(Kind::Custom.numbered() && !Kind::Custom.repeats());
    let row = |t: &str| WidgetRow {
        text: t.into(),
        ..Default::default()
    };
    let custom = [
        CustomPage {
            n: 2,
            title: "Climate".into(),
            rows: vec![row("Outdoor")],
        },
        CustomPage {
            n: 1,
            title: "Lights".into(),
            rows: vec![row("Lamp")],
        },
    ];
    let s = Sources {
        custom: &custom,
        ..Default::default()
    };
    let local = |_: i64| (String::new(), 0);
    let got: Vec<(u8, String)> = pages(&s, &[c2, Kind::Custom.into()], &words(), 0, &local)
        .into_iter()
        .map(|v| (v.n, v.title))
        .collect();
    assert_eq!(got, [(2, "Climate".into()), (1, "Lights".into())]);
    let only: Vec<u8> = pages(&s, &[c2], &words(), 0, &local)
        .iter()
        .map(|v| v.n)
        .collect();
    assert_eq!(only, [2], "the first one off: only the second");
    assert!(pages(&s, &[Page::new(Kind::Custom, 3)], &words(), 0, &local).is_empty());
}

#[test]
fn the_feeds_fetch_every_pages_items_once() {
    let mut l: Lists<&str> = Lists::default();
    assert!(l.is_empty() && l.get(1).is_empty());
    l.set(1, vec!["AAPL", "BTC"]);
    l.set(3, vec!["GOLD", "AAPL"]);
    l.set(2, vec!["EUR"]);
    assert_eq!(l.union(|x| *x), ["AAPL", "BTC", "EUR", "GOLD"]);
    assert_eq!(l.get(3), ["GOLD", "AAPL"]);
    l.remove(2);
    l.remove(1);
    assert_eq!(
        l.union(|x| *x),
        ["AAPL", "BTC", "GOLD"],
        "the first page is never removed"
    );
}

#[test]
fn each_page_shows_its_own_items() {
    let quotes = vec![
        trend("AAPL", 189.2, 187.0, NOW - 60),
        trend("BTC", 60000.0, 61000.0, NOW - 60),
        trend("GOLD", 2400.0, 2390.0, NOW - 60),
    ];
    let q2 = Page::new(Kind::Quotes, 2);
    let picks = |page: Page, title: &str, keys: &[&str]| Picks {
        page,
        title: title.into(),
        items: keys
            .iter()
            .map(|k| Pick {
                key: format!("yahoo:{k}"),
                name: k.to_string(),
            })
            .collect(),
    };
    let all = vec![
        picks(Kind::Quotes.into(), "Markets", &["GOLD", "AAPL"]),
        picks(q2, "Crypto", &["BTC", "MISSING"]),
    ];
    let s = Sources {
        quotes: &quotes,
        picks: &all,
        ..Default::default()
    };
    let p = pages(&s, &[Kind::Quotes.into(), q2, q2], &words(), NOW, &local);
    assert_eq!(p.len(), 2, "a page once");
    assert_eq!(
        (p[0].page(), p[0].title.as_str()),
        (Kind::Quotes.into(), "Markets")
    );
    let texts = |v: &WidgetView| v.rows.iter().map(|r| r.text.clone()).collect::<Vec<_>>();
    assert_eq!(texts(&p[0]), ["GOLD", "AAPL"]);
    assert_eq!((p[1].page(), p[1].title.as_str()), (q2, "Crypto"));
    assert_eq!(texts(&p[1]), ["BTC"]);
    // Waiting: the item without data shows "…" in its place.
    let w = waiting(q2, Some(p[1].clone()), &all[1], &words());
    assert_eq!(texts(&w), ["BTC", "MISSING"]);
    assert!(w.rows[1].wait);
    // A page with an empty list shows nothing; without picks, every item (the demos).
    let empty = vec![picks(q2, "", &[])];
    let s2 = Sources {
        quotes: &quotes,
        picks: &empty,
        ..Default::default()
    };
    assert!(page(&s2, q2, &words(), NOW, &local).is_none());
    let s3 = Sources {
        quotes: &quotes,
        ..Default::default()
    };
    assert_eq!(page(&s3, q2, &words(), NOW, &local).unwrap().rows.len(), 3);
    // The turn tells the two pages apart: each its own place, its own window.
    let t0 = Instant::now();
    let mut b = Band::new(t0);
    b.offer(p.clone(), 3, t0);
    assert_eq!(b.page(), Some(Kind::Quotes.into()));
    let s = b.swipe(1, t0).unwrap();
    assert_eq!((s.index, s.count), (1, 2));
    assert_eq!(b.tap(t0), Some(q2));
}

#[test]
fn the_panel_shows_every_page_in_the_turns_order() {
    let q2 = Page::new(Kind::Quotes, 2);
    let all = vec![Picks {
        page: q2,
        title: "Markets 2".into(),
        items: vec![Pick {
            key: "yahoo:X".into(),
            name: "X".into(),
        }],
    }];
    let real = Sources {
        picks: &all,
        ..Default::default()
    };
    let sample = Sources::default();
    let order = [q2, Kind::Next.into(), Kind::Quotes.into()];
    let v = panel_pages(
        &real,
        &sample,
        &Chosen::default(),
        &order,
        &words(),
        NOW,
        NOW,
        &local,
    );
    let ids: Vec<Page> = v.iter().map(|x| x.0).collect();
    assert_eq!(ids, order);
    let p2 = v[0].1.as_ref().unwrap();
    assert_eq!((p2.title.as_str(), p2.n), ("Markets 2", 2));
    assert!(p2.rows[0].wait);
    assert!(v[2].1.is_none(), "the first page has nothing chosen");
}

#[test]
fn two_sizes_only() {
    assert_eq!(size(0), 0);
    assert_eq!(size(1), 1);
    // Two free slots: one line, never a shorter full widget.
    assert_eq!(size(2), 1);
    assert_eq!(size(3), FULL_SLOTS);
    // The compact home with no card: the same full size.
    assert_eq!(size(4), FULL_SLOTS);
    assert_eq!(rows_for(size(4)), 4);
}

#[test]
fn slots_cut_rows_never_shrink_them() {
    let v = view(Kind::Next, 8);
    assert!(fit(&v, 0, 0).is_none());
    assert_eq!(fit(&v, 1, 0).unwrap().rows.len(), 1);
    assert_eq!(fit(&v, 2, 0).unwrap().rows.len(), 2);
    assert_eq!(fit(&v, 3, 0).unwrap().rows.len(), 4);
    assert_eq!(fit(&v, 4, 0).unwrap().rows.len(), 6);
    let short = view(Kind::Next, 1);
    assert_eq!(fit(&short, 3, 0).unwrap().rows.len(), 1);
    // The weather's columns are one row: the same in every size.
    let mut w = view(Kind::Weather, 5);
    w.columns = true;
    for slots in 1..=4 {
        assert_eq!(fit(&w, slots, 0).unwrap().rows.len(), 5);
    }
}

fn three() -> Vec<WidgetView> {
    vec![
        view(Kind::Next, 2),
        view(Kind::Weather, 2),
        view(Kind::Shopping, 2),
    ]
}

const EVERY: Option<Duration> = Some(DEFAULT_EVERY);

#[test]
fn the_turn_changes_every_interval_and_says_nothing_between() {
    let t0 = Instant::now();
    let s = |n: u64| t0 + Duration::from_secs(n);
    let mut b = Band::new(t0);
    let first = b.offer(three(), 3, t0).unwrap();
    assert_eq!(first.view.as_ref().unwrap().kind, Kind::Next);
    assert_eq!((first.index, first.count), (0, 3));
    // Nothing to write for 19 s: no property set, no frame drawn.
    for n in 1..20 {
        assert!(b.tick(s(n), false, EVERY, false).is_none(), "{n}");
    }
    let second = b.tick(s(20), false, EVERY, false).unwrap();
    assert_eq!(second.view.unwrap().kind, Kind::Weather);
    assert_eq!(second.seq, first.seq + 1);
    let third = b.tick(s(40), false, EVERY, false).unwrap();
    assert_eq!(third.view.unwrap().kind, Kind::Shopping);
    // Round again.
    assert_eq!(
        b.tick(s(60), false, EVERY, false)
            .unwrap()
            .view
            .unwrap()
            .kind,
        Kind::Next
    );
    // By hand only: never by itself.
    for n in 61..200 {
        assert!(b.tick(s(n), false, None, false).is_none());
    }
}

#[test]
fn paused_nothing_changes_and_the_page_stays_a_whole_interval_after() {
    let t0 = Instant::now();
    let s = |n: u64| t0 + Duration::from_secs(n);
    let mut b = Band::new(t0);
    b.offer(three(), 3, t0);
    for n in 1..100 {
        assert!(b.tick(s(n), true, EVERY, n % 60 == 0).is_none());
    }
    assert_eq!(b.kind(), Some(Kind::Next));
    // Back on the home at 100 s: the same page, for 20 s more.
    assert!(b.tick(s(100), false, EVERY, false).is_none());
    assert!(b.tick(s(119), false, EVERY, false).is_none());
    assert!(b.tick(s(120), false, EVERY, false).is_some());
}

#[test]
fn one_page_never_turns() {
    let t0 = Instant::now();
    let mut b = Band::new(t0);
    assert!(b.offer(vec![view(Kind::Next, 2)], 3, t0).is_some());
    for n in 1..500 {
        assert!(
            b.tick(t0 + Duration::from_secs(n), false, EVERY, false)
                .is_none()
        );
    }
    assert!(b.swipe(1, t0 + Duration::from_secs(501)).is_none());
}

#[test]
fn a_swipe_turns_and_holds_the_turn_a_minute() {
    let t0 = Instant::now();
    let s = |n: u64| t0 + Duration::from_secs(n);
    let mut b = Band::new(t0);
    b.offer(three(), 3, t0);
    let back = b.swipe(-1, s(5)).unwrap();
    assert_eq!(back.view.unwrap().kind, Kind::Shopping);
    assert_eq!(back.index, 2);
    for n in 6..65 {
        assert!(b.tick(s(n), false, EVERY, false).is_none(), "{n}");
    }
    // The hold is over at 65 s, then a whole interval.
    assert!(b.tick(s(65), false, EVERY, false).is_none());
    assert!(b.tick(s(84), false, EVERY, false).is_none());
    assert_eq!(
        b.tick(s(85), false, EVERY, false)
            .unwrap()
            .view
            .unwrap()
            .kind,
        Kind::Next
    );
    // A tap holds too.
    assert_eq!(b.tap(s(90)), Some(Kind::Next.into()));
    assert!(b.tick(s(149), false, EVERY, false).is_none());
}

#[test]
fn new_data_waits_for_the_page_to_come_back_or_the_minute() {
    let t0 = Instant::now();
    let s = |n: u64| t0 + Duration::from_secs(n);
    let mut b = Band::new(t0);
    b.offer(three(), 3, t0);
    let mut fresh = three();
    fresh[0].rows[0].text = "changed".into();
    // The page on screen is a photograph.
    assert!(b.offer(fresh.clone(), 3, s(1)).is_none());
    // At the minute it takes the new data, without a fade.
    let m = b.tick(s(2), false, EVERY, true).unwrap();
    assert_eq!(m.view.unwrap().rows[0].text, "changed");
    assert_eq!(m.seq, 1);
    // The same data again: nothing.
    assert!(b.tick(s(3), false, EVERY, true).is_none());
}

#[test]
fn slots_and_gone_pages_apply_at_once() {
    let t0 = Instant::now();
    let mut b = Band::new(t0);
    b.offer(three(), 3, t0);
    // A timer card arrives: two slots left.
    let medium = b.offer(three(), 2, t0).unwrap();
    assert_eq!(medium.slots, 2);
    // Three cards: no widget.
    let none = b.offer(three(), 0, t0).unwrap();
    assert!(none.view.is_none());
    assert!(b.offer(three(), 0, t0).is_none());
    b.offer(three(), 3, t0);
    b.swipe(1, t0);
    assert_eq!(b.kind(), Some(Kind::Weather));
    // The weather is gone: the page after it.
    let left = vec![view(Kind::Next, 2), view(Kind::Shopping, 2)];
    let s = b.offer(left, 3, t0).unwrap();
    assert_eq!(s.view.unwrap().kind, Kind::Shopping);
    // Nothing to say at all: no widget.
    assert!(b.offer(Vec::new(), 3, t0).unwrap().view.is_none());
    assert_eq!(b.kind(), None);
}

fn trend(name: &str, value: f64, prev: f64, at: i64) -> Trend {
    Trend {
        key: format!("yahoo:{name}"),
        name: name.into(),
        value,
        decimals: 2,
        unit: "USD".into(),
        prev: Some(prev),
        pct: true,
        points: vec![1.0, 2.0, 1.5, 3.0],
        low: 1.0,
        high: 3.0,
        at,
        fresh: 1800,
        max_age: 48 * 3600,
    }
}

#[test]
fn numbers_in_the_screens_words() {
    let w = words();
    assert_eq!(format_number(4512.304, 2, &w), "4,512.30");
    assert_eq!(format_number(-0.004, 2, &w), "0.00");
    assert_eq!(format_number(-12.5, 1, &w), "−12.5");
    assert_eq!(format_number(1234567.0, 0, &w), "1,234,567");
    assert_eq!(format_number(1e300, 2, &w), "—");
    assert_eq!(format_number(f64::NAN, 2, &w), "—");
    assert_eq!(format_number(1.5, 255, &w), "1.500000");
    let it = Words {
        decimal: ',',
        group: '.',
        ..words()
    };
    assert_eq!(format_number(64250.5, 2, &it), "64.250,50");
    let t = trend("Apple", 189.2, 186.95, NOW);
    assert_eq!(value_text(&t, &w), "189.20 $");
    assert_eq!(change_text(&t, &w), ("▲ 1.2%".into(), 1));
    let down = trend("X", 99.0, 100.0, NOW);
    assert_eq!(change_text(&down, &it), ("▼ 1,0%".into(), -1));
    let flat = trend("X", 100.01, 100.0, NOW);
    assert_eq!(change_text(&flat, &w), ("0.0%".into(), 0));
    let zero = trend("X", 1.0, 0.0, NOW);
    assert_eq!(change_text(&zero, &w), (String::new(), 0));
    let sensor = Trend {
        unit: "°C".into(),
        pct: false,
        decimals: 1,
        value: 21.5,
        prev: Some(19.0),
        ..trend("Room", 0.0, 0.0, NOW)
    };
    assert_eq!(value_text(&sensor, &w), "21.5 °C");
    assert_eq!(change_text(&sensor, &w), ("▲ 2.5".into(), 1));
}

#[test]
fn curves_are_cut_and_normalised() {
    let many: Vec<f64> = (0..288).map(|i| i as f64).collect();
    let d = downsample(&many, CURVE_POINTS);
    assert_eq!(d.len(), 32);
    assert_eq!(d[0], 4.0);
    let gaps = [1.0, f64::NAN, 3.0, f64::NAN, f64::INFINITY, 5.0];
    assert_eq!(downsample(&gaps, 3), vec![1.0, 3.0, 5.0]);
    assert_eq!(downsample(&[f64::NAN, f64::NAN], 2), Vec::<f32>::new());
    assert_eq!(downsample(&[2.0, 4.0], 32), vec![2.0, 4.0]);
    assert_eq!(normalise(&[2.0, 4.0, 3.0]), vec![0.0, 1.0, 0.5]);
    assert_eq!(normalise(&[7.0, 7.0]), vec![0.5, 0.5]);
    assert!(normalise(&[1.0]).is_empty());
}

#[test]
fn the_order_is_the_users() {
    let full = shop(&["Bread"]);
    let notes = vec!["Call the plumber".to_string()];
    let s = Sources {
        shopping: Some(&full),
        notes: &notes,
        ..Default::default()
    };
    let p = pages(
        &s,
        &[Kind::Notes, Kind::Shopping, Kind::Notes],
        &words(),
        NOW,
        &local,
    );
    let kinds: Vec<Kind> = p.iter().map(|v| v.kind).collect();
    assert_eq!(kinds, [Kind::Notes, Kind::Shopping]);
}

#[test]
fn markets_rows_old_data_and_one_slot() {
    let q = vec![
        trend("Apple", 189.2, 186.95, NOW - 60),
        trend("Gold", 2400.0, 2410.0, NOW - 3 * 3600),
        trend("Gone", 1.0, 1.0, NOW - 3 * 86400),
    ];
    let s = Sources {
        quotes: &q,
        ..Default::default()
    };
    let p = pages(&s, &[Kind::Quotes], &words(), NOW, &local);
    assert_eq!(p.len(), 1);
    assert_eq!(
        p[0].rows.len(),
        2,
        "the row older than two days is not shown"
    );
    assert_eq!(p[0].aside, "data from 07:00");
    assert_eq!(p[0].rows[0].change, "▲ 1.2%");
    assert_eq!(p[0].rows[0].curve.len(), 4);
    assert_eq!(p[0].rows[1].trend, -1);
    let one = fit(&p[0], 1, 0).unwrap();
    assert_eq!(one.rows.len(), 1);
    assert!(one.rows[0].curve.is_empty());
    assert_eq!(one.rows[0].right, "189.20 $");
    // Nothing to show: not in the turn.
    let none = Sources {
        quotes: &q[2..],
        ..Default::default()
    };
    assert!(pages(&none, &[Kind::Quotes], &words(), NOW, &local).is_empty());
}

#[test]
fn the_window_moves_on_each_turn() {
    let q: Vec<Trend> = (0..8)
        .map(|i| trend(&format!("Q{i}"), 1.0, 1.0, NOW))
        .collect();
    let s = Sources {
        quotes: &q,
        ..Default::default()
    };
    let p = pages(&s, &[Kind::Quotes], &words(), NOW, &local);
    let names = |v: &WidgetView| v.rows.iter().map(|r| r.text.clone()).collect::<Vec<_>>();
    let a = fit(&p[0], 3, 0).unwrap();
    assert_eq!(names(&a), ["Q0", "Q1", "Q2", "Q3"]);
    assert_eq!(a.aside, "1-4 of 8");
    let b = fit(&p[0], 3, 1).unwrap();
    assert_eq!(names(&b), ["Q4", "Q5", "Q6", "Q7"]);
    assert_eq!(b.aside, "5-8 of 8");
    assert_eq!(names(&fit(&p[0], 3, 2).unwrap()), names(&a));
    // Two slots: four windows of two; the last of six rows (compact) is short.
    assert_eq!(fit(&p[0], 2, 3).unwrap().aside, "7-8 of 8");
    assert_eq!(fit(&p[0], 4, 1).unwrap().aside, "7-8 of 8");
    // All of it fits: no range.
    let few = fit(
        &pages(
            &Sources {
                quotes: &q[..3],
                ..Default::default()
            },
            &[Kind::Quotes],
            &words(),
            NOW,
            &local,
        )[0],
        3,
        1,
    )
    .unwrap();
    assert_eq!(few.aside, "");
    // The band: the page's window moves on when it comes back...
    let t0 = Instant::now();
    let sec = |n: u64| t0 + Duration::from_secs(n);
    let mut band = Band::new(t0);
    let mut both = p.clone();
    both.push(view(Kind::Next, 1));
    let first = band.offer(both, 3, t0).unwrap();
    assert_eq!(first.view.unwrap().aside, "1-4 of 8");
    band.tick(sec(20), false, EVERY, false).unwrap();
    let back = band.tick(sec(40), false, EVERY, false).unwrap();
    assert_eq!(back.view.unwrap().aside, "5-8 of 8");
    // ...and alone, at every interval.
    let mut alone = Band::new(t0);
    alone.offer(p.clone(), 3, t0);
    assert!(alone.tick(sec(19), false, EVERY, false).is_none());
    let next = alone.tick(sec(20), false, EVERY, false).unwrap();
    assert_eq!(next.view.unwrap().aside, "5-8 of 8");
    assert_eq!(next.seq, 2);
    // Alone and all fits: still nothing.
    let mut short = Band::new(t0);
    short.offer(vec![view(Kind::Notes, 2)], 3, t0);
    assert!(short.tick(sec(60), false, EVERY, false).is_none());
}

#[test]
fn notes_check_playing_home_cities() {
    let notes: Vec<String> = vec!["Water the plants".into(), "Call the plumber".into()];
    let check = vec![
        CheckRow {
            name: "Hall sensor".into(),
            battery: Some(12),
        },
        CheckRow {
            name: "Kitchen window".into(),
            battery: None,
        },
        CheckRow {
            name: "Remote".into(),
            battery: Some(5),
        },
    ];
    let playing = Playing {
        title: "Song".into(),
        artist: "Band".into(),
        player: "Living room speaker".into(),
    };
    let people = vec![
        Person {
            name: "Ada".into(),
            place: Place::Home,
        },
        Person {
            name: "Bob".into(),
            place: Place::Zone("Work".into()),
        },
    ];
    let cities = vec![CityRow {
        key: "city:1".into(),
        name: "Berlin".into(),
        time: "11:00".into(),
        temp: "14°".into(),
        cond: "rainy".into(),
        at: NOW - 600,
        fresh: 3600,
        max_age: 86400,
    }];
    let s = Sources {
        notes: &notes,
        check: &check,
        playing: Some(&playing),
        people: &people,
        cities: &cities,
        ..Default::default()
    };
    let p = pages(&s, &Kind::ALL, &words(), NOW, &local);
    let kinds: Vec<Kind> = p.iter().map(|v| v.kind).collect();
    assert_eq!(
        kinds,
        [
            Kind::Notes,
            Kind::Check,
            Kind::Playing,
            Kind::Cities,
            Kind::Home
        ]
    );
    assert_eq!(fit(&p[0], 1, 0).unwrap().rows[0].right, "+1");
    let c: Vec<(&str, &str)> = p[1]
        .rows
        .iter()
        .map(|r| (r.text.as_str(), r.right.as_str()))
        .collect();
    assert_eq!(
        c,
        [
            ("Kitchen window", "open"),
            ("Remote", "battery 5 %"),
            ("Hall sensor", "battery 12 %")
        ]
    );
    assert_eq!(
        fit(&p[1], 1, 0).unwrap().rows[0].text,
        "Doors and windows open: 1 · Low batteries: 2"
    );
    // Only the kinds with something; one thing alone says itself.
    let flat = [check[0].clone(), check[2].clone()];
    let line = check_page(&flat, &words()).unwrap().line.unwrap();
    assert_eq!(line.text, "Low batteries: 2");
    let line = check_page(&check[1..2], &words()).unwrap().line.unwrap();
    assert_eq!((&*line.text, &*line.right), ("Kitchen window", "open"));
    // The page a tap opens.
    assert!(Kind::Check.tappable(3));
    let (openings, batteries) = check_lists(&check, "open");
    assert_eq!(openings, [("Kitchen window".into(), "open".into())]);
    assert_eq!(
        batteries,
        [
            ("Remote".to_string(), "5 %".to_string()),
            ("Hall sensor".into(), "12 %".into())
        ]
    );
    assert_eq!(p[2].aside, "Living room speaker");
    assert_eq!(fit(&p[2], 1, 0).unwrap().rows[0].text, "Song · Band");
    assert_eq!(p[4].rows[1].right, "Work");
    assert_eq!(fit(&p[4], 1, 0).unwrap().rows[0].text, "Ada");
    assert_eq!(p[3].rows[0].note, "rainy");
    assert_eq!(p[3].aside, "");
    // Nothing playing (no title): no page.
    let silent = Playing::default();
    let s = Sources {
        playing: Some(&silent),
        ..Default::default()
    };
    assert!(pages(&s, &Kind::ALL, &words(), NOW, &local).is_empty());
    assert!(!Kind::Home.default_on() && Kind::Quotes.default_on());
    assert!(!Kind::Playing.tappable(1) && Kind::Notes.tappable(3));
    // The intercom: its line opens the page, its full size is the page.
    assert!(Kind::Intercom.tappable(1) && !Kind::Intercom.tappable(3));
}

#[test]
fn trend_cards_for_the_page() {
    let q = vec![
        trend("Apple", 189.2, 186.95, NOW - 60),
        trend("Old", 10.0, 10.0, NOW - 7200),
        trend("Gone", 1.0, 1.0, NOW - 3 * 86400),
    ];
    let cards = trend_cards(
        &q,
        &|t| format!("{} sym", t.name),
        &words(),
        "max {v}",
        "min {v}",
        NOW,
        &local,
    );
    assert_eq!(cards.len(), 2);
    assert_eq!(cards[0].detail, "Apple sym");
    assert_eq!(cards[0].value, "189.20 $");
    assert_eq!(
        (cards[0].high.as_str(), cards[0].low.as_str()),
        ("max 3.00 $", "min 1.00 $")
    );
    assert_eq!(cards[1].detail, "data from 08:00");
    assert!(curve_path_in(&cards[0].curve, 520.0, 96.0).starts_with("M 0.0 94.0 L"));
}

fn radio_source(on: bool, favourites: usize) -> crate::ui::radio_view::RadioSource {
    let fav = |i: usize| WidgetRow {
        left: format!("S{i}"),
        text: format!("Station {i}"),
        right: "Jazz".into(),
        key: format!("key-{i}"),
        trend: i8::from(on && i == 0),
        ..Default::default()
    };
    crate::ui::radio_view::RadioSource {
        live: on.then(|| WidgetRow {
            left: "S0".into(),
            text: "Station 0".into(),
            right: "A track".into(),
            note: "playing".into(),
            key: "key-0".into(),
            ..Default::default()
        }),
        aside: if on { "On air".into() } else { String::new() },
        favourites: (0..favourites).map(fav).collect(),
    }
}

/// The sounds: six pads in the full size (more than the four rows of the other pages),
/// lit when on, with what is on; one line says "N on" or "Off".
#[test]
fn the_sounds_page_has_its_shapes() {
    use crate::sounds::{SoundStatus, Status};
    let t = |k: &str| match k {
        "sounds_on" => "{n} on".to_string(),
        "sounds_off_in" => "off in {n} min".to_string(),
        "sounds_none" => "Off".to_string(),
        "minutes" => "min".to_string(),
        k => k.to_string(),
    };
    let status = |on: &[&str]| Status {
        sounds: crate::sounds::catalogue::FILE_KEYS
            .iter()
            .map(|k| SoundStatus {
                key: k.to_string(),
                on: on.contains(k),
                level: 60,
            })
            .collect(),
        on: on.len(),
        timer: (!on.is_empty()).then(|| Duration::from_secs(30 * 60)),
        timer_minutes: (!on.is_empty()).then_some(30),
    };
    let page = |st: &Status| {
        let src = crate::ui::sounds_view::source(
            st,
            &crate::ui::sounds_view::PadOrder::fresh(st, crate::ui::sounds_view::PADS),
            &t,
        )
        .unwrap();
        let s = Sources {
            sounds: Some(&src),
            ..Default::default()
        };
        pages(&s, &[Kind::Sounds], &words(), NOW, &local).remove(0)
    };
    let on = page(&status(&["rain", "fireplace"]));
    assert_eq!(on.kind, Kind::Sounds);
    let full = fit(&on, FULL_SLOTS, 0).unwrap();
    assert_eq!(full.rows.len(), 6);
    assert_eq!(full.rows.iter().filter(|r| r.trend == 1).count(), 2);
    assert_eq!(full.aside, "2 on · off in 30 min");
    assert_eq!(full.live.as_ref().unwrap().right, "30 min");
    assert_eq!(
        fit(&on, 4, 0).unwrap().rows.len(),
        6,
        "the compact home too"
    );
    let line = fit(&on, 1, 0).unwrap();
    assert_eq!(line.rows.len(), 1);
    assert_eq!(line.rows[0].right, "2 on · off in 30 min");
    // Off: the same pads, dark; one line says so.
    let off = page(&status(&[]));
    assert!(off.live.is_none());
    assert_eq!(fit(&off, 1, 0).unwrap().rows[0].right, "Off");
    assert!(Kind::Sounds.tappable(3) && Kind::Sounds.live() && Kind::Sounds.default_on());
    assert_eq!(Kind::from_key("sounds"), Some(Kind::Sounds));
}

#[test]
fn the_radio_page_has_its_shapes() {
    let page = |r: &crate::ui::radio_view::RadioSource| {
        let s = Sources {
            radio: Some(r),
            ..Default::default()
        };
        pages(&s, &[Kind::Radio], &words(), NOW, &local)
    };
    // No favourite yet: one calm line that invites (a tap opens the Stations page).
    let empty = page(&radio_source(false, 0));
    assert_eq!(empty.len(), 1);
    let invite = &empty[0];
    assert!(invite.live.is_none() && invite.kind.tappable(3));
    assert_eq!(invite.title, "Radio");
    assert_eq!(invite.rows.len(), 1);
    assert_eq!(invite.rows[0].text, "Choose a station");
    assert_eq!(invite.rows[0].right, "Tap here");
    assert_eq!(invite.rows[0].note, RADIO_INVITE);
    assert!(invite.rows[0].key.is_empty());
    assert!(invites(invite));
    for slots in [1, 3] {
        let f = fit(invite, slots, 0).unwrap();
        assert_eq!(f.rows[0].note, RADIO_INVITE);
        assert!(f.aside.is_empty());
    }
    // The browser panel draws its own empty radio (its words: search here).
    let r = radio_source(false, 0);
    let real = Sources {
        radio: Some(&r),
        ..Default::default()
    };
    let panel = panel_pages(
        &real,
        &Sources::default(),
        &Chosen::default(),
        &[Kind::Radio.into()],
        &words(),
        NOW,
        NOW,
        &local,
    );
    assert_eq!(panel, [(Kind::Radio.into(), None, false)]);
    // Silent: the favourites in windows of four, a tap on a row plays it.
    let off = page(&radio_source(false, 6)).remove(0);
    assert!(off.live.is_none() && off.kind.tappable(3));
    let full = fit(&off, 3, 0).unwrap();
    assert_eq!(full.rows.len(), 4);
    assert_eq!(full.aside, "1-4 of 6");
    assert_eq!(full.rows[2].key, "key-2");
    assert_eq!(fit(&off, 3, 1).unwrap().aside, "5-6 of 6");
    let line = fit(&off, 1, 0).unwrap();
    assert_eq!(line.rows.len(), 1);
    assert_eq!(line.rows[0].key, "key-0");
    // On air: the station with its controls, three chips (the volume keys take the fourth place), no window; one line = the station.
    let on = page(&radio_source(true, 6)).remove(0);
    let full = fit(&on, 3, 0).unwrap();
    assert_eq!(full.live.as_ref().unwrap().note, "playing");
    assert_eq!(full.rows.len(), 3);
    assert_eq!(full.rows[0].trend, 1);
    assert_eq!(full.aside, "On air");
    let line = fit(&on, 1, 0).unwrap();
    assert_eq!(line.rows[0].text, "Station 0");
    assert_eq!(line.rows[0].note, "playing");
    // A station on that is not a favourite, with none: still a page.
    let alone = page(&radio_source(true, 0));
    assert_eq!(alone.len(), 1);
    assert!(alone[0].rows.is_empty());
}

#[test]
fn the_turn_holds_on_the_radio_while_it_plays() {
    let t0 = Instant::now();
    let s = |n: u64| t0 + Duration::from_secs(n);
    let radio_view = |on: bool| {
        let r = radio_source(on, 3);
        let s = Sources {
            radio: Some(&r),
            ..Default::default()
        };
        pages(&s, &[Kind::Radio], &words(), NOW, &local).remove(0)
    };
    let mut b = Band::new(t0);
    b.offer(
        vec![
            view(Kind::Next, 2),
            radio_view(false),
            view(Kind::Weather, 2),
        ],
        3,
        t0,
    );
    assert_eq!(b.kind(), Some(Kind::Next));
    // A station starts: the radio at once.
    let shown = b.pin(Some(Kind::Radio.into()), s(1)).unwrap();
    assert_eq!(shown.view.unwrap().kind, Kind::Radio);
    assert!(b.pin(Some(Kind::Radio.into()), s(1)).is_none());
    // It does not turn while it plays.
    for n in 2..200 {
        assert!(b.tick(s(n), false, EVERY, false).is_none(), "{n}");
    }
    // What plays changes: shown at once (a live page), not at its next turn.
    let shown = b
        .offer(
            vec![
                view(Kind::Next, 2),
                radio_view(true),
                view(Kind::Weather, 2),
            ],
            3,
            s(200),
        )
        .unwrap();
    assert_eq!(shown.view.unwrap().live.unwrap().note, "playing");
    // A swipe turns away; after the hold the turn comes back to the radio.
    let away = b.swipe(1, s(201)).unwrap();
    assert_eq!(away.view.unwrap().kind, Kind::Weather);
    assert!(b.tick(s(230), false, EVERY, false).is_none());
    let back = b.tick(s(201) + HOLD, false, EVERY, false).unwrap();
    assert_eq!(back.view.unwrap().kind, Kind::Radio);
    // Stopped: it turns again.
    assert!(b.pin(None, s(400)).is_none());
    let next = b
        .tick(s(400) + Duration::from_secs(20), false, EVERY, false)
        .unwrap();
    assert_eq!(next.view.unwrap().kind, Kind::Weather);
}
