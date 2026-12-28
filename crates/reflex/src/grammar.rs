// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! A character's reflex grammar (`grammar/<lang>.toml`), expanded to its phrases, and the
//! acceptance rule of design section 5: a Vosk result fires a reflex only when the whole text is
//! exactly one phrase of the grammar and every word's confidence reaches the threshold.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::slots;

/// What a reflex does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Command {
    /// "Che ore sono?"
    Time,
    /// A local timer of this many seconds, named after one of the grammar's `timer_names`
    /// ("timer pasta dieci minuti": "Pasta").
    TimerStart {
        seconds: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Cancel the timers (None) or the one with this name.
    TimerCancel {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// How long until the next timer rings (None) or the one with this name.
    TimerLeft {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Every running timer with its time left ("che timer ho?").
    TimerList,
    /// A one-time alarm at this time of day.
    AlarmSet {
        hour: u8,
        minute: u8,
    },
    /// Cancel the next alarm.
    AlarmCancel,
    VolumeUp,
    VolumeDown,
    VolumeSet {
        percent: u8,
    },
    /// Nothing to do: the conversation ends quietly ("silenzio", "lascia stare").
    Silence,
    /// "Sì": the answer to an open Yes/No question (only then: else it is Home Assistant's).
    Yes,
    /// "No": the answer to an open Yes/No question; outside one it ends the conversation
    /// quietly like Silence.
    No,
    /// The music playing through AirPlay: the sender pauses, plays, changes track.
    MusicPause,
    MusicPlay,
    MusicNext,
    MusicPrevious,
    /// The character's last spoken answer again ("ripeti", "cosa hai detto?").
    Repeat,
    /// The intercom: answer the call that rings or the last message ("rispondi").
    IntercomReply,
    /// The intercom: close the call ("chiudi la chiamata").
    IntercomHangUp,
    /// The backlight off until a touch, a key or a wake word.
    ScreenOff,
    /// A photo: the camera page with its countdown ("fammi una foto").
    TakePhoto,
    /// Do not disturb for this long; None: the default (the body decides by the hour).
    DoNotDisturb {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seconds: Option<u64>,
    },
    /// Do not disturb until the morning (07:00).
    DoNotDisturbMorning,
    DoNotDisturbOff,
    /// The screen off and do not disturb until the morning.
    GoodNight,
    /// The internet radio on: the station current, else the last one played, else the first
    /// favourite ("radio", "metti la radio"); nothing changes when it already plays.
    RadioOn,
    /// The next favourite station ("cambia stazione").
    RadioNext,
    /// The radio off ("spegni la radio"); AirPlay's music is left alone.
    RadioOff,
    /// One background sound on, by its key ("metti la pioggia": `rain`); the others stay.
    SoundOn {
        sound: String,
    },
    /// One background sound off ("togli la pioggia").
    SoundOff {
        sound: String,
    },
    /// Every background sound off ("spegni i suoni").
    SoundsOff,
    /// The background sounds' sleep timer, minutes from now (one of [`SLEEP_MINUTES`]).
    SoundsTimer {
        minutes: u32,
    },
}

pub use crate::slots::SLEEP_MINUTES;

/// One word of a Vosk result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub word: String,
    pub conf: f32,
    #[serde(default)]
    pub start: f32,
    #[serde(default)]
    pub end: f32,
}

/// The rule's verdict on a result.
#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    Accept(Command),
    /// Not a reflex: the utterance goes to the brain. The reason is for the logs.
    Reject(&'static str),
    /// Nothing was said.
    Empty,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: u32,
    language: String,
    commands: BTreeMap<String, Vec<String>>,
    /// Timer names: the label shown on the screen → its spoken forms, by the key a template
    /// names (`{name:the}` → `the = "la pasta"`).
    #[serde(default)]
    timer_names: BTreeMap<String, BTreeMap<String, String>>,
    /// Background sounds: the sound's key → its spoken forms by the key a template names
    /// (`{sound:the}` → `the = ["la pioggia"]`); a form may be one phrase or a list (synonyms).
    #[serde(default)]
    sound_names: BTreeMap<String, BTreeMap<String, Forms>>,
}

/// One spoken form, or several that mean the same.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Forms {
    One(String),
    Many(Vec<String>),
}

impl Forms {
    fn list(&self) -> Vec<String> {
        match self {
            Forms::One(s) => vec![s.clone()],
            Forms::Many(v) => v.clone(),
        }
    }
}

/// What the slots of one expanded phrase are worth.
#[derive(Debug, Clone, Default, PartialEq)]
struct Bound {
    duration: Option<u64>,
    time: Option<(u8, u8)>,
    percent: Option<u8>,
    name: Option<String>,
    sound: Option<String>,
}

/// Phrases with what their slots are worth.
type Phrases = Vec<(String, Bound)>;

/// The values of a `{<slot>:<key>}` of a table (timer names, sounds): every label with the form
/// `key`, each of its phrases.
fn table_values<'a>(
    t: &str,
    slot: &str,
    what: &str,
    table: impl Iterator<Item = (&'a String, Option<Vec<String>>)>,
    bind: impl Fn(&str) -> Bound,
) -> Result<Option<(String, Phrases)>, String> {
    let open = format!("{{{slot}:");
    let Some(i) = t.find(&open) else {
        return Ok(None);
    };
    let key = &t[i + open.len()..];
    let key = &key[..key
        .find('}')
        .ok_or_else(|| format!("{t:?}: unclosed {open}"))?];
    let values: Vec<(String, Bound)> = table
        .flat_map(|(label, forms)| {
            forms
                .into_iter()
                .flatten()
                .map(|f| (f, bind(label)))
                .collect::<Vec<_>>()
        })
        .collect();
    let whole = format!("{open}{key}}}");
    if values.is_empty() {
        return Err(format!("{t:?}: no {what} has the form {key:?}"));
    }
    Ok(Some((whole, values)))
}

/// The key a template's `{<slot>:<key>}` names ("" when there is none).
fn table_key<'a>(t: &'a str, slot: &str) -> &'a str {
    let open = format!("{{{slot}:");
    t.find(&open)
        .map(|i| &t[i + open.len()..])
        .and_then(|k| k.find('}').map(|j| &k[..j]))
        .unwrap_or("")
}

/// A template with every slot replaced by each of its spoken forms. Slots: `{duration}`,
/// `{whole_duration}`, `{sleep}` (the durations of [`SLEEP_MINUTES`]), `{time}`, `{percent}`,
/// `{name:<key>}` (the timer names that have that form; one name per template),
/// `{sound:<key>}` (the background sounds that have that form; one per template).
fn expand(
    t: &str,
    slots: &slots::Slots,
    names: &BTreeMap<String, BTreeMap<String, String>>,
    sounds: &BTreeMap<String, BTreeMap<String, Forms>>,
) -> Result<Vec<(String, Bound)>, String> {
    let mut out = vec![(t.to_string(), Bound::default())];
    let mut cross = |slot: &str, values: Vec<(String, Bound)>| {
        if !t.contains(slot) {
            return;
        }
        out = out
            .iter()
            .flat_map(|(p, b)| {
                values.iter().map(move |(s, v)| {
                    let mut b = b.clone();
                    b.duration = v.duration.or(b.duration);
                    b.time = v.time.or(b.time);
                    b.percent = v.percent.or(b.percent);
                    b.name = v.name.clone().or(b.name);
                    b.sound = v.sound.clone().or(b.sound);
                    (p.replace(slot, s), b)
                })
            })
            .collect();
    };
    let bind = |d: Option<u64>, t: Option<(u8, u8)>, p: Option<u8>| Bound {
        duration: d,
        time: t,
        percent: p,
        name: None,
        sound: None,
    };
    let durations = ["{duration}", "{whole_duration}", "{sleep}"];
    if durations.iter().filter(|d| t.contains(**d)).count() > 1 {
        return Err(format!("{t:?}: two durations"));
    }
    cross(
        "{duration}",
        slots
            .durations
            .iter()
            .map(|(s, v)| (s.clone(), bind(Some(*v), None, None)))
            .collect(),
    );
    cross(
        "{whole_duration}",
        slots
            .whole_durations
            .iter()
            .map(|(s, v)| (s.clone(), bind(Some(*v), None, None)))
            .collect(),
    );
    cross(
        "{sleep}",
        slots
            .sleep
            .iter()
            .map(|(s, v)| (s.clone(), bind(Some(*v), None, None)))
            .collect(),
    );
    cross(
        "{time}",
        slots
            .times
            .iter()
            .map(|(s, v)| (s.clone(), bind(None, Some(*v), None)))
            .collect(),
    );
    cross(
        "{percent}",
        slots
            .percents
            .iter()
            .map(|(s, v)| (s.clone(), bind(None, None, Some(*v))))
            .collect(),
    );
    let key = table_key(t, "name");
    if let Some((slot, values)) = table_values(
        t,
        "name",
        "timer name",
        names
            .iter()
            .map(|(l, f)| (l, f.get(key).map(|s| vec![s.clone()]))),
        |l| Bound {
            name: Some(l.to_string()),
            ..Bound::default()
        },
    )? {
        cross(&slot, values);
    }
    let key = table_key(t, "sound");
    if let Some((slot, values)) = table_values(
        t,
        "sound",
        "sound",
        sounds.iter().map(|(l, f)| (l, f.get(key).map(Forms::list))),
        |l| Bound {
            sound: Some(l.to_string()),
            ..Bound::default()
        },
    )? {
        cross(&slot, values);
    }
    if let Some((p, _)) = out.iter().find(|(p, _)| p.contains('{')) {
        return Err(format!("{t:?}: unknown slot in {p:?}"));
    }
    Ok(out)
}

/// The command a phrase of `name` means, from its slots; an error for a slot the command does
/// not take or a slot it needs and has not.
fn command(name: &str, b: Bound) -> Result<Command, String> {
    let named = |b: &Bound| {
        b.duration.is_none() && b.time.is_none() && b.percent.is_none() && b.sound.is_none()
    };
    let only_sound = |b: &Bound| match b {
        Bound {
            sound: Some(s),
            duration: None,
            time: None,
            percent: None,
            name: None,
        } => Ok(s.clone()),
        _ => Err("needs a {sound:...} and nothing else".to_string()),
    };
    let plain = |b: &Bound, c: Command| {
        if *b == Bound::default() {
            Ok(c)
        } else {
            Err("takes no slot".to_string())
        }
    };
    Ok(match name {
        "time" => plain(&b, Command::Time)?,
        "timer_list" => plain(&b, Command::TimerList)?,
        "alarm_cancel" => plain(&b, Command::AlarmCancel)?,
        "volume_up" => plain(&b, Command::VolumeUp)?,
        "volume_down" => plain(&b, Command::VolumeDown)?,
        "volume_max" => plain(&b, Command::VolumeSet { percent: 100 })?,
        "volume_min" => plain(&b, Command::VolumeSet { percent: 5 })?,
        "silence" => plain(&b, Command::Silence)?,
        "yes" => plain(&b, Command::Yes)?,
        "no" => plain(&b, Command::No)?,
        "music_pause" => plain(&b, Command::MusicPause)?,
        "music_play" => plain(&b, Command::MusicPlay)?,
        "music_next" => plain(&b, Command::MusicNext)?,
        "music_previous" => plain(&b, Command::MusicPrevious)?,
        "repeat" => plain(&b, Command::Repeat)?,
        "intercom_reply" => plain(&b, Command::IntercomReply)?,
        "intercom_hang_up" => plain(&b, Command::IntercomHangUp)?,
        "screen_off" => plain(&b, Command::ScreenOff)?,
        "take_photo" => plain(&b, Command::TakePhoto)?,
        "dnd_morning" => plain(&b, Command::DoNotDisturbMorning)?,
        "dnd_off" => plain(&b, Command::DoNotDisturbOff)?,
        "good_night" => plain(&b, Command::GoodNight)?,
        "radio_on" => plain(&b, Command::RadioOn)?,
        "radio_next" => plain(&b, Command::RadioNext)?,
        "radio_off" => plain(&b, Command::RadioOff)?,
        "sound_on" => Command::SoundOn {
            sound: only_sound(&b)?,
        },
        "sound_off" => Command::SoundOff {
            sound: only_sound(&b)?,
        },
        "sounds_off" => plain(&b, Command::SoundsOff)?,
        "sounds_timer" => match b {
            Bound {
                duration: Some(d),
                time: None,
                percent: None,
                name: None,
                sound: None,
            } if d % 60 == 0 && SLEEP_MINUTES.contains(&((d / 60) as u32)) => {
                Command::SoundsTimer {
                    minutes: (d / 60) as u32,
                }
            }
            _ => return Err("needs a {sleep} only".into()),
        },
        "timer_cancel" if named(&b) => Command::TimerCancel { name: b.name },
        "timer_left" if named(&b) => Command::TimerLeft { name: b.name },
        "timer_start" => match b {
            Bound {
                duration: Some(seconds),
                time: None,
                percent: None,
                name,
                sound: None,
            } => Command::TimerStart { seconds, name },
            _ => return Err("needs a {duration} and nothing else but a name".into()),
        },
        "dnd_on" => match b {
            Bound {
                duration,
                time: None,
                percent: None,
                name: None,
                sound: None,
            } => Command::DoNotDisturb { seconds: duration },
            _ => return Err("takes a {whole_duration} only".into()),
        },
        "alarm_set" => match b {
            Bound {
                time: Some((hour, minute)),
                duration: None,
                percent: None,
                name: None,
                sound: None,
            } => Command::AlarmSet { hour, minute },
            _ => return Err("needs a {time} only".into()),
        },
        "volume_set" => match b {
            Bound {
                percent: Some(percent),
                duration: None,
                time: None,
                name: None,
                sound: None,
            } => Command::VolumeSet { percent },
            _ => return Err("needs a {percent} only".into()),
        },
        "timer_cancel" | "timer_left" => return Err("takes a {name:...} only".into()),
        other => return Err(format!("unknown command {other:?}")),
    })
}

/// A language's reflexes: phrase → command.
#[derive(Debug, Clone)]
pub struct Grammar {
    pub language: String,
    pub(crate) phrases: BTreeMap<String, Command>,
    cancel: CancelAnswers,
}

/// The answers to the question before something is cancelled ("Tolgo la tapparella, domani alle
/// 7:00?"), besides those of any question: there "annulla" is a yes.
const CANCEL_YES: &str = "cancel_yes";
const CANCEL_NO: &str = "cancel_no";
/// How the words for cancelling begin.
const CANCEL_WORDS: &str = "cancel_words";

/// What the reflexes need for that question. They decide only the answers without a word for
/// cancelling: of "annulla l'altra" Vosk may hear "annulla" alone, and it is no yes. The others are
/// for Home Assistant, whose transcript is judged whole ([`answer_words`]).
#[derive(Debug, Clone)]
struct CancelAnswers {
    /// The answers the reflexes decide: the yes of any question, every no.
    reflex: AnswerWords,
    /// Every answer as the grammar writes it (Vosk knows no other spelling), also those not
    /// decided here: without its word "toglila" comes out as "tienila", and "annulla" as nothing.
    phrases: Vec<String>,
    /// The yes of this question alone, in a transcript.
    yes: Vec<String>,
    /// How the words for cancelling begin.
    words: Vec<String>,
}

impl CancelAnswers {
    fn of(f: &File) -> CancelAnswers {
        let words = f.list(CANCEL_WORDS);
        let AnswerWords { mut yes, mut no } = f.answers();
        no.extend(f.list(CANCEL_NO));
        for list in [&mut yes, &mut no] {
            list.retain(|p| !names_any(p, &words));
        }
        CancelAnswers {
            reflex: AnswerWords { yes, no },
            phrases: ["yes", "no", CANCEL_YES, CANCEL_NO]
                .iter()
                .filter_map(|k| f.commands.get(*k))
                .flatten()
                .map(|p| normalize(p))
                .collect(),
            yes: f.list(CANCEL_YES),
            words,
        }
    }
}

/// A word of `text` begins as one of `words` (folded).
fn names_any(text: &str, words: &[String]) -> bool {
    fold(text)
        .split(' ')
        .any(|w| words.iter().any(|k| w.starts_with(k.as_str())))
}

impl Grammar {
    pub fn load(path: &Path) -> Result<Grammar, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Grammar::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn parse(text: &str) -> Result<Grammar, String> {
        let f: File = toml::from_str(text).map_err(|e| e.to_string())?;
        if f.format != 1 {
            return Err(format!("format {} (expected 1)", f.format));
        }
        let slots = slots::for_language(&f.language)
            .ok_or_else(|| format!("no reflex vocabulary for language {:?}", f.language))?;
        let mut phrases: BTreeMap<String, Command> = BTreeMap::new();
        for (name, templates) in &f.commands {
            if [CANCEL_YES, CANCEL_NO, CANCEL_WORDS].contains(&name.as_str()) {
                continue;
            }
            for t in templates {
                for (p, b) in expand(t, &slots, &f.timer_names, &f.sound_names)
                    .map_err(|e| format!("{name}: {e}"))?
                {
                    let c = command(name, b).map_err(|e| format!("{name}: {t:?} {e}"))?;
                    let p = normalize(&p);
                    match phrases.get(&p) {
                        Some(old) if *old != c => {
                            return Err(format!("{p:?} means both {old:?} and {c:?}"));
                        }
                        Some(_) => {}
                        None => {
                            phrases.insert(p, c);
                        }
                    }
                }
            }
        }
        if phrases.is_empty() {
            return Err("no phrases".into());
        }
        Ok(Grammar {
            cancel: CancelAnswers::of(&f),
            language: f.language,
            phrases,
        })
    }

    pub fn len(&self) -> usize {
        self.phrases.len()
    }

    pub fn is_empty(&self) -> bool {
        self.phrases.is_empty()
    }

    /// The command of a phrase exactly as Vosk writes it.
    pub fn command(&self, text: &str) -> Option<Command> {
        self.phrases.get(text).cloned()
    }

    pub fn phrases(&self) -> impl Iterator<Item = &str> {
        self.phrases.keys().map(String::as_str)
    }

    /// Vosk's closed grammar: every phrase plus "[unk]" (what does not fit goes there instead of
    /// being forced into the nearest phrase).
    pub fn vosk_json(&self) -> String {
        let mut list: Vec<&str> = self.phrases().collect();
        list.push("[unk]");
        serde_json::to_string(&list).unwrap_or_else(|_| "[]".into())
    }

    /// The rule: the whole text is one phrase, no `[unk]`, every word at least `threshold`.
    /// The answers to a Yes/No question: the phrases of the `yes` and `no` commands.
    fn answer_phrases(&self) -> impl Iterator<Item = (&str, &Command)> {
        self.phrases
            .iter()
            .filter(|(_, c)| matches!(c, Command::Yes | Command::No))
            .map(|(p, c)| (p.as_str(), c))
    }

    /// Vosk's grammar while a Yes/No question waits for its answer: only the answers plus
    /// "[unk]". Against the whole grammar (thousands of phrases) a short "no" often comes out as
    /// nothing at all; against these few it is heard (device trial 13/11). `cancels`: the question
    /// before something is cancelled, which has answers of its own.
    pub fn answer_vosk_json(&self, cancels: bool) -> String {
        let mut list: Vec<&str> = match cancels {
            true => self.cancel.phrases.iter().map(String::as_str).collect(),
            false => self.answer_phrases().map(|(p, _)| p).collect(),
        };
        list.push("[unk]");
        serde_json::to_string(&list).unwrap_or_else(|_| "[]".into())
    }

    /// An answer heard while a question waits: one answer phrase, possibly said more than once
    /// ("no no", "sì sì"); anything else (other words, "[unk]", "no sì") is not an answer. When
    /// the question `cancels` something, also several that mean the same ("no, tienila"), and none
    /// with a word for cancelling.
    pub fn answer_of(&self, text: &str, cancels: bool) -> Option<Command> {
        if cancels {
            let yes = self.cancel.reflex.classify(text)?;
            return Some(if yes { Command::Yes } else { Command::No });
        }
        let words: Vec<&str> = text.split_whitespace().collect();
        if words.is_empty() || words.contains(&"[unk]") {
            return None;
        }
        self.answer_phrases().find_map(|(p, c)| {
            let n = p.split_whitespace().count();
            (words.len() % n == 0 && words.chunks(n).all(|ch| ch.join(" ") == p)).then(|| c.clone())
        })
    }

    /// `text` has a word for cancelling ("annulla"): to the question before something is
    /// cancelled it is for Home Assistant.
    pub fn names_cancel(&self, text: &str) -> bool {
        names_any(text, &self.cancel.words)
    }

    /// [`plain_yes`]; when the question `cancels` something, also its own words for it
    /// ("annulla", "sì, toglila"), but not only an "ok".
    pub fn clear_yes(&self, sentence: &str, cancels: bool) -> bool {
        if !cancels {
            return plain_yes(sentence);
        }
        let s = fold(sentence);
        let mut yes = self.cancel.yes.clone();
        yes.extend(PLAIN_YES.map(String::from));
        !s.split(' ').all(|w| NOISE.contains(&w)) && covers(&s.split(' ').collect::<Vec<_>>(), &yes)
    }

    pub fn decide(&self, text: &str, words: &[Word], threshold: f32) -> Decision {
        let text = text.trim();
        if text.is_empty() && words.is_empty() {
            return Decision::Empty;
        }
        if text.contains("[unk]") || words.iter().any(|w| w.word == "[unk]") {
            return Decision::Reject("not in the grammar");
        }
        let Some(c) = self.command(text) else {
            return Decision::Reject("not one phrase");
        };
        if words.is_empty() {
            return Decision::Reject("no words");
        }
        if words.iter().any(|w| w.conf < threshold) {
            return Decision::Reject("unsure");
        }
        Decision::Accept(c)
    }
}

impl Grammar {
    /// [`Grammar::decide`], and the words must cover the speech the detector heard: Vosk drops
    /// out-of-grammar words around a phrase ("che ore sono a New York" → "che ore sono").
    pub fn decide_covered(
        &self,
        text: &str,
        words: &[Word],
        threshold: f32,
        vad: &crate::vad::Vad,
    ) -> Decision {
        self.decide_spoken(text, words, threshold, vad.span())
    }

    /// [`Grammar::decide_covered`] for the speech in `span` (seconds, as [`crate::Vad::span`]).
    pub fn decide_spoken(
        &self,
        text: &str,
        words: &[Word],
        threshold: f32,
        span: Option<(f32, f32)>,
    ) -> Decision {
        let mut d = self.decide(text, words, threshold);
        let mut words = words;
        // Words that end inside the wake tail (the end of "Okay Alfred" heard as "e", "fred",
        // [unk]…) may be dropped when the rest is a phrase on its own.
        if !matches!(d, Decision::Accept(_)) {
            let lead = words
                .iter()
                .take_while(|w| w.end <= crate::vad::WAKE_TAIL_S)
                .count();
            for n in 1..=lead.min(2) {
                let rest = &words[n..];
                let rest_text = rest
                    .iter()
                    .map(|w| w.word.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                let r = self.decide(&rest_text, rest, threshold);
                if matches!(r, Decision::Accept(_)) {
                    d = r;
                    words = rest;
                    break;
                }
            }
        }
        match d {
            Decision::Accept(c) => {
                let first = words.first().map_or(0.0, |w| w.start);
                let last = words.last().map_or(0.0, |w| w.end);
                if crate::vad::covered(span, first, last, COVER_SLACK_S) {
                    Decision::Accept(c)
                } else {
                    Decision::Reject("speech outside the words")
                }
            }
            d => d,
        }
    }
}

/// How much speech may stick out of the words (breath, a trailing vowel) before it counts as
/// something else said.
pub const COVER_SLACK_S: f32 = 0.35;

/// The lowest word confidence (1.0 with no words).
pub fn min_conf(words: &[Word]) -> f32 {
    words.iter().map(|w| w.conf).fold(1.0, f32::min)
}

/// The phrases of a grammar's `yes` and `no` keys, to tell whether a whole sentence (Home
/// Assistant's transcript, not Vosk's) is an answer to a Yes/No question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerWords {
    pub yes: Vec<String>,
    pub no: Vec<String>,
}

impl File {
    /// The phrases of a command, folded (no slot expansion).
    fn list(&self, command: &str) -> Vec<String> {
        self.commands
            .get(command)
            .into_iter()
            .flatten()
            .map(|p| fold(p))
            .filter(|p| !p.is_empty())
            .collect()
    }

    fn answers(&self) -> AnswerWords {
        AnswerWords {
            yes: self.list("yes"),
            no: self.list("no"),
        }
    }

    fn cancel_answers(&self) -> AnswerWords {
        let mut w = self.answers();
        w.yes.extend(self.list(CANCEL_YES));
        w.no.extend(self.list(CANCEL_NO));
        w.no.retain(|p| !w.yes.contains(p));
        w
    }
}

/// The `yes` and `no` lists of a grammar file, normalised (no slot expansion). `cancels`: for the
/// question before something is cancelled, with the lists `cancel_yes` and `cancel_no` too.
pub fn answer_words(grammar_toml: &str, cancels: bool) -> Result<AnswerWords, String> {
    let f: File = toml::from_str(grammar_toml).map_err(|e| e.to_string())?;
    let w = match cancels {
        true => f.cancel_answers(),
        false => f.answers(),
    };
    if w.yes.is_empty() || w.no.is_empty() {
        return Err("the grammar has no yes or no phrases".into());
    }
    Ok(w)
}

impl AnswerWords {
    /// What a grammar without the lists still understands.
    pub fn minimum() -> AnswerWords {
        AnswerWords {
            yes: vec!["si".into(), "yes".into()],
            no: vec!["no".into()],
        }
    }

    /// Some(true) only when the whole sentence is one or more phrases of the yes list ("Sì.",
    /// "sì sì", "Sì, confermo"), Some(false) likewise for the no list ("no, lascia stare");
    /// anything else, mixed or with other words, None.
    pub fn classify(&self, sentence: &str) -> Option<bool> {
        let s = fold(sentence);
        if s.is_empty() {
            return None;
        }
        let words: Vec<&str> = s.split(' ').collect();
        if covers(&words, &self.yes) {
            Some(true)
        } else if covers(&words, &self.no) {
            Some(false)
        } else {
            None
        }
    }
}

/// The whole sentence is one plain yes, "sì", "yes" or "ja", however written ("Sì.", "si",
/// "YES!"): what counts as a yes when nothing else says that somebody spoke. "Va bene", "ok" and
/// "grazie" are what a transcription makes up for a noise, so they are none, nor is "sì, grazie".
pub fn plain_yes(sentence: &str) -> bool {
    PLAIN_YES.contains(&fold(sentence).as_str())
}

const PLAIN_YES: [&str; 3] = ["si", "yes", "ja"];

/// Of the words in `cancel_yes`, those that a transcription makes up too ("" = no words at all).
const NOISE: [&str; 5] = ["", "ok", "okay", "oke", "yeah"];

/// Whether `words` is a sequence of whole phrases of `phrases`.
fn covers(words: &[&str], phrases: &[String]) -> bool {
    let split: Vec<Vec<&str>> = phrases.iter().map(|p| p.split(' ').collect()).collect();
    // ok[i]: the first i words are phrases.
    let mut ok = vec![false; words.len() + 1];
    ok[0] = true;
    for i in 0..words.len() {
        if !ok[i] {
            continue;
        }
        for p in &split {
            if words[i..].starts_with(p) {
                ok[i + p.len()] = true;
            }
        }
    }
    ok[words.len()]
}

/// Lower case, punctuation to spaces, accents folded ("Sì," = "si"), spaces collapsed.
fn fold(s: &str) -> String {
    let mapped: String = s
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ä' => 'a',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ò' | 'ó' | 'ô' | 'ö' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            '\'' | '’' => '\'',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    mapped.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn normalize(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[cfg(test)]
mod tests {

    #[test]
    fn answers_to_a_question_also_said_twice() {
        let g = Grammar::load(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../characters/alfred/grammar/it.toml"
        )))
        .unwrap();
        assert_eq!(g.answer_of("no", false), Some(Command::No));
        assert_eq!(g.answer_of("no no", false), Some(Command::No));
        assert_eq!(g.answer_of("sì", false), Some(Command::Yes));
        assert_eq!(g.answer_of("sì sì", false), Some(Command::Yes));
        assert_eq!(g.answer_of("no grazie", false), Some(Command::No));
        assert_eq!(g.answer_of("no sì", false), None);
        assert_eq!(g.answer_of("no [unk]", false), None);
        assert_eq!(g.answer_of("", false), None);
        let j: Vec<String> = serde_json::from_str(&g.answer_vosk_json(false)).unwrap();
        assert!(j.contains(&"no".to_string()) && j.contains(&"sì".to_string()));
        assert!(j.contains(&"[unk]".to_string()) && j.len() < 40, "{j:?}");
    }
    use super::*;

    const IT: &str = r#"
format = 1
language = "it"
[commands]
time = ["che ore sono"]
timer_start = ["metti un timer di {duration}"]
timer_cancel = ["annulla il timer"]
alarm_set = ["metti la sveglia {time}"]
volume_set = ["volume al {percent}"]
volume_up = ["alza il volume"]
silence = ["silenzio"]
"#;

    fn w(word: &str, conf: f32) -> Word {
        Word {
            word: word.into(),
            conf,
            start: 0.0,
            end: 0.0,
        }
    }

    fn words(s: &str, conf: f32) -> Vec<Word> {
        s.split(' ').map(|x| w(x, conf)).collect()
    }

    #[test]
    fn expands_and_parses() {
        let g = Grammar::parse(IT).unwrap();
        assert_eq!(g.command("che ore sono"), Some(Command::Time));
        assert_eq!(
            g.command("metti un timer di dodici minuti e mezzo"),
            Some(Command::TimerStart {
                seconds: 750,
                name: None
            })
        );
        assert_eq!(
            g.command("metti la sveglia alle sette e mezza"),
            Some(Command::AlarmSet {
                hour: 7,
                minute: 30
            })
        );
        assert_eq!(
            g.command("volume al cinquanta per cento"),
            Some(Command::VolumeSet { percent: 50 })
        );
        assert!(g.len() > 1000);
        assert!(g.vosk_json().ends_with("\"[unk]\"]"));
        assert!(g.vosk_json().contains("ventitré"));
    }

    #[test]
    fn the_rule() {
        let g = Grammar::parse(IT).unwrap();
        let t = "metti un timer di un minuto";
        assert_eq!(
            g.decide(t, &words(t, 1.0), 0.97),
            Decision::Accept(Command::TimerStart {
                seconds: 60,
                name: None
            })
        );
        // One unsure word.
        let mut ws = words(t, 1.0);
        ws[3].conf = 0.9;
        assert_eq!(g.decide(t, &ws, 0.97), Decision::Reject("unsure"));
        // Part of a phrase, or [unk] in it.
        assert_eq!(
            g.decide("metti un timer", &words("metti un timer", 1.0), 0.97),
            Decision::Reject("not one phrase")
        );
        assert_eq!(
            g.decide(
                "[unk] che ore sono",
                &words("[unk] che ore sono", 1.0),
                0.97
            ),
            Decision::Reject("not in the grammar")
        );
        assert_eq!(g.decide("", &[], 0.97), Decision::Empty);
    }

    #[test]
    fn errors() {
        assert!(
            Grammar::parse("format = 1\nlanguage = \"xx\"\n[commands]\ntime = [\"x\"]").is_err()
        );
        assert!(
            Grammar::parse("format = 1\nlanguage = \"it\"\n[commands]\ntimer_start = [\"timer\"]")
                .is_err()
        );
        assert!(
            Grammar::parse("format = 1\nlanguage = \"it\"\n[commands]\ntime = [\"a {time}\"]")
                .is_err()
        );
        assert!(
            Grammar::parse("format = 1\nlanguage = \"it\"\n[commands]\nfly = [\"vola\"]").is_err()
        );
        let both =
            "format = 1\nlanguage = \"it\"\n[commands]\ntime = [\"ora\"]\nsilence = [\"ora\"]";
        assert!(Grammar::parse(both).unwrap_err().contains("both"));
    }

    #[test]
    fn min_confidence() {
        assert_eq!(min_conf(&[w("a", 0.5), w("b", 0.9)]), 0.5);
        assert_eq!(min_conf(&[]), 1.0);
    }

    #[test]
    fn the_wake_tail_before_a_phrase_is_dropped() {
        let g = Grammar::parse(include_str!("../../../characters/alfred/grammar/it.toml")).unwrap();
        let w = |word: &str, start: f32, end: f32| Word {
            word: word.into(),
            conf: 1.0,
            start,
            end,
        };
        let words = [
            w("e", 0.0, 0.12),
            w("che", 0.13, 0.3),
            w("ore", 0.3, 0.5),
            w("sono", 0.5, 0.9),
        ];
        let vad = crate::vad::Vad::new();
        assert!(matches!(
            g.decide_covered("e che ore sono", &words, 0.8, &vad),
            Decision::Accept(_)
        ));
        // A word after the wake tail is not dropped.
        let words = [
            w("e", 0.6, 0.7),
            w("che", 0.7, 0.9),
            w("ore", 0.9, 1.1),
            w("sono", 1.1, 1.4),
        ];
        assert!(!matches!(
            g.decide_covered("e che ore sono", &words, 0.8, &vad),
            Decision::Accept(_)
        ));
    }

    fn alfred(lang: &str) -> Grammar {
        let path = format!(
            "{}/../../characters/alfred/grammar/{lang}.toml",
            env!("CARGO_MANIFEST_DIR")
        );
        Grammar::load(Path::new(&path)).unwrap()
    }

    fn named(seconds: u64, name: &str) -> Option<Command> {
        Some(Command::TimerStart {
            seconds,
            name: Some(name.into()),
        })
    }

    #[test]
    fn alfred_italian_v02_reflexes() {
        let g = alfred("it");
        let c = |p: &str| g.command(p);
        assert_eq!(c("ripeti"), Some(Command::Repeat));
        assert_eq!(c("cosa hai detto"), Some(Command::Repeat));
        assert_eq!(c("spegni lo schermo"), Some(Command::ScreenOff));
        assert_eq!(c("fammi una foto"), Some(Command::TakePhoto));
        assert_eq!(c("scatta una foto"), Some(Command::TakePhoto));
        assert_eq!(
            c("non disturbare"),
            Some(Command::DoNotDisturb { seconds: None })
        );
        assert_eq!(
            c("non disturbare per un'ora"),
            Some(Command::DoNotDisturb {
                seconds: Some(3600)
            })
        );
        assert_eq!(
            c("non disturbarmi per due ore"),
            Some(Command::DoNotDisturb {
                seconds: Some(7200)
            })
        );
        assert_eq!(
            c("non disturbare per mezz'ora"),
            Some(Command::DoNotDisturb {
                seconds: Some(1800)
            })
        );
        assert_eq!(
            c("non disturbare fino a domattina"),
            Some(Command::DoNotDisturbMorning)
        );
        assert_eq!(
            c("disattiva non disturbare"),
            Some(Command::DoNotDisturbOff)
        );
        assert_eq!(c("buonanotte"), Some(Command::GoodNight));
        assert_eq!(c("buona notte"), Some(Command::GoodNight));
        assert_eq!(c("timer pasta dieci minuti"), named(600, "Pasta"));
        assert_eq!(
            c("metti un timer per la pasta di dieci minuti"),
            named(600, "Pasta")
        );
        assert_eq!(c("timer delle uova nove minuti"), named(540, "Uova"));
        assert_eq!(
            c("metti un timer per il forno di un'ora e mezza"),
            named(5400, "Forno")
        );
        assert_eq!(c("timer tè tre minuti"), named(180, "Tè"));
        assert_eq!(c("metti un timer pasta di un minuto"), named(60, "Pasta"));
        assert_eq!(c("metti timer un minuto pasta"), named(60, "Pasta"));
        assert_eq!(
            c("metti un timer di dieci minuti per le uova"),
            named(600, "Uova")
        );
        assert_eq!(
            c("metti un timer del forno di venti minuti"),
            named(1200, "Forno")
        );
        assert_eq!(
            c("annulla il timer della pasta"),
            Some(Command::TimerCancel {
                name: Some("Pasta".into())
            })
        );
        assert_eq!(
            c("annulla il timer"),
            Some(Command::TimerCancel { name: None })
        );
        assert_eq!(
            c("quanto manca alla pasta"),
            Some(Command::TimerLeft {
                name: Some("Pasta".into())
            })
        );
        assert_eq!(
            c("quanto manca per le uova"),
            Some(Command::TimerLeft {
                name: Some("Uova".into())
            })
        );
        assert_eq!(c("quanto manca"), Some(Command::TimerLeft { name: None }));
        assert_eq!(c("che timer ho"), Some(Command::TimerList));
        assert_eq!(c("quali timer ci sono"), Some(Command::TimerList));
        // Named timers take whole minutes only: the grammar stays small.
        assert_eq!(c("timer pasta dieci secondi"), None);
        assert_eq!(c("timer pasta dieci minuti e mezzo"), None);
        // The plain ones still take every duration.
        assert_eq!(
            c("timer dieci minuti e mezzo"),
            Some(Command::TimerStart {
                seconds: 630,
                name: None
            })
        );
    }

    #[test]
    fn alfred_english_v02_reflexes() {
        let g = alfred("en");
        let c = |p: &str| g.command(p);
        assert_eq!(c("repeat that"), Some(Command::Repeat));
        assert_eq!(c("what did you say"), Some(Command::Repeat));
        assert_eq!(c("turn off the screen"), Some(Command::ScreenOff));
        assert_eq!(c("take a photo"), Some(Command::TakePhoto));
        assert_eq!(c("take a picture of me"), Some(Command::TakePhoto));
        assert_eq!(
            c("do not disturb"),
            Some(Command::DoNotDisturb { seconds: None })
        );
        assert_eq!(
            c("do not disturb for an hour"),
            Some(Command::DoNotDisturb {
                seconds: Some(3600)
            })
        );
        assert_eq!(
            c("do not disturb for two hours"),
            Some(Command::DoNotDisturb {
                seconds: Some(7200)
            })
        );
        assert_eq!(
            c("do not disturb until tomorrow morning"),
            Some(Command::DoNotDisturbMorning)
        );
        assert_eq!(c("turn off do not disturb"), Some(Command::DoNotDisturbOff));
        assert_eq!(c("good night"), Some(Command::GoodNight));
        assert_eq!(c("set a pasta timer for ten minutes"), named(600, "Pasta"));
        assert_eq!(c("set an egg timer for nine minutes"), named(540, "Eggs"));
        assert_eq!(
            c("set a timer for the pasta for ten minutes"),
            named(600, "Pasta")
        );
        assert_eq!(c("rice timer for twenty minutes"), named(1200, "Rice"));
        assert_eq!(
            c("cancel the pasta timer"),
            Some(Command::TimerCancel {
                name: Some("Pasta".into())
            })
        );
        assert_eq!(
            c("how long for the eggs"),
            Some(Command::TimerLeft {
                name: Some("Eggs".into())
            })
        );
        assert_eq!(c("what timers do i have"), Some(Command::TimerList));
        assert_eq!(c("set a pasta timer for ten seconds"), None);
    }

    #[test]
    fn name_slots_and_their_errors() {
        let ok = r#"
format = 1
language = "it"
[commands]
timer_start = ["timer {name:bare} {whole_duration}"]
timer_cancel = ["annulla il timer {name:of}"]
[timer_names]
Pasta = { bare = "pasta", of = "della pasta" }
Uova = { bare = "uova" }
"#;
        let g = Grammar::parse(ok).unwrap();
        assert_eq!(g.command("timer uova un minuto"), named(60, "Uova"));
        // A name without the form is left out of that template.
        assert_eq!(g.command("annulla il timer delle uova"), None);
        let bad = |commands: &str| {
            Grammar::parse(&format!(
                "format = 1\nlanguage = \"it\"\n[commands]\n{commands}\n[timer_names]\nPasta = {{ bare = \"pasta\" }}\n"
            ))
            .unwrap_err()
        };
        assert!(bad(r#"timer_start = ["timer {name:of} {duration}"]"#).contains("no timer name"));
        assert!(bad(r#"time = ["ora {name:bare}"]"#).contains("takes no slot"));
        assert!(bad(r#"timer_cancel = ["annulla {duration}"]"#).contains("name"));
        assert!(bad(r#"dnd_on = ["zitto {name:bare}"]"#).contains("whole_duration"));
        assert!(bad(r#"timer_start = ["timer {minutes}"]"#).contains("unknown slot"));
        assert!(bad(r#"timer_start = ["timer {duration} {whole_duration}"]"#).contains("two"));
    }

    #[test]
    fn whole_sentences_as_answers() {
        let w = answer_words(
            include_str!("../../../characters/alfred/grammar/it.toml"),
            false,
        )
        .unwrap();
        for y in [
            "Sì.",
            "sì sì",
            "Sì, confermo",
            "si",
            "Va bene!",
            "sì va bene",
        ] {
            assert_eq!(w.classify(y), Some(true), "{y}");
        }
        for n in ["No.", "no, lascia stare", "No, grazie.", "annulla"] {
            assert_eq!(w.classify(n), Some(false), "{n}");
        }
        for x in [
            "Si può sapere che ore sono?",
            "sì però aspetta",
            "no anzi sì",
            "sicuro che piove?",
            "che ore sono",
            "",
            "  ?! ",
        ] {
            assert_eq!(w.classify(x), None, "{x}");
        }
        let en = answer_words(
            include_str!("../../../characters/alfred/grammar/en.toml"),
            false,
        )
        .unwrap();
        assert_eq!(en.classify("Yes, go ahead."), Some(true));
        assert_eq!(en.classify("No thanks."), Some(false));
        assert_eq!(en.classify("yes but wait"), None);
        assert_eq!(AnswerWords::minimum().classify("Sì!"), Some(true));
        assert!(
            answer_words(
                "format = 1\nlanguage = \"it\"\n[commands]\ntime = [\"ora\"]",
                false
            )
            .is_err()
        );
    }

    /// The question before something is cancelled, in all the languages. A transcript is judged
    /// whole, and there "annulla" is a yes; the reflexes decide only what has no word for
    /// cancelling: of "annulla l'altra" Vosk may hear the first word alone.
    #[test]
    fn to_cancel_is_a_yes_when_that_is_the_question() {
        let (yes, no) = (Some(Command::Yes), Some(Command::No));
        for (lang, reflex_yes, only_yes, reflex_no, only_no, neither, verbs) in [
            (
                "it",
                "sì|sì sì|va bene|sì certo|certo|sì va bene|vai pure",
                "annulla|sì annulla|annullala|sì annullala|toglila|sì toglila|togli|cancellala|annullala pure|\
                 sì annulla pure|togli pure|sì per favore|sì quella|ok|ok annulla|annullale tutte|sì tutte|\
                 rimuovila|annulla tutto",
                "no|no no|lascia|lasciala|tienila|no tienila|lascia stare|no lascia|no grazie|no aspetta|\
                 non va bene|va bene così|no va bene così|non quella|no quella no|lasciala stare|non farlo",
                "non annullare|non cancellarla|no non toglierle|no non annullarla",
                "no annulla|sì no|annulla quella delle sette|no quella delle dieci|no va bene|no ok|[unk] sì||\
                 annulla l'altra|annulla solo la luce|annulla tutto tranne la luce|togli l'altra|\
                 togli i piedi dal divano|sì annulla l'altra|annulla solo la prima|annulla la luce non la tapparella",
                "annulla annullala annullare annullarla togli toglila togliere cancella cancellarla elimina \
                 eliminarla rimuovi rimuoverla",
            ),
            (
                "en",
                "yes|yes yes|yes please|sure|go ahead|do it",
                "cancel|cancel it|yes cancel|yes cancel it|remove it|delete it|yes cancel it please|please cancel it|\
                 yes that one|yeah|yeah cancel it|okay|cancel them all|yes all of them|take it away|get rid of it",
                "no|keep it|leave it|no keep it|never mind|no wait|no not that one|please don't|don't do it|\
                 leave it alone",
                "don't cancel it|do not cancel|don't delete it|do not remove it|no don't cancel it",
                "no cancel|cancel the lamp|no the one at ten|no do it|cancel the other one|cancel only the lamp|\
                 cancel everything but the lamp|cancel everything except the lamp|take your feet off the sofa|\
                 yes cancel the other one|cancel just the first one",
                "cancel remove delete away rid",
            ),
            (
                "nl",
                "ja|ja ja|ja graag|prima|doe maar|ja prima",
                "annuleer|annuleren|ja annuleer|ja annuleren|verwijder|ja verwijderen|ja verwijder maar|\
                 annuleer maar|oké|haal het weg|ja die|annuleer ze allemaal|annuleer alles",
                "nee|laat staan|nee laat staan|laat maar|doe maar niet|nee die niet|nee wacht|liever niet",
                "niet annuleren|niet verwijderen|annuleer het niet|nee verwijder hem niet|haal het niet weg",
                "nee annuleer|nee die van tien uur|nee doe maar|annuleer de andere|annuleer alleen de lamp|\
                 annuleer alles behalve de lamp|haal je voeten van de bank|ja annuleer de andere|\
                 annuleer het rolluik niet",
                "annuleer annuleren verwijder verwijderen weg",
            ),
            (
                "de",
                "ja|ja ja|ja bitte|klar|genau|mach das",
                "lösch|löschen|ja löschen|ja lösch ihn|storniere|ja lösch den|ja lösch das|ja abbrechen|okay|\
                 alle löschen|ja den|lösch ihn bitte|lösch alles|nimm es weg|entferne sie",
                "nein|behalten|nein behalten|lass es|bitte nicht|den nicht|nein warte|mach das nicht",
                "abbrechen|nicht löschen|bitte nicht löschen|nein bitte nicht löschen|lösch ihn nicht|\
                 lösche das nicht|nicht abbrechen",
                "nein löschen|nein den um zehn|nein mach das|lösch den anderen|lösch die andere|lösch nur die lampe|\
                 lösch alles außer der lampe|nimm die füße vom sofa|ja lösch den anderen|lösch den rollladen nicht",
                "lösch lösche löschen storniere stornieren entferne entfernen weg abbrechen",
            ),
        ] {
            let path = format!(
                "{}/../../characters/alfred/grammar/{lang}.toml",
                env!("CARGO_MANIFEST_DIR")
            );
            let g = alfred(lang);
            let w = answer_words(&std::fs::read_to_string(path).unwrap(), true).unwrap();
            let known: Vec<String> = serde_json::from_str(&g.answer_vosk_json(true)).unwrap();
            let in_vosk = |w: &str| known.iter().any(|p| p.split(' ').any(|k| k == w));
            for (texts, reflex, whole) in [
                (reflex_yes, &yes, &yes),
                (only_yes, &None, &yes),
                (reflex_no, &no, &no),
                (only_no, &None, &no),
                (neither, &None, &None),
            ] {
                for text in texts.split('|') {
                    assert_eq!(g.answer_of(text, true), *reflex, "{lang}: {text}");
                    let heard = w
                        .classify(text)
                        .map(|y| if y { Command::Yes } else { Command::No });
                    assert_eq!(heard, *whole, "{lang}: {text}");
                    assert!(
                        *whole == yes || !g.clear_yes(text, true),
                        "{lang}: {text}: a clear yes"
                    );
                    assert!(
                        whole.is_none() || text.split(' ').all(in_vosk),
                        "{lang}: {text}: Vosk has no word for it"
                    );
                }
            }
            // Heard for what they are, not as the nearest no, and never decided here.
            for verb in verbs.split(' ') {
                assert!(in_vosk(verb) && g.names_cancel(verb), "{lang}: {verb}");
                assert_eq!(g.answer_of(verb, true), None, "{lang}: {verb}");
            }
            // Vosk's phrases are spelled as its model has them.
            assert!(
                known
                    .iter()
                    .all(|p| p == "[unk]" || !p.contains(['{', '[']))
            );
            // Any other question.
            let first = only_yes.split('|').next().unwrap();
            assert_ne!(g.answer_of(first, false), yes, "{lang}: {first}");
            assert_ne!(g.command(first), yes, "{lang}: {first}");
        }
        let it = alfred("it");
        assert!(it.clear_yes("Sì, annullala.", true) && it.clear_yes("Annulla", true));
        assert!(!it.clear_yes("Annulla", false) && it.clear_yes("Sì.", false));
        // What a transcription makes up for a noise is still no yes.
        for noise in [
            "Va bene.",
            "Grazie.",
            "",
            "Sì, grazie.",
            "Ok.",
            "Okay, okay.",
        ] {
            assert!(!it.clear_yes(noise, true), "{noise}");
        }
        assert!(it.clear_yes("Ok, annullala pure.", true));
        assert!(!alfred("en").clear_yes("Yeah.", true));
    }

    #[test]
    fn a_plain_yes_is_one_word() {
        for yes in [
            "sì",
            "Sì.",
            "si",
            "SÌ!",
            "sí",
            "si\u{300}",
            " Sì… ",
            "Yes.",
            "yes",
            "Ja",
            "ja!",
        ] {
            assert!(plain_yes(yes), "{yes:?}");
        }
        for no in [
            "",
            ".",
            "Va bene.",
            "ok",
            "Okay.",
            "Grazie.",
            "Sì, grazie.",
            "sì sì",
            "certo",
            "confermo",
            "No.",
            "Sia",
            "sure",
            "yes please",
            "Jawel",
            "S. I.",
        ] {
            assert!(!plain_yes(no), "{no:?}");
        }
    }

    #[test]
    fn alfred_yes_and_no_reflexes() {
        let it = alfred("it");
        assert_eq!(it.command("no"), Some(Command::No));
        assert_eq!(it.command("lascia stare"), Some(Command::No));
        assert_eq!(it.command("va bene"), Some(Command::Yes));
        assert_eq!(it.command("basta"), Some(Command::Silence));
        let en = alfred("en");
        assert_eq!(en.command("no thanks"), Some(Command::No));
        assert_eq!(en.command("never mind"), Some(Command::No));
        assert_eq!(en.command("thank you"), Some(Command::Silence));
    }

    #[test]
    fn alfred_in_dutch() {
        let nl = alfred("nl");
        let c = |s: &str| nl.command(s);
        assert_eq!(c("hoe laat is het"), Some(Command::Time));
        assert_eq!(
            c("zet een timer op tien minuten"),
            Some(Command::TimerStart {
                seconds: 600,
                name: None
            })
        );
        assert_eq!(
            c("zet een timer van anderhalve minuut"),
            Some(Command::TimerStart {
                seconds: 90,
                name: None
            })
        );
        assert_eq!(
            c("timer pasta acht minuten"),
            Some(Command::TimerStart {
                seconds: 480,
                name: Some("Pasta".into())
            })
        );
        assert_eq!(
            c("zet een timer voor de eieren op negen minuten"),
            Some(Command::TimerStart {
                seconds: 540,
                name: Some("Eieren".into())
            })
        );
        assert_eq!(
            c("zet een wekker om half acht"),
            Some(Command::AlarmSet {
                hour: 7,
                minute: 30
            })
        );
        assert_eq!(
            c("maak me wakker om kwart voor zeven"),
            Some(Command::AlarmSet {
                hour: 6,
                minute: 45
            })
        );
        assert_eq!(
            c("maak me om zeven uur wakker"),
            Some(Command::AlarmSet { hour: 7, minute: 0 })
        );
        assert_eq!(
            c("zet de wekker om zeven uur 's avonds"),
            Some(Command::AlarmSet {
                hour: 19,
                minute: 0
            })
        );
        assert_eq!(
            c("zet het volume op vijftig procent"),
            Some(Command::VolumeSet { percent: 50 })
        );
        assert_eq!(
            c("volume maximaal"),
            Some(Command::VolumeSet { percent: 100 })
        );
        assert_eq!(
            c("stop de timer van de pasta"),
            Some(Command::TimerCancel {
                name: Some("Pasta".into())
            })
        );
        assert_eq!(
            c("hoe lang moet de pasta nog"),
            Some(Command::TimerLeft {
                name: Some("Pasta".into())
            })
        );
        assert_eq!(
            c("niet storen voor een uur"),
            Some(Command::DoNotDisturb {
                seconds: Some(3600)
            })
        );
        assert_eq!(c("ja graag"), Some(Command::Yes));
        assert_eq!(c("nee laat maar"), Some(Command::No));
        assert_eq!(c("dank je wel"), Some(Command::Silence));
        assert_eq!(c("maak een foto"), Some(Command::TakePhoto));
        assert_eq!(c("maak een foto van mij"), Some(Command::TakePhoto));
        assert_eq!(c("doe de lampen aan"), None);
        let words = super::answer_words(
            include_str!("../../../characters/alfred/grammar/nl.toml"),
            false,
        )
        .unwrap();
        assert_eq!(words.classify("Ja, graag."), Some(true));
        assert_eq!(words.classify("nee"), Some(false));
    }

    #[test]
    fn alfred_in_german() {
        let de = alfred("de");
        let c = |s: &str| de.command(s);
        assert_eq!(c("wie spät ist es"), Some(Command::Time));
        assert_eq!(
            c("stell einen timer auf zehn minuten"),
            Some(Command::TimerStart {
                seconds: 600,
                name: None
            })
        );
        assert_eq!(
            c("timer auf anderthalb stunden"),
            Some(Command::TimerStart {
                seconds: 5400,
                name: None
            })
        );
        assert_eq!(
            c("timer nudeln acht minuten"),
            Some(Command::TimerStart {
                seconds: 480,
                name: Some("Nudeln".into())
            })
        );
        assert_eq!(
            c("stell einen timer für eier auf neun minuten"),
            Some(Command::TimerStart {
                seconds: 540,
                name: Some("Eier".into())
            })
        );
        assert_eq!(
            c("stell einen wecker um halb acht"),
            Some(Command::AlarmSet {
                hour: 7,
                minute: 30
            })
        );
        assert_eq!(
            c("weck mich um viertel vor sieben"),
            Some(Command::AlarmSet {
                hour: 6,
                minute: 45
            })
        );
        assert_eq!(
            c("stell einen wecker um sieben uhr abends"),
            Some(Command::AlarmSet {
                hour: 19,
                minute: 0
            })
        );
        assert_eq!(
            c("stell die lautstärke auf fünfzig prozent"),
            Some(Command::VolumeSet { percent: 50 })
        );
        assert_eq!(
            c("maximale lautstärke"),
            Some(Command::VolumeSet { percent: 100 })
        );
        assert_eq!(
            c("stoppe den timer für nudeln"),
            Some(Command::TimerCancel {
                name: Some("Nudeln".into())
            })
        );
        assert_eq!(
            c("nicht stören für eine stunde"),
            Some(Command::DoNotDisturb {
                seconds: Some(3600)
            })
        );
        assert_eq!(c("ja bitte"), Some(Command::Yes));
        assert_eq!(c("nein danke"), Some(Command::No));
        assert_eq!(c("vielen dank"), Some(Command::Silence));
        assert_eq!(c("mach das licht an"), None);
        let words = super::answer_words(
            include_str!("../../../characters/alfred/grammar/de.toml"),
            false,
        )
        .unwrap();
        assert_eq!(words.classify("Ja, bitte."), Some(true));
        assert_eq!(words.classify("nein"), Some(false));
    }

    /// The radio's phrases in Italian and English; the music phrases (phase 1 wired them to the
    /// radio) still mean the music; Dutch and German have none yet.
    #[test]
    fn alfred_radio_reflexes() {
        let it = alfred("it");
        for p in ["radio", "metti la radio", "accendi la radio"] {
            assert_eq!(it.command(p), Some(Command::RadioOn), "{p}");
        }
        for p in [
            "cambia stazione",
            "prossima stazione",
            "stazione successiva",
        ] {
            assert_eq!(it.command(p), Some(Command::RadioNext), "{p}");
        }
        for p in ["ferma la radio", "spegni la radio"] {
            assert_eq!(it.command(p), Some(Command::RadioOff), "{p}");
        }
        assert_eq!(it.command("ferma la musica"), Some(Command::MusicPause));
        assert_eq!(it.command("riprendi la musica"), Some(Command::MusicPlay));
        assert_eq!(it.command("prossima canzone"), Some(Command::MusicNext));
        let en = alfred("en");
        for p in [
            "radio",
            "play the radio",
            "turn on the radio",
            "turn the radio on",
        ] {
            assert_eq!(en.command(p), Some(Command::RadioOn), "{p}");
        }
        for p in ["change station", "change the station", "next station"] {
            assert_eq!(en.command(p), Some(Command::RadioNext), "{p}");
        }
        for p in ["stop the radio", "turn off the radio", "turn the radio off"] {
            assert_eq!(en.command(p), Some(Command::RadioOff), "{p}");
        }
        assert_eq!(en.command("stop the music"), Some(Command::MusicPause));
        assert_eq!(en.command("next song"), Some(Command::MusicNext));
        for lang in ["nl", "de"] {
            assert_eq!(alfred(lang).command("radio"), None, "{lang}");
        }
    }

    /// "radio" alone is a reflex only as the whole, sure utterance: a sentence that mentions the
    /// radio comes from Vosk's closed grammar with `[unk]` around the word, or (when Vosk drops
    /// the words it cannot place) as the word alone inside longer speech; neither is acted on.
    #[test]
    fn radio_alone_and_sentences_that_mention_it() {
        let vad_with_speech = |from: f32, to: f32| {
            let mut v = crate::vad::Vad::new();
            let mut t = 0.0f32;
            let mut seed = 1u32;
            while t < to + 1.0 {
                let speaking = t + 0.01 >= from && t + 0.01 < to;
                let f: Vec<i16> = (0..crate::vad::FRAME)
                    .map(|i| {
                        if speaking {
                            ((i as f32 * 0.2).sin() * 0.05 * 32767.0) as i16
                        } else {
                            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                            (((seed >> 16) as f32 / 32768.0 - 1.0) * 0.001 * 32767.0) as i16
                        }
                    })
                    .collect();
                v.push(&f);
                t += 0.02;
            }
            v
        };
        let word = |w: &str, conf: f32, start: f32, end: f32| Word {
            word: w.into(),
            conf,
            start,
            end,
        };
        for lang in ["it", "en"] {
            let g = alfred(lang);
            // The word alone, sure, the speech it covers: the radio.
            let alone = [word("radio", 0.97, 0.6, 1.0)];
            assert_eq!(
                g.decide_covered("radio", &alone, 0.8, &vad_with_speech(0.6, 1.0)),
                Decision::Accept(Command::RadioOn),
                "{lang}"
            );
            // Unsure: Home Assistant's.
            let unsure = [word("radio", 0.6, 0.6, 1.0)];
            assert_eq!(
                g.decide_covered("radio", &unsure, 0.8, &vad_with_speech(0.6, 1.0)),
                Decision::Reject("unsure")
            );
            // A sentence around the word: [unk] before and after.
            let around = [
                word("[unk]", 0.9, 0.6, 1.4),
                word("radio", 1.0, 1.5, 1.9),
                word("[unk]", 0.9, 2.0, 2.8),
            ];
            assert_eq!(
                g.decide_covered(
                    "[unk] radio [unk]",
                    &around,
                    0.8,
                    &vad_with_speech(0.6, 2.8)
                ),
                Decision::Reject("not in the grammar")
            );
            // Only the words before it: [unk] after the wake tail stays.
            let before = [word("[unk]", 0.9, 0.6, 1.4), word("radio", 1.0, 1.5, 1.9)];
            assert_eq!(
                g.decide_covered("[unk] radio", &before, 0.8, &vad_with_speech(0.6, 1.9)),
                Decision::Reject("not in the grammar")
            );
            // Vosk dropped the rest and wrote only "radio": the speech goes on around it.
            for (from, to) in [(0.6, 2.8), (1.5, 3.2), (0.6, 1.9)] {
                let only = [word("radio", 1.0, 1.5, 1.9)];
                assert_eq!(
                    g.decide_covered("radio", &only, 0.8, &vad_with_speech(from, to)),
                    Decision::Reject("speech outside the words"),
                    "{lang} speech {from}..{to}"
                );
            }
        }
        // The sentences themselves are no phrase of the grammar.
        let it = alfred("it");
        for s in [
            "ho sentito alla radio che domani piove",
            "cosa danno alla radio",
            "la radio",
            "radio radio",
        ] {
            assert_eq!(it.command(s), None, "{s}");
        }
        let en = alfred("en");
        for s in ["what is on the radio tonight", "the radio", "radio station"] {
            assert_eq!(en.command(s), None, "{s}");
        }
    }

    /// The background sounds by voice in Italian and English: one on or off by any of its
    /// names, all off, the sleep timer at the screen's choices only; Dutch and German have none.
    #[test]
    fn alfred_sounds_reflexes() {
        let on = |s: &str| Some(Command::SoundOn { sound: s.into() });
        let off = |s: &str| Some(Command::SoundOff { sound: s.into() });
        let timer = |m| Some(Command::SoundsTimer { minutes: m });
        let it = alfred("it");
        for (p, c) in [
            ("metti la pioggia", on("rain")),
            ("metti il camino", on("fireplace")),
            ("aggiungi le onde", on("waves")),
            ("metti il mare", on("waves")),
            ("aggiungi gli uccellini", on("birds")),
            ("metti il rumore della pioggia", on("rain")),
            ("metti il rumore del treno", on("train")),
            ("metti la notte d'estate", on("summer-night")),
            ("aggiungi i grilli", on("summer-night")),
            ("metti il bar", on("coffee-shop")),
            ("metti il temporale", on("storm")),
            ("metti il vento", on("wind")),
            ("metti il ruscello", on("stream")),
            ("metti il rumore bianco", on("white-noise")),
            ("metti il rumore rosa", on("pink-noise")),
            ("togli la pioggia", off("rain")),
            ("togli il camino", off("fireplace")),
            ("ferma le onde", off("waves")),
            ("spegni il suono del vento", off("wind")),
            ("togli il rumore bianco", off("white-noise")),
            ("spegni i suoni", Some(Command::SoundsOff)),
            ("ferma i suoni", Some(Command::SoundsOff)),
            ("spegni tutti i suoni", Some(Command::SoundsOff)),
            ("spegni i suoni fra mezz'ora", timer(30)),
            ("spegni i suoni tra trenta minuti", timer(30)),
            ("spegni i suoni fra un'ora", timer(60)),
            ("ferma i suoni fra sessanta minuti", timer(60)),
            ("spegni i suoni fra un'ora e mezza", timer(90)),
            ("spegni i suoni fra novanta minuti", timer(90)),
        ] {
            assert_eq!(it.command(p), c, "{p}");
        }
        let en = alfred("en");
        for (p, c) in [
            ("play the rain", on("rain")),
            ("add the fireplace", on("fireplace")),
            ("put on the waves", on("waves")),
            ("play ocean sounds", on("waves")),
            ("add the birds", on("birds")),
            ("play the sound of the rain", on("rain")),
            ("play cricket sounds", on("summer-night")),
            ("play the coffee shop", on("coffee-shop")),
            ("play the thunderstorm", on("storm")),
            ("play white noise", on("white-noise")),
            ("play the pink noise", on("pink-noise")),
            ("stop the rain", off("rain")),
            ("stop the fireplace", off("fireplace")),
            ("remove the train", off("train")),
            ("stop rain sounds", off("rain")),
            ("turn the sounds off", Some(Command::SoundsOff)),
            ("stop the sounds", Some(Command::SoundsOff)),
            ("turn off all sounds", Some(Command::SoundsOff)),
            ("turn the sounds off in half an hour", timer(30)),
            ("stop the sounds in thirty minutes", timer(30)),
            ("turn off the sounds in an hour", timer(60)),
            ("turn the sounds off in sixty minutes", timer(60)),
            ("turn the sounds off in an hour and a half", timer(90)),
            ("turn the sounds off in ninety minutes", timer(90)),
        ] {
            assert_eq!(en.command(p), c, "{p}");
        }
        for lang in ["nl", "de"] {
            assert_eq!(alfred(lang).command("metti la pioggia"), None, "{lang}");
        }
    }

    /// The sounds' phrases take nothing from the commands that were there: the house stays
    /// Home Assistant's ("accendi/spegni il camino", "turn off the fireplace" may be a stove: no
    /// sound is turned on or off with the house's verbs), the music, the radio, the timers and a bare stop mean what they meant,
    /// and a sleep timer the screen does not offer is no phrase.
    #[test]
    fn sounds_phrases_leave_the_others_alone() {
        let it = alfred("it");
        for p in [
            "accendi la luce",
            "spegni la luce",
            "spegni il fuoco",
            "accendi il fuoco",
            "accendi il camino",
            "spegni il camino",
            "spegni il vento",
            "accendi il rumore bianco",
            "metti la pioggia in cucina",
            "la pioggia",
            "pioggia",
            "metti il caffè",
            "spegni i suoni fra dieci minuti",
            "spegni i suoni fra due ore",
            "spegni i suoni fra quarantacinque minuti",
        ] {
            assert!(
                !matches!(
                    it.command(p),
                    Some(
                        Command::SoundOn { .. }
                            | Command::SoundOff { .. }
                            | Command::SoundsOff
                            | Command::SoundsTimer { .. }
                    )
                ),
                "{p}"
            );
        }
        assert_eq!(it.command("accendi la luce"), None);
        assert_eq!(it.command("stop"), Some(Command::MusicPause));
        assert_eq!(it.command("ferma"), Some(Command::MusicPause));
        assert_eq!(it.command("ferma la musica"), Some(Command::MusicPause));
        assert_eq!(it.command("spegni la radio"), Some(Command::RadioOff));
        assert_eq!(it.command("metti la radio"), Some(Command::RadioOn));
        assert_eq!(
            it.command("timer cinque minuti"),
            Some(Command::TimerStart {
                seconds: 300,
                name: None
            })
        );
        assert_eq!(
            it.command("spegni il timer"),
            Some(Command::TimerCancel { name: None })
        );
        assert_eq!(it.command("spegni lo schermo"), Some(Command::ScreenOff));
        let en = alfred("en");
        for p in [
            "turn on the light",
            "turn off the fire",
            "turn off the fireplace",
            "turn on the fireplace",
            "turn on the rain",
            "play the rain in the kitchen",
            "rain",
            "turn the sounds off in ten minutes",
            "turn the sounds off in two hours",
        ] {
            assert_eq!(en.command(p), None, "{p}");
        }
        assert_eq!(en.command("stop"), Some(Command::MusicPause));
        assert_eq!(en.command("stop the music"), Some(Command::MusicPause));
        assert_eq!(en.command("play the music"), Some(Command::MusicPlay));
        assert_eq!(en.command("turn on the radio"), Some(Command::RadioOn));
        assert_eq!(
            en.command("stop the timer"),
            Some(Command::TimerCancel { name: None })
        );
    }

    /// Every word the sounds' phrases add is in the vocabulary of vosk-model-small-it-0.22 and
    /// vosk-model-small-en-us-0.15 (checked against the word tables in their graph/Gr.fst, as
    /// tools/slim-vosk-model.py reads them, when this was written): listed here so that a change
    /// adding a word shows up and gets checked.
    #[test]
    fn sounds_words_are_the_known_ones() {
        let words = |lang: &str| {
            let g = alfred(lang);
            let mut w = std::collections::BTreeSet::new();
            for (p, c) in &g.phrases {
                if matches!(
                    c,
                    Command::SoundOn { .. }
                        | Command::SoundOff { .. }
                        | Command::SoundsOff
                        | Command::SoundsTimer { .. }
                ) {
                    w.extend(p.split(' ').map(String::from));
                }
            }
            w.into_iter().collect::<Vec<_>>().join(" ")
        };
        assert_eq!(
            words("it"),
            "aggiungi bar bianco caffetteria camino d'estate degli dei del della delle di \
             ferma fra gli grilli i il la le mare metti mezz'ora mezza notte novanta \
             onde pioggia rosa rumore ruscello sessanta sottofondo spegni suoni suono \
             temporale togli tra treno trenta tutti uccelli uccellini un'ora \
             vento e minuti"
                .split_whitespace()
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>()
                .join(" ")
        );
        assert_eq!(
            words("en"),
            "a add all an and background bird birds cafe coffee cricket crickets fireplace half \
             hour in minutes night ninety noise ocean of off on one pink play put rain remove river \
             sea shop sixty sound sounds stop storm stream summer the thirty thunder \
             thunderstorm train turn wave waves white wind"
                .split_whitespace()
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>()
                .join(" ")
        );
    }

    #[test]
    fn alfred_grammars_stay_small() {
        // Vosk compiles the phrase list at start: keep it within reach of the device.
        for lang in ["it", "en", "nl", "de"] {
            let n = alfred(lang).len();
            eprintln!("{lang}: {n} phrases");
            assert!(n < 30_000, "{lang}: {n} phrases");
        }
    }
}
