// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The screen's side of the agenda ([`crate::ui::agenda`]): its page, and the notice before an
//! appointment (off at first): a card among Home Assistant's, whose OK stays here
//! ([`own_card`]), with the reminders' sound. At night the card alone; the core keeps the sound
//! to itself while something rings, somebody talks or do not disturb is on.

use std::rc::Rc;
use std::time::Instant;

use serde_json::json;

use super::{MISSED_ALARM, Screen, Ui, local_hm};
use crate::brain_link::AgendaItem;
use crate::core::UiEvent;
use crate::ha::events::{CardEvent, HaCard};
use crate::settings::Settings;
use crate::settings_model as model;
use crate::ui::agenda;
use crate::ui::backlight::WakeSource;

pub(super) const PAGE: &str = "agenda";

/// A card of the body among Home Assistant's: its OK is none of Home Assistant's business.
pub(super) fn own_card(id: &str) -> bool {
    id.starts_with(MISSED_ALARM) || id.starts_with(agenda::CARD)
}

impl<S: Screen> Ui<S> {
    pub(super) fn wire_agenda(self: &Rc<Self>) {
        let ui = Rc::downgrade(self);
        self.screen.on_agenda_notice_step(move |d| {
            // Whoever may not open the page does not change what is on it.
            if let Some(ui) = ui.upgrade().filter(|ui| ui.page_allowed(PAGE)) {
                let lead = agenda::step(ui.agenda.borrow().lead, d);
                let _ = model::set(&*ui, "agenda_notice", &json!(agenda::lead_key(lead)));
            }
        });
        self.agenda.borrow_mut().lead = self.settings.as_ref().map_or(0, Settings::agenda_notice);
        self.show_agenda_notice();
    }

    pub(super) fn show_agenda_notice(&self) {
        let l = self.locale.borrow();
        let lead = self.agenda.borrow().lead;
        self.screen
            .set_agenda_notice(&agenda::lead_text(lead, l.text("agenda_notice_off")));
    }

    /// The lead chosen, here or in the browser panel.
    pub(super) fn agenda_notice_set(&self, lead: u32) {
        log::info!(event = "agenda_notice", minutes = lead; "agenda: a notice {lead} min before (0: none)");
        self.agenda.borrow_mut().lead = lead;
        self.show_agenda_notice();
        self.agenda_look();
    }

    /// The page as it is now, when it is on screen.
    pub(super) fn refresh_agenda(&self) {
        if self.screen.get_page() != PAGE {
            return;
        }
        let l = self.locale.borrow();
        let a = self.agenda.borrow();
        let now = self.now() as i64;
        let (rows, cut) = agenda::rows(a.items.as_deref().unwrap_or(&[]), now, &l, &local_hm);
        self.screen.set_agenda(
            &rows,
            &a.note(&l, &local_hm),
            &a.empty(&l, self.has_calendars()),
            if a.more || cut {
                l.text("agenda_more")
            } else {
                ""
            },
        );
    }

    fn has_calendars(&self) -> bool {
        self.opts.demo.is_some() || !self.choice.borrow().known.calendar.is_empty()
    }

    pub(super) fn refresh_agenda_tile(&self) {
        let jobs = self.desk.borrow().memories.jobs.len();
        self.show_agenda_tile(jobs + self.scheduled.borrow().coming());
    }

    /// More's tile and the tabs: the agenda is there when Home Assistant has calendars.
    /// `scheduled`: the reminders and the commands still to come.
    pub(super) fn show_agenda_tile(&self, scheduled: usize) {
        let l = self.locale.borrow();
        let a = self.agenda.borrow();
        let today =
            a.items.as_deref().map(
                |i| match agenda::left_today(i, self.now() as i64, &local_hm) {
                    0 => l.text("agenda_tile_none").to_string(),
                    n => l.text("agenda_tile_today").replace("{n}", &n.to_string()),
                },
            );
        let later = (scheduled > 0).then(|| {
            l.text("agenda_tile_scheduled")
                .replace("{n}", &scheduled.to_string())
        });
        let text: Vec<String> = today.into_iter().chain(later).collect();
        self.screen
            .set_agenda_tile(self.has_calendars(), &text.join(" · "));
    }

    /// The brain read the calendars.
    pub(super) fn agenda_read(&self, items: Vec<AgendaItem>, more: bool) {
        {
            let mut a = self.agenda.borrow_mut();
            (a.items, a.more) = (Some(items), more);
        }
        self.refresh_agenda();
        self.refresh_agenda_tile();
        self.agenda_look();
    }

    pub(super) fn agenda_link(&self, up: bool) {
        self.agenda.borrow_mut().link(up, self.now() as i64);
        self.refresh_agenda();
    }

    /// The brain, which reads the calendars, came or went.
    pub(super) fn agenda_brain(&self, up: bool) {
        self.agenda.borrow_mut().brain(up, self.now() as i64);
        self.refresh_agenda();
    }

    /// Every minute, and when the agenda or the lead changes: the notices due.
    pub(super) fn agenda_look(&self) {
        let (due, gone) = self.agenda.borrow_mut().look(self.now() as i64);
        if due.is_empty() && gone.is_empty() {
            return;
        }
        let mut sounds = false;
        {
            let l = self.locale.borrow();
            let mut d = self.desk.borrow_mut();
            for id in gone {
                d.ha_cards.apply(CardEvent::Dismiss(id), Instant::now());
            }
            for n in due {
                log::info!(event = "agenda_notice", sound = n.sounds; "agenda: the notice of an appointment");
                sounds |= n.sounds;
                let title = l.text("agenda_notice_card");
                let card = HaCard {
                    id: Some(n.id),
                    title: Some(title.replace("{t}", &local_hm(n.start).0)),
                    text: agenda::title_of(&n.title, &l),
                    icon: Some("mdi:calendar-clock".into()),
                    seconds: Some(n.seconds),
                    quiet: !n.sounds,
                    ..Default::default()
                };
                d.ha_cards.apply(CardEvent::Show(card), Instant::now());
            }
        }
        // One sound for all of them, and by day only, as Home Assistant's cards.
        if sounds && !self.desk.borrow().night_now {
            self.wake(WakeSource::Conversation);
            self.send(UiEvent::Reminder);
        }
        self.refresh_home();
    }

    /// A page asked by voice (UiCommand::Page): it opens over whatever is there, and its way back
    /// is the home. Behind the PIN it asks for that first, as with a touch.
    pub(super) fn open_page(self: &Rc<Self>, page: &str) {
        if super::super::webview::visible() {
            super::super::webview::request_home();
        }
        self.wake(WakeSource::Conversation);
        self.screen.set_control_open(false);
        // Not a page left alone since who knows when.
        self.desk.borrow_mut().touched = Some(Instant::now());
        if self.screen.get_page() != page {
            self.screen.set_page_back("home");
            self.screen.set_page(page);
            self.on_page(page);
        }
    }
}

#[cfg(test)]
mod tests;
