// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The time of day as the alarms need it: what it is, and whether it can be believed.
//!
//! A device without a battery for its clock starts with the time it was switched off (systemd
//! puts back the last one it saved), and the right one comes with the network. An alarm judged
//! meanwhile would ring at a wrong time, so the core holds them until the kernel says that the
//! clock was set from the network, at most [`HOLD`] after the start of the device: without a
//! network the time it has is the best there is, and an alarm late is better than none.

use std::sync::Arc;
use std::time::Duration;

/// From the start of the device, at most this long is the clock waited for. Under the time an
/// alarm rings (`[timers] alarm_ring_seconds`), so one that came due meanwhile still rings.
pub const HOLD: Duration = Duration::from_secs(240);

/// Seconds since the epoch, and whether they can be believed (the tests have their own).
#[derive(Clone)]
pub struct Clock {
    now: Arc<dyn Fn() -> f64 + Send + Sync>,
    settled: Arc<dyn Fn() -> bool + Send + Sync>,
    sure: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl std::fmt::Debug for Clock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Clock({}, settled: {})", self.now(), self.settled())
    }
}

/// The wall clock, believed as it is.
impl Default for Clock {
    fn default() -> Clock {
        Clock::new(crate::timers::now_unix, || true)
    }
}

impl Clock {
    pub fn new(
        now: impl Fn() -> f64 + Send + Sync + 'static,
        settled: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Clock {
        let settled = Arc::new(settled);
        Clock {
            now: Arc::new(now),
            settled: settled.clone(),
            sure: settled,
        }
    }

    /// When it is not only the best there is.
    pub fn sure_when(self, sure: impl Fn() -> bool + Send + Sync + 'static) -> Clock {
        Clock {
            sure: Arc::new(sure),
            ..self
        }
    }

    /// The wall clock of a device that may have just started.
    pub fn of_the_device() -> Clock {
        Clock::new(crate::timers::now_unix, settled).sure_when(synchronized)
    }

    pub fn now(&self) -> f64 {
        (self.now)()
    }

    pub fn settled(&self) -> bool {
        (self.settled)()
    }

    /// Set from the network, not only waited for long enough.
    pub fn sure(&self) -> bool {
        (self.sure)()
    }
}

/// Set from the network since the start of the device, or not worth waiting for any more.
pub fn settled() -> bool {
    since_boot().is_none_or(|t| t >= HOLD) || synchronized()
}

/// How long the device has been on, asleep or not.
fn since_boot() -> Option<Duration> {
    #[cfg(target_os = "linux")]
    {
        let mut t = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: clock_gettime only writes into the struct we pass.
        if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut t) } == 0 {
            return Some(Duration::from_secs(t.tv_sec.max(0) as u64));
        }
    }
    None
}

/// The kernel's word (whatever keeps the time: timesyncd, chrony, ntpd), or timesyncd's own
/// mark: the kernel takes its word back after hours without the network, the mark stays.
fn synchronized() -> bool {
    #[cfg(target_os = "linux")]
    {
        if std::path::Path::new("/run/systemd/timesync/synchronized").exists() {
            return true;
        }
        // SAFETY: all zeros is a valid timex, and with `modes` 0 the call only reads the clock's
        // state into it.
        let (state, status) = unsafe {
            let mut t: libc::timex = std::mem::zeroed();
            (libc::adjtimex(&mut t), t.status)
        };
        state >= 0 && status & libc::STA_UNSYNC == 0
    }
    #[cfg(not(target_os = "linux"))]
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_alarm_held_back_still_rings() {
        let ring = crate::config::Config::default().timers.alarm_ring_seconds;
        assert!(HOLD.as_secs() + 30 < ring, "{HOLD:?} of {ring} s");
    }

    #[test]
    fn the_clock_of_a_device_long_on_is_believed() {
        if since_boot().is_some_and(|t| t >= HOLD) {
            assert!(settled() && Clock::of_the_device().settled());
        }
        assert!(Clock::default().settled());
    }
}
