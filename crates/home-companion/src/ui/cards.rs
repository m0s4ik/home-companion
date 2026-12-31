// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The home's middle band: at most three cards (four on the compact home), the most urgent first:
//! (0) a house command that just went through ("Soggiorno: spento", with Undo while it can be
//! undone; after its big pop-up, for its 20 s), (1) the body's own status (Home Assistant not answering), (1b) the setup in Home Assistant
//! asking for the user ("Complete" when an AI appeared, or something to fix: it opens the
//! Home Assistant page), (2) messages that need an OK (one
//! card, "1 di 3" when more wait), (2b) a screen mirroring the user left for the home (it
//! reopens the mirrored screen), (3) timers, soonest first (at most two; more become one
//! "+N timer" card that opens the timers page), (4) the next alarm within a day (it opens the
//! timers and alarms page), (5) the next reminder of home-companion-brain (it opens
//! Ricordi), (6) the shopping list, (7) what plays, (8) the last long answer for a few minutes
//! (it opens Conversazioni). Nothing alive: no cards, the invitation shows.
//! A card of Home Assistant with a camera takes two places when there are, one at a time (the newest,
//! before the other cards of Home Assistant): its picture is beside the words.

use std::time::{Duration, Instant};

use super::CardView;
use crate::ha::events::{CardEvent, HaCard};
use crate::timers::TimerView;

pub const MAX_CARDS: usize = 3;
/// The compact home (Settings → Screen): the clock higher, one card more.
pub const MAX_CARDS_COMPACT: usize = 4;
pub const MAX_TIMER_CARDS: usize = 2;
/// An answer longer than this does not fit Alfred's five lines: it gets a card.
pub const LONG_ANSWER: usize = 160;

/// What may become a card.
#[derive(Debug, Default)]
pub struct Alive<'a> {
    /// (what, its state, Undo) of a house command that just went through.
    pub done: Option<(String, String, bool)>,
    /// (title, text) when the body has a problem to tell.
    pub status: Option<(String, String)>,
    /// (title, text) when Home Assistant does not answer, or cannot find the satellite: a tap
    /// opens its page and repairs.
    pub link: Option<(String, String)>,
    /// (title, text) when the setup in Home Assistant needs the user.
    pub setup: Option<(String, String)>,
    /// (title, text) while browser access requests are stopped (too many unanswered).
    pub panel: Option<(String, String)>,
    /// Messages waiting for an OK: (title, text).
    pub messages: &'a [(String, String)],
    /// ("Duplicazione schermo", "iPhone · Tocca per tornare") while a phone mirrors its screen
    /// and the page is not on screen.
    pub mirror: Option<(String, String)>,
    /// ("Configurazione completata", "Tocca per aprire Home Assistant") after the first setup,
    /// until the user opens it or closes it.
    pub ready: Option<(String, String)>,
    /// Cards sent by Home Assistant, oldest first: (title, text, kind from [`icon_kind`]).
    pub ha: &'a [(String, String, &'static str)],
    /// Which of `ha` have a camera (shorter: the rest have none).
    pub cameras: &'a [bool],
    pub timers: &'a [TimerView],
    /// The next alarm within a day: ("Sveglia · domani 07:00", its days).
    pub alarm: Option<(String, String)>,
    /// The next reminder still to come: ("Promemoria · oggi 15:00", its text).
    pub upcoming: Option<(String, String)>,
    /// `upcoming` is an appointment: a tap opens the agenda.
    pub upcoming_event: bool,
    /// The shopping list: ("Spesa · 4 da prendere", the first items).
    pub shopping: Option<(String, String)>,
    /// (title, "artist · source", playing).
    pub music: Option<(String, String, bool)>,
    /// (title, the answer) while it is recent.
    pub answer: Option<(String, String)>,
    /// The home's widget shows what comes next and the shopping (widgets.rs): those are its
    /// pages then, not cards (each only when its page is on in Settings → Widgets).
    pub next_in_widget: bool,
    pub shopping_in_widget: bool,
    /// The radio is what plays and its page of the widget is on: the widget shows it, with its
    /// controls, instead of the music's card.
    pub music_in_widget: bool,
}

/// The words the cards need: "{i} of {n}" for messages, "+{n} timers", "Paused".
pub struct CardWords<'a> {
    pub of: &'a dyn Fn(usize, usize) -> String,
    pub more_timers: &'a dyn Fn(usize) -> String,
    pub paused: &'a str,
}

pub fn pick(a: &Alive, w: &CardWords) -> Vec<CardView> {
    pick_n(a, w, MAX_CARDS)
}

/// [`pick`], in `max` places at most.
pub fn pick_n(a: &Alive, w: &CardWords, max: usize) -> Vec<CardView> {
    let mut out = Vec::new();
    let card = |kind, title: &str, text: &str| CardView {
        kind,
        title: title.to_string(),
        text: text.to_string(),
        left: String::new(),
        remaining: 0.0,
        paused: false,
        camera: false,
        tall: false,
    };
    if let Some((t, x, undo)) = &a.done {
        out.push(card(if *undo { "done-undo" } else { "done" }, t, x));
    }
    if let Some((t, x)) = &a.status {
        out.push(card("status", t, x));
    }
    if let Some((t, x)) = &a.link {
        out.push(card("link", t, x));
    }
    if let Some((t, x)) = &a.setup {
        out.push(card("setup", t, x));
    }
    if let Some((t, x)) = &a.panel {
        out.push(card("panel", t, x));
    }
    if let Some((t, x)) = &a.ready {
        out.push(card("ready", t, x));
    }
    if let Some((t, x)) = a.messages.first() {
        let title = if a.messages.len() > 1 {
            format!("{t} · {}", (w.of)(1, a.messages.len()))
        } else {
            t.clone()
        };
        // Today every message is one of home-companion-brain's (a reminder that is due, the morning
        // summary): the reminder's calendar, not a bell.
        out.push(card("reminder", &title, x));
    }
    for (i, (t, x, kind)) in a.ha.iter().enumerate() {
        let camera = a.cameras.get(i).copied().unwrap_or(false);
        out.push(CardView {
            camera,
            tall: camera,
            ..card(kind, t, x)
        });
    }
    if let Some((t, x)) = &a.mirror {
        out.push(card("mirror", t, x));
    }
    let shown = if a.timers.len() > MAX_TIMER_CARDS {
        MAX_TIMER_CARDS - 1
    } else {
        a.timers.len()
    };
    for t in &a.timers[..shown] {
        out.push(CardView {
            kind: "timer",
            title: t.name.clone(),
            text: if t.paused {
                w.paused.to_string()
            } else {
                String::new()
            },
            left: t.left.clone(),
            remaining: t.fraction,
            paused: t.paused,
            camera: false,
            tall: false,
        });
    }
    if a.timers.len() > shown {
        let rest = &a.timers[shown..];
        let names: Vec<&str> = rest.iter().map(|t| t.name.as_str()).collect();
        out.push(card(
            "more",
            &(w.more_timers)(rest.len()),
            &names.join(" · "),
        ));
    }
    if let Some((t, x)) = &a.alarm {
        out.push(card("alarm", t, x));
    }
    if let Some((t, x)) = a.upcoming.as_ref().filter(|_| !a.next_in_widget) {
        let kind = if a.upcoming_event {
            "event"
        } else {
            "upcoming"
        };
        out.push(card(kind, t, x));
    }
    if let Some((t, x)) = a.shopping.as_ref().filter(|_| !a.shopping_in_widget) {
        out.push(card("shopping", t, x));
    }
    if let Some((t, x, playing)) = a.music.as_ref().filter(|_| !a.music_in_widget) {
        let mut c = card("music", t, x);
        c.paused = !playing;
        out.push(c);
    }
    if let Some((t, x)) = &a.answer {
        out.push(card("answer", t, x));
    }
    let mut free = max;
    let mut pictures = 0;
    out.retain_mut(|c| {
        c.tall &= free >= 2 && pictures == 0;
        pictures += usize::from(c.tall);
        let fits = free > 0;
        free = free.saturating_sub(c.slots());
        fits
    });
    out
}

/// The card kinds of Home Assistant's cards (the screen draws the icon from the kind). All of
/// them start with `hc-`, except the generic one.
pub const HA_KINDS: [&str; 10] = [
    "message",
    "hc-alert",
    "hc-check",
    "hc-cart",
    "hc-calendar",
    "hc-alarm",
    "hc-timer",
    "hc-music",
    "hc-rain",
    "hc-sun",
];

/// A card kind of a Home Assistant card: a few common `mdi:` names map to icons the screen
/// has; anything else is the generic message.
pub fn icon_kind(icon: Option<&str>) -> &'static str {
    let name = icon.and_then(|i| i.strip_prefix("mdi:")).unwrap_or("");
    let has = |parts: &[&str]| parts.iter().any(|p| name.contains(p));
    if name.starts_with("bell") {
        "message"
    } else if has(&[
        "alert",
        "fire",
        "smoke",
        "water-alert",
        "alarm-light",
        "shield-alert",
    ]) {
        "hc-alert"
    } else if name.starts_with("check") {
        "hc-check"
    } else if has(&["cart", "basket", "shopping"]) {
        "hc-cart"
    } else if name.starts_with("calendar") {
        "hc-calendar"
    } else if name.starts_with("alarm") {
        "hc-alarm"
    } else if name.starts_with("timer") || has(&["clock", "washing-machine", "dishwasher"]) {
        "hc-timer"
    } else if name.starts_with("music") || has(&["speaker", "volume"]) {
        "hc-music"
    } else if name.contains("rain") || name.contains("umbrella") || name.contains("pouring") {
        "hc-rain"
    } else if name.contains("sun") || name.contains("weather-sunny") {
        "hc-sun"
    } else {
        "message"
    }
}

/// At most this many cards from Home Assistant are kept (the oldest go first), and as many notices
/// of appointments ([`super::agenda::CARD`]) besides: neither pushes out the other.
pub const MAX_HA_CARDS: usize = 6;
const MAX_NOTICES: usize = 3;

#[derive(Debug, Clone)]
struct HaEntry {
    card: HaCard,
    expires: Option<Instant>,
}

/// The cards Home Assistant sent and that are still on: a card with the id of one already
/// there replaces it, `seconds` ends a card by itself, a tap on OK (or a dismiss event) ends it.
#[derive(Debug, Default)]
pub struct HaCards {
    items: Vec<HaEntry>,
}

impl HaCards {
    /// Applies an event; true if what is shown changed (and, for a card, that a sound is due).
    pub fn apply(&mut self, ev: CardEvent, now: Instant) -> bool {
        match ev {
            CardEvent::Show(card) => {
                let entry = HaEntry {
                    expires: card.seconds.map(|s| now + Duration::from_secs(s)),
                    card,
                };
                let same = entry.card.id.as_ref().and_then(|id| {
                    self.items
                        .iter()
                        .position(|e| e.card.id.as_ref() == Some(id))
                });
                match same {
                    Some(i) => self.items[i] = entry,
                    None => {
                        let notice = |e: &HaEntry| {
                            let id = e.card.id.as_deref().unwrap_or("");
                            id.starts_with(super::agenda::CARD)
                        };
                        let own = notice(&entry);
                        let max = if own { MAX_NOTICES } else { MAX_HA_CARDS };
                        self.items.push(entry);
                        let alike = |e: &&HaEntry| notice(e) == own;
                        if self.items.iter().filter(alike).count() > max {
                            let oldest = self.items.iter().position(|e| notice(e) == own);
                            oldest.map(|i| self.items.remove(i));
                        }
                    }
                }
                true
            }
            CardEvent::Dismiss(id) => {
                let before = self.items.len();
                self.items
                    .retain(|e| e.card.id.as_deref() != Some(id.as_str()));
                self.items.len() != before
            }
        }
    }

    /// Drops the cards whose time is up; true if there were any.
    pub fn expire(&mut self, now: Instant) -> bool {
        let before = self.items.len();
        self.items.retain(|e| e.expires.is_none_or(|t| t > now));
        self.items.len() != before
    }

    /// The cards as they are shown: the newest with a camera first (someone is at the door now),
    /// then the oldest first.
    fn order(&self) -> Vec<usize> {
        let first = self.items.iter().rposition(|e| e.card.camera.is_some());
        let rest = (0..self.items.len()).filter(|i| Some(*i) != first);
        first.into_iter().chain(rest).collect()
    }

    /// The `n`th card shown.
    pub fn nth(&self, n: usize) -> Option<&HaCard> {
        self.order().get(n).map(|&i| &self.items[i].card)
    }

    /// Where `card` is among those shown: itself, or what took its place by its id.
    pub fn position(&self, card: &HaCard) -> Option<usize> {
        self.order().into_iter().position(|i| {
            let c = &self.items[i].card;
            if card.id.is_some() {
                c.id == card.id
            } else {
                c == card
            }
        })
    }

    /// Which of [`HaCards::views`] have a camera.
    pub fn cameras(&self) -> Vec<bool> {
        self.order()
            .into_iter()
            .map(|i| self.items[i].card.camera.is_some())
            .collect()
    }

    /// The OK of the `n`th card shown.
    pub fn dismiss_nth(&mut self, n: usize) -> bool {
        self.take_nth(n).is_some()
    }

    /// The OK of the `n`th card shown: the card that was taken away, so that its `id`
    /// can be told to Home Assistant.
    pub fn take_nth(&mut self, n: usize) -> Option<HaCard> {
        let i = *self.order().get(n)?;
        Some(self.items.remove(i).card)
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn has(&self, id: &str) -> bool {
        self.items.iter().any(|e| e.card.id.as_deref() == Some(id))
    }

    /// The pose to show instead of the character's home pose: the one of the last card that
    /// has one (the cards' own order: a card replaced by its id keeps its place).
    pub fn pose(&self) -> Option<&str> {
        self.items.iter().rev().find_map(|e| e.card.pose.as_deref())
    }

    /// (title, text, kind) for [`Alive::ha`]; `default_title` for a card without one.
    pub fn views(&self, default_title: &str) -> Vec<(String, String, &'static str)> {
        self.order()
            .into_iter()
            .map(|i| &self.items[i])
            .map(|e| {
                (
                    e.card
                        .title
                        .clone()
                        .unwrap_or_else(|| default_title.to_string()),
                    e.card.text.clone(),
                    icon_kind(e.card.icon.as_deref()),
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
