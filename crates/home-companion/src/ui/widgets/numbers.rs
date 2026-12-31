// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Numbers and curves as the widget writes them, and the pages made of them.

use super::*;

/// A number with a curve: a stock, a coin, a sensor.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Trend {
    /// What it is chosen by (a market's "yahoo:AAPL", a sensor's entity id).
    pub key: String,
    pub name: String,
    pub value: f64,
    /// Digits after the separator.
    pub decimals: u8,
    /// A currency code ("USD") or a unit ("°C"); "" none.
    pub unit: String,
    /// What the change is against (yesterday's close, 24 hours ago); None: no change.
    pub prev: Option<f64>,
    /// The change in percent (markets) or in the value's unit (sensors).
    pub pct: bool,
    /// The last hours, at most [`CURVE_POINTS`] (empty: no curve), and their true low and high.
    pub points: Vec<f32>,
    pub low: f64,
    pub high: f64,
    /// When the value was read (unix seconds).
    pub at: i64,
    /// Older than this (seconds) the header says when it is from; older than `max_age` the row
    /// is not shown.
    pub fresh: i64,
    pub max_age: i64,
}

/// A number in the screen's words: `decimals` digits, the thousands grouped.
pub fn format_number(v: f64, decimals: u8, w: &Words) -> String {
    format_number_sep(v, decimals, w.decimal, w.group)
}

/// [`format_number`] with the separators given (the board's tiles have no [`Words`]).
pub fn format_number_sep(v: f64, decimals: u8, decimal: char, group: char) -> String {
    // Never a string of a hundred digits: past a trillion (or not a number) a dash.
    if !v.is_finite() || v.abs() >= 1e15 {
        return "—".into();
    }
    let s = format!("{:.*}", decimals.min(6) as usize, v.abs());
    let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
    let mut grouped = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push(group);
        }
        grouped.push(c);
    }
    let neg = v < 0.0 && s.chars().any(|c| c.is_ascii_digit() && c != '0');
    let mut out = String::new();
    if neg {
        out.push('−');
    }
    out.push_str(&grouped);
    if !frac.is_empty() {
        out.push(decimal);
        out.push_str(frac);
    }
    out
}

/// A currency's sign where it has a common one, else the code; a unit as it is.
pub fn unit_sign(unit: &str) -> &str {
    match unit {
        "USD" | "usd" => "$",
        "EUR" | "eur" => "€",
        "GBP" | "gbp" => "£",
        "JPY" | "jpy" => "¥",
        _ => unit,
    }
}

/// The value with its unit: "189.20 $", "21.5 °C", "45 %".
pub fn value_text(t: &Trend, w: &Words) -> String {
    let v = format_number(t.value, t.decimals, w);
    match unit_sign(&t.unit) {
        "" => v,
        u => format!("{v} {u}"),
    }
}

/// The change against `prev`: ("▲ 1.2%", +1); ("", 0) without one. Under half a tenth it is
/// no change ("0.0%", 0).
pub fn change_text(t: &Trend, w: &Words) -> (String, i8) {
    let Some(prev) = t.prev.filter(|p| p.is_finite()) else {
        return (String::new(), 0);
    };
    let (d, decimals, suffix) = if t.pct {
        if prev == 0.0 {
            return (String::new(), 0);
        }
        ((t.value - prev) / prev.abs() * 100.0, 1u8, "%")
    } else {
        (t.value - prev, t.decimals.min(2), "")
    };
    let step = 0.5 * 10f64.powi(-(decimals as i32));
    if !d.is_finite() {
        return (String::new(), 0);
    }
    if d.abs() < step {
        return (format!("{}{suffix}", format_number(0.0, decimals, w)), 0);
    }
    let (arrow, trend) = if d > 0.0 { ("▲", 1) } else { ("▼", -1) };
    (
        format!("{arrow} {}{suffix}", format_number(d.abs(), decimals, w)),
        trend,
    )
}

/// Points between 0 and 1 (the lowest at 0); a flat line in the middle.
pub fn normalise(points: &[f32]) -> Vec<f32> {
    let pts: Vec<f32> = points.iter().copied().filter(|p| p.is_finite()).collect();
    if pts.len() < 2 {
        return Vec::new();
    }
    let lo = pts.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = pts.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    if hi - lo <= f32::EPSILON * hi.abs().max(1.0) {
        return vec![0.5; pts.len()];
    }
    pts.iter().map(|p| (p - lo) / (hi - lo)).collect()
}

/// At most `n` points from many: the mean of each bucket, gaps (NaN, ∞) left out; a bucket
/// with no point is skipped.
pub fn downsample(points: &[f64], n: usize) -> Vec<f32> {
    if n == 0 || points.is_empty() {
        return Vec::new();
    }
    let len = points.len();
    let buckets = n.min(len);
    let mut out = Vec::with_capacity(buckets);
    for b in 0..buckets {
        let (from, to) = (b * len / buckets, (b + 1) * len / buckets);
        let good: Vec<f64> = points[from..to]
            .iter()
            .copied()
            .filter(|p| p.is_finite())
            .collect();
        if !good.is_empty() {
            out.push((good.iter().sum::<f64>() / good.len() as f64) as f32);
        }
    }
    out
}

/// A curve as SVG path commands in the screen's 160 x 32 box (2 px off the top and bottom for
/// the stroke); "" without one.
pub fn curve_path(points: &[f32]) -> String {
    curve_path_in(points, 160.0, 32.0)
}

/// A curve in a `w` x `h` box, 2 px off its top and bottom.
pub fn curve_path_in(points: &[f32], w: f32, h: f32) -> String {
    if points.len() < 2 {
        return String::new();
    }
    let last = (points.len() - 1) as f32;
    let mut out = String::new();
    for (i, p) in points.iter().enumerate() {
        let x = i as f32 / last * w;
        let y = 2.0 + (1.0 - p.clamp(0.0, 1.0)) * (h - 4.0);
        out.push_str(&format!(
            "{}{x:.1} {y:.1}",
            if i == 0 { "M " } else { " L " }
        ));
    }
    out
}

/// A card of the markets' or the sensors' page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrendCard {
    pub name: String,
    /// "data from 14:02" when old, else `detail` as given (a symbol, a unit).
    pub detail: String,
    pub value: String,
    pub change: String,
    pub trend: i8,
    pub curve: Vec<f32>,
    /// "max 190.10", "min 186.20" ("" without a curve).
    pub high: String,
    pub low: String,
}

/// The cards of the markets' or the sensors' page: every item with a value not too old, in
/// order. `details` gives each item's second line (its symbol); `high`/`low` are "max {v}" and
/// "min {v}".
pub fn trend_cards(
    items: &[Trend],
    details: &dyn Fn(&Trend) -> String,
    w: &Words,
    high: &str,
    low: &str,
    now: i64,
    local: &dyn Fn(i64) -> (String, i64),
) -> Vec<TrendCard> {
    items
        .iter()
        .filter(|t| t.value.is_finite() && now - t.at <= t.max_age)
        .map(|t| {
            let row = trend_row(t, w);
            let num = |v: f64| {
                let v = format_number(v, t.decimals, w);
                match unit_sign(&t.unit) {
                    "" => v,
                    u => format!("{v} {u}"),
                }
            };
            let curve = !row.curve.is_empty();
            TrendCard {
                name: t.name.clone(),
                detail: if now - t.at > t.fresh {
                    w.data_from.replace("{t}", &local(t.at).0)
                } else {
                    details(t)
                },
                value: row.right,
                change: row.change,
                trend: row.trend,
                curve: row.curve,
                high: if curve {
                    high.replace("{v}", &num(t.high))
                } else {
                    String::new()
                },
                low: if curve {
                    low.replace("{v}", &num(t.low))
                } else {
                    String::new()
                },
            }
        })
        .collect()
}

/// One row of a number with a curve.
pub fn trend_row(t: &Trend, w: &Words) -> WidgetRow {
    let (change, trend) = change_text(t, w);
    WidgetRow {
        text: t.name.clone(),
        right: value_text(t, w),
        change,
        trend,
        curve: normalise(&t.points),
        ..Default::default()
    }
}

/// The markets or the sensors: one row each (name, curve, value, change); rows older than their
/// `max_age` left out; "data from 14:02" when one shown is older than its `fresh`. One slot:
/// the first row without the curve.
pub(super) fn trend_page(
    kind: Kind,
    title: &str,
    items: &[Trend],
    w: &Words,
    now: i64,
    local: &dyn Fn(i64) -> (String, i64),
) -> Option<WidgetView> {
    let shown: Vec<&Trend> = items
        .iter()
        .filter(|t| t.value.is_finite() && now - t.at <= t.max_age)
        .collect();
    let first = shown.first()?;
    let rows: Vec<WidgetRow> = shown.iter().map(|t| trend_row(t, w)).collect();
    Some(WidgetView {
        kind,
        n: 1,
        title: title.to_string(),
        aside: data_from(shown.iter().map(|t| (t.at, t.fresh)), w, now, local),
        line: Some(WidgetRow {
            curve: Vec::new(),
            ..trend_row(first, w)
        }),
        rows,
        columns: false,
        window: w.window.to_string(),
        hero: None,
        live: None,
    })
}
