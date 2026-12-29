// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The state machine. One thread, one channel: every other thread (Wyoming readers, audio,
//! wake word, UI) sends a [`CoreEvent`]; the core answers Home Assistant through the Wyoming
//! [`wyoming::Sender`], plays through the audio [`audio::Player`] and tells the screen what
//! to show with [`UiCommand`]s. A 1 s tick drives the timers, the deadlines and the stats.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender as ChanSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use audio::{AudioEvent, CaptureFrame, Player, Recorder, SourceId, StreamFormat};
use wyoming::{AudioFormat, Disconnect, Message, ServerEvent};

use crate::alarms::{Alarm, Alarms};
use crate::conversation::{AnswerPolicy, Conversation, Record, Swallow, Trigger};
use crate::cues::Cues;
use crate::reflex::{ReflexEvent, Reflexes};
use crate::settings::{Settings, WakeSensitivity};
use crate::timers::{TimerView, Timers, now_unix};
use crate::volume::{Volume, VolumeRequest};
use reflex::Command as Reflex;
use reflex::proto::Request as ReflexRequest;
use reflex::vad::Vad;
use reflex::verdict::{self as rv, Verdict};

mod intercom;

/// What the screen sends.
#[derive(Debug, Clone, PartialEq)]
pub enum UiEvent {
    /// A control of the screen was pressed: the soft tap sound.
    Tap,
    /// A second of the camera's countdown: the tick (also with do not disturb: it was asked).
    CountdownTick,
    /// A reminder or message card appeared (by day): its soft sound.
    Reminder,
    /// Back home from Home Assistant's view, by the user: its own sound.
    Home,
    /// Something the user waited for worked (linked to Home Assistant): the "ok" sound.
    Success,
    /// Something touched did not work (a board tile's call refused, or a tile's question
    /// refused while another question is open): the error sound.
    Failed,
    /// Something the character says aloud in Home Assistant's voice (Home Assistant's setup is
    /// done: "Tutto pronto"): the success sound now, the words when they come.
    Say(String),
    Talk,
    Stop,
    /// "Falso allarme": Stop, and the wake word's audio kept as a mistake (to train it).
    FalseWake,
    /// The brain's Yes/No question `id` is on the screen (BrainMsg::Confirm): when the character
    /// is still busy with the request that asked it, the microphone opens at once for the
    /// answer, where "sì" and "no" are reflexes.
    Question(i64, String),
    /// The brain's question `id` needs the PIN on the screen (room_lock.rs): its words are said,
    /// the microphone does not open: no spoken answer counts.
    PinQuestion(i64, String),
    /// The brain's question whether to cancel commands for later, as [`UiEvent::Question`] or, with
    /// `pin`, as [`UiEvent::PinQuestion`]: "cancel" said to it is a yes.
    CancelQuestion {
        id: i64,
        text: String,
        pin: bool,
    },
    /// The right PIN was typed for question `id`: its yes, sent to the brain as such.
    PinAnswer(i64),
    /// Yes or No touched on the question `id`: the core sends the answer to the brain.
    QuestionAnswer {
        id: i64,
        yes: bool,
    },
    /// A spoken yes to question `id` was received (BrainMsg::ConfirmPending): its commands run
    /// at `until_ms` (unix ms) unless a no (touched, or Stop) comes first.
    QuestionPending(i64, u64),
    /// The question `id` is off the screen: the brain's `confirm_done` (`yes` Some: answered,
    /// `via` as the brain names it) or the screen's own safety net (`yes` None, `via` "screen").
    QuestionClosed {
        id: i64,
        yes: Option<bool>,
        via: String,
    },
    MessageOk(usize),
    Language(String),
    HomeAssistant,
    Screenshot,
    /// Settings → Suspend, confirmed: the whole device to sleep (suspend.rs).
    Suspend,
    /// Settings → how readily the character answers to his wake word: saved, and applied by the
    /// wake word thread before its next frame.
    WakeSensitivity(WakeSensitivity),
    /// Settings → "Conversation mode" switched (the screen saves it): from the next answer on.
    ConversationMode(bool),
    /// Settings → how many of its windows may follow one another.
    ConversationMax(u32),
    /// Timer e sveglie: a new timer of this many seconds (a local one).
    /// Seconds and what it is for, when said.
    TimerStart(u64, Option<String>),
    /// Pause a running timer or resume a paused one.
    TimerPause(String),
    /// Cancel a timer (after the 5 s the screen gives to change one's mind).
    TimerCancel(String),
    /// A ringing timer or alarm: stop it and ring again in a minute.
    Snooze,
    /// A new alarm: hour, minute, days (bit 0 = Monday; 0 = once).
    AlarmSave(u8, u8, u8),
    AlarmToggle(u32, bool),
    /// Delete an alarm (after the 5 s chip).
    AlarmDelete(u32),
    /// A due reminder is full screen (true) or not any more: the stop word acknowledges it.
    Notice(bool),
    /// A tile of the control center: "airplay" or "mic" (the others are the screen's own).
    ControlTile(String),
    /// The control center's pause/play of AirPlay (a local mute: the sender keeps playing).
    MusicToggle,
    /// The screen's next / previous track.
    MusicNext,
    /// "Interrompi" on the mirroring page.
    MirrorStop,
    /// The brain's "done" card for a house command is on the screen (BrainMsg::Changed).
    HouseDone,
    /// A house command for later was made, and its card is on the screen (BrainMsg::Later): as
    /// [`UiEvent::HouseDone`], but Home Assistant's answer is spoken however short: it says what
    /// and when.
    LaterSet,
    /// After a yes, a command for later was not made (or not cancelled), or a question about one
    /// was not asked: the error sound and these words, once no question waits for its answer.
    LaterNotSet(String),
    /// The control center's "do not disturb": on until this unix time (Some) or off (None), the
    /// same as the reflex.
    DoNotDisturb(Option<u64>),
    MusicPrevious,
    /// The radio (crate::radio, its contract at the top): play, pause, lists, favourites.
    Radio(crate::radio::Command),
    /// The background sounds (crate::sounds, its contract at the top).
    Sounds(crate::sounds::Command),
    /// The intercom (crate::intercom): a signal, a button of its window, the brain's tool.
    Intercom(crate::intercom::Cmd),
}

pub enum CoreEvent {
    Server(ServerEvent),
    /// A detection and the audio before it (wake_thread::CHECK_SAMPLES), for the wake check.
    WakeWord(wakeword::Detection, Vec<i16>),
    /// The wake word faintly heard: the highest probability of the stretch (near_wake).
    WakeNear(f32),
    /// The stop word ("basta", "stop"), while the character thinks, speaks or rings.
    StopWord(wakeword::Detection),
    /// Only while streaming to Home Assistant.
    MicFrame(CaptureFrame),
    Audio(AudioEvent),
    Ui(UiEvent),
    /// A volume key (the keys thread) or, later, Home Assistant (MQTT, M2b).
    Volume(VolumeRequest),
    /// The reflex helper (crates/home-companion/src/reflex.rs).
    Reflex(ReflexEvent),
    /// AirPlay: what plays (crates/home-companion/src/airplay.rs).
    Music(crate::airplay::MusicEvent),
    /// The radio: what plays, the lists asked for, the favourites (crate::radio).
    Radio(crate::radio::Event),
    /// The background sounds: what is on, refusals (crate::sounds).
    Sounds(crate::sounds::Event),
    /// A reflex's answer in Home Assistant's voice (crates/home-companion/src/voice.rs).
    Voice(crate::voice::VoiceReply),
    /// The microphone's switch on the device (the keys thread): on or muted; `initial` = how
    /// it is at start (no card on screen). On the ThinkSmart View it cuts the microphones in
    /// hardware: muted, they give only zeros.
    MicSwitch {
        on: bool,
        initial: bool,
    },
    /// SIGTERM/SIGINT, `--exit-after`, the window closed.
    Quit,
}

/// The phases of the state machine; also what the screen shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Home,
    Listening,
    Thinking,
    Speaking,
    Error,
    /// Home Assistant not connected, not ready yet, or paused: home with the offline pose.
    Offline,
    /// A timer rings: home with the timer_finished pose and an OK card.
    Ringing,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Phase::Home => "home",
            Phase::Listening => "listening",
            Phase::Thinking => "thinking",
            Phase::Speaking => "speaking",
            Phase::Error => "error",
            Phase::Offline => "offline",
            Phase::Ringing => "ringing",
        }
    }

    pub fn parse(s: &str) -> Option<Phase> {
        [
            Phase::Home,
            Phase::Listening,
            Phase::Thinking,
            Phase::Speaking,
            Phase::Error,
            Phase::Offline,
            Phase::Ringing,
        ]
        .into_iter()
        .find(|p| p.name() == s)
    }

    pub fn in_conversation(self) -> bool {
        matches!(self, Phase::Listening | Phase::Thinking | Phase::Speaking)
    }
}

/// What the core tells the screen (plain data: Slint objects stay on the UI thread).
#[derive(Debug, Clone, PartialEq)]
pub enum UiCommand {
    View(Phase),
    Heard(String),
    Answer(String),
    /// The timers, soonest first.
    Timers(Vec<TimerView>),
    /// The alarms, by time of day.
    Alarms(Vec<Alarm>),
    /// This alarm ("07:00") rang to its end and nobody stopped it.
    AlarmMissed(String),
    /// (name, kind): what rings ("timer" or "alarm"), the first one on screen.
    Messages(Vec<(String, String)>),
    /// 72 bars, 0..1.
    Wave(Vec<f32>),
    Screenshot(PathBuf),
    /// The volume changed or a key was pressed: show the bar with this percentage.
    Volume(u8),
    /// The volume as it is (at start): no bar.
    VolumeNow(u8),
    /// The device is about to suspend: screen off now.
    Suspending,
    /// "Spegni lo schermo" (a reflex): the backlight off until a touch, a key or a wake word.
    ScreenOff,
    /// "Fammi una foto" (a reflex): the camera page with its countdown.
    TakePhoto,
    /// "Non disturbare" (a reflex): no sounds nor cards' sounds, the screen dim, until this
    /// unix time (Some) or off again (None).
    DoNotDisturb(Option<u64>),
    /// Back from a suspend: wake and redraw the screen.
    Resumed,
    /// An announcement (a reminder said by Home Assistant) plays: a due reminder on the screen
    /// stays, the voice over it, no conversation screen.
    Announcing(bool),
    /// A reflex was done (the character nods when its home comes back).
    ReflexDone,
    /// "Stop" or "basta" over a due reminder: its OK.
    NoticeStop,
    /// The audio did not start (crate::audio_down; sent by main, not by the core): home says so.
    AudioDown,
    /// A conversation started or ended: Home Assistant is told (`home_companion_conversation`).
    Conversation {
        state: &'static str,
        trigger: &'static str,
        handled_by: Option<&'static str>,
    },
    /// What plays, AirPlay's or the radio's (None: nothing); `playing` false while paused or
    /// muted here.
    Music(Option<crate::airplay::NowPlaying>),
    /// The radio's own events as they come (crate::radio::Event): its pages' lists, favourites
    /// and states. What plays reaches the music page through `Music` too.
    Radio(crate::radio::Event),
    /// The background sounds' events as they come (crate::sounds::Event).
    Sounds(crate::sounds::Event),
    /// The intercom's window (None: closed).
    Intercom(Option<crate::intercom::View>),
    /// What the intercom's widget shows: the other rooms, the last message.
    IntercomHome(crate::intercom::Home),
    /// The music page's spectrum: band levels and peaks, 0..1.
    MusicSpectrum(Vec<f32>, Vec<f32>),
    /// AirPlay screen mirroring: the sender's name and the frames' socket (None = over).
    MirrorVideo(Option<(String, std::path::PathBuf)>),
    /// The mirrored picture's aspect ratio (the frames' padding is cropped).
    MirrorAspect(f32),
    /// What the control center's tiles of the core show: AirPlay (None = off or not installed,
    /// Some(None) = on and waiting, Some(Some(sender)) = playing) and the microphone.
    Control {
        airplay: Option<Option<String>>,
        /// AirPlay takes music only, no screen mirroring (the Echo Show 5).
        airplay_audio_only: bool,
        mic_on: bool,
        /// The device's switch is on mute (the tile cannot turn the microphone back on).
        mic_switch_off: bool,
    },
    /// The microphone's switch was moved (or Talk pressed with it on mute): its card, on or off.
    MicSwitch(bool),
    /// The cloud services' use: today, this month, the last days (usage.rs).
    Usage(crate::usage::View),
    /// A phone or a tablet mirrors its screen here (AirPlay): who and the frame's size; the
    /// page opens when a session starts, a new size (the sender rotated) only re-lays it out.
    /// None: the session is over, the page closes back to where it was. The frames themselves
    /// do not come this way (the transport sets the image on the UI thread).
    Mirror(Option<MirrorInfo>),
}

/// A screen-mirroring session (UiCommand::Mirror).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MirrorInfo {
    /// The sender's name ("iPhone di Andrea").
    pub source: String,
    /// The video frame's size in pixels (at most 1280x800, the sender's aspect ratio).
    pub width: u32,
    pub height: u32,
}

/// Where the microphone frames go (the wake word thread reads it for every frame).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MicMode {
    /// Into the wake word detector.
    Wake = 0,
    /// To the core, which streams them to Home Assistant.
    Stream = 1,
    Off = 2,
}

#[derive(Debug, Default)]
pub struct MicControl {
    mode: AtomicU8,
    reset: AtomicBool,
    /// The stop word detector runs too (the character thinks, speaks, rings or announces).
    stop: AtomicBool,
    /// A wake word sensitivity to apply before the next frame (0: none; 1 + the stepper's -1..=1).
    sensitivity: AtomicU8,
}

impl MicControl {
    pub fn mode(&self) -> MicMode {
        match self.mode.load(Ordering::Acquire) {
            1 => MicMode::Stream,
            2 => MicMode::Off,
            _ => MicMode::Wake,
        }
    }

    pub fn set(&self, m: MicMode) {
        self.mode.store(m as u8, Ordering::Release);
    }

    /// Asks the wake word thread to reset its detector before the next frame.
    pub fn request_reset(&self) {
        self.reset.store(true, Ordering::Release);
    }

    pub fn take_reset(&self) -> bool {
        self.reset.swap(false, Ordering::AcqRel)
    }

    pub fn set_stop_listening(&self, on: bool) {
        self.stop.store(on, Ordering::Release);
    }

    pub fn stop_listening(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    /// Asks the wake word thread to apply this sensitivity before the next frame.
    pub fn set_wake_sensitivity(&self, s: WakeSensitivity) {
        self.sensitivity
            .store((s.step() + 2) as u8, Ordering::Release);
    }

    pub fn take_wake_sensitivity(&self) -> Option<WakeSensitivity> {
        match self.sensitivity.swap(0, Ordering::AcqRel) {
            0 => None,
            v => Some(WakeSensitivity::from_step(v as i32 - 2)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HaLink {
    Disconnected,
    Connected { paused: bool, ready: bool },
}

impl HaLink {
    fn is_connected(&self) -> bool {
        matches!(self, HaLink::Connected { .. })
    }
}

/// The wake check (reflex::wake_check): the phrase to hear in a detection's audio, and the
/// longest wait for the reflex helper's answer.
#[derive(Debug, Clone)]
pub struct WakeCheckCfg {
    pub phrase: String,
    pub timeout: Duration,
    /// A detection this soon after a dropped one stands ([`WAKE_RETRY`]).
    pub retry: Duration,
}

/// Who called and was not heard calls again at once: 2.7, 3.8 and 4.6 s later in the journal of a
/// device (28/12/2026), where the other 9 detections dropped in three days were minutes apart.
/// These seconds are what limits it: in a false detection too the check often hears no other words.
pub const WAKE_RETRY: Duration = Duration::from_secs(8);

/// A detection waiting for the wake check: the frames heard meanwhile are kept for the
/// conversation (people go on speaking right after the name).
struct WakeChecking {
    id: u64,
    det: wakeword::Detection,
    /// The audio that woke the character.
    audio: Vec<i16>,
    frames: Vec<CaptureFrame>,
    asked: Instant,
    /// Until when the helper is waited for.
    until: Instant,
    /// What the check heard, without the name in it: it is hearing the audio made louder
    /// ([`reflex::wake_check::louder`]).
    first: Option<String>,
}

/// Frames kept while a wake check runs (3 s; its two decodings take less than one together).
const CHECK_FRAMES: usize = 150;

#[derive(Debug, Clone)]
pub struct CoreConfig {
    /// The wake model's id (`detection.name`, must match `Info`).
    pub wake_name: String,
    /// None: every detection starts a conversation at once.
    pub wake_check: Option<WakeCheckCfg>,
    pub bell_repeats: u32,
    pub bell_gap: Duration,
    /// How long an alarm nobody stops rings.
    pub alarm_ring: Duration,
    pub listen_timeout: Duration,
    pub think_timeout: Duration,
    pub error_show: Duration,
    pub offline_flash: Duration,
    pub fps: u32,
    pub stats_every: Duration,
    pub screenshot_dir: PathBuf,
    /// The character's `sounds/` (missing files: plain tones).
    pub sounds_dir: Option<PathBuf>,
    /// Prices for the cloud services' rough cost (usage.rs).
    pub usage_prices: crate::usage::Prices,
    /// Conversation mode (Settings, off by default): how long the microphone stays open after
    /// a spoken answer that is not a question (zero: never).
    pub follow_up_window: Duration,
    /// The body's words (`locales/`), and the language they start in.
    pub locales_dir: PathBuf,
    pub language: String,
}

impl CoreConfig {
    /// The longest a run of Home Assistant can take: listening, then thinking. A conversation
    /// mode window opens its run at once and gives someone who starts speaking at its end a
    /// whole turn from there, so the window's length comes on top.
    fn run_limit(&self) -> Duration {
        self.follow_up_window + self.listen_timeout + self.think_timeout
    }
}

impl Default for CoreConfig {
    fn default() -> Self {
        CoreConfig {
            wake_name: "okay_alfred".into(),
            wake_check: None,
            bell_repeats: 6,
            bell_gap: Duration::from_secs(1),
            alarm_ring: Duration::from_secs(300),
            listen_timeout: Duration::from_secs(20),
            think_timeout: Duration::from_secs(60), // a language model with tools can take 20-40 s
            error_show: Duration::from_secs(3),
            offline_flash: Duration::from_secs(3),
            fps: 15,
            stats_every: Duration::from_secs(60),
            screenshot_dir: PathBuf::from("."),
            sounds_dir: None,
            usage_prices: Default::default(),
            follow_up_window: Duration::from_secs(6),
            locales_dir: PathBuf::new(),
            language: locale::DEFAULT.into(),
        }
    }
}

/// What happened, for tests and the exit status.
#[derive(Debug, Default, Clone)]
pub struct Summary {
    pub exit_code: i32,
    pub conversations: Vec<Record>,
    /// Timer ids rung by us, in order.
    pub rung: Vec<String>,
    pub phases: Vec<Phase>,
    pub detections_sent: u32,
    /// The cues played, by name ("success", "wake"…), in order.
    pub cues: Vec<&'static str>,
    /// Each time the device went to sleep, the seconds to its RTC alarm (None: none set).
    pub suspends: Vec<Option<u64>>,
}

/// Everything the core drives. `audio` and `server` are owned so the core can stop them at
/// shutdown (the audio drained first, then the server: Home Assistant sees EOF).
pub struct Deps {
    pub sender: wyoming::Sender,
    pub player: Player,
    pub recorder: Option<Recorder>,
    pub ui: ChanSender<UiCommand>,
    pub mic: Arc<MicControl>,
    pub audio: Option<audio::Audio>,
    pub server: Option<wyoming::Server>,
    pub timers: Timers,
    pub alarms: Alarms,
    pub settings: Option<Settings>,
    /// The speaker volume (None: the keys only show nothing; tests).
    pub volume: Option<Volume>,
    /// Updated by the wake word thread (for the stats line).
    pub wake_stats: Arc<Mutex<Option<wakeword::Stats>>>,
    /// Whether Home Assistant is connected to the satellite, told as it changes (the screen's
    /// card and the setup's check read it).
    pub presence: crate::ha::presence::Presence,
    /// Checked on every wake-up (the signal handler sets it).
    pub stop_flag: Option<&'static AtomicBool>,
    /// Local reflexes (None: every utterance streams to Home Assistant at once).
    pub reflexes: Option<Reflexes>,
    /// AirPlay (None: off).
    pub music: Option<crate::airplay::Music>,
    /// The internet radio (None: off).
    pub radio: Option<crate::radio::Radio>,
    /// The background sounds (None: off, `[sounds] enabled = false`).
    pub sounds: Option<crate::sounds::Sounds>,
    /// The reflexes' answers said aloud in Home Assistant's voice (None: their sounds only).
    pub voice: Option<Box<dyn crate::voice::VoiceLink>>,
    /// home-companion-brain, in order: the turns of the conversations and the answers to its
    /// questions (None: no brain, nothing is sent).
    pub brain: Option<Box<dyn crate::brain_link::BrainPort>>,
    /// The way to the other rooms (None: no intercom).
    pub intercom: Option<Box<dyn crate::intercom::Link>>,
}

/// A reflex's answer waiting for its voice; the sound plays instead at `deadline`.
struct VoiceWait {
    id: u64,
    cue: Arc<audio::Clip>,
    text: String,
    deadline: Instant,
}

/// The brain's question said aloud (its voice requested, then playing); the microphone opens
/// for the answer when it has played, or at `deadline` if the voice never came.
struct AskVoice {
    id: i64,
    voice: u64,
    deadline: Instant,
    stream: Option<audio::Stream>,
}

/// How long the answer's words may take after the transcript (see `on_transcript`).
const AFTER_TRANSCRIPT: Duration = Duration::from_secs(20);

/// How long the question's voice may take to come before listening starts without it.
const ASK_VOICE_WAIT: Duration = Duration::from_millis(2500);

/// An utterance held back: buffered and fed to the reflex helper while the user speaks, the
/// helper's events judged by [`reflex::verdict`]; then either done locally or sent to Home
/// Assistant in one burst (and live after it while the user still speaks). Also without a
/// helper, while Home Assistant's previous run is still open (one run at a time), and for a
/// conversation mode window until its detector hears speech.
struct Gate {
    id: u64,
    buf: Vec<i16>,
    /// Where the listening cue began, in seconds of `buf` ([`Core::wake_accepted`]).
    cue_s: f32,
    vad: Vad,
    /// The verdict's memory (None: no helper; waiting for the previous run, or for speech in a
    /// window).
    st: Option<reflex::verdict::GateState>,
    /// The utterance is for Home Assistant (decided): it waits for the previous run to end.
    want: Option<Want>,
    /// The helper's last partial and the audio it had decoded (for the logs).
    partial: Option<(String, f32)>,
    /// The helper's last result's words (what a reflex heard).
    heard: String,
}

impl Gate {
    /// `helper`: the reflexes judge it; false: it only waits for the previous run.
    fn new(id: u64, helper: bool) -> Gate {
        Gate {
            id,
            buf: Vec::with_capacity(16_000 * 4),
            cue_s: 0.0,
            vad: Vad::new(),
            st: helper.then(rv::GateState::new),
            want: None,
            partial: None,
            heard: String::new(),
        }
    }
}

/// What happened to a held utterance, for the verdict.
enum Seen {
    Tick,
    Lost,
    Partial(String, f32),
    Final(String, Vec<reflex::Word>, bool),
}

/// A release waiting for Home Assistant's previous run to end.
#[derive(Debug, Clone, Copy)]
struct Want {
    /// The speech is over (buffer, then `audio-stop`); else live after the buffer.
    over: bool,
    why: &'static str,
    since: Instant,
}

/// Home Assistant's pipeline run of a conversation: from `run-pipeline` to its final message
/// (`audio-stop` or `error`), the think timeout or a disconnect. One at a time.
#[derive(Debug, Clone)]
struct Run {
    conv: u64,
    opened: Instant,
    /// The question the conversation answered when the run opened (its `turn`'s `answers` if
    /// the transcript comes after the conversation is gone).
    answering: Option<i64>,
    /// The microphone had opened by itself (its `turn`'s `follows`).
    follows: bool,
    /// `played` sent already (a stopped answer): not again at its `audio-stop`.
    played: bool,
    /// Its last message from Home Assistant (or its start).
    last_heard: Instant,
    /// The brain asked a question in it (then): the model is told to say nothing after it.
    asked_at: Option<Instant>,
    /// What was said came back (`transcript`): the audio that comes may be the answer, whose
    /// words may still follow it.
    understood: bool,
    /// It ends at speech-to-text: over with its transcript, which only the body reads
    /// ([`Core::on_answer_words`]).
    words_only: bool,
    /// Its answer's words came (`synthesize`): their voice comes too, whatever Home Assistant
    /// does meanwhile.
    answered: bool,
}

impl Run {
    /// Over though nothing said so. Home Assistant tells a Wyoming satellite nothing at a run's
    /// end: a model that answers nothing (always after a question) leaves the run open here
    /// for good. Over: quiet [`ASKED_QUIET`] after its question, or quiet as long as a
    /// conversation waits for its answer at most ([`AFTER_TRANSCRIPT`]).
    fn quiet(&self, now: Instant) -> bool {
        let quiet = now.saturating_duration_since(self.last_heard);
        quiet >= AFTER_TRANSCRIPT || (self.asked_at.is_some() && quiet >= ASKED_QUIET)
    }
}

/// A conversation's `turn` for the brain: sent once (its transcript), ended once.
#[derive(Debug, Clone, Default)]
struct Turn {
    conv: u64,
    sent: bool,
    ended: bool,
    /// Stopped by the user, or nobody's words: it ends with nothing said (the user did not hear
    /// it).
    silenced: bool,
}

/// The turns remembered (one per conversation; the oldest go).
const TURNS_KEPT: usize = 8;

/// Why an utterance goes to Home Assistant with no reflexes to judge it.
const NO_REFLEXES: &str = "no reflexes";

/// A new utterance waits at most this long for the previous run's final message.
const PREVIOUS_RUN_CAP: Duration = Duration::from_secs(3);

/// Home Assistant's error code for speech-to-text that found no words in the audio.
const NO_TEXT_RECOGNIZED: &str = "stt-no-text-recognized";
/// Home Assistant's speech-to-text gave no result: a real failure, or (OpenAI's) an empty text.
const STT_STREAM_FAILED: &str = "stt-stream-failed";
/// Home Assistant's code for a pipeline whose speech-to-text entity is not there (yet).
const STT_PROVIDER_MISSING: &str = "stt-provider-missing";
/// How long after an `stt-provider-missing` the run is tried again (an integration reload).
const PROVIDER_RETRY_AFTER: Duration = Duration::from_secs(3);
/// Home Assistant is done with an announcement this long after its `played`.
const ANNOUNCED_AFTER: Duration = Duration::from_millis(300);
/// At most this much audio (samples, 30 s) is kept for that retry.
const RETRY_KEEP_MAX: usize = 16_000 * 30;
/// After its question, a run quiet this long is over (Home Assistant ends it in about 2 s, the
/// model's empty answer, without a word to the satellite).
const ASKED_QUIET: Duration = Duration::from_secs(6);
/// A local answer stays on screen this long.
const LOCAL_ANSWER: Duration = Duration::from_secs(5);

const BARS: usize = 72;

/// The words of `language` in `dir` (None: no such folder, the keys are said; tests).
fn load_words(dir: &std::path::Path, language: &str) -> Option<locale::Locale> {
    locale::load_or_english(dir, language).ok()
}

pub struct Core {
    cfg: CoreConfig,
    words: Option<locale::Locale>,
    d: Deps,
    cues: Cues,
    phase: Phase,
    ha: HaLink,
    conv: Option<Conversation>,
    next_id: u64,
    bell: Option<SourceId>,
    /// The beep of the last volume step (a new step replaces it).
    volume_beep: Option<SourceId>,
    ringing: Vec<String>,
    /// A due reminder is full screen (UiEvent::Notice).
    noticing: bool,
    error_until: Option<Instant>,
    flash_until: Option<Instant>,
    listen_deadline: Option<Instant>,
    /// Settings → "Conversation mode": every spoken answer opens a short listening window.
    conversation_mode: bool,
    /// At most this many such windows in a row before the wake word is needed again (Settings).
    follow_up_max: u32,
    /// Such windows opened in a row since the last wake word, touch or question.
    follow_ups: u32,
    /// The conversation about to start is such a window (it listens for a shorter time).
    follow_window: bool,
    /// The conversation listening now is such a window, and what was heard in it so far: when
    /// its time is up with nobody speaking it ends quietly (nothing was asked of anyone).
    window_vad: Option<Vad>,
    think_deadline: Option<Instant>,
    speak_deadline: Option<Instant>,
    wave: VecDeque<f32>,
    wave_t0: Instant,
    last_rows: Vec<TimerView>,
    /// An alarm rings: its bell starts again until then.
    alarm_until: Option<Instant>,
    last_stats: Instant,
    last_cpu: f64,
    chunk_buf: Vec<u8>,
    answer_dropped: u64,
    /// The utterance held back for the reflexes.
    gate: Option<Gate>,
    /// After a live release: our own end of speech, so Home Assistant gets `audio-stop` as soon
    /// as the user is silent instead of waiting for its own (slower, "relaxed") detector.
    live_vad: Option<Vad>,
    /// A reflex's answer is on screen until then.
    local_until: Option<Instant>,
    /// The reflex result, written next to the recording when it stops.
    sidecar: Option<serde_json::Value>,
    quit: bool,
    summary: Summary,
    /// The control center's microphone switch: off, no wake word (Parla still works).
    mic_muted: bool,
    /// The device's switch is on mute (the microphones give zeros): it wins over the tile.
    mic_switch_off: bool,
    /// What the cloud services did, by day (`<state_dir>/usage.json`).
    usage: Option<crate::usage::Usage>,
    airplay_on: bool,
    /// What AirPlay plays (the radio's is asked of the radio: [`Core::shown_music`]).
    now_playing: Option<crate::airplay::NowPlaying>,
    /// The music last sent to the screen.
    music_shown: Option<crate::airplay::NowPlaying>,
    /// The last spoken answer, for "ripeti".
    tape: crate::repeat::Tape,
    /// "Ripeti": the last answer playing again.
    replay: Option<audio::Stream>,
    /// "Non disturbare" until then (seconds since the epoch): no card, reminder or announcement
    /// sounds, no final ticks; timers and alarms still ring.
    dnd_until: Option<u64>,
    /// The brain's Yes/No question on the screen (UiEvent::Question).
    question: Option<i64>,
    /// That question is answered with the PIN only (UiEvent::PinQuestion).
    question_pin: bool,
    /// It is whether to cancel something (UiEvent::CancelQuestion).
    question_cancels: bool,
    /// What went wrong meanwhile (UiEvent::LaterNotSet), said once it is closed: not over it.
    after_question: Vec<String>,
    /// The open question's words ("Chiudo la tapparella?"), said aloud and echoed on a yes.
    question_text: String,
    /// The question being said aloud before the microphone opens for its answer.
    asking_voice: Option<AskVoice>,
    /// A short notice about the question ("Chiudo …", "Va bene, lascio stare") awaited from
    /// the voice: played when it comes in time, in any phase but a ringing bell.
    notice_wait: Option<(u64, Instant)>,
    /// A spoken yes to that question was received: its commands run then, unless a no comes
    /// first (the stop word listens meanwhile).
    confirming: Option<(i64, Instant)>,
    /// The success sound already played for this question's yes (its "done" card is silent).
    dinged: Option<i64>,
    /// Home Assistant's pipeline run that is open.
    run: Option<Run>,
    /// An announcement arrived over a conversation of ours: swallowed until its `audio-stop`.
    stray_audio: bool,
    /// The conversations' turns for the brain.
    turns: Vec<Turn>,
    /// The conversation of the last run that ended (its words may follow its audio).
    last_run_conv: Option<u64>,
    /// The last thing sent to Home Assistant was a sound without words after a question, and
    /// nobody has started a conversation since: another one is not sent, but to the brain's
    /// question ([`Self::release`]).
    wordless_sent: bool,
    /// A reflex's answer waiting for its voice.
    voice_wait: Option<VoiceWait>,
    next_voice_id: u64,
    /// A UiEvent::Say waiting for its voice: its id and until when it is still worth saying.
    say_wait: Option<(u64, Instant)>,
    /// What the body is saying in its own voice (a reflex's answer, a timer's announcement):
    /// a stop word that sounds like one of its words is the body's own voice ([`echoes`]).
    speaking_text: String,
    /// The last recording saved and the last wake word heard (name, probability), for
    /// "Falso allarme"; when the conversation began (unix seconds).
    last_recording: Option<PathBuf>,
    last_wake: Option<(String, f32)>,
    /// A detection waiting for the wake check, and the next check's id.
    checking: Option<WakeChecking>,
    /// When the last detection was dropped for no name in it, and no other words either.
    wake_dropped: Option<Instant>,
    /// Music down for a moment after a wake word almost heard under it.
    near_wake: crate::near_wake::NearWake,
    next_check_id: u64,
    conv_started_wall: Option<u64>,
    /// When the character's own phrase began to play, and how long it lasts.
    speaking_since: Option<Instant>,
    speaking_len: Option<Duration>,
    /// A timer or alarm rang: its words wait for their voice (id, until when); the bell after.
    ring_wait: Option<(u64, Instant)>,
    /// The ringing's words playing.
    ring_speech: Option<audio::Stream>,
    /// The bell starts then (after the ringing's words).
    bell_at: Option<Instant>,
    intercom: crate::intercom::Intercom,
    /// The window last sent to the screen.
    intercom_shown: Option<crate::intercom::View>,
    /// The microphone recording for the intercom.
    rec: Option<intercom::Rec>,
    /// The other rooms (None: not known yet), and the last message with its voice.
    rooms: Option<Vec<crate::intercom::Peer>>,
    kept: Option<intercom::Kept>,
    /// The messages that wait for the voice of the device, oldest first.
    queue: std::collections::VecDeque<intercom::Waiting>,
    /// A message that had waited plays: whose.
    plays: Option<crate::intercom::Peer>,
    message_id: u64,
    /// The announcement that comes, until it is known not to be a message.
    voice: Option<intercom::Voice>,
    /// The audio that has just begun, and whether the last one began as a message does.
    opening: Option<intercom::Opening>,
    chime: bool,
    intercom_home: crate::intercom::Home,
    /// What the microphone heard in the current conversation, for a message in the user's own
    /// voice; gone when it ends.
    said: Vec<i16>,
    /// A person's voice from another room is playing: any word may be in it, so the stop word
    /// does not listen.
    voice_here: bool,
    /// An announcement during a call with do not disturb on, not known to be the other room's
    /// voice yet: it is kept, not played, until its signal comes or until then.
    held: Option<Instant>,
}

/// How long a timer's words may keep its bell waiting (a phrase not in the cache comes from
/// Home Assistant in 1-2 s).
const RING_VOICE_WAIT: Duration = Duration::from_millis(3000);

/// The voice's pace when the length of a phrase is not known yet (Home Assistant's answer still
/// arriving): characters a second.
const VOICE_CHARS_PER_S: f32 = 14.0;
/// Around the moment a word like a stop word is said, its detection is the character's own
/// voice: from this long before (an early estimate) to this long after (the detector answers
/// at the word's end, with its window).
const ECHO_BEFORE_S: f32 = 2.0;
const ECHO_AFTER_S: f32 = 3.0;

/// A word like a stop word in what the character says, and when.
#[derive(Debug, Clone, PartialEq)]
struct Echo {
    word: String,
    /// When the word is said, from the start of the voice (seconds), and the voice's length
    /// (known, or estimated from the text).
    at_s: f32,
    len_s: f32,
    estimated: bool,
    /// When the stop word was heard, from the same start (None: no start known).
    heard_s: Option<f32>,
    /// Inside the window around the word: the detection is ignored.
    ignored: bool,
}

/// The stop word's name ("stop_alfred" → "stop") against the words of `text`: a word that sounds
/// like it (the same, one letter away like "pasta" for "basta", or holding it like
/// "abbastanza"), placed in time by its position in the text; `elapsed` since the voice began,
/// `len` its length when known. The closest such word, or None.
fn echo_at(
    stop_word: &str,
    text: &str,
    elapsed: Option<Duration>,
    len: Option<Duration>,
) -> Option<Echo> {
    let name = stop_word
        .split('_')
        .next()
        .unwrap_or(stop_word)
        .to_lowercase();
    if name.chars().count() < 4 {
        return None;
    }
    let total = text.chars().count().max(1) as f32;
    let (len_s, estimated) = match len {
        Some(d) => (d.as_secs_f32(), false),
        None => (total / VOICE_CHARS_PER_S, true),
    };
    let heard_s = elapsed.map(|d| d.as_secs_f32());
    let mut best: Option<Echo> = None;
    for (start, w) in word_spans(text) {
        let lw = w.to_lowercase();
        if !(one_letter_away(&lw, &name) || lw.contains(&name)) {
            continue;
        }
        let mid = start as f32 + w.chars().count() as f32 / 2.0;
        let at_s = mid / total * len_s;
        let ignored = heard_s.is_none_or(|h| h >= at_s - ECHO_BEFORE_S && h <= at_s + ECHO_AFTER_S);
        let e = Echo {
            word: w.to_string(),
            at_s,
            len_s,
            estimated,
            heard_s,
            ignored,
        };
        let closer = |a: &Echo| heard_s.map_or(0.0, |h| (h - a.at_s).abs());
        if best.as_ref().is_none_or(|b| {
            (e.ignored && !b.ignored) || (e.ignored == b.ignored && closer(&e) < closer(b))
        }) {
            best = Some(e);
        }
    }
    best
}

/// The words of `text` with their first character's index.
fn word_spans(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start: Option<(usize, usize)> = None;
    for (ci, (bi, c)) in text.char_indices().enumerate() {
        if c.is_alphanumeric() {
            if start.is_none() {
                start = Some((ci, bi));
            }
        } else if let Some((sc, sb)) = start.take() {
            out.push((sc, &text[sb..bi]));
        }
    }
    if let Some((sc, sb)) = start {
        out.push((sc, &text[sb..]));
    }
    out
}

/// Equal, or one letter changed, added or removed.
fn one_letter_away(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (short, long) = if a.len() <= b.len() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    if long.len() - short.len() > 1 {
        return false;
    }
    let pre = short
        .iter()
        .zip(long.iter())
        .take_while(|(x, y)| x == y)
        .count();
    if pre == short.len() {
        return true;
    }
    if short.len() == long.len() {
        short[pre + 1..] == long[pre + 1..]
    } else {
        short[pre..] == long[pre + 1..]
    }
}

fn level_to_bar(db: f32) -> f32 {
    ((db + 50.0) / 40.0).clamp(0.0, 1.0)
}

impl Core {
    pub fn new(cfg: CoreConfig, d: Deps) -> Core {
        let cues = cfg.sounds_dir.as_deref().map_or_else(Cues::new, Cues::load);
        let words = load_words(&cfg.locales_dir, &cfg.language);
        Core {
            words,
            cfg,
            d,
            cues,
            phase: Phase::Offline,
            ha: HaLink::Disconnected,
            conv: None,
            next_id: 1,
            bell: None,
            volume_beep: None,
            ringing: Vec::new(),
            noticing: false,
            error_until: None,
            flash_until: None,
            listen_deadline: None,
            conversation_mode: false,
            follow_up_max: crate::settings::CONVERSATION_MAX_DEFAULT,
            follow_ups: 0,
            follow_window: false,
            window_vad: None,
            think_deadline: None,
            speak_deadline: None,
            wave: VecDeque::with_capacity(BARS),
            wave_t0: Instant::now(),
            last_rows: Vec::new(),
            alarm_until: None,
            last_stats: Instant::now(),
            last_cpu: audio::process_cpu_seconds(),
            chunk_buf: Vec::with_capacity(640),
            answer_dropped: 0,
            gate: None,
            live_vad: None,
            local_until: None,
            sidecar: None,
            quit: false,
            summary: Summary::default(),
            mic_muted: false,
            mic_switch_off: false,
            usage: None,
            airplay_on: true,
            now_playing: None,
            music_shown: None,
            tape: crate::repeat::Tape::default(),
            replay: None,
            dnd_until: None,
            question: None,
            question_pin: false,
            question_cancels: false,
            after_question: Vec::new(),
            question_text: String::new(),
            asking_voice: None,
            notice_wait: None,
            confirming: None,
            dinged: None,
            run: None,
            stray_audio: false,
            turns: Vec::new(),
            last_run_conv: None,
            wordless_sent: false,
            voice_wait: None,
            next_voice_id: 1,
            say_wait: None,
            speaking_text: String::new(),
            last_recording: None,
            last_wake: None,
            checking: None,
            wake_dropped: None,
            near_wake: Default::default(),
            next_check_id: 1,
            conv_started_wall: None,
            speaking_since: None,
            speaking_len: None,
            ring_wait: None,
            ring_speech: None,
            bell_at: None,
            intercom: Default::default(),
            intercom_shown: None,
            rooms: None,
            kept: None,
            voice: None,
            opening: None,
            chime: false,
            intercom_home: Default::default(),
            queue: Default::default(),
            plays: None,
            message_id: 0,
            rec: None,
            said: Vec::new(),
            voice_here: false,
            held: None,
        }
    }

    /// The event loop; returns when asked to quit (or every sender is gone).
    pub fn run(mut self, rx: Receiver<CoreEvent>) -> Summary {
        self.ui(UiCommand::View(self.phase));
        self.summary.phases.push(self.phase);
        if let Some(s) = &self.d.settings {
            self.mic_muted = s.mic_muted();
            self.airplay_on = s.airplay_on();
            self.conversation_mode = s.conversation_mode();
            self.follow_up_max = s.conversation_max();
            if let Some(dir) = s.path.parent() {
                self.usage = Some(crate::usage::Usage::in_dir(dir));
            }
        }
        self.send_usage();
        if let Some(m) = &self.d.music {
            m.set_enabled(self.airplay_on);
        }
        self.mic_idle();
        self.send_control();
        self.ui(UiCommand::Alarms(self.d.alarms.list().to_vec()));
        for time in self.d.timers.take_missed() {
            log::warn!(event = "alarm_missed", restart = true; "alarm {time} rang to its end while the program was not running");
            self.ui(UiCommand::AlarmMissed(time));
        }
        if let Some(v) = &self.d.volume {
            self.ui(UiCommand::VolumeNow(v.percent()));
        }
        self.tick();
        let second = Duration::from_secs(1);
        let frame = Duration::from_secs_f64(1.0 / self.cfg.fps.max(1) as f64);
        let mut next_tick = Instant::now() + second;
        let mut next_wave = Instant::now() + frame;
        while !self.quit {
            let now = Instant::now();
            let mut until = next_tick;
            if self.phase.in_conversation() {
                until = until.min(next_wave);
            }
            if let Some(w) = &self.voice_wait {
                until = until.min(w.deadline);
            }
            if let Some(d) = self.check_deadline() {
                until = until.min(d);
            }
            if let Some(d) = self.near_wake.deadline() {
                until = until.min(d);
            }
            if let Some(d) = self.held_deadline() {
                until = until.min(d);
            }
            match rx.recv_timeout(
                until
                    .saturating_duration_since(now)
                    .max(Duration::from_millis(1)),
            ) {
                Ok(ev) => self.handle(ev),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if self.d.stop_flag.is_some_and(|f| f.load(Ordering::Relaxed)) {
                log::info!("signal received: shutting down");
                self.quit = true;
            }
            let now = Instant::now();
            if self.voice_wait.as_ref().is_some_and(|w| now >= w.deadline) {
                self.voice_late();
            }
            if self.check_deadline().is_some_and(|d| now >= d) {
                self.on_wake_checked(None, 0.0, "no answer in time");
            }
            if self.near_wake.expire(now) {
                self.duck_music(self.phase);
            }
            if self.held_deadline().is_some_and(|d| now >= d) {
                self.intercom_sync();
            }
            if self.ring_wait.is_some_and(|(_, until)| now >= until) {
                log::info!(event = "ring_voice", voiced = false; "no voice in time for the ringing: the bell");
                self.ring_wait = None;
                self.bell_at = Some(now);
            }
            // Only in the ringing phase the bell plays: after an error shown over it, too.
            if self.phase == Phase::Ringing && self.bell_at.is_some_and(|t| now >= t) {
                self.bell_at = None;
                self.start_bell();
            }
            if now >= next_tick {
                self.tick();
                next_tick += second;
                if next_tick < now {
                    next_tick = now + second;
                }
            }
            if self.phase.in_conversation() && now >= next_wave {
                self.wave_tick();
                next_wave = now + frame;
            }
        }
        self.shutdown();
        self.summary
    }

    pub fn handle(&mut self, ev: CoreEvent) {
        match ev {
            CoreEvent::Server(e) => self.on_server(e),
            CoreEvent::WakeWord(d, audio) => self.on_wake(d, audio),
            CoreEvent::WakeNear(mean) => self.on_wake_near(mean),
            CoreEvent::StopWord(d) => self.on_stop_word(d),
            CoreEvent::MicFrame(f) => self.on_mic(f),
            CoreEvent::Audio(e) => self.on_audio(e),
            CoreEvent::Ui(e) => self.on_ui(e),
            CoreEvent::Volume(r) => self.on_volume(r),
            CoreEvent::Reflex(e) => self.on_reflex(e),
            CoreEvent::Music(e) => self.on_music(e),
            CoreEvent::Radio(e) => self.on_radio(e),
            CoreEvent::Sounds(e) => self.ui(UiCommand::Sounds(e)),
            CoreEvent::Voice(r) => self.on_voice(r),
            CoreEvent::MicSwitch { on, initial } => self.on_mic_switch(on, initial),
            CoreEvent::Quit => self.quit = true,
        }
        self.intercom_sync();
    }

    // ---- helpers ------------------------------------------------------------------------

    fn ui(&self, c: UiCommand) {
        let _ = self.d.ui.send(c);
    }

    /// `home_companion_conversation` for Home Assistant's bus (an automation may duck a speaker, dim
    /// a light…). Not for announcements: nothing listens then. A channel send: the conversation
    /// never waits for Home Assistant.
    fn tell_home_assistant(
        &self,
        state: &'static str,
        trigger: Trigger,
        handled_by: Option<&'static str>,
    ) {
        if trigger != Trigger::Announcement {
            self.ui(UiCommand::Conversation {
                state,
                trigger: trigger.name(),
                handled_by,
            });
        }
    }

    /// Music goes down under the character's voice, a ringing timer and the user's, and for a
    /// moment after a wake word almost heard under it (near_wake).
    fn duck_music(&self, p: Phase) {
        let duck = ducks(p) || self.near_wake.active();
        if let Some(m) = &self.d.music {
            m.duck(duck);
        }
        if let Some(r) = &self.d.radio {
            r.duck(duck);
        }
        if let Some(s) = &self.d.sounds {
            s.duck(duck);
        }
    }

    /// Something of the device's own comes out of the speaker and can cover a voice.
    fn music_sounds(&self) -> bool {
        self.d.music.as_ref().is_some_and(|m| m.playing())
            || self.d.radio.as_ref().is_some_and(|r| r.sounding())
            || self.d.sounds.as_ref().is_some_and(|s| s.sounding())
    }

    /// The wake word almost heard: under music, the music goes down so the next try is heard.
    fn on_wake_near(&mut self, mean: f32) {
        let idle = matches!(self.phase, Phase::Home | Phase::Offline | Phase::Error)
            && self.checking.is_none();
        let sounds = self.music_sounds();
        if self.near_wake.near(Instant::now(), sounds, idle) {
            log::info!(
                event = "wake_near_duck", mean = mean as f64, next_s = self.near_wake.every().as_secs_f64();
                "wake word almost heard under music ({mean:.2}): music down for {} s", crate::near_wake::DUCK.as_secs()
            );
            self.duck_music(self.phase);
        }
    }

    fn set_phase(&mut self, p: Phase) {
        if p == Phase::Error {
            self.error_until = Some(Instant::now() + self.cfg.error_show);
        }
        let stop = self.stop_wanted(p);
        self.d.mic.set_stop_listening(stop);
        self.duck_music(p);
        if p != self.phase {
            log::info!(event = "phase", phase = p.name(), from = self.phase.name(); "phase {} -> {}", self.phase.name(), p.name());
            self.phase = p;
            self.summary.phases.push(p);
            if p.in_conversation() && self.wave.is_empty() {
                self.wave_t0 = Instant::now();
            }
        }
        // Always re-sent: a flash of the offline pose may be on screen.
        self.ui(UiCommand::View(p));
    }

    fn ha_ready(&self) -> bool {
        matches!(
            self.ha,
            HaLink::Connected {
                paused: false,
                ready: true
            }
        )
    }

    fn idle_phase(&self) -> Phase {
        if !self.ringing.is_empty() {
            Phase::Ringing
        } else if self.ha_ready() {
            Phase::Home
        } else {
            Phase::Offline
        }
    }

    /// Back to waiting for the wake word.
    fn go_idle(&mut self) {
        self.mic_idle();
        self.d.mic.request_reset();
        self.listen_deadline = None;
        self.speak_deadline = None;
        if self.conv.as_ref().is_none_or(|c| !c.policy.swallows()) {
            self.think_deadline = None;
        }
        self.wave.clear();
        let p = self.idle_phase();
        self.set_phase(p);
        self.ring_due();
    }

    fn stop_recorder(&mut self) {
        let sidecar = self.sidecar.take();
        if let Some(r) = &self.d.recorder {
            if let Some(p) = r.stop() {
                self.last_recording = Some(p.clone());
                log::info!(event = "recorded", path = p.to_string_lossy().as_ref(); "utterance saved in {}", p.display());
                // The reflex result next to it, to tune the threshold on real voices later.
                if let Some(j) = sidecar {
                    let side = p.with_extension("json");
                    if let Err(e) = std::fs::write(&side, format!("{j:#}\n")) {
                        log::warn!("{}: {e}", side.display());
                    }
                }
            }
        }
    }

    /// A short answer after a house command that went through: the success sound and the card
    /// already said it, so the conversation ends now and the voice (seconds away) is swallowed
    /// when it comes, acknowledged with `played` as a stopped answer.
    fn end_quietly(&mut self) {
        let Some(c) = &mut self.conv else { return };
        c.policy = AnswerPolicy::Swallow(Swallow::HouseQuiet);
        log::info!(event = "house_quiet", id = c.id, text = c.answer.as_str(); "short answer after a house command: not spoken");
        self.mic_idle();
        self.d.mic.request_reset();
        self.stop_recorder();
        self.listen_deadline = None;
        self.think_deadline = Some(Instant::now() + self.cfg.think_timeout);
        self.wave.clear();
        self.go_idle();
    }

    /// Ends the current conversation with its `conversation` line.
    fn close(&mut self, outcome: &str) {
        if let Some(mut c) = self.conv.take() {
            self.said = Vec::new();
            let held = self.held.take().is_some();
            if held && c.audio_stop_at.is_some() {
                self.send(&Message::Played);
                c.played_at = Some(Instant::now());
            }
            if c.trigger == Trigger::Announcement {
                self.voice_here = false;
                self.ui(UiCommand::Announcing(false));
                // A message, or one held to its end, was not the other room's: the signal of the
                // voice that is still to come must not be taken for its own.
                if c.message {
                    self.intercom.not_theirs();
                } else if !held {
                    let acts = self.intercom.announcement_over(Instant::now());
                    self.intercom_do(acts);
                }
            }
            let outcome = match (c.policy, outcome) {
                _ if c.voice_off => "voice_off",
                (AnswerPolicy::Swallow(Swallow::HouseQuiet), "stopped") => "house_quiet",
                (AnswerPolicy::Swallow(Swallow::Asked), "stopped") => "question",
                _ => outcome,
            };
            // Its turn ends with nothing said: now, or when its run ends if Home Assistant still
            // works on it (the model may call a tool of the brain again for that turn).
            self.end_turn_unheard(c.id);
            if let Some(s) = c.stream.take() {
                s.abort();
            }
            let r = c.log(outcome);
            let by = crate::ha::events::handled_by(outcome, r.audio_seconds_sent, &r.answer);
            self.tell_home_assistant("ended", c.trigger, Some(by));
            // Home Assistant's services worked on it (speech sent or an answer back).
            if r.audio_seconds_sent > 0.0 || (!r.answer.is_empty() && !c.voice_off) {
                if let Some(u) = &mut self.usage {
                    let day = crate::usage::local_day(crate::timers::now_unix() as i64);
                    u.add(&day, r.audio_seconds_sent, r.answer_seconds, &r.answer);
                }
                self.send_usage();
            }
            self.summary.conversations.push(r);
        }
        self.think_deadline = None;
        self.speak_deadline = None;
    }

    /// Today's questions and the rough cost today and this month, for Settings.
    fn send_usage(&self) {
        let Some(u) = &self.usage else { return };
        let now = crate::timers::now_unix() as i64;
        self.ui(UiCommand::Usage(u.view(now, &self.cfg.usage_prices)));
    }

    fn send(&self, m: &Message) -> bool {
        match self.d.sender.send(m) {
            Ok(()) => true,
            Err(e) => {
                log::warn!("sending {}: {e}", m.kind());
                false
            }
        }
    }

    fn send_played(&mut self) {
        self.send(&Message::Played);
        if let Some(c) = &mut self.conv {
            c.played_at = Some(Instant::now());
            if let Some(r) = self.run.as_mut().filter(|r| r.conv == c.id) {
                r.played = true;
            }
        }
    }

    /// A cue by its name, recorded in the summary.
    fn cue(&mut self, name: &'static str) {
        if let Some(clip) = self.clip(name) {
            self.d.player.play(&clip);
            self.summary.cues.push(name);
        }
    }

    fn clip(&self, name: &str) -> Option<Arc<audio::Clip>> {
        let c = &self.cues;
        Some(
            match name {
                "wake" => &c.wake,
                "error" => &c.error,
                "not_understood" => &c.not_understood,
                "timer_set" => &c.timer_set,
                "alarm_set" => &c.alarm_set,
                "cancelled" => &c.cancelled,
                "time" => &c.time,
                "done" => &c.done,
                "success" => &c.success,
                "silence" => &c.silence,
                "reminder" => &c.reminder,
                "tap" => &c.tap,
                "home" => &c.home,
                "tick" => &c.tick,
                _ => return None,
            }
            .clone(),
        )
    }

    /// A request to the brain, in order (none without a brain).
    fn brain_send(&self, req: serde_json::Value) {
        if let Some(b) = &self.d.brain {
            b.send(req);
        }
    }

    /// The turn of conversation `conv`, made if missing.
    fn turn_of(&mut self, conv: u64) -> &mut Turn {
        let i = match self.turns.iter().position(|t| t.conv == conv) {
            Some(i) => i,
            None => {
                if self.turns.len() >= TURNS_KEPT {
                    self.turns.remove(0);
                }
                self.turns.push(Turn {
                    conv,
                    ..Turn::default()
                });
                self.turns.len() - 1
            }
        };
        &mut self.turns[i]
    }

    /// The `turn` of conversation `conv` for the brain: once, with a transcript. The
    /// transcription's own prompt is nobody's words, but the agent answers it: a turn that asks
    /// for nothing, and of which nothing is kept.
    fn start_turn(&mut self, conv: u64, text: &str, answering: Option<i64>, follows: bool) {
        if text.trim().is_empty() {
            return;
        }
        let nobody = crate::ha::setup::is_speech_hint(text);
        let t = self.turn_of(conv);
        if t.sent {
            return;
        }
        t.sent = true;
        t.silenced |= nobody;
        self.brain_send(if nobody {
            crate::brain_link::nobodys_turn(conv)
        } else {
            crate::brain_link::turn(conv, text, answering, follows)
        });
    }

    /// The `turn` of conversation `conv` ends (once): Home Assistant's words, or "".
    fn end_turn(&mut self, conv: u64, said: &str) {
        let Some(t) = self
            .turns
            .iter_mut()
            .find(|t| t.conv == conv && t.sent && !t.ended)
        else {
            return;
        };
        t.ended = true;
        let said = if t.silenced { "" } else { said };
        let req = crate::brain_link::turn_end(conv, said);
        self.brain_send(req);
    }

    /// The turn of conversation `conv` ends with nothing said (the user did not hear it): now,
    /// or, while Home Assistant's run for it is open, when that run ends (its words in
    /// [`Core::on_previous_run`] or the current answer, [`Core::run_over`], the cap of
    /// [`Core::release_waiting`], a disconnect), so that the brain keeps the turn the model's
    /// tool calls belong to.
    fn end_turn_unheard(&mut self, conv: u64) {
        if self.run.as_ref().is_some_and(|r| r.conv == conv) {
            self.turn_of(conv).silenced = true;
            log::debug!("turn of conversation {conv} ends with its run");
            return;
        }
        self.end_turn(conv, "");
    }

    /// The run is over (its final message, the think timeout, a disconnect): the turn of a
    /// conversation already gone ends if nothing ended it (the current one's ends when it
    /// closes), and an utterance waiting for it goes to Home Assistant now.
    fn run_over(&mut self, why: &str) {
        let Some(r) = self.run.clone() else { return };
        self.last_run_conv = Some(r.conv);
        if self.conv.as_ref().is_none_or(|c| c.id != r.conv) {
            self.end_turn(r.conv, "");
        }
        log::debug!(
            "run of conversation {} over ({why}) after {:.1} s",
            r.conv,
            r.opened.elapsed().as_secs_f64()
        );
        self.run = None;
        self.release_waiting();
    }

    /// A house command went through (or was made for later): the "ok" at once, with the card
    /// (the AI's words and their voice come many seconds later). Once per conversation, never
    /// over an answer already speaking or the bell, and not again after a spoken yes's own
    /// (QuestionPending).
    fn on_house_done(&mut self) {
        let first = self.conv.as_mut().is_some_and(|c| {
            let first = c.policy == AnswerPolicy::Play;
            if first {
                c.policy = AnswerPolicy::AfterCommand;
            }
            first
        });
        if first && self.dinged.is_none() {
            self.success_cue();
        }
    }

    /// The success sound for a house command or a spoken yes received: never over an answer
    /// speaking or the bell (do not disturb does not silence it: the user just asked).
    fn success_cue(&mut self) {
        if !matches!(self.phase, Phase::Speaking | Phase::Ringing) {
            self.cue("success");
        }
    }

    // ---- conversations ----------------------------------------------------------------

    fn start_conversation(&mut self, trigger: Trigger) {
        self.start_conversation_for(trigger, None);
    }

    /// A new conversation; `answering`: the brain's question it hears the answer to.
    fn start_conversation_for(&mut self, trigger: Trigger, answering: Option<i64>) {
        // Talk pressed while a detection was being checked: the button wins.
        self.checking = None;
        self.wake_dropped = None;
        // Nothing opens the microphone once it is off, not even a question of the brain's (it
        // stays on the screen). Only Talk does, with the tile off: that touch asks for it.
        if self.mic_switch_off || (self.mic_muted && trigger != Trigger::Talk) {
            log::info!(event = "conversation_refused", trigger = trigger.name(), mic_off = true; "{}: the microphone is off, not listening", trigger.name());
            self.follow_window = false;
            self.go_idle();
            return;
        }
        // With the reflex helper up, the utterance is held back and decoded locally first; Home
        // Assistant is not needed for a reflex (Wi-Fi off, Home Assistant down).
        self.speaking_text.clear();
        self.speaking_since = None;
        self.speaking_len = None;
        // A conversation mode window listens for a shorter time. The count of windows starts
        // again only when the user starts (the wake word, a touch): a follow-up of any kind keeps
        // it, so an answer to noise ("Can you repeat?") cannot run past the most in a row.
        let window = std::mem::take(&mut self.follow_window);
        if trigger != Trigger::FollowUp {
            self.follow_ups = 0;
            self.wordless_sent = false;
        }
        self.window_vad = window.then(Vad::new);
        let id = self.next_id;
        let gated = self.d.reflexes.as_ref().is_some_and(|r| {
            // The answer to a question: decoded against the answers only (a short "no" is
            // lost against the whole grammar).
            let start = match answering {
                Some(q) if self.cancels(q) => ReflexRequest::StartCancelAnswer(id),
                Some(_) => ReflexRequest::StartAnswer(id),
                None => ReflexRequest::Start(id),
            };
            r.usable() && r.link.send(start)
        });
        if !self.ha_ready() && !gated {
            log::info!(event = "no_home_assistant", trigger = trigger.name(); "{} with no Home Assistant", trigger.name());
            self.cue("error");
            self.flash_until = Some(Instant::now() + self.cfg.offline_flash);
            self.ui(UiCommand::View(Phase::Offline));
            return;
        }
        if self.conv.is_some() {
            // A stopped conversation still waiting for its late answer.
            self.close("stopped");
        }
        self.local_until = None;
        self.sidecar = None;
        self.said = Vec::new();
        self.next_id += 1;
        let mut c = Conversation::new(id, trigger);
        c.detection_at = Some(Instant::now());
        c.answering = answering;
        c.window = window;
        self.cue("wake");
        self.d.mic.set(MicMode::Stream);
        self.last_recording = None;
        self.conv_started_wall = Some(now_unix() as u64);
        if let Some(r) = &self.d.recorder {
            r.start("utterance");
        }
        log::info!(event = "conversation_start", id = id, trigger = trigger.name(), reflexes = gated, answering = answering.unwrap_or(-1); "conversation {id} started ({}{})", trigger.name(), if gated { ", reflexes first" } else { "" });
        self.conv = Some(c);
        self.tell_home_assistant("started", trigger, None);
        self.live_vad = None;
        self.ui(UiCommand::Heard(String::new()));
        self.ui(UiCommand::Answer(String::new()));
        let ok = if gated {
            self.gate = Some(Gate::new(id, true));
            true
        } else if window {
            // A conversation mode window without the reflexes: held until its own detector
            // hears speech (`on_mic_gated`). Opening the pipeline at once would have Home
            // Assistant transcribe the room, and run its agent on any words it finds there,
            // for every window nobody speaks in.
            self.gate = Some(Gate::new(id, false));
            true
        } else if self.run.is_some() {
            // Home Assistant's previous run is still open: the speech is held until it ends.
            self.gate = Some(Gate::new(id, false));
            self.release(false, NO_REFLEXES);
            true
        } else {
            self.gate = None;
            self.open_pipeline()
        };
        if !ok {
            self.not_opened();
            return;
        }
        let listen = if window {
            self.cfg.follow_up_window
        } else {
            self.cfg.listen_timeout
        };
        self.listen_deadline = Some(Instant::now() + listen);
        self.wave.clear();
        self.set_phase(Phase::Listening);
    }

    /// Starts Home Assistant's pipeline for the current conversation (detection, run-pipeline,
    /// audio-start); false if the connection failed, or if the speech may not go there
    /// ([`Self::voice_off`]): then [`Self::not_opened`]. Only with no run open (see [`Run`]).
    fn open_pipeline(&mut self) -> bool {
        if self.voice_off() {
            return false;
        }
        let detection = Message::Detection(wyoming::Detection {
            name: Some(self.cfg.wake_name.clone()),
            timestamp: None,
            speaker: None,
        });
        // Sound without words over the brain's question: only a plain yes counts, and the agent
        // must not answer what a transcription makes up.
        let words_only = self
            .conv
            .as_ref()
            .is_some_and(|c| c.wordless && c.answering.is_some());
        let stages = if words_only {
            wyoming::RunPipeline::asr_only()
        } else {
            wyoming::RunPipeline::asr_to_tts()
        };
        let ok = self.send(&detection)
            && self.send(&Message::RunPipeline(stages))
            && self.send(&Message::AudioStart {
                format: AudioFormat::MIC,
                timestamp: Some(0),
            });
        if let Some(c) = &mut self.conv {
            c.run_pipeline_at = Some(Instant::now());
            self.run = Some(Run {
                conv: c.id,
                opened: Instant::now(),
                answering: c.answering,
                follows: c.trigger == Trigger::FollowUp,
                played: false,
                last_heard: Instant::now(),
                asked_at: None,
                understood: false,
                words_only,
                answered: false,
            });
        }
        self.summary.detections_sent += 1;
        ok
    }

    /// "Only its own room" is on and Home Assistant's pipeline is not known to answer only through
    /// the brain (`ha/setup/seal.rs`), or the brain not known to hold the device to its room
    /// (`ui/screen/room_lock_ui.rs`): no speech goes there. The reflexes stay.
    fn voice_off(&self) -> bool {
        let dir = self.d.settings.as_ref().and_then(|s| s.path.parent());
        dir.is_some_and(crate::room_lock::is_on)
            && !(self.d.presence.sealed() && self.d.presence.held())
    }

    /// The conversation whose pipeline did not open ends: said and shown that it takes an
    /// adult if the voice is off, quietly if the connection failed.
    fn not_opened(&mut self) {
        self.mic_idle();
        self.d.mic.request_reset();
        self.stop_recorder();
        self.listen_deadline = None;
        self.think_deadline = None;
        if !self.voice_off() {
            self.close("disconnected");
            self.go_idle();
            return;
        }
        let (sealed, held) = (self.d.presence.sealed(), self.d.presence.held());
        log::warn!(event = "voice_off", sealed = sealed, held = held; "only its own room: nothing sent to Home Assistant (only through the brain: {sealed}; the brain holds the room: {held})");
        let text = self.reflex_text("reflex_adult_needed", &[]);
        self.speaking_text = text.clone();
        let clip = self.clip("error");
        match (&self.d.voice, clip) {
            (Some(v), Some(cue)) if !self.dnd(now_unix()) => {
                let id = self.next_voice_id;
                v.say(id, &text, self.ha.is_connected());
                self.next_voice_id += 1;
                self.voice_wait = Some(VoiceWait {
                    id,
                    cue,
                    text: text.clone(),
                    deadline: Instant::now() + crate::voice::VOICE_WAIT,
                });
            }
            _ => self.cue("error"),
        }
        if let Some(c) = &mut self.conv {
            c.answer = text.clone();
            c.voice_off = true;
        }
        self.ui(UiCommand::Answer(text));
        self.wave.clear();
        self.local_until = Some(Instant::now() + LOCAL_ANSWER);
        self.set_phase(Phase::Speaking);
    }

    /// The run that failed, once more (`stt-provider-missing`, or no words up to a pause): the
    /// pipeline again, the audio kept for it in one burst, then `audio-stop` if the speech is over or the live stream.
    fn retry_run(&mut self) {
        let Some(c) = self.conv.as_mut() else { return };
        c.retry_at = None;
        let sent = std::mem::take(&mut c.sent);
        if c.policy.swallows() || !matches!(self.phase, Phase::Listening | Phase::Thinking) {
            // Stopped meanwhile: nothing to try again.
            return;
        }
        if self.run.is_some() || !self.ha_ready() {
            log::warn!(event = "pipeline_retry_failed", run_open = self.run.is_some(); "the run cannot be tried again");
            self.fail("error:stt-provider-missing");
            return;
        }
        let t = Instant::now();
        let mut ok = self.open_pipeline();
        let mut frames = 0u64;
        for (i, chunk) in sent.chunks(reflex::vad::FRAME).enumerate() {
            if !ok {
                break;
            }
            self.chunk_buf.clear();
            for s in chunk {
                self.chunk_buf.extend_from_slice(&s.to_le_bytes());
            }
            let ts = (i * audio::FRAME_MS as usize) as i64;
            ok = self
                .d
                .sender
                .send_chunk(&AudioFormat::MIC, Some(ts), &self.chunk_buf)
                .is_ok();
            frames += 1;
        }
        log::info!(event = "pipeline_retry_sent", audio_s = sent.len() as f64 / 16_000.0, over = self.phase == Phase::Thinking, burst_ms = t.elapsed().as_secs_f64() * 1000.0; "the run again: {:.1} s of audio", sent.len() as f64 / 16_000.0);
        if let Some(c) = &mut self.conv {
            c.frames_sent += frames;
            c.first_frame = None;
            c.live_offset = frames;
        }
        if !ok {
            self.not_opened();
            return;
        }
        if self.phase == Phase::Thinking {
            // The speech ended while waiting.
            self.send(&Message::AudioStop { timestamp: None });
            if let Some(c) = &mut self.conv {
                c.audio_stop_sent = true;
            }
            self.think_deadline = Some(Instant::now() + self.cfg.think_timeout);
        }
    }

    /// End of the user's speech (voice-stopped or transcript): stop streaming.
    fn end_listening(&mut self) {
        self.live_vad = None;
        self.mic_idle();
        self.d.mic.request_reset();
        self.stop_recorder();
        self.listen_deadline = None;
        self.think_deadline = Some(Instant::now() + self.cfg.think_timeout);
        self.set_phase(Phase::Thinking);
    }

    fn fail(&mut self, outcome: &str) {
        if self.conv.as_ref().is_some_and(|c| c.wordless) {
            log::info!(event = "no_speech", code = outcome; "a sound without words after a question: closed, no error shown ({outcome})");
            self.nobody_spoke();
            return;
        }
        self.mic_idle();
        self.d.mic.request_reset();
        self.stop_recorder();
        self.cue("error");
        self.close(outcome);
        self.listen_deadline = None;
        self.wave.clear();
        self.set_phase(Phase::Error);
    }

    /// The stop word listens only while there is something to stop: an answer, a bell, a due
    /// reminder on the screen, the second in which a spoken yes can still be taken back, a
    /// question that waits for the PIN.
    fn stop_wanted(&self, p: Phase) -> bool {
        matches!(p, Phase::Thinking | Phase::Ringing)
            || (p == Phase::Speaking && !self.voice_here)
            || (self.intercom.in_call() && matches!(p, Phase::Home | Phase::Offline))
            || (self.noticing && matches!(p, Phase::Home | Phase::Offline))
            || self.confirming_now().is_some()
            || self.pin_waits(p).is_some()
    }

    /// The question `id` is the open one, and it is whether to cancel something.
    fn cancels(&self, id: i64) -> bool {
        self.question_cancels && self.question == Some(id)
    }

    /// The question on the screen that waits for the PIN, with nothing else going on: no
    /// microphone opens for it, so the stop word is its No.
    fn pin_waits(&self, p: Phase) -> Option<i64> {
        self.question
            .filter(|_| self.question_pin && matches!(p, Phase::Home | Phase::Offline))
    }

    /// The stop word detector follows [`Self::stop_wanted`] now.
    fn refresh_stop_listening(&self) {
        self.d.mic.set_stop_listening(self.stop_wanted(self.phase));
    }

    /// The question whose spoken yes is in its confirming second, if it still is.
    fn confirming_now(&self) -> Option<i64> {
        self.confirming
            .filter(|(_, until)| Instant::now() < *until)
            .map(|(id, _)| id)
    }

    fn on_stop_word(&mut self, d: wakeword::Detection) {
        log::info!(event = "stop_word", name = d.name.as_str(), probability = d.probability as f64, phase = self.phase.name(); "stop word {} ({:.3}) in {}", d.name, d.probability, self.phase.name());
        if matches!(self.phase, Phase::Speaking | Phase::Ringing) {
            // What the character is saying, since when, and how long it lasts: its own phrase
            // (a reflex's answer, a ringing timer's words) or Home Assistant's answer.
            let (text, since, len) =
                if !self.speaking_text.is_empty() && self.speaking_since.is_some() {
                    (
                        self.speaking_text.clone(),
                        self.speaking_since,
                        self.speaking_len,
                    )
                } else if let Some(c) = &self.conv {
                    (
                        c.answer.clone(),
                        c.first_sample_at.or(c.audio_start_at),
                        None,
                    )
                } else {
                    (String::new(), None, None)
                };
            if let Some(e) = echo_at(&d.name, &text, since.map(|t| t.elapsed()), len) {
                self.save_echo(&d, &text, &e);
                if e.ignored {
                    log::info!(event = "stop_word_echo", name = d.name.as_str(), word = e.word.as_str(), at_s = e.at_s as f64, heard_s = e.heard_s.unwrap_or(-1.0) as f64; "stop word {} ignored: the body says {:?} near then", d.name, e.word);
                    return;
                }
                log::info!(event = "stop_word_near", name = d.name.as_str(), word = e.word.as_str(), at_s = e.at_s as f64, heard_s = e.heard_s.unwrap_or(-1.0) as f64; "stop word {}: {:?} is said at another time, so it is the user's", d.name, e.word);
            }
        }
        match self.phase {
            // Thinking: a wrong transcript on the screen; the answer is dropped (the pipeline
            // itself cannot be cancelled).
            Phase::Thinking | Phase::Speaking | Phase::Ringing => self.on_stop(),
            _ if self.confirming_now().is_some() => self.on_stop(),
            Phase::Home | Phase::Offline if self.intercom.in_call() => self.on_stop(),
            Phase::Home | Phase::Offline if self.noticing => self.ui(UiCommand::NoticeStop),
            _ => {
                if let Some(id) = self.pin_waits(self.phase) {
                    log::info!(event = "question_answer", id = id, yes = false, via = "stop"; "question {id}: no (stop word)");
                    self.brain_send(crate::brain_link::confirm_answer(
                        id,
                        false,
                        crate::brain_link::Via::Stop,
                    ));
                }
            }
        }
    }

    /// Debug: a stop word met a word like it in the character's phrase (ignored or not): the
    /// microphone's last seconds and what was known, next to the recordings, to check the
    /// estimate of when the word is said.
    fn save_echo(&self, d: &wakeword::Detection, text: &str, e: &Echo) {
        let Some(r) = &self.d.recorder else { return };
        let label = format!(
            "stop-{}-{}",
            if e.ignored { "ignored" } else { "near" },
            d.name
        );
        let Some(path) = r.save_context(&label) else {
            return;
        };
        let info = serde_json::json!({
            "stop_word": d.name,
            "probability": d.probability,
            "ignored": e.ignored,
            "text": text,
            "word": e.word,
            "word_at_s": e.at_s,
            "voice_len_s": e.len_s,
            "len_estimated": e.estimated,
            "heard_at_s": e.heard_s,
            "window_s": [-ECHO_BEFORE_S, ECHO_AFTER_S],
            "audio": "the microphone's last seconds, ending when the stop word was heard",
        });
        let _ = std::fs::write(path.with_extension("json"), info.to_string());
        log::info!(event = "stop_word_saved", path = path.display().to_string().as_str(); "stop word debug: {}", path.display());
    }

    /// "Falso allarme": the conversation stops, and its recording (the 3.5 s before the wake
    /// word, what followed, the reflexes' verdict) is copied to `false-wakes/` beside the
    /// recordings, out of their rotation: negatives to train the wake word again.
    fn on_false_wake(&mut self, via: &str) {
        let wake = self.last_wake.clone();
        self.on_stop();
        // The recording of this conversation (stopped just now or at the end of the speech).
        let started = self.conv_started_wall;
        let Some(p) = self.last_recording.clone() else {
            log::info!(event = "false_wake", saved = false; "false alarm: nothing recorded (recording off)");
            return;
        };
        let Some(dir) = p
            .parent()
            .and_then(|d| d.parent())
            .map(|d| d.join("false-wakes"))
        else {
            return;
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            log::warn!("{}: {e}", dir.display());
            return;
        }
        let stem = p
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let mut copied = 0;
        for name in [
            format!("{stem}.wav"),
            format!("{stem}-wake.wav"),
            format!("{stem}.json"),
        ] {
            let from = p.with_file_name(&name);
            if from.exists() && std::fs::copy(&from, dir.join(&name)).is_ok() {
                copied += 1;
            }
        }
        let info = serde_json::json!({
            "false_wake": true,
            // "button" (Falso allarme) or "stop" (Stop while listening): the second may be a
            // real wake the user changed their mind about, to listen to before training.
            "via": via,
            "wake_word": wake.as_ref().map(|w| w.0.clone()),
            "probability": wake.as_ref().map(|w| w.1),
            "conversation_started_unix": started,
            "files": stem,
        });
        let _ = std::fs::write(
            dir.join(format!("{stem}-false.json")),
            format!("{info:#}\n"),
        );
        log::info!(event = "false_wake", saved = true, files = copied, dir = dir.display().to_string().as_str(); "false alarm: {copied} files kept in {}", dir.display());
    }

    fn on_wake(&mut self, d: wakeword::Detection, audio: Vec<i16>) {
        if self.mic_off() && self.phase != Phase::Listening {
            // Heard just before the microphone went off; the wake thread streams since then.
            log::info!(event = "wake_word_mic_off", name = d.name.as_str(); "wake word {} with the microphone off: ignored", d.name);
            self.mic_idle();
            self.d.mic.request_reset();
            return;
        }
        self.near_wake.woke();
        log::info!(event = "wake_word", name = d.name.as_str(), probability = d.probability as f64, at_s = d.at.as_secs_f64(); "wake word {} ({:.3})", d.name, d.probability);
        let answers = matches!(
            self.phase,
            Phase::Home | Phase::Offline | Phase::Error | Phase::Ringing
        );
        // The wake check: asked to the reflex helper, the detection waits for its answer
        // (on_wake_checked) with the frames that follow; nothing on the screen meanwhile.
        if answers && self.checking.is_none() {
            let ready = self.d.reflexes.as_ref().is_some_and(|r| r.link.ready());
            if ready
                && !audio.is_empty()
                && let Some((id, until)) = self.ask_check(audio.clone())
            {
                self.checking = Some(WakeChecking {
                    id,
                    det: d,
                    audio,
                    frames: Vec::new(),
                    asked: Instant::now(),
                    until,
                    first: None,
                });
                return;
            }
        }
        self.wake_accepted(d, Vec::new());
    }

    /// The helper asked to check `samples`: the check's id and until when it is waited for.
    fn ask_check(&mut self, samples: Vec<i16>) -> Option<(u64, Instant)> {
        let (r, w) = (self.d.reflexes.as_ref()?, self.cfg.wake_check.as_ref()?);
        let (id, phrase) = (self.next_check_id, w.phrase.clone());
        let asked = ReflexRequest::Verify {
            id,
            phrase,
            samples,
        };
        if !r.link.send(asked) {
            return None;
        }
        self.next_check_id += 1;
        Some((id, Instant::now() + w.timeout))
    }

    /// The wake check's answer (or none in time: `heard` None): the detection stands when the
    /// name is heard, the phrase cannot be checked or the check did not answer. Without the name
    /// the audio is checked once more, louder, and stands with the whole phrase in it; also when
    /// it is the second in a few seconds ([`WAKE_RETRY`]), unless other words were heard.
    fn on_wake_checked(&mut self, heard: Option<(&str, bool)>, ms: f64, why: &str) {
        let Some(mut c) = self.checking.take() else {
            return;
        };
        let phrase = self.cfg.wake_check.as_ref().map(|w| w.phrase.clone());
        let phrase = phrase.as_deref().unwrap_or_default();
        let waited_ms = c.asked.elapsed().as_secs_f64() * 1000.0;
        // The louder audio's answer, if any; the first one said no.
        let louder = c.first.is_some().then(|| heard.map_or("", |h| h.0));
        let heard = match &c.first {
            Some(first) => Some((first.as_str(), true)),
            None => heard,
        };
        let (text, known) = heard.unwrap_or(("", false));
        // Under the device's own music the check hears nothing at all where the detector did:
        // no words is then "could not check", not "somebody said something else".
        let covered = known && text.is_empty() && self.music_sounds();
        let mut why = if covered {
            "nothing heard under music"
        } else {
            why
        };
        let mut keep = heard.is_none()
            || !known
            || covered
            || reflex::wake_check::heard_name(phrase, text)
            || louder.is_some_and(|t| reflex::wake_check::heard_phrase(phrase, t));
        if !keep
            && louder.is_none()
            && let Some(l) = reflex::wake_check::louder(phrase, &c.audio)
        {
            // The frames go on being kept meanwhile. A helper gone: the first answer decides.
            let first = text.to_string();
            if let Some((id, until)) = self.ask_check(l) {
                (c.id, c.until, c.first) = (id, until, Some(first));
                self.checking = Some(c);
                return;
            }
        }
        let dropped = self.wake_dropped.take();
        let others = |t| reflex::wake_check::other_words(t);
        if !keep && !others(text) && !louder.is_some_and(others) {
            let retry = self.cfg.wake_check.as_ref().map_or(WAKE_RETRY, |w| w.retry);
            if dropped.is_some_and(|at| c.asked.saturating_duration_since(at) <= retry) {
                keep = true;
                why = "again, soon after a dropped one";
            } else {
                self.wake_dropped = Some(Instant::now());
            }
        }
        log::info!(
            event = "wake_check", kept = keep, heard = text, louder = louder, known = known, why = why,
            probability = c.det.probability as f64, helper_ms = ms, waited_ms = waited_ms;
            "wake check: {} ({why}: {text:?}{}, {waited_ms:.0} ms)",
            if keep { "kept" } else { "dropped" },
            louder.map_or(String::new(), |t| format!(", louder {t:?}"))
        );
        if keep {
            self.wake_accepted(c.det, c.frames);
            return;
        }
        self.save_dropped_wake(&c.det, text, louder);
        self.mic_idle();
        self.d.mic.request_reset();
    }

    /// The microphone went off, or Stop was pressed, while a detection was being checked: no
    /// conversation comes of it, whatever the check hears (its answer finds nothing waiting).
    fn cancel_check(&mut self, why: &str) {
        if self.checking.take().is_none() {
            return;
        }
        log::info!(event = "wake_check_cancelled", why = why; "wake check cancelled: {why}");
        self.wake_dropped = None;
        self.mic_idle();
        self.d.mic.request_reset();
    }

    /// Until when the running wake check is waited for.
    fn check_deadline(&self) -> Option<Instant> {
        self.checking.as_ref().map(|c| c.until)
    }

    /// A detection dropped by the wake check: the microphone's last seconds (what woke the
    /// character) kept in `false-wakes/` like a "Falso allarme", with `"via": "check"`, for
    /// training the wake word again. Only with the recordings on.
    fn save_dropped_wake(&self, d: &wakeword::Detection, heard: &str, louder: Option<&str>) {
        let Some(path) = self
            .d
            .recorder
            .as_ref()
            .and_then(|r| r.save_context("wake"))
        else {
            return;
        };
        let Some(dir) = path
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.join("false-wakes"))
        else {
            return;
        };
        let stem = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .trim_end_matches("-wake")
            .to_string();
        let to = dir.join(format!("{stem}-wake.wav"));
        let moved = std::fs::create_dir_all(&dir).and_then(|()| {
            std::fs::rename(&path, &to).or_else(|_| {
                std::fs::copy(&path, &to)?;
                std::fs::remove_file(&path)
            })
        });
        if let Err(e) = moved {
            log::warn!("{}: {e}", to.display());
            return;
        }
        let info = serde_json::json!({
            "false_wake": true,
            "via": "check",
            "wake_word": d.name,
            "probability": d.probability,
            "check_heard": heard,
            // What the louder audio gave (null: it was not checked again).
            "louder": louder,
            "conversation_started_unix": serde_json::Value::Null,
            "detected_unix": now_unix(),
            "files": stem,
            "audio": "the microphone's last seconds, ending a moment after the detection",
        });
        let _ = std::fs::write(
            dir.join(format!("{stem}-false.json")),
            format!("{info:#}\n"),
        );
    }

    /// A detection that stands: a conversation, with the frames heard while it was checked.
    fn wake_accepted(&mut self, d: wakeword::Detection, frames: Vec<CaptureFrame>) {
        self.last_wake = Some((d.name.clone(), d.probability));
        match self.phase {
            Phase::Home | Phase::Offline | Phase::Error => self.start_conversation(Trigger::Wake),
            Phase::Ringing => {
                self.stop_bell();
                self.start_conversation(Trigger::Wake);
            }
            _ => log::debug!("wake word ignored in {}", self.phase.name()),
        }
        // The wake thread already streams the frames after a detection: back to the detector
        // when no conversation listens to them.
        if self.phase != Phase::Listening {
            self.mic_idle();
            self.d.mic.request_reset();
            return;
        }
        // The cue plays from now: after these frames, or without a wake check after those the wake
        // thread sends with the detection.
        if let Some(g) = self.gate.as_mut().filter(|g| g.buf.is_empty()) {
            let before = frames.len().max(crate::wake_thread::PRE_ROLL_FRAMES);
            g.cue_s = (before * audio::FRAME_MS as usize) as f32 / 1000.0;
        }
        for f in frames {
            self.on_mic(f);
        }
    }

    fn on_mic(&mut self, f: CaptureFrame) {
        if self.intercom_mic(&f) {
            return;
        }
        if let Some(c) = &mut self.checking {
            if c.frames.len() < CHECK_FRAMES {
                c.frames.push(f);
            }
            return;
        }
        if self.phase != Phase::Listening {
            return;
        }
        if self.d.intercom.is_some() && self.said.len() < RETRY_KEEP_MAX * 2 {
            self.said.extend_from_slice(&f.samples);
        }
        if self.gate.is_some() {
            self.on_mic_gated(&f);
            return;
        }
        let Some(c) = &mut self.conv else { return };
        if let Some(rest) = &mut c.after_pause
            && rest.len() < RETRY_KEEP_MAX
        {
            rest.extend_from_slice(&f.samples);
        }
        // Waiting to try the run again (`stt-provider-missing`): kept, sent with the retry.
        let waiting = c.retry_at.is_some();
        if waiting || !c.no_retry {
            c.sent.extend_from_slice(&f.samples);
            if c.sent.len() > RETRY_KEEP_MAX && !waiting {
                // Its speech-to-text never said it started: no retry rather than more memory.
                c.no_retry = true;
                c.sent = Vec::new();
            }
        }
        if !waiting {
            let first = *c.first_frame.get_or_insert(f.index);
            let ts =
                ((f.index.saturating_sub(first) + c.live_offset) * audio::FRAME_MS as u64) as i64;
            self.chunk_buf.clear();
            for s in f.samples.iter() {
                self.chunk_buf.extend_from_slice(&s.to_le_bytes());
            }
            if self
                .d
                .sender
                .send_chunk(&AudioFormat::MIC, Some(ts), &self.chunk_buf)
                .is_ok()
            {
                c.frames_sent += 1;
                c.first_chunk_at.get_or_insert_with(Instant::now);
            }
        }
        if self.wave.len() == BARS / 2 {
            self.wave.pop_back();
        }
        self.wave.push_front(level_to_bar(f.level.rms_dbfs));
        if let Some(v) = &mut self.window_vad {
            v.push(&f.samples);
        }
        let over = self.live_vad.as_mut().is_some_and(|v| {
            v.push(&f.samples);
            live_speech_over(v)
        });
        if over {
            self.live_vad = None;
            if waiting {
                // The retry sends the speech and its end.
                log::info!(event = "live_end", retry = true; "end of speech heard by the body: audio-stop with the retry");
            } else {
                log::info!(event = "live_end"; "end of speech heard by the body: audio-stop to Home Assistant");
                self.send(&Message::AudioStop { timestamp: None });
                if let Some(c) = &mut self.conv {
                    c.audio_stop_sent = true;
                }
            }
            self.end_listening();
        }
    }

    // ---- reflexes -----------------------------------------------------------------------

    /// A frame of an utterance held back: buffered, fed to the helper and to the speech
    /// detector, then the verdict (reflex::verdict) on time passing. Waiting for the previous
    /// run: buffered only (live speech), or dropped (the speech is over).
    fn on_mic_gated(&mut self, f: &CaptureFrame) {
        if self.wave.len() == BARS / 2 {
            self.wave.pop_back();
        }
        self.wave.push_front(level_to_bar(f.level.rms_dbfs));
        let Some(g) = &mut self.gate else { return };
        if let Some(w) = g.want {
            if !w.over {
                g.buf.extend_from_slice(&f.samples);
            }
            self.release_waiting();
            return;
        }
        g.buf.extend_from_slice(&f.samples);
        g.vad.push(&f.samples);
        if g.st.is_none() {
            // A conversation mode window held without the reflexes: to Home Assistant, live,
            // once someone speaks; the window's end closes it quietly otherwise.
            if g.vad.speech_ms() >= Vad::MIN_SPEECH_MS {
                self.release(false, "speech in the window");
            }
            return;
        }
        let fed = self
            .d
            .reflexes
            .as_ref()
            .is_some_and(|r| r.link.send(ReflexRequest::Audio(f.samples.to_vec())));
        self.judge(if fed { Seen::Tick } else { Seen::Lost });
    }

    fn on_reflex(&mut self, e: ReflexEvent) {
        if self.intercom_reflex(&e) {
            return;
        }
        let ours = |g: &Gate, id: u64| g.id == id && g.want.is_none() && g.st.is_some();
        match e {
            ReflexEvent::Ready { .. } => {}
            ReflexEvent::Lost => {
                self.on_wake_checked(None, 0.0, "helper lost");
                self.judge(Seen::Lost);
            }
            ReflexEvent::Verify {
                id,
                text,
                known,
                ms,
            } => {
                if self.checking.as_ref().is_some_and(|c| c.id == id) {
                    let why = if known {
                        "checked"
                    } else {
                        "phrase not in the vocabulary"
                    };
                    self.on_wake_checked(Some((&text, known)), ms, why);
                }
            }
            ReflexEvent::Partial { id, text, audio_s } => {
                let Some(g) = self.gate.as_mut().filter(|g| ours(g, id)) else {
                    return;
                };
                log::debug!("reflex partial at {audio_s:.2} s: {text:?}");
                g.partial = Some((text.clone(), audio_s));
                self.judge(Seen::Partial(text, audio_s));
            }
            ReflexEvent::Result {
                id,
                endpoint,
                text,
                words,
                ms,
            } => {
                let Some(g) = self.gate.as_mut().filter(|g| ours(g, id)) else {
                    return;
                };
                g.heard = text.clone();
                let min = reflex::grammar::min_conf(&words);
                let heard_s = g.vad.heard_ms() as f32 / 1000.0;
                let after_speech = g.vad.span().map_or(0.0, |(_, b)| heard_s - b);
                let speech_ms = g.vad.speech_ms();
                let threshold = self.d.reflexes.as_ref().map_or(1.0, |r| r.threshold);
                let (v, why) = self.judge(Seen::Final(text.clone(), words.clone(), endpoint));
                let verdict = format!("{v:?}");
                log::info!(
                    event = "reflex", text = text.as_str(), min_conf = min as f64, verdict = verdict.as_str(), why = why,
                    vosk_end = endpoint, decided_after_speech_s = after_speech as f64, helper_ms = ms;
                    "reflex: {text:?} (min {min:.2}) {verdict} ({why}), {after_speech:.2} s after the speech"
                );
                let command = match &v {
                    Verdict::Act(c) => serde_json::to_value(c).ok(),
                    _ => None,
                };
                let side = serde_json::json!({
                    "text": text,
                    "words": words,
                    "min_conf": min,
                    "threshold": threshold,
                    "verdict": verdict,
                    "why": why,
                    "command": command,
                    "vosk_end": endpoint,
                    "speech_ms": speech_ms,
                    "decided_after_speech_s": after_speech,
                });
                // The last result is the one that decided (an empty one may come first).
                match self.sidecar.as_mut() {
                    Some(j) => j["reflex"] = side,
                    None => self.sidecar = Some(serde_json::json!({ "reflex": side })),
                }
            }
        }
    }

    /// The microphone opened by itself, and not for a conversation mode window: the character
    /// asked something.
    fn asked(&self) -> bool {
        self.conv
            .as_ref()
            .is_some_and(|c| c.trigger == Trigger::FollowUp && !c.window)
    }

    /// Held after a question, and the reflexes found no words in it.
    fn held_without_words(&self) -> bool {
        self.asked()
            && self.gate.as_ref().is_some_and(|g| {
                g.want.is_none() && g.st.as_ref().is_some_and(|st| !st.heard_words())
            })
    }

    /// One event of the held utterance through the verdict, and what it says done. Returns the
    /// verdict and why.
    fn judge(&mut self, seen: Seen) -> (Verdict, &'static str) {
        let answers = self.conv.as_ref().and_then(|c| c.answering);
        let answering = answers.is_some();
        let cancels = answers.is_some_and(|q| self.cancels(q));
        let asked = self.asked();
        let Some(g) = self.gate.as_mut().filter(|g| g.want.is_none()) else {
            return (Verdict::Hold, "");
        };
        let Some(st) = g.st.as_mut() else {
            return (Verdict::Hold, "");
        };
        let Some((r, grammar)) = self
            .d
            .reflexes
            .as_ref()
            .and_then(|r| r.grammar.as_ref().map(|gr| (r, gr)))
        else {
            self.release(false, NO_REFLEXES);
            return (Verdict::Release { live: true }, NO_REFLEXES);
        };
        let ctx = rv::Ctx {
            grammar,
            threshold: r.threshold,
            rule: rv::Rule::default(),
            limits: rv::Limits {
                max_listen_s: r.max_listen.as_secs_f32(),
                ..rv::Limits::default()
            },
            vad: &g.vad,
            answering,
            cancels,
            asked,
            cue_s: g.cue_s,
            // The utterance's audio: the helper's and the detector's clock.
            elapsed_s: g.buf.len() as f32 / 16_000.0,
        };
        let v = match &seen {
            Seen::Tick => rv::verdict(st, &ctx, rv::Event::Tick),
            Seen::Lost => rv::verdict(st, &ctx, rv::Event::HelperLost),
            Seen::Partial(text, audio_s) => rv::verdict(
                st,
                &ctx,
                rv::Event::Partial {
                    text,
                    audio_s: *audio_s,
                },
            ),
            Seen::Final(text, words, endpoint) => rv::verdict(
                st,
                &ctx,
                rv::Event::Final {
                    text,
                    words,
                    endpoint: *endpoint,
                },
            ),
        };
        let why = st.why();
        let by_partial = st.released_by_partial();
        let (id, heard) = (g.id, g.heard.clone());
        let partial = g.partial.clone();
        match v.clone() {
            Verdict::Hold => {}
            Verdict::Flush => {
                if let Some(r) = &self.d.reflexes {
                    r.link.send(ReflexRequest::End(id));
                }
            }
            Verdict::Release { live } => {
                if by_partial {
                    if let Some((text, audio_s)) = &partial {
                        let j = self.sidecar.get_or_insert_with(|| serde_json::json!({}));
                        j["partial"] = serde_json::json!({
                            "text": text,
                            "audio_s": audio_s,
                            "verdict": format!("{v:?}"),
                            "why": why,
                        });
                    }
                }
                self.release(!live, why);
            }
            Verdict::Act(c) => self.reflex(c, &heard),
            Verdict::Quiet => self.no_speech(),
        }
        (v, why)
    }

    /// Nobody spoke after the wake word (or after a question back: then quietly).
    fn no_speech(&mut self) {
        self.gate = None;
        self.mic_idle();
        self.d.mic.request_reset();
        self.stop_recorder();
        if self
            .conv
            .as_ref()
            .is_none_or(|c| c.trigger != Trigger::FollowUp)
        {
            self.cue("not_understood");
        }
        self.close("no speech");
        self.listen_deadline = None;
        self.go_idle();
    }

    /// A reflex the verdict accepted. "Sì", "no" and "basta" answer the brain's question when
    /// this conversation was opened for it; any other time "sì" is for Home Assistant and "no"
    /// or "basta" end the conversation (and close a question that waits for the PIN).
    fn reflex(&mut self, cmd: Reflex, heard: &str) {
        let answering = self.conv.as_ref().and_then(|c| c.answering);
        // The one that needs the PIN opens no microphone for its answer: a "no" said after the
        // wake word is its No all the same (a "yes" never is anything to it).
        let refused = self.question.filter(|_| {
            self.question_pin
                && matches!(cmd, Reflex::No | Reflex::Silence)
                && !self.asks_to_cancel(heard)
        });
        match (&cmd, answering.or(refused)) {
            (Reflex::Yes | Reflex::No | Reflex::Silence, Some(id)) => {
                let yes = cmd == Reflex::Yes;
                log::info!(event = "question_answer", id = id, yes = yes, via = "voice_reflex"; "question {id}: {} (said)", if yes { "yes" } else { "no" });
                self.brain_send(crate::brain_link::confirm_answer(
                    id,
                    yes,
                    crate::brain_link::Via::VoiceReflex,
                ));
                if let Some(c) = &mut self.conv {
                    c.answering = None;
                }
                self.act(cmd, heard);
            }
            (Reflex::Yes, None) => self.release(true, "yes without a question"),
            // "Annulla" to "Tolgo la tapparella?" after the wake word is not the usual no: words
            // for Home Assistant.
            (Reflex::No, None) if self.asks_to_cancel(heard) => {
                self.release(true, "cancel to a question whether to cancel")
            }
            // The background sounds turned off on the device: their phrases are no reflex.
            (
                Reflex::SoundOn { .. }
                | Reflex::SoundOff { .. }
                | Reflex::SoundsOff
                | Reflex::SoundsTimer { .. },
                _,
            ) if self.d.sounds.is_none() => self.release(true, "sounds not enabled"),
            // Nobody to answer, no call to close: the words are for Home Assistant.
            (Reflex::IntercomReply, _) if !self.intercom.can_reply(Instant::now()) => {
                self.release(true, "nobody to answer")
            }
            (Reflex::IntercomHangUp, _) if !self.intercom.in_call() => {
                self.release(true, "no call")
            }
            _ => self.act(cmd, heard),
        }
    }

    /// The open question is whether to cancel something, and `heard` has a word for it ("annulla").
    fn asks_to_cancel(&self, heard: &str) -> bool {
        let grammar = self.d.reflexes.as_ref().and_then(|r| r.grammar.as_ref());
        self.question.is_some_and(|q| self.cancels(q))
            && grammar.is_some_and(|g| g.names_cancel(heard))
    }

    /// The utterance goes to Home Assistant (`over`: the speech is over, else live after the
    /// buffer). With Home Assistant's previous run still open it waits, buffering, for that
    /// run's end ([`Self::release_waiting`]).
    ///
    /// After a question, one in which the reflexes found no words goes only if it may be an
    /// answer (not the listening cue's echo), and once in a row: a room that makes noise, and a
    /// speech-to-text that hears words in it, must not keep the microphone open. To the brain's
    /// question it goes all the same: only its transcript comes back ([`Run::words_only`]), so
    /// the agent asks nothing more and the microphone stays closed after it.
    ///
    /// With the reflexes lost meanwhile nobody can say that it has no words (who speaks may not
    /// even have begun): it goes as any other.
    fn release(&mut self, over: bool, why: &'static str) {
        let lost = matches!(why, rv::WHY_LOST | NO_REFLEXES);
        let wordless = !lost && self.held_without_words();
        let again = self.wordless_sent && self.conv.as_ref().is_some_and(|c| c.answering.is_none());
        let Some(g) = &mut self.gate else { return };
        if g.want.is_some() {
            return;
        }
        if !over && g.st.is_some() {
            // The helper stops: the speech goes on to Home Assistant.
            if let Some(r) = &self.d.reflexes {
                r.link.send(ReflexRequest::End(g.id));
            }
        }
        if wordless && (again || !rv::may_answer(&g.vad)) {
            log::info!(event = "wordless", sent = false, again = again; "no words after a question ({why}): nothing sent");
            self.no_speech();
            return;
        }
        if let Some(c) = &mut self.conv {
            c.wordless = wordless;
            // Tried once: nothing is kept for another run.
            c.no_retry |= wordless;
        }
        // The reflexes sent it on: someone spoke, and gets a whole turn. A gate that only waits
        // for the previous run decided nothing: the window's time runs on.
        if g.st.is_some() {
            self.window_vad = None;
        }
        g.want = Some(Want {
            over,
            why,
            since: Instant::now(),
        });
        if let Some(r) = self.run.as_ref().filter(|r| !r.quiet(Instant::now())) {
            log::info!(event = "previous_run_wait", conversation = r.conv, why = why; "to Home Assistant ({why}) when its previous run ends");
        }
        self.release_waiting();
    }

    /// A release waiting for the previous run goes now if that run is over, or after
    /// [`PREVIOUS_RUN_CAP`] anyway.
    fn release_waiting(&mut self) {
        let Some(w) = self.gate.as_ref().and_then(|g| g.want) else {
            return;
        };
        if let Some(r) = self.run.as_ref().filter(|r| r.quiet(Instant::now())) {
            let conv = r.conv;
            log::info!(event = "previous_run_quiet", conversation = conv, quiet_s = r.last_heard.elapsed().as_secs_f64(), asked = r.asked_at.is_some(); "Home Assistant's run of conversation {conv} is quiet: over");
            self.run_over("quiet");
            return;
        }
        if let Some(r) = &self.run {
            if w.since.elapsed() < PREVIOUS_RUN_CAP {
                return;
            }
            let conv = r.conv;
            log::warn!(event = "previous_run_cap", conversation = conv, waited_s = w.since.elapsed().as_secs_f64(); "Home Assistant's run of conversation {conv} never ended: a new one anyway");
            self.end_turn(conv, "");
            self.run = None;
        }
        let Some(g) = self.gate.take() else { return };
        self.send_release(g, w.over, w.why);
    }

    /// The pipeline starts, the buffered audio follows in one burst, then `audio-stop` (`over`)
    /// or the live stream (still speaking). Without the listening cue and with short pauses, or
    /// Home Assistant would end the command there ([`rv::GateState::said`]).
    fn send_release(&mut self, g: Gate, over: bool, why: &str) {
        let wordless = self.conv.as_ref().is_some_and(|c| c.wordless);
        if wordless && (!self.ha_ready() || self.voice_off()) {
            log::info!(event = "wordless", sent = false; "no words after a question ({why}) and no Home Assistant for them: closed");
            self.nobody_spoke();
            return;
        }
        if g.st.is_some() {
            self.wordless_sent = wordless;
        }
        if !self.ha_ready() {
            log::info!(event = "no_home_assistant", why = why; "not a reflex ({why}) and no Home Assistant");
            self.mic_idle();
            self.d.mic.request_reset();
            self.stop_recorder();
            self.cue("not_understood");
            self.close("no_home_assistant");
            self.listen_deadline = None;
            self.go_idle();
            self.flash_until = Some(Instant::now() + self.cfg.offline_flash);
            self.ui(UiCommand::View(Phase::Offline));
            return;
        }
        let held = g.buf.len();
        // A sound without words over a question is sent once, whatever comes of it.
        let after_pause = (g.st.as_ref())
            .filter(|_| why == rv::WHY_NO_WORDS && !wordless)
            .and_then(|st| st.said_after_a_pause(&g.buf));
        let said = match &g.st {
            Some(st) => st.said(&g.buf),
            None => g.buf,
        };
        let left_out_s = (held - said.len()) as f64 / 16_000.0;
        let t = Instant::now();
        let mut ok = self.open_pipeline();
        let mut frames = 0u64;
        for (i, chunk) in said.chunks(reflex::vad::FRAME).enumerate() {
            if !ok {
                break;
            }
            self.chunk_buf.clear();
            for s in chunk {
                self.chunk_buf.extend_from_slice(&s.to_le_bytes());
            }
            let ts = (i * audio::FRAME_MS as usize) as i64;
            ok = self
                .d
                .sender
                .send_chunk(&AudioFormat::MIC, Some(ts), &self.chunk_buf)
                .is_ok();
            frames += 1;
        }
        if let Some(c) = &mut self.conv {
            if !c.no_retry {
                c.sent.extend_from_slice(&said);
            }
            c.frames_sent += frames;
            c.no_words = why == rv::WHY_NO_WORDS;
            c.after_pause = after_pause;
            c.first_chunk_at.get_or_insert(t);
            // The live frames go on from the buffer's end (timestamps from 0, as without it).
            c.first_frame = None;
            c.live_offset = frames;
        }
        log::info!(
            event = "reflex_release", why = why, audio_s = said.len() as f64 / 16_000.0, left_out_s = left_out_s, over = over, live = !over, burst_ms = t.elapsed().as_secs_f64() * 1000.0;
            "to Home Assistant ({why}): {:.1} s of audio in {:.0} ms{}",
            said.len() as f64 / 16_000.0,
            t.elapsed().as_secs_f64() * 1000.0,
            if over { ", speech over" } else { ", then live" }
        );
        if !ok {
            self.not_opened();
            return;
        }
        if over {
            self.send(&Message::AudioStop { timestamp: None });
            if let Some(c) = &mut self.conv {
                c.audio_stop_sent = true;
            }
            self.end_listening();
        } else {
            // Home Assistant listens on, live; our detector (it has heard everything so far)
            // ends it at the user's silence, Home Assistant's own end of speech otherwise.
            if self.window_vad.is_some() {
                // A conversation mode window that waited for the previous run: still a window,
                // its time counted from its start, with what was heard while it waited.
                self.window_vad = Some(g.vad.clone());
            } else {
                self.listen_deadline = Some(Instant::now() + self.cfg.listen_timeout);
            }
            self.live_vad = Some(g.vad);
        }
    }

    /// A reflex: done by the body, answered on the screen with the done sound.
    fn act(&mut self, cmd: Reflex, heard: &str) {
        self.gate = None;
        self.mic_idle();
        self.d.mic.request_reset();
        self.listen_deadline = None;
        let now = now_unix();
        // Sent after the conversation ends, so they are the screen's last word ("spegni lo
        // schermo" after the view went back home).
        let mut after: Vec<UiCommand> = Vec::new();
        // "Ripeti": how long the replay plays (the answer stays on screen as long).
        let mut replay_for: Option<Duration> = None;
        // The words said aloud when they differ from the screen's ("5 minuti" for "05:00").
        let mut spoken: Option<String> = None;
        let answer = match &cmd {
            Reflex::Time => {
                let n = crate::alarms::Now::local();
                let time = format!("{:02}:{:02}", n.hour, n.minute);
                self.reflex_text("reflex_time", &[("time", &time)])
            }
            Reflex::TimerStart { seconds, name } => {
                let seconds = *seconds;
                let id = self.d.timers.start_local(name.clone(), seconds, now);
                log::info!(event = "timer_started", id = id.as_str(), seconds = seconds, name = name.as_deref().unwrap_or(""), by = "reflex"; "timer {id}: {seconds} s (reflex)");
                self.refresh_rows(true);
                let d = crate::timers::format_left(seconds as f64);
                let said = self.said_duration(seconds as f64);
                let (key, mut args) = match name {
                    Some(n) => ("reflex_timer_set_named", vec![("name", n.as_str())]),
                    None => ("reflex_timer_set", vec![]),
                };
                args.push(("duration", &said));
                spoken = Some(self.reflex_text(key, &args));
                args.pop();
                args.push(("duration", &d));
                self.reflex_text(key, &args)
            }
            Reflex::TimerCancel { name } => {
                let ids: Vec<String> = match name {
                    Some(n) => self.d.timers.named(n),
                    None => self.d.timers.rows(now).into_iter().map(|t| t.id).collect(),
                };
                for id in &ids {
                    self.d.timers.cancel(id);
                    log::info!(event = "timer_cancelled", id = id.as_str(), by = "reflex"; "timer {id} cancelled (reflex)");
                }
                self.refresh_rows(true);
                match (ids.len(), name) {
                    (0, Some(n)) => self.reflex_text("reflex_no_timer_named", &[("name", n)]),
                    (0, None) => self.reflex_text("reflex_no_timer", &[]),
                    (1, Some(n)) => {
                        self.reflex_text("reflex_timer_cancelled_named", &[("name", n)])
                    }
                    (1, None) => self.reflex_text("reflex_timer_cancelled", &[]),
                    (n, _) => self.reflex_text("reflex_timers_cancelled", &[("n", &n.to_string())]),
                }
            }
            Reflex::TimerLeft { name: None } => match self.d.timers.next_due() {
                Some(due) => {
                    let left = crate::timers::format_left(due - now);
                    let said = self.said_duration(due - now);
                    spoken = Some(self.reflex_text("reflex_timer_left", &[("left", &said)]));
                    self.reflex_text("reflex_timer_left", &[("left", &left)])
                }
                None => self.reflex_text("reflex_no_timer", &[]),
            },
            Reflex::TimerLeft { name: Some(n) } => {
                let left = self
                    .d
                    .timers
                    .named(n)
                    .iter()
                    .filter_map(|id| self.d.timers.get(id))
                    .map(|t| t.remaining(now))
                    .min_by(f64::total_cmp);
                match left {
                    Some(l) => {
                        let left = crate::timers::format_left(l);
                        let said = self.said_duration(l);
                        spoken = Some(self.reflex_text(
                            "reflex_timer_left_named",
                            &[("name", n), ("left", &said)],
                        ));
                        self.reflex_text("reflex_timer_left_named", &[("name", n), ("left", &left)])
                    }
                    None => self.reflex_text("reflex_no_timer_named", &[("name", n)]),
                }
            }
            Reflex::TimerList => {
                let rows = self.d.timers.rows(now);
                if rows.is_empty() {
                    self.reflex_text("reflex_no_timer", &[])
                } else {
                    let item = |r: &TimerView, left: &str| {
                        let key = if r.paused {
                            "reflex_timer_item_paused"
                        } else {
                            "reflex_timer_item"
                        };
                        self.reflex_text(key, &[("name", &r.name), ("left", left)])
                    };
                    let items: Vec<String> = rows.iter().map(|r| item(r, &r.left)).collect();
                    let said: Vec<String> = rows
                        .iter()
                        .map(|r| {
                            let left = self.d.timers.get(&r.id).map(|t| t.remaining(now));
                            item(r, &left.map_or(r.left.clone(), |l| self.said_duration(l)))
                        })
                        .collect();
                    spoken = Some(format!("{}.", said.join("; ")));
                    format!("{}.", items.join("; "))
                }
            }
            Reflex::AlarmSet { hour, minute } => {
                let (hour, minute) = (*hour, *minute);
                let id = self.d.alarms.add(hour, minute, 0);
                log::info!(event = "alarm_set", id = id, days = 0, by = "reflex"; "alarm {hour:02}:{minute:02} set (reflex)");
                self.ui(UiCommand::Alarms(self.d.alarms.list().to_vec()));
                let time = format!("{hour:02}:{minute:02}");
                self.reflex_text("reflex_alarm_set", &[("time", &time)])
            }
            Reflex::AlarmCancel => {
                let next = self
                    .d
                    .alarms
                    .next_within(crate::alarms::Now::local(), 24 * 60)
                    .map(|(a, _)| a.clone());
                match next {
                    Some(a) if a.days == 0 => {
                        self.d.alarms.remove(a.id);
                        self.ui(UiCommand::Alarms(self.d.alarms.list().to_vec()));
                        self.reflex_text("reflex_alarm_cancelled", &[("time", &a.time())])
                    }
                    Some(a) => self.reflex_text("reflex_alarm_repeats", &[("time", &a.time())]),
                    None => self.reflex_text("reflex_no_alarm", &[]),
                }
            }
            Reflex::VolumeUp | Reflex::VolumeDown => {
                let dir = if cmd == Reflex::VolumeUp { 1 } else { -1 };
                // Two steps: a spoken "alza" should be heard.
                for _ in 0..2 {
                    self.on_volume(VolumeRequest::Step { dir, repeat: true });
                }
                let p = self.d.volume.as_ref().map_or(0, |v| v.percent());
                self.reflex_text("reflex_volume", &[("percent", &p.to_string())])
            }
            Reflex::VolumeSet { percent } => {
                let percent = *percent;
                self.on_volume(VolumeRequest::Set(percent.max(5)));
                let p = self.d.volume.as_ref().map_or(percent, |v| v.percent());
                self.reflex_text("reflex_volume", &[("percent", &p.to_string())])
            }
            // The answer to the brain's question went with `reflex`; otherwise nothing to do.
            Reflex::Silence | Reflex::No | Reflex::Yes => String::new(),
            Reflex::MusicPause | Reflex::MusicPlay | Reflex::MusicNext | Reflex::MusicPrevious => {
                use crate::airplay::Remote;
                let (remote, key) = match cmd {
                    Reflex::MusicPause => (Remote::Pause, "reflex_music_pause"),
                    Reflex::MusicPlay => (Remote::Play, "reflex_music_play"),
                    Reflex::MusicNext => (Remote::Next, "reflex_music_next"),
                    _ => (Remote::Previous, "reflex_music_previous"),
                };
                // A bare "stop" silences what sounds, as the Stop key at home: the music first,
                // else the background sounds (all off, their own confirmation).
                let music_sounds = self.d.radio.as_ref().is_some_and(|r| r.sounding())
                    || self.d.music.as_ref().is_some_and(|m| m.playing());
                if remote == Remote::Pause
                    && !music_sounds
                    && self.d.sounds.as_ref().is_some_and(|s| s.sounding())
                {
                    log::info!(event = "sounds_stop", by = "reflex"; "\"stop\" with only the background sounds: all off");
                    self.sounds_reflex(&Reflex::SoundsOff)
                } else if self.radio_is_music() {
                    // The radio is the music: pause closes the stream, play opens it again,
                    // next and previous walk the favourites.
                    self.radio_command(match remote {
                        Remote::Pause => crate::radio::Command::Pause,
                        Remote::Play => crate::radio::Command::Resume,
                        Remote::Next => crate::radio::Command::Next,
                        _ => crate::radio::Command::Previous,
                    });
                    self.reflex_text(key, &[])
                } else {
                    match self.d.music.as_ref().filter(|m| m.session()) {
                        Some(m) => {
                            // "Play" after Alfred's own Stop: the local mute goes too.
                            if remote == Remote::Play && m.muted() {
                                m.toggle_mute();
                            }
                            m.remote(remote);
                            self.reflex_text(key, &[])
                        }
                        None => self.reflex_text("reflex_no_music", &[]),
                    }
                }
            }
            Reflex::RadioOn | Reflex::RadioNext | Reflex::RadioOff => self.radio_reflex(&cmd),
            Reflex::SoundOn { .. }
            | Reflex::SoundOff { .. }
            | Reflex::SoundsOff
            | Reflex::SoundsTimer { .. } => self.sounds_reflex(&cmd),
            Reflex::IntercomReply | Reflex::IntercomHangUp => {
                let now = Instant::now();
                let (_, acts) = if cmd == Reflex::IntercomReply {
                    self.intercom.reply(now)
                } else {
                    self.intercom.hang_up(now)
                };
                self.intercom_do(acts);
                String::new()
            }
            Reflex::Repeat => match self.tape.last(Instant::now()) {
                Some(a) => {
                    let s = self.d.player.open_stream(a.format);
                    if let Err(e) = s.push(&a.pcm) {
                        log::warn!("repeat: {e}");
                    }
                    s.finish();
                    replay_for = Some(a.duration());
                    log::info!(event = "repeat", seconds = a.duration().as_secs_f64(); "repeating the last answer ({:.1} s)", a.duration().as_secs_f64());
                    let text = a.text.clone();
                    self.replay = Some(s);
                    text
                }
                None => self.reflex_text("reflex_nothing_to_repeat", &[]),
            },
            Reflex::ScreenOff => {
                after.push(UiCommand::ScreenOff);
                String::new()
            }
            Reflex::TakePhoto => {
                after.push(UiCommand::TakePhoto);
                self.reflex_text("reflex_photo", &[])
            }
            Reflex::DoNotDisturb { .. } | Reflex::DoNotDisturbMorning | Reflex::GoodNight => {
                let local = local_seconds_of_day(now as i64);
                let until = match &cmd {
                    Reflex::DoNotDisturb { seconds: Some(s) } => now as u64 + s,
                    Reflex::DoNotDisturb { seconds: None } => dnd_default_until(now as i64, local),
                    _ => next_morning(now as i64, local),
                };
                self.set_dnd(Some(until));
                after.push(UiCommand::DoNotDisturb(Some(until)));
                if cmd == Reflex::GoodNight {
                    after.push(UiCommand::ScreenOff);
                    String::new()
                } else {
                    let n = crate::alarms::Now::at(until as i64);
                    let time = format!("{:02}:{:02}", n.hour, n.minute);
                    self.reflex_text("reflex_dnd_on", &[("time", &time)])
                }
            }
            Reflex::DoNotDisturbOff => {
                self.set_dnd(None);
                after.push(UiCommand::DoNotDisturb(None));
                self.reflex_text("reflex_dnd_off", &[])
            }
        };
        self.stop_recorder();
        log::info!(event = "reflex_done", heard = heard, answer = answer.as_str(); "reflex done: {heard:?} → {answer:?}");
        // A nod, but not for the photo's countdown nor for a yes to the house (its card answers).
        if !matches!(cmd, Reflex::TakePhoto | Reflex::Yes) {
            after.push(UiCommand::ReflexDone);
        }
        // Each reflex has its own sound: it is clear the body did it (Home Assistant answers aloud).
        let cue_name: Option<&'static str> = match &cmd {
            Reflex::Time => Some("time"),
            Reflex::TimerStart { .. } => Some("timer_set"),
            Reflex::AlarmSet { .. } => Some("alarm_set"),
            Reflex::TimerCancel { .. } | Reflex::AlarmCancel => Some("cancelled"),
            // Soft and low: the screen goes dark, the evening goes quiet.
            Reflex::Silence | Reflex::No | Reflex::ScreenOff | Reflex::GoodNight => Some("silence"),
            // The countdown ticks on the camera page.
            Reflex::TakePhoto => None,
            // The house card shows what follows (done, with Undo).
            Reflex::Yes => None,
            Reflex::TimerLeft { .. } | Reflex::TimerList => Some("done"),
            Reflex::DoNotDisturb { .. } | Reflex::DoNotDisturbMorning | Reflex::DoNotDisturbOff => {
                Some("done")
            }
            Reflex::MusicPause | Reflex::MusicPlay | Reflex::MusicNext | Reflex::MusicPrevious => {
                Some("done")
            }
            Reflex::RadioOn | Reflex::RadioNext | Reflex::RadioOff => Some("done"),
            // The intercom has its own.
            Reflex::IntercomReply | Reflex::IntercomHangUp => None,
            Reflex::SoundOn { .. }
            | Reflex::SoundOff { .. }
            | Reflex::SoundsOff
            | Reflex::SoundsTimer { .. } => Some("done"),
            // The voice itself is the answer; with nothing to repeat, the done sound.
            Reflex::Repeat if replay_for.is_some() => None,
            Reflex::Repeat => Some("done"),
            // The volume keys' own tick already plays at the new level.
            Reflex::VolumeUp | Reflex::VolumeDown | Reflex::VolumeSet { .. } => None,
        };
        let cue = cue_name.and_then(|n| self.clip(n));
        // Said aloud in Home Assistant's voice when it comes in time; else the sound, as
        // offline (never both).
        let say = spoken.unwrap_or_else(|| answer.clone());
        // Do not disturb is quiet, but the answer to the command that just switched it on is
        // said: the user asked and waits for it.
        let just_asked_quiet = matches!(
            cmd,
            Reflex::DoNotDisturb { .. } | Reflex::DoNotDisturbMorning | Reflex::GoodNight
        );
        let quiet = self.dnd(now_unix()) && !just_asked_quiet;
        let voiced = cue
            .as_ref()
            .filter(|_| crate::voice::speak_reflex(true, &answer, self.d.voice.is_some(), quiet));
        let id = self.next_voice_id;
        let online = self.ha.is_connected();
        self.speaking_text = say.clone();
        if let (Some(c), Some(v)) = (voiced, &self.d.voice) {
            v.say(id, &say, online);
            self.next_voice_id += 1;
            self.voice_wait = Some(VoiceWait {
                id,
                cue: c.clone(),
                text: say,
                deadline: Instant::now() + crate::voice::VOICE_WAIT,
            });
        } else if let Some(n) = cue_name {
            self.cue(n);
        }
        if let Some(c) = &mut self.conv {
            c.heard = heard.to_string();
            c.answer = answer.clone();
            c.transcript_at = Some(Instant::now());
        }
        if answer.is_empty() && replay_for.is_none() {
            self.close("reflex");
            self.go_idle();
            for c in after {
                self.ui(c);
            }
            return;
        }
        self.ui(UiCommand::Heard(heard.to_string()));
        self.ui(UiCommand::Answer(answer));
        self.wave.clear();
        // A replay ends the view when it has played (AudioEvent::Finished); this is the
        // fallback.
        self.local_until =
            Some(Instant::now() + replay_for.map_or(LOCAL_ANSWER, |d| d + Duration::from_secs(2)));
        self.set_phase(Phase::Speaking);
        for c in after {
            self.ui(c);
        }
    }

    /// "Radio", "cambia stazione", "spegni la radio": the radio's reflexes ([`radio_plan`]), and
    /// the answer they show and say.
    fn radio_reflex(&mut self, cmd: &Reflex) -> String {
        let Some(r) = self.d.radio.clone() else {
            return self.reflex_text("reflex_radio_unavailable", &[]);
        };
        let playing = r.status().filter(|s| s.sounding()).map(|s| s.station);
        let target = match cmd {
            Reflex::RadioNext => r.next_target(),
            _ => r.resume_target(),
        };
        match radio_plan(cmd, r.is_on(), playing.as_ref(), target.as_ref()) {
            RadioPlan::Do(c, key, station) => {
                self.radio_command(c);
                self.reflex_text(key, &[("station", &station)])
            }
            RadioPlan::Say(key, station) => self.reflex_text(key, &[("station", &station)]),
        }
    }

    /// "Metti la pioggia", "togli il camino", "spegni i suoni", "spegni i suoni fra mezz'ora":
    /// the background sounds' reflexes ([`sounds_plan`]); the command takes the screen's road
    /// ([`Self::sounds_command`]), so a refusal reaches the screen as the engine's own.
    fn sounds_reflex(&mut self, cmd: &Reflex) -> String {
        let Some(s) = self.d.sounds.clone() else {
            // Not offered with the sounds off (`reflex` sends these to Home Assistant).
            return String::new();
        };
        let plan = sounds_plan(cmd, &s.status());
        let (key, sound, minutes) = match &plan {
            SoundsPlan::Do(_, key, sound, minutes) | SoundsPlan::Say(key, sound, minutes) => {
                (*key, sound.clone(), minutes.to_string())
            }
        };
        let name = if sound.is_empty() {
            String::new()
        } else {
            self.reflex_text(&sound_name_key(&sound), &[])
        };
        if let SoundsPlan::Do(c, ..) = plan {
            self.sounds_command(c);
        }
        self.reflex_text(key, &[("sound", &name), ("minutes", &minutes)])
    }

    /// A command for the background sounds, from the screen, the panel or a reflex.
    fn sounds_command(&mut self, c: crate::sounds::Command) {
        match &self.d.sounds {
            Some(s) => s.command(c),
            None => {
                log::info!(event = "sounds_off"; "sounds: not enabled, {c:?} refused");
                self.ui(UiCommand::Sounds(crate::sounds::Event::Refused(
                    crate::sounds::Refusal::Disabled,
                )));
            }
        }
    }

    /// The reflex's answer still on screen (not stopped, not replaced by a new conversation).
    fn reflex_showing(&self) -> bool {
        self.phase == Phase::Speaking && self.local_until.is_some()
    }

    /// The voice of a reflex's answer: played if still awaited, else (late) dropped.
    fn on_voice(&mut self, r: crate::voice::VoiceReply) {
        if self.asking_voice.as_ref().is_some_and(|a| a.voice == r.id) {
            self.on_ask_voice(r.speech);
            return;
        }
        if let Some((id, until)) = self.notice_wait
            && id == r.id
        {
            self.notice_wait = None;
            if let Some(sp) = r.speech
                && Instant::now() < until
                && self.phase != Phase::Ringing
            {
                let s = self.d.player.open_stream(sp.format);
                if let Err(e) = s.push(&sp.pcm) {
                    log::warn!("question notice: {e}");
                }
                s.finish();
                log::info!(event = "question_notice", seconds = sp.duration().as_secs_f64(); "question notice said aloud");
            }
            return;
        }
        // The words of a timer that rang: said, then the bell.
        if let Some((id, until)) = self.ring_wait
            && id == r.id
        {
            self.ring_wait = None;
            let mut after = Duration::ZERO;
            if let Some(sp) = r.speech
                && Instant::now() < until
                && self.phase == Phase::Ringing
            {
                let s = self.d.player.open_stream(sp.format);
                if let Err(e) = s.push(&sp.pcm) {
                    log::warn!("ring voice: {e}");
                }
                s.finish();
                after = sp.duration() + Duration::from_millis(400);
                self.speaking_since = Some(Instant::now());
                self.speaking_len = Some(sp.duration());
                log::info!(event = "ring_voice", seconds = sp.duration().as_secs_f64(); "the ringing said aloud: {:?}", self.speaking_text);
                self.ring_speech = Some(s);
            }
            if self.phase == Phase::Ringing {
                self.bell_at = Some(Instant::now() + after);
            }
            return;
        }
        // Words of a UiEvent::Say: played if they came in time and nothing else speaks.
        if let Some((id, until)) = self.say_wait
            && id == r.id
        {
            self.say_wait = None;
            if let Some(sp) = r.speech
                && Instant::now() < until
                && !self.speaker_busy()
                && matches!(self.phase, Phase::Home | Phase::Offline)
            {
                let s = self.d.player.open_stream(sp.format);
                if let Err(e) = s.push(&sp.pcm) {
                    log::warn!("say: {e}");
                }
                s.finish();
                log::info!(event = "say", seconds = sp.duration().as_secs_f64(); "said aloud");
            }
            return;
        }
        let Some(w) = self.voice_wait.take_if(|w| w.id == r.id) else {
            log::debug!("voice {}: too late, not played", r.id);
            return;
        };
        if !self.reflex_showing() {
            return;
        }
        let Some(sp) = r.speech else {
            log::info!(event = "reflex_voice", voiced = false; "no voice for {:?}: the sound", w.text);
            self.d.player.play(&w.cue);
            return;
        };
        let dur = sp.duration();
        self.speaking_since = Some(Instant::now());
        self.speaking_len = Some(dur);
        let s = self.d.player.open_stream(sp.format);
        if let Err(e) = s.push(&sp.pcm) {
            log::warn!("reflex voice: {e}");
        }
        s.finish();
        // "Ripeti" repeats it as it repeats Home Assistant's answers.
        self.tape.start(sp.format);
        self.tape.push(&sp.pcm);
        self.tape.commit(&w.text, Instant::now());
        log::info!(event = "reflex_voice", voiced = true, seconds = dur.as_secs_f64(); "reflex answer said aloud ({:.1} s)", dur.as_secs_f64());
        if let Some(old) = self.replay.replace(s) {
            old.abort();
        }
        // The view ends when it has played (AudioEvent::Finished, as a replay); the fallback.
        self.local_until = Some(Instant::now() + dur + Duration::from_secs(2));
    }

    /// The voice did not come in time: the reflex's sound, as offline.
    fn voice_late(&mut self) {
        if let Some(w) = self.voice_wait.take() {
            log::info!(event = "reflex_voice", voiced = false, late = true; "the voice is late for {:?}: the sound", w.text);
            if self.reflex_showing() {
                self.d.player.play(&w.cue);
            }
        }
    }

    /// "Non disturbare" on until then, or off.
    fn set_dnd(&mut self, until: Option<u64>) {
        self.dnd_until = until;
        log::info!(event = "do_not_disturb", until = until.map_or(-1, |u| u as i64); "do not disturb {}", until.map_or("off".to_string(), |u| format!("until {u}")));
    }

    fn dnd(&self, now: f64) -> bool {
        self.dnd_until.is_some_and(|u| now < u as f64)
    }

    /// Night hours of Settings → Screen, now.
    fn night(&self) -> bool {
        self.d.settings.as_ref().is_some_and(|s| {
            let (on, start, end) = s.night();
            crate::ui::screen::is_night(crate::alarms::Now::local().hour, on, start, end)
        })
    }

    /// A duration as words to say ("5 minuti e 30 secondi"), not as the screen's "05:30".
    fn said_duration(&self, secs: f64) -> String {
        let parts: Vec<String> = duration_parts(secs)
            .into_iter()
            .map(|(unit, n)| {
                let key = format!("say_{unit}{}", if n == 1 { "" } else { "s" });
                self.reflex_text(&key, &[("n", &n.to_string())])
            })
            .collect();
        match parts.split_last() {
            Some((last, rest)) if !rest.is_empty() => {
                let and = self.reflex_text("say_and", &[]);
                format!("{} {and} {last}", rest.join(", "))
            }
            Some((last, _)) => last.clone(),
            None => self.reflex_text("say_seconds", &[("n", "0")]),
        }
    }

    /// Words of the body's own (locales/<lang>.toml) with `{x}` replaced: the reflexes' answers,
    /// and what is said with the reflexes off too (a question's end, a ringing alarm).
    fn reflex_text(&self, key: &str, args: &[(&str, &str)]) -> String {
        let mut t = self.words.as_ref().map_or(key, |l| l.text(key)).to_string();
        for (k, v) in args {
            t = t.replace(&format!("{{{k}}}"), v);
        }
        t
    }

    // ---- Home Assistant -----------------------------------------------------------------

    /// Home Assistant's side of the satellite changed: told before the screen redraws.
    fn set_ha(&mut self, ha: HaLink) {
        self.ha = ha;
        self.d.presence.set(self.ha_ready());
    }

    fn on_server(&mut self, e: ServerEvent) {
        match e {
            ServerEvent::Connected(peer) => {
                self.set_ha(HaLink::Connected {
                    paused: false,
                    ready: false,
                });
                log::info!(event = "connected", peer = peer.to_string().as_str(); "connected from {peer}");
            }
            ServerEvent::Disconnected(peer, reason) => {
                let was_ready = matches!(self.ha, HaLink::Connected { ready: true, .. });
                self.set_ha(HaLink::Disconnected);
                let reason = match reason {
                    Disconnect::Io(s) => format!("io: {s}"),
                    r => format!("{r:?}").to_lowercase(),
                };
                if was_ready || self.conv.is_some() {
                    log::info!(event = "disconnected", peer = peer.to_string().as_str(), reason = reason.as_str(); "{peer} disconnected ({reason})");
                } else {
                    log::debug!("{peer} disconnected ({reason}) before run-satellite (a probe)");
                }
                self.stray_audio = false;
                self.opening = None;
                self.intercom_drop();
                if let Some(r) = self.run.clone() {
                    self.end_turn(r.conv, "");
                    self.run = None;
                }
                if self.gate.as_ref().is_some_and(|g| g.want.is_some()) {
                    // Held for Home Assistant: it is gone.
                    self.release_waiting();
                    return;
                }
                if self.gate.is_some() || self.local_until.is_some() {
                    // A reflex in progress does not need Home Assistant.
                    return;
                }
                if self.conv.is_some() {
                    self.stop_recorder();
                    self.close("disconnected");
                }
                self.go_idle();
            }
            ServerEvent::Rejected(peer) => log::debug!("rejected {peer}: not in satellite.allowed"),
            ServerEvent::Message(m) => self.on_message(m),
        }
    }

    fn on_message(&mut self, m: Message) {
        let pipeline = matches!(
            m,
            Message::Transcript(_)
                | Message::Synthesize(_)
                | Message::AudioStart { .. }
                | Message::AudioChunk { .. }
                | Message::AudioStop { .. }
                | Message::VoiceStarted { .. }
                | Message::VoiceStopped { .. }
                | Message::Error { .. }
        );
        if pipeline && self.open_audio(&m) {
            return;
        }
        self.dispatch(m, pipeline);
    }

    /// A message, once what it belongs to can be told (`pipeline`: of a run, or an announcement).
    fn dispatch(&mut self, m: Message, pipeline: bool) {
        if pipeline {
            if let Some(r) = &mut self.run {
                r.last_heard = Instant::now();
                r.answered |= matches!(m, Message::Synthesize(_));
                r.understood |= matches!(m, Message::Transcript(_) | Message::Synthesize(_));
            }
            let audio = matches!(
                m,
                Message::AudioStart { .. } | Message::AudioChunk { .. } | Message::AudioStop { .. }
            );
            let conv = self.conv.as_ref().map(|c| (c.id, c.trigger));
            // A message for the queue, also in the middle of a run.
            let start = matches!(m, Message::AudioStart { .. });
            if audio && (self.stray_audio || (start && self.message_waits_here())) {
                return self.on_stray_audio(m);
            }
            match (&self.run, conv) {
                // The current conversation's run.
                (Some(r), Some((id, _))) if r.conv == id => {}
                // A run whose conversation is gone or replaced.
                (Some(_), _) => return self.on_previous_run(m),
                // Audio with no run: an announcement (or its end), unless a conversation of
                // ours is on (held back for the reflexes): then it is swallowed.
                (None, Some((_, t))) if t != Trigger::Announcement && audio => {
                    return self.on_stray_audio(m);
                }
                (None, None) if (self.stray_audio || self.rec.is_some()) && audio => {
                    return self.on_stray_audio(m);
                }
                (None, _) if audio => {}
                // Its words after its audio (Home Assistant may send them in either order).
                (None, Some((id, _))) if self.last_run_conv == Some(id) => {}
                (None, _) => {
                    log::debug!("{} with no run open: ignored", m.kind());
                    return;
                }
            }
        }
        match m {
            Message::Describe | Message::Ping { .. } | Message::Pong { .. } | Message::Info(_) => {
                log::trace!("{}", m.kind())
            }
            Message::RunSatellite => {
                if let HaLink::Connected { .. } = self.ha {
                    self.set_ha(HaLink::Connected {
                        paused: false,
                        ready: true,
                    });
                }
                log::info!(event = "run_satellite"; "run-satellite");
                if matches!(self.phase, Phase::Offline | Phase::Home) {
                    self.go_idle();
                }
            }
            Message::PauseSatellite => {
                if let HaLink::Connected { ready, .. } = self.ha {
                    self.set_ha(HaLink::Connected {
                        paused: true,
                        ready,
                    });
                }
                log::info!(event = "pause_satellite"; "pause-satellite");
                self.intercom_drop();
                if self.conv.is_some() {
                    self.stop_recorder();
                    self.close("paused");
                }
                self.go_idle();
            }
            Message::Transcribe { language } => {
                // Its speech-to-text started: no retry for a missing provider any more, the
                // audio kept for one is not needed.
                let current = self.run.as_ref().map(|r| r.conv);
                if let Some(c) = self.conv.as_mut().filter(|c| Some(c.id) == current) {
                    c.no_retry = true;
                    c.sent = Vec::new();
                }
                log::info!(event = "transcribe", language = language.as_deref().unwrap_or(""); "pipeline language {}", language.as_deref().unwrap_or("?"))
            }
            Message::VoiceStarted { .. } => log::debug!("voice-started"),
            Message::VoiceStopped { .. } => {
                log::debug!("voice-stopped");
                if self.phase == Phase::Listening
                    && self.conv.as_ref().is_some_and(|c| !c.policy.swallows())
                {
                    self.end_listening();
                }
            }
            Message::Transcript(t) => self.on_transcript(t.text),
            Message::Synthesize(s) => {
                let mut quiet = false;
                if let Some(id) = self.conv.as_ref().map(|c| c.id) {
                    self.end_turn(id, &s.text);
                }
                if let Some(c) = &mut self.conv {
                    c.synth_at = Some(Instant::now());
                    if !c.policy.swallows() {
                        c.answer = s.text.clone();
                        quiet = c.policy == AnswerPolicy::AfterCommand
                            && !c.for_later
                            && quiet_after_command(&s.text);
                        if !quiet {
                            self.ui(UiCommand::Answer(s.text));
                        }
                    }
                }
                if quiet {
                    self.end_quietly();
                }
            }
            Message::AudioStart { format, .. } => self.on_audio_start(format),
            Message::AudioChunk { audio, .. } => self.on_audio_chunk(&audio),
            Message::AudioStop { .. } => {
                self.on_audio_stop();
                self.run_over("audio-stop");
            }
            Message::Error { text, code } => {
                self.on_error(text, code);
                self.run_over("error");
            }
            Message::TimerStarted(t) => {
                let now = now_unix();
                self.d.timers.start(&t, now);
                log::info!(event = "timer_started", id = t.id.as_str(), seconds = t.total_seconds, name = t.name.as_deref().unwrap_or(""); "timer {} started: {} s", t.id, t.total_seconds);
                self.refresh_rows(true);
            }
            Message::TimerUpdated(u) => {
                let created = self.d.timers.update(&u, now_unix());
                log::info!(event = "timer_updated", id = u.id.as_str(), seconds = u.total_seconds, active = u.is_active, created = created; "timer {} updated: {} s left{}", u.id, u.total_seconds, if u.is_active { "" } else { " (paused)" });
                self.refresh_rows(true);
            }
            Message::TimerCancelled { id } => {
                let removed = self.d.timers.remove(&id).is_some();
                log::info!(event = "timer_cancelled", id = id.as_str(), known = removed; "timer {id} cancelled");
                if let Some(i) = self.ringing.iter().position(|r| *r == id) {
                    self.ringing.remove(i);
                    if self.ringing.is_empty() {
                        self.stop_bell();
                        if self.phase == Phase::Ringing {
                            self.go_idle();
                        }
                    } else {
                        self.show_ringing();
                    }
                }
                self.refresh_rows(true);
            }
            Message::TimerFinished { id } => {
                if self.d.timers.was_rung(&id) {
                    if !self.ringing.contains(&id) {
                        self.d.timers.remove(&id);
                    }
                    log::info!(event = "timer_finished", id = id.as_str(), rung_locally = true; "timer {id} finished by Home Assistant after the local ring");
                } else {
                    log::info!(event = "timer_finished", id = id.as_str(), rung_locally = false; "timer {id} finished by Home Assistant: ringing");
                    if self.d.timers.get(&id).is_none() {
                        let t = wyoming::TimerStarted {
                            id: id.clone(),
                            total_seconds: 0,
                            name: None,
                            start_hours: None,
                            start_minutes: None,
                            start_seconds: None,
                        };
                        self.d.timers.start(&t, now_unix());
                    }
                    if self.phase.in_conversation() {
                        // Rung by the next tick after the conversation (due now).
                    } else {
                        self.ring(vec![id]);
                    }
                }
                self.refresh_rows(true);
            }
            Message::Played => log::debug!("played from Home Assistant (ignored)"),
            Message::Unknown(e) => log::debug!("ignored message {}", e.kind),
            other => log::debug!("ignored message {}", other.kind()),
        }
    }

    /// The transcript of a run that ends with it ([`Run::words_only`]): a plain yes is the yes the
    /// reflexes missed. Anything else answers nothing: the question stays on the screen.
    fn on_answer_words(&mut self, text: &str) {
        self.run_over("transcript");
        let Some(c) = &self.conv else { return };
        let working = matches!(self.phase, Phase::Listening | Phase::Thinking);
        if c.policy.swallows() {
            self.close("stopped");
            if working {
                self.go_idle();
            }
            return;
        }
        let open = c.answering.is_some() && c.answering == self.question && !self.question_pin;
        let cancels = c.answering.is_some_and(|q| self.cancels(q));
        let grammar = self.d.reflexes.as_ref().and_then(|r| r.grammar.as_ref());
        let clear = grammar.map_or_else(
            || reflex::grammar::plain_yes(text),
            |g| g.clear_yes(text, cancels),
        );
        let yes = working && open && clear;
        log::info!(event = "answer_words", text = text, yes = yes; "no words for the reflexes, Home Assistant heard {text:?}: {}", if yes { "yes" } else { "no answer" });
        if yes {
            self.reflex(Reflex::Yes, text);
        } else {
            self.nobody_spoke();
        }
    }

    fn on_transcript(&mut self, text: String) {
        if self.run.as_ref().is_some_and(|r| r.words_only) {
            self.on_answer_words(&text);
            return;
        }
        let Some(c) = &mut self.conv else {
            log::debug!("transcript with no conversation");
            return;
        };
        if crate::ha::setup::is_speech_hint(&text) {
            // Home Assistant's agent answers it all the same: as a stopped conversation's.
            log::info!(event = "no_speech", code = "prompt"; "the transcription wrote its own prompt: no words");
            let (id, swallowed) = (c.id, c.policy.swallows());
            if !swallowed && !self.phase.in_conversation() {
                // A timer rings over it: that stays.
                c.swallow(Swallow::Stopped);
            }
            // Before the conversation closes: the turn lasts as long as its run.
            self.start_turn(id, &text, None, false);
            if !swallowed && self.phase.in_conversation() {
                self.nobody_spoke();
            }
            return;
        }
        c.transcript_at = Some(Instant::now());
        c.heard = text.clone();
        log::info!(event = "transcript", text = text.as_str(); "heard: {text}");
        let (id, answering, swallowed) = (c.id, c.answering, c.policy.swallows());
        let follows = c.trigger == Trigger::FollowUp;
        self.start_turn(id, &text, answering, follows);
        if swallowed {
            return;
        }
        if self.phase == Phase::Listening {
            self.end_listening();
        }
        // Heard: the answer's words come within seconds (a web search included). An empty
        // answer (the model said nothing) or a model that hangs sends nothing at all: the
        // conversation ends then, not after the whole think timeout.
        let after = Instant::now() + AFTER_TRANSCRIPT;
        if self.think_deadline.is_none_or(|t| t > after) {
            self.think_deadline = Some(after);
        }
        // An empty transcript is followed by an `error`: wait for it.
        self.ui(UiCommand::Heard(text));
    }

    /// A message of Home Assistant's previous run (its conversation stopped, replaced, or the
    /// question's asking request): never shown nor played; its turn still reaches the brain,
    /// its `audio-stop` is acknowledged with `played` and its end lets a waiting utterance go.
    fn on_previous_run(&mut self, m: Message) {
        let Some(r) = self.run.clone() else { return };
        match m {
            Message::Transcript(_) if r.words_only => {
                log::info!(event = "previous_run_over", conversation = r.conv; "conversation {}'s run ended with its transcript: swallowed", r.conv);
                self.run_over("transcript");
            }
            Message::Transcript(t) => {
                log::info!(event = "previous_run", conversation = r.conv, text = t.text.as_str(); "transcript of conversation {}'s run: {}", r.conv, t.text);
                self.start_turn(r.conv, &t.text, r.answering, r.follows);
            }
            Message::Synthesize(s) => {
                log::info!(event = "previous_run", conversation = r.conv, answer = s.text.as_str(); "answer of conversation {}'s run: swallowed", r.conv);
                self.end_turn(r.conv, &s.text);
            }
            Message::AudioStop { .. } => {
                if !r.played {
                    self.send(&Message::Played);
                }
                log::info!(event = "previous_run_over", conversation = r.conv; "conversation {}'s run ended: swallowed", r.conv);
                self.run_over("audio-stop");
            }
            Message::Error { text, .. } => {
                log::info!(event = "previous_run_over", conversation = r.conv, error = text.as_str(); "conversation {}'s run ended with an error: swallowed", r.conv);
                self.run_over("error");
            }
            other => log::trace!(
                "{} of conversation {}'s run: swallowed",
                other.kind(),
                r.conv
            ),
        }
    }

    /// Audio from Home Assistant with no run open while a conversation of ours is on (an
    /// announcement over it): swallowed, acknowledged with `played` at its end. A message of
    /// the intercom is kept for its widget.
    fn on_stray_audio(&mut self, m: Message) {
        match m {
            Message::AudioStart { format, .. } => {
                log::info!(event = "announcement", muted = true; "announcement during a conversation: swallowed");
                self.stray_audio = true;
                self.voice_swallowed(StreamFormat {
                    rate: format.rate,
                    width: format.width,
                    channels: format.channels,
                });
            }
            Message::AudioChunk { audio, .. } if self.stray_audio => {
                if let Some(v) = &mut self.voice {
                    v.push(&audio);
                }
            }
            Message::AudioStop { .. } if self.stray_audio => {
                self.stray_audio = false;
                let message = self.voice.as_ref().is_some_and(|v| v.message);
                // A run opened while it came is not the one Home Assistant left for it.
                let left = |at: Instant| self.run.as_ref().is_some_and(|r| r.opened < at);
                let cancelled = self.voice.as_ref().is_some_and(|v| left(v.at));
                self.voice_done();
                self.send(&Message::Played);
                if cancelled {
                    self.run_cancelled();
                }
                if !message {
                    let acts = self.intercom.announcement_over(Instant::now());
                    self.intercom_do(acts);
                }
            }
            _ => {}
        }
    }

    /// Home Assistant cancels the run it is in to announce something, and says nothing about it.
    /// What was being said here goes to it again, from its start, unless it was understood
    /// already (its command may have been carried out: not twice): then the conversation ends
    /// here, as no answer comes any more.
    fn run_cancelled(&mut self) {
        let Some(r) = self.run.clone() else { return };
        // An answer that has its words is on its way all the same.
        let coming = |c: &Conversation| c.audio_start_at.is_some();
        if r.answered
            || self
                .conv
                .as_ref()
                .is_some_and(|c| c.id == r.conv && coming(c))
        {
            return;
        }
        let id = r.conv;
        let Some(c) = self.conv.as_mut().filter(|c| c.id == id) else {
            self.run_over("an announcement");
            return;
        };
        if c.policy.swallows() || c.transcript_at.is_some() {
            log::info!(event = "pipeline_left", conversation = id; "Home Assistant left conversation {id} for an announcement: over");
            // Someone waits for these words: the sound says that they do not come.
            let awaited =
                c.policy == AnswerPolicy::Play && !c.wordless && self.phase == Phase::Thinking;
            let stopped = c.policy.swallows();
            self.close(if stopped { "stopped" } else { "announcement" });
            self.run_over("an announcement");
            if awaited {
                self.cue("cancelled");
            }
            if self.phase.in_conversation() {
                self.go_idle();
            }
            return;
        }
        if !matches!(self.phase, Phase::Listening | Phase::Thinking) {
            return;
        }
        if c.wordless {
            // Sent once, whatever comes of it.
            log::info!(event = "pipeline_left", conversation = id; "Home Assistant left conversation {id}, which had no words, for an announcement: over");
            self.nobody_spoke();
            self.run_over("an announcement");
            return;
        }
        log::info!(event = "pipeline_again", conversation = id; "Home Assistant left conversation {id} for an announcement: its run again");
        c.no_retry = true;
        c.sent = self.said.clone();
        let at = Instant::now() + ANNOUNCED_AFTER;
        c.retry_at = Some(at);
        if self.phase == Phase::Thinking {
            self.think_deadline = Some(at + self.cfg.think_timeout);
        }
        self.run_over("an announcement");
    }

    fn on_audio_start(&mut self, format: AudioFormat) {
        if self.held.is_some()
            && self
                .conv
                .as_ref()
                .is_some_and(|c| c.audio_stop_at.is_some())
        {
            // Another announcement: the one held was not what it waited for.
            self.close("stopped");
        }
        let sf = StreamFormat {
            rate: format.rate,
            width: format.width,
            channels: format.channels,
        };
        match &mut self.conv {
            Some(c) if c.policy.swallows() => {
                c.audio_start_at = Some(Instant::now());
                c.answer_format = Some(format);
                self.tape.cancel();
                log::debug!("answer of a stopped conversation: swallowed");
            }
            Some(c) if c.trigger != Trigger::Announcement => {
                if c.stream.is_some() {
                    log::debug!("second audio-start in one answer: ignored");
                    return;
                }
                c.audio_start_at = Some(Instant::now());
                c.answer_format = Some(format);
                c.stream = Some(self.d.player.open_stream(sf));
                self.tape.start(sf);
                self.mic_idle();
                self.listen_deadline = None;
                self.think_deadline = None;
                if self.phase == Phase::Listening {
                    self.stop_recorder();
                }
                self.wave.clear();
                self.set_phase(Phase::Speaking);
            }
            Some(_) => log::debug!("audio-start during an announcement: ignored"),
            None => {
                // An announcement (audio outside a pipeline).
                let id = self.next_id;
                self.next_id += 1;
                let mut c = Conversation::new(id, Trigger::Announcement);
                c.audio_start_at = Some(Instant::now());
                c.answer_format = Some(format);
                self.voice_comes(sf);
                c.message = self.voice.as_ref().is_some_and(|v| v.message);
                // The other room of a call is heard all the same: someone here is in it.
                if self.dnd(now_unix()) && !self.intercom.turn_comes() {
                    self.intercom.voice_starts(Instant::now());
                    if self.intercom.may_be_theirs() && !c.message {
                        self.hold_voice();
                    }
                    // Swallowed like a stopped answer: `played` at its audio-stop.
                    c.policy = AnswerPolicy::Swallow(Swallow::Stopped);
                    log::info!(event = "announcement", id = id, muted = true; "announcement {id}: muted (do not disturb)");
                    self.conv = Some(c);
                    return;
                }
                c.stream = Some(self.d.player.open_stream(sf));
                self.tape.start(sf);
                log::info!(event = "announcement", id = id; "announcement {id}");
                self.conv = Some(c);
                self.announcement_plays();
            }
        }
    }

    /// The announcement in `conv` is heard from now on.
    fn announcement_plays(&mut self) {
        self.voice_here = self.intercom.voice_starts(Instant::now());
        self.ui(UiCommand::Announcing(true));
        self.ui(UiCommand::Heard(String::new()));
        self.ui(UiCommand::Answer(String::new()));
        if self.phase != Phase::Ringing {
            self.wave.clear();
            self.set_phase(Phase::Speaking);
        }
    }

    fn on_audio_chunk(&mut self, pcm: &[u8]) {
        let Some(c) = &mut self.conv else {
            self.answer_dropped += 1;
            log::debug!(
                "audio-chunk with no answer: dropped ({} so far)",
                self.answer_dropped
            );
            return;
        };
        c.answer_bytes += pcm.len() as u64;
        if c.trigger == Trigger::Announcement
            && let Some(v) = &mut self.voice
        {
            v.push(pcm);
        }
        let Some(s) = &c.stream else { return };
        self.tape.push(pcm);
        if let Err(e) = s.push(pcm) {
            log::warn!("answer audio: {e}");
        }
        // Playback starts once 100 ms are buffered (the audio crate's rule).
        if c.first_sample_at.is_none() && c.answer_seconds() >= 0.1 {
            c.first_sample_at = Some(Instant::now());
        }
    }

    fn on_audio_stop(&mut self) {
        if self
            .conv
            .as_ref()
            .is_some_and(|c| c.trigger == Trigger::Announcement)
        {
            self.voice_done();
        }
        let Some(c) = &mut self.conv else {
            log::debug!("audio-stop with no answer");
            return;
        };
        let now = Instant::now();
        c.audio_stop_at = Some(now);
        if self.held.is_some() {
            // All here, and still not known whose it is: `played` once it is.
            return;
        }
        if c.policy.swallows() || c.stream.is_none() {
            self.tape.cancel();
        } else {
            self.tape.commit(&c.answer, now);
        }
        if c.first_sample_at.is_none() && c.answer_bytes > 0 {
            c.first_sample_at = Some(now);
        }
        match &c.stream {
            Some(s) => {
                s.finish();
                // Finished normally comes when the last sample left the card; this is the
                // fallback if it never does.
                self.speak_deadline = Some(now + s.queued() + Duration::from_secs(3));
            }
            None => {
                // Swallowed (Stop was pressed) or no audio-start: acknowledge at once.
                let discard = c.policy.swallows();
                self.send_played();
                self.close(if discard { "stopped" } else { "played" });
                if self.phase.in_conversation() {
                    self.go_idle();
                }
            }
        }
    }

    fn on_error(&mut self, text: String, code: Option<String>) {
        let code = code.unwrap_or_else(|| "error".into());
        log::warn!(event = "pipeline_error", code = code.as_str(), text = text.as_str(); "Home Assistant: {text} ({code})");
        match &self.conv {
            Some(c) if c.policy.swallows() => self.close("stopped"),
            Some(c)
                if code == STT_PROVIDER_MISSING
                    && !c.no_retry
                    && matches!(self.phase, Phase::Listening | Phase::Thinking) =>
            {
                // Its speech-to-text is not there for a moment: the setup has just written the
                // agent's instructions, and the AI integration (which often gives the
                // speech-to-text too) reloads. Once more in a moment, with the same audio.
                log::warn!(event = "pipeline_retry", code = code.as_str(), after_s = PROVIDER_RETRY_AFTER.as_secs_f64(); "speech-to-text missing: trying the run again in {:.0} s", PROVIDER_RETRY_AFTER.as_secs_f32());
                let at = Instant::now() + PROVIDER_RETRY_AFTER;
                if let Some(c) = &mut self.conv {
                    c.no_retry = true;
                    c.retry_at = Some(at);
                }
                if self.phase == Phase::Thinking {
                    self.think_deadline = Some(at + self.cfg.think_timeout);
                }
            }
            Some(c) if c.window && code == NO_TEXT_RECOGNIZED && self.phase.in_conversation() => {
                // A cough or the television in a conversation mode window: Home Assistant
                // found no words in it. Nobody asked for the window, so it ends as one nobody
                // spoke in, not as a failed request.
                log::info!(event = "follow_up_window_closed", heard = true; "conversation mode: no words in what was heard, back to the wake word");
                self.nobody_spoke();
            }
            Some(c)
                if c.after_pause.is_some()
                    && (code == NO_TEXT_RECOGNIZED || code == STT_STREAM_FAILED)
                    && matches!(self.phase, Phase::Listening | Phase::Thinking) =>
            {
                // Two sounds with a pause between them, and no words: Home Assistant may have
                // closed the command at the first (the cue, a noise). What followed, alone.
                log::info!(event = "pipeline_after_pause", code = code.as_str(); "no words up to a pause: what was said after it, alone");
                if let Some(c) = &mut self.conv {
                    c.no_retry = true;
                    c.sent = c.after_pause.take().unwrap_or_default();
                    c.retry_at = Some(Instant::now());
                }
            }
            Some(c)
                if c.no_words
                    && (code == NO_TEXT_RECOGNIZED || code == STT_STREAM_FAILED)
                    && self.phase.in_conversation() =>
            {
                // The wake word and then nothing: the body heard no words either. Some
                // speech-to-text engines answer an empty text with a failure (OpenAI's:
                // `stt-stream-failed`). Nobody asked anything, so nothing failed.
                log::info!(event = "no_speech", code = code.as_str(); "no words after the wake word: back to it, no error shown");
                self.nobody_spoke();
            }
            Some(_) if self.phase.in_conversation() || self.phase == Phase::Ringing => {
                let outcome = format!("error:{code}");
                self.fail(&outcome);
            }
            _ => {}
        }
    }

    /// The conversation had no words in it: it ends without a sound, back to the wake word.
    fn nobody_spoke(&mut self) {
        self.mic_idle();
        self.d.mic.request_reset();
        self.stop_recorder();
        self.close("no speech");
        self.listen_deadline = None;
        self.think_deadline = None;
        self.wave.clear();
        self.go_idle();
    }

    // ---- audio ------------------------------------------------------------------------------

    fn on_audio(&mut self, e: AudioEvent) {
        match e {
            AudioEvent::Finished(id)
                if self
                    .asking_voice
                    .as_ref()
                    .and_then(|a| a.stream.as_ref())
                    .is_some_and(|s| s.id() == id) =>
            {
                if let Some(q) = self.asking_voice.as_ref().map(|a| a.id) {
                    self.listen_for_question(q);
                }
            }
            AudioEvent::Finished(id) => {
                let is_answer = self
                    .conv
                    .as_ref()
                    .and_then(|c| c.stream.as_ref())
                    .is_some_and(|s| s.id() == id);
                if is_answer {
                    // A question back ("Cosa devo ricordarti?"): listen again without the wake
                    // word, as Home Assistant would ask a voice satellite of its own.
                    // With conversation mode on, any other spoken answer opens a short window too,
                    // a few times in a row.
                    // Not with the microphone off (its switch moved while he spoke, or muted on
                    // the screen): the window would show Listening and hear nothing.
                    let mic_off = self.mic_off();
                    // Nor while AirPlay music plays: it is only ducked, and a window would
                    // hear it as speech.
                    // The background sounds neither (rain is heard as speech too).
                    let music = self.now_playing.as_ref().is_some_and(|n| n.playing)
                        || self.d.radio.as_ref().is_some_and(|r| r.sounding())
                        || self.d.sounds.as_ref().is_some_and(|s| s.sounding());
                    // Nor when the intercom is about to use the microphone, or a call is on.
                    let intercom = self.intercom.wants_mic() || self.intercom.in_call();
                    let windows = (self.conversation_mode
                        && !mic_off
                        && !music
                        && self.follow_ups < self.follow_up_max)
                        .then_some(self.cfg.follow_up_window);
                    let after = self.conv.as_ref().map_or(AfterAnswer::Nothing, |c| {
                        if intercom || c.policy.swallows() || c.trigger == Trigger::Announcement {
                            AfterAnswer::Nothing
                        } else {
                            after_answer(&c.answer, windows)
                        }
                    });
                    if let Some(c) = &mut self.conv {
                        c.stream = None;
                    }
                    self.send_played();
                    self.close("played");
                    if self.phase == Phase::Speaking {
                        self.go_idle();
                        // go_idle may have started the bell of a timer that came due meanwhile:
                        // no listening over it (a window would send the bell to Home Assistant
                        // as a turn). A reminder full screen (maybe for hours, its chime every
                        // 15 s) holds back conversation mode's windows only: a question of
                        // Alfred's is still answered.
                        let ringing = self.phase == Phase::Ringing;
                        let after = match after {
                            AfterAnswer::Nothing => after,
                            _ if ringing => {
                                log::info!(event = "follow_up_skipped", ringing = true; "a timer rings: no listening after the answer");
                                AfterAnswer::Nothing
                            }
                            // The microphone off (switch or screen): no Listening that hears
                            // nothing, not even for a question of his.
                            _ if mic_off => {
                                log::info!(event = "follow_up_skipped", mic_off = true; "the microphone is off: no listening after the answer");
                                AfterAnswer::Nothing
                            }
                            AfterAnswer::Window if self.noticing => {
                                log::info!(event = "follow_up_skipped", reminder = true; "a reminder is shown: no conversation window");
                                AfterAnswer::Nothing
                            }
                            _ => after,
                        };
                        match after {
                            // Within conversation mode's windows a question of his counts as one
                            // of them: noise heard in a window and answered "Can you repeat?"
                            // must not keep the microphone open. Outside them, as always.
                            AfterAnswer::Question
                                if self.conversation_mode
                                    && self.follow_ups > 0
                                    && self.follow_ups >= self.follow_up_max =>
                            {
                                log::info!(event = "follow_up_window_closed", n = self.follow_ups, of = self.follow_up_max; "conversation mode: a question, but already {} in a row: back to the wake word", self.follow_ups);
                            }
                            AfterAnswer::Question => {
                                if self.conversation_mode && self.follow_ups > 0 {
                                    self.follow_ups += 1;
                                }
                                log::info!(event = "follow_up", n = self.follow_ups; "the answer was a question: listening again");
                                self.start_conversation(Trigger::FollowUp);
                            }
                            AfterAnswer::Window => {
                                let n = self.follow_ups + 1;
                                log::info!(event = "follow_up_window", n = n, of = self.follow_up_max, seconds = self.cfg.follow_up_window.as_secs_f64(); "conversation mode: window {n} of {}, listening for {:.0} s", self.follow_up_max, self.cfg.follow_up_window.as_secs_f32());
                                self.follow_window = true;
                                self.follow_ups = n;
                                self.start_conversation(Trigger::FollowUp);
                            }
                            AfterAnswer::Nothing => {}
                        }
                    }
                } else if self.bell == Some(id) {
                    self.bell = None;
                    let now = Instant::now();
                    if self.alarm_until.is_some_and(|t| now < t) {
                        // An alarm is there to wake somebody: the bell again.
                        self.bell_at = Some(now + self.cfg.bell_gap);
                    } else {
                        self.tell_missed_alarms();
                        self.clear_ringing();
                    }
                } else if self.ring_speech.as_ref().is_some_and(|s| s.id() == id) {
                    self.ring_speech = None;
                } else if self.replay.as_ref().is_some_and(|s| s.id() == id) {
                    self.replay = None;
                    if self.phase == Phase::Speaking && self.local_until.take().is_some() {
                        self.close("reflex");
                        self.go_idle();
                    }
                }
            }
            AudioEvent::Stopped(id) => log::debug!("source {} stopped", id.0),
            AudioEvent::Underrun { total } => {
                log::warn!(event = "underrun", total = total; "playback underrun ({total} so far)")
            }
            AudioEvent::Overrun { total } => {
                log::warn!(event = "overrun", total = total; "capture overrun ({total} so far)")
            }
            AudioEvent::CaptureDropped { total } => {
                log::warn!(event = "capture_dropped", total = total; "capture frames dropped ({total} so far)")
            }
            AudioEvent::Error(e) => {
                log::error!(event = "audio_error", error = e.as_str(); "audio: {e}");
                self.summary.exit_code = 2;
                self.quit = true;
            }
        }
    }

    // ---- timers -------------------------------------------------------------------------

    fn ring_due(&mut self) {
        // Alarms become timers that are already over (they ring once the conversation ends).
        let rung = self.d.alarms.due(crate::alarms::Now::local());
        if !rung.is_empty() {
            for a in &rung {
                log::info!(event = "alarm_rung", id = a.id; "alarm {} rings", a.time());
                self.d.timers.start_alarm(a.time(), now_unix());
            }
            self.ui(UiCommand::Alarms(self.d.alarms.list().to_vec()));
        }
        if self.phase.in_conversation() {
            return;
        }
        let due = self.d.timers.due(now_unix());
        if !due.is_empty() {
            self.ring(due);
        }
    }

    fn ring(&mut self, ids: Vec<String>) {
        let connected = self.ha_ready();
        for id in ids {
            self.d.timers.mark_rung(&id);
            log::info!(event = "timer_rung", id = id.as_str(), connected = connected; "timer {id} rings");
            self.summary.rung.push(id.clone());
            let (now, ring) = (now_unix(), self.cfg.alarm_ring);
            if let Some(until) = self.d.timers.alarm_rings(&id, now + ring.as_secs_f64()) {
                // Begun before a restart: only what is left (and never more, whatever the clock).
                let left = (until - now).clamp(0.0, ring.as_secs_f64());
                let end = Instant::now() + Duration::from_secs_f64(left);
                self.alarm_until = self.alarm_until.max(Some(end));
            }
            if !self.ringing.contains(&id) {
                self.ringing.push(id);
            }
        }
        let waiting =
            self.ring_wait.is_some() || self.bell_at.is_some() || self.ring_speech.is_some();
        if self.bell.is_none() && !waiting {
            // First the words ("Il timer «Pasta» è finito"), then the bell; without a voice in
            // time, the bell at once.
            let text = self.ring_words();
            match &self.d.voice {
                Some(v) if !text.is_empty() => {
                    let id = self.next_voice_id;
                    self.next_voice_id += 1;
                    v.say(id, &text, self.ha.is_connected());
                    self.speaking_text = text;
                    self.ring_wait = Some((id, Instant::now() + RING_VOICE_WAIT));
                }
                // Not at once: the bell plays only in the ringing phase, set below.
                _ => self.bell_at = Some(Instant::now()),
            }
        }
        self.show_ringing();
        self.refresh_rows(true);
        self.set_phase(Phase::Ringing);
    }

    fn start_bell(&mut self) {
        // The words are over: "basta" is the user's again.
        self.speaking_text.clear();
        self.speaking_since = None;
        self.speaking_len = None;
        if self.bell.is_none() && self.phase == Phase::Ringing {
            self.bell = Some(self.d.player.play_repeated(
                &self.cues.bell,
                self.cfg.bell_repeats.max(1),
                self.cfg.bell_gap,
            ));
        }
    }

    /// What the ringing says: each timer by its name (or its length), each alarm by its time.
    fn ring_words(&self) -> String {
        let words: Vec<String> = self
            .ringing
            .iter()
            .filter_map(|id| {
                let t = self.d.timers.get(id)?;
                Some(if self.d.timers.is_alarm(id) {
                    // "7:30", not "07:30" (said "zero sette").
                    let l = t.label();
                    let time = l
                        .strip_prefix('0')
                        .filter(|r| r.starts_with(|c: char| c.is_ascii_digit()))
                        .unwrap_or(&l);
                    self.reflex_text("ring_alarm", &[("time", time)])
                } else if t.name.as_ref().is_some_and(|n| !n.trim().is_empty()) {
                    self.reflex_text("ring_timer_named", &[("name", &t.label())])
                } else {
                    let d = self.said_duration(t.total_seconds as f64);
                    self.reflex_text("ring_timer", &[("duration", &d)])
                })
            })
            .collect();
        words.join(" ")
    }

    fn show_ringing(&self) {
        let cards = self
            .ringing
            .iter()
            .map(|id| {
                (
                    self.d
                        .timers
                        .get(id)
                        .map_or_else(|| "Timer".into(), |t| t.label()),
                    if self.d.timers.is_alarm(id) {
                        "alarm"
                    } else {
                        "timer"
                    }
                    .to_string(),
                )
            })
            .collect();
        self.ui(UiCommand::Messages(cards));
    }

    /// Nobody stopped the alarms that rang to their end: a card says so.
    fn tell_missed_alarms(&self) {
        for id in self.ringing.iter().filter(|id| self.d.timers.is_alarm(id)) {
            if let Some(t) = self.d.timers.get(id) {
                log::warn!(event = "alarm_missed", id = id.as_str(); "alarm {} rang to its end, nobody stopped it", t.label());
                self.ui(UiCommand::AlarmMissed(t.label()));
            }
        }
    }

    fn stop_bell(&mut self) {
        if let Some(b) = self.bell.take() {
            self.d.player.stop(b);
        }
        self.clear_ringing();
    }

    /// The bell is over (stopped or played out): the rung timers are done.
    fn clear_ringing(&mut self) {
        if let Some(b) = self.bell.take() {
            self.d.player.stop(b);
        }
        self.ring_wait = None;
        self.bell_at = None;
        self.alarm_until = None;
        if let Some(s) = self.ring_speech.take() {
            s.abort();
        }
        for id in std::mem::take(&mut self.ringing) {
            self.d.timers.remove(&id);
            log::info!(event = "timer_removed", id = id.as_str(); "timer {id} done");
        }
        self.ui(UiCommand::Messages(Vec::new()));
        self.refresh_rows(true);
        if self.phase == Phase::Ringing {
            self.go_idle();
        }
    }

    fn refresh_rows(&mut self, force: bool) {
        let rows = self.d.timers.rows(now_unix());
        if force || rows != self.last_rows {
            self.last_rows = rows.clone();
            self.ui(UiCommand::Timers(rows));
        }
    }

    // ---- the screen -----------------------------------------------------------------------

    fn on_ui(&mut self, e: UiEvent) {
        log::debug!("ui: {e:?}");
        match e {
            UiEvent::Talk if self.mic_switch_off => {
                // It would listen to silence: the card says why.
                self.ui(UiCommand::MicSwitch(false));
            }
            UiEvent::Talk => match self.phase {
                Phase::Home | Phase::Offline | Phase::Error => {
                    self.start_conversation(Trigger::Talk)
                }
                Phase::Ringing => {
                    self.stop_bell();
                    self.start_conversation(Trigger::Talk);
                }
                _ => {}
            },
            UiEvent::Stop => {
                let trigger = self.conv.as_ref().map(|c| c.trigger);
                if stop_is_a_false_wake(self.phase, trigger) {
                    // Andrea, 2026-11-15: Stop right after the wake word means it woke by mistake.
                    log::info!(event = "false_wake", via = "stop"; "Stop while listening after the wake word: a false alarm");
                    self.on_false_wake("stop");
                } else {
                    self.on_stop();
                }
            }
            UiEvent::FalseWake => self.on_false_wake("button"),
            UiEvent::Intercom(c) => self.on_intercom(c),
            UiEvent::Question(id, text) => self.on_question(id, text, false, false),
            UiEvent::PinQuestion(id, text) => self.on_question(id, text, true, false),
            UiEvent::CancelQuestion { id, text, pin } => self.on_question(id, text, pin, true),
            UiEvent::QuestionAnswer { id, yes } => {
                self.on_question_answer(id, yes, crate::brain_link::Via::Screen)
            }
            UiEvent::PinAnswer(id) => {
                self.on_question_answer(id, true, crate::brain_link::Via::Pin)
            }
            UiEvent::QuestionPending(id, until_ms) => self.on_question_pending(id, until_ms),
            UiEvent::QuestionClosed { id, yes, via } => self.on_question_closed(id, yes, &via),
            UiEvent::MessageOk(_) => {
                if !self.ringing.is_empty() {
                    log::info!(event = "bell_stopped", by = "ok"; "bell stopped (OK)");
                    self.stop_bell();
                }
            }
            UiEvent::Language(code) => {
                if let Some(s) = &self.d.settings {
                    s.save_language(&code);
                }
                self.words = load_words(&self.cfg.locales_dir, &code);
                if let Some(r) = &mut self.d.reflexes {
                    r.set_language(&code);
                }
            }
            UiEvent::HomeAssistant => log::info!("Home Assistant button: dashboards are M6"),
            UiEvent::Suspend => self.suspend(),
            UiEvent::WakeSensitivity(s) => {
                if let Some(st) = &self.d.settings {
                    st.save_wake_sensitivity(s);
                }
                self.d.mic.set_wake_sensitivity(s);
            }
            UiEvent::ConversationMode(on) => {
                log::info!(event = "conversation_mode", on = on; "conversation mode {}", if on { "on" } else { "off" });
                self.conversation_mode = on;
            }
            UiEvent::ConversationMax(n) => {
                log::info!(event = "conversation_max", times = n; "conversation mode: {n} in a row at most");
                self.follow_up_max = n;
            }
            UiEvent::ControlTile(k) => self.on_control_tile(&k),
            UiEvent::MusicToggle if self.radio_is_music() => {
                self.radio_command(crate::radio::Command::Toggle)
            }
            UiEvent::MusicNext if self.radio_is_music() => {
                self.radio_command(crate::radio::Command::Next)
            }
            UiEvent::MusicPrevious if self.radio_is_music() => {
                self.radio_command(crate::radio::Command::Previous)
            }
            UiEvent::Radio(c) => self.radio_command(c),
            UiEvent::Sounds(c) => self.sounds_command(c),
            UiEvent::MusicToggle => self.on_music_toggle(),
            UiEvent::MusicNext => self.music_remote(crate::airplay::Remote::Next),
            UiEvent::HouseDone => self.on_house_done(),
            UiEvent::LaterSet => {
                if let Some(c) = &mut self.conv {
                    c.for_later = true;
                }
                self.on_house_done();
            }
            UiEvent::LaterNotSet(text) if self.question.is_some() => {
                self.after_question.push(text);
            }
            UiEvent::LaterNotSet(text) => {
                if self.phase != Phase::Ringing && !self.dnd(now_unix()) {
                    self.cue("error");
                }
                self.notice(&text);
            }
            UiEvent::MirrorStop => {
                if let Some(m) = &self.d.music {
                    m.drop_session();
                }
            }
            UiEvent::MusicPrevious => self.music_remote(crate::airplay::Remote::Previous),
            // The screen's tile: as the reflex would (the core's side of it, the sounds, is
            // the reflexes'; the screen hears it back as UiCommand::DoNotDisturb).
            UiEvent::DoNotDisturb(until) => {
                log::info!(event = "dnd", on = until.is_some(), by = "control"; "do not disturb {}", if until.is_some() { "on" } else { "off" });
                self.set_dnd(until);
                self.ui(UiCommand::DoNotDisturb(until));
            }
            UiEvent::TimerStart(secs, name) => {
                let id = self.d.timers.start_local(name, secs, now_unix());
                log::info!(event = "timer_started", id = id.as_str(), seconds = secs, by = "touch"; "timer {id}: {secs} s (touch)");
                self.refresh_rows(true);
            }
            UiEvent::TimerPause(id) => {
                self.d.timers.toggle_pause(&id, now_unix());
                self.refresh_rows(true);
            }
            UiEvent::TimerCancel(id) => {
                if self.d.timers.cancel(&id).is_some() {
                    log::info!(event = "timer_cancelled", id = id.as_str(), by = "touch"; "timer {id} cancelled (touch)");
                }
                self.refresh_rows(true);
            }
            UiEvent::Snooze => {
                if self.phase == Phase::Ringing {
                    let name = self
                        .ringing
                        .first()
                        .and_then(|id| self.d.timers.get(id))
                        .map(|t| t.label());
                    self.stop_bell();
                    let id = self.d.timers.start_local(name, 60, now_unix());
                    log::info!(event = "timer_snoozed", id = id.as_str(); "one more minute: {id}");
                    self.refresh_rows(true);
                }
            }
            UiEvent::AlarmSave(h, m, days) => {
                let id = self.d.alarms.add(h, m, days);
                log::info!(event = "alarm_set", id = id, days = days; "alarm {h:02}:{m:02} set");
                self.ui(UiCommand::Alarms(self.d.alarms.list().to_vec()));
            }
            UiEvent::AlarmToggle(id, on) => {
                self.d.alarms.set_on(id, on);
                self.ui(UiCommand::Alarms(self.d.alarms.list().to_vec()));
            }
            UiEvent::Notice(on) => {
                self.noticing = on;
                self.refresh_stop_listening();
            }
            UiEvent::AlarmDelete(id) => {
                self.d.alarms.remove(id);
                self.ui(UiCommand::Alarms(self.d.alarms.list().to_vec()));
            }
            UiEvent::CountdownTick => {
                if !self.speaker_busy() {
                    self.cue("tick");
                }
            }
            UiEvent::Tap => {
                // Not over an answer, the bell or a stream (the speaker is busy then), and not
                // with do not disturb (the buttons are silent then, as the cards).
                if !self.speaker_busy()
                    && !matches!(self.phase, Phase::Speaking | Phase::Ringing)
                    && !self.dnd(now_unix())
                {
                    self.cue("tap");
                }
            }
            UiEvent::Home => {
                if !self.speaker_busy()
                    && !matches!(self.phase, Phase::Speaking | Phase::Ringing)
                    && !self.dnd(now_unix())
                {
                    self.cue("home");
                }
            }
            UiEvent::Say(text) => {
                if !self.speaker_busy() && !matches!(self.phase, Phase::Speaking | Phase::Ringing) {
                    self.cue("success");
                }
                if let Some(v) = &self.d.voice
                    && !self.dnd(now_unix())
                {
                    let id = self.next_voice_id;
                    self.next_voice_id += 1;
                    v.say(id, &text, self.ha.is_connected());
                    self.say_wait = Some((id, Instant::now() + Duration::from_secs(6)));
                }
            }
            UiEvent::Failed => {
                if !self.speaker_busy()
                    && !matches!(self.phase, Phase::Speaking | Phase::Ringing)
                    && !self.dnd(now_unix())
                {
                    self.cue("error");
                }
            }
            UiEvent::Success => {
                if !self.speaker_busy() && !matches!(self.phase, Phase::Speaking | Phase::Ringing) {
                    self.cue("success");
                }
            }
            UiEvent::Reminder => {
                if self.dnd(now_unix()) {
                    log::info!("card sound muted (do not disturb)");
                } else if !self.speaker_busy() {
                    self.cue("reminder");
                }
            }
            UiEvent::Screenshot => {
                let ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0);
                // Keep the last 20 (SIGUSR2 on the device can be sent at any time).
                if let Ok(rd) = std::fs::read_dir(&self.cfg.screenshot_dir) {
                    let mut old: Vec<PathBuf> = rd
                        .flatten()
                        .map(|e| e.path())
                        .filter(|p| {
                            p.file_name()
                                .is_some_and(|n| n.to_string_lossy().starts_with("home-companion-"))
                        })
                        .collect();
                    old.sort();
                    let extra = old.len().saturating_sub(19);
                    for p in old.into_iter().take(extra) {
                        let _ = std::fs::remove_file(p);
                    }
                }
                self.ui(UiCommand::Screenshot(
                    self.cfg
                        .screenshot_dir
                        .join(format!("home-companion-{ms}.png")),
                ));
            }
        }
    }

    /// The whole device to sleep (suspend.rs), from the home screen only. Blocks the core
    /// until the device is back: nothing runs while it sleeps anyway.
    fn suspend(&mut self) {
        if !matches!(self.phase, Phase::Home | Phase::Offline) {
            log::info!("suspend: not now ({})", self.phase.name());
            return;
        }
        let now = now_unix();
        let next = crate::suspend::next_ring(&self.d.timers, &self.d.alarms, now);
        let alarm = crate::suspend::alarm_in(now, next);
        let dry = crate::suspend::dry_run();
        log::info!(
            event = "suspend", rtc_alarm_s = alarm.map_or(-1, |a| a as i64), dry_run = dry;
            "suspend: going to sleep{}{}",
            alarm.map_or(String::new(), |a| format!(", RTC alarm in {a} s for the next timer or alarm")),
            if dry { " (dry run)" } else { "" }
        );
        self.summary.suspends.push(alarm);
        self.ui(UiCommand::Suspending);
        // Let the screen go dark first.
        std::thread::sleep(Duration::from_millis(400));
        match crate::suspend::suspend(alarm, dry) {
            Ok(slept) => {
                log::info!(event = "resume", slept_s = slept.as_secs_f64(); "resume: slept {:.0} s", slept.as_secs_f64())
            }
            Err(e) => log::error!("suspend: {e}"),
        }
        if dry {
            std::thread::sleep(Duration::from_secs(2));
        }
        // The key that woke the device is not a volume step.
        crate::ui::keycombo::resumed_shared();
        self.ui(UiCommand::Resumed);
        self.refresh_rows(true);
    }

    /// The brain's question `id` is on the screen. While the character works on the request
    /// that asked it (thinking, or saying it), the spoken question is dropped (the screen shows
    /// it) and the microphone opens at once for "sì" or "no": a new conversation answering
    /// `id`. Any other time (home, a bell, an announcement) only the pop-up. One that needs the
    /// PIN is said, and then nothing listens.
    fn on_question(&mut self, id: i64, text: String, pin: bool, cancels: bool) {
        if self.question == Some(id) {
            // The brain's replay after a new subscription.
            return;
        }
        self.question = Some(id);
        self.question_text = text;
        self.question_pin = pin;
        self.question_cancels = cancels;
        self.refresh_stop_listening();
        if let Some(r) = &mut self.run {
            let now = Instant::now();
            r.asked_at = Some(now);
            r.last_heard = now;
        }
        let asked_here = self
            .conv
            .as_ref()
            .is_some_and(|c| c.trigger != Trigger::Announcement);
        if !asked_here || !matches!(self.phase, Phase::Thinking | Phase::Speaking) {
            log::info!(event = "question", id = id, listening = false, phase = self.phase.name(); "question {id} on the screen");
            return;
        }
        match self.phase {
            Phase::Thinking => {
                let end_stream = self
                    .conv
                    .as_ref()
                    .is_some_and(|c| !c.audio_stop_sent && c.transcript_at.is_none());
                if end_stream {
                    self.send(&Message::AudioStop { timestamp: None });
                }
                if let Some(c) = &mut self.conv {
                    c.policy = AnswerPolicy::Swallow(Swallow::Asked);
                    c.audio_stop_sent |= end_stream;
                }
            }
            _ => {
                if let Some(c) = &mut self.conv {
                    c.policy = AnswerPolicy::Swallow(Swallow::Asked);
                    if let Some(s) = c.stream.take() {
                        s.abort();
                    }
                }
                self.send_played();
                self.close("question");
            }
        }
        self.ask_aloud(id);
    }

    /// The question said aloud (the brain's own words, not the model's), then the microphone
    /// opens for the answer. Without a voice (offline, do not disturb, no voice in time) the
    /// microphone opens at once, the pop-up shows the question.
    fn ask_aloud(&mut self, id: i64) {
        let quiet = self.dnd(now_unix());
        match &self.d.voice {
            Some(v) if !quiet && !self.question_text.is_empty() => {
                let voice = self.next_voice_id;
                self.next_voice_id += 1;
                v.say(voice, &self.question_text, self.ha.is_connected());
                // What may be said right after the answer, ready in the cache by then (else a
                // yes's "Chiudo la tapparella." comes 1.5 s into its two seconds to take it back).
                if self.ha.is_connected() {
                    if !self.question_pin {
                        v.prepare(&self.yes_notice());
                    }
                    v.prepare(&self.reflex_text("question_no", &[]));
                }
                self.asking_voice = Some(AskVoice {
                    id,
                    voice,
                    deadline: Instant::now() + ASK_VOICE_WAIT,
                    stream: None,
                });
                self.speaking_text = self.question_text.clone();
                self.set_phase(Phase::Speaking);
                self.refresh_stop_listening();
                log::info!(event = "question_ask", id = id; "question {id}: said aloud, then listening");
            }
            _ => self.listen_for_question(id),
        }
    }

    /// The microphone opens for the answer to question `id` (never for one that needs the PIN:
    /// back home, the pad waits on the screen).
    fn listen_for_question(&mut self, id: i64) {
        self.asking_voice = None;
        if self.question != Some(id) {
            // Answered (touched) or closed while it was being said.
            self.go_idle();
            return;
        }
        if self.question_pin {
            log::info!(event = "question_pin", id = id; "question {id}: waits for the PIN on the screen");
            self.go_idle();
            return;
        }
        log::info!(event = "question_listen", id = id; "question {id}: listening for the answer now");
        self.start_conversation_for(Trigger::FollowUp, Some(id));
    }

    /// The question's voice came: played, or (none) listening at once.
    fn on_ask_voice(&mut self, sp: Option<crate::voice::Speech>) {
        let Some(a) = &mut self.asking_voice else {
            return;
        };
        let id = a.id;
        match sp {
            Some(sp) if a.stream.is_none() => {
                let s = self.d.player.open_stream(sp.format);
                if let Err(e) = s.push(&sp.pcm) {
                    log::warn!("question voice: {e}");
                }
                s.finish();
                self.speaking_since = Some(Instant::now());
                self.speaking_len = Some(sp.duration());
                // Fallback if the end of the stream is never reported.
                a.deadline = Instant::now() + sp.duration() + Duration::from_secs(1);
                a.stream = Some(s);
            }
            _ => self.listen_for_question(id),
        }
    }

    /// A notice about the question said aloud ("Chiudo la tapparella.", "Va bene, lascio
    /// stare."), never with do not disturb (the cues are enough there).
    fn notice(&mut self, text: &str) {
        if text.is_empty() || self.dnd(now_unix()) {
            return;
        }
        if let Some(v) = &self.d.voice {
            let id = self.next_voice_id;
            self.next_voice_id += 1;
            v.say(id, text, self.ha.is_connected());
            self.notice_wait = Some((id, Instant::now() + Duration::from_secs(4)));
        }
    }

    /// Yes or No touched: the answer goes to the brain; the conversation that waited for it
    /// (or the one that asked it) ends without a word.
    fn on_question_answer(&mut self, id: i64, yes: bool, via: crate::brain_link::Via) {
        let by_pin = via == crate::brain_link::Via::Pin;
        if yes && self.question == Some(id) && self.question_pin != by_pin {
            log::warn!(event = "question_answer", id = id, yes = yes, via = via.as_str(); "question {id}: a yes without its PIN is no answer");
            return;
        }
        log::info!(event = "question_answer", id = id, yes = yes, via = via.as_str(); "question {id}: {} (touched)", if yes { "yes" } else { "no" });
        self.brain_send(crate::brain_link::confirm_answer(id, yes, via));
        let ours = self.conv.as_mut().is_some_and(|c| {
            let ours = c.answering == Some(id) || c.policy == AnswerPolicy::Swallow(Swallow::Asked);
            if ours {
                // Answered: its ending says nothing more to the brain.
                c.answering = None;
                c.policy = AnswerPolicy::Swallow(Swallow::Asked);
            }
            ours
        });
        if ours && self.phase.in_conversation() {
            self.stop_conversation();
        }
    }

    /// "Chiudo la tapparella?" → "Chiudo la tapparella.": what is about to happen after a yes.
    fn yes_notice(&self) -> String {
        format!(
            "{}.",
            self.question_text.trim().trim_end_matches('?').trim()
        )
    }

    /// A spoken yes was received: the success sound now (once for this question), the stop
    /// word listens until its commands run, and Home Assistant's words about it are swallowed.
    fn on_question_pending(&mut self, id: i64, until_ms: u64) {
        let left = until_ms.saturating_sub(now_unix_ms()).min(5_000);
        self.confirming = Some((id, Instant::now() + Duration::from_millis(left)));
        self.refresh_stop_listening();
        log::info!(event = "question_pending", id = id, left_ms = left; "question {id}: yes received, carried out in {left} ms");
        if self.dinged != Some(id) {
            self.dinged = Some(id);
            self.success_cue();
            let said = self.yes_notice();
            self.notice(&said);
        }
        let with_ha = self.gate.is_none() && self.phase.in_conversation();
        if let Some(c) = self.conv.as_mut().filter(|c| c.answering == Some(id)) {
            if with_ha {
                c.policy = AnswerPolicy::Swallow(Swallow::Asked);
            }
        }
    }

    /// The question is off the screen. Its answering conversation still held for the reflexes
    /// (nothing said yet) ends without a sound; one with Home Assistant goes on, its answer
    /// swallowed when the question was answered (the brain heard it in its transcript).
    fn on_question_closed(&mut self, id: i64, yes: Option<bool>, via: &str) {
        log::info!(event = "question_closed", id = id, answered = yes.is_some(), via = via; "question {id} closed ({via})");
        if self.question == Some(id) {
            self.question = None;
        }
        if self.confirming.is_some_and(|(c, _)| c == id) {
            self.confirming = None;
        }
        self.refresh_stop_listening();
        if self.dinged == Some(id) {
            self.dinged = None;
        }
        if let Some(a) = self.asking_voice.take_if(|a| a.id == id) {
            // Answered on the screen while it was being said.
            if let Some(s) = a.stream {
                s.abort();
            }
            if self.phase == Phase::Speaking {
                self.go_idle();
            }
        }
        let mut words = match (yes, via) {
            (Some(false), _) => self.reflex_text("question_no", &[]),
            // Unanswered: the brain's timeout, or the screen's own safety net a moment before it
            // (never a question replaced by a newer one).
            (None, v) if v != "replaced" => self.reflex_text("question_expired", &[]),
            _ => String::new(),
        };
        if self.question.is_none() && via != "replaced" && !self.after_question.is_empty() {
            for text in self.after_question.drain(..) {
                words = format!("{words} {text}");
            }
            if self.phase != Phase::Ringing && !self.dnd(now_unix()) {
                self.cue("error");
            }
        }
        self.notice(words.trim());
        let held = self.gate.as_ref().is_some_and(|g| g.want.is_none());
        let Some(c) = self.conv.as_mut().filter(|c| c.answering == Some(id)) else {
            return;
        };
        c.answering = None;
        // One without words was sent for this question alone.
        let held = self.phase == Phase::Listening && held
            || c.wordless && matches!(self.phase, Phase::Listening | Phase::Thinking);
        if held {
            log::info!(event = "question_window_over", id = id; "question {id} over: its listening ends");
            if c.policy == AnswerPolicy::Play {
                c.policy = AnswerPolicy::Swallow(Swallow::Asked);
            }
            self.stop_conversation();
        } else if yes.is_some() && self.phase.in_conversation() {
            c.policy = AnswerPolicy::Swallow(Swallow::Asked);
        }
    }

    /// Stop (the button, the stop word, "Falso allarme"). In the conversation opened to hear
    /// the answer to the brain's question, or in the second a spoken yes can be taken back, it
    /// is a No; never otherwise (a question open on the screen stays).
    fn on_stop(&mut self) {
        log::info!(event = "stop", phase = self.phase.name(); "Stop pressed in {}", self.phase.name());
        self.cancel_check("stop");
        if self.intercom_stop() {
            return;
        }
        if let Some(a) = self.asking_voice.take() {
            // "No" or "stop" over the question being said: a No.
            log::info!(event = "question_answer", id = a.id, yes = false, via = "stop"; "question {}: no (stop over the question)", a.id);
            if let Some(s) = a.stream {
                s.abort();
            }
            self.brain_send(crate::brain_link::confirm_answer(
                a.id,
                false,
                crate::brain_link::Via::Stop,
            ));
            self.go_idle();
            return;
        }
        let answering = self
            .conv
            .as_ref()
            .and_then(|c| c.answering)
            .filter(|_| self.phase.in_conversation());
        let confirming = self.confirming_now();
        if let Some(id) = answering.or(confirming) {
            log::info!(event = "question_answer", id = id, yes = false, via = "stop"; "question {id}: no (stop)");
            self.brain_send(crate::brain_link::confirm_answer(
                id,
                false,
                crate::brain_link::Via::Stop,
            ));
            if let Some(c) = self.conv.as_mut().filter(|c| c.answering == Some(id)) {
                c.answering = None;
            }
            if answering.is_none() && matches!(self.phase, Phase::Home | Phase::Offline) {
                return;
            }
        }
        self.stop_conversation();
    }

    /// What Stop does to what is going on (no answer to the brain's question).
    fn stop_conversation(&mut self) {
        if self.phase == Phase::Listening && self.gate.is_some() {
            // Held back for the reflexes: Home Assistant never heard of it.
            if let (Some(g), Some(r)) = (self.gate.take(), &self.d.reflexes) {
                if g.st.is_some() && g.want.is_none() {
                    r.link.send(ReflexRequest::End(g.id));
                }
            }
            self.mic_idle();
            self.d.mic.request_reset();
            self.stop_recorder();
            self.close("stopped");
            self.listen_deadline = None;
            self.go_idle();
            return;
        }
        if self.phase == Phase::Speaking && self.local_until.take().is_some() {
            if let Some(s) = self.replay.take() {
                s.abort();
            }
            self.voice_wait = None;
            self.close("stopped");
            self.go_idle();
            return;
        }
        match self.phase {
            Phase::Listening => {
                self.mic_idle();
                self.d.mic.request_reset();
                // Home Assistant ends speech-to-text ("Client requested pipeline to stop").
                self.send(&Message::AudioStop { timestamp: None });
                self.stop_recorder();
                if let Some(c) = &mut self.conv {
                    c.swallow(Swallow::Stopped);
                    c.audio_stop_sent = true;
                }
                self.silence_turn();
                self.listen_deadline = None;
                self.think_deadline = Some(Instant::now() + self.cfg.think_timeout);
                self.go_idle();
            }
            Phase::Thinking => {
                // The pipeline cannot be cancelled (design section 3): the answer is swallowed.
                // Before the transcript, our microphone stream is also ended formally with
                // `audio-stop` (Home Assistant ignores it once its own end of speech came).
                let end_stream = self
                    .conv
                    .as_ref()
                    .is_some_and(|c| !c.audio_stop_sent && c.transcript_at.is_none());
                if end_stream {
                    self.send(&Message::AudioStop { timestamp: None });
                }
                if let Some(c) = &mut self.conv {
                    c.swallow(Swallow::Stopped);
                    c.audio_stop_sent |= end_stream;
                }
                self.silence_turn();
                self.go_idle();
            }
            Phase::Speaking => {
                if let Some(c) = &mut self.conv {
                    if let Some(s) = c.stream.take() {
                        s.abort();
                    }
                }
                self.send_played();
                self.close("stopped");
                self.go_idle();
            }
            Phase::Ringing => self.stop_bell(),
            Phase::Home | Phase::Offline => {
                // Stop at home silences what sounds: the music first (paused), else the
                // background sounds (off, with their fade). In a conversation it touches neither.
                if let Some(r) = self.d.radio.as_ref().filter(|r| r.sounding()) {
                    r.command(crate::radio::Command::Pause);
                } else if let Some(m) = self.d.music.as_ref().filter(|m| m.playing()) {
                    m.mute();
                } else if let Some(s) = self.d.sounds.as_ref().filter(|s| s.sounding()) {
                    log::info!(event = "sounds_stop", by = "stop"; "Stop at home: the background sounds off");
                    s.command(crate::sounds::Command::AllOff);
                }
            }
            _ => {}
        }
    }

    /// The current conversation's answer will not be heard: its turn ends now with nothing
    /// said (or, before the transcript, when Home Assistant's words come).
    fn silence_turn(&mut self) {
        let Some(id) = self.conv.as_ref().map(|c| c.id) else {
            return;
        };
        self.turn_of(id).silenced = true;
        self.end_turn_unheard(id);
    }

    // ---- music and the control center ----------------------------------------------------

    /// The microphone is off, on the screen or by the device's switch.
    fn mic_off(&self) -> bool {
        self.mic_muted || self.mic_switch_off
    }

    /// Back to waiting for the wake word, or to nothing while the microphone is switched off.
    fn mic_idle(&self) {
        self.d.mic.set(if self.mic_off() {
            MicMode::Off
        } else {
            MicMode::Wake
        });
    }

    fn send_control(&self) {
        let airplay = self.d.music.as_ref().filter(|_| self.airplay_on).map(|_| {
            self.now_playing
                .as_ref()
                .filter(|n| n.playing && !n.source.is_empty())
                .map(|n| n.source.clone())
        });
        self.ui(UiCommand::Control {
            airplay,
            airplay_audio_only: self.d.music.as_ref().is_some_and(|m| m.audio_only()),
            mic_on: !self.mic_off(),
            mic_switch_off: self.mic_switch_off,
        });
    }

    /// The device's switch moved (or is read at start). Muted: whatever listens stops (Stop),
    /// the wake word waits; on: back to the wake word, the detector reset (the switch's click
    /// is in its window).
    fn on_mic_switch(&mut self, on: bool, initial: bool) {
        if self.mic_switch_off == !on && !initial {
            return;
        }
        self.mic_switch_off = !on;
        log::info!(event = "mic_hw_switch", on = on, initial = initial; "microphone switch {}", if on { "on" } else { "muted" });
        if !on {
            self.cancel_check("microphone off");
        }
        if !on && self.phase == Phase::Listening {
            self.stop_conversation();
        }
        if !self.phase.in_conversation() {
            self.mic_idle();
            self.d.mic.request_reset();
        }
        self.send_control();
        if !initial {
            self.ui(UiCommand::MicSwitch(on));
        }
    }

    fn on_control_tile(&mut self, key: &str) {
        match key {
            "mic" if self.mic_switch_off => {
                self.ui(UiCommand::MicSwitch(false));
            }
            "mic" => {
                self.mic_muted = !self.mic_muted;
                log::info!(event = "mic_switch", on = !self.mic_muted; "microphone {}", if self.mic_muted { "off" } else { "on" });
                if let Some(s) = &self.d.settings {
                    s.save_mic_muted(self.mic_muted);
                }
                if self.mic_muted {
                    self.cancel_check("microphone off");
                }
                if !self.phase.in_conversation() {
                    self.mic_idle();
                    self.d.mic.request_reset();
                }
            }
            "airplay" => {
                let Some(m) = &self.d.music else { return };
                self.airplay_on = !self.airplay_on;
                m.set_enabled(self.airplay_on);
                if let Some(s) = &self.d.settings {
                    s.save_airplay_on(self.airplay_on);
                }
                if !self.airplay_on {
                    self.now_playing = None;
                    self.send_music();
                }
            }
            _ => return,
        }
        self.send_control();
    }

    fn music_remote(&mut self, cmd: crate::airplay::Remote) {
        if let Some(m) = &self.d.music {
            m.remote(cmd);
        }
    }

    /// Pause/play: the sender's own (the track stops there too, the screen follows its
    /// metadata). A local mute only while Alfred has muted it, or if the sender has no remote.
    fn on_music_toggle(&mut self) {
        let Some(m) = &self.d.music else { return };
        if !m.muted() {
            m.remote(crate::airplay::Remote::PlayPause);
            return;
        }
        self.music_mute_toggle();
    }

    fn music_mute_toggle(&mut self) {
        let Some(m) = &self.d.music else { return };
        let muted = m.toggle_mute();
        if let Some(n) = &mut self.now_playing {
            n.playing = !muted;
        }
        self.send_music();
        self.send_control();
    }

    fn on_music(&mut self, e: crate::airplay::MusicEvent) {
        match e.clone() {
            crate::airplay::MusicEvent::Now(mut n) => {
                if self.d.music.as_ref().is_some_and(|m| m.muted()) {
                    n.playing = false;
                }
                // AirPlay started after the radio: the last one started plays.
                if n.playing {
                    self.radio_off("airplay");
                }
                self.now_playing = Some(n.clone());
                self.send_music();
                log::info!(event = "airplay_now", playing = n.playing, title = n.title.as_str(), artist = n.artist.as_str(), source = n.source.as_str(); "AirPlay: {} \"{}\" {} ({})", if n.playing { "playing" } else { "paused" }, n.title, n.artist, n.source)
            }
            crate::airplay::MusicEvent::Spectrum(b, p) => {
                self.ui(UiCommand::MusicSpectrum(b.to_vec(), p.to_vec()));
            }
            crate::airplay::MusicEvent::Volume(p) => {
                // The sender's slider is the volume: same steps, bar and saving as the keys.
                log::info!(event = "airplay_volume", percent = p; "AirPlay: volume {p}% from the sender");
                self.on_volume(VolumeRequest::Exact(p));
                return;
            }
            crate::airplay::MusicEvent::RemoteFailed(cmd) => {
                // No remote on this sender: pause/play becomes a local mute.
                let muted = self.d.music.as_ref().is_some_and(|m| m.muted());
                match cmd {
                    crate::airplay::Remote::PlayPause => self.music_mute_toggle(),
                    crate::airplay::Remote::Pause if !muted => self.music_mute_toggle(),
                    crate::airplay::Remote::Play if muted => self.music_mute_toggle(),
                    _ => {}
                }
                return;
            }
            crate::airplay::MusicEvent::MirrorAspect(a) => {
                self.ui(UiCommand::MirrorAspect(a));
                return;
            }
            crate::airplay::MusicEvent::Mirror(m) => {
                // A mirrored screen brings its own sound: the radio goes.
                if m.is_some() {
                    self.radio_off("mirroring");
                }
                // The mirroring page is wired with the screen (ui/mirror.rs).
                self.ui(UiCommand::MirrorVideo(m));
                return;
            }
            crate::airplay::MusicEvent::Gone => {
                self.now_playing = None;
                self.send_music();
                log::info!(event = "airplay_now", playing = false; "AirPlay: session over")
            }
        }
        self.send_control();
    }

    // ---- the radio ------------------------------------------------------------------------

    /// The radio is what the music page shows (and its buttons drive): a station is current.
    fn radio_is_music(&self) -> bool {
        self.d.radio.as_ref().is_some_and(|r| r.is_on())
    }

    /// A command for the radio. One music at a time: one that starts sound ends an AirPlay
    /// session first, as the mirroring page's Stop does.
    fn radio_command(&mut self, c: crate::radio::Command) {
        let Some(r) = self.d.radio.clone() else {
            log::info!(event = "radio_off"; "radio: not enabled, {c:?} ignored");
            return;
        };
        let starts = c.starts_playing() || (c == crate::radio::Command::Toggle && !r.sounding());
        if starts && let Some(m) = self.d.music.as_ref().filter(|m| m.session()) {
            log::info!(event = "radio_over_airplay"; "radio: the AirPlay session ends");
            m.drop_session();
            self.now_playing = None;
        }
        r.command(c);
        self.send_music();
    }

    /// AirPlay started: the radio stops (off: the music page shows AirPlay's).
    fn radio_off(&mut self, why: &str) {
        if let Some(r) = self.d.radio.as_ref().filter(|r| r.is_on()) {
            log::info!(event = "radio_stop", by = why; "radio: off for {why}");
            r.command(crate::radio::Command::Stop);
        }
    }

    fn on_radio(&mut self, e: crate::radio::Event) {
        if let crate::radio::Event::Status(s) = &e {
            log::debug!("radio: {s:?}");
            self.send_music();
            self.send_control();
        }
        self.ui(UiCommand::Radio(e));
    }

    /// What the music page shows: the radio while a station is current, else AirPlay's.
    fn shown_music(&self) -> Option<crate::airplay::NowPlaying> {
        if let Some(s) = self.d.radio.as_ref().and_then(|r| r.status()) {
            return Some(radio_now_playing(&s));
        }
        self.now_playing.clone()
    }

    /// The music to the screen, when it changed.
    fn send_music(&mut self) {
        let now = self.shown_music();
        if now != self.music_shown {
            self.music_shown = now.clone();
            self.ui(UiCommand::Music(now));
        }
    }

    // ---- volume ---------------------------------------------------------------------------

    /// Something else is using the speaker (or the microphone is streaming): no beep.
    fn speaker_busy(&self) -> bool {
        self.phase.in_conversation()
            || self.bell.is_some()
            || self.replay.is_some()
            || self.ring_speech.is_some()
            || self.conv.as_ref().is_some_and(|c| c.stream.is_some())
    }

    fn on_volume(&mut self, r: VolumeRequest) {
        let Some(v) = &mut self.d.volume else {
            log::debug!("volume {r:?}: no volume control");
            return;
        };
        let changed = v.apply(r, Instant::now());
        let percent = v.percent();
        self.ui(UiCommand::Volume(percent));
        // A beep at the new level; also at a fresh press at the end of the range (nothing
        // changed, but the press is heard), never for Home Assistant's own changes.
        let fresh = matches!(r, VolumeRequest::Step { repeat: false, .. });
        let is_key = matches!(r, VolumeRequest::Step { .. });
        // With AirPlay playing the keys also step the sender's slider, which sends its new
        // value back (`MusicEvent::Volume`): the phone and the device show the same volume.
        if let VolumeRequest::Step { dir, .. } = r {
            if let Some(m) = self.d.music.as_ref().filter(|m| m.playing()) {
                m.remote(if dir > 0 {
                    crate::airplay::Remote::VolumeUp
                } else {
                    crate::airplay::Remote::VolumeDown
                });
            }
        }
        if is_key && (changed || fresh) && !self.speaker_busy() {
            if let Some(b) = self.volume_beep.take() {
                self.d.player.stop(b);
            }
            self.volume_beep = Some(self.d.player.play(&self.cues.volume));
        }
    }

    /// Saves the volume a second after the last change (`quiet` = 0: now).
    fn save_volume(&mut self, quiet: Duration) {
        let Some(v) = &mut self.d.volume else { return };
        if let Some(p) = v.take_unsaved(Instant::now(), quiet) {
            if let Some(s) = &self.d.settings {
                s.save_volume(p);
            }
        }
    }

    // ---- clocks ---------------------------------------------------------------------------

    fn tick(&mut self) {
        let now = Instant::now();
        self.ring_due();
        self.intercom_tick(now);
        self.refresh_rows(false);
        let unix = now_unix();
        if self.dnd_until.is_some() && !self.dnd(unix) {
            self.set_dnd(None);
            self.ui(UiCommand::DoNotDisturb(None));
        }
        self.tape.expire(now);
        // A station left paused or failed is not the music for ever (its status goes, the
        // card, the tile and the music reflexes with it).
        if let Some(r) = &self.d.radio {
            r.expire(now);
        }
        if self.d.timers.in_final_seconds(unix)
            && final_tick_allowed(
                self.phase,
                self.speaker_busy(),
                self.dnd(unix),
                self.night(),
            )
        {
            self.cue("tick");
        }
        self.save_volume(Duration::from_secs(1));
        if self.phase == Phase::Error && self.error_until.is_some_and(|t| now >= t) {
            self.error_until = None;
            self.go_idle();
        }
        if self.flash_until.is_some_and(|t| now >= t) {
            self.flash_until = None;
            self.ui(UiCommand::View(self.phase));
        }
        if self
            .conv
            .as_ref()
            .and_then(|c| c.retry_at)
            .is_some_and(|t| now >= t)
        {
            self.retry_run();
        }
        if let Some(q) = self
            .asking_voice
            .as_ref()
            .filter(|a| now >= a.deadline)
            .map(|a| a.id)
        {
            log::info!(event = "question_ask_late", id = q; "question {q}: its voice did not come or end in time: listening");
            if let Some(s) = self.asking_voice.as_mut().and_then(|a| a.stream.take()) {
                s.abort();
            }
            self.listen_for_question(q);
        }
        if self.local_until.is_some_and(|t| now >= t) {
            self.local_until = None;
            if let Some(s) = self.replay.take() {
                s.abort();
            }
            if self.phase == Phase::Speaking {
                self.close("reflex");
                self.go_idle();
            }
        }
        if self.phase == Phase::Listening
            && self.window_vad.is_some()
            && self.listen_deadline.is_some_and(|t| now >= t)
        {
            // A conversation mode window's time is up. Someone speaking gets a whole turn, as
            // after the wake word; with nothing said it closes as Stop would, without a sound.
            let heard = match (&self.gate, &self.window_vad) {
                (Some(g), _) => Some(&g.vad),
                (None, v) => v.as_ref(),
            };
            let speaking = heard.is_some_and(|v| v.speech_ms() >= Vad::MIN_SPEECH_MS);
            self.window_vad = None;
            if speaking {
                self.listen_deadline = Some(Instant::now() + self.cfg.listen_timeout);
            } else {
                log::info!(event = "follow_up_window_closed"; "conversation mode: nothing said, back to the wake word");
                self.stop_conversation();
            }
        }
        if self.phase == Phase::Listening
            && self.gate.is_some()
            && self.listen_deadline.is_some_and(|t| now >= t)
        {
            if self.held_without_words() {
                // One noise after another: there was never the silence that closes an answer.
                self.no_speech();
            } else {
                self.release(false, "listening too long");
            }
        }
        if self.phase == Phase::Listening
            && self.gate.is_none()
            && self.listen_deadline.is_some_and(|t| now >= t)
            && self.conv.as_ref().is_some_and(|c| c.window)
        {
            // A conversation mode window kept open for speech in which Home Assistant then
            // heard no end: nobody asked for the window, so it closes as one nobody spoke in
            // (as Stop would, without a sound), not as a failed request.
            log::info!(event = "follow_up_window_closed", timeout = true; "conversation mode: Home Assistant heard no end of speech, back to the wake word");
            self.stop_conversation();
        }
        if self.phase == Phase::Listening
            && self.gate.is_none()
            && self.listen_deadline.is_some_and(|t| now >= t)
        {
            log::warn!(event = "timeout", stage = "listening"; "no answer from Home Assistant while listening");
            self.send(&Message::AudioStop { timestamp: None });
            self.fail("timeout");
        }
        if self.think_deadline.is_some_and(|t| now >= t) {
            self.think_deadline = None;
            let conv = self.conv.as_ref().map(|c| c.id);
            match &self.conv {
                Some(c) if c.policy.swallows() => self.close("stopped"),
                // The command was carried out and its card is up: the AI's words never came
                // (it hung after the tool), but nothing failed for the user.
                Some(c)
                    if c.policy == AnswerPolicy::AfterCommand && self.phase == Phase::Thinking =>
                {
                    log::warn!(event = "timeout", stage = "thinking", house_done = true; "no answer from Home Assistant after a house command: ended quietly");
                    self.mic_idle();
                    self.d.mic.request_reset();
                    self.stop_recorder();
                    self.close("house_done_silent");
                    self.listen_deadline = None;
                    self.wave.clear();
                    self.go_idle();
                }
                Some(_) if self.phase == Phase::Thinking => {
                    log::warn!(event = "timeout", stage = "thinking"; "no answer from Home Assistant");
                    self.fail("timeout");
                }
                _ => {}
            }
            if conv.is_some() && self.run.as_ref().map(|r| r.conv) == conv {
                self.run_over("think timeout");
            }
        }
        // A run nobody ended (its conversation went on without it).
        if self
            .run
            .as_ref()
            .is_some_and(|r| r.opened.elapsed() > self.cfg.run_limit())
        {
            log::warn!(event = "timeout", stage = "run"; "Home Assistant's run never ended: forgotten");
            self.run_over("too old");
        }
        self.release_waiting();
        if self.confirming.is_some_and(|(_, t)| now >= t) {
            self.confirming = None;
            self.refresh_stop_listening();
        }
        if self.speak_deadline.is_some_and(|t| now >= t) {
            self.speak_deadline = None;
            if self.conv.as_ref().is_some_and(|c| c.stream.is_some()) {
                log::warn!("the answer's end was never reported by the audio: played sent anyway");
                if let Some(c) = &mut self.conv {
                    c.stream = None;
                }
                self.send_played();
                self.close("played");
                if self.phase == Phase::Speaking {
                    self.go_idle();
                }
            }
        }
        if now.duration_since(self.last_stats) >= self.cfg.stats_every {
            self.stats_line();
        }
        self.intercom_sync();
    }

    fn wave_tick(&mut self) {
        let bars: Vec<f32> = match self.phase {
            Phase::Speaking => {
                let lvl = self.d.player.output_level();
                if self.wave.len() == BARS / 2 {
                    self.wave.pop_back();
                }
                self.wave.push_front(level_to_bar(lvl.rms_dbfs));
                mirror(&self.wave)
            }
            Phase::Listening => mirror(&self.wave),
            _ => thinking_wave(self.wave_t0.elapsed().as_secs_f64()),
        };
        self.ui(UiCommand::Wave(bars));
    }

    fn stats_line(&mut self) {
        let wall = self.last_stats.elapsed().as_secs_f64().max(1e-3);
        self.last_stats = Instant::now();
        let cpu = audio::process_cpu_seconds();
        let cpu_pct = (cpu - self.last_cpu) / wall * 100.0;
        self.last_cpu = cpu;
        let a = self.d.audio.as_ref().map(|a| a.stats()).unwrap_or_default();
        let w = self
            .d
            .wake_stats
            .lock()
            .ok()
            .and_then(|g| *g)
            .unwrap_or_default();
        log::info!(
            target: "home_companion::stats",
            event = "stats",
            phase = self.phase.name(),
            connected = self.ha_ready(),
            cpu_pct = (cpu_pct * 100.0).round() / 100.0,
            rss_mb = rss_mb(),
            underruns = a.underruns,
            overruns = a.overruns,
            recoveries = a.recoveries,
            capture_dropped = a.capture_dropped,
            playback_cpu_s = a.playback_cpu_s,
            capture_cpu_s = a.capture_cpu_s,
            queued_ms = a.queued_ms.unwrap_or(-1.0),
            pcm_open = a.pcm_open,
            wake_invocations = w.invocations,
            wake_detections = w.detections,
            wake_cpu_s = w.cpu_s,
            wake_audio_s = w.samples as f64 / 16000.0,
            timers = self.d.timers.len() as u64;
            "stats"
        );
    }

    fn shutdown(&mut self) {
        if self.conv.is_some() {
            self.stop_recorder();
            self.close("shutdown");
        }
        self.d.mic.set(MicMode::Off);
        self.save_volume(Duration::ZERO);
        self.stats_line();
        if let Some(m) = self.d.music.take() {
            m.shutdown();
        }
        if let Some(r) = self.d.radio.take() {
            r.shutdown();
        }
        if let Some(s) = self.d.sounds.take() {
            s.shutdown();
        }
        if let Some(a) = self.d.audio.take() {
            a.stop();
        }
        if let Some(s) = self.d.server.take() {
            s.shutdown();
        }
        log::info!(event = "core_stopped"; "core stopped");
    }
}

/// What a radio reflex does: a command for the radio and the answer's key, or only an answer
/// (with the station's name for `{station}`).
#[derive(Debug, Clone, PartialEq)]
pub enum RadioPlan {
    Do(crate::radio::Command, &'static str, String),
    Say(&'static str, String),
}

/// The radio's reflexes: `on` = a station is current, `playing` = the one sounding, `target` =
/// what the command would play (the radio's [`crate::radio::Radio::resume_target`] or
/// `next_target`). "Radio" while a station plays changes nothing (no restart of its stream);
/// with nothing to play (no favourite, none played yet) it says where to choose them; "spegni
/// la radio" leaves AirPlay's music alone.
pub fn radio_plan(
    cmd: &Reflex,
    on: bool,
    playing: Option<&crate::radio::Station>,
    target: Option<&crate::radio::Station>,
) -> RadioPlan {
    use crate::radio::Command;
    let say = |key| RadioPlan::Say(key, String::new());
    match cmd {
        Reflex::RadioOff if on => RadioPlan::Do(Command::Stop, "reflex_radio_off", String::new()),
        Reflex::RadioOff => say("reflex_radio_not_on"),
        _ => {
            let next = *cmd == Reflex::RadioNext;
            match (target, playing) {
                (None, _) => say("reflex_radio_none"),
                (Some(t), Some(p)) if !next || t.key() == p.key() => {
                    RadioPlan::Say("reflex_radio_already", p.name.clone())
                }
                (Some(t), _) => RadioPlan::Do(
                    if next { Command::Next } else { Command::Resume },
                    "reflex_radio_on",
                    t.name.clone(),
                ),
            }
        }
    }
}

/// What a background sounds' reflex does: a command and the answer's key, or only an answer;
/// with the sound's key (for `{sound}`, "" for none) and the timer's minutes (`{minutes}`).
#[derive(Debug, Clone, PartialEq)]
pub enum SoundsPlan {
    Do(crate::sounds::Command, &'static str, String, u32),
    Say(&'static str, String, u32),
}

/// The background sounds' reflexes against what is on now. A sound already on, or off when it
/// is turned off, changes nothing; a fifth sound still goes to the sounds (they refuse it, and
/// the screen shows their refusal) and the answer is the screen's words for it; a sleep timer
/// with nothing on is only said.
pub fn sounds_plan(cmd: &Reflex, st: &crate::sounds::Status) -> SoundsPlan {
    use crate::sounds::{Command, MAX_ON};
    let say = |key, sound: &str| SoundsPlan::Say(key, sound.to_string(), 0);
    let is_on = |k: &str| st.sounds.iter().find(|s| s.key == k).map(|s| s.on);
    match cmd {
        Reflex::SoundOn { sound } => match is_on(sound) {
            None => say("reflex_sound_missing", ""),
            Some(true) => say("reflex_sound_already", sound),
            Some(false) => SoundsPlan::Do(
                Command::On(sound.clone()),
                if st.on >= MAX_ON {
                    "sounds_too_many"
                } else {
                    "reflex_sound_on"
                },
                sound.clone(),
                0,
            ),
        },
        Reflex::SoundOff { sound } => match is_on(sound) {
            None => say("reflex_sound_missing", ""),
            Some(true) => SoundsPlan::Do(
                Command::Off(sound.clone()),
                "reflex_sound_off",
                sound.clone(),
                0,
            ),
            Some(false) => say("reflex_sound_not_on", sound),
        },
        Reflex::SoundsOff if st.on > 0 => {
            SoundsPlan::Do(Command::AllOff, "reflex_sounds_off", String::new(), 0)
        }
        Reflex::SoundsOff => say("reflex_sounds_none_on", ""),
        Reflex::SoundsTimer { minutes } if st.on > 0 => SoundsPlan::Do(
            Command::Timer(Some(*minutes)),
            "reflex_sounds_timer",
            String::new(),
            *minutes,
        ),
        Reflex::SoundsTimer { .. } => say("reflex_sounds_timer_nothing", ""),
        _ => say("", ""),
    }
}

/// The locale key of a sound's name ("summer-night" → "sound_summer_night").
pub fn sound_name_key(key: &str) -> String {
    format!("sound_{}", key.replace('-', "_"))
}

/// The radio's status on the music road: the station is the source, its StreamTitle the
/// title and artist; playing while it plays or connects.
pub fn radio_now_playing(s: &crate::radio::Status) -> crate::airplay::NowPlaying {
    crate::airplay::NowPlaying {
        kind: crate::airplay::MusicSource::Radio,
        title: s.title.clone(),
        artist: s.artist.clone(),
        source: s.station.name.clone(),
        playing: s.sounding(),
        ..Default::default()
    }
}

/// Milliseconds since the epoch.
fn now_unix_ms() -> u64 {
    (now_unix() * 1000.0) as u64
}

/// Seconds since the local midnight at `t` (seconds since the epoch).
pub(crate) fn local_seconds_of_day(t: i64) -> i64 {
    // SAFETY: localtime_r only writes into the struct we pass.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let tt = t as libc::time_t;
        libc::localtime_r(&tt, &mut tm);
        tm
    };
    tm.tm_hour as i64 * 3600 + tm.tm_min as i64 * 60 + tm.tm_sec as i64
}

/// The morning do not disturb lasts until (local time).
const MORNING_HOUR: i64 = 7;

/// The next 07:00 after `now`, given the local time of day `local` (seconds since midnight).
/// A daylight saving change that night moves it by an hour: harmless for "until the morning".
fn next_morning(now: i64, local: i64) -> u64 {
    let at = now - local + MORNING_HOUR * 3600;
    (if at <= now { at + 86_400 } else { at }) as u64
}

/// A duration in whole hours, minutes and seconds (rounded up, as the screen shows it), the
/// units that are not zero: [("hour", 1), ("second", 5)].
fn duration_parts(secs: f64) -> Vec<(&'static str, u64)> {
    let s = secs.max(0.0).ceil() as u64;
    [
        ("hour", s / 3600),
        ("minute", s / 60 % 60),
        ("second", s % 60),
    ]
    .into_iter()
    .filter(|(_, n)| *n > 0)
    .collect()
}

/// "Non disturbare" without a duration: in the evening and at night (21:00-07:00) until the
/// morning, as one says it before going to bed; by day for an hour, so it is not forgotten on.
/// The answer ends with a question that waits for one: "A che ora?" yes, a closing courtesy
/// ("Sono le 18:32. Ha bisogno d'altro?") no — that one would open the microphone on whoever
/// talks in the room.
/// The live stream's end of speech: the reflexes' detector, with a longer silence than theirs
/// (a pause inside a sentence, "metti una sveglia alle… sette", must not cut it).
fn live_speech_over(v: &Vad) -> bool {
    v.speech_ms() >= Vad::MIN_SPEECH_MS && v.silence_ms() >= LIVE_END_SILENCE_MS
}

/// See [`live_speech_over`].
const LIVE_END_SILENCE_MS: u32 = 1_500;

/// What follows an answer once it has been spoken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfterAnswer {
    /// Back to the wake word.
    Nothing,
    /// He asked something: a whole listening turn.
    Question,
    /// Conversation mode: a short window in case the user goes on.
    Window,
}

/// `window`: conversation mode's listening time when a window may open now (the mode is on and
/// fewer than the most in a row were opened); an answer with nothing to say (no letter or
/// digit) and a window of zero seconds open none.
fn after_answer(answer: &str, window: Option<Duration>) -> AfterAnswer {
    if asks_for_answer(answer) {
        AfterAnswer::Question
    } else if window.is_some_and(|w| !w.is_zero()) && answer.chars().any(char::is_alphanumeric) {
        AfterAnswer::Window
    } else {
        AfterAnswer::Nothing
    }
}

fn asks_for_answer(answer: &str) -> bool {
    let a = answer.trim_end();
    if !a.ends_with('?') {
        return false;
    }
    // The last sentence only.
    let body = &a[..a.len() - 1];
    let last = body
        .rfind(['.', '!', '?', '\n'])
        .map_or(body, |i| &body[i + 1..])
        .to_lowercase();
    const COURTESY: &[&str] = &[
        "posso aiutar",
        "posso assister",
        "posso fare altro",
        "posso esserle utile",
        "posso esserti utile",
        "ulteriore aiuto",
        "bisogno d'altro",
        "bisogno di altro",
        "serve altro",
        "c'è altro",
        "c'è qualcos'altro",
        "altro in cui",
        "desidera altro",
        "vuole altro",
        "vuoi altro",
        "qualcos'altro",
        "in altro modo",
        "anything else",
        "can i help",
        "help with anything",
        "something else",
    ];
    !COURTESY.iter().any(|c| last.contains(c))
}

pub(crate) fn dnd_default_until(now: i64, local: i64) -> u64 {
    let hour = local / 3600;
    if !(MORNING_HOUR..21).contains(&hour) {
        next_morning(now, local)
    } else {
        (now + 3600) as u64
    }
}

/// The music, the radio and the background sounds go down in this phase, and come back after it.
fn ducks(p: Phase) -> bool {
    p.in_conversation() || p == Phase::Ringing
}

/// The soft tick of a timer's last seconds: only on the quiet home (not over a conversation,
/// the bell or anything else playing), never with do not disturb or at night.
fn final_tick_allowed(phase: Phase, speaker_busy: bool, dnd: bool, night: bool) -> bool {
    matches!(phase, Phase::Home | Phase::Offline) && !speaker_busy && !dnd && !night
}

/// Newest level in the centre, older ones outwards on both sides.
fn mirror(hist: &VecDeque<f32>) -> Vec<f32> {
    let half: Vec<f32> = (0..BARS / 2)
        .map(|i| hist.get(i).copied().unwrap_or(0.0))
        .collect();
    half.iter().rev().chain(half.iter()).copied().collect()
}

/// A slow, low wobble while Home Assistant thinks (as companion-sim's).
pub fn thinking_wave(t: f64) -> Vec<f32> {
    let half: Vec<f32> = (0..BARS / 2)
        .map(|i| {
            let k = i as f64 / (BARS / 2) as f64;
            let env = (1.0 - k).powf(1.5);
            let wob = 0.5
                + 0.5
                    * (std::f64::consts::TAU * (t * 0.5) + i as f64 * 0.9).sin()
                    * (t * 0.66 + i as f64).cos();
            (0.12 * env * wob) as f32
        })
        .collect();
    half.iter().rev().chain(half.iter()).copied().collect()
}

/// Resident memory from /proc/self/statm.
pub fn rss_mb() -> f64 {
    let pages = std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| {
            s.split_whitespace()
                .nth(1)
                .and_then(|v| v.parse::<f64>().ok())
        })
        .unwrap_or(0.0);
    // SAFETY: sysconf only reads a constant.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(1) as f64;
    (pages * page / 1048576.0 * 10.0).round() / 10.0
}

/// After a house command that went through, an answer this short only confirms it ("Fatto.",
/// "Ho acceso la luce del soggiorno."): not spoken. A question or a longer answer (something
/// failed, or the user also asked something) still is.
const QUIET_MAX_WORDS: usize = 8;

fn quiet_after_command(text: &str) -> bool {
    let t = text.trim();
    !t.is_empty() && !t.ends_with('?') && t.split_whitespace().count() <= QUIET_MAX_WORDS
}

/// Stop pressed (the button) while listening in a conversation the wake word opened: the
/// wake word heard something else, so its recording is kept as a false alarm (like the
/// "Falso allarme" button).
pub fn stop_is_a_false_wake(phase: Phase, trigger: Option<crate::conversation::Trigger>) -> bool {
    phase == Phase::Listening && trigger == Some(crate::conversation::Trigger::Wake)
}

#[cfg(test)]
mod tests {

    /// An announcement or a message plays in the Speaking phase, over the music.
    #[test]
    fn the_music_goes_down_under_a_voice() {
        use super::{Phase, ducks};
        assert!(ducks(Phase::Speaking) && ducks(Phase::Listening) && ducks(Phase::Ringing));
        assert!(!ducks(Phase::Home) && !ducks(Phase::Offline));
    }

    #[test]
    fn the_sounds_reflexes_plan() {
        use crate::sounds::{Command, SoundStatus, Status};
        let status = |on: &[&str]| {
            let keys = ["rain", "fireplace", "waves", "wind", "birds", "train"];
            Status {
                sounds: keys
                    .iter()
                    .map(|k| SoundStatus {
                        key: k.to_string(),
                        on: on.contains(k),
                        level: 50,
                    })
                    .collect(),
                on: on.len(),
                timer: None,
                timer_minutes: None,
            }
        };
        let on = |s: &str| Reflex::SoundOn { sound: s.into() };
        let off = |s: &str| Reflex::SoundOff { sound: s.into() };
        let say = |k: &'static str, s: &str| SoundsPlan::Say(k, s.into(), 0);
        assert_eq!(
            sounds_plan(&on("rain"), &status(&[])),
            SoundsPlan::Do(
                Command::On("rain".into()),
                "reflex_sound_on",
                "rain".into(),
                0
            )
        );
        assert_eq!(
            sounds_plan(&on("rain"), &status(&["rain"])),
            say("reflex_sound_already", "rain")
        );
        // A recording not on this device.
        assert_eq!(
            sounds_plan(&on("storm"), &status(&[])),
            say("reflex_sound_missing", "")
        );
        // The fifth: the sounds refuse it, the answer is their refusal's words.
        assert_eq!(
            sounds_plan(
                &on("train"),
                &status(&["rain", "fireplace", "waves", "wind"])
            ),
            SoundsPlan::Do(
                Command::On("train".into()),
                "sounds_too_many",
                "train".into(),
                0
            )
        );
        assert_eq!(
            sounds_plan(&off("rain"), &status(&["rain"])),
            SoundsPlan::Do(
                Command::Off("rain".into()),
                "reflex_sound_off",
                "rain".into(),
                0
            )
        );
        assert_eq!(
            sounds_plan(&off("rain"), &status(&["waves"])),
            say("reflex_sound_not_on", "rain")
        );
        assert_eq!(
            sounds_plan(&Reflex::SoundsOff, &status(&["waves"])),
            SoundsPlan::Do(Command::AllOff, "reflex_sounds_off", String::new(), 0)
        );
        assert_eq!(
            sounds_plan(&Reflex::SoundsOff, &status(&[])),
            say("reflex_sounds_none_on", "")
        );
        assert_eq!(
            sounds_plan(&Reflex::SoundsTimer { minutes: 30 }, &status(&["waves"])),
            SoundsPlan::Do(
                Command::Timer(Some(30)),
                "reflex_sounds_timer",
                String::new(),
                30
            )
        );
        assert_eq!(
            sounds_plan(&Reflex::SoundsTimer { minutes: 30 }, &status(&[])),
            say("reflex_sounds_timer_nothing", "")
        );
        assert_eq!(sound_name_key("summer-night"), "sound_summer_night");
    }

    /// The voice's sleep timer offers what the screen offers.
    #[test]
    fn the_voice_s_sleep_timer_is_the_screen_s() {
        assert_eq!(
            reflex::grammar::SLEEP_MINUTES,
            crate::ui::sounds_view::TIMER_CHOICES
        );
    }

    #[test]
    fn the_radio_reflexes_plan() {
        use crate::radio::{Command, Station};
        let st = |n: &str| Station {
            name: n.into(),
            url: format!("https://radio.example/{n}"),
            ..Station::default()
        };
        let (a, b) = (st("Example FM"), st("Jazz Example"));
        let plan =
            |c: Reflex, on, p: Option<&Station>, t: Option<&Station>| radio_plan(&c, on, p, t);
        let say = |k: &'static str, n: &str| RadioPlan::Say(k, n.into());
        // "Radio" from off, from paused: the target plays.
        assert_eq!(
            plan(Reflex::RadioOn, false, None, Some(&a)),
            RadioPlan::Do(Command::Resume, "reflex_radio_on", "Example FM".into())
        );
        assert_eq!(
            plan(Reflex::RadioOn, true, None, Some(&a)),
            RadioPlan::Do(Command::Resume, "reflex_radio_on", "Example FM".into())
        );
        // Said while it plays: nothing restarts.
        assert_eq!(
            plan(Reflex::RadioOn, true, Some(&a), Some(&a)),
            say("reflex_radio_already", "Example FM")
        );
        // Nothing to play.
        assert_eq!(
            plan(Reflex::RadioOn, false, None, None),
            say("reflex_radio_none", "")
        );
        assert_eq!(
            plan(Reflex::RadioNext, false, None, None),
            say("reflex_radio_none", "")
        );
        // The next favourite; the only one already playing: nothing restarts.
        assert_eq!(
            plan(Reflex::RadioNext, true, Some(&a), Some(&b)),
            RadioPlan::Do(Command::Next, "reflex_radio_on", "Jazz Example".into())
        );
        assert_eq!(
            plan(Reflex::RadioNext, true, Some(&a), Some(&a)),
            say("reflex_radio_already", "Example FM")
        );
        // Off, or not on.
        assert_eq!(
            plan(Reflex::RadioOff, true, None, Some(&a)),
            RadioPlan::Do(Command::Stop, "reflex_radio_off", String::new())
        );
        assert_eq!(
            plan(Reflex::RadioOff, false, None, Some(&a)),
            say("reflex_radio_not_on", "")
        );
    }

    #[test]
    fn a_run_may_last_a_window_and_a_whole_turn() {
        // A window of 6 s, speech from its last moment for the 20 s of a turn, an answer after
        // 55 s: 81 s after the run opened, and not forgotten as "too old".
        let cfg = CoreConfig {
            follow_up_window: Duration::from_secs(6),
            listen_timeout: Duration::from_secs(20),
            think_timeout: Duration::from_secs(60),
            ..Default::default()
        };
        assert!(Duration::from_secs(6 + 20 + 55) <= cfg.run_limit());
        assert_eq!(cfg.run_limit(), Duration::from_secs(86));
    }

    #[test]
    fn courtesy_questions_do_not_open_the_microphone() {
        assert!(asks_for_answer("A che ora devo ricordarglielo?"));
        assert!(asks_for_answer("Chiudo la tapparella del salotto?"));
        assert!(!asks_for_answer(
            "Sono le 18:32 di oggi. Ha bisogno di ulteriore aiuto?"
        ));
        assert!(!asks_for_answer(
            "Non posso farlo. Posso assisterLa in altro modo?"
        ));
        assert!(!asks_for_answer("Fatto. C'è altro?"));
        assert!(!asks_for_answer("Done. Anything else I can do?"));
        assert!(!asks_for_answer("Fatto."));
        // Conversation mode: a window after an answer that says something, never in place of a
        // question's own turn, never for a window of no length or with the mode off.
        let six = Some(Duration::from_secs(6));
        assert_eq!(after_answer("Fatto.", None), AfterAnswer::Nothing);
        assert_eq!(after_answer("Fatto.", six), AfterAnswer::Window);
        assert_eq!(
            after_answer("Done. Anything else I can do?", six),
            AfterAnswer::Window
        );
        assert_eq!(
            after_answer("Chiudo la tapparella del salotto?", six),
            AfterAnswer::Question
        );
        assert_eq!(
            after_answer("Chiudo la tapparella del salotto?", None),
            AfterAnswer::Question
        );
        assert_eq!(after_answer("", six), AfterAnswer::Nothing);
        assert_eq!(after_answer(" … ", six), AfterAnswer::Nothing);
        assert_eq!(
            after_answer("Fatto.", Some(Duration::ZERO)),
            AfterAnswer::Nothing
        );
    }
    use super::*;

    #[test]
    fn a_stop_word_like_a_word_being_said_is_the_bodys_voice_near_that_word() {
        let secs = |s: f32| Some(Duration::from_secs_f32(s));
        let text = "Tè un minuto e 45 secondi; Pasta 4 minuti e 32 secondi.";
        // 55 characters in 6.2 s: "Pasta" (28-32) at about 3.4 s.
        let e = echo_at("basta", text, secs(4.0), secs(6.2)).unwrap();
        assert_eq!(e.word, "Pasta");
        assert!((e.at_s - 3.4).abs() < 0.3, "{}", e.at_s);
        assert!(e.ignored && !e.estimated);
        // Heard long before the word: the user's.
        let e = echo_at("basta", text, secs(0.5), secs(6.2)).unwrap();
        assert!(!e.ignored);
        // A long answer: only near the word.
        let long = format!(
            "{} Ne ho abbastanza. {}",
            "parole ".repeat(40),
            "altre ".repeat(40)
        );
        let e = echo_at("basta", &long, secs(1.0), None).unwrap();
        assert_eq!(e.word, "abbastanza");
        assert!(e.estimated && !e.ignored, "{e:?}");
        let at = e.at_s;
        assert!(
            echo_at("basta", &long, secs(at + 1.0), None)
                .unwrap()
                .ignored
        );
        // No start known: ignored as before (the whole phrase).
        assert!(
            echo_at("basta", "Il timer «Pasta» è finito.", None, None)
                .unwrap()
                .ignored
        );
        assert_eq!(
            echo_at("basta", "Il timer «Tè» è finito.", secs(1.0), None),
            None
        );
        assert_eq!(echo_at("stop", "Pasta pronta.", secs(1.0), None), None);
        assert!(
            echo_at("stop_alfred", "Stop.", secs(0.2), None)
                .unwrap()
                .ignored
        );
        assert!(one_letter_away("basta", "basti"));
        assert!(!one_letter_away("basta", "bestia"));
        assert_eq!(word_spans("È «Pasta»!"), vec![(0, "È"), (3, "Pasta")]);
    }

    #[test]
    fn durations_to_say() {
        assert_eq!(duration_parts(300.0), vec![("minute", 5)]);
        assert_eq!(duration_parts(59.2), vec![("minute", 1)]);
        assert_eq!(duration_parts(3605.0), vec![("hour", 1), ("second", 5)]);
        assert_eq!(
            duration_parts(5430.0),
            vec![("hour", 1), ("minute", 30), ("second", 30)]
        );
        assert_eq!(duration_parts(0.0), vec![]);
    }

    #[test]
    fn short_answers_after_a_command_are_not_spoken() {
        assert!(quiet_after_command("Fatto."));
        assert!(quiet_after_command("Ho acceso la luce del soggiorno."));
        assert!(quiet_after_command(" Done. "));
        assert!(!quiet_after_command(""));
        assert!(!quiet_after_command("Vuoi che accenda anche la cucina?"));
        assert!(!quiet_after_command(
            "Ho acceso la luce del soggiorno, ma in cucina non trovo nessuna lampada."
        ));
    }

    #[test]
    fn phases_round_trip() {
        for p in [
            "home",
            "listening",
            "thinking",
            "speaking",
            "error",
            "offline",
            "ringing",
        ] {
            assert_eq!(Phase::parse(p).unwrap().name(), p);
        }
        assert!(Phase::parse("nope").is_none());
    }

    #[test]
    fn wave_shapes() {
        let mut h = VecDeque::new();
        h.push_front(1.0);
        let w = mirror(&h);
        assert_eq!(w.len(), BARS);
        assert_eq!(w[BARS / 2 - 1], 1.0);
        assert_eq!(w[BARS / 2], 1.0);
        assert_eq!(w[0], 0.0);
        assert_eq!(thinking_wave(1.0).len(), BARS);
        assert_eq!(level_to_bar(-60.0), 0.0);
        assert_eq!(level_to_bar(0.0), 1.0);
    }

    #[test]
    fn mic_control() {
        let m = MicControl::default();
        assert_eq!(m.mode(), MicMode::Wake);
        m.set(MicMode::Stream);
        assert_eq!(m.mode(), MicMode::Stream);
        m.request_reset();
        assert!(m.take_reset());
        assert!(!m.take_reset());
        assert_eq!(m.take_wake_sensitivity(), None);
        for s in [
            WakeSensitivity::Less,
            WakeSensitivity::Normal,
            WakeSensitivity::More,
        ] {
            m.set_wake_sensitivity(s);
            assert_eq!(m.take_wake_sensitivity(), Some(s));
            assert_eq!(m.take_wake_sensitivity(), None, "taken once");
        }
    }

    #[test]
    fn do_not_disturb_until() {
        let day = 86_400 * 1000; // a midnight (local time of day is given apart)
        // 22:30: until 07:00 tomorrow; 03:00: until 07:00 today; 10:00: an hour.
        assert_eq!(
            next_morning(day + 22 * 3600 + 1800, 22 * 3600 + 1800),
            (day + 86_400 + 7 * 3600) as u64
        );
        assert_eq!(
            next_morning(day + 3 * 3600, 3 * 3600),
            (day + 7 * 3600) as u64
        );
        assert_eq!(
            next_morning(day + 7 * 3600, 7 * 3600),
            (day + 86_400 + 7 * 3600) as u64
        );
        assert_eq!(
            dnd_default_until(day + 22 * 3600, 22 * 3600),
            (day + 86_400 + 7 * 3600) as u64
        );
        assert_eq!(
            dnd_default_until(day + 2 * 3600, 2 * 3600),
            (day + 7 * 3600) as u64
        );
        assert_eq!(
            dnd_default_until(day + 10 * 3600, 10 * 3600),
            (day + 11 * 3600) as u64
        );
        assert_eq!(
            dnd_default_until(day + 20 * 3600, 20 * 3600),
            (day + 21 * 3600) as u64
        );
        assert_eq!(
            dnd_default_until(day + 21 * 3600, 21 * 3600),
            (day + 86_400 + 7 * 3600) as u64
        );
    }

    #[test]
    fn final_ticks_only_on_a_quiet_home() {
        assert!(final_tick_allowed(Phase::Home, false, false, false));
        assert!(final_tick_allowed(Phase::Offline, false, false, false));
        assert!(
            !final_tick_allowed(Phase::Home, false, true, false),
            "do not disturb"
        );
        assert!(
            !final_tick_allowed(Phase::Home, false, false, true),
            "night"
        );
        assert!(
            !final_tick_allowed(Phase::Home, true, false, false),
            "speaker busy"
        );
        for p in [
            Phase::Listening,
            Phase::Thinking,
            Phase::Speaking,
            Phase::Ringing,
        ] {
            assert!(!final_tick_allowed(p, false, false, false), "{p:?}");
        }
    }

    #[test]
    fn stop_after_the_wake_word_is_a_false_alarm() {
        use crate::conversation::Trigger;
        assert!(stop_is_a_false_wake(Phase::Listening, Some(Trigger::Wake)));
        assert!(!stop_is_a_false_wake(Phase::Listening, Some(Trigger::Talk)));
        assert!(!stop_is_a_false_wake(
            Phase::Listening,
            Some(Trigger::FollowUp)
        ));
        assert!(!stop_is_a_false_wake(Phase::Thinking, Some(Trigger::Wake)));
        assert!(!stop_is_a_false_wake(Phase::Speaking, Some(Trigger::Wake)));
        assert!(!stop_is_a_false_wake(Phase::Listening, None));
    }
}
