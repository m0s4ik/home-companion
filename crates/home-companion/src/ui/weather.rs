// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The weather as the home screen writes it (the date line of companion.slint):
//! icon from the condition, temperatures with the language's decimal separator, the condition
//! in words.

use locale::Locale;

use crate::ha::weather::{Sun, Weather, condition_icon};

/// What the weather box shows, ready for the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeatherText {
    /// MDI path data.
    pub icon: &'static str,
    /// "Cloudy" / "Nuvoloso".
    pub condition: String,
    /// "13.7°C" / "13,7°C".
    pub temperature: String,
    /// "14°": the home's date line (rounded, no unit).
    pub rounded: String,
    /// "15°" (empty without today's forecast).
    pub high: String,
    pub low: String,
}

/// One decimal when there is one ("13.7", "14"), with `sep` as the decimal separator.
pub fn number(v: f64, sep: &str) -> String {
    let r = (v * 10.0).round() / 10.0;
    // No "-0".
    let r = if r == 0.0 { 0.0 } else { r };
    let s = if r.fract() == 0.0 {
        format!("{r:.0}")
    } else {
        format!("{r:.1}")
    };
    s.replace('.', sep)
}

/// The locale's key for a condition's words.
fn condition_key(condition: &str) -> String {
    format!("weather_{}", condition.replace('-', "_"))
}

pub fn text(w: &Weather, l: &Locale) -> WeatherText {
    let sep = match l.text("decimal_separator") {
        "decimal_separator" => ".",
        s => s,
    };
    let key = condition_key(&w.condition);
    let condition = match l.text(&key) {
        k if k == key => l.text("weather_exceptional").to_string(),
        s => s.to_string(),
    };
    let whole = |v: Option<f64>| v.map_or(String::new(), |v| format!("{}°", v.round() as i64));
    let (high, low) = match &w.today {
        Some(d) => (whole(d.high), whole(d.low)),
        None => (String::new(), String::new()),
    };
    WeatherText {
        icon: condition_icon(&w.condition),
        condition,
        temperature: format!("{}{}", number(w.temperature, sep), w.unit),
        rounded: format!("{}°", w.temperature.round() as i64),
        high,
        low,
    }
}

/// Another city's page (feeds/): the cities' names (its chips), the one shown, its weather as
/// the weather page shows it, the condition's line with the time there, the source's credit.
pub struct CityView<'a> {
    pub title: &'a str,
    pub names: &'a [String],
    pub index: usize,
    pub text: &'a WeatherText,
    pub condition: &'a str,
    pub rows: &'a [ForecastRow],
    pub footer: &'a str,
}

/// A line of the weather page's forecast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForecastRow {
    /// "Today", "Tomorrow", "Wednesday 11".
    pub day: String,
    /// Home Assistant's condition (the icon is drawn from it).
    pub kind: String,
    pub condition: String,
    pub high: String,
    pub low: String,
    /// "60%" or "2.5 mm"; empty when dry or unknown.
    pub rain: String,
}

/// "2026-11-08" → (days since the epoch, day of month).
fn parse_date(date: &str) -> Option<(i64, i64)> {
    let mut p = date.get(..10)?.split('-');
    let (y, m, d): (i64, i64, i64) = (
        p.next()?.parse().ok()?,
        p.next()?.parse().ok()?,
        p.next()?.parse().ok()?,
    );
    ((1..=12).contains(&m) && (1..=31).contains(&d))
        .then(|| (crate::logger::days_from_civil(y, m, d), d))
}

/// "LUNEDÌ" → "Lunedì".
fn title_case(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| {
            f.to_uppercase()
                .chain(c.flat_map(char::to_lowercase))
                .collect()
        })
        .unwrap_or_default()
}

fn day_label(date: &str, today: &str, l: &Locale) -> String {
    let (Some((n, dom)), Some((t, _))) = (parse_date(date), parse_date(today)) else {
        return date.to_string();
    };
    match n - t {
        0 => l.text("weather_today").to_string(),
        1 => l.text("weather_tomorrow").to_string(),
        _ => {
            // 1970-01-01 was a Thursday; `days` starts from Sunday.
            let wd = (n + 4).rem_euclid(7) as usize;
            let name = l.days.get(wd).map(|d| title_case(d)).unwrap_or_default();
            format!("{name} {dom}")
        }
    }
}

/// The daily forecast for the weather page: today (when Home Assistant has it) and the days
/// after, at most `max` rows. `today` is the local date, "2026-11-08".
pub fn forecast_rows(w: &Weather, l: &Locale, today: &str, max: usize) -> Vec<ForecastRow> {
    let sep = match l.text("decimal_separator") {
        "decimal_separator" => ".",
        s => s,
    };
    w.today
        .iter()
        .chain(&w.next_days)
        .take(max)
        .map(|d| {
            let whole =
                |v: Option<f64>| v.map_or(String::new(), |v| format!("{}°", v.round() as i64));
            let rain = match (d.precipitation_probability, d.precipitation) {
                (Some(p), _) if p >= 1.0 => format!("{}%", p.round() as i64),
                (_, Some(mm)) if mm > 0.0 => format!("{} mm", number(mm, sep)),
                _ => String::new(),
            };
            let key = condition_key(&d.condition);
            ForecastRow {
                day: day_label(&d.date, today, l),
                kind: d.condition.clone(),
                condition: match l.text(&key) {
                    k if k == key => l.text("weather_exceptional").to_string(),
                    s => s.to_string(),
                },
                high: whole(d.high),
                low: whole(d.low),
                rain,
            }
        })
        .collect()
}

/// "Mer 11": a day's short name (the locale's first three letters) and its day of the month.
fn short_day(date: &str, l: &Locale) -> String {
    let Some((n, dom)) = parse_date(date) else {
        return date.to_string();
    };
    let wd = (n + 4).rem_euclid(7) as usize;
    let name: String = l
        .days
        .get(wd)
        .map(|d| title_case(d).chars().take(3).collect())
        .unwrap_or_default();
    format!("{name} {dom}")
}

/// The home widget's weather columns (widgets.rs: `left` the hour or the day, `note` the
/// condition, `text` the temperature): the next four hours from the one going on (`now`,
/// seconds since the epoch; `hm` writes a time "15:00"); without an hourly forecast the days
/// after `today` ("2026-11-08"), at most four, with their high.
pub fn widget_columns(
    w: &Weather,
    l: &Locale,
    today: &str,
    now: i64,
    hm: &dyn Fn(i64) -> String,
) -> Vec<super::widgets::WidgetRow> {
    use super::widgets::WidgetRow;
    let hours: Vec<WidgetRow> = w
        .hours
        .iter()
        .filter(|h| h.at + 3600 > now)
        .filter_map(|h| {
            Some(WidgetRow {
                left: hm(h.at),
                text: format!("{}°", h.temperature?.round() as i64),
                note: h.condition.clone(),
                ..Default::default()
            })
        })
        .take(4)
        .collect();
    if hours.len() >= 2 {
        return hours;
    }
    w.today
        .iter()
        .chain(&w.next_days)
        .filter(|d| d.date.as_str() > today)
        .filter_map(|d| {
            Some(WidgetRow {
                left: short_day(&d.date, l),
                text: format!("{}°", d.high?.round() as i64),
                note: d.condition.clone(),
                ..Default::default()
            })
        })
        .take(4)
        .collect()
}

/// The widget's big block: what the weather does next, in words, now or tomorrow's once the
/// evening has come. The temperature now is already on the date's line above the widget, so
/// the block leads with a sentence and keeps the numbers small.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WeatherHero {
    /// Tomorrow's forecast (else now).
    pub tomorrow: bool,
    /// "Nuvoloso, pioggia dalle 17:00", "Domani pioggia".
    pub label: String,
    /// Home Assistant's condition (the big icon).
    pub kind: String,
    /// The temperature now or tomorrow's high ("14°"; the panel's data, the screen does not draw it).
    pub temp: String,
    /// Under the sentence, small: "Oggi tra 8° e 15°", "Tra 9° e 12°"; empty when unknown.
    pub range: String,
}

/// The sun's times are trusted for the day and the evening only when both are in the next day
/// and a half (else: polar day or night, or old data).
const SUN_HORIZON: i64 = 36 * 3600;

/// Minutes of "15:30".
fn minutes(hm: &str) -> Option<u32> {
    let (h, m) = hm.split_once(':')?;
    Some(h.parse::<u32>().ok()? * 60 + m.parse::<u32>().ok()?)
}

/// It is evening: the sun has set today (the next sunrise is on a later local day). Without
/// usable sun data (no `sun.sun`, polar day or night, old times) evening is from 18:00. After
/// midnight it is a new day: "now" again. `local` writes a time as ("15:30", local day number).
pub fn evening(sun: Option<&Sun>, now: i64, local: &dyn Fn(i64) -> (String, i64)) -> bool {
    let (hm, today) = local(now);
    if let Some(s) = sun
        && let (Some(rise), Some(set)) = (s.next_rising, s.next_setting)
        && (now - 300..=now + SUN_HORIZON).contains(&rise)
        && (now - 300..=now + SUN_HORIZON).contains(&set)
    {
        return !s.up && local(rise).1 > today;
    }
    minutes(&hm).is_some_and(|m| m >= 18 * 60)
}

/// Rain, snow, hail and storms: the weather one plans for.
fn wet(condition: &str) -> bool {
    matches!(
        condition,
        "rainy" | "pouring" | "snowy" | "snowy-rainy" | "hail" | "lightning" | "lightning-rainy"
    )
}

/// How long ahead the sentence looks for a change in the hourly forecast.
const CHANGE_AHEAD: i64 = 8 * 3600;

/// The widget's big block. During the day: the condition now in words and, when the hourly
/// forecast turns from dry to wet or back in the next hours, from when ("Nuvoloso, pioggia dalle
/// 17:00"), with today's range under it. In the evening ([`evening`]), when the daily forecast
/// has tomorrow with its high: tomorrow's condition ("Domani pioggia") and its range. `today` is
/// the local date ("2026-11-08"), `now` seconds since the epoch, `local` writes a time as
/// ("15:30", local day number).
pub fn hero(
    w: &Weather,
    l: &Locale,
    today: &str,
    now: i64,
    local: &dyn Fn(i64) -> (String, i64),
) -> WeatherHero {
    let whole = |v: f64| format!("{}°", v.round() as i64);
    let words = |c: &str| {
        let key = condition_key(c);
        match l.text(&key) {
            k if k == key => l.text("weather_exceptional").to_string(),
            s => s.to_string(),
        }
    };
    // The condition inside a sentence: lower case, except where the language says not to
    // (German nouns).
    let inner = |c: &str| {
        let s = words(c);
        if l.text("weather_lowercase") == "no" {
            return s;
        }
        let mut it = s.chars();
        it.next()
            .map(|f| f.to_lowercase().chain(it).collect())
            .unwrap_or_default()
    };
    let range = |key: &str, low: Option<f64>, high: Option<f64>| match (low, high) {
        (Some(lo), Some(hi)) => l
            .text(key)
            .replace("{low}", &whole(lo))
            .replace("{high}", &whole(hi)),
        (None, Some(hi)) => l.text("weather_high").replace("{t}", &whole(hi)),
        (Some(lo), None) => l.text("weather_low").replace("{t}", &whole(lo)),
        (None, None) => String::new(),
    };
    let next_day = parse_date(today).map(|(d, _)| d + 1);
    let tomorrow = evening(w.sun.as_ref(), now, local)
        .then(|| {
            w.today
                .iter()
                .chain(&w.next_days)
                .find(|d| parse_date(&d.date).map(|(n, _)| n) == next_day && d.high.is_some())
        })
        .flatten();
    if let Some(d) = tomorrow {
        return WeatherHero {
            tomorrow: true,
            label: l
                .text("weather_tomorrow_is")
                .replace("{next}", &inner(&d.condition)),
            kind: d.condition.clone(),
            temp: d.high.map(whole).unwrap_or_default(),
            range: range("weather_range", d.low, d.high),
        };
    }
    let change = w
        .hours
        .iter()
        .filter(|h| h.at > now && h.at <= now + CHANGE_AHEAD)
        .find(|h| wet(&h.condition) != wet(&w.condition));
    let label = match change {
        Some(h) => l
            .text("weather_then")
            .replace("{now}", &words(&w.condition))
            .replace("{next}", &inner(&h.condition))
            .replace("{time}", &local(h.at).0),
        None => words(&w.condition),
    };
    let day = w.today.as_ref();
    WeatherHero {
        tomorrow: false,
        label,
        kind: w.condition.clone(),
        temp: whole(w.temperature),
        range: range(
            "weather_today_range",
            day.and_then(|d| d.low),
            day.and_then(|d| d.high),
        ),
    }
}

#[cfg(test)]
mod tests;
