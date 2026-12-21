// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The screen's side of the background sounds (crate::sounds, drawn through
//! ui/sounds_view.rs): the widget's Sounds page and the Sounds page.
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
    /// The level sent last (a dragged bar moves many times within one integer).
    pub last_level: Option<(String, u8)>,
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
                let mut ss = self.sounds.borrow_mut();
                // A level set elsewhere (the panel, the voice): the same value from the bar is
                // a change again.
                let differs = ss
                    .last_level
                    .as_ref()
                    .is_some_and(|(k, l)| s.sounds.iter().any(|x| &x.key == k && x.level != *l));
                if differs {
                    ss.last_level = None;
                }
                ss.status = s;
                drop(ss);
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
                sounds_view::timer_command(m, sounds_view::lit(&self.sounds.borrow().status))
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
        let level = level.clamp(0, 100) as u8;
        let this = Some((key.to_string(), level));
        if std::mem::replace(&mut self.sounds.borrow_mut().last_level, this.clone()) == this {
            return;
        }
        self.send(UiEvent::Sounds(Command::Level {
            key: key.to_string(),
            level,
        }));
    }

    /// The Sounds page.
    pub(super) fn refresh_sounds(&self) {
        let l = self.locale.borrow();
        let t = |k: &str| l.text(k).to_string();
        let s = self.sounds.borrow();
        let page = sounds_view::page(&s.status, &t);
        self.screen.set_sounds(&page);
    }
}
