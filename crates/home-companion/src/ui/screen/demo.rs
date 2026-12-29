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
    /// A desk page ("altro", "chat", "timers", "settings", "music", "setup", "screen").
    pub page: &'static str,
    /// A dialog over it ("suspend", "new-timer", "new-alarm").
    pub dialog: &'static str,
    pub cards: bool,
    /// `--state cards-N`: the home with exactly N cards (message, timer, alarm, music).
    pub cards_n: Option<usize>,
    /// The compact home (Settings → Screen).
    pub compact: bool,
    /// `--state music-video`: the music page with a 16:9 picture (a video's thumbnail).
    pub music_wide: bool,
    /// `--state music-big|music-ambient|music-inbar`: a layout of the music page to try.
    pub music_layout: i32,
    pub night: bool,
    pub starting: bool,
    /// The Home Assistant page: 1 = a run in progress, 2 = "All set".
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
    /// `--state board` (1), `board-confirm` (2), `board-empty` (3), `widget-custom*` (4),
    /// `board-talk` (5), `board-swipe` (6), `board-opening` (7): the board on sample data
    /// (board_ui::demo_board), `board-away` (8): the board with Home Assistant not reachable.
    pub board: u8,
    /// `--state card-pose`: Home Assistant's card asks for a pose (the character's own
    /// "satisfied").
    pub card_pose: bool,
    /// `--state settings-conversation`: Settings with conversation mode on.
    pub conversation_mode: bool,
    /// `--state widget-radio*`, `radio`, `stations`, `more-widgets`: the sample favourites (2),
    /// the first of them on air (1); none (0, `widget-radio-empty*`).
    pub radio: u8,
    /// How many favourites the radio's sample has (`--state widget-radio-1`, `radio-3`…); None:
    /// all of them.
    pub radio_count: Option<usize>,
    /// The sample favourites with names as long as the real ones get (`…-long`).
    pub radio_long: bool,
    /// `--state more-nine`: More scrolled to its end.
    pub more_end: bool,
    /// Settings scrolled to its last row.
    pub settings_end: bool,
    /// `--state settings-end-no-suspend`: as on a device that cannot be suspended.
    pub no_suspend: bool,
    /// `--state widget-sounds`, `sounds`: the background sounds, rain and the fireplace on
    /// with the sleep timer at 42 minutes.
    pub sounds: bool,
    /// `--state scheduled-…`: the house commands for later on their page, by name
    /// ([`later::demo`]; "end": the page scrolled to its end).
    pub scheduled: &'static str,
    /// `--state later-set*`: the done card is of a command for later; `later-missed`: the card of
    /// one that did not run.
    pub later: bool,
}

/// The screens `--state` knows, for the golden screenshots (tools/shoot-golden.sh).
pub const DEMO_STATES: [&str; 232] = [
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
    "reminder-due",
    "volume",
    "altro",
    "chat",
    "timers",
    "settings",
    "settings-end",
    "settings-end-no-suspend",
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
    "ha-pick-model",
    "ha-pick-model-free",
    "ha-model-refused",
    "memories",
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
    "control-mic-switch",
    "mic-off-dnd",
    "mic-off-settings",
    "mic-off-more",
    "mic-off-night",
    "mic-off-offline",
    "mic-off-speaking",
    "mic-off-compact",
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
    "more-widgets",
    "more-nine",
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
    "card-pose",
    "settings-conversation",
];

/// `widget-radio-2`, `radio-long`, `radio-long-2`…: where the radio is shown, how many favourites it has (None:
/// all), whether their names are long.
fn radio_sample(s: &str) -> Option<(&str, Option<usize>, bool)> {
    let (s, count) = match s.rsplit_once('-') {
        Some((at, n)) if n.parse::<usize>().is_ok() => (at, n.parse().ok()),
        _ => (s, None),
    };
    let (at, long) = match s.strip_suffix("-long") {
        Some(at) => (at, true),
        None => (s, false),
    };
    // The plain states ("radio", "widget-radio-idle") are not of this family.
    (matches!(at, "widget-radio" | "widget-radio-idle" | "radio") && (long || count.is_some()))
        .then_some((at, count, long))
}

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
            "settings-conversation" => Demo {
                conversation_mode: true,
                ..page("settings")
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
            "more-widgets" => Demo {
                radio: 1,
                ..page("altro")
            },
            // Nine tiles (what plays with everything else): More scrolls, Settings last.
            "settings-end" => Demo {
                settings_end: true,
                ..page("settings")
            },
            "settings-end-no-suspend" => Demo {
                settings_end: true,
                no_suspend: true,
                ..page("settings")
            },
            "more-nine" => Demo {
                radio: 1,
                more_end: true,
                ..page("altro")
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
            | "board-away" => Demo {
                board: match s {
                    "board" => 1,
                    "board-confirm" => 2,
                    "board-swipe" => 6,
                    "board-away" => 8,
                    _ => 3,
                },
                dialog: if s == "board-intro" {
                    "board-intro"
                } else {
                    ""
                },
                ..page("board")
            },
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
            "suspend" => Demo {
                dialog: "suspend",
                ..page("settings")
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

/// "5 nov" (the locale's month, three letters).
/// The calendar events of today and tomorrow as rows of the reminders page: ("today 15:00 ·
/// Family", what); all-day ones say "all day".
/// The sample calendar of the demos: a dentist this afternoon, a holiday and a dinner tomorrow.
pub(super) fn demo_events(l: &Locale) -> Vec<Upcoming> {
    let midnight = DEMO_NOW as i64 - DEMO_NOW as i64 % 86400;
    let ev = |start, end, all_day, title: &str| Upcoming {
        start,
        end,
        all_day,
        title: title.into(),
        calendar: "calendar.demo0".into(),
    };
    vec![
        ev(
            DEMO_NOW as i64 + 2100,
            DEMO_NOW as i64 + 3900,
            false,
            l.sample("event_dentist"),
        ),
        ev(
            midnight + 86400,
            midnight + 2 * 86400,
            true,
            l.sample("event_holiday"),
        ),
    ]
}

pub(super) fn event_rows(events: &[Upcoming], l: &Locale, now: i64) -> Vec<(String, String)> {
    let day_of = |t: i64| local_hm(t).1;
    next::today_tomorrow(events, now, &day_of)
        .into_iter()
        .map(|(offset, e)| {
            let day = l.text(if offset == 0 {
                "calendar_today"
            } else {
                "calendar_tomorrow"
            });
            let at = if e.all_day {
                l.text("calendar_all_day").to_string()
            } else {
                local_hm(e.start).0
            };
            (format!("{day} {at}"), e.title.clone())
        })
        .collect()
}

pub(in crate::ui) fn short_date(l: &Locale, ts: i64) -> String {
    let t = ts as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: localtime_r writes into `tm` only.
    if ts <= 0 || unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return String::new();
    }
    let month: String = l
        .months
        .get(tm.tm_mon as usize)
        .map(|m| m.chars().take(3).collect())
        .unwrap_or_default();
    // "13 nov", "13. Nov." (the locale's `short_date`).
    l.text("short_date")
        .replace("{d}", &tm.tm_mday.to_string())
        .replace("{m}", &month)
}

/// "14:02" of a time in seconds since the epoch, and the day it is on (days since the epoch, local).
/// The markets of the demos: public names, made-up prices, a day's curve each.
pub(super) fn demo_quotes() -> Vec<widgets::Trend> {
    let at = DEMO_NOW as i64 - 300;
    let q = |name: &str, unit: &str, decimals: u8, prev: f64, value: f64, wave: f64| {
        let points: Vec<f64> = (0..32)
            .map(|i| {
                let t = i as f64 / 31.0;
                prev + (value - prev) * t + (t * wave).sin() * (value - prev).abs() * 0.6
            })
            .collect();
        let low = points.iter().copied().fold(f64::INFINITY, f64::min);
        let high = points.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        widgets::Trend {
            key: format!("yahoo:{name}"),
            name: name.into(),
            value,
            decimals,
            unit: unit.into(),
            prev: Some(prev),
            pct: true,
            points: widgets::downsample(&points, widgets::CURVE_POINTS),
            low,
            high,
            at,
            fresh: 1800,
            max_age: 48 * 3600,
        }
    };
    vec![
        q("Apple Inc.", "USD", 2, 186.95, 189.20, 7.0),
        q("S&P 500", "", 2, 5640.10, 5612.42, 5.0),
        q("Bitcoin", "USD", 0, 63120.0, 64250.0, 9.0),
        q("EUR/USD", "", 4, 1.0835, 1.0812, 4.0),
        q("Gold", "USD", 2, 2391.5, 2402.8, 6.0),
    ]
}

/// A city's weather as Home Assistant's (`ha::weather::Weather`), so the weather page's code
/// draws it; and its date today there ("2026-11-03").
pub(super) fn city_as_weather(
    w: &crate::feeds::openmeteo::CityWeather,
    now: i64,
) -> (Weather, String) {
    use crate::ha::weather::{ForecastDay, ForecastHour};
    let date = |t: i64| {
        let days = (t + w.utc_offset as i64).div_euclid(86400);
        let (y, m, d) = crate::logger::civil_from_days(days);
        format!("{y:04}-{m:02}-{d:02}")
    };
    let mut days = w.days.iter().map(|d| ForecastDay {
        // Noon of that day, so a time zone's midnight never falls on the day before.
        date: date(d.at + 12 * 3600 - w.utc_offset as i64),
        condition: d.cond.clone(),
        high: Some(d.high as f64),
        low: Some(d.low as f64),
        ..Default::default()
    });
    let today = date(now);
    let first = days.next();
    let (today_fc, mut next): (Option<ForecastDay>, Vec<ForecastDay>) = match first {
        Some(f) if f.date == today => (Some(f), Vec::new()),
        Some(f) => (None, vec![f]),
        None => (None, Vec::new()),
    };
    next.extend(days);
    (
        Weather {
            condition: w.cond.clone(),
            temperature: w.temp as f64,
            unit: w.unit.clone(),
            today: today_fc,
            next_days: next,
            hours: w
                .hours
                .iter()
                .map(|h| ForecastHour {
                    at: h.at,
                    condition: h.cond.clone(),
                    temperature: Some(h.temp as f64),
                })
                .collect(),
            ..Default::default()
        },
        today,
    )
}

/// Home Assistant's side of the demos: invented sensors with their day, an open window and a
/// low battery, a song, two people.
pub(super) fn demo_ha(
    l: &Locale,
) -> (
    crate::ha::widgets::WidgetsData,
    HashMap<String, crate::ha::widgets::Curve>,
) {
    use crate::ha::widgets::{Curve, SensorNow, WidgetsData};
    let names: Vec<String> = l
        .sample("ha_sensors")
        .split('|')
        .map(String::from)
        .collect();
    let name = |i: usize| names.get(i).cloned().unwrap_or_default();
    let sensor = |i: usize, id: &str, value: f64, decimals: u8, unit: &str| SensorNow {
        id: id.into(),
        name: name(i),
        value,
        decimals,
        unit: unit.into(),
    };
    let curve = |from: f64, to: f64, wave: f64| {
        let pts: Vec<f64> = (0..48)
            .map(|i| {
                let t = i as f64 / 47.0;
                from + (to - from) * t + (t * wave).sin() * (to - from).abs().max(0.5) * 0.8
            })
            .collect();
        Curve {
            points: widgets::downsample(&pts, widgets::CURVE_POINTS),
            first: from,
            low: pts.iter().copied().fold(f64::INFINITY, f64::min),
            high: pts.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        }
    };
    let data = WidgetsData {
        sensors: vec![
            sensor(0, "sensor.outdoor", 12.5, 1, "°C"),
            sensor(1, "sensor.living", 21.3, 1, "°C"),
            sensor(2, "sensor.humidity", 48.0, 0, "%"),
            sensor(3, "sensor.power", 412.0, 0, "W"),
        ],
        check: vec![
            widgets::CheckRow {
                name: name(4),
                battery: None,
            },
            widgets::CheckRow {
                name: name(5),
                battery: Some(14),
            },
        ],
        playing: Some(widgets::Playing {
            title: "Clair de lune".into(),
            artist: "Claude Debussy".into(),
            player: name(6),
        }),
        people: vec![
            widgets::Person {
                name: "Ada".into(),
                place: widgets::Place::Home,
            },
            widgets::Person {
                name: "Bob".into(),
                place: widgets::Place::Zone(name(7)),
            },
        ],
    };
    let curves = [
        ("sensor.outdoor", curve(8.0, 12.5, 4.0)),
        ("sensor.living", curve(20.1, 21.3, 6.0)),
        ("sensor.humidity", curve(55.0, 48.0, 3.0)),
        ("sensor.power", curve(380.0, 412.0, 9.0)),
    ]
    .into_iter()
    .map(|(k, c)| (k.to_string(), c))
    .collect();
    (data, curves)
}

/// The other cities of the demos: public places, made-up weather.
pub(super) fn demo_cities() -> (
    Vec<crate::feeds::CityChoice>,
    Vec<crate::feeds::openmeteo::CityWeather>,
) {
    use crate::feeds::openmeteo::{CityWeather, Day, Hour};
    let at = DEMO_NOW as i64 - 600;
    let midnight = DEMO_NOW as i64 - DEMO_NOW as i64 % 86400;
    let city = |id: u64, name: &str, region: &str, country: &str, lat: f64, lon: f64| {
        crate::feeds::CityChoice {
            id,
            name: name.into(),
            region: region.into(),
            country: country.into(),
            lat,
            lon,
        }
    };
    let weather = |id: u64, temp: f32, cond: &str, offset: i32, conds: [&str; 5]| CityWeather {
        id,
        temp,
        cond: cond.into(),
        hours: (0..8)
            .map(|h| Hour {
                at: midnight + (14 + h) * 3600,
                temp: temp + ((h as f32) * 0.7).sin() * 2.0 - h as f32 * 0.3,
                cond: conds[h as usize % 5].into(),
            })
            .collect(),
        days: (0..5)
            .map(|d| Day {
                at: midnight + d * 86400,
                high: temp + 3.0 - d as f32,
                low: temp - 5.0 + (d as f32 * 0.5),
                cond: conds[d as usize].into(),
            })
            .collect(),
        utc_offset: offset,
        unit: "°C".into(),
        at,
    };
    (
        vec![
            city(2950159, "Berlin", "Berlin", "DE", 52.52, 13.41),
            city(1850147, "Tokyo", "Tokyo", "JP", 35.69, 139.69),
            city(4250542, "Springfield", "Illinois", "US", 39.8, -89.64),
        ],
        vec![
            weather(
                2950159,
                9.0,
                "rainy",
                3600,
                ["rainy", "cloudy", "rainy", "partlycloudy", "cloudy"],
            ),
            weather(
                1850147,
                12.0,
                "clear-night",
                9 * 3600,
                ["clear-night", "sunny", "sunny", "partlycloudy", "rainy"],
            ),
            weather(
                4250542,
                17.0,
                "partlycloudy",
                -6 * 3600,
                ["partlycloudy", "sunny", "cloudy", "pouring", "sunny"],
            ),
        ],
    )
}

impl<S: Screen> Ui<S> {
    /// v0.2's Home Assistant screens on sample data (`Demo::v02`): the home with a card from
    /// Home Assistant, a calendar event and two shopping lists; the weather page; Lists and
    /// calendars.
    fn show_demo_v02(&self, d: &Demo, l: &Locale) {
        let names = |k: &str| -> Vec<String> { l.sample(k).split('|').map(String::from).collect() };
        match d.v02 {
            "home" | "next" => {
                let mut desk = self.desk.borrow_mut();
                if d.v02 == "next" {
                    // The next event and the lists need room: no timer, no card.
                    desk.timers.clear();
                } else {
                    desk.ha_cards.apply(
                        crate::ha::events::CardEvent::Show(crate::ha::events::HaCard {
                            id: Some("washing".into()),
                            title: Some(l.sample("ha_card_title_sample").into()),
                            text: l.sample("ha_card_text").into(),
                            icon: Some("mdi:washing-machine".into()),
                            seconds: None,
                            // Shown only if a pose "laundry" was downloaded (none in the
                            // screenshots); `card-pose`: the character's own "satisfied".
                            pose: Some(if d.card_pose { "satisfied" } else { "laundry" }.into()),
                            quiet: false,
                        }),
                        Instant::now(),
                    );
                }
                desk.events = demo_events(l);
                let items = |v: &[&str]| -> Vec<(String, String)> {
                    v.iter().map(|t| (t.to_string(), t.to_string())).collect()
                };
                let n = names("list_names");
                desk.shopping = Some(vec![
                    ShopList {
                        entity: "todo.groceries".into(),
                        name: n[0].clone(),
                        items: items(&["Bread", "Milk"]),
                    },
                    ShopList {
                        entity: "todo.hardware".into(),
                        name: n[1].clone(),
                        items: items(&["Screws"]),
                    },
                ]);
            }
            "weather" => {
                let w = Weather::sample_week("2026-11-03");
                let t = super::super::weather::text(&w, l);
                self.screen.set_weather(Some((
                    &w.condition,
                    t.condition.as_str(),
                    t.rounded.as_str(),
                )));
                let rows = super::super::weather::forecast_rows(&w, l, "2026-11-03", 7);
                self.screen.set_weather_page(t.icon, &t.high, &t.low, &rows);
            }
            "lists" => {
                let (lists, cals) = (names("list_names"), names("calendar_names"));
                let named = |p: &str, v: &[String]| -> Vec<(String, String)> {
                    v.iter()
                        .enumerate()
                        .map(|(i, n)| (format!("{p}.demo{i}"), n.clone()))
                        .collect()
                };
                let mut c = self.choice.borrow_mut();
                c.known = crate::ha::hub::Entities {
                    todo: named("todo", &lists),
                    calendar: named("calendar", &cals),
                };
                c.calendars = vec!["calendar.demo0".into()];
                drop(c);
                self.render_choices();
            }
            _ => {}
        }
    }

    /// `--state widget*`: today's dentist and dinner, a reminder, tomorrow's holiday and car
    /// service; the shopping list; the week's weather; no card, a timer, or a timer and a card
    /// from Home Assistant.
    fn show_demo_widget(&self, d: &Demo, l: &Locale) {
        if d.widget.is_none() {
            return;
        }
        let midnight = DEMO_NOW as i64 - DEMO_NOW as i64 % 86400;
        let mut desk = self.desk.borrow_mut();
        let mut events = demo_events(l);
        let ev = |start: i64, title: &str| Upcoming {
            start,
            end: start + 3600,
            all_day: false,
            title: title.into(),
            calendar: "calendar.demo0".into(),
        };
        events.push(ev(midnight + 19 * 3600 + 1800, l.sample("event_dinner")));
        events.push(ev(midnight + 86400 + 9 * 3600, l.sample("event_car")));
        desk.events = events;
        desk.upcoming = vec![(midnight + 18 * 3600, l.sample("reminder_text").to_string())];
        let items: Vec<(String, String)> = l
            .sample("shop_items")
            .split('|')
            .enumerate()
            .map(|(i, t)| (i.to_string(), t.to_string()))
            .collect();
        desk.shopping = Some(vec![ShopList {
            entity: "todo.groceries".into(),
            name: l
                .sample("list_names")
                .split('|')
                .next()
                .unwrap_or("")
                .into(),
            items,
        }]);
        if d.widget == Some(WidgetKind::Quotes) {
            self.widget_data.borrow_mut().quotes = demo_quotes();
        }
        if d.widget == Some(WidgetKind::Notes) {
            let midnight = DEMO_NOW as i64 - DEMO_NOW as i64 % 86400;
            *self.board.borrow_mut() = l
                .sample("notes_board")
                .split('|')
                .enumerate()
                .map(|(i, t)| brain_link::Note {
                    id: i as i64 + 1,
                    text: t.into(),
                    created: midnight - (3 - i as i64) * 86400 + 9 * 3600,
                })
                .collect();
        }
        if matches!(
            d.widget,
            Some(WidgetKind::Sensors | WidgetKind::Check | WidgetKind::Playing | WidgetKind::Home)
        ) {
            let (data, curves) = demo_ha(l);
            *self.ha_widgets.borrow_mut() = data;
            *self.ha_curves.borrow_mut() = curves;
            self.widget_on.borrow_mut().push(WidgetKind::Home.into());
        }
        if d.widget == Some(WidgetKind::Cities) {
            let (choices, weather) = demo_cities();
            *self.widget_cities.borrow_mut() = Lists::one(choices);
            *self.city_weather.borrow_mut() = weather;
        }
        desk.timers.truncate(d.widget_cards.min(1));
        // The next alarm would be a card too: not in these.
        desk.alarms.clear();
        if d.widget_cards > 1 {
            desk.ha_cards.apply(
                crate::ha::events::CardEvent::Show(crate::ha::events::HaCard {
                    id: Some("washing".into()),
                    title: Some(l.sample("ha_card_title_sample").into()),
                    text: l.sample("ha_card_text").into(),
                    icon: Some("mdi:washing-machine".into()),
                    seconds: None,
                    pose: None,
                    quiet: false,
                }),
                Instant::now(),
            );
        }
        drop(desk);
        if d.widget == Some(WidgetKind::Notes) {
            self.refresh_notes();
        }
        if !self.ha_widgets.borrow().sensors.is_empty() {
            self.apply_ha_widgets();
        }
        // The afternoon (or the evening) hour by hour, from the hour going on (14:00), and the
        // day's sun.
        let now = self.now() as i64;
        let hour = now - now % 3600;
        *self.weather.borrow_mut() = Some(
            Weather::sample_week(DEMO_DATE)
                .with_sample_hours(hour)
                .with_sample_sun(DEMO_NOW as i64 / 86400, now),
        );
    }

    /// The radio's sample: the favourites, the first on air with a title (as the music too).
    fn show_demo_radio(&self, d: &Demo, l: &Locale) {
        if d.radio == 0 {
            return;
        }
        let mut r = self.radio.borrow_mut();
        r.favourites = samples::radio_favourites(l);
        let mut st = samples::radio_status(l);
        if d.radio_long {
            samples::lengthen(&mut r.favourites);
            st.station = r.favourites[0].clone();
        }
        r.favourites.truncate(d.radio_count.unwrap_or(usize::MAX));
        if d.radio == 1 {
            r.last = Some(st.station.clone());
            self.desk.borrow_mut().music = Some(MusicView {
                title: st.title.clone(),
                artist: st.artist.clone(),
                album: String::new(),
                source: format!("{} · {}", l.text("radio"), st.station.name),
            });
            r.status = Some(st);
        }
        drop(r);
        self.screen.set_music(self.desk.borrow().music.as_ref());
        self.refresh_radio();
    }

    /// The Stations page on the jazz chip, its list come.
    fn demo_stations(&self, l: &Locale) {
        self.radio_stations_opened();
        let now = Instant::now();
        let request = {
            let mut r = self.radio.borrow_mut();
            let list = r.list.as_mut().expect("made at the page's open");
            let jazz = list
                .cats
                .iter()
                .position(|c| *c == super::super::radio_view::Cat::Genre("jazz"))
                .unwrap_or(0);
            match list.choose(jazz, now) {
                Some(crate::radio::Command::Search { request, .. }) => request,
                _ => 0,
            }
        };
        self.on_radio_event(crate::radio::Event::List {
            request,
            query: crate::radio::Query::Tag("jazz".into()),
            result: Ok(samples::radio_list(l)),
        });
    }

    pub(super) fn show_demo(&self, d: Demo) {
        self.audio_down.set(d.audio_down);
        let l = self.locale.borrow().clone();
        if let Some(shown) = d.intercom {
            let v = crate::intercom::View {
                shown,
                name: l.sample("intercom_room").into(),
            };
            let w = super::super::IntercomWindow::of(&v, &l);
            self.screen.set_intercom(Some(&w));
        }
        let w = |k: &str| l.text(k).to_string();
        self.screen.set_clock(if d.night {
            "23:48"
        } else if d.evening {
            "19:10"
        } else {
            "14:25"
        });
        self.screen.set_date(&l.date(2, 3, 10));
        // Home Assistant unreachable: no weather either.
        self.screen.set_weather(
            (d.phase != Phase::Offline)
                .then(|| ("partlycloudy", l.text("weather_partlycloudy"), "14°")),
        );
        self.screen.set_heard(l.sample("heard"));
        // While thinking the answer is not in yet, unless the demo is about the written answer
        // coming before its voice.
        if d.phase != Phase::Thinking || d.answer_early {
            self.screen.set_answer(l.sample("answer"));
        } else {
            self.screen.set_answer("");
        }
        let demo_wave: Vec<f32> = (0..72)
            .map(|i| {
                let k = (i as f32 - 35.5).abs() / 36.0;
                let a = match d.phase {
                    Phase::Listening => 0.55,
                    Phase::Speaking => 0.8,
                    Phase::Thinking => 0.15,
                    _ => 0.0,
                };
                a * (1.0 - k).powf(1.5) * (0.6 + 0.4 * ((i as f32) * 0.9).sin().abs())
            })
            .collect();
        self.screen.set_wave(&demo_wave);
        let timer = |id: &str, name: &str, left: &str, fraction: f32, paused: bool| TimerView {
            id: id.into(),
            name: name.into(),
            left: left.into(),
            fraction,
            paused,
            due_unix: DEMO_NOW + 462.0,
        };
        let eggs = l.sample("timer_name").to_string();
        {
            let mut desk = self.desk.borrow_mut();
            desk.timers = vec![timer("a", &eggs, "07:42", 0.77, false)];
            if matches!(d.page, "timers" | "altro") {
                desk.timers.push(timer("b", "Pasta", "11:05", 0.55, true));
            }
            desk.alarms = vec![
                Alarm {
                    id: 1,
                    hour: 7,
                    minute: 0,
                    days: crate::alarms::WEEKDAYS,
                    on: true,
                    rung_minute: 0,
                },
                Alarm {
                    id: 2,
                    hour: 9,
                    minute: 30,
                    days: crate::alarms::WEEKEND,
                    on: false,
                    rung_minute: 0,
                },
            ];
            desk.ringing = vec![(eggs.clone(), "timer".into())];
            desk.ringing_since = Some(Instant::now() - Duration::from_secs(12));
            if d.cards {
                desk.music = Some(MusicView {
                    title: "Clair de lune".into(),
                    artist: "Claude Debussy".into(),
                    album: "Suite bergamasque".into(),
                    source: "AirPlay".into(),
                });
            }
            if d.page == "music" {
                // A still of the spectrum: a song's bass, a voice, the cymbals.
                const BANDS: [f32; 16] = [
                    0.62, 0.70, 0.86, 0.95, 0.74, 0.58, 0.66, 0.80, 0.52, 0.47, 0.55, 0.40, 0.33,
                    0.26, 0.20, 0.12,
                ];
                const PEAKS: [f32; 16] = [
                    0.72, 0.80, 0.93, 1.0, 0.84, 0.66, 0.74, 0.93, 0.60, 0.57, 0.62, 0.50, 0.40,
                    0.33, 0.27, 0.20,
                ];
                self.screen.set_music_spectrum(&BANDS, &PEAKS);
                let design = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/design");
                if d.music_wide {
                    self.screen
                        .set_music_cover(load_cover(&design.join("cover-sample-wide.png")), false);
                }
                let layout = if d.music_layout > 0 {
                    d.music_layout
                } else {
                    2
                };
                self.screen.set_music_layout(layout);
                desk.music = Some(MusicView {
                    title: "Clair de lune".into(),
                    artist: "Claude Debussy".into(),
                    album: "Suite bergamasque".into(),
                    source: "AirPlay · iPhone".into(),
                });
            }
        }
        {
            // Yesterday evening, then today.
            let t = DEMO_NOW as i64 - SESSION_DEMO;
            let mut h = self.history.borrow_mut();
            h.push(t, BRAIN, l.sample("chat_q1"), l.sample("chat_a1"));
            h.push(
                t + SESSION_DEMO - 600,
                BRAIN,
                l.sample("heard"),
                l.sample("answer"),
            );
            h.push(
                t + SESSION_DEMO - 540,
                BRAIN,
                l.sample("chat_q2"),
                l.sample("chat_a2"),
            );
        }
        self.screen.set_music(self.desk.borrow().music.as_ref());
        self.show_demo_v02(&d, &l);
        self.show_demo_board(d.board);
        self.show_demo_widget(&d, &l);
        if d.conversation_mode {
            self.screen.set_conversation_mode(true);
        }
        if d.panel > 0 {
            self.demo_panel(d.panel == 2);
            if d.panel == 3 {
                self.panel.borrow_mut().blocked = true;
                self.refresh_home();
            }
            if d.panel >= 4 {
                self.demo_remote(d.panel);
            }
        }
        if !d.room_lock.is_empty() {
            self.demo_room_lock(d.room_lock);
        }
        if let Some((w, h)) = d.mirror {
            let info = MirrorInfo {
                source: l.sample("mirror_source").to_string(),
                width: w,
                height: h,
            };
            self.screen.set_mirror(true, &info.source, w, h);
            self.screen
                .set_mirror_frame(super::super::mirror::placeholder(w, h));
            self.screen.set_face(self.face());
            self.screen.set_mirror_freeze(d.mirror_at.unwrap_or(-1.0));
            // The bar over a landscape sender as it is in its first seconds; the tablet clean.
            self.screen.set_mirror_chrome(w == 1280);
            self.desk.borrow_mut().mirror = Some(info);
        }
        if d.control {
            let st = crate::ui::control::ControlState {
                wifi: Some("Home".into()),
                bluetooth: None,
                airplay: Some(if d.cards {
                    "iPhone".into()
                } else {
                    String::new()
                }),
                airplay_audio_only: false,
                mic_on: !d.mic_switch_off,
                mic_switch_off: d.mic_switch_off,
                night_now: false,
                night_from: "23:00".into(),
                dnd: d.dnd.then(|| "07:00".into()),
                ha: Some(true),
                camera: Some(crate::ui::control::Camera::Ready),
            };
            let tiles = crate::ui::control::tiles(&st, &w);
            self.screen
                .set_control(true, &tiles, 62, true, &w("cc_auto"));
        }
        self.screen.set_setup(
            &w("wifi_named").replace("{ssid}", "Home"),
            &w("setup_ha").replace("{host}", "ha.example.org"),
        );
        // A real code of the link, to a sample address (screenshots, docs).
        let sample = crate::ha::link::authorize_url(
            "http://ha.example.org:8123",
            "http://192.0.2.20:8124/",
            "0123456789abcdef0123456789abcdef",
        );
        self.screen.set_setup_link(qr_image(&sample), "", false);
        self.show_demo_radio(&d, &l);
        if let Some((rooms, last)) = d.intercom_home {
            *self.intercom.borrow_mut() = samples::intercom_home(&l, rooms, last);
        }
        if d.sounds {
            {
                let mut s = self.sounds.borrow_mut();
                s.status = samples::sounds_status(true);
                s.order = super::super::sounds_view::PadOrder::fresh(&s.status);
            }
            self.refresh_sounds();
        }
        self.screen.set_more_at_end(d.more_end);
        self.screen.set_settings_at_end(d.settings_end);
        if d.no_suspend {
            self.screen.set_suspend_shown(false);
        }
        self.refresh_desk();
        // The widget on the demo's page (as if swiped there).
        if let Some(kind) = d.widget {
            for _ in 0..WidgetKind::ALL.len() {
                if self.widget.borrow().kind() == Some(kind) {
                    break;
                }
                let shown = self.widget.borrow_mut().swipe(1, Instant::now());
                if let Some(s) = shown {
                    self.show_widget(&s);
                }
            }
        }
        if d.cards {
            let msgs = vec![(
                l.sample("message_title").to_string(),
                l.sample("message_text").to_string(),
            )];
            let timers = self.desk.borrow().timers.clone();
            let m = self.desk.borrow().music.clone().unwrap_or_default();
            let of = |i: usize, n: usize| {
                w("of")
                    .replace("{i}", &i.to_string())
                    .replace("{n}", &n.to_string())
            };
            let more = |n: usize| w("more_timers").replace("{n}", &n.to_string());
            let cw = CardWords {
                of: &of,
                more_timers: &more,
                paused: l.text("paused"),
            };
            let name = &self.character.name;
            // house-done-card(s): the "done" card first in the band, after its pop-up.
            let done = (d.house == 1 && d.house_card_only).then(|| {
                if d.later {
                    let (name, when) = later_sample(&l);
                    return (name, when, true);
                }
                let first = if d.house_group {
                    // The first of the sample lights, in the screen's language.
                    let lights = l.sample("house_lights");
                    let first_light = lights.split(", ").next().unwrap_or(lights);
                    l.text("house_and_more")
                        .replace("{name}", first_light)
                        .replace("{n}", "3")
                } else {
                    l.sample("house_light").to_string()
                };
                (first, l.text("house_state_off").to_string(), true)
            });
            // A command for later that did not run.
            let missed: Vec<(String, String)> = (d.later && d.house == 0)
                .then(|| {
                    let now = DEMO_NOW as i64;
                    // Yesterday at eight: the longest of the words for a day.
                    let eight = now - now % 86_400 - 16 * 3600;
                    (
                        l.sample("later_blind").to_string(),
                        later::not_run(&l, eight, false, now),
                    )
                })
                .into_iter()
                .collect();
            let alive = Alive {
                done,
                setup: d.setup_card.then(|| {
                    (
                        word(&l, "setup_card_complete_title", name),
                        word(&l, "setup_card_complete_text", name),
                    )
                }),
                messages: if missed.is_empty() { &msgs } else { &missed },
                timers: &timers,
                music: Some((
                    m.title.clone(),
                    format!("{} · {}", m.artist, m.source),
                    true,
                )),
                // The band full (four cards): the next alarm too.
                alarm: ((d.dnd && d.mic_switch_off) || d.cards_n.is_some()).then(|| {
                    (
                        l.text("next_alarm").replace("{when}", "07:00"),
                        l.text("weekdays").to_string(),
                    )
                }),
                ..Default::default()
            };
            let mut shown = cards::pick_n(&alive, &cw, self.max_cards());
            if let Some(n) = d.cards_n {
                shown.truncate(n);
            }
            self.screen.set_cards(&shown);
            // The widget in the slots these cards leave (refresh_home is skipped for them).
            *self.card_kinds.borrow_mut() = shown.iter().map(|c| c.kind).collect();
            self.refresh_widget();
        }
        if d.notice {
            {
                let mut desk = self.desk.borrow_mut();
                desk.reminders = vec![(
                    1,
                    l.text("reminder_title").to_string(),
                    l.sample("reminder_text").to_string(),
                )];
                desk.notice = Some(Notice {
                    id: 1,
                    since: Instant::now(),
                    when: "14:25".into(),
                    sounded: Instant::now(),
                });
            }
            self.refresh_notice();
        }
        if d.night {
            let mut desk = self.desk.borrow_mut();
            desk.night_now = true;
            desk.night_shown = true;
        }
        if d.night {
            self.screen.set_night(true, "07:00", true);
        }
        self.screen.set_still(true);
        if let Some((clip, _)) = d.frame {
            self.demo_clip(clip);
        }
        if d.starting {
            // The start-up screen: as `show` draws it while the loading animation plays.
            self.motion.borrow_mut().loading_until =
                Some(Instant::now() + Duration::from_secs(3600));
        }
        self.show(d.phase);
        if d.night {
            self.screen.set_night(true, "07:00", true);
        }
        if matches!(d.page, "memories" | "reminders" | "shopping" | "altro") {
            let n = 2.to_string();
            self.screen.set_memories(&MemoriesView {
                present: true,
                tile: l.text("tile_memories").replace("{n}", &n),
                tile_known: l.text("tile_memories").replace("{n}", &n),
                reminders_tile: l.text("tile_reminders").replace("{n}", "1"),
                status: format!(
                    "{} · {}",
                    l.text("brain_status")
                        .replace("{facts}", &n)
                        .replace("{model}", "gpt-5-mini"),
                    l.text("tidy_line")
                        .replace("{t}", "03:30")
                        .replace("{merged}", "2")
                        .replace("{updated}", "1")
                        .replace("{retired}", "1")
                ),
                sent: word(&l, "memories_sent", &self.character.name),
                more: more_line(&l, 1),
                facts: vec![
                    MemoryLine {
                        id: 2,
                        text: l.sample("memory_fact2").into(),
                        date: "4 nov".into(),
                        dim: false,
                    },
                    MemoryLine {
                        id: 1,
                        text: l.sample("memory_fact1").into(),
                        date: "2 nov".into(),
                        dim: true,
                    },
                ],
                confirm: vec![MemoryLine {
                    id: 3,
                    text: l.sample("memory_fact3").into(),
                    date: "13 nov".into(),
                    dim: false,
                }],
                jobs: if d.scheduled == "empty" {
                    Vec::new()
                } else {
                    vec![(
                        3,
                        format!("{} 18:00", w("today")),
                        l.sample("reminder_text").into(),
                    )]
                },
                events: if d.v02 == "events" {
                    event_rows(&demo_events(&l), &l, DEMO_NOW as i64)
                } else {
                    Vec::new()
                },
            });
            let items: Vec<(String, String, bool)> = l
                .sample("shop_items")
                .split('|')
                .enumerate()
                .map(|(i, t)| (i.to_string(), t.to_string(), false))
                .collect();
            self.screen.set_shopping(
                true,
                &items,
                &l.text("tile_shopping")
                    .replace("{n}", &items.len().to_string()),
            );
        }
        if !d.scheduled.is_empty() {
            let s = later::demo(&l, d.scheduled, DEMO_NOW as i64);
            let v = s.view(&l, &self.character.name, DEMO_NOW as i64);
            self.screen.set_later(&v);
            self.screen.set_scheduled_at_end(d.scheduled == "end");
        }
        if matches!(d.page, "poses" | "settings") {
            self.render_poses_demo();
        }
        if d.page == "ha" || d.page == "ha-pick" {
            use crate::ha::setup::{Level, Row};
            let row = |id: &str, level, what: &str, args: &[(&str, &str)], repair| Row {
                id: id.into(),
                level,
                key: format!("ha_{id}_{what}"),
                args: args
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
                repair,
            };
            let mut p = self.ha_page.borrow_mut();
            p.demo_configured = true;
            p.rows = vec![
                row("link", Level::Ok, "ok", &[], false),
                row(
                    "wyoming",
                    Level::Ok,
                    "ok",
                    &[("satellite", "assist_satellite.alfred")],
                    false,
                ),
                row("mcp", Level::Ok, "ok", &[("time", "14:02")], false),
                row("ai", Level::Ok, "ok", &[("ai", "OpenAI")], false),
                row(
                    "agent",
                    Level::Ok,
                    "ok",
                    &[("agent", "conversation.alfred"), ("ai", "OpenAI")],
                    false,
                ),
                row(
                    "pipeline",
                    Level::Ok,
                    "ok",
                    &[("stt", "OpenAI STT"), ("tts", "OpenAI TTS")],
                    false,
                ),
                row("satellite", Level::Warn, "changed_preferred", &[], true),
                row("vad", Level::Ok, "ok", &[], false),
                row("ai_task", Level::Skipped, "none", &[], false),
            ];
            // Three AIs, the speech-to-text and the voices Home Assistant has (sample data).
            let picks = |v: &[(&str, &str)]| -> Vec<crate::ha::setup::Pick> {
                v.iter()
                    .map(|(id, name)| crate::ha::setup::Pick {
                        id: id.to_string(),
                        name: name.to_string(),
                    })
                    .collect()
            };
            p.choices = crate::ha::setup::Choices {
                ai: picks(&[
                    ("gemini", "Google Gemini"),
                    ("openai", "OpenAI"),
                    ("claude", "Claude"),
                ]),
                stt: picks(&[
                    ("stt.google_ai_stt", "Google AI STT"),
                    ("stt.home_assistant_cloud", "Home Assistant Cloud"),
                    ("stt.openai_stt", "OpenAI STT"),
                ]),
                tts: picks(&[
                    ("tts.google_ai_tts", "Google AI TTS"),
                    ("tts.home_assistant_cloud", "Home Assistant Cloud"),
                    ("tts.openai_tts", "OpenAI TTS"),
                ]),
                voice: picks(&[
                    ("marin", "Marin"),
                    ("cedar", "Cedar"),
                    ("alloy", "Alloy"),
                    ("ash", "Ash"),
                    ("echo", "Echo"),
                    ("onyx", "Onyx"),
                ]),
                // Sample names: no list of an AI's is in the program.
                model: Some(Box::new(crate::ha::setup::model::Model {
                    now: "example-small".into(),
                    recommended: Some("example-large".into()),
                    offered: if d.pick == "model-free" {
                        Vec::new()
                    } else {
                        picks(&[
                            ("example-large", "Example Large"),
                            ("example-medium", "Example Medium"),
                            ("example-small", "Example Small"),
                            ("example-small-fast", "Example Small Fast"),
                            (
                                "example-long",
                                "Example with a long name, preview of December 2026",
                            ),
                        ])
                    },
                    ..Default::default()
                })),
                current: crate::ha::setup::Choice {
                    ai: "openai".into(),
                    stt: "stt.openai_stt".into(),
                    tts: "tts.openai_tts".into(),
                    voice: "cedar".into(),
                    ..Default::default()
                },
                ..Default::default()
            };
            if d.page == "ha-pick" {
                p.picking = d.pick.trim_end_matches("-free").into();
            }
            if d.ha == 6 {
                p.status = word(&l, "ha_failed_model", &self.character.name)
                    .replace("{error}", "model_not_supported");
            }
            if d.ha == 1 {
                p.busy = true;
                p.asked = true;
            }
            if d.ha == 2 {
                p.done = true;
                p.rows[6] = row("satellite", Level::Ok, "ok", &[], false);
            }
            if d.ha == 5 {
                self.show_restart(&Why::Room("Alfred Kitchen".into()));
                self.screen.set_restart_left(3, 0.5);
            }
            if matches!(d.ha, 3 | 4) {
                let old = [("address", "http://192.0.2.10:10701/mcp")];
                let what = if d.ha == 3 { "elsewhere" } else { "refused" };
                p.rows[2] = row("mcp", Level::Bad, what, &old, false);
                p.rows[6] = row("satellite", Level::Ok, "ok", &[], false);
                p.tried = d.ha == 4;
                if d.ha == 3 {
                    let old = [("address", "192.0.2.10")];
                    p.rows[1] = row("wyoming", Level::Bad, "elsewhere", &old, false);
                }
            }
            drop(p);
            self.render_ha();
            self.screen.set_ha_linked(true);
        }
        if d.page == "find-ha" {
            let rows = vec![
                ("Home".to_string(), "http://ha.example:8123".to_string()),
                (
                    l.sample("find_second").to_string(),
                    "http://192.0.2.20:8123".to_string(),
                ),
            ];
            match d.find {
                "found" => self.screen.set_find("found", &rows, ""),
                "https" => {
                    let mut rows = rows;
                    rows[1].1 = "https://192.0.2.20:8123".to_string();
                    let why = word(&l, "setup_https", &self.character.name);
                    self.screen.set_find("found", &rows, &why);
                }
                "saving" => {
                    self.screen.set_find("saving", &[], "");
                    self.show_restart(&Why::HomeAssistant);
                    self.screen.set_restart_left(3, 0.5);
                }
                "none" => self.screen.set_find(
                    "none",
                    &[],
                    &word(&l, "find_none_text", &self.character.name),
                ),
                _ => self.screen.set_find("searching", &[], ""),
            }
        }
        self.screen.set_page(d.page);
        match d.page {
            "trends" => {
                if d.widget == Some(WidgetKind::Sensors) {
                    self.screen.set_trends_kind("sensors");
                }
                self.refresh_trends()
            }
            "city" => self.refresh_city(),
            "notes" | "reminders" => self.refresh_notes(),
            "to-check" => self.refresh_to_check(),
            "intercom" => self.refresh_intercom_page(),
            "radio" => self.refresh_radio(),
            "stations" => self.demo_stations(&l),
            "sounds" => self.refresh_sounds(),
            _ => {}
        }
        if !d.dialog.is_empty() {
            self.screen.set_dialog(d.dialog);
        }
        if let Some(v) = d.volume {
            self.screen.set_volume(v, true);
        }
        // Settings → Info: a newer release out (sample hash).
        if d.page == "update" {
            let sha = "d4ede2782c0b31223b00e62a56b95c3620b20992f419a1ae8001bf075bafc61f";
            let repo = crate::update::DEFAULT_REPO;
            self.screen.set_update(&UpdateView {
                facts: l
                    .text("update_facts")
                    .replace("{v}", env!("CARGO_PKG_VERSION"))
                    .replace("{repo}", repo)
                    .replace("{when}", &l.text("update_today").replace("{t}", "14:25")),
                state: l.text("update_available").replace("{v}", "0.3.1"),
                notes: crate::update::notes_text(
                    "A small release: **the camera's colours** and two fixes.\n\n## New\n\n- The camera tuned for the S5KC505A: natural colours, brighter in a dim room.\n\n## Fixed\n\n- The swipe from the edge of the Home Assistant view works every time.\n- German: the last lines of the Memories page are no longer hidden.",
                ),
                sha: crate::update::sha_groups(sha),
                attention: true,
                install: l.text("update_install").replace("{v}", "0.3.1"),
                busy: false,
                question: l.text("update_question").replace("{v}", "0.3.1"),
                confirm: l.text("update_confirm").into(),
                steps: Vec::new(),
                progress: -1.0,
                prerelease: Some(false),
            });
        }
        // Back from the restart, held to its room: the check that the new version stays up.
        if d.page == UPDATING {
            let now = crate::update::Status {
                phase: "waiting".into(),
                version: "1.2.3".into(),
                left: 38,
                ..Default::default()
            };
            let (steps, progress) = self.update_steps(&l, Some(&now), &now.version);
            self.screen.set_update(&UpdateView {
                facts: l
                    .text("update_facts")
                    .replace("{v}", &now.version)
                    .replace("{repo}", crate::update::DEFAULT_REPO)
                    .replace("{when}", &l.text("update_today").replace("{t}", "14:25")),
                state: l.text("update_progress").replace("{v}", &now.version),
                busy: true,
                steps,
                progress,
                prerelease: Some(false),
                ..Default::default()
            });
            self.screen.set_update_held(true);
        }
        // Sample use for the Home Assistant page's row and the use page.
        if matches!(d.page, "ha" | "usage") {
            let mut u = crate::usage::Usage::default();
            let now = DEMO_NOW as i64;
            for k in 0..30i64 {
                let q = [3u32, 8, 12, 5, 0, 9, 14, 6, 11, 7][(k % 10) as usize];
                let day = crate::usage::local_day(now - k * 86_400);
                for _ in 0..q {
                    u.add(&day, 4.0, 6.0, "");
                }
            }
            let est = u.view(now, &crate::usage::Prices::default());
            if d.usage_precise {
                // The integration's numbers: a little under the estimate, to the tenth of a cent.
                let days: Vec<(u32, f64)> = est.days.iter().map(|&(n, c)| (n, c * 0.83)).collect();
                *self.usage_precise.borrow_mut() = Some(crate::usage::Precise {
                    today_cost: days.last().map_or(0.0, |d| d.1),
                    month_cost: est.month_cost * 0.83,
                    requests: Some(est.today.questions as u64 * 2),
                    tokens: Some(est.today.questions as u64 * 3_150),
                    days,
                });
            }
            self.show_usage(&est);
        }
        if d.page == "what" {
            self.refresh_what();
        }
        if d.dnd {
            self.screen.set_dnd(
                true,
                &format!("{} · {}", w("dnd"), w("cc_until").replace("{t}", "07:00")),
            );
        }
        if d.mic_switch_off {
            self.screen.set_mic_off(true, &w("mic_off_line"));
        }
        // In the frames of the cord before the pull the lamp is still as it was; from it, its light
        // is at that frame's step.
        let pull = self.character.lamp.as_ref().map_or(0, |l| l.pull);
        let step = match d.frame {
            Some((anim::CORD, i)) => Some(i.checked_sub(pull)),
            _ => None,
        };
        let before = step == Some(None);
        self.motion.borrow_mut().seq.hold_lamp(step.flatten());
        self.light_lamp(d.mic_switch_off != before);
        if let Some(on) = d.mic_hud {
            self.screen
                .set_mic_hud(true, on, &w(if on { "mic_hud_on" } else { "mic_hud_off" }));
        }
        match d.house {
            1 => {
                let word = |k: &str| {
                    let x = l.text(k);
                    (x != k).then(|| x.to_string())
                };
                // One light, or (house-done-group) four switched off by one sentence.
                let names: Vec<String> = if d.house_from_ask {
                    vec![l.sample("house_blind").to_string()]
                } else if d.house_group {
                    l.sample("house_lights")
                        .split(", ")
                        .map(str::to_string)
                        .collect()
                } else {
                    vec![l.sample("house_light").to_string()]
                };
                let mut cards = house::HouseCards::default();
                let t0 = Instant::now();
                if d.later {
                    let (name, when) = later_sample(&l);
                    cards.scheduled(String::new(), format!("{name}: {when}"), false, t0);
                }
                for (i, n) in names.iter().enumerate().filter(|_| !d.later) {
                    let line = if d.house_from_ask {
                        house::done_line(n, Some("closed"), "close_cover", &word)
                    } else {
                        house::done_line(n, Some("off"), "turn_off", &word)
                    };
                    cards.changed(i as i64, line, true, t0);
                }
                let card = cards.done.expect("a card");
                let (line, name, state) =
                    card.texts(l.text("house_and_more"), l.text("house_others"));
                self.screen.set_done(true, &line, true);
                self.screen.set_done_later(d.later);
                self.screen.set_done_parts(&name, &state);
                self.screen.set_done_popup(!d.house_card_only, 0.62);
                self.screen.set_done_from_ask(d.house_from_ask);
            }
            2 => {
                let question = match d.room_lock {
                    "" => "house_question",
                    _ => "house_pin_question",
                };
                self.screen.set_ask(true, l.sample(question), "", 0.62);
                self.screen
                    .set_ask_working(d.house_pending, l.sample("house_blind"), false);
            }
            _ => {}
        }
    }
}

/// The sample command for later of the "done" card: its name, and when it runs.
fn later_sample(l: &Locale) -> (String, String) {
    let now = DEMO_NOW as i64;
    let eight = now - now % 86_400 + 86_400 + 8 * 3600;
    (
        l.sample("later_blind").to_string(),
        later::when_line(l, eight, "weekdays", now),
    )
}
