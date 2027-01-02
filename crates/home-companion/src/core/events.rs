// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What the threads tell the core and what the core tells the screen.

use super::*;

/// What a new alarm wakes with.
#[derive(Debug, Clone, PartialEq)]
pub enum AlarmSound {
    Bell,
    Station(Box<crate::radio::Station>),
    /// The station "radio" would start: the one on, the last one, the first favourite; with none
    /// the bell.
    Radio,
}

/// The station of an alarm that rings; `bell`: it could not be heard, and the bell rings instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WakesWith {
    pub station: String,
    pub bell: bool,
}

/// What the screen sends.
#[derive(Debug, Clone, PartialEq)]
pub enum UiEvent {
    /// A control of the screen was pressed: the soft tap sound.
    Tap,
    /// A second of the camera's countdown: the tick (also with do not disturb: it was asked).
    CountdownTick,
    /// A reminder or message card appeared (by day): its soft sound.
    Reminder,
    /// A card of Home Assistant came, with its sound: the reminder's or the doorbell; `urgent`: also
    /// with do not disturb.
    CardSound {
        doorbell: bool,
        urgent: bool,
    },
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
    /// The same, with do not disturb too: a finger asked for these very words.
    SayAnyway(String),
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
    /// Settings → Advanced → Suspend, confirmed: the whole device to sleep (suspend.rs).
    Suspend,
    /// Settings → how readily the character answers to his wake word: saved, and applied by the
    /// wake word thread before its next frame.
    WakeSensitivity(WakeSensitivity),
    /// Settings → the sound that says he listens (the screen saves it).
    ListenSound(ListenSound),
    /// Settings → "Conversation mode" switched (the screen saves it): from the next answer on.
    ConversationMode(bool),
    /// Settings → how many of its windows may follow one another.
    ConversationMax(u32),
    /// Settings → Volume: his voice so many steps over the rest, or under it (the screen saves it).
    VoiceOffset(i8),
    /// Settings → Volume: what his voice is held under at night, in percent (0: nothing; the
    /// screen saves it).
    NightCap(u8),
    /// Timer e sveglie: a new timer of this many seconds (a local one).
    /// Seconds and what it is for, when said.
    TimerStart(u64, Option<String>),
    /// Pause a running timer or resume a paused one.
    TimerPause(String),
    /// Cancel a timer (after the 5 s the screen gives to change one's mind).
    TimerCancel(String),
    /// What rings stops and rings again: a timer in a minute, an alarm after the minutes chosen.
    Snooze,
    /// How the alarms wake somebody (the screen saves it): from the next ringing on.
    Alarms(crate::alarms::Manner),
    /// A new alarm: hour, minute, days (bit 0 = Monday; 0 = once).
    AlarmSave(u8, u8, u8, AlarmSound),
    AlarmToggle(u32, bool),
    /// Delete an alarm (after the 5 s chip).
    AlarmDelete(u32),
    /// Alarms quieted by voice are to ring as before (the "Undo" chip, "skipped" touched).
    AlarmsBack(crate::alarms::Undo),
    /// When the next reminder of the brain's is due (seconds since the epoch): a suspended device
    /// wakes for it.
    NextReminder(Option<i64>),
    /// A due reminder is full screen (true) or not any more: the stop word acknowledges it.
    Notice(bool),
    /// A tile of the control center: "airplay" or "mic" (the others are the screen's own).
    ControlTile(String),
    /// The control center's pause/play of AirPlay (a local mute: the sender keeps playing).
    MusicToggle,
    /// The music off after so many minutes; None: it stays on (the Radio and Music pages).
    MusicTimer(Option<u32>),
    /// The screen's next / previous track.
    MusicNext,
    /// "Interrompi" on the mirroring page.
    MirrorStop,
    /// The brain's "done" card for a house command is on the screen (BrainMsg::Changed).
    HouseDone,
    /// The brain did all that this conversation's sentence asked for (BrainMsg::SentenceDone), its
    /// "done" cards are up.
    SentenceDone(u64),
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
    /// Music Assistant's player: its switch, the question about a new server, who may play.
    Player(crate::sendspin::FromScreen),
    /// The intercom (crate::intercom): a signal, a button of its window, the brain's tool.
    Intercom(crate::intercom::Cmd),
    /// A recipe is open on the screen and in use, or not any more, and whether the step shown has minutes to
    /// wait: its reflexes are only for then.
    RecipeState {
        open: bool,
        timer: bool,
    },
    /// Words of the recipe's page to be said: a `step` just shown, or a phrase of the character's.
    RecipeSay {
        words: String,
        step: bool,
    },
    /// Nothing more of the recipe is said, also what was about to be.
    RecipeQuiet,
    /// The timer of the recipe's `step`: answered with UiCommand::RecipeTimer.
    RecipeTimer {
        step: usize,
        seconds: u64,
        name: String,
    },
}

pub enum CoreEvent {
    Server(ServerEvent),
    /// A detection, the audio before it (wake_thread::CHECK_SAMPLES) for the wake check, and the
    /// room's level in dBFS (nearest::measure::RoomFloor; None: not known yet) for its score.
    WakeWord(wakeword::Detection, Vec<i16>, Option<f32>),
    /// The way to the other devices, or a message of one, and when it came (crate::nearest).
    Nearest(crate::nearest::link::Event, Instant),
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
    /// Music Assistant's player: what plays, the volume it sets (crate::sendspin).
    Sendspin(crate::sendspin::Event),
    /// The radio: what plays, the lists asked for, the favourites (crate::radio).
    Radio(crate::radio::Event),
    /// The background sounds: what is on, refusals (crate::sounds).
    Sounds(crate::sounds::Event),
    /// The brain asks for its timers' tools (crate::alarm_asks), by the id of the question.
    Ask(i64, crate::alarm_asks::Ask),
    /// The brain's radio tool: the music off after so many minutes (None: it stays on). Whether
    /// anything plays is told on the channel.
    MusicTimer(Option<u32>, std::sync::mpsc::Sender<bool>),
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
    /// Alarms were quieted by voice just now: the chip that takes it back.
    AlarmsQuiet(crate::alarms::Undo),
    /// The snoozed alarms, soonest first.
    Snoozed(Vec<Snoozed>),
    /// This alarm ("07:00") rang to its end and nobody stopped it.
    AlarmMissed(String),
    /// This alarm's time passed while the device was off, or its clock was wrong: it did not ring.
    AlarmPassed(String),
    /// A reminder of another room, due so many seconds ago; its OK goes back as
    /// [`crate::intercom::Cmd::Reminded`] with the key.
    FarReminder {
        key: String,
        room: String,
        text: String,
        ago: u64,
    },
    /// It is over.
    FarReminderOver(String),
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
    /// The reminder `id` of this device's brain was answered in another room.
    ReminderOver(i64),
    /// The audio did not start (crate::audio_down; sent by main, not by the core): home says so.
    AudioDown,
    /// A conversation started or ended: Home Assistant is told (`home_companion_conversation`).
    Conversation {
        state: &'static str,
        trigger: &'static str,
        handled_by: Option<&'static str>,
    },
    /// Something of the alarms for Home Assistant's bus ([`crate::ha::events::ALARM_EVENT`],
    /// [`crate::ha::events::NEXT_ALARM_EVENT`]); `fresh`: soon or not at all.
    AlarmEvent {
        event_type: &'static str,
        data: serde_json::Value,
        fresh: bool,
    },
    /// The volume keys took the night's cap away from his voice, until the night is over (true),
    /// or it holds again.
    NightCapLifted(bool),
    /// What plays, AirPlay's or the radio's (None: nothing); `playing` false while paused or
    /// muted here.
    Music(Option<crate::airplay::NowPlaying>),
    /// The radio's own events as they come (crate::radio::Event): its pages' lists, favourites
    /// and states. What plays reaches the music page through `Music` too.
    Radio(crate::radio::Event),
    /// The background sounds' events as they come (crate::sounds::Event).
    Sounds(crate::sounds::Event),
    /// Music Assistant's player, all but its music: the question about a new server, the settings.
    Player(crate::sendspin::Event),
    /// The intercom's window (None: closed).
    Intercom(Option<crate::intercom::View>),
    /// What the intercom's widget shows: the other rooms, the last message.
    IntercomHome(crate::intercom::Home),
    /// The station of the alarm that rings (None: the bell's own).
    WakesWith(Option<WakesWith>),
    /// "Good morning": the day's words for a card; `said`: he says them now.
    Morning {
        text: String,
        said: bool,
    },
    /// One of the screen's pages opens, asked by voice.
    Page(&'static str),
    /// The music's timer (None: it plays on).
    MusicTimer(Option<super::MusicOff>),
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
    /// Something for the recipe that is open.
    Recipe(RecipeDo),
    /// The timer of a recipe's step runs, by this id.
    RecipeTimer {
        step: usize,
        id: String,
    },
}

/// What a voice asks of the recipe on the screen (UiCommand::Recipe).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecipeDo {
    Next,
    Back,
    /// The step shown, said again.
    Repeat,
    Timer,
    Ingredients,
    Close,
    /// The words of its page begin to be said, until the next view: the page stays.
    Reading,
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
    /// The device's own sounds are in the microphones: what they hear is not the room.
    sounding: AtomicBool,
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

    /// The stop words are wanted, and the microphone is on. Also while it streams: that is a wake
    /// word being checked over what they stop.
    pub fn hears_stop(&self) -> bool {
        self.stop_listening() && self.mode() != MicMode::Off
    }

    pub fn set_sounding(&self, on: bool) {
        self.sounding.store(on, Ordering::Relaxed);
    }

    pub fn sounding(&self) -> bool {
        self.sounding.load(Ordering::Relaxed)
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
