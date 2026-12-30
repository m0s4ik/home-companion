// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The announcement on the network (mDNS), which is how Music Assistant finds the player:
//! `avahi-publish-service` (package avahi-utils, there already for `avahi-browse`) tells the system's
//! avahi-daemon, and what it announced goes when it ends. The daemon announces on the
//! interfaces it is configured for, as it does for AirPlay: the program has no option for one.

use std::io::{ErrorKind, Read};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};

pub const PROGRAM: &str = "avahi-publish-service";
const SERVICE: &str = "_sendspin._tcp";
/// An instance's name, in bytes (DNS).
const MAX_INSTANCE: usize = 63;
/// The longest a TXT string may be.
const MAX_TXT: usize = 255;

/// The first wait after it died, in microseconds, and the longest.
const RETRY: i64 = 5_000_000;
const MAX_RETRY: i64 = 300_000_000;

/// The child and its next life.
pub struct Announcer {
    program: PathBuf,
    args: Vec<String>,
    child: Option<(Child, ChildStderr)>,
    /// When to start it again.
    again: i64,
    wait: i64,
}

fn args(name: &str, port: u16) -> Vec<String> {
    let clip = ::sendspin::msg::clip;
    vec![
        // The daemon may start after us, or again.
        "--no-fail".into(),
        // A name may start with a hyphen.
        "--".into(),
        clip(name, MAX_INSTANCE).into(),
        SERVICE.into(),
        port.to_string(),
        format!("path={}", ::sendspin::conn::PATH),
        clip(&format!("name={name}"), MAX_TXT).into(),
    ]
}

impl Announcer {
    /// Nothing runs until [`Announcer::tick`].
    pub fn new(program: &Path, name: &str, port: u16) -> Announcer {
        Announcer {
            program: program.into(),
            args: args(name, port),
            child: None,
            again: i64::MIN,
            wait: RETRY,
        }
    }

    /// Starts it when it is due.
    pub fn tick(&mut self, now: i64) {
        if self.child.is_some() || now < self.again {
            return;
        }
        match self.spawn() {
            Ok(c) => self.child = Some(c),
            Err(e) => self.failed(&e.to_string(), now),
        }
    }

    /// When [`Announcer::tick`] has something to do.
    pub fn next_tick(&self) -> Option<i64> {
        self.child.is_none().then_some(self.again)
    }

    fn spawn(&self) -> std::io::Result<(Child, ChildStderr)> {
        let mut c = Command::new(&self.program);
        c.args(&self.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        // SAFETY: prctl may be called between fork and exec.
        unsafe {
            c.pre_exec(|| {
                // It goes with the thread that announces, however that ends.
                #[cfg(target_os = "linux")]
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let mut child = c.spawn()?;
        let err = child.stderr.take();
        err.map(|e| (child, e))
            .ok_or_else(|| std::io::Error::other("no pipe"))
    }

    fn failed(&mut self, why: &str, now: i64) {
        self.again = now.saturating_add(self.wait);
        log::warn!(event = "sendspin_announce"; "Music Assistant: {PROGRAM}: {why}; again in {} s (without it no server finds this player)", self.wait / 1_000_000);
        self.wait = (self.wait * 2).min(MAX_RETRY);
    }

    /// Readable: it said something, or it ended.
    pub fn fd(&self) -> Option<RawFd> {
        self.child.as_ref().map(|(_, e)| e.as_raw_fd())
    }

    /// To be called when [`Announcer::fd`] is readable.
    pub fn on_ready(&mut self, now: i64) {
        let Some((child, err)) = &mut self.child else {
            return;
        };
        let mut b = [0; 512];
        match err.read(&mut b) {
            Ok(n) if n > 0 => {
                let text = String::from_utf8_lossy(&b[..n]);
                for line in text.lines().filter(|l| !l.trim().is_empty()) {
                    log::debug!("{PROGRAM}: {line}");
                }
                // It announces: the next time it dies is the first again.
                if text.contains("Established") {
                    self.wait = RETRY;
                }
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            _ => {
                let _ = child.kill();
                let why = match child.wait() {
                    Ok(s) => s.to_string(),
                    Err(e) => e.to_string(),
                };
                self.child = None;
                self.failed(&why, now);
            }
        }
    }
}

impl Drop for Announcer {
    fn drop(&mut self) {
        if let Some((child, _)) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    /// A script in the place of avahi's program: no test announces anything.
    fn script(name: &str, body: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hc-announce-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("publish");
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    fn started(a: &mut Announcer) {
        // Another test's fork may hold the script open for writing for a moment.
        let end = Instant::now() + Duration::from_secs(5);
        while a.fd().is_none() {
            assert!(Instant::now() < end, "it does not start");
            a.again = i64::MIN;
            a.tick(0);
            std::thread::sleep(Duration::from_millis(5));
        }
        a.wait = RETRY;
    }

    #[test]
    fn what_is_announced() {
        let all = args("-Music", 8928);
        assert_eq!(
            all,
            [
                "--no-fail",
                "--",
                "-Music",
                "_sendspin._tcp",
                "8928",
                "path=/sendspin",
                "name=-Music"
            ]
        );
        let long = "è".repeat(200);
        let all = args(&long, 1);
        assert!(all[2].len() <= MAX_INSTANCE && all[6].len() <= MAX_TXT);
    }

    #[test]
    fn it_lives_as_long_as_the_announcement() {
        let p = script("lives", "echo $$ > \"$0.pid\"; exec sleep 60");
        let mut a = Announcer::new(&p, "x", 1);
        assert_eq!(a.fd(), None, "nothing before the first tick");
        started(&mut a);
        assert_eq!(a.next_tick(), None);
        let pid = a.child.as_ref().unwrap().0.id();
        drop(a);
        // SAFETY: signal 0 only asks whether the process is there.
        assert_eq!(unsafe { libc::kill(pid as i32, 0) }, -1);
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn it_comes_back_later_and_later() {
        let p = script("dies", "exit 3");
        let mut a = Announcer::new(&p, "x", 1);
        started(&mut a);
        a.on_ready(100);
        assert_eq!((a.fd(), a.next_tick()), (None, Some(100 + RETRY)));
        a.tick(100 + RETRY - 1);
        assert_eq!(a.fd(), None);
        assert_eq!(a.wait, 2 * RETRY);
        // A program that is not there, for a very long time.
        let mut a = Announcer::new(Path::new("/nonexistent/publish"), "x", 1);
        for _ in 0..20 {
            let now = a.again.max(0);
            a.tick(now);
        }
        assert_eq!(a.wait, MAX_RETRY);
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }
}
