// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! More than one server: every Sendspin server in the house calls the player, which belongs to one
//! at a time (`connection.md`, "Multiple servers (server-initiated)").
//!
//! Two rules are more than the specification asks:
//! - a server that calls again takes the place of its own older connection, which is a dead one
//!   nobody noticed (so does `1.0.0-rc3`);
//! - a server that has a yes, given on the screen or by a pairing, comes before one that has not,
//!   whatever the two are doing: otherwise any device in the network could silence the music, or
//!   keep the house's own server out by calling first. The price: a new server cannot ask for its
//!   yes while a known one is connected; that one has to be turned off, or forgotten here.
//!
//! What a stranger can do is limited too: [`make_room`] keeps the few connections there are for
//! who is known, [`Refusals`] keeps a server that got a no from asking again and again.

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
    } else if new.trusted != holder.trusted {
        new.trusted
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

/// A connection as [`make_room`] sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seat {
    /// When it was opened.
    pub since: i64,
    /// It has the player.
    pub admitted: bool,
    /// The handshake proved that it is a server with a yes or a pairing.
    pub known: bool,
}

/// What to do with a connection that comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Room {
    /// There is a place for it.
    Free,
    /// There is, once this one is closed.
    Close(usize),
    /// There is none: the new one is closed.
    None,
}

/// For who accepts, before a connection is taken: at [`MAX_CONNECTIONS`] the oldest that has not
/// finished its opening goes. So who opens them and says nothing cannot keep a server out for the
/// thirty seconds it is given.
pub fn make_room(open: &[Seat]) -> Room {
    if open.len() < MAX_CONNECTIONS {
        return Room::Free;
    }
    let strangers = open.iter().enumerate();
    let strangers = strangers.filter(|(_, s)| !s.admitted && !s.known);
    match strangers.min_by_key(|(_, s)| s.since) {
        Some((i, _)) => Room::Close(i),
        None => Room::None,
    }
}

/// How long a no holds, in microseconds: an hour.
const REFUSED_FOR: i64 = 3_600_000_000;
/// Servers kept in mind.
const MAX_REFUSED: usize = 8;

/// The servers that got a no on the screen, or no answer. A session asks once
/// ([`Event::Consent`](crate::session::Event::Consent)); this is for the body to keep across
/// connections, so that a server that calls again does not bring the question back.
///
/// Whoever wants to can make a new identity for every call: so with [`MAX_REFUSED`] servers refused in
/// the last hour nobody new is asked about, until the first of them is forgotten.
#[derive(Debug, Clone, Default)]
pub struct Refusals {
    /// The server and until when, the oldest first.
    all: Vec<(String, i64)>,
}

impl Refusals {
    fn forget_old(&mut self, now: i64) {
        self.all.retain(|(_, until)| *until > now);
    }

    /// Somebody said no to this server, or let the question pass.
    pub fn add(&mut self, server_id: &str, now: i64) {
        self.forget_old(now);
        self.all.retain(|(id, _)| id != server_id);
        if self.all.len() < MAX_REFUSED {
            let until = now.saturating_add(REFUSED_FOR);
            self.all.push((server_id.to_string(), until));
        }
    }

    /// Whether to answer no for the user, without asking.
    pub fn holds(&mut self, server_id: &str, now: i64) -> bool {
        self.forget_old(now);
        self.all.len() >= MAX_REFUSED || self.all.iter().any(|(id, _)| id == server_id)
    }

    /// The user is waiting for a server to ask: everything may ask again.
    pub fn clear(&mut self) {
        self.all.clear();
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
    fn who_has_a_yes_comes_first_whatever_it_does() {
        for (known, stranger) in [(true, true), (true, false), (false, true), (false, false)] {
            let (known, stranger) = (server("ma", known, true), server("x", stranger, false));
            for last in [None, Some("ma"), Some("x")] {
                assert_eq!(arbitrate(&stranger, Some(&known), last), Verdict::Reject);
                assert_eq!(arbitrate(&known, Some(&stranger), last), Verdict::Displace);
            }
        }
        // Between two strangers, the ordinary rule: or the second could never ask.
        let (one, two) = (server("x", true, false), server("y", true, false));
        assert_eq!(arbitrate(&two, Some(&one), None), Verdict::Displace);
        let idle = server("y", false, false);
        assert_eq!(arbitrate(&idle, Some(&one), None), Verdict::Reject);
    }

    #[test]
    fn the_silent_ones_make_room() {
        let seat = |since, admitted, known| Seat {
            since,
            admitted,
            known,
        };
        let playing = seat(1, true, true);
        assert_eq!(make_room(&[]), Room::Free);
        assert_eq!(make_room(&[playing, seat(2, false, false)]), Room::Free);
        // The oldest, wherever it is.
        let full = [playing, seat(5, false, false), seat(4, false, false)];
        assert_eq!(make_room(&full), Room::Close(2));
        // Not a known server in the middle of its opening, though older; nor a stranger let in.
        let full = [
            seat(1, true, false),
            seat(2, false, true),
            seat(9, false, false),
        ];
        assert_eq!(make_room(&full), Room::Close(2));
        let full = [playing, seat(2, false, true), seat(3, false, true)];
        assert_eq!(make_room(&full), Room::None);
    }

    #[test]
    fn a_no_holds_for_an_hour() {
        let mut r = Refusals::default();
        assert!(!r.holds("x", 0));
        r.add("x", 0);
        assert!(r.holds("x", REFUSED_FOR - 1) && !r.holds("y", 1));
        assert!(!r.holds("x", REFUSED_FOR));
        assert!(r.all.is_empty());
        r.add("x", 0);
        r.clear();
        assert!(!r.holds("x", 1));
    }

    #[test]
    fn new_names_do_not_bring_the_question_back() {
        let mut r = Refusals::default();
        for n in 0..100 {
            r.add(&n.to_string(), n);
            r.add(&n.to_string(), n);
        }
        assert_eq!(r.all.len(), MAX_REFUSED);
        assert!(r.holds("never seen", 100));
        // The first of them is an hour old.
        assert!(!r.holds("never seen", REFUSED_FOR));
        assert!(r.holds("1", REFUSED_FOR));
    }
}
