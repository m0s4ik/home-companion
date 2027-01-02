// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`](crate::ui::Screen) over `AppState` (ui/state/app.slint).

macro_rules! methods {
    ($m:ident) => {
        fn set_state(&self, s: &str) {
            self.global::<$m::AppState>().set_state(s.into())
        }
        fn get_state(&self) -> String {
            self.global::<$m::AppState>().get_state().into()
        }
        fn set_page(&self, s: &str) {
            self.global::<$m::AppState>().set_page(s.into())
        }
        fn get_page(&self) -> String {
            self.global::<$m::AppState>().get_page().into()
        }
        fn get_dialog(&self) -> String {
            self.global::<$m::AppState>().get_dialog().into()
        }
        fn set_dialog(&self, s: &str) {
            self.global::<$m::AppState>().set_dialog(s.into())
        }
        fn set_announcing(&self, on: bool) {
            self.global::<$m::AppState>().set_announcing(on)
        }
        fn set_character_name(&self, s: &str) {
            self.global::<$m::AppState>().set_character_name(s.into())
        }
        fn set_character_background(&self, c: Color) {
            self.global::<$m::AppState>().set_character_background(c)
        }
        fn set_color_listening(&self, c: Color) {
            self.global::<$m::AppState>().set_color_listening(c)
        }
        fn set_color_thinking(&self, c: Color) {
            self.global::<$m::AppState>().set_color_thinking(c)
        }
        fn set_color_speaking(&self, c: Color) {
            self.global::<$m::AppState>().set_color_speaking(c)
        }
        fn set_color_error(&self, c: Color) {
            self.global::<$m::AppState>().set_color_error(c)
        }
        fn set_phrase_listening(&self, s: &str) {
            self.global::<$m::AppState>().set_phrase_listening(s.into())
        }
        fn set_phrase_thinking(&self, s: &str) {
            self.global::<$m::AppState>().set_phrase_thinking(s.into())
        }
        fn set_phrase_error(&self, s: &str) {
            self.global::<$m::AppState>().set_phrase_error(s.into())
        }
        fn set_phrase_idle(&self, s: &str) {
            self.global::<$m::AppState>().set_phrase_idle(s.into())
        }
        fn set_phrase_starting(&self, s: &str) {
            self.global::<$m::AppState>().set_phrase_starting(s.into())
        }
        fn set_words(&self, f: &dyn Fn(&str) -> String) {
            use $m::Words;
            let w = words!(
                Words,
                f,
                ha_short,
                talk,
                stop,
                ok,
                more,
                conversations,
                music,
                timers_alarms,
                settings,
                language,
                new_timer,
                new_alarm,
                start,
                save,
                cancel,
                close,
                retry,
                later,
                start_over,
                clear,
                clear_question,
                clear_text,
                chat_empty,
                timers_section,
                alarms_section,
                timers_empty,
                alarms_empty,
                minutes,
                undo,
                snooze,
                alarm_rising,
                alarm_morning,
                alarm_bell,
                alarm_wakes_with,
                sunrise,
                timer_finished,
                touch_to_stop,
                settings_voice,
                settings_advanced,
                settings_advanced_value,
                brains,
                save_conversations,
                memory_switch,
                memory_switch_help,
                volume,
                screen,
                info,
                suspend,
                suspend_row,
                suspend_hint,
                suspend_question,
                suspend_text,
                night_mode,
                night_from,
                night_to,
                night_hint,
                home_look,
                home_look_hint,
                home_bare,
                home_bare_on,
                home_bare_off,
                home_bare_help,
                home_compact,
                false_wake,
                home_compact_off,
                home_compact_on,
                widgets,
                widgets_every,
                widgets_by_hand,
                widgets_hint,
                board_intro_title,
                board_intro_text,
                board_intro_open,
                radio,
                radio_favourites,
                radio_all_stations,
                radio_add,
                radio_stations,
                radio_none,
                radio_none_text,
                radio_loading,
                radio_empty,
                radio_empty_favourites,
                radio_offline,
                radio_offline_text,
                radio_failed,
                radio_retry,
                news,
                news_hint,
                news_hint_more,
                news_choose,
                news_listen,
                news_stop,
                sounds,
                sounds_all,
                sounds_all_off,
                sounds_none,
                intercom_tell_all,
                intercom_ring,
                intercom_leave,
                intercom_listen,
                intercom_reply,
                panel_access,
                panel_access_on,
                panel_access_off,
                panel_access_hint,
                panel_address_hint,
                panel_devices_title,
                panel_no_devices,
                panel_devices_revoke,
                panel_revoke_sure,
                panel_revoke_all,
                panel_revoke_all_question,
                panel_revoke_all_text,
                panel_ask_title,
                panel_ask_text,
                panel_allow,
                panel_refuse,
                music_assistant,
                music_assistant_servers,
                music_assistant_nobody,
                music_assistant_forget,
                music_assistant_ask_title,
                music_assistant_ask_text,
                room_lock,
                room_lock_intro,
                room_lock_room,
                room_lock_turn_on,
                room_lock_turn_off,
                room_lock_change_pin,
                room_lock_retry,
                room_lock_pin_page,
                room_lock_pin_browser,
                panel_screen,
                panel_screen_hint,
                panel_screen_confirm,
                remote_stop,
                remote_ask_title,
                remote_ask_text,
                remote_deny,
                remote_confirm_off_title,
                remote_confirm_off_text,
                remote_confirm_off,
                widget_next,
                widget_weather,
                widget_shopping,
                wake_sensitivity,
                wake_less,
                wake_normal,
                wake_more,
                listen_sound,
                listen_always,
                listen_auto,
                listen_never,
                conversation_mode,
                conversation_max,
                setup_title,
                setup_subtitle,
                setup_step1,
                setup_step2,
                setup_step3,
                ha_unavailable,
                ha_unavailable_text,
                error_hint,
                alarm,
                memories,
                memories_about,
                memories_confirm,
                memories_right,
                memories_wrong,
                memories_empty,
                reminders_section,
                scheduled,
                scheduled_empty,
                later_section,
                later_cancel,
                later_cancel_sure,
                delete_question,
                forget_all,
                forget_question,
                forget_text,
                shopping,
                shopping_empty,
                calendar_events,
                agenda,
                agenda_notice,
                agenda_calendars,
                weather_title,
                weather_forecast,
                weather_no_forecast,
                ha_lists,
                lists_title,
                lists_todo,
                lists_calendars,
                lists_empty,
                lists_hint,
                widget_check,
                check_page_openings,
                check_page_batteries,
                check_page_empty,
                ha_intro,
                ha_configure,
                ha_check,
                ha_repair,
                ha_unlink,
                ha_unlink_question,
                ha_working_short,
                ha_working,
                ha_working_wait,
                mirror,
                mirror_back,
                mirror_waiting,
                mirror_stop,
                first_welcome,
                find_title,
                find_searching,
                find_found,
                find_none,
                find_again,
                yes,
                no,
                ask_executing,
                what_short,
                shop_undo_hint,
                update_title,
                update_check,
                update_prerelease,
                poses_title,
                poses_intro,
                poses_check,
                camera,
                camera_shoot,
                camera_covered,
                camera_starting,
                photos,
                photos_empty,
                photo_delete,
                photo_delete_question,
                what_title,
                what_intro,
                dnd,
                recipe_ai,
                recipe_ai_short,
                recipe_added,
                recipe_start,
                recipe_go_on,
                recipe_back,
                recipe_next,
                recipe_finish,
                recipe_repeat,
                recipe_ingredients,
                recipe,
            );
            self.global::<$m::AppState>().set_t(w)
        }
        fn set_clock(&self, s: &str) {
            self.global::<$m::AppState>().set_clock(s.into())
        }
        fn get_clock(&self) -> String {
            self.global::<$m::AppState>().get_clock().into()
        }
        fn set_date(&self, s: &str) {
            self.global::<$m::AppState>().set_date(s.into())
        }
        fn set_room_lock(&self, pages_locked: bool, pin_for_browsers: bool) {
            self.global::<$m::AppState>().set_pages_locked(pages_locked);
            self.global::<$m::PanelState>()
                .set_panel_ask_pin(pin_for_browsers);
        }
        fn on_page_free(&self, f: impl Fn(String) -> bool + 'static) {
            self.global::<$m::AppState>()
                .on_page_free(move |p| f(p.into()))
        }
        fn set_offline(&self, offline: bool) {
            self.global::<$m::AppState>().set_offline(offline)
        }
        fn set_starting(&self, starting: bool) {
            self.global::<$m::AppState>().set_starting(starting)
        }
        fn set_still(&self, still: bool) {
            self.global::<$m::Motion>().set_still(still);
            self.global::<$m::AppState>().set_still(still)
        }
        fn set_night(&self, on: bool, line: &str, alarm: bool) {
            let state = self.global::<$m::AppState>();
            state.set_night(on);
            state.set_night_line(line.into());
            state.set_night_alarm(alarm);
        }
        fn set_sunrise(&self, t: f32) {
            self.global::<$m::AppState>().set_sunrise(t)
        }
        fn set_dawn(&self, i: Image) {
            self.global::<$m::AppState>().set_dawn(i)
        }
        fn get_column(&self) -> (f32, f32) {
            let grid = self.global::<$m::Grid>();
            (grid.get_col_x(), grid.get_col_cx())
        }
        fn set_heard(&self, s: &str) {
            self.global::<$m::AppState>().set_heard(s.into())
        }
        fn set_answer(&self, s: &str) {
            let state = self.global::<$m::AppState>();
            // Too long for the conversation bar over a full-screen page (the board).
            state.set_answer_long(s.chars().count() > crate::ui::screen::BAR_ANSWER);
            state.set_answer(s.into())
        }
        fn set_wave(&self, bars: &[f32]) {
            let state = self.global::<$m::AppState>();
            // Update the existing model row by row (only the bars redraw); replace it when
            // its length differs.
            let current = state.get_wave();
            if let Some(vm) = current.as_any().downcast_ref::<VecModel<f32>>() {
                if vm.row_count() == bars.len() {
                    for (i, v) in bars.iter().enumerate() {
                        if vm.row_data(i) != Some(*v) {
                            vm.set_row_data(i, *v);
                        }
                    }
                    return;
                }
            }
            state.set_wave(model!(bars.to_vec()))
        }
        fn set_notice(&self, shown: bool, title: &str, text: &str, when: &str, later: &str) {
            let state = self.global::<$m::AppState>();
            state.set_notice_title(title.into());
            state.set_notice_text(text.into());
            state.set_notice_when(when.into());
            state.set_notice_later(later.into());
            state.set_notice_shown(shown);
        }
        fn set_settings_open(&self, open: bool) {
            let state = self.global::<$m::AppState>();
            state.set_settings_open(open);
            if !open {
                state.set_dialog("".into());
            }
        }
        fn set_notifications_hidden(&self, hidden: bool) {
            self.global::<$m::AppState>()
                .set_notifications_hidden(hidden)
        }
        fn on_state_changed(&self, f: impl Fn(&Self, String) + 'static) {
            let weak = self.as_weak();
            self.global::<$m::AppState>().on_state_changed(move |s| {
                if let Some(app) = weak.upgrade() {
                    f(&app, s.into());
                }
            })
        }
        fn on_page_changed(&self, f: impl Fn(String) + 'static) {
            self.global::<$m::AppState>()
                .on_page_changed(move |s| f(s.into()))
        }
        fn on_talk_clicked(&self, f: impl Fn() + 'static) {
            self.global::<$m::AppState>().on_talk_clicked(f)
        }
        fn on_character_touched(&self, f: impl Fn() + 'static) {
            self.global::<$m::AppState>().on_character_touched(f)
        }
        fn on_character_tapped(&self, f: impl Fn() + 'static) {
            self.global::<$m::AppState>().on_character_tapped(f)
        }
        fn on_stop_clicked(&self, f: impl Fn() + 'static) {
            self.global::<$m::AppState>().on_stop_clicked(f)
        }
        fn on_false_wake_clicked(&self, f: impl Fn() + 'static) {
            self.global::<$m::AppState>().on_false_wake_clicked(f)
        }
        fn on_home_assistant_clicked(&self, f: impl Fn() + 'static) {
            self.global::<$m::AppState>().on_home_assistant_clicked(f)
        }
        fn on_screenshot_requested(&self, f: impl Fn(&Self) + 'static) {
            let weak = self.as_weak();
            self.global::<$m::AppState>()
                .on_screenshot_requested(move || {
                    if let Some(app) = weak.upgrade() {
                        f(&app);
                    }
                })
        }
        fn on_notice_ok(&self, f: impl Fn() + 'static) {
            self.global::<$m::AppState>().on_notice_ok(f)
        }
        fn on_notice_snooze(&self, f: impl Fn() + 'static) {
            self.global::<$m::AppState>().on_notice_snooze(f)
        }
        fn set_page_back(&self, page: &str) {
            self.global::<$m::AppState>().set_page_back(page.into())
        }
    };
}
pub(in crate::ui::bridge) use methods;
