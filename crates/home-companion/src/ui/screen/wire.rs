// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What a touch does: the screen's callbacks tied to the core and to the pages.

use super::*;

impl<S: Screen> Ui<S> {
    /// On a small panel the window says which layout what is on screen wants (companion.slint,
    /// `small-wanted`): changed here at once, before the next frame is drawn.
    pub(super) fn wire_layout(self: &Rc<Self>) {
        let ui = Rc::downgrade(self);
        self.screen.on_switch_layout(move |small| {
            if let Some(ui) = ui.upgrade()
                && ui.screen.apply_layout(small)
            {
                ui.layout_changed();
            }
        });
        if self.screen.apply_layout(self.screen.get_small_wanted()) {
            self.layout_changed();
        }
    }

    pub(super) fn wire(self: &Rc<Self>) {
        self.wire_home();
        self.wire_brain();
        self.wire_agenda();
        self.wire_desk();
        self.wire_lists();
        self.wire_recipe();
        self.wire_control();
        self.wire_settings();
        self.wire_camera();
        self.wire_house_camera();
        self.wire_poses();
        self.wire_updates();
        self.wire_radio();
        self.wire_sounds();
        self.wire_intercom();
        self.wire_mirror();
        self.wire_link();
        let ui = Rc::downgrade(self);
        self.screen.on_page_changed(move |page| {
            if let Some(ui) = ui.upgrade() {
                ui.desk.borrow_mut().touched = Some(Instant::now());
                ui.sheet_page(&page);
                ui.on_page(&page);
            }
        });
        let tx = self.core.clone();
        self.screen.on_talk_clicked(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::Talk));
        });
        let ui = Rc::downgrade(self);
        self.screen.on_character_touched(move || {
            if let Some(ui) = ui.upgrade() {
                ui.wake(WakeSource::Touch);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_character_tapped(move || {
            let Some(ui) = ui.upgrade() else { return };
            // The touch that only lit the screen, or asked the night for the time.
            if ui.press_woke.get() {
                return;
            }
            let _ = ui.core.send(CoreEvent::Ui(UiEvent::Tap));
            let _ = ui.core.send(CoreEvent::Ui(UiEvent::Talk));
        });
        let tx = self.core.clone();
        self.screen.on_stop_clicked(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::Stop));
        });
        let tx = self.core.clone();
        self.screen.on_false_wake_clicked(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::FalseWake));
        });
        let ui = Rc::downgrade(self);
        self.screen.on_suspend_confirmed(move || {
            if let Some(ui) = ui.upgrade() {
                ui.suspend();
            }
        });
        let tx = self.core.clone();
        self.screen.on_tap(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::Tap));
        });
        let ui = Rc::downgrade(self);
        self.screen.on_back_pressed(move || {
            if let Some(ui) = ui.upgrade() {
                ui.back_pending.set(Some(Instant::now()));
            }
        });
        let tx = self.core.clone();
        self.screen.on_screenshot_requested(move |_| {
            let _ = tx.send(CoreEvent::Ui(UiEvent::Screenshot));
        });
        self.bind_ha();
    }

    pub(super) fn on_page(self: &Rc<Self>, page: &str) {
        if page == "home"
            && let Some(under) = self.update_under_mirror()
        {
            self.screen.set_page(under);
            self.on_page(under);
            return;
        }
        // Behind the PIN: nothing of it starts before that is typed.
        if !self.page_passes(page) {
            return;
        }
        // Before anything is drawn: the remote screen's capture learns what may be sent.
        self.sync_remote();
        // No scene of a Home Assistant that is away on the pages that set it up, and back to it
        // when they are left without one.
        if self.phase.get() == Phase::Offline
            && (self.view.get() == Phase::Offline) == config_page(page)
        {
            self.show(Phase::Offline);
        }
        // The link pages have their pose ("plug it in").
        self.refresh_home_pose();
        if self
            .back_pending
            .take()
            .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
        {
            self.send(if page == "home" {
                UiEvent::Home
            } else {
                UiEvent::Tap
            });
        }
        self.page_motion();
        self.recipe_page_is(page);
        if matches!(page, "radio" | "stations" | "news") && !self.opts.radio
            || page == "sounds" && !self.opts.sounds
        {
            // The radio (or the sounds) off on this device: its pages are never shown.
            self.screen.set_page("home");
            return;
        }
        if page == "setup" && self.opts.first_start.home_assistant && self.opts.demo.is_none() {
            // No address to link to yet: find Home Assistant first (Settings → Home Assistant,
            // the HA button, the control center all land here).
            self.screen.set_page("find-ha");
            return;
        }
        if page == "find-ha" && self.find.borrow().is_none() && self.opts.demo.is_none() {
            self.start_find();
        }
        if page == "setup" {
            self.start_link();
        } else if self.link.borrow().is_some() {
            // Leaving the page closes the port.
            self.link.borrow_mut().take();
        }
        if page == "board" {
            // Its page as it is now (it waited while it was not seen), and the way home.
            self.render_board(false);
            self.board_home_show();
            self.board_intro();
        } else if page == "home" {
            self.board_seen_again();
        }
        if page == "altro" {
            // How many memories there are now: one may have been said since.
            if let Some(b) = &self.brain {
                b.ask("status");
            }
        }
        if page == "poses" {
            self.poses_refresh();
        } else if page == "advanced" {
            // The row's count of installed poses.
            self.render_poses();
            // Suspend is on this page: the reminders as they are now ([`Ui::suspend`]).
            if let Some(b) = &self.brain {
                b.ask("jobs.list");
            }
        }
        if page == UPDATING {
            let ui = Rc::downgrade(self);
            self.update_timer
                .start(TimerMode::Repeated, Duration::from_secs(1), move || {
                    if let Some(ui) = ui.upgrade() {
                        if ui.screen.get_page() == UPDATING {
                            ui.watch_update();
                        } else {
                            ui.update_timer.stop();
                        }
                    }
                });
            self.watch_update();
            if self.screen.get_page() != UPDATING {
                return;
            }
        }
        if page == "update" {
            self.refresh_update();
            let ui = Rc::downgrade(self);
            self.update_timer
                .start(TimerMode::Repeated, Duration::from_secs(1), move || {
                    if let Some(ui) = ui.upgrade() {
                        if ui.screen.get_page() == "update" {
                            ui.refresh_update();
                        } else {
                            ui.update_timer.stop();
                        }
                    }
                });
        }
        // The camera runs only on its page.
        if page == "camera" {
            self.camera_start();
        } else {
            self.camera_stop();
        }
        if page == "photos" {
            self.refresh_photos();
        }
        match page {
            "chat" => self.refresh_chat(),
            "timers" => self.refresh_timers(),
            "settings" | "screen" | "widgets" | "panel" | "player" | "language" => {
                self.refresh_settings()
            }
            "altro" => {
                self.refresh_tiles();
                self.later_for_tile();
            }
            later_ui::PAGE => self.scheduled_opened(),
            agenda_ui::PAGE => {
                self.refresh_notes(); // a tab's name
                self.refresh_agenda();
            }
            "radio" | "news" => self.refresh_radio(),
            "stations" => self.radio_stations_opened(),
            "sounds" => self.refresh_sounds(),
            room_lock_ui::PAGE => self.room_lock_opened(),
            "memories" => self.refresh_memories(),
            "what" => self.refresh_what(),
            "ha" => {
                self.ha_page_opened();
                self.tick_usage(true);
            }
            "usage" => self.tick_usage(true),
            "trends" => self.refresh_trends(),
            "to-check" => self.refresh_to_check(),
            "intercom" => self.intercom_page_opened(),
            "city" => self.refresh_city(),
            _ => {}
        }
        // The mirroring card is there only while its page is not.
        if self.desk.borrow().mirror.is_some() {
            self.refresh_home();
        }
        if page == "home" && self.update_night(Instant::now()) {
            self.show(self.phase.get());
        }
    }
}
