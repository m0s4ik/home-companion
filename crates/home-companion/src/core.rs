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
use crate::settings::{ListenSound, Settings, WakeSensitivity};
use crate::timers::{Snoozed, TimerView, Timers, now_unix};
use crate::volume::{Volume, VolumeRequest};
use reflex::Command as Reflex;
use reflex::proto::Request as ReflexRequest;
use reflex::vad::Vad;
use reflex::verdict::{self as rv, Verdict};

mod alarm_events;
mod answers;
mod bells;
mod by_voice;
mod events;
mod from_screen;
mod intercom;
mod late;
mod listen_sound;
mod media;
mod morning;
mod music_timer;
mod nearest;
mod questions;
mod recipe;
mod reflexes;
mod ringing;
mod sendspin;
mod talking;
mod wake;
mod waking;
use crate::ha::events::{AlarmFact, by};
use answers::AFTER_TRANSCRIPT;
pub use events::{
    AlarmSound, CoreEvent, MicControl, MicMode, MirrorInfo, Phase, RecipeDo, UiCommand, UiEvent,
    WakesWith,
};
use reflexes::MORNING_HOUR;
pub use reflexes::RadioPlan;
use wake::CHECK_FRAMES;
use wake::{ECHO_AFTER_S, ECHO_BEFORE_S, Echo};

use answers::{AfterAnswer, after_answer, live_speech_over};
pub use media::radio_now_playing;
pub use music_timer::{MAX_MUSIC_TIMER, MusicOff};
pub use reflexes::{SoundsPlan, radio_plan, sound_name_key, sounds_plan, stop_is_a_false_wake};
use reflexes::{echo_at, load_words, next_morning, quiet_after_command};
pub use sendspin::sendspin_events;
pub use waking::RadioRang;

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
    /// It stands: the check is over, or there was none, and the other devices are waited for
    /// (crate::nearest).
    kept: bool,
    /// Heard while he thought or spoke ([`Core::interruptible`]); over his own voice.
    interrupts: bool,
    over_voice: bool,
}

#[derive(Debug, Clone)]
pub struct CoreConfig {
    /// The wake model's id (`detection.name`, must match `Info`).
    pub wake_name: String,
    /// The microphone, for the score of a detection.
    pub mic_cal: crate::nearest::measure::MicCal,
    /// None: every detection starts a conversation at once.
    pub wake_check: Option<WakeCheckCfg>,
    pub bell_repeats: u32,
    pub bell_gap: Duration,
    /// How long an alarm nobody stops rings.
    pub alarm_ring: Duration,
    /// How long the bell of an alarm takes to rise to its volume (if so chosen).
    pub alarm_rise: Duration,
    /// How an alarm's station is played, and how long it has before the bell comes instead.
    pub alarm_radio: crate::radio::player::Opts,
    /// How long it may be silent.
    pub alarm_silence: Duration,
    /// How long a minute of the music's timer lasts (shorter in the tests).
    pub music_minute: Duration,
    /// The weather of the screen, for "good morning" ("" = none).
    pub weather_entity: String,
    /// The time the timers and the alarms go by.
    pub clock: crate::clock::Clock,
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
            mic_cal: Default::default(),
            wake_check: None,
            bell_repeats: 6,
            bell_gap: Duration::from_secs(1),
            alarm_ring: Duration::from_secs(300),
            alarm_rise: ringing::RISE,
            alarm_radio: waking::alarm_radio(),
            alarm_silence: Duration::from_secs(5),
            music_minute: Duration::from_secs(60),
            weather_entity: String::new(),
            clock: Default::default(),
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
    /// Each time the bell began: the volume that sounded (percent) and how much under it (dB).
    pub bells: Vec<(u8, f32)>,
    /// The alarms that woke with a station, or tried to.
    pub radio_rings: Vec<RadioRang>,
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
    /// Music Assistant's player (None: off).
    pub sendspin: Option<crate::sendspin::Sendspin>,
    /// Starts it when it is switched on later (None: it cannot be, there is no Home Assistant yet).
    pub sendspin_start: Option<crate::sendspin::Starter>,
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
    /// The other devices that hear the wake word (None: this one answers whatever they do).
    pub nearest: Option<Box<dyn crate::nearest::link::Link>>,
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

/// An utterance held back: buffered and fed to the reflex helper while the user speaks, the
/// helper's events judged by [`reflex::verdict`]; then either done locally or sent to Home
/// Assistant in one burst (and live after it while the user still speaks). Also without a
/// helper, while Home Assistant's previous run is still open (one run at a time), and for a
/// conversation mode window until its detector hears speech.
struct Gate {
    id: u64,
    buf: Vec<i16>,
    /// Where the listening cue began, in seconds of `buf` (None: not played;
    /// core/listen_sound.rs).
    cue_s: Option<f32>,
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
            cue_s: None,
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
    /// Its speech-to-text started (`transcribe`): the transcript that comes is its own.
    transcribed: bool,
    /// Its answer's voice is coming: the timestamp of the next chunk (core/late.rs).
    voice: Option<i64>,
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

/// After its question, a run quiet this long is over (Home Assistant ends it in about 2 s, the
/// model's empty answer, without a word to the satellite).
const ASKED_QUIET: Duration = Duration::from_secs(6);
/// A local answer stays on screen this long.
const LOCAL_ANSWER: Duration = Duration::from_secs(5);

const BARS: usize = 72;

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
    /// What his voice is held under at night (0: nothing), whether the keys took that away as the
    /// screen was last told, and the minute the night was last looked at (since the epoch).
    night_cap: u8,
    cap_lifted: bool,
    night_looked: i64,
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
    /// What sounds of it (core/waking.rs).
    waking: waking::Waking,
    watch: ringing::Watch,
    morning: morning::Morning,
    recipe: recipe::Recipe,
    /// What was ringing when this conversation began (ringing.rs).
    rang: Vec<ringing::Rang>,
    /// Nothing understood since: an alarm of these rings again ([`Core::rang_is_over`]).
    rang_unsure: bool,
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
    /// What Music Assistant plays here (core/sendspin.rs).
    ma: sendspin::MaMusic,
    /// Its session was ended for another music, and `Gone` has not come yet.
    airplay_leaving: bool,
    /// Its switch.
    ma_on: bool,
    /// The music goes off then (core/music_timer.rs).
    music_timer: Option<music_timer::MusicTimer>,
    /// The timer last sent to the screen.
    music_off_shown: Option<MusicOff>,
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
    /// Until when a notice is being said: the music is down under it.
    notice_until: Option<Instant>,
    /// The news asked by voice, and what is left to say of them.
    news_asked: media::NewsAsked,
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
    /// The runs given up of which something may still come (core/late.rs).
    late: Vec<late::Late>,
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
    /// A conversation is being stopped for a new one: not idle between them.
    interrupting: bool,
    /// The listening sound: when it plays, and the one waited with (core/listen_sound.rs).
    listen_sound: ListenSound,
    cue_wait: Option<listen_sound::CueWait>,
    /// This device among those that hear the same wake word (None: `Deps::nearest` is).
    nearest: Option<crate::nearest::Nearest>,
    /// When the device last stopped speaking.
    spoke_at: Option<Instant>,
    /// The last detection's score, for the recordings' json.
    wake_score: Option<crate::nearest::measure::Score>,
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
    /// An alarm's bell rises since then, for so long (zero: not); its words come after.
    rise: Option<(Instant, Duration)>,
    intercom: crate::intercom::Intercom,
    /// The window last sent to the screen.
    intercom_shown: Option<crate::intercom::View>,
    /// The timers for other rooms, and what rings there.
    bells: crate::intercom::Bells,
    /// The reminders for other rooms, and theirs here.
    reminders: crate::intercom::Reminders,
    /// When the rooms were asked because somebody unknown spoke.
    unknown_spoke: Option<Instant>,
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

fn level_to_bar(db: f32) -> f32 {
    ((db + 50.0) / 40.0).clamp(0.0, 1.0)
}

impl Core {
    pub fn new(cfg: CoreConfig, d: Deps) -> Core {
        let cues = cfg.sounds_dir.as_deref().map_or_else(Cues::new, Cues::load);
        let words = load_words(&cfg.locales_dir, &cfg.language);
        let nearest = d
            .nearest
            .as_ref()
            .map(|_| crate::nearest::Nearest::new(crate::ha::ws::random_u64(), &cfg.wake_name));
        let ma_on = d.sendspin.is_some();
        // Whatever the core plays is his voice or a sound of his, but for what asks for another
        // speaker (an alarm, a timer's bell, the volume keys).
        let d = Deps {
            player: d.player.for_voice(),
            ..d
        };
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
            night_cap: 0,
            cap_lifted: false,
            night_looked: 0,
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
            waking: Default::default(),
            watch: Default::default(),
            morning: Default::default(),
            recipe: Default::default(),
            rang: Vec::new(),
            rang_unsure: false,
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
            ma: Default::default(),
            airplay_leaving: false,
            ma_on,
            music_timer: None,
            music_off_shown: None,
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
            notice_until: None,
            news_asked: Default::default(),
            confirming: None,
            dinged: None,
            run: None,
            stray_audio: false,
            turns: Vec::new(),
            last_run_conv: None,
            late: Vec::new(),
            wordless_sent: false,
            voice_wait: None,
            next_voice_id: 1,
            say_wait: None,
            speaking_text: String::new(),
            last_recording: None,
            last_wake: None,
            checking: None,
            interrupting: false,
            listen_sound: ListenSound::default(),
            cue_wait: None,
            nearest,
            spoke_at: None,
            wake_score: None,
            wake_dropped: None,
            near_wake: Default::default(),
            next_check_id: 1,
            conv_started_wall: None,
            speaking_since: None,
            speaking_len: None,
            ring_wait: None,
            ring_speech: None,
            bell_at: None,
            rise: None,
            intercom: Default::default(),
            intercom_shown: None,
            bells: Default::default(),
            reminders: Default::default(),
            unknown_spoke: None,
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
        self.bells_start();
        self.ui(UiCommand::View(self.phase));
        self.summary.phases.push(self.phase);
        if let Some(s) = &self.d.settings {
            self.mic_muted = s.mic_muted();
            self.airplay_on = s.airplay_on();
            self.listen_sound = s.listen_sound();
            self.conversation_mode = s.conversation_mode();
            self.follow_up_max = s.conversation_max();
            self.watch.manner = s.alarms();
            self.night_cap = s.night_cap();
            if let Some(v) = &mut self.d.volume {
                v.set_voice_steps(s.voice_offset());
            }
            self.morning.given = s.good_morning();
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
            self.tell_alarm(&time, AlarmFact::Missed { rang: true });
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
            self.rang_is_over();
            let now = Instant::now();
            let mut until = next_tick;
            if self.phase.in_conversation() {
                until = until.min(next_wave);
            }
            if let Some(w) = &self.voice_wait {
                until = until.min(w.deadline);
            }
            if let Some(t) = self.bell_at.filter(|_| self.phase == Phase::Ringing) {
                until = until.min(t);
            }
            if let Some(d) = self.check_deadline() {
                until = until.min(d);
            }
            if let Some(d) = self.nearest_deadline() {
                until = until.min(d);
            }
            if let Some(d) = self.near_wake.deadline() {
                until = until.min(d);
            }
            if let Some(d) = self.notice_until {
                until = until.min(d);
            }
            if let Some(d) = self.held_deadline() {
                until = until.min(d);
            }
            if let Some(d) = self.bells_deadline() {
                until = until.min(d);
            }
            if let Some(d) = self.radio_ring_deadline() {
                until = until.min(d);
            }
            if let Some(d) = self.morning_deadline() {
                until = until.min(d);
            }
            if let Some(d) = self.recipe_deadline() {
                until = until.min(d);
            }
            if let Some(d) = self.music_timer_deadline() {
                until = until.min(d);
            }
            let raise = self.d.volume.as_ref().and_then(|v| v.raise_at());
            if let Some(d) = raise {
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
            if let Some(v) = &mut self.d.volume
                && v.raise_at().is_some_and(|d| now >= d)
            {
                v.raise();
            }
            if self.voice_wait.as_ref().is_some_and(|w| now >= w.deadline) {
                self.voice_late();
            }
            if self.check_deadline().is_some_and(|d| now >= d) {
                self.on_wake_checked(None, 0.0, "no answer in time");
            }
            if self.nearest_deadline().is_some_and(|d| now >= d) {
                self.nearest_step(now, crate::nearest::In::Tick);
            }
            if self.near_wake.expire(now) {
                self.duck_music(self.phase);
            }
            if self.notice_until.is_some_and(|d| now >= d) {
                self.notice_until = None;
                self.duck_music(self.phase);
            }
            if self.held_deadline().is_some_and(|d| now >= d) {
                self.intercom_sync();
            }
            self.bells_step(now);
            self.music_timer_step();
            self.morning_step();
            self.recipe_step();
            self.radio_ring_step();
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
        // Fifty a second while the microphone streams, and nothing starts to play for one.
        let frame = matches!(ev, CoreEvent::MicFrame(_));
        match ev {
            CoreEvent::Server(e) => self.on_server(e),
            CoreEvent::WakeWord(d, audio, room) => self.on_wake(d, audio, room),
            CoreEvent::Nearest(e, at) => self.on_nearest(e, at),
            CoreEvent::WakeNear(mean) => self.on_wake_near(mean),
            CoreEvent::StopWord(d) => self.on_stop_word(d),
            CoreEvent::MicFrame(f) => self.on_mic(f),
            CoreEvent::Audio(e) => self.on_audio(e),
            CoreEvent::Ui(e) => self.on_ui(e),
            CoreEvent::Volume(r) => self.on_volume(r),
            CoreEvent::Reflex(e) => self.on_reflex(e),
            CoreEvent::Music(e) => self.on_music(e),
            CoreEvent::Sendspin(e) => self.on_sendspin(e),
            CoreEvent::Radio(e) => self.on_radio(e),
            CoreEvent::Sounds(e) => self.ui(UiCommand::Sounds(e)),
            CoreEvent::Ask(id, a) => self.on_ask(id, a),
            CoreEvent::MusicTimer(minutes, done) => {
                let _ = done.send(self.set_music_timer(minutes));
            }
            CoreEvent::Voice(r) => self.on_voice(r),
            CoreEvent::MicSwitch { on, initial } => self.on_mic_switch(on, initial),
            CoreEvent::Quit => self.quit = true,
        }
        self.intercom_sync();
        if !frame {
            self.d.mic.set_sounding(self.sounding());
        }
    }

    // ---- helpers ------------------------------------------------------------------------

    fn ui(&self, c: UiCommand) {
        let _ = self.d.ui.send(c);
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
        if self.interrupting {
            return;
        }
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

    /// A house command went through, and its answer is short or not worth waiting for (`why`, for
    /// the journal): the success sound and the card already said it, so the conversation ends now
    /// and the voice (seconds away) is swallowed when it comes, acknowledged with `played` as a
    /// stopped answer.
    fn end_quietly(&mut self, why: &str) {
        let Some(c) = &mut self.conv else { return };
        c.policy = AnswerPolicy::Swallow(Swallow::HouseQuiet);
        log::info!(event = "house_quiet", id = c.id, text = c.answer.as_str(); "{why}");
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
                "heard" => &c.heard,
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
                "doorbell" => &c.doorbell,
                "urgent" => &c.urgent,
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
        if first {
            // Something was done, and it was no alarm's bell that did it.
            self.rang_heard(by::VOICE);
        }
        if first && self.dinged.is_none() {
            self.success_cue();
        }
    }

    /// The brain did the whole sentence of conversation `conv`: Home Assistant's answer, seconds
    /// away, has nothing to add, and "thinking" would only look slow. Another sentence can be said
    /// now; it goes to Home Assistant when the run of this one is over.
    fn on_sentence_done(&mut self, conv: u64) {
        if self.phase != Phase::Thinking || self.conv.as_ref().is_none_or(|c| c.id != conv) {
            return;
        }
        // The card may have joined the one of the sentence before, with no HouseDone.
        self.on_house_done();
        let quiet = |c: &Conversation| c.policy == AnswerPolicy::AfterCommand && !c.for_later;
        if self.conv.as_ref().is_some_and(quiet) {
            self.end_quietly("all done without the model: its answer is not waited for");
        }
    }

    /// The success sound for a house command or a spoken yes received: never over an answer
    /// speaking or the bell (do not disturb does not silence it: the user just asked).
    fn success_cue(&mut self) {
        if !matches!(self.phase, Phase::Speaking | Phase::Ringing) {
            self.cue("success");
        }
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
                    // Nor while music plays: it is only ducked, and a window would hear it as
                    // speech.
                    // The background sounds neither (rain is heard as speech too).
                    let music = self.now_playing.as_ref().is_some_and(|n| n.playing)
                        || self.sendspin_sounds()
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

    // ---- clocks ---------------------------------------------------------------------------

    fn tick(&mut self) {
        let now = Instant::now();
        self.d.mic.set_sounding(self.sounding());
        // The night begins and ends on the minute, as an alarm rings: the night first.
        let minute = self.now() as i64 / 60;
        if minute != self.night_looked {
            self.night_looked = minute;
            self.hold_for_the_night();
        }
        self.ring_due();
        self.tell_next_alarm();
        self.intercom_tick(now);
        self.nearest_here(now);
        self.refresh_rows(false);
        let unix = self.now();
        if self.dnd_until.is_some() && !self.dnd(unix) {
            self.set_dnd(None);
            self.ui(UiCommand::DoNotDisturb(None));
        }
        self.tape.expire(now);
        // A station left paused or failed is not the music for ever (its status goes, the
        // card, the tile and the music reflexes with it).
        if let Some(r) = &self.d.radio {
            r.expire(now);
            r.news_late(now);
        }
        self.sendspin_expire(now);
        self.music_timer_ends();
        self.news_told_step();
        self.morning_tick();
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
        self.rang_not_understood();
        self.d.mic.set(MicMode::Off);
        self.save_volume(Duration::ZERO);
        if let Some(v) = &mut self.d.volume {
            v.alarm_over();
        }
        self.stats_line();
        if let Some(m) = self.d.music.take() {
            m.shutdown();
        }
        if let Some(s) = self.d.sendspin.take() {
            s.shutdown();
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

#[cfg(test)]
mod tests;
