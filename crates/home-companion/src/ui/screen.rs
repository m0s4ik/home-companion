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
    UpdateView,
};
use crate::alarms::Alarm;
use crate::brain_link::{self, BrainLink, BrainMsg, Upcoming};
use crate::core::{CoreEvent, MirrorInfo, Phase, UiCommand, UiEvent};
use crate::ha::hub::{HubCmd, HubMsg};
use crate::ha::weather::Weather;
use crate::history::History;
use crate::settings::{
    CONVERSATION_MAX_DEFAULT, CONVERSATION_MAX_MAX, CONVERSATION_MAX_MIN, Settings, WakeSensitivity,
};
use crate::settings_model::{self as model, Change};

mod board_ui;
mod brain_ui;
mod camera_ui;
mod control_ui;
mod demo;
mod figure;
mod ha_ui;
mod home_ui;
mod intercom_ui;
mod later_ui;
mod link_ui;
mod panel_ui;
mod poses_ui;
mod radio_ui;
mod remote_ui;
mod room_lock_ui;
pub mod samples;
mod sounds_ui;
mod updates;
mod wire;

use crate::timers::{TimerView, now_unix};
use brain_ui::{memory_answer, more_line};
pub(in crate::ui) use demo::short_date;
pub use demo::{DEMO_STATES, Demo};
use demo::{city_as_weather, demo_cities, demo_events, demo_ha, demo_quotes, event_rows};
pub use figure::load_pose;
use figure::{Look, card_look_of, load_lamp, load_prop, pose_animation};
use home_ui::widget_words;
use link_ui::{config_page, manual_levels, qr_image, wifi_ssid};
pub use link_ui::{find_view, parse_wifi_level, welcome_title};
use serde_json::json;

fn color(c: Rgb) -> Color {
    Color::from_rgb_u8(c.0, c.1, c.2)
}

/// How far (per channel) a pose's background may be from the character's and still count as it.
pub const PLATE_TOLERANCE: u8 = 6;

/// A word of the locale with `{name}` filled in.
fn word(t: &Locale, key: &str, name: &str) -> String {
    t.text(key).replace("{name}", name)
}

/// The choice rows of the Home Assistant page: (kind, label, the one in use) for each kind with
/// something to choose between (two options or more; the model always); "—" when none is in use (the voice: the
/// engine's own default).
fn ha_picks(
    c: &crate::ha::setup::Choices,
    text: impl Fn(&str) -> String,
) -> Vec<(String, String, String)> {
    crate::ha::setup::CHOICES
        .iter()
        .filter(|k| match **k {
            // Also with nothing to choose: which one is in use.
            "model" => c.model.is_some(),
            "room" => !c.of(k).is_empty(),
            _ => c.of(k).len() >= 2,
        })
        .map(|k| {
            let now = c.current_name(k);
            (
                k.to_string(),
                text(&format!("ha_choice_{k}")),
                match (now.is_empty(), *k) {
                    (true, "voice") => text("ha_choice_voice_default"),
                    (true, "model") => text("ha_choice_model_recommended"),
                    (true, _) => "—".into(),
                    _ => now,
                },
            )
        })
        .collect()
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

pub fn set_character<S: Screen>(app: &S, c: &Character, lang: &str) {
    let p = c.phrases(lang);
    app.set_character_name(&c.name);
    app.set_character_background(color(c.background));
    app.set_color_listening(color(c.color(State::Listening)));
    app.set_color_thinking(color(c.color(State::Thinking)));
    app.set_color_speaking(color(c.color(State::Speaking)));
    app.set_color_error(color(c.color(State::Error)));
    app.set_phrase_listening(&p.listening);
    app.set_phrase_thinking(&p.thinking);
    app.set_phrase_error(&p.error);
    app.set_phrase_idle(&p.idle);
}

/// Everything that depends on the language; returns the locale in use (English if `lang`
/// has none).
pub fn set_language<S: Screen>(
    app: &S,
    c: &Character,
    locales: &Path,
    lang: &str,
) -> Result<Locale, String> {
    let text = locale::load_or_english(locales, lang).map_err(|e| e.join("; "))?;
    set_character(app, c, lang);
    set_body_text(app, &text, &c.name);
    let rows: Vec<(String, String, bool)> = c
        .languages()
        .map(|code| {
            let name = locale::load(locales, code).map_or_else(|_| code.to_uppercase(), |l| l.name);
            (code.to_string(), name, code == lang)
        })
        .collect();
    app.set_languages(&rows);
    Ok(text)
}

/// The mouth's box on screen, scaled and placed like the idle pose.
pub fn set_mouth<S: Screen>(app: &S, c: &Character) {
    let (_, crop) = c.pose(State::Idle);
    let scale = app.get_character_height() / crop.height() as f32;
    let left = app.get_character_cx() - crop.width() as f32 * scale / 2.0;
    let top = app.get_character_top();
    app.set_mouth(
        left + (c.mouth.x0 - crop.x0) as f32 * scale,
        top + (c.mouth.y0 - crop.y0) as f32 * scale,
        c.mouth.width() as f32 * scale,
        c.mouth.height() as f32 * scale,
    );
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

/// Screen state and pose of a phase.
/// How long a reflex's nod stays on the home.
const NOD_FOR: Duration = Duration::from_secs(3);
/// How long the satisfied pose stays after a job went well.
const SATISFIED_FOR: Duration = Duration::from_secs(10);
/// The bow after the Home Assistant setup (the `done` clip): the satisfied pose comes after it.
const BOW: Duration = Duration::from_secs(3);

/// What decides the home's pose besides idle.
#[derive(Debug, Clone, Copy, Default)]
struct HomeMoment {
    linking: bool,
    working: bool,
    satisfied: bool,
    nod: bool,
}

fn home_state_of(m: HomeMoment) -> State {
    if m.linking {
        State::Link
    } else if m.working {
        State::Working
    } else if m.satisfied {
        State::Satisfied
    } else if m.nod {
        State::Nod
    } else {
        State::Idle
    }
}

fn view(p: Phase) -> (&'static str, State) {
    match p {
        Phase::Home => ("home", State::Idle),
        Phase::Offline => ("home", State::Offline),
        Phase::Ringing => ("ringing", State::TimerFinished),
        Phase::Listening => ("listening", State::Listening),
        Phase::Thinking => ("thinking", State::Thinking),
        Phase::Speaking => ("speaking", State::Speaking),
        Phase::Error => ("error", State::Error),
    }
}

/// Screen state (companion.slint) → pose, for the debug keys 1-5.
fn character_state(screen: &str) -> State {
    match screen {
        "listening" => State::Listening,
        "thinking" => State::Thinking,
        "speaking" => State::Speaking,
        "error" => State::Error,
        "ringing" => State::TimerFinished,
        _ => State::Idle,
    }
}

/// How often the installer's status is read, for how an install ends…
const UPDATE_WATCH: Duration = Duration::from_secs(3);
/// … and while it installs: its restart is announced seconds before.
const UPDATE_WATCH_INSTALLING: Duration = Duration::from_millis(500);
/// How long the volume HUD stays after the last key.
pub const VOLUME_BAR: Duration = Duration::from_secs(2);
/// How long the card of the microphone's switch stays.
pub const MIC_CARD: Duration = Duration::from_millis(2500);
/// The controls over a mirrored screen that fills the panel stay this long after a touch
/// (as the home button over Home Assistant's view).
pub const MIRROR_CHROME: Duration = Duration::from_secs(4);
/// Mirroring on and no frame for this long: the decoder is stuck, the session is closed.
pub const MIRROR_NO_FRAME: Duration = Duration::from_secs(8);
/// A desk page left alone goes back home after this.
pub const PAGE_IDLE: Duration = Duration::from_secs(60);
/// The camera thread's answer: the photo, small enough for the screen, or why not.
type PhotoRx = std::sync::mpsc::Receiver<Result<SharedPixelBuffer<Rgba8Pixel>, String>>;
/// The gallery's thumbnails, from their thread.
type ThumbsRx = std::sync::mpsc::Receiver<Vec<SharedPixelBuffer<Rgba8Pixel>>>;
/// A shopping item tapped stays ticked this long, and a second tap takes it back.
pub const SHOP_UNDO: Duration = Duration::from_secs(5);
/// The camera page goes home after this long without a touch or a photo.
pub const CAMERA_IDLE: Duration = Duration::from_secs(120);
/// The countdown before a photo (seconds).
pub const COUNTDOWN: u64 = 3;

/// How long the photo just taken stays in the camera's frame before the mirror comes back.
pub const SHOT_SHOWN: Duration = Duration::from_secs(4);
/// The "Annulla" chip after a timer or an alarm is removed.
pub const UNDO: Duration = Duration::from_secs(5);
/// The last long answer stays as a card this long.
pub const ANSWER_CARD: Duration = Duration::from_secs(5 * 60);
/// The next alarm shows at night if it rings within this many minutes.
pub const NIGHT_ALARM_MINUTES: u32 = 12 * 60;
/// The character at night without a pose of its own: its idle pose this bright on the
/// background.
pub const NIGHT_DIM: f32 = 0.18;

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
    /// Settings → Suspend is offered (suspend.rs, `available`; always in the simulator).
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
    /// The brain's socket ([`brain_link::socket_path`]; never opened by `--state`).
    pub brain: PathBuf,
}

/// A sheet decoded only while it is needed: being decoded, and whether it is wanted (its clips
/// are dropped when they come after it was no longer needed).
#[derive(Default)]
struct Lazy {
    incoming: Option<Receiver<Clip>>,
    on: bool,
}

/// The animation side of the UI.
struct Motion {
    seq: Sequencer,
    clips: HashMap<&'static str, Arc<Clip>>,
    incoming: Option<Receiver<Clip>>,
    /// The sheets of [`LAZY_CLIPS`], in the same order.
    lazy: [Lazy; 5],
    /// The sheet of the pose of Home Assistant's cards, being decoded.
    pose_incoming: Option<Receiver<Clip>>,
    playhead: Option<Playhead>,
    /// The picture a clip fades in over (`Show::Fade`): what was on screen when it started.
    fade_from: Option<Vec<u8>>,
    shown: Show,
    awake: Awake,
    backlight: Backlight,
    /// Start-up: until when the loading animation may play (None = over).
    loading_until: Option<Instant>,
    /// Frames presented and their CPU time, for the stats line.
    presented: u64,
    present_time: Duration,
}

/// The downloaded poses' pictures read so far, by name (None: not downloaded).
type PosePictures = HashMap<String, Option<Image>>;

/// Settings → Poses as the downloads' thread told it last.
#[derive(Debug, Default)]
struct PoseView {
    /// The catalogue's poses of the character (None: not read yet), or why it could not be read.
    catalogue: Option<Result<Vec<crate::poses::Pose>, String>>,
    /// The pose being downloaded.
    busy: Option<String>,
    /// The last failure: (pose, why).
    failed: Option<(String, String)>,
}

/// Something removed by touch, kept for [`UNDO`] before it is really gone.
#[derive(Debug, Clone)]
enum Undo {
    Timer(String),
    Alarm(u32),
    /// A note of the board (the brain's id).
    Note(i64),
}

/// Freed sheets are many small blocks: glibc keeps them for later unless asked (`malloc_trim`).
fn give_back_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim only releases free heap memory; no pointer is involved.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// The night's animations: decoded from a little before the night to a little after it, freed
/// by day (their sheet is the largest).
const NIGHT_CLIPS: [&str; 3] = ["fall_asleep", "sleeping", "wake_from_sleep"];
/// The settings pages' animations: decoded while a settings page is open (and until
/// `settings_out` has played), freed after.
const SETTINGS_CLIPS: [&str; 3] = ["settings_in", "settings_hold", "settings_out"];
/// The Home Assistant page's animations (the laptop): the same, with that page.
const HA_CLIPS: [&str; 6] = [
    "ha_in",
    "ha_hold",
    "ha_type_in",
    "ha_type",
    "ha_type_out",
    "ha_out",
];
/// The pull at the cord of the microphone's lamp: the same, from the switch to its end.
const CORD_CLIPS: [&str; 1] = [anim::CORD];
/// The plug of the link pages: the same, with those pages.
const LINK_CLIPS: [&str; 3] = ["link_in", "link_hold", "link_out"];
/// A job gone well: the same, while it lasts (it comes after a bow: the time to decode it).
const SATISFIED_CLIPS: [&str; 3] = ["satisfied_in", "satisfied_hold", "satisfied_out"];
/// The sheets decoded only while they are needed ([`Sequencer::uses`]). The nod's (4 MB) is
/// kept: it comes at once after a reflex, often.
const LAZY_CLIPS: [&[&str]; 5] = [
    &SETTINGS_CLIPS,
    &HA_CLIPS,
    &CORD_CLIPS,
    &LINK_CLIPS,
    &SATISFIED_CLIPS,
];
/// The install under way on a device held to its room: the Updates page's steps, with none of its
/// buttons, so it needs no PIN. It is there only while they go on ([`Ui::watch_update`]).
const UPDATING: &str = "updating";
/// The settings pages: Settings and the pages under it.
const SETTINGS_PAGES: [&str; 8] = [
    "settings",
    "language",
    "screen",
    "panel",
    "update",
    UPDATING,
    "poses",
    room_lock_ui::PAGE,
];
/// One of [`LAZY_CLIPS`].
fn lazy_clip(name: &str) -> bool {
    LAZY_CLIPS.iter().any(|g| g.contains(&name))
}

/// A page where the character has its own animation over idle (the settings pages, More, the
/// Home Assistant page): no card's pose there, and of the moment's only the link and a job
/// (`Ui::home_state`).
fn paged(page: &str) -> bool {
    SETTINGS_PAGES.contains(&page) || matches!(page, "altro" | "widgets" | "ha")
}

/// How long before and after the night hours its animations are kept.
const NIGHT_MARGIN_S: i64 = 10 * 60;

/// A reminder full screen: its id, since when, the time it was for ("15:00").
struct Notice {
    id: i64,
    since: Instant,
    when: String,
    /// The last time it sounded.
    sounded: Instant,
}

/// The screen stays bright this long for it, and again after each reminding sound (then it
/// dims like the home, the words stay until OK or "in 10 min").
pub const NOTICE_BRIGHT: Duration = Duration::from_secs(60);
/// Until OK (or "stop"), the reminder sounds again this often for its first minutes, then
/// every NOTICE_AGAIN_LATER (nobody home: not every 20 s for hours). By day only; the brain
/// also says it once after two minutes through Home Assistant.
pub const NOTICE_AGAIN: Duration = Duration::from_secs(15);
pub const NOTICE_AGAIN_FOR: Duration = Duration::from_secs(5 * 60);
pub const NOTICE_AGAIN_LATER: Duration = Duration::from_secs(3 * 60);
/// "In 10 min".
pub const NOTICE_SNOOZE_MIN: i64 = 10;

/// What the desk shows besides the core's phase.
#[derive(Default)]
struct Desk {
    /// (name, kind) of what rings.
    ringing: Vec<(String, String)>,
    ringing_since: Option<Instant>,
    timers: Vec<TimerView>,
    alarms: Vec<Alarm>,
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
    /// Do not disturb (UiCommand::DoNotDisturb).
    dnd: Cell<Dnd>,
    /// The browser panel (panel_ui.rs): who is let in, and what the screen shows of it. Apart:
    /// the sessions are borrowed while a request is answered, the rest is drawn meanwhile.
    panel_sessions: RefCell<crate::panel::sessions::Sessions>,
    panel: RefCell<panel_ui::PanelUi>,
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
    /// Settings → Poses: the downloads' thread (src/poses.rs), and what it said last.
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
    /// The intercom's widget (intercom_ui.rs): the other rooms, the last message.
    intercom: RefCell<crate::intercom::Home>,
    /// The intercom's window is a call's or a recording's (crate::intercom::Shown::live).
    intercom_live: Cell<bool>,
    /// The intercom's window is on the screen, whatever it tells.
    intercom_window: Cell<bool>,
    this: RefCell<Weak<Self>>,
}

/// Settings changed within this are written together.
const SETTINGS_WRITE_AFTER: Duration = Duration::from_secs(1);

impl<S: Screen> Ui<S> {
    /// The settings changed since the last write, written now.
    pub fn flush_settings(&self) {
        let pending = std::mem::take(&mut *self.settings_pending.borrow_mut());
        if let Some(s) = &self.settings {
            for c in &pending {
                model::save(s, c);
            }
        }
        self.settings_timer.stop();
    }

    /// A value still waiting to be written, for the keys the screen does not hold.
    fn pending_value(&self, key: &str) -> Option<serde_json::Value> {
        self.settings_pending
            .borrow()
            .iter()
            .rev()
            .find_map(|c| match (key, c) {
                ("update_prerelease", Change::UpdatePrerelease(on)) => Some(json!(on)),
                ("lists", Change::Lists(l)) => Some(json!(l)),
                ("calendars", Change::Calendars(l)) => Some(json!(l)),
                _ => None,
            })
    }
}

impl<S: Screen> model::Host for Ui<S> {
    fn settings(&self) -> Option<&Settings> {
        self.settings.as_ref()
    }

    /// What the screen holds now: every change is applied at once and written a second later.
    fn live(&self, key: &str) -> Option<serde_json::Value> {
        let (on, start, end) = self.desk.borrow().night;
        let hub = self.hub_tx.borrow().is_some();
        Some(match key {
            "volume" => json!(self.volume.get()),
            "language" => json!(self.locale.borrow().code),
            "widgets" => json!(
                self.widget_on
                    .borrow()
                    .iter()
                    .map(|k| k.key())
                    .collect::<Vec<_>>()
            ),
            "widgets_every" => json!(self.widget_every_secs().to_string()),
            "widgets_currency" => json!(self.widget_currency.borrow().clone()),
            "check_openings" => json!(self.widget_ha.borrow().openings),
            "check_batteries" => json!(self.widget_ha.borrow().batteries),
            "widget_order" => json!(
                self.widget_order
                    .borrow()
                    .iter()
                    .map(|k| k.key())
                    .collect::<Vec<_>>()
            ),
            "night_on" => json!(on),
            "night_start" => json!(start),
            "night_end" => json!(end),
            "home_compact" => json!(self.home_compact.get()),
            "wake_sensitivity" => {
                json!(WakeSensitivity::from_step(self.screen.get_wake_step()).key())
            }
            "keep_conversations" => json!(self.history.borrow().keeps()),
            "conversation_mode" => json!(self.screen.get_conversation_mode()),
            "conversation_max" => json!(self.screen.get_conversation_max()),
            "lists" if hub => json!(self.choice.borrow().lists),
            "calendars" if hub => json!(self.choice.borrow().calendars),
            "panel" => json!(self.panel.borrow().on),
            // Not held by the screen: the file (or a change still to write, below).
            _ => return self.pending_value(key),
        })
    }

    fn save(&self, change: &Change) {
        if self.settings.is_none() {
            return;
        }
        {
            let mut p = self.settings_pending.borrow_mut();
            // The latest of each kind (of each page for a page's list): Night and Widgets
            // carry their whole section; a page added or removed is never dropped.
            p.retain(|c| !c.replaced_by(change));
            p.push(change.clone());
        }
        if let Some(me) = self.this.borrow().upgrade() {
            let w = Rc::downgrade(&me);
            self.settings_timer
                .start(TimerMode::SingleShot, SETTINGS_WRITE_AFTER, move || {
                    if let Some(ui) = w.upgrade() {
                        ui.flush_settings();
                    }
                });
        } else {
            self.flush_settings();
        }
    }

    fn dynamic_options(&self, key: &str) -> Vec<(String, String)> {
        match key {
            "language" => self
                .character
                .languages()
                .map(|code| {
                    let name = locale::load(&self.opts.locales, code)
                        .map_or_else(|_| code.to_uppercase(), |l| l.name);
                    (code.to_string(), name)
                })
                .collect(),
            "lists" => self.choice.borrow().known.todo.clone(),
            "calendars" => self.choice.borrow().known.calendar.clone(),
            _ => Vec::new(),
        }
    }

    fn apply(&self, change: Change) {
        self.apply_setting(change);
        // A change from the panel shows on the open page; the screen's own as well.
        self.refresh_settings();
    }
}

/// The nightly tidy-up's line on the "Ricordi" page.
fn tidy_line(l: &Locale, tidy: &serde_json::Value) -> String {
    match tidy.get("at").and_then(serde_json::Value::as_i64) {
        Some(at) if tidy["skipped"].as_str().unwrap_or("").is_empty() => {
            let n = |k: &str| tidy[k].as_u64().unwrap_or(0).to_string();
            l.text("tidy_line")
                .replace("{t}", &local_hm(at).0)
                .replace("{merged}", &n("merged"))
                .replace("{updated}", &n("updated"))
                .replace("{retired}", &n("invalidated"))
        }
        _ => l.text("tidy_none").to_string(),
    }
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

/// A house event of the brain, gathered while its messages are read (BrainMsg).
enum HouseEvent {
    Done(i64, String, bool),
    /// A question: id, text, the devices' names, expires_at (unix s), whether only the PIN is
    /// a yes, whether it is about a command for later, whether to cancel it.
    Ask(i64, String, Vec<String>, i64, bool, bool, bool),
    /// A spoken yes received: id, until_ms.
    Pending(i64, i64),
    /// The question is over: id, answered (yes/no) or not, via, the devices that failed.
    AskOver(i64, Option<bool>, String, Vec<String>),
    /// Something about a command for later (later_ui.rs).
    Later(brain_link::Later),
    /// A new subscription: the question on screen is forgotten (the brain replays it).
    Resubscribed,
    /// The brain went away: what it was carrying out will not be heard of.
    BrainGone,
    View(brain_link::View),
    Photo,
}

/// Whether `hour` is in the night hours `start..end` (they may cross midnight).
pub fn is_night(hour: u32, on: bool, start: u32, end: u32) -> bool {
    on && if start <= end {
        hour >= start && hour < end
    } else {
        hour >= start || hour < end
    }
}

/// A pose drawn on `bg` at `alpha` (night): the same picture, darker, still opaque.
fn dim(image: &Image, bg: Rgb, alpha: f32) -> Image {
    let Some(buf) = image.to_rgba8() else {
        return image.clone();
    };
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(buf.width(), buf.height());
    let mix = |c: u8, b: u8| (b as f32 + (c as f32 - b as f32) * alpha).round() as u8;
    for (o, p) in out.make_mut_slice().iter_mut().zip(buf.as_slice()) {
        *o = Rgba8Pixel {
            r: mix(p.r, bg.0),
            g: mix(p.g, bg.1),
            b: mix(p.b, bg.2),
            a: p.a,
        };
    }
    Image::from_rgba8(out)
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
        let compact = match &opts.demo {
            Some(d) => d.compact,
            None => settings.as_ref().is_some_and(Settings::home_compact),
        };
        // The widget's pages and interval (More → Widgets); the demos: all, 20 s.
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
        // Settings → Poses: from the releases of the updates' repository, into the state.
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
            ha_setup: RefCell::new(None),
            ha_page: RefCell::new(ha_ui::HaPage::default()),
            usage_estimate: RefCell::new(None),
            usage_precise: RefCell::new(None),
            usage_asked: Cell::new(None),
            ha_keep: Cell::new(None),
            home_compact: Cell::new(compact),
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
            dnd: Cell::new(Dnd::default()),
            room_lock: RefCell::new(room_lock_ui::LockUi::new(
                opts_state_dir.as_deref().filter(|_| !demo),
            )),
            panel_sessions: panel_ui::load_sessions(opts_state_dir.as_deref()),
            panel: RefCell::new(panel_ui::PanelUi::new(opts_panel, panel_on)),
            remote: RefCell::new(remote_ui::RemoteUi {
                on: remote_on,
                confirm: remote_confirm,
                ..Default::default()
            }),
            settings_pending: RefCell::new(Vec::new()),
            settings_timer: Timer::default(),
            lamp,
            lamp_drawn: Cell::new((0, 0, None)),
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
        if matches!(e, UiEvent::Reminder) && self.dnd_on() {
            log::debug!("do not disturb: no card sound");
            return;
        }
        let _ = self.core.send(CoreEvent::Ui(e));
    }

    fn dnd_on(&self) -> bool {
        self.dnd.get().active(now_unix() as u64)
    }

    /// The home's cards: three, four on the compact home.
    fn max_cards(&self) -> usize {
        if self.home_compact.get() {
            cards::MAX_CARDS_COMPACT
        } else {
            cards::MAX_CARDS
        }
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
        let (show, moving) = {
            let mut m = self.motion.borrow_mut();
            // "Casa" or a mirrored screen covers the home: the character stays still, the
            // backlight bright.
            let casa = super::webview::visible() || self.mirror_shown();
            let awake = m.awake.is_awake(now) && !casa;
            let show = m.seq.show(now, awake);
            let dim_home = !casa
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
            // Night, or do not disturb: the night's ceiling (the view excepted).
            if (night || self.dnd_on()) && !casa {
                levels = levels.min(self.opts.screen.night_levels);
            }
            let level = if m.awake.is_asleep() && !casa {
                0
            } else {
                levels.level(dim_home, awake)
            };
            (show, (m.seq.moving_now(now, awake), level))
        };
        let (moving, level) = moving;
        if self.opts.demo.is_none() {
            super::backlight::set_screen_off(level == 0);
            self.backlight_to(level);
        }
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

    /// The backlight towards `level`: a fade (backlight.rs, [`FADE`]), at once to and from 0.
    fn backlight_to(&self, level: u32) {
        let now = Instant::now();
        let current = self.motion.borrow().backlight.current();
        let target = self.fade.get().map_or(current, |f| Some(f.to));
        if target == Some(level) {
            return;
        }
        match current {
            Some(c) if c != 0 && level != 0 && self.backlight_known() => {
                let from = self.fade.get().map_or(c, |f| f.at(now).0);
                self.fade.set(Some(Fade {
                    from,
                    to: level,
                    start: now,
                }));
                if !self.fade_timer.running() {
                    let ui = self.this.borrow().clone();
                    self.fade_timer.start(
                        TimerMode::Repeated,
                        Duration::from_millis(40),
                        move || {
                            if let Some(ui) = ui.upgrade() {
                                ui.fade_step();
                            }
                        },
                    );
                }
            }
            _ => {
                self.fade.set(None);
                self.fade_timer.stop();
                self.motion.borrow_mut().backlight.set(level);
            }
        }
    }

    /// A real backlight (a fade on a missing one would only fill the log).
    fn backlight_known(&self) -> bool {
        !self.opts.screen.backlight.is_empty()
    }

    fn fade_step(&self) {
        let Some(f) = self.fade.get() else {
            self.fade_timer.stop();
            return;
        };
        let (level, done) = f.at(Instant::now());
        let mut m = self.motion.borrow_mut();
        m.backlight.set_quiet(level);
        drop(m);
        if done {
            // The end of the fade is the one logged.
            log::info!(event = "backlight", level = level as u64, from = f.from as u64; "backlight {level} (faded from {})", f.from);
        }
        if done {
            self.fade.set(None);
            self.fade_timer.stop();
        }
    }

    /// A new reading of the light sensor, if any (every 2 s): the levels follow it.
    fn feed_light(&self) {
        let Some((seq, lux)) = super::light::lux() else {
            return;
        };
        if seq == self.lux_seq.replace(seq) {
            return;
        }
        let changed = self.auto.borrow_mut().as_mut().and_then(|a| a.feed(lux));
        if let Some(l) = changed {
            log::info!(
                event = "auto_brightness", lux = lux as f64, idle = l.idle, active = l.active;
                "auto brightness: {lux:.1} lux → idle {}, active {}", l.idle, l.active
            );
            self.step();
        }
    }

    /// Puts `show` on the screen if it changed.
    fn present(&self, show: Show) {
        let t = Instant::now();
        let mut guard = self.motion.borrow_mut();
        let m = &mut *guard;
        if show == m.shown {
            return;
        }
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
        let changed = p.seek(index) || new_clip || step.is_some();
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

    /// The backlight level written last (for the stats line and the tests).
    pub fn backlight_level(&self) -> Option<u32> {
        self.motion.borrow().backlight.current()
    }

    /// The controls over the mirrored screen: shown now, hidden [`MIRROR_CHROME`] after the
    /// last touch (the demos keep them).
    fn poke_mirror(&self) {
        self.screen.set_mirror_chrome(true);
        if self.opts.demo.is_some() {
            return;
        }
        let ui = self.this.borrow().clone();
        self.mirror_timer
            .start(TimerMode::SingleShot, MIRROR_CHROME, move || {
                if let Some(ui) = ui.upgrade() {
                    ui.screen.set_mirror_chrome(false);
                }
            });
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

    /// Applies a command of the core (ignored in demo mode, except screenshots).
    /// Takes the mirrored screen's waiting frames (every UI tick while a sender mirrors): the
    /// newest is shown; a new size (the sender rotated) lays the page out again.
    pub fn poll_mirror(&self) {
        let stuck = self
            .mirror
            .borrow()
            .as_ref()
            .is_some_and(|m| m.stuck(MIRROR_NO_FRAME));
        if stuck {
            log::warn!(event = "mirror", state = "stuck"; "mirroring: no frame in {} s, the session is closed (the sender can start again)", MIRROR_NO_FRAME.as_secs());
            if let Some(mut m) = self.mirror.borrow_mut().take() {
                m.disconnect("no frame");
            }
            let _ = self.core.send(CoreEvent::Ui(UiEvent::MirrorStop));
            return;
        }
        let frame = self.mirror.borrow_mut().as_mut().and_then(|m| m.poll());
        let Some((img, w, h)) = frame else { return };
        let info = self.desk.borrow().mirror.clone();
        if let Some(i) = info.filter(|i| (i.width, i.height) != (w, h)) {
            self.set_mirror(Some(MirrorInfo {
                width: w,
                height: h,
                ..i
            }));
        }
        self.screen.set_mirror_frame(img);
    }

    pub fn apply(&self, cmd: UiCommand) {
        if self.opts.demo.is_some() && !matches!(cmd, UiCommand::Screenshot(_)) {
            return;
        }
        match cmd {
            UiCommand::View(p) => self.show(p),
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
            }
            UiCommand::Alarms(list) => {
                self.desk.borrow_mut().alarms = list;
                self.refresh_timers();
            }
            UiCommand::AlarmMissed(time) => {
                let card = {
                    let l = self.locale.borrow();
                    crate::ha::events::HaCard {
                        // The same alarm missed again takes the place of its card.
                        id: Some(format!("{MISSED_ALARM}{time}")),
                        title: Some(l.text("alarm_missed_title").replace("{time}", &time)),
                        text: l.text("alarm_missed_text").to_string(),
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
            UiCommand::Suspending => {
                self.remote_suspended(true);
                self.lock_away("suspended");
                self.screen.set_settings_open(false);
                self.motion.borrow_mut().awake.sleep(Instant::now());
                self.step();
            }
            UiCommand::Resumed => {
                self.remote_suspended(false);
                self.wake(WakeSource::Resume);
                self.screen.window().request_redraw();
            }
            UiCommand::NoticeStop => {
                log::info!(event = "reminder_notice"; "reminder: stop word, as its OK");
                self.notice_done(false);
            }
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
            UiCommand::MusicSpectrum(b, p) => self.screen.set_music_spectrum(&b, &p),
            // What plays reaches the music's card through `Music` too; the radio's own pages and
            // its widget are radio_ui.rs's.
            UiCommand::Radio(e) => self.on_radio_event(e),
            // The background sounds' status and refusals (crate::sounds, its contract at the
            // top): the widget and the Sounds page (sounds_ui.rs).
            UiCommand::Sounds(e) => self.on_sounds_event(e),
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
                if let Err(e) = save_png(&self.screen, &path) {
                    log::warn!("screenshot: {e}");
                }
            }
        }
    }

    /// A screen-mirroring session started, changed size or ended (UiCommand::Mirror): the page
    /// opens over what was on screen (Home Assistant's view and the control center close), and
    /// closes back to it at the end; while the user is home a card brings it back.
    fn set_mirror(&self, m: Option<MirrorInfo>) {
        if m.is_some() && self.desk.borrow().mirror.is_none() {
            // What was behind the PIN is not under it, nor what its end comes back to.
            self.lock_away("mirroring");
        }
        let page = self.screen.get_page();
        let was = self.desk.borrow().mirror.is_some();
        let back = self.desk.borrow().mirror_back.clone();
        let next = super::mirror::page_on_change(was, m.as_ref(), &page, &back);
        match &m {
            Some(i) => {
                log::info!(event = "mirror"; "mirroring {} {}x{}", i.source, i.width, i.height);
                if !was {
                    self.desk.borrow_mut().mirror_back = super::mirror::back_page(&page);
                    self.screen.set_face(self.face());
                    self.screen.set_control_open(false);
                    if super::webview::visible() {
                        super::webview::request_home();
                    }
                    // The user is looking at the phone's picture: bright at once.
                    self.wake(WakeSource::Setup);
                    self.poke_mirror();
                }
                self.screen.set_mirror(true, &i.source, i.width, i.height);
            }
            None => {
                if was {
                    log::info!(event = "mirror"; "mirroring over");
                }
                self.screen.set_mirror(false, "", 0, 0);
                // The last picture goes: the next session starts on its own "waiting" line.
                self.screen.set_mirror_frame(Image::default());
            }
        }
        self.desk.borrow_mut().mirror = m;
        self.show_music();
        if let Some(p) = next {
            self.screen.set_page(&p);
        }
        self.refresh_home();
        self.step();
    }

    /// The music strip: AirPlay music, not the sound of a mirrored screen.
    fn show_music(&self) {
        let d = self.desk.borrow();
        self.screen
            .set_music(d.music.as_ref().filter(|_| d.mirror.is_none()));
    }

    /// The mirrored screen is the page on screen (it keeps the backlight up, like "Casa").
    fn mirror_shown(&self) -> bool {
        self.desk.borrow().mirror.is_some() && self.screen.get_page() == super::mirror::PAGE
    }

    // ---- the desk ---------------------------------------------------------------------------

    /// Everything on the desk (start, language, a setting).
    fn refresh_desk(&self) {
        self.refresh_home();
        self.refresh_radio();
        self.refresh_sounds();
        self.refresh_intercom_page();
        self.refresh_timers();
        self.refresh_chat();
        self.refresh_settings();
        self.refresh_tiles();
        self.refresh_ringing();
        self.render_usage();
        let l = self.locale.borrow();
        let wifi = std::fs::read_to_string("/sys/class/net/wlan0/operstate")
            .map(|s| s.trim() == "up")
            .unwrap_or(false);
        if self.opts.demo.is_none() {
            let ha = self
                .opts
                .ha_host
                .as_deref()
                .map_or(String::new(), |h| l.text("setup_ha").replace("{host}", h));
            let wifi = match (wifi, self.wifi_name.borrow().as_deref()) {
                (true, Some(name)) => l.text("wifi_named").replace("{ssid}", name),
                (true, None) => l.text("wifi_on").to_string(),
                (false, _) => l.text("wifi_off").to_string(),
            };
            self.screen.set_setup(&wifi, &ha);
        }
    }

    /// Timers without the one waiting for its undo chip.
    fn visible_timers(&self) -> Vec<TimerView> {
        let d = self.desk.borrow();
        d.timers
            .iter()
            .filter(|t| !matches!(&d.undo, Some(Undo::Timer(id)) if *id == t.id))
            .cloned()
            .collect()
    }

    /// A page's list emptied (a page just added).
    fn clear_page_list(&self, p: WidgetPage) {
        match p.kind {
            WidgetKind::Quotes => self.widget_quotes.borrow_mut().set(p.n, Vec::new()),
            WidgetKind::Cities => self.widget_cities.borrow_mut().set(p.n, Vec::new()),
            WidgetKind::Sensors => self.widget_sensors.borrow_mut().set(p.n, Vec::new()),
            _ => {}
        }
    }

    /// A page's list changed (or a page with its list gone): the feeds fetch every page's
    /// items once, Home Assistant is asked for every page's sensors.
    fn lists_changed(&self) {
        let sensors = self.widget_sensors.borrow().union(|s| s.clone());
        self.widget_ha.borrow_mut().sensors = sensors;
        self.send_widget_want();
        self.configure_feeds();
        self.apply_feeds();
        self.refresh_widget_settings();
        self.refresh_home();
    }

    fn refresh_ringing(&self) {
        let d = self.desk.borrow();
        let l = self.locale.borrow();
        let (name, kind) = d
            .ringing
            .first()
            .cloned()
            .unwrap_or_else(|| ("Timer".into(), "timer".into()));
        let since = d.ringing_since.map_or(0, |t| t.elapsed().as_secs());
        let since = l
            .text("ready_since")
            .replace("{t}", &format!("{}:{:02}", since / 60, since % 60));
        self.screen.set_ringing(&name, &since, kind == "alarm");
    }

    fn refresh_timers(&self) {
        let l = self.locale.borrow();
        let timers = self.visible_timers();
        let rows: Vec<TimerLineView> = timers
            .iter()
            .map(|t| TimerLineView {
                id: t.id.clone(),
                name: t.name.clone(),
                detail: if t.paused {
                    l.text("paused").to_string()
                } else {
                    l.text("ends_at")
                        .replace("{t}", &local_hm(t.due_unix as i64).0)
                },
                left: t.left.clone(),
                remaining: t.fraction,
                paused: t.paused,
            })
            .collect();
        self.screen.set_timer_rows(&rows);
        let d = self.desk.borrow();
        let alarms: Vec<AlarmLineView> = d
            .alarms
            .iter()
            .filter(|a| !matches!(d.undo, Some(Undo::Alarm(id)) if id == a.id))
            .map(|a| AlarmLineView {
                id: a.id,
                time: a.time(),
                days: crate::alarms::days_text(a.days, &l.days, |k| l.text(k).to_string()),
                on: a.on,
            })
            .collect();
        self.screen.set_alarm_rows(&alarms);
        let undo = match &d.undo {
            Some(Undo::Timer(_)) => l.text("timer_cancelled"),
            Some(Undo::Alarm(_)) => l.text("alarm_deleted"),
            Some(Undo::Note(_)) => l.text("note_removed"),
            None => "",
        };
        self.screen.set_undo(undo);
        drop(d);
        drop(l);
        self.refresh_tiles();
    }

    fn refresh_chat(&self) {
        let l = self.locale.borrow();
        let today = local_hm(self.now() as i64).1;
        let lines = self.history.borrow().lines(|t| {
            let (hm, day) = local_hm(t);
            match today - day {
                0 => format!("{} · {hm}", l.text("today")),
                1 => format!("{} · {hm}", l.text("yesterday")),
                _ => {
                    // SAFETY: localtime_r only writes into the struct we pass.
                    let tm = unsafe {
                        let mut tm: libc::tm = std::mem::zeroed();
                        let tt = t as libc::time_t;
                        libc::localtime_r(&tt, &mut tm);
                        tm
                    };
                    format!(
                        "{} {} · {hm}",
                        tm.tm_mday,
                        l.months[tm.tm_mon.clamp(0, 11) as usize]
                    )
                }
            }
        });
        self.screen.set_chat(&lines);
    }

    fn refresh_tiles(&self) {
        let l = self.locale.borrow();
        let chat = self
            .history
            .borrow()
            .exchanges()
            .last()
            .map_or(String::new(), |e| {
                let (hm, day) = local_hm(e.at);
                if day == local_hm(self.now() as i64).1 {
                    l.text("tile_chat_today").replace("{t}", &hm)
                } else {
                    String::new()
                }
            });
        let d = self.desk.borrow();
        let mut parts = Vec::new();
        if !d.timers.is_empty() {
            let n = d.timers.len();
            parts.push(
                l.text(if n == 1 { "tile_timer" } else { "tile_timers" })
                    .replace("{n}", &n.to_string()),
            );
        }
        let alarms = crate::alarms::Alarms::from_list(d.alarms.clone());
        if let Some((a, _)) = alarms.next_within(crate::alarms::Now::at(self.now() as i64), 24 * 60)
        {
            parts.push(l.text("tile_alarm").replace("{t}", &a.time()));
        }
        // What is inside, not the language alone.
        let settings = l.text("tile_settings").to_string();
        self.screen.set_tiles(&chat, &parts.join(" · "), &settings);
        let line = super::radio_view::tile_line(
            self.widget_on.borrow().len(),
            self.radio.borrow().status.as_ref(),
            &|k| l.text(k).to_string(),
        );
        self.screen.set_tile_widgets(&line);
    }

    // ---- the shopping list --------------------------------------------------------------------

    /// Home Assistant's thread (cards, shopping lists): where the screen's ticks and choices
    /// go, and the lists chosen at first (empty = all).
    pub fn set_hub(&self, tx: Sender<HubCmd>, lists: Vec<String>) {
        *self.hub_tx.borrow_mut() = Some(tx);
        self.send_widget_want();
        self.choice.borrow_mut().lists = lists;
        self.choice.borrow_mut().calendars = self
            .settings
            .as_ref()
            .map(|s| s.calendars())
            .unwrap_or_default();
    }

    /// What the widget asks of Home Assistant now: only what the pages that are on show.
    fn widget_want(&self) -> crate::ha::widgets::Want {
        let on = self.widget_on.borrow();
        let w = self.widget_ha.borrow();
        let has = |k: WidgetKind| on.iter().any(|p| p.kind == k);
        let mut want = crate::ha::widgets::Want {
            sensors: if has(WidgetKind::Sensors) {
                w.sensors.clone()
            } else {
                Vec::new()
            },
            player: if has(WidgetKind::Playing) {
                w.player.clone()
            } else {
                String::new()
            },
            people: if has(WidgetKind::Home) {
                w.people.clone()
            } else {
                None
            },
            openings: has(WidgetKind::Check) && w.openings,
            batteries: has(WidgetKind::Check) && w.batteries,
            ..Default::default()
        };
        // The board's tiles: their entities, the wide sensors' days, the Advanced services.
        self.board_want(&mut want);
        want
    }

    fn send_widget_want(&self) {
        if let Some(tx) = self.hub_tx.borrow().as_ref() {
            let _ = tx.send(HubCmd::SetWidgets(self.widget_want()));
        }
    }

    /// Home Assistant's data in the widget's terms: each sensor with its day when it came (the
    /// change against 24 hours ago, never coloured).
    fn apply_ha_widgets(&self) {
        let d = self.ha_widgets.borrow().clone();
        let now = now_unix() as i64;
        let curves = self.ha_curves.borrow();
        let mut data = self.widget_data.borrow_mut();
        data.sensors = d
            .sensors
            .iter()
            .map(|s| {
                let c = curves.get(&s.id);
                widgets::Trend {
                    key: s.id.clone(),
                    name: s.name.clone(),
                    value: s.value,
                    decimals: s.decimals,
                    unit: s.unit.clone(),
                    prev: c.map(|c| c.first),
                    pct: false,
                    points: c.map(|c| c.points.clone()).unwrap_or_default(),
                    low: c.map_or(s.value, |c| c.low.min(s.value)),
                    high: c.map_or(s.value, |c| c.high.max(s.value)),
                    at: now,
                    fresh: i64::MAX / 4,
                    max_age: i64::MAX / 4,
                }
            })
            .collect();
        data.check = d.check.clone();
        // Alfred's own AirPlay has its card already.
        data.playing = d
            .playing
            .clone()
            .filter(|_| self.desk.borrow().music.is_none());
        data.people = d.people.clone();
        drop(data);
        drop(curves);
        if self.screen.get_page() == "to-check" {
            self.refresh_to_check();
        }
        self.refresh_widget();
    }

    /// The intercom's window; it wakes the screen, whatever it was doing.
    fn show_intercom(&self, v: Option<&crate::intercom::View>) {
        self.intercom_live.set(v.is_some_and(|v| v.shown.live()));
        self.intercom_window.set(v.is_some());
        let Some(v) = v else {
            self.screen.set_intercom(None);
            self.sync_remote();
            return;
        };
        let w = super::IntercomWindow::of(v, &self.locale.borrow());
        self.screen.set_intercom(Some(&w));
        self.sync_remote();
        self.motion.borrow_mut().awake.end_sleep();
        self.wake(WakeSource::Conversation);
        self.screen.set_control_open(false);
    }

    /// What Home Assistant's thread says.
    pub fn apply_hub(&self, m: HubMsg) {
        match m {
            HubMsg::Catalog(c) => *self.ha_catalog.borrow_mut() = c,
            HubMsg::Curve(entity, c) => {
                match c {
                    Some(c) => self.ha_curves.borrow_mut().insert(entity, c),
                    None => self.ha_curves.borrow_mut().remove(&entity),
                };
                self.apply_ha_widgets();
            }
            HubMsg::Widgets(d) => {
                *self.ha_widgets.borrow_mut() = d;
                self.apply_ha_widgets();
            }
            HubMsg::Card(ev) => {
                // A card that is `quiet` (an update with fresh values) neither sounds nor wakes.
                let chimes = ev.chimes();
                let changed = self.desk.borrow_mut().ha_cards.apply(ev, Instant::now());
                if changed {
                    // Like a reminder: a soft wake and its sound, by day only.
                    if chimes && !self.desk.borrow().night_now {
                        self.wake(WakeSource::Conversation);
                        self.send(UiEvent::Reminder);
                    }
                    self.refresh_home();
                }
            }
            HubMsg::Link { up, last_seen } => {
                super::webview::set_ha_link(up, last_seen);
                self.board_link(up);
                self.hub_link(up);
                if up {
                    self.rooms_changed();
                }
            }
            HubMsg::RoomsChanged => self.rooms_changed(),
            HubMsg::Intercom(s) => {
                self.send(UiEvent::Intercom(crate::intercom::Cmd::Signal(s)));
            }
            HubMsg::Screen(true) => self.wake(WakeSource::HomeAssistant),
            HubMsg::Screen(false) => self.screen_off_by("Home Assistant"),
            HubMsg::Entities(e) => {
                self.choice.borrow_mut().known = e;
                self.render_choices();
            }
            HubMsg::Lists(active) => {
                {
                    let mut d = self.desk.borrow_mut();
                    d.shopping = (!active.is_empty())
                        .then(|| lists::with_active(d.shopping.as_deref().unwrap_or(&[]), &active));
                }
                self.render_shopping();
                self.refresh_home();
            }
            HubMsg::Items { list, items } => {
                if let Some(l) = self
                    .desk
                    .borrow_mut()
                    .shopping
                    .as_mut()
                    .and_then(|v| v.iter_mut().find(|l| l.entity == list))
                {
                    l.items = items;
                }
                self.render_shopping();
                self.refresh_home();
            }
            HubMsg::Tiles(s) => self.board_states(s),
            HubMsg::Called { id, ok, error } => self.board_called(id, ok, error),
        }
    }

    /// The OK on card `i` of the home, when it is one of Home Assistant's.
    fn ha_card_ok(&self, i: usize) -> bool {
        let nth = {
            let kinds = self.card_kinds.borrow();
            let Some(k) = kinds.get(i) else { return false };
            if !cards::HA_KINDS.contains(k) {
                return false;
            }
            kinds[..i]
                .iter()
                .filter(|k| cards::HA_KINDS.contains(k))
                .count()
        };
        let taken = self.desk.borrow_mut().ha_cards.take_nth(nth);
        let gone = taken.is_some();
        if gone {
            self.refresh_home();
        }
        // Told to Home Assistant (an automation may tick a task off, say): only a real OK, and
        // only for a card that has an id; a channel send, nothing waits for it. The body's own
        // (a missed alarm) is none of its business.
        if let Some(id) = taken
            .and_then(|card| card.id)
            .filter(|id| !id.starts_with(MISSED_ALARM))
            && let Some(tx) = self.hub_tx.borrow().as_ref()
        {
            let _ = tx.send(HubCmd::Fire {
                event_type: crate::ha::events::CARD_OK_EVENT.into(),
                data: crate::ha::events::card_ok_data(&id),
            });
        }
        gone
    }

    /// A tap on a row of Lists and calendars: saved, and the lists change at once.
    fn choice_toggled(&self, id: &str) {
        let mut c = self.choice.borrow().clone();
        if !c.toggle(id) {
            return;
        }
        let change = if id.starts_with("todo.") {
            Change::Lists(c.lists)
        } else {
            Change::Calendars(c.calendars)
        };
        model::commit(self, change);
    }

    fn render_choices(&self) {
        let (todo, cal) = self.choice.borrow().rows();
        self.screen.set_choices(&todo, &cal);
    }

    /// A tap on an item: ticked for [`SHOP_UNDO`], then bought (completed in Home Assistant, gone
    /// from the list); a tap meanwhile takes the tick back (Andrea, 2026-11-16).
    fn shop_done(&self, uid: String) {
        if lists::split_uid(&uid).is_none() {
            return;
        }
        {
            let mut t = self.shop_ticks.borrow_mut();
            if t.remove(&uid).is_none() {
                t.insert(uid, Instant::now());
            }
        }
        self.render_shopping();
        if !self.shop_ticks.borrow().is_empty() && !self.shop_timer.running() {
            let w = self.this.borrow().clone();
            self.shop_timer
                .start(TimerMode::Repeated, Duration::from_millis(500), move || {
                    if let Some(ui) = w.upgrade() {
                        ui.shop_commit(false);
                    }
                });
        }
    }

    /// The ticks whose time is over (all of them with `all`): bought.
    fn shop_commit(&self, all: bool) {
        let due: Vec<String> = {
            let mut t = self.shop_ticks.borrow_mut();
            let due: Vec<String> = t
                .iter()
                .filter(|(_, at)| all || at.elapsed() >= SHOP_UNDO)
                .map(|(u, _)| u.clone())
                .collect();
            for u in &due {
                t.remove(u);
            }
            due
        };
        if self.shop_ticks.borrow().is_empty() {
            self.shop_timer.stop();
        }
        if due.is_empty() {
            return;
        }
        for uid in due {
            let Some((list, item)) = lists::split_uid(&uid) else {
                continue;
            };
            if let Some(v) = self.desk.borrow_mut().shopping.as_mut() {
                lists::remove(v, list, item);
            }
            if let Some(tx) = self.hub_tx.borrow().as_ref() {
                let _ = tx.send(HubCmd::Done {
                    list: list.to_string(),
                    uid: item.to_string(),
                });
            }
        }
        self.render_shopping();
        self.refresh_home();
    }

    fn render_shopping(&self) {
        let d = self.desk.borrow();
        let l = self.locale.borrow();
        match &d.shopping {
            Some(v) => self.screen.set_shopping(
                true,
                &lists::rows(v)
                    .into_iter()
                    .map(|(u, t)| {
                        let k = self.shop_ticks.borrow().contains_key(&u);
                        (u, t, k)
                    })
                    .collect::<Vec<_>>(),
                &l.text("tile_shopping")
                    .replace("{n}", &lists::count(v).to_string()),
            ),
            None => self.screen.set_shopping(false, &[], ""),
        }
    }

    // ---- home-companion-brain: the "Ricordi" page and the reminder cards ------------------------------

    /// "Spegni lo schermo": the backlight off until a touch, a key or the wake word (the
    /// panel stays on: only the backlight goes, as Vol+ and Vol− together do). Over Home
    /// Assistant's view the view closes first.
    fn screen_off(&self) {
        self.screen_off_by("voice");
    }

    fn screen_off_by(&self, by: &str) {
        if self.opts.demo.is_some() {
            return;
        }
        if super::webview::visible() {
            super::webview::request_home();
        }
        self.screen.set_control_open(false);
        self.lock_away("screen off");
        log::info!(event = "screen_sleep", by; "screen: off (asked by {by})");
        self.motion.borrow_mut().awake.sleep(Instant::now());
        self.step();
    }

    /// Do not disturb on until `until` (unix s) or off.
    fn set_dnd(&self, until: Option<u64>) {
        let mut d = self.dnd.get();
        d.set(until);
        self.dnd.set(d);
        log::info!(event = "dnd", on = until.is_some(); "do not disturb {}", if until.is_some() { "on" } else { "off" });
        self.render_dnd();
    }

    /// The line over the clock, the tile, the backlight's ceiling.
    fn render_dnd(&self) {
        let line = match self.dnd_until_hm() {
            Some(hm) => {
                let l = self.locale.borrow();
                format!(
                    "{} · {}",
                    l.text("dnd"),
                    l.text("cc_until").replace("{t}", &hm)
                )
            }
            None => String::new(),
        };
        self.screen.set_dnd(self.dnd_on(), &line);
        self.refresh_control();
        self.step();
    }

    /// Until when do not disturb lasts ("07:00"), None when off.
    fn dnd_until_hm(&self) -> Option<String> {
        let d = self.dnd.get();
        if !d.active(now_unix() as u64) {
            return None;
        }
        d.until().map(|u| local_hm(u as i64).0)
    }

    /// The control center's tile: on until the morning (the night's end hour), or off. Through
    /// the core, as the reflex: it answers with UiCommand::DoNotDisturb.
    fn toggle_dnd(&self) {
        let until = if self.dnd_on() {
            None
        } else {
            let now = now_unix() as i64;
            let end = self.desk.borrow().night.2;
            Some(house::next_hour(now, local_offset(now), end) as u64)
        };
        self.send(UiEvent::DoNotDisturb(until));
    }
}

/// An answer longer than this leaves the bar over Home Assistant's view for Alfred's layout.
pub(crate) const BAR_ANSWER: usize = 70;
/// Who answers (one brain for now: Home Assistant's Assist pipeline).
const BRAIN: &str = "Home Assistant";
/// The dialogs companion.slint draws over Home Assistant's view and the board, not under them.
const OVER_THE_VIEW: [&str; 3] = ["pin", "panel-ask", "remote-ask"];
/// How the id of a missed alarm's card starts (its time follows): the body's own card among
/// Home Assistant's.
const MISSED_ALARM: &str = "home-companion-missed-alarm-";
/// "Now" in demo mode: 2026-11-03 14:25 UTC (tools/shoot-golden.sh runs with TZ=UTC).
const DEMO_NOW: f64 = 1_793_715_900.0;
/// The evening demos' "now": DEMO_NOW + 4 h 45 min = 19:10, after the sample's sunset.
const DEMO_EVENING: f64 = 17_100.0;
/// DEMO_NOW's date.
const DEMO_DATE: &str = "2026-11-03";
/// The demo conversation's second session (seconds after the first).
const SESSION_DEMO: i64 = 24 * 3600;

/// AirPlay's cover art, decoded here and not with `Image::load_from_path`: Slint caches images
/// by path, and every cover is written to the same file. At most 320 px (the page shows 304).
/// What the music page and the home's card show of what plays. AirPlay: the track, "AirPlay ·
/// <sender>"; the radio: the StreamTitle and "Radio · <station>", or the station itself when it
/// sends no title ("Radio" in the screen's language: `radio`).
pub fn music_view(n: &crate::airplay::NowPlaying, untitled: &str, radio: &str) -> MusicView {
    use crate::airplay::MusicSource;
    let (title, source) = match n.kind {
        MusicSource::Radio if n.title.is_empty() => (n.source.clone(), radio.to_string()),
        MusicSource::Radio => (n.title.clone(), format!("{radio} · {}", n.source)),
        MusicSource::AirPlay => (
            if n.title.is_empty() {
                untitled.to_string()
            } else {
                n.title.clone()
            },
            if n.source.is_empty() {
                "AirPlay".into()
            } else {
                format!("AirPlay · {}", n.source)
            },
        ),
    };
    MusicView {
        title,
        artist: n.artist.clone(),
        album: n.album.clone(),
        source,
    }
}

fn load_cover(path: &std::path::Path) -> Option<Image> {
    let bytes = std::fs::read(path).ok()?;
    let img = image::load_from_memory(&bytes)
        .map_err(|e| log::warn!("cover {}: {e}", path.display()))
        .ok()?;
    let rgba = img.thumbnail(320, 320).to_rgba8();
    let (w, h) = rgba.dimensions();
    let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(rgba.as_raw(), w, h);
    Some(Image::from_rgba8(buf))
}

/// The "Scheduled" tile in More: how many reminders and commands for later are to come.
fn scheduled_tile(l: &Locale, n: usize) -> String {
    match n {
        0 => l.text("tile_reminders_none").to_string(),
        n => l.text("tile_reminders").replace("{n}", &n.to_string()),
    }
}

#[cfg(test)]
mod tests;
