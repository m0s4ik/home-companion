// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What a touch does: the screen's callbacks tied to the core and to the pages.

use super::*;

impl<S: Screen> Ui<S> {
    pub(super) fn wire(self: &Rc<Self>) {
        self.screen.set_home_compact(self.home_compact.get());
        let sensitivity = self
            .settings
            .as_ref()
            .map(Settings::wake_sensitivity)
            .unwrap_or_default();
        self.screen.set_wake_step(sensitivity.step());
        self.screen.set_conversation_mode(
            self.settings
                .as_ref()
                .is_some_and(Settings::conversation_mode),
        );
        self.screen.set_conversation_max(
            self.settings
                .as_ref()
                .map_or(CONVERSATION_MAX_DEFAULT, Settings::conversation_max),
        );
        let ui = Rc::downgrade(self);
        self.screen.on_radio_action(move |a, k| {
            if let Some(ui) = ui.upgrade() {
                ui.radio_action(&a, &k);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_sounds_action(move |a, k| {
            if let Some(ui) = ui.upgrade() {
                ui.sounds_action(&a, &k);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_intercom_action(move |a, k| {
            if let Some(ui) = ui.upgrade() {
                ui.intercom_action(&a, &k);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_sounds_level(move |k, v| {
            if let Some(ui) = ui.upgrade() {
                ui.sounds_level(&k, v);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_state_changed(move |app, s| {
            let Some(ui) = ui.upgrade() else { return };
            let (screen, pose) = view(ui.view.get());
            // The core's view, or a debug key (1-5 in the simulator).
            let state = if s == screen {
                pose
            } else {
                character_state(&s)
            };
            ui.set_pose(app, state);
        });
        let ui = Rc::downgrade(self);
        self.screen.on_page_changed(move |page| {
            if let Some(ui) = ui.upgrade() {
                ui.desk.borrow_mut().touched = Some(Instant::now());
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
        let tx = self.core.clone();
        self.screen.on_stop_clicked(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::Stop));
        });
        let tx = self.core.clone();
        self.screen.on_false_wake_clicked(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::FalseWake));
        });
        let tx = self.core.clone();
        let ui = Rc::downgrade(self);
        self.screen.on_message_ok(move |i| {
            // A card from Home Assistant: its own OK.
            if let Some(ui) = ui.upgrade()
                && ui.ha_card_ok(i)
            {
                return;
            }
            // The message card on the home is the first reminder while there is one.
            if let Some(ui) = ui.upgrade()
                && ui.ack_reminder()
            {
                return;
            }
            let _ = tx.send(CoreEvent::Ui(UiEvent::MessageOk(i)));
        });
        let ui = Rc::downgrade(self);
        self.screen.on_memory_delete(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.brain_do(memory_answer(id, false));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_memory_confirm(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.brain_do(memory_answer(id, true));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_memories_forget(move || {
            if let Some(ui) = ui.upgrade() {
                ui.brain_do(json!({"cmd": "memory.forget_all", "confirm": true}));
            }
        });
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
        let ui = Rc::downgrade(self);
        self.screen.on_job_cancel(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.desk.borrow_mut().reminders.retain(|r| r.0 != id);
                ui.brain_do(json!({"cmd": "jobs.cancel", "id": id}));
                ui.refresh_home();
            }
        });
        let (ui, tx) = (Rc::downgrade(self), self.core.clone());
        self.screen.on_home_assistant_clicked(move || {
            if ui
                .upgrade()
                .is_some_and(|ui| ui.link_instead_of_home_assistant())
            {
                return;
            }
            let _ = tx.send(CoreEvent::Ui(UiEvent::HomeAssistant));
        });
        let (ui, tx) = (Rc::downgrade(self), self.core.clone());
        self.screen.on_volume_key(move |dir| {
            if let Some(ui) = ui.upgrade() {
                ui.wake(WakeSource::Key(if dir > 0 {
                    super::super::sensors::KEY_VOLUMEUP
                } else {
                    super::super::sensors::KEY_VOLUMEDOWN
                }));
            }
            let r = crate::volume::VolumeRequest::Step { dir, repeat: false };
            let _ = tx.send(CoreEvent::Volume(r));
        });
        let (ui, tx) = (Rc::downgrade(self), self.core.clone());
        self.screen.on_control_tile(move |key| {
            let Some(ui) = ui.upgrade() else { return };
            ui.wake(WakeSource::Touch);
            match key.as_str() {
                // The install under way keeps its page.
                "camera" | "ha" if ui.update_holds() => {}
                "airplay" | "mic" => {
                    let _ = tx.send(CoreEvent::Ui(UiEvent::ControlTile(key)));
                }
                "night" => ui.toggle_night(),
                "dnd" => ui.toggle_dnd(),
                "camera" => ui.open_camera(false),
                "ha" => {
                    ui.screen.set_control_open(false);
                    ui.screen
                        .set_page(if ui.ha_linked.get() { "ha" } else { "setup" });
                    ui.on_page(&ui.screen.get_page());
                }
                _ => {}
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_photo_delete(move || {
            if let Some(ui) = ui.upgrade() {
                ui.photo_delete();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_pose_toggled(move |name, on| {
            if let Some(ui) = ui.upgrade() {
                ui.pose_toggled(&name, on);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_poses_check(move || {
            if let Some(ui) = ui.upgrade() {
                ui.poses_refresh();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_update_check(move || {
            if let Some(ui) = ui.upgrade() {
                if let Some(u) = &ui.updater {
                    u.check_now();
                }
                ui.refresh_update();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_update_prerelease(move |on| {
            if let Some(ui) = ui.upgrade() {
                model::commit(&*ui, Change::UpdatePrerelease(on));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_update_install(move || {
            if let Some(ui) = ui.upgrade() {
                ui.update_install();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_camera_shoot(move || {
            if let Some(ui) = ui.upgrade() {
                ui.camera_countdown();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_photo_open(move |i| {
            if let Some(ui) = ui.upgrade() {
                ui.photo_open(i);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_done_undo(move || {
            if let Some(ui) = ui.upgrade() {
                ui.undo_done();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_ask_cancel(move || {
            if let Some(ui) = ui.upgrade() {
                let now_ms = (ui.now() * 1000.0) as i64;
                let c = ui.house.borrow_mut().cancel(now_ms);
                match c {
                    house::Cancel::No(id) => {
                        log::info!(event = "house_answer", id = id, yes = false; "house: cancel = no to {id}");
                        ui.send(UiEvent::QuestionAnswer { id, yes: false });
                    }
                    house::Cancel::Later => {
                        log::info!(event = "house_cancel"; "house: cancel, undone when done");
                    }
                    house::Cancel::Undo => ui.undo_done(),
                    house::Cancel::Nothing => {}
                }
                ui.render_house();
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
        let ui = Rc::downgrade(self);
        self.screen.on_done_ok(move || {
            if let Some(ui) = ui.upgrade() {
                if ui.house.borrow_mut().close_popup() {
                    ui.render_house();
                }
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_ask_answered(move |yes| {
            if let Some(ui) = ui.upgrade() {
                // A tile's question (no brain's open): the body's own answer.
                if ui.house.borrow().ask.is_none() {
                    ui.board_answer(yes, "screen");
                    return;
                }
                ui.house_answered(yes);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_control_opened(move || {
            if let Some(ui) = ui.upgrade() {
                ui.open_control();
            }
        });
        let tx = self.core.clone();
        self.screen.on_control_volume(move |v| {
            let r = crate::volume::VolumeRequest::Set(v.clamp(0, 100) as u8);
            let _ = tx.send(CoreEvent::Volume(r));
        });
        let ui = Rc::downgrade(self);
        self.screen.on_control_brightness(move |v| {
            if let Some(ui) = ui.upgrade() {
                ui.desk.borrow_mut().brightness_manual = Some(v.clamp(5, 100) as u8);
                ui.refresh_control();
                ui.step();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_control_brightness_auto(move || {
            if let Some(ui) = ui.upgrade() {
                let now = ui.brightness_percent();
                {
                    let mut d = ui.desk.borrow_mut();
                    d.brightness_manual = if d.brightness_manual.is_some() {
                        None
                    } else {
                        Some(now)
                    };
                }
                ui.refresh_control();
                ui.step();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_mirror_poked(move || {
            if let Some(ui) = ui.upgrade() {
                ui.poke_mirror();
            }
        });
        let tx = self.core.clone();
        self.screen.on_music_toggle(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::MusicToggle));
        });
        let tx = self.core.clone();
        self.screen.on_music_next(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::MusicNext));
        });
        let ui = Rc::downgrade(self);
        self.screen.on_ready_dismissed(move || {
            if let Some(ui) = ui.upgrade() {
                ui.desk.borrow_mut().setup_ready = false;
                ui.refresh_home();
            }
        });
        let tx = self.core.clone();
        self.screen.on_mirror_stop(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::MirrorStop));
        });
        let tx = self.core.clone();
        self.screen.on_music_previous(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::MusicPrevious));
        });
        let tx = self.core.clone();
        self.screen.on_suspend_confirmed(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::Suspend));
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
        let ui = Rc::downgrade(self);
        self.screen.on_language_chosen(move |_app, code| {
            if let Some(ui) = ui.upgrade() {
                model::commit(&*ui, Change::Language(code.to_string()));
            }
        });
        // Timers and alarms by touch.
        let ui = Rc::downgrade(self);
        self.screen.on_timer_start(move |minutes| {
            if let Some(ui) = ui.upgrade() {
                ui.send(UiEvent::TimerStart(minutes as u64 * 60, None));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_timer_pause(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.send(UiEvent::TimerPause(id));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_timer_cancel(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.remove_later(Undo::Timer(id));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_alarm_delete(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.remove_later(Undo::Alarm(id));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_undo_clicked(move || {
            if let Some(ui) = ui.upgrade() {
                ui.undo_timer.stop();
                ui.desk.borrow_mut().undo = None;
                ui.refresh_desk();
                ui.refresh_notes();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_note_delete(move |id| {
            if let Some(ui) = ui.upgrade() {
                log::info!(event = "notes", id = id; "note {id} removed on the screen");
                ui.remove_later(Undo::Note(id));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_alarm_save(move |h, m, days| {
            if let Some(ui) = ui.upgrade() {
                ui.send(UiEvent::AlarmSave(h, m, days));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_alarm_toggled(move |id, on| {
            if let Some(ui) = ui.upgrade() {
                ui.send(UiEvent::AlarmToggle(id, on));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_snooze(move || {
            if let Some(ui) = ui.upgrade() {
                ui.send(UiEvent::Snooze);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_notice_ok(move || {
            if let Some(ui) = ui.upgrade() {
                ui.notice_done(false);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_notice_snooze(move || {
            if let Some(ui) = ui.upgrade() {
                ui.notice_done(true);
            }
        });
        // Conversations.
        let ui = Rc::downgrade(self);
        self.screen.on_chat_new(move || {
            if let Some(ui) = ui.upgrade() {
                ui.history.borrow_mut().start_over();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_chat_clear(move || {
            if let Some(ui) = ui.upgrade() {
                ui.history.borrow_mut().clear();
                ui.desk.borrow_mut().last_answer = None;
                log::info!(event = "conversations_cleared"; "conversations cleared");
                ui.refresh_desk();
            }
        });
        self.bind_ha();
        let ui = Rc::downgrade(self);
        self.screen.on_save_chat_toggled(move |keep| {
            if let Some(ui) = ui.upgrade() {
                model::commit(&*ui, Change::KeepConversations(keep));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_wake_step_changed(move |step| {
            if let Some(ui) = ui.upgrade() {
                model::commit(
                    &*ui,
                    Change::WakeSensitivity(WakeSensitivity::from_step(step)),
                );
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_conversation_mode_changed(move |on| {
            if let Some(ui) = ui.upgrade() {
                model::commit(&*ui, Change::ConversationMode(on));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_conversation_max_changed(move |times| {
            if let Some(ui) = ui.upgrade() {
                // The stepper stops at its ends.
                let times = times.clamp(CONVERSATION_MAX_MIN as i32, CONVERSATION_MAX_MAX as i32);
                model::commit(&*ui, Change::ConversationMax(times as u32));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_widget_tapped(move || {
            if let Some(ui) = ui.upgrade()
                && let Some(page) = ui.widget.borrow_mut().tap(Instant::now())
            {
                // Before the screen opens its page (the markets', the cities'): that page's.
                ui.widget_opened.set(Some(page));
                let key = page.key();
                log::info!(event = "widget", page = key.as_str(), why = "tap"; "widget: {key} opened");
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_widget_toggled(move |key, on| {
            if let Some(ui) = ui.upgrade() {
                ui.widget_toggled(&key, on);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_widget_every_stepped(move |d| {
            if let Some(ui) = ui.upgrade() {
                ui.widget_every_stepped(d);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_city_chosen(move |_| {
            if let Some(ui) = ui.upgrade() {
                ui.refresh_city();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_widget_swiped(move |dir| {
            if let Some(ui) = ui.upgrade() {
                let shown = ui.widget.borrow_mut().swipe(dir, Instant::now());
                if let Some(s) = shown {
                    ui.show_widget(&s);
                }
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_home_compact_changed(move |on| {
            if let Some(ui) = ui.upgrade() {
                model::commit(&*ui, Change::HomeCompact(on));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_night_changed(move |on, start, end| {
            if let Some(ui) = ui.upgrade() {
                model::commit(&*ui, Change::Night(on, start, end));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_setup_later(move || {
            if let Some(ui) = ui.upgrade()
                && let Some(s) = &ui.settings
            {
                s.save_setup_later();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_find_search(move || {
            if let Some(ui) = ui.upgrade() {
                ui.start_find();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_find_pick(move |url| {
            if let Some(ui) = ui.upgrade() {
                ui.pick_home_assistant(&url);
            }
        });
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
        if matches!(page, "radio" | "stations") && !self.opts.radio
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
        if page == "poses" {
            self.poses_refresh();
        } else if page == "settings" {
            // The row's count of installed poses.
            self.render_poses();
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
            "settings" | "screen" | "widgets" | "panel" | "language" => self.refresh_settings(),
            "altro" => {
                self.refresh_tiles();
                self.later_for_tile();
            }
            later_ui::PAGE => self.scheduled_opened(),
            "radio" => self.refresh_radio(),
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
