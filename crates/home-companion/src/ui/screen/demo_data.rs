// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What the pictures of the screen show in place of a house: events, prices, cities, sensors.

use super::*;
use crate::brain_link::AgendaItem;

/// "5 nov" (the locale's month, three letters).
/// The calendar events of today and tomorrow as rows of the reminders page: ("today 15:00 ·
/// Family", what); all-day ones say "all day".
/// The sample calendar of the demos: a dentist this afternoon, a holiday and a dinner tomorrow.
pub(super) fn demo_events(l: &Locale) -> Vec<Upcoming> {
    let midnight = DEMO_NOW as i64 - DEMO_NOW as i64 % 86400;
    let ev = |start, end, all_day, title: &str| Upcoming {
        start,
        end,
        all_day,
        title: title.into(),
        calendar: "calendar.demo0".into(),
    };
    vec![
        ev(
            DEMO_NOW as i64 + 2100,
            DEMO_NOW as i64 + 3900,
            false,
            l.sample("event_dentist"),
        ),
        ev(
            midnight + 86400,
            midnight + 2 * 86400,
            true,
            l.sample("event_holiday"),
        ),
    ]
}

/// The agenda's appointments: a trip under way, today, tomorrow and the days after.
pub(super) fn demo_agenda(l: &Locale) -> Vec<AgendaItem> {
    let midnight = DEMO_NOW as i64 - DEMO_NOW as i64 % 86400;
    let names: Vec<&str> = l.sample("calendar_names").split('|').collect();
    let ev = |day: i64, hour: i64, hours: i64, title: &str, of: usize| {
        let start = midnight + day * 86400 + hour * 3600;
        AgendaItem {
            start,
            end: start + hours * 3600,
            all_day: hours >= 24,
            title: if title.is_empty() {
                ""
            } else {
                l.sample(title)
            }
            .into(),
            calendar: format!("calendar.demo{of}"),
            calendar_name: names[of].into(),
        }
    };
    vec![
        ev(-1, 0, 72, "event_grandma", 0),
        ev(0, 15, 1, "event_dentist", 0),
        ev(0, 20, 3, "event_dinner", 0),
        ev(1, 0, 24, "event_holiday", 0),
        ev(2, 9, 1, "event_meeting", 1),
        ev(2, 11, 1, "", 1),
        ev(2, 17, 1, "event_car", 0),
        ev(5, 18, 2, "event_match", 0),
    ]
}

/// "14:02" of a time in seconds since the epoch, and the day it is on (days since the epoch, local).
/// The markets of the demos: public names, made-up prices, a day's curve each.
pub(super) fn demo_quotes() -> Vec<widgets::Trend> {
    let at = DEMO_NOW as i64 - 300;
    let q = |name: &str, unit: &str, decimals: u8, prev: f64, value: f64, wave: f64| {
        let points: Vec<f64> = (0..32)
            .map(|i| {
                let t = i as f64 / 31.0;
                prev + (value - prev) * t + (t * wave).sin() * (value - prev).abs() * 0.6
            })
            .collect();
        let low = points.iter().copied().fold(f64::INFINITY, f64::min);
        let high = points.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        widgets::Trend {
            key: format!("yahoo:{name}"),
            name: name.into(),
            value,
            decimals,
            unit: unit.into(),
            prev: Some(prev),
            pct: true,
            points: widgets::downsample(&points, widgets::CURVE_POINTS),
            low,
            high,
            at,
            fresh: 1800,
            max_age: 48 * 3600,
        }
    };
    vec![
        q("Apple Inc.", "USD", 2, 186.95, 189.20, 7.0),
        q("S&P 500", "", 2, 5640.10, 5612.42, 5.0),
        q("Bitcoin", "USD", 0, 63120.0, 64250.0, 9.0),
        q("EUR/USD", "", 4, 1.0835, 1.0812, 4.0),
        q("Gold", "USD", 2, 2391.5, 2402.8, 6.0),
    ]
}

/// Home Assistant's side of the demos: invented sensors with their day, an open window and a
/// low battery, a song, two people.
pub(super) fn demo_ha(
    l: &Locale,
) -> (
    crate::ha::widgets::WidgetsData,
    HashMap<String, crate::ha::widgets::Curve>,
) {
    use crate::ha::widgets::{Curve, SensorNow, WidgetsData};
    let names: Vec<String> = l
        .sample("ha_sensors")
        .split('|')
        .map(String::from)
        .collect();
    let name = |i: usize| names.get(i).cloned().unwrap_or_default();
    let sensor = |i: usize, id: &str, value: f64, decimals: u8, unit: &str| SensorNow {
        id: id.into(),
        name: name(i),
        value,
        decimals,
        unit: unit.into(),
    };
    let curve = |from: f64, to: f64, wave: f64| {
        let pts: Vec<f64> = (0..48)
            .map(|i| {
                let t = i as f64 / 47.0;
                from + (to - from) * t + (t * wave).sin() * (to - from).abs().max(0.5) * 0.8
            })
            .collect();
        Curve {
            points: widgets::downsample(&pts, widgets::CURVE_POINTS),
            first: from,
            low: pts.iter().copied().fold(f64::INFINITY, f64::min),
            high: pts.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        }
    };
    let data = WidgetsData {
        sensors: vec![
            sensor(0, "sensor.outdoor", 12.5, 1, "°C"),
            sensor(1, "sensor.living", 21.3, 1, "°C"),
            sensor(2, "sensor.humidity", 48.0, 0, "%"),
            sensor(3, "sensor.power", 412.0, 0, "W"),
        ],
        check: vec![
            widgets::CheckRow {
                name: name(4),
                battery: None,
            },
            widgets::CheckRow {
                name: name(5),
                battery: Some(14),
            },
        ],
        playing: Some(widgets::Playing {
            title: "Clair de lune".into(),
            artist: "Claude Debussy".into(),
            player: name(6),
        }),
        people: vec![
            widgets::Person {
                name: "Ada".into(),
                place: widgets::Place::Home,
            },
            widgets::Person {
                name: "Bob".into(),
                place: widgets::Place::Zone(name(7)),
            },
        ],
    };
    let curves = [
        ("sensor.outdoor", curve(8.0, 12.5, 4.0)),
        ("sensor.living", curve(20.1, 21.3, 6.0)),
        ("sensor.humidity", curve(55.0, 48.0, 3.0)),
        ("sensor.power", curve(380.0, 412.0, 9.0)),
    ]
    .into_iter()
    .map(|(k, c)| (k.to_string(), c))
    .collect();
    (data, curves)
}

/// The other cities of the demos: public places, made-up weather.
pub(super) fn demo_cities() -> (
    Vec<crate::feeds::CityChoice>,
    Vec<crate::feeds::openmeteo::CityWeather>,
) {
    use crate::feeds::openmeteo::{CityWeather, Day, Hour};
    let at = DEMO_NOW as i64 - 600;
    let midnight = DEMO_NOW as i64 - DEMO_NOW as i64 % 86400;
    let city = |id: u64, name: &str, region: &str, country: &str, lat: f64, lon: f64| {
        crate::feeds::CityChoice {
            id,
            name: name.into(),
            region: region.into(),
            country: country.into(),
            lat,
            lon,
        }
    };
    let weather = |id: u64, temp: f32, cond: &str, offset: i32, conds: [&str; 5]| CityWeather {
        id,
        temp,
        cond: cond.into(),
        hours: (0..8)
            .map(|h| Hour {
                at: midnight + (14 + h) * 3600,
                temp: temp + ((h as f32) * 0.7).sin() * 2.0 - h as f32 * 0.3,
                cond: conds[h as usize % 5].into(),
            })
            .collect(),
        days: (0..5)
            .map(|d| Day {
                at: midnight + d * 86400,
                high: temp + 3.0 - d as f32,
                low: temp - 5.0 + (d as f32 * 0.5),
                cond: conds[d as usize].into(),
            })
            .collect(),
        utc_offset: offset,
        unit: "°C".into(),
        at,
    };
    (
        vec![
            city(2950159, "Berlin", "Berlin", "DE", 52.52, 13.41),
            city(1850147, "Tokyo", "Tokyo", "JP", 35.69, 139.69),
            city(4250542, "Springfield", "Illinois", "US", 39.8, -89.64),
        ],
        vec![
            weather(
                2950159,
                9.0,
                "rainy",
                3600,
                ["rainy", "cloudy", "rainy", "partlycloudy", "cloudy"],
            ),
            weather(
                1850147,
                12.0,
                "clear-night",
                9 * 3600,
                ["clear-night", "sunny", "sunny", "partlycloudy", "rainy"],
            ),
            weather(
                4250542,
                17.0,
                "partlycloudy",
                -6 * 3600,
                ["partlycloudy", "sunny", "cloudy", "pouring", "sunny"],
            ),
        ],
    )
}

/// The sample command for later of the "done" card: its name, and when it runs.
pub(super) fn later_sample(l: &Locale) -> (String, String) {
    let now = DEMO_NOW as i64;
    let eight = now - now % 86_400 + 86_400 + 8 * 3600;
    (
        l.sample("later_blind").to_string(),
        later::when_line(l, eight, "weekdays", now),
    )
}

/// `widget-radio-2`, `radio-long`, `radio-long-2`…: where the radio is shown, how many favourites it has (None:
/// all), whether their names are long.
pub(super) fn radio_sample(s: &str) -> Option<(&str, Option<usize>, bool)> {
    let (s, count) = match s.rsplit_once('-') {
        Some((at, n)) if n.parse::<usize>().is_ok() => (at, n.parse().ok()),
        _ => (s, None),
    };
    let (at, long) = match s.strip_suffix("-long") {
        Some(at) => (at, true),
        None => (s, false),
    };
    // The plain states ("radio", "widget-radio-idle") are not of this family.
    (matches!(at, "widget-radio" | "widget-radio-idle" | "radio") && (long || count.is_some()))
        .then_some((at, count, long))
}
