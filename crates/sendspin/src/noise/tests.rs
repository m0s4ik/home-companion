// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;
use crate::keys::sentinel;

fn hex(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

/// 32 bytes counting up from `first`.
fn counting(first: u8) -> Secret {
    Secret::new(std::array::from_fn(|i| first + i as u8))
}

// The vector of `docs/sendspin-digest.md`, appendix A, of hassmic (MIT): made with the Python
// package noiseprotocol 0.3.1, the one Music Assistant uses. All its keys are counting numbers.
const CLIENT_INIT: &str = r#"{"payload":{"client_id":"B6N8vBQgk8i3VdwbEOhstCY3StFqqFPtC9_AsrhtHHw","version":1,"suite":"25519_ChaChaPoly_SHA256"},"type":"client/init"}"#;
const SERVER_INIT: &str = r#"{"payload":{"server_id":"WGmv9FBUlzLLqu1eXfmzCm2jHLDldCutWtShp2jxpns","version":1},"type":"server/init"}"#;
const PAYLOAD_1: &str = r#"{"psk_id":"GFsV9tLaSQm9HcFWpKsgYQOr7wFTvNUtkmFwuVz3zoo"}"#;
const MESSAGE_1: &str = "244fe3b963e899dd295baffce248d3530f3a9a7479ba063002680ebfe7adad49\
    ef18399c61e15c21405c68f1c8ed034a204be1459469b9b1a623c78f797a44ef\
    992ceec263b71b14beab339adbcc74cd568e94f8d00e0c9aa7f384a0f00ea9a8de4baa2893a7cbe6";
const MESSAGE_2: &str = "64b101b1d0be5a8704bd078f9895001fc03e8e9f9522f188dd128d9846d48466\
    cbc5a25cb576c6aa46691ba388e98ce2206d";
const HASH: &str = "4303e5dfe73ec7ca9e5e1a708fa9aee005807246192a8145056920266e7efbb7";
const HELLO: &str = "1d8be2dc1c58672e6183a1a82b24f64105ed759a64830d9a533d0ca71be90a6b\
    e5cddf698812bfe15b6b352b5229218903d79c2b9b0ee4a68c2d77924640a0";
const EMPTY: &str = "ceca79568ab6c25849ac80bd81cdaa751456ec";

fn player() -> Identity {
    Identity::new(counting(0x01))
}

fn server() -> Identity {
    Identity::new(counting(0x21))
}

fn prologue() -> [&'static [u8]; 2] {
    [CLIENT_INIT.as_bytes(), SERVER_INIT.as_bytes()]
}

#[test]
fn the_players_side_matches_the_vector_byte_by_byte() {
    assert_eq!(player().id(), "B6N8vBQgk8i3VdwbEOhstCY3StFqqFPtC9_AsrhtHHw");
    assert_eq!(server().id(), "WGmv9FBUlzLLqu1eXfmzCm2jHLDldCutWtShp2jxpns");
    let (responder, payload) = Responder::read(
        Wire::Rc2X25519,
        &player(),
        server().public(),
        &prologue(),
        &hex(MESSAGE_1),
    )
    .unwrap();
    assert_eq!(payload, PAYLOAD_1.as_bytes());
    let (answer, mut t) = responder
        .finish_with(counting(0x41), &sentinel(), b"{}")
        .unwrap();
    assert_eq!(answer, hex(MESSAGE_2));
    assert_eq!(t.hash().as_slice(), hex(HASH));
    assert_eq!(
        t.decrypt(hex(HELLO)).unwrap(),
        b"\0{\"type\":\"server/hello\",\"payload\":{\"name\":\"x\"}}"
    );
    assert_eq!(t.encrypt(b"\0{}".to_vec()).unwrap(), hex(EMPTY));
}

#[test]
fn the_servers_side_matches_it_too() {
    let (message, initiator) = Initiator::start_with(
        counting(0x61),
        Wire::Rc2X25519,
        &server(),
        player().public(),
        &prologue(),
        PAYLOAD_1.as_bytes(),
    )
    .unwrap();
    assert_eq!(message, hex(MESSAGE_1));
    let (payload, mut t) = initiator.finish(&sentinel(), &hex(MESSAGE_2)).unwrap();
    assert_eq!(payload, b"{}");
    assert_eq!(t.hash().as_slice(), hex(HASH));
    assert_eq!(t.decrypt(hex(EMPTY)).unwrap(), b"\0{}");
}

/// The two ends of a finished handshake.
fn channel(psk: &Secret) -> (Transport, Transport) {
    let (m, i) = Initiator::start(
        Wire::default(),
        &server(),
        player().public(),
        &prologue(),
        b"1",
    )
    .unwrap();
    let (r, _) = Responder::read(
        Wire::default(),
        &player(),
        server().public(),
        &prologue(),
        &m,
    )
    .unwrap();
    let (m, client) = r.finish(psk, b"{}").unwrap();
    (i.finish(psk, &m).unwrap().1, client)
}

#[test]
fn a_first_message_changed_anywhere_is_refused() {
    let good = hex(MESSAGE_1);
    let read = |server: &Identity, prologue: &[&[u8]], m: &[u8]| {
        Responder::read(Wire::default(), &player(), server.public(), prologue, m).map(|r| r.1)
    };
    assert!(read(&server(), &prologue(), &good).is_ok());
    for i in 0..good.len() {
        let mut bad = good.clone();
        bad[i] ^= 1;
        assert!(read(&server(), &prologue(), &bad).is_err(), "byte {i}");
    }
    for n in 0..good.len() {
        assert!(
            read(&server(), &prologue(), &good[..n]).is_err(),
            "{n} bytes"
        );
    }
    assert_eq!(
        read(&server(), &prologue(), &vec![1; MAX_NOISE + 1]),
        Err(NoiseError::Length)
    );
    // Another server's key, or an init that was not the one sent.
    assert!(read(&player(), &prologue(), &good).is_err());
    assert!(read(&server(), &[CLIENT_INIT.as_bytes(), b"{}"], &good).is_err());
    // An ephemeral key of low order.
    let mut low = good.clone();
    low[..32].fill(0);
    assert_eq!(read(&server(), &prologue(), &low), Err(NoiseError::BadKey));
}

#[test]
fn a_server_with_another_psk_understands_nothing() {
    let (m, i) = Initiator::start(
        Wire::default(),
        &server(),
        player().public(),
        &prologue(),
        b"1",
    )
    .unwrap();
    let (r, _) = Responder::read(
        Wire::default(),
        &player(),
        server().public(),
        &prologue(),
        &m,
    )
    .unwrap();
    let (m, _) = r.finish(&sentinel(), b"{}").unwrap();
    assert_eq!(i.finish(&counting(9), &m).unwrap_err(), NoiseError::Forged);
    // The same answer read with the Sentinel: the player lost the key that was meant.
    assert_eq!(i.finish(&sentinel(), &m).unwrap().0, b"{}");
}

#[test]
fn messages_come_once_and_in_order() {
    let (mut server, mut client) = channel(&counting(3));
    let one = server.encrypt(b"one".to_vec()).unwrap();
    let two = server.encrypt(b"one".to_vec()).unwrap();
    // The same text is never the same bytes: the number moved.
    assert_ne!(one, two);
    assert_eq!(client.decrypt(two.clone()), Err(NoiseError::Forged));
    assert_eq!(client.decrypt(one.clone()).unwrap(), b"one");
    assert_eq!(client.decrypt(one), Err(NoiseError::Forged));
    assert_eq!(client.decrypt(two).unwrap(), b"one");
    // One's own message sent back.
    let mine = client.encrypt(b"mine".to_vec()).unwrap();
    assert_eq!(client.decrypt(mine), Err(NoiseError::Forged));
}

#[test]
fn a_message_has_its_limits() {
    let (mut server, mut client) = channel(&counting(3));
    for n in 0..TAG {
        assert_eq!(client.decrypt(vec![0; n]), Err(NoiseError::Length));
    }
    let longest = server.encrypt(vec![7; MAX_NOISE - TAG]).unwrap();
    assert_eq!(longest.len(), MAX_NOISE);
    assert_eq!(client.decrypt(longest).unwrap().len(), MAX_NOISE - TAG);
    assert_eq!(
        server.encrypt(vec![7; MAX_NOISE - TAG + 1]),
        Err(NoiseError::Length)
    );
    assert_eq!(
        client.decrypt(vec![7; MAX_NOISE + 1]),
        Err(NoiseError::Length)
    );
}

#[test]
fn the_last_number_is_never_used() {
    let (mut server, mut client) = channel(&counting(3));
    server.send.next = u64::MAX - 1;
    client.receive.next = u64::MAX - 1;
    let m = server.encrypt(b"last".to_vec()).unwrap();
    assert_eq!(client.decrypt(m.clone()).unwrap(), b"last");
    assert_eq!(server.encrypt(b"x".to_vec()), Err(NoiseError::Exhausted));
    assert_eq!(client.decrypt(m), Err(NoiseError::Exhausted));
}

#[test]
fn client_init_is_what_the_server_expects() {
    let init: String = Wire::default().client_init(&player());
    assert_eq!(
        init,
        r#"{"type":"client/init","payload":{"client_id":"B6N8vBQgk8i3VdwbEOhstCY3StFqqFPtC9_AsrhtHHw","version":1,"suite":"25519_ChaChaPoly_SHA256"}}"#
    );
}
