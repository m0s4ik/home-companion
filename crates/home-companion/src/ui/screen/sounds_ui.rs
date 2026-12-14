// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The screen's side of the background sounds (crate::sounds, drawn through
//! ui/sounds_view.rs): the widget's Sounds page, the Sounds page, More's Sounds tile.
//!
//! - **What it knows** comes as `UiCommand::Sounds` events: the status (after every command,
//!   and while the sleep timer counts), and the refusals, said for a few seconds on a short
//!   line over the home and the Sounds page.
//! - **What it asks** goes to the core as `UiEvent::Sounds` commands: a pad or a tile toggles
//!   its sound, a level bar sets its level, a timer choice starts the sleep timer (the one lit
//!   cancels it), All off. Nothing is drawn ahead: the status that comes back lights the pads.

use std::time::Duration;

use slint::Timer;

use super::{Screen, Ui};
use crate::core::UiEvent;
use crate::sounds::{Command, Event, Refusal, Status};
use crate::ui::sounds_view::{self, SoundsSource};

/// How long a refusal's short line stays.
const NOTICE_FOR: Duration = Duration::from_secs(4);

/// What the screen holds of the sounds.
#[derive(Default)]
pub(in crate::ui::screen) struct SoundsUi {
    pub status: Status,
    /// The sleep timer chosen last (minutes; lit while a timer runs).
    pub chosen: u32,
    pub notice_timer: Timer,
}

/// A refusal's words, for the ones worth a line on the screen.
fn notice_key(r: &Refusal) -> Option<&'static str> {
    match r {
        Refusal::TooMany => Some("sounds_too_many"),
        Refusal::Unavailable(_) => Some("sounds_unavailable"),
        Refusal::NotSaved => Some("sounds_not_saved"),
        Refusal::NothingOn | Refusal::Unknown(_) | Refusal::Disabled => None,
    }
}

impl<S: Screen> Ui<S> {
    /// The widget's page (None: the sounds off on this device, or no status yet).
    pub(super) fn sounds_source(&self) -> Option<SoundsSource> {
        if !self.opts.sounds {
            return None;
        }
        let l = self.locale.borrow();
        sounds_view::source(&self.sounds.borrow().status, &|k| l.text(k).to_string())
    }

    /// An event of the sounds.
    pub(super) fn on_sounds_event(&self, e: Event) {
        match e {
            Event::Status(s) => {
                self.sounds.borrow_mut().status = s;
                self.refresh_sounds();
                self.refresh_widget();
            }
            Event::Refused(r) => {
                log::info!(event = "sounds_ui"; "sounds: refused {r:?}");
                let Some(key) = notice_key(&r) else { return };
                let line = self.locale.borrow().text(key).to_string();
                self.screen.set_sounds_notice(&line);
                let w = self.this.borrow().clone();
                self.sounds.borrow().notice_timer.start(
                    slint::TimerMode::SingleShot,
                    NOTICE_FOR,
                    move || {
                        if let Some(ui) = w.upgrade() {
                            ui.screen.set_sounds_notice("");
                        }
                    },
                );
            }
        }
    }

    /// A control of the widget or the Sounds page: ("toggle", key), ("timer", minutes),
    /// ("all-off", "").
    pub(super) fn sounds_action(&self, action: &str, arg: &str) {
        let cmd = match action {
            "toggle" => Some(Command::Toggle(arg.to_string())),
            "all-off" => Some(Command::AllOff),
            "timer" => arg.parse::<u32>().ok().map(|m| {
                let mut s = self.sounds.borrow_mut();
                let lit = if s.status.timer.is_some() {
                    s.chosen
                } else {
                    0
                };
                let c = sounds_view::timer_command(m, lit);
                s.chosen = if matches!(c, Command::Timer(Some(_))) {
                    m
                } else {
                    0
                };
                c
            }),
            _ => None,
        };
        log::info!(event = "sounds_ui"; "sounds: {action} {arg}");
        if let Some(c) = cmd {
            self.send(UiEvent::Sounds(c));
        }
    }

    /// A command from the browser panel (an order, a level): shown at once (the sounds' own
    /// status brings the same a moment later), then the core does it.
    pub(super) fn sounds_from_panel(&self, c: Command) {
        let after = crate::panel::sounds_ops::status_after(&self.sounds.borrow().status, &c);
        if let Some(s) = after {
            self.on_sounds_event(Event::Status(s));
        }
        self.send(UiEvent::Sounds(c));
    }

    /// A level bar of the Sounds page moved.
    pub(super) fn sounds_level(&self, key: &str, level: i32) {
        self.send(UiEvent::Sounds(Command::Level {
            key: key.to_string(),
            level: level.clamp(0, 100) as u8,
        }));
    }

    /// The Sounds page and More's Sounds tile.
    pub(super) fn refresh_sounds(&self) {
        let l = self.locale.borrow();
        let t = |k: &str| l.text(k).to_string();
        let s = self.sounds.borrow();
        let page = sounds_view::page(&s.status, s.chosen, &t);
        self.screen.set_sounds(&page);
        let shown = self.opts.sounds && !s.status.sounds.is_empty();
        self.screen
            .set_sounds_tile(shown, &sounds_view::tile_line(&s.status, &t));
    }
}
