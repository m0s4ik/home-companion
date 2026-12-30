// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;

fn parse(text: &str) -> Result<FromServer, Invalid> {
    FromServer::parse(text.as_bytes())
}

/// A message with this payload.
fn with(kind: &str, payload: &str) -> Result<FromServer, Invalid> {
    parse(&format!(r#"{{"type":"{kind}","payload":{payload}}}"#))
}

const GROUP: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";

#[test]
fn the_servers_messages() {
    // The payload comes first from Music Assistant: the order says nothing.
    assert_eq!(
        parse(r#"{"payload":{"name":"Music Assistant"},"type":"server/hello"}"#),
        Ok(FromServer::Hello("Music Assistant".into()))
    );
    assert_eq!(
        with(
            "server/activate",
            r#"{"activities":["playback"],"active_roles":["player@v1"]}"#
        ),
        Ok(FromServer::Activate(Activate {
            activities: vec!["playback".into()],
            active_roles: Some(vec!["player@v1".into()]),
        }))
    );
    assert_eq!(
        with("server/activate", r#"{"activities":[]}"#),
        Ok(FromServer::Activate(Activate {
            activities: vec![],
            active_roles: None,
        }))
    );
    assert_eq!(
        with(
            "server/time",
            r#"{"client_transmitted":123456789,"server_received":987654321,"server_transmitted":987654400}"#
        ),
        Ok(FromServer::Time(ServerTime {
            client_transmitted: 123_456_789,
            server_received: 987_654_321,
            server_transmitted: 987_654_400,
        }))
    );
    assert_eq!(
        with(
            "stream/clear",
            r#"{"server_transmitted":5,"from_timestamp":9,"roles":["player"]}"#
        ),
        Ok(FromServer::StreamClear(StreamClear {
            from_timestamp: Some(9),
            roles: Some(vec!["player".into()]),
        }))
    );
    assert_eq!(
        with("stream/end", "{}"),
        Ok(FromServer::StreamEnd(StreamEnd { roles: None }))
    );
    let group = |state: &str| {
        with(
            "group/update",
            &format!(r#"{{"playback_state":"{state}","group_id":"{GROUP}","group_name":"G"}}"#),
        )
    };
    for (state, playing) in [("playing", true), ("stopped", false), ("paused", false)] {
        let name = "G".to_string();
        assert_eq!(group(state), Ok(FromServer::Group(Group { playing, name })));
    }
    assert_eq!(with("server/unpair", "{}"), Ok(FromServer::Unpair));
}

#[test]
fn what_is_not_known_is_ignored() {
    assert_eq!(
        with("server/tomorrow", r#"{"x":[1,2]}"#),
        Ok(FromServer::Other("server/tomorrow".into()))
    );
    assert_eq!(
        with(
            "server/hello",
            r#"{"name":"x","languages":["en"],"new":{}}"#
        ),
        Ok(FromServer::Hello("x".into()))
    );
    // Also in a type of a kilometre: what is kept of it is short.
    match with(&"è".repeat(500), "{}") {
        Ok(FromServer::Other(kind)) => assert_eq!(kind.len(), 64),
        other => panic!("{other:?}"),
    }
}

#[test]
fn what_is_not_a_message_closes() {
    for bad in [
        "",
        " ",
        "null",
        "[]",
        "7",
        "{",
        r#"{"type":"server/hello"}"#,
        r#"{"payload":{}}"#,
        r#"{"type":7,"payload":{}}"#,
        r#"{"type":"x","payload":[]}"#,
        r#"{"type":"x","payload":null}"#,
        r#"{"type":"x","payload":{}}{}"#,
        r#"{"type":"x","type":"x","payload":{}}"#,
        r#"{"type":"x","payload":{"a":1,"a":1}}"#,
        r#"{"type":"x","payload":{"a":{"b":1,"b":2}}}"#,
        r#"{"type":"\ud800","payload":{}}"#,
    ] {
        assert!(parse(bad).is_err(), "{bad}");
    }
    assert!(FromServer::parse(b"{\"type\":\"\xff\",\"payload\":{}}").is_err());
}

#[test]
fn nesting_has_a_limit() {
    // The message and its payload are two levels of the ten.
    let nested = |n: usize| {
        with(
            "x",
            &format!(r#"{{"a":{}{}}}"#, "[".repeat(n), "]".repeat(n)),
        )
    };
    assert!(nested(8).is_ok());
    assert!(nested(9).is_err());
    assert!(nested(20_000).is_err());
    assert!(json_value("[".repeat(60_000).as_bytes()).is_err());
}

#[test]
fn missing_and_mistyped_fields_close() {
    for (kind, bad) in [
        ("server/hello", r#"{}"#),
        ("server/hello", r#"{"name":null}"#),
        ("server/activate", r#"{}"#),
        ("server/activate", r#"{"activities":"playback"}"#),
        ("server/activate", r#"{"activities":[1]}"#),
        (
            "server/time",
            r#"{"client_transmitted":1,"server_received":2}"#,
        ),
        (
            "server/time",
            r#"{"client_transmitted":1.5,"server_received":2,"server_transmitted":3}"#,
        ),
        (
            "server/time",
            r#"{"client_transmitted":1,"server_received":2,"server_transmitted":99999999999999999999}"#,
        ),
        ("stream/clear", r#"{"from_timestamp":"now"}"#),
        ("stream/end", r#"{"roles":"player"}"#),
        (
            "group/update",
            r#"{"playback_state":"playing","group_id":"g","group_name":"G"}"#,
        ),
        ("noise/handshake", r#"{}"#),
    ] {
        assert!(with(kind, bad).is_err(), "{kind} {bad}");
    }
    let long = format!(r#"{{"name":"{}"}}"#, "a".repeat(MAX_NAME + 1));
    assert!(with("server/hello", &long).is_err());
}

#[test]
fn a_name_cannot_write_lines_in_the_journal() {
    assert_eq!(
        with("server/hello", r#"{"name":"a\nb\u0000\u001b[2J"}"#),
        Ok(FromServer::Hello("a b  [2J".into()))
    );
}

#[test]
fn formats() {
    let format = |v| Format::parse(v);
    assert_eq!(
        format(json!({"codec":"pcm","sample_rate":48000,"channels":2,"bit_depth":16})),
        Ok(Format::STEREO)
    );
    assert_eq!(Format::MONO.frame_bytes(), 2);
    assert_eq!(Format::STEREO.frame_bytes(), 4);
    for bad in [
        json!({"codec":"flac","sample_rate":48000,"channels":2,"bit_depth":16}),
        json!({"codec":"pcm","sample_rate":-1,"channels":2,"bit_depth":16}),
        json!({"codec":"pcm","sample_rate":48000,"channels":70000,"bit_depth":16}),
        json!({"codec":"pcm","sample_rate":48000,"channels":2}),
        json!(["pcm", 2, 48000, 16]),
        json!(null),
    ] {
        assert!(format(bad.clone()).is_err(), "{bad}");
    }
}

#[test]
fn player_commands() {
    let command = PlayerCommand::parse;
    assert_eq!(
        command(json!({"command":"volume","volume":30})),
        Ok(Some(PlayerCommand::Volume(30)))
    );
    assert_eq!(
        command(json!({"command":"mute","mute":true})),
        Ok(Some(PlayerCommand::Mute(true)))
    );
    assert_eq!(
        command(json!({"command":"set_output_delay","output_delay_ms":5000})),
        Ok(Some(PlayerCommand::OutputDelay(5000)))
    );
    // Not offered: ignored, whatever is in it.
    assert_eq!(
        command(json!({"command":"set_multichannel_group"})),
        Ok(None)
    );
    for bad in [
        json!({"command":"volume"}),
        json!({"command":"volume","volume":101}),
        json!({"command":"volume","volume":-1}),
        json!({"command":"volume","volume":i64::MIN}),
        json!({"command":"mute"}),
        json!({"command":"mute","mute":1}),
        json!({"command":"set_output_delay","output_delay_ms":5001}),
        json!({"command":"set_output_delay","output_delay_ms":70000}),
        json!({"volume":3}),
        json!("volume"),
    ] {
        assert!(command(bad.clone()).is_err(), "{bad}");
    }
}

#[test]
fn metadata_and_controls() {
    let (at, track) = Track::parse(json!({
        "timestamp": 12, "title": "T\u{7}", "artist": null, "album": "L",
        "progress": {"track_progress": 1, "track_duration": 2, "playback_speed": 1000}
    }))
    .unwrap();
    assert_eq!(at, 12);
    assert_eq!(track.title.as_deref(), Some("T "));
    assert_eq!((track.artist, track.album.as_deref()), (None, Some("L")));
    assert!(Track::parse(json!({"title": "no time"})).is_err());
    assert!(Track::parse(json!({"timestamp": 1, "title": "a".repeat(256)})).is_err());

    let c = Controls::parse(json!({
        "supported_commands": ["play", "next", "fly"], "volume": 3, "muted": false
    }))
    .unwrap();
    assert!(c.allow(Remote::Play) && c.allow(Remote::Next));
    assert!(!c.allow(Remote::Pause) && !c.allow(Remote::Previous));
    assert!(Controls::parse(json!({})).is_err());
}

fn sent(text: &str) -> Value {
    json_value(text.as_bytes()).unwrap()
}

#[test]
fn client_hello_is_the_one_of_the_current_wire() {
    let hello = Hello {
        name: "è".repeat(40),
        product: "Player".into(),
        manufacturer: "Someone".into(),
        version: "0.8.0".into(),
        formats: vec![Format::MONO, Format::STEREO],
        buffer_capacity: 524_288,
        unpaired: true,
    };
    let v = sent(&client_hello(&hello));
    assert_eq!(v["type"], "client/hello");
    let p = &v["payload"];
    assert_eq!(p["name"], "è".repeat(32));
    assert_eq!(
        p["supported_roles"],
        json!(["player@v1", "controller@v1", "metadata@v1"])
    );
    assert_eq!(
        p["player@v1_support"],
        json!({
            "supported_formats": [
                {"codec":"pcm","channels":1,"sample_rate":48000,"bit_depth":16},
                {"codec":"pcm","channels":2,"sample_rate":48000,"bit_depth":16},
            ],
            "buffer_capacity": 524288,
        })
    );
    assert_eq!(p["unpaired_access"], json!({"enabled": true}));
    // An object by method: a list is the wire of before, and a server that finds one, or a
    // `supported_commands` here, takes us for an old client.
    assert!(p["supported_pair_methods"]["pairing_psk"].is_object());
    // What must never leave the house's player.
    let text = client_hello(&hello);
    assert!(!text.contains("mac_address") && !text.contains("source"));
}

#[test]
fn client_state_is_whole_every_time() {
    let mut state = PlayerState {
        volume: 40,
        muted: false,
        output_delay_ms: 0,
        required_lead_time_ms: 300,
        min_buffer_ms: 300,
        delay_settable: true,
    };
    let v = sent(&client_state(true, Some(&state)));
    assert_eq!(
        v,
        json!({"type":"client/state","payload":{"available":true,"player":{
            "volume":40,"muted":false,"output_delay_ms":0,"required_lead_time_ms":300,
            "min_buffer_ms":300,"supported_commands":["volume","mute","set_output_delay"]}}})
    );
    state.delay_settable = false;
    let v = sent(&client_state(true, Some(&state)));
    assert_eq!(
        v["payload"]["player"]["supported_commands"],
        json!(["volume", "mute"])
    );
    assert_eq!(
        sent(&client_state(false, None))["payload"],
        json!({"available": false})
    );
}

#[test]
fn the_small_messages() {
    assert_eq!(
        sent(&client_time(5))["payload"],
        json!({"client_transmitted": 5})
    );
    assert_eq!(
        sent(&client_command(Remote::Next)),
        json!({"type":"client/command","payload":{"controller":{"command":"next"}}})
    );
    assert_eq!(
        sent(&client_leave()),
        json!({"type":"client/leave","payload":{}})
    );
    assert_eq!(
        sent(&client_goodbye(Goodbye::ConcurrentAttempt))["payload"],
        json!({"reason":"concurrent_attempt"})
    );
}

#[test]
fn audio_chunks() {
    let mut body = 77i64.to_be_bytes().to_vec();
    body.extend_from_slice(&[0, 0, 1, 2]);
    assert_eq!(
        Chunk::parse(&body, &Format::MONO),
        Ok(Chunk {
            timestamp: 77,
            data: &[]
        })
    );
    body.extend_from_slice(&[1, 2]);
    assert_eq!(
        Chunk::parse(&body, &Format::MONO).unwrap().data,
        [1u8, 2].as_slice()
    );
    assert!(Chunk::parse(&body, &Format::STEREO).is_err());
    for n in 0..12 {
        assert!(Chunk::parse(&body[..n], &Format::MONO).is_err(), "{n}");
    }
}

#[test]
fn a_message_in_pieces() {
    let mut r = Reassembly::default();
    assert_eq!(r.take(vec![0, 7, 8]), Ok(Some((0, vec![7, 8]))));
    assert_eq!(r.take(vec![1, 2, 0, b'a']), Ok(None));
    assert_eq!(r.take(vec![1, 0]), Ok(None));
    assert_eq!(r.take(vec![1, 0, b'b']), Ok(None));
    assert_eq!(r.take(vec![1, 1, b'c']), Ok(Some((0, b"abc".to_vec()))));
    // One piece, first and last.
    assert_eq!(r.take(vec![1, 3, 4, 9]), Ok(Some((4, vec![9]))));
    // Of a type nobody reads nothing is kept, however long it is.
    assert_eq!(r.take(vec![1, 2, 8, 1]), Ok(None));
    for _ in 0..100 {
        assert_eq!(r.take([vec![1, 0], vec![5; 60_000]].concat()), Ok(None));
    }
    assert_eq!(r.take(vec![1, 1, 1]), Ok(Some((8, vec![]))));
}

#[test]
fn pieces_out_of_order_close() {
    let run = |all: &[&[u8]]| {
        let mut r = Reassembly::default();
        all.iter().try_for_each(|t| r.take(t.to_vec()).map(|_| ()))
    };
    for bad in [
        &[&[][..]][..],
        &[&[1]],                            // no flags
        &[&[1, 4, 0]],                      // unknown flags
        &[&[1, 2]],                         // a first piece of what?
        &[&[1, 2, 1]],                      // a piece of a piece
        &[&[1, 0, 1]],                      // the middle of nothing
        &[&[1, 1, 1]],                      // the end of nothing
        &[&[1, 2, 0, 1], &[1, 2, 0]],       // two beginnings
        &[&[1, 2, 0, 1], &[0, b'{']],       // something in the middle
        &[&[1, 2, 0, 1], &[1, 1], &[1, 1]], // two ends
    ] {
        assert!(run(bad).is_err(), "{bad:?}");
    }
    let mut r = Reassembly::default();
    let part = [vec![1, 0], vec![b' '; 40_000]].concat();
    assert_eq!(r.take(vec![1, 2, 0]), Ok(None));
    assert_eq!(r.take(part.clone()), Ok(None));
    assert_eq!(r.take(part), Err(Invalid("a message too long")));
}

#[test]
fn every_message_cut_or_changed_is_survived() {
    let messages = [
        r#"{"type":"server/activate","payload":{"activities":["playback"],"active_roles":["player@v1"]}}"#,
        r#"{"type":"stream/start","payload":{"server_transmitted":1,"player":{"codec":"pcm","sample_rate":48000,"channels":2,"bit_depth":16}}}"#,
        r#"{"type":"server/time","payload":{"client_transmitted":-1,"server_received":2,"server_transmitted":3}}"#,
    ];
    for m in messages {
        assert!(parse(m).is_ok());
        for n in 0..m.len() {
            assert!(parse(&m[..n]).is_err());
            for b in [0, b'"', b'{', b'9', 0xff] {
                let mut changed = m.as_bytes().to_vec();
                changed[n] = b;
                let _ = FromServer::parse(&changed);
            }
        }
    }
}

#[test]
fn a_name_cannot_hide_anything() {
    let name = |n: &str| {
        let m = json!({"type": "server/hello", "payload": {"name": n}}).to_string();
        match FromServer::parse(m.as_bytes()).unwrap() {
            FromServer::Hello(n) => n,
            other => panic!("{other:?}"),
        }
    };
    for c in [
        '\n', '\u{1b}', '\u{85}', '\u{200B}', '\u{200D}', '\u{200F}', '\u{202A}', '\u{202E}',
        '\u{2028}', '\u{2060}', '\u{2066}', '\u{2069}', '\u{FEFF}',
    ] {
        assert_eq!(name(&format!("MA{c}x")), "MA x", "{c:?}");
    }
    assert_eq!(name("Città 音楽 \u{1F3B5}"), "Città 音楽 \u{1F3B5}");
}
