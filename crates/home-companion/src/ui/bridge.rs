// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! [`Screen`] for the window Slint generates: plain data in, rows and models out.

use super::*;

/// The board's tiles in Slint's struct.
fn board_tiles<T: From<BoardTileFields>>(tiles: &[board::draw::TileDraw]) -> Vec<T> {
    tiles
        .iter()
        .map(|t| T::from(BoardTileFields(t.clone())))
        .collect()
}

/// `rows` written over `current` row by row while they are the `same` things in the same order
/// (true). A new model would make its elements again, and a finger on one of them would lose
/// it: a drag stops, its lift is a tap on the new one.
fn update_rows<T: Clone + PartialEq + 'static>(
    current: &ModelRc<T>,
    rows: &[T],
    same: impl Fn(&T, &T) -> bool,
) -> bool {
    let Some(vm) = current.as_any().downcast_ref::<VecModel<T>>() else {
        return false;
    };
    let is_same = vm.row_count() == rows.len()
        && rows
            .iter()
            .enumerate()
            .all(|(i, r)| vm.row_data(i).is_some_and(|old| same(&old, r)));
    if is_same {
        for (i, r) in rows.iter().enumerate() {
            if vm.row_data(i).as_ref() != Some(r) {
                vm.set_row_data(i, r.clone());
            }
        }
    }
    is_same
}

/// Two rows of the board are the same tile: same place, kind and name (another page's tile at
/// the same place is another one).
macro_rules! same_tile {
    () => {
        |a, b| {
            (a.id, a.x, a.y, a.w, a.h) == (b.id, b.x, b.y, b.w, b.h)
                && a.kind == b.kind
                && a.name == b.name
        }
    };
}

/// A tile for `From` into the generated struct (one per renderer module).
pub struct BoardTileFields(pub board::draw::TileDraw);

/// Words of `Words` (companion.slint) and their keys in locales/*.toml (`[text]`).
macro_rules! words {
    ($w:ident, $f:ident, $($k:ident),* $(,)?) => {
        $w { $($k: $f(stringify!($k)).into(),)* }
    };
}

/// The days of a forecast as the generated rows (one type per renderer module).
macro_rules! forecast_rows {
    ($m:ident, $rows:expr) => {
        $rows
            .iter()
            .map(|r| $m::ForecastRow {
                day: r.day.as_str().into(),
                kind: r.kind.as_str().into(),
                condition: r.condition.as_str().into(),
                high: r.high.as_str().into(),
                low: r.low.as_str().into(),
                rain: r.rain.as_str().into(),
            })
            .collect::<Vec<_>>()
    };
}

macro_rules! model {
    ($v:expr) => {
        ModelRc::new(VecModel::from($v))
    };
}

/// Writes `rows` over the ones the screen has, only where they changed. A new model (returned to
/// be set) only when they are more or fewer: with it every row is made again, drawn again, and
/// what moved in it starts over.
pub(super) fn rewrite<T: Clone + PartialEq + 'static>(
    shown: &ModelRc<T>,
    rows: Vec<T>,
) -> Option<ModelRc<T>> {
    if shown.row_count() != rows.len() {
        return Some(model!(rows));
    }
    for (i, row) in rows.into_iter().enumerate() {
        if shown.row_data(i).as_ref() != Some(&row) {
            shown.set_row_data(i, row);
        }
    }
    None
}

/// How far into a turn of `turn` milliseconds Slint's clock is (0 to 1): `Motion.part` of
/// design/tokens.slint. Not `animation-tick()`: asking for it makes the loop of platform_fb.rs
/// wait a whole frame, late for the timers.
fn part_of_turn(turn: i64) -> f32 {
    use i_slint_core::{animations::current_tick, properties::evaluate_no_tracking};
    let turn = turn.max(1) as u64;
    (evaluate_no_tracking(current_tick).as_millis() % turn) as f32 / turn as f32
}

macro_rules! impl_screen {
    ($m:ident) => {
        impl Screen for $m::CompanionWindow {
            fn create() -> Result<Self, slint::PlatformError> {
                let ui = $m::CompanionWindow::new()?;
                ui.global::<$m::Motion>().on_part(part_of_turn);
                Ok(ui)
            }
            fn window(&self) -> &slint::Window {
                ComponentHandle::window(self)
            }
            fn run(&self) -> Result<(), slint::PlatformError> {
                ComponentHandle::run(self)
            }
            fn set_state(&self, s: &str) {
                $m::CompanionWindow::set_state(self, s.into())
            }
            fn get_state(&self) -> String {
                $m::CompanionWindow::get_state(self).into()
            }
            fn set_page(&self, s: &str) {
                $m::CompanionWindow::set_page(self, s.into())
            }
            fn get_page(&self) -> String {
                $m::CompanionWindow::get_page(self).into()
            }
            fn get_dialog(&self) -> String {
                $m::CompanionWindow::get_dialog(self).into()
            }
            fn set_dialog(&self, s: &str) {
                $m::CompanionWindow::set_dialog(self, s.into())
            }
            fn set_pose_place(&self, scale: f32, dx: f32, dy: f32) {
                $m::CompanionWindow::set_pose_scale(self, scale);
                $m::CompanionWindow::set_pose_dx(self, dx);
                $m::CompanionWindow::set_pose_dy(self, dy);
            }
            fn set_wide_stage(&self, on: bool) {
                self.global::<$m::Grid>().set_wide_stage(on);
            }
            fn set_scene_page(&self, scale: f32, left: f32, floor: f32) {
                $m::CompanionWindow::set_scene_page_scale(self, scale);
                $m::CompanionWindow::set_scene_left(self, left);
                $m::CompanionWindow::set_scene_floor(self, floor);
            }
            fn get_scene_room(&self) -> stage::Room {
                stage::Room {
                    beside: $m::CompanionWindow::get_scene_beside(self),
                    split: $m::CompanionWindow::get_scene_split(self),
                    below: $m::CompanionWindow::get_scene_below(self),
                }
            }
            fn set_pose(&self, i: Image) {
                $m::CompanionWindow::set_pose(self, i)
            }
            fn set_error_pose(&self, i: Image) {
                $m::CompanionWindow::set_error_pose(self, i)
            }
            fn set_dnd_prop(&self, i: Image) {
                $m::CompanionWindow::set_dnd_prop(self, i)
            }
            fn set_announcing(&self, on: bool) {
                $m::CompanionWindow::set_announcing(self, on)
            }
            fn set_lamp(&self, i: Image) {
                $m::CompanionWindow::set_lamp(self, i)
            }
            fn set_lamp_rect(&self, x: f32, y: f32, w: f32, h: f32) {
                $m::CompanionWindow::set_lamp_x(self, x);
                $m::CompanionWindow::set_lamp_y(self, y);
                $m::CompanionWindow::set_lamp_w(self, w);
                $m::CompanionWindow::set_lamp_h(self, h);
            }
            fn set_music_prop(&self, i: Image) {
                $m::CompanionWindow::set_music_prop(self, i)
            }
            fn set_frame(&self, i: Image) {
                $m::CompanionWindow::set_frame(self, i)
            }
            fn set_frame_rect(&self, x: f32, y: f32, w: f32, h: f32) {
                $m::CompanionWindow::set_frame_x(self, x);
                $m::CompanionWindow::set_frame_y(self, y);
                $m::CompanionWindow::set_frame_width(self, w);
                $m::CompanionWindow::set_frame_height(self, h);
            }
            fn set_character_name(&self, s: &str) {
                $m::CompanionWindow::set_character_name(self, s.into())
            }
            fn set_character_background(&self, c: Color) {
                $m::CompanionWindow::set_character_background(self, c)
            }
            fn set_color_listening(&self, c: Color) {
                $m::CompanionWindow::set_color_listening(self, c)
            }
            fn set_color_thinking(&self, c: Color) {
                $m::CompanionWindow::set_color_thinking(self, c)
            }
            fn set_color_speaking(&self, c: Color) {
                $m::CompanionWindow::set_color_speaking(self, c)
            }
            fn set_color_error(&self, c: Color) {
                $m::CompanionWindow::set_color_error(self, c)
            }
            fn set_phrase_listening(&self, s: &str) {
                $m::CompanionWindow::set_phrase_listening(self, s.into())
            }
            fn set_phrase_thinking(&self, s: &str) {
                $m::CompanionWindow::set_phrase_thinking(self, s.into())
            }
            fn set_phrase_error(&self, s: &str) {
                $m::CompanionWindow::set_phrase_error(self, s.into())
            }
            fn set_phrase_idle(&self, s: &str) {
                $m::CompanionWindow::set_phrase_idle(self, s.into())
            }
            fn set_phrase_starting(&self, s: &str) {
                $m::CompanionWindow::set_phrase_starting(self, s.into())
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
                    plus_minute,
                    timer_finished,
                    touch_to_stop,
                    section_device,
                    brains,
                    save_conversations,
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
                    sounds,
                    sounds_all,
                    sounds_all_off,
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
                );
                $m::CompanionWindow::set_t(self, w)
            }
            fn set_day_letters(&self, letters: &[String]) {
                let v: Vec<slint::SharedString> = letters.iter().map(|s| s.into()).collect();
                $m::CompanionWindow::set_day_letters(self, model!(v))
            }
            fn set_languages(&self, rows: &[(String, String, bool)]) {
                let v: Vec<$m::LanguageRow> = rows
                    .iter()
                    .map(|(c, n, s)| $m::LanguageRow {
                        code: c.into(),
                        name: n.into(),
                        selected: *s,
                    })
                    .collect();
                $m::CompanionWindow::set_languages(self, model!(v))
            }
            fn set_mouth(&self, x: f32, y: f32, w: f32, h: f32) {
                $m::CompanionWindow::set_mouth_x(self, x);
                $m::CompanionWindow::set_mouth_y(self, y);
                $m::CompanionWindow::set_mouth_width(self, w);
                $m::CompanionWindow::set_mouth_height(self, h);
            }
            fn set_clock(&self, s: &str) {
                $m::CompanionWindow::set_clock(self, s.into())
            }
            fn get_clock(&self) -> String {
                $m::CompanionWindow::get_clock(self).into()
            }
            fn set_date(&self, s: &str) {
                $m::CompanionWindow::set_date(self, s.into())
            }
            fn set_weather(&self, w: Option<(&str, &str, &str)>) {
                $m::CompanionWindow::set_weather_shown(self, w.is_some());
                if let Some((kind, condition, temperature)) = w {
                    $m::CompanionWindow::set_weather_kind(self, kind.into());
                    $m::CompanionWindow::set_weather_condition(self, condition.into());
                    $m::CompanionWindow::set_temperature(self, temperature.into());
                }
            }
            fn set_trends(&self, title: &str, cards: &[widgets::TrendCard], footer: &str) {
                let rows: Vec<$m::TrendRow> = cards
                    .iter()
                    .map(|c| $m::TrendRow {
                        name: c.name.as_str().into(),
                        detail: c.detail.as_str().into(),
                        value: c.value.as_str().into(),
                        change: c.change.as_str().into(),
                        trend: c.trend as i32,
                        // The width companion.slint gives it (520 at 1280).
                        curve: widgets::curve_path_in(&c.curve, fit::layout_width() - 760.0, 96.0)
                            .into(),
                        low: c.low.as_str().into(),
                        high: c.high.as_str().into(),
                    })
                    .collect();
                $m::CompanionWindow::set_trends_title(self, title.into());
                $m::CompanionWindow::set_trend_rows(self, model!(rows));
                $m::CompanionWindow::set_trends_footer(self, footer.into());
            }
            fn get_trends_kind(&self) -> String {
                $m::CompanionWindow::get_trends_kind(self).into()
            }
            fn set_trends_kind(&self, kind: &str) {
                $m::CompanionWindow::set_trends_kind(self, kind.into())
            }
            fn set_city(&self, v: &weather::CityView) {
                let (title, names, index, text, condition, rows, footer) = (
                    v.title,
                    v.names,
                    v.index,
                    v.text,
                    v.condition,
                    v.rows,
                    v.footer,
                );
                let names: Vec<slint::SharedString> =
                    names.iter().map(|n| n.as_str().into()).collect();
                $m::CompanionWindow::set_city_title(self, title.into());
                $m::CompanionWindow::set_city_names(self, model!(names));
                $m::CompanionWindow::set_city_index(self, index as i32);
                $m::CompanionWindow::set_city_icon(self, text.icon.into());
                $m::CompanionWindow::set_city_temperature(self, text.temperature.as_str().into());
                $m::CompanionWindow::set_city_condition(self, condition.into());
                $m::CompanionWindow::set_city_high(self, text.high.as_str().into());
                $m::CompanionWindow::set_city_low(self, text.low.as_str().into());
                let v = forecast_rows!($m, rows);
                $m::CompanionWindow::set_city_rows(self, model!(v));
                $m::CompanionWindow::set_city_footer(self, footer.into());
            }
            fn get_city_index(&self) -> i32 {
                $m::CompanionWindow::get_city_index(self)
            }
            fn on_city_chosen(&self, f: impl Fn(i32) + 'static) {
                $m::CompanionWindow::on_city_chosen(self, f)
            }
            fn set_weather_page(
                &self,
                icon: &str,
                high: &str,
                low: &str,
                rows: &[weather::ForecastRow],
            ) {
                $m::CompanionWindow::set_weather_icon(self, icon.into());
                $m::CompanionWindow::set_weather_high(self, high.into());
                $m::CompanionWindow::set_weather_low(self, low.into());
                let v = forecast_rows!($m, rows);
                $m::CompanionWindow::set_forecast_rows(self, model!(v))
            }
            fn set_choices(
                &self,
                todo: &[(String, String, bool)],
                calendars: &[(String, String, bool)],
            ) {
                let rows = |v: &[(String, String, bool)]| -> Vec<$m::ChoiceRow> {
                    v.iter()
                        .map(|(i, n, on)| $m::ChoiceRow {
                            id: i.as_str().into(),
                            name: n.as_str().into(),
                            on: *on,
                        })
                        .collect()
                };
                $m::CompanionWindow::set_choice_todo(self, model!(rows(todo)));
                $m::CompanionWindow::set_choice_calendars(self, model!(rows(calendars)))
            }
            fn on_choice_toggled(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_choice_toggled(self, move |id| f(id.into()))
            }
            fn set_panel(
                &self,
                on: bool,
                address: &str,
                qr: Option<Image>,
                devices: &[(String, String, String)],
                armed: &str,
                summary: &str,
            ) {
                $m::CompanionWindow::set_panel_on(self, on);
                $m::CompanionWindow::set_panel_address(self, address.into());
                if let Some(q) = qr {
                    $m::CompanionWindow::set_panel_qr(self, q);
                }
                let rows: Vec<$m::PanelDevice> = devices
                    .iter()
                    .map(|(id, line, detail)| $m::PanelDevice {
                        id: id.as_str().into(),
                        line: line.as_str().into(),
                        detail: detail.as_str().into(),
                    })
                    .collect();
                $m::CompanionWindow::set_panel_devices(self, model!(rows));
                $m::CompanionWindow::set_panel_armed(self, armed.into());
                $m::CompanionWindow::set_panel_summary(self, summary.into());
            }
            fn set_panel_ask_ready(&self, ready: bool) {
                $m::CompanionWindow::set_panel_ask_ready(self, ready);
            }
            fn set_panel_ask(&self, line: &str, code: &str) {
                $m::CompanionWindow::set_panel_ask_line(self, line.into());
                $m::CompanionWindow::set_panel_ask_code(self, code.into());
            }
            fn set_room_lock(&self, pages_locked: bool, pin_for_browsers: bool) {
                $m::CompanionWindow::set_pages_locked(self, pages_locked);
                $m::CompanionWindow::set_panel_ask_pin(self, pin_for_browsers);
            }
            fn on_page_free(&self, f: impl Fn(String) -> bool + 'static) {
                $m::CompanionWindow::on_page_free(self, move |p| f(p.into()))
            }
            fn set_ask_needs_pin(&self, on: bool) {
                $m::CompanionWindow::set_ask_needs_pin(self, on);
            }
            fn set_pin(&self, p: &PinView) {
                $m::CompanionWindow::set_pin_dots(self, p.dots as i32);
                $m::CompanionWindow::set_pin_message(self, p.message.as_str().into());
                $m::CompanionWindow::set_pin_message_bad(self, p.bad);
                $m::CompanionWindow::set_pin_closed(self, p.closed.is_some());
                let (big, text) = p.closed.clone().unwrap_or_default();
                $m::CompanionWindow::set_pin_closed_big(self, big.into());
                $m::CompanionWindow::set_pin_closed_text(self, text.into());
                $m::CompanionWindow::set_pin_why_title(self, p.why.0.as_str().into());
                $m::CompanionWindow::set_pin_why_text(self, p.why.1.as_str().into());
            }
            fn on_pin_key(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_pin_key(self, move |k| f(k.into()))
            }
            fn set_room_lock_page(&self, p: &RoomLockView) {
                $m::CompanionWindow::set_room_lock_view(self, p.view.into());
                $m::CompanionWindow::set_room_lock_name(self, p.room.as_str().into());
                $m::CompanionWindow::set_room_lock_trouble(self, p.trouble.as_str().into());
                $m::CompanionWindow::set_room_lock_trouble_bad(self, p.trouble_bad);
                $m::CompanionWindow::set_room_lock_can_turn_on(self, p.can_turn_on);
                $m::CompanionWindow::set_room_lock_can_repair(self, p.can_repair);
                $m::CompanionWindow::set_room_lock_can_retry(self, p.can_retry);
                $m::CompanionWindow::set_room_lock_pin_title(self, p.pin_title.as_str().into());
                $m::CompanionWindow::set_room_lock_summary(self, p.summary.as_str().into());
            }
            fn on_room_lock_action(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_room_lock_action(self, move |a| f(a.into()))
            }
            fn on_panel_toggled(&self, f: impl Fn(bool) + 'static) {
                $m::CompanionWindow::on_panel_toggled(self, f)
            }
            fn set_remote(&self, on: bool, sign: &str) {
                $m::CompanionWindow::set_remote_on(self, on);
                $m::CompanionWindow::set_remote_sign(self, sign.into());
            }
            fn on_remote_toggled(&self, f: impl Fn(bool) + 'static) {
                $m::CompanionWindow::on_remote_toggled(self, f)
            }
            fn on_remote_stop(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_remote_stop(self, f)
            }
            fn set_remote_confirm(&self, on: bool) {
                $m::CompanionWindow::set_remote_confirm(self, on);
            }
            fn set_remote_ask(&self, line: &str) {
                $m::CompanionWindow::set_remote_ask_line(self, line.into());
            }
            fn set_remote_ask_ready(&self, ready: bool) {
                $m::CompanionWindow::set_remote_ask_ready(self, ready);
            }
            fn on_remote_confirm_toggled(&self, f: impl Fn(bool) + 'static) {
                $m::CompanionWindow::on_remote_confirm_toggled(self, f)
            }
            fn on_remote_answered(&self, f: impl Fn(bool) + 'static) {
                $m::CompanionWindow::on_remote_answered(self, f)
            }
            fn remote_sign_rect(&self) -> Option<(f32, f32, f32, f32)> {
                if $m::CompanionWindow::get_remote_sign(self).is_empty() {
                    return None;
                }
                Some((
                    $m::CompanionWindow::get_remote_sign_x(self),
                    $m::CompanionWindow::get_remote_sign_y(self),
                    $m::CompanionWindow::get_remote_sign_w(self),
                    $m::CompanionWindow::get_remote_sign_h(self),
                ))
            }
            fn on_panel_revoke(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_panel_revoke(self, move |id| f(id.into()))
            }
            fn on_panel_revoke_all(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_panel_revoke_all(self, f)
            }
            fn on_panel_answered(&self, f: impl Fn(bool) + 'static) {
                $m::CompanionWindow::on_panel_answered(self, f)
            }
            fn set_cards(&self, cards: &[CardView]) {
                let v: Vec<$m::CardRow> = cards
                    .iter()
                    .map(|c| $m::CardRow {
                        kind: c.kind.into(),
                        title: c.title.as_str().into(),
                        text: c.text.as_str().into(),
                        left: c.left.as_str().into(),
                        remaining: c.remaining,
                        paused: c.paused,
                    })
                    .collect();
                $m::CompanionWindow::set_cards(self, model!(v))
            }
            fn set_widget(&self, w: &widgets::Shown) {
                let Some(v) = &w.view else {
                    $m::CompanionWindow::set_widget_shown(self, false);
                    return;
                };
                let rows: Vec<$m::WidgetRow> = v
                    .rows
                    .iter()
                    .map(|r| $m::WidgetRow {
                        key: r.key.as_str().into(),
                        left: r.left.as_str().into(),
                        text: r.text.as_str().into(),
                        right: r.right.as_str().into(),
                        note: r.note.as_str().into(),
                        change: r.change.as_str().into(),
                        trend: r.trend as i32,
                        curve: widgets::curve_path(&r.curve).into(),
                    })
                    .collect();
                $m::CompanionWindow::set_widget_kind(self, v.kind.key().into());
                $m::CompanionWindow::set_widget_title(self, v.title.as_str().into());
                $m::CompanionWindow::set_widget_aside(self, v.aside.as_str().into());
                $m::CompanionWindow::set_widget_rows(self, model!(rows));
                $m::CompanionWindow::set_widget_columns(self, v.columns);
                let h = v.hero.clone().unwrap_or_default();
                $m::CompanionWindow::set_widget_hero(
                    self,
                    $m::WeatherHero {
                        shown: v.hero.is_some(),
                        label: h.label.into(),
                        kind: h.kind.into(),
                        temp: h.temp.into(),
                        range: h.range.into(),
                    },
                );
                $m::CompanionWindow::set_widget_slots(self, w.slots as i32);
                $m::CompanionWindow::set_widget_index(self, w.index as i32);
                $m::CompanionWindow::set_widget_count(self, w.count as i32);
                $m::CompanionWindow::set_widget_seq(self, w.seq as i32);
                $m::CompanionWindow::set_widget_tappable(self, v.kind.tappable(w.slots));
                let live = v.live.clone().unwrap_or_default();
                $m::CompanionWindow::set_widget_live_shown(self, v.live.is_some());
                $m::CompanionWindow::set_widget_live(
                    self,
                    $m::WidgetRow {
                        key: live.key.into(),
                        left: live.left.into(),
                        text: live.text.into(),
                        right: live.right.into(),
                        note: live.note.into(),
                        trend: live.trend as i32,
                        ..Default::default()
                    },
                );
                $m::CompanionWindow::set_widget_shown(self, true);
            }
            fn set_widget_settings(
                &self,
                pages: &[widgets::PageSetting],
                every: u32,
                summary: &str,
            ) {
                let rows: Vec<$m::WidgetPage> = pages
                    .iter()
                    .map(|p| $m::WidgetPage {
                        key: p.page.key().into(),
                        label: p.label.as_str().into(),
                        on: p.on,
                        hint: p.hint.as_str().into(),
                    })
                    .collect();
                $m::CompanionWindow::set_widget_pages(self, model!(rows));
                $m::CompanionWindow::set_widget_every(self, every as i32);
                $m::CompanionWindow::set_widget_summary(self, summary.into());
            }
            fn on_widget_toggled(&self, f: impl Fn(String, bool) + 'static) {
                $m::CompanionWindow::on_widget_toggled(self, move |k, on| f(k.into(), on))
            }
            fn on_widget_every_stepped(&self, f: impl Fn(i32) + 'static) {
                $m::CompanionWindow::on_widget_every_stepped(self, f)
            }
            fn on_widget_tapped(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_widget_tapped(self, f)
            }
            fn on_widget_swiped(&self, f: impl Fn(i32) + 'static) {
                $m::CompanionWindow::on_widget_swiped(self, f)
            }
            fn set_offline(&self, offline: bool) {
                $m::CompanionWindow::set_offline(self, offline)
            }
            fn set_starting(&self, starting: bool) {
                $m::CompanionWindow::set_starting(self, starting)
            }
            fn set_still(&self, still: bool) {
                self.global::<$m::Motion>().set_still(still);
                $m::CompanionWindow::set_still(self, still)
            }
            fn set_night(&self, on: bool, line: &str, alarm: bool) {
                $m::CompanionWindow::set_night(self, on);
                $m::CompanionWindow::set_night_line(self, line.into());
                $m::CompanionWindow::set_night_alarm(self, alarm);
            }
            fn set_heard(&self, s: &str) {
                $m::CompanionWindow::set_heard(self, s.into())
            }
            fn set_answer(&self, s: &str) {
                // Too long for the conversation bar over a full-screen page (the board).
                $m::CompanionWindow::set_answer_long(
                    self,
                    s.chars().count() > crate::ui::screen::BAR_ANSWER,
                );
                $m::CompanionWindow::set_answer(self, s.into())
            }
            fn set_wave(&self, bars: &[f32]) {
                // Update the existing model row by row (only the bars redraw); replace it when
                // its length differs.
                let current = $m::CompanionWindow::get_wave(self);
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
                $m::CompanionWindow::set_wave(self, model!(bars.to_vec()))
            }
            fn set_notice(&self, shown: bool, title: &str, text: &str, when: &str, later: &str) {
                $m::CompanionWindow::set_notice_title(self, title.into());
                $m::CompanionWindow::set_notice_text(self, text.into());
                $m::CompanionWindow::set_notice_when(self, when.into());
                $m::CompanionWindow::set_notice_later(self, later.into());
                $m::CompanionWindow::set_notice_shown(self, shown);
            }
            fn set_ringing(&self, name: &str, since: &str, alarm: bool) {
                $m::CompanionWindow::set_ringing_name(self, name.into());
                $m::CompanionWindow::set_ringing_since(self, since.into());
                $m::CompanionWindow::set_ringing_alarm(self, alarm);
            }
            fn set_chat(&self, rows: &[(String, String)]) {
                let v: Vec<$m::ChatRow> = rows
                    .iter()
                    .map(|(k, t)| $m::ChatRow {
                        kind: k.into(),
                        text: t.into(),
                    })
                    .collect();
                $m::CompanionWindow::set_chat(self, model!(v))
            }
            fn set_timer_rows(&self, rows: &[TimerLineView]) {
                let v: Vec<$m::TimerRow> = rows
                    .iter()
                    .map(|r| $m::TimerRow {
                        id: r.id.as_str().into(),
                        name: r.name.as_str().into(),
                        detail: r.detail.as_str().into(),
                        left: r.left.as_str().into(),
                        remaining: r.remaining,
                        paused: r.paused,
                    })
                    .collect();
                $m::CompanionWindow::set_timer_rows(self, model!(v))
            }
            fn set_alarm_rows(&self, rows: &[AlarmLineView]) {
                let v: Vec<$m::AlarmRow> = rows
                    .iter()
                    .map(|r| $m::AlarmRow {
                        id: r.id as i32,
                        time: r.time.as_str().into(),
                        days: r.days.as_str().into(),
                        on: r.on,
                    })
                    .collect();
                $m::CompanionWindow::set_alarm_rows(self, model!(v))
            }
            fn set_undo(&self, text: &str) {
                $m::CompanionWindow::set_undo_text(self, text.into())
            }
            fn set_notes(&self, rows: &[(i64, String, String)], words: [&str; 3]) {
                let v: Vec<$m::JobRow> = rows
                    .iter()
                    .map(|(id, t, w)| $m::JobRow {
                        id: *id as i32,
                        text: t.as_str().into(),
                        when: w.as_str().into(),
                    })
                    .collect();
                $m::CompanionWindow::set_note_rows(self, model!(v));
                $m::CompanionWindow::set_notes_title(self, words[0].into());
                $m::CompanionWindow::set_notes_hint(self, words[1].into());
                $m::CompanionWindow::set_notes_empty(self, words[2].into());
            }
            fn set_to_check(&self, openings: &[(String, String)], batteries: &[(String, String)]) {
                let rows = |v: &[(String, String)]| -> Vec<$m::WidgetRow> {
                    v.iter()
                        .map(|(name, right)| $m::WidgetRow {
                            text: name.as_str().into(),
                            right: right.as_str().into(),
                            ..Default::default()
                        })
                        .collect()
                };
                $m::CompanionWindow::set_check_openings(self, model!(rows(openings)));
                $m::CompanionWindow::set_check_batteries(self, model!(rows(batteries)));
            }
            fn set_intercom_page(&self, s: &intercom_view::IntercomSource) {
                let row = |r: &widgets::WidgetRow| $m::WidgetRow {
                    key: r.key.as_str().into(),
                    text: r.text.as_str().into(),
                    right: r.right.as_str().into(),
                    note: r.note.as_str().into(),
                    trend: r.trend as i32,
                    ..Default::default()
                };
                let rooms: Vec<$m::WidgetRow> = s.rooms.iter().map(row).collect();
                $m::CompanionWindow::set_intercom_page_title(self, s.title.as_str().into());
                $m::CompanionWindow::set_intercom_rooms(self, model!(rooms));
                $m::CompanionWindow::set_intercom_last_shown(self, s.last.is_some());
                $m::CompanionWindow::set_intercom_last(
                    self,
                    s.last.as_ref().map(row).unwrap_or_default(),
                );
            }
            fn on_note_delete(&self, f: impl Fn(i64) + 'static) {
                $m::CompanionWindow::on_note_delete(self, move |id| f(id as i64))
            }
            fn set_tile_widgets(&self, line: &str) {
                $m::CompanionWindow::set_tile_widgets(self, line.into());
            }
            fn set_radio(&self, on: bool, p: &radio_view::RadioPage) {
                let st = |v: &radio_view::StationView| $m::RadioStation {
                    key: v.key.as_str().into(),
                    initials: v.initials.as_str().into(),
                    name: v.name.as_str().into(),
                    detail: v.detail.as_str().into(),
                    playing: v.playing,
                    favourite: v.favourite,
                };
                let favs: Vec<$m::RadioStation> = p.favourites.iter().map(st).collect();
                $m::CompanionWindow::set_radio_on(self, on);
                $m::CompanionWindow::set_radio_empty(self, p.empty);
                $m::CompanionWindow::set_radio_now(self, st(&p.now));
                $m::CompanionWindow::set_radio_subtitle(self, p.subtitle.as_str().into());
                $m::CompanionWindow::set_radio_detail(self, p.detail.as_str().into());
                $m::CompanionWindow::set_radio_state(self, p.state.as_str().into());
                $m::CompanionWindow::set_radio_sounding(self, p.sounding);
                $m::CompanionWindow::set_radio_favourites(self, model!(favs));
                $m::CompanionWindow::set_radio_bar(self, p.bar.as_str().into());
            }
            fn set_stations(&self, p: &radio_view::StationsPage) {
                let chips: Vec<slint::SharedString> =
                    p.chips.iter().map(|c| c.as_str().into()).collect();
                let rows: Vec<$m::RadioStation> = p
                    .rows
                    .iter()
                    .map(|v| $m::RadioStation {
                        key: v.key.as_str().into(),
                        initials: v.initials.as_str().into(),
                        name: v.name.as_str().into(),
                        detail: v.detail.as_str().into(),
                        playing: v.playing,
                        favourite: v.favourite,
                    })
                    .collect();
                $m::CompanionWindow::set_stations_chips(self, model!(chips));
                $m::CompanionWindow::set_stations_chosen(self, p.chosen as i32);
                $m::CompanionWindow::set_stations_state(self, p.state.as_str().into());
                $m::CompanionWindow::set_stations_rows(self, model!(rows));
            }
            fn set_radio_notice(&self, line: &str) {
                $m::CompanionWindow::set_radio_notice(self, line.into());
            }
            fn set_settings_at_end(&self, end: bool) {
                $m::CompanionWindow::set_settings_at_end(self, end);
            }
            fn set_suspend_shown(&self, shown: bool) {
                $m::CompanionWindow::set_suspend_shown(self, shown);
            }
            fn set_more_at_end(&self, end: bool) {
                $m::CompanionWindow::set_more_at_end(self, end);
            }
            fn on_radio_action(&self, f: impl Fn(String, String) + 'static) {
                $m::CompanionWindow::on_radio_action(self, move |a, k| f(a.into(), k.into()))
            }
            fn set_sounds(&self, p: &sounds_view::SoundsPage) {
                let tiles: Vec<$m::SoundTile> = p
                    .tiles
                    .iter()
                    .map(|t| $m::SoundTile {
                        key: t.key.as_str().into(),
                        name: t.name.as_str().into(),
                        on: t.on,
                        level: t.level as i32,
                    })
                    .collect();
                // Row by row while the sounds are the same (a level bar being dragged keeps
                // its finger: a new model would make its tile again).
                let current = $m::CompanionWindow::get_sounds_tiles(self);
                if !update_rows(&current, &tiles, |a, b| a.key == b.key) {
                    $m::CompanionWindow::set_sounds_tiles(self, model!(tiles));
                }
                $m::CompanionWindow::set_sounds_on_count(self, p.on as i32);
                $m::CompanionWindow::set_sounds_bar(self, p.bar.as_str().into());
                $m::CompanionWindow::set_sounds_timer(self, p.timer as i32);
            }
            fn set_sounds_notice(&self, line: &str) {
                $m::CompanionWindow::set_sounds_notice(self, line.into());
            }
            fn on_sounds_action(&self, f: impl Fn(String, String) + 'static) {
                $m::CompanionWindow::on_sounds_action(self, move |a, k| f(a.into(), k.into()))
            }
            fn on_intercom_action(&self, f: impl Fn(String, String) + 'static) {
                $m::CompanionWindow::on_intercom_action(self, move |a, k| f(a.into(), k.into()))
            }
            fn on_sounds_level(&self, f: impl Fn(String, i32) + 'static) {
                $m::CompanionWindow::on_sounds_level(self, move |k, v| f(k.into(), v))
            }
            fn set_tiles(&self, chat: &str, timers: &str, settings: &str) {
                $m::CompanionWindow::set_tile_chat(self, chat.into());
                $m::CompanionWindow::set_tile_timers(self, timers.into());
                $m::CompanionWindow::set_tile_settings(self, settings.into());
            }
            fn set_settings_values(&self, v: &SettingsView) {
                $m::CompanionWindow::set_language_name(self, v.language_name.as_str().into());
                $m::CompanionWindow::set_brains(self, v.brains.as_str().into());
                $m::CompanionWindow::set_ha_status(self, v.ha_status.as_str().into());
                $m::CompanionWindow::set_version(self, v.version.as_str().into());
                $m::CompanionWindow::set_screen_status(self, v.screen_status.as_str().into());
                $m::CompanionWindow::set_save_chat(self, v.save_chat);
                $m::CompanionWindow::set_night_on(self, v.night_on);
                $m::CompanionWindow::set_night_start(self, v.night_start as i32);
                $m::CompanionWindow::set_night_end(self, v.night_end as i32);
            }
            fn set_setup(&self, wifi: &str, ha: &str) {
                $m::CompanionWindow::set_setup_wifi(self, wifi.into());
                $m::CompanionWindow::set_setup_ha(self, ha.into());
            }
            fn set_setup_link(&self, qr: Option<Image>, status: &str, linked: bool) {
                if let Some(q) = qr {
                    $m::CompanionWindow::set_setup_qr(self, q);
                }
                $m::CompanionWindow::set_setup_status(self, status.into());
                $m::CompanionWindow::set_setup_linked(self, linked);
            }
            fn set_setup_search(&self, on: bool) {
                $m::CompanionWindow::set_setup_search(self, on);
            }
            fn set_music(&self, m: Option<&MusicView>) {
                $m::CompanionWindow::set_music_playing(self, m.is_some());
                if let Some(m) = m {
                    $m::CompanionWindow::set_music_title(self, m.title.as_str().into());
                    $m::CompanionWindow::set_music_artist(self, m.artist.as_str().into());
                    $m::CompanionWindow::set_music_album(self, m.album.as_str().into());
                    $m::CompanionWindow::set_music_source(self, m.source.as_str().into());
                }
            }
            fn set_settings_open(&self, open: bool) {
                $m::CompanionWindow::set_settings_open(self, open);
                if !open {
                    $m::CompanionWindow::set_dialog(self, "".into());
                }
            }
            fn set_notifications_hidden(&self, hidden: bool) {
                $m::CompanionWindow::set_notifications_hidden(self, hidden)
            }
            fn set_control(
                &self,
                open: bool,
                tiles: &[control::ControlTileView],
                brightness: u8,
                auto: bool,
                auto_label: &str,
            ) {
                use $m::ControlRow;
                let rows: Vec<ControlRow> = tiles
                    .iter()
                    .map(|t| ControlRow {
                        key: t.key.into(),
                        label: t.label.as_str().into(),
                        status: t.status.as_str().into(),
                        on: t.on,
                        enabled: t.enabled,
                        tappable: t.tappable,
                    })
                    .collect();
                $m::CompanionWindow::set_control_tiles(self, model!(rows));
                $m::CompanionWindow::set_brightness(self, brightness as i32);
                $m::CompanionWindow::set_brightness_auto(self, auto);
                $m::CompanionWindow::set_brightness_label(self, auto_label.into());
                $m::CompanionWindow::set_control_open(self, open);
            }
            fn set_control_open(&self, open: bool) {
                $m::CompanionWindow::set_control_open(self, open)
            }
            fn get_control_open(&self) -> bool {
                $m::CompanionWindow::get_control_open(self)
            }
            fn set_music_cover(&self, cover: Option<Image>, paused: bool) {
                $m::CompanionWindow::set_music_cover(self, cover.unwrap_or_default());
                $m::CompanionWindow::set_music_paused(self, paused);
            }
            fn set_photo(&self, photo: Image, caption: &str) {
                $m::CompanionWindow::set_photo(self, photo);
                $m::CompanionWindow::set_photo_caption(self, caption.into());
            }
            fn on_photo_delete(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_photo_delete(self, f)
            }
            fn set_camera(&self, frame: Option<Image>, state: &str, count: &str) {
                if let Some(f) = frame {
                    $m::CompanionWindow::set_camera_frame(self, f);
                }
                $m::CompanionWindow::set_camera_state(self, state.into());
                $m::CompanionWindow::set_camera_count(self, count.into());
            }
            fn set_update(&self, u: &UpdateView) {
                $m::CompanionWindow::set_update_facts(self, u.facts.as_str().into());
                $m::CompanionWindow::set_update_state(self, u.state.as_str().into());
                $m::CompanionWindow::set_update_notes(self, u.notes.as_str().into());
                $m::CompanionWindow::set_update_sha(self, u.sha.as_str().into());
                $m::CompanionWindow::set_update_attention(self, u.attention);
                $m::CompanionWindow::set_update_install(self, u.install.as_str().into());
                $m::CompanionWindow::set_update_busy(self, u.busy);
                $m::CompanionWindow::set_update_question(self, u.question.as_str().into());
                $m::CompanionWindow::set_update_confirm_text(self, u.confirm.as_str().into());
                let steps: Vec<$m::UpdateStep> = u
                    .steps
                    .iter()
                    .map(|s| $m::UpdateStep {
                        label: s.label.as_str().into(),
                        detail: s.detail.as_str().into(),
                        state: s.state.into(),
                    })
                    .collect();
                let shown = $m::CompanionWindow::get_update_steps(self);
                if let Some(new) = rewrite(&shown, steps) {
                    $m::CompanionWindow::set_update_steps(self, new);
                }
                $m::CompanionWindow::set_update_progress(self, u.progress);
                $m::CompanionWindow::set_update_switch_shown(self, u.prerelease.is_some());
                $m::CompanionWindow::set_update_prerelease(self, u.prerelease.unwrap_or(false));
            }
            fn set_update_held(&self, held: bool) {
                $m::CompanionWindow::set_update_held(self, held)
            }
            fn on_update_check(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_update_check(self, f)
            }
            fn set_pose_rows(&self, rows: &[PoseRowData]) {
                let v: Vec<$m::PoseRow> = rows
                    .iter()
                    .map(|(n, l, v, on, busy)| $m::PoseRow {
                        name: n.into(),
                        label: l.into(),
                        value: v.into(),
                        on: *on,
                        busy: *busy,
                    })
                    .collect();
                $m::CompanionWindow::set_pose_rows(self, model!(v))
            }
            fn set_poses_state(&self, s: &str) {
                $m::CompanionWindow::set_poses_state(self, s.into())
            }
            fn set_poses_busy(&self, busy: bool) {
                $m::CompanionWindow::set_poses_busy(self, busy)
            }
            fn set_poses_value(&self, s: &str) {
                $m::CompanionWindow::set_poses_value(self, s.into())
            }
            fn on_pose_toggled(&self, f: impl Fn(String, bool) + 'static) {
                $m::CompanionWindow::on_pose_toggled(self, move |n, on| f(n.into(), on))
            }
            fn on_poses_check(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_poses_check(self, f)
            }
            fn on_update_install(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_update_install_clicked(self, f)
            }
            fn on_update_prerelease(&self, f: impl Fn(bool) + 'static) {
                $m::CompanionWindow::on_update_prerelease_changed(self, f)
            }
            fn show_update_result(&self, title: &str, text: &str, ok: bool) {
                $m::CompanionWindow::set_update_result_title(self, title.into());
                $m::CompanionWindow::set_update_result_text(self, text.into());
                $m::CompanionWindow::set_update_result_ok(self, ok);
                $m::CompanionWindow::set_dialog(self, "update-result".into());
            }
            fn on_update_result_seen(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_update_result_seen(self, f)
            }
            fn set_camera_caption(&self, caption: &str) {
                $m::CompanionWindow::set_camera_caption(self, caption.into())
            }
            fn set_photo_thumbs(&self, thumbs: Vec<Image>) {
                $m::CompanionWindow::set_photo_thumbs(self, model!(thumbs))
            }
            fn on_camera_shoot(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_camera_shoot(self, f)
            }
            fn on_photo_open(&self, f: impl Fn(usize) + 'static) {
                $m::CompanionWindow::on_photo_open(self, move |i| f(i.max(0) as usize))
            }
            fn on_control_tile(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_control_tile(self, move |k| f(k.into()))
            }
            fn on_control_opened(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_control_opened(self, f)
            }
            fn on_control_volume(&self, f: impl Fn(i32) + 'static) {
                $m::CompanionWindow::on_control_volume(self, f)
            }
            fn on_control_brightness(&self, f: impl Fn(i32) + 'static) {
                $m::CompanionWindow::on_control_brightness(self, f)
            }
            fn on_control_brightness_auto(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_control_brightness_auto(self, f)
            }
            fn set_mirror(&self, active: bool, source: &str, width: u32, height: u32) {
                $m::CompanionWindow::set_mirror_active(self, active);
                $m::CompanionWindow::set_mirror_source(self, source.into());
                if width > 0 && height > 0 {
                    $m::CompanionWindow::set_mirror_frame_width(self, width as f32);
                    $m::CompanionWindow::set_mirror_frame_height(self, height as f32);
                }
            }
            fn set_mirror_frame(&self, frame: Image) {
                $m::CompanionWindow::set_mirror_frame(self, frame)
            }
            fn set_mirror_freeze(&self, t: f32) {
                $m::CompanionWindow::set_mirror_freeze(self, t)
            }
            fn set_mirror_chrome(&self, shown: bool) {
                $m::CompanionWindow::set_mirror_chrome(self, shown)
            }
            fn on_mirror_poked(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_mirror_poked(self, f)
            }
            fn set_face(&self, face: Image) {
                $m::CompanionWindow::set_face(self, face)
            }
            fn set_portrait(&self, portrait: Image) {
                $m::CompanionWindow::set_portrait(self, portrait)
            }
            fn set_board_home(&self, x: f32, y: f32) {
                $m::CompanionWindow::set_board_home_x(self, x);
                $m::CompanionWindow::set_board_home_y(self, y);
            }
            fn set_board_home_shown(&self, shown: bool) {
                $m::CompanionWindow::set_board_home_shown(self, shown)
            }
            fn get_board_home_shown(&self) -> bool {
                $m::CompanionWindow::get_board_home_shown(self)
            }
            fn on_board_home_moved(&self, f: impl Fn(f32, f32) + 'static) {
                $m::CompanionWindow::on_board_home_moved(self, f)
            }
            fn on_music_toggle(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_music_toggle(self, f)
            }
            fn on_music_next(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_music_next(self, f)
            }
            fn on_ready_dismissed(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_ready_dismissed(self, f)
            }
            fn on_mirror_stop(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_mirror_stop(self, f)
            }
            fn on_music_previous(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_music_previous(self, f)
            }
            fn set_volume(&self, percent: u8, shown: bool) {
                $m::CompanionWindow::set_volume(self, percent as i32);
                $m::CompanionWindow::set_volume_shown(self, shown);
            }
            fn get_character_cx(&self) -> f32 {
                $m::CompanionWindow::get_character_cx(self)
            }
            fn get_character_top(&self) -> f32 {
                $m::CompanionWindow::get_character_top(self)
            }
            fn get_character_height(&self) -> f32 {
                $m::CompanionWindow::get_character_height(self)
            }
            fn on_state_changed(&self, f: impl Fn(&Self, String) + 'static) {
                let weak = self.as_weak();
                $m::CompanionWindow::on_state_changed(self, move |s| {
                    if let Some(app) = weak.upgrade() {
                        f(&app, s.into());
                    }
                })
            }
            fn on_page_changed(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_page_changed(self, move |s| f(s.into()))
            }
            fn on_talk_clicked(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_talk_clicked(self, f)
            }
            fn on_character_touched(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_character_touched(self, f)
            }
            fn on_stop_clicked(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_stop_clicked(self, f)
            }
            fn on_false_wake_clicked(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_false_wake_clicked(self, f)
            }
            fn on_message_ok(&self, f: impl Fn(usize) + 'static) {
                $m::CompanionWindow::on_message_ok(self, move |i| f(i.max(0) as usize))
            }
            fn on_language_chosen(&self, f: impl Fn(&Self, String) + 'static) {
                let weak = self.as_weak();
                $m::CompanionWindow::on_language_chosen(self, move |s| {
                    if let Some(app) = weak.upgrade() {
                        f(&app, s.into());
                    }
                })
            }
            fn on_home_assistant_clicked(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_home_assistant_clicked(self, f)
            }
            fn on_suspend_confirmed(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_suspend_confirmed(self, f)
            }
            fn on_volume_key(&self, f: impl Fn(i32) + 'static) {
                $m::CompanionWindow::on_volume_key(self, f)
            }
            fn on_tap(&self, f: impl Fn() + 'static) {
                self.global::<$m::Feedback>().on_tap(f)
            }
            fn on_back_pressed(&self, f: impl Fn() + 'static) {
                self.global::<$m::Feedback>().on_back(f)
            }
            fn on_screenshot_requested(&self, f: impl Fn(&Self) + 'static) {
                let weak = self.as_weak();
                $m::CompanionWindow::on_screenshot_requested(self, move || {
                    if let Some(app) = weak.upgrade() {
                        f(&app);
                    }
                })
            }
            fn on_timer_start(&self, f: impl Fn(u32) + 'static) {
                $m::CompanionWindow::on_timer_start(self, move |m| f(m.max(1) as u32))
            }
            fn on_timer_pause(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_timer_pause(self, move |id| f(id.into()))
            }
            fn on_timer_cancel(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_timer_cancel(self, move |id| f(id.into()))
            }
            fn on_undo_clicked(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_undo_clicked(self, f)
            }
            fn on_alarm_save(&self, f: impl Fn(u8, u8, u8) + 'static) {
                $m::CompanionWindow::on_alarm_save(self, move |h, m, d| {
                    f(
                        h.clamp(0, 23) as u8,
                        m.clamp(0, 59) as u8,
                        d.clamp(0, 127) as u8,
                    )
                })
            }
            fn on_alarm_toggled(&self, f: impl Fn(u32, bool) + 'static) {
                $m::CompanionWindow::on_alarm_toggled(self, move |id, on| f(id.max(0) as u32, on))
            }
            fn on_alarm_delete(&self, f: impl Fn(u32) + 'static) {
                $m::CompanionWindow::on_alarm_delete(self, move |id| f(id.max(0) as u32))
            }
            fn on_snooze(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_snooze(self, f)
            }
            fn on_notice_ok(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_notice_ok(self, f)
            }
            fn on_notice_snooze(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_notice_snooze(self, f)
            }
            fn on_chat_new(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_chat_new(self, f)
            }
            fn on_chat_clear(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_chat_clear(self, f)
            }
            fn on_save_chat_toggled(&self, f: impl Fn(bool) + 'static) {
                $m::CompanionWindow::on_save_chat_toggled(self, f)
            }
            fn on_night_changed(&self, f: impl Fn(bool, u32, u32) + 'static) {
                $m::CompanionWindow::on_night_changed(self, move |on, a, b| {
                    f(on, a.rem_euclid(24) as u32, b.rem_euclid(24) as u32)
                })
            }
            fn set_later(&self, v: &later::LaterView) {
                let rows: Vec<$m::LaterRow> = v
                    .rows
                    .iter()
                    .map(|r| $m::LaterRow {
                        id: r.id.as_str().into(),
                        name: r.name.as_str().into(),
                        detail: r.detail.as_str().into(),
                        note: r.note.as_str().into(),
                        bad: r.bad,
                        button: r.button.into(),
                    })
                    .collect();
                $m::CompanionWindow::set_later_rows(self, model!(rows));
                $m::CompanionWindow::set_later_note(self, v.note.as_str().into());
                $m::CompanionWindow::set_later_reading(self, v.reading);
                $m::CompanionWindow::set_later_retry(self, v.retry);
                $m::CompanionWindow::set_later_none(self, v.none);
            }
            fn on_later_touched(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_later_touched(self, move |id| f(id.into()))
            }
            fn on_later_again(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_later_again(self, f)
            }
            fn set_scheduled_at_end(&self, on: bool) {
                $m::CompanionWindow::set_scheduled_at_end(self, on)
            }
            fn set_memories(&self, m: &MemoriesView) {
                $m::CompanionWindow::set_brain_present(self, m.present);
                $m::CompanionWindow::set_tile_memories(self, m.tile.as_str().into());
                $m::CompanionWindow::set_tile_reminders(self, m.reminders_tile.as_str().into());
                $m::CompanionWindow::set_memories_status(self, m.status.as_str().into());
                $m::CompanionWindow::set_memories_sent(self, m.sent.as_str().into());
                $m::CompanionWindow::set_memories_more(self, m.more.as_str().into());
                let rows = |v: &[MemoryLine]| -> Vec<$m::MemoryRow> {
                    v.iter()
                        .map(|f| $m::MemoryRow {
                            id: f.id as i32,
                            text: f.text.as_str().into(),
                            date: f.date.as_str().into(),
                            dim: f.dim,
                        })
                        .collect()
                };
                $m::CompanionWindow::set_memory_rows(self, model!(rows(&m.facts)));
                $m::CompanionWindow::set_confirm_rows(self, model!(rows(&m.confirm)));
                let j: Vec<$m::JobRow> = m
                    .jobs
                    .iter()
                    .map(|(id, w, t)| $m::JobRow {
                        id: *id as i32,
                        when: w.into(),
                        text: t.into(),
                    })
                    .collect();
                $m::CompanionWindow::set_job_rows(self, model!(j));
                let e: Vec<$m::JobRow> = m
                    .events
                    .iter()
                    .enumerate()
                    .map(|(i, (w, t))| $m::JobRow {
                        id: -(i as i32) - 1,
                        when: w.into(),
                        text: t.into(),
                    })
                    .collect();
                $m::CompanionWindow::set_event_rows(self, model!(e));
            }
            fn set_shopping(&self, on: bool, items: &[(String, String, bool)], tile: &str) {
                $m::CompanionWindow::set_shopping_on(self, on);
                $m::CompanionWindow::set_tile_shopping(self, tile.into());
                let v: Vec<$m::ShopRow> = items
                    .iter()
                    .map(|(u, t, k)| $m::ShopRow {
                        uid: u.into(),
                        text: t.into(),
                        ticked: *k,
                    })
                    .collect();
                $m::CompanionWindow::set_shop_rows(self, model!(v));
            }
            fn on_memory_delete(&self, f: impl Fn(i64) + 'static) {
                $m::CompanionWindow::on_memory_delete(self, move |id| f(id as i64))
            }
            fn on_memory_confirm(&self, f: impl Fn(i64) + 'static) {
                $m::CompanionWindow::on_memory_confirm(self, move |id| f(id as i64))
            }
            fn on_memories_forget(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_memories_forget(self, f)
            }
            fn on_job_cancel(&self, f: impl Fn(i64) + 'static) {
                $m::CompanionWindow::on_job_cancel(self, move |id| f(id as i64))
            }
            fn on_shop_done(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_shop_done(self, move |u| f(u.into()))
            }
            fn on_setup_later(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_setup_later(self, f)
            }
            fn set_welcome(&self, title: &str, rows: &[(String, String)]) {
                let v: Vec<$m::WelcomeRow> = rows
                    .iter()
                    .map(|(c, n)| $m::WelcomeRow {
                        code: c.into(),
                        name: n.into(),
                    })
                    .collect();
                $m::CompanionWindow::set_welcome_title(self, title.into());
                $m::CompanionWindow::set_welcome_rows(self, model!(v));
            }
            fn set_find(&self, state: &str, rows: &[(String, String)], line: &str) {
                let v: Vec<$m::FindRow> = rows
                    .iter()
                    .map(|(n, u)| $m::FindRow {
                        name: n.into(),
                        url: u.into(),
                        usable: !u.starts_with("https://"),
                    })
                    .collect();
                $m::CompanionWindow::set_find_state(self, state.into());
                $m::CompanionWindow::set_find_rows(self, model!(v));
                $m::CompanionWindow::set_find_line(self, line.into());
            }
            fn set_restart(&self, v: Option<&$crate::ui::restart::RestartView>) {
                if let Some(v) = v {
                    $m::CompanionWindow::set_restart_title(self, v.title.as_str().into());
                    $m::CompanionWindow::set_restart_text(self, v.text.as_str().into());
                    $m::CompanionWindow::set_restart_note(self, v.note.as_str().into());
                }
                $m::CompanionWindow::set_restart_shown(self, v.is_some());
            }
            fn set_restart_left(&self, seconds: i32, left: f32) {
                $m::CompanionWindow::set_restart_seconds(self, seconds);
                $m::CompanionWindow::set_restart_left(self, left);
            }
            fn on_find_search(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_find_search(self, f)
            }
            fn on_find_pick(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_find_pick(self, move |u| f(u.into()))
            }
            fn set_ha_page(&self, v: &HaPageView) {
                let rows = |v: &[HaLine]| -> Vec<$m::HaRow> {
                    v.iter()
                        .map(|r| $m::HaRow {
                            id: r.id.as_str().into(),
                            label: r.label.as_str().into(),
                            detail: r.detail.as_str().into(),
                            level: r.level,
                            repair: r.repair,
                        })
                        .collect()
                };
                $m::CompanionWindow::set_ha_urgent(self, model!(rows(&v.urgent)));
                $m::CompanionWindow::set_ha_rows(self, model!(rows(&v.rows)));
                $m::CompanionWindow::set_ha_line(self, v.status.as_str().into());
                $m::CompanionWindow::set_ha_summary_level(self, v.summary_level);
                $m::CompanionWindow::set_ha_summary_title(self, v.summary_title.as_str().into());
                $m::CompanionWindow::set_ha_summary_text(self, v.summary_text.as_str().into());
                $m::CompanionWindow::set_ha_to_repair(self, v.to_repair);
                $m::CompanionWindow::set_ha_busy(self, v.busy);
                $m::CompanionWindow::set_ha_step(self, v.step.as_str().into());
                $m::CompanionWindow::set_ha_popup(self, v.popup);
                $m::CompanionWindow::set_ha_configured(self, v.configured);
                $m::CompanionWindow::set_ha_done(self, v.done);
                let picks: Vec<$m::PickRow> = v
                    .picks
                    .iter()
                    .map(|(id, label, value)| $m::PickRow {
                        id: id.as_str().into(),
                        label: label.as_str().into(),
                        value: value.as_str().into(),
                    })
                    .collect();
                $m::CompanionWindow::set_ha_picks(self, model!(picks));
            }
            fn set_ha_pick(&self, title: &str, hint: &str, rows: &[(String, String, bool)]) {
                let v: Vec<$m::ChoiceRow> = rows
                    .iter()
                    .map(|(i, n, on)| $m::ChoiceRow {
                        id: i.as_str().into(),
                        name: n.as_str().into(),
                        on: *on,
                    })
                    .collect();
                $m::CompanionWindow::set_ha_pick_title(self, title.into());
                $m::CompanionWindow::set_ha_pick_hint(self, hint.into());
                $m::CompanionWindow::set_ha_pick_rows(self, model!(v));
            }
            fn on_ha_pick(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_ha_pick(self, move |id| f(id.into()))
            }
            fn on_ha_picked(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_ha_picked(self, move |id| f(id.into()))
            }
            fn set_ha_linked(&self, linked: bool) {
                $m::CompanionWindow::set_ha_linked(self, linked)
            }
            fn on_ha_fix(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_ha_fix(self, f)
            }
            fn set_page_back(&self, page: &str) {
                $m::CompanionWindow::set_page_back(self, page.into())
            }
            fn on_ha_check(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_ha_check(self, f)
            }
            fn on_ha_repair(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_ha_repair(self, move |id| f(id.into()))
            }
            fn on_ha_unlink(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_ha_unlink(self, f)
            }
            fn set_done(&self, shown: bool, line: &str, undo: bool) {
                $m::CompanionWindow::set_done_line(self, line.into());
                $m::CompanionWindow::set_done_undo(self, undo);
                $m::CompanionWindow::set_done_shown(self, shown);
            }
            fn set_done_later(&self, on: bool) {
                $m::CompanionWindow::set_done_later(self, on)
            }
            fn set_done_popup(&self, popup: bool, left: f32) {
                $m::CompanionWindow::set_done_left(self, left);
                $m::CompanionWindow::set_done_popup(self, popup);
            }
            fn set_done_parts(&self, name: &str, state: &str) {
                $m::CompanionWindow::set_done_name(self, name.into());
                $m::CompanionWindow::set_done_state(self, state.into());
            }
            fn set_ask(&self, shown: bool, title: &str, text: &str, left: f32) {
                $m::CompanionWindow::set_ask_text(self, title.into());
                $m::CompanionWindow::set_ask_names(self, text.into());
                $m::CompanionWindow::set_ask_left(self, left);
                $m::CompanionWindow::set_ask_shown(self, shown);
            }
            fn set_ask_left(&self, left: f32) {
                $m::CompanionWindow::set_ask_left(self, left)
            }
            fn set_ask_working(&self, on: bool, title: &str, cancelled: bool) {
                $m::CompanionWindow::set_ask_working_title(self, title.into());
                $m::CompanionWindow::set_ask_cancelled(self, cancelled);
                $m::CompanionWindow::set_ask_working(self, on)
            }
            fn set_done_from_ask(&self, on: bool) {
                $m::CompanionWindow::set_done_from_ask(self, on)
            }
            fn set_dnd(&self, on: bool, line: &str) {
                $m::CompanionWindow::set_dnd_line(self, line.into());
                $m::CompanionWindow::set_dnd(self, on);
            }
            fn set_wifi_level(&self, level: i32) {
                self.global::<$m::Status>().set_wifi_level(level)
            }
            fn set_music_spectrum(&self, bands: &[f32], peaks: &[f32]) {
                $m::CompanionWindow::set_music_bands(self, model!(bands.to_vec()));
                $m::CompanionWindow::set_music_peaks(self, model!(peaks.to_vec()));
            }
            fn set_music_layout(&self, layout: i32) {
                $m::CompanionWindow::set_music_layout(self, layout);
            }
            fn set_screen_size(&self, w: f32, h: f32) {
                $m::CompanionWindow::set_screen_width(self, w);
                $m::CompanionWindow::set_screen_height(self, h);
            }
            fn set_scale(&self, scale: f32) {
                let fit = self.global::<$m::Fit>();
                let pictures = std::cell::RefCell::new(picture::Pictures::default());
                fit.on_picture(move |image, w, h, radius, keep| {
                    pictures.borrow_mut().get(image, w, h, radius, keep)
                });
                fit.set_scale(scale);
            }
            fn set_home_compact(&self, on: bool) {
                self.global::<$m::Grid>().set_compact(on);
                $m::CompanionWindow::set_home_compact(self, on);
            }
            fn on_home_compact_changed(&self, f: impl Fn(bool) + 'static) {
                $m::CompanionWindow::on_home_compact_changed(self, f)
            }
            fn get_wake_step(&self) -> i32 {
                $m::CompanionWindow::get_wake_step(self)
            }
            fn set_wake_step(&self, step: i32) {
                $m::CompanionWindow::set_wake_step(self, step);
            }
            fn on_wake_step_changed(&self, f: impl Fn(i32) + 'static) {
                $m::CompanionWindow::on_wake_step_changed(self, f)
            }
            fn set_conversation_mode(&self, on: bool) {
                $m::CompanionWindow::set_conversation_mode(self, on);
            }
            fn get_conversation_mode(&self) -> bool {
                $m::CompanionWindow::get_conversation_mode(self)
            }
            fn on_conversation_mode_changed(&self, f: impl Fn(bool) + 'static) {
                $m::CompanionWindow::on_conversation_mode_changed(self, f)
            }
            fn set_conversation_max(&self, times: u32) {
                $m::CompanionWindow::set_conversation_max(self, times as i32);
            }
            fn get_conversation_max(&self) -> u32 {
                $m::CompanionWindow::get_conversation_max(self).max(0) as u32
            }
            fn on_conversation_max_changed(&self, f: impl Fn(i32) + 'static) {
                $m::CompanionWindow::on_conversation_max_changed(self, f)
            }
            fn set_usage(&self, v: &UsageView) {
                $m::CompanionWindow::set_usage_label(self, v.label.as_str().into());
                $m::CompanionWindow::set_usage_line(self, v.line.as_str().into());
                $m::CompanionWindow::set_usage_today_label(self, v.today_label.as_str().into());
                $m::CompanionWindow::set_usage_today(self, v.today.as_str().into());
                $m::CompanionWindow::set_usage_month(self, v.month.as_str().into());
                $m::CompanionWindow::set_usage_detail(self, v.detail.as_str().into());
                $m::CompanionWindow::set_usage_chart_label(self, v.chart_label.as_str().into());
                $m::CompanionWindow::set_usage_max(self, v.max.as_str().into());
                $m::CompanionWindow::set_usage_note(self, v.note.as_str().into());
                $m::CompanionWindow::set_usage_precise(self, v.precise);
                let bars: Vec<$m::UsageBar> = v
                    .bars
                    .iter()
                    .map(|(label, h, cost)| $m::UsageBar {
                        label: label.as_str().into(),
                        height: *h,
                        cost: cost.as_str().into(),
                    })
                    .collect();
                $m::CompanionWindow::set_usage_bars(self, model!(bars));
            }
            fn set_mic_off(&self, on: bool, line: &str) {
                $m::CompanionWindow::set_mic_off_line(self, line.into());
                $m::CompanionWindow::set_mic_off(self, on);
            }
            fn set_mic_hud(&self, shown: bool, on: bool, text: &str) {
                $m::CompanionWindow::set_mic_hud_text(self, text.into());
                $m::CompanionWindow::set_mic_hud_on(self, on);
                $m::CompanionWindow::set_mic_hud_shown(self, shown);
            }
            fn set_what(&self, rows: &[(String, String, String)]) {
                let v: Vec<$m::WhatRow> = rows
                    .iter()
                    .map(|(i, t, e)| $m::WhatRow {
                        icon: i.into(),
                        title: t.into(),
                        examples: e.into(),
                    })
                    .collect();
                $m::CompanionWindow::set_what_rows(self, model!(v))
            }
            fn on_done_undo(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_done_undo_clicked(self, f)
            }
            fn on_done_ok(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_done_ok_clicked(self, f)
            }
            fn on_ask_answered(&self, f: impl Fn(bool) + 'static) {
                $m::CompanionWindow::on_ask_answered(self, f)
            }
            fn on_ask_cancel(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_ask_cancel(self, f)
            }
            fn set_intercom(&self, v: Option<&IntercomWindow>) {
                if let Some(v) = v {
                    $m::CompanionWindow::set_intercom_title(self, v.title.as_str().into());
                    $m::CompanionWindow::set_intercom_text(self, v.text.as_str().into());
                    $m::CompanionWindow::set_intercom_icon_path(self, v.icon.into());
                    $m::CompanionWindow::set_intercom_no(self, v.no.as_str().into());
                    $m::CompanionWindow::set_intercom_yes(self, v.yes.as_str().into());
                    $m::CompanionWindow::set_intercom_small_no(self, v.small_no);
                    $m::CompanionWindow::set_intercom_closable(self, v.closable);
                    $m::CompanionWindow::set_intercom_busy(self, v.busy);
                }
                $m::CompanionWindow::set_intercom_shown(self, v.is_some());
            }
            fn on_intercom_answered(&self, f: impl Fn(bool) + 'static) {
                $m::CompanionWindow::on_intercom_answered(self, f)
            }
            fn on_intercom_closed(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_intercom_closed(self, f)
            }
            fn set_ask_icon(&self, path: &str) {
                $m::CompanionWindow::set_ask_icon_path(self, path.into())
            }
            fn set_board(
                &self,
                title: &str,
                tiles: &[board::draw::TileDraw],
                index: usize,
                count: usize,
                empty: bool,
                hint: &str,
            ) {
                let rows: Vec<$m::BoardTileData> = board_tiles(tiles);
                $m::CompanionWindow::set_board_title(self, title.into());
                // A level sent while it drags redraws the board under the finger.
                let current = $m::CompanionWindow::get_board_tiles(self);
                if !update_rows(&current, &rows, same_tile!()) {
                    $m::CompanionWindow::set_board_tiles(self, model!(rows));
                }
                $m::CompanionWindow::set_board_index(self, index as i32);
                $m::CompanionWindow::set_board_count(self, count as i32);
                $m::CompanionWindow::set_board_empty(self, empty);
                $m::CompanionWindow::set_board_hint(self, hint.into());
            }
            fn set_board_sides(
                &self,
                prev: &[board::draw::TileDraw],
                next: &[board::draw::TileDraw],
            ) {
                let prev: Vec<$m::BoardTileData> = board_tiles(prev);
                let next: Vec<$m::BoardTileData> = board_tiles(next);
                $m::CompanionWindow::set_board_prev_tiles(self, model!(prev));
                $m::CompanionWindow::set_board_next_tiles(self, model!(next));
            }
            fn set_board_held(&self, pull: f32, slide: f32) {
                $m::CompanionWindow::set_board_finger(self, true);
                $m::CompanionWindow::set_board_pull(self, pull);
                $m::CompanionWindow::set_board_slide(self, slide);
            }
            fn on_board_peek(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_board_peek(self, f)
            }
            fn set_board_handle(&self, on: bool) {
                $m::CompanionWindow::set_board_handle(self, on)
            }
            fn set_widget_tiles(&self, tiles: &[board::draw::TileDraw]) {
                let rows: Vec<$m::BoardTileData> = board_tiles(tiles);
                let current = $m::CompanionWindow::get_widget_tiles(self);
                if !update_rows(&current, &rows, same_tile!()) {
                    $m::CompanionWindow::set_widget_tiles(self, model!(rows));
                }
            }
            fn on_board_tapped(&self, f: impl Fn(String, i32) + 'static) {
                $m::CompanionWindow::on_board_tapped(self, move |w, i| f(w.into(), i))
            }
            fn on_board_level(&self, f: impl Fn(String, i32, i32, bool) + 'static) {
                $m::CompanionWindow::on_board_level(self, move |w, i, v, done| {
                    f(w.into(), i, v, done)
                })
            }
            fn on_board_swiped(&self, f: impl Fn(i32) + 'static) {
                $m::CompanionWindow::on_board_swiped(self, f)
            }
            fn on_board_edge(&self, f: impl Fn(String, f32) + 'static) {
                $m::CompanionWindow::on_board_edge(self, move |o, d| f(o.into(), d))
            }
            fn on_ha_dismiss(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_ha_dismiss(self, f)
            }
            fn on_ha_ok(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_ha_ok(self, f)
            }
        }
    };
}

impl From<BoardTileFields> for sw::BoardTileData {
    fn from(BoardTileFields(t): BoardTileFields) -> Self {
        sw::BoardTileData {
            id: t.index as i32,
            x: t.x as i32,
            y: t.y as i32,
            w: t.w as i32,
            h: t.h as i32,
            kind: t.kind.into(),
            state: t.state.into(),
            icon: t.icon.into(),
            name: t.name.into(),
            value: t.value.into(),
            status: t.status.into(),
            range: t.range.into(),
            level: t.level,
            curve: t.curve.into(),
            tappable: t.tappable,
        }
    }
}

impl_screen!(sw);
