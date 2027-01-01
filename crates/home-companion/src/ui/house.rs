// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What the brain's house commands and the "do not disturb" reflex put on the screen (v0.2):
//! the "done" card after a command went through ("Kitchen light: off", with Undo when the brain
//! can undo it), the Yes/No card while a command waits for an answer, and do not disturb. Pure:
//! the screen feeds it the times and draws what it says (screen.rs).

use std::time::{Duration, Instant};

/// The "done" card goes away by itself after this.
pub const DONE_CARD: Duration = Duration::from_secs(20);
/// Commands this close to the previous one join its card ("spegni le luci del soggiorno" runs
/// one command per light): one pop-up, one Undo for all of them.
pub const GROUP: Duration = Duration::from_secs(4);
/// A group's pop-up lists at most this many lines of names.
pub const POPUP_NAMES: usize = 3;
/// At most this many commands in one card (the brain keeps as many Undos).
pub const GROUP_MAX: usize = 16;
/// With an Undo, a big pop-up in the middle comes first for this long (a wrong command is put
/// right at once, with a big target), then the card stays for the rest of [`DONE_CARD`].
pub const UNDO_POPUP: Duration = Duration::from_secs(5);

/// A command of a done card, for its Undo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Carried out: undone (`control.undo`).
    Ran(i64),
    /// Made for later: cancelled (`later.cancel`), with the PIN when `pin`.
    Later { id: String, pin: bool },
}

impl Command {
    fn is_later(&self) -> bool {
        matches!(self, Command::Later { .. })
    }
}

/// A house command went through (BrainMsg::Changed), or was made for later (BrainMsg::Later).
#[derive(Debug, Clone, PartialEq)]
pub struct DoneCard {
    /// The commands in the card, oldest first (one, or a group; all of one kind).
    pub commands: Vec<Command>,
    /// Their lines, "Kitchen light: off" ([`done_line`]), "Kitchen light off: tomorrow 8:00".
    pub lines: Vec<String>,
    pub undo: bool,
    /// When the last one came (a group grows while they keep coming).
    last: Instant,
    until: Instant,
    since: Instant,
    /// Until when the Undo pop-up is up (None: not, or closed).
    popup_until: Option<Instant>,
    /// It came while a question was being carried out (after its yes): its pop-up is that
    /// question's window going on ("Doing it…" → "Closed"), not a new one.
    pub from_ask: bool,
    /// Cancel was touched while it was being carried out: undone as soon as it is here.
    undo_now: bool,
}

/// After a tap, the card waits this long for the brain's `confirm_done` before it closes by itself
/// (the brain is gone or did not hear it).
pub const TAPPED_WAIT_S: f64 = 3.0;
/// The same after a yes to a command for later: it is checked, made, and waited for until Home
/// Assistant has loaded it, up to 30 s. A brain that goes away closes it at once
/// ([`HouseCards::brain_gone`]).
pub const WORKING_WAIT_S: f64 = 40.0;

/// A house command waits for a yes (BrainMsg::Confirm). The brain's events are its only truth:
/// it opens with `confirm`, works with `confirm_pending`, closes with `confirm_done`; the
/// safety nets (the brain died) close it at `expires_at` or [`TAPPED_WAIT_S`] after a tap, and
/// [`WORKING_WAIT_S`] after a yes to a command for later.
#[derive(Debug, Clone, PartialEq)]
pub struct AskCard {
    pub id: i64,
    pub text: String,
    /// The full name of each device it is about.
    pub names: Vec<String>,
    /// Unix seconds: the brain gives up then (and says so with `confirm_done`).
    pub expires_at: i64,
    /// Only the PIN typed on the screen is a yes (outside the room the device is held to).
    pub needs_pin: bool,
    /// It is about a command for later ([`HouseCards::takes_long`]).
    takes_long: bool,
    /// It is whether to cancel commands for later ([`HouseCards::cancels`]).
    pub cancels: bool,
    /// What its yes does cannot be put back ([`HouseCards::for_good`]).
    for_good: bool,
    /// Its Cancel has gone, and the screen has heard ([`HouseCards::tick`]).
    past: bool,
    /// When it came (unix seconds), for the countdown's full length.
    since: f64,
    /// Yes or No touched then (unix seconds): further taps are ignored.
    tapped: Option<f64>,
    /// A spoken yes was received: the commands run then (unix ms) unless a no comes first.
    pending_until_ms: Option<i64>,
    /// Yes was touched: the commands run at once.
    tapped_yes: bool,
    /// Cancel was touched once it was too late for a no: what it does is undone when done.
    undo_wanted: bool,
    /// Its command for later was not made, and that is said already
    /// ([`HouseCards::not_scheduled`]).
    not_scheduled: bool,
}

impl AskCard {
    /// The line under the question: the devices' names when there are several (one is in the
    /// question already).
    pub fn names_line(&self) -> String {
        if self.names.len() > 1 {
            self.names.join(", ")
        } else {
            String::new()
        }
    }

    /// The same over the PIN pad, whose keys leave less room: the first names only when there are
    /// more than [`POPUP_NAMES`], then `others` ("and {n} more").
    pub fn names_short(&self, others: &str) -> String {
        if self.names.len() <= POPUP_NAMES {
            return self.names_line();
        }
        let (first, rest) = self.names.split_at(POPUP_NAMES - 1);
        let others = others.replace("{n}", &rest.len().to_string());
        format!("{} {others}", first.join(", "))
    }

    /// The same when the question [`cancels`](AskCard::cancels): its words name up to
    /// [`POPUP_NAMES`] commands, of more only the first ones, so here are the others, as many as
    /// leave room for the buttons (over the PIN pad none).
    pub fn names_rest(&self, others: &str) -> String {
        const ROOM: usize = 5;
        if self.needs_pin || self.names.len() <= POPUP_NAMES {
            return String::new();
        }
        let rest = &self.names[POPUP_NAMES - 1..];
        if rest.len() <= ROOM {
            return rest.join(", ");
        }
        let (shown, more) = rest.split_at(ROOM - 1);
        let others = others.replace("{n}", &more.len().to_string());
        format!("{} {others}", shown.join(", "))
    }

    /// A yes came (spoken, waiting for its seconds, or touched): the window says "Doing it…"
    /// with Cancel only, until the brain closes the question and its "done" takes the window.
    pub fn working(&self) -> bool {
        self.tapped_yes || self.pending_until_ms.is_some()
    }

    /// The window's title while it works: the devices' names, one per line ([`POPUP_NAMES`]
    /// at most, then `others`, "e altri {n}"), as the "done" that follows names them.
    pub fn working_title(&self, others: &str) -> String {
        if self.names.is_empty() {
            return self.text.clone();
        }
        let mut names = self.names.clone();
        if names.len() > POPUP_NAMES {
            let rest = names.len() - (POPUP_NAMES - 1);
            names.truncate(POPUP_NAMES - 1);
            names.push(others.replace("{n}", &rest.to_string()));
        }
        names.join("\n")
    }

    /// A spoken yes still in its seconds, at `now_ms`: a no is in time.
    fn no_in_time(&self, now_ms: i64) -> bool {
        !self.tapped_yes
            && self.tapped.is_none()
            && self.pending_until_ms.is_some_and(|u| now_ms < u)
    }

    /// Whether Cancel is on the window while it works: not once touched, and for what cannot be
    /// put back only in a spoken yes's seconds.
    pub fn can_cancel(&self, now_ms: i64) -> bool {
        self.working() && !self.undo_wanted && (!self.for_good || self.no_in_time(now_ms))
    }

    /// When it closes by itself (unix seconds): the brain should have closed it before.
    fn gives_up_at(&self) -> f64 {
        if self.takes_long && self.working() {
            let yes = match self.pending_until_ms {
                Some(ms) => ms as f64 / 1000.0,
                None => self.tapped.unwrap_or(self.since),
            };
            return yes + WORKING_WAIT_S;
        }
        let expires = self.expires_at as f64;
        self.tapped
            .map_or(expires, |t| expires.min(t + TAPPED_WAIT_S))
    }
}

/// What Cancel in the question's window does ([`HouseCards::cancel`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cancel {
    /// The spoken yes is still in its seconds: a no to this question (nothing ran).
    No(i64),
    /// The commands have run (or are running): undo these as soon as their "done" comes.
    Later,
    /// The done is here: undo it now (the same as its Undo).
    Undo,
    /// Nothing to cancel.
    Nothing,
}

/// How a question left the screen (for the core: UiEvent::QuestionClosed).
#[derive(Debug, Clone, PartialEq)]
pub struct Closed {
    pub id: i64,
    /// Answered (the brain's `confirm_done`), or None.
    pub yes: Option<bool>,
    /// As the brain names it, or "screen" (the card's own safety net), "brain" (a new
    /// subscription: the brain replays what is still open).
    pub via: String,
}

/// The two cards; at most one of each (a newer one replaces the older).
#[derive(Debug, Clone, Default)]
pub struct HouseCards {
    pub done: Option<DoneCard>,
    pub ask: Option<AskCard>,
    /// The last question that left the screen, until the screen tells the core.
    closed: Option<Closed>,
    /// A question just closed after its yes (when, Cancel touched): a "done" that comes a
    /// moment after its question closed still goes on in its window.
    last_yes: Option<(Instant, bool)>,
}

/// How long after its question closed a "done" still belongs to it.
const AFTER_YES: Duration = Duration::from_secs(3);

impl HouseCards {
    /// A command went through: its card for [`DONE_CARD`], or into the card of the one just
    /// before (within [`GROUP`], both with or both without Undo): then its time starts again.
    /// True when it joined a group.
    pub fn changed(&mut self, id: i64, line: String, undo: bool, now: Instant) -> bool {
        self.done(Command::Ran(id), line, undo, now)
    }

    /// A command for later was made: the same card, whose Undo cancels it. True when it joined a
    /// group.
    pub fn scheduled(&mut self, id: String, line: String, pin: bool, now: Instant) -> bool {
        self.done(Command::Later { id, pin }, line, true, now)
    }

    /// The command for later `id` is cancelled (here, by voice): its card goes. False: it was not
    /// on it.
    pub fn unscheduled(&mut self, id: &str) -> bool {
        let Some(d) = self.done.as_mut() else {
            return false;
        };
        let Some(i) = d
            .commands
            .iter()
            .position(|c| matches!(c, Command::Later { id: i, .. } if i == id))
        else {
            return false;
        };
        d.commands.remove(i);
        d.lines.remove(i);
        if d.commands.is_empty() {
            self.done = None;
        }
        true
    }

    /// After a yes, the command for later was not made: said on a card of its own, so that the
    /// `confirm_done` on its way adds none.
    pub fn not_scheduled(&mut self) {
        if let Some(a) = self.ask.as_mut() {
            a.not_scheduled = true;
        }
    }

    fn done(&mut self, command: Command, line: String, undo: bool, now: Instant) -> bool {
        // Carried out after a yes: the question's window goes on with it.
        let (from_ask, undo_now) = match self.ask.as_ref().filter(|a| a.working()) {
            Some(a) => (true, a.undo_wanted),
            None => self
                .last_yes
                .filter(|(at, _)| now.saturating_duration_since(*at) <= AFTER_YES)
                .map_or((false, false), |(_, undo)| (true, undo)),
        };
        if let Some(d) = self.done.as_mut() {
            if d.undo == undo
                && d.commands[0].is_later() == command.is_later()
                && d.commands.len() < GROUP_MAX
                && now.saturating_duration_since(d.last) <= GROUP
            {
                d.commands.push(command);
                d.lines.push(line);
                d.last = now;
                d.until = now + DONE_CARD;
                d.from_ask |= from_ask;
                d.undo_now |= undo_now;
                if undo {
                    d.since = now;
                    d.popup_until = Some(now + UNDO_POPUP);
                }
                return true;
            }
        }
        self.done = Some(DoneCard {
            commands: vec![command],
            lines: vec![line],
            undo,
            last: now,
            until: now + DONE_CARD,
            since: now,
            popup_until: undo.then_some(now + UNDO_POPUP),
            from_ask,
            undo_now,
        });
        false
    }

    /// Whether the Undo pop-up is up.
    pub fn popup(&self) -> bool {
        self.done.as_ref().is_some_and(|d| d.popup_until.is_some())
    }

    /// The pop-up's time left, 1 (just done) to 0: its countdown's length.
    pub fn popup_left(&self, now: Instant) -> f32 {
        let Some(until) = self
            .done
            .as_ref()
            .and_then(|d| d.popup_until.map(|u| (d.since, u)))
        else {
            return 0.0;
        };
        let total = (until.1 - until.0).as_secs_f32().max(0.001);
        (until.1.saturating_duration_since(now).as_secs_f32() / total).clamp(0.0, 1.0)
    }

    /// The pop-up goes on from a question's window (same size and place, no new window).
    pub fn popup_from_ask(&self) -> bool {
        self.popup() && self.done.as_ref().is_some_and(|d| d.from_ask)
    }

    /// Cancel touched in the question's window, at `now_ms` (unix ms). Before the yes there is
    /// no Cancel (No is there); within a spoken yes's seconds it is a no; after, an undo.
    pub fn cancel(&mut self, now_ms: i64) -> Cancel {
        let Some(a) = self.ask.as_mut() else {
            return if self.popup_from_ask() {
                Cancel::Undo
            } else {
                Cancel::Nothing
            };
        };
        if !a.can_cancel(now_ms) {
            return Cancel::Nothing;
        }
        let no = a.no_in_time(now_ms);
        a.undo_wanted = true;
        if no {
            // Should the no come too late (the brain ran it already), its done is undone.
            a.tapped = Some(now_ms as f64 / 1000.0);
            Cancel::No(a.id)
        } else {
            Cancel::Later
        }
    }

    /// A done that came with Cancel already touched: true once, the screen undoes it.
    pub fn take_undo_now(&mut self) -> bool {
        match self.done.as_mut() {
            Some(d) if d.undo_now && d.undo => {
                d.undo_now = false;
                true
            }
            _ => false,
        }
    }

    /// The pop-up's OK (or a tap around it): the pop-up closes, the card stays.
    pub fn close_popup(&mut self) -> bool {
        match self.done.as_mut() {
            Some(d) if d.popup_until.is_some() => {
                d.popup_until = None;
                true
            }
            _ => false,
        }
    }

    /// A question: shown until `expires_at` or its `confirm_done`. False (nothing shown) when
    /// it has expired already (a late event). A newer question replaces the one on screen; the
    /// same one again (the brain's replay) keeps its tap and its blink.
    pub fn confirm(
        &mut self,
        id: i64,
        text: String,
        names: Vec<String>,
        expires_at: i64,
        needs_pin: bool,
        now_unix: f64,
    ) -> bool {
        if (expires_at as f64) <= now_unix {
            return false;
        }
        if let Some(old) = self.ask.as_ref().filter(|a| a.id != id) {
            self.closed = Some(Closed {
                id: old.id,
                yes: None,
                via: "replaced".into(),
            });
        }
        let keep = self.ask.take().filter(|a| a.id == id);
        self.ask = Some(AskCard {
            id,
            text,
            names,
            expires_at,
            needs_pin,
            takes_long: keep.as_ref().is_some_and(|a| a.takes_long),
            cancels: keep.as_ref().is_some_and(|a| a.cancels),
            for_good: keep.as_ref().is_some_and(|a| a.for_good),
            past: keep.as_ref().is_some_and(|a| a.past),
            since: keep.as_ref().map_or(now_unix, |a| a.since),
            tapped: keep.as_ref().and_then(|a| a.tapped),
            pending_until_ms: keep.as_ref().and_then(|a| a.pending_until_ms),
            tapped_yes: keep.as_ref().is_some_and(|a| a.tapped_yes),
            undo_wanted: keep.as_ref().is_some_and(|a| a.undo_wanted),
            not_scheduled: keep.is_some_and(|a| a.not_scheduled),
        });
        true
    }

    /// The question `id`, just come, is about a command for later: after its yes Home Assistant
    /// may take [`WORKING_WAIT_S`].
    pub fn takes_long(&mut self, id: i64) {
        if let Some(a) = self.ask.as_mut().filter(|a| a.id == id) {
            a.takes_long = true;
        }
    }

    /// The question `id`, just come, is whether to cancel commands for later: "cancel" is a yes.
    pub fn cancels(&mut self, id: i64) {
        if let Some(a) = self.ask.as_mut().filter(|a| a.id == id) {
            a.cancels = true;
        }
    }

    /// What the yes to the question `id`, just come, does cannot be put back: no Cancel once it is
    /// being carried out.
    pub fn for_good(&mut self, id: i64) {
        if let Some(a) = self.ask.as_mut().filter(|a| a.id == id) {
            a.for_good = true;
        }
    }

    /// A spoken yes to `id` was received (`confirm_pending`): the window works ("Doing it…",
    /// Cancel = no) until `until_ms`. False when that question is not on screen.
    pub fn pending(&mut self, id: i64, until_ms: i64) -> bool {
        match self.ask.as_mut().filter(|a| a.id == id) {
            Some(a) => {
                a.pending_until_ms = Some(until_ms);
                true
            }
            None => false,
        }
    }

    /// The question `id` is over (`confirm_done`): the card closes. After a yes, the devices
    /// that did not do it (`failed`, already worded: "Tapparella: non riuscito") stay as a card
    /// without Undo. True if it was the one on screen.
    pub fn confirm_done(
        &mut self,
        id: i64,
        yes: Option<bool>,
        via: &str,
        failed: Vec<String>,
        now: Instant,
    ) -> bool {
        let said = self
            .ask
            .as_ref()
            .is_some_and(|a| a.id == id && a.not_scheduled);
        if yes == Some(true) && !said {
            for line in failed {
                self.changed(id, line, false, now);
            }
        }
        if self.ask.as_ref().is_some_and(|a| a.id == id) {
            if let Some(a) = self.ask.take().filter(|a| yes == Some(true) && a.working()) {
                self.last_yes = Some((now, a.undo_wanted));
            }
            self.closed = Some(Closed {
                id,
                yes,
                via: via.to_string(),
            });
            return true;
        }
        false
    }

    /// Yes or No touched: the question's id, once (further taps are ignored). The card stays
    /// until the brain says the question is over (after a yes: "Doing it…"). A yes to a question
    /// that needs the PIN is no answer: [`HouseCards::pin_answer`] is.
    pub fn answer(&mut self, now_unix: f64, yes: bool) -> Option<i64> {
        if yes && self.ask.as_ref().is_some_and(|a| a.needs_pin) {
            return None;
        }
        self.tapped(now_unix, yes)
    }

    /// The right PIN was typed for question `id`: its yes, as [`HouseCards::answer`].
    pub fn pin_answer(&mut self, id: i64, now_unix: f64) -> Option<i64> {
        self.ask.as_ref().filter(|a| a.id == id && a.needs_pin)?;
        self.tapped(now_unix, true)
    }

    fn tapped(&mut self, now_unix: f64, yes: bool) -> Option<i64> {
        let a = self.ask.as_mut()?;
        if a.tapped.is_some() || a.working() {
            return None;
        }
        a.tapped = Some(now_unix);
        a.tapped_yes = yes;
        Some(a.id)
    }

    /// A new subscription to the brain: the question on screen is forgotten (the brain replays
    /// it if it is still open).
    pub fn clear_question(&mut self) {
        if let Some(a) = self.ask.take() {
            self.closed = Some(Closed {
                id: a.id,
                yes: None,
                via: "brain".into(),
            });
        }
    }

    /// The brain went away: a yes it was carrying out will not be heard of again. A question
    /// still open stays until its time (the brain may be back, and replay it).
    pub fn brain_gone(&mut self) {
        if self.ask.as_ref().is_some_and(AskCard::working) {
            self.clear_question();
        }
    }

    /// The last question that left the screen, once.
    pub fn take_closed(&mut self) -> Option<Closed> {
        self.closed.take()
    }

    /// "Undo" touched: the commands, the card closed.
    pub fn undo(&mut self) -> Option<Vec<Command>> {
        match self.done.take() {
            Some(d) if d.undo => Some(d.commands),
            other => {
                self.done = other;
                None
            }
        }
    }

    /// Cards whose time is over go, and the Cancel of what cannot be put back: true if one went.
    pub fn tick(&mut self, now: Instant, now_unix: f64) -> bool {
        let mut gone = false;
        if self.done.as_ref().is_some_and(|d| now >= d.until) {
            self.done = None;
            gone = true;
        }
        if let Some(d) = self.done.as_mut() {
            if d.popup_until.is_some_and(|u| now >= u) {
                d.popup_until = None;
                gone = true;
            }
        }
        let now_ms = (now_unix * 1000.0) as i64;
        if let Some(a) = self.ask.as_mut().filter(|a| a.for_good && !a.past) {
            a.past = a.working() && !a.can_cancel(now_ms);
            gone |= a.past;
        }
        if let Some(id) = self
            .ask
            .as_ref()
            .filter(|a| now_unix >= a.gives_up_at())
            .map(|a| a.id)
        {
            self.closed = Some(Closed {
                id,
                yes: None,
                via: "screen".into(),
            });
            self.ask = None;
            gone = true;
        }
        gone
    }

    /// The question's time left, 1 (just asked) to 0 (expired): the countdown's length.
    pub fn ask_left(&self, now_unix: f64) -> f32 {
        let Some(a) = &self.ask else { return 0.0 };
        let total = (a.expires_at as f64 - a.since).max(1.0);
        ((a.expires_at as f64 - now_unix) / total).clamp(0.0, 1.0) as f32
    }
}

impl DoneCard {
    /// Its commands are for later: its Undo is a "Cancel".
    pub fn for_later(&self) -> bool {
        self.commands[0].is_later()
    }

    /// What the card and the pop-up say: (card line, pop-up name, pop-up state). One command:
    /// its line, its name and state. A group: "<first> and N more: <state>" on the card
    /// (`more` is the locale's "{name} e altri {n}"), on the pop-up the names one per line, at
    /// most [`POPUP_NAMES`] then "and N more" (`others`, "e altri {n}"), the state when they all
    /// agree.
    pub fn texts(&self, more: &str, others: &str) -> (String, String, String) {
        let parts: Vec<(&str, &str)> = self.lines.iter().map(|l| split_line(l)).collect();
        if parts.len() == 1 {
            let (n, s) = parts[0];
            return (self.lines[0].clone(), n.to_string(), s.to_string());
        }
        let state = if parts.iter().all(|p| p.1 == parts[0].1) {
            parts[0].1
        } else {
            ""
        };
        let first = more
            .replace("{name}", parts[0].0)
            .replace("{n}", &(parts.len() - 1).to_string());
        let card = if state.is_empty() {
            first
        } else {
            format!("{first}: {state}")
        };
        let mut names: Vec<String> = parts.iter().map(|p| p.0.to_string()).collect();
        if names.len() > POPUP_NAMES {
            let rest = names.len() - (POPUP_NAMES - 1);
            names.truncate(POPUP_NAMES - 1);
            names.push(others.replace("{n}", &rest.to_string()));
        }
        (card, names.join("\n"), state.to_string())
    }
}

/// The pop-up's two lines from the card's line ([`done_line`]): "Luce cucina: spento" →
/// ("Luce cucina", "spento"); a line without a state is all name.
pub fn split_line(line: &str) -> (&str, &str) {
    line.rsplit_once(": ").unwrap_or((line, ""))
}

/// The card's line: the entity's name and its state now, in the user's words ("Luce cucina:
/// spenta" comes from the locale's `house_state_off`). `word` gives a locale word or None when
/// the locale has no such key. Without a state (Home Assistant had not updated it yet) the
/// service says what it should be; an unknown one is just "done".
pub fn done_line(
    name: &str,
    state: Option<&str>,
    service: &str,
    word: &dyn Fn(&str) -> Option<String>,
) -> String {
    let by_service = || {
        let s = match service {
            "turn_on" => "on",
            "turn_off" => "off",
            "open_cover" | "open_valve" => "open",
            "close_cover" | "close_valve" => "closed",
            "create_event" => "created",
            _ => return None,
        };
        word(&format!("house_state_{s}"))
    };
    let what = match state {
        Some(s) if !s.is_empty() => word(&format!("house_state_{s}"))
            .or_else(by_service)
            .unwrap_or_else(|| s.to_string()),
        _ => by_service()
            .or_else(|| word("house_done"))
            .unwrap_or_default(),
    };
    if what.is_empty() {
        name.to_string()
    } else if name.is_empty() {
        what
    } else {
        format!("{name}: {what}")
    }
}

/// Do not disturb (UiCommand::DoNotDisturb): until a unix time, or off.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Dnd {
    until: Option<u64>,
}

impl Dnd {
    pub fn set(&mut self, until: Option<u64>) {
        self.until = until;
    }

    pub fn until(&self) -> Option<u64> {
        self.until
    }

    pub fn active(&self, now_unix: u64) -> bool {
        self.until.is_some_and(|u| now_unix < u)
    }

    /// Its time ran out: off now (true once, to redraw).
    pub fn expire(&mut self, now_unix: u64) -> bool {
        if self.until.is_some_and(|u| now_unix >= u) {
            self.until = None;
            return true;
        }
        false
    }
}

/// The next time the local clock reads `hour`:00 after `now` (unix seconds; `gmtoff` = the
/// local offset from UTC in seconds): the control center's do not disturb lasts until the
/// morning (the night's end hour), as a phone's "until tomorrow morning".
pub fn next_hour(now: i64, gmtoff: i64, hour: u32) -> i64 {
    let local = now + gmtoff;
    let day = local.div_euclid(86_400) * 86_400;
    let mut at = day + hour as i64 * 3600;
    if at <= local {
        at += 86_400;
    }
    at - gmtoff
}

/// What the user can say, by group (Altro → "What to say"): the locale's keys of each group's
/// title and examples, and its icon in ui/pages/more.slint.
pub const WHAT_GROUPS: [(&str, &str); 8] = [
    ("time", "timer"),
    ("alarms", "alarm"),
    ("reminders", "calendar-clock"),
    ("lists", "cart"),
    ("house", "view-dashboard"),
    ("recipes", "chef-hat"),
    ("music", "music-note"),
    ("screen", "screen"),
];

/// The page's rows: (icon, title, examples), `{name}` replaced by the character's.
pub fn what_rows(word: &dyn Fn(&str) -> String, name: &str) -> Vec<(String, String, String)> {
    // Each sentence in the language's quotes ("«{s}»").
    let quote = word("what_quote");
    WHAT_GROUPS
        .iter()
        .map(|(key, icon)| {
            (
                icon.to_string(),
                word(&format!("what_{key}")).replace("{name}", name),
                word(&format!("what_{key}_say"))
                    .replace("{name}", name)
                    .split('|')
                    .map(|s| quote.replace("{s}", s.trim()))
                    .collect::<Vec<_>>()
                    .join("   "),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests;
