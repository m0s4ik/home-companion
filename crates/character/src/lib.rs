// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Character packages: `characters/<id>/character.toml` plus `poses/<state>.png` and, optionally,
//! `animations/*.png` (sheets of frames, decoded by [`Sheet::load`]).
//! The format and its rules are in `characters/README.md`; [`load`] applies
//! every rule and returns all the problems at once, so a pull request with a
//! new character gets one complete list.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// The `format` this crate reads.
pub const FORMAT: u32 = 1;
/// Licences accepted for a character's pictures and phrases.
pub const LICENSES: [&str; 3] = ["CC0-1.0", "CC-BY-4.0", "CC-BY-SA-4.0"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum State {
    Idle,
    Listening,
    Thinking,
    Speaking,
    Error,
    Offline,
    TimerFinished,
    /// Night mode (the body's schedule): asleep. Without its own pose the body dims idle.
    Sleeping,
    /// The pages that link Home Assistant: "plug it in".
    Link,
    /// Something longer under way (an update installs, the setup checks and repairs): at work.
    Working,
    /// Such a job went well: satisfied, for a little while.
    Satisfied,
    /// A reflex was done: a nod, for a moment.
    Nod,
}

impl State {
    pub const ALL: [State; 12] = [
        State::Idle,
        State::Listening,
        State::Thinking,
        State::Speaking,
        State::Error,
        State::Offline,
        State::TimerFinished,
        State::Sleeping,
        State::Link,
        State::Working,
        State::Satisfied,
        State::Nod,
    ];

    pub fn name(self) -> &'static str {
        match self {
            State::Idle => "idle",
            State::Listening => "listening",
            State::Thinking => "thinking",
            State::Speaking => "speaking",
            State::Error => "error",
            State::Offline => "offline",
            State::TimerFinished => "timer_finished",
            State::Sleeping => "sleeping",
            State::Link => "link",
            State::Working => "working",
            State::Satisfied => "satisfied",
            State::Nod => "nod",
        }
    }

    /// The pose drawn when this state has none; `None` for the required states.
    pub fn fallback(self) -> Option<State> {
        match self {
            State::Offline
            | State::Sleeping
            | State::Link
            | State::Working
            | State::Satisfied
            | State::Nod => Some(State::Idle),
            // The presenting hand: "here it is" (the error pose looked sorry about the eggs).
            State::TimerFinished => Some(State::Speaking),
            _ => None,
        }
    }

    fn from_name(name: &str) -> Option<State> {
        State::ALL.into_iter().find(|s| s.name() == name)
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// An sRGB colour from `"#rrggbb"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    fn parse(s: &str) -> Option<Rgb> {
        let hex = s
            .strip_prefix('#')
            .filter(|h| h.len() == 6 && h.is_ascii())?;
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
        Some(Rgb(byte(0)?, byte(2)?, byte(4)?))
    }
}

/// x0, y0, x1, y1 in the pose pictures (x1, y1 excluded).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crop {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

impl Crop {
    pub fn width(&self) -> u32 {
        self.x1 - self.x0
    }
    pub fn height(&self) -> u32 {
        self.y1 - self.y0
    }
}

/// The phrases a character says on screen, in one language.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Phrases {
    pub idle: String,
    pub listening: String,
    pub thinking: String,
    pub error: String,
    pub offline: String,
}

#[derive(Clone, Debug)]
pub struct Character {
    pub dir: PathBuf,
    pub id: String,
    pub name: String,
    pub license: String,
    pub authors: Vec<String>,
    pub wake_word: String,
    /// Width and height shared by every pose picture.
    pub pose_size: (u32, u32),
    pub background: Rgb,
    /// Where the mouth is in the idle pose: a double tap there opens the language menu.
    pub mouth: Crop,
    /// The voices that suit the character (`[voice] prefer`), best first: voice ids of any
    /// text-to-speech engine; the first one the engine offers is used when the user chose none.
    pub voices: Vec<String>,
    colors: BTreeMap<State, Rgb>,
    crop: Crop,
    crop_override: BTreeMap<State, Crop>,
    poses: BTreeMap<State, PathBuf>,
    /// In the order of `languages`: the first one is the default.
    phrases: Vec<(String, Phrases)>,
    animations: BTreeMap<String, Animation>,
    /// The sign of the microphone switched off, if the character has one.
    pub lamp: Option<Lamp>,
}

/// A lamp lit while the microphone is off (characters/README.md, "The microphone's lamp"): drawn
/// over the character, whatever it does, always at the same place.
#[derive(Clone, Debug, PartialEq)]
pub struct Lamp {
    pub file: PathBuf,
    /// x0, y0, x1, y1 in the pose pictures, over the idle pose.
    pub rect: [f32; 4],
    /// The frame of the `cord` animation (counted from its first) at which it goes on or off.
    pub pull: u32,
    /// Its glow, a picture of the same size and place: it comes after the lamp and goes before it.
    pub glow: Option<PathBuf>,
    pub cord: Option<LampCord>,
}

/// The cord of the lamp: a picture of the same size and place as the lamp's, which follows the
/// hand in the `cord` animation.
#[derive(Clone, Debug, PartialEq)]
pub struct LampCord {
    pub file: PathBuf,
    /// The y, in the pose pictures, from which it is the knob: over it the cord stretches.
    pub knob: f32,
    /// The frame of the `cord` animation in which the hand closes on the knob.
    pub first: u32,
    /// From there, a frame each while the hand holds it: how far it has moved the knob, x and y.
    pub pull: Vec<[f32; 2]>,
    /// How far the knob swings once let go.
    pub swing: f32,
}

/// The animations a character may have (characters/README.md, "Animations").
pub const ANIMATIONS: [&str; 36] = [
    "loading",
    "wake",
    "idle",
    // More idle gestures, played in turn with `idle` (each from the idle pose and back to it).
    "idle_2",
    "idle_3",
    "idle_4",
    "idle_5",
    // Once, back on the home after a house command went through (a bow).
    "done",
    "listening",
    "thinking",
    "speaking",
    "error",
    "fall_asleep",
    "sleeping",
    "wake_from_sleep",
    // The settings pages: tools out, held now and then, put away.
    "settings_in",
    "settings_hold",
    "settings_out",
    // The "More" page: he looks at its tiles, now and then a blink, then ahead again.
    "more_in",
    "more_hold",
    "more_out",
    // In a loop while Home Assistant cannot be reached.
    "offline",
    // The microphone switched off or on: he pulls the cord of the lamp (`[lamp]`), once.
    "cord",
    // The Home Assistant page: the laptop comes out, is held, typed on while a job runs
    // (`ha_type_in`, `ha_type`, `ha_type_out`) and goes away.
    "ha_in",
    "ha_hold",
    "ha_type_in",
    "ha_type",
    "ha_type_out",
    "ha_out",
    // The moment's poses without a cut: the plug of the link pages and a job gone well (in, a
    // loop while it lasts, out), a reflex's nod (once, idle to idle).
    "link_in",
    "link_hold",
    "link_out",
    "satisfied_in",
    "satisfied_hold",
    "satisfied_out",
    "nod",
];

/// One animation: frames `first..end` of a sheet, shown in `rect` (pose pixels) at `fps`.
#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    pub name: String,
    pub file: PathBuf,
    /// Width and height of one frame in the sheet.
    pub size: (u32, u32),
    pub first: u32,
    pub end: u32,
    pub fps: f32,
    /// Seconds still on the last frame before playing again (the idle animation).
    pub pause: f32,
    /// x0, y0, x1, y1 in the pose pictures: where the frames are drawn (scaled to fill it).
    pub rect: [f32; 4],
    /// The figure without its plate, frame by frame of the whole sheet (`cut`).
    pub cut: Option<PathBuf>,
}

impl Animation {
    pub fn frames(&self) -> u32 {
        self.end - self.first
    }

    /// Seconds to play every frame once.
    pub fn seconds(&self) -> f32 {
        self.frames() as f32 / self.fps
    }
}

impl Character {
    /// Colour of a state (the optional states use their fallback's colour).
    pub fn color(&self, state: State) -> Rgb {
        let mut s = state;
        loop {
            if let Some(c) = self.colors.get(&s) {
                return *c;
            }
            s = s.fallback().expect("required colours are checked by load");
        }
    }

    /// Whether the character has a pose of its own for `state` (no fallback).
    pub fn has_pose(&self, state: State) -> bool {
        self.poses.contains_key(&state)
    }

    /// The picture for a state, after the fallbacks of [`State::fallback`].
    pub fn pose(&self, state: State) -> (&Path, Crop) {
        let mut s = state;
        loop {
            if let Some(p) = self.poses.get(&s) {
                return (p, self.crop_override.get(&s).copied().unwrap_or(self.crop));
            }
            s = s.fallback().expect("required poses are checked by load");
        }
    }

    pub fn languages(&self) -> impl Iterator<Item = &str> {
        self.phrases.iter().map(|(l, _)| l.as_str())
    }

    pub fn animation(&self, name: &str) -> Option<&Animation> {
        self.animations.get(name)
    }

    pub fn animations(&self) -> impl Iterator<Item = &Animation> {
        self.animations.values()
    }

    /// The animation of a state: its own, or its fallback's when the state has no pose of its
    /// own (the ringing timer moves like `error`). `idle` (and the states that fall back to it)
    /// have none here: the body plays `wake` and `idle` by its own rules.
    pub fn state_animation(&self, state: State) -> Option<&Animation> {
        let mut s = state;
        loop {
            if s == State::Idle {
                return None;
            }
            if let Some(a) = self.animations.get(s.name()) {
                return Some(a);
            }
            if self.poses.contains_key(&s) {
                return None;
            }
            s = s.fallback()?;
        }
    }

    /// Phrases in `lang`, or in the first language of the character.
    pub fn phrases(&self, lang: &str) -> &Phrases {
        let found = self.phrases.iter().find(|(l, _)| l == lang);
        &found.unwrap_or(&self.phrases[0]).1
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    format: u32,
    id: String,
    name: String,
    license: String,
    #[serde(default)]
    authors: Vec<String>,
    languages: Vec<String>,
    wake_word: String,
    crop: [u32; 4],
    mouth: [u32; 4],
    #[serde(default)]
    crop_override: BTreeMap<String, [u32; 4]>,
    colors: BTreeMap<String, String>,
    #[serde(default)]
    phrases: BTreeMap<String, Phrases>,
    #[serde(default)]
    animations: BTreeMap<String, RawAnimation>,
    #[serde(default)]
    voice: RawVoice,
    lamp: Option<RawLamp>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLamp {
    file: String,
    rect: [f32; 4],
    #[serde(default)]
    pull: u32,
    glow: Option<String>,
    cord: Option<RawLampCord>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLampCord {
    file: String,
    knob: f32,
    #[serde(default)]
    first: u32,
    #[serde(default)]
    pull: Vec<[f32; 2]>,
    #[serde(default)]
    swing: f32,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawVoice {
    #[serde(default)]
    prefer: Vec<String>,
}

/// The character's preferred voices (`[voice] prefer` in `dir/character.toml`), read without
/// checking the rest of the package: empty when there are none or the file cannot be read.
pub fn preferred_voices(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("character.toml"))
        .ok()
        .and_then(|t| toml::from_str::<toml::Table>(&t).ok())
        .and_then(|t| {
            let list = t.get("voice")?.get("prefer")?.as_array()?.clone();
            Some(
                list.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect(),
            )
        })
        .unwrap_or_default()
}

/// An animation's table, in character.toml and next to a downloaded pose. `frames`: first and end
/// (excluded); nothing here is checked.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawAnimation {
    pub file: String,
    pub size: [u32; 2],
    pub frames: [u32; 2],
    pub fps: f32,
    #[serde(default)]
    pub pause: f32,
    pub rect: [f32; 4],
    #[serde(default)]
    pub cut: Option<String>,
}

impl RawAnimation {
    /// The animation called `name`, its frames in `file`.
    pub fn named(&self, name: &str, file: PathBuf) -> Animation {
        Animation {
            name: name.into(),
            size: (self.size[0], self.size[1]),
            first: self.frames[0],
            end: self.frames[1],
            fps: self.fps,
            pause: self.pause,
            rect: self.rect,
            // Next to the sheet.
            cut: self.cut.as_ref().map(|c| file.with_file_name(c)),
            file,
        }
    }
}

/// Characters the screen fonts carry (characters/README.md, "Text").
/// Keep in step with the subsets of crates/home-companion/tools/make-font-inter.sh.
pub fn printable(c: char) -> bool {
    matches!(c, ' '..='~' | '\u{a0}'..='\u{ff}' | '…' | '–' | '—' | '•')
}

/// Characters a text in `lang` may use: the screen fonts', and for Japanese its own signs too, which
/// the Japanese font carries (kana, the common ideographs, full-width forms).
pub fn printable_in(lang: &str, c: char) -> bool {
    printable(c)
        || lang == "ja"
            && matches!(c, '\u{3000}'..='\u{30ff}' | '\u{4e00}'..='\u{9fff}' | '\u{ff00}'..='\u{ffef}' | '−')
}

/// Loads `dir/character.toml` and checks every rule; `Err` lists all the problems.
pub fn load(dir: &Path) -> Result<Character, Vec<String>> {
    let mut errors = Vec::new();
    let file = dir.join("character.toml");
    let text =
        std::fs::read_to_string(&file).map_err(|e| vec![format!("{}: {e}", file.display())])?;
    let raw: Raw = toml::from_str(&text).map_err(|e| vec![format!("{}: {e}", file.display())])?;

    if raw.format != FORMAT {
        errors.push(format!(
            "format {} (this body reads format {FORMAT})",
            raw.format
        ));
    }
    let dir_name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if raw.id != dir_name {
        errors.push(format!(
            "id \"{}\" is not the directory name \"{dir_name}\"",
            raw.id
        ));
    }
    if raw.id.is_empty()
        || !raw
            .id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        errors.push(format!(
            "id \"{}\": only lowercase letters, digits and '-'",
            raw.id
        ));
    }
    if !LICENSES.contains(&raw.license.as_str()) {
        errors.push(format!(
            "license \"{}\" is not one of {LICENSES:?}",
            raw.license
        ));
    }

    let mut check_text = |what: &str, lang: &str, s: &str| {
        if s.trim().is_empty() {
            errors.push(format!("{what} is empty"));
        }
        if let Some(c) = s.chars().find(|c| !printable_in(lang, *c)) {
            errors.push(format!(
                "{what}: character {c:?} (U+{:04X}) is not in the screen fonts",
                c as u32
            ));
        }
    };
    check_text("name", "", &raw.name);
    check_text("wake_word", "", &raw.wake_word);
    for (lang, p) in &raw.phrases {
        for (key, s) in [
            ("idle", &p.idle),
            ("listening", &p.listening),
            ("thinking", &p.thinking),
            ("error", &p.error),
            ("offline", &p.offline),
        ] {
            check_text(&format!("phrases.{lang}.{key}"), lang, s);
        }
    }
    if raw.languages.is_empty() {
        errors.push("languages is empty".into());
    }
    for lang in &raw.languages {
        if !raw.phrases.contains_key(lang) {
            errors.push(format!("language \"{lang}\" has no [phrases.{lang}]"));
        }
    }
    for lang in raw.phrases.keys() {
        if !raw.languages.contains(lang) {
            errors.push(format!("[phrases.{lang}] is not in languages"));
        }
    }

    let background = Rgb::parse(raw.colors.get("background").map_or("", String::as_str))
        .unwrap_or_else(|| {
            errors.push("colors.background: missing or not \"#rrggbb\"".into());
            Rgb(0, 0, 0)
        });
    let mut colors = BTreeMap::new();
    for (key, value) in &raw.colors {
        if key == "background" {
            continue;
        }
        match (State::from_name(key), Rgb::parse(value)) {
            (Some(s), Some(c)) => {
                colors.insert(s, c);
            }
            (None, _) => errors.push(format!("colors.{key}: not a state")),
            (_, None) => errors.push(format!("colors.{key} = \"{value}\": not \"#rrggbb\"")),
        }
    }

    // Poses: required ones present, optional ones only if the file exists, all the same size.
    let mut poses = BTreeMap::new();
    let mut size: Option<(u32, u32, State)> = None;
    for state in State::ALL {
        let path = dir.join("poses").join(format!("{state}.png"));
        if !path.exists() {
            if state.fallback().is_none() {
                errors.push(format!("poses/{state}.png is missing (required)"));
            }
            continue;
        }
        match png_size(&path) {
            Ok(wh) => match size {
                Some((w, h, first)) if (w, h) != wh => errors.push(format!(
                    "poses/{state}.png is {}x{}, poses/{first}.png is {w}x{h}: all poses must be the same size",
                    wh.0, wh.1
                )),
                None => size = Some((wh.0, wh.1, state)),
                _ => {}
            },
            Err(e) => errors.push(format!("poses/{state}.png: {e}")),
        }
        poses.insert(state, path);
    }
    for state in State::ALL.into_iter().filter(|s| s.fallback().is_none()) {
        if !colors.contains_key(&state) {
            errors.push(format!("colors.{state} is missing (required)"));
        }
    }
    let pose_size = size.map_or((0, 0), |(w, h, _)| (w, h));

    let check_crop = |errors: &mut Vec<String>, what: &str, c: [u32; 4]| {
        let crop = Crop {
            x0: c[0],
            y0: c[1],
            x1: c[2],
            y1: c[3],
        };
        if crop.x0 >= crop.x1
            || crop.y0 >= crop.y1
            || crop.x1 > pose_size.0
            || crop.y1 > pose_size.1
        {
            errors.push(format!(
                "{what} = {c:?} is empty or outside the {}x{} poses",
                pose_size.0, pose_size.1
            ));
        }
        crop
    };
    let crop = check_crop(&mut errors, "crop", raw.crop);
    let mouth = check_crop(&mut errors, "mouth", raw.mouth);
    if mouth.x0 < crop.x0 || mouth.x1 > crop.x1 || mouth.y0 < crop.y0 || mouth.y1 > crop.y1 {
        errors.push(format!("mouth = {:?} is outside crop", raw.mouth));
    }
    let mut crop_override = BTreeMap::new();
    for (key, c) in &raw.crop_override {
        let Some(state) = State::from_name(key) else {
            errors.push(format!("crop_override.{key}: not a state"));
            continue;
        };
        let o = check_crop(&mut errors, &format!("crop_override.{key}"), *c);
        if o.height() != crop.height() {
            errors.push(format!(
                "crop_override.{key}: height {} differs from crop's {}",
                o.height(),
                crop.height()
            ));
        }
        crop_override.insert(state, o);
    }

    let mut animations = BTreeMap::new();
    for (name, a) in &raw.animations {
        let what = format!("animations.{name}");
        if !ANIMATIONS.contains(&name.as_str()) {
            errors.push(format!("{what}: not one of {ANIMATIONS:?}"));
            continue;
        }
        if !(a.fps > 0.0 && a.fps <= 60.0) {
            errors.push(format!("{what}.fps = {}: 1 to 60", a.fps));
        }
        if !(a.pause >= 0.0 && a.pause <= 600.0) {
            errors.push(format!("{what}.pause = {}: 0 to 600 seconds", a.pause));
        }
        let [x0, y0, x1, y1] = a.rect;
        let (pw, ph) = (pose_size.0 as f32, pose_size.1 as f32);
        if !(x0 < x1 && y0 < y1 && x0 >= 0.0 && y0 >= 0.0 && x1 <= pw && y1 <= ph) {
            errors.push(format!(
                "{what}.rect = {:?} is empty or outside the {pw}x{ph} poses",
                a.rect
            ));
        }
        if a.frames[0] >= a.frames[1] {
            errors.push(format!(
                "{what}.frames = {:?}: first, end (end excluded), at least one frame",
                a.frames
            ));
        }
        let file = dir.join(&a.file);
        if a.file.contains("..") || !a.file.starts_with("animations/") {
            errors.push(format!(
                "{what}.file = {:?}: must be in animations/",
                a.file
            ));
        } else {
            match sheet_size(&file) {
                Ok((w, h)) => {
                    let [fw, fh] = a.size;
                    if fw != w || fh == 0 || h % fh != 0 {
                        errors.push(format!(
                            "{what}: {} is {w}x{h}, not frames of {fw}x{fh} stacked",
                            a.file
                        ));
                    } else if a.frames[1] > h / fh {
                        errors.push(format!(
                            "{what}.frames = {:?}: {} has {} frames",
                            a.frames,
                            a.file,
                            h / fh
                        ));
                    }
                }
                Err(e) => errors.push(format!("{what}: {}: {e}", a.file)),
            }
        }
        let a = a.named(name, file);
        if let Some(cut) = &a.cut {
            if cut.parent() != a.file.parent() {
                errors.push(format!("{what}.cut: must be next to its sheet"));
            }
            match (grey_size(cut), sheet_size(&a.file)) {
                (Ok(c), Ok(s)) if c != s => {
                    errors.push(format!("{what}.cut: not the size of {}", a.file.display()))
                }
                (Err(e), _) => errors.push(format!("{what}.cut: {}: {e}", cut.display())),
                _ => {}
            }
        }
        animations.insert(name.clone(), a);
    }

    let lamp = raw.lamp.as_ref().map(|l| {
        let mut size = None;
        let mut picture = |key: &str, file: &str| {
            let path = dir.join(file);
            if file.contains("..") || !file.starts_with("poses/") {
                errors.push(format!("{key} = {file:?}: must be in poses/"));
                return path;
            }
            match png_size(&path) {
                Ok(s) if *size.get_or_insert(s) != s => {
                    errors.push(format!("{key}: {file}: not the size of lamp.file"));
                }
                Ok(_) => {}
                Err(e) => errors.push(format!("lamp: {file}: {e}")),
            }
            path
        };
        let file = picture("lamp.file", &l.file);
        let glow = l.glow.as_ref().map(|f| picture("lamp.glow", f));
        let cord_file = l.cord.as_ref().map(|c| picture("lamp.cord.file", &c.file));
        let [x0, y0, x1, y1] = l.rect;
        let (pw, ph) = (pose_size.0 as f32, pose_size.1 as f32);
        if !(x0 < x1 && y0 < y1 && x0 >= 0.0 && y0 >= 0.0 && x1 <= pw && y1 <= ph) {
            errors.push(format!(
                "lamp.rect = {:?} is empty or outside the {pw}x{ph} poses",
                l.rect
            ));
        }
        if let Some(c) = animations.get("cord")
            && l.pull >= c.end.saturating_sub(c.first)
        {
            errors.push(format!(
                "lamp.pull = {}: animations.cord has {} frames",
                l.pull,
                c.end.saturating_sub(c.first)
            ));
        }
        if let Some(c) = &l.cord {
            if !(c.knob > y0 && c.knob < y1) {
                errors.push(format!("lamp.cord.knob = {}: outside lamp.rect", c.knob));
            }
            // At most as far down as the lamp is tall, never up over half the way to its top.
            let (wide, tall) = (x1 - x0, y1 - y0);
            let near =
                |p: &[f32; 2]| p[0].abs() <= wide && ((y0 - c.knob) / 2.0..=tall).contains(&p[1]);
            if !c.pull.iter().all(near) || !(-wide..=wide).contains(&c.swing) {
                errors.push("lamp.cord: `pull` or `swing` farther than the lamp is big".into());
            }
            if let Some(a) = animations.get("cord")
                && c.first as usize + c.pull.len() > a.end.saturating_sub(a.first) as usize
            {
                errors.push("lamp.cord.pull goes on after animations.cord's last frame".into());
            }
        }
        Lamp {
            file,
            rect: l.rect,
            pull: l.pull,
            glow,
            cord: l.cord.as_ref().zip(cord_file).map(|(c, file)| LampCord {
                file,
                knob: c.knob,
                first: c.first,
                pull: c.pull.clone(),
                swing: c.swing,
            }),
        }
    });
    if lamp.is_none() && animations.contains_key("cord") {
        errors.push("animations.cord: there is no [lamp] to pull the cord of".into());
    }

    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(Character {
        dir: dir.to_path_buf(),
        id: raw.id,
        name: raw.name,
        license: raw.license,
        authors: raw.authors,
        wake_word: raw.wake_word,
        pose_size,
        background,
        mouth,
        voices: raw.voice.prefer,
        colors,
        crop,
        crop_override,
        poses,
        phrases: raw
            .languages
            .iter()
            .map(|l| (l.clone(), raw.phrases[l].clone()))
            .collect(),
        animations,
        lamp,
    })
}

/// Where the figure stands in a pose: top of the head, bottom of the feet and
/// the horizontal centre of the feet (pixels that differ from the background).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Figure {
    pub top: u32,
    pub bottom: u32,
    pub feet_centre: f32,
}

/// Finds the figure in a pose picture: pixels more than `THRESHOLD` away from
/// `background` in any channel; the feet are the lowest 12% of the figure.
pub fn figure(path: &Path, background: Rgb) -> Result<Figure, String> {
    const THRESHOLD: i16 = 24;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut data = vec![0; reader.output_buffer_size().ok_or("png too large")?];
    let info = reader.next_frame(&mut data).map_err(|e| e.to_string())?;
    let (w, h, ch) = (
        info.width as usize,
        info.height as usize,
        info.color_type.samples(),
    );
    let bg = [
        background.0 as i16,
        background.1 as i16,
        background.2 as i16,
    ];
    let is_figure = |x: usize, y: usize| {
        let p = &data[y * info.line_size + x * ch..];
        let alpha = if ch == 4 { p[3] } else { 255 };
        alpha > 128 && (0..3).any(|i| (p[i] as i16 - bg[i]).abs() > THRESHOLD)
    };
    let rows: Vec<bool> = (0..h).map(|y| (0..w).any(|x| is_figure(x, y))).collect();
    let top = rows
        .iter()
        .position(|r| *r)
        .ok_or("no figure found (all background)")?;
    let bottom = rows.iter().rposition(|r| *r).unwrap_or(top);
    let feet_from = bottom - (bottom - top) * 12 / 100;
    let (mut left, mut right) = (w, 0);
    for y in feet_from..=bottom {
        for x in 0..w {
            if is_figure(x, y) {
                left = left.min(x);
                right = right.max(x);
            }
        }
    }
    Ok(Figure {
        top: top as u32,
        bottom: bottom as u32,
        feet_centre: (left + right) as f32 / 2.0,
    })
}

/// The rule "same place and same scale in every pose" (characters/README.md):
/// every pose without its own crop has the idle figure's height within 2%, its
/// feet at the same height and centre within 1.5% of the picture height. A `sleeping` pose
/// reached through a `fall_asleep` animation is exempt: the animation carries the figure there
/// (Alfred, asleep, stands a little lower and smaller).
/// Separate from [`load`] because it decodes every picture (slow on the device).
pub fn check_alignment(c: &Character) -> Vec<String> {
    let mut errors = Vec::new();
    let (idle_path, _) = c.pose(State::Idle);
    let idle = match figure(idle_path, c.background) {
        Ok(f) => f,
        Err(e) => return vec![format!("poses/idle.png: {e}")],
    };
    let tolerance = c.pose_size.1 as f32 * 0.015;
    let idle_height = (idle.bottom - idle.top) as f32;
    for (state, path) in &c.poses {
        if *state == State::Idle
            || c.crop_override.contains_key(state)
            || (*state == State::Sleeping && c.animations.contains_key("fall_asleep"))
        {
            continue;
        }
        let f = match figure(path, c.background) {
            Ok(f) => f,
            Err(e) => {
                errors.push(format!("poses/{state}.png: {e}"));
                continue;
            }
        };
        let height = (f.bottom - f.top) as f32;
        if (height / idle_height - 1.0).abs() > 0.02 {
            errors.push(format!(
                "poses/{state}.png: the figure is {height} px tall, in idle {idle_height} px (scale it by {:.3})",
                idle_height / height
            ));
        }
        if (f.bottom as f32 - idle.bottom as f32).abs() > tolerance {
            errors.push(format!(
                "poses/{state}.png: the feet end at y {}, in idle at y {}",
                f.bottom, idle.bottom
            ));
        }
        if (f.feet_centre - idle.feet_centre).abs() > tolerance {
            errors.push(format!(
                "poses/{state}.png: the feet are centred on x {}, in idle on x {}",
                f.feet_centre, idle.feet_centre
            ));
        }
    }
    errors
}

/// Width and height of a PNG, which must be 8 bits per channel, RGB or RGBA.
fn png_size(path: &Path) -> Result<(u32, u32), String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .map_err(|e| e.to_string())?;
    let info = reader.info();
    if info.bit_depth != png::BitDepth::Eight
        || !matches!(info.color_type, png::ColorType::Rgb | png::ColorType::Rgba)
    {
        return Err(format!(
            "{:?} {:?}: must be 8-bit RGB or RGBA",
            info.color_type, info.bit_depth
        ));
    }
    Ok((info.width, info.height))
}

/// Width and height of a sheet's cut-out, which must be an 8-bit grey PNG.
fn grey_size(path: &Path) -> Result<(u32, u32), String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .map_err(|e| e.to_string())?;
    let info = reader.info();
    if (info.color_type, info.bit_depth) != (png::ColorType::Grayscale, png::BitDepth::Eight) {
        return Err("must be 8-bit grey".into());
    }
    Ok((info.width, info.height))
}

/// Width and height of an animation sheet, which must be an 8-bit RGBA PNG.
fn sheet_size(path: &Path) -> Result<(u32, u32), String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .map_err(|e| e.to_string())?;
    let info = reader.info();
    if info.bit_depth != png::BitDepth::Eight
        || info.color_type != png::ColorType::Rgba
        || info.interlaced
    {
        return Err(format!(
            "{:?} {:?}: must be 8-bit RGBA, not interlaced",
            info.color_type, info.bit_depth
        ));
    }
    Ok((info.width, info.height))
}

/// A run of changed pixels: `len` pixels from pixel index `start` (row-major).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub start: u32,
    pub len: u32,
}

/// What changes from one frame to the next: runs of pixels and their RGBA values.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Delta {
    pub runs: Vec<Run>,
    /// RGBA, 4 bytes per pixel of `runs`, in order.
    pub pixels: Vec<u8>,
    /// First and last row touched (inclusive); None when nothing changes.
    pub rows: Option<(u32, u32)>,
}

impl Delta {
    /// Writes the changed pixels into an RGBA frame of `width` pixels per row.
    pub fn apply(&self, frame: &mut [u8]) {
        let mut p = 0;
        for r in &self.runs {
            let (at, n) = (r.start as usize * 4, r.len as usize * 4);
            frame[at..at + n].copy_from_slice(&self.pixels[p..p + n]);
            p += n;
        }
    }

    fn bytes(&self) -> usize {
        self.pixels.len() + self.runs.len() * std::mem::size_of::<Run>()
    }
}

/// RGBA pixels within `tolerance` (per channel) of `bg` become exactly `bg`.
pub fn flatten(rgba: &mut [u8], bg: Rgb, tolerance: u8) {
    for p in rgba.as_chunks_mut::<4>().0 {
        if p[0].abs_diff(bg.0) <= tolerance
            && p[1].abs_diff(bg.1) <= tolerance
            && p[2].abs_diff(bg.2) <= tolerance
        {
            p[0] = bg.0;
            p[1] = bg.1;
            p[2] = bg.2;
        }
    }
}

/// A decoded animation sheet (characters/README.md, "Animations"): frame 0 complete, every
/// other frame as the pixels that change from the previous one. In memory only the changes are
/// kept (Alfred: 1-6 % of the pixels per frame), so every animation stays loaded.
#[derive(Clone, Debug)]
pub struct Sheet {
    pub width: u32,
    pub height: u32,
    /// `frames[0]` covers every pixel.
    pub frames: Vec<Delta>,
}

impl Sheet {
    /// Decodes a sheet of `size` frames row by row (the whole sheet is never in memory). Fails if
    /// frame 0 is not opaque or an alpha is neither 0 nor 255.
    pub fn load(path: &Path, size: (u32, u32)) -> Result<Sheet, String> {
        let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut reader = png::Decoder::new(std::io::BufReader::new(file))
            .read_info()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let (w, h) = (reader.info().width, reader.info().height);
        let (fw, fh) = size;
        if reader.info().color_type != png::ColorType::Rgba
            || reader.info().bit_depth != png::BitDepth::Eight
            || reader.info().interlaced
        {
            return Err(format!(
                "{}: must be 8-bit RGBA, not interlaced",
                path.display()
            ));
        }
        if w != fw || fh == 0 || h % fh != 0 {
            return Err(format!(
                "{}: {w}x{h} is not frames of {fw}x{fh} stacked",
                path.display()
            ));
        }
        let mut frames = Vec::with_capacity((h / fh) as usize);
        let mut delta = Delta::default();
        let mut y = 0u32;
        while let Some(row) = reader
            .next_row()
            .map_err(|e| format!("{}: {e}", path.display()))?
        {
            let data = row.data();
            let (frame, fy) = (y / fh, y % fh);
            let mut x = 0u32;
            while x < w {
                let a = data[x as usize * 4 + 3];
                if a != 0 && a != 255 {
                    return Err(format!(
                        "{}: frame {frame}, pixel {x},{fy}: alpha {a} (0 or 255)",
                        path.display()
                    ));
                }
                if a == 0 {
                    if frame == 0 {
                        return Err(format!(
                            "{}: frame 0 must be opaque (pixel {x},{fy})",
                            path.display()
                        ));
                    }
                    x += 1;
                    continue;
                }
                let start = x;
                while x < w && data[x as usize * 4 + 3] == 255 {
                    x += 1;
                }
                delta.runs.push(Run {
                    start: fy * fw + start,
                    len: x - start,
                });
                delta
                    .pixels
                    .extend_from_slice(&data[start as usize * 4..x as usize * 4]);
                delta.rows = Some(delta.rows.map_or((fy, fy), |(a, _)| (a, fy)));
            }
            y += 1;
            if y.is_multiple_of(fh) {
                delta.runs.shrink_to_fit();
                delta.pixels.shrink_to_fit();
                frames.push(std::mem::take(&mut delta));
            }
        }
        Ok(Sheet {
            width: fw,
            height: fh,
            frames,
        })
    }

    /// Bytes held for the frames.
    pub fn bytes(&self) -> usize {
        self.frames.iter().map(Delta::bytes).sum()
    }

    /// Pixels within `tolerance` (per channel) of `bg` become exactly `bg`, in every frame (the
    /// body does the same to the poses, so the pictures' plates match the window).
    pub fn flatten(&mut self, bg: Rgb, tolerance: u8) {
        for d in &mut self.frames {
            flatten(&mut d.pixels, bg, tolerance);
        }
    }

    /// Frame `index` complete (RGBA), applying the changes from frame 0.
    pub fn frame(&self, index: usize) -> Vec<u8> {
        let mut f = vec![0; (self.width * self.height * 4) as usize];
        for d in &self.frames[..=index] {
            d.apply(&mut f);
        }
        f
    }
}

/// Decodes every animation sheet of a character (slow on the device: the body decodes them in
/// a thread; here for the check of a pull request).
pub fn check_animations(c: &Character) -> Vec<String> {
    let mut errors = Vec::new();
    for a in c.animations() {
        if let Err(e) = Sheet::load(&a.file, a.size) {
            errors.push(format!("animations.{}: {e}", a.name));
        }
    }
    errors
}

/// The `characters/` directory of this repository.
pub fn repo_characters() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../characters")
}

#[cfg(test)]
mod tests;
