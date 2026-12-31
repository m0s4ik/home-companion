// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The messages: JSON in ([`Envelope`], [`FromServer`]) and out (the functions that give a
//! `String`), audio chunks ([`Chunk`]) and long messages in pieces ([`Reassembly`]).
//!
//! From the specification (`messaging.md`, `roles/*/v1.md`): a key not known is ignored, a message
//! not known too; a field that is missing, of another type or out of its range closes the
//! connection. What concerns a role is given as it came (`Value`) and read only if the role is
//! active, because of the inactive ones nothing may be looked at.
//!
//! The limits on size, nesting and repeated keys are those of `1.0.0-rc3`: the servers of today
//! already keep them.

use std::fmt;

use serde::Deserialize;
use serde::de::{DeserializeOwned, DeserializeSeed, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value, json};

use crate::keys::id_bytes;

/// A message before the encryption (`server/init`, `noise/handshake`), at most.
pub const MAX_OPENING: usize = 4096;
/// Objects and arrays inside one another, at most; the outermost is the first.
const MAX_DEPTH: usize = 10;
/// A name, in bytes.
pub const MAX_NAME: usize = 64;
/// A title, an artist, an album, in bytes.
const MAX_TEXT: usize = 255;

/// A message that breaks the protocol: the connection is to be closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Invalid(pub &'static str);

/// Reads any JSON, refusing what is nested too deep and an object with the same key twice.
struct Strict(usize);

impl<'de> DeserializeSeed<'de> for Strict {
    type Value = Value;

    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Strict {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON")
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(v.into())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let inner = self.0.checked_sub(1).ok_or(A::Error::custom("too deep"))?;
        let mut all = Vec::new();
        while let Some(v) = seq.next_element_seed(Strict(inner))? {
            all.push(v);
        }
        Ok(Value::Array(all))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let inner = self.0.checked_sub(1).ok_or(A::Error::custom("too deep"))?;
        let mut all = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            let value = map.next_value_seed(Strict(inner))?;
            if all.insert(key, value).is_some() {
                return Err(A::Error::custom("a repeated key"));
            }
        }
        Ok(Value::Object(all))
    }
}

/// One JSON value and nothing after it.
pub fn json_value(text: &[u8]) -> Result<Value, Invalid> {
    let mut d = serde_json::Deserializer::from_slice(text);
    let v = Strict(MAX_DEPTH)
        .deserialize(&mut d)
        .and_then(|v| d.end().map(|()| v));
    v.map_err(|_| Invalid("not JSON, too deep or with a repeated key"))
}

/// What every message is: a type and an object.
#[derive(Debug, Clone, PartialEq)]
pub struct Envelope {
    pub kind: String,
    pub payload: Value,
}

impl Envelope {
    pub fn parse(text: &[u8]) -> Result<Envelope, Invalid> {
        let bad = Invalid("not a message");
        let Value::Object(mut top) = json_value(text)? else {
            return Err(bad);
        };
        match (top.remove("type"), top.remove("payload")) {
            (Some(Value::String(kind)), Some(payload @ Value::Object(_))) => {
                Ok(Envelope { kind, payload })
            }
            _ => Err(bad),
        }
    }

    /// The payload as `T`.
    pub fn read<T: DeserializeOwned>(self) -> Result<T, Invalid> {
        fields(self.payload)
    }
}

fn fields<T: DeserializeOwned>(v: Value) -> Result<T, Invalid> {
    // An array would do for a struct's fields too, in their order: not on this wire.
    if !v.is_object() {
        return Err(Invalid("not an object"));
    }
    serde_json::from_value(v).map_err(|_| Invalid("a field missing or of another type"))
}

/// Characters that do not show, or that turn the text around them: with them a server could take the
/// look of another one's name.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{61C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

/// A text to show or to write in the journal: at most `max` bytes, with a space for each hidden
/// character.
fn plain(text: &str, max: usize) -> Result<String, Invalid> {
    if text.len() > max {
        return Err(Invalid("a text too long"));
    }
    Ok(text
        .chars()
        .map(|c| if hidden(c) { ' ' } else { c })
        .collect())
}

/// The first `max` bytes of a text, without cutting a character.
pub fn clip(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// `server/init`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ServerInit {
    pub server_id: String,
    pub version: i64,
}

/// `noise/handshake`: its `data`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Handshake {
    pub data: String,
}

/// What the server says in the first Noise message: the pre-shared key it means.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MeantPsk {
    pub psk_id: String,
    pub psk_category: String,
}

impl MeantPsk {
    pub fn parse(text: &[u8]) -> Result<MeantPsk, Invalid> {
        fields(json_value(text)?)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Activate {
    pub activities: Vec<String>,
    /// None = as before.
    #[serde(default)]
    pub active_roles: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct ServerTime {
    pub client_transmitted: i64,
    pub server_received: i64,
    pub server_transmitted: i64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RoleStates {
    #[serde(default)]
    pub metadata: Option<Value>,
    #[serde(default)]
    pub controller: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct StreamStart {
    #[serde(default)]
    pub player: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct StreamClear {
    #[serde(default)]
    pub from_timestamp: Option<i64>,
    #[serde(default)]
    pub roles: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct StreamEnd {
    #[serde(default)]
    pub roles: Option<Vec<String>>,
}

/// Whether a list of roles (missing = all) has the player's.
pub fn for_player(roles: &Option<Vec<String>>) -> bool {
    roles
        .as_ref()
        .is_none_or(|r| r.iter().any(|r| r == "player"))
}

/// `group/update`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub playing: bool,
    pub name: String,
}

/// A message of the encrypted channel.
#[derive(Debug, Clone, PartialEq)]
pub enum FromServer {
    /// `server/hello`: the server's name.
    Hello(String),
    Activate(Activate),
    Time(ServerTime),
    State(RoleStates),
    /// `server/command`: its `player` object.
    Command(Option<Value>),
    StreamStart(StreamStart),
    StreamClear(StreamClear),
    StreamEnd(StreamEnd),
    Group(Group),
    Unpair,
    /// `noise/handshake`: new keys.
    Handshake(Handshake),
    /// Not for us, or newer than us.
    Other(String),
}

impl FromServer {
    pub fn parse(text: &[u8]) -> Result<FromServer, Invalid> {
        #[derive(Deserialize)]
        struct Hello {
            name: String,
        }
        #[derive(Deserialize)]
        struct Command {
            #[serde(default)]
            player: Option<Value>,
        }
        #[derive(Deserialize)]
        struct Update {
            playback_state: String,
            group_id: String,
            group_name: String,
        }
        let e = Envelope::parse(text)?;
        Ok(match e.kind.as_str() {
            "server/hello" => FromServer::Hello(plain(&e.read::<Hello>()?.name, MAX_NAME)?),
            "server/activate" => FromServer::Activate(e.read()?),
            "server/time" => FromServer::Time(e.read()?),
            "server/state" => FromServer::State(e.read()?),
            "server/command" => FromServer::Command(e.read::<Command>()?.player),
            "stream/start" => FromServer::StreamStart(e.read()?),
            "stream/clear" => FromServer::StreamClear(e.read()?),
            "stream/end" => FromServer::StreamEnd(e.read()?),
            "group/update" => {
                let u: Update = e.read()?;
                if id_bytes(&u.group_id).is_none() {
                    return Err(Invalid("a malformed group_id"));
                }
                FromServer::Group(Group {
                    playing: u.playback_state == "playing",
                    name: plain(&u.group_name, MAX_NAME)?,
                })
            }
            "server/unpair" => FromServer::Unpair,
            "noise/handshake" => FromServer::Handshake(e.read()?),
            _ => FromServer::Other(clip(&e.kind, MAX_NAME).to_string()),
        })
    }
}

/// An uncompressed audio format; the only codec here is PCM, 16 bits, little endian.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    pub channels: u16,
    pub sample_rate: u32,
    pub bit_depth: u16,
}

impl Format {
    pub const MONO: Format = Format {
        channels: 1,
        sample_rate: 48_000,
        bit_depth: 16,
    };
    pub const STEREO: Format = Format {
        channels: 2,
        ..Format::MONO
    };

    /// One sample of every channel, in bytes.
    pub fn frame_bytes(&self) -> usize {
        usize::from(self.channels) * usize::from(self.bit_depth) / 8
    }

    /// The `player` object of `stream/start`.
    pub fn parse(v: Value) -> Result<Format, Invalid> {
        #[derive(Deserialize)]
        struct Player {
            codec: String,
            channels: u16,
            sample_rate: u32,
            bit_depth: u16,
        }
        let p: Player = fields(v)?;
        if p.codec != "pcm" {
            return Err(Invalid("a codec that was not offered"));
        }
        Ok(Format {
            channels: p.channels,
            sample_rate: p.sample_rate,
            bit_depth: p.bit_depth,
        })
    }
}

/// `server/command` for the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerCommand {
    /// 0–100.
    Volume(u8),
    Mute(bool),
    /// Milliseconds, 0–[`MAX_DELAY_MS`].
    OutputDelay(u16),
}

/// The longest output delay.
pub const MAX_DELAY_MS: u16 = 5000;

impl PlayerCommand {
    /// None = a command we did not offer.
    pub fn parse(v: Value) -> Result<Option<PlayerCommand>, Invalid> {
        #[derive(Deserialize)]
        struct Command {
            command: String,
            #[serde(default)]
            volume: Option<i64>,
            #[serde(default)]
            mute: Option<bool>,
            #[serde(default)]
            output_delay_ms: Option<i64>,
        }
        let c: Command = fields(v)?;
        let bad = Invalid("a command without its value, or out of its range");
        Ok(match c.command.as_str() {
            "volume" => match c.volume {
                Some(v @ 0..=100) => Some(PlayerCommand::Volume(v as u8)),
                _ => return Err(bad),
            },
            "mute" => Some(PlayerCommand::Mute(c.mute.ok_or(bad)?)),
            "set_output_delay" => match c.output_delay_ms.map(u16::try_from) {
                Some(Ok(ms)) if ms <= MAX_DELAY_MS => Some(PlayerCommand::OutputDelay(ms)),
                _ => return Err(bad),
            },
            _ => None,
        })
    }
}

/// What is playing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Track {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
}

impl Track {
    /// The `metadata` object of `server/state`: the server's time it holds from, and the texts.
    pub fn parse(v: Value) -> Result<(i64, Track), Invalid> {
        #[derive(Deserialize)]
        struct Metadata {
            timestamp: i64,
            #[serde(default)]
            title: Option<String>,
            #[serde(default)]
            artist: Option<String>,
            #[serde(default)]
            album: Option<String>,
        }
        let m: Metadata = fields(v)?;
        let text = |t: Option<String>| t.map(|t| plain(&t, MAX_TEXT)).transpose();
        Ok((
            m.timestamp,
            Track {
                title: text(m.title)?,
                artist: text(m.artist)?,
                album: text(m.album)?,
            },
        ))
    }
}

/// What the screen and the voice may ask the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Remote {
    Play,
    Pause,
    Next,
    Previous,
}

impl Remote {
    fn word(self) -> &'static str {
        match self {
            Remote::Play => "play",
            Remote::Pause => "pause",
            Remote::Next => "next",
            Remote::Previous => "previous",
        }
    }
}

/// Which of them the server takes now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Controls {
    pub play: bool,
    pub pause: bool,
    pub next: bool,
    pub previous: bool,
}

impl Controls {
    /// The `controller` object of `server/state`.
    pub fn parse(v: Value) -> Result<Controls, Invalid> {
        #[derive(Deserialize)]
        struct Controller {
            supported_commands: Vec<String>,
        }
        let c: Controller = fields(v)?;
        let has = |r: Remote| c.supported_commands.iter().any(|c| c == r.word());
        Ok(Controls {
            play: has(Remote::Play),
            pause: has(Remote::Pause),
            next: has(Remote::Next),
            previous: has(Remote::Previous),
        })
    }

    pub fn allow(&self, r: Remote) -> bool {
        match r {
            Remote::Play => self.play,
            Remote::Pause => self.pause,
            Remote::Next => self.next,
            Remote::Previous => self.previous,
        }
    }
}

/// How the player presents itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hello {
    pub name: String,
    pub product: String,
    pub manufacturer: String,
    pub version: String,
    /// What it plays, the preferred first.
    pub formats: Vec<Format>,
    /// How many bytes of audio it can hold.
    pub buffer_capacity: u32,
    /// Whether a server never paired may play here.
    pub unpaired: bool,
}

pub const PLAYER: &str = "player@v1";
pub const CONTROLLER: &str = "controller@v1";
pub const METADATA: &str = "metadata@v1";

fn message(kind: &str, payload: Value) -> String {
    json!({"type": kind, "payload": payload}).to_string()
}

/// `client/hello`. The MAC address, which it could carry, is left out: nobody needs it. Never the
/// `source` role either: it is the microphone.
pub fn client_hello(h: &Hello) -> String {
    let text = |t: &str| clip(t, MAX_NAME).to_string();
    let formats: Vec<Value> = h
        .formats
        .iter()
        .map(|f| {
            json!({
                "codec": "pcm",
                "channels": f.channels,
                "sample_rate": f.sample_rate,
                "bit_depth": f.bit_depth,
            })
        })
        .collect();
    message(
        "client/hello",
        json!({
            "name": text(&h.name),
            "device_info": {
                "product_name": text(&h.product),
                "manufacturer": text(&h.manufacturer),
                "software_version": text(&h.version),
            },
            "supported_roles": [PLAYER, CONTROLLER, METADATA],
            "player@v1_support": {
                "supported_formats": formats,
                "buffer_capacity": h.buffer_capacity,
            },
            "supported_pair_methods": {"pairing_psk": {"locations": ["device"]}},
            "unpaired_access": {"enabled": h.unpaired},
        }),
    )
}

/// What the player reports of itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerState {
    /// 0–100.
    pub volume: u8,
    pub muted: bool,
    pub output_delay_ms: u16,
    pub required_lead_time_ms: u16,
    pub min_buffer_ms: u16,
    /// Whether the server may change the output delay.
    pub delay_settable: bool,
}

/// `client/state`; with the player's part only when its role is active.
pub fn client_state(available: bool, player: Option<&PlayerState>) -> String {
    let mut payload = json!({"available": available});
    if let Some(p) = player {
        let mut commands = vec!["volume", "mute"];
        if p.delay_settable {
            commands.push("set_output_delay");
        }
        payload["player"] = json!({
            "volume": p.volume.min(100),
            "muted": p.muted,
            "output_delay_ms": p.output_delay_ms.min(MAX_DELAY_MS),
            "required_lead_time_ms": p.required_lead_time_ms,
            "min_buffer_ms": p.min_buffer_ms.min(5000),
            "supported_commands": commands,
        });
    }
    message("client/state", payload)
}

pub fn client_time(now: i64) -> String {
    message("client/time", json!({"client_transmitted": now}))
}

pub fn client_command(r: Remote) -> String {
    message(
        "client/command",
        json!({"controller": {"command": r.word()}}),
    )
}

pub fn client_leave() -> String {
    message("client/leave", json!({}))
}

/// Why the player goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Goodbye {
    /// Another server won the player: this one does not call back by itself.
    AnotherServer,
    /// The player goes off.
    Shutdown,
    /// The player will be back at once.
    Restart,
    /// Somebody asked it to go.
    UserRequest,
    /// The server asked for what its key does not allow.
    Unauthorized,
    /// Only paired servers may play here.
    PairingRequired,
    /// Another server holds the player.
    ConcurrentAttempt,
    /// The server asked to be forgotten.
    Unpaired,
}

pub fn client_goodbye(why: Goodbye) -> String {
    let reason = match why {
        Goodbye::AnotherServer => "another_server",
        Goodbye::Shutdown => "shutdown",
        Goodbye::Restart => "restart",
        Goodbye::UserRequest => "user_request",
        Goodbye::Unauthorized => "unauthorized",
        Goodbye::PairingRequired => "pairing_required",
        Goodbye::ConcurrentAttempt => "concurrent_attempt",
        Goodbye::Unpaired => "unpaired",
    };
    message("client/goodbye", json!({"reason": reason}))
}

/// `pair/abort` for a way of pairing that is not there.
pub fn pair_abort_unsupported() -> String {
    message("pair/abort", json!({"reason": "method_not_supported"}))
}

/// The first byte of a decrypted message.
pub mod kind {
    pub const JSON: u8 = 0;
    pub const FRAGMENT: u8 = 1;
    pub const AUDIO: u8 = 4;
}

/// An audio chunk: when its first sample is to be heard, on the server's clock, and its samples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk<'a> {
    pub timestamp: i64,
    pub data: &'a [u8],
}

impl<'a> Chunk<'a> {
    /// `body`: a message of type [`kind::AUDIO`] without that byte. Between the time and the samples
    /// is `send_ahead`, which only serves to measure the network and is not used.
    pub fn parse(body: &'a [u8], format: &Format) -> Result<Chunk<'a>, Invalid> {
        let Some((time, rest)) = body.split_first_chunk::<8>() else {
            return Err(Invalid("a short audio chunk"));
        };
        let Some(data) = rest.get(4..) else {
            return Err(Invalid("a short audio chunk"));
        };
        if data.len() % format.frame_bytes().max(1) != 0 {
            return Err(Invalid("audio that ends inside a sample"));
        }
        Ok(Chunk {
            timestamp: i64::from_be_bytes(*time),
            data,
        })
    }
}

/// The longest message put together from pieces, of the kinds that are read: what comes in one
/// piece is not longer either, and no JSON message nor 150 ms of audio gets near it.
///
/// For the artwork, when it comes, this is not enough: a cover comes in pieces and may take a megabyte.
/// It will need a limit of its own, and only while its role is active.
pub const MAX_WHOLE: usize = 1 << 16;

/// Puts a long message together. One at a time, and nothing else may come in the middle.
#[derive(Debug, Default)]
pub struct Reassembly {
    /// The type of the message and what came of it. Of a type nobody reads nothing is kept.
    partial: Option<(u8, Vec<u8>)>,
}

/// A decrypted message: its type and the rest.
pub type Whole = (u8, Vec<u8>);

impl Reassembly {
    /// The next decrypted message; None = there is more to come.
    pub fn take(&mut self, mut text: Vec<u8>) -> Result<Option<Whole>, Invalid> {
        let Some(&first) = text.first() else {
            return Err(Invalid("an empty message"));
        };
        if first != kind::FRAGMENT {
            if self.partial.is_some() {
                return Err(Invalid("a message in the middle of another"));
            }
            text.remove(0);
            return Ok(Some((first, text)));
        }
        let Some(&flags) = text.get(1) else {
            return Err(Invalid("a piece without flags"));
        };
        if flags & !3 != 0 {
            return Err(Invalid("a piece with unknown flags"));
        }
        let (is_first, is_last) = (flags & 2 != 0, flags & 1 != 0);
        let ((of, mut whole), data) = match (is_first, self.partial.take()) {
            (true, None) => match text.get(2) {
                None | Some(&kind::FRAGMENT) => return Err(Invalid("a piece of nothing")),
                Some(&of) => ((of, Vec::new()), &text[3..]),
            },
            (false, Some(partial)) => (partial, &text[2..]),
            _ => return Err(Invalid("pieces out of order")),
        };
        if matches!(of, kind::JSON | kind::AUDIO) {
            if whole.len() + data.len() > MAX_WHOLE {
                return Err(Invalid("a message too long"));
            }
            whole.extend_from_slice(data);
        }
        if is_last {
            return Ok(Some((of, whole)));
        }
        self.partial = Some((of, whole));
        Ok(None)
    }
}

#[cfg(test)]
mod tests;
