// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The sounds there are: ten recordings in `sounds/ambient/<key>.ogg` (credits beside them)
//! and two noises made here. A recording whose file is missing is not in the catalogue.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    File(PathBuf),
    White,
    Pink,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub key: &'static str,
    pub kind: Kind,
    /// Its level until the user moves it (0-100).
    pub level: u8,
}

/// The recordings, in their default order (the screen's), with their default levels.
const FILES: [(&str, u8); 10] = [
    ("rain", 70),
    ("fireplace", 70),
    ("storm", 60),
    ("wind", 60),
    ("waves", 60),
    ("stream", 60),
    ("birds", 50),
    ("summer-night", 50),
    ("coffee-shop", 50),
    ("train", 50),
];

/// The recordings' keys (their file is `<key>.ogg`).
pub const FILE_KEYS: [&str; 10] = {
    let mut k = [""; 10];
    let mut i = 0;
    while i < 10 {
        k[i] = FILES[i].0;
        i += 1;
    }
    k
};

/// The noises: always there.
const NOISES: [(&str, u8); 2] = [("white-noise", 40), ("pink-noise", 40)];

#[derive(Debug, Clone, Default)]
pub struct Catalogue {
    entries: Vec<Entry>,
}

impl Catalogue {
    /// The recordings found in `dir` and the noises, in the default order.
    pub fn load(dir: &Path) -> Catalogue {
        let mut entries = Vec::new();
        let mut missing = Vec::new();
        for (key, level) in FILES {
            let p = dir.join(format!("{key}.ogg"));
            if p.is_file() {
                entries.push(Entry {
                    key,
                    kind: Kind::File(p),
                    level,
                });
            } else {
                missing.push(key);
            }
        }
        if !missing.is_empty() {
            log::warn!(event = "sounds_missing", dir = dir.display().to_string().as_str(); "sounds: not in {}: {}", dir.display(), missing.join(", "));
        }
        entries.extend(NOISES.iter().map(|&(key, level)| Entry {
            key,
            kind: if key == "white-noise" {
                Kind::White
            } else {
                Kind::Pink
            },
            level,
        }));
        Catalogue { entries }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.key == key)
    }
}

/// The repository's `sounds/ambient` (run from the build tree).
pub fn repo_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sounds/ambient")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twelve_with_every_file_and_a_missing_one_is_absent() {
        let c = Catalogue::load(&repo_dir());
        assert_eq!(c.entries().len(), 12);
        assert_eq!(c.entries()[0].key, "rain");
        assert_eq!(c.get("pink-noise").unwrap().kind, Kind::Pink);
        let empty = std::env::temp_dir().join(format!("hc-sounds-none-{}", std::process::id()));
        let c = Catalogue::load(&empty);
        let keys: Vec<_> = c.entries().iter().map(|e| e.key).collect();
        assert_eq!(keys, ["white-noise", "pink-noise"]);
        assert!(c.get("rain").is_none());
    }
}
