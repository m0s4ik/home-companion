// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! "Only its own room": the mode's state and its PIN. On, the device's voice acts on one room
//! only and everything else (the other rooms, the settings, Home Assistant's view) asks for a
//! 4-digit PIN typed on the screen. Pure: the time ([`Now`]) and the random bytes come from the
//! caller; the file is `<state_dir>/room-lock.json` (0600).
//!
//! - The mode is on **if and only if the file is there** ([`is_on`]): removing it from a terminal is the way
//!   back in for who forgot the PIN. A file that is there but cannot be read (damaged, wrong
//!   permissions) is the mode on with no PIN that opens and no speech for Home Assistant: it fails
//!   closed, and the pad says to reset it from a terminal.
//! - Only a salted SHA-256 of the PIN is kept. Four digits are ten thousand tries for whoever has
//!   the file: the hash keeps the PIN out of sight, what keeps a finger out are the waits.
//! - [`FREE_TRIES`] wrong PINs, then a wait after each further one ([`WAITS`], the last repeats).
//!   The count is on disk before the answer is given, so pulling the plug forgives nothing; the
//!   right PIN clears it. A PIN typed during a wait is not even looked at.
//! - The clock: a wait begun by this process runs on the monotonic clock only. One read from the
//!   disk starts again for what the wall clock says is left, never more than its whole length: a
//!   device that starts with its clock in 1970 waits once more, it is not locked for years.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::panel::sessions::{Now, Rng, same};
use crate::panel::sha256;

pub const FILE: &str = "room-lock.json";
pub const PIN_LEN: usize = 4;
/// Wrong PINs before the first wait (the fifth starts it).
pub const FREE_TRIES: u32 = 5;
/// The waits, from the [`FREE_TRIES`]th wrong PIN on; the last one repeats.
pub const WAITS: [Duration; 4] = [
    Duration::from_secs(60),
    Duration::from_secs(5 * 60),
    Duration::from_secs(15 * 60),
    Duration::from_secs(60 * 60),
];
const SALT_BYTES: usize = 16;

/// The file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Stored {
    /// Home Assistant's area the device is held to.
    area_id: String,
    /// Its name, for the screen (the area may be renamed later: it is only words).
    room: String,
    salt: String,
    /// Hex of SHA-256(salt + PIN).
    pin: String,
    #[serde(default)]
    failures: u32,
    /// Unix seconds; 0 = no wait.
    #[serde(default)]
    blocked_until: u64,
}

impl Stored {
    fn sound(&self) -> bool {
        let hex = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_hexdigit());
        !self.area_id.is_empty() && hex(&self.salt, SALT_BYTES * 2) && hex(&self.pin, 64)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
enum State {
    /// No file.
    #[default]
    Off,
    On(Stored),
    /// A file nobody can read: on, and no PIN opens.
    Broken,
}

/// A wait running now.
#[derive(Debug, Clone, Copy)]
struct Wait {
    from: Now,
    len: Duration,
    /// Read from the disk: the wall clock may end it too (set right after the start).
    wall_until: Option<u64>,
}

impl Wait {
    fn left(&self, now: Now) -> Option<Duration> {
        if self.wall_until.is_some_and(|u| now.wall >= u) {
            return None;
        }
        let left = self
            .len
            .saturating_sub(now.mono.saturating_duration_since(self.from.mono));
        (!left.is_zero()).then_some(left)
    }
}

/// What a PIN got ([`RoomLock::check`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    Right,
    /// Wrong; so many more before a wait.
    Wrong {
        left: u32,
    },
    /// Wrong once too many, or typed during a wait: nothing is looked at for this long.
    Wait(Duration),
    /// The file cannot be read: no PIN opens, it is reset from a terminal.
    Broken,
    /// The mode is off: there is no PIN to check.
    Off,
}

#[derive(Debug, Default)]
pub struct RoomLock {
    /// None: nothing on disk (demos): the mode can be set for the pictures only.
    path: Option<PathBuf>,
    state: State,
    wait: Option<Wait>,
}

/// The mode is on for the body that keeps its state in `dir`: its file is there, readable or
/// not. The one rule, for the screen, for the voice (`Core::voice_off`) and for the setup's check
/// (`ha/setup/seal.rs`): only what certainly is not there is off.
pub fn is_on(dir: &Path) -> bool {
    there(&dir.join(FILE))
}

fn there(file: &Path) -> bool {
    match std::fs::symlink_metadata(file) {
        Ok(_) => true,
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

/// Four ASCII digits, nothing else.
pub fn is_pin(s: &str) -> bool {
    s.len() == PIN_LEN && s.bytes().all(|b| b.is_ascii_digit())
}

/// The wait after this many wrong PINs in a row (None: still free).
pub fn wait_after(failures: u32) -> Option<Duration> {
    let nth = failures.checked_sub(FREE_TRIES)? as usize;
    Some(WAITS[nth.min(WAITS.len() - 1)])
}

fn hash(salt: &str, pin: &str) -> String {
    sha256::hex(&sha256::digest(format!("{salt}{pin}").as_bytes()))
}

impl RoomLock {
    pub fn load(dir: &Path, now: Now) -> RoomLock {
        let mut l = RoomLock {
            path: Some(dir.join(FILE)),
            ..Default::default()
        };
        l.reload(now);
        l
    }

    /// The file read again: true when the mode or its room changed (removed from a terminal, say).
    /// A wait running here goes on when the file still tells it.
    pub fn reload(&mut self, now: Now) -> bool {
        let Some(path) = &self.path else { return false };
        let new = match std::fs::read_to_string(path) {
            Ok(t) => match serde_json::from_str::<Stored>(&t) {
                Ok(s) if s.sound() => State::On(s),
                _ => State::Broken,
            },
            Err(_) if there(path) => State::Broken,
            Err(_) => State::Off,
        };
        if new == self.state {
            return false;
        }
        if let (State::On(had), State::On(read)) = (&self.state, &new)
            && (&had.area_id, &had.salt, &had.pin) == (&read.area_id, &read.salt, &read.pin)
        {
            // The same PIN for the same room: the tries and the wait are counted here, the file
            // only follows. What could not be written (a full disk) is not forgiven.
            return false;
        }
        if new == State::Broken {
            log::error!(event = "room_lock"; "{}: cannot be read: the mode stays on and no PIN opens; remove the file to turn it off", path.display());
        }
        self.wait = match &new {
            State::On(s) => wait_after(s.failures).and_then(|full| {
                let left = Duration::from_secs(s.blocked_until.saturating_sub(now.wall)).min(full);
                (!left.is_zero()).then_some(Wait {
                    from: now,
                    len: left,
                    wall_until: Some(s.blocked_until),
                })
            }),
            _ => None,
        };
        self.state = new;
        true
    }

    /// The mode is on (a file that cannot be read included).
    pub fn on(&self) -> bool {
        self.state != State::Off
    }

    pub fn broken(&self) -> bool {
        self.state == State::Broken
    }

    /// The room it is held to: (area_id, name). None when off or unreadable.
    pub fn room(&self) -> Option<(&str, &str)> {
        match &self.state {
            State::On(s) => Some((&s.area_id, &s.room)),
            _ => None,
        }
    }

    /// The wait running now, if any.
    pub fn wait_left(&self, now: Now) -> Option<Duration> {
        self.wait.and_then(|w| w.left(now))
    }

    /// A PIN typed on the screen. A wrong one is counted on disk before this returns.
    pub fn check(&mut self, pin: &str, now: Now) -> Check {
        if let Some(left) = self.wait_left(now) {
            return Check::Wait(left);
        }
        let s = match &mut self.state {
            State::Off => return Check::Off,
            State::Broken => return Check::Broken,
            State::On(s) => s,
        };
        let right = is_pin(pin) && same(&hash(&s.salt, pin), &s.pin);
        self.wait = None;
        if right {
            if s.failures != 0 || s.blocked_until != 0 {
                s.failures = 0;
                s.blocked_until = 0;
                self.write_or_log();
            }
            return Check::Right;
        }
        s.failures = s.failures.saturating_add(1);
        let failures = s.failures;
        let wait = wait_after(failures);
        s.blocked_until = wait.map_or(0, |w| now.wall.saturating_add(w.as_secs()));
        self.wait = wait.map(|len| Wait {
            from: now,
            len,
            wall_until: None,
        });
        // A write that fails (a full disk) still counts here, until the next start.
        self.write_or_log();
        log::warn!(event = "room_lock_wrong", failures = failures, wait_s = wait.map_or(0, |w| w.as_secs()); "room lock: wrong PIN ({failures} in a row)");
        match wait {
            Some(w) => Check::Wait(w),
            None => Check::Wrong {
                left: FREE_TRIES - failures,
            },
        }
    }

    /// The mode turned on for this room, or its PIN changed: written before it counts. Err: the
    /// state is as before.
    pub fn enable(
        &mut self,
        area_id: &str,
        room: &str,
        pin: &str,
        rng: Rng,
    ) -> std::io::Result<()> {
        let mut salt = [0u8; SALT_BYTES];
        if !is_pin(pin) || area_id.is_empty() || !rng(&mut salt) {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let salt = sha256::hex(&salt);
        let s = Stored {
            area_id: area_id.into(),
            room: room.into(),
            pin: hash(&salt, pin),
            salt,
            failures: 0,
            blocked_until: 0,
        };
        self.write(&s)?;
        self.state = State::On(s);
        self.wait = None;
        Ok(())
    }

    /// A new PIN for the same room.
    pub fn change_pin(&mut self, pin: &str, rng: Rng) -> std::io::Result<()> {
        let Some((area, room)) = self.room().map(|(a, r)| (a.to_string(), r.to_string())) else {
            return Err(std::io::ErrorKind::InvalidInput.into());
        };
        self.enable(&area, &room, pin, rng)
    }

    /// The mode turned off: the file goes. Err: still on.
    pub fn disable(&mut self) -> std::io::Result<()> {
        if let Some(path) = &self.path {
            match std::fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        self.state = State::Off;
        self.wait = None;
        Ok(())
    }

    fn write_or_log(&self) {
        if let State::On(s) = &self.state
            && let Err(e) = self.write(s)
        {
            log::error!(event = "room_lock"; "the room lock's file cannot be written: {e}");
        }
    }

    /// The whole file, 0600, under another name and then renamed: never half of one.
    fn write(&self, s: &Stored) -> std::io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = path.with_extension("json.new");
        let _ = std::fs::remove_file(&tmp);
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(&serde_json::to_vec_pretty(s)?)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)?;
        // The rename too, for a plug pulled right after a wrong PIN.
        if let Some(d) = path.parent() {
            std::fs::File::open(d)?.sync_all()?;
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::panel::sessions::tests::{counter, t};
    use std::os::unix::fs::PermissionsExt;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "home-companion-room-lock-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn locked(name: &str) -> (RoomLock, PathBuf) {
        let d = dir(name);
        let mut l = RoomLock::load(&d, t(0));
        assert!(!l.on());
        l.enable("kids_room", "Kids room", "2580", &mut counter())
            .unwrap();
        (l, d)
    }

    /// `n` wrong PINs in a row, each after its wait; the time after the last one.
    fn wrong(l: &mut RoomLock, n: u32, mut at: u64) -> u64 {
        for _ in 0..n {
            if let Some(w) = l.wait_left(t(at)) {
                at += w.as_secs();
            }
            assert!(matches!(
                l.check("0000", t(at)),
                Check::Wrong { .. } | Check::Wait(_)
            ));
        }
        at
    }

    #[test]
    fn the_right_pin_opens_and_a_wrong_one_does_not() {
        let (mut l, d) = locked("right");
        assert!(l.on() && !l.broken());
        assert_eq!(l.room(), Some(("kids_room", "Kids room")));
        assert_eq!(l.check("2580", t(0)), Check::Right);
        for bad in ["", "258", "25800", "2581", "258a", "２５８０"] {
            let (mut l, d) = locked("bad");
            assert_eq!(l.check(bad, t(0)), Check::Wrong { left: 4 }, "{bad}");
            let _ = std::fs::remove_dir_all(d);
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_file_is_private_and_never_holds_the_pin() {
        let (l, d) = locked("file");
        let path = d.join(FILE);
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let text = std::fs::read_to_string(&path).unwrap();
        let s: Stored = serde_json::from_str(&text).unwrap();
        assert!(s.sound());
        assert_ne!(s.pin, sha256::hex(&sha256::digest(b"2580")), "salted");
        assert!(!d.join("room-lock.json.new").exists());
        // The same PIN set again has another salt.
        let mut l = l;
        let mut rng = counter();
        let _ = rng(&mut [0u8; 64]);
        l.change_pin("2580", &mut rng).unwrap();
        let again: Stored = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_ne!((again.salt, again.pin), (s.salt, s.pin));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn five_wrong_pins_then_the_waits_and_the_last_repeats() {
        let (mut l, d) = locked("waits");
        for left in [4, 3, 2, 1] {
            assert_eq!(l.check("0000", t(0)), Check::Wrong { left });
        }
        let mut at = 0;
        for min in [1, 5, 15, 60, 60, 60] {
            let w = Duration::from_secs(min * 60);
            assert_eq!(l.check("0000", t(at)), Check::Wait(w));
            // During the wait not even the right one is looked at, and nothing is counted.
            assert_eq!(l.check("2580", t(at)), Check::Wait(w));
            let one = Duration::from_secs(1);
            assert_eq!(l.check("2580", t(at + min * 60 - 1)), Check::Wait(one));
            at += min * 60;
            assert_eq!(l.wait_left(t(at)), None);
        }
        // The right one clears the count: five free tries again.
        assert_eq!(l.check("2580", t(at)), Check::Right);
        assert_eq!(l.check("0000", t(at)), Check::Wrong { left: 4 });
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_count_and_the_wait_survive_a_restart() {
        let (mut l, d) = locked("restart");
        wrong(&mut l, 4, 0);
        // The plug pulled right after the answer: the count is on disk.
        let mut l = RoomLock::load(&d, t(10));
        assert_eq!(l.check("0000", t(10)), Check::Wait(WAITS[0]));
        let mut l = RoomLock::load(&d, t(30));
        assert_eq!(l.wait_left(t(30)), Some(Duration::from_secs(40)));
        assert!(matches!(l.check("2580", t(30)), Check::Wait(_)));
        // Over: the next wrong one waits longer, the right one opens.
        assert_eq!(l.check("0000", t(70)), Check::Wait(WAITS[1]));
        let mut l = RoomLock::load(&d, t(70 + 300));
        assert_eq!(l.check("2580", t(370)), Check::Right);
        assert_eq!(
            RoomLock::load(&d, t(371)).check("0000", t(371)),
            Check::Wrong { left: 4 }
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_clock_set_back_neither_opens_nor_locks_forever() {
        let (mut l, d) = locked("clock");
        let at = wrong(&mut l, 5, 0);
        // Here, set back or forward by a year: the wait is the same minute.
        for wall in [1, 1_800_000_000 + 86_400 * 365] {
            let shifted = |s: u64| Now { wall, ..t(at + s) };
            assert!(l.wait_left(shifted(59)).is_some());
            assert!(l.wait_left(shifted(60)).is_none());
        }
        // Started again in 1970: the whole minute once more, not fifty years.
        let old = |s: u64| Now {
            wall: 100 + s,
            ..t(at + s)
        };
        let l = RoomLock::load(&d, old(0));
        assert_eq!(l.wait_left(old(0)), Some(WAITS[0]));
        assert!(l.wait_left(old(60)).is_none());
        // The clock comes right in the meantime: what is over is over.
        assert!(l.wait_left(t(at + 61)).is_none());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn no_file_is_off_and_an_unreadable_one_is_on() {
        let d = dir("broken");
        let mut l = RoomLock::load(&d, t(0));
        assert!(!l.on());
        assert_eq!(l.check("2580", t(0)), Check::Off);
        for text in [
            "",
            "{",
            "[]",
            "{\"area_id\": \"kids_room\"}",
            r#"{"area_id":"kids_room","room":"Kids room","salt":"","pin":""}"#,
            r#"{"area_id":"","room":"","salt":"00112233445566778899aabbccddeeff","pin":"00"}"#,
        ] {
            std::fs::write(d.join(FILE), text).unwrap();
            let mut l = RoomLock::load(&d, t(0));
            assert!(l.on() && l.broken(), "{text}");
            assert_eq!(l.room(), None);
            assert_eq!(l.check("2580", t(0)), Check::Broken);
            assert!(l.change_pin("1234", &mut counter()).is_err());
        }
        // Not a file at all, or one that leads nowhere: on too.
        std::fs::remove_file(d.join(FILE)).unwrap();
        std::fs::create_dir(d.join(FILE)).unwrap();
        assert!(RoomLock::load(&d, t(0)).broken() && is_on(&d));
        std::fs::remove_dir(d.join(FILE)).unwrap();
        std::os::unix::fs::symlink(d.join("gone"), d.join(FILE)).unwrap();
        assert!(RoomLock::load(&d, t(0)).broken() && is_on(&d));
        std::fs::remove_file(d.join(FILE)).unwrap();
        // Removed from a terminal while the body runs: off at the next look.
        std::fs::write(d.join(FILE), "{").unwrap();
        assert!(l.reload(t(1)) && l.on());
        assert!(!l.reload(t(2)));
        std::fs::remove_file(d.join(FILE)).unwrap();
        assert!(l.reload(t(3)) && !l.on());
        let _ = std::fs::remove_dir_all(d);
    }

    /// The voice and the setup's check ask without reading the file, the screen reads it: they
    /// never disagree.
    #[test]
    fn everyone_finds_the_mode_on_by_the_same_rule() {
        let d = dir("rule");
        let both = |on: bool| {
            assert_eq!((is_on(&d), RoomLock::load(&d, t(0)).on()), (on, on));
        };
        both(false);
        let mut l = RoomLock::load(&d, t(0));
        l.enable("kids_room", "Kids room", "2580", &mut counter())
            .unwrap();
        both(true);
        std::fs::write(d.join(FILE), "not json").unwrap();
        both(true);
        l.disable().unwrap();
        both(false);
        std::fs::remove_dir_all(&d).unwrap();
        both(false);
    }

    #[test]
    fn reading_the_file_again_shortens_no_wait() {
        let (mut l, d) = locked("again");
        let at = wrong(&mut l, 5, 0);
        let set_forward = Now {
            wall: u64::MAX / 2,
            ..t(at + 1)
        };
        assert!(!l.reload(set_forward));
        assert!(l.wait_left(set_forward).is_some());
        let _ = std::fs::remove_dir_all(d);
    }

    /// A disk that is full or read-only: the file stays as it was, readable. What was counted
    /// here is not forgiven by reading it again.
    #[test]
    fn a_count_that_cannot_be_written_is_not_forgiven() {
        let (mut l, d) = locked("full");
        // In the way of every write (for root too, unlike a directory's permissions).
        let new = d.join("room-lock.json.new");
        std::fs::create_dir_all(new.join("in-the-way")).unwrap();
        for left in [4, 3, 2, 1] {
            assert!(!l.reload(t(0)), "nothing changed on disk");
            assert_eq!(l.check("0000", t(0)), Check::Wrong { left });
        }
        assert!(!l.reload(t(0)));
        assert_eq!(l.check("0000", t(0)), Check::Wait(WAITS[0]));
        assert!(!l.reload(t(1)));
        assert!(matches!(l.check("2580", t(1)), Check::Wait(_)));
        assert!(!l.reload(t(60)));
        assert_eq!(l.check("0000", t(60)), Check::Wait(WAITS[1]));
        // Another PIN or another room is another state, count and all.
        let mut other = RoomLock::load(&d, t(61));
        std::fs::remove_dir_all(&new).unwrap();
        other
            .change_pin("1470", &mut |b: &mut [u8]| {
                b.fill(7);
                true
            })
            .unwrap();
        assert!(l.reload(t(62)));
        assert_eq!(l.check("1470", t(62)), Check::Right);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn off_removes_the_file_and_what_cannot_be_written_is_not_on() {
        let (mut l, d) = locked("off");
        l.disable().unwrap();
        assert!(!l.on() && !d.join(FILE).exists());
        assert!(l.disable().is_ok());
        for (area, pin) in [("", "2580"), ("kids_room", "258"), ("kids_room", "abcd")] {
            assert!(l.enable(area, "Kids room", pin, &mut counter()).is_err());
        }
        // No randomness, no salt, no mode.
        assert!(
            l.enable("kids_room", "Kids room", "2580", &mut |_: &mut [u8]| false)
                .is_err()
        );
        assert!(!l.on());
        let _ = std::fs::remove_dir_all(&d);
        std::fs::write(&d, "a file where the directory was").unwrap();
        assert!(
            l.enable("kids_room", "Kids room", "2580", &mut counter())
                .is_err()
        );
        assert!(!l.on());
        let _ = std::fs::remove_file(d);
    }
}
