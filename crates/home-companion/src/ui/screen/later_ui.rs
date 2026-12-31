// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The screen's side of the house commands for later ([`crate::ui::later`]): the page "Scheduled"
//! (with this device's reminders), the card of one just made, and what happens to them (the
//! brain's `later` events).
//!
//! - The list is asked for when the page opens, after anything that changes it and when the next
//!   one was due; for the count on More's tile, once a minute at most. A brain that is away, Home
//!   Assistant that does not answer and a user who may not see them are said on the page; the
//!   reminders, which are the brain's own, stay.
//! - The page is free with the device held to its room ("Only its own room"): the list changes
//!   nothing and shows no more than the board. Cancelling a command that is not wholly about the
//!   room takes the PIN (the brain says which: `pin`), once for each: it opens nothing else.
//! - What was not carried out (`missed`, `failed`) is a card without a sound, which waits for its
//!   OK; what could not be made after a yes is told aloud too: the yes said that it would run.

use std::rc::Rc;
use std::time::Instant;

use serde_json::Value;

use super::room_lock_ui::Wanted;
use super::{Screen, Ui};
use crate::brain_link::{self, Later, Via};
use crate::core::UiEvent;
use crate::ui::backlight::WakeSource;
use crate::ui::house::{Command, DoneCard, split_line};
use crate::ui::later::{self, Cancelled, Touch};

pub(super) const PAGE: &str = "reminders";

impl<S: Screen> Ui<S> {
    pub(super) fn wire_later(self: &Rc<Self>) {
        let ui = Rc::downgrade(self);
        self.screen.on_later_touched(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.later_touched(&id);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_later_again(move || {
            if let Some(ui) = ui.upgrade() {
                ui.read_later();
            }
        });
        if self.brain.is_none() {
            self.scheduled.borrow_mut().brain(false);
        }
        self.show_later();
    }

    /// The page as it is now, and the count on More's tile.
    pub(super) fn show_later(&self) {
        if self.opts.demo.is_some() {
            return;
        }
        let l = self.locale.borrow();
        let s = self.scheduled.borrow();
        self.screen
            .set_later(&s.view(&l, &self.character.name, self.now() as i64));
        let mut d = self.desk.borrow_mut();
        let coming = d.memories.jobs.len() + s.coming();
        let tile = super::scheduled_tile(&l, coming);
        if d.memories.present && d.memories.reminders_tile != tile {
            d.memories.reminders_tile = tile;
            self.screen.set_memories(&d.memories);
        }
        self.show_agenda_tile(coming);
    }

    /// Asks the brain for the list, now or as soon as the one on its way is here.
    pub(super) fn read_later(&self) {
        let Some(b) = &self.brain else { return };
        if self.scheduled.borrow_mut().read() {
            b.send_later(brain_link::later_list());
        }
        self.show_later();
    }

    /// The page opened: nothing half asked stays from the last time.
    pub(super) fn scheduled_opened(&self) {
        self.scheduled.borrow_mut().opened();
        self.read_later();
    }

    /// More opened: its tile counts them.
    pub(super) fn later_for_tile(&self) {
        let Some(b) = &self.brain else { return };
        if self.scheduled.borrow_mut().read_for_tile(Instant::now()) {
            b.send_later(brain_link::later_list());
        }
    }

    /// Something changed them: a page that shows them reads them again, the others when they open.
    fn later_changed(&self) {
        if matches!(self.screen.get_page().as_str(), PAGE | "altro") {
            self.read_later();
        } else {
            self.scheduled.borrow_mut().outdated();
            self.show_later();
        }
    }

    /// The brain came or went.
    pub(super) fn later_brain(&self, present: bool) {
        self.scheduled.borrow_mut().brain(present);
        if present && self.screen.get_page() == PAGE {
            self.read_later();
        } else {
            self.show_later();
        }
    }

    /// Every poll: "Sure?" goes back, and the page follows the commands that ran.
    pub(super) fn poll_later(&self) {
        if self.scheduled.borrow_mut().tick(Instant::now()) {
            self.show_later();
        }
        let stale = self
            .scheduled
            .borrow()
            .stale(Instant::now(), self.now() as i64);
        if stale && self.screen.get_page() == PAGE {
            self.read_later();
        }
    }

    // ---- Cancelling ----------------------------------------------------------------------------

    fn later_touched(&self, id: &str) {
        let touch = self.scheduled.borrow_mut().touched(id, Instant::now());
        match touch {
            Touch::Cancel(id) => self.cancel_later(&id, None, Via::Screen),
            Touch::Pin(id, name) => self.ask_pin(Wanted::CancelLater {
                commands: vec![(id, name)],
                on_page: true,
            }),
            Touch::Nothing => {}
        }
        self.show_later();
    }

    /// Cancels the command `id`, touched on its row or on a `card` that calls it so.
    pub(super) fn cancel_later(&self, id: &str, card: Option<&str>, via: Via) {
        let Some(b) = &self.brain else { return };
        if self.scheduled.borrow_mut().cancelling(id, card) {
            log::info!(event = "later_cancel", via = via.as_str(); "for later: cancel {id}");
            b.send_later(brain_link::later_cancel(id, via));
        }
        self.show_later();
    }

    /// "Cancel" on the card of commands just made for later.
    pub(super) fn cancel_card(&self, card: &DoneCard) {
        let mut pin = false;
        let commands: Vec<(String, String)> = card
            .commands
            .iter()
            .zip(&card.lines)
            .filter_map(|(c, line)| match c {
                Command::Later { id, pin: p } => {
                    pin |= p;
                    Some((id.clone(), split_line(line).0.to_string()))
                }
                Command::Ran(_) => None,
            })
            .collect();
        if pin {
            // The card stays, small, until they are cancelled: without the PIN they run.
            self.house.borrow_mut().close_popup();
            self.render_house();
            self.ask_pin(Wanted::CancelLater {
                commands,
                on_page: false,
            });
            return;
        }
        self.house.borrow_mut().undo();
        for (id, name) in commands {
            self.cancel_later(&id, Some(&name), Via::Screen);
        }
        self.render_house();
    }

    /// The answer to a request about them.
    pub(super) fn later_reply(&self, req: &Value, answer: Option<&Value>) {
        if req["cmd"] == "later.list" {
            log::info!(event = "later_list", ok = answer.is_some_and(|a| a["ok"] == true),
                count = answer.and_then(|a| a["items"].as_array()).map_or(0, Vec::len);
                "for later: the list");
            let again = self.scheduled.borrow_mut().listed(answer, Instant::now());
            if again && let Some(b) = &self.brain {
                b.send_later(brain_link::later_list());
            }
            self.show_later();
            return;
        }
        let id = req["id"].as_str().unwrap_or_default();
        let got = self
            .scheduled
            .borrow_mut()
            .cancelled(id, answer, self.room_locked());
        log::info!(event = "later_cancelled", ok = got == Cancelled::Gone; "for later: {id}: {got:?}");
        match got {
            Cancelled::Gone => {
                if self.house.borrow_mut().unscheduled(id) {
                    self.render_house();
                }
            }
            Cancelled::Pin { id, name, on_page } => self.ask_pin(Wanted::CancelLater {
                commands: vec![(id, name)],
                on_page,
            }),
            Cancelled::OnRow => self.send(UiEvent::Failed),
            Cancelled::Say(name, code) => {
                self.send(UiEvent::Failed);
                let text = later::not_cancelled(&self.locale.borrow(), &code);
                self.later_card(name, text);
            }
        }
        self.later_changed();
    }

    // ---- What happens to them ------------------------------------------------------------------

    /// A `later` event of the brain.
    pub(super) fn later_event(&self, e: Later) {
        let now = Instant::now();
        match e {
            Later::Set {
                id,
                name,
                when,
                repeat,
                pin,
            } => {
                let line = {
                    let l = self.locale.borrow();
                    let when = later::when_line(&l, when, &repeat, self.now() as i64);
                    format!("{name}: {when}")
                };
                log::info!(event = "later_set", id = id.as_str(), at = when, pin = pin; "for later: {line}");
                if !self.house.borrow_mut().scheduled(id, line, pin, now) {
                    self.send(UiEvent::LaterSet);
                    self.motion.borrow_mut().seq.done(now);
                }
                // Cancel was touched while it was being made: not wanted any more.
                if self.house.borrow_mut().take_undo_now() {
                    self.undo_done();
                } else {
                    self.wake(WakeSource::Conversation);
                    self.render_house();
                }
            }
            Later::Cancelled { id } => {
                log::info!(event = "later_gone", id = id.as_str(); "for later: {id} is cancelled");
                self.scheduled.borrow_mut().gone(&id);
                if self.house.borrow_mut().unscheduled(&id) {
                    self.render_house();
                }
            }
            Later::DidNotRun {
                id,
                name,
                when,
                failed,
            } => {
                log::warn!(event = "later_not_run", id = id.as_str(), at = when, failed = failed; "for later: {name} did not run");
                let text = later::not_run(&self.locale.borrow(), when, failed, self.now() as i64);
                self.later_card(name, text);
            }
            Later::NotSet { name, why } => {
                log::warn!(event = "later_not_set", why = why.as_str(); "for later: {name} was not made ({why})");
                self.house.borrow_mut().not_scheduled();
                let text = later::not_set(&self.locale.borrow(), &why);
                self.later_undone(name, text);
            }
            Later::NotCancelled { name, why } => {
                log::warn!(event = "later_not_cancelled", why = why.as_str(); "for later: {name} was not cancelled ({why})");
                self.house.borrow_mut().not_scheduled();
                let text = later::not_cancelled(&self.locale.borrow(), &why);
                self.later_undone(name, text);
            }
            Later::NotAsked { question } => {
                log::info!(event = "later_not_asked"; "not asked, another question waits: {question}");
                let text = self.locale.borrow().text("later_not_asked").to_string();
                self.later_undone(question, text);
            }
        }
        self.later_changed();
    }

    /// What was asked for and is not done: said aloud (after the question on the screen, if one
    /// waits) and left on a card.
    fn later_undone(&self, title: String, text: String) {
        self.send(UiEvent::LaterNotSet(format!("{title}: {text}")));
        self.wake(WakeSource::Conversation);
        self.later_card(title, text);
    }

    /// A card on the home until its OK, next to the reminders'; a touch on it opens the page.
    fn later_card(&self, title: String, text: String) {
        {
            let mut d = self.desk.borrow_mut();
            // Below zero: not one of the brain's reminders, nothing to tell it at the OK.
            let id = d.reminders.iter().map(|r| r.0).fold(0, i64::min) - 1;
            d.reminders.push((id, title, text));
        }
        self.refresh_home();
    }
}

#[cfg(test)]
mod tests;

/// The "Scheduled" tile in More: how many reminders and commands for later are to come.
pub(super) fn scheduled_tile(l: &locale::Locale, n: usize) -> String {
    match n {
        0 => l.text("tile_reminders_none").to_string(),
        n => l.text("tile_reminders").replace("{n}", &n.to_string()),
    }
}
