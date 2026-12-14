// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The browser panel's requests about the background sounds (crate::sounds), all with a device
//! let in: their order (the first [`PADS`] are the home widget's pads) and each one's level,
//! sent to the sounds as the screen's own commands (`Command::Order`, `Command::Level`: the
//! sounds save them in settings.toml). Turning sounds on or off stays on the device.
//!
//! | `op` | parameters | answer |
//! |---|---|---|
//! | `sounds.status` | — | `{sounds}` |
//! | `sounds.order` | `order`: every sound's key, each once (a permutation of the sounds there are) | as `widgets.get`; `invalid` |
//! | `sounds.level` | `key` (a sound there is), `level` (0-100) | as `widgets.get`; `invalid` |
//!
//! With `[sounds] enabled = false` every op here is refused at once with `sounds_off`, and
//! `sounds.enabled` is false.
//!
//! `sounds` (also in every answer "as `widgets.get`") is `{enabled, list:[{key,name,level,on}],
//! pads, credits:[{key,name,title,author,source,licence,licence_url,edited}]}`: the list in the user's
//! order, the credits of the recordings there are (what `sounds/ambient/CREDITS.md` says; the
//! CC BY ones need their authors seen by whoever hears them).

use serde_json::{Value, json};

use super::protocol::PanelHost;
use crate::sounds::{Command, Status};
use crate::ui::sounds_view::{self, PADS};

/// The ops of this file.
pub const OPS: &[&str] = &["sounds.status", "sounds.order", "sounds.level"];

/// A recording's credit (sounds/ambient/CREDITS.md, read again on the source pages).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Credit {
    pub key: &'static str,
    /// Its title on the source page.
    pub title: &'static str,
    pub author: &'static str,
    pub source: &'static str,
    pub licence: &'static str,
    /// The licence's page (empty: public domain, nothing to link).
    pub licence_url: &'static str,
    /// Cut and looped for Blanket (by [`BLANKET_EDITOR`]) before it came here.
    pub edited: bool,
}

/// Who cut and looped some of the recordings for Blanket.
pub const BLANKET_EDITOR: &str = "Porrumentzio";

const CC0: (&str, &str) = (
    "CC0 1.0",
    "https://creativecommons.org/publicdomain/zero/1.0/",
);
const PD: (&str, &str) = ("Public Domain", "");
const BY4: (&str, &str) = ("CC BY 4.0", "https://creativecommons.org/licenses/by/4.0/");
const BY3: (&str, &str) = ("CC BY 3.0", "https://creativecommons.org/licenses/by/3.0/");

const fn credit(
    key: &'static str,
    title: &'static str,
    author: &'static str,
    source: &'static str,
    l: (&'static str, &'static str),
    edited: bool,
) -> Credit {
    Credit {
        key,
        title,
        author,
        source,
        licence: l.0,
        licence_url: l.1,
        edited,
    }
}

/// The ten recordings' credits, in the catalogue's order (white and pink noise are made by the
/// program: nothing to credit).
pub const CREDITS: [Credit; 10] = [
    credit(
        "rain",
        "rain ambience",
        "alex36917",
        "https://freesound.org/people/alex36917/sounds/524605/",
        BY4,
        true,
    ),
    credit(
        "fireplace",
        "Fireplace",
        "ezwa",
        "https://soundbible.com/1543-Fireplace.html",
        PD,
        false,
    ),
    credit(
        "storm",
        "Infinite Storm.wav",
        "digifishmusic",
        "https://freesound.org/people/digifishmusic/sounds/41739/",
        BY4,
        true,
    ),
    credit(
        "wind",
        "Wind blowing in a field in Texas, USA",
        "felix.blume",
        "https://freesound.org/people/felix.blume/sounds/217506/",
        CC0,
        true,
    ),
    credit(
        "waves",
        "oceanwavescrushing.wav",
        "Luftrum",
        "https://freesound.org/people/Luftrum/sounds/48412/",
        BY4,
        true,
    ),
    credit(
        "stream",
        "stream2.wav",
        "gluckose",
        "https://freesound.org/people/gluckose/sounds/333987/",
        CC0,
        false,
    ),
    credit(
        "birds",
        "WoodThrushinMorningShawneeForestMay272012.wav",
        "kvgarlic",
        "https://freesound.org/people/kvgarlic/sounds/156826/",
        CC0,
        true,
    ),
    credit(
        "summer-night",
        "Crickets Chirping At Night",
        "Lisa Redfern",
        "https://soundbible.com/2083-Crickets-Chirping-At-Night.html",
        PD,
        false,
    ),
    credit(
        "coffee-shop",
        "Restaurant Ambiance",
        "stephan",
        "https://soundbible.com/1664-Restaurant-Ambiance.html",
        PD,
        false,
    ),
    credit(
        "train",
        "Trains of the Yamanote Line",
        "SDLx",
        "https://freesound.org/people/SDLx/sounds/259988/",
        BY3,
        false,
    ),
];

fn err(code: &str) -> Value {
    json!({"ok": false, "error": code})
}

/// `sounds` of the answers.
pub fn sounds_json(host: &dyn PanelHost, lang: &str) -> Value {
    let word = host.words(lang);
    let status = host.sounds_status();
    let list: Vec<Value> = status
        .sounds
        .iter()
        .map(|s| {
            json!({"key": s.key, "name": word(&sounds_view::name_key(&s.key)), "level": s.level,
                   "on": s.on})
        })
        .collect();
    let credits: Vec<Value> = CREDITS
        .iter()
        .filter(|c| status.sounds.iter().any(|s| s.key == c.key))
        .map(|c| {
            json!({"key": c.key, "name": word(&sounds_view::name_key(c.key)), "title": c.title,
                   "author": c.author, "source": c.source, "licence": c.licence,
                   "licence_url": c.licence_url,
                   "edited": c.edited.then_some(BLANKET_EDITOR)})
        })
        .collect();
    json!({"enabled": host.sounds_enabled(), "list": list, "pads": PADS, "credits": credits})
}

/// A new order from the panel: every sound there is, each once, nothing else (None: refused).
pub fn clean_order(status: &Status, order: &Value) -> Option<Vec<String>> {
    let v = order.as_array()?;
    if v.len() != status.sounds.len() || v.is_empty() {
        return None;
    }
    let mut out: Vec<String> = Vec::with_capacity(v.len());
    for k in v {
        let k = k.as_str()?;
        if !status.sounds.iter().any(|s| s.key == k) || out.iter().any(|o| o == k) {
            return None;
        }
        out.push(k.to_string());
    }
    Some(out)
}

/// A sound's level from the panel: a sound there is, 0-100 (None: refused).
pub fn clean_level(status: &Status, key: &Value, level: &Value) -> Option<(String, u8)> {
    let k = key.as_str()?;
    let l = level.as_u64().filter(|l| *l <= 100)?;
    status
        .sounds
        .iter()
        .any(|s| s.key == k)
        .then(|| (k.to_string(), l as u8))
}

/// The status after an order or a level, as the sounds will make it (the screen and the panel
/// show it at once; the sounds' own status follows with the same).
pub fn status_after(s: &Status, c: &Command) -> Option<Status> {
    let mut s = s.clone();
    match c {
        Command::Order(keys) => {
            let mut sounds = Vec::with_capacity(s.sounds.len());
            for k in keys {
                if let Some(i) = s.sounds.iter().position(|x| &x.key == k) {
                    sounds.push(s.sounds.remove(i));
                }
            }
            sounds.append(&mut s.sounds);
            s.sounds = sounds;
        }
        Command::Level { key, level } => {
            s.sounds.iter_mut().find(|x| &x.key == key)?.level = (*level).min(100);
        }
        _ => return None,
    }
    Some(s)
}

/// One of this file's requests → its answer.
pub fn handle(host: &dyn PanelHost, op: &str, req: &Value, lang: &str) -> Value {
    if !host.sounds_enabled() {
        return err("sounds_off");
    }
    let status = host.sounds_status();
    match op {
        "sounds.status" => json!({"ok": true, "sounds": sounds_json(host, lang)}),
        "sounds.order" => {
            let Some(order) = clean_order(&status, &req["order"]) else {
                return err("invalid");
            };
            log::info!(event = "panel_sounds", action = "order", order = order.join(",").as_str();
                       "sounds: new order from the browser");
            host.sounds_do(Command::Order(order));
            super::widget_ops::state(host, lang)
        }
        "sounds.level" => {
            let Some((key, level)) = clean_level(&status, &req["key"], &req["level"]) else {
                return err("invalid");
            };
            log::info!(event = "panel_sounds", action = "level", sound = key.as_str(), level;
                       "sounds: {key} at {level} from the browser");
            host.sounds_do(Command::Level { key, level });
            super::widget_ops::state(host, lang)
        }
        _ => err("unknown_op"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sounds::SoundStatus;

    fn status(keys: &[&str]) -> Status {
        Status {
            sounds: keys
                .iter()
                .map(|k| SoundStatus {
                    key: k.to_string(),
                    on: false,
                    level: 50,
                })
                .collect(),
            on: 0,
            timer: None,
            timer_minutes: None,
        }
    }

    #[test]
    fn an_order_is_a_permutation_of_the_sounds_there_are() {
        let s = status(&["rain", "fireplace", "white-noise"]);
        assert_eq!(
            clean_order(&s, &json!(["white-noise", "rain", "fireplace"])),
            Some(vec![
                "white-noise".into(),
                "rain".into(),
                "fireplace".into()
            ])
        );
        for bad in [
            json!(["rain", "fireplace"]),
            json!(["rain", "fireplace", "white-noise", "storm"]),
            json!(["rain", "rain", "white-noise"]),
            json!(["rain", "fireplace", "storm"]),
            json!(["rain", "fireplace", 3]),
            json!(["rain", "fireplace", null]),
            json!("rain,fireplace,white-noise"),
            json!({"0": "rain"}),
            json!(null),
            json!([]),
        ] {
            assert_eq!(clean_order(&s, &bad), None, "{bad}");
        }
        assert_eq!(clean_order(&status(&[]), &json!([])), None, "no sounds");
    }

    #[test]
    fn a_level_is_of_a_sound_there_is_and_0_to_100() {
        let s = status(&["rain", "pink-noise"]);
        assert_eq!(
            clean_level(&s, &json!("rain"), &json!(0)),
            Some(("rain".into(), 0))
        );
        assert_eq!(
            clean_level(&s, &json!("pink-noise"), &json!(100)),
            Some(("pink-noise".into(), 100))
        );
        for (k, l) in [
            (json!("rain"), json!(101)),
            (json!("rain"), json!(-1)),
            (json!("rain"), json!(50.5)),
            (json!("rain"), json!("50")),
            (json!("rain"), json!(null)),
            (json!("storm"), json!(50)),
            (json!(1), json!(50)),
            (json!(null), json!(50)),
        ] {
            assert_eq!(clean_level(&s, &k, &l), None, "{k} {l}");
        }
    }

    #[test]
    fn the_status_after_as_the_sounds_will_make_it() {
        let mut s = status(&["rain", "fireplace", "storm"]);
        s.sounds[1].on = true;
        s.on = 1;
        let o = status_after(
            &s,
            &Command::Order(vec!["storm".into(), "fireplace".into()]),
        )
        .unwrap();
        let keys: Vec<_> = o.sounds.iter().map(|x| x.key.as_str()).collect();
        assert_eq!(keys, ["storm", "fireplace", "rain"]);
        assert!(o.sounds[1].on, "what is on goes with it");
        let l = status_after(
            &s,
            &Command::Level {
                key: "storm".into(),
                level: 20,
            },
        )
        .unwrap();
        assert_eq!(l.sounds[2].level, 20);
        assert!(
            status_after(
                &s,
                &Command::Level {
                    key: "nope".into(),
                    level: 1
                }
            )
            .is_none()
        );
        assert!(status_after(&s, &Command::AllOff).is_none());
    }

    /// The credits say what sounds/ambient/CREDITS.md says: each recording's row has its
    /// title, author, source and licence, and is "edited for Blanket" exactly when the credit
    /// says so (by the editor the file names); the changes the help line lists are the file's.
    /// Every recording of the catalogue has one.
    #[test]
    fn the_credits_match_the_credits_file() {
        let dir = crate::sounds::catalogue::repo_dir();
        let md = std::fs::read_to_string(dir.join("CREDITS.md")).unwrap();
        for c in CREDITS {
            let row = md
                .lines()
                .find(|l| l.starts_with(&format!("| `{}.ogg` |", c.key)))
                .unwrap_or_else(|| panic!("no row for {}", c.key));
            for part in [c.title, c.author, c.source, c.licence, c.licence_url] {
                assert!(row.contains(part), "{}: {part} not in {row}", c.key);
            }
            assert_eq!(
                c.edited,
                row.contains("edited for Blanket"),
                "{}: edited for Blanket",
                c.key
            );
        }
        assert!(md.contains(&format!("{BLANKET_EDITOR} for Blanket")));
        let locales = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../locales");
        let en = std::fs::read_to_string(locales.join("en.toml")).unwrap();
        let help = en
            .lines()
            .find(|l| l.starts_with("panel_sounds_credits_help"))
            .unwrap();
        for part in ["mono", "48 kHz", "level", "re-encoded"] {
            assert!(md.contains(part), "the file says {part}");
            assert!(help.contains(part), "the help line says {part}: {help}");
        }
        let keys: Vec<_> = CREDITS.iter().map(|c| c.key).collect();
        assert_eq!(keys, crate::sounds::catalogue::FILE_KEYS);
    }
}
