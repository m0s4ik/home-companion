// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What the core's integration tests share: the core in-process against the fake Home Assistant
//! (null audio, the real Wyoming server on a free port), the screen's events injected when the
//! screen or the brain's port shows the right state, fake reflex helpers, a fake brain that
//! records every request, and a microphone that "speaks" when the test says.

#![allow(dead_code)]

use home_companion::nearest::link::Event as NearEvent;
pub use home_companion::nearest::wire::{Kind as NearKind, Msg as NearMsg};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use home_companion::brain_link::BrainPort;
use home_companion::core::{
    Core, CoreConfig, CoreEvent, Deps, MicControl, MicMode, Phase, Summary, UiCommand, UiEvent,
};
use home_companion::reflex::ReflexEvent;
use home_companion::settings::ListenSound;
use home_companion::timers::Timers;
use serde_json::Value;
use wyoming::fake_ha::{self, Record, Scenario};

/// When to inject the next event (each one after the previous).
#[derive(Clone, Copy, Debug)]
pub enum When {
    /// The first `View(phase)` after the previous event.
    View(Phase),
    /// This long after the previous event.
    Ms(u64),
    /// The brain's port has recorded at least this many requests with this `cmd`.
    Port(&'static str, usize),
}

/// A screen event (a button, or the brain's events as the screen forwards them), `wait` after
/// its moment.
#[derive(Clone, Copy)]
pub struct Press {
    pub on: When,
    pub wait: Duration,
    pub event: fn() -> UiEvent,
}

pub fn press(on: When, wait_ms: u64, event: fn() -> UiEvent) -> Press {
    Press {
        on,
        wait: Duration::from_millis(wait_ms),
        event,
    }
}

pub fn talk() -> UiEvent {
    UiEvent::Talk
}
pub fn stop() -> UiEvent {
    UiEvent::Stop
}
pub fn tap() -> UiEvent {
    UiEvent::Tap
}

pub const TALK_AT_HOME: Press = Press {
    on: When::View(Phase::Home),
    wait: Duration::from_millis(100),
    event: talk,
};

/// Milliseconds since the epoch (a `confirm_pending`'s `until_ms`).
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// The brain's side of the port: every request, in order, with when it came, and handed on to
/// the real brain if the test has one ([`Setup::brain`]).
#[derive(Clone, Default)]
pub struct FakeBrain(
    pub Arc<Mutex<Vec<(Instant, Value)>>>,
    Arc<OnceLock<Box<dyn BrainPort>>>,
);

impl BrainPort for FakeBrain {
    fn there(&self) -> bool {
        self.1.get().is_none_or(|real| real.there())
    }
    fn send(&self, req: Value) {
        self.0.lock().unwrap().push((Instant::now(), req.clone()));
        if let Some(real) = self.1.get() {
            real.send(req);
        }
    }
}

/// A real brain behind the core's port: given the way to the core (what the screen forwards of
/// the brain's events), where the core's requests go.
pub type Wire = Box<dyn FnOnce(Sender<CoreEvent>) -> Box<dyn BrainPort> + Send>;

impl FakeBrain {
    pub fn all(&self) -> Vec<Value> {
        self.0.lock().unwrap().iter().map(|r| r.1.clone()).collect()
    }
    pub fn timed(&self) -> Vec<(Instant, Value)> {
        self.0.lock().unwrap().clone()
    }
    pub fn count(&self, cmd: &str) -> usize {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.1["cmd"] == cmd)
            .count()
    }
}

/// Home Assistant's voice: what it is asked to say, in order. It never comes (the sounds play), or
/// at once, so long ([`Setup::speech`]).
#[derive(Clone, Default)]
pub struct FakeVoice(
    pub Arc<Mutex<Vec<String>>>,
    Option<(Arc<Mutex<Sender<CoreEvent>>>, Duration)>,
);

impl home_companion::voice::VoiceLink for FakeVoice {
    fn say(&self, id: u64, text: &str, _: bool) {
        self.0.lock().unwrap().push(text.into());
        let Some((tx, long)) = &self.1 else { return };
        let speech = home_companion::voice::Speech {
            format: audio::StreamFormat {
                rate: 16_000,
                width: 2,
                channels: 1,
            },
            pcm: vec![0; long.as_millis() as usize * 32],
        };
        let speech = Some(speech);
        let r = home_companion::voice::VoiceReply { id, speech };
        let _ = tx.lock().unwrap().send(CoreEvent::Voice(r));
    }
}

/// What another device says to a message of this one: after how many ms, and what.
pub type OtherDevice = fn(&NearMsg) -> Vec<(u64, NearMsg)>;

/// Another device of the house (crate::nearest), and what this one told it.
#[derive(Clone)]
pub struct FakeDevice {
    pub tx: Arc<Mutex<Sender<CoreEvent>>>,
    pub sent: Arc<Mutex<Vec<NearMsg>>>,
    pub says: OtherDevice,
}

impl FakeDevice {
    /// The link comes up at once, and the other device is there.
    pub fn new(tx: &Sender<CoreEvent>, says: OtherDevice) -> FakeDevice {
        let here = NearMsg {
            kind: NearKind::Here,
            from: 7,
            round: 0,
            word: "okay_alfred".into(),
            score: 0,
            bonus: 0,
            age_ms: 0,
            flags: 0,
        };
        for e in [NearEvent::Up, NearEvent::Msg(here)] {
            let _ = tx.send(CoreEvent::Nearest(e, Instant::now()));
        }
        FakeDevice::out_of_reach(tx, says)
    }

    pub fn out_of_reach(tx: &Sender<CoreEvent>, says: OtherDevice) -> FakeDevice {
        FakeDevice {
            tx: Arc::new(Mutex::new(tx.clone())),
            sent: Default::default(),
            says,
        }
    }
}

impl home_companion::nearest::link::Link for FakeDevice {
    fn send(&self, m: NearMsg) {
        let said = (self.says)(&m);
        self.sent.lock().unwrap().push(m);
        for (ms, m) in said {
            let tx = self.tx.lock().unwrap().clone();
            let say = move || {
                let _ = tx.send(CoreEvent::Nearest(NearEvent::Msg(m), Instant::now()));
            };
            if ms == 0 {
                say();
                continue;
            }
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(ms));
                say();
            });
        }
    }
}

/// A message of the other device about the same word as `m`, heard `db10` tenths of a dB better,
/// that left `age_ms` after its detection.
pub fn other(m: &NearMsg, kind: NearKind, db10: i16, age_ms: u32) -> NearMsg {
    NearMsg {
        kind,
        from: 7,
        score: m.score + db10,
        age_ms,
        ..m.clone()
    }
}

/// The way to the other rooms: signals and recordings go in the brain's record (a recording as
/// `intercom.send` with its number of samples), and a recording is played there at once.
pub struct FakeRooms {
    pub brain: FakeBrain,
    pub tx: Mutex<Sender<CoreEvent>>,
}

pub const HERE: &str = "assist_satellite.here";
pub const THERE: &str = "assist_satellite.there";

impl home_companion::intercom::Link for FakeRooms {
    fn me(&self) -> String {
        HERE.into()
    }
    fn signal(&self, req: Value) {
        BrainPort::send(&self.brain, req);
    }
    fn ask_rooms(&self, _now: bool) {
        let req = serde_json::json!({"cmd": "intercom.rooms"});
        BrainPort::send(&self.brain, req);
    }
    fn send(&self, mut req: Value, pcm: Vec<i16>) {
        let call = req["call"].as_str().unwrap_or("").to_string();
        let id = req["id"].as_u64().unwrap_or(0);
        req["cmd"] = "intercom.send".into();
        req["samples"] = pcm.len().into();
        BrainPort::send(&self.brain, req);
        let done = home_companion::intercom::Cmd::Sent { call, id, ok: true };
        let _ = self
            .tx
            .lock()
            .unwrap()
            .send(CoreEvent::Ui(UiEvent::Intercom(done)));
    }
}

/// One utterance as the fake helper and the fake microphone play it.
#[derive(Clone, Debug)]
pub struct Utt {
    /// Where the microphone hears speech, in seconds of the utterance's audio.
    pub speech: Vec<(f32, f32)>,
    /// Partial texts, each sent once the helper got this much audio.
    pub partials: Vec<(f32, &'static str)>,
    /// The result at `E` (None: none), its words sure at `conf`, over the first speech span.
    pub final_text: Option<&'static str>,
    /// The results at the `E`s after the first, each over its own speech span (none left:
    /// `final_text` again).
    pub then: Vec<&'static str>,
    pub conf: f32,
    /// How long the results take.
    pub takes: Duration,
    /// The helper dies once it got this much audio.
    pub lost_at: Option<f32>,
}

impl Utt {
    /// "speech 0.3-1.3 s", then `text` at `E`.
    pub fn says(text: &'static str) -> Utt {
        Utt {
            speech: vec![(0.3, 1.3)],
            partials: Vec::new(),
            final_text: Some(text),
            then: Vec::new(),
            conf: 1.0,
            takes: Duration::ZERO,
            lost_at: None,
        }
    }
    /// Nothing heard at all.
    pub fn silent() -> Utt {
        Utt {
            speech: Vec::new(),
            partials: Vec::new(),
            final_text: Some(""),
            then: Vec::new(),
            conf: 1.0,
            takes: Duration::ZERO,
            lost_at: None,
        }
    }
    /// A sound without words, then `text`, said over `at`.
    pub fn after_a_sound(sound: (f32, f32), text: &'static str, at: (f32, f32)) -> Utt {
        Utt {
            then: vec![text],
            ..Utt::says("").speech(&[sound, at])
        }
    }
    pub fn conf(mut self, c: f32) -> Utt {
        self.conf = c;
        self
    }
    pub fn speech(mut self, spans: &[(f32, f32)]) -> Utt {
        self.speech = spans.to_vec();
        self
    }
    pub fn partials(mut self, p: &[(f32, &'static str)]) -> Utt {
        self.partials = p.to_vec();
        self
    }
    pub fn lost_at(mut self, s: f32) -> Utt {
        self.lost_at = Some(s);
        self
    }
    fn speaking_at(&self, t: f32) -> bool {
        self.speech.iter().any(|(a, b)| t >= *a && t < *b)
    }
}

/// A helper playing [`Utt`]s, one per `S` (the utterances in order; past the end, silence).
pub struct ScriptReflex {
    tx: Mutex<Sender<CoreEvent>>,
    utts: Vec<Utt>,
    state: Mutex<ScriptState>,
    pub sent: Arc<Mutex<Vec<reflex::proto::Request>>>,
    check_hears: &'static str,
}

#[derive(Default)]
struct ScriptState {
    n: usize,
    id: u64,
    samples: usize,
    partials_sent: usize,
    ends: usize,
    lost: bool,
}

impl ScriptReflex {
    fn utt(&self, n: usize) -> Utt {
        self.utts.get(n).cloned().unwrap_or_else(Utt::silent)
    }
}

impl home_companion::reflex::ReflexLink for ScriptReflex {
    fn ready(&self) -> bool {
        !self.state.lock().unwrap().lost
    }
    fn send(&self, r: reflex::proto::Request) -> bool {
        use reflex::proto::Request;
        self.sent.lock().unwrap().push(r.clone());
        let mut st = self.state.lock().unwrap();
        if st.lost {
            return false;
        }
        let emit = |e: CoreEvent| {
            let _ = self.tx.lock().unwrap().send(e);
        };
        match r {
            Request::Start(id) | Request::StartAnswer(id) | Request::StartCancelAnswer(id) => {
                st.id = id;
                st.samples = 0;
                st.partials_sent = 0;
                st.ends = 0;
                st.n += 1;
            }
            Request::Audio(s) => {
                st.samples += s.len();
                let u = self.utt(st.n - 1);
                let at = st.samples as f32 / 16_000.0;
                if u.lost_at.is_some_and(|l| at >= l) {
                    st.lost = true;
                    emit(CoreEvent::Reflex(ReflexEvent::Lost));
                    return false;
                }
                while let Some((p_at, text)) = u.partials.get(st.partials_sent) {
                    if at < *p_at {
                        break;
                    }
                    st.partials_sent += 1;
                    emit(CoreEvent::Reflex(ReflexEvent::Partial {
                        id: st.id,
                        text: text.to_string(),
                        audio_s: at,
                    }));
                }
            }
            Request::End(id) => {
                let u = self.utt(st.n - 1);
                let nth = st.ends;
                st.ends += 1;
                let then = nth.checked_sub(1).and_then(|i| u.then.get(i));
                if let Some(text) = then.copied().or(u.final_text) {
                    let span = then.map_or(0, |_| nth);
                    let (a, b) = u.speech.get(span).copied().unwrap_or((0.0, 0.0));
                    let t: Vec<&str> = text.split_whitespace().collect();
                    let d = (b - a) / t.len().max(1) as f32;
                    let words = t
                        .iter()
                        .enumerate()
                        .map(|(i, w)| reflex::Word {
                            word: w.to_string(),
                            conf: u.conf,
                            start: a + i as f32 * d,
                            end: a + (i + 1) as f32 * d,
                        })
                        .collect();
                    let result = CoreEvent::Reflex(ReflexEvent::Result {
                        id,
                        endpoint: false,
                        text: text.to_string(),
                        words,
                        ms: 3.0,
                    });
                    if u.takes.is_zero() {
                        emit(result);
                    } else {
                        let tx = self.tx.lock().unwrap().clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(u.takes);
                            let _ = tx.send(result);
                        });
                    }
                }
            }
            Request::Verify { id, .. } => {
                let tx = self.tx.lock().unwrap().clone();
                let text = self.check_hears.to_string();
                std::thread::spawn(move || {
                    std::thread::sleep(CHECK_TAKES);
                    let _ = tx.send(CoreEvent::Reflex(ReflexEvent::Verify {
                        id,
                        text,
                        known: true,
                        ms: 3.0,
                    }));
                });
            }
        }
        true
    }
    fn set_language(&self, _: &str) {}
}

/// How long [`ScriptReflex`]'s wake check takes: about 0.5 s of [`pump_mic`]'s audio.
const CHECK_TAKES: Duration = Duration::from_millis(270);

/// A helper that answers `text` (every word sure, covering 0-6 s) to each `E`.
pub struct AnsweringReflex {
    pub tx: Mutex<Sender<CoreEvent>>,
    pub text: &'static str,
}

impl home_companion::reflex::ReflexLink for AnsweringReflex {
    fn ready(&self) -> bool {
        true
    }
    fn send(&self, r: reflex::proto::Request) -> bool {
        if let reflex::proto::Request::End(id) = r {
            let _ = self
                .tx
                .lock()
                .unwrap()
                .send(CoreEvent::Reflex(ReflexEvent::Result {
                    id,
                    endpoint: false,
                    text: self.text.into(),
                    words: vec![reflex::Word {
                        word: self.text.into(),
                        conf: 1.0,
                        start: 0.0,
                        end: 6.0,
                    }],
                    ms: 3.0,
                }));
        }
        true
    }
    fn set_language(&self, _: &str) {}
}

/// A helper that is always ready and records what the body sends.
pub struct FakeReflex(pub Arc<Mutex<Vec<reflex::proto::Request>>>);

impl home_companion::reflex::ReflexLink for FakeReflex {
    fn ready(&self) -> bool {
        true
    }
    fn send(&self, r: reflex::proto::Request) -> bool {
        self.0.lock().unwrap().push(r);
        true
    }
    fn set_language(&self, _: &str) {}
}

/// A 20 ms microphone frame: a tone (`amp` 0.05: speech for the detector) or faint noise.
pub fn frame(index: u64, amp: f32) -> CoreEvent {
    let samples: Vec<i16> = (0..320)
        .map(|i| (((index * 320 + i) as f32 * 0.2).sin() * amp * 32767.0) as i16)
        .collect();
    let level = audio::Level::of(&samples);
    CoreEvent::MicFrame(audio::CaptureFrame {
        samples: samples.into(),
        index,
        level,
        clean: None,
    })
}

/// The reflexes of a test.
pub enum Helper {
    None,
    /// [`AnsweringReflex`] with this text (the real wake thread's silent microphone).
    Answering(&'static str),
    /// [`ScriptReflex`] and the scripted microphone.
    Script(Vec<Utt>),
}

/// A test's setup.
pub struct Setup {
    pub scenario: Scenario,
    pub presses: Vec<Press>,
    pub helper: Helper,
    /// The microphone: the utterances' speech (one per stream session), at twice real time;
    /// false: the real wake thread over the null (silent) microphone.
    pub scripted_mic: Option<Vec<Utt>>,
    pub think_timeout: Option<Duration>,
    /// Conversation mode's window (None: the core's own).
    pub follow_up: Option<Duration>,
    /// How long a conversation listens (None: the core's own).
    pub listen_timeout: Option<Duration>,
    /// AirPlay music plays from the start (its "now playing" sent to the core).
    pub music: bool,
    /// One of the device's own sounds (white noise) comes out of the speaker from the start.
    pub noise: bool,
    /// The wake word is detected once, at the first home view.
    pub wake: bool,
    /// That detection is checked first ([`ScriptReflex`] hears the name): the audio heard
    /// meanwhile is in the utterance, before the listening cue.
    pub checked: bool,
    /// The wake word again, later: after which event of its own (each after the previous), checked
    /// first with [`Setup::checked`].
    pub wakes: Vec<(When, u64)>,
    /// What the wake check hears.
    pub check_hears: &'static str,
    /// Settings → the listening sound.
    pub listen_sound: ListenSound,
    /// An alarm set once for this very minute.
    pub alarm: bool,
    /// An alarm set once for this minute (seconds since the epoch).
    pub alarm_at: Option<i64>,
    /// How long an alarm nobody stops rings (None: the core's own).
    pub alarm_ring: Option<Duration>,
    /// How long the bell of an alarm rises (zero: it does not).
    pub alarm_rise: Duration,
    /// The volume chosen, in percent (None: no volume control).
    pub volume: Option<u8>,
    /// The time the core goes by (None: the real one).
    pub clock: Option<home_companion::clock::Clock>,
    /// The alarms kept in this file (None: in memory).
    pub alarms: Option<std::path::PathBuf>,
    /// The timers kept in this file (None: in memory).
    pub timers: Option<std::path::PathBuf>,
    /// The body's state directory (None: no settings).
    pub state_dir: Option<std::path::PathBuf>,
    /// The setup found that the voice goes only through the brain.
    pub sealed: bool,
    /// The brain said that it holds the device to its room.
    pub held: bool,
    /// The stop word is said once, as soon as it is listened for.
    pub stop_word: bool,
    /// And this long after that, in milliseconds.
    pub stop_word_after: u64,
    /// The brain itself (None: only what it is sent is recorded).
    pub brain: Option<Wire>,
    /// There is a voice: what it says is in [`Run::said`].
    pub voice: bool,
    /// How long each thing it says lasts (None: its audio never comes).
    pub speech: Option<Duration>,
    /// Another device hears the wake word too (None: the setting is off).
    pub other: Option<OtherDevice>,
    /// The device has a radio; how an alarm's station is played (the tests shorten it).
    pub radio: Option<home_companion::radio::player::Opts>,
    /// The station that radio played last.
    pub radio_last: Option<home_companion::radio::Station>,
    /// The way to it never comes up (Home Assistant refuses it).
    pub refused: bool,
}

impl Setup {
    pub fn new(scenario: Scenario, presses: Vec<Press>) -> Setup {
        Setup {
            scenario,
            presses,
            helper: Helper::None,
            scripted_mic: None,
            think_timeout: None,
            follow_up: None,
            listen_timeout: None,
            music: false,
            noise: false,
            wake: false,
            checked: false,
            wakes: Vec::new(),
            check_hears: "okay alfred",
            listen_sound: ListenSound::default(),
            alarm: false,
            alarm_at: None,
            alarm_ring: None,
            alarm_rise: Duration::ZERO,
            volume: None,
            clock: None,
            alarms: None,
            timers: None,
            state_dir: None,
            sealed: false,
            held: false,
            stop_word: false,
            stop_word_after: 0,
            brain: None,
            voice: false,
            speech: None,
            other: None,
            refused: false,
            radio: None,
            radio_last: None,
        }
    }
    /// An alarm set once for this very minute: it rings at the first tick.
    pub fn alarm(mut self) -> Setup {
        self.alarm = true;
        self
    }
    /// The conversation starts from the wake word, not from a button.
    pub fn wake(mut self) -> Setup {
        self.wake = true;
        self
    }
    /// The same, with the wake check.
    pub fn checked_wake(mut self) -> Setup {
        self.checked = true;
        self.wake()
    }
    /// The wake word `wait_ms` after `on`, with the wake check.
    pub fn wake_at(mut self, on: When, wait_ms: u64) -> Setup {
        self.checked = true;
        self.wakes.push((on, wait_ms));
        self
    }
    /// With this listening sound.
    pub fn sound(mut self, s: ListenSound) -> Setup {
        self.listen_sound = s;
        self
    }
    /// The reflexes play `utts`, and the microphone speaks them.
    pub fn utts(mut self, utts: Vec<Utt>) -> Setup {
        self.scripted_mic = Some(utts.clone());
        self.helper = Helper::Script(utts);
        self
    }
    /// No reflexes; the microphone speaks `utts`.
    pub fn mic(mut self, utts: Vec<Utt>) -> Setup {
        self.scripted_mic = Some(utts);
        self.helper = Helper::None;
        self
    }
}

pub struct Run {
    /// What the device told the others that hear the wake word.
    pub near: Vec<NearMsg>,
    /// The highest peak that went to the speaker, 0 to 1 (with a volume, [`Setup::volume`]).
    pub loudest: f32,
    pub record: Record,
    pub summary: Summary,
    pub views: Vec<Phase>,
    pub ui: Vec<UiCommand>,
    pub port: Vec<Value>,
    /// Each brain request's time, in seconds since just before the fake Home Assistant
    /// started (its own clock starts a little later: an instant of the fake's `sent` is never
    /// later than the same instant here).
    pub port_at: Vec<(f64, Value)>,
    /// What the voice was asked to say ([`Setup::voice`]).
    pub said: Vec<String>,
}

impl Run {
    /// The brain's requests with this `cmd`.
    pub fn port(&self, cmd: &str) -> Vec<Value> {
        self.port
            .iter()
            .filter(|r| r["cmd"] == cmd)
            .cloned()
            .collect()
    }
    /// When each brain request with this `cmd` came (see [`Run::port_at`]).
    pub fn port_times(&self, cmd: &str) -> Vec<f64> {
        self.port_at
            .iter()
            .filter(|r| r.1["cmd"] == cmd)
            .map(|r| r.0)
            .collect()
    }
    /// When the fake Home Assistant sent its messages of this type, on its clock.
    pub fn sent_times(&self, kind: &str) -> Vec<f64> {
        self.record
            .sent
            .iter()
            .filter(|s| s.1 == kind)
            .map(|s| s.0)
            .collect()
    }
    pub fn outcomes(&self) -> Vec<(String, String)> {
        outcomes(&self.summary)
    }
    pub fn cues(&self, name: &str) -> usize {
        self.summary.cues.iter().filter(|c| **c == name).count()
    }
    /// Messages the satellite sent, by type.
    pub fn received(&self, kind: &str) -> usize {
        self.record.received.iter().filter(|r| r.1 == kind).count()
    }
    pub fn answers(&self) -> Vec<String> {
        self.ui
            .iter()
            .filter_map(|c| match c {
                UiCommand::Answer(a) if !a.is_empty() => Some(a.clone()),
                _ => None,
            })
            .collect()
    }
}

pub fn outcomes(s: &Summary) -> Vec<(String, String)> {
    s.conversations
        .iter()
        .map(|c| (c.trigger.to_string(), c.outcome.clone()))
        .collect()
}

/// The core with the real wake thread (silent microphone), the fake Home Assistant and, if
/// `reflex`, a helper that answers this text at the end of every utterance.
pub fn run_with(scenario: Scenario, presses: &[Press], reflex: Option<&'static str>) -> Run {
    let mut s = Setup::new(scenario, presses.to_vec());
    if let Some(t) = reflex {
        s.helper = Helper::Answering(t);
    }
    run_setup(s)
}

pub fn run(scenario: Scenario, presses: &[Press]) -> Run {
    run_with(scenario, presses, None)
}

pub fn run_setup(setup: Setup) -> Run {
    let model = wakeword::Model::load(
        &character::repo_characters().join("alfred/wakeword/okay_alfred.json"),
    )
    .unwrap();
    let cfg = home_companion::config::Config::default();
    let info = home_companion::satellite_info(&cfg, &model);

    let (core_tx, core_rx) = mpsc::channel::<CoreEvent>();
    let (ui_tx, ui_rx) = mpsc::channel();
    let mic = Arc::new(MicControl::default());
    let checked = setup.checked.then(|| mic.clone());
    let tx = core_tx.clone();
    let acfg = audio::AudioConfig {
        backend: audio::Backend::Null,
        realtime: false,
        ..Default::default()
    };
    let audio = audio::Audio::start(
        &acfg,
        Box::new(move |e| {
            let _ = tx.send(CoreEvent::Audio(e));
        }),
    )
    .unwrap();
    let player = audio.player();
    let sounds = setup.noise.then(|| {
        use home_companion::sounds::{Command, Sounds, SoundsCfg};
        let (cfg, none) = (SoundsCfg::default(), std::path::Path::new(""));
        let s = Sounds::start(&cfg, none, audio.player(), None, |_| {});
        s.command(Command::On("white-noise".into()));
        s
    });
    let volume_player = player.clone();
    let loudest_player = player.clone();
    let frames = audio.subscribe(16);
    let pump_stop = Arc::new(AtomicBool::new(false));
    let (wake_thread, pump) = match setup.scripted_mic.clone() {
        None => (
            Some(
                home_companion::wake_thread::spawn(
                    frames,
                    None,
                    Vec::new(),
                    mic.clone(),
                    core_tx.clone(),
                    Arc::new(Mutex::new(None)),
                )
                .unwrap(),
            ),
            None,
        ),
        Some(utts) => {
            drop(frames);
            let (mic, tx, stop) = (mic.clone(), core_tx.clone(), pump_stop.clone());
            (
                None,
                Some(std::thread::spawn(move || pump_mic(&mic, &tx, &stop, utts))),
            )
        }
    };
    let tx = core_tx.clone();
    let server = wyoming::Server::start(
        wyoming::ServerConfig {
            bind: "127.0.0.1:0".parse().unwrap(),
            allowed: vec![wyoming::Net::parse("127.0.0.1").unwrap()],
            info,
            ping_interval: Some(Duration::from_secs(2)),
            ..Default::default()
        },
        Box::new(move |e| {
            let _ = tx.send(CoreEvent::Server(e));
        }),
    )
    .unwrap();
    let addr = server.local_addr();
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let link: Option<Box<dyn home_companion::reflex::ReflexLink>> = match setup.helper {
        Helper::None => None,
        Helper::Answering(text) => Some(Box::new(AnsweringReflex {
            tx: Mutex::new(core_tx.clone()),
            text,
        })),
        Helper::Script(utts) => Some(Box::new(ScriptReflex {
            tx: Mutex::new(core_tx.clone()),
            utts,
            state: Mutex::new(ScriptState::default()),
            sent: Arc::new(Mutex::new(Vec::new())),
            check_hears: setup.check_hears,
        })),
    };
    let reflexes = link.map(|link| {
        home_companion::reflex::Reflexes::new(
            link,
            &home_companion::config::ReflexesCfg::default(),
            repo.join("characters/alfred/grammar"),
            "it",
        )
    });
    let tx = Arc::new(Mutex::new(core_tx.clone()));
    let said = FakeVoice(Default::default(), setup.speech.map(|long| (tx, long)));
    let brain = FakeBrain::default();
    if let Some(wire) = setup.brain {
        let _ = brain.1.set(wire(core_tx.clone()));
    }
    let clock = setup.clock.unwrap_or_default();
    let mut alarms = match &setup.alarms {
        Some(path) => home_companion::alarms::Alarms::load(path),
        None => home_companion::alarms::Alarms::in_memory(),
    };
    if setup.alarm {
        // Not in a minute's last seconds: the core must see the same one.
        let left = 60 - now_ms() / 1000 % 60;
        if left <= 5 {
            std::thread::sleep(Duration::from_secs(left));
        }
        let now = home_companion::alarms::Now::local();
        alarms.add(now.hour as u8, now.minute as u8, 0);
    }
    if let Some(t) = setup.alarm_at {
        let at = home_companion::alarms::Now::at(t);
        alarms.add(at.hour as u8, at.minute as u8, 0);
    }
    let presence = home_companion::ha::presence::Presence::default();
    presence.set_sealed(setup.sealed);
    presence.set_held(setup.held);
    if setup.stop_word {
        let (mic, tx, stop) = (mic.clone(), core_tx.clone(), pump_stop.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                if mic.stop_listening() {
                    std::thread::sleep(Duration::from_millis(setup.stop_word_after));
                    let _ = tx.send(CoreEvent::StopWord(wakeword::Detection {
                        name: "stop_alfred".into(),
                        probability: 0.98,
                        at_samples: 32_000,
                        at: Duration::from_secs(2),
                    }));
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
    }
    let device = setup.other.map(|says| match setup.refused {
        true => FakeDevice::out_of_reach(&core_tx, says),
        false => FakeDevice::new(&core_tx, says),
    });
    let radio_settings = setup.radio_last.as_ref().map(|last| {
        let dir = std::env::temp_dir().join(format!(
            "hc-radio-last-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let s = home_companion::settings::Settings::in_dir(&dir);
        s.save_radio_favourites(std::slice::from_ref(last));
        s
    });
    let radio = setup.radio.as_ref().map(|opts| {
        home_companion::radio::Radio::with_parts(
            &Default::default(),
            player.clone(),
            radio_settings,
            opts.clone(),
            home_companion::feeds::http::Curl::with_program("false"),
            |_| {},
        )
    });
    let deps = Deps {
        presence,
        sender: server.sender(),
        player,
        recorder: None,
        ui: ui_tx,
        mic,
        audio: Some(audio),
        server: Some(server),
        timers: match &setup.timers {
            Some(path) => {
                let limit = cfg.timers.overdue_limit_seconds;
                Timers::load(path, limit, clock.now()).0
            }
            None => Timers::in_memory(),
        },
        alarms,
        settings: (setup.state_dir.as_deref()).map(home_companion::settings::Settings::in_dir),
        volume: setup.volume.map(|p| {
            let curve = home_companion::volume::Curve {
                min_amp: 47,
                max_amp: 85,
                step: 5,
            };
            let out = home_companion::volume::Output::Memory(0);
            home_companion::volume::Volume::with_output(curve, out, Some(p))
                .mixed_by(&volume_player)
        }),
        wake_stats: Arc::new(Mutex::new(None)),
        stop_flag: None,
        reflexes,
        music: None,
        sendspin: None,
        sendspin_start: None,
        radio,
        sounds,
        voice: setup
            .voice
            .then(|| Box::new(said.clone()) as Box<dyn home_companion::voice::VoiceLink>),
        brain: Some(Box::new(brain.clone())),
        intercom: Some(Box::new(FakeRooms {
            brain: brain.clone(),
            tx: Mutex::new(core_tx.clone()),
        })),
        nearest: device.clone().map(|d| Box::new(d) as _),
    };
    let mut core_cfg = CoreConfig {
        clock,
        locales_dir: repo.join("locales"),
        language: "it".into(),
        bell_repeats: 2,
        bell_gap: Duration::from_millis(200),
        alarm_rise: setup.alarm_rise,
        ..Default::default()
    };
    if let Some(opts) = setup.radio {
        // The tests' own times, unless they are the device's.
        if opts.connect_deadline < core_cfg.alarm_radio.connect_deadline {
            core_cfg.alarm_silence = Duration::from_secs(2);
        }
        core_cfg.alarm_radio = opts;
    }
    if let Some(t) = setup.think_timeout {
        core_cfg.think_timeout = t;
    }
    if let Some(window) = setup.follow_up {
        core_cfg.follow_up_window = window;
    }
    if let Some(t) = setup.alarm_ring {
        core_cfg.alarm_ring = t;
    }
    if let Some(t) = setup.listen_timeout {
        core_cfg.listen_timeout = t;
    }
    if setup.checked {
        core_cfg.wake_check = Some(home_companion::core::WakeCheckCfg {
            phrase: "okay alfred".into(),
            timeout: Duration::from_secs(3),
            retry: Duration::from_secs(8),
        });
    }
    let sound = UiEvent::ListenSound(setup.listen_sound);
    core_tx.send(CoreEvent::Ui(sound)).unwrap();
    let loudest = setup.volume.map(|_| {
        let (speaker, stop) = (loudest_player, pump_stop.clone());
        std::thread::spawn(move || {
            let mut top = 0f32;
            while !stop.load(Ordering::SeqCst) {
                top = top.max(speaker.output_level().peak);
                std::thread::sleep(Duration::from_millis(10));
            }
            top
        })
    });
    let core = std::thread::spawn(move || Core::new(core_cfg, deps).run(core_rx));
    if setup.music {
        let now = home_companion::airplay::NowPlaying {
            kind: home_companion::airplay::MusicSource::AirPlay,
            title: "Song".into(),
            artist: "Band".into(),
            album: String::new(),
            source: "Phone".into(),
            playing: true,
            ..Default::default()
        };
        core_tx
            .send(CoreEvent::Music(home_companion::airplay::MusicEvent::Now(
                now,
            )))
            .unwrap();
    }
    let scenario = setup.scenario;
    let t0 = Instant::now();
    let ha = std::thread::spawn(move || fake_ha::run(addr, &scenario).unwrap());
    let mut wakes = VecDeque::from(setup.wakes);
    if setup.wake {
        wakes.push_front((When::View(Phase::Home), 100));
    }
    let wakes = (wakes, checked);
    let mut ui = drive(&ui_rx, &core_tx, &setup.presses, wakes, &ha, &brain);
    let record = ha.join().unwrap();
    // Let the last events settle (a bell ending, a phase change).
    std::thread::sleep(Duration::from_millis(300));
    core_tx.send(CoreEvent::Quit).unwrap();
    let summary = core.join().unwrap();
    pump_stop.store(true, Ordering::SeqCst);
    if let Some(w) = wake_thread {
        w.join().unwrap();
    }
    if let Some(p) = pump {
        p.join().unwrap();
    }
    let loudest = loudest.map_or(0.0, |t| t.join().unwrap());
    ui.extend(ui_rx.try_iter());
    let views = ui
        .iter()
        .filter_map(|c| match c {
            UiCommand::View(p) => Some(*p),
            _ => None,
        })
        .collect();
    Run {
        near: device.map_or(Vec::new(), |d| d.sent.lock().unwrap().clone()),
        loudest,
        record,
        summary,
        views,
        ui,
        port: brain.all(),
        port_at: brain
            .timed()
            .into_iter()
            .map(|(at, r)| (at.saturating_duration_since(t0).as_secs_f64(), r))
            .collect(),
        said: said.0.lock().unwrap().clone(),
    }
}

/// The scripted microphone: while the core streams, one 20 ms frame every 10 ms (twice real
/// time), speech where the session's utterance has it; each stream session is the next
/// utterance.
fn pump_mic(mic: &MicControl, tx: &Sender<CoreEvent>, stop: &AtomicBool, utts: Vec<Utt>) {
    let mut utts: VecDeque<Utt> = utts.into();
    let mut current: Option<Utt> = None;
    let (mut index, mut n) = (0u64, 0u64);
    while !stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(10));
        if mic.mode() != MicMode::Stream {
            current = None;
            continue;
        }
        let u = current.get_or_insert_with(|| {
            n = 0;
            utts.pop_front().unwrap_or_else(Utt::silent)
        });
        let t = n as f32 * 0.02;
        let amp = if u.speaking_at(t) { 0.05 } else { 0.0005 };
        if tx.send(frame(index, amp)).is_err() {
            return;
        }
        index += 1;
        n += 1;
    }
}

/// The wake thread's detection, with the `audio` before it (none: no wake check).
fn wake_word(audio: Vec<i16>) -> CoreEvent {
    CoreEvent::WakeWord(
        wakeword::Detection {
            name: "okay_alfred".into(),
            probability: 0.98,
            at_samples: 32_000,
            at: Duration::from_secs(2),
        },
        audio,
        None,
    )
}

/// Watches the screen commands and injects the events; returns every command seen. `wakes`: when
/// the wake word is heard, checked if with the microphone (which streams from then on, as the wake
/// thread has it).
fn drive(
    ui: &Receiver<UiCommand>,
    core: &Sender<CoreEvent>,
    presses: &[Press],
    (mut wakes, checked): (VecDeque<(When, u64)>, Option<Arc<MicControl>>),
    ha: &std::thread::JoinHandle<Record>,
    brain: &FakeBrain,
) -> Vec<UiCommand> {
    let mut seen = Vec::new();
    let mut next = 0;
    let (mut since, mut woken) = (Instant::now(), Instant::now());
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline && !ha.is_finished() {
        let got = ui.recv_timeout(Duration::from_millis(10)).ok();
        if let Some(c) = &got {
            seen.push(c.clone());
        }
        let due = |on: When, since: Instant| match on {
            When::View(phase) => got == Some(UiCommand::View(phase)),
            When::Ms(ms) => since.elapsed() >= Duration::from_millis(ms),
            When::Port(cmd, n) => brain.count(cmd) >= n,
        };
        if let Some((_, wait)) = wakes.front().copied().filter(|w| due(w.0, woken)) {
            wakes.pop_front();
            std::thread::sleep(Duration::from_millis(wait));
            let audio = checked.as_ref().map_or(0, |_| 16_000);
            if let Some(mic) = &checked {
                mic.set(MicMode::Stream);
            }
            core.send(wake_word(vec![0; audio])).unwrap();
            woken = Instant::now();
        }
        let Some(p) = presses.get(next) else {
            continue;
        };
        if due(p.on, since) {
            std::thread::sleep(p.wait);
            core.send(CoreEvent::Ui((p.event)())).unwrap();
            next += 1;
            since = Instant::now();
        }
    }
    assert_eq!(
        next,
        presses.len(),
        "not every event was injected; seen {:?}",
        seen.iter()
            .filter(|c| matches!(c, UiCommand::View(_)))
            .collect::<Vec<_>>()
    );
    assert!(
        wakes.is_empty(),
        "the wake word was not injected: {wakes:?} left"
    );
    seen
}
