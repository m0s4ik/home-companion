// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! More than one server: every Sendspin server in the house calls the player, which belongs to one
//! at a time (`connection.md`, "Multiple servers (server-initiated)").
//!
//! Two rules are more than the specification asks:
//! - a server that calls again takes the place of its own older connection, which is a dead one
//!   nobody noticed (so does `1.0.0-rc3`);
//! - a server nobody said yes to on the screen does not take the player from one that is playing
//!   and has that yes: otherwise any device in the network could silence the music.

/// Sockets open at once: the server that holds the player and two that are being heard.
pub const MAX_CONNECTIONS: usize = 3;

/// A server as the arbitration sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contender {
    pub server_id: String,
    /// It declares that it plays, or is about to.
    pub playback: bool,
    /// It is paired, or somebody said yes to it on the screen.
    pub trusted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The player was free.
    Admit,
    /// The new one takes the place of the holder.
    Displace,
    /// The holder stays.
    Reject,
}

/// Who has the player when `new` declares itself: it, or the `holder`. `last`: the last server
/// that played here.
pub fn arbitrate(new: &Contender, holder: Option<&Contender>, last: Option<&str>) -> Verdict {
    let Some(holder) = holder else {
        return Verdict::Admit;
    };
    let wins = if new.server_id == holder.server_id {
        true
    } else if holder.playback && holder.trusted && !new.trusted {
        false
    } else if !new.playback && !holder.playback {
        last == Some(&new.server_id)
    } else {
        new.playback
    };
    if wins {
        Verdict::Displace
    } else {
        Verdict::Reject
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(id: &str, playback: bool, trusted: bool) -> Contender {
        Contender {
            server_id: id.into(),
            playback,
            trusted,
        }
    }

    #[test]
    fn the_table_of_the_specification() {
        use Verdict::{Displace, Reject};
        // The new one plays, the holder plays, the last that played, the verdict.
        for (new, holder, last, verdict) in [
            (true, false, None, Displace),
            (true, true, None, Displace),
            (true, true, Some("holder"), Displace),
            (false, true, None, Reject),
            (false, true, Some("new"), Reject),
            (false, false, None, Reject),
            (false, false, Some("holder"), Reject),
            (false, false, Some("other"), Reject),
            (false, false, Some("new"), Displace),
        ] {
            assert_eq!(
                arbitrate(
                    &server("new", new, true),
                    Some(&server("holder", holder, true)),
                    last
                ),
                verdict,
                "{new} {holder} {last:?}"
            );
        }
        assert_eq!(
            arbitrate(&server("new", false, false), None, None),
            Verdict::Admit
        );
    }

    #[test]
    fn a_server_that_calls_again_replaces_itself() {
        for playing in [true, false] {
            assert_eq!(
                arbitrate(
                    &server("a", false, true),
                    Some(&server("a", playing, true)),
                    Some("a")
                ),
                Verdict::Displace
            );
        }
    }

    #[test]
    fn a_stranger_does_not_silence_the_music() {
        let stranger = server("new", true, false);
        let verdict = |holder| arbitrate(&stranger, Some(&holder), None);
        assert_eq!(verdict(server("ma", true, true)), Verdict::Reject);
        // Nothing playing, or another stranger: the ordinary rule, or it could never ask.
        assert_eq!(verdict(server("ma", false, true)), Verdict::Displace);
        assert_eq!(verdict(server("ma", true, false)), Verdict::Displace);
    }
}
