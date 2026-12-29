// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The companion screen: crates/home-companion/ui/companion.slint compiled once by build.rs, with
//! fonts and icons embedded as files, for both renderers (`gpu` is the same module as `sw`).
//! [`Screen`] is what the body uses of the generated `CompanionWindow`; every other piece of UI
//! code is generic over it.

pub mod anim;
pub mod backlight;
pub mod board;
pub mod camera;
pub mod capture;
pub mod cards;
pub mod control;
pub mod fit;
pub mod house;
pub mod intercom_view;
pub mod keycombo;
pub mod lamp;
pub mod later;
pub mod light;
pub mod lists;
pub mod mirror;
pub mod mirror_video;
pub mod next;
pub mod picture;
pub mod platform_fb;
pub mod radio_view;
pub mod remote_input;
pub mod renderer;
pub mod restart;
pub mod screen;
pub mod sensors;
pub mod sounds_view;
#[cfg(test)]
mod spinner_tests;
mod stage;
pub mod touch;
pub mod weather;
pub mod webview;
pub mod widgets;

use slint::{Color, ComponentHandle, Image, Model, ModelRc, VecModel};

pub mod sw {
    #![allow(clippy::all)]
    include!(concat!(env!("OUT_DIR"), "/companion.rs"));
}

/// The GPU path uses the same generated code (femtovg reads the embedded fonts and icons).
#[cfg(feature = "gpu")]
pub mod gpu {
    pub use super::sw::*;
}

/// A card of the home's middle band (cards.rs picks them).
#[derive(Debug, Clone, PartialEq)]
pub struct CardView {
    /// "status", "reminder" (due, with OK), "timer", "more", "alarm", "upcoming" (the next
    /// reminder), "shopping", "music", "answer".
    pub kind: &'static str,
    pub title: String,
    pub text: String,
    pub left: String,
    pub remaining: f32,
    pub paused: bool,
}

/// A timer of the timers page.
#[derive(Debug, Clone, PartialEq)]
pub struct TimerLineView {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub left: String,
    pub remaining: f32,
    pub paused: bool,
}

/// An alarm of the timers page.
#[derive(Debug, Clone, PartialEq)]
pub struct AlarmLineView {
    pub id: u32,
    pub time: String,
    pub days: String,
    pub on: bool,
}

/// The values of the settings page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SettingsView {
    pub language_name: String,
    pub brains: String,
    pub ha_status: String,
    pub version: String,
    pub screen_status: String,
    pub save_chat: bool,
    pub night_on: bool,
    pub night_start: u32,
    pub night_end: u32,
}

/// Settings → Info, updates, in the screen's words.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UpdateView {
    /// "Version 0.3.0 · from m0s4ik/home-companion · checked today at 14:25".
    pub facts: String,
    pub state: String,
    /// The release notes of the version offered ("" none).
    pub notes: String,
    /// Its bundle's SHA-256, in groups ("" none).
    pub sha: String,
    /// Something to do (a newer version, a failure): the line in gold.
    pub attention: bool,
    /// The install button's label ("" = none).
    pub install: String,
    /// An install is going on: the buttons wait.
    pub busy: bool,
    /// The confirmation: the question and one line.
    pub question: String,
    pub confirm: String,
    /// An install under way (or just over): its steps, and the download's progress (-1: none).
    pub steps: Vec<UpdateStepView>,
    pub progress: f32,
    /// The release-candidates switch (None: no checking on this device, no switch).
    pub prerelease: Option<bool>,
}

/// One step of an install: what it is, a detail ("12.3 of 44.9 MB"), "done", "now", "todo" or
/// "failed".
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UpdateStepView {
    pub label: String,
    pub detail: String,
    pub state: &'static str,
}

/// A check of Settings → Home Assistant, in the screen's words.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HaLine {
    pub id: String,
    pub label: String,
    pub detail: String,
    /// 0 ok, 1 warn, 2 bad, 3 skipped, 4 not checked.
    pub level: i32,
    pub repair: bool,
}

/// The PIN pad as the screen draws it: how many digits are in, never which.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PinView {
    pub dots: usize,
    /// The line under the dots, and whether it says something went wrong.
    pub message: String,
    pub bad: bool,
    /// It takes no digit: (the time left or "", why).
    pub closed: Option<(String, String)>,
    /// Over a page, for something else than opening one: its title and text ("" the usual ones).
    pub why: (String, String),
}

/// Settings → Only its own room as the screen draws it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RoomLockView {
    /// "off", "on", "new" (the PIN the first time), "again".
    pub view: &'static str,
    pub room: String,
    /// What is in the way ("" nothing), in red or only a notice.
    pub trouble: String,
    pub trouble_bad: bool,
    pub can_turn_on: bool,
    pub can_repair: bool,
    pub can_retry: bool,
    pub pin_title: String,
    /// The Settings row's value.
    pub summary: String,
}

/// The intercom's window as the screen draws it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IntercomWindow {
    pub title: String,
    pub text: String,
    /// MDI path data.
    pub icon: &'static str,
    pub no: String,
    pub yes: String,
    /// `no` is an extra (Repeat), smaller than `yes`: not the way out.
    pub small_no: bool,
    pub closable: bool,
    /// A line runs under the text: something is awaited.
    pub busy: bool,
}

impl IntercomWindow {
    pub fn of(v: &crate::intercom::View, l: &locale::Locale) -> IntercomWindow {
        use crate::intercom::{Shown, Why};
        // MDI: phone, phone-hangup, microphone, message-text, volume-high, check-circle.
        const PHONE: &str = "M6.62,10.79C8.06,13.62 10.38,15.94 13.21,17.38L15.41,15.18C15.69,14.9 16.08,14.82 16.43,14.93C17.55,15.3 18.75,15.5 20,15.5A1,1 0 0,1 21,16.5V20A1,1 0 0,1 20,21A17,17 0 0,1 3,4A1,1 0 0,1 4,3H7.5A1,1 0 0,1 8.5,4C8.5,5.25 8.7,6.45 9.07,7.57C9.18,7.92 9.1,8.31 8.82,8.59L6.62,10.79Z";
        const OVER: &str = "M12,9C10.4,9 8.85,9.25 7.4,9.72V12.82C7.4,13.22 7.17,13.56 6.84,13.72C5.86,14.21 4.97,14.84 4.17,15.57C4,15.75 3.75,15.86 3.5,15.86C3.2,15.86 2.95,15.74 2.77,15.56L0.29,13.08C0.11,12.9 0,12.65 0,12.38C0,12.1 0.11,11.85 0.29,11.67C3.34,8.77 7.46,7 12,7C16.54,7 20.66,8.77 23.71,11.67C23.89,11.85 24,12.1 24,12.38C24,12.65 23.89,12.9 23.71,13.08L21.23,15.56C21.05,15.74 20.8,15.86 20.5,15.86C20.25,15.86 20,15.75 19.82,15.57C19.03,14.84 18.14,14.21 17.16,13.72C16.83,13.56 16.6,13.22 16.6,12.82V9.72C15.15,9.25 13.6,9 12,9Z";
        const MIC: &str = "M12,2A3,3 0 0,1 15,5V11A3,3 0 0,1 12,14A3,3 0 0,1 9,11V5A3,3 0 0,1 12,2M19,11C19,14.53 16.39,17.44 13,17.93V21H11V17.93C7.61,17.44 5,14.53 5,11H7A5,5 0 0,0 12,16A5,5 0 0,0 17,11H19Z";
        const LETTER: &str = "M20,2H4A2,2 0 0,0 2,4V22L6,18H20A2,2 0 0,0 22,16V4A2,2 0 0,0 20,2M6,9H18V11H6M14,14H6V12H14M18,8H6V6H18";
        const VOICE: &str = "M14,3.23V5.29C16.89,6.15 19,8.83 19,12C19,15.17 16.89,17.84 14,18.7V20.77C18,19.86 21,16.28 21,12C21,7.72 18,4.14 14,3.23M16.5,12C16.5,10.23 15.5,8.71 14,7.97V16C15.5,15.29 16.5,13.76 16.5,12M3,9V15H7L12,20V4L7,9H3Z";
        const DONE: &str = "M12,2A10,10 0 0,1 22,12A10,10 0 0,1 12,22A10,10 0 0,1 2,12A10,10 0 0,1 12,2M11,16.5L18,9.5L16.59,8.09L11,13.67L7.91,10.59L6.5,12L11,16.5Z";
        // Repeat, where the voice is kept: it closes nothing.
        let small_no = matches!(v.shown, Shown::Message { again: true, .. });
        // (icon, title, text, no, yes, busy); a window whose "no" does not close it has the cross.
        let (icon, title, text, no, yes, busy) = match v.shown {
            Shown::Sending => (VOICE, "to", "sending", "", "", true),
            Shown::Sent => (DONE, "to", "sent", "", "", false),
            Shown::Queued => (VOICE, "to", "queued", "", "", true),
            Shown::Waits => (LETTER, "from", "waits", "", "reply", false),
            Shown::Failed(w) => {
                let t = match w {
                    Why::NoAnswer => "no_answer",
                    Why::Declined => "declined",
                    Why::Busy => "busy",
                    Why::Dnd => "dnd",
                    Why::Late => "unplayed",
                    Why::Unreachable => "unreachable",
                    Why::Silence => "nothing_heard",
                };
                (OVER, t, "", "", "", false)
            }
            Shown::Message { heard, again } => {
                let text = match (heard, again) {
                    (true, _) => "heard",
                    (false, true) => "unheard_again",
                    (false, false) => "unheard",
                };
                let no = if again { "repeat" } else { "" };
                (LETTER, "from", text, no, "reply", false)
            }
            Shown::MissedCall => (OVER, "missed", "missed_t", "", "reply", false),
            Shown::Record { listening: true } => (MIC, "to", "record", "cancel", "send", false),
            Shown::Record { listening: false } => (MIC, "to", "record_wait", "cancel", "", true),
            Shown::Calling { rings: true } => (PHONE, "call", "ringing", "hang_up", "", true),
            Shown::Calling { rings: false } => (PHONE, "call", "calling", "hang_up", "", true),
            Shown::Incoming => (PHONE, "call_from", "wait", "decline", "answer", true),
            Shown::Mine { listening: true } => {
                (MIC, "call", "mine", "hang_up", "over_button", false)
            }
            Shown::Mine { listening: false } => (MIC, "call", "mine_wait", "hang_up", "", true),
            Shown::Passing => (VOICE, "call", "passing", "hang_up", "", true),
            Shown::Theirs => (VOICE, "call", "theirs", "hang_up", "", true),
            Shown::Ended => (OVER, "call", "over", "", "", false),
        };
        let name = |k: &str| l.text(k).replace("{name}", &v.name);
        let t = |k: &str| match k {
            "" => String::new(),
            "to" => name("intercom_message_to"),
            "from" => name("intercom_message_from"),
            k => name(&format!("intercom_{k}")),
        };
        IntercomWindow {
            // One text for the voice and the title: no full stop here.
            title: t(title).trim_end_matches('.').to_string(),
            text: t(text),
            icon,
            small_no,
            closable: no.is_empty() || small_no,
            no: t(no),
            yes: t(yes),
            busy,
        }
    }
}

/// The cloud services' use on screen (usage.rs): the row's line and the page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UsageView {
    pub label: String,
    /// The Home Assistant page's row: today only.
    pub line: String,
    /// The page: "Today" (or "Today · estimated") over today's amount, this month's line and
    /// one quiet line of details.
    pub today_label: String,
    pub today: String,
    pub month: String,
    pub detail: String,
    /// Over the chart ("Last 30 days").
    pub chart_label: String,
    /// The tallest bar's amount (the chart's top line; empty without any use).
    pub max: String,
    /// The last days, oldest first: (label, height 0..1, amount).
    pub bars: Vec<(String, f32, String)>,
    /// At the bottom: where precise numbers come from, or that they are precise.
    pub note: String,
    pub precise: bool,
}

/// What Settings → Home Assistant shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HaPageView {
    /// What needs the user, right under the line that says so.
    pub urgent: Vec<HaLine>,
    pub rows: Vec<HaLine>,
    /// Where it stands, over the rows: its dot (0 ok, 1 differs, 2 to fix, 4 none), title, text.
    pub summary_level: i32,
    pub summary_title: String,
    pub summary_text: String,
    /// There is something to repair: the button repairs (else it is an OK).
    pub to_repair: bool,
    /// A failure to tell in a pop-up ("" = none).
    pub status: String,
    pub busy: bool,
    pub configured: bool,
    /// Ended well after the user asked: "All set" and an OK.
    pub done: bool,
    /// The choices (kind, label, the one in use): the AI, speech-to-text, voice.
    pub picks: Vec<(String, String, String)>,
    /// What the setup is doing right now (the pop-up while busy; "" = "a few seconds").
    pub step: String,
    /// The working pop-up is up: a run the user asked for.
    pub popup: bool,
}

/// What plays (AirPlay later; nothing yet).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MusicView {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub source: String,
}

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
    fn set_cards(&self, cards: &[CardView]);
    /// The home's widget (widgets.rs): the page cut to its slots, or none.
    fn set_widget(&self, w: &widgets::Shown);
    /// More → Widgets: every page in the turn's order (kind, label, on, the line
    /// under it), the interval in seconds (0 = by hand), and the Screen page's line ("3 on").
    fn set_widget_settings(&self, pages: &[widgets::PageSetting], every: u32, summary: &str);
    fn on_widget_toggled(&self, f: impl Fn(String, bool) + 'static);
    fn on_widget_every_stepped(&self, f: impl Fn(i32) + 'static);
    fn on_widget_tapped(&self, f: impl Fn() + 'static);
    /// +1 the next page, -1 the previous one.
    fn on_widget_swiped(&self, f: impl Fn(i32) + 'static);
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
    /// "Only its own room" (screen/room_lock_ui.rs): the pages behind the PIN are locked now, and
    /// the browsers' requests need the PIN; the only list of the free pages is Rust's.
    fn set_room_lock(&self, pages_locked: bool, pin_for_browsers: bool);
    fn on_page_free(&self, f: impl Fn(String) -> bool + 'static);
    /// The brain's question on screen needs the PIN.
    fn set_ask_needs_pin(&self, on: bool);
    /// The PIN pad, wherever it is open, and its keys ("0".."9", "delete", "cancel").
    fn set_pin(&self, p: &PinView);
    fn on_pin_key(&self, f: impl Fn(String) + 'static);
    /// Settings → Only its own room, its Settings row, and its buttons ("on", "off", "change",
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
    fn set_heard(&self, s: &str);
    fn set_answer(&self, s: &str);
    fn set_wave(&self, bars: &[f32]);
    fn set_ringing(&self, name: &str, since: &str, alarm: bool);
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
    /// More's Widgets tile: "5 on the home · Radio on air".
    fn set_tile_widgets(&self, line: &str);
    /// The radio (radio_view.rs): it is what plays (the music's ways open its page), the Radio
    /// page.
    fn set_radio(&self, on: bool, p: &radio_view::RadioPage);
    /// The Stations page: its chips, its list.
    fn set_stations(&self, p: &radio_view::StationsPage);
    /// A short line over the Stations page ("" none).
    fn set_radio_notice(&self, line: &str);
    /// More opens scrolled to its end (the demo's `more-nine`, to show Settings last).
    fn set_more_at_end(&self, end: bool);
    fn set_settings_at_end(&self, end: bool);
    /// Settings → Suspend, the row: only where the body may suspend the device (suspend.rs).
    fn set_suspend_shown(&self, shown: bool);
    /// The radio's controls, anywhere: (action, key or index), see companion.slint.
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
    /// Settings → Info: the page of updates.
    fn set_update(&self, u: &UpdateView);
    /// The install under way keeps its page: no arrow.
    fn set_update_held(&self, held: bool);
    fn on_update_check(&self, f: impl Fn() + 'static);
    /// Settings → Poses: a row per pose of the catalogue.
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
    fn on_stop_clicked(&self, f: impl Fn() + 'static);
    fn on_false_wake_clicked(&self, f: impl Fn() + 'static);
    fn on_message_ok(&self, f: impl Fn(usize) + 'static);
    fn on_language_chosen(&self, f: impl Fn(&Self, String) + 'static);
    fn on_home_assistant_clicked(&self, f: impl Fn() + 'static);
    /// Settings → Suspend, confirmed.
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
    fn on_alarm_save(&self, f: impl Fn(u8, u8, u8) + 'static);
    fn on_alarm_toggled(&self, f: impl Fn(u32, bool) + 'static);
    fn on_alarm_delete(&self, f: impl Fn(u32) + 'static);
    fn on_snooze(&self, f: impl Fn() + 'static);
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
    /// The shopping list: configured, open items (uid, text), the tile's line.
    /// The shopping list's rows: (uid, text, ticked and waiting a few seconds).
    fn set_shopping(&self, on: bool, items: &[(String, String, bool)], tile: &str);
    fn on_memory_delete(&self, f: impl Fn(i64) + 'static);
    /// "Right" on a fact to confirm.
    fn on_memory_confirm(&self, f: impl Fn(i64) + 'static);
    fn on_memories_forget(&self, f: impl Fn() + 'static);
    fn on_job_cancel(&self, f: impl Fn(i64) + 'static);
    fn on_shop_done(&self, f: impl Fn(String) + 'static);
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
    /// devices' names (`title`), Cancel only (gone once touched: `cancelled`), until its done
    /// goes on in the same window.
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
    /// The compact home (the clock higher, four cards) or the normal one.
    fn set_home_compact(&self, on: bool);
    fn on_home_compact_changed(&self, f: impl Fn(bool) + 'static);
    /// Settings → how readily the character answers to his wake word (-1 less, 0, 1 more).
    fn set_wake_step(&self, step: i32);
    fn get_wake_step(&self) -> i32;
    fn on_wake_step_changed(&self, f: impl Fn(i32) + 'static);
    /// Settings → conversation mode (he listens again after every spoken answer).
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
    /// A tile touched: "page" or "widget", its index in its canvas.
    fn on_board_tapped(&self, f: impl Fn(String, i32) + 'static);
    /// A level dragged: where, its index, the value 0-100, the finger lifted.
    fn on_board_level(&self, f: impl Fn(String, i32, i32, bool) + 'static);
    /// A swipe across the board's page: +1 the next, -1 the previous.
    fn on_board_swiped(&self, f: impl Fn(i32) + 'static);
    /// A touch from the home's right edge is over: its outcome and how far it went (px).
    fn on_board_edge(&self, f: impl Fn(String, f32) + 'static);
}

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

/// A fact on the "Ricordi" page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MemoryLine {
    pub id: i64,
    pub text: String,
    /// The day it was last written ("4 nov").
    pub date: String,
    /// Not in what the assistant reads at every conversation (over the budget).
    pub dim: bool,
}

/// What the "Ricordi" page shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MemoriesView {
    pub present: bool,
    /// The tile in Altro: what waits to be confirmed, else how many memories.
    pub tile: String,
    /// "N memories", from the brain's status.
    pub tile_known: String,
    /// The "Promemoria" tile in Altro: how many are coming, or none.
    pub reminders_tile: String,
    pub status: String,
    /// The line on what reaches the assistant, and the note on the facts over the budget ("" =
    /// none).
    pub sent: String,
    pub more: String,
    /// What Alfred knows, in the order the assistant reads it.
    pub facts: Vec<MemoryLine>,
    /// What was heard once, to confirm on the screen.
    pub confirm: Vec<MemoryLine>,
    pub jobs: Vec<(i64, String, String)>,
    /// Calendar events of today and tomorrow: (when, what), after the reminders.
    pub events: Vec<(String, String)>,
}

/// A row of Settings → Poses: name, label, value (its size), installed, being downloaded.
pub type PoseRowData = (String, String, String, bool, bool);

/// Words of `Words` (companion.slint) and their keys in locales/*.toml (`[text]`).
macro_rules! words {
    ($w:ident, $f:ident, $($k:ident),* $(,)?) => {
        $w { $($k: $f(stringify!($k)).into(),)* }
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
fn rewrite<T: Clone + PartialEq + 'static>(shown: &ModelRc<T>, rows: Vec<T>) -> Option<ModelRc<T>> {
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
                let v: Vec<$m::ForecastRow> = rows
                    .iter()
                    .map(|r| $m::ForecastRow {
                        day: r.day.as_str().into(),
                        kind: r.kind.as_str().into(),
                        condition: r.condition.as_str().into(),
                        high: r.high.as_str().into(),
                        low: r.low.as_str().into(),
                        rain: r.rain.as_str().into(),
                    })
                    .collect();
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
                let v: Vec<$m::ForecastRow> = rows
                    .iter()
                    .map(|r| $m::ForecastRow {
                        day: r.day.as_str().into(),
                        kind: r.kind.as_str().into(),
                        condition: r.condition.as_str().into(),
                        high: r.high.as_str().into(),
                        low: r.low.as_str().into(),
                        rain: r.rain.as_str().into(),
                    })
                    .collect();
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
