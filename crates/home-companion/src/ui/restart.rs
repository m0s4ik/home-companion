// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The body starts again because of something the user chose: the screen says so first, with a
//! countdown (`RestartNotice`, ui/design/dialogs.slint). A dark screen without a word looks like a crash.
//! One notice for every such restart: why, the seconds left, and that it goes on from there.

use std::time::{Duration, Instant};

/// Long enough to read the notice, short enough not to be waited for.
pub const RESTART_IN: Duration = Duration::from_secs(5);
/// An update's restart is its installer's: when it does not come this long after the countdown,
/// the notice goes.
pub const LATE: Duration = Duration::from_secs(30);

/// Why the body starts again.
#[derive(Debug, Clone, PartialEq)]
pub enum Why {
    /// The first setup put the room in the device's name: the whole new name.
    Room(String),
    /// The first start picked a Home Assistant.
    HomeAssistant,
    /// An update installed: its version. The installer restarts the body, not the body itself.
    Update(String),
}

impl Why {
    /// The locale key of its line, and what `{what}` stands for in it.
    pub fn words(&self) -> (&'static str, &str) {
        match self {
            Why::Room(name) => ("restart_room", name),
            Why::HomeAssistant => ("restart_ha", ""),
            Why::Update(v) => ("restart_update", v),
        }
    }

    /// The body restarts itself at the end of the countdown.
    pub fn ours(&self) -> bool {
        !matches!(self, Why::Update(_))
    }
}

/// The notice as the screen shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct RestartView {
    pub title: String,
    pub text: String,
    pub note: String,
}

#[derive(Debug, Clone)]
pub struct Countdown {
    pub why: Why,
    ends: Instant,
}

impl Countdown {
    /// `left` until the restart.
    pub fn new(why: Why, now: Instant, left: Duration) -> Countdown {
        Countdown {
            why,
            ends: now + left,
        }
    }

    /// The seconds to show (5, 4… 1, then 0) and the part of the countdown left (1..0).
    pub fn left(&self, now: Instant) -> (i32, f32) {
        let left = self.ends.saturating_duration_since(now).min(RESTART_IN);
        (
            left.as_secs_f32().ceil() as i32,
            left.as_secs_f32() / RESTART_IN.as_secs_f32(),
        )
    }

    pub fn over(&self, now: Instant) -> bool {
        now >= self.ends
    }

    /// The restart did not come.
    pub fn late(&self, now: Instant) -> bool {
        now >= self.ends + LATE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_counts_the_seconds_down() {
        let t = Instant::now();
        let n = Countdown::new(Why::HomeAssistant, t, RESTART_IN);
        let at = |ms: u64| n.left(t + Duration::from_millis(ms));
        assert_eq!(at(0), (5, 1.0));
        assert_eq!(at(999).0, 5);
        assert_eq!(at(1000).0, 4);
        assert_eq!(at(2500), (3, 0.5));
        assert_eq!(at(4999).0, 1);
        assert_eq!(at(5000), (0, 0.0));
        assert_eq!(at(9000), (0, 0.0));
        assert!(!n.over(t + Duration::from_millis(4999)));
        assert!(n.over(t + RESTART_IN));
        assert!(!n.late(t + RESTART_IN));
        assert!(n.late(t + RESTART_IN + LATE));
        // Noticed late (an update's): what is left of it.
        let n = Countdown::new(Why::Update("1.2.3".into()), t, Duration::from_secs(3));
        assert_eq!(n.left(t), (3, 0.6));
    }

    /// Every reason has its words in every language the project translates, with a place for what it names.
    #[test]
    fn every_reason_has_its_words() {
        for code in ["en", "it", "de", "nl"] {
            let l = locale::load(&locale::repo_locales(), code).unwrap();
            for why in [
                Why::Room("Alfred Kitchen".into()),
                Why::HomeAssistant,
                Why::Update("1.2.3".into()),
            ] {
                let (key, what) = why.words();
                assert_ne!(l.text(key), key, "{code}: {key}");
                assert_eq!(l.text(key).contains("{what}"), !what.is_empty(), "{key}");
            }
            for key in ["restart_title", "restart_note", "restart_resume"] {
                assert_ne!(l.text(key), key, "{code}: {key}");
                assert!(!l.missing.contains(&format!("text.{key}")), "{code}: {key}");
            }
        }
    }
}
