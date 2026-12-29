// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! One function for each kind of page: from what is known to what is drawn.

use super::*;

/// The items of `all` a page shows, in its order.
fn picked<T: Clone>(all: &[T], key: impl Fn(&T) -> &str, picks: Option<&Picks>) -> Vec<T> {
    match picks {
        None => all.to_vec(),
        Some(p) => p
            .items
            .iter()
            .filter_map(|i| all.iter().find(|x| key(x) == i.key).cloned())
            .collect(),
    }
}

/// One page, if it has something to say: of the kinds that repeat, the items of its picks,
/// under its picks' title.
pub fn page(
    s: &Sources,
    p: impl Into<Page>,
    w: &Words,
    now: i64,
    local: &dyn Fn(i64) -> (String, i64),
) -> Option<WidgetView> {
    let p: Page = p.into();
    if p.kind == Kind::Custom {
        return custom_page(s, p.n);
    }
    let picks = s.picks(p);
    let mut v = kind_page(s, p.kind, picks, w, now, local)?;
    v.n = p.n;
    if let Some(t) = picks.map(|x| &x.title).filter(|t| !t.is_empty()) {
        v.title = t.clone();
    }
    Some(v)
}

fn kind_page(
    s: &Sources,
    kind: Kind,
    picks: Option<&Picks>,
    w: &Words,
    now: i64,
    local: &dyn Fn(i64) -> (String, i64),
) -> Option<WidgetView> {
    let trends = |all: &[Trend]| picked(all, |t: &Trend| t.key.as_str(), picks);
    match kind {
        Kind::Next => next_page(s.next, w, now, local),
        Kind::Weather => weather_page(&s.weather, s.weather_hero.as_ref(), w),
        Kind::Shopping => s.shopping.and_then(|l| shopping_page(l, w)),
        Kind::Quotes => trend_page(Kind::Quotes, w.quotes, &trends(s.quotes), w, now, local),
        Kind::Sensors => trend_page(Kind::Sensors, w.sensors, &trends(s.sensors), w, now, local),
        Kind::Cities => cities_page(
            &picked(s.cities, |c: &CityRow| c.key.as_str(), picks),
            w,
            now,
            local,
        ),
        Kind::Notes => notes_page(s.notes, w),
        Kind::Check => check_page(s.check, w),
        Kind::Playing => s.playing.and_then(|p| playing_page(p, w)),
        Kind::Home => home_page(s.people, w),
        Kind::Custom => custom_page(s, 1),
        Kind::Radio => s.radio.and_then(|r| radio_page(r, w)),
        Kind::Sounds => s.sounds.map(sounds_page),
        Kind::Intercom => s.intercom.map(intercom_page),
    }
}

/// The intercom: the rooms (`rows`), the last message (`live`), one line.
fn intercom_page(s: &super::super::intercom_view::IntercomSource) -> WidgetView {
    WidgetView {
        kind: Kind::Intercom,
        n: 1,
        title: s.title.clone(),
        aside: String::new(),
        rows: s.rooms.clone(),
        columns: false,
        line: Some(s.line.clone()),
        window: s.window.clone(),
        hero: None,
        live: s.last.clone(),
    }
}

/// The background sounds: the pads (`rows`, `trend` 1 on), what is on (`live`), the line.
fn sounds_page(s: &super::super::sounds_view::SoundsSource) -> WidgetView {
    WidgetView {
        kind: Kind::Sounds,
        n: 1,
        title: s.title.clone(),
        aside: s.aside.clone(),
        rows: s.pads.clone(),
        columns: false,
        line: Some(s.line.clone()),
        window: String::new(),
        hero: None,
        live: s.live.clone(),
    }
}

/// The `note` of the one row of the radio's page that invites to choose a station (no
/// favourite yet, nothing on): a tap on the page opens the Stations page.
pub const RADIO_INVITE: &str = "invite";

/// The page is the radio's invitation ([`RADIO_INVITE`]).
pub fn invites(v: &WidgetView) -> bool {
    v.kind == Kind::Radio && v.live.is_none() && v.rows.len() == 1 && v.rows[0].note == RADIO_INVITE
}

/// The radio: while a station is on, the station with its controls (`live`) and the first
/// favourites as chips (`rows`, the one on air with `trend` 1); off, the favourites as rows
/// in windows. One line: the station on, else the first favourite. With neither, one row that
/// invites to choose a station ([`RADIO_INVITE`]), the same full and on one line.
fn radio_page(r: &super::super::radio_view::RadioSource, w: &Words) -> Option<WidgetView> {
    let Some(line) = r.live.clone().or_else(|| r.favourites.first().cloned()) else {
        let invite = WidgetRow {
            text: w.radio_invite.to_string(),
            right: w.radio_invite_text.to_string(),
            note: RADIO_INVITE.to_string(),
            ..Default::default()
        };
        return Some(WidgetView {
            kind: Kind::Radio,
            n: 1,
            title: w.radio.to_string(),
            aside: String::new(),
            rows: vec![invite.clone()],
            columns: false,
            line: Some(invite),
            window: String::new(),
            hero: None,
            live: None,
        });
    };
    let on = r.live.is_some();
    Some(WidgetView {
        kind: Kind::Radio,
        n: 1,
        title: w.radio.to_string(),
        aside: if on { r.aside.clone() } else { String::new() },
        rows: if on {
            r.favourites
                .iter()
                .take(super::super::radio_view::CHIPS)
                .cloned()
                .collect()
        } else {
            r.favourites.clone()
        },
        columns: false,
        line: Some(line),
        window: if on {
            String::new()
        } else {
            w.window.to_string()
        },
        hero: None,
        live: r.live.clone(),
    })
}

/// The custom widget of page `n` (the board's canvas `w<n>`) as a page of the turn, when it has
/// tiles.
fn custom_page(s: &Sources, n: u8) -> Option<WidgetView> {
    let c = s.custom.iter().find(|c| c.n == n)?;
    let first = c.rows.first()?.clone();
    Some(WidgetView {
        kind: Kind::Custom,
        n,
        title: c.title.clone(),
        aside: String::new(),
        rows: c.rows.clone(),
        columns: false,
        line: Some(first),
        window: String::new(),
        hero: None,
        live: None,
    })
}

/// Today's and tomorrow's reminders and events: the time on the left (all-day: "today"),
/// tomorrow's with "tomorrow" on the left and the time on the right.
fn next_page(
    items: &[NextItem],
    w: &Words,
    now: i64,
    local: &dyn Fn(i64) -> (String, i64),
) -> Option<WidgetView> {
    let today = local(now).1;
    let rows: Vec<WidgetRow> = items
        .iter()
        .filter_map(|i| {
            let (hm, day) = local(i.at);
            // An event that began before today (a running all-day one) is today's.
            let offset = (day - today).max(0);
            if offset > 1 {
                return None;
            }
            let (left, right) = match (offset, i.all_day) {
                (0, true) => (w.today.to_string(), String::new()),
                (0, false) => (hm, String::new()),
                (_, true) => (w.tomorrow.to_string(), String::new()),
                (_, false) => (w.tomorrow.to_string(), hm),
            };
            Some(WidgetRow {
                left,
                text: i.text.clone(),
                right,
                ..Default::default()
            })
        })
        .collect();
    let first = rows.first()?.clone();
    let line = (rows.len() > 1).then(|| WidgetRow {
        right: if first.right.is_empty() {
            format!("+{}", rows.len() - 1)
        } else {
            format!("{} · +{}", first.right, rows.len() - 1)
        },
        ..first
    });
    Some(WidgetView {
        kind: Kind::Next,
        n: 1,
        title: w.next.to_string(),
        aside: String::new(),
        rows,
        columns: false,
        line,
        window: String::new(),
        hero: None,
        live: None,
    })
}

/// The big block (now or tomorrow) and, under it, the next hours (or days) as columns.
fn weather_page(
    columns: &[WidgetRow],
    hero: Option<&super::super::weather::WeatherHero>,
    w: &Words,
) -> Option<WidgetView> {
    if columns.is_empty() && hero.is_none() {
        return None;
    }
    Some(WidgetView {
        kind: Kind::Weather,
        n: 1,
        title: w.weather.to_string(),
        aside: String::new(),
        rows: columns.iter().take(5).cloned().collect(),
        columns: true,
        line: None,
        window: String::new(),
        hero: hero.cloned(),
        live: None,
    })
}

/// "4 to buy" in the header, one item per row; in one row: the first items on one line.
fn shopping_page(lists: &[ShopList], w: &Words) -> Option<WidgetView> {
    let n = lists::count(lists);
    if n == 0 {
        return None;
    }
    let count = w.to_buy.replace("{n}", &n.to_string());
    let rows = lists::first_texts(lists, 6)
        .into_iter()
        .map(|t| WidgetRow {
            text: t.to_string(),
            ..Default::default()
        })
        .collect();
    let more = if n > 3 { " …" } else { "" };
    Some(WidgetView {
        kind: Kind::Shopping,
        n: 1,
        title: w.shopping.to_string(),
        aside: count.clone(),
        rows,
        columns: false,
        line: Some(WidgetRow {
            text: format!("{}{more}", lists::first_texts(lists, 3).join(" · ")),
            right: count,
            ..Default::default()
        }),
        window: String::new(),
        hero: None,
        live: None,
    })
}

/// Other cities: the time there on the left, the name, the sky, the temperature.
fn cities_page(
    cities: &[CityRow],
    w: &Words,
    now: i64,
    local: &dyn Fn(i64) -> (String, i64),
) -> Option<WidgetView> {
    let shown: Vec<&CityRow> = cities.iter().filter(|c| now - c.at <= c.max_age).collect();
    shown.first()?;
    let rows: Vec<WidgetRow> = shown
        .iter()
        .map(|c| WidgetRow {
            left: c.time.clone(),
            text: c.name.clone(),
            right: c.temp.clone(),
            note: c.cond.clone(),
            ..Default::default()
        })
        .collect();
    Some(WidgetView {
        kind: Kind::Cities,
        n: 1,
        title: w.cities.to_string(),
        aside: data_from(shown.iter().map(|c| (c.at, c.fresh)), w, now, local),
        line: None,
        rows,
        columns: false,
        window: w.window.to_string(),
        hero: None,
        live: None,
    })
}

/// The board: a note per row; in one row the first and how many more.
fn notes_page(notes: &[String], w: &Words) -> Option<WidgetView> {
    let first = notes.first()?;
    let rows = notes
        .iter()
        .map(|t| WidgetRow {
            text: t.clone(),
            ..Default::default()
        })
        .collect();
    Some(WidgetView {
        kind: Kind::Notes,
        n: 1,
        title: w.notes.to_string(),
        aside: String::new(),
        rows,
        columns: false,
        line: Some(WidgetRow {
            text: first.clone(),
            right: if notes.len() > 1 {
                format!("+{}", notes.len() - 1)
            } else {
                String::new()
            },
            ..Default::default()
        }),
        window: w.window.to_string(),
        hero: None,
        live: None,
    })
}

/// Openings first, then batteries from the emptiest.
fn check_sorted(items: &[CheckRow]) -> Vec<&CheckRow> {
    let mut sorted: Vec<&CheckRow> = items.iter().collect();
    sorted.sort_by_key(|c| (c.battery.is_some(), c.battery.unwrap_or(0)));
    sorted
}

/// The To check page: (name, "open") of the openings, (name, "12 %") of the batteries.
#[allow(clippy::type_complexity)]
pub fn check_lists(
    items: &[CheckRow],
    open: &str,
) -> (Vec<(String, String)>, Vec<(String, String)>) {
    let (batteries, openings): (Vec<_>, Vec<_>) = check_sorted(items)
        .into_iter()
        .partition(|c| c.battery.is_some());
    (
        openings
            .iter()
            .map(|c| (c.name.clone(), open.to_string()))
            .collect(),
        batteries
            .iter()
            .map(|c| (c.name.clone(), format!("{} %", c.battery.unwrap_or(0))))
            .collect(),
    )
}

/// What to check, a row each; in one row how many of each kind there are (only the kinds with
/// some, each number with what it counts), or the thing itself when it is only one.
pub(super) fn check_page(items: &[CheckRow], w: &Words) -> Option<WidgetView> {
    if items.is_empty() {
        return None;
    }
    let rows: Vec<WidgetRow> = check_sorted(items)
        .iter()
        .map(|c| WidgetRow {
            text: c.name.clone(),
            right: match c.battery {
                Some(p) => w.battery.replace("{p}", &p.to_string()),
                None => w.open.to_string(),
            },
            ..Default::default()
        })
        .collect();
    let open = items.iter().filter(|c| c.battery.is_none()).count();
    let batteries = items.len() - open;
    let line = if let [only] = &rows[..] {
        only.clone()
    } else {
        let counts: Vec<String> = [(w.openings, open), (w.batteries, batteries)]
            .iter()
            .filter(|(_, n)| *n > 0)
            .map(|(what, n)| format!("{what}: {n}"))
            .collect();
        WidgetRow {
            text: counts.join(" · "),
            ..Default::default()
        }
    };
    Some(WidgetView {
        kind: Kind::Check,
        n: 1,
        title: w.check.to_string(),
        aside: String::new(),
        line: Some(line),
        rows,
        columns: false,
        window: w.window.to_string(),
        hero: None,
        live: None,
    })
}

/// The title, the artist; the player in the header.
fn playing_page(p: &Playing, w: &Words) -> Option<WidgetView> {
    if p.title.trim().is_empty() {
        return None;
    }
    let mut rows = vec![WidgetRow {
        text: p.title.clone(),
        ..Default::default()
    }];
    if !p.artist.trim().is_empty() {
        rows.push(WidgetRow {
            text: p.artist.clone(),
            ..Default::default()
        });
    }
    let line = WidgetRow {
        text: if p.artist.trim().is_empty() {
            p.title.clone()
        } else {
            format!("{} · {}", p.title, p.artist)
        },
        ..Default::default()
    };
    Some(WidgetView {
        kind: Kind::Playing,
        n: 1,
        title: w.playing.to_string(),
        aside: p.player.clone(),
        rows,
        columns: false,
        line: Some(line),
        window: String::new(),
        hero: None,
        live: None,
    })
}

/// Who is home: a name per row and where.
fn home_page(people: &[Person], w: &Words) -> Option<WidgetView> {
    if people.is_empty() {
        return None;
    }
    let place = |p: &Place| match p {
        Place::Home => w.at_home.to_string(),
        Place::Away => w.away.to_string(),
        Place::Zone(z) => z.clone(),
    };
    let rows: Vec<WidgetRow> = people
        .iter()
        .map(|p| WidgetRow {
            text: p.name.clone(),
            right: place(&p.place),
            ..Default::default()
        })
        .collect();
    let home: Vec<&str> = people
        .iter()
        .filter(|p| p.place == Place::Home)
        .map(|p| p.name.as_str())
        .collect();
    Some(WidgetView {
        kind: Kind::Home,
        n: 1,
        title: w.home.to_string(),
        aside: String::new(),
        line: Some(WidgetRow {
            text: if home.is_empty() {
                people
                    .iter()
                    .map(|p| p.name.as_str())
                    .collect::<Vec<_>>()
                    .join(" · ")
            } else {
                home.join(" · ")
            },
            right: if home.is_empty() {
                w.away.to_string()
            } else {
                w.at_home.to_string()
            },
            ..Default::default()
        }),
        rows,
        columns: false,
        window: w.window.to_string(),
        hero: None,
        live: None,
    })
}
