// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;
use crate::ha::weather::icons;

fn locale(code: &str) -> Locale {
    locale::load(&locale::repo_locales(), code).unwrap()
}

#[test]
fn numbers() {
    assert_eq!(number(13.7, "."), "13.7");
    assert_eq!(number(13.7, ","), "13,7");
    assert_eq!(number(14.0, ","), "14");
    assert_eq!(number(13.96, "."), "14");
    assert_eq!(number(-0.04, "."), "0");
    assert_eq!(number(-2.5, ","), "-2,5");
}

#[test]
fn sample_in_english_and_italian() {
    let w = Weather::sample();
    let en = text(&w, &locale("en"));
    assert_eq!(
        en,
        WeatherText {
            icon: icons::CLOUDY,
            condition: "Cloudy".into(),
            temperature: "13.7°C".into(),
            rounded: "14°".into(),
            high: "15°".into(),
            low: "8°".into(),
        }
    );
    let it = text(&w, &locale("it"));
    assert_eq!(it.temperature, "13,7°C");
    assert_eq!(it.condition, "Nuvoloso");
}

#[test]
fn every_condition_has_words_in_every_language() {
    let conditions = [
        "sunny",
        "clear-night",
        "partlycloudy",
        "cloudy",
        "rainy",
        "pouring",
        "snowy",
        "snowy-rainy",
        "fog",
        "hail",
        "lightning",
        "lightning-rainy",
        "windy",
        "windy-variant",
        "exceptional",
    ];
    for code in locale::available(&locale::repo_locales()) {
        let l = locale(&code);
        for c in conditions {
            let key = condition_key(c);
            assert_ne!(l.text(&key), key, "{code}: {key}");
        }
    }
}

#[test]
fn no_forecast_no_range() {
    let mut w = Weather::sample();
    w.today = None;
    w.condition = "something-new".into();
    let t = text(&w, &locale("en"));
    assert_eq!((t.high.as_str(), t.low.as_str()), ("", ""));
    assert_eq!(t.icon, icons::EXCEPTIONAL);
    assert_eq!(t.condition, "Exceptional");
}

#[test]
fn forecast_rows_with_day_names_and_rain() {
    use crate::ha::weather::ForecastDay;
    let day = |date: &str, high, rain: Option<f64>, prob: Option<f64>| ForecastDay {
        date: date.into(),
        condition: "rainy".into(),
        high: Some(high),
        low: Some(4.0),
        precipitation: rain,
        precipitation_probability: prob,
        ..Default::default()
    };
    let mut w = Weather::sample();
    w.today = Some(day("2026-11-08", 15.0, None, None));
    w.next_days = vec![
        day("2026-11-09", 12.4, Some(2.5), None),
        day("2026-11-10", 11.0, Some(0.0), Some(60.0)),
        day("2026-11-11", 9.0, None, None),
    ];
    let en = forecast_rows(&w, &locale("en"), "2026-11-08", 3);
    assert_eq!(en.len(), 3);
    assert_eq!(en[0].day, "Today");
    assert_eq!(en[1].day, "Tomorrow");
    assert_eq!(en[1].rain, "2.5 mm");
    assert_eq!(en[1].high, "12°");
    assert_eq!(en[2].day, "Tuesday 10");
    assert_eq!(en[2].rain, "60%");
    let it = forecast_rows(&w, &locale("it"), "2026-11-08", 7);
    assert_eq!(it.len(), 4);
    assert_eq!(it[3].day, "Mercoledì 11");
    assert_eq!(it[1].rain, "2,5 mm");
    assert_eq!(it[3].rain, "");
    assert_eq!(it[0].condition, "Pioggia");
}

#[test]
fn widget_columns_are_the_next_four_days() {
    let w = Weather::sample_week("2026-11-03");
    let hm = |t: i64| format!("{:02}:00", t.rem_euclid(86400) / 3600);
    let c = widget_columns(&w, &locale("it"), "2026-11-03", 0, &hm);
    let got: Vec<(&str, &str, &str)> = c
        .iter()
        .map(|r| (r.left.as_str(), r.note.as_str(), r.text.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("Mer 4", "rainy", "12°"),
            ("Gio 5", "sunny", "14°"),
            ("Ven 6", "partlycloudy", "13°"),
            ("Sab 7", "rainy", "11°"),
        ]
    );
    // Without a forecast: no columns (the page leaves the turn).
    assert!(widget_columns(&Weather::sample(), &locale("en"), "2026-11-03", 0, &hm).is_empty());
    // With the hours: the next four from the one going on (14:25 → from 14:00).
    let start = 20 * 86400 + 14 * 3600;
    let w = w.with_sample_hours(start - 3600);
    let c = widget_columns(&w, &locale("it"), "2026-11-03", start + 25 * 60, &hm);
    let got: Vec<(&str, &str, &str)> = c
        .iter()
        .map(|r| (r.left.as_str(), r.note.as_str(), r.text.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("14:00", "partlycloudy", "14°"),
            ("15:00", "cloudy", "13°"),
            ("16:00", "rainy", "12°"),
            ("17:00", "rainy", "11°"),
        ]
    );
    // One hour left only: the days again.
    let late = widget_columns(&w, &locale("it"), "2026-11-03", start + 4 * 3600, &hm);
    assert_eq!(late[0].left, "Mer 4");
}

/// UTC as the local time, so nothing depends on the machine's zone or clock.
fn utc(t: i64) -> (String, i64) {
    (
        format!(
            "{:02}:{:02}",
            t.rem_euclid(86400) / 3600,
            t.rem_euclid(3600) / 60
        ),
        t.div_euclid(86400),
    )
}

/// 2026-11-03 at `h`:`m` UTC.
fn at(h: i64, m: i64) -> i64 {
    crate::logger::days_from_civil(2026, 11, 3) * 86400 + h * 3600 + m * 60
}

fn week() -> Weather {
    Weather::sample_week("2026-11-03")
}

#[test]
fn evening_after_sunset_until_midnight() {
    let day = crate::logger::days_from_civil(2026, 11, 3);
    let sun = |now: i64| *week().with_sample_sun(day, now).sun.as_ref().unwrap();
    // Before dawn, at midnight and in the day: now (today's sunrise is still to come, or
    // the sun is up).
    for now in [
        at(0, 0),
        at(0, 1),
        at(5, 0),
        at(6, 58),
        at(12, 0),
        at(16, 51),
    ] {
        assert!(!evening(Some(&sun(now)), now, &utc), "{}", utc(now).0);
    }
    // From sunset to midnight: evening (the next sunrise is tomorrow).
    for now in [at(16, 52), at(17, 30), at(23, 59)] {
        assert!(evening(Some(&sun(now)), now, &utc), "{}", utc(now).0);
    }
    // Midnight passed: a new day, now again.
    let next = day * 86400 + 86400 + 30;
    assert!(!evening(Some(&sun(next)), next, &utc));
}

#[test]
fn evening_by_the_clock_without_usable_sun() {
    // No sun.sun: from 18:00.
    assert!(!evening(None, at(17, 59), &utc));
    assert!(evening(None, at(18, 0), &utc));
    assert!(!evening(None, at(0, 10), &utc));
    // Polar day: up, the next sunset weeks away; polar night: down, the sunrise weeks away.
    let polar_day = Sun {
        up: true,
        next_setting: Some(at(12, 0) + 40 * 86400),
        next_rising: Some(at(12, 0) + 41 * 86400),
    };
    let polar_night = Sun {
        up: false,
        next_rising: Some(at(12, 0) + 30 * 86400),
        next_setting: Some(at(13, 0) + 30 * 86400),
    };
    for s in [polar_day, polar_night] {
        assert!(!evening(Some(&s), at(12, 0), &utc));
        assert!(evening(Some(&s), at(20, 0), &utc));
    }
    // Old times (Home Assistant has not moved them on): the clock too.
    let stale = Sun {
        up: false,
        next_rising: Some(at(7, 0) - 86400),
        next_setting: Some(at(16, 0) - 86400),
    };
    assert!(!evening(Some(&stale), at(17, 0), &utc));
    assert!(evening(Some(&stale), at(19, 0), &utc));
}

#[test]
fn hero_now_in_the_day() {
    let now = at(14, 25);
    let w = week()
        .with_sample_sun(crate::logger::days_from_civil(2026, 11, 3), now)
        .with_sample_hours(at(13, 0));
    let h = hero(&w, &locale("it"), "2026-11-03", now, &utc);
    assert_eq!(
        h,
        WeatherHero {
            tomorrow: false,
            // Cloudy now, the hourly forecast turns to rain at 16:00.
            label: "Nuvoloso, pioggia dalle 16:00".into(),
            kind: "cloudy".into(),
            temp: "14°".into(),
            range: "Oggi tra 8° e 15°".into(),
        }
    );
    let en = hero(&w, &locale("en"), "2026-11-03", now, &utc);
    assert_eq!(en.label, "Cloudy, rainy from 16:00");
    assert_eq!(en.range, "Today 8° to 15°");
}

#[test]
fn hero_says_a_change_only_when_dry_turns_wet_or_back() {
    let now = at(14, 25);
    let mut w = week().with_sample_hours(at(13, 0));
    // Dry all along (cloudy, partly cloudy): the condition alone.
    for h in &mut w.hours {
        if wet(&h.condition) {
            h.condition = "partlycloudy".into();
        }
    }
    assert_eq!(
        hero(&w, &locale("it"), "2026-11-03", now, &utc).label,
        "Nuvoloso"
    );
    // Raining now, dry from the next hour.
    w.condition = "rainy".into();
    let h = hero(&w, &locale("it"), "2026-11-03", now, &utc);
    assert_eq!(h.label, "Pioggia, nuvoloso dalle 15:00");
    // German keeps its nouns' capitals.
    w.hours.iter_mut().for_each(|h| h.condition = "fog".into());
    w.condition = "snowy".into();
    let de = hero(&w, &locale("de"), "2026-11-03", now, &utc);
    let fog = locale("de").text("weather_fog").to_string();
    assert!(de.label.contains(&format!(", {fog} ")), "{}", de.label);
    // A change more than 8 hours ahead is not said.
    let mut w = week().with_sample_hours(at(13, 0));
    w.hours.iter_mut().for_each(|h| h.at += 9 * 3600);
    assert_eq!(
        hero(&w, &locale("en"), "2026-11-03", now, &utc).label,
        "Cloudy"
    );
}

#[test]
fn hero_tomorrow_in_the_evening() {
    let now = at(19, 10);
    let w = week().with_sample_sun(crate::logger::days_from_civil(2026, 11, 3), now);
    let h = hero(&w, &locale("it"), "2026-11-03", now, &utc);
    assert!(h.tomorrow);
    assert_eq!(h.label, "Domani pioggia");
    assert_eq!((h.kind.as_str(), h.temp.as_str()), ("rainy", "12°"));
    assert_eq!(h.range, "Tra 9° e 12°");
    let en = hero(&w, &locale("en"), "2026-11-03", now, &utc);
    assert_eq!(
        (en.label.as_str(), en.range.as_str()),
        ("Tomorrow: rainy", "9° to 12°")
    );
}

#[test]
fn hero_falls_back_to_now() {
    // Evening, but no daily forecast: now, with no range.
    let mut w = Weather::sample();
    w.today = None;
    let h = hero(&w, &locale("en"), "2026-11-03", at(21, 0), &utc);
    assert!(!h.tomorrow);
    assert_eq!((h.temp.as_str(), h.range.as_str()), ("14°", ""));
    // Tomorrow's day without a high: now.
    let mut w = week();
    w.next_days[0].high = None;
    assert!(!hero(&w, &locale("en"), "2026-11-03", at(21, 0), &utc).tomorrow);
    // Only a high today: "high 15°".
    let mut w = week();
    w.today.as_mut().unwrap().low = None;
    assert_eq!(
        hero(&w, &locale("en"), "2026-11-03", at(10, 0), &utc).range,
        "high 15°"
    );
}
