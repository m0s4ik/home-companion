// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The band on the home: how much fits, which page is shown and for how long.

use super::*;

/// The slots of the widget's full size: a header and four rows, or the weather's big block.
pub const FULL_SLOTS: usize = 3;

/// The slots the widget takes of the `free` ones the cards leave: two sizes only, the same for
/// every page, so that the pages of the turn never change height: the full size when there
/// is room for it, else one line as a card (none without a free slot). The compact home's four
/// free slots take the full size too.
pub fn size(free: usize) -> usize {
    match free {
        0 => 0,
        f if f >= FULL_SLOTS => FULL_SLOTS,
        _ => 1,
    }
}

/// Rows a page shows with `slots` free slots (`compact`: the band has four).
pub fn rows_for(slots: usize) -> usize {
    match slots {
        0 => 0,
        1 => 1,
        2 => 2,
        3 => 4,
        _ => 6,
    }
}

/// The same for a page: the sounds' pads are a row of their own, all of them in every full
/// size; the intercom's rooms go two a row, fewer under the last message.
fn rows_of(v: &WidgetView, slots: usize) -> usize {
    match v.kind {
        Kind::Sounds => super::super::sounds_view::PADS,
        Kind::Intercom if v.live.is_some() => super::super::intercom_view::ROOMS_WITH_MESSAGE,
        Kind::Intercom => super::super::intercom_view::ROOMS,
        _ => rows_for(slots),
    }
}

/// A page cut to `slots` free slots; None with none free. One slot: one row, no header (the
/// screen draws it as a card). A windowed page with more rows than fit shows the `turn`-th
/// window of them (0, 1, 2… round), and says which in its header.
pub fn fit(view: &WidgetView, slots: usize, turn: u32) -> Option<WidgetView> {
    if slots == 0 {
        return None;
    }
    let mut v = view.clone();
    if v.columns {
        // The columns are one row: they fit in every size.
        return Some(v);
    }
    if slots == 1 {
        v.rows = vec![v.line.clone().or_else(|| v.rows.first().cloned())?];
        return Some(v);
    }
    let per = rows_of(&v, slots);
    let n = v.rows.len();
    if n > per && !v.window.is_empty() {
        let windows = n.div_ceil(per);
        let from = (turn as usize % windows) * per;
        let to = (from + per).min(n);
        v.rows = v.rows[from..to].to_vec();
        let range = v
            .window
            .replace("{a}", &(from + 1).to_string())
            .replace("{b}", &to.to_string())
            .replace("{n}", &n.to_string());
        v.aside = if v.aside.is_empty() {
            range
        } else {
            format!("{range} · {}", v.aside)
        };
    } else {
        v.rows.truncate(per);
    }
    Some(v)
}

/// The windows of rows a page has with `slots` free (1: it all fits).
pub fn windows(view: &WidgetView, slots: usize) -> usize {
    if view.columns || view.window.is_empty() || slots < 2 {
        return 1;
    }
    view.rows.len().div_ceil(rows_of(view, slots)).max(1)
}

/// What the screen shows of the widget: the page cut to the slots, where it is in the turn.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    /// None: no widget (no free slot, or nothing to say).
    pub view: Option<WidgetView>,
    pub slots: usize,
    /// The page's place in the turn and how many there are (the dots).
    pub index: usize,
    pub count: usize,
    /// Grows by one at every change of page (the screen fades the new page in), not when only
    /// the data of the same page changes, nor after a swipe (the new page has just slid in).
    pub seq: u32,
}

/// Why the page changed (for the log).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Tick,
    Swipe,
    Data,
}

impl Why {
    pub fn key(self) -> &'static str {
        match self {
            Why::Tick => "tick",
            Why::Swipe => "swipe",
            Why::Data => "data",
        }
    }
}

/// The widget between the data and the screen: what is on screen, the turn, the hold after a
/// gesture. Every method returns `Some` only when the screen has to change, so nothing is
/// written (and nothing redrawn) between two changes.
#[derive(Debug)]
pub struct Band {
    /// The latest pages, fresh data.
    latest: Vec<WidgetView>,
    /// The page on screen, as it was taken (not cut), and the slots it is cut to.
    current: Option<WidgetView>,
    slots: usize,
    since: Instant,
    hold_until: Option<Instant>,
    seq: u32,
    /// The last tick was paused or held: the next one starts a new interval.
    held: bool,
    /// How many times each page came on screen: its window of rows (`fit`).
    turns: HashMap<Page, u32>,
    /// What the screen was last told (to say nothing twice).
    told: Option<Shown>,
    /// The page the turn holds on while it is there (the radio while it plays).
    pinned: Option<Page>,
}

impl Band {
    pub fn new(now: Instant) -> Band {
        Band {
            latest: Vec::new(),
            current: None,
            slots: 0,
            since: now,
            hold_until: None,
            seq: 0,
            held: false,
            turns: HashMap::new(),
            told: None,
            pinned: None,
        }
    }

    /// The turn holds on `page` while it is in the turn (None: it turns again). Pinned anew, it
    /// comes on screen at once; a swipe still turns away from it, and after the hold the turn
    /// comes back to it.
    pub fn pin(&mut self, page: Option<Page>, now: Instant) -> Option<Shown> {
        if self.pinned == page {
            return None;
        }
        self.pinned = page;
        let i = self.pinned_index()?;
        if self.position() == Some(i) {
            return None;
        }
        self.hold_until = None;
        self.take(i, now);
        self.tell().map(|s| self.log(s, Why::Data))
    }

    /// `page` is one of the turn's pages (its widget turned on, its data there).
    pub fn in_turn(&self, page: Page) -> bool {
        self.latest.iter().any(|v| v.page() == page)
    }

    fn pinned_index(&self) -> Option<usize> {
        let p = self.pinned?;
        self.latest.iter().position(|v| v.page() == p)
    }

    /// The slots the page on screen is cut to.
    pub fn slots(&self) -> usize {
        self.slots
    }

    /// The kind of the page on screen.
    pub fn kind(&self) -> Option<Kind> {
        self.current.as_ref().map(|v| v.kind)
    }

    /// The page on screen.
    pub fn page(&self) -> Option<Page> {
        self.current.as_ref().map(|v| v.page())
    }

    fn position(&self) -> Option<usize> {
        let k = self.page()?;
        self.latest.iter().position(|v| v.page() == k)
    }

    fn take(&mut self, index: usize, now: Instant) {
        let changed = self.page() != self.latest.get(index).map(|v| v.page());
        self.current = self.latest.get(index).cloned();
        if changed {
            self.seq = self.seq.wrapping_add(1);
            self.since = now;
            if let Some(k) = self.page() {
                *self.turns.entry(k).or_insert(0) += 1;
            }
        }
    }

    fn tell(&mut self) -> Option<Shown> {
        let s = Shown {
            view: self.current.as_ref().and_then(|v| {
                let turn = self
                    .turns
                    .get(&v.page())
                    .copied()
                    .unwrap_or(1)
                    .saturating_sub(1);
                fit(v, self.slots, turn)
            }),
            slots: self.slots,
            index: self.position().unwrap_or(0),
            count: self.latest.len(),
            seq: self.seq,
        };
        // Without a widget the rest does not matter.
        let same = match (&self.told, &s.view) {
            (Some(t), None) => t.view.is_none(),
            (Some(t), Some(_)) => *t == s,
            (None, _) => false,
        };
        if same {
            return None;
        }
        self.told = Some(s.clone());
        Some(s)
    }

    /// New pages (any data changed) and the slots the cards leave free. The page on screen keeps
    /// its data; it changes only if it is gone, if there was none, or if the slots changed.
    pub fn offer(&mut self, pages: Vec<WidgetView>, slots: usize, now: Instant) -> Option<Shown> {
        let before = self.position();
        self.latest = pages;
        self.slots = slots;
        match (self.page(), self.position()) {
            // Still there: the photograph stays, its place may have moved; a live page (what
            // plays) shows its new data at once.
            (Some(_), Some(i)) => {
                if self.latest[i].kind.live() {
                    self.current = Some(self.latest[i].clone());
                }
            }
            (Some(_), None) => {
                // Gone: the page that came after it (the first if it was the last).
                let next = before.unwrap_or(0).min(self.latest.len().saturating_sub(1));
                self.take(next, now);
            }
            (None, _) => self.take(0, now),
        }
        self.tell().map(|s| self.log(s, Why::Data))
    }

    /// The one-second tick. `paused`: the home is not on screen (another page, the Home
    /// Assistant view, a conversation, a ring, the night, the screen off...): nothing changes
    /// and the page, when the home is back, stays a whole interval. `every`: None = by hand
    /// only. `minute`: the clock's minute changed: the page on screen takes its fresh data.
    pub fn tick(
        &mut self,
        now: Instant,
        paused: bool,
        every: Option<Duration>,
        minute: bool,
    ) -> Option<Shown> {
        if paused || self.hold_until.is_some_and(|t| now < t) {
            // The interval starts again when the home (or the turn) is back.
            self.since = now;
            self.held = true;
            return None;
        }
        self.hold_until = None;
        if std::mem::take(&mut self.held) {
            self.since = now;
        }
        // Held on a page (the radio on air): back to it after a swipe's hold, no turn.
        if let Some(i) = self.pinned_index() {
            if self.position() != Some(i) {
                self.take(i, now);
                return self.tell().map(|s| self.log(s, Why::Tick));
            }
            if minute {
                self.current = self.latest.get(i).cloned();
                return self.tell().map(|s| self.log(s, Why::Data));
            }
            return None;
        }
        let n = self.latest.len();
        if let Some(every) = every
            && n > 1
            && now.duration_since(self.since) >= every
        {
            let i = self.position().map_or(0, |i| (i + 1) % n);
            self.take(i, now);
            return self.tell().map(|s| self.log(s, Why::Tick));
        }
        // The only page, with more rows than fit: its next window, with the fade.
        if let Some(every) = every
            && n == 1
            && now.duration_since(self.since) >= every
            && let Some(v) = self.latest.first().cloned()
            && windows(&v, self.slots) > 1
        {
            self.current = Some(v.clone());
            *self.turns.entry(v.page()).or_insert(0) += 1;
            self.seq = self.seq.wrapping_add(1);
            self.since = now;
            return self.tell().map(|s| self.log(s, Why::Tick));
        }
        if minute && let Some(i) = self.position() {
            self.current = self.latest.get(i).cloned();
            return self.tell().map(|s| self.log(s, Why::Data));
        }
        None
    }

    /// A swipe on the widget: `dir` +1 the next page, -1 the previous one; then the hold.
    pub fn swipe(&mut self, dir: i32, now: Instant) -> Option<Shown> {
        self.hold_until = Some(now + HOLD);
        let n = self.latest.len() as i64;
        if n < 2 {
            return None;
        }
        let seq = self.seq;
        self.take(self.beside(dir), now);
        self.seq = seq;
        self.tell().map(|s| self.log(s, Why::Swipe))
    }

    /// Where in the turn a swipe of `dir` goes from the page on screen.
    fn beside(&self, dir: i32) -> usize {
        let n = self.latest.len().max(1) as i64;
        let i = self.position().map_or(0, |i| i as i64);
        (i + dir.signum() as i64).rem_euclid(n) as usize
    }

    /// The page a swipe of `dir` would bring, as it would be shown: drawn beside the one on
    /// screen while a finger drags them. None: there is no other. The turn waits meanwhile.
    pub fn peek(&mut self, dir: i32, now: Instant) -> Option<Shown> {
        self.hold_until = Some(now + HOLD);
        if self.latest.len() < 2 {
            return None;
        }
        let index = self.beside(dir);
        let v = &self.latest[index];
        let turn = self.turns.get(&v.page()).copied().unwrap_or(0);
        Some(Shown {
            view: fit(v, self.slots, turn),
            slots: self.slots,
            index,
            count: self.latest.len(),
            seq: self.seq,
        })
    }

    /// A tap on the widget (it opens the page's own page): the page, and the hold.
    pub fn tap(&mut self, now: Instant) -> Option<Page> {
        self.hold_until = Some(now + HOLD);
        self.page()
    }

    fn log(&self, s: Shown, why: Why) -> Shown {
        if let Some(v) = &s.view {
            let page = v.page().key();
            log::info!(event = "widget", page = page.as_str(), why = why.key(), slots = s.slots;
                "widget: {page} ({}/{}, {} slots, {})", s.index + 1, s.count, s.slots, why.key());
        }
        s
    }
}
