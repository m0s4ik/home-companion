// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What goes into a session and what comes out of it.

use crate::admit::Contender;
use crate::msg::{Controls, Format, Goodbye, Group, Hello, Invalid, Track};
use crate::noise::Wire;
use crate::store::Vault;

/// The same for every connection.
#[derive(Debug, Clone)]
pub struct Config {
    pub wire: Wire,
    pub hello: Hello,
    /// How long before its time the first audio must be here, in milliseconds.
    pub lead_ms: u16,
    /// How much audio the server should keep us ahead, in milliseconds.
    pub min_buffer_ms: u16,
}

/// What the session looks at but does not own.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    /// The local clock (`CLOCK_MONOTONIC_RAW`), in microseconds; for a message, when it arrived.
    pub now: i64,
    pub vault: &'a Vault,
    /// The connection that has the player, when it is another one.
    pub holder: Option<&'a Contender>,
}

/// A moment, on both clocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    pub server_us: i64,
    /// When it is to be heard here, the output delay already taken away.
    pub local_us: i64,
}

/// What happened, for the body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The player was given to this server: the one that had it, if any, is to be sent away with
    /// [`Goodbye::AnotherServer`].
    Admitted {
        server_id: String,
        name: String,
        paired: bool,
        /// The server has a pairing that is not known here any more: to be paired again.
        lost_pairing: bool,
    },
    /// Somebody has to say whether this server may play here: [`Session::approve`] or
    /// [`Session::refuse`]. Once in a connection; [`Refusals`](crate::admit::Refusals) is for those
    /// that follow.
    Consent {
        server_id: String,
        name: String,
    },
    /// This server plays here now: to be remembered as the last one.
    LastServer(String),
    /// The server asked to be forgotten.
    Unpaired(String),
    /// Audio comes, in this format. Again during a stream: the format changes, what is queued stays.
    Start(Format),
    Audio {
        at: Moment,
        pcm: Vec<u8>,
    },
    /// Throw away what is queued, all or from a moment on. The stream goes on.
    Clear(Option<Moment>),
    /// Throw away what is queued: the stream is over.
    End,
    /// Set the volume (0–100).
    Volume(u8),
    Mute(bool),
    /// To be kept: how much earlier than its time the audio has to go out, in milliseconds.
    OutputDelay(u16),
    /// What is playing; all `None` when nothing is known.
    Track(Track),
    Controls(Controls),
    Group(Group),
}

/// Why a connection ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The server speaks another version, or refused ours.
    Incompatible(&'static str),
    /// It broke the protocol.
    Protocol(&'static str),
    /// Encryption: a wrong key, or something changed on the way.
    Forged,
    /// It meant a pairing that is not valid for it.
    WrongKey,
    TooSlow,
    NoRandom,
    /// We said goodbye.
    Goodbye(Goodbye),
}

impl From<Invalid> for Why {
    fn from(e: Invalid) -> Why {
        Why::Protocol(e.0)
    }
}

impl From<crate::noise::NoiseError> for Why {
    fn from(e: crate::noise::NoiseError) -> Why {
        match e {
            crate::noise::NoiseError::NoRandom => Why::NoRandom,
            _ => Why::Forged,
        }
    }
}

/// What comes out, to be done in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// A WebSocket text message.
    Text(String),
    /// A WebSocket binary message.
    Binary(Vec<u8>),
    Event(Event),
    /// Close the connection once the rest is sent. Always the last.
    Close(Why),
}
