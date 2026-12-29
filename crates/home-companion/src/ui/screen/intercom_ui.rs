// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The screen's side of the intercom's widget (drawn through ui/intercom_view.rs): what it knows
//! comes as `UiCommand::IntercomHome`, its buttons go to the core as presses. What follows (the
//! window of a call, of a message being recorded) is the core's.

use std::rc::Rc;

use super::{Screen, Ui, local_hm};
use crate::core::UiEvent;
use crate::intercom::{Button, Cmd, Press};
use crate::ui::intercom_view::{self, IntercomSource};

impl<S: Screen> Ui<S> {
    /// The intercom by touch.
    pub(super) fn wire_intercom(self: &Rc<Self>) {
        let ui = Rc::downgrade(self);
        self.screen.on_intercom_action(move |a, k| {
            if let Some(ui) = ui.upgrade() {
                ui.intercom_action(&a, &k);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_intercom_answered(move |yes| {
            if let Some(ui) = ui.upgrade() {
                ui.intercom_answered(yes);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_intercom_closed(move || {
            if let Some(ui) = ui.upgrade() {
                ui.send(UiEvent::Intercom(crate::intercom::Cmd::Button(
                    crate::intercom::Button::Close,
                )));
            }
        });
    }

    /// The widget's page (None: the other rooms are not known yet).
    pub(super) fn intercom_source(&self) -> Option<IntercomSource> {
        let l = self.locale.borrow();
        intercom_view::source(&self.intercom.borrow(), &|t| local_hm(t).0, &|k| {
            l.text(k).to_string()
        })
    }

    /// The page a tap on the widget's one line opens: the widget's full size, every room on it.
    pub(super) fn refresh_intercom_page(&self) {
        if let Some(s) = self.intercom_source() {
            self.screen.set_intercom_page(&s);
        }
    }

    /// The house's satellites may have changed, or did while Home Assistant was away: the rooms
    /// asked again, and this device's own satellite looked for (it may have another name).
    pub(super) fn rooms_changed(&self) {
        if let Some(s) = self.ha_setup.borrow().as_ref() {
            let _ = s.tx.send(crate::ha::setup::SetupCmd::Satellite);
        }
        self.send(UiEvent::Intercom(Cmd::AskRooms { now: false }));
    }

    /// The page opened: as it is now, and the rooms asked again at once (one may have been
    /// switched off since), before a finger comes to them.
    pub(super) fn intercom_page_opened(&self) {
        self.refresh_intercom_page();
        self.send(UiEvent::Intercom(Cmd::AskRooms { now: true }));
    }

    /// A button of the widget or of the page.
    pub(super) fn intercom_action(&self, action: &str, room: &str) {
        log::info!(event = "intercom_ui"; "intercom: {action} touched");
        let Some(p) = intercom_view::press(action, room) else {
            return;
        };
        // All but Listen open the microphone of this room, or will: only for someone in it.
        if p != Press::Listen && self.refused_to_remote(action) {
            return;
        }
        self.send(UiEvent::Intercom(Cmd::Press(p)));
    }

    /// A button of the intercom's window.
    pub(super) fn intercom_answered(&self, yes: bool) {
        if yes && self.refused_to_remote("reply") {
            return;
        }
        let b = if yes { Button::Yes } else { Button::No };
        self.send(UiEvent::Intercom(Cmd::Button(b)));
    }

    fn refused_to_remote(&self, action: &str) -> bool {
        let remote = self.remote_pressing();
        if remote {
            log::info!(event = "remote_screen", action = "intercom_refused"; "remote screen: the intercom's {action} is only for who is in the room");
        }
        remote
    }
}
