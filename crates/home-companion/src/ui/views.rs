// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What the pages show, as plain data for [`Screen`].

/// A card of the home's middle band (cards.rs picks them).
#[derive(Debug, Clone, PartialEq)]
pub struct CardView {
    /// "status", "reminder" (due, with OK), "briefing" (the good morning), "timer", "more", "alarm", "upcoming" (the next
    /// reminder), "event" (the next appointment), "shopping", "music", "answer", "recipe" (the one left open).
    pub kind: &'static str,
    pub title: String,
    pub text: String,
    pub left: String,
    pub remaining: f32,
    pub paused: bool,
    /// A card of Home Assistant with a camera: a touch opens its page.
    pub camera: bool,
    /// Two places high: the camera's picture beside its words, or its buttons under them.
    pub tall: bool,
    /// The camera's picture is on it (one card at a time).
    pub picture: bool,
    /// The words on its buttons, in place of the OK; drawn when it is `tall`.
    pub buttons: Vec<String>,
    /// The one touched, while Home Assistant is told: none answers to a finger meanwhile.
    pub asked: Option<usize>,
}

impl CardView {
    /// The places it takes in the home's band.
    pub fn slots(&self) -> usize {
        1 + usize::from(self.tall)
    }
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
    /// The time it does not ring ("Skipped Friday"; "" = none).
    pub skipped: String,
    /// Not the alarm itself but its next ringing, snoozed: what to cancel ("" = an alarm).
    pub snoozed: String,
}

/// The values of the settings page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SettingsView {
    pub language_name: String,
    /// The row Language and voice: "English · answers: normal".
    pub voice_summary: String,
    pub brains: String,
    pub ha_status: String,
    pub version: String,
    pub screen_status: String,
    pub save_chat: bool,
    pub night_on: bool,
    pub night_start: u32,
    pub night_end: u32,
}

/// Settings → Volume, under the device's own (state/settings.slint).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VolumeMoreView {
    pub voice_label: String,
    pub voice: String,
    pub test_label: String,
    pub test: String,
    pub cap_label: String,
    pub cap_to: String,
    pub cap: u8,
    pub note: String,
    pub summary: String,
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

/// Settings → Advanced → Only its own room as the screen draws it.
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
    /// `character`: who is called before a word that stops it.
    pub fn of(v: &crate::intercom::View, l: &locale::Locale, character: &str) -> IntercomWindow {
        use crate::intercom::{Shown, Why};
        // MDI: phone, phone-hangup, microphone, message-text, volume-high, check-circle, bell.
        const PHONE: &str = "M6.62,10.79C8.06,13.62 10.38,15.94 13.21,17.38L15.41,15.18C15.69,14.9 16.08,14.82 16.43,14.93C17.55,15.3 18.75,15.5 20,15.5A1,1 0 0,1 21,16.5V20A1,1 0 0,1 20,21A17,17 0 0,1 3,4A1,1 0 0,1 4,3H7.5A1,1 0 0,1 8.5,4C8.5,5.25 8.7,6.45 9.07,7.57C9.18,7.92 9.1,8.31 8.82,8.59L6.62,10.79Z";
        const OVER: &str = "M12,9C10.4,9 8.85,9.25 7.4,9.72V12.82C7.4,13.22 7.17,13.56 6.84,13.72C5.86,14.21 4.97,14.84 4.17,15.57C4,15.75 3.75,15.86 3.5,15.86C3.2,15.86 2.95,15.74 2.77,15.56L0.29,13.08C0.11,12.9 0,12.65 0,12.38C0,12.1 0.11,11.85 0.29,11.67C3.34,8.77 7.46,7 12,7C16.54,7 20.66,8.77 23.71,11.67C23.89,11.85 24,12.1 24,12.38C24,12.65 23.89,12.9 23.71,13.08L21.23,15.56C21.05,15.74 20.8,15.86 20.5,15.86C20.25,15.86 20,15.75 19.82,15.57C19.03,14.84 18.14,14.21 17.16,13.72C16.83,13.56 16.6,13.22 16.6,12.82V9.72C15.15,9.25 13.6,9 12,9Z";
        const MIC: &str = "M12,2A3,3 0 0,1 15,5V11A3,3 0 0,1 12,14A3,3 0 0,1 9,11V5A3,3 0 0,1 12,2M19,11C19,14.53 16.39,17.44 13,17.93V21H11V17.93C7.61,17.44 5,14.53 5,11H7A5,5 0 0,0 12,16A5,5 0 0,0 17,11H19Z";
        const LETTER: &str = "M20,2H4A2,2 0 0,0 2,4V22L6,18H20A2,2 0 0,0 22,16V4A2,2 0 0,0 20,2M6,9H18V11H6M14,14H6V12H14M18,8H6V6H18";
        const VOICE: &str = "M14,3.23V5.29C16.89,6.15 19,8.83 19,12C19,15.17 16.89,17.84 14,18.7V20.77C18,19.86 21,16.28 21,12C21,7.72 18,4.14 14,3.23M16.5,12C16.5,10.23 15.5,8.71 14,7.97V16C15.5,15.29 16.5,13.76 16.5,12M3,9V15H7L12,20V4L7,9H3Z";
        const DONE: &str = "M12,2A10,10 0 0,1 22,12A10,10 0 0,1 12,22A10,10 0 0,1 2,12A10,10 0 0,1 12,2M11,16.5L18,9.5L16.59,8.09L11,13.67L7.91,10.59L6.5,12L11,16.5Z";
        const BELL: &str = "M21,19V20H3V19L5,17V11C5,7.9 7.03,5.17 10,4.29C10,4.19 10,4.1 10,4A2,2 0 0,1 12,2A2,2 0 0,1 14,4C14,4.1 14,4.19 14,4.29C16.97,5.17 19,7.9 19,11V17L21,19M14,21A2,2 0 0,1 12,23A2,2 0 0,1 10,21";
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
            Shown::FarBell { stopping, .. } => {
                let title = match v.what.is_empty() {
                    true => "far_timer",
                    false => "far_timer_named",
                };
                match stopping {
                    true => (BELL, title, "far_stopping", "", "", true),
                    false => (BELL, title, "far_hint", "far_stop", "", false),
                }
            }
        };
        let name = |k: &str| {
            let t = l.text(k).replace("{name}", &v.name);
            t.replace("{what}", &v.what)
                .replace("{character}", character)
        };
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
            closable: no.is_empty() || small_no || matches!(v.shown, Shown::FarBell { .. }),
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
    /// The assistant may not be chosen now ("only its own room").
    pub assistant_fixed: bool,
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
    /// What it does not take now: the key is not shown.
    pub no_next: bool,
    pub no_previous: bool,
}

/// Settings → Advanced → Music Assistant and its row (screen/player_ui.rs).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlayerView {
    pub on: bool,
    /// The row's value.
    pub summary: String,
    /// Under the switch: what it does, or whether a server can find it.
    pub line: String,
    pub servers: Vec<crate::sendspin::Approved>,
    /// The server whose Forget was touched once ("" none).
    pub armed: String,
}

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
    /// "Memory is off", in place of the lists ("" = on).
    pub off: String,
    /// What Alfred knows, in the order the assistant reads it.
    pub facts: Vec<MemoryLine>,
    /// What was heard once, to confirm on the screen.
    pub confirm: Vec<MemoryLine>,
    pub jobs: Vec<(i64, String, String)>,
    /// Calendar events of today and tomorrow: (when, what), after the reminders.
    pub events: Vec<(String, String)>,
}

/// A row of Settings → Advanced → Poses: name, label, value (its size), installed, being downloaded.
pub type PoseRowData = (String, String, String, bool, bool);

/// The recipe's page (screen/recipe_ui.rs).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecipeView {
    pub title: String,
    /// "ingredients", "step" or "finished".
    pub view: &'static str,
    /// For how many, and what a tap on an ingredient does.
    pub about: String,
    /// (name, amount, on the shopping list).
    pub rows: Vec<(String, String, bool)>,
    /// There is a shopping list to put them on.
    pub can_add: bool,
    /// The ingredients lead back to a step.
    pub begun: bool,
    /// "Step 3 of 8", its text, how far (0 to 1), the last one.
    pub count: String,
    pub text: String,
    pub progress: f32,
    pub last: bool,
}
