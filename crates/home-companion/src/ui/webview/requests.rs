// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What the other threads ask of the view and what they may know of it.

use super::*;

static VIEW_REQUESTED: std::sync::Mutex<Option<crate::brain_link::View>> =
    std::sync::Mutex::new(None);

pub(super) fn take_view_request() -> Option<crate::brain_link::View> {
    VIEW_REQUESTED.lock().ok().and_then(|mut v| v.take())
}

/// Why the view closes when it is to come back by itself ([`Casa::close`]).
pub(super) const TAKEOVER: &str = "a long answer, a timer or a reminder";

/// What the view tells the rest of the body, read from any thread. In tests it is of the thread
/// that sets it: each test has a body of its own there, and they run at once.
pub(super) struct Flag {
    #[cfg(not(test))]
    on: AtomicBool,
    #[cfg(test)]
    name: &'static str,
}

#[cfg(not(test))]
impl Flag {
    const fn new(_name: &'static str) -> Flag {
        Flag {
            on: AtomicBool::new(false),
        }
    }

    pub(super) fn set(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
    }

    pub(super) fn get(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
impl Flag {
    const fn new(name: &'static str) -> Flag {
        Flag { name }
    }

    pub(super) fn set(&self, on: bool) {
        FLAGS.with_borrow_mut(|f| {
            if on {
                f.insert(self.name);
            } else {
                f.remove(self.name);
            }
        });
    }

    pub(super) fn get(&self) -> bool {
        FLAGS.with_borrow(|f| f.contains(self.name))
    }
}

pub(super) static VISIBLE: Flag = Flag::new("visible");

/// Hidden by a long answer, a ringing timer or a reminder: shown again once back home.
pub(super) static COMING_BACK: Flag = Flag::new("coming back");

pub(super) static HOME_REQUESTED: AtomicBool = AtomicBool::new(false);

pub(super) static LOGIN_REQUESTED: AtomicBool = AtomicBool::new(false);

pub(super) static OPEN_REQUESTED: AtomicBool = AtomicBool::new(false);

pub(super) static PRESENT: AtomicBool = AtomicBool::new(false);

/// The connection to Home Assistant (the hub's, ha/hub.rs) is lost, and when the last data came
/// (seconds since the epoch): the home button's offline sign ([`sync`]).
pub(super) static HA_DOWN: AtomicBool = AtomicBool::new(false);

pub(super) static HA_LAST_SEEN: AtomicI64 = AtomicI64::new(0);

/// The connection to Home Assistant is up or lost (from the hub's messages); `last_seen`: when
/// the last data came.
pub fn set_ha_link(up: bool, last_seen: i64) {
    HA_LAST_SEEN.store(last_seen, Ordering::Relaxed);
    HA_DOWN.store(!up, Ordering::Relaxed);
}

/// This body has "Casa" (`[web] enabled`, built with the GPU, not a demo). A view that is only out
/// of order (its helper down, the GPU not there today) is still present: it says so itself.
pub fn present() -> bool {
    PRESENT.load(Ordering::Relaxed)
}

/// "Casa" is on screen (the home underneath stays still and the backlight bright).
pub fn visible() -> bool {
    VISIBLE.get()
}

/// "Casa" is hidden and comes back by itself once the home does ([`TAKEOVER`]).
pub fn coming_back() -> bool {
    COMING_BACK.get()
}

/// Back home from "Casa" (from any thread: Vol+ and Vol− together, keycombo.rs). Works even
/// when the helper hangs: nothing here waits for it.
pub fn request_home() {
    HOME_REQUESTED.store(true, Ordering::Relaxed);
}

/// Linked by QR code: the helper starts again with the new tokens (it reads them only at start).
pub fn request_login() {
    LOGIN_REQUESTED.store(true, Ordering::Relaxed);
}

/// Opens "Casa" (after a link: the user sees Home Assistant at once), as soon as a helper is
/// connected: it shows its own loading (a hidden page does not get far: Home Assistant's frontend
/// waits to be drawn). 12 s at most without one: then the view's own "offline".
pub fn request_open() {
    OPEN_REQUESTED.store(true, Ordering::Relaxed);
}

/// Opens "Casa" at a view the brain asked for (see [`view_path`]).
pub fn request_view(view: crate::brain_link::View) {
    if let Ok(mut v) = VIEW_REQUESTED.lock() {
        *v = Some(view);
    }
}
