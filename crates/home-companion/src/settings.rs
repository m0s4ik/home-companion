// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What the user chose: `<state_dir>/settings.toml`, `language = "it"` (the same small file
//! companion-sim writes), `volume = 40` (percent, set with the volume keys) and
//! `[casa_home_button] edge = "right", offset = 720` (where the user dragged the home button
//! of "Casa": an edge and the offset along it, in the view's logical pixels),
//! `ha_url = "http://ha.example:8123"` (Home Assistant picked on the first-start page
//! when the configuration has no `[home_assistant] url`), `[assistant]` (the AI, speech-to-text
//! and voice chosen on the Home Assistant page), `wake_sensitivity = "more"` (how readily the
//! character answers to his wake word: less, normal, more), `listen_sound = "never"` (the sound
//! that says he listens: always, auto, never), `conversation_mode = true` (he listens again after
//! every spoken answer, not only after a question of his), `conversation_max = 3` (how many
//! times in a row), `voice_offset = 1` (his voice, in steps from the volume) and `night_cap = 30`
//! (what it is held under at night, in percent; 0 nothing).

mod widgets;

use std::path::{Path, PathBuf};

use crate::alarms::{Manner, SNOOZES, SUNRISES};

/// Settings → the sound that says he listens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ListenSound {
    /// As soon as he listens: after the wake word, over the first words of who goes on.
    Always,
    /// After the wake word only to who stops there (core/listen_sound.rs); at once when he opens
    /// the microphone himself, or for Talk: nobody has spoken yet.
    #[default]
    Auto,
    /// Only the screen says it.
    Never,
}

impl ListenSound {
    pub const ALL: [ListenSound; 3] = [ListenSound::Always, ListenSound::Auto, ListenSound::Never];

    /// The value in settings.toml.
    pub fn key(self) -> &'static str {
        match self {
            ListenSound::Always => "always",
            ListenSound::Auto => "auto",
            ListenSound::Never => "never",
        }
    }

    pub fn from_key(key: &str) -> Option<ListenSound> {
        Self::ALL.into_iter().find(|s| s.key() == key)
    }

    /// 0, 1, 2: the screen's stepper.
    pub fn step(self) -> i32 {
        self as i32
    }

    /// From the stepper's value, clamped.
    pub fn from_step(step: i32) -> ListenSound {
        Self::ALL[step.clamp(0, 2) as usize]
    }
}

/// Settings → how readily the character answers to his wake word: a step around the cutoff the
/// detector was made with (the configuration's `wake_word.cutoff`, else the model's manifest).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WakeSensitivity {
    /// Fewer false wakes (a loud room, a television): the cutoff 0.02 higher.
    Less,
    #[default]
    Normal,
    /// For an accent or a soft voice: the cutoff 0.04 lower. A Dutch "Oké Alfred" scored
    /// 0.92-0.96 against the manifest's 0.96 (near misses in the log, on one device).
    More,
}

impl WakeSensitivity {
    /// The value in settings.toml.
    pub fn key(self) -> &'static str {
        match self {
            WakeSensitivity::Less => "less",
            WakeSensitivity::Normal => "normal",
            WakeSensitivity::More => "more",
        }
    }

    pub fn from_key(key: &str) -> Option<WakeSensitivity> {
        match key {
            "less" => Some(WakeSensitivity::Less),
            "normal" => Some(WakeSensitivity::Normal),
            "more" => Some(WakeSensitivity::More),
            _ => None,
        }
    }

    /// -1, 0, 1: the screen's stepper.
    pub fn step(self) -> i32 {
        match self {
            WakeSensitivity::Less => -1,
            WakeSensitivity::Normal => 0,
            WakeSensitivity::More => 1,
        }
    }

    /// From the stepper's value, clamped.
    pub fn from_step(step: i32) -> WakeSensitivity {
        match step {
            i32::MIN..=-1 => WakeSensitivity::Less,
            0 => WakeSensitivity::Normal,
            _ => WakeSensitivity::More,
        }
    }

    /// The cutoff for a detector made with `base`. Raising never goes past 0.99 (at 1.0 nothing
    /// is ever heard) unless `base` already is.
    pub fn cutoff(self, base: f32) -> f32 {
        match self {
            WakeSensitivity::Less => (base + 0.02).min(0.99).max(base),
            WakeSensitivity::Normal => base,
            WakeSensitivity::More => (base - 0.04).max(0.0),
        }
    }
}

/// An entity id of one of `domains`: `domain.object_id`, lower case letters, digits, `_`.
pub fn valid_entity(id: &str, domains: &[&str]) -> bool {
    let Some((d, o)) = id.split_once('.') else {
        return false;
    };
    domains.contains(&d)
        && !o.is_empty()
        && o.len() <= 128
        && o.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// A widget page's name as given from the browser: one line, cleaned, at most
/// [`crate::ui::widgets::MAX_PAGE_NAME`] characters ("" none).
pub fn clean_page_name(name: &str) -> String {
    crate::feeds::clean_name(name)
        .chars()
        .take(crate::ui::widgets::MAX_PAGE_NAME)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Conversation mode's windows in a row: the stepper's ends and where it starts.
pub const CONVERSATION_MAX_MIN: u32 = 1;
pub const CONVERSATION_MAX_MAX: u32 = 10;
pub const CONVERSATION_MAX_DEFAULT: u32 = 3;

#[derive(Debug, Clone)]
pub struct Settings {
    pub path: PathBuf,
}

impl Settings {
    pub fn in_dir(state_dir: &Path) -> Settings {
        Settings {
            path: state_dir.join("settings.toml"),
        }
    }

    /// Settings in a file of any name (a test's that cannot be written).
    #[cfg(test)]
    pub(crate) fn in_file(path: PathBuf) -> Settings {
        Settings { path }
    }

    pub fn language(&self) -> Option<String> {
        self.table()?
            .get("language")?
            .as_str()
            .filter(|l| !l.is_empty())
            .map(String::from)
    }

    /// Home Assistant's address picked on the first-start page (the configuration's wins).
    pub fn ha_url(&self) -> Option<String> {
        self.table()?
            .get("ha_url")?
            .as_str()
            .filter(|u| !u.is_empty())
            .map(String::from)
    }

    pub fn save_ha_url(&self, url: &str) -> std::io::Result<()> {
        self.save("ha_url", url.into())?;
        log::info!(event = "ha_url", url = url; "Home Assistant {url} saved in {}", self.path.display());
        Ok(())
    }

    /// The room this device is in (`[room]`), chosen on the screen among Home Assistant's areas.
    pub fn room(&self) -> Option<Room> {
        let t = self.table()?.get("room")?.as_table()?.clone();
        let get = |k: &str| t.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        Some(Room {
            id: get("id"),
            name: get("name"),
            called: get("called"),
        })
        .filter(|r| !r.id.is_empty())
    }

    pub fn save_room(&self, r: &Room) -> std::io::Result<()> {
        let mut t = toml::Table::new();
        for (k, v) in [("id", &r.id), ("name", &r.name), ("called", &r.called)] {
            t.insert(k.into(), v.as_str().into());
        }
        self.save("room", t.into())
    }

    /// "Set up" pressed with the room's question left without a choice: the plain name is wanted.
    pub fn save_room_left_out(&self, on: bool) {
        if self.room_left_out() != on {
            self.save_logged("room_left_out", on.into());
        }
    }

    pub fn room_left_out(&self) -> bool {
        self.flag("room_left_out").unwrap_or(false)
    }

    /// Back on Home Assistant's page after the next start (its first setup goes on there).
    pub fn save_ha_resume(&self, on: bool) {
        self.save_logged("ha_resume", on.into());
    }

    pub fn ha_resume(&self) -> bool {
        self.flag("ha_resume").unwrap_or(false)
    }

    /// The empty board explained itself once.
    pub fn save_board_intro_seen(&self) {
        self.save_logged("board_intro_seen", true.into());
    }

    pub fn board_intro_seen(&self) -> bool {
        self.flag("board_intro_seen").unwrap_or(false)
    }

    fn table(&self) -> Option<toml::Table> {
        let text = std::fs::read_to_string(&self.path).ok()?;
        toml::from_str(&text)
            .map_err(|e| log::warn!("{}: {e}", self.path.display()))
            .ok()
    }

    /// The saved volume in percent (0-100).
    pub fn volume(&self) -> Option<u8> {
        let v = self.table()?.get("volume")?.as_integer()?;
        u8::try_from(v).ok().filter(|v| *v <= 100)
    }

    pub fn save_volume(&self, percent: u8) {
        if let Err(e) = self.save("volume", (percent as i64).into()) {
            log::warn!("{}: {e}", self.path.display());
        }
    }

    /// Settings → Volume: his voice, in steps from the volume (0: the same).
    pub fn voice_offset(&self) -> i8 {
        let v = self.number("voice_offset").unwrap_or(0);
        let most = i64::from(crate::volume::VOICE_STEPS);
        v.clamp(-most, most) as i8
    }

    pub fn save_voice_offset(&self, steps: i8) {
        self.save_logged("voice_offset", i64::from(steps).into());
    }

    /// Settings → Volume: what his voice is held under at night, in percent (0: nothing).
    pub fn night_cap(&self) -> u8 {
        (self.number("night_cap"))
            .and_then(|v| u8::try_from(v).ok())
            .filter(|v| crate::volume::NIGHT_CAPS.contains(v))
            .unwrap_or(0)
    }

    pub fn save_night_cap(&self, percent: u8) {
        self.save_logged("night_cap", i64::from(percent).into());
    }

    fn number(&self, key: &str) -> Option<i64> {
        self.table()?.get(key)?.as_integer()
    }

    /// Where the user left "Casa"'s home button: (edge, offset), unchecked.
    pub fn casa_home_button(&self) -> Option<(String, f32)> {
        let t = self.table()?;
        let b = t.get("casa_home_button")?.as_table()?;
        let edge = b.get("edge")?.as_str()?.to_string();
        let offset = b
            .get("offset")
            .and_then(|o| o.as_float().or_else(|| o.as_integer().map(|i| i as f64)))?;
        Some((edge, offset as f32))
    }

    pub fn save_casa_home_button(&self, edge: &str, offset: f32) {
        let mut b = toml::Table::new();
        b.insert("edge".into(), edge.into());
        b.insert("offset".into(), (offset.round() as i64).into());
        if let Err(e) = self.save("casa_home_button", b.into()) {
            log::warn!("{}: {e}", self.path.display());
        }
    }

    /// Sets one key, keeping the others (written to a temporary file, then renamed).
    /// Night mode (Settings → Screen): on, start hour, end hour; by default 23 to 7.
    pub fn night(&self) -> (bool, u32, u32) {
        let t = self
            .table()
            .and_then(|t| t.get("night")?.as_table().cloned());
        let get = |k: &str, d: i64| {
            t.as_ref()
                .and_then(|t| t.get(k)?.as_integer())
                .unwrap_or(d)
                .rem_euclid(24) as u32
        };
        let on = t
            .as_ref()
            .and_then(|t| t.get("on")?.as_bool())
            .unwrap_or(true);
        (on, get("start", 23), get("end", 7))
    }

    pub fn save_night(&self, on: bool, start: u32, end: u32) {
        let mut n = toml::Table::new();
        n.insert("on".into(), on.into());
        n.insert("start".into(), (start as i64).into());
        n.insert("end".into(), (end as i64).into());
        self.save_logged("night", n.into());
    }

    /// How the alarms wake somebody: a table of its own, each key by itself (a version that does
    /// not know one keeps it).
    pub fn alarms(&self) -> Manner {
        let t = self
            .table()
            .and_then(|t| t.get("alarms")?.as_table().cloned())
            .unwrap_or_default();
        let one_of = |k: &str, all: &[u32], d: u32| {
            (t.get(k).and_then(|v| v.as_integer()))
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| all.contains(n))
                .unwrap_or(d)
        };
        let d = Manner::default();
        Manner {
            sunrise: one_of("sunrise", &SUNRISES, d.sunrise),
            snooze: one_of("snooze", &SNOOZES, d.snooze),
            rising: (t.get("rising").and_then(|v| v.as_bool())).unwrap_or(d.rising),
            morning: (t.get("morning").and_then(|v| v.as_bool())).unwrap_or(d.morning),
        }
    }

    pub fn save_alarms(&self, m: Manner) {
        let mut t = self
            .table()
            .and_then(|t| t.get("alarms")?.as_table().cloned())
            .unwrap_or_default();
        t.insert("snooze".into(), (m.snooze as i64).into());
        t.insert("rising".into(), m.rising.into());
        t.insert("morning".into(), m.morning.into());
        t.insert("sunrise".into(), (m.sunrise as i64).into());
        self.save_logged("alarms", t.into());
    }

    /// The local day of the last good morning (core/morning.rs; "" = none).
    pub fn good_morning(&self) -> String {
        let day = self
            .table()
            .and_then(|t| Some(t.get("good_morning")?.as_str()?.to_string()));
        day.unwrap_or_default()
    }

    pub fn save_good_morning(&self, day: &str) {
        self.save_logged("good_morning", day.into());
    }

    /// Settings → "Salva le conversazioni" (history.rs); on by default.
    pub fn keep_conversations(&self) -> bool {
        self.flag("keep_conversations").unwrap_or(true)
    }

    pub fn save_keep_conversations(&self, keep: bool) {
        self.save_logged("keep_conversations", keep.into());
    }

    /// Settings → Language and voice → Memory: the brain learns and remembers (`memory` of its
    /// `ha.token`); on by default. Off, what it knows stays stored.
    pub fn memory(&self) -> bool {
        self.flag("memory").unwrap_or(true)
    }

    pub fn save_memory(&self, on: bool) {
        self.save_logged("memory", on.into());
        crate::brain_link::TOKEN_NOW.ring();
    }

    /// What the brain is told of the memory and of who answers: the memory's switch, and whether the
    /// device's own agent does. None: the file is there and cannot be read, so it is not known (a
    /// memory switched off is not switched on by a broken file).
    pub fn for_the_brain(&self) -> (Option<bool>, Option<bool>) {
        let t = match std::fs::read_to_string(&self.path) {
            Ok(text) => match toml::from_str::<toml::Table>(&text) {
                Ok(t) => t,
                Err(e) => {
                    log::warn!("{}: {e}", self.path.display());
                    return (None, None);
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Some(true), Some(true)),
            Err(e) => {
                log::warn!("{}: {e}", self.path.display());
                return (None, None);
            }
        };
        let memory = t.get("memory").map_or(Some(true), toml::Value::as_bool);
        let pipeline = t.get("assistant").and_then(|a| a.get("pipeline"));
        let own = pipeline.is_none_or(|p| p.as_str().is_some_and(str::is_empty));
        (memory, Some(own))
    }

    /// Settings → Screen → "Home compatta": the clock higher and four cards; off by default.
    pub fn home_compact(&self) -> bool {
        self.flag("home_compact").unwrap_or(false)
    }

    pub fn save_home_compact(&self, on: bool) {
        self.save_logged("home_compact", on.into());
    }

    /// Settings → Screen → Home → "Without the big buttons": a touch on the character talks; off by default.
    pub fn home_bare(&self) -> bool {
        self.flag("home_bare").unwrap_or(false)
    }

    pub fn save_home_bare(&self, on: bool) {
        self.save_logged("home_bare", on.into());
    }

    /// Settings → "Conversation mode": after every spoken answer the microphone opens again for
    /// a few seconds without the wake word (core.rs, `[conversation]` of the configuration);
    /// off by default.
    pub fn conversation_mode(&self) -> bool {
        self.flag("conversation_mode").unwrap_or(false)
    }

    pub fn save_conversation_mode(&self, on: bool) {
        self.save_logged("conversation_mode", on.into());
    }

    /// Settings → how many times in a row conversation mode listens again before the wake word
    /// is needed (a television must not keep a conversation going): 1 to 10, 3 by default.
    pub fn conversation_max(&self) -> u32 {
        self.table()
            .and_then(|t| t.get("conversation_max")?.as_integer())
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| (CONVERSATION_MAX_MIN..=CONVERSATION_MAX_MAX).contains(n))
            .unwrap_or(CONVERSATION_MAX_DEFAULT)
    }

    pub fn save_conversation_max(&self, times: u32) {
        self.save_logged("conversation_max", (times as i64).into());
    }

    /// Updates (Settings → Info): offer the release candidates too; None = as the configuration
    /// says (`[update] prerelease`).
    pub fn update_prerelease(&self) -> Option<bool> {
        self.flag("update_prerelease")
    }

    pub fn save_update_prerelease(&self, on: bool) {
        self.save_logged("update_prerelease", on.into());
    }

    /// Settings → Access from the browser (the panel): `[panel] on`; off by default.
    pub fn panel_on(&self) -> bool {
        self.table()
            .and_then(|t| t.get("panel")?.as_table()?.get("on")?.as_bool())
            .unwrap_or(false)
    }

    pub fn save_panel_on(&self, on: bool) {
        self.save_panel_key("on", on);
    }

    /// Settings → Access from the browser → Remote screen: `[panel] screen`; off by default.
    pub fn panel_screen(&self) -> bool {
        self.table()
            .and_then(|t| t.get("panel")?.as_table()?.get("screen")?.as_bool())
            .unwrap_or(false)
    }

    pub fn save_panel_screen(&self, on: bool) {
        self.save_panel_key("screen", on);
    }

    /// Settings → Access from the browser → Ask on the screen first (each remote start waits
    /// for Allow on the screen): `[panel] screen_confirm`; ON by default.
    pub fn panel_screen_confirm(&self) -> bool {
        self.table()
            .and_then(|t| t.get("panel")?.as_table()?.get("screen_confirm")?.as_bool())
            .unwrap_or(true)
    }

    pub fn save_panel_screen_confirm(&self, on: bool) {
        self.save_panel_key("screen_confirm", on);
    }

    /// One key of `[panel]`, the others kept.
    fn save_panel_key(&self, key: &str, on: bool) {
        let mut t = self
            .table()
            .and_then(|t| t.get("panel")?.as_table().cloned())
            .unwrap_or_default();
        t.insert(key.into(), on.into());
        self.save_logged("panel", t.into());
    }

    /// The control center's microphone switch: muted, the wake word is not listened for.
    pub fn mic_muted(&self) -> bool {
        self.flag("mic_muted").unwrap_or(false)
    }

    pub fn save_mic_muted(&self, muted: bool) {
        self.save_logged("mic_muted", muted.into());
    }

    /// The control center's AirPlay switch (when AirPlay is installed); on by default.
    pub fn airplay_on(&self) -> bool {
        self.flag("airplay").unwrap_or(true)
    }

    pub fn save_airplay_on(&self, on: bool) {
        self.save_logged("airplay", on.into());
    }

    /// Settings → Advanced → Music Assistant; None: never touched, as the configuration says (`[sendspin] enabled`).
    /// Here and not in the configuration, which a version without it would refuse.
    pub fn music_assistant(&self) -> Option<bool> {
        self.flag("music_assistant")
    }

    pub fn save_music_assistant(&self, on: bool) {
        self.save_logged("music_assistant", on.into());
    }

    /// The radio's favourites (`[[radio.stations]]`): malformed or repeated ones left out, at
    /// most [`crate::radio::MAX_FAVOURITES`].
    pub fn radio_favourites(&self) -> Vec<crate::radio::Station> {
        let mut out: Vec<crate::radio::Station> = Vec::new();
        let t = self.radio_table();
        for v in t
            .get("stations")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
        {
            if let Some(s) = v
                .clone()
                .try_into::<crate::radio::Station>()
                .ok()
                .and_then(crate::radio::Station::cleaned)
                && !out.iter().any(|o| o.key() == s.key())
            {
                out.push(s);
            }
        }
        out.truncate(crate::radio::MAX_FAVOURITES);
        out
    }

    /// Writes the favourites; false when the file could not be written.
    pub fn save_radio_favourites(&self, list: &[crate::radio::Station]) -> bool {
        let v: Vec<toml::Value> = list
            .iter()
            .take(crate::radio::MAX_FAVOURITES)
            .filter_map(|s| toml::Value::try_from(s).ok())
            .collect();
        self.save_radio_key("stations", v.into())
    }

    /// The station played last (`[radio.last]`), for a play with nothing chosen.
    pub fn radio_last(&self) -> Option<crate::radio::Station> {
        self.radio_table()
            .get("last")?
            .clone()
            .try_into::<crate::radio::Station>()
            .ok()?
            .cleaned()
    }

    pub fn save_radio_last(&self, s: &crate::radio::Station) {
        if self.radio_last().as_ref() == Some(s) {
            return;
        }
        if let Ok(v) = toml::Value::try_from(s) {
            let _ = self.save_radio_key("last", v);
        }
    }

    /// Where the news come from (`[news] source`, and the feed's own name for an address typed by
    /// hand); None: not chosen, or nothing this body knows.
    pub fn news_source(&self) -> Option<crate::radio::news::Source> {
        let t = self.table()?;
        let t = t.get("news")?.as_table()?;
        let s = |k: &str| t.get(k).and_then(|v| v.as_str()).unwrap_or("");
        crate::radio::news::Source::of(s("source"), s("name"))
    }

    /// Writes it; false when the file could not be written.
    pub fn save_news_source(&self, source: &crate::radio::news::Source) -> bool {
        let r = self.update(|table| {
            let mut t = table
                .get("news")
                .and_then(|n| n.as_table().cloned())
                .unwrap_or_default();
            t.insert("source".into(), source.key.clone().into());
            if source.is_built_in() {
                t.remove("name");
            } else {
                t.insert("name".into(), source.name.clone().into());
            }
            table.insert("news".into(), t.into());
        });
        if let Err(e) = &r {
            log::warn!("{}: {e}", self.path.display());
        }
        r.is_ok()
    }

    fn radio_table(&self) -> toml::Table {
        self.table()
            .and_then(|t| t.get("radio")?.as_table().cloned())
            .unwrap_or_default()
    }

    /// One key of `[radio]`, the others (unknown ones too) kept, in one locked
    /// read-modify-write.
    fn save_radio_key(&self, key: &str, value: toml::Value) -> bool {
        let r = self.update(|table| {
            let mut t = table
                .get("radio")
                .and_then(|r| r.as_table().cloned())
                .unwrap_or_default();
            t.insert(key.into(), value);
            table.insert("radio".into(), t.into());
        });
        if let Err(e) = &r {
            log::warn!("{}: {e}", self.path.display());
        }
        r.is_ok()
    }

    /// The background sounds' order (`[sounds] order`), as saved: unknown keys are the
    /// catalogue's business.
    pub fn sounds_order(&self) -> Vec<String> {
        self.sounds_table()
            .get("order")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(String::from))
            .collect()
    }

    /// The background sounds' levels (`[sounds.levels]`, 0-100; others left out).
    pub fn sounds_levels(&self) -> std::collections::HashMap<String, u8> {
        self.sounds_table()
            .get("levels")
            .and_then(|v| v.as_table())
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| {
                let l = v.as_integer()?;
                (0..=100).contains(&l).then(|| (k.clone(), l as u8))
            })
            .collect()
    }

    /// Writes the order and the levels in one locked read-modify-write: the other keys of
    /// `[sounds]` and of `[sounds.levels]` are kept, and keys of the old order this body does
    /// not know stay at its end (a newer version's sounds survive an older one). False when the
    /// file could not be written.
    pub fn save_sounds(
        &self,
        order: &[&str],
        levels: &std::collections::HashMap<&'static str, u8>,
    ) -> bool {
        let r = self.update(|table| {
            let mut t = table
                .get("sounds")
                .and_then(|r| r.as_table().cloned())
                .unwrap_or_default();
            let mut o: Vec<toml::Value> = order.iter().map(|k| (*k).into()).collect();
            for old in t
                .get("order")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
            {
                if old.as_str().is_some_and(|k| !order.contains(&k)) && !o.contains(old) {
                    o.push(old.clone());
                }
            }
            t.insert("order".into(), o.into());
            let mut l = t
                .get("levels")
                .and_then(|v| v.as_table().cloned())
                .unwrap_or_default();
            let mut keys: Vec<_> = levels.iter().collect();
            keys.sort();
            for (k, v) in keys {
                l.insert((*k).into(), (*v as i64).into());
            }
            t.insert("levels".into(), l.into());
            table.insert("sounds".into(), t.into());
        });
        if let Err(e) = &r {
            log::warn!("{}: {e}", self.path.display());
        }
        r.is_ok()
    }

    fn sounds_table(&self) -> toml::Table {
        self.table()
            .and_then(|t| t.get("sounds")?.as_table().cloned())
            .unwrap_or_default()
    }

    /// The `todo.*` lists shown on the screen (Home Assistant page → Lists and calendars);
    /// empty = all of them.
    pub fn lists(&self) -> Vec<String> {
        self.string_list("lists")
    }

    pub fn save_lists(&self, lists: &[String]) {
        self.save_string_list("lists", lists);
    }

    /// The `calendar.*` entities shown on the screen; empty = all of them.
    pub fn calendars(&self) -> Vec<String> {
        self.string_list("calendars")
    }

    pub fn save_calendars(&self, calendars: &[String]) {
        self.save_string_list("calendars", calendars);
    }

    /// The notice before an appointment, in minutes; 0 (as it is at first): none.
    pub fn agenda_notice(&self) -> u32 {
        self.table()
            .and_then(|t| t.get("agenda_notice")?.as_integer())
            .and_then(|m| u32::try_from(m).ok())
            .filter(|m| crate::ui::agenda::LEADS.contains(m))
            .unwrap_or(0)
    }

    pub fn save_agenda_notice(&self, minutes: u32) {
        self.save_logged("agenda_notice", (minutes as i64).into());
    }

    fn string_list(&self, key: &str) -> Vec<String> {
        self.table()
            .and_then(|t| t.get(key)?.as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect()
    }

    fn save_string_list(&self, key: &str, list: &[String]) {
        let v: Vec<toml::Value> = list.iter().map(|s| s.as_str().into()).collect();
        self.save_logged(key, v.into());
    }

    /// Home Assistant page → the AI, the speech-to-text, the voice engine and its voice chosen on
    /// the screen (`[assistant] ai = <config entry>, stt = "stt.…", tts = "tts.…", voice = "<id>"`)
    /// and the assistant that answers (`pipeline = "<id>"`); empty = not chosen.
    pub fn assistant(&self) -> crate::ha::setup::Choice {
        let t = self
            .table()
            .and_then(|t| t.get("assistant")?.as_table().cloned())
            .unwrap_or_default();
        let get = |k: &str| t.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        crate::ha::setup::Choice {
            ai: get("ai"),
            stt: get("stt"),
            tts: get("tts"),
            voice: get("voice"),
            assistant: get("pipeline"),
            ..Default::default()
        }
    }

    /// Home Assistant is not linked any more: another one's assistants are not this one's.
    pub fn forget_assistant(&self) {
        let c = self.assistant();
        if !c.assistant.is_empty() {
            self.save_assistant(&crate::ha::setup::Choice {
                assistant: String::new(),
                ..c
            });
        }
    }

    pub fn save_assistant(&self, c: &crate::ha::setup::Choice) {
        let mut t = toml::Table::new();
        for (k, v) in [
            ("ai", &c.ai),
            ("stt", &c.stt),
            ("tts", &c.tts),
            ("voice", &c.voice),
            ("pipeline", &c.assistant),
        ] {
            if !v.is_empty() {
                t.insert(k.into(), v.as_str().into());
            }
        }
        self.save_logged("assistant", t.into());
        // Who answers decides what the brain does by itself.
        crate::brain_link::TOKEN_NOW.ring();
    }

    /// "Più tardi" on the setup page: it does not come back by itself at start.
    pub fn setup_later(&self) -> bool {
        self.flag("setup_later").unwrap_or(false)
    }

    pub fn save_setup_later(&self) {
        self.save_logged("setup_later", true.into());
    }

    /// Home Assistant picked on screen after a "Più tardi": the link page comes at start again.
    pub fn clear_setup_later(&self) {
        if self.setup_later() {
            self.save_logged("setup_later", false.into());
        }
    }

    /// Settings → the wake word's sensitivity; normal by default.
    pub fn wake_sensitivity(&self) -> WakeSensitivity {
        self.table()
            .and_then(|t| {
                t.get("wake_sensitivity")?
                    .as_str()
                    .and_then(WakeSensitivity::from_key)
            })
            .unwrap_or_default()
    }

    pub fn save_wake_sensitivity(&self, s: WakeSensitivity) {
        self.save_logged("wake_sensitivity", s.key().into());
    }

    /// Settings → the sound that says he listens; automatic by default.
    pub fn listen_sound(&self) -> ListenSound {
        self.table()
            .and_then(|t| ListenSound::from_key(t.get("listen_sound")?.as_str()?))
            .unwrap_or_default()
    }

    pub fn save_listen_sound(&self, s: ListenSound) {
        self.save_logged("listen_sound", s.key().into());
    }

    /// `board.json`, next to settings.toml (the board's pages and custom widgets: ui/board.rs).
    pub fn board_path(&self) -> PathBuf {
        self.path.with_file_name("board.json")
    }

    /// The board, validated (without Home Assistant's catalogue: the gates read the device
    /// classes again when the screen draws). Missing: empty; broken: empty, said in the log;
    /// a tile that cannot stay is left out, said in the log.
    pub fn board(&self) -> crate::ui::board::Board {
        use crate::ui::board;
        let path = self.board_path();
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return board::Board::default(),
            Err(e) => {
                log::warn!(event = "board"; "{}: {e}: an empty board", path.display());
                return board::Board::default();
            }
        };
        let (b, mut why) = board::parse(&text);
        let (b, more) = board::validate(b, &[]);
        why.extend(more);
        for w in &why {
            log::warn!(event = "board"; "{}: {w}", path.display());
        }
        b
    }

    /// Writes the board (to a temporary file, then renamed: never half a file).
    pub fn save_board(&self, b: &crate::ui::board::Board) -> std::io::Result<()> {
        let path = self.board_path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.new");
        std::fs::write(&tmp, crate::ui::board::to_json(b))?;
        std::fs::rename(&tmp, &path)
    }

    fn flag(&self, key: &str) -> Option<bool> {
        self.table()?.get(key)?.as_bool()
    }

    fn save_logged(&self, key: &str, value: toml::Value) {
        if let Err(e) = self.save(key, value) {
            log::warn!("{}: {e}", self.path.display());
        }
    }

    fn save(&self, key: &str, value: toml::Value) -> std::io::Result<()> {
        self.update(|t| {
            t.insert(key.into(), value);
        })
    }

    /// Read, change, write: under one lock for the whole process (the core, the screen and
    /// the radio's threads all write here: without it one change could be lost), through a
    /// temporary file of its own, renamed over (never half a file).
    fn update(&self, change: impl FnOnce(&mut toml::Table)) -> std::io::Result<()> {
        static SAVING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        static TMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let _one = SAVING.lock().unwrap_or_else(|e| e.into_inner());
        let mut table: toml::Table = std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default();
        change(&mut table);
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let n = TMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = self
            .path
            .with_extension(format!("toml.new.{}.{n}", std::process::id()));
        if let Err(e) = std::fs::write(&tmp, toml::to_string(&table).unwrap_or_default()) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        std::fs::rename(&tmp, &self.path)
    }

    pub fn save_language(&self, lang: &str) {
        let result = self.update(|t| {
            t.insert("language".into(), lang.into());
        });
        match result {
            Ok(()) => {
                log::info!(event = "language", language = lang; "language {lang} saved in {}", self.path.display())
            }
            Err(e) => log::warn!("{}: {e}", self.path.display()),
        }
    }
}

/// The room a device is in: an area of Home Assistant.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Room {
    /// The area's id.
    pub id: String,
    /// Its name when it was chosen.
    pub name: String,
    /// The room in the device's name ("Alfred Kitchen"): the one chosen before Home Assistant was
    /// set up for it. Afterwards the name stays, whatever the room: Home Assistant's agent,
    /// pipeline and memory are called so. "" = not in the name.
    pub called: String,
}

/// A device's name with its room, once: "Alfred" in the kitchen is "Alfred Kitchen".
pub fn named_with_room(name: &str, room: &str) -> String {
    if room.is_empty() || name.to_lowercase().ends_with(&room.to_lowercase()) {
        name.to_string()
    } else {
        format!("{name} {room}")
    }
}

/// What the first start still has to ask, after [`apply`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirstStart {
    /// No language in the configuration nor in the settings: the welcome page.
    pub language: bool,
    /// No Home Assistant address in either: the page that finds it on the network.
    pub home_assistant: bool,
    /// The address is the screen's to pick (none in the configuration), so the setup page lets
    /// the user pick another.
    pub pick: bool,
}

/// The language and Home Assistant's address in use: the language chosen on screen wins over
/// the configuration's (Settings → Language), the configuration's address wins over the one
/// picked on screen (the installer's `--ha-url` or a hand edit is deliberate). `None` / "" =
/// not chosen yet.
pub fn resolve(
    cfg_language: &str,
    saved_language: Option<String>,
    cfg_url: &str,
    saved_url: Option<String>,
) -> (Option<String>, String) {
    let language = saved_language
        .filter(|l| !l.is_empty())
        .or_else(|| (!cfg_language.is_empty()).then(|| cfg_language.to_string()));
    let url = if cfg_url.is_empty() {
        saved_url.unwrap_or_default()
    } else {
        cfg_url.to_string()
    };
    (language, url)
}

/// Puts the settings' language, Home Assistant address and room into `cfg` (see [`resolve`]); a
/// language never chosen becomes [`locale::DEFAULT`] until the welcome page.
pub fn apply(cfg: &mut crate::config::Config, s: &Settings) -> FirstStart {
    let (language, url) = resolve(
        &cfg.character.language,
        s.language(),
        &cfg.home_assistant.url,
        s.ha_url(),
    );
    let first = FirstStart {
        language: language.is_none(),
        home_assistant: url.is_empty(),
        pick: cfg.home_assistant.url.is_empty(),
    };
    cfg.character.language = language.unwrap_or_else(|| locale::DEFAULT.to_string());
    cfg.home_assistant.url = url;
    if let Some(r) = s.room() {
        cfg.satellite.name = named_with_room(&cfg.satellite.name, &r.called);
        if cfg.satellite.area.is_empty() {
            cfg.satellite.area = r.name;
        }
    }
    first
}

#[cfg(test)]
mod tests;
