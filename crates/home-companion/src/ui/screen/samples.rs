// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The widget's sample data, the same the demos draw (`--state widget-*`): the browser panel's
//! gallery shows every kind of page with them, and a page that shows only at times (what to
//! check, now playing) is previewed with them. Invented names and numbers, in the locale's words.

use locale::Locale;

use super::{
    DEMO_DATE, DEMO_NOW, demo_cities, demo_events, demo_ha, demo_quotes, local_hm, widget_words,
};
use crate::ha::weather::Weather;
use crate::radio::{PlayState, Station, Status};
use crate::ui::lists::ShopList;
use crate::ui::next::{self, NextItem};
use crate::ui::widgets::{self, CheckRow, CityRow, Person, Playing, Sources, Trend, WidgetRow};

/// When the samples are (the demos' afternoon).
pub const NOW: i64 = DEMO_NOW as i64;

/// The data of every page, owned.
pub struct Samples {
    pub next: Vec<NextItem>,
    pub weather: Vec<WidgetRow>,
    pub weather_hero: crate::ui::weather::WeatherHero,
    pub shopping: Vec<ShopList>,
    pub quotes: Vec<Trend>,
    pub cities: Vec<CityRow>,
    pub notes: Vec<String>,
    pub sensors: Vec<Trend>,
    pub check: Vec<CheckRow>,
    pub playing: Playing,
    pub people: Vec<Person>,
    /// The demo board's custom widget.
    pub custom: Vec<widgets::CustomPage>,
    /// The radio on air with the sample favourites.
    pub radio: crate::ui::radio_view::RadioSource,
    /// The background sounds with two on and the sleep timer.
    pub sounds: crate::ui::sounds_view::SoundsSource,
    /// Two other rooms, and a message heard.
    pub intercom: crate::ui::intercom_view::IntercomSource,
}

impl Samples {
    pub fn sources(&self) -> Sources<'_> {
        Sources {
            next: &self.next,
            weather: self.weather.clone(),
            weather_hero: Some(self.weather_hero.clone()),
            shopping: Some(&self.shopping),
            quotes: &self.quotes,
            cities: &self.cities,
            notes: &self.notes,
            sensors: &self.sensors,
            check: &self.check,
            playing: Some(&self.playing),
            people: &self.people,
            custom: &self.custom,
            picks: &[],
            radio: Some(&self.radio),
            sounds: Some(&self.sounds),
            intercom: Some(&self.intercom),
        }
    }
}

/// "14:02" and the local day of a time (the screen's clock), for [`widgets::pages`].
pub fn local(t: i64) -> (String, i64) {
    local_hm(t)
}

/// The screen's words of the widget in `l`.
pub fn words(l: &Locale) -> widgets::Words<'_> {
    widget_words(l)
}

/// The other cities as the widget's rows: the time there now, the name, the sky, the
/// temperature.
pub(super) fn city_rows_of(
    choices: &[crate::feeds::CityChoice],
    weather: &[crate::feeds::openmeteo::CityWeather],
    now: i64,
) -> Vec<CityRow> {
    weather
        .iter()
        .filter_map(|w| {
            let c = choices.iter().find(|c| c.id == w.id)?;
            let there = (now + w.utc_offset as i64).rem_euclid(86400);
            Some(CityRow {
                key: c.key(),
                name: c.name.clone(),
                time: format!("{:02}:{:02}", there / 3600, there % 3600 / 60),
                temp: format!("{}°", w.temp.round() as i64),
                cond: w.cond.clone(),
                at: w.at,
                fresh: 2 * crate::feeds::plan::OPENMETEO as i64,
                max_age: 24 * 3600,
            })
        })
        .collect()
}

/// The rows a search's hits will become (hit key → row; the name left to the hit), as the
/// widget writes them.
pub fn hit_rows(
    rows: &crate::feeds::SearchRows,
    w: &widgets::Words,
    now: i64,
) -> Vec<(String, WidgetRow)> {
    let mut out: Vec<(String, WidgetRow)> = rows
        .quotes
        .iter()
        .map(|q| {
            let t = Trend {
                value: q.price,
                decimals: q.decimals,
                unit: q.unit.clone(),
                prev: q.prev,
                pct: true,
                points: q.points.clone(),
                low: q.low,
                high: q.high,
                ..Default::default()
            };
            (q.key.clone(), widgets::trend_row(&t, w))
        })
        .collect();
    for (key, c) in &rows.cities {
        let there = (now + c.utc_offset as i64).rem_euclid(86400);
        out.push((
            key.clone(),
            WidgetRow {
                left: format!("{:02}:{:02}", there / 3600, there % 3600 / 60),
                right: format!("{}°", c.temp.round() as i64),
                note: c.cond.clone(),
                ..Default::default()
            },
        ));
    }
    out
}

/// The samples in the words of `l`.
pub fn samples(l: &Locale) -> Samples {
    let midnight = NOW - NOW % 86400;
    let mut events = demo_events(l);
    let ev = |start: i64, title: &str| crate::brain_link::Upcoming {
        start,
        end: start + 3600,
        all_day: false,
        title: title.into(),
        calendar: "calendar.demo0".into(),
    };
    events.push(ev(midnight + 19 * 3600 + 1800, l.sample("event_dinner")));
    events.push(ev(midnight + 86400 + 9 * 3600, l.sample("event_car")));
    let reminders = vec![(midnight + 18 * 3600, l.sample("reminder_text").to_string())];
    let hour = NOW - NOW % 3600;
    let weather = Weather::sample_week(DEMO_DATE)
        .with_sample_hours(hour)
        .with_sample_sun(NOW / 86400, NOW);
    let columns =
        crate::ui::weather::widget_columns(&weather, l, DEMO_DATE, NOW, &|t| local_hm(t).0);
    let weather_hero = crate::ui::weather::hero(&weather, l, DEMO_DATE, NOW, &local_hm);
    let items: Vec<(String, String)> = l
        .sample("shop_items")
        .split('|')
        .enumerate()
        .map(|(i, t)| (i.to_string(), t.to_string()))
        .collect();
    let shopping = vec![ShopList {
        entity: "todo.groceries".into(),
        name: l
            .sample("list_names")
            .split('|')
            .next()
            .unwrap_or("")
            .into(),
        items,
    }];
    let (ha, curves) = demo_ha(l);
    let sensors = ha
        .sensors
        .iter()
        .map(|s| {
            let c = curves.get(&s.id);
            Trend {
                key: s.id.clone(),
                name: s.name.clone(),
                value: s.value,
                decimals: s.decimals,
                unit: s.unit.clone(),
                prev: c.map(|c| c.first),
                pct: false,
                points: c.map(|c| c.points.clone()).unwrap_or_default(),
                low: c.map_or(s.value, |c| c.low.min(s.value)),
                high: c.map_or(s.value, |c| c.high.max(s.value)),
                at: NOW,
                fresh: i64::MAX / 4,
                max_age: i64::MAX / 4,
            }
        })
        .collect();
    let (choices, cities) = demo_cities();
    Samples {
        next: next::merge(&reminders, &events, NOW),
        weather: columns,
        weather_hero,
        shopping,
        quotes: demo_quotes(),
        cities: city_rows_of(&choices, &cities, NOW),
        notes: l
            .sample("notes_board")
            .split('|')
            .map(String::from)
            .collect(),
        sensors,
        check: ha.check,
        playing: ha.playing.unwrap_or_default(),
        people: ha.people,
        custom: {
            let (b, states, curves) = super::board_ui::demo_board(false);
            let v = crate::ui::board::view(
                &b.widgets[0],
                &states,
                &curves,
                &Default::default(),
                &crate::ui::board::BoardWords::from_locale(l),
                std::time::Instant::now(),
            );
            vec![widgets::CustomPage {
                n: 1,
                title: b.widgets[0].name.clone(),
                rows: super::board_ui::custom_rows(&v),
            }]
        },
        radio: crate::ui::radio_view::source(Some(&radio_status(l)), &radio_favourites(l), &|k| {
            l.text(k).to_string()
        }),
        sounds: {
            let s = sounds_status(true);
            let order =
                crate::ui::sounds_view::PadOrder::fresh(&s, crate::ui::sounds_view::places());
            crate::ui::sounds_view::source(&s, &order, &|k| l.text(k).to_string())
                .unwrap_or_default()
        },
        intercom: crate::ui::intercom_view::source(
            &intercom_home(l, 2, Some(true)),
            &|t| local_hm(t).0,
            &|k| l.text(k).to_string(),
        )
        .unwrap_or_default(),
    }
}

/// The intercom's widget with that many other rooms, and a message an hour ago (heard or not).
pub fn intercom_home(l: &Locale, rooms: usize, last: Option<bool>) -> crate::intercom::Home {
    let names: Vec<String> = l
        .sample("intercom_names")
        .split('|')
        .map(String::from)
        .collect();
    crate::intercom::Home {
        last: last.map(|heard| crate::intercom::LastMessage {
            // The longest name, where there are many.
            from: names[if rooms > 4 { 4 } else { 0 }].clone(),
            at: super::DEMO_NOW as i64 - 3_600,
            heard,
            voice: true,
        }),
        rooms: Some(names.into_iter().take(rooms).collect()),
    }
}

/// The background sounds in their default order: rain (70) and the fireplace (45) on with
/// the sleep timer at 42 minutes (`on`), or all off.
pub fn sounds_status(on: bool) -> crate::sounds::Status {
    let keys = crate::sounds::catalogue::FILE_KEYS
        .into_iter()
        .chain(["white-noise", "pink-noise"]);
    let sounds: Vec<crate::sounds::SoundStatus> = keys
        .map(|k| crate::sounds::SoundStatus {
            key: k.to_string(),
            on: on && matches!(k, "rain" | "fireplace"),
            level: match k {
                "rain" => 70,
                "fireplace" => 45,
                _ => 50,
            },
        })
        .collect();
    crate::sounds::Status {
        on: sounds.iter().filter(|x| x.on).count(),
        sounds,
        timer: on.then(|| std::time::Duration::from_secs(41 * 60 + 30)),
        timer_minutes: on.then_some(60),
    }
}

/// An invented station of the samples (no real broadcaster; addresses on radio.example).
fn station(n: u32, name: &str, tags: &[&str], codec: &str, bitrate: u32) -> Station {
    Station {
        uuid: format!("0a1b2c3d-0000-4000-8000-{n:012}"),
        name: name.into(),
        url: format!("https://radio.example/{n}"),
        codec: codec.into(),
        bitrate,
        tags: tags.iter().map(|t| t.to_string()).collect(),
        country: String::new(),
    }
}

/// The sample favourites, named in the locale (`[sample] radio_names`).
pub fn radio_favourites(l: &Locale) -> Vec<Station> {
    const TAGS: [(&[&str], &str, u32); 6] = [
        (&["jazz"], "MP3", 128),
        (&["lofi", "chillhop"], "AAC", 96),
        (&["classical"], "MP3", 192),
        (&["news"], "MP3", 64),
        (&["rock"], "MP3", 128),
        (&["pop"], "OGG", 160),
    ];
    l.sample("radio_names")
        .split('|')
        .zip(TAGS)
        .enumerate()
        .map(|(i, (name, (tags, codec, rate)))| station(i as u32 + 1, name, tags, codec, rate))
        .collect()
}

/// The news on air, from the language's source.
pub fn news_status(l: &Locale) -> Option<Status> {
    let source = crate::radio::news::source(None, &l.code)?;
    Some(Status {
        station: Station {
            name: source.name,
            url: source.url,
            ..Default::default()
        },
        state: PlayState::Playing,
        artist: String::new(),
        title: l.sample("news_title").into(),
        news: true,
        from: None,
    })
}

/// The stations' names made as long as Radio Browser's real ones get.
pub fn lengthen(stations: &mut [Station]) {
    for s in stations {
        s.name = format!("{} Internationalradio Around the Clock 320k", s.name);
    }
}

/// The first favourite on air with a title.
pub fn radio_status(l: &Locale) -> Status {
    Status {
        station: radio_favourites(l).remove(0),
        state: PlayState::Playing,
        artist: l.sample("radio_artist").into(),
        title: l.sample("radio_track").into(),
        news: false,
        from: None,
    }
}

/// A genre's list as Radio Browser would send it (the Stations page's sample): the first is
/// a favourite.
pub fn radio_list(l: &Locale) -> Vec<Station> {
    let mut v = vec![radio_favourites(l).remove(0)];
    v.extend([
        station(11, "Smooth Corner", &["jazz", "lounge"], "MP3", 192),
        station(12, "Blue Hour", &["jazz", "bebop"], "MP3", 128),
        station(13, "Swing Avenue", &["swing"], "AAC", 96),
        station(14, "Bossa Mare", &["bossa nova"], "MP3", 128),
        station(15, "Late Night Trio", &["jazz"], "MP3", 320),
        station(16, "Quiet Keys", &["jazz", "piano"], "OGG", 128),
    ]);
    v
}

/// What the sample camera sees: nobody's door, drawn here. A wall in the evening, a door with its
/// lamp, someone in a cap with a parcel.
pub fn doorstep(w: u32, h: u32) -> slint::SharedPixelBuffer<slint::Rgba8Pixel> {
    let inside = |x: f32, y: f32, (l, t, r, b): (f32, f32, f32, f32)| {
        (l..r).contains(&x) && (t..b).contains(&y)
    };
    let round = |x: f32, y: f32, cx: f32, cy: f32, rx: f32, ry: f32| {
        ((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2) < 1.0
    };
    let colour = |x: f32, y: f32| -> [f32; 3] {
        let person = 1.04;
        if inside(x, y, (0.86, 0.60, 1.20, 0.80)) {
            // The parcel, its tape down the middle.
            return if (x - person).abs() < 0.02 {
                [201.0, 178.0, 138.0]
            } else {
                [156.0, 112.0, 68.0]
            };
        }
        if y < 0.29 && round(x, y, person, 0.29, 0.085, 0.10)
            || inside(x, y, (person - 0.13, 0.27, person + 0.085, 0.295))
        {
            return [44.0, 74.0, 104.0];
        }
        if round(x, y, person, 0.32, 0.075, 0.10) {
            return [214.0, 170.0, 138.0];
        }
        if y > 0.42 && round(x, y, person, 0.75, 0.22, 0.34) {
            return [62.0, 100.0, 136.0];
        }
        if y > 0.88 {
            return [92.0, 88.0, 84.0];
        }
        if inside(x, y, (0.26, 0.10, 0.70, 0.88)) {
            if round(x, y, 0.64, 0.52, 0.018, 0.018) {
                return [214.0, 180.0, 104.0];
            }
            let panel =
                inside(x, y, (0.32, 0.17, 0.59, 0.45)) || inside(x, y, (0.32, 0.54, 0.59, 0.81));
            return if panel {
                [58.0, 86.0, 74.0]
            } else {
                [74.0, 108.0, 92.0]
            };
        }
        if round(x, y, 0.80, 0.16, 0.025, 0.045) {
            return [255.0, 232.0, 178.0];
        }
        // The wall, warmer near the lamp.
        let glow = (1.0 - ((x - 0.80).powi(2) + (y - 0.16).powi(2)).sqrt() / 0.9).max(0.0);
        [104.0 + 84.0 * glow, 96.0 + 66.0 * glow, 94.0 + 34.0 * glow]
    };
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for i in 0..(w * h) as usize {
        // Heights of the picture; four looks a pixel.
        let mut sum = [0.0f32; 3];
        for k in 0..4 {
            let x = (i as u32 % w) as f32 + 0.25 + 0.5 * (k % 2) as f32;
            let y = (i as u32 / w) as f32 + 0.25 + 0.5 * (k / 2) as f32;
            let c = colour(x / h as f32, y / h as f32);
            (0..3).for_each(|n| sum[n] += c[n] / 4.0);
        }
        out.extend([sum[0] as u8, sum[1] as u8, sum[2] as u8, 255]);
    }
    let size = (w as usize, h as usize);
    let radius = super::house_camera_ui::RADIUS * crate::ui::fit::scale();
    crate::ui::picture::reduce_rgba(&out, size, size, radius)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every kind has a sample page, in the locale's words.
    #[test]
    fn every_kind_has_a_sample() {
        for lang in ["en", "it"] {
            let l = locale::load_or_english(&locale::repo_locales(), lang).unwrap();
            let s = samples(&l);
            let w = words(&l);
            for k in widgets::Kind::ALL {
                let p = widgets::page(&s.sources(), k, &w, NOW, &local);
                assert!(p.is_some_and(|p| !p.rows.is_empty()), "{lang} {k:?}");
            }
        }
    }
}
