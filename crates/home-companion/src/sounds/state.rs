// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What is on, how loud, in which order, and the sleep timer: the sounds' rules, pure (every
//! clock is passed in).

use super::{Command, MAX_ON, Refusal, SoundStatus, Status, TIMER_FADE};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The longest sleep timer, in minutes.
pub const MAX_TIMER_MINUTES: u32 = 12 * 60;

/// A level (0-100) as a gain: squared, so that the slider's middle sounds like the middle.
pub fn gain(level: u8) -> f32 {
    let l = level.min(100) as f32 / 100.0;
    l * l
}

#[derive(Debug, Clone)]
pub struct Board {
    /// Every sound, in the user's order.
    order: Vec<&'static str>,
    levels: HashMap<&'static str, u8>,
    /// On, in the order they were turned on.
    on: Vec<&'static str>,
    deadline: Option<Instant>,
    /// The minutes the timer was set to.
    asked: Option<u32>,
    /// The timer's minutes last told (the status is sent when they change).
    told: Option<u64>,
}

/// What a command changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Changed {
    /// The levels or the order: to be saved.
    pub saved: bool,
}

impl Board {
    /// `sounds`: the catalogue's keys and default levels, in its order; `order` and `levels` as
    /// saved (unknown keys ignored, sounds missing from `order` after the others).
    pub fn new(
        sounds: &[(&'static str, u8)],
        order: &[String],
        levels: &HashMap<String, u8>,
    ) -> Board {
        let mut o: Vec<&'static str> = Vec::new();
        for k in order {
            if let Some(&(key, _)) = sounds.iter().find(|(s, _)| s == k)
                && !o.contains(&key)
            {
                o.push(key);
            }
        }
        for &(key, _) in sounds {
            if !o.contains(&key) {
                o.push(key);
            }
        }
        let levels = sounds
            .iter()
            .map(|&(k, def)| (k, levels.get(k).map_or(def, |&l| l.min(100))))
            .collect();
        Board {
            order: o,
            levels,
            on: Vec::new(),
            deadline: None,
            asked: None,
            told: None,
        }
    }

    fn key(&self, k: &str) -> Result<&'static str, Refusal> {
        self.order
            .iter()
            .copied()
            .find(|o| *o == k)
            .ok_or_else(|| Refusal::Unknown(k.to_string()))
    }

    pub fn is_on(&self, k: &str) -> bool {
        self.on.contains(&k)
    }

    pub fn any_on(&self) -> bool {
        !self.on.is_empty()
    }

    pub fn order(&self) -> &[&'static str] {
        &self.order
    }

    pub fn levels(&self) -> &HashMap<&'static str, u8> {
        &self.levels
    }

    pub fn apply(&mut self, c: &Command, now: Instant) -> Result<Changed, Refusal> {
        let none = Ok(Changed::default());
        match c {
            Command::Toggle(k) => {
                let k = self.key(k)?;
                if self.is_on(k) {
                    self.off(k);
                    none
                } else {
                    self.on(k)
                }
            }
            Command::On(k) => {
                let k = self.key(k)?;
                if self.is_on(k) { none } else { self.on(k) }
            }
            Command::Off(k) => {
                let k = self.key(k)?;
                self.off(k);
                none
            }
            Command::Level { key, level } => {
                let k = self.key(key)?;
                let l = (*level).min(100);
                let old = self.levels.insert(k, l);
                Ok(Changed {
                    saved: old != Some(l),
                })
            }
            Command::AllOff => {
                self.all_off();
                none
            }
            Command::Timer(None) => {
                self.deadline = None;
                self.asked = None;
                self.told = None;
                none
            }
            Command::Timer(Some(m)) => {
                if self.on.is_empty() {
                    return Err(Refusal::NothingOn);
                }
                let m = (*m).clamp(1, MAX_TIMER_MINUTES);
                self.deadline = Some(now + Duration::from_secs(m as u64 * 60));
                self.asked = Some(m);
                self.told = Some(m as u64);
                none
            }
            Command::Order(keys) => {
                let mut o: Vec<&'static str> = Vec::new();
                for k in keys {
                    if let Ok(k) = self.key(k)
                        && !o.contains(&k)
                    {
                        o.push(k);
                    }
                }
                for &k in &self.order {
                    if !o.contains(&k) {
                        o.push(k);
                    }
                }
                let changed = o != self.order;
                self.order = o;
                Ok(Changed { saved: changed })
            }
        }
    }

    fn on(&mut self, k: &'static str) -> Result<Changed, Refusal> {
        if self.on.len() >= MAX_ON {
            return Err(Refusal::TooMany);
        }
        self.on.push(k);
        Ok(Changed::default())
    }

    /// Off (the last one off ends the timer: nothing is left to time).
    pub fn off(&mut self, k: &str) {
        self.on.retain(|o| *o != k);
        if self.on.is_empty() {
            self.deadline = None;
            self.asked = None;
            self.told = None;
        }
    }

    pub fn all_off(&mut self) {
        self.on.clear();
        self.deadline = None;
        self.asked = None;
        self.told = None;
    }

    /// The timer is over: everything off. True if it was.
    pub fn expire(&mut self, now: Instant) -> bool {
        if self.deadline.is_some_and(|d| now >= d) {
            log::info!(event = "sounds_timer", over = true; "sounds: the sleep timer is over");
            self.all_off();
            true
        } else {
            false
        }
    }

    /// The timer's whole minutes left changed since last told (the status is due again).
    pub fn minute_tick(&mut self, now: Instant) -> bool {
        let m = self.left(now).map(minutes_up);
        if m.is_some() && m != self.told {
            self.told = m;
            true
        } else {
            false
        }
    }

    /// When the timer next needs a look: its next minute, or its end.
    pub fn next_wake(&self, now: Instant) -> Option<Instant> {
        let d = self.deadline?;
        let left = d.saturating_duration_since(now);
        let m = minutes_up(left);
        Some(d - Duration::from_secs(m.saturating_sub(1) * 60))
    }

    pub fn left(&self, now: Instant) -> Option<Duration> {
        self.deadline.map(|d| d.saturating_duration_since(now))
    }

    /// What should sound at `at` (the moment the audio rendered now will be heard): each sound
    /// on with its gain, and the master (1, down to 0 over the timer's last [`TIMER_FADE`]).
    pub fn gains(&self, at: Instant) -> (Vec<(&'static str, f32)>, f32) {
        let g = self
            .on
            .iter()
            .map(|&k| (k, gain(self.levels.get(k).copied().unwrap_or(0))))
            .collect();
        let master = match self.deadline {
            Some(d) => {
                (d.saturating_duration_since(at).as_secs_f32() / TIMER_FADE.as_secs_f32()).min(1.0)
            }
            None => 1.0,
        };
        (g, master)
    }

    pub fn status(&self, now: Instant) -> Status {
        Status {
            sounds: self
                .order
                .iter()
                .map(|&k| SoundStatus {
                    key: k.to_string(),
                    on: self.is_on(k),
                    level: self.levels.get(k).copied().unwrap_or(0),
                })
                .collect(),
            on: self.on.len(),
            timer: self
                .left(now)
                .map(|d| Duration::from_secs(d.as_secs_f64().ceil() as u64)),
            timer_minutes: self.deadline.and(self.asked),
        }
    }
}

/// Whole minutes, rounded up (59 s left = 1 minute).
fn minutes_up(d: Duration) -> u64 {
    (d.as_secs_f64() / 60.0).ceil() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOUNDS: [(&str, u8); 6] = [
        ("rain", 70),
        ("fireplace", 70),
        ("storm", 60),
        ("wind", 60),
        ("white-noise", 40),
        ("pink-noise", 40),
    ];

    fn board() -> Board {
        Board::new(&SOUNDS, &[], &HashMap::new())
    }

    fn on(k: &str) -> Command {
        Command::On(k.into())
    }

    #[test]
    fn at_most_four_and_an_unknown_one() {
        let mut b = board();
        let t = Instant::now();
        for k in ["rain", "fireplace", "storm", "wind"] {
            assert_eq!(b.apply(&on(k), t), Ok(Changed::default()));
        }
        assert_eq!(b.apply(&on("white-noise"), t), Err(Refusal::TooMany));
        assert_eq!(
            b.apply(&Command::Toggle("white-noise".into()), t),
            Err(Refusal::TooMany)
        );
        assert_eq!(
            b.apply(&on("rain"), t),
            Ok(Changed::default()),
            "already on"
        );
        assert_eq!(b.status(t).on, 4);
        b.apply(&Command::Toggle("storm".into()), t).unwrap();
        b.apply(&on("white-noise"), t).unwrap();
        assert!(b.is_on("white-noise") && !b.is_on("storm"));
        assert_eq!(
            b.apply(&on("city"), t),
            Err(Refusal::Unknown("city".into()))
        );
        b.apply(&Command::AllOff, t).unwrap();
        assert!(!b.any_on());
    }

    #[test]
    fn levels_order_and_gains() {
        let mut b = board();
        let t = Instant::now();
        let lv = |k: &str, l| Command::Level {
            key: k.into(),
            level: l,
        };
        assert_eq!(b.apply(&lv("rain", 50), t), Ok(Changed { saved: true }));
        assert_eq!(b.apply(&lv("rain", 50), t), Ok(Changed { saved: false }));
        b.apply(&lv("wind", 250), t).unwrap();
        assert_eq!(b.levels()["wind"], 100);
        b.apply(&on("rain"), t).unwrap();
        let (g, master) = b.gains(t);
        assert_eq!(g, [("rain", 0.25)]);
        assert_eq!(master, 1.0);
        let c = b
            .apply(
                &Command::Order(vec!["wind".into(), "nope".into(), "rain".into()]),
                t,
            )
            .unwrap();
        assert!(c.saved);
        assert_eq!(&b.order()[..3], ["wind", "rain", "fireplace"]);
        assert_eq!(b.order().len(), SOUNDS.len());
        let s = b.status(t);
        assert_eq!(s.sounds[1].key, "rain");
        assert!(s.sounds[1].on && s.sounds[1].level == 50);
    }

    /// Saved order and levels: unknown keys left out, missing sounds after the others, a level
    /// over 100 as 100.
    #[test]
    fn from_what_was_saved() {
        let levels = HashMap::from([("rain".to_string(), 20u8), ("city".to_string(), 50)]);
        let b = Board::new(
            &SOUNDS,
            &["storm".into(), "city".into(), "rain".into(), "storm".into()],
            &levels,
        );
        assert_eq!(&b.order()[..3], ["storm", "rain", "fireplace"]);
        assert_eq!(b.levels()["rain"], 20);
        assert_eq!(b.levels()["fireplace"], 70);
        assert!(!b.levels().contains_key("city"));
        assert!(!b.any_on(), "nothing is on at the start");
    }

    /// The timer counts down by minutes, fades over its last ten seconds, then turns all off;
    /// cancelled or turned off with the last sound, nothing happens.
    #[test]
    fn the_sleep_timer() {
        let mut b = board();
        let t0 = Instant::now();
        let s = Duration::from_secs;
        assert_eq!(
            b.apply(&Command::Timer(Some(30)), t0),
            Err(Refusal::NothingOn)
        );
        b.apply(&on("rain"), t0).unwrap();
        b.apply(&Command::Timer(Some(30)), t0).unwrap();
        assert_eq!(b.status(t0).timer, Some(s(30 * 60)));
        assert_eq!(b.status(t0).timer_minutes, Some(30));
        assert!(!b.minute_tick(t0), "30 minutes already told");
        assert!(!b.minute_tick(t0 + s(59)));
        assert!(b.minute_tick(t0 + s(61)), "29 minutes left");
        assert!(!b.minute_tick(t0 + s(62)));
        assert_eq!(b.next_wake(t0 + s(61)), Some(t0 + s(120)));
        assert_eq!(b.gains(t0 + s(29 * 60)).1, 1.0);
        let m = b.gains(t0 + s(30 * 60 - 5)).1;
        assert!((m - 0.5).abs() < 1e-3, "half way through the fade: {m}");
        assert_eq!(b.gains(t0 + s(30 * 60)).1, 0.0);
        assert!(!b.expire(t0 + s(30 * 60 - 1)));
        assert!(b.any_on());
        assert!(b.expire(t0 + s(30 * 60)));
        assert!(!b.any_on() && b.status(t0).timer.is_none());
        // Restarted, cancelled; restarted, then the last sound off.
        b.apply(&on("rain"), t0).unwrap();
        b.apply(&Command::Timer(Some(90)), t0).unwrap();
        b.apply(&Command::Timer(Some(60)), t0).unwrap();
        assert_eq!(b.status(t0).timer, Some(s(3600)));
        assert_eq!(b.status(t0).timer_minutes, Some(60), "the last one set");
        b.apply(&Command::Timer(None), t0).unwrap();
        assert_eq!(b.status(t0).timer_minutes, None);
        assert!(!b.expire(t0 + s(7200)) && b.any_on());
        b.apply(&Command::Timer(Some(0)), t0).unwrap();
        assert_eq!(b.status(t0).timer, Some(s(60)), "at least a minute");
        b.apply(&Command::Off("rain".into()), t0).unwrap();
        assert!(b.status(t0).timer.is_none());
    }

    #[test]
    fn level_to_gain() {
        assert_eq!(gain(0), 0.0);
        assert_eq!(gain(100), 1.0);
        assert_eq!(gain(50), 0.25);
        assert_eq!(gain(200), 1.0);
    }
}
