// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What the body uses of the generated window.

use super::*;

/// The setters, getters and callbacks of `CompanionWindow` the body uses, with plain Rust
/// types.
pub trait Screen: Sized + 'static + webview::CasaScreen {
    fn create() -> Result<Self, slint::PlatformError>;
    fn window(&self) -> &slint::Window;
    fn run(&self) -> Result<(), slint::PlatformError>;

    fn set_state(&self, s: &str);
    fn get_state(&self) -> String;
    fn set_page(&self, s: &str);
    fn get_page(&self) -> String;
    fn get_dialog(&self) -> String;
    fn set_dialog(&self, s: &str);
    fn set_pose(&self, i: Image);
    /// Its size against the character's height, and how far from its place (stage::place).
    fn set_pose_place(&self, scale: f32, dx: f32, dy: f32);
    /// A resting scene wider than the stage is on it: the desk column makes room for it.
    fn set_wide_stage(&self, on: bool);
    /// On the pages that fill the column: how much smaller, from which left edge and floor.
    fn set_scene_page(&self, scale: f32, left: f32, floor: f32);
    /// Where such a scene may reach.
    fn get_scene_room(&self) -> stage::Room;
    fn set_error_pose(&self, i: Image);
    fn set_dnd_prop(&self, i: Image);
    /// An announcement plays (a due reminder stays on the screen under its voice).
    fn set_announcing(&self, on: bool);
    fn set_music_prop(&self, i: Image);
    /// The lamp lit while the microphone is off (`Image::default()`: out).
    fn set_lamp(&self, i: Image);
    /// Its box over the character: from its middle and its top, in heights of the character.
    fn set_lamp_rect(&self, x: f32, y: f32, w: f32, h: f32);
    /// An animation frame drawn instead of the pose (`Image::default()` = the pose).
    fn set_frame(&self, i: Image);
    fn set_frame_rect(&self, x: f32, y: f32, w: f32, h: f32);
    fn set_character_name(&self, s: &str);
    fn set_character_background(&self, c: Color);
    fn set_color_listening(&self, c: Color);
    fn set_color_thinking(&self, c: Color);
    fn set_color_speaking(&self, c: Color);
    fn set_color_error(&self, c: Color);
    fn set_phrase_listening(&self, s: &str);
    fn set_phrase_thinking(&self, s: &str);
    fn set_phrase_error(&self, s: &str);
    fn set_phrase_idle(&self, s: &str);
    fn set_phrase_starting(&self, s: &str);
    /// The body's words: `word(key)` for each field of `Words` (locales' `[text]` keys).
    fn set_words(&self, word: &dyn Fn(&str) -> String);
    /// Monday first.
    fn set_day_letters(&self, letters: &[String]);
    /// (code, name, selected)
    fn set_languages(&self, rows: &[(String, String, bool)]);
    fn set_mouth(&self, x: f32, y: f32, w: f32, h: f32);
    fn set_clock(&self, s: &str);
    fn get_clock(&self) -> String;
    fn set_date(&self, s: &str);
    /// The weather on the date line: (Home Assistant's condition, its words, "14°"); `None`
    /// removes it.
    fn set_weather(&self, w: Option<(&str, &str, &str)>);
    /// The good morning's card, whole (a touch on it opens it).
    fn set_briefing(&self, title: &str, text: &str);
    fn set_cards(&self, cards: &[CardView]);
    /// A button of a card of the home: which card, which of its buttons.
    fn on_card_action(&self, f: impl Fn(usize, usize) + 'static);
    /// The home's widget (widgets.rs): the page cut to its slots, or none.
    fn set_widget(&self, w: &widgets::Shown);
    /// The page beside it, while a finger drags the widget across (None: there is no other).
    fn set_widget_beside(&self, w: Option<&widgets::Shown>);
    /// Settings → Widgets: every page in the turn's order (kind, label, on, the line
    /// under it), the interval in seconds (0 = by hand), and the Screen page's line ("3 on").
    fn set_widget_settings(&self, pages: &[widgets::PageSetting], every: u32, summary: &str);
    fn on_widget_toggled(&self, f: impl Fn(String, bool) + 'static);
    fn on_widget_every_stepped(&self, f: impl Fn(i32) + 'static);
    fn on_widget_tapped(&self, f: impl Fn() + 'static);
    /// +1 the next page, -1 the previous one.
    fn on_widget_swiped(&self, f: impl Fn(i32) + 'static);
    /// A finger drags the widget towards the next page (+1) or the previous one (-1).
    fn on_widget_peeked(&self, f: impl Fn(i32) + 'static);
    /// The markets' or the sensors' page: its title, the cards, the sources' credit.
    fn set_trends(&self, title: &str, cards: &[widgets::TrendCard], footer: &str);
    fn get_trends_kind(&self) -> String;
    fn set_trends_kind(&self, kind: &str);
    /// Another city's page: the cities' names (chips), the one shown, its weather as the weather
    /// page shows it, the source's credit.
    fn set_city(&self, v: &weather::CityView);
    fn get_city_index(&self) -> i32;
    fn on_city_chosen(&self, f: impl Fn(i32) + 'static);
    /// The weather page: the condition's icon (MDI path data), today's high and low, the
    /// daily forecast.
    fn set_weather_page(&self, icon: &str, high: &str, low: &str, rows: &[weather::ForecastRow]);
    /// Home Assistant → Lists and calendars: (entity id, name, on) of the lists and of the
    /// calendars.
    fn set_choices(&self, todo: &[(String, String, bool)], calendars: &[(String, String, bool)]);
    fn on_choice_toggled(&self, f: impl Fn(String) + 'static);
    /// Settings → Access from the browser: on, the address, its QR code (None: kept), the
    /// devices (id, "Chrome on macOS", "192.0.2.24 · 20 nov 14:02"), the one armed for revoking,
    /// the Settings row's value.
    fn set_panel(
        &self,
        on: bool,
        address: &str,
        qr: Option<Image>,
        devices: &[(String, String, String)],
        armed: &str,
        summary: &str,
    );
    /// The access dialog's lines: who asks, the code; whether its buttons answer yet.
    fn set_panel_ask(&self, line: &str, code: &str);
    fn set_panel_ask_ready(&self, ready: bool);
    /// Settings → Advanced → Music Assistant and its row.
    fn set_player(&self, p: &PlayerView);
    /// The question of a new server: its name; whether its buttons answer yet.
    fn set_player_ask(&self, name: &str);
    fn set_player_ask_ready(&self, ready: bool);
    fn on_player_toggled(&self, f: impl Fn(bool) + 'static);
    /// Forget, touched on the server with this id.
    fn on_player_forget(&self, f: impl Fn(String) + 'static);
    fn on_player_answered(&self, f: impl Fn(bool) + 'static);
    /// "Only its own room" (screen/room_lock_ui.rs): the pages behind the PIN are locked now, and
    /// the browsers' requests need the PIN; the only list of the free pages is Rust's.
    fn set_room_lock(&self, pages_locked: bool, pin_for_browsers: bool);
    fn on_page_free(&self, f: impl Fn(String) -> bool + 'static);
    /// The brain's question on screen needs the PIN.
    fn set_ask_needs_pin(&self, on: bool);
    /// The PIN pad, wherever it is open, and its keys ("0".."9", "delete", "cancel").
    fn set_pin(&self, p: &PinView);
    fn on_pin_key(&self, f: impl Fn(String) + 'static);
    /// Settings → Advanced → Only its own room, its Settings row, and its buttons ("on", "off", "change",
    /// "repair", "check").
    fn set_room_lock_page(&self, p: &RoomLockView);
    fn on_room_lock_action(&self, f: impl Fn(String) + 'static);
    fn on_panel_toggled(&self, f: impl Fn(bool) + 'static);
    fn on_panel_revoke(&self, f: impl Fn(String) + 'static);
    fn on_panel_revoke_all(&self, f: impl Fn() + 'static);
    fn on_panel_answered(&self, f: impl Fn(bool) + 'static);
    /// Settings → Access from the browser → Remote screen: the switch, and the sign while a
    /// device is in control ("" none).
    fn set_remote(&self, on: bool, sign: &str);
    fn on_remote_toggled(&self, f: impl Fn(bool) + 'static);
    fn on_remote_stop(&self, f: impl Fn() + 'static);
    /// Ask on the screen first: the switch; the question «… wants to control the screen» (who,
    /// whether its buttons answer yet) and its answer.
    fn set_remote_confirm(&self, on: bool);
    fn set_remote_ask(&self, line: &str);
    fn set_remote_ask_ready(&self, ready: bool);
    fn on_remote_confirm_toggled(&self, f: impl Fn(bool) + 'static);
    fn on_remote_answered(&self, f: impl Fn(bool) + 'static);
    /// The sign's rectangle in logical pixels (x, y, width, height), while it is shown.
    fn remote_sign_rect(&self) -> Option<(f32, f32, f32, f32)>;
    fn set_offline(&self, offline: bool);
    fn set_starting(&self, starting: bool);
    /// Nothing moves by itself (demo screenshots): the start-up line, the ringing ring.
    fn set_still(&self, still: bool);
    /// Night mode: on, its one line ("" none), whether that line is an alarm.
    fn set_night(&self, on: bool, line: &str, alarm: bool);
    fn set_sunrise(&self, t: f32);
    /// The landscape of the sunrise, behind everything (`Image::default()`: none).
    fn set_dawn(&self, i: Image);
    /// The left edge of the desk column and its middle, in layout pixels.
    fn get_column(&self) -> (f32, f32);
    fn set_heard(&self, s: &str);
    fn set_answer(&self, s: &str);
    fn set_wave(&self, bars: &[f32]);
    /// What rings: its name, how long ago, whether an alarm, the button that rings it again later.
    fn set_ringing(&self, name: &str, since: &str, alarm: bool, snooze: &str);
    /// The station that wakes, or (`plays` false) that it could not be heard; "": the bell's own.
    fn set_ringing_radio(&self, text: &str, plays: bool);
    /// What a new alarm may wake with besides the bell: the favourites' names.
    /// (key, name)
    fn set_alarm_sounds(&self, stations: &[(String, String)]);
    /// The due reminder full screen (shown, title, its words, when it was for, "in 10 min").
    fn set_notice(&self, shown: bool, title: &str, text: &str, when: &str, later: &str);
    /// (kind, text): "sep", "user", "character".
    fn set_chat(&self, rows: &[(String, String)]);
    fn set_timer_rows(&self, rows: &[TimerLineView]);
    fn set_alarm_rows(&self, rows: &[AlarmLineView]);
    fn set_undo(&self, text: &str);
    /// The board's page: its notes (id, text, date), its words (title, hint, empty, the
    /// reminders' chip).
    fn set_notes(&self, rows: &[(i64, String, String)], words: [&str; 3]);
    /// The To check page: (name, "open"), (name, "12 %").
    fn set_to_check(&self, openings: &[(String, String)], batteries: &[(String, String)]);
    /// The Intercom page: every other room, the last message.
    fn set_intercom_page(&self, s: &intercom_view::IntercomSource);
    fn on_note_delete(&self, f: impl Fn(i64) + 'static);
    fn set_tiles(&self, chat: &str, timers: &str, settings: &str);
    /// Settings' row Widgets: "5 on the home · Radio on air".
    fn set_tile_widgets(&self, line: &str);
    /// The radio (radio_view.rs): it is what plays (the music's ways open its page), the Radio
    /// page.
    fn set_radio(&self, on: bool, p: &radio_view::RadioPage);
    /// The radio and the background sounds are enabled on this device: More's Radio tile, with
    /// this line while nothing plays, and the tabs Radio · Sounds.
    fn set_radio_offered(&self, radio: bool, sounds: bool, line: &str);
    /// The Stations page: its chips, its list.
    fn set_stations(&self, p: &radio_view::StationsPage);
    /// The news: their source ("" to choose), the News page's rows, whether they are on and the
    /// line that says what goes on.
    fn set_news(&self, source: &str, rows: &[radio_view::NewsRow], on: bool, line: &str);
    /// A short line over the Stations and the News page ("" none).
    fn set_radio_notice(&self, line: &str);
    fn set_timers_at_end(&self, end: bool);
    /// Settings → Advanced → Suspend, the row: only where the body may suspend the device (suspend.rs).
    fn set_suspend_shown(&self, shown: bool);
    /// The radio's controls, anywhere: (action, key or index), see ui/state/radio.slint.
    fn on_radio_action(&self, f: impl Fn(String, String) + 'static);
    /// The Sounds page (sounds_view.rs): every sound with its level, the bar, the timer lit.
    fn set_sounds(&self, p: &sounds_view::SoundsPage);
    /// A short line over the home and the Sounds page ("" none): a refusal.
    fn set_sounds_notice(&self, line: &str);
    /// The sounds' controls: ("toggle", key), ("timer", minutes), ("all-off", "").
    fn on_sounds_action(&self, f: impl Fn(String, String) + 'static);
    /// The intercom's buttons on the widget (intercom_view.rs: `press`).
    fn on_intercom_action(&self, f: impl Fn(String, String) + 'static);
    /// A sound's level bar: (key, 0-100).
    fn on_sounds_level(&self, f: impl Fn(String, i32) + 'static);
    fn set_settings_values(&self, v: &SettingsView);
    fn set_setup(&self, wifi: &str, ha: &str);
    /// The link page: its QR code (None = leave it), a status line, linked.
    fn set_setup_link(&self, qr: Option<Image>, status: &str, linked: bool);
    /// The link page's "Search again" (the address was picked on the screen).
    fn set_setup_search(&self, on: bool);
    fn set_music(&self, m: Option<&MusicView>);
    /// The control center: open or not, its tiles, the brightness (percent) and "Auto".
    fn set_control(
        &self,
        open: bool,
        tiles: &[control::ControlTileView],
        brightness: u8,
        auto: bool,
        auto_label: &str,
    );
    fn set_control_open(&self, open: bool);
    fn get_control_open(&self) -> bool;
    /// AirPlay's cover art (None: an empty square) and paused (the play glyph).
    fn set_music_cover(&self, cover: Option<Image>, paused: bool);
    fn on_control_tile(&self, f: impl Fn(String) + 'static);
    /// The photo just taken over everything (None: hidden), with its line ("Saved · 12:47").
    /// One photo of the gallery (its page) and its date.
    fn set_photo(&self, photo: Image, caption: &str);
    fn on_photo_delete(&self, f: impl Fn() + 'static);
    /// The camera page: the live picture (None: keep), its state ("live", "starting", "covered",
    /// "taking") and the countdown ("" none).
    fn set_camera(&self, frame: Option<Image>, state: &str, count: &str);
    fn set_camera_caption(&self, caption: &str);
    fn set_photo_thumbs(&self, thumbs: Vec<Image>);
    /// A camera of the house, on its card or its page: the picture now, or None and what to say.
    fn set_house_camera(&self, picture: Option<Image>, note: &str);
    /// Its page's title, and whether it has a card.
    fn set_house_camera_page(&self, title: &str, has_card: bool);
    /// The frame its picture must be whole in, in logical pixels.
    fn house_camera_frame(&self, page: bool) -> (f32, f32);
    fn on_house_camera_open(&self, f: impl Fn(usize) + 'static);
    fn on_house_camera_ok(&self, f: impl Fn() + 'static);
    /// Settings → Info: the page of updates.
    fn set_update(&self, u: &UpdateView);
    /// The install under way keeps its page: no arrow.
    fn set_update_held(&self, held: bool);
    fn on_update_check(&self, f: impl Fn() + 'static);
    /// Settings → Advanced → Poses: a row per pose of the catalogue.
    fn set_pose_rows(&self, rows: &[PoseRowData]);
    /// What is going on (looking, downloading, a failure); "" = nothing to say.
    fn set_poses_state(&self, s: &str);
    fn set_poses_busy(&self, busy: bool);
    /// The settings row's value: how many are installed.
    fn set_poses_value(&self, s: &str);
    fn on_pose_toggled(&self, f: impl Fn(String, bool) + 'static);
    fn on_poses_check(&self, f: impl Fn() + 'static);
    fn on_update_install(&self, f: impl Fn() + 'static);
    fn on_update_prerelease(&self, f: impl Fn(bool) + 'static);
    /// How an update ended: shown as a dialog until OK.
    fn show_update_result(&self, title: &str, text: &str, ok: bool);
    fn on_update_result_seen(&self, f: impl Fn() + 'static);
    fn on_camera_shoot(&self, f: impl Fn() + 'static);
    fn on_photo_open(&self, f: impl Fn(usize) + 'static);
    fn on_control_opened(&self, f: impl Fn() + 'static);
    fn on_control_volume(&self, f: impl Fn(i32) + 'static);
    fn on_control_brightness(&self, f: impl Fn(i32) + 'static);
    fn on_control_brightness_auto(&self, f: impl Fn() + 'static);
    /// Screen mirroring: a session is on, the sender's name, the video frame's size (pixels).
    fn set_mirror(&self, active: bool, source: &str, width: u32, height: u32);
    /// The mirrored video (the transport) or the demos' picture.
    fn set_mirror_frame(&self, frame: Image);
    /// The demos: the page's opening frozen at this point (0..1; below 0 = animated).
    fn set_mirror_freeze(&self, t: f32);
    /// The controls over a mirrored screen that fills the panel are shown.
    fn set_mirror_chrome(&self, shown: bool);
    /// A touch on the mirroring page (its controls stay a while longer).
    fn on_mirror_poked(&self, f: impl Fn() + 'static);
    /// The character's face (the conversation bar over the mirrored video).
    fn set_face(&self, face: Image);
    /// The character's portrait in a round badge (the board's header).
    fn set_portrait(&self, portrait: Image);
    /// The board's home button: where it rests (top left), whether it is shown; where a drag
    /// let it go.
    fn set_board_home(&self, x: f32, y: f32);
    fn set_board_home_shown(&self, shown: bool);
    fn get_board_home_shown(&self) -> bool;
    fn on_board_home_moved(&self, f: impl Fn(f32, f32) + 'static);
    fn on_music_toggle(&self, f: impl Fn() + 'static);
    /// The music's timer: the minutes it was set to (0: none), what is left in words; a tap asks
    /// for so many minutes (0: it stays on).
    fn set_music_timer(&self, minutes: i32, text: &str);
    fn on_music_timer(&self, f: impl Fn(i32) + 'static);
    fn on_music_next(&self, f: impl Fn() + 'static);
    /// "Interrompi" on the mirroring page: the sender's session is closed.
    fn on_mirror_stop(&self, f: impl Fn() + 'static);
    /// The X of the home's "setup complete" card.
    fn on_ready_dismissed(&self, f: impl Fn() + 'static);
    fn on_music_previous(&self, f: impl Fn() + 'static);
    fn set_settings_open(&self, open: bool);
    fn set_notifications_hidden(&self, hidden: bool);
    /// The volume HUD: percentage and whether it is shown.
    fn set_volume(&self, percent: u8, shown: bool);
    fn get_character_cx(&self) -> f32;
    fn get_character_top(&self) -> f32;
    fn get_character_height(&self) -> f32;

    fn on_state_changed(&self, f: impl Fn(&Self, String) + 'static);
    fn on_page_changed(&self, f: impl Fn(String) + 'static);
    fn on_talk_clicked(&self, f: impl Fn() + 'static);
    fn on_character_touched(&self, f: impl Fn() + 'static);
    /// A tap on the character of the home without its big buttons.
    fn on_character_tapped(&self, f: impl Fn() + 'static);
    fn on_stop_clicked(&self, f: impl Fn() + 'static);
    fn on_false_wake_clicked(&self, f: impl Fn() + 'static);
    fn on_message_ok(&self, f: impl Fn(usize) + 'static);
    fn on_language_chosen(&self, f: impl Fn(&Self, String) + 'static);
    fn on_home_assistant_clicked(&self, f: impl Fn() + 'static);
    /// Settings → Advanced → Suspend, confirmed.
    fn on_suspend_confirmed(&self, f: impl Fn() + 'static);
    fn on_screenshot_requested(&self, f: impl Fn(&Self) + 'static);
    /// A control of the screen was pressed (the tap sound).
    fn on_tap(&self, f: impl Fn() + 'static);
    /// The back of a page was pressed (before the page changes).
    fn on_back_pressed(&self, f: impl Fn() + 'static);
    /// Keys + and - of the simulator (+1, -1).
    fn on_volume_key(&self, f: impl Fn(i32) + 'static);
    /// Minutes.
    fn on_timer_start(&self, f: impl Fn(u32) + 'static);
    fn on_timer_pause(&self, f: impl Fn(String) + 'static);
    fn on_timer_cancel(&self, f: impl Fn(String) + 'static);
    fn on_undo_clicked(&self, f: impl Fn() + 'static);
    /// Hour, minute, days (bit 0 = Monday).
    /// Hour, minute, days, and the key of one of [`Screen::set_alarm_sounds`] ("": the bell).
    fn on_alarm_save(&self, f: impl Fn(u8, u8, u8, &str) + 'static);
    fn on_alarm_toggled(&self, f: impl Fn(u32, bool) + 'static);
    /// "Skipped" touched: it rings that time too.
    fn on_alarm_unskip(&self, f: impl Fn(u32) + 'static);
    fn on_alarm_delete(&self, f: impl Fn(u32) + 'static);
    fn on_snoozed(&self, f: impl Fn() + 'static);
    /// How the alarms wake somebody, and its minutes in words.
    fn set_alarm_manner(&self, m: crate::alarms::Manner, snooze: &str, sunrise: &str);
    fn get_alarm_manner(&self) -> crate::alarms::Manner;
    fn on_morning_toggled(&self, f: impl Fn(bool) + 'static);
    fn on_sunrise_step(&self, f: impl Fn(i32) + 'static);
    fn on_rising_toggled(&self, f: impl Fn(bool) + 'static);
    fn on_snooze_step(&self, f: impl Fn(i32) + 'static);
    fn on_notice_ok(&self, f: impl Fn() + 'static);
    fn on_notice_snooze(&self, f: impl Fn() + 'static);
    fn on_chat_new(&self, f: impl Fn() + 'static);
    fn on_chat_clear(&self, f: impl Fn() + 'static);
    fn on_save_chat_toggled(&self, f: impl Fn(bool) + 'static);
    /// On, start hour, end hour.
    fn on_night_changed(&self, f: impl Fn(bool, u32, u32) + 'static);
    fn on_setup_later(&self, f: impl Fn() + 'static);
    /// The first start's welcome page: "Welcome" in each language, (code, name in itself).
    fn set_welcome(&self, title: &str, rows: &[(String, String)]);
    /// The first start's Home Assistant page: "searching", "found", "none" or "saving"; the
    /// instances (name, URL); a line of explanation ("" none).
    /// The first start's search; a row whose address is https is shown but cannot be picked.
    fn set_find(&self, state: &str, rows: &[(String, String)], line: &str);
    /// The body is about to start again (restart.rs): the notice over everything, or none.
    fn set_restart(&self, v: Option<&restart::RestartView>);
    /// Its seconds left, and their part (1..0).
    fn set_restart_left(&self, seconds: i32, left: f32);
    fn on_find_search(&self, f: impl Fn() + 'static);
    fn on_find_pick(&self, f: impl Fn(String) + 'static);
    /// The "Ricordi" page (home-companion-brain): present, the tile/row status, the page's first line,
    /// profile, notes, facts (id, text, date), reminders (id, when, text).
    fn set_memories(&self, m: &MemoriesView);
    /// The house commands for later on the page "Scheduled" (later.rs), and touches on them.
    fn set_later(&self, v: &later::LaterView);
    fn on_later_touched(&self, f: impl Fn(String) + 'static);
    fn on_later_again(&self, f: impl Fn() + 'static);
    /// The page scrolled to its end (demo).
    fn set_scheduled_at_end(&self, on: bool);
    /// The agenda's page: its rows, whether it is out of date, what it says without any and when
    /// some were left out (agenda.rs).
    fn set_agenda(&self, rows: &[agenda::Row], note: &str, empty: &str, more: &str);
    /// The notice before an appointment, in words, and its keys.
    fn set_agenda_notice(&self, text: &str);
    fn on_agenda_notice_step(&self, f: impl Fn(i32) + 'static);
    /// Home Assistant has calendars, and the tile's words then.
    fn set_agenda_tile(&self, calendars: bool, text: &str);
    fn set_agenda_at_end(&self, on: bool);
    /// The shopping list: configured, open items (uid, text), the tile's line.
    /// The shopping list's rows: (uid, text, ticked and waiting a few seconds).
    fn set_shopping(&self, on: bool, items: &[(String, String, bool)], tile: &str);
    fn on_memory_delete(&self, f: impl Fn(i64) + 'static);
    /// "Right" on a fact to confirm.
    fn on_memory_confirm(&self, f: impl Fn(i64) + 'static);
    fn on_memories_forget(&self, f: impl Fn() + 'static);
    fn on_job_cancel(&self, f: impl Fn(i64) + 'static);
    fn on_shop_done(&self, f: impl Fn(String) + 'static);
    /// The recipe's page (recipe_ui.rs), and where its back goes.
    fn set_recipe(&self, v: &RecipeView);
    /// "Timer 10 min", or (`runs`) what is left of it ("" = nothing to wait for in this step).
    fn set_recipe_timer(&self, text: &str, runs: bool);
    /// Its tile in More ("" = none).
    fn set_recipe_tile(&self, line: &str);
    fn set_recipe_back(&self, page: &str);
    /// "next", "back", "repeat", "stop", "ingredients", "timer", "close".
    fn on_recipe_action(&self, f: impl Fn(String) + 'static);
    /// An ingredient touched, by its place.
    fn on_ingredient_tapped(&self, f: impl Fn(usize) + 'static);
    /// The character reads the page aloud: it stays, no conversation takes its place.
    fn set_reading(&self, on: bool);
    /// Settings → Home Assistant.
    fn set_ha_page(&self, v: &HaPageView);
    /// Linked: the Home Assistant row of Settings opens its page, else the QR code.
    fn set_ha_linked(&self, linked: bool);
    fn on_ha_check(&self, f: impl Fn() + 'static);
    /// A card of the home about Home Assistant: its page, repairing at once.
    fn on_ha_fix(&self, f: impl Fn() + 'static);
    /// Where the open page's back goes.
    fn set_page_back(&self, page: &str);
    fn on_ha_repair(&self, f: impl Fn(String) + 'static);
    fn on_ha_unlink(&self, f: impl Fn() + 'static);
    /// A choice of the Home Assistant page: its title, a line, (id, name, in use) of each option.
    fn set_ha_pick(&self, title: &str, hint: &str, rows: &[(String, String, bool)]);
    /// A choice opened (its kind) / one picked (its id).
    fn on_ha_pick(&self, f: impl Fn(String) + 'static);
    fn on_ha_picked(&self, f: impl Fn(String) + 'static);
    /// The OK after "All set".
    fn on_ha_ok(&self, f: impl Fn() + 'static);
    fn on_ha_dismiss(&self, f: impl Fn() + 'static);
    /// v0.2: a house command went through (the "done" card: shown, its line, with Undo).
    fn set_done(&self, shown: bool, line: &str, undo: bool);
    /// It is of a command for later: its Undo is a "Cancel".
    fn set_done_later(&self, on: bool);
    /// The big Undo pop-up (before the card): up, its time left (1..0).
    fn set_done_popup(&self, popup: bool, left: f32);
    /// The pop-up's two lines: the thing and its state.
    fn set_done_parts(&self, name: &str, state: &str);
    /// A house command waits for a yes: shown, the question, the line under it (the devices'
    /// names, or ""), the time left (1..0).
    fn set_ask(&self, shown: bool, title: &str, text: &str, left: f32);
    fn set_ask_left(&self, left: f32);
    /// A yes came (spoken or touched): the question's window says "Doing it…" under the
    /// devices' names (`title`), Cancel only (gone once touched, or when nothing can put it
    /// back: `cancelled`), until its done goes on in the same window.
    fn set_ask_working(&self, on: bool, title: &str, cancelled: bool);
    /// The done pop-up goes on from the question's window (its size and place).
    fn set_done_from_ask(&self, on: bool);
    /// Do not disturb: on, its line.
    fn set_dnd(&self, on: bool, line: &str);
    /// The Wi-Fi signal on every page header and in the control center: 0 not connected,
    /// 1..4 bars, -1 not known.
    fn set_wifi_level(&self, level: i32);
    /// The music page's spectrum: band levels and their peaks, 0..1, low bands first.
    fn set_music_spectrum(&self, bands: &[f32], peaks: &[f32]);
    /// Trying layouts of the music page (0..3).
    fn set_music_layout(&self, layout: i32);
    /// The layout's size in logical pixels (ui/fit.rs).
    fn set_screen_size(&self, w: f32, h: f32);
    /// The software renderer at another scale: texts, pictures and rings at whole panel pixels
    /// (`Fit` of design/tokens.slint, ui/picture.rs).
    fn set_scale(&self, scale: f32);
    /// A small panel (ui/fit.rs): the window asks for the layout that what is on screen wants.
    fn on_switch_layout(&self, f: impl Fn(bool) + 'static);
    /// What it wants now (always the desk's on another panel).
    fn get_small_wanted(&self) -> bool;
    /// On a small panel, draws from the next frame on with the small layout or the desk's scaled one:
    /// the window's scale, its size in logical pixels and the tokens, all at once. False: it was so.
    fn apply_layout(&self, small: bool) -> bool;
    /// The compact home (the clock higher, four cards) or the normal one.
    fn set_home_compact(&self, on: bool);
    fn on_home_compact_changed(&self, f: impl Fn(bool) + 'static);
    /// The home without its big buttons (Settings → Screen → Home).
    fn set_home_bare(&self, on: bool);
    fn on_home_bare_changed(&self, f: impl Fn(bool) + 'static);
    /// Settings → Volume: his voice and the night's limit.
    fn set_volume_more(&self, v: &VolumeMoreView);
    fn on_volume_voice_step(&self, f: impl Fn(i32) + 'static);
    fn on_volume_voice_test(&self, f: impl Fn() + 'static);
    fn on_volume_cap_on(&self, f: impl Fn(bool) + 'static);
    fn on_volume_cap_step(&self, f: impl Fn(i32) + 'static);
    /// Settings → how readily the character answers to his wake word (-1 less, 0, 1 more).
    fn set_wake_step(&self, step: i32);
    fn get_wake_step(&self) -> i32;
    fn on_wake_step_changed(&self, f: impl Fn(i32) + 'static);
    fn set_listen_step(&self, step: i32);
    fn get_listen_step(&self) -> i32;
    fn on_listen_step_changed(&self, f: impl Fn(i32) + 'static);
    /// Settings → Language and voice → Conversation mode (he listens again after every spoken answer).
    fn set_memory_on(&self, on: bool);
    fn on_memory_toggled(&self, f: impl Fn(bool) + 'static);
    fn set_conversation_mode(&self, on: bool);
    fn get_conversation_mode(&self) -> bool;
    fn on_conversation_mode_changed(&self, f: impl Fn(bool) + 'static);
    /// … and how many times in a row.
    fn set_conversation_max(&self, times: u32);
    fn get_conversation_max(&self) -> u32;
    fn on_conversation_max_changed(&self, f: impl Fn(i32) + 'static);
    /// The cloud services' use: the Home Assistant page's row ("" hides it) and its page.
    fn set_usage(&self, v: &UsageView);
    /// The microphone off: on, its line over the clock.
    fn set_mic_off(&self, on: bool, line: &str);
    /// The card of the microphone's switch: shown, on or off, its text.
    fn set_mic_hud(&self, shown: bool, on: bool, text: &str);
    /// "What to say": (icon, title, examples) per group.
    fn set_what(&self, rows: &[(String, String, String)]);
    fn on_done_undo(&self, f: impl Fn() + 'static);
    /// The pop-up's OK (or a tap around it).
    fn on_done_ok(&self, f: impl Fn() + 'static);
    fn on_ask_answered(&self, f: impl Fn(bool) + 'static);
    /// Cancel in the question's window (after the yes).
    fn on_ask_cancel(&self, f: impl Fn() + 'static);
    /// The intercom's window (None: closed).
    fn set_intercom(&self, v: Option<&IntercomWindow>);
    fn on_intercom_answered(&self, f: impl Fn(bool) + 'static);
    fn on_intercom_closed(&self, f: impl Fn() + 'static);
    /// A tile's question: its icon's path data in the question's window ("" = the brain's).
    fn set_ask_icon(&self, path: &str);
    /// The board's page: its name, its tiles, its place among the pages, and whether the
    /// board has nothing on it yet (with the line saying where tiles come from).
    fn set_board(
        &self,
        title: &str,
        tiles: &[board::draw::TileDraw],
        index: usize,
        count: usize,
        empty: bool,
        hint: &str,
    );
    /// The tiles of the pages before and after the board's page (empty: none), drawn beside
    /// it while a finger drags it across.
    fn set_board_sides(&self, prev: &[board::draw::TileDraw], next: &[board::draw::TileDraw]);
    /// Demo frames (`--state board-swipe`, `board-opening`): the board held where a finger
    /// would have it, pulled in from the home's edge by `pull` px, its pages moved by `slide`.
    fn set_board_held(&self, pull: f32, slide: f32);
    /// A finger started pulling the board in from the home's right edge.
    fn on_board_peek(&self, f: impl Fn() + 'static);
    /// The thin handle on the home's right edge (a page has tiles).
    fn set_board_handle(&self, on: bool);
    /// The custom widget's tiles.
    fn set_widget_tiles(&self, tiles: &[board::draw::TileDraw]);
    /// The tiles of the page beside it (`set_widget_beside`).
    fn set_widget_beside_tiles(&self, tiles: &[board::draw::TileDraw]);
    /// A tile touched: "page" or "widget", its index in its canvas.
    fn on_board_tapped(&self, f: impl Fn(String, i32) + 'static);
    /// A tile held (the same names): its controls.
    fn on_board_held(&self, f: impl Fn(String, i32) + 'static);
    /// The controls of a tile's device in the dialog "tile": its icon's path data, name and
    /// state, and the controls with their icons' path data.
    fn set_sheet(
        &self,
        icon: &str,
        name: &str,
        status: &str,
        controls: &[(board::controls::Control, String)],
    );
    /// A control touched: its id, its value, whether the finger lifted.
    fn on_sheet_act(&self, f: impl Fn(String, i32, bool) + 'static);
    /// A level dragged: where, its index, the value 0-100, the finger lifted.
    fn on_board_level(&self, f: impl Fn(String, i32, i32, bool) + 'static);
    /// A swipe across the board's page: +1 the next, -1 the previous.
    fn on_board_swiped(&self, f: impl Fn(i32) + 'static);
    /// A touch from the home's right edge is over: its outcome and how far it went (px).
    fn on_board_edge(&self, f: impl Fn(String, f32) + 'static);
}
