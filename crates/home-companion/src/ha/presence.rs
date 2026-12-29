// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Whether Home Assistant holds the satellite's connection: the one truth behind the home's
//! "Home Assistant cannot find Alfred" card, its offline scene and the check's "Listening and
//! voice" row, so they never disagree.
//!
//! There are two links. The body → Home Assistant one (the QR link's token: weather, cards,
//! lists) is the hub's (`HubMsg::Link`). This is the other one: Home Assistant connects to the
//! body, at the address its Wyoming integration has. An integration that is "loaded" says nothing
//! about it: it stays so while Home Assistant looks for the body at an old address.
//!
//! The core tells it as it happens ([`Presence::set`]). A command in another process
//! (`home-companion ha-setup check`) has no core: [`Presence::of_port`] looks for the
//! connection among the system's ([`established`]).
//!
//! It carries two more things, the other way round, both for "Only its own room": the setup tells
//! the core whether that connection leads only to the body's own agent and tools
//! ([`Presence::sealed`]), and the screen whether the brain behind them holds the device to its
//! room ([`Presence::held`]).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Home Assistant tries again every 10 s: away for less than this may be a restart of the
/// body, of Home Assistant or of its integration.
pub const GRACE: Duration = Duration::from_secs(15);

#[derive(Debug, Clone)]
struct Now {
    connected: bool,
    since: Instant,
    /// Read from the system's connections to this port instead of told by the core.
    port: Option<u16>,
    /// See [`Presence::sealed`].
    sealed: bool,
    /// See [`Presence::held`].
    held: bool,
}

#[derive(Debug, Clone)]
pub struct Presence(Arc<Mutex<Now>>);

impl Default for Presence {
    fn default() -> Presence {
        Presence::new(None)
    }
}

impl Presence {
    fn new(port: Option<u16>) -> Presence {
        Presence(Arc::new(Mutex::new(Now {
            connected: false,
            since: Instant::now(),
            port,
            sealed: false,
            held: false,
        })))
    }

    /// For a process without a core: the established connections to the satellite's port.
    pub fn of_port(port: u16) -> Presence {
        Presence::new(Some(port))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Now> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Told by the core: connected and not paused. (Its mute switch in Home Assistant pauses the
    /// satellite and closes the connection, as a reload of the integration does: from here
    /// they look the same, the setup's check tells them apart.)
    pub fn set(&self, connected: bool) {
        let mut n = self.lock();
        if n.connected != connected {
            n.connected = connected;
            n.since = Instant::now();
        }
    }

    /// Told by the setup, from its last check ([`crate::ha::setup::seal`]).
    pub fn set_sealed(&self, sealed: bool) {
        self.lock().sealed = sealed;
    }

    /// What is said here reaches the house only through the brain; false until a check found
    /// it so. "Only its own room" sends no speech otherwise.
    pub fn sealed(&self) -> bool {
        self.lock().sealed
    }

    /// Told by the screen, from the brain's last answer (`ui/screen/room_lock_ui.rs`).
    pub fn set_held(&self, held: bool) {
        self.lock().held = held;
    }

    /// The brain has said, on this connection, that it holds the device to the room it is kept
    /// to: one that has not would do any command at once. "Only its own room" sends no speech
    /// otherwise.
    pub fn held(&self) -> bool {
        self.lock().held
    }

    pub fn is_away(&self) -> bool {
        let mut n = self.lock();
        if let Some(port) = n.port {
            n.connected = ["/proc/net/tcp", "/proc/net/tcp6"]
                .iter()
                .filter_map(|p| std::fs::read_to_string(p).ok())
                .any(|t| established(&t, port));
        }
        !n.connected
    }

    /// Away for longer than a restart takes ([`GRACE`]).
    pub fn is_lost(&self) -> bool {
        self.is_away() && self.lock().since.elapsed() >= GRACE
    }

    /// Waits until Home Assistant is connected, or is certainly not ([`Presence::is_lost`]);
    /// false = it is not.
    pub fn settle(&self) -> bool {
        while self.is_away() {
            if self.is_lost() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        true
    }

    /// Waits up to `wait` for Home Assistant's connection (just asked to connect).
    pub fn wait(&self, wait: Duration) -> bool {
        let until = Instant::now() + wait;
        while self.is_away() {
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        true
    }

    /// Away since `ago` (tests).
    #[doc(hidden)]
    pub fn away_for(ago: Duration) -> Presence {
        let p = Presence::default();
        p.backdate(ago);
        p
    }

    /// As it is since `ago` (tests).
    #[doc(hidden)]
    pub fn backdate(&self, ago: Duration) {
        self.lock().since = Instant::now().checked_sub(ago).unwrap_or_else(Instant::now);
    }
}

/// Whether a table of `/proc/net/tcp{,6}` has an established connection to local port `port`
/// from another address (not the body's own loopback).
pub fn established(table: &str, port: u16) -> bool {
    table.lines().skip(1).any(|l| {
        let mut f = l.split_whitespace().skip(1);
        let (Some(local), Some(remote), Some(state)) = (f.next(), f.next(), f.next()) else {
            return false;
        };
        let on_port = local
            .rsplit_once(':')
            .and_then(|(_, p)| u16::from_str_radix(p, 16).ok())
            == Some(port);
        // 127.x.x.x as the kernel prints it (the bytes backwards), alone or mapped into IPv6,
        // and ::1.
        let addr = remote.split(':').next().unwrap_or("");
        let loopback = match addr.len() {
            8 => addr.ends_with("7F"),
            _ => {
                addr == "00000000000000000000000001000000"
                    || (addr.starts_with("0000000000000000FFFF0000") && addr.ends_with("7F"))
            }
        };
        on_port && state == "01" && !loopback
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "  sl  local_address rem_address   st tx_queue rx_queue\n";

    #[test]
    fn a_connection_to_the_satellites_port_among_the_systems() {
        // 10700 = 29CC.
        let line = |local: &str, remote: &str, st: &str| {
            format!("{HEAD}   0: {local} {remote} {st} 00000000:00000000 00:00000000\n")
        };
        let ha = "0B0200C0:D431"; // 192.0.2.11
        assert!(established(&line("070200C0:29CC", ha, "01"), 10700));
        assert!(
            !established(&line("070200C0:29CC", ha, "0A"), 10700),
            "listening"
        );
        assert!(
            !established(&line("070200C0:29CD", ha, "01"), 10700),
            "the tools"
        );
        assert!(!established(
            &line("0100007F:29CC", "0100007F:D431", "01"),
            10700
        ));
        let mapped = "0000000000000000FFFF00000B0200C0:D431";
        assert!(established(
            &line("0000000000000000FFFF0000070200C0:29CC", mapped, "01"),
            10700
        ));
        let own = "0000000000000000FFFF00000100007F:D431";
        assert!(!established(
            &line("0000000000000000FFFF00000100007F:29CC", own, "01"),
            10700
        ));
        assert!(!established("", 10700));
    }

    #[test]
    fn lost_only_after_the_grace() {
        let p = Presence::default();
        assert!(p.is_away() && !p.is_lost(), "the body has just started");
        assert!(Presence::away_for(GRACE).is_lost());
        assert!(!Presence::away_for(GRACE).settle());
        p.set(true);
        assert!(p.settle() && !p.is_away());
        p.set(false);
        assert!(!p.is_lost(), "from now");
        assert!(!p.wait(Duration::ZERO));
    }
}
