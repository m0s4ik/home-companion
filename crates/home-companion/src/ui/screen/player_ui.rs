// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The screen's side of Music Assistant's player (crate::sendspin): Settings → Advanced → Music Assistant (the
//! switch, who may play here with Forget) and the question about a new server.
//!
//! The question comes when the screen is free for it ([`Ui::sync_player`]) and leaves it to an alarm, a
//! conversation, the intercom: then it waits, as one that came at night does. The player counts its time
//! while it is on the screen and closes it; no answer is a no. The answer is a finger's on the device: no
//! voice comes here, and the remote screen neither shows it nor touches it (remote_ui.rs). With the
//! device held to its room it is the PIN (room_lock_ui.rs).
//!
//! What plays is on the music page, as every other music.

use std::rc::Rc;
use std::time::{Duration, Instant};

use super::panel_ui::ASK_READY_AFTER;
use super::{Screen, Ui, WakeSource, word};
use crate::core::UiEvent;
use crate::sendspin::{Approved, Event, FromScreen, Status};
use crate::settings_model::Change;
use crate::ui::PlayerView;

pub(super) const ASK: &str = "player-ask";
/// A Forget touched once waits this long for its second touch.
const ARMED_FOR: Duration = Duration::from_secs(3);

/// What the screen keeps of it.
#[derive(Default)]
pub(super) struct PlayerUi {
    pub(super) on: bool,
    status: Status,
    /// The servers that wait for an answer, the oldest first: id and name.
    asks: Vec<(String, String)>,
    /// The one whose question is on the screen.
    shown: Option<String>,
    /// The server whose Forget was touched once, and when.
    armed: Option<(String, Instant)>,
    /// Makes the question's buttons answer after a moment.
    timer: slint::Timer,
}

impl PlayerUi {
    pub(super) fn new(on: bool) -> PlayerUi {
        PlayerUi {
            on,
            ..Default::default()
        }
    }
}

impl<S: Screen> Ui<S> {
    pub(super) fn wire_player(self: &Rc<Self>) {
        let ui = Rc::downgrade(self);
        self.screen.on_player_toggled(move |on| {
            if let Some(ui) = ui.upgrade() {
                crate::settings_model::commit(&*ui, Change::MusicAssistant(on));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_player_forget(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.player_forget(&id);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_player_answered(move |yes| {
            if let Some(ui) = ui.upgrade() {
                ui.player_answered(yes);
            }
        });
    }

    fn to_player(&self, e: FromScreen) {
        self.send(UiEvent::Player(e));
    }

    /// Switched on or off on the screen (settings_model::Change::MusicAssistant).
    pub(super) fn player_switched(&self, on: bool) {
        self.player.borrow_mut().on = on;
        self.to_player(FromScreen::On(on));
        self.refresh_player();
    }

    /// What the player says that is not music.
    pub(super) fn on_player_event(&self, e: Event) {
        match e {
            Event::Consent { server_id, name } => {
                let mut p = self.player.borrow_mut();
                p.asks.retain(|(id, _)| *id != server_id);
                p.asks.push((server_id, name));
            }
            Event::ConsentOver { server_id } => self.player_ask_over(&server_id),
            Event::Status(s) => {
                self.player.borrow_mut().status = s;
                self.refresh_player();
            }
            Event::Down => {
                let shown = {
                    let mut p = self.player.borrow_mut();
                    p.status.listening = false;
                    p.asks.clear();
                    p.shown.clone()
                };
                if let Some(id) = shown {
                    self.player_ask_over(&id);
                }
                self.refresh_player();
            }
            // The core's.
            Event::Now(_) | Event::Gone | Event::Left | Event::Volume(_) => return,
        }
        self.sync_player();
    }

    // ---- The question ----

    /// The question on the screen when it may be, off it when it may not. Every second, and after every
    /// command of the core: an alarm that starts finds the screen free.
    pub(super) fn sync_player(&self) {
        let (next, shown) = {
            let p = self.player.borrow();
            (p.asks.first().cloned(), p.shown.clone())
        };
        if next.is_none() && shown.is_none() {
            return;
        }
        let free = self.quiet_for_a_question(false, ASK)
            && !self.intercom_window.get()
            && !self.announcing.get()
            && self.desk.borrow().notice.is_none();
        if let Some(id) = shown {
            // Closed under it by another dialog counts too.
            if !free || self.screen.get_dialog() != ASK {
                self.close_player_ask();
                self.to_player(FromScreen::Shown(id, false));
            }
            return;
        }
        let Some((id, name)) = next.filter(|_| free) else {
            return;
        };
        self.player.borrow_mut().shown = Some(id.clone());
        self.screen.set_player_ask(&name);
        // A tap meant for what was on screen a moment ago does not answer it.
        self.screen.set_player_ask_ready(false);
        if let Some(me) = self.this.borrow().upgrade() {
            let w = Rc::downgrade(&me);
            let ready = move || {
                if let Some(ui) = w.upgrade() {
                    ui.screen.set_player_ask_ready(true);
                }
            };
            let once = slint::TimerMode::SingleShot;
            self.player
                .borrow()
                .timer
                .start(once, ASK_READY_AFTER, ready);
        }
        self.screen.set_control_open(false);
        self.screen.set_dialog(ASK);
        self.drop_player_pad();
        self.render_pin();
        self.wake(WakeSource::Setup);
        self.send(UiEvent::Tap);
        self.to_player(FromScreen::Shown(id, true));
    }

    fn close_player_ask(&self) {
        let p = &self.player;
        p.borrow_mut().shown = None;
        p.borrow().timer.stop();
        self.drop_player_pad();
        if self.screen.get_dialog() == ASK {
            self.screen.set_dialog("");
        }
    }

    /// Nobody waits for this answer any more.
    fn player_ask_over(&self, server_id: &str) {
        let shown = {
            let mut p = self.player.borrow_mut();
            p.asks.retain(|(id, _)| id != server_id);
            p.shown.as_deref() == Some(server_id)
        };
        if shown {
            self.close_player_ask();
        }
    }

    /// No or Yes in the dialog.
    pub(super) fn player_answered(&self, yes: bool) {
        if yes && (self.room_locked() || self.remote_pressing()) {
            // The PIN is the Yes then ([`Ui::player_let_in`]); the browser has none.
            log::warn!(event = "sendspin_consent"; "Music Assistant: this Yes is no answer");
            return;
        }
        self.player_decided(yes);
    }

    /// The right PIN under the question: its Yes.
    pub(super) fn player_let_in(&self) {
        self.player_decided(true);
    }

    fn player_decided(&self, yes: bool) {
        let Some(id) = self.player.borrow().shown.clone() else {
            return;
        };
        self.player_ask_over(&id);
        self.to_player(FromScreen::Answer(id, yes));
    }

    // ---- The settings ----

    /// A touch on a server's Forget: the first arms it, the second (within 3 s) forgets it.
    fn player_forget(&self, id: &str) {
        let armed = self.player.borrow_mut().armed.take();
        let sure = armed.is_some_and(|(a, at)| a == id && at.elapsed() < ARMED_FOR);
        if sure {
            self.to_player(FromScreen::Forget(id.into()));
        } else {
            self.player.borrow_mut().armed = Some((id.into(), Instant::now()));
        }
        self.refresh_player();
    }

    /// Every second.
    pub(super) fn tick_player(&self) {
        let late = |(_, at): &mut (String, Instant)| at.elapsed() >= ARMED_FOR;
        if self.player.borrow_mut().armed.take_if(late).is_some() {
            self.refresh_player();
        }
        self.sync_player();
    }

    /// Settings → Advanced → Music Assistant and its row, as they are.
    pub(super) fn refresh_player(&self) {
        let l = self.locale.borrow();
        let p = self.player.borrow();
        let line = match (p.on, p.status.listening) {
            (false, _) => "music_assistant_hint",
            (true, false) => "music_assistant_away",
            (true, true) => "music_assistant_ready",
        };
        let summary = if p.on {
            "panel_access_on"
        } else {
            "panel_access_off"
        };
        self.screen.set_player(&PlayerView {
            on: p.on,
            summary: l.text(summary).into(),
            line: word(&l, line, &self.character.name).replace("{player}", &p.status.name),
            servers: p.status.servers.clone(),
            armed: p.armed.as_ref().map(|a| a.0.clone()).unwrap_or_default(),
        });
    }

    /// The pictures (`--state settings-player*`, `player-ask`).
    pub(super) fn demo_player(&self, which: &str) {
        let l = self.locale.borrow();
        {
            let mut p = self.player.borrow_mut();
            p.on = which != "off";
            p.status.listening = true;
            p.status.name = l.sample("player_name").into();
            if which == "servers" {
                let server = |id: &str, name: &str| Approved {
                    server_id: id.into(),
                    name: name.into(),
                };
                // The second as long as a name may be.
                p.status.servers = vec![
                    server("1", "Music Assistant"),
                    server("2", l.sample("player_server_long")),
                ];
            }
        }
        if which == "music" {
            // The sample's cover is a phone's: none comes from Music Assistant.
            self.screen.set_music_cover(None, false);
        }
        // Under the PIN the longest name: the pad must still fit.
        let name = match which {
            "ask" => Some("Music Assistant"),
            "pin" => Some(l.sample("player_server_long")),
            _ => None,
        };
        if let Some(name) = name {
            self.screen.set_player_ask(name);
            self.screen.set_dialog(ASK);
        }
        drop(l);
        self.refresh_player();
    }
}
