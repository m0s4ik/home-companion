// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Do not disturb: on and off, until when.

use super::*;

impl<S: Screen> Ui<S> {
    pub(super) fn dnd_on(&self) -> bool {
        self.dnd.get().active(now_unix() as u64)
    }

    /// Do not disturb on until `until` (unix s) or off.
    pub(super) fn set_dnd(&self, until: Option<u64>) {
        let mut d = self.dnd.get();
        d.set(until);
        self.dnd.set(d);
        log::info!(event = "dnd", on = until.is_some(); "do not disturb {}", if until.is_some() { "on" } else { "off" });
        self.render_dnd();
    }

    /// The line over the clock, the tile, the backlight's ceiling.
    pub(super) fn render_dnd(&self) {
        let line = match self.dnd_until_hm() {
            Some(hm) => {
                let l = self.locale.borrow();
                format!(
                    "{} · {}",
                    l.text("dnd"),
                    l.text("cc_until").replace("{t}", &hm)
                )
            }
            None => String::new(),
        };
        self.screen.set_dnd(self.dnd_on(), &line);
        self.refresh_control();
        self.step();
    }

    /// Until when do not disturb lasts ("07:00"), None when off.
    pub(super) fn dnd_until_hm(&self) -> Option<String> {
        let d = self.dnd.get();
        if !d.active(now_unix() as u64) {
            return None;
        }
        d.until().map(|u| local_hm(u as i64).0)
    }

    /// The control center's tile: on until the morning (the night's end hour), or off. Through
    /// the core, as the reflex: it answers with UiCommand::DoNotDisturb.
    pub(super) fn toggle_dnd(&self) {
        let until = if self.dnd_on() {
            None
        } else {
            let now = now_unix() as i64;
            let end = self.desk.borrow().night.2;
            Some(house::next_hour(now, local_offset(now), end) as u64)
        };
        self.send(UiEvent::DoNotDisturb(until));
    }
}
