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
    /// So much more on the timer that rings first (None) or on the one with this name.
    TimerAdd {
        seconds: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Pause it.
    TimerPause {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// A paused one goes on.
    TimerResume {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// A one-time alarm at this time of day.
    AlarmSet {
        hour: u8,
        minute: u8,
    },
    /// The same, waking with the radio ("svegliami alle sette con la radio").
    AlarmSetRadio {
        hour: u8,
        minute: u8,
    },
    /// Cancel the next alarm; one that repeats is skipped once.
    AlarmCancel,
    /// The same for the one at this time ("cancella la sveglia delle sette"), which may be twelve
    /// hours later (19:00).
    AlarmCancelAt {
        hour: u8,
        minute: u8,
    },
    /// The next alarm does not ring this time; the ones after it do.
    AlarmSkip,
    /// The same for all those of the next 24 hours ("domani non svegliarmi").
    AlarmSkipTomorrow,
    /// The alarms that are on ("che sveglie ho?").
    AlarmList,
    /// What was ringing rings again after this long; None: as long as usual.
    Snooze {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        minutes: Option<u32>,
    },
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
    /// The time, the weather and what the day has ("buongiorno").
    GoodMorning,
    /// The agenda's page opens ("mostra l'agenda").
    AgendaShow,
    /// The internet radio on: the station current, else the last one played, else the first
    /// favourite ("radio", "metti la radio"); nothing changes when it already plays.
    RadioOn,
    /// The next favourite station ("cambia stazione").
    RadioNext,
    /// The radio off ("spegni la radio"); AirPlay's music is left alone.
    RadioOff,
    /// The newest bulletin of the news ("le notizie").
    News,
    /// The music that plays, the radio too, off in so many minutes (one of [`SLEEP_MINUTES`]);
    /// None: it stays on ("lascia accesa la radio").
    MusicTimer {
        minutes: Option<u32>,
    },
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
    /// The recipe on the screen, only while one is open: its next step ("avanti").
    RecipeNext,
    /// The step before ("indietro").
    RecipeBack,
    /// A timer for the minutes of the step shown ("avvia il timer").
    RecipeTimer,
    /// The list of ingredients ("ingredienti").
    RecipeIngredients,
    /// The recipe is put away ("chiudi la ricetta").
    RecipeClose,
}

pub use crate::slots::{SLEEP_MINUTES, SNOOZE_MINUTES};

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
/// `{whole_duration}`, `{sleep}` (the durations of [`SLEEP_MINUTES`]), `{snooze}` (those of
/// [`SNOOZE_MINUTES`]), `{time}`, `{time:of}` (as an alarm is named by its time), `{time:five}` (every five minutes), `{percent}`,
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
    let durations = ["{duration}", "{whole_duration}", "{sleep}", "{snooze}"];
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
        "{snooze}",
        slots
            .snooze
            .iter()
            .map(|(s, v)| (s.clone(), bind(Some(*v), None, None)))
            .collect(),
    );
    cross(
        "{time:of}",
        slots
            .times_of
            .iter()
            .map(|(s, v)| (s.clone(), bind(None, Some(*v), None)))
            .collect(),
    );
    cross(
        "{time:five}",
        slots
            .times_five
            .iter()
            .map(|(s, v)| (s.clone(), bind(None, Some(*v), None)))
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
        "alarm_skip" => plain(&b, Command::AlarmSkip)?,
        "alarm_skip_tomorrow" => plain(&b, Command::AlarmSkipTomorrow)?,
        "alarm_list" => plain(&b, Command::AlarmList)?,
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
        "good_morning" => plain(&b, Command::GoodMorning)?,
        "agenda_show" => plain(&b, Command::AgendaShow)?,
        "recipe_next" => plain(&b, Command::RecipeNext)?,
        "recipe_back" => plain(&b, Command::RecipeBack)?,
        "recipe_timer" => plain(&b, Command::RecipeTimer)?,
        "recipe_ingredients" => plain(&b, Command::RecipeIngredients)?,
        "recipe_close" => plain(&b, Command::RecipeClose)?,
        "radio_on" => plain(&b, Command::RadioOn)?,
        "radio_next" => plain(&b, Command::RadioNext)?,
        "radio_off" => plain(&b, Command::RadioOff)?,
        "news" => plain(&b, Command::News)?,
        "sound_on" => Command::SoundOn {
            sound: only_sound(&b)?,
        },
        "sound_off" => Command::SoundOff {
            sound: only_sound(&b)?,
        },
        "sounds_off" => plain(&b, Command::SoundsOff)?,
        "music_stays" => plain(&b, Command::MusicTimer { minutes: None })?,
        "sounds_timer" | "music_timer" => match b {
            Bound {
                duration: Some(d),
                time: None,
                percent: None,
                name: None,
                sound: None,
            } if d % 60 == 0 && SLEEP_MINUTES.contains(&((d / 60) as u32)) => {
                let minutes = (d / 60) as u32;
                match name {
                    "music_timer" => Command::MusicTimer {
                        minutes: Some(minutes),
                    },
                    _ => Command::SoundsTimer { minutes },
                }
            }
            _ => return Err("needs a {sleep} only".into()),
        },
        "timer_cancel" if named(&b) => Command::TimerCancel { name: b.name },
        "timer_left" if named(&b) => Command::TimerLeft { name: b.name },
        "timer_pause" if named(&b) => Command::TimerPause { name: b.name },
        "timer_resume" if named(&b) => Command::TimerResume { name: b.name },
        "timer_start" | "timer_add" => match b {
            Bound {
                duration: Some(seconds),
                time: None,
                percent: None,
                name: n,
                sound: None,
            } if name == "timer_add" => Command::TimerAdd { seconds, name: n },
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
        "snooze" => match b {
            Bound {
                duration,
                time: None,
                percent: None,
                name: None,
                sound: None,
            } => Command::Snooze {
                minutes: duration.map(|d| (d / 60) as u32),
            },
            _ => return Err("takes a {snooze} only".into()),
        },
        "alarm_set" | "alarm_set_radio" | "alarm_cancel_at" => match b {
            Bound {
                time: Some((hour, minute)),
                duration: None,
                percent: None,
                name: None,
                sound: None,
            } if name == "alarm_cancel_at" => Command::AlarmCancelAt { hour, minute },
            Bound {
                time: Some((hour, minute)),
                duration: None,
                percent: None,
                name: None,
                sound: None,
            } if name == "alarm_set_radio" => Command::AlarmSetRadio { hour, minute },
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
        "timer_cancel" | "timer_left" | "timer_pause" | "timer_resume" => {
            return Err("takes a {name:...} only".into());
        }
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
        .map(|c| match crate::text::unaccented(c) {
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
mod tests;
