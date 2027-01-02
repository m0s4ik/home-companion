// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The demos (`--state`, `--simulator`'s examples, the tests' screenshots): what each one is called and
//! what it puts on the screen.

use super::*;

/// Fixed data for `--state` (golden screenshots and docs): nothing from the core is shown.
#[derive(Debug, Clone, Default)]
pub struct Demo {
    pub phase: Phase,
    /// The volume HUD shown at this percentage (`--state volume`).
    pub volume: Option<u8>,
    /// `--state settings-volume-night`: his voice up, the night's limit lifted with the keys.
    pub night_cap: bool,
    /// A desk page ("altro", "chat", "timers", "settings", "music", "setup", "screen").
    pub page: &'static str,
    /// A dialog over it ("suspend", "new-timer", "new-alarm").
    pub dialog: &'static str,
    pub cards: bool,
    /// `--state cards-N`: the home with exactly N cards (message, timer, alarm, music).
    pub cards_n: Option<usize>,
    /// The compact home (Settings → Screen).
    pub compact: bool,
    /// The home without its big buttons (Settings → Screen → Home): a state's name and `-bare`.
    pub bare: bool,
    /// `--state music-video`: the music page with a 16:9 picture (a video's thumbnail).
    pub music_wide: bool,
    /// `--state music-big|music-ambient|music-inbar`: a layout of the music page to try.
    pub music_layout: i32,
    /// `--state radio-timer|music-timer`: the music goes off in a while.
    pub music_off: bool,
    pub night: bool,
    pub starting: bool,
    /// The Home Assistant page: 1 = a run in progress, 2 = "All set"… 7 = its Settings row, with
    /// something to fix, 8 = another assistant.
    pub ha: u8,
    /// Home Assistant answers but does not find the satellite.
    pub lost: bool,
    /// `--state cards-setup`: the "Complete" card of the setup in Home Assistant on top.
    pub setup_card: bool,
    /// `--state reminder-due`: a reminder due now, full screen.
    pub notice: bool,
    /// `--state audio-down`: the audio did not start (crate::audio_down), its card on home.
    pub audio_down: bool,
    /// `--state control` / `control-music`: the control center pulled down.
    pub control: bool,
    /// `--state mirror-*` / `home-mirroring`: a screen mirrored, its frame's size.
    pub mirror: Option<(u32, u32)>,
    /// `--state mirror-opening-NN`: the page's opening frozen at NN % (animation frames).
    pub mirror_at: Option<f32>,
    /// `--state first-ha-*`: the first start's Home Assistant page ("searching", "found", "none").
    pub find: &'static str,
    /// `--state ha-home` / `weather` / `ha-lists` / `reminders-events`: v0.2's Home Assistant
    /// screens on sample data.
    pub v02: &'static str,
    /// `--state intercom-…`: the intercom's window.
    pub intercom: Option<crate::intercom::Shown>,
    /// `--state timers-from-room`, `ringing-from-room`: the first timer is another room's.
    pub from_room: bool,
    /// `--state widget-intercom…`: how many other rooms there are, and the last message (heard
    /// or not yet).
    pub intercom_home: Option<(usize, Option<bool>)>,
    /// v0.2 `--state house-done*` / `house-ask*`: the brain's "done" card (1) or question (2).
    pub house: u8,
    /// `--state dnd`: do not disturb on.
    pub dnd: bool,
    /// `--state house-done-card`: the small "done" card, after the Undo pop-up.
    pub house_card_only: bool,
    /// `--state usage-precise`: the use page with the numbers of the `openai_usage` integration.
    pub usage_precise: bool,
    /// `--state house-done-group*`: four lights off by one sentence, one card.
    pub house_group: bool,
    /// The question's window after a spoken yes: "Doing it…", Cancel only.
    pub house_pending: bool,
    /// "Only its own room" (room_lock_ui.rs), its pictures by name: `pin-page`, `room-lock-on`…
    pub room_lock: &'static str,
    /// `--state house-done-asked`: the done going on in the question's window.
    pub house_from_ask: bool,
    /// `--state mic-*`: the microphone off by the switch (line and tile); `mic_hud` = the
    /// switch's card, Some(on).
    pub mic_switch_off: bool,
    pub mic_hud: Option<bool>,
    /// `--state thinking-answer`: Home Assistant's written answer is in, its voice not yet.
    pub answer_early: bool,
    /// `--state ha-pick` / `ha-pick-voice` / `ha-pick-model…`: what the choice page lists ("ai",
    /// "voice", "model"; "model-free": without a list).
    pub pick: &'static str,
    /// `--state widget*`: the home's widget on sample data, on this page.
    pub widget: Option<WidgetKind>,
    /// `--state widget-medium` / `widget-line`: one card (a timer) or two over it.
    pub widget_cards: usize,
    /// `--state widget-weather-tomorrow*`: the same day at 19:10, after sunset (the weather
    /// widget shows tomorrow).
    pub evening: bool,
    /// `--state settings-anim-*`: one frame of an animation (its sheet decoded at once).
    pub frame: Option<(&'static str, u32)>,
    /// `--state settings-panel` (1), `panel-ask` (2), `panel-blocked` (3): the browser panel's
    /// page, its access dialog, the home's card after too many requests; `settings-panel-remote`
    /// (4), `remote-sign` (5), `remote-ask` (6): the remote screen's switch on, its sign, the
    /// question at a start.
    pub panel: u8,
    /// `--state settings-player-off` ("off"), `settings-player` ("on"), `settings-player-servers`
    /// ("servers"), `player-ask`, `player-ask-pin` ("pin"), `music-assistant` ("music"): Music
    /// Assistant's player ([`Ui::demo_player`]).
    pub player: &'static str,
    /// `--state board` (1), `board-confirm` (2), `board-empty` (3), `widget-custom*` (4),
    /// `board-talk` (5), `board-swipe` (6), `board-opening` (7): the board on sample data
    /// (board_ui::demo_board), `board-away` (8): the board with Home Assistant not reachable;
    /// `board-light` (9), `board-cover` (10), `board-media` (11), `board-climate` (12): their
    /// controls.
    pub board: u8,
    /// `--state card-pose`: Home Assistant's card asks for a pose (the character's own
    /// "satisfied").
    pub card_pose: bool,
    /// `--state settings-conversation`: Language and voice with conversation mode on.
    pub conversation_mode: bool,
    /// `--state memories-off`: the memories' page with the memory off.
    pub memory_off: bool,
    /// `--state widget-radio*`, `radio`, `stations`, `more-full`: the sample favourites (2),
    /// the first of them on air (1); none (0, `widget-radio-empty*`); the news on air (3,
    /// `news-on`).
    pub radio: u8,
    /// How many favourites the radio's sample has (`--state widget-radio-1`, `radio-3`…); None:
    /// all of them.
    pub radio_count: Option<usize>,
    /// The sample favourites with names as long as the real ones get (`…-long`).
    pub radio_long: bool,
    /// `--state settings-advanced-no-suspend`: as on a device that cannot be suspended.
    pub no_suspend: bool,
    /// `--state widget-sounds`, `sounds`: the background sounds, rain and the fireplace on
    /// with the sleep timer at 42 minutes.
    pub sounds: bool,
    /// `--state scheduled-…`: the house commands for later on their page, by name
    /// ([`later::demo`]; "end": the page scrolled to its end).
    pub scheduled: &'static str,
    /// `--state ringing-alarm` ("rings"), `alarm-snoozed` ("snoozed"), `alarm-skipped` ("skipped"), `alarm-settings` ("end": the
    /// timers and alarms page at its end).
    pub alarm: &'static str,
    /// `--state sunrise-start`, `-early`, `-middle`, `-end`, `-ringing`…: how far the light before
    /// the alarm is.
    pub sunrise: Option<f32>,
    /// `--state recipe-…`, `home-recipe-card`: the sample recipe, by the state's name.
    pub recipe: &'static str,
    /// `--state later-set*`: the done card is of a command for later; `later-missed`: the card of
    /// one that did not run.
    pub later: bool,
}

/// The screens `--state` knows, for the golden screenshots (tools/shoot-golden.sh).
pub const DEMO_STATES: [&str; 311] = [
    "home",
    "cards",
    "cards-setup",
    "listening",
    "thinking",
    "thinking-answer",
    "speaking",
    "error",
    "offline",
    "home-lost",
    "audio-down",
    "ringing",
    "ringing-alarm",
    "ringing-alarm-radio",
    "alarm-radio",
    "new-alarm-radio",
    "alarm-snoozed",
    "alarm-skipped",
    "alarm-settings",
    "good-morning",
    "good-morning-read",
    "sunrise-start",
    "sunrise-early",
    "sunrise-middle",
    "sunrise-end",
    "sunrise-ringing",
    "sunrise-ringing-radio",
    "reminder-due",
    "volume",
    "altro",
    "chat",
    "timers",
    "settings",
    "settings-radio",
    "settings-voice",
    "settings-volume",
    "settings-advanced",
    "settings-advanced-no-suspend",
    "settings-ha-check",
    "language",
    "screen",
    "music",
    "setup",
    "ha",
    "usage",
    "usage-precise",
    "ha-working",
    "ha-restart",
    "ha-done",
    "ha-fix",
    "ha-left",
    "ha-pick",
    "ha-pick-assistant",
    "ha-assistant",
    "ha-pick-model",
    "ha-pick-model-free",
    "ha-model-refused",
    "memories",
    "memories-off",
    "shopping",
    "reminders",
    "scheduled",
    "scheduled-all",
    "scheduled-end",
    "scheduled-sure",
    "scheduled-empty",
    "scheduled-offline",
    "scheduled-not-admin",
    "night",
    "starting",
    "suspend",
    "new-timer",
    "new-alarm",
    "control",
    "control-music",
    "mirror-portrait",
    "mirror-landscape",
    "mirror-ipad",
    "mirror-listening",
    "home-mirroring",
    "first-language",
    "first-ha-searching",
    "first-ha-found",
    "first-ha-saving",
    "first-ha-none",
    "house-done",
    "house-done-card",
    "house-done-group",
    "house-done-group-card",
    "house-done-speaking",
    "house-ask",
    "house-ask-pending",
    "house-ask-pin",
    "pin-page",
    "pin-wait",
    "pin-broken",
    "pin-scheduled",
    "panel-ask-pin",
    "room-lock",
    "room-lock-no-room",
    "room-lock-repair",
    "room-lock-on",
    "room-lock-new",
    "house-done-asked",
    "later-set",
    "later-set-card",
    "later-missed",
    "dnd",
    "control-dnd",
    "mic-switch-off",
    "mic-switch-on",
    "mic-off",
    "intercom-incoming",
    "intercom-call",
    "intercom-message",
    "intercom-message-unheard",
    "intercom-record",
    "far-bell",
    "far-bell-asked",
    "timers-from-room",
    "ringing-from-room",
    "control-mic-switch",
    "mic-off-dnd",
    "mic-off-settings",
    "mic-off-more",
    "mic-off-night",
    "mic-off-offline",
    "mic-off-speaking",
    "mic-off-compact",
    "home-look",
    "home-look-bare",
    "home-bare",
    "cards-bare",
    "mic-off-bare",
    "widget-bare",
    "widget-sounds-bare",
    "widget-radio-bare",
    "widget-custom-bare",
    "widget-compact-bare",
    "mic-off-mirror",
    "cord-lit-20",
    "cord-lit-24",
    "cord-lit-27",
    "cord-lit-30",
    "cord-lit-32",
    "cord-lit-33",
    "cord-lit-35",
    "cord-lit-38",
    "cord-lit-42",
    "cord-out-20",
    "cord-out-24",
    "cord-out-27",
    "cord-out-30",
    "cord-out-32",
    "cord-out-33",
    "cord-out-35",
    "cord-out-38",
    "cord-out-42",
    "cards-quiet",
    "music-video",
    "music-big",
    "music-ambient",
    "music-inbar",
    "music-inbar-video",
    "home-empty",
    "cards-0",
    "cards-1",
    "cards-2",
    "cards-3",
    "cards-4",
    "what",
    "update",
    "update-confirm",
    "updating",
    "widget",
    "widget-weather",
    "widget-weather-compact",
    "widget-weather-tomorrow",
    "widget-weather-tomorrow-compact",
    "widget-weather-line",
    "widget-weather-medium",
    "widget-shopping",
    "widget-medium",
    "widget-line",
    "widget-compact",
    "widget-quotes",
    "widget-quotes-line",
    "widget-cities",
    "trends",
    "city",
    "widget-notes",
    "notes",
    "to-check",
    "widget-sensors",
    "widget-check",
    "widget-playing",
    "widget-home",
    "trends-sensors",
    "widgets",
    "widget-radio",
    "widget-radio-idle",
    "widget-radio-line",
    "widget-radio-empty",
    "widget-radio-empty-line",
    "widget-radio-0",
    "widget-radio-1",
    "widget-radio-2",
    "widget-radio-long",
    "widget-radio-idle-1",
    "widget-radio-idle-2",
    "widget-radio-idle-3",
    "widget-radio-idle-long",
    "widget-radio-idle-long-2",
    "widget-radio-idle-long-3",
    "radio-empty",
    "radio-0",
    "radio-1",
    "radio-2",
    "radio-3",
    "radio-4",
    "radio-5",
    "radio-long",
    "radio-long-2",
    "radio-long-3",
    "radio",
    "stations",
    "news",
    "news-on",
    "widget-intercom",
    "widget-intercom-one",
    "widget-intercom-two",
    "widget-intercom-four",
    "widget-intercom-many",
    "widget-intercom-six",
    "widget-intercom-alone",
    "widget-intercom-line",
    "widget-intercom-line-one",
    "widget-intercom-line-many",
    "widget-intercom-line-alone",
    "intercom",
    "intercom-two",
    "intercom-many",
    "intercom-alone",
    "widget-sounds",
    "sounds",
    "more-full",
    "settings-anim-in",
    "settings-anim-hold",
    "settings-anim-out",
    "ha-anim-hold",
    "ha-anim-type",
    "settings-panel",
    "panel-ask",
    "panel-blocked",
    "settings-panel-remote",
    "remote-sign",
    "remote-ask",
    "settings-player-off",
    "settings-player",
    "settings-player-servers",
    "player-ask",
    "player-ask-pin",
    "music-assistant",
    "music-timer",
    "radio-timer",
    "poses",
    "board",
    "board-confirm",
    "board-empty",
    "board-intro",
    "board-talk",
    "board-swipe",
    "board-opening",
    "widget-custom",
    "widget-custom-line",
    "board-away",
    "board-light",
    "board-cover",
    "board-media",
    "board-climate",
    "card-pose",
    "settings-conversation",
    "camera-card",
    "camera-card-away",
    "camera-card-long",
    "camera-card-buttons",
    "camera-page",
    "camera-page-away",
    "camera-page-long",
    "home-card-buttons",
    "home-card-urgent",
    "home-card-buttons-locked",
    "home-card-asked",
    "home-card-failed",
    "settings-volume-night",
    "agenda",
    "agenda-end",
    "agenda-empty",
    "agenda-offline",
    "home-agenda-notice",
    "agenda-confirm",
    "more-agenda",
    "recipe-ingredients",
    "recipe-step",
    "recipe-step-timer",
    "recipe-step-long",
    "recipe-last",
    "recipe-step-scroll",
    "recipe-finished",
    "home-recipe-card",
    "altro-recipe",
];

impl Demo {
    /// `--state S`: a phase, a page, a dialog or a system state on fixed sample data.
    pub fn parse(s: &str) -> Option<Demo> {
        let home = Demo {
            phase: Phase::Home,
            page: "home",
            ..Default::default()
        };
        let page = |page: &'static str| Demo {
            page,
            ..home.clone()
        };
        // Any of them with Home Assistant away: `offline-widget-radio`, `offline-timers` (not
        // golden ones: the scene of the pose beside every page).
        if let Some(rest) = s.strip_prefix("offline-") {
            return Some(Demo {
                phase: Phase::Offline,
                ..Demo::parse(rest)?
            });
        }
        let d = match s {
            "volume" => Demo {
                volume: Some(40),
                ..home.clone()
            },
            "cards" => Demo {
                cards: true,
                ..home.clone()
            },
            "reminder-due" => Demo {
                notice: true,
                ..home.clone()
            },
            "audio-down" => Demo {
                audio_down: true,
                ..home.clone()
            },
            "control" => Demo {
                control: true,
                ..home.clone()
            },
            "control-music" => Demo {
                control: true,
                cards: true,
                ..home.clone()
            },
            "mirror-portrait" => Demo {
                mirror: Some((368, 800)),
                ..page("mirror")
            },
            "mirror-landscape" => Demo {
                mirror: Some((1280, 592)),
                ..page("mirror")
            },
            "mirror-ipad" => Demo {
                mirror: Some((1066, 800)),
                ..page("mirror")
            },
            "mirror-listening" => Demo {
                phase: Phase::Listening,
                mirror: Some((368, 800)),
                ..page("mirror")
            },
            // Not a golden one: the conversation bar over a landscape sender.
            "mirror-landscape-speaking" => Demo {
                phase: Phase::Speaking,
                mirror: Some((1280, 592)),
                ..page("mirror")
            },
            "home-mirroring" => Demo {
                mirror: Some((368, 800)),
                ..home.clone()
            },
            // Frames of the opening (not golden screenshots): mirror-opening-40 = 40 %, a
            // portrait phone; mirror-opening-landscape-40 the same with a landscape one.
            s if s.starts_with("mirror-opening-") => {
                let rest = &s["mirror-opening-".len()..];
                let (size, pct) = match rest.strip_prefix("landscape-") {
                    Some(p) => ((1280, 592), p),
                    None => ((368, 800), rest),
                };
                let pct: f32 = pct.parse().ok()?;
                Demo {
                    mirror: Some(size),
                    mirror_at: Some((pct / 100.0).clamp(0.0, 1.0)),
                    ..page("mirror")
                }
            }
            "ha-home" => Demo {
                v02: "home",
                ..home.clone()
            },
            "card-pose" => Demo {
                v02: "home",
                card_pose: true,
                ..home.clone()
            },
            "home-card-buttons"
            | "home-card-urgent"
            | "home-card-buttons-locked"
            | "home-card-asked"
            | "home-card-failed"
            | "camera-card"
            | "camera-card-away"
            | "camera-card-long"
            | "camera-card-buttons" => Demo {
                v02: DEMO_STATES.into_iter().find(|x| *x == s)?,
                ..home.clone()
            },
            "camera-page" | "camera-page-away" | "camera-page-long" => Demo {
                v02: DEMO_STATES.into_iter().find(|x| *x == s)?,
                ..page("house-camera")
            },
            "settings-conversation" => Demo {
                conversation_mode: true,
                ..page("voice")
            },
            "ha-next" => Demo {
                v02: "next",
                ..home.clone()
            },
            "weather" => Demo {
                v02: "weather",
                ..page("weather")
            },
            "ha-lists" => Demo {
                v02: "lists",
                ..page("ha-lists")
            },
            "reminders-events" => Demo {
                v02: "events",
                ..page("reminders")
            },
            "agenda" | "agenda-end" | "agenda-empty" | "agenda-offline" => Demo {
                v02: DEMO_STATES.into_iter().find(|x| *x == s)?,
                ..page("agenda")
            },
            // More with calendars in Home Assistant: the agenda in the place of Scheduled.
            "more-agenda" => Demo {
                v02: "agenda",
                ..page("altro")
            },
            "home-agenda-notice" => Demo {
                v02: "agenda-notice",
                ..home.clone()
            },
            "agenda-confirm" => Demo {
                house: 2,
                v02: "agenda-confirm",
                ..home.clone()
            },
            "later-set" => Demo {
                house: 1,
                later: true,
                cards: true,
                ..home.clone()
            },
            "later-set-card" => Demo {
                house: 1,
                later: true,
                cards: true,
                house_card_only: true,
                ..home.clone()
            },
            "later-missed" => Demo {
                later: true,
                cards: true,
                ..home.clone()
            },
            // Not golden ones: "scheduled-busy", "scheduled-refused", "scheduled-reading".
            s if s == "scheduled" || s.starts_with("scheduled-") => Demo {
                scheduled: match s.strip_prefix("scheduled").unwrap_or_default() {
                    "" => "few",
                    "-all" => "all",
                    "-end" => "end",
                    "-sure" => "sure",
                    "-busy" => "busy",
                    "-refused" => "refused",
                    "-empty" => "empty",
                    "-reading" => "reading",
                    "-offline" => "offline",
                    "-not-admin" => "not-admin",
                    _ => return None,
                },
                ..page("reminders")
            },
            "pin-scheduled" => Demo {
                room_lock: "cancel",
                scheduled: "few",
                ..page("reminders")
            },
            "house-done" => Demo {
                house: 1,
                cards: true,
                ..home.clone()
            },
            "house-done-card" => Demo {
                house: 1,
                cards: true,
                house_card_only: true,
                ..home.clone()
            },
            "house-done-group" => Demo {
                house: 1,
                cards: true,
                house_group: true,
                ..home.clone()
            },
            "house-done-group-card" => Demo {
                house: 1,
                cards: true,
                house_group: true,
                house_card_only: true,
                ..home.clone()
            },
            "house-done-speaking" => Demo {
                house: 1,
                phase: Phase::Speaking,
                ..home.clone()
            },
            "house-ask-pending" => Demo {
                house: 2,
                house_pending: true,
                ..home.clone()
            },
            "house-ask" => Demo {
                house: 2,
                ..home.clone()
            },
            "house-ask-pin" => Demo {
                house: 2,
                room_lock: "ask",
                ..home.clone()
            },
            "pin-page" => Demo {
                room_lock: "door",
                ..page("altro")
            },
            "pin-wait" => Demo {
                room_lock: "wait",
                ..page("altro")
            },
            "pin-broken" => Demo {
                room_lock: "broken",
                ..page("altro")
            },
            "panel-ask-pin" => Demo {
                panel: 2,
                room_lock: "browser",
                ..home.clone()
            },
            "room-lock" => Demo {
                room_lock: "off",
                ..page(room_lock_ui::PAGE)
            },
            "room-lock-no-room" => Demo {
                room_lock: "no-room",
                ..page(room_lock_ui::PAGE)
            },
            "room-lock-repair" => Demo {
                room_lock: "repair",
                ..page(room_lock_ui::PAGE)
            },
            "room-lock-on" => Demo {
                room_lock: "on",
                ..page(room_lock_ui::PAGE)
            },
            "room-lock-new" => Demo {
                room_lock: "again",
                ..page(room_lock_ui::PAGE)
            },
            "house-done-asked" => Demo {
                house: 1,
                house_from_ask: true,
                ..home.clone()
            },
            "house-ask-mirror" => Demo {
                house: 2,
                mirror: Some((1280, 592)),
                ..page("mirror")
            },
            "house-done-mirror" => Demo {
                house: 1,
                mirror: Some((1280, 592)),
                ..page("mirror")
            },
            "dnd" => Demo {
                dnd: true,
                ..home.clone()
            },
            "mic-switch-off" => Demo {
                mic_switch_off: true,
                mic_hud: Some(false),
                ..home.clone()
            },
            "mic-switch-on" => Demo {
                mic_hud: Some(true),
                ..home.clone()
            },
            "intercom-incoming" => Demo {
                intercom: Some(crate::intercom::Shown::Incoming),
                ..home.clone()
            },
            "intercom-call" => Demo {
                intercom: Some(crate::intercom::Shown::Mine { listening: true }),
                ..home.clone()
            },
            "intercom-message" => Demo {
                intercom: Some(crate::intercom::Shown::Message {
                    heard: true,
                    again: true,
                }),
                ..home.clone()
            },
            "intercom-message-unheard" => Demo {
                intercom: Some(crate::intercom::Shown::Message {
                    heard: false,
                    again: true,
                }),
                ..home.clone()
            },
            "far-bell" | "far-bell-asked" => Demo {
                intercom: Some(crate::intercom::Shown::FarBell {
                    asked: s == "far-bell-asked",
                    stopping: false,
                }),
                ..home.clone()
            },
            "timers-from-room" => Demo {
                from_room: true,
                ..page("timers")
            },
            "ringing-from-room" => Demo {
                phase: Phase::Ringing,
                from_room: true,
                ..home.clone()
            },
            "intercom-record" => Demo {
                intercom: Some(crate::intercom::Shown::Record { listening: true }),
                ..home.clone()
            },
            "mic-off" => Demo {
                mic_switch_off: true,
                ..home.clone()
            },
            // The microphone's lamp away from the home.
            "mic-off-settings" => Demo {
                mic_switch_off: true,
                ..page("settings")
            },
            "mic-off-more" => Demo {
                mic_switch_off: true,
                ..page("altro")
            },
            "mic-off-night" => Demo {
                mic_switch_off: true,
                night: true,
                ..home.clone()
            },
            "mic-off-offline" => Demo {
                mic_switch_off: true,
                phase: Phase::Offline,
                ..home.clone()
            },
            "mic-off-speaking" => Demo {
                mic_switch_off: true,
                phase: Phase::Speaking,
                ..home.clone()
            },
            "home-look" => page("home-look"),
            _ if s.ends_with("-bare") && DEMO_STATES.contains(&s) => Demo {
                bare: true,
                ..Demo::parse(s.strip_suffix("-bare")?)?
            },
            "mic-off-compact" => Demo {
                mic_switch_off: true,
                compact: true,
                ..home.clone()
            },
            "mic-off-mirror" => Demo {
                mic_switch_off: true,
                mirror: Some((368, 800)),
                ..page("mirror")
            },
            // The pull at its cord, that frame of it: the lamp being lit (the microphone goes off)
            // or put out.
            _ if s.starts_with("cord-") && DEMO_STATES.contains(&s) => {
                let (to, frame) = s["cord-".len()..].split_once('-')?;
                Demo {
                    mic_switch_off: to == "lit",
                    frame: Some((anim::CORD, frame.parse().ok()?)),
                    ..home.clone()
                }
            }
            "mic-off-dnd" => Demo {
                mic_switch_off: true,
                dnd: true,
                ..home.clone()
            },
            // No card and no widget.
            "home-empty" => Demo {
                cards: true,
                cards_n: Some(0),
                ..home.clone()
            },
            "cards-0" | "cards-1" | "cards-2" | "cards-3" | "cards-4" => Demo {
                cards: true,
                compact: true,
                cards_n: s[6..].parse().ok(),
                ..home.clone()
            },
            "music-video" => Demo {
                music_wide: true,
                ..page("music")
            },
            "music-big" | "music-ambient" | "music-inbar" | "music-inbar-video" => Demo {
                music_layout: match s {
                    "music-big" => 1,
                    "music-ambient" => 2,
                    _ => 3,
                },
                music_wide: s.ends_with("-video"),
                ..page("music")
            },
            "cards-quiet" => Demo {
                cards: true,
                compact: true,
                mic_switch_off: true,
                dnd: true,
                ..home.clone()
            },
            "control-mic-switch" => Demo {
                control: true,
                mic_switch_off: true,
                ..home.clone()
            },
            "thinking-answer" => Demo {
                phase: Phase::Thinking,
                answer_early: true,
                ..home.clone()
            },
            "dnd-night" => Demo {
                dnd: true,
                night: true,
                ..home.clone()
            },
            "control-dnd" => Demo {
                control: true,
                dnd: true,
                ..home.clone()
            },
            "cards-setup" => Demo {
                cards: true,
                setup_card: true,
                ..home.clone()
            },
            "night" => Demo {
                night: true,
                ..home.clone()
            },
            "sunrise-start" | "sunrise-early" | "sunrise-middle" | "sunrise-end" => Demo {
                night: true,
                sunrise: Some(match s {
                    "sunrise-start" => 0.0,
                    "sunrise-early" => 1.0 / 3.0,
                    "sunrise-middle" => 2.0 / 3.0,
                    _ => 1.0,
                }),
                ..home.clone()
            },
            "sunrise-ringing" | "sunrise-ringing-radio" => Demo {
                sunrise: Some(1.0),
                frame: Some(("wake_from_sleep", 79)),
                ..Demo::parse(
                    s.strip_prefix("sunrise-")?
                        .replace("ringing", "ringing-alarm")
                        .as_str(),
                )?
            },
            // Any moment of it, for a film: `sunrise-at-620-7`, thousandths and the frame asleep;
            // `sunrise-wakes-7`, the frame waking up.
            _ if s.starts_with("sunrise-at-") => {
                let (at, frame) = s.strip_prefix("sunrise-at-")?.split_once('-')?;
                Demo {
                    night: true,
                    sunrise: Some(at.parse::<f32>().ok()? / 1000.0),
                    frame: Some(("sleeping", frame.parse().ok()?)),
                    ..home.clone()
                }
            }
            _ if s.starts_with("sunrise-wakes-") => Demo {
                frame: Some((
                    "wake_from_sleep",
                    s.strip_prefix("sunrise-wakes-")?.parse().ok()?,
                )),
                ..Demo::parse("sunrise-ringing")?
            },
            "widget"
            | "widget-weather"
            | "widget-weather-compact"
            | "widget-weather-tomorrow"
            | "widget-weather-tomorrow-compact"
            | "widget-weather-line"
            | "widget-weather-medium"
            | "widget-shopping"
            | "widget-medium"
            | "widget-line"
            | "widget-compact"
            | "widget-quotes"
            | "widget-quotes-line"
            | "widget-cities"
            | "widget-notes"
            | "widget-sensors"
            | "widget-check"
            | "widget-playing"
            | "widget-home" => Demo {
                widget: Some(match s {
                    s if s.starts_with("widget-weather") => WidgetKind::Weather,
                    "widget-shopping" => WidgetKind::Shopping,
                    "widget-quotes" | "widget-quotes-line" => WidgetKind::Quotes,
                    "widget-cities" => WidgetKind::Cities,
                    "widget-notes" => WidgetKind::Notes,
                    "widget-sensors" => WidgetKind::Sensors,
                    "widget-check" => WidgetKind::Check,
                    "widget-playing" => WidgetKind::Playing,
                    "widget-home" => WidgetKind::Home,
                    _ => WidgetKind::Next,
                }),
                widget_cards: match s {
                    "widget-medium" | "widget-weather-medium" => 1,
                    "widget-line" | "widget-quotes-line" | "widget-weather-line" => 2,
                    _ => 0,
                },
                compact: s == "widget-compact" || s.ends_with("-compact"),
                evening: s.starts_with("widget-weather-tomorrow"),
                ..home.clone()
            },
            "starting" => Demo {
                starting: true,
                phase: Phase::Offline,
                ..home.clone()
            },
            "altro" | "chat" | "timers" | "settings" | "language" | "screen" | "music"
            | "setup" | "ha" | "memories" | "reminders" | "shopping" | "what" => {
                page(DEMO_STATES.into_iter().find(|x| *x == s)?)
            }
            "recipe-ingredients" | "recipe-step" | "recipe-step-timer" | "recipe-step-long"
            | "recipe-last" | "recipe-step-scroll" | "recipe-finished" | "home-recipe-card"
            | "altro-recipe" => Demo {
                recipe: DEMO_STATES.into_iter().find(|x| *x == s)?,
                ..page(match s {
                    "home-recipe-card" => "home",
                    "altro-recipe" => "altro",
                    _ => recipe_ui::PAGE,
                })
            },
            "memories-off" => Demo {
                memory_off: true,
                ..page("memories")
            },
            "update" => page("update"),
            "updating" => page(UPDATING),
            "poses" => page("poses"),
            // No station at all: none on, no last one, no favourite.
            "radio-empty" => page("radio"),
            // The default order, the radio with its favourites.
            "widgets" => Demo {
                radio: 2,
                ..page("widgets")
            },
            "widget-radio" | "widget-radio-idle" | "widget-radio-line" => Demo {
                widget: Some(WidgetKind::Radio),
                radio: if s == "widget-radio-idle" { 2 } else { 1 },
                widget_cards: if s == "widget-radio-line" { 2 } else { 0 },
                ..home.clone()
            },
            // The radio with few favourites, or with long names: the widget on air
            // (`widget-radio-1`), silent (`widget-radio-idle-1`), the Radio page (`radio-1`).
            s if radio_sample(s).is_some() => {
                let (at, count, long) = radio_sample(s)?;
                Demo {
                    widget: Some(WidgetKind::Radio),
                    radio: if at == "widget-radio-idle" { 2 } else { 1 },
                    radio_count: count,
                    radio_long: long,
                    ..if at == "radio" {
                        page("radio")
                    } else {
                        home.clone()
                    }
                }
            }
            // No favourite yet: the widget's invitation, full and on one line.
            "widget-radio-empty" | "widget-radio-empty-line" => Demo {
                widget: Some(WidgetKind::Radio),
                widget_cards: if s == "widget-radio-empty-line" { 2 } else { 0 },
                ..home.clone()
            },
            "news" | "news-on" => Demo {
                radio: if s == "news" { 1 } else { 3 },
                ..page("news")
            },
            "radio" | "stations" => Demo {
                radio: 1,
                ..page(if s == "radio" { "radio" } else { "stations" })
            },
            "widget-intercom" => Demo {
                widget: Some(WidgetKind::Intercom),
                widget_cards: 0,
                intercom_home: Some((1, Some(true))),
                ..home.clone()
            },
            "widget-intercom-one" => Demo {
                widget: Some(WidgetKind::Intercom),
                widget_cards: 0,
                intercom_home: Some((1, None)),
                ..home.clone()
            },
            "widget-intercom-two" => Demo {
                widget: Some(WidgetKind::Intercom),
                widget_cards: 0,
                intercom_home: Some((2, None)),
                ..home.clone()
            },
            "widget-intercom-four" => Demo {
                widget: Some(WidgetKind::Intercom),
                widget_cards: 0,
                intercom_home: Some((4, Some(true))),
                ..home.clone()
            },
            "widget-intercom-many" => Demo {
                widget: Some(WidgetKind::Intercom),
                widget_cards: 0,
                intercom_home: Some((7, Some(false))),
                ..home.clone()
            },
            "widget-intercom-six" => Demo {
                widget: Some(WidgetKind::Intercom),
                widget_cards: 0,
                intercom_home: Some((6, None)),
                ..home.clone()
            },
            "widget-intercom-alone" => Demo {
                widget: Some(WidgetKind::Intercom),
                widget_cards: 0,
                intercom_home: Some((0, None)),
                ..home.clone()
            },
            "widget-intercom-line" => Demo {
                widget: Some(WidgetKind::Intercom),
                widget_cards: 2,
                intercom_home: Some((1, Some(false))),
                ..home.clone()
            },
            "widget-intercom-line-one" => Demo {
                widget: Some(WidgetKind::Intercom),
                widget_cards: 2,
                intercom_home: Some((1, None)),
                ..home.clone()
            },
            "widget-intercom-line-many" => Demo {
                widget: Some(WidgetKind::Intercom),
                widget_cards: 2,
                intercom_home: Some((5, None)),
                ..home.clone()
            },
            "widget-intercom-line-alone" => Demo {
                widget: Some(WidgetKind::Intercom),
                widget_cards: 2,
                intercom_home: Some((0, None)),
                ..home.clone()
            },
            // The page a tap on that line opens.
            "intercom" | "intercom-two" | "intercom-many" | "intercom-alone" => Demo {
                intercom_home: Some(match s {
                    "intercom" => (1, Some(true)),
                    "intercom-two" => (2, None),
                    "intercom-many" => (7, Some(false)),
                    _ => (0, None),
                }),
                ..page("intercom")
            },
            "widget-sounds" => Demo {
                widget: Some(WidgetKind::Sounds),
                sounds: true,
                ..home.clone()
            },
            "sounds" => Demo {
                sounds: true,
                ..page("sounds")
            },
            // Everything there is, and the radio on: the most tiles More has.
            "more-full" => Demo {
                radio: 1,
                ..page("altro")
            },
            // The row Widgets with the radio on air.
            "settings-radio" => Demo {
                radio: 1,
                ..page("settings")
            },
            // Home Assistant linked, something of its setup to fix.
            "settings-ha-check" => Demo {
                ha: 7,
                ..page("settings")
            },
            "settings-voice" => page("voice"),
            "settings-volume" => page("volume"),
            "settings-volume-night" => Demo {
                night_cap: true,
                ..page("volume")
            },
            "settings-advanced" => page("advanced"),
            "settings-advanced-no-suspend" => Demo {
                no_suspend: true,
                ..page("advanced")
            },
            // The settings animation, a frame of each part: the toolbox out, the spanner held,
            // both on their way back (on the home).
            "settings-anim-in" => Demo {
                frame: Some(("settings_in", 30)),
                ..page("settings")
            },
            "settings-anim-hold" => Demo {
                frame: Some(("settings_hold", 32)),
                ..page("settings")
            },
            "settings-anim-out" => Demo {
                frame: Some(("settings_out", 24)),
                ..home.clone()
            },
            // The laptop on the Home Assistant page (held, typing).
            "ha-anim-hold" => Demo {
                frame: Some(("ha_hold", 20)),
                ..page("ha")
            },
            "ha-anim-type" => Demo {
                frame: Some(("ha_type", 20)),
                ..page("ha")
            },
            "board" | "board-confirm" | "board-empty" | "board-intro" | "board-swipe"
            | "board-away" | "board-light" | "board-cover" | "board-media" | "board-climate" => {
                Demo {
                    board: match s {
                        "board" => 1,
                        "board-confirm" => 2,
                        "board-swipe" => 6,
                        "board-away" => 8,
                        "board-light" => 9,
                        "board-cover" => 10,
                        "board-media" => 11,
                        "board-climate" => 12,
                        _ => 3,
                    },
                    dialog: match s {
                        "board-intro" => "board-intro",
                        "board-light" | "board-cover" | "board-media" | "board-climate" => "tile",
                        _ => "",
                    },
                    ..page("board")
                }
            }
            // Not golden ones: a conversation over the board (the face's ring, the bar); a
            // finger half way across to the next page; one pulling it in from the home's edge.
            "board-talk" => Demo {
                phase: Phase::Listening,
                board: 5,
                ..page("board")
            },
            "board-opening" => Demo {
                board: 7,
                ..home.clone()
            },
            "widget-custom" | "widget-custom-line" => Demo {
                widget: Some(WidgetKind::Custom),
                widget_cards: if s == "widget-custom-line" { 2 } else { 0 },
                board: 4,
                ..home.clone()
            },
            "trends" => Demo {
                widget: Some(WidgetKind::Quotes),
                ..page("trends")
            },
            "city" => Demo {
                widget: Some(WidgetKind::Cities),
                ..page("city")
            },
            "notes" => Demo {
                widget: Some(WidgetKind::Notes),
                ..page("notes")
            },
            "to-check" => Demo {
                widget: Some(WidgetKind::Check),
                ..page("to-check")
            },
            "trends-sensors" => Demo {
                widget: Some(WidgetKind::Sensors),
                ..page("trends")
            },
            "settings-panel" => Demo {
                panel: 1,
                ..page("panel")
            },
            "panel-ask" => Demo {
                panel: 2,
                ..page("settings")
            },
            "panel-blocked" => Demo {
                panel: 3,
                ..home.clone()
            },
            "settings-panel-remote" => Demo {
                panel: 4,
                ..page("panel")
            },
            "remote-sign" => Demo {
                panel: 5,
                ..home.clone()
            },
            "remote-ask" => Demo {
                panel: 6,
                ..home.clone()
            },
            "settings-player-off" => Demo {
                player: "off",
                ..page("player")
            },
            "settings-player" => Demo {
                player: "on",
                ..page("player")
            },
            "settings-player-servers" => Demo {
                player: "servers",
                ..page("player")
            },
            "player-ask" => Demo {
                player: "ask",
                ..home.clone()
            },
            "player-ask-pin" => Demo {
                player: "pin",
                room_lock: "browser",
                ..home.clone()
            },
            "radio-timer" => Demo {
                radio: 1,
                music_off: true,
                ..page("radio")
            },
            "music-timer" => Demo {
                player: "music",
                music_off: true,
                ..page("music")
            },
            "music-assistant" => Demo {
                player: "music",
                ..page("music")
            },
            "update-confirm" => Demo {
                dialog: "update",
                ..page("update")
            },
            // (No Home Assistant yet: the offline scene is on the stage.)
            "first-language" => Demo {
                phase: Phase::Offline,
                ..page("welcome")
            },
            "first-ha-searching" => Demo {
                find: "searching",
                ..page("find-ha")
            },
            "first-ha-found" => Demo {
                find: "found",
                ..page("find-ha")
            },
            "first-ha-https" => Demo {
                find: "https",
                ..page("find-ha")
            },
            "first-ha-saving" => Demo {
                find: "saving",
                ..page("find-ha")
            },
            "first-ha-none" => Demo {
                find: "none",
                ..page("find-ha")
            },
            "ha-working" => Demo {
                ha: 1,
                ..page("ha")
            },
            // The room chosen: about to start again with the new name.
            "ha-restart" => Demo {
                ha: 5,
                ..page("ha")
            },
            "ha-done" => Demo {
                ha: 2,
                ..page("ha")
            },
            // Two rows to fix, at an old address; what a repair could not fix.
            "ha-fix" => Demo {
                ha: 3,
                ..page("ha")
            },
            "ha-left" => Demo {
                ha: 4,
                ..page("ha")
            },
            // The body reaches Home Assistant, which does not find the satellite.
            "home-lost" => Demo {
                phase: Phase::Offline,
                lost: true,
                ..home.clone()
            },
            "ha-pick" => Demo {
                pick: "ai",
                ..page("ha-pick")
            },
            // Not a golden one: the voices of the voice engine in use.
            "ha-pick-voice" => Demo {
                pick: "voice",
                ..page("ha-pick")
            },
            "ha-pick-assistant" => Demo {
                pick: "assistant",
                ..page("ha-pick")
            },
            // One of the user's answers, without the device's tools.
            "ha-assistant" => Demo {
                ha: 8,
                ..page("ha")
            },
            "ha-pick-model" => Demo {
                pick: "model",
                ..page("ha-pick")
            },
            // An AI whose form takes the model as text.
            "ha-pick-model-free" => Demo {
                pick: "model-free",
                ..page("ha-pick")
            },
            // Not a golden one: the pop-up of a model refused.
            "ha-model-refused" => Demo {
                ha: 6,
                ..page("ha")
            },
            "usage" => page("usage"),
            "usage-precise" => Demo {
                usage_precise: true,
                ..page("usage")
            },
            "ringing-alarm" => Demo {
                phase: Phase::Ringing,
                alarm: "rings",
                ..home
            },
            // An alarm that wakes with a station: ringing, in the list, being made.
            "ringing-alarm-radio" => Demo {
                phase: Phase::Ringing,
                alarm: "rings-radio",
                ..home
            },
            "alarm-radio" => Demo {
                alarm: "radio",
                ..page("timers")
            },
            "new-alarm-radio" => Demo {
                dialog: "new-alarm",
                radio: 2,
                alarm: "sounds",
                ..page("timers")
            },
            "alarm-snoozed" => Demo {
                alarm: "snoozed",
                ..page("timers")
            },
            "alarm-skipped" => Demo {
                alarm: "skipped",
                ..page("timers")
            },
            "alarm-settings" => Demo {
                alarm: "end",
                ..page("timers")
            },
            "good-morning" | "good-morning-read" => Demo {
                alarm: "morning",
                dialog: if s == "good-morning-read" {
                    "briefing"
                } else {
                    ""
                },
                ..home
            },
            "suspend" => Demo {
                dialog: "suspend",
                ..page("advanced")
            },
            "new-timer" => Demo {
                dialog: "new-timer",
                ..page("timers")
            },
            "new-alarm" => Demo {
                dialog: "new-alarm",
                ..page("timers")
            },
            _ => Demo {
                phase: Phase::parse(s)?,
                ..home
            },
        };
        Some(d)
    }
}

/// "Now" in demo mode: 2026-11-03 14:25 UTC (tools/shoot-golden.sh runs with TZ=UTC).
pub(super) const DEMO_NOW: f64 = 1_793_715_900.0;

/// The evening demos' "now": DEMO_NOW + 4 h 45 min = 19:10, after the sample's sunset.
pub(super) const DEMO_EVENING: f64 = 17_100.0;

/// DEMO_NOW's date.
pub(super) const DEMO_DATE: &str = "2026-11-03";

/// The demo conversation's second session (seconds after the first).
pub(super) const SESSION_DEMO: i64 = 24 * 3600;
