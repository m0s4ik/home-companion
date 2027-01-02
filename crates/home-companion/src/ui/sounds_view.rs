// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The background sounds (crate::sounds) as the screen draws them, pure: the widget's page
//! ([`places`] sounds as pads), the Sounds page (all of them, each with its level, the sleep
//! timer, All off). The screen's side is ui/screen/sounds_ui.rs.
//!
//! The pads never move under the finger: a tap lights or puts out a pad where it is. The ones
//! on go first only when the pads come on screen anew ([`PadOrder::fresh`]); while they are
//! seen the order stands still ([`PadOrder::hold`]).

use std::time::Duration;

use super::widgets::WidgetRow;
use crate::sounds::Status;

/// Sounds on the widget.
pub const PADS: usize = 6;
/// The same in the small layout's column (widget-sounding.slint): room for every sound that can be on.
pub const PADS_SMALL: usize = 4;
const _: () = assert!(PADS_SMALL >= crate::sounds::MAX_ON);

/// How many pads the widget has as it is drawn now.
pub fn places() -> usize {
    if super::fit::small_now() {
        PADS_SMALL
    } else {
        PADS
    }
}

/// The Sounds page's sleep timer, in minutes (a tap on the one lit cancels it).
pub const TIMER_CHOICES: [u32; 3] = [30, 60, 90];

/// Which sounds the widget's pads are, and in which order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PadOrder {
    /// The pads' keys, at most as many as the widget has room for ([`places`]).
    pads: Vec<String>,
    /// The user's order (changed from the browser) they were chosen from.
    user: Vec<String>,
}

impl PadOrder {
    /// Chosen anew: the sounds on first (each can be turned off from the home), then the
    /// others, both in the user's order.
    pub fn fresh(s: &Status, places: usize) -> PadOrder {
        let on = s.sounds.iter().filter(|x| x.on);
        let off = s.sounds.iter().filter(|x| !x.on);
        PadOrder {
            pads: on.chain(off).take(places).map(|x| x.key.clone()).collect(),
            user: s.sounds.iter().map(|x| x.key.clone()).collect(),
        }
    }

    /// The order with a new status while the pads are seen: this one, whatever went on or off
    /// among them. Chosen anew only when the sounds or the user's order changed, when a sound
    /// is on that has no pad (turned on by voice, from the Sounds page): it must be there,
    /// or when the widget has another number of pads (the layout changed).
    pub fn hold(&self, s: &Status, places: usize) -> PadOrder {
        let same = self.user.iter().eq(s.sounds.iter().map(|x| &x.key));
        let all_there = s
            .sounds
            .iter()
            .filter(|x| x.on)
            .all(|x| self.pads.contains(&x.key));
        let room = self.pads.len() == places.min(s.sounds.len());
        if same && all_there && room {
            self.clone()
        } else {
            PadOrder::fresh(s, places)
        }
    }
}

/// The words of a sound ("summer-night" → `sound_summer_night`).
pub fn name_key(key: &str) -> String {
    format!("sound_{}", key.replace('-', "_"))
}

/// The sleep timer's whole minutes left, rounded up (what the screen counts by).
pub fn minutes_left(left: Duration) -> u64 {
    left.as_secs().div_ceil(60)
}

/// The names of the sounds on, in the user's order: "Rain, Fireplace".
fn names_on(s: &Status, t: &dyn Fn(&str) -> String) -> String {
    s.sounds
        .iter()
        .filter(|x| x.on)
        .map(|x| t(&name_key(&x.key)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// "2 on · off in 42 min", "2 on", or `none` with nothing on.
fn summary(s: &Status, none: &str, t: &dyn Fn(&str) -> String) -> String {
    if s.on == 0 {
        return none.to_string();
    }
    let on = t("sounds_on").replace("{n}", &s.on.to_string());
    match s.timer {
        Some(left) => format!(
            "{on} · {}",
            t("sounds_off_in").replace("{n}", &minutes_left(left).to_string())
        ),
        None => on,
    }
}

/// What the widget's Sounds page is made of.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SoundsSource {
    pub title: String,
    /// The pads, in their [`PadOrder`]: `key`, `text` the name, `trend` 1 when on.
    pub pads: Vec<WidgetRow>,
    /// The header's right side: "2 on · off in 42 min", or how to start with nothing on.
    pub aside: String,
    /// While something is on: `text` the names on, `right` the timer's minutes left
    /// ("42 min", "" no timer). None with nothing on.
    pub live: Option<WidgetRow>,
    /// One line: the names on (or the title), and "2 on · off in 42 min" or "Off".
    pub line: WidgetRow,
}

/// The widget's page from the sounds' status, its pads in `order` (None: no sound there, e.g.
/// before the first status).
pub fn source(s: &Status, order: &PadOrder, t: &dyn Fn(&str) -> String) -> Option<SoundsSource> {
    if s.sounds.is_empty() {
        return None;
    }
    let title = t("widget_sounds");
    let pads = order
        .pads
        .iter()
        .filter_map(|k| s.sounds.iter().find(|x| &x.key == k))
        .map(|x| WidgetRow {
            key: x.key.clone(),
            text: t(&name_key(&x.key)),
            note: x.key.clone(),
            trend: x.on as i8,
            ..Default::default()
        })
        .collect();
    let names = names_on(s, t);
    let timer = s
        .timer
        .map(|d| format!("{} {}", minutes_left(d), t("minutes")))
        .unwrap_or_default();
    Some(SoundsSource {
        aside: summary(s, &t("widget_sounds_tap"), t),
        live: (s.on > 0).then(|| WidgetRow {
            text: names.clone(),
            right: timer,
            ..Default::default()
        }),
        line: WidgetRow {
            text: if names.is_empty() {
                title.clone()
            } else {
                names
            },
            right: summary(s, &t("sounds_none"), t),
            note: if s.on > 0 { "on".into() } else { String::new() },
            ..Default::default()
        },
        title,
        pads,
    })
}

/// A sound on the Sounds page.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundTile {
    pub key: String,
    pub name: String,
    pub on: bool,
    pub level: u8,
}

/// The Sounds page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SoundsPage {
    /// Every sound, in the user's order.
    pub tiles: Vec<SoundTile>,
    pub on: usize,
    /// The bar's words: the names on and the timer's minutes left, or how to start.
    pub bar: String,
    /// The sleep timer's choice lit (minutes; 0 none).
    pub timer: u32,
}

/// The Sounds page from the status (the timer's choice lit is the running timer's minutes, by
/// whoever set it).
pub fn page(s: &Status, t: &dyn Fn(&str) -> String) -> SoundsPage {
    let bar = if s.on == 0 {
        t("sounds_page_tap")
    } else {
        match s.timer {
            // Short: the timer's choices are beside it.
            Some(left) => format!(
                "{} · {} {}",
                names_on(s, t),
                minutes_left(left),
                t("minutes")
            ),
            None => names_on(s, t),
        }
    };
    SoundsPage {
        tiles: s
            .sounds
            .iter()
            .map(|x| SoundTile {
                key: x.key.clone(),
                name: t(&name_key(&x.key)),
                on: x.on,
                level: x.level,
            })
            .collect(),
        on: s.on,
        bar,
        timer: lit(s),
    }
}

/// The sleep timer's choice lit: the running timer's minutes (0: none).
pub fn lit(s: &Status) -> u32 {
    s.timer.and(s.timer_minutes).unwrap_or(0)
}

/// What a tap on a timer choice asks: the one lit cancels it, another starts it.
pub fn timer_command(minutes: u32, lit: u32) -> crate::sounds::Command {
    crate::sounds::Command::Timer((minutes != lit).then_some(minutes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sounds::SoundStatus;

    fn t(k: &str) -> String {
        match k {
            "widget_sounds" => "Sounds",
            "widget_sounds_tap" => "Tap one to turn it on",
            "sounds_on" => "{n} on",
            "sounds_off_in" => "off in {n} min",
            "sounds_none" => "Off",
            "sounds_page_tap" => "Tap a sound to turn it on",
            "minutes" => "min",
            "sound_rain" => "Rain",
            "sound_fireplace" => "Fireplace",
            "sound_summer_night" => "Summer night",
            other => other,
        }
        .to_string()
    }

    fn status(on: &[&str], timer: Option<u64>) -> Status {
        let keys = [
            "rain",
            "fireplace",
            "storm",
            "wind",
            "waves",
            "stream",
            "birds",
            "summer-night",
        ];
        Status {
            sounds: keys
                .iter()
                .map(|k| SoundStatus {
                    key: k.to_string(),
                    on: on.contains(k),
                    level: 70,
                })
                .collect(),
            on: on.len(),
            timer: timer.map(Duration::from_secs),
            timer_minutes: timer.map(|t| t.div_ceil(60) as u32),
        }
    }

    #[test]
    fn the_widget_has_six_pads_and_says_what_is_on() {
        let anew = |s: &Status| source(s, &PadOrder::fresh(s, PADS), &t);
        let s = anew(&status(&["rain", "summer-night"], Some(41 * 60 + 5))).unwrap();
        assert_eq!(s.pads.len(), PADS);
        assert_eq!(
            s.pads.iter().map(|p| p.trend).collect::<Vec<_>>(),
            [1, 1, 0, 0, 0, 0]
        );
        // The ones on first, also one past the sixth of the order; then the others in order.
        assert_eq!(s.pads[0].text, "Rain");
        assert_eq!(s.pads[1].text, "Summer night");
        assert_eq!(s.pads[2].text, "Fireplace");
        assert_eq!(s.aside, "2 on · off in 42 min");
        let live = s.live.unwrap();
        assert_eq!(live.text, "Rain, Summer night");
        assert_eq!(live.right, "42 min");
        assert_eq!(s.line.text, "Rain, Summer night");
        assert_eq!(s.line.right, "2 on · off in 42 min");
        // Nothing on.
        let off = anew(&status(&[], None)).unwrap();
        assert!(off.live.is_none());
        assert_eq!(off.aside, "Tap one to turn it on");
        assert_eq!(
            (off.line.text.as_str(), off.line.right.as_str()),
            ("Sounds", "Off")
        );
        // Before the first status: nothing.
        assert!(anew(&Status::default()).is_none());
    }

    /// The pads' keys, the ones on in capitals.
    fn pads(s: &Status, order: &PadOrder) -> Vec<String> {
        let pads = source(s, order, &t).unwrap().pads;
        pads.iter()
            .map(|p| match p.trend {
                1 => p.key.to_uppercase(),
                _ => p.key.clone(),
            })
            .collect()
    }

    #[test]
    fn a_tapped_pad_stays_where_it_is() {
        let order = PadOrder::default().hold(&status(&[], None), PADS);
        // The third one on: still the third.
        let on = status(&["storm"], None);
        let held = order.hold(&on, PADS);
        assert_eq!(held, order);
        assert_eq!(
            pads(&on, &held),
            ["rain", "fireplace", "STORM", "wind", "waves", "stream"]
        );
        // The pads on screen anew: it goes first.
        let anew = PadOrder::fresh(&on, PADS);
        assert_eq!(
            pads(&on, &anew),
            ["STORM", "rain", "fireplace", "wind", "waves", "stream"]
        );
        // Off, whoever turned it off: nothing moves.
        let off = status(&[], None);
        assert_eq!(
            pads(&off, &anew.hold(&off, PADS)),
            ["storm", "rain", "fireplace", "wind", "waves", "stream"]
        );
    }

    #[test]
    fn a_sound_on_without_a_pad_gets_one() {
        let order = PadOrder::fresh(&status(&[], None), PADS);
        let s = status(&["storm", "summer-night"], None);
        let held = order.hold(&s, PADS);
        assert_eq!(
            pads(&s, &held),
            [
                "STORM",
                "SUMMER-NIGHT",
                "rain",
                "fireplace",
                "wind",
                "waves"
            ]
        );
        // Off again: its pad stays, until the pads come on screen anew.
        let s = status(&["storm"], None);
        assert_eq!(held.hold(&s, PADS), held);
        assert!(!pads(&s, &PadOrder::fresh(&s, PADS)).contains(&"summer-night".to_string()));
    }

    #[test]
    fn four_pads_have_every_sound_that_is_on() {
        // The fifth and the sixth of the order, turned on elsewhere while the four are seen.
        let order = PadOrder::fresh(&status(&[], None), PADS_SMALL);
        let s = status(&["waves", "stream"], None);
        let held = order.hold(&s, PADS_SMALL);
        assert_eq!(pads(&s, &held), ["WAVES", "STREAM", "rain", "fireplace"]);
        // The layout changed: as many as there is room for, the ones on still there.
        let desk = held.hold(&s, PADS);
        assert_eq!(pads(&s, &desk).len(), PADS);
        assert_eq!(desk.hold(&s, PADS_SMALL), held);
    }

    #[test]
    fn the_users_order_changed_shows_at_once() {
        let mut s = status(&["storm"], None);
        let order = PadOrder::fresh(&status(&[], None), PADS).hold(&s, PADS);
        s.sounds.swap(0, 1);
        assert_eq!(
            pads(&s, &order.hold(&s, PADS)),
            ["STORM", "fireplace", "rain", "wind", "waves", "stream"]
        );
        // A sound gone (or new).
        s.sounds.remove(0);
        assert_eq!(order.hold(&s, PADS), PadOrder::fresh(&s, PADS));
    }

    #[test]
    fn the_page_and_its_timer() {
        let p = page(&status(&["fireplace"], Some(60 * 60)), &t);
        assert_eq!(p.tiles.len(), 8);
        assert!(p.tiles[1].on && p.tiles[1].name == "Fireplace");
        assert_eq!(p.bar, "Fireplace · 60 min");
        assert_eq!(p.timer, 60);
        // The choice lit is the running timer's, whoever set it and however much is left: an
        // hour set by voice 19 minutes ago, then half an hour asked by voice.
        let mut s = status(&["fireplace"], Some(41 * 60));
        s.timer_minutes = Some(60);
        assert_eq!(page(&s, &t).timer, 60);
        assert_eq!(lit(&s), 60);
        s.timer_minutes = Some(30);
        assert_eq!(page(&s, &t).timer, 30);
        // The timer ended: nothing lit.
        assert_eq!(page(&status(&["rain"], None), &t).timer, 0);
        assert_eq!(
            page(&status(&[], None), &t).bar,
            "Tap a sound to turn it on"
        );
        use crate::sounds::Command;
        assert_eq!(timer_command(30, 0), Command::Timer(Some(30)));
        assert_eq!(timer_command(30, 60), Command::Timer(Some(30)));
        assert_eq!(timer_command(60, 60), Command::Timer(None));
        assert_eq!(minutes_left(Duration::from_secs(1)), 1);
    }
}
