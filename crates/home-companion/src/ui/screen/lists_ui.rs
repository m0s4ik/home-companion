// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The shopping lists: what is done and undone, and which lists are shown.

use super::*;

impl<S: Screen> Ui<S> {
    /// The lists by touch.
    pub(super) fn wire_lists(self: &Rc<Self>) {
        let ui = Rc::downgrade(self);
        self.screen.on_choice_toggled(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.choice_toggled(&id);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_shop_done(move |uid| {
            if let Some(ui) = ui.upgrade() {
                ui.shop_done(uid);
            }
        });
    }

    /// A tap on a row of Lists and calendars: saved, and the lists change at once.
    pub(super) fn choice_toggled(&self, id: &str) {
        let mut c = self.choice.borrow().clone();
        if !c.toggle(id) {
            return;
        }
        let change = if id.starts_with("todo.") {
            Change::Lists(c.lists)
        } else {
            Change::Calendars(c.calendars)
        };
        model::commit(self, change);
    }

    pub(super) fn render_choices(&self) {
        let (todo, cal) = self.choice.borrow().rows();
        self.screen.set_choices(&todo, &cal);
    }

    /// A tap on an item: ticked for [`SHOP_UNDO`], then bought (completed in Home Assistant, gone
    /// from the list); a tap meanwhile takes the tick back (Andrea, 2026-11-16).
    pub(super) fn shop_done(&self, uid: String) {
        if lists::split_uid(&uid).is_none() {
            return;
        }
        {
            let mut t = self.shop_ticks.borrow_mut();
            if t.remove(&uid).is_none() {
                t.insert(uid, Instant::now());
            }
        }
        self.render_shopping();
        if !self.shop_ticks.borrow().is_empty() && !self.shop_timer.running() {
            let w = self.this.borrow().clone();
            self.shop_timer
                .start(TimerMode::Repeated, Duration::from_millis(500), move || {
                    if let Some(ui) = w.upgrade() {
                        ui.shop_commit(false);
                    }
                });
        }
    }

    /// The ticks whose time is over (all of them with `all`): bought.
    fn shop_commit(&self, all: bool) {
        let due: Vec<String> = {
            let mut t = self.shop_ticks.borrow_mut();
            let due: Vec<String> = t
                .iter()
                .filter(|(_, at)| all || at.elapsed() >= SHOP_UNDO)
                .map(|(u, _)| u.clone())
                .collect();
            for u in &due {
                t.remove(u);
            }
            due
        };
        if self.shop_ticks.borrow().is_empty() {
            self.shop_timer.stop();
        }
        if due.is_empty() {
            return;
        }
        for uid in due {
            let Some((list, item)) = lists::split_uid(&uid) else {
                continue;
            };
            if let Some(v) = self.desk.borrow_mut().shopping.as_mut() {
                lists::remove(v, list, item);
            }
            if let Some(tx) = self.hub_tx.borrow().as_ref() {
                let _ = tx.send(HubCmd::Done {
                    list: list.to_string(),
                    uid: item.to_string(),
                });
            }
        }
        self.render_shopping();
        self.refresh_home();
    }

    pub(super) fn render_shopping(&self) {
        let d = self.desk.borrow();
        let l = self.locale.borrow();
        match &d.shopping {
            Some(v) => self.screen.set_shopping(
                true,
                &lists::rows(v)
                    .into_iter()
                    .map(|(u, t)| {
                        let k = self.shop_ticks.borrow().contains_key(&u);
                        (u, t, k)
                    })
                    .collect::<Vec<_>>(),
                &l.text("tile_shopping")
                    .replace("{n}", &lists::count(v).to_string()),
            ),
            None => self.screen.set_shopping(false, &[], ""),
        }
    }

    /// A page's list changed (or a page with its list gone): the feeds fetch every page's
    /// items once, Home Assistant is asked for every page's sensors.
    pub(super) fn lists_changed(&self) {
        let sensors = self.widget_sensors.borrow().union(|s| s.clone());
        self.widget_ha.borrow_mut().sensors = sensors;
        self.send_widget_want();
        self.configure_feeds();
        self.apply_feeds();
        self.refresh_widget_settings();
        self.refresh_home();
    }
}

/// A shopping item tapped stays ticked this long, and a second tap takes it back.
pub const SHOP_UNDO: Duration = Duration::from_secs(5);
