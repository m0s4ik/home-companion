// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Keys: the player's identity, the pre-shared keys and how both are named on the wire
//! (`connection.md`, "Identities" and "Pre-shared key").
//!
//! A [`Secret`] never shows itself: its `Debug` is a placeholder, it is compared in constant time
//! and its memory is cleared when it goes.

use std::fmt;
use std::hint::black_box;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};

/// A public key, or a hash.
pub type Bytes32 = [u8; 32];

/// The characters of 32 bytes in base64url without padding.
pub const ID_LEN: usize = 43;

/// The system's random generator does not answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoRandom;

/// Bytes from the system's generator.
pub fn random<const N: usize>() -> Result<[u8; N], NoRandom> {
    let mut b = [0; N];
    getrandom::fill(&mut b).map_err(|_| NoRandom)?;
    Ok(b)
}

pub fn to_base64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text).ok()
}

/// The 32 bytes that a `client_id`, a `server_id`, a `psk_id` or a `group_id` stands for.
pub fn id_bytes(id: &str) -> Option<Bytes32> {
    if id.len() != ID_LEN {
        return None;
    }
    from_base64(id)?.try_into().ok()
}

/// Whether two values are the same, in a time that does not say where they differ.
pub fn same(a: &Bytes32, b: &Bytes32) -> bool {
    let mut diff = 0;
    for (a, b) in a.iter().zip(b) {
        diff |= black_box(a ^ b);
    }
    black_box(diff) == 0
}

/// 32 secret bytes: a private key or a pre-shared key. `StaticSecret` is what holds them because it
/// clears its memory; as a pre-shared key it is only bytes.
#[derive(Clone)]
pub struct Secret(StaticSecret);

impl Secret {
    pub fn new(bytes: Bytes32) -> Secret {
        Secret(StaticSecret::from(bytes))
    }

    pub fn generate() -> Result<Secret, NoRandom> {
        random().map(Secret::new)
    }

    /// The bytes themselves: only for the key derivation and for the file they are kept in.
    pub fn expose(&self) -> &Bytes32 {
        self.0.as_bytes()
    }

    /// The public key of this private one.
    pub fn public(&self) -> Bytes32 {
        PublicKey::from(&self.0).to_bytes()
    }

    /// X25519 with somebody's public key. None when the result does not depend on this secret (a
    /// point of low order): an honest peer never sends one.
    pub(crate) fn agree(&self, theirs: &Bytes32) -> Option<Secret> {
        let shared = self.0.diffie_hellman(&PublicKey::from(*theirs));
        shared
            .was_contributory()
            .then(|| Secret::new(shared.to_bytes()))
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

impl PartialEq for Secret {
    fn eq(&self, other: &Secret) -> bool {
        same(self.expose(), other.expose())
    }
}

impl Eq for Secret {}

/// A static key pair. Its public half is the `client_id` or the `server_id`, so it has to last: with
/// another one the player is another player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    secret: Secret,
    public: Bytes32,
}

impl Identity {
    pub fn new(secret: Secret) -> Identity {
        let public = secret.public();
        Identity { secret, public }
    }

    pub fn generate() -> Result<Identity, NoRandom> {
        Secret::generate().map(Identity::new)
    }

    pub fn secret(&self) -> &Secret {
        &self.secret
    }

    pub fn public(&self) -> &Bytes32 {
        &self.public
    }

    /// The public key as the wire writes it.
    pub fn id(&self) -> String {
        to_base64(&self.public)
    }
}

/// The published key used when there is no other: it authenticates nobody.
pub fn sentinel() -> Secret {
    Secret::new(Sha256::digest(b"sendspin-sentinel-psk-v1").into())
}

/// The name of a pre-shared key, which the server sends to say which one it means.
pub fn psk_id(psk: &Secret) -> Bytes32 {
    Sha256::new()
        .chain_update(b"sendspin-psk-id-v1")
        .chain_update(psk.expose())
        .finalize()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sentinel_is_the_published_one() {
        let hex: String = sentinel()
            .expose()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(
            hex,
            "1b5e24dbc1aed95fc2a5a338a90c05df44bd10f5ec1f4cd66cbf86272767b9d3"
        );
        assert_eq!(
            to_base64(&psk_id(&sentinel())),
            "GFsV9tLaSQm9HcFWpKsgYQOr7wFTvNUtkmFwuVz3zoo"
        );
    }

    #[test]
    fn x25519_of_rfc_7748() {
        let bytes = |s: &str| -> Bytes32 {
            std::array::from_fn(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
        };
        // Section 6.1.
        let alice = Secret::new(bytes(
            "77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a",
        ));
        let bob = bytes("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f");
        assert_eq!(
            alice.public(),
            bytes("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a")
        );
        assert_eq!(
            alice.agree(&bob),
            Some(Secret::new(bytes(
                "4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742"
            )))
        );
    }

    #[test]
    fn a_secret_never_shows_itself() {
        let id = Identity::new(Secret::new([0x41; 32]));
        let shown = format!("{:?} {:?}", id.secret(), id);
        assert!(!shown.contains("65, 65") && !shown.contains("4141"));
        assert!(shown.contains("Secret(..)"));
    }

    #[test]
    fn ids_have_one_length_and_one_alphabet() {
        let id = Identity::generate().unwrap();
        assert_eq!(id.id().len(), ID_LEN);
        assert_eq!(id_bytes(&id.id()), Some(*id.public()));
        for bad in [
            "",
            "short",
            &"A".repeat(42),
            &"A".repeat(44),
            &"+".repeat(43),
            &"é".repeat(43),
            // The last character has bits that 32 bytes do not use.
            &"_".repeat(43),
        ] {
            assert_eq!(id_bytes(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_point_of_low_order_agrees_on_nothing() {
        let me = Secret::generate().unwrap();
        let mut one = [0; 32];
        one[0] = 1;
        assert_eq!(me.agree(&[0; 32]), None);
        assert_eq!(me.agree(&one), None);
        let other = Secret::generate().unwrap();
        assert_eq!(me.agree(&other.public()), other.agree(&me.public()));
        assert_ne!(me, other);
    }
}
