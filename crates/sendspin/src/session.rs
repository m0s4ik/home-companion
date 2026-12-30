// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! One connection with a server, from `client/init` to the goodbye, as a state machine: messages, the
//! time and what the body wants go in; what to send and what happened come out ([`Action`]).
//!
//! In order: the two `init` and the two Noise messages in clear, then `server/hello`, `client/hello`
//! and the first `server/activate`, which says what the server is here for and is where the player
//! is given to it or not ([`crate::admit`]). From there on it is the clock, the state, the streams.
//!
//! A server never paired is known only by its public key, which the handshake proves it holds.
//! Until somebody says yes to it on the screen ([`Event::Consent`]) nothing it does reaches the
//! body: no sound, no volume, no title.
//!
//! What breaks the protocol closes the connection without a word ("Failure handling" in
//! `connection.md`); what is only unknown is ignored. The order of things and the pitfalls were
//! checked against the C player of hassmic (MIT, Julian Imhof), `src/hassmic/sendspin.c`; no code is
//! taken from it.

use std::mem;

use crate::admit::{Contender, Verdict, arbitrate};
use crate::keys::{Bytes32, Secret, from_base64, id_bytes, psk_id, same, sentinel};
use crate::msg::{
    self, Activate, Chunk, Controls, Envelope, Format, FromServer, Goodbye, Group, Handshake,
    Hello, Invalid, MAX_OPENING, MeantPsk, PlayerCommand, PlayerState, Reassembly, Remote,
    ServerInit, Track, kind,
};
use crate::noise::{MAX_NOISE, Responder, Transport, Wire, handshake_json};
use crate::store::Vault;
use crate::time::ClockSync;

/// From the first byte to the first valid `server/activate`, and from new keys to the
/// `server/activate` that has to follow them.
pub const OPENING_TIMEOUT: i64 = 30_000_000;
/// A stream without any news of the server's clock for this long is not in time any more.
const CLOCK_LOST: i64 = 30_000_000;
/// Messages kept back while the keys change.
const MAX_HELD: usize = 8;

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
    /// [`Session::refuse`].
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

/// Which key the handshake was made with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Matched {
    /// The one of a pairing.
    LongTerm,
    /// The one of the pairing token.
    Pairing,
    /// The published one: anybody.
    Sentinel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// `server/init` is awaited.
    Init,
    /// The first Noise message.
    Noise,
    /// `server/hello`.
    Hello,
    /// The first `server/activate`.
    Activate,
    Running,
    Closed,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Roles {
    player: bool,
    controller: bool,
    metadata: bool,
}

impl Roles {
    /// Those we have; others were not offered and are ignored.
    fn parse(all: &[String]) -> Roles {
        let has = |r: &str| all.iter().any(|a| a == r);
        Roles {
            player: has(msg::PLAYER),
            controller: has(msg::CONTROLLER),
            metadata: has(msg::METADATA),
        }
    }

    fn any(self) -> bool {
        self != Roles::default()
    }
}

/// The stream the server has open.
#[derive(Debug, Clone, Copy)]
struct Stream {
    format: Format,
    /// The body was told, so it gets the audio.
    told: bool,
}

pub struct Session {
    config: Config,
    phase: Phase,
    /// The two `init` as they were on the wire: the prologue of the handshake.
    prologue: [Vec<u8>; 2],
    server_id: String,
    server_key: Bytes32,
    server_name: String,
    matched: Matched,
    lost_pairing: bool,
    transport: Option<Transport>,
    reassembly: Reassembly,
    /// Until when the server may take for what is awaited.
    deadline: Option<i64>,
    /// The keys changed and the `server/activate` after them did not come: nothing is sent.
    quiet: bool,
    held: Vec<String>,

    admitted: bool,
    trusted: bool,
    asked: bool,
    refused: bool,
    playback: bool,
    roles: Roles,
    /// Only the servers of a pairing may change the output delay, once there is one.
    delay_settable: bool,

    clock: ClockSync,
    clock_since: i64,
    state: PlayerState,
    available: bool,
    state_due: bool,
    /// The server has our state since the player's role is active.
    state_known: bool,

    stream: Option<Stream>,
    group: Group,
    /// We left the group: what still comes of its stream is not for the body.
    leaving: bool,
    track: Track,
    /// The next title and its time on the server's clock.
    next_track: Option<(i64, Track)>,
    controls: Controls,

    out: Vec<Action>,
}

impl Session {
    /// A new connection, with the volume the body has. The first message is already in the actions.
    pub fn new(config: Config, context: &Context, volume: u8, muted: bool) -> Session {
        let init = config.wire.client_init(&context.vault.identity);
        let state = PlayerState {
            volume: volume.min(100),
            muted,
            output_delay_ms: context.vault.output_delay_ms,
            required_lead_time_ms: config.lead_ms,
            min_buffer_ms: config.min_buffer_ms,
            delay_settable: false,
        };
        Session {
            config,
            phase: Phase::Init,
            prologue: [init.clone().into_bytes(), Vec::new()],
            server_id: String::new(),
            server_key: [0; 32],
            server_name: String::new(),
            matched: Matched::Sentinel,
            lost_pairing: false,
            transport: None,
            reassembly: Reassembly::default(),
            deadline: Some(context.now.saturating_add(OPENING_TIMEOUT)),
            quiet: false,
            held: Vec::new(),
            admitted: false,
            trusted: false,
            asked: false,
            refused: false,
            playback: false,
            roles: Roles::default(),
            delay_settable: false,
            clock: ClockSync::default(),
            clock_since: context.now,
            state,
            available: true,
            state_due: false,
            state_known: false,
            stream: None,
            group: Group {
                playing: false,
                name: String::new(),
            },
            leaving: false,
            track: Track::default(),
            next_track: None,
            controls: Controls::default(),
            out: vec![Action::Text(init)],
        }
    }

    /// What there is to do since the last time.
    pub fn take_actions(&mut self) -> Vec<Action> {
        mem::take(&mut self.out)
    }

    /// The longest WebSocket message that may come now.
    pub fn max_message(&self) -> usize {
        match self.phase {
            Phase::Init | Phase::Noise => MAX_OPENING,
            _ => MAX_NOISE,
        }
    }

    pub fn is_closed(&self) -> bool {
        self.phase == Phase::Closed
    }

    /// This connection as the arbitration sees it, once it has the player.
    pub fn holds(&self) -> Option<Contender> {
        (self.admitted && !self.is_closed()).then(|| self.contender())
    }

    fn contender(&self) -> Contender {
        Contender {
            server_id: self.server_id.clone(),
            playback: self.playback,
            trusted: self.trusted,
        }
    }

    /// A stream of this server reaches the body.
    pub fn is_playing(&self) -> bool {
        self.stream.is_some_and(|s| s.told)
    }

    // --- What comes from the network ---

    /// A text message: the opening, in clear.
    pub fn on_text(&mut self, text: &str, context: &Context) {
        let done = match self.phase {
            Phase::Closed => return,
            _ if text.len() > MAX_OPENING => Err(Why::Protocol("an opening message too long")),
            Phase::Init => self.on_server_init(text),
            Phase::Noise => self.on_first_noise(text, context),
            _ => Err(Why::Protocol("a message in clear after the handshake")),
        };
        self.settle(done, context);
    }

    /// A binary message: an encrypted one.
    pub fn on_binary(&mut self, data: Vec<u8>, context: &Context) {
        if self.is_closed() {
            return;
        }
        let done = self.on_encrypted(data, context);
        self.settle(done, context);
    }

    /// The end of every entry: an error closes, otherwise what became due goes out.
    fn settle(&mut self, done: Result<(), Why>, context: &Context) {
        match done {
            Ok(()) => self.flush(context.now),
            Err(why) => self.close(why),
        }
    }

    fn on_server_init(&mut self, text: &str) -> Result<(), Why> {
        let e = Envelope::parse(text.as_bytes())?;
        match e.kind.as_str() {
            "server/init" => {}
            "server/error" => {
                let reason = e.payload["reason"].as_str();
                return Err(Why::Incompatible(match reason {
                    Some("unsupported_version") => "the server speaks another version",
                    Some("unsupported_suite") => "the server has other ciphers",
                    _ => "the server did not understand us",
                }));
            }
            _ => return Err(Why::Protocol("not a server/init")),
        }
        let version = e.payload["version"].as_i64();
        if version.is_some_and(|v| v != self.config.wire.version()) {
            return Err(Why::Incompatible("the server speaks another version"));
        }
        let init: ServerInit = e.read()?;
        self.server_key = self
            .config
            .wire
            .public_key(&init.server_id)
            .ok_or(Why::Protocol("a malformed server_id"))?;
        self.server_id = init.server_id;
        self.prologue[1] = text.as_bytes().to_vec();
        self.phase = Phase::Noise;
        Ok(())
    }

    fn on_first_noise(&mut self, text: &str, context: &Context) -> Result<(), Why> {
        let e = Envelope::parse(text.as_bytes())?;
        if e.kind != "noise/handshake" {
            return Err(Why::Protocol("not a noise/handshake"));
        }
        let handshake: Handshake = e.read()?;
        let prologue = mem::take(&mut self.prologue);
        let answer = self.answer(&handshake, &[&prologue[0], &prologue[1]], true, context)?;
        self.out.push(Action::Text(answer.0));
        self.transport = Some(answer.1);
        self.phase = Phase::Hello;
        Ok(())
    }

    /// The answer to a first Noise message, and the keys that hold after it.
    fn answer(
        &mut self,
        handshake: &Handshake,
        prologue: &[&[u8]],
        opening: bool,
        context: &Context,
    ) -> Result<(String, Transport), Why> {
        let data = from_base64(&handshake.data).ok_or(Why::Protocol("not base64url"))?;
        let me = &context.vault.identity;
        let (responder, payload) =
            Responder::read(self.config.wire, me, &self.server_key, prologue, &data)?;
        let meant = MeantPsk::parse(&payload)?;
        let psk = self.choose_psk(&meant, opening, context.vault)?;
        let (message, transport) = responder.finish(&psk, b"{}")?;
        Ok((handshake_json(&message), transport))
    }

    /// The key the server means. One that is not here is a lost pairing: the first time the Sentinel
    /// takes its place, so that the server sees it and can pair again.
    fn choose_psk(
        &mut self,
        meant: &MeantPsk,
        opening: bool,
        vault: &Vault,
    ) -> Result<Secret, Why> {
        let id = id_bytes(&meant.psk_id).ok_or(Why::Protocol("a malformed psk_id"))?;
        let is_meant = |psk: &Secret| same(&psk_id(psk), &id);
        let found = match meant.psk_category.as_str() {
            "lt" => match vault.records.iter().find(|r| is_meant(&r.psk)) {
                Some(r) if r.server_id != self.server_id => return Err(Why::WrongKey),
                Some(r) => Some((r.psk.clone(), Matched::LongTerm)),
                None => None,
            },
            "pr" => {
                is_meant(&vault.pairing_psk).then(|| (vault.pairing_psk.clone(), Matched::Pairing))
            }
            "sn" => is_meant(&sentinel()).then(|| (sentinel(), Matched::Sentinel)),
            _ => return Err(Why::Protocol("an unknown kind of key")),
        };
        self.lost_pairing = found.is_none();
        let (psk, matched) = match found {
            Some(f) => f,
            None if opening => (sentinel(), Matched::Sentinel),
            None => return Err(Why::WrongKey),
        };
        self.matched = matched;
        Ok(psk)
    }

    fn on_encrypted(&mut self, data: Vec<u8>, context: &Context) -> Result<(), Why> {
        let transport = self
            .transport
            .as_mut()
            .ok_or(Why::Protocol("a binary message before the handshake"))?;
        let text = transport.decrypt(data)?;
        let Some((of, body)) = self.reassembly.take(text)? else {
            return Ok(());
        };
        if of == kind::JSON {
            return self.on_message(FromServer::parse(&body)?, context);
        }
        if self.phase != Phase::Running || self.quiet {
            return Err(Why::Protocol("data before the server/activate"));
        }
        match of {
            kind::AUDIO => self.on_audio(body),
            _ => Ok(()),
        }
    }

    fn on_message(&mut self, m: FromServer, context: &Context) -> Result<(), Why> {
        match (self.phase, m) {
            (Phase::Hello, FromServer::Hello(name)) => {
                self.server_name = name;
                self.phase = Phase::Activate;
                let hello = msg::client_hello(&self.config.hello);
                self.send_now(hello)
            }
            (Phase::Activate | Phase::Running, FromServer::Activate(a)) => {
                self.phase = Phase::Running;
                self.quiet = false;
                self.on_activate(a, context)?;
                for text in mem::take(&mut self.held) {
                    self.send(text);
                }
                Ok(())
            }
            (Phase::Running, m) if !self.quiet => self.on_running(m, context),
            _ => Err(Why::Protocol("a message out of its place")),
        }
    }

    fn on_running(&mut self, m: FromServer, context: &Context) -> Result<(), Why> {
        let roles = self.roles;
        match m {
            FromServer::Hello(_) => return Err(Why::Protocol("a second server/hello")),
            FromServer::Activate(_) | FromServer::Other(_) => {}
            FromServer::Handshake(h) => return self.on_new_keys(&h, context),
            FromServer::Time(t) => {
                self.clock.answer(
                    t.client_transmitted,
                    t.server_received,
                    t.server_transmitted,
                    context.now,
                );
            }
            FromServer::State(s) => {
                if let (true, Some(v)) = (roles.metadata, s.metadata) {
                    let (at, track) = Track::parse(v)?;
                    self.next_track = Some((at, track));
                    self.turn_track(context.now);
                }
                if let (true, Some(v)) = (roles.controller, s.controller) {
                    self.set_controls(Controls::parse(v)?);
                }
            }
            FromServer::Command(Some(v)) if roles.player => {
                if let Some(c) = PlayerCommand::parse(v)? {
                    self.on_command(c);
                }
            }
            FromServer::Command(_) => {}
            FromServer::StreamStart(s) => {
                if let (true, Some(v)) = (roles.player && self.playback, s.player) {
                    let format = Format::parse(v)?;
                    if !self.config.hello.formats.contains(&format) {
                        return Err(Why::Protocol("a format that was not offered"));
                    }
                    let told = self.stream.is_some_and(|s| s.told);
                    self.stream = Some(Stream { format, told });
                    self.tell_stream();
                }
            }
            FromServer::StreamClear(c) => {
                if self.is_playing() && msg::for_player(&c.roles) {
                    let from = c.from_timestamp.map(|t| self.moment(t));
                    self.event(Event::Clear(from));
                }
            }
            FromServer::StreamEnd(e) => {
                if msg::for_player(&e.roles) {
                    self.end_stream();
                    self.leaving = false;
                }
            }
            FromServer::Group(g) => {
                self.leaving &= g.playing;
                self.group = g.clone();
                if self.trusted {
                    self.event(Event::Group(g));
                }
            }
            FromServer::Unpair => {
                if self.matched == Matched::LongTerm {
                    let id = self.server_id.clone();
                    self.event(Event::Unpaired(id));
                    self.goodbye(Goodbye::Unpaired);
                }
            }
        }
        Ok(())
    }

    // --- What the server is here for ---

    fn on_activate(&mut self, a: Activate, context: &Context) -> Result<(), Why> {
        let has = |what: &str| a.activities.iter().any(|x| x == what);
        let (playback, pairing) = (has("playback"), has("pairing"));
        let unknown = a
            .activities
            .iter()
            .any(|x| x != "playback" && x != "pairing");
        let open = self.config.hello.unpaired;
        let paired = self.matched == Matched::LongTerm;
        // The table of the specification: a paired server may play, not pair; another may pair, and
        // play only where servers never paired are let in.
        let fits = |open: bool| {
            let capable = !unknown && if paired { !pairing } else { open };
            let allowed = !unknown && if paired { !pairing } else { open || !playback };
            let wants_roles = a.active_roles.as_ref().is_some_and(|r| !r.is_empty());
            (allowed && (capable || !wants_roles), capable)
        };
        let (admissible, capable) = fits(open);
        if !admissible {
            // Pairing itself is refused below, so where it is asked too the door is not the reason.
            self.goodbye(if !paired && !open && !pairing && fits(true).0 {
                Goodbye::PairingRequired
            } else {
                Goodbye::Unauthorized
            });
            return Ok(());
        }
        if pairing {
            // Pairing is not here yet. The connection stays as it was, but for what its new key
            // would not allow.
            let abort = msg::pair_abort_unsupported();
            self.send_now(abort)?;
            if !capable {
                self.apply(false, Roles::default(), context);
            }
            if self.admitted {
                self.deadline = None;
            }
            return Ok(());
        }

        self.trusted = paired || context.vault.is_approved(&self.server_id);
        if !self.trusted {
            self.silence();
        }
        let roles = match &a.active_roles {
            Some(r) => Roles::parse(r),
            None if capable => self.roles,
            None => Roles::default(),
        };
        if !self.admitted {
            let new = Contender {
                playback,
                ..self.contender()
            };
            let last = context.vault.last_server.as_deref();
            if arbitrate(&new, context.holder, last) == Verdict::Reject {
                self.goodbye(Goodbye::ConcurrentAttempt);
                return Ok(());
            }
            self.admitted = true;
            self.event(Event::Admitted {
                server_id: self.server_id.clone(),
                name: self.server_name.clone(),
                paired,
                lost_pairing: self.lost_pairing,
            });
        }
        self.deadline = None;
        self.delay_settable = paired || context.vault.records.is_empty();
        self.apply(playback, roles, context);
        Ok(())
    }

    /// The activities and the roles from now on.
    fn apply(&mut self, playback: bool, roles: Roles, context: &Context) {
        let before = mem::replace(&mut self.roles, roles);
        let played = mem::replace(&mut self.playback, playback);
        if !roles.player || !playback {
            self.end_stream();
        }
        if !roles.player {
            self.state_known = false;
        }
        if !roles.metadata {
            self.next_track = None;
            self.set_track(Track::default());
        }
        if !roles.controller {
            self.set_controls(Controls::default());
        }
        if roles.player && !before.player {
            self.clock_since = context.now;
        }
        if self.state.delay_settable != self.delay_settable {
            self.state.delay_settable = self.delay_settable;
            self.state_due = true;
        }
        self.state_due |= roles != before;

        if !playback {
            (self.asked, self.refused) = (false, false);
        } else if !self.trusted {
            if !mem::replace(&mut self.asked, true) {
                self.event(Event::Consent {
                    server_id: self.server_id.clone(),
                    name: self.server_name.clone(),
                });
            }
        } else if !played {
            self.event(Event::LastServer(self.server_id.clone()));
        }
    }

    /// `noise/handshake` inside the channel: the server changes the keys.
    fn on_new_keys(&mut self, h: &Handshake, context: &Context) -> Result<(), Why> {
        let hash = match &self.transport {
            Some(t) => *t.hash(),
            None => return Err(Why::Protocol("new keys without the old ones")),
        };
        let (answer, transport) = self.answer(h, &[&hash], false, context)?;
        // The answer still goes with the old keys.
        self.send_now(answer)?;
        self.transport = Some(transport);
        self.quiet = true;
        self.clock.interrupt();
        let end = context.now.saturating_add(OPENING_TIMEOUT);
        self.deadline = Some(self.deadline.map_or(end, |d| d.min(end)));
        Ok(())
    }

    // --- The stream ---

    /// The body is told of a stream it may play.
    fn tell_stream(&mut self) {
        if !self.trusted || self.leaving {
            return;
        }
        if let Some(s) = &mut self.stream {
            s.told = true;
            let format = s.format;
            self.event(Event::Start(format));
        }
    }

    fn end_stream(&mut self) {
        if self.stream.take().is_some_and(|s| s.told) {
            self.event(Event::End);
        }
    }

    /// The body hears no more of this stream, which for the server goes on.
    fn silence(&mut self) {
        if let Some(s) = self.stream.as_mut().filter(|s| s.told) {
            s.told = false;
            self.event(Event::End);
        }
    }

    fn moment(&self, server_us: i64) -> Moment {
        let delay = i64::from(self.state.output_delay_ms) * 1000;
        let local_us = self.clock.filter().local_time(server_us);
        Moment {
            server_us,
            local_us: local_us.saturating_sub(delay),
        }
    }

    fn on_audio(&mut self, mut body: Vec<u8>) -> Result<(), Why> {
        // Of a role that is not active, or outside a stream: thrown away unread.
        let Some(stream) = self.stream else {
            return Ok(());
        };
        let chunk = Chunk::parse(&body, &stream.format)?;
        let (timestamp, header) = (chunk.timestamp, body.len() - chunk.data.len());
        if stream.told && self.available && body.len() > header {
            body.drain(..header);
            let at = self.moment(timestamp);
            self.event(Event::Audio { at, pcm: body });
        }
        Ok(())
    }

    fn on_command(&mut self, c: PlayerCommand) {
        // Before our first state there is nothing to change, and a stranger changes nothing.
        if !self.state_known || !self.trusted {
            return;
        }
        match c {
            PlayerCommand::Volume(v) => {
                self.state.volume = v;
                self.event(Event::Volume(v));
            }
            PlayerCommand::Mute(on) => {
                self.state.muted = on;
                self.event(Event::Mute(on));
            }
            PlayerCommand::OutputDelay(ms) if self.delay_settable => {
                self.state.output_delay_ms = ms;
                self.event(Event::OutputDelay(ms));
            }
            PlayerCommand::OutputDelay(_) => return,
        }
        self.state_due = true;
    }

    // --- What is playing ---

    /// The title whose time has come.
    fn turn_track(&mut self, now: i64) {
        let due = |at: i64| self.clock.filter().local_time(at) <= now;
        if let Some((_, track)) = self.next_track.take_if(|(at, _)| due(*at)) {
            self.set_track(track);
        }
    }

    fn set_track(&mut self, track: Track) {
        if self.track != track {
            self.track = track.clone();
            if self.trusted {
                self.event(Event::Track(track));
            }
        }
    }

    fn set_controls(&mut self, controls: Controls) {
        if self.controls != controls {
            self.controls = controls;
            if self.trusted {
                self.event(Event::Controls(controls));
            }
        }
    }

    // --- What the body wants ---

    /// The volume changed here.
    pub fn set_volume(&mut self, volume: u8, muted: bool, now: i64) {
        let volume = volume.min(100);
        if (self.state.volume, self.state.muted) != (volume, muted) {
            (self.state.volume, self.state.muted) = (volume, muted);
            self.state_due = true;
            self.flush(now);
        }
    }

    /// Whether the player can play at all; not to be used for another music that would give way.
    pub fn set_available(&mut self, available: bool, now: i64) {
        if self.available != available {
            self.available = available;
            self.state_due = true;
            self.flush(now);
        }
    }

    /// Play, pause, next, previous. False when the server does not take it now.
    pub fn remote(&mut self, r: Remote) -> bool {
        if !self.trusted || !self.controls.allow(r) {
            return false;
        }
        self.send(msg::client_command(r));
        true
    }

    /// Another music takes the loudspeaker: out of the group, which goes on without us. The body gets
    /// an [`Event::End`] if something was playing.
    pub fn leave(&mut self) {
        if self.stream.is_none() && !self.group.playing {
            return;
        }
        self.leaving = true;
        self.silence();
        self.send(msg::client_leave());
    }

    /// Somebody said yes to this server: what it already does is told now.
    pub fn approve(&mut self) {
        if self.trusted || self.is_closed() {
            return;
        }
        self.trusted = true;
        self.leaving &= !self.refused;
        if self.playback {
            self.event(Event::LastServer(self.server_id.clone()));
        }
        self.event(Event::Group(self.group.clone()));
        self.event(Event::Track(self.track.clone()));
        self.event(Event::Controls(self.controls));
        self.tell_stream();
    }

    /// Somebody said no, or nobody answered. It is asked again the next time it wants to play.
    pub fn refuse(&mut self) {
        if !self.trusted && !self.refused {
            self.refused = true;
            self.leave();
        }
    }

    /// Goes away, saying why if the server can hear it.
    pub fn goodbye(&mut self, why: Goodbye) {
        if self.is_closed() {
            return;
        }
        if self.transport.is_some() && !self.quiet {
            // If it cannot be said the connection closes anyway.
            let _ = self.send_now(msg::client_goodbye(why));
        }
        self.close(Why::Goodbye(why));
    }

    // --- Time ---

    /// To be called at [`Session::next_tick`], or more often.
    pub fn tick(&mut self, now: i64) {
        if self.is_closed() {
            return;
        }
        if self.deadline.is_some_and(|d| now >= d) {
            self.close(Why::TooSlow);
            return;
        }
        self.turn_track(now);
        let news = self.clock.last_good().max(Some(self.clock_since));
        if self.stream.is_some() && news.is_some_and(|t| now.saturating_sub(t) > CLOCK_LOST) {
            // Not in time any more: the server calls again and everything starts afresh.
            self.goodbye(Goodbye::Restart);
            return;
        }
        self.flush(now);
    }

    /// When there is something to do even if nothing arrives.
    pub fn next_tick(&self) -> Option<i64> {
        if self.is_closed() {
            return None;
        }
        let clock = self.asks_time().then(|| self.clock.next_poll());
        let track = self
            .next_track
            .as_ref()
            .map(|(at, _)| self.clock.filter().local_time(*at));
        [self.deadline, clock, track].into_iter().flatten().min()
    }

    fn asks_time(&self) -> bool {
        self.phase == Phase::Running && self.roles.player && !self.quiet
    }

    /// Sends what is due: a question for the clock, the state.
    fn flush(&mut self, now: i64) {
        if self.phase != Phase::Running || self.quiet {
            return;
        }
        if self.asks_time() {
            if let Some(t) = self.clock.poll(now) {
                self.send(msg::client_time(t));
            }
        }
        // Not before the clock is known: from the state on, audio may come.
        if self.state_due && self.roles.any() && (!self.roles.player || self.clock.is_ready()) {
            self.state_due = false;
            self.state_known = self.roles.player;
            let player = self.roles.player.then_some(&self.state);
            self.send(msg::client_state(self.available, player));
        }
    }

    // --- Out ---

    fn event(&mut self, e: Event) {
        self.out.push(Action::Event(e));
    }

    /// Sends, or keeps back while the keys change.
    fn send(&mut self, text: String) {
        if self.quiet {
            if self.held.len() < MAX_HELD {
                self.held.push(text);
            }
        } else if self.phase == Phase::Running {
            if let Err(why) = self.send_now(text) {
                self.close(why);
            }
        }
    }

    fn send_now(&mut self, text: String) -> Result<(), Why> {
        let Some(transport) = &mut self.transport else {
            return Err(Why::Protocol("nothing can be sent yet"));
        };
        let mut plain = Vec::with_capacity(text.len() + 1 + crate::noise::TAG);
        plain.push(kind::JSON);
        plain.extend_from_slice(text.as_bytes());
        self.out.push(Action::Binary(transport.encrypt(plain)?));
        Ok(())
    }

    /// The connection is gone: there is nobody to say anything to.
    pub fn abandon(&mut self) {
        if self.is_closed() {
            return;
        }
        self.end_stream();
        self.phase = Phase::Closed;
        self.transport = None;
    }

    fn close(&mut self, why: Why) {
        if !self.is_closed() {
            self.abandon();
            self.out.push(Action::Close(why));
        }
    }
}

#[cfg(test)]
mod tests;
