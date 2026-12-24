// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The screen's side of the intercom's widget (drawn through ui/intercom_view.rs): what it knows
//! comes as `UiCommand::IntercomHome`, its buttons go to the core as presses. What follows (the
//! window of a call, of a message being recorded) is the core's.

use super::{Screen, Ui, local_hm};
use crate::core::UiEvent;
use crate::intercom::{Button, Cmd, Press};
use crate::ui::intercom_view::{self, IntercomSource};

impl<S: Screen> Ui<S> {
    /// The widget's page (None: the other rooms are not known yet).
    pub(super) fn intercom_source(&self) -> Option<IntercomSource> {
        let l = self.locale.borrow();
        intercom_view::source(&self.intercom.borrow(), &|t| local_hm(t).0, &|k| {
            l.text(k).to_string()
        })
    }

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
