// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The UI thread's side of the body: character and language on the screen, the commands of
//! the core applied to it, the clock.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use character::{Animation, Character, Crop, Rgb, State};
use locale::Locale;
use slint::{Color, Image, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode};

use super::anim::{self, Clip, Mode, Playhead, Sequencer, Show, Timing};
use super::backlight::{Awake, Backlight, Fade, Levels, WakeSource};
use super::cards::{self, Alive, CardWords};
use super::house::{self, Dnd, HouseCards};
use super::lamp::{Hand, LampArt};
use super::later::{self, Scheduled};
use super::light::{Auto, Curve};
use super::lists::{self, Choice, ShopList};
use super::next;
use super::restart::{Countdown, RESTART_IN, RestartView, Why};
use super::stage;
use super::widgets::{self, Band, Kind as WidgetKind, Lists, Page as WidgetPage};
use super::{
    AlarmLineView, MemoriesView, MemoryLine, MusicView, Screen, SettingsView, TimerLineView,
    UpdateView, VolumeMoreView,
};
use crate::alarms::{Alarm, Manner};
use crate::brain_link::{self, BrainLink, BrainMsg, Upcoming};
use crate::core::{AlarmSound, CoreEvent, MirrorInfo, Phase, UiCommand, UiEvent};
use crate::ha::hub::{HubCmd, HubMsg};
use crate::ha::weather::Weather;
use crate::history::History;
use crate::settings::{
    CONVERSATION_MAX_DEFAULT, CONVERSATION_MAX_MAX, CONVERSATION_MAX_MIN, ListenSound, Settings,
    WakeSensitivity,
};
use crate::settings_model::{self as model, Change};

mod agenda_ui;
mod board_ui;
mod brain_ui;
mod camera_ui;
mod control_ui;
mod demo;
mod demo_data;
mod demo_show;
mod desk_ui;
mod dnd_ui;
mod figure;
mod ha_ui;
mod home_ui;
mod house_camera_ui;
mod hub_ui;
mod intercom_ui;
mod later_ui;
mod light_ui;
mod lists_ui;
mod mirror_ui;
mod panel_ui;
mod player_ui;
mod poses_ui;
mod radio_ui;
mod recipe_ui;
mod remote_ui;
mod room_lock_ui;
pub mod samples;
mod settings_ui;
mod setup_ui;
mod sounds_ui;
mod sunrise_ui;
mod update_ui;
mod wire;
pub use brain_ui::{NOTICE_SNOOZE_MIN, UNDO};
pub use camera_ui::{CAMERA_IDLE, COUNTDOWN, SHOT_SHOWN};
pub use control_ui::{NIGHT_ALARM_MINUTES, is_night};
use demo::SESSION_DEMO;
use demo::{DEMO_DATE, DEMO_EVENING, DEMO_NOW};
use demo_data::{
    demo_agenda, demo_cities, demo_events, demo_ha, demo_quotes, later_sample, radio_sample,
};
pub(crate) use figure::BAR_ANSWER;
use figure::{
    BOW, Motion, NIGHT_CLIPS, PosePictures, PoseView, SATISFIED_FOR, character_state, lazy_clip,
    view,
};
pub use figure::{NIGHT_DIM, set_character, set_mouth};
use home_ui::Notice;
use home_ui::event_rows;
pub(crate) use home_ui::short_date;
pub use home_ui::{
    ANSWER_CARD, NOTICE_AGAIN, NOTICE_AGAIN_FOR, NOTICE_AGAIN_LATER, NOTICE_BRIGHT, PAGE_IDLE,
};
use later_ui::scheduled_tile;
pub(super) use light_ui::give_back_memory;
pub use lists_ui::SHOP_UNDO;
use mirror_ui::load_cover;
pub use mirror_ui::{MIRROR_CHROME, MIRROR_NO_FRAME, music_view};
pub use settings_ui::set_language;
use update_ui::{UPDATE_WATCH, UPDATING};

use crate::timers::{TimerView, now_unix};
use brain_ui::more_line;
pub use demo::{DEMO_STATES, Demo};
pub use figure::load_pose;
use figure::{Look, card_look_of, load_lamp, load_prop, pose_animation};
use home_ui::widget_words;
use serde_json::json;
use setup_ui::{config_page, manual_levels, qr_image, wifi_ssid};
pub use setup_ui::{find_view, parse_wifi_level, welcome_title};

fn color(c: Rgb) -> Color {
    Color::from_rgb_u8(c.0, c.1, c.2)
}

/// How far (per channel) a pose's background may be from the character's and still count as it.
pub const PLATE_TOLERANCE: u8 = 6;

/// A word of the locale with `{name}` filled in.
fn word(t: &Locale, key: &str, name: &str) -> String {
    t.text(key).replace("{name}", name)
}

/// The body's words of a language (locales/<code>.toml).
pub fn set_body_text<S: Screen>(app: &S, t: &Locale, name: &str) {
    app.set_words(&|k| word(t, k, name));
    app.set_phrase_starting(t.text("starting"));
    // Monday first, one letter (L M M G V S D).
    let letters: Vec<String> = (1..=7)
        .map(|i| {
            t.days[i % 7]
                .chars()
                .next()
                .map_or(String::new(), |c| c.to_uppercase().collect())
        })
        .collect();
    app.set_day_letters(&letters);
}

/// Local time as (day of week 0 = Sunday, day, month 0-11, hour, minute).
pub fn local_now() -> (usize, i32, usize, i32, i32) {
    // SAFETY: time(NULL) and localtime_r only write into the struct we pass.
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        (
            tm.tm_wday as usize,
            tm.tm_mday,
            tm.tm_mon as usize,
            tm.tm_hour,
            tm.tm_min,
        )
    }
}

/// The screen as it is, upright, as PNG. It runs in the screen's loop: a panic in the renderer is an
/// error like the others, never the end of the process.
pub fn save_png<S: Screen>(app: &S, path: &Path) -> Result<(), String> {
    let snapshot = std::panic::AssertUnwindSafe(|| app.window().take_snapshot());
    let buf = std::panic::catch_unwind(snapshot)
        .map_err(|_| "take_snapshot: the renderer panicked".to_string())?
        .map_err(|e| format!("take_snapshot: {e}"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), buf.width(), buf.height());
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| format!("png: {e}"))?;
    w.write_image_data(buf.as_bytes())
        .map_err(|e| format!("png: {e}"))?;
    log::info!(event = "screenshot", path = path.to_string_lossy().as_ref(); "screenshot {}", path.display());
    Ok(())
}

/// How long the volume HUD stays after the last key.
pub const VOLUME_BAR: Duration = Duration::from_secs(2);
/// How long the card of the microphone's switch stays.
pub const MIC_CARD: Duration = Duration::from_millis(2500);
/// The camera thread's answer: the photo, small enough for the screen, or why not.
type PhotoRx = std::sync::mpsc::Receiver<Result<SharedPixelBuffer<Rgba8Pixel>, String>>;
/// The gallery's thumbnails, from their thread.
type ThumbsRx = std::sync::mpsc::Receiver<Vec<SharedPixelBuffer<Rgba8Pixel>>>;

/// Backlight, awake period and animations (config `[screen]`).
#[derive(Debug, Clone)]
pub struct ScreenOptions {
    /// `screen.backlight`: "" = none (the level is only logged).
    pub backlight: String,
    pub levels: Levels,
    /// Night mode: the levels never go above these (the bedside clock, and while awake).
    pub night_levels: Levels,
    /// Automatic brightness from the light sensor (light.rs): its curve; None = fixed levels.
    pub auto: Option<Curve>,
    pub awake_seconds: f32,
    pub animations: bool,
    pub loading_seconds: f32,
}

impl Default for ScreenOptions {
    fn default() -> Self {
        ScreenOptions {
            backlight: String::new(),
            levels: Levels {
                idle: 600,
                active: 4095,
            },
            night_levels: Levels {
                idle: 40,
                active: 400,
            },
            auto: None,
            awake_seconds: 16.0,
            animations: true,
            loading_seconds: 30.0,
        }
    }
}

pub struct UiOptions {
    pub locales: PathBuf,
    pub language: String,
    /// Simulator: the sample weather is shown while Home Assistant gives none.
    pub sample_weather: bool,
    pub demo: Option<Demo>,
    pub screen: ScreenOptions,
    /// Where the conversations and the settings are kept (None: nowhere, as in `--state`).
    pub state_dir: Option<PathBuf>,
    /// A Home Assistant token is configured (else the setup page, at the first start).
    pub ha_linked: bool,
    /// Home Assistant's host, for the setup page.
    pub ha_host: Option<String>,
    /// Show the setup page at start when not linked (the device, not the simulator); the
    /// first-start pages too.
    pub setup_at_start: bool,
    /// Settings → Advanced → Suspend is offered (suspend.rs, `available`; always in the simulator).
    pub can_suspend: bool,
    /// What the first start still has to ask (the language, Home Assistant's address).
    pub first_start: crate::settings::FirstStart,
    /// The QR-code link of the setup page (None: no Home Assistant address, or `--state`). Its
    /// words are filled in when the page opens.
    pub link: Option<crate::ha::link::LinkSetup>,
    /// Updates (Settings → Info): where from; None: no checking (`--state`, the simulator, tests).
    pub update: Option<crate::update::UpdateCfg>,
    /// The browser panel's socket and port (None: no socket: `--state`, tests).
    pub panel: Option<crate::panel::PanelCfg>,
    /// `[radio] enabled`: off, no Radio page in the widget's turn nor in Widgets, the radio's
    /// pages are never shown and the panel's radio requests are refused.
    pub radio: bool,
    /// `[sounds] enabled`: off, the background sounds are never offered (every command is
    /// refused with `Refusal::Disabled`).
    pub sounds: bool,
    /// `[sendspin] enabled`: Music Assistant's player until its switch is touched.
    pub music_assistant: bool,
    /// The brain's socket ([`brain_link::socket_path`]; never opened by `--state`).
    pub brain: PathBuf,
}

/// Something removed by touch, kept for [`UNDO`] before it is really gone.
#[derive(Debug, Clone)]
enum Undo {
    Timer(String),
    Alarm(u32),
    /// A note of the board (the brain's id).
    Note(i64),
    /// The recipe that was open, where it was.
    Recipe(Box<super::recipe::Reading>),
    /// Alarms quieted by voice, already: "Undo" makes them ring again.
    Quiet(crate::alarms::Undo),
}

/// What the desk shows besides the core's phase.
#[derive(Default)]
struct Desk {
    /// (name, kind) of what rings.
    ringing: Vec<(String, String)>,
    ringing_since: Option<Instant>,
    timers: Vec<TimerView>,
    alarms: Vec<Alarm>,
    /// Those that rang and ring again.
    snoozed: Vec<crate::timers::Snoozed>,
    /// The station of the alarm that rings.
    wakes_with: Option<crate::core::WakesWith>,
    undo: Option<Undo>,
    /// The sentence heard in the conversation going on, and the answer.
    heard: String,
    answer: String,
    last_answer: Option<(String, Instant)>,
    /// When a page was last touched (a page left alone goes home).
    touched: Option<Instant>,
    night: (bool, u32, u32),
    /// Night mode is on now (the schedule).
    night_now: bool,
    /// The night layout is on screen (the dimmed pose with it).
    night_shown: bool,
    music: Option<MusicView>,
    /// Reminder cards from home-companion-brain (id, title, text), oldest first; the first is on the home.
    reminders: Vec<(i64, String, String)>,
    /// Those of `reminders` that another room asked to show, with the key its answer goes by.
    far_reminders: Vec<(i64, String)>,
    /// The due reminder shown full screen (one of `reminders`), until OK or "in 10 min"
    /// (sounding again every NOTICE_AGAIN).
    notice: Option<Notice>,
    /// The "Ricordi" page as last received.
    memories: MemoriesView,
    /// The shopping list's open items (uid, text); None = not configured or not received yet.
    shopping: Option<Vec<ShopList>>,
    /// Calendar events from the brain (`BrainMsg::Upcoming`), soonest first.
    events: Vec<Upcoming>,
    /// Cards sent by Home Assistant (`home_companion_card`), and the missed alarms'
    /// ([`MISSED_ALARM`]).
    ha_cards: cards::HaCards,
    /// home-companion-brain's reminders still to come (due, seconds since the epoch; text), soonest first.
    upcoming: Vec<(i64, String)>,
    /// The core's tiles of the control center (UiCommand::Control).
    control_airplay: Option<Option<String>>,
    airplay_audio_only: bool,
    mic_on: bool,
    /// The device's switch is on mute.
    mic_switch_off: bool,
    /// The control center's Notte: night now (true) or day now (false) against the schedule,
    /// until the schedule itself comes to the same.
    night_override: Option<bool>,
    /// The control center's brightness by hand, in percent (None: automatic).
    brightness_manual: Option<u8>,
    music_paused: bool,
    /// A phone or a tablet mirrors its screen (UiCommand::Mirror), and the page it opened over.
    mirror: Option<MirrorInfo>,
    mirror_back: String,
    /// The first setup is done: the home's card that opens Home Assistant (closed with its X).
    setup_ready: bool,
}

/// The UI controller (UI thread only).
pub struct Ui<S: Screen> {
    pub screen: S,
    /// AirPlay screen mirroring: the video socket's client while a sender mirrors.
    mirror: RefCell<Option<super::mirror_video::Mirror>>,
    /// The sender's picture's aspect ratio: UxPlay reports it before mirroring starts.
    mirror_aspect: Cell<Option<f32>>,
    character: Rc<Character>,
    opts: UiOptions,
    locale: RefCell<Locale>,
    poses: RefCell<HashMap<State, Image>>,
    /// The character at night (its sleeping pose, or idle dimmed).
    night_pose: RefCell<Option<Image>>,
    /// The memory of the start-up animation given back once (give_back_memory).
    trimmed: Cell<bool>,
    /// The core knows a reminder is full screen (UiEvent::Notice, for the stop word).
    notice_told: Cell<bool>,
    /// The audio did not start (crate::audio_down): home says so instead of the offline card.
    audio_down: Cell<bool>,
    view: Cell<Phase>,
    core: Sender<CoreEvent>,
    motion: RefCell<Motion>,
    /// Runs while the character moves (one tick per frame at the animations' fps).
    frame_timer: Timer,
    /// Hides the volume HUD.
    volume_timer: Timer,
    wifi_timer: Timer,
    mic_timer: Timer,
    /// Hides the controls over a mirrored screen that fills the panel.
    mirror_timer: Timer,
    /// Ends the undo chip.
    undo_timer: Timer,
    /// The backlight's fade, and its 25 Hz steps while it runs.
    fade: Cell<Option<Fade>>,
    fade_timer: Timer,
    /// Automatic brightness (None: the configured levels).
    auto: RefCell<Option<Auto>>,
    lux_seq: Cell<u32>,
    /// The percentage on the HUD.
    volume: Cell<u8>,
    /// Settings → Volume: his voice in steps from it, what it is held under at night (0: nothing),
    /// and whether the volume keys took that away until morning.
    voice_offset: Cell<i8>,
    night_cap: Cell<u8>,
    /// Settings → Language and voice → Memory.
    memory: Cell<bool>,
    cap_lifted: Cell<bool>,
    /// The next alarm as Home Assistant is told of it, again at every connection.
    next_alarm: RefCell<Option<serde_json::Value>>,
    /// The places the home's cards take.
    cards_slots: Cell<usize>,
    /// The weather from Home Assistant (None = no real data: the box is hidden).
    weather: RefCell<Option<Weather>>,
    desk: RefCell<Desk>,
    history: RefCell<History>,
    settings: Option<Settings>,
    /// Linked to Home Assistant (a token of either kind); starts as `opts.ha_linked`.
    ha_linked: Cell<bool>,
    /// What is drawn in the poses without frames (stage.rs).
    figures: RefCell<HashMap<State, Option<Rc<stage::Figure>>>>,
    presence: RefCell<crate::ha::presence::Presence>,
    /// The core's phase; `view` is the one shown (not `Offline` when only Home Assistant's side
    /// of the satellite is missing: ha_ui.rs).
    phase: Cell<Phase>,
    /// The hub's connection to Home Assistant: up since.
    hub_up: Cell<Option<Instant>>,
    link_state: Cell<ha_ui::Link>,
    /// The camera (camera.rs): there is one, a photo is being taken (its result comes here),
    /// and the timer that hides the preview.
    camera: bool,
    photo_rx: RefCell<Option<PhotoRx>>,
    photo_timer: Timer,
    /// The camera page: the live picture, its timer (frames, the countdown, the cover), the
    /// last frame shown, when the countdown started and its last number, and when the page was
    /// last used (it goes home after [`CAMERA_IDLE`]).
    cam_live: RefCell<Option<super::camera::Live>>,
    cam_timer: Timer,
    cam_seq: Cell<u64>,
    cam_count: Cell<Option<(Instant, u64)>>,
    /// A countdown asked (by voice) that starts once the conversation is over and the mirror shows.
    cam_count_wanted: Cell<bool>,
    cam_used: Cell<Instant>,
    /// The cameras of the house, from Home Assistant (house_camera_ui.rs).
    house_camera: RefCell<house_camera_ui::HouseCameraUi>,
    /// The gallery: the photos listed (newest first), their thumbnails coming from a thread, the
    /// one shown whole.
    /// Updates (update.rs): the checking thread (None: no checking) and the page's timer.
    updater: Option<crate::update::Checker>,
    update_timer: Timer,
    /// Watches how an install ends, to say it in a dialog until OK; the end shown (its status
    /// line), so it is said once.
    update_watch: Timer,
    /// Shopping items tapped and waiting [`SHOP_UNDO`] before they are bought, and their timer.
    shop_ticks: RefCell<HashMap<String, Instant>>,
    shop_timer: Timer,
    update_result_shown: RefCell<String>,
    gallery: RefCell<Vec<PathBuf>>,
    thumbs_rx: RefCell<Option<ThumbsRx>>,
    viewing: RefCell<Option<PathBuf>>,
    /// The back of a page was just pressed: the next page change makes the home or tap sound.
    back_pending: Cell<Option<Instant>>,
    /// The link in progress while the setup page is shown.
    link: RefCell<Option<crate::ha::link::Link>>,
    /// Just linked: when "linked" gives way to "opening Home Assistant…".
    link_done: Cell<Option<Instant>>,
    /// The Wi-Fi network's name, read when the setup page opens.
    wifi_name: RefCell<Option<String>>,
    /// home-companion-brain's control socket (None in demos).
    brain: Option<BrainLink>,
    /// Ticks of the shopping lists and the choice of lists, to Home Assistant's thread
    /// (crate::ha::hub).
    hub_tx: RefCell<Option<Sender<HubCmd>>>,
    /// Home Assistant → Lists and calendars.
    choice: RefCell<Choice>,
    /// The kinds of the cards on the home, in order (what an OK on card `i` means).
    card_kinds: RefCell<Vec<&'static str>>,
    /// The same cards as they were drawn, for the touches on Home Assistant's.
    card_spots: RefCell<Vec<home_ui::Spot>>,
    /// The setup of Home Assistant (crate::ha::setup) and what its page shows.
    ha_setup: RefCell<Option<crate::ha::setup::Setup>>,
    ha_page: RefCell<ha_ui::HaPage>,
    /// The AI's use: the core's estimate, the integration's precise numbers (when it counts
    /// them) and when those were last asked for (crate::ha::usage).
    usage_estimate: RefCell<Option<crate::usage::View>>,
    usage_precise: RefCell<Option<crate::usage::Precise>>,
    usage_asked: Cell<Option<Instant>>,
    /// The last "keep bright" while the QR code page listens.
    ha_keep: Cell<Option<Instant>>,
    /// Settings → Screen → "Home compatta" (the clock higher, four cards).
    home_compact: Cell<bool>,
    home_bare: Cell<bool>,
    /// The press under way found the night or a dark screen: it is the one that wakes.
    press_woke: Cell<bool>,
    /// The home's widget (widgets.rs): its turn, the pages that are on (none: no widget, the
    /// home as before), the interval of the turn (None: by hand only).
    widget: RefCell<Band>,
    widget_on: RefCell<Vec<WidgetPage>>,
    /// Every page in the turn's order (the ones off keep their place).
    widget_order: RefCell<Vec<WidgetPage>>,
    /// The names given to pages from the browser (none: "Markets", "Markets 2").
    widget_names: RefCell<Vec<(WidgetPage, String)>>,
    /// The page whose own page a tap on the widget opened (the markets' or the cities' of
    /// that page).
    widget_opened: Cell<Option<WidgetPage>>,
    widget_every: Cell<Option<Duration>>,
    /// The data of the pages chosen from the browser and of Home Assistant's (feeds/, ha/).
    widget_data: RefCell<widgets::Data>,
    /// Home Assistant's side of the widget: what it is asked (settings), the entities it may
    /// show (the catalogue, for the browser panel's searches), the data it sent.
    widget_ha: RefCell<crate::ha::widgets::Want>,
    ha_catalog: RefCell<Vec<crate::ha::widgets::Entity>>,
    ha_widgets: RefCell<crate::ha::widgets::WidgetsData>,
    /// What the hub was last told of the night and the screen (its curves wait), and when the
    /// browser panel last had the catalogue asked again.
    ha_quiet: Cell<Option<bool>>,
    pub(super) catalog_asked: Cell<Option<Instant>>,
    /// The local hour the night's schedule reads instead of the clock (the tests, so that their
    /// outcome never depends on when they run; None: the clock).
    hour_for_tests: Cell<Option<u32>>,
    /// The tests' wall clock, seconds since the epoch.
    time_for_tests: Cell<Option<f64>>,
    /// The light before an alarm.
    sunrise: sunrise_ui::Sunrise,
    /// The sensors' last 24 hours, by entity.
    ha_curves: RefCell<HashMap<String, crate::ha::widgets::Curve>>,
    /// The board's notes (the brain's `notes` event), oldest first.
    board: RefCell<Vec<brain_link::Note>>,
    /// The markets chosen from the browser (settings.toml), in their order, and the coins'
    /// currency.
    widget_quotes: RefCell<Lists<crate::feeds::QuoteChoice>>,
    widget_currency: RefCell<String>,
    /// The other cities chosen from the browser, and their weather as last fetched.
    widget_cities: RefCell<Lists<crate::feeds::CityChoice>>,
    /// Home Assistant's sensors chosen from the browser, page by page (`widget_ha.sensors` is
    /// all of them, for the hub).
    widget_sensors: RefCell<Lists<String>>,
    /// The home's weather is in °F (its last known unit): the other cities follow.
    fahrenheit: Cell<bool>,
    city_weather: RefCell<Vec<crate::feeds::openmeteo::CityWeather>>,
    /// The feeds' thread (feeds/) and the revision of its data last shown.
    feeds: RefCell<crate::feeds::Feeds>,
    feeds_rev: Cell<u64>,
    /// The first start's welcome page is still to be answered.
    language_pending: Cell<bool>,
    /// The first start's search for Home Assistant on the network, while it runs.
    find: RefCell<Option<Receiver<crate::ha::discover::Outcome>>>,
    /// The body is about to start again for something the user chose: its notice.
    restart: RefCell<Option<Countdown>>,
    /// v0.2: the "done" and Yes/No cards of the brain's house commands.
    house: RefCell<HouseCards>,
    /// The Yes/No question open, as last told to the core (UiEvent::Question).
    asking: Cell<Option<i64>>,
    /// Its Yes button blinks (a spoken yes in its confirming second), as last drawn.
    /// The countdown's length last put on screen (it is set again when it moved enough).
    ask_left: Cell<f32>,
    /// The house commands for later (later_ui.rs), as the brain last said.
    scheduled: RefCell<Scheduled>,
    /// The appointments of the next days (agenda_ui.rs).
    agenda: RefCell<super::agenda::Agenda>,
    /// Do not disturb (UiCommand::DoNotDisturb).
    dnd: Cell<Dnd>,
    /// The browser panel (panel_ui.rs): who is let in, and what the screen shows of it. Apart:
    /// the sessions are borrowed while a request is answered, the rest is drawn meanwhile.
    panel_sessions: RefCell<crate::panel::sessions::Sessions>,
    panel: RefCell<panel_ui::PanelUi>,
    /// Music Assistant's player: its switch, who may play here, the question (player_ui.rs).
    player: RefCell<player_ui::PlayerUi>,
    /// "Only its own room" (room_lock_ui.rs): the PIN, what is open, the pad.
    room_lock: RefCell<room_lock_ui::LockUi>,
    /// The remote screen (remote_ui.rs): the switch, the sign, the capture.
    remote: RefCell<remote_ui::RemoteUi>,
    /// Settings applied but not written yet, and the timer that writes them (settings_model).
    settings_pending: RefCell<Vec<Change>>,
    settings_timer: Timer,
    /// The character's lamp, and what was drawn of it last (its light and its glow in 255ths, the
    /// frame of the pull).
    lamp: Option<LampArt>,
    lamp_drawn: Cell<(u8, u8, Option<u32>)>,
    /// The state whose pose was set last.
    posed: Cell<State>,
    /// The home's pose (a card's, or the moment's besides idle: `link`, `working`, `satisfied`,
    /// `nod`): the one drawn last, a reflex's nod waiting for the home, and until when
    /// the nod and the satisfied pose last (the satisfied one from when).
    home_pose: RefCell<Look>,
    nod_pending: Cell<bool>,
    nod_until: Cell<Option<Instant>>,
    satisfied: Cell<Option<(Instant, Instant)>>,
    /// The pose a card of Home Assistant asks for (`card_look_of`; None: none, or not one the
    /// character has), and the downloaded poses' pictures read so far.
    card_pose: RefCell<(Option<Look>, PosePictures)>,
    /// An announcement plays (UiCommand::Announcing): a pose stays on while it is said.
    announcing: Cell<bool>,
    /// Settings → Advanced → Poses: the downloads' thread (src/poses.rs), and what it said last.
    pose_downloads: Option<(
        Sender<crate::poses::Cmd>,
        RefCell<Receiver<crate::poses::Msg>>,
    )>,
    pose_view: RefCell<PoseView>,
    /// The board (ui/board.rs): its page, its custom widgets, its calls and question.
    tile_board: RefCell<board_ui::BoardUi>,
    /// Puts a tile back when Home Assistant did not answer (runs only while one waits).
    board_timer: Timer,
    /// A level dragged faster than it may be sent: the last value, sent when it may.
    level_timer: Timer,
    /// The radio (radio_ui.rs): what plays, the favourites, the Stations page's list.
    radio: RefCell<radio_ui::RadioUi>,
    /// The background sounds (sounds_ui.rs): what is on, the sleep timer chosen.
    sounds: RefCell<sounds_ui::SoundsUi>,
    /// The recipe that is open (recipe_ui.rs).
    recipe: RefCell<recipe_ui::RecipeUi>,
    /// The intercom's widget (intercom_ui.rs): the other rooms, the last message.
    intercom: RefCell<crate::intercom::Home>,
    /// The intercom's window is a call's or a recording's (crate::intercom::Shown::live).
    intercom_live: Cell<bool>,
    /// The intercom's window is on the screen, whatever it tells.
    intercom_window: Cell<bool>,
    this: RefCell<Weak<Self>>,
}

pub(crate) fn local_hm(t: i64) -> (String, i64) {
    // SAFETY: localtime_r only writes into the struct we pass.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let tt = t as libc::time_t;
        libc::localtime_r(&tt, &mut tm);
        tm
    };
    let day = (t + tm.tm_gmtoff) / 86400;
    (format!("{:02}:{:02}", tm.tm_hour, tm.tm_min), day)
}

/// The local offset from UTC at `t` (seconds), for the hours of the clock.
fn local_offset(t: i64) -> i64 {
    // SAFETY: localtime_r only writes into the struct we pass.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let tt = t as libc::time_t;
        libc::localtime_r(&tt, &mut tm);
        tm.tm_gmtoff
    }
}

impl<S: Screen> Ui<S> {
    /// Sets the character, the language, the callbacks and the first view (offline until
    /// Home Assistant connects).
    pub fn new(
        screen: S,
        character: Rc<Character>,
        opts: UiOptions,
        core: Sender<CoreEvent>,
    ) -> Result<Rc<Self>, String> {
        let locale = set_language(&screen, &character, &opts.locales, &opts.language)?;
        set_mouth(&screen, &character);
        let lamp = load_lamp(&screen, &character);
        screen.set_notifications_hidden(false);
        let now = Instant::now();
        let demo = opts.demo.is_some();
        let brain = opts.brain.clone();
        let animated = opts.screen.animations && !demo;
        // The loading animation first, then what the home needs, then the states (loaded below).
        let mut wanted: Vec<Animation> = Vec::new();
        if animated {
            // The night's sheet (~19 MB decoded) only around the night: Ui::night_sheets; the
            // settings', the laptop's and the cord's only while needed: Ui::lazy_sheets.
            for name in character::ANIMATIONS
                .iter()
                .filter(|n| !NIGHT_CLIPS.contains(n) && !lazy_clip(n))
            {
                if let Some(a) = character.animation(name) {
                    wanted.push(a.clone());
                }
            }
        }
        let loading = animated && character.animation("loading").is_some();
        let motion = Motion {
            seq: Sequencer::new(now),
            clips: HashMap::new(),
            incoming: None,
            lazy: Default::default(),
            pose_incoming: None,
            playhead: None,
            fade_from: None,
            shown: Show::Pose,
            lit: None,
            awake: Awake::new(opts.screen.awake_seconds),
            backlight: Backlight::open(if demo { "" } else { &opts.screen.backlight }),
            loading_until: loading
                .then(|| now + Duration::from_secs_f32(opts.screen.loading_seconds)),
            presented: 0,
            present_time: Duration::ZERO,
        };
        let settings = opts.state_dir.as_deref().map(Settings::in_dir);
        let history = match (&opts.state_dir, &settings) {
            (Some(dir), Some(s)) => History::load(
                &dir.join("conversations.json"),
                s.keep_conversations(),
                now_unix() as i64,
            ),
            _ => History::in_memory(),
        };
        let night = settings.as_ref().map_or((true, 23, 7), Settings::night);
        let voice_offset = settings.as_ref().map_or(0, Settings::voice_offset);
        let night_cap = settings.as_ref().map_or(0, Settings::night_cap);
        let memory = settings.as_ref().is_none_or(Settings::memory);
        let compact = match &opts.demo {
            Some(d) => d.compact,
            None => settings.as_ref().is_some_and(Settings::home_compact),
        };
        let bare = match &opts.demo {
            Some(d) => d.bare,
            None => settings.as_ref().is_some_and(Settings::home_bare),
        };
        // The widget's pages and interval (Settings → Widgets); the demos: all, 20 s.
        let (widget_on, widget_every) = match (&opts.demo, &settings) {
            (None, Some(s)) => s.widgets(),
            _ => (
                WidgetKind::ALL
                    .into_iter()
                    .filter(|k| k.default_on())
                    .map(WidgetPage::from)
                    .collect(),
                widgets::DEFAULT_EVERY.as_secs() as u32,
            ),
        };
        let widget_order = match (&opts.demo, &settings) {
            (None, Some(s)) => s.widget_order(),
            _ => WidgetPage::all(),
        };
        let (widget_names, widget_sensors) = match (&opts.demo, &settings) {
            (None, Some(s)) => (s.widget_names(), s.sensors()),
            _ => (Vec::new(), Lists::default()),
        };
        let widget_ha = settings
            .as_ref()
            .filter(|_| !demo)
            .map(Settings::widget_ha)
            .unwrap_or_default();
        let (widget_quotes, widget_currency, widget_cities) = match (&opts.demo, &settings) {
            (None, Some(s)) => (s.quotes(), s.widget_currency(), s.cities()),
            _ => (Lists::default(), "usd".to_string(), Lists::default()),
        };
        // The demos never ask the internet (no cache, nothing chosen).
        let feeds = crate::feeds::Feeds::new(if demo { None } else { opts.state_dir.clone() });
        let opts_auto = opts.screen.auto.filter(|_| !demo).map(Auto::new);
        let opts_linked = opts.ha_linked;
        let opts_state_dir = opts.state_dir.clone();
        let opts_locales = opts.locales.clone();
        let opts_panel = opts.panel.clone();
        let panel_on = settings.as_ref().is_some_and(Settings::panel_on);
        let music_assistant = settings
            .as_ref()
            .and_then(Settings::music_assistant)
            .unwrap_or(opts.music_assistant);
        let remote_on = settings.as_ref().is_some_and(Settings::panel_screen);
        // Asked on the screen first unless switched off there (no settings: asked).
        let remote_confirm = settings.as_ref().is_none_or(Settings::panel_screen_confirm);
        let opts_first = opts.first_start;
        let has_camera = !demo && super::camera::present();
        // The switch on the Updates page wins over the configuration's `prerelease`.
        let opts_update = opts.update.clone().map(|mut c| {
            if let Some(p) = settings.as_ref().and_then(|s| s.update_prerelease()) {
                c.prerelease = p;
            }
            c
        });
        // Settings → Advanced → Poses: from the releases of the updates' repository, into the state.
        let pose_downloads = opts_update
            .as_ref()
            .filter(|c| !demo && crate::update::valid_repo(&c.repo))
            .zip(opts.state_dir.as_ref())
            .map(|(c, state)| {
                let (tx, rx) = crate::poses::spawn(
                    c.repo.clone(),
                    character.id.clone(),
                    crate::poses::dir(state, &character.id),
                );
                (tx, RefCell::new(rx))
            });
        let ui = Rc::new(Ui {
            screen,
            mirror: RefCell::new(None),
            mirror_aspect: Cell::new(None),
            character,
            opts,
            locale: RefCell::new(locale),
            poses: RefCell::default(),
            night_pose: RefCell::new(None),
            trimmed: Cell::new(false),
            notice_told: Cell::new(false),
            audio_down: Cell::new(false),
            view: Cell::new(Phase::Offline),
            core,
            motion: RefCell::new(motion),
            frame_timer: Timer::default(),
            volume_timer: Timer::default(),
            wifi_timer: Timer::default(),
            mic_timer: Timer::default(),
            mirror_timer: Timer::default(),
            undo_timer: Timer::default(),
            fade: Cell::new(None),
            fade_timer: Timer::default(),
            auto: RefCell::new(opts_auto),
            lux_seq: Cell::new(0),
            volume: Cell::new(0),
            voice_offset: Cell::new(voice_offset),
            night_cap: Cell::new(night_cap),
            memory: Cell::new(memory),
            cap_lifted: Cell::new(false),
            next_alarm: RefCell::new(None),
            cards_slots: Cell::new(0),
            weather: RefCell::new(None),
            desk: RefCell::new(Desk {
                night,
                ..Default::default()
            }),
            history: RefCell::new(history),
            settings,
            ha_linked: Cell::new(opts_linked),
            figures: Default::default(),
            presence: Default::default(),
            phase: Cell::new(Phase::Offline),
            hub_up: Cell::new(None),
            link_state: Cell::new(ha_ui::Link::Fine),
            camera: has_camera,
            photo_rx: RefCell::new(None),
            photo_timer: Timer::default(),
            house_camera: RefCell::default(),
            cam_live: RefCell::new(None),
            cam_timer: Timer::default(),
            cam_seq: Cell::new(0),
            cam_count: Cell::new(None),
            cam_count_wanted: Cell::new(false),
            cam_used: Cell::new(Instant::now()),
            updater: opts_update
                .as_ref()
                .map(|c| crate::update::Checker::spawn(c, env!("CARGO_PKG_VERSION"))),
            update_timer: Timer::default(),
            update_watch: Timer::default(),
            shop_ticks: RefCell::new(HashMap::new()),
            shop_timer: Timer::default(),
            update_result_shown: RefCell::new(String::new()),
            gallery: RefCell::new(Vec::new()),
            thumbs_rx: RefCell::new(None),
            viewing: RefCell::new(None),
            back_pending: Cell::new(None),
            link: RefCell::new(None),
            link_done: Cell::new(None),
            wifi_name: RefCell::new(None),
            brain: (!demo).then(|| BrainLink::start_at(brain)),
            hub_tx: RefCell::new(None),
            choice: RefCell::new(Choice::default()),
            card_kinds: RefCell::new(Vec::new()),
            card_spots: RefCell::new(Vec::new()),
            ha_setup: RefCell::new(None),
            ha_page: RefCell::new(ha_ui::HaPage::default()),
            usage_estimate: RefCell::new(None),
            usage_precise: RefCell::new(None),
            usage_asked: Cell::new(None),
            ha_keep: Cell::new(None),
            home_compact: Cell::new(compact),
            home_bare: Cell::new(bare),
            press_woke: Cell::new(false),
            widget: RefCell::new(Band::new(Instant::now())),
            widget_on: RefCell::new(widget_on),
            widget_order: RefCell::new(widget_order),
            widget_names: RefCell::new(widget_names),
            widget_opened: Cell::new(None),
            widget_sensors: RefCell::new(widget_sensors),
            widget_data: RefCell::new(widgets::Data::default()),
            board: RefCell::new(Vec::new()),
            widget_ha: RefCell::new(widget_ha),
            ha_catalog: RefCell::new(Vec::new()),
            ha_widgets: RefCell::new(Default::default()),
            ha_curves: RefCell::new(HashMap::new()),
            ha_quiet: Cell::new(None),
            catalog_asked: Cell::new(None),
            // The lib's tests live at noon from the start, whatever the clock says (the night's
            // schedule changes what shows and what may be asked between 23:00 and 07:00).
            hour_for_tests: Cell::new(if cfg!(test) { Some(12) } else { None }),
            time_for_tests: Cell::new(None),
            sunrise: Default::default(),
            widget_quotes: RefCell::new(widget_quotes),
            widget_currency: RefCell::new(widget_currency),
            widget_cities: RefCell::new(widget_cities),
            fahrenheit: Cell::new(false),
            city_weather: RefCell::new(Vec::new()),
            feeds: RefCell::new(feeds),
            feeds_rev: Cell::new(0),
            widget_every: Cell::new(
                (widget_every > 0).then(|| Duration::from_secs(widget_every as u64)),
            ),
            language_pending: Cell::new(opts_first.language),
            find: RefCell::new(None),
            restart: RefCell::new(None),
            house: RefCell::new(HouseCards::default()),
            asking: Cell::new(None),
            ask_left: Cell::new(0.0),
            scheduled: RefCell::new(Scheduled::default()),
            agenda: RefCell::default(),
            dnd: Cell::new(Dnd::default()),
            room_lock: RefCell::new(room_lock_ui::LockUi::new(
                opts_state_dir.as_deref().filter(|_| !demo),
            )),
            panel_sessions: panel_ui::load_sessions(opts_state_dir.as_deref()),
            panel: RefCell::new(panel_ui::PanelUi::new(opts_panel, panel_on)),
            player: RefCell::new(player_ui::PlayerUi::new(music_assistant)),
            remote: RefCell::new(remote_ui::RemoteUi {
                on: remote_on,
                confirm: remote_confirm,
                ..Default::default()
            }),
            settings_pending: RefCell::new(Vec::new()),
            settings_timer: Timer::default(),
            lamp,
            lamp_drawn: Cell::new((0, 0, None)),
            posed: Cell::new(State::Idle),
            home_pose: RefCell::new(Look::Own(State::Idle)),
            nod_pending: Cell::new(false),
            nod_until: Cell::new(None),
            satisfied: Cell::new(None),
            card_pose: RefCell::new((None, HashMap::new())),
            announcing: Cell::new(false),
            pose_downloads,
            pose_view: RefCell::new(PoseView::default()),
            tile_board: RefCell::new(board_ui::BoardUi {
                icons: super::board::icons::Icons::new(super::board::icons::file_beside(
                    &opts_locales,
                )),
                ..Default::default()
            }),
            board_timer: Timer::default(),
            level_timer: Timer::default(),
            radio: RefCell::new(Default::default()),
            sounds: RefCell::new(Default::default()),
            recipe: RefCell::default(),
            intercom: RefCell::new(Default::default()),
            intercom_live: Cell::new(false),
            intercom_window: Cell::new(false),
            this: RefCell::new(Weak::new()),
        });
        *ui.this.borrow_mut() = Rc::downgrade(&ui);
        ui.radio_init();
        ui.configure_feeds();
        // How an install ends: a dialog with OK over any page, once (Andrea, 2026-11-16).
        if ui.updater.is_some() && ui.opts.state_dir.is_some() {
            let w = Rc::downgrade(&ui);
            ui.update_watch
                .start(TimerMode::Repeated, UPDATE_WATCH, move || {
                    if let Some(ui) = w.upgrade() {
                        ui.update_result_check();
                    }
                });
            let w = Rc::downgrade(&ui);
            ui.screen.on_update_result_seen(move || {
                if let Some(ui) = w.upgrade() {
                    ui.update_result_seen();
                }
            });
        }
        let w = Rc::downgrade(&ui);
        Timer::single_shot(Duration::from_secs(2), move || {
            if let Some(ui) = w.upgrade() {
                ui.resume_ha();
            }
        });
        // Back after an update's restart: its page again, to see the end (Andrea, 2026-11-15).
        if ui.updater.is_some() && ui.opts.state_dir.is_some() {
            let w = Rc::downgrade(&ui);
            Timer::single_shot(Duration::from_secs(2), move || {
                if let Some(ui) = w.upgrade() {
                    ui.back_after_update();
                }
            });
        }
        // Back after the start that gave the device its name: not the words of any start.
        if ui.settings.as_ref().is_some_and(Settings::ha_resume) {
            let line = word(&ui.locale.borrow(), "restart_resume", &ui.character.name);
            ui.screen.set_phrase_starting(&line);
        }
        if !wanted.is_empty() {
            let incoming = ui.load_sheets(wanted);
            ui.motion.borrow_mut().incoming = Some(incoming);
        }
        ui.set_welcome();
        ui.wire();
        ui.wire_panel();
        ui.wire_player();
        ui.wire_room_lock();
        ui.wire_later();
        ui.wire_remote();
        ui.wire_board();
        ui.load_board();
        ui.refresh_remote();
        ui.start_wifi();
        ui.screen.set_error_pose(ui.pose(State::Error));
        ui.screen.set_suspend_shown(ui.opts.can_suspend);
        ui.screen
            .set_setup_search(ui.opts.first_start.pick || ui.opts.demo.is_some());
        ui.screen.set_dnd_prop(load_prop(
            &ui.character.dir.join("poses/dnd.png"),
            ui.character.background,
        ));
        ui.screen.set_music_prop(load_prop(
            &ui.character.dir.join("poses/music.png"),
            ui.character.background,
        ));
        match ui.opts.demo.clone() {
            Some(d) => ui.show_demo(d),
            None => {
                ui.screen.set_heard("");
                ui.screen.set_answer("");
                ui.screen.set_wave(&[0.0; 72]);
                ui.screen.set_music(None);
                ui.render_weather();
                ui.recipe_load();
                ui.refresh_desk();
                ui.show(Phase::Offline);
                ui.tick_clock();
                if let Some(page) = ui.first_page() {
                    // Nothing to wait for: the start-up animation would hide the page.
                    ui.end_loading();
                    log::info!(event = "first_start", page = page; "first start: page {page}");
                    ui.screen.set_page(page);
                    ui.on_page(page);
                }
            }
        }
        ui.wire_layout();
        Ok(ui)
    }

    /// The tap sound for a control the UI drives itself (the home button over Home Assistant's
    /// view, whose touches never reach a Slint control).
    pub fn tap_sound(&self) {
        self.send(UiEvent::Tap);
    }

    /// Back home from Home Assistant's view, by the user (button, swipe, Vol+ Vol−).
    pub fn home_sound(&self) {
        self.send(UiEvent::Home);
    }

    /// A screenshot of the screen as it is (SIGUSR2): the core names the file.
    pub fn request_screenshot(&self) {
        self.send(UiEvent::Screenshot);
    }

    fn send(&self, e: UiEvent) {
        // Do not disturb: the cards' sounds stay quiet (the screen's side of it).
        let quiet = matches!(
            e,
            UiEvent::Reminder | UiEvent::CardSound { urgent: false, .. }
        );
        if quiet && self.dnd_on() {
            log::debug!("do not disturb: no card sound");
            return;
        }
        let _ = self.core.send(CoreEvent::Ui(e));
    }

    /// The home's cards: three, four on the compact home; one more in the place of the big
    /// buttons. A small panel has three: it has no compact home, and its buttons are at the side.
    fn max_cards(&self) -> usize {
        if super::fit::small_panel() {
            return cards::MAX_CARDS;
        }
        let n = if self.home_compact.get() {
            cards::MAX_CARDS_COMPACT
        } else {
            cards::MAX_CARDS
        };
        n + usize::from(self.home_bare.get())
    }

    /// New animations, the start-up timeout; then [`Ui::step`]. Called every 20 ms.
    pub fn poll(&self) {
        self.poll_panel();
        self.poll_link();
        self.poll_find();
        self.poll_brain();
        self.poll_later();
        self.poll_ha();
        if self.tick_restart(Instant::now()) {
            crate::signals::request_restart();
        }
        self.poll_house();
        self.poll_house_camera();
        self.poll_poses();
        self.sounds_pads_settle();
        let mut added = false;
        {
            let mut m = self.motion.borrow_mut();
            for i in 0..m.lazy.len() {
                let Some(rx) = &m.lazy[i].incoming else {
                    continue;
                };
                let mut got = Vec::new();
                loop {
                    match rx.try_recv() {
                        Ok(c) => got.push(c),
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            m.lazy[i].incoming = None;
                            break;
                        }
                    }
                }
                for c in got {
                    if let Some(name) = anim::static_name(&c.anim.name)
                        && m.lazy[i].on
                    {
                        m.seq.add(name, Timing::of(&c.anim));
                        m.clips.insert(name, Arc::new(c));
                        added = true;
                    }
                }
            }
            if let Some(rx) = &m.pose_incoming {
                match rx.try_recv() {
                    Ok(c) => {
                        m.seq.add(anim::CARD_POSE, Timing::of(&c.anim));
                        m.clips.insert(anim::CARD_POSE, Arc::new(c));
                        m.pose_incoming = None;
                        added = true;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => m.pose_incoming = None,
                }
            }
            if let Some(rx) = &m.incoming {
                let mut got = Vec::new();
                loop {
                    match rx.try_recv() {
                        Ok(c) => got.push(c),
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            m.incoming = None;
                            break;
                        }
                    }
                }
                for c in got {
                    // The start-up already over (Home Assistant was quick): not needed.
                    if c.anim.name == "loading" && m.loading_until.is_none() {
                        continue;
                    }
                    if let Some(name) = anim::static_name(&c.anim.name) {
                        m.seq.add(name, Timing::of(&c.anim));
                        m.clips.insert(name, Arc::new(c));
                        added = true;
                    }
                }
            }
        }
        let over = self
            .motion
            .borrow()
            .loading_until
            .is_some_and(|t| Instant::now() >= t);
        if over {
            log::info!("start-up animation over: Home Assistant not connected yet");
            {
                let mut m = self.motion.borrow_mut();
                m.loading_until = None;
                Self::drop_loading_clip(&mut m);
            }
            self.wake(WakeSource::Start);
            self.show(self.phase.get());
        } else if added {
            self.step();
        }
    }

    /// The frame and the backlight for now; keeps the frame timer running only while the
    /// character moves.
    pub fn step(&self) {
        let now = Instant::now();
        let night = self.desk.borrow().night_now;
        let sunrise = self.sunrise.at();
        let (show, moving) = {
            let mut m = self.motion.borrow_mut();
            // "Casa" or a mirrored screen covers the home: the character stays still, the
            // backlight bright.
            let casa = super::webview::visible() || self.mirror_shown();
            let awake = m.awake.is_awake(now) && !casa;
            let show = m.seq.show(now, awake);
            let reads = self.recipe_lit(now);
            let dim_home = !casa
                && !reads
                && m.loading_until.is_none()
                && matches!(self.view.get(), Phase::Home | Phase::Offline);
            // The light sensor's levels (or the configured ones); night mode caps them.
            let mut levels = self
                .auto
                .borrow()
                .as_ref()
                .and_then(Auto::levels)
                .unwrap_or(self.opts.screen.levels);
            if let Some(p) = self.desk.borrow().brightness_manual {
                levels = manual_levels(self.opts.screen.levels, p);
            }
            let full = levels.active;
            // Night, or do not disturb: the night's ceiling (the view and a recipe being cooked
            // excepted).
            if (night || self.dnd_on()) && !casa && !reads {
                levels = levels.min(self.opts.screen.night_levels);
            }
            let level = if m.awake.is_asleep() && !casa {
                0
            } else if sunrise.is_some() && self.view.get() == Phase::Ringing {
                // The light the sunrise came to.
                full
            } else {
                levels.level(dim_home, awake)
            };
            (show, (m.seq.moving_now(now, awake), level, full))
        };
        let (moving, level, full) = moving;
        if self.opts.demo.is_none() {
            super::backlight::set_screen_off(level == 0);
            match sunrise.filter(|_| level > 0 && self.desk.borrow().night_shown) {
                Some(at) => self.sunrise_light(level, full, at),
                None => self.backlight_to(level),
            }
        }
        self.sunrise_cut();
        self.draw_dawn(show);
        self.present(show);
        self.draw_lamp(now);
        if moving && !self.frame_timer.running() {
            let ui = self.this.borrow().clone();
            // The lamp's light changes with no clip too (animations off).
            let fps = self
                .motion
                .borrow()
                .clips
                .values()
                .map(|c| c.anim.fps)
                .fold(anim::LIGHT_FPS, f32::max);
            self.frame_timer.start(
                TimerMode::Repeated,
                Duration::from_secs_f32(1.0 / fps),
                move || {
                    if let Some(ui) = ui.upgrade() {
                        ui.step();
                    }
                },
            );
        } else if !moving && self.frame_timer.running() {
            self.frame_timer.stop();
        }
        // A sheet decoded when it is needed, freed once its last clip has played.
        self.lazy_sheets();
    }

    /// Puts `show` on the screen if it changed.
    fn present(&self, show: Show) {
        let t = Instant::now();
        let mut guard = self.motion.borrow_mut();
        let m = &mut *guard;
        // In front of the sunrise there is no still pose: a frame can be cut out.
        let dawn = self.sunrise.cut_out();
        let show = match show {
            Show::Pose if dawn.is_some() => Show::Frame {
                clip: "sleeping",
                index: 0,
            },
            s => s,
        };
        let relit = m.lit != dawn;
        if show == m.shown && !relit {
            return;
        }
        m.lit = dawn;
        let (clip, index, step) = match show {
            Show::Frame { clip, index } => (clip, index, None),
            Show::Fade { clip, index, step } => (clip, index, Some(step)),
            Show::Pose => {
                m.shown = Show::Pose;
                m.fade_from = None;
                self.screen.set_frame(Image::default());
                return;
            }
        };
        let Some(c) = m.clips.get(clip).cloned() else {
            return;
        };
        let was = match m.shown {
            Show::Frame { clip, .. } | Show::Fade { clip, .. } => Some(clip),
            Show::Pose => None,
        };
        let new_clip = was != Some(clip) || m.playhead.is_none();
        if new_clip {
            // A fade starts from the picture on screen: a frame of the same sheet, same box.
            let old = m.playhead.take();
            m.fade_from = match (step, old) {
                (Some(_), Some(o))
                    if o.clip.anim.file == c.anim.file
                        && o.clip.anim.size == c.anim.size
                        && o.clip.anim.rect == c.anim.rect =>
                {
                    Some(o.pixels)
                }
                _ => None,
            };
            m.playhead = Some(Playhead::new(c.clone()));
            let (x, y, w, h) = self.frame_rect(&c.anim);
            self.screen.set_frame_rect(x, y, w, h);
        }
        if step.is_none() {
            m.fade_from = None;
        }
        m.shown = show;
        let p = m.playhead.as_mut().expect("set above");
        let changed = p.seek(index) || new_clip || step.is_some() || relit;
        if !changed {
            return;
        }
        if let (Some(step), Some(from)) = (step, m.fade_from.as_ref()) {
            let w = step.min(anim::FADE_FRAMES) * 256 / (anim::FADE_FRAMES + 1);
            let blended: Vec<u8> = from
                .iter()
                .zip(&p.pixels)
                .map(|(&a, &b)| ((a as u32 * (256 - w) + b as u32 * w) >> 8) as u8)
                .collect();
            let buf =
                SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&blended, c.width(), c.height());
            self.screen.set_frame(Image::from_rgba8(buf));
            m.presented += 1;
            m.present_time += t.elapsed();
            return;
        }
        if let Some(cut) = (self.sunrise).figure(&c, index, &p.pixels, self.character.background) {
            self.screen.set_frame(Image::from_rgba8(cut));
            m.presented += 1;
            m.present_time += t.elapsed();
            return;
        }
        // A new image per frame: the software renderer redraws only the frame's box; femtovg
        // uploads it as a new texture (measured on the device: the UI thread at 13.8 % of a core
        // while animating, against 12.6 % with a GL texture updated in place, which needs a
        // rendering notifier: see renderer.rs).
        let buf =
            SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&p.pixels, c.width(), c.height());
        self.screen.set_frame(Image::from_rgba8(buf));
        m.presented += 1;
        m.present_time += t.elapsed();
    }

    /// Frames presented and their CPU time since the last call (for the stats line).
    pub fn take_frame_stats(&self) -> (u64, Duration) {
        let mut m = self.motion.borrow_mut();
        let r = (m.presented, m.present_time);
        m.presented = 0;
        m.present_time = Duration::ZERO;
        r
    }

    /// At exit: full brightness, so whatever uses the screen next is visible.
    pub fn on_exit(&self) {
        self.flush_settings();
        if self.opts.demo.is_none() {
            let level = self.opts.screen.levels.active;
            self.motion.borrow_mut().backlight.set(level);
        }
    }

    /// The volume HUD with `percent`, hidden [`VOLUME_BAR`] after the last call.
    pub fn show_volume(&self, percent: u8) {
        self.volume.set(percent);
        self.screen.set_volume(percent, true);
        self.refresh_settings();
        let ui = self.this.borrow().clone();
        self.volume_timer
            .start(TimerMode::SingleShot, VOLUME_BAR, move || {
                if let Some(ui) = ui.upgrade() {
                    ui.screen.set_volume(ui.volume.get(), false);
                }
            });
    }

    /// The card of the microphone's switch for [`MIC_CARD`], the screen woken.
    pub fn show_mic_switch(&self, on: bool) {
        self.wake(WakeSource::MicSwitch);
        let text = self
            .locale
            .borrow()
            .text(if on { "mic_hud_on" } else { "mic_hud_off" })
            .to_string();
        self.screen.set_mic_hud(true, on, &text);
        let ui = self.this.borrow().clone();
        self.mic_timer
            .start(TimerMode::SingleShot, MIC_CARD, move || {
                if let Some(ui) = ui.upgrade() {
                    ui.screen.set_mic_hud(false, on, "");
                }
            });
    }

    pub fn apply(&self, cmd: UiCommand) {
        if self.opts.demo.is_some() && !matches!(cmd, UiCommand::Screenshot(_)) {
            return;
        }
        match cmd {
            UiCommand::View(p) => {
                if p != Phase::Speaking {
                    self.screen.set_reading(false);
                }
                self.show(p)
            }
            UiCommand::Recipe(what) => self.recipe_do(what),
            UiCommand::RecipeTimer { step, id } => self.recipe_timer_started(step, id),
            UiCommand::Heard(s) => {
                if !s.trim().is_empty() {
                    self.desk.borrow_mut().heard = s.clone();
                }
                self.screen.set_heard(&s);
            }
            UiCommand::Answer(s) => {
                self.screen.set_answer(&s);
                self.desk.borrow_mut().answer = s.clone();
                if !s.trim().is_empty() {
                    let heard = std::mem::take(&mut self.desk.borrow_mut().heard);
                    self.history
                        .borrow_mut()
                        .push(now_unix() as i64, BRAIN, &heard, &s);
                    if s.chars().count() > cards::LONG_ANSWER {
                        self.desk.borrow_mut().last_answer = Some((s, Instant::now()));
                    }
                    self.refresh_chat();
                }
            }
            UiCommand::Timers(rows) => {
                self.desk.borrow_mut().timers = rows;
                self.refresh_home();
                self.refresh_timers();
                self.recipe_timers();
            }
            UiCommand::Alarms(list) => {
                self.desk.borrow_mut().alarms = list;
                self.refresh_timers();
            }
            UiCommand::AlarmsQuiet(undo) => self.offer_undo(Undo::Quiet(undo), brain_ui::UNDO_SAID),
            UiCommand::Snoozed(list) => {
                self.desk.borrow_mut().snoozed = list;
                self.refresh_home();
                self.refresh_timers();
                self.refresh_night_line();
            }
            UiCommand::AlarmMissed(ref time) | UiCommand::AlarmPassed(ref time) => {
                let text = match cmd {
                    UiCommand::AlarmPassed(_) => "alarm_passed_text",
                    _ => "alarm_missed_text",
                };
                let card = {
                    let l = self.locale.borrow();
                    crate::ha::events::HaCard {
                        // The same alarm missed again takes the place of its card.
                        id: Some(format!("{MISSED_ALARM}{time}")),
                        title: Some(l.text("alarm_missed_title").replace("{time}", time)),
                        text: l.text(text).to_string(),
                        icon: Some("mdi:alarm".into()),
                        ..Default::default()
                    }
                };
                self.desk
                    .borrow_mut()
                    .ha_cards
                    .apply(crate::ha::events::CardEvent::Show(card), Instant::now());
                self.refresh_home();
            }
            UiCommand::FarReminder {
                key,
                room,
                text,
                ago,
            } => self.far_reminder(key, &room, text, ago),
            UiCommand::FarReminderOver(key) => self.far_reminder_over(&key),
            UiCommand::Messages(rows) => {
                self.desk.borrow_mut().ringing = rows;
                self.refresh_ringing();
            }
            UiCommand::Wave(bars) => self.screen.set_wave(&bars),
            UiCommand::Volume(p) => self.show_volume(p),
            UiCommand::VolumeNow(p) => {
                self.volume.set(p);
                self.screen.set_volume(p, false);
            }
            UiCommand::ScreenOff => self.screen_off(),
            UiCommand::TakePhoto => {
                if let Some(me) = self.this.borrow().upgrade() {
                    me.open_camera(true);
                }
            }
            UiCommand::DoNotDisturb(until) => self.set_dnd(until),
            UiCommand::Announcing(on) => {
                self.announcing.set(on);
                self.screen.set_announcing(on);
            }
            UiCommand::Conversation {
                state,
                trigger,
                handled_by,
            } => {
                if let Some(tx) = self.hub_tx.borrow().as_ref() {
                    let _ = tx.send(HubCmd::Fire {
                        event_type: crate::ha::events::CONVERSATION_EVENT.into(),
                        data: crate::ha::events::conversation_data(state, trigger, handled_by),
                    });
                }
            }
            UiCommand::AlarmEvent {
                event_type,
                data,
                fresh,
            } => self.fire_alarm(event_type, data, fresh),
            UiCommand::NightCapLifted(on) => {
                self.cap_lifted.set(on);
                self.refresh_settings();
            }
            UiCommand::Suspending => {
                self.remote_suspended(true);
                self.lock_away("suspended");
                self.screen.set_settings_open(false);
                self.motion.borrow_mut().awake.sleep(Instant::now());
                self.house_camera_drop();
                self.step();
            }
            UiCommand::Resumed => {
                self.remote_suspended(false);
                if self.woken_for_sunrise() {
                    self.motion.borrow_mut().awake.end_sleep();
                } else {
                    self.wake(WakeSource::Resume);
                }
                self.screen.window().request_redraw();
            }
            UiCommand::NoticeStop => {
                log::info!(event = "reminder_notice"; "reminder: stop word, as its OK");
                self.notice_done(false);
            }
            UiCommand::ReminderOver(id) => self.reminder_over(id),
            UiCommand::AudioDown => {
                self.audio_down.set(true);
                self.refresh_home();
            }
            UiCommand::MirrorAspect(a) => {
                self.mirror_aspect.set(Some(a));
                if let Some(m) = self.mirror.borrow_mut().as_mut() {
                    m.set_aspect(a);
                }
            }
            UiCommand::MirrorVideo(m) => match m {
                // The page opens on its "arriving" line; the first frame gives its size.
                Some((source, path)) => {
                    let mut m = super::mirror_video::Mirror::new(path);
                    if let Some(a) = self.mirror_aspect.get() {
                        m.set_aspect(a);
                    }
                    *self.mirror.borrow_mut() = Some(m);
                    self.set_mirror(Some(MirrorInfo {
                        source,
                        width: 0,
                        height: 0,
                    }));
                }
                None => {
                    if let Some(mut m) = self.mirror.borrow_mut().take() {
                        m.disconnect("mirroring over");
                    }
                    self.set_mirror(None);
                }
            },
            UiCommand::Music(n) => {
                let path = n.as_ref().and_then(|n| n.cover.as_deref());
                let cover = path.and_then(load_cover);
                self.screen.set_music_layout(2);
                // A sender with no track information (a Mac's system sound): a title anyway.
                let untitled = self.locale.borrow().text("music_untitled").to_string();
                let radio = self.locale.borrow().text("radio").to_string();
                {
                    let mut d = self.desk.borrow_mut();
                    d.music_paused = n.as_ref().is_some_and(|n| !n.playing);
                    d.music = n.as_ref().map(|n| music_view(n, &untitled, &radio));
                }
                let paused = self.desk.borrow().music_paused;
                self.show_music();
                self.screen.set_music_cover(cover, paused);
                self.refresh_home();
            }
            UiCommand::Morning { text, said } => self.morning_card(text, said),
            UiCommand::Page(page) => {
                if let Some(me) = self.this.borrow().upgrade() {
                    me.open_page(page);
                }
            }
            UiCommand::WakesWith(w) => {
                self.desk.borrow_mut().wakes_with = w;
                self.refresh_ringing();
            }
            UiCommand::MusicTimer(t) => self.show_music_timer(t),
            UiCommand::MusicSpectrum(b, p) => self.screen.set_music_spectrum(&b, &p),
            // What plays reaches the music's card through `Music` too; the radio's own pages and
            // its widget are radio_ui.rs's.
            UiCommand::Radio(e) => self.on_radio_event(e),
            // The background sounds' status and refusals (crate::sounds, its contract at the
            // top): the widget and the Sounds page (sounds_ui.rs).
            UiCommand::Sounds(e) => self.on_sounds_event(e),
            UiCommand::Player(e) => self.on_player_event(e),
            UiCommand::Intercom(v) => self.show_intercom(v.as_ref()),
            UiCommand::IntercomHome(h) => {
                *self.intercom.borrow_mut() = h;
                self.refresh_widget();
                self.refresh_intercom_page();
            }
            UiCommand::Mirror(m) => self.set_mirror(m),
            UiCommand::Control {
                airplay,
                airplay_audio_only,
                mic_on,
                mic_switch_off,
            } => {
                {
                    let mut d = self.desk.borrow_mut();
                    d.control_airplay = airplay;
                    d.airplay_audio_only = airplay_audio_only;
                    d.mic_on = mic_on;
                    d.mic_switch_off = mic_switch_off;
                }
                let line = self.locale.borrow().text("mic_off_line").to_string();
                self.screen.set_mic_off(!mic_on, &line);
                self.refresh_control();
                self.light_lamp(!mic_on);
            }
            UiCommand::MicSwitch(on) => self.show_mic_switch(on),
            UiCommand::ReflexDone => self.nod(),
            UiCommand::Usage(v) => self.show_usage(&v),
            UiCommand::Screenshot(path) => {
                if let Err(e) = self.save_png(&path) {
                    log::warn!("screenshot: {e}");
                }
            }
        }
        self.sync_player();
    }

    // ---- the desk ---------------------------------------------------------------------------

    // ---- the shopping list --------------------------------------------------------------------

    /// The intercom's window; it wakes the screen, whatever it was doing. But what rings in
    /// another room lights no screen up in the night, nor one put to sleep on purpose: no card
    /// then, or without waking it if the timer was asked for from here.
    fn show_intercom(&self, v: Option<&crate::intercom::View>) {
        use crate::intercom::{Cmd, Shown};
        let dark = self.desk.borrow().night_now || self.panel.borrow().keys_asleep;
        let v = v.filter(|v| {
            let unseen = dark && matches!(v.shown, Shown::FarBell { asked: false, .. });
            if unseen {
                self.send(UiEvent::Intercom(Cmd::FarUnseen));
            }
            !unseen
        });
        let far = v.is_some_and(|v| matches!(v.shown, Shown::FarBell { .. }));
        self.intercom_live.set(v.is_some_and(|v| v.shown.live()));
        self.intercom_window.set(v.is_some());
        let Some(v) = v else {
            self.screen.set_intercom(None);
            self.sync_remote();
            return;
        };
        let w = super::IntercomWindow::of(v, &self.locale.borrow(), &self.character_name());
        self.screen.set_intercom(Some(&w));
        self.sync_remote();
        if !(far && self.panel.borrow().keys_asleep) {
            self.motion.borrow_mut().awake.end_sleep();
            self.wake(WakeSource::Conversation);
        }
        self.screen.set_control_open(false);
    }

    // ---- home-companion-brain: the "Ricordi" page and the reminder cards ------------------------------
}

/// Who answers (one brain for now: Home Assistant's Assist pipeline).
const BRAIN: &str = "Home Assistant";
/// How the id of a missed alarm's card starts (its time follows): the body's own card among
/// Home Assistant's.
const MISSED_ALARM: &str = "home-companion-missed-alarm-";

#[cfg(test)]
pub(super) mod tests;
