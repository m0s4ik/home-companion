// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Who may connect to the MCP server: the entries of brain.toml's `allow` (addresses or names)
//! or, when it is empty, Home Assistant's own address from its URL. Besides them, the addresses
//! the body learned after the QR link (`Brain::learned_allow`).
//!
//! It only ever opens to addresses it knows: a list that resolves to nothing lets nobody in.
//! Names are looked up at start; those without an address yet (no network or DNS at boot) are
//! tried again until they have one.

use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use crate::config::Config;

/// The pause before the unresolved names are tried again: doubled each time, up to the last.
const RETRY_FIRST: Duration = Duration::from_secs(5);
const RETRY_LAST: Duration = Duration::from_secs(60);

pub struct Allow {
    /// `allow` has entries: Home Assistant's URL and loopback do not count.
    configured: bool,
    /// Each name or address with what it resolved to (empty = not yet).
    entries: Mutex<Vec<(String, Vec<IpAddr>)>>,
}

impl Allow {
    /// The list of `cfg`, nothing looked up yet.
    pub fn new(cfg: &Config) -> Allow {
        let configured = !cfg.allow.is_empty();
        let names = if configured {
            cfg.allow.iter().map(|a| a.trim().to_string()).collect()
        } else {
            crate::ha::endpoint(&cfg.home_assistant.url)
                .map(|(host, _, _)| vec![host])
                .unwrap_or_default()
        };
        Allow {
            configured,
            entries: Mutex::new(names.into_iter().map(|n| (n, Vec::new())).collect()),
        }
    }

    fn entries(&self) -> MutexGuard<'_, Vec<(String, Vec<IpAddr>)>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The addresses let in now. Without `allow`, loopback until Home Assistant's is known.
    pub fn addresses(&self) -> Vec<IpAddr> {
        let known: Vec<IpAddr> = self.entries().iter().flat_map(|e| e.1.clone()).collect();
        if known.is_empty() && !self.configured {
            return vec![Ipv4Addr::LOCALHOST.into()];
        }
        known
    }

    /// The entries without an address.
    pub fn unresolved(&self) -> Vec<String> {
        self.entries()
            .iter()
            .filter(|e| e.1.is_empty())
            .map(|e| e.0.clone())
            .collect()
    }

    /// `peer` is in the list or in `learned`. An IPv4 peer of a `[::]` listener
    /// (`::ffff:192.0.2.10`) is compared as IPv4.
    pub fn lets_in(&self, peer: IpAddr, learned: &[IpAddr]) -> bool {
        let peer = peer.to_canonical();
        let known = self.addresses();
        known
            .iter()
            .chain(learned)
            .any(|a| a.to_canonical() == peer)
    }

    /// Looks up the entries without an address (`lookup` runs without the lock: DNS may take
    /// seconds).
    pub fn resolve(&self, lookup: impl Fn(&str) -> Vec<IpAddr>) {
        for name in self.unresolved() {
            // `0.0.0.0` or `::` is a DNS filter's "no", not an address to connect from.
            let mut found = lookup(&name);
            found.retain(|a| !a.is_unspecified());
            for e in self.entries().iter_mut().filter(|e| e.0 == name) {
                e.1.clone_from(&found);
            }
        }
    }

    /// What is let in, for the journal: an error when a filled `allow` lets nobody in.
    pub fn log(&self) {
        let (known, missing) = (self.addresses(), self.unresolved());
        if self.configured && known.is_empty() {
            log::error!(
                event = "brain_allow";
                "no entry of `allow` in brain.toml resolves to an address ({missing:?}): only the \
                 addresses learned from Home Assistant may connect; trying again"
            );
            return;
        }
        if !missing.is_empty() {
            log::warn!(event = "brain_allow"; "allowed hosts that do not resolve: {missing:?}; trying again");
        }
        log::info!("connections accepted only from {known:?}");
    }

    /// Tries the unresolved entries again until each has an address.
    pub fn keep_resolving(
        &self,
        lookup: impl Fn(&str) -> Vec<IpAddr>,
        mut pause: impl FnMut(Duration),
    ) {
        let mut wait = RETRY_FIRST;
        let mut missing = self.unresolved().len();
        while missing > 0 {
            pause(wait);
            wait = (wait * 2).min(RETRY_LAST);
            self.resolve(&lookup);
            let left = self.unresolved().len();
            if left != missing {
                missing = left;
                self.log();
            }
        }
    }
}

/// Every address of a name (or the address itself); empty when it is not one or does not resolve.
pub fn lookup(name: &str) -> Vec<IpAddr> {
    if name.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<IpAddr> = Vec::new();
    for a in (name, 0).to_socket_addrs().into_iter().flatten() {
        if !out.contains(&a.ip()) {
            out.push(a.ip());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    fn list(allow: &[&str], url: &str) -> Allow {
        let mut cfg = Config {
            allow: allow.iter().map(|a| a.to_string()).collect(),
            ..Config::default()
        };
        cfg.home_assistant.url = url.into();
        Allow::new(&cfg)
    }

    /// A DNS that knows `ha.example` (two addresses); addresses are themselves.
    fn dns(name: &str) -> Vec<IpAddr> {
        match name {
            "ha.example" => vec![ip("2001:db8::10"), ip("192.0.2.10")],
            "blocked.example" => vec![ip("0.0.0.0"), ip("::")],
            n => n.parse().into_iter().collect(),
        }
    }

    const STRANGERS: [&str; 4] = ["192.0.2.66", "127.0.0.1", "::1", "2001:db8::66"];

    #[test]
    fn no_list_is_home_assistants_address() {
        let a = list(&[], "http://ha.example:8123");
        // Not resolved yet: loopback only, never anyone.
        assert!(a.lets_in(ip("127.0.0.1"), &[]));
        assert!(!a.lets_in(ip("192.0.2.10"), &[]));
        a.resolve(dns);
        assert!(a.lets_in(ip("192.0.2.10"), &[]) && a.lets_in(ip("2001:db8::10"), &[]));
        assert!(STRANGERS.iter().all(|s| !a.lets_in(ip(s), &[])));
        // No URL either (the QR link's comes later): loopback and what the body learned.
        let a = list(&[], "");
        a.resolve(dns);
        assert_eq!(a.addresses(), [ip("127.0.0.1")]);
        assert!(a.unresolved().is_empty());
        assert!(a.lets_in(ip("192.0.2.11"), &[ip("192.0.2.11")]));
        assert!(!a.lets_in(ip("192.0.2.66"), &[ip("192.0.2.11")]));
    }

    #[test]
    fn a_resolved_list_lets_in_only_its_addresses() {
        // Spaces around an entry do not lose it; Home Assistant's URL does not count.
        let a = list(&[" 192.0.2.20 ", "2001:db8::20"], "http://ha.example:8123");
        a.resolve(dns);
        assert!(a.unresolved().is_empty());
        assert!(a.lets_in(ip("192.0.2.20"), &[]) && a.lets_in(ip("2001:db8::20"), &[]));
        // An IPv4 peer as a `[::]` listener sees it.
        assert!(a.lets_in(ip("::ffff:192.0.2.20"), &[]));
        assert!(!a.lets_in(ip("::ffff:192.0.2.66"), &[]));
        assert!(!a.lets_in(ip("192.0.2.10"), &[]));
        assert!(STRANGERS.iter().all(|s| !a.lets_in(ip(s), &[])));
    }

    #[test]
    fn a_list_that_resolves_to_nothing_lets_nobody_in() {
        for bad in [
            &["nowhere.example"][..],
            &[""],
            &["  "],
            &["192.0.2.0/24"],
            &["192.0.2.999"],
            &["2001:db8::zz"],
            &["192.0.2.10:8123"],
            &["blocked.example"],
            &["", "nowhere.example"],
        ] {
            let a = list(bad, "http://ha.example:8123");
            // Before the first lookup and after it.
            for _ in 0..2 {
                assert!(a.addresses().is_empty(), "{bad:?}");
                assert_eq!(a.unresolved().len(), bad.len(), "{bad:?}");
                assert!(!a.lets_in(ip("192.0.2.10"), &[]), "{bad:?}");
                assert!(STRANGERS.iter().all(|s| !a.lets_in(ip(s), &[])), "{bad:?}");
                a.resolve(dns);
            }
            // Home Assistant's own, from the body, stays in.
            assert!(a.lets_in(ip("192.0.2.11"), &[ip("192.0.2.11")]));
        }
    }

    #[test]
    fn a_partly_resolved_list_is_only_its_resolved_part() {
        let a = list(&["ha.example", "nowhere.example", ""], "");
        a.resolve(dns);
        assert_eq!(a.addresses(), [ip("2001:db8::10"), ip("192.0.2.10")]);
        assert_eq!(a.unresolved(), ["nowhere.example", ""]);
        assert!(STRANGERS.iter().all(|s| !a.lets_in(ip(s), &[])));
    }

    #[test]
    fn a_name_without_dns_at_boot_is_tried_again() {
        let a = list(&["ha.example", "192.0.2.20"], "");
        let tries = Cell::new(0);
        let late = |n: &str| {
            if n == "ha.example" {
                tries.set(tries.get() + 1);
                if tries.get() < 7 {
                    return Vec::new();
                }
            }
            dns(n)
        };
        a.resolve(late);
        assert_eq!(a.addresses(), [ip("192.0.2.20")]);
        let mut waits = Vec::new();
        a.keep_resolving(late, |d| {
            assert!(!a.lets_in(ip("192.0.2.10"), &[]));
            waits.push(d.as_secs());
        });
        assert_eq!(waits, [5, 10, 20, 40, 60, 60]);
        assert!(a.lets_in(ip("192.0.2.10"), &[]) && a.lets_in(ip("192.0.2.20"), &[]));
        assert!(!a.lets_in(ip("192.0.2.66"), &[]));
        // Everything resolved: no more lookups.
        a.keep_resolving(late, |_| panic!("nothing left to look up"));
        assert_eq!(tries.get(), 7);
    }

    /// The system's own lookup, with what needs no DNS.
    #[test]
    fn system_lookup() {
        assert_eq!(lookup("192.0.2.10"), [ip("192.0.2.10")]);
        assert_eq!(lookup("2001:db8::10"), [ip("2001:db8::10")]);
        for bad in ["", "192.0.2.0/24", "192.0.2.10:8123", "a\0b"] {
            assert!(lookup(bad).is_empty(), "{bad:?}");
        }
    }
}
