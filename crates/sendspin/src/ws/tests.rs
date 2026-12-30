// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;

const MASK: Option<[u8; 4]> = Some([0x37, 0xfa, 0x21, 0x3d]);

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn sha1_of_the_published_vectors() {
    // RFC 3174 / FIPS 180: one block, two blocks, and the lengths where the padding changes.
    assert_eq!(
        hex(&sha1(b"abc")),
        "a9993e364706816aba3e25717850c26c9cd0d89d"
    );
    assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
    assert_eq!(
        hex(&sha1(
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
        )),
        "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
    );
    assert_eq!(
        hex(&sha1(&[b'a'; 1_000_000])),
        "34aa973cd4c4daa4f61eeb2bdbad27316534016f"
    );
}

#[test]
fn accept_of_rfc_6455() {
    assert_eq!(
        accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
        "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
    );
}

fn request(extra: &str) -> String {
    format!(
        "GET /sendspin HTTP/1.1\r\nHost: 192.0.2.7:8928\r\nUpgrade: websocket\r\n\
         Connection: keep-alive, Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
         Sec-WebSocket-Version: 13\r\n{extra}\r\n"
    )
}

fn status(u: Upgrade) -> String {
    match u {
        Upgrade::Refuse { answer, .. } => answer[9..12].to_string(),
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn an_upgrade_is_answered_and_what_follows_is_left() {
    let mut bytes = request("").into_bytes();
    let used_wanted = bytes.len();
    bytes.extend_from_slice(b"\x81\x80");
    match upgrade(&bytes, "/sendspin") {
        Upgrade::Accept { answer, used } => {
            assert_eq!(used, used_wanted);
            assert!(answer.starts_with("HTTP/1.1 101 "));
            assert!(answer.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n"));
            assert!(answer.ends_with("\r\n\r\n"));
        }
        other => panic!("{other:?}"),
    }
    // Every shorter piece of it waits.
    for n in 0..used_wanted {
        assert_eq!(upgrade(&bytes[..n], "/sendspin"), Upgrade::More, "{n}");
    }
}

#[test]
fn a_page_in_a_browser_is_refused() {
    for name in ["Origin", "origin", "ORIGIN"] {
        let r = request(&format!("{name}: http://ha.example\r\n"));
        assert_eq!(status(upgrade(r.as_bytes(), "/sendspin")), "403");
    }
    // Empty, or "null" from a sandboxed page: still a browser.
    let r = request("Origin:\r\n");
    assert_eq!(status(upgrade(r.as_bytes(), "/sendspin")), "403");
}

#[test]
fn what_is_not_an_upgrade_is_refused() {
    let good = request("");
    let bad = |from: &str, to: &str| {
        assert!(good.contains(from));
        status(upgrade(good.replace(from, to).as_bytes(), "/sendspin"))
    };
    assert_eq!(bad("GET ", "POST "), "400");
    assert_eq!(bad("HTTP/1.1", "HTTP/1.0"), "400");
    assert_eq!(bad("/sendspin", "/other"), "404");
    assert_eq!(bad("Upgrade: websocket\r\n", ""), "400");
    assert_eq!(bad("keep-alive, Upgrade", "keep-alive"), "400");
    assert_eq!(bad("Version: 13", "Version: 8"), "426");
    assert_eq!(bad("dGhlIHNhbXBsZSBub25jZQ==", "c2hvcnQ="), "400");
    assert_eq!(bad("dGhlIHNhbXBsZSBub25jZQ==", "?"), "400");
    assert_eq!(bad("Host:", "Host :"), "400");
    assert_eq!(bad("Host: 192.0.2.7:8928", "nothing here"), "400");
    let two = request("Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n");
    assert_eq!(status(upgrade(two.as_bytes(), "/sendspin")), "400");
    assert_eq!(status(upgrade(b"\xff\xfe\r\n\r\n", "/sendspin")), "400");
    assert_eq!(status(upgrade(b"\r\n\r\n", "/sendspin")), "400");
}

#[test]
fn a_head_has_a_limit() {
    let long = request(&format!("X: {}\r\n", "a".repeat(MAX_HEAD)));
    assert_eq!(status(upgrade(long.as_bytes(), "/sendspin")), "431");
    assert_eq!(status(upgrade(&vec![b'a'; MAX_HEAD], "/sendspin")), "431");
    let many = request(&"X: y\r\n".repeat(MAX_HEADERS));
    assert_eq!(status(upgrade(many.as_bytes(), "/sendspin")), "431");
}

/// Everything a decoder makes of these bytes, given all at once.
fn all(bytes: &[u8], max: usize) -> Result<Vec<Message>, Malformed> {
    let mut d = Decoder::new(true, max);
    d.push(bytes);
    let mut out = Vec::new();
    while let Some(m) = d.next()? {
        out.push(m);
    }
    Ok(out)
}

#[test]
fn frames_of_rfc_6455() {
    // The masked "Hello" of section 5.7, both ways.
    let hello = [
        0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58,
    ];
    assert_eq!(encode(Op::Text, b"Hello", MASK), hello);
    assert_eq!(all(&hello, 100), Ok(vec![Message::Text("Hello".into())]));
    assert_eq!(encode(Op::Text, b"Hello", None), b"\x81\x05Hello");
}

#[test]
fn every_length_goes_and_comes_back_also_byte_by_byte() {
    for n in [0, 1, 125, 126, 127, 65_535, 65_536, 70_000] {
        let payload: Vec<u8> = (0..n).map(|i| (i * 7) as u8).collect();
        let bytes = encode(Op::Binary, &payload, MASK);
        assert_eq!(all(&bytes, 1 << 20), Ok(vec![Message::Binary(payload)]));
    }
    let bytes = [
        encode(Op::Text, "è".as_bytes(), MASK),
        encode(Op::Binary, &[9; 300], MASK),
    ]
    .concat();
    let mut d = Decoder::new(true, 1000);
    let mut got = Vec::new();
    for b in bytes {
        d.push(&[b]);
        got.extend(d.next().unwrap());
    }
    assert_eq!(
        got,
        [Message::Text("è".into()), Message::Binary(vec![9; 300])]
    );
}

fn piece(first: u8, payload: &[u8]) -> Vec<u8> {
    let mut f = encode(Op::Binary, payload, MASK);
    f[0] = first;
    f
}

#[test]
fn a_message_in_pieces_with_a_ping_between() {
    let bytes = [
        piece(0x01, b"ab"),
        encode(Op::Ping, b"?", MASK),
        piece(0x00, b"cd"),
        encode(Op::Pong, b"", MASK),
        piece(0x80, b"ef"),
        encode(Op::Close, b"", MASK),
    ]
    .concat();
    assert_eq!(
        all(&bytes, 6),
        Ok(vec![
            Message::Ping(b"?".to_vec()),
            Message::Pong,
            Message::Text("abcdef".into()),
            Message::Close,
        ])
    );
    // The limit is on the whole message, not on the piece.
    assert_eq!(all(&bytes, 5), Err(Malformed("a message too long")));
}

#[test]
fn malformed_frames_are_refused() {
    let bad = |bytes: &[u8]| assert!(all(bytes, 1000).is_err(), "{bytes:02x?}");
    bad(b"\x81\x05Hello"); // a client that does not mask
    bad(&piece(0xC2, b"x")); // a reserved bit
    bad(&piece(0x83, b"x")); // an opcode that does not exist
    bad(&piece(0x80, b"x")); // a continuation of nothing
    bad(&[piece(0x01, b"x"), piece(0x81, b"y")].concat()); // a message inside another
    bad(&piece(0x09, b"x")); // a split ping
    bad(&encode(Op::Ping, &[0; 126], MASK)); // a long ping
    bad(&encode(Op::Text, b"\xff", MASK)); // not UTF-8
    bad(&[0x82, 0xFE, 0, 5]); // a short length in the long form
    bad(&[0x82, 0xFF, 0, 0, 0, 0, 0, 0, 0xFF, 0xFF]);
    // The server's side: one that masks.
    let mut d = Decoder::new(false, 1000);
    d.push(&encode(Op::Text, b"x", MASK));
    assert!(d.next().is_err());
}

#[test]
fn a_message_too_long_is_refused_on_its_header() {
    // No payload came yet and none is waited for, even for a length that does not fit anywhere.
    assert!(all(&[0x82, 0xFE, 0x03, 0xE9], 1000).is_err());
    let absurd = [
        0x82, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 1,
    ];
    assert!(all(&absurd, 1 << 20).is_err());
    assert_eq!(all(&[0x82, 0xFE, 0x03, 0xE8], 1000), Ok(vec![]));
}

/// A small generator of repeatable noise for the tests that throw anything at a parser.
struct Noise(u64);

impl Noise {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[test]
fn any_bytes_are_survived() {
    let mut noise = Noise(0x9E37_79B9_7F4A_7C15);
    for _ in 0..20_000 {
        let n = (noise.next() % 40) as usize;
        let mut bytes: Vec<u8> = (0..n).map(|_| noise.next() as u8).collect();
        let _ = upgrade(&bytes, "/sendspin");
        if n > 1 {
            // Mostly plausible headers, so that it gets past the first check.
            bytes[0] &= 0x8F;
            bytes[1] |= 0x80;
        }
        let _ = all(&bytes, 64);
    }
}
