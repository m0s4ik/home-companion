// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The encryption: the Noise handshake `KKpsk2` (<https://noiseprotocol.org/noise.html>) and the two
//! ciphers it leaves ([`Transport`]). The player is always the responder ([`Responder`]), the server
//! the initiator ([`Initiator`], used by the fake server and the tests).
//!
//! What a later version of the specification changes (the curve, the hash, the names, the shape of
//! `client/init`) is behind [`Wire`], and nowhere else: `1.0.0-rc3` goes to X448 and SHA-512, but no
//! Music Assistant speaks it yet.
//!
//! The order of the operations was checked against `docs/sendspin-digest.md` of hassmic (MIT, Julian
//! Imhof), whose test vector is in the tests; no code is taken from it.

use chacha20poly1305::aead::AeadInOut;
use chacha20poly1305::{ChaCha20Poly1305, KeyInit};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

use crate::keys::{Bytes32, Identity, NoRandom, Secret, id_bytes, to_base64};

/// The authentication tag at the end of everything encrypted.
pub const TAG: usize = 16;
/// The longest Noise message, tag included.
pub const MAX_NOISE: usize = 65_535;

/// Which wire is spoken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Wire {
    /// The specification at `1.0.0-rc2`, that is aiosendspin 14.0 and Music Assistant 2.11.
    #[default]
    Rc2X25519,
}

impl Wire {
    /// The cipher suite announced in `client/init`; ChaChaPoly is the one made for software.
    pub fn suite(self) -> &'static str {
        match self {
            Wire::Rc2X25519 => "25519_ChaChaPoly_SHA256",
        }
    }

    fn protocol_name(self) -> &'static [u8] {
        match self {
            Wire::Rc2X25519 => b"Noise_KKpsk2_25519_ChaChaPoly_SHA256",
        }
    }

    /// The version of the messages, in both `init`.
    pub fn version(self) -> i64 {
        match self {
            Wire::Rc2X25519 => 1,
        }
    }

    /// The first message of a connection, with its key names in this order for good: its bytes go
    /// into the handshake.
    pub fn client_init(self, me: &Identity) -> String {
        match self {
            Wire::Rc2X25519 => format!(
                r#"{{"type":"client/init","payload":{{"client_id":"{}","version":{},"suite":"{}"}}}}"#,
                me.id(),
                self.version(),
                self.suite()
            ),
        }
    }

    /// The public key that a `server_id` (or a `client_id`) is.
    pub fn public_key(self, id: &str) -> Option<Bytes32> {
        match self {
            Wire::Rc2X25519 => id_bytes(id),
        }
    }

    /// Diffie-Hellman.
    fn agree(self, mine: &Secret, theirs: &Bytes32) -> Result<Secret, NoiseError> {
        match self {
            Wire::Rc2X25519 => mine.agree(theirs).ok_or(NoiseError::BadKey),
        }
    }

    fn hash(self, parts: &[&[u8]]) -> Bytes32 {
        match self {
            Wire::Rc2X25519 => {
                let mut h = Sha256::new();
                for p in parts {
                    h.update(p);
                }
                h.finalize().into()
            }
        }
    }

    fn hmac(self, key: &Bytes32, parts: &[&[u8]]) -> Secret {
        match self {
            Wire::Rc2X25519 => {
                // An HMAC takes a key of any length: this cannot fail.
                let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("any length");
                for p in parts {
                    mac.update(p);
                }
                Secret::new(mac.finalize().into_bytes().into())
            }
        }
    }

    /// Noise's HKDF with three outputs; who needs two leaves the last.
    fn hkdf(self, chaining: &Secret, input: &[u8]) -> [Secret; 3] {
        let temp = self.hmac(chaining.expose(), &[input]);
        let one = self.hmac(temp.expose(), &[&[1]]);
        let two = self.hmac(temp.expose(), &[one.expose(), &[2]]);
        let three = self.hmac(temp.expose(), &[two.expose(), &[3]]);
        [one, two, three]
    }
}

/// Why a handshake or a message failed. The answer is always the same: close, say nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoiseError {
    /// Shorter or longer than it can be.
    Length,
    /// Not encrypted by who has the key, or changed, repeated or out of order.
    Forged,
    /// A public key that agrees on nothing.
    BadKey,
    /// All the numbers of a key were used (2^64 messages).
    Exhausted,
    NoRandom,
}

impl From<NoRandom> for NoiseError {
    fn from(_: NoRandom) -> NoiseError {
        NoiseError::NoRandom
    }
}

fn nonce(n: u64) -> chacha20poly1305::Nonce {
    let mut b = [0; 12];
    b[4..].copy_from_slice(&n.to_le_bytes());
    b.into()
}

fn seal(
    cipher: &ChaCha20Poly1305,
    n: u64,
    ad: &[u8],
    mut text: Vec<u8>,
) -> Result<Vec<u8>, NoiseError> {
    let tag = cipher
        .encrypt_inout_detached(&nonce(n), ad, text.as_mut_slice().into())
        .map_err(|_| NoiseError::Length)?;
    text.extend_from_slice(&tag);
    Ok(text)
}

fn open(
    cipher: &ChaCha20Poly1305,
    n: u64,
    ad: &[u8],
    mut text: Vec<u8>,
) -> Result<Vec<u8>, NoiseError> {
    let end = text.len().checked_sub(TAG).ok_or(NoiseError::Length)?;
    let tag: [u8; TAG] = text[end..].try_into().map_err(|_| NoiseError::Length)?;
    text.truncate(end);
    // The tag is checked, in constant time, before anything is decrypted.
    cipher
        .decrypt_inout_detached(&nonce(n), ad, text.as_mut_slice().into(), &tag.into())
        .map_err(|_| NoiseError::Forged)?;
    Ok(text)
}

/// What both sides mix as the handshake goes on (Noise's `SymmetricState`).
struct Mixer {
    wire: Wire,
    chaining: Secret,
    hash: Bytes32,
    /// The key of the next encrypted payload. It is taken when used, so that no key encrypts two
    /// payloads with the same number.
    key: Option<Secret>,
}

impl Mixer {
    /// `prologue`: the pieces of it, as they were on the wire.
    fn new(wire: Wire, prologue: &[&[u8]], server: &Bytes32, client: &Bytes32) -> Mixer {
        // The name is longer than a hash, hence hashed.
        let name = wire.hash(&[wire.protocol_name()]);
        let mut parts: Vec<&[u8]> = vec![&name];
        parts.extend_from_slice(prologue);
        let hash = wire.hash(&parts);
        let mut m = Mixer {
            wire,
            chaining: Secret::new(name),
            hash,
            key: None,
        };
        m.mix_hash(server);
        m.mix_hash(client);
        m
    }

    fn mix_hash(&mut self, data: &[u8]) {
        self.hash = self.wire.hash(&[&self.hash, data]);
    }

    fn mix_key(&mut self, input: &[u8]) {
        let [chaining, key, _] = self.wire.hkdf(&self.chaining, input);
        self.chaining = chaining;
        self.key = Some(key);
    }

    fn mix_dh(&mut self, mine: &Secret, theirs: &Bytes32) -> Result<(), NoiseError> {
        let shared = self.wire.agree(mine, theirs)?;
        self.mix_key(shared.expose());
        Ok(())
    }

    /// An ephemeral key, which with a pre-shared key is mixed twice.
    fn mix_ephemeral(&mut self, public: &Bytes32) {
        self.mix_hash(public);
        self.mix_key(public);
    }

    fn mix_psk(&mut self, psk: &Secret) {
        let [chaining, hash, key] = self.wire.hkdf(&self.chaining, psk.expose());
        self.chaining = chaining;
        self.mix_hash(hash.expose());
        self.key = Some(key);
    }

    fn cipher(&mut self) -> Result<ChaCha20Poly1305, NoiseError> {
        let key = self.key.take().ok_or(NoiseError::Exhausted)?;
        Ok(ChaCha20Poly1305::new(key.expose().into()))
    }

    fn seal(&mut self, payload: &[u8]) -> Result<Vec<u8>, NoiseError> {
        let sealed = seal(&self.cipher()?, 0, &self.hash, payload.to_vec())?;
        self.mix_hash(&sealed);
        Ok(sealed)
    }

    fn open(&mut self, sealed: &[u8]) -> Result<Vec<u8>, NoiseError> {
        let payload = open(&self.cipher()?, 0, &self.hash, sealed.to_vec())?;
        self.mix_hash(sealed);
        Ok(payload)
    }

    /// The two ciphers, the server's first.
    fn split(self) -> (Cipher, Cipher, Bytes32) {
        let [server, client, _] = self.wire.hkdf(&self.chaining, &[]);
        (Cipher::new(&server), Cipher::new(&client), self.hash)
    }
}

/// The parts of a handshake message: the ephemeral key and the encrypted payload.
fn split_message(message: &[u8]) -> Result<(Bytes32, &[u8]), NoiseError> {
    if message.len() > MAX_NOISE {
        return Err(NoiseError::Length);
    }
    match message.split_first_chunk::<32>() {
        Some((e, rest)) if rest.len() >= TAG => Ok((*e, rest)),
        _ => Err(NoiseError::Length),
    }
}

/// The player's side, between the first message and the second: the server's payload says which
/// pre-shared key goes into [`Responder::finish`].
pub struct Responder {
    mixer: Mixer,
    server: Bytes32,
    server_ephemeral: Bytes32,
}

impl Responder {
    /// Reads the server's message and gives the payload in it. Whoever sent it holds the private key
    /// of `server`; which pre-shared key it has is known only from what it sends afterwards.
    pub fn read(
        wire: Wire,
        me: &Identity,
        server: &Bytes32,
        prologue: &[&[u8]],
        message: &[u8],
    ) -> Result<(Responder, Vec<u8>), NoiseError> {
        let (server_ephemeral, sealed) = split_message(message)?;
        let mut mixer = Mixer::new(wire, prologue, server, me.public());
        mixer.mix_ephemeral(&server_ephemeral);
        mixer.mix_dh(me.secret(), &server_ephemeral)?;
        mixer.mix_dh(me.secret(), server)?;
        let payload = mixer.open(sealed)?;
        Ok((
            Responder {
                mixer,
                server: *server,
                server_ephemeral,
            },
            payload,
        ))
    }

    /// The answer, and the ciphers that hold from after it.
    pub fn finish(self, psk: &Secret, payload: &[u8]) -> Result<(Vec<u8>, Transport), NoiseError> {
        self.finish_with(Secret::generate()?, psk, payload)
    }

    /// [`Responder::finish`] with a known ephemeral key, for the test vector. Private: a key used
    /// twice would give the same ciphers twice.
    fn finish_with(
        self,
        ephemeral: Secret,
        psk: &Secret,
        payload: &[u8],
    ) -> Result<(Vec<u8>, Transport), NoiseError> {
        let mut mixer = self.mixer;
        let public = ephemeral.public();
        mixer.mix_ephemeral(&public);
        mixer.mix_dh(&ephemeral, &self.server_ephemeral)?;
        mixer.mix_dh(&ephemeral, &self.server)?;
        mixer.mix_psk(psk);
        let mut message = public.to_vec();
        message.extend(mixer.seal(payload)?);
        let (server, client, hash) = mixer.split();
        Ok((
            message,
            Transport {
                send: client,
                receive: server,
                hash,
            },
        ))
    }
}

/// The server's side, after its first message.
pub struct Initiator {
    mixer: Mixer,
    ephemeral: Secret,
    me: Identity,
}

impl Initiator {
    /// The first message, with `payload` in it.
    pub fn start(
        wire: Wire,
        me: &Identity,
        client: &Bytes32,
        prologue: &[&[u8]],
        payload: &[u8],
    ) -> Result<(Vec<u8>, Initiator), NoiseError> {
        Initiator::start_with(Secret::generate()?, wire, me, client, prologue, payload)
    }

    fn start_with(
        ephemeral: Secret,
        wire: Wire,
        me: &Identity,
        client: &Bytes32,
        prologue: &[&[u8]],
        payload: &[u8],
    ) -> Result<(Vec<u8>, Initiator), NoiseError> {
        let mut mixer = Mixer::new(wire, prologue, me.public(), client);
        let public = ephemeral.public();
        mixer.mix_ephemeral(&public);
        mixer.mix_dh(&ephemeral, client)?;
        mixer.mix_dh(me.secret(), client)?;
        let mut message = public.to_vec();
        message.extend(mixer.seal(payload)?);
        let me = me.clone();
        Ok((
            message,
            Initiator {
                mixer,
                ephemeral,
                me,
            },
        ))
    }

    /// Reads the player's answer with one pre-shared key. It can be read again with another (the
    /// Sentinel, when the player lost the key the first message named).
    pub fn finish(&self, psk: &Secret, message: &[u8]) -> Result<(Vec<u8>, Transport), NoiseError> {
        let (client_ephemeral, sealed) = split_message(message)?;
        let mut mixer = Mixer {
            wire: self.mixer.wire,
            chaining: self.mixer.chaining.clone(),
            hash: self.mixer.hash,
            key: None,
        };
        mixer.mix_ephemeral(&client_ephemeral);
        mixer.mix_dh(&self.ephemeral, &client_ephemeral)?;
        mixer.mix_dh(self.me.secret(), &client_ephemeral)?;
        mixer.mix_psk(psk);
        let payload = mixer.open(sealed)?;
        let (server, client, hash) = mixer.split();
        Ok((
            payload,
            Transport {
                send: server,
                receive: client,
                hash,
            },
        ))
    }
}

/// One direction after the handshake. Not `Clone`: two copies would use the same numbers.
struct Cipher {
    cipher: ChaCha20Poly1305,
    /// The number of the next message.
    next: u64,
}

impl Cipher {
    fn new(key: &Secret) -> Cipher {
        Cipher {
            cipher: ChaCha20Poly1305::new(key.expose().into()),
            next: 0,
        }
    }

    /// The number for the next message. Noise keeps the last one for itself.
    fn number(&self) -> Result<u64, NoiseError> {
        if self.next == u64::MAX {
            return Err(NoiseError::Exhausted);
        }
        Ok(self.next)
    }
}

/// The encrypted channel.
pub struct Transport {
    send: Cipher,
    receive: Cipher,
    hash: Bytes32,
}

impl std::fmt::Debug for Transport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Transport(..)")
    }
}

impl Transport {
    /// The hash of the handshake: the prologue of the next one on this connection.
    pub fn hash(&self) -> &Bytes32 {
        &self.hash
    }

    /// Encrypts `text`, which is at most [`MAX_NOISE`] − [`TAG`] bytes.
    pub fn encrypt(&mut self, text: Vec<u8>) -> Result<Vec<u8>, NoiseError> {
        if text.len() > MAX_NOISE - TAG {
            return Err(NoiseError::Length);
        }
        let n = self.send.number()?;
        // Counted before the cipher runs: whatever happens, this number is spent.
        self.send.next = n + 1;
        seal(&self.send.cipher, n, &[], text)
    }

    /// Decrypts the peer's next message. After an error the channel is of no use: close.
    pub fn decrypt(&mut self, sealed: Vec<u8>) -> Result<Vec<u8>, NoiseError> {
        if sealed.len() > MAX_NOISE {
            return Err(NoiseError::Length);
        }
        let n = self.receive.number()?;
        let text = open(&self.receive.cipher, n, &[], sealed)?;
        self.receive.next = n + 1;
        Ok(text)
    }
}

/// The `data` of a `noise/handshake` message for these bytes.
pub fn handshake_json(message: &[u8]) -> String {
    format!(
        r#"{{"type":"noise/handshake","payload":{{"data":"{}"}}}}"#,
        to_base64(message)
    )
}

#[cfg(test)]
mod tests;
