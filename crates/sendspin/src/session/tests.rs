// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use serde_json::{Value, json};

use super::*;
use crate::keys::{Identity, to_base64};
use crate::msg::{Hello, MAX_DELAY_MS, json_value};
use crate::noise::{Initiator, Wire};
use crate::store::{Approved, Record};

fn config(unpaired: bool) -> Config {
    Config {
        wire: Wire::default(),
        hello: Hello {
            name: "Player".into(),
            product: "Test".into(),
            manufacturer: "Test".into(),
            version: "1".into(),
            formats: vec![Format::MONO, Format::STEREO],
            buffer_capacity: 100_000,
            unpaired,
        },
        lead_ms: 300,
        min_buffer_ms: 300,
    }
}

fn key(n: u8) -> Secret {
    Secret::new([n; 32])
}

fn server() -> Identity {
    Identity::new(key(0x22))
}

fn vault() -> Vault {
    let mut v = Vault::generate().unwrap();
    v.approved.push(Approved {
        server_id: server().id(),
        name: "Test".into(),
    });
    v
}

/// A session, the server at the other end and the clock they live by.
struct Pair {
    session: Session,
    vault: Vault,
    holder: Option<Contender>,
    now: i64,
    transport: Option<Transport>,
    /// The server's clock is ahead by this.
    ahead: i64,
    events: Vec<Event>,
    /// What the player sent, decrypted.
    received: Vec<Value>,
    closed: Option<Why>,
}

impl Pair {
    /// Up to before the handshake.
    fn new(config: Config, vault: Vault) -> Pair {
        let now = 1_000_000;
        let context = Context {
            now,
            vault: &vault,
            holder: None,
        };
        let mut p = Pair {
            session: Session::new(config, &context, 40, false),
            vault,
            holder: None,
            now,
            transport: None,
            ahead: 77_000_000,
            events: vec![],
            received: vec![],
            closed: None,
        };
        p.collect();
        p
    }

    /// The handshake with this key, named as this kind.
    fn handshake(mut self, category: &str, psk: &Secret) -> Pair {
        let me = server();
        let init = self.take_text();
        let answer = json!({"type":"server/init","payload":{"server_id": me.id(), "version": 1}});
        let answer = answer.to_string();
        let meant = json!({"psk_id": to_base64(&psk_id(psk)), "psk_category": category});
        let client = *self.vault.identity.public();
        let (one, initiator) = Initiator::start(
            Wire::default(),
            &me,
            &client,
            &[init.as_bytes(), answer.as_bytes()],
            meant.to_string().as_bytes(),
        )
        .unwrap();
        self.text(&answer);
        self.text(&handshake_json(&one));
        if self.closed.is_some() {
            return self;
        }
        let two = Pair::noise_data(&json_value(self.take_text().as_bytes()).unwrap());
        self.transport = Some(match initiator.finish(psk, &two) {
            Ok((_, t)) => t,
            Err(_) => initiator.finish(&sentinel(), &two).unwrap().1,
        });
        self
    }

    fn noise_data(message: &Value) -> Vec<u8> {
        assert_eq!(message["type"], "noise/handshake");
        from_base64(message["payload"]["data"].as_str().unwrap()).unwrap()
    }

    /// The handshake with the published key and both hellos.
    fn greeted(config: Config, vault: Vault) -> Pair {
        Pair::new(config, vault)
            .handshake("sn", &sentinel())
            .hello()
    }

    fn hello(mut self) -> Pair {
        self.send("server/hello", json!({"name": "MA"}));
        assert_eq!(self.last("client/hello")["name"], "Player");
        self
    }

    /// Playing: every role, the clock known, the state sent, a stream of mono.
    fn playing(vault: Vault) -> Pair {
        let mut p = Pair::greeted(config(true), vault);
        p.activate(&["playback"], Some(&ALL));
        p.wait(2_000_000);
        p.last("client/state");
        p.group("playing");
        p.start(&Format::MONO);
        p
    }

    /// The last clear message of the player.
    fn take_text(&mut self) -> String {
        let last = self.received.pop().unwrap();
        last.as_str().unwrap().to_string()
    }

    fn context(&self) -> Context<'_> {
        Context {
            now: self.now,
            vault: &self.vault,
            holder: self.holder.as_ref(),
        }
    }

    /// Runs something on the session and looks at what comes out.
    fn on(&mut self, f: impl FnOnce(&mut Session, &Context)) {
        let vault = self.vault.clone();
        let holder = self.holder.clone();
        let context = Context {
            now: self.now,
            vault: &vault,
            holder: holder.as_ref(),
        };
        f(&mut self.session, &context);
        self.collect();
    }

    fn collect(&mut self) {
        assert!(self.context().now > 0);
        for a in self.session.take_actions() {
            assert_eq!(self.closed, None, "something after the end: {a:?}");
            match a {
                Action::Text(t) => self.received.push(Value::String(t)),
                Action::Binary(b) => {
                    let text = self.transport.as_mut().unwrap().decrypt(b).unwrap();
                    assert_eq!(text[0], kind::JSON);
                    self.received.push(json_value(&text[1..]).unwrap());
                }
                Action::Event(e) => self.events.push(e),
                Action::Close(why) => self.closed = Some(why),
            }
        }
    }

    fn text(&mut self, t: &str) {
        self.on(|s, c| s.on_text(t, c));
    }

    fn raw(&mut self, plain: Vec<u8>) {
        let sealed = self.transport.as_mut().unwrap().encrypt(plain).unwrap();
        self.on(|s, c| s.on_binary(sealed, c));
    }

    fn send(&mut self, kind: &str, payload: Value) {
        let text = json!({"payload": payload, "type": kind}).to_string();
        self.raw([&[0], text.as_bytes()].concat());
    }

    fn activate(&mut self, activities: &[&str], roles: Option<&[&str]>) {
        let mut payload = json!({"activities": activities});
        if let Some(r) = roles {
            payload["active_roles"] = json!(r);
        }
        if activities.contains(&"pairing") {
            payload["pairing"] = json!({"method": "pairing_psk"});
        }
        self.send("server/activate", payload);
    }

    fn group(&mut self, state: &str) {
        let id = server().id();
        self.send(
            "group/update",
            json!({"playback_state": state, "group_id": id, "group_name": "G"}),
        );
    }

    fn start(&mut self, f: &Format) {
        self.send(
            "stream/start",
            json!({"server_transmitted": 1, "player": {"codec": "pcm", "channels": f.channels,
                "sample_rate": f.sample_rate, "bit_depth": f.bit_depth}}),
        );
    }

    /// Audio to be heard in a second from now.
    fn audio(&mut self, samples: usize) {
        let at = self.now + self.ahead + 1_000_000;
        let mut m = vec![kind::AUDIO];
        m.extend_from_slice(&at.to_be_bytes());
        m.extend_from_slice(&1_000_000u32.to_be_bytes());
        m.extend(std::iter::repeat_n([1, 2], samples).flatten());
        self.raw(m);
    }

    /// Time passes: the server answers every `client/time`, a millisecond each way.
    fn wait(&mut self, micros: i64) {
        let end = self.now + micros;
        while self.closed.is_none() {
            let asked = self
                .received
                .iter()
                .rposition(|m| m["type"] == "client/time");
            if let Some(i) = asked {
                let sent = self.received.remove(i)["payload"]["client_transmitted"].clone();
                let server = self.now + self.ahead + 1000;
                self.now += 2000;
                self.send(
                    "server/time",
                    json!({"client_transmitted": sent, "server_received": server,
                        "server_transmitted": server}),
                );
                continue;
            }
            match self.session.next_tick() {
                Some(t) if t <= end => {
                    self.now = self.now.max(t);
                    self.on(|s, c| s.tick(c.now));
                }
                _ => break,
            }
        }
        self.now = self.now.max(end);
    }

    /// Time passes and the server says nothing.
    fn silence(&mut self, micros: i64) {
        let end = self.now + micros;
        while let Some(t) = self.session.next_tick().filter(|t| *t <= end) {
            self.now = self.now.max(t);
            self.on(|s, c| s.tick(c.now));
        }
        self.now = end;
    }

    /// The payload of the last message of this kind; what came before is forgotten.
    fn last(&mut self, kind: &str) -> Value {
        let i = self.received.iter().rposition(|m| m["type"] == kind);
        let i = i.unwrap_or_else(|| panic!("no {kind} in {:?}", self.received));
        self.received.drain(..=i).next_back().unwrap()["payload"].clone()
    }

    fn sent(&self, kind: &str) -> bool {
        self.received.iter().any(|m| m["type"] == kind)
    }

    fn take_events(&mut self) -> Vec<Event> {
        mem::take(&mut self.events)
    }

    /// New keys, inside the channel.
    fn new_keys(&mut self, category: &str, psk: &Secret) {
        let hash = *self.transport.as_ref().unwrap().hash();
        let meant = json!({"psk_id": to_base64(&psk_id(psk)), "psk_category": category});
        let client = *self.vault.identity.public();
        let (one, initiator) = Initiator::start(
            Wire::default(),
            &server(),
            &client,
            &[&hash],
            meant.to_string().as_bytes(),
        )
        .unwrap();
        self.received.clear();
        self.send("noise/handshake", json!({"data": to_base64(&one)}));
        if self.closed.is_none() {
            // The answer came with the old keys, and it is all that came.
            assert_eq!(self.received.len(), 1);
            let two = Pair::noise_data(&self.received.pop().unwrap());
            self.transport = Some(initiator.finish(psk, &two).unwrap().1);
        }
    }
}

const ALL: [&str; 3] = [msg::PLAYER, msg::CONTROLLER, msg::METADATA];

fn is_audio(e: &Event) -> bool {
    matches!(e, Event::Audio { .. })
}

#[test]
fn from_the_opening_to_the_sound() {
    let mut p = Pair::greeted(config(true), vault());
    // Idle first, as Music Assistant does; the state waits for the clock.
    p.activate(&[], Some(&ALL));
    assert_eq!(
        p.take_events(),
        [Event::Admitted {
            server_id: server().id(),
            name: "MA".into(),
            paired: false,
            lost_pairing: false
        }]
    );
    assert!(p.sent("client/time") && !p.sent("client/state"));
    p.wait(2_000_000);
    let state = p.last("client/state");
    assert_eq!(state["available"], true);
    assert_eq!(state["player"]["volume"], 40);
    assert_eq!(state["player"]["required_lead_time_ms"], 300);

    p.activate(&["playback"], None);
    assert_eq!(p.take_events(), [Event::LastServer(server().id())]);
    p.group("playing");
    p.start(&Format::MONO);
    p.audio(100);
    let events = p.take_events();
    assert!(matches!(&events[0], Event::Group(g) if g.playing));
    assert_eq!(events[1], Event::Start(Format::MONO));
    let Event::Audio { at, pcm } = &events[2] else {
        panic!("{events:?}");
    };
    assert_eq!(pcm, &[1, 2].repeat(100));
    // A second from now, on both clocks.
    assert_eq!(at.server_us, p.now + p.ahead + 1_000_000);
    assert!((at.local_us - p.now - 1_000_000).abs() < 100, "{at:?}");

    p.send("stream/clear", json!({"server_transmitted": 1}));
    p.send("stream/end", json!({}));
    p.audio(100);
    assert_eq!(p.take_events(), [Event::Clear(None), Event::End]);
    assert_eq!(p.closed, None);
}

#[test]
fn a_stream_changes_while_it_runs() {
    let mut p = Pair::playing(vault());
    p.take_events();
    p.start(&Format::STEREO);
    let from = p.now + p.ahead + 500_000;
    p.send(
        "stream/clear",
        json!({"server_transmitted": 1, "from_timestamp": from, "roles": ["player"]}),
    );
    // Of other roles.
    p.send("stream/clear", json!({"roles": ["visualizer"]}));
    p.send("stream/end", json!({"roles": ["artwork"]}));
    p.send("stream/start", json!({"artwork": {"channels": 7}}));
    let events = p.take_events();
    assert_eq!(events[0], Event::Start(Format::STEREO));
    assert!(
        matches!(events[1], Event::Clear(Some(m)) if m.server_us == from
            && (m.local_us - p.now - 500_000).abs() < 100)
    );
    assert_eq!(events.len(), 2);
    // Three samples are not frames of two channels.
    p.audio(3);
    assert!(matches!(p.closed, Some(Why::Protocol(_))));
    assert_eq!(p.take_events(), [Event::End]);
}

#[test]
fn volume_goes_both_ways() {
    let mut p = Pair::playing(vault());
    p.take_events();
    let command = |p: &mut Pair, c| p.send("server/command", json!({"player": c}));
    command(&mut p, json!({"command": "volume", "volume": 25}));
    command(&mut p, json!({"command": "mute", "mute": true}));
    command(
        &mut p,
        json!({"command": "set_output_delay", "output_delay_ms": 120}),
    );
    assert_eq!(
        p.take_events(),
        [
            Event::Volume(25),
            Event::Mute(true),
            Event::OutputDelay(120)
        ]
    );
    let state = p.last("client/state");
    assert_eq!(state["player"]["volume"], 25);
    assert_eq!(state["player"]["muted"], true);
    assert_eq!(state["player"]["output_delay_ms"], 120);
    // The audio goes out that much earlier.
    p.audio(1);
    let events = p.take_events();
    assert!(
        matches!(events[0], Event::Audio { at, .. } if (at.local_us - p.now - 880_000).abs() < 100)
    );

    p.on(|s, c| s.set_volume(25, true, c.now));
    assert!(!p.sent("client/state"));
    p.on(|s, c| s.set_volume(200, false, c.now));
    assert_eq!(p.last("client/state")["player"]["volume"], 100);
    assert_eq!(p.take_events(), []);

    command(&mut p, json!({"command": "volume", "volume": 300}));
    assert!(matches!(p.closed, Some(Why::Protocol(_))));
}

#[test]
fn titles_come_at_their_time() {
    let mut p = Pair::playing(vault());
    p.take_events();
    let title = |p: &mut Pair, t: &str, ahead: i64| {
        let at = p.now + p.ahead + ahead;
        p.send(
            "server/state",
            json!({"metadata": {"timestamp": at, "title": t}}),
        );
    };
    let track = |t: &str| {
        Event::Track(Track {
            title: Some(t.into()),
            ..Track::default()
        })
    };
    title(&mut p, "one", -5);
    title(&mut p, "one", -4);
    title(&mut p, "two", 3_000_000);
    assert_eq!(p.take_events(), [track("one")]);
    p.wait(2_900_000);
    assert_eq!(p.take_events(), []);
    p.wait(200_000);
    assert_eq!(p.take_events(), [track("two")]);
    // One for now drops the one that was waiting.
    title(&mut p, "four", 1_000_000);
    title(&mut p, "three", -1);
    p.wait(2_000_000);
    assert_eq!(p.take_events(), [track("three")]);
    // Without the role there is no title.
    p.activate(&["playback"], Some(&ALL[..2]));
    title(&mut p, "five", -1);
    assert_eq!(p.take_events(), [Event::Track(Track::default())]);
    p.send("server/state", json!({"metadata": {"title": 5}}));
    assert_eq!(p.closed, None);
}

#[test]
fn the_remote_sends_only_what_the_server_takes() {
    let mut p = Pair::playing(vault());
    p.on(|s, _| assert!(!s.remote(Remote::Next)));
    p.send(
        "server/state",
        json!({"controller": {"supported_commands": ["next", "pause"], "volume": 1,
            "muted": false, "repeat": "off", "shuffle": false}}),
    );
    p.on(|s, _| {
        assert!(s.remote(Remote::Next));
        assert!(!s.remote(Remote::Play));
    });
    assert_eq!(
        p.last("client/command"),
        json!({"controller": {"command": "next"}})
    );
    assert!(matches!(
        p.take_events().last(),
        Some(Event::Controls(c)) if c.next && c.pause && !c.play
    ));
}

#[test]
fn a_stranger_needs_a_yes_before_anything_is_heard() {
    let stranger = || {
        let mut v = vault();
        v.approved.clear();
        let mut p = Pair::playing(v);
        p.audio(10);
        p.send(
            "server/state",
            json!({"metadata": {"timestamp": 1, "title": "T"}}),
        );
        p.send(
            "server/command",
            json!({"player": {"command": "volume", "volume": 100}}),
        );
        p
    };
    let mut p = stranger();
    let events = p.take_events();
    assert!(matches!(events[0], Event::Admitted { .. }));
    assert_eq!(
        events[1..],
        [Event::Consent {
            server_id: server().id(),
            name: "MA".into()
        }]
    );
    assert!(!p.session.is_playing() && !p.session.holds().unwrap().trusted);

    // Yes: it is heard at once, from where it is.
    p.on(|s, _| s.approve("another server"));
    assert_eq!(p.take_events(), []);
    p.on(|s, _| s.approve(&server().id()));
    p.audio(10);
    let events = p.take_events();
    assert_eq!(events[0], Event::LastServer(server().id()));
    assert!(matches!(&events[2], Event::Track(t) if t.title.as_deref() == Some("T")));
    assert_eq!(events[4], Event::Start(Format::MONO));
    assert!(is_audio(&events[5]));
    // The volume it wanted before the yes was not taken.
    p.on(|s, c| s.set_available(false, c.now));
    assert_eq!(p.last("client/state")["player"]["volume"], 40);

    // No: out of the group, and not asked again on this connection.
    let mut p = stranger();
    p.take_events();
    p.on(|s, _| s.refuse("another server"));
    assert!(!p.sent("client/leave"));
    p.on(|s, _| s.refuse(&server().id()));
    assert!(p.sent("client/leave"));
    p.audio(10);
    p.activate(&["playback"], None);
    assert_eq!(p.take_events(), []);
    for _ in 0..3 {
        p.activate(&[], None);
        p.activate(&["playback"], None);
        p.start(&Format::MONO);
        p.audio(10);
    }
    assert_eq!(p.take_events(), []);
    // A no before the music: out as soon as it starts, once for each time.
    let mut p = Pair::greeted(config(true), Vault::generate().unwrap());
    p.activate(&["playback"], Some(&ALL));
    p.on(|s, _| s.refuse(&server().id()));
    assert!(!p.sent("client/leave"));
    p.take_events();
    for _ in 0..2 {
        p.received.clear();
        p.start(&Format::MONO);
        assert!(p.sent("client/leave"));
        p.received.clear();
        p.start(&Format::MONO);
        assert!(!p.sent("client/leave"));
        p.send("stream/end", json!({}));
    }
    assert_eq!(p.take_events(), []);
    // Nor while the question is still open.
    let mut p = stranger();
    p.take_events();
    p.activate(&[], None);
    p.activate(&["playback"], None);
    assert_eq!(p.take_events(), []);
    p.on(|s, _| s.approve(&server().id()));
    assert_eq!(p.take_events()[0], Event::LastServer(server().id()));
}

#[test]
fn another_music_takes_the_loudspeaker() {
    let mut p = Pair::playing(vault());
    p.take_events();
    p.on(|s, _| s.leave());
    assert_eq!(p.take_events(), [Event::End]);
    assert!(p.sent("client/leave"));
    // What the server had already sent does not come back over the other music.
    p.audio(10);
    p.start(&Format::MONO);
    p.audio(10);
    assert_eq!(p.take_events(), []);
    p.send("stream/end", json!({}));
    p.group("stopped");
    // A new play does.
    p.start(&Format::MONO);
    p.audio(10);
    let events = p.take_events();
    assert_eq!(events[1], Event::Start(Format::MONO));
    assert!(is_audio(&events[2]));
    // Nothing to leave: nothing sent.
    let mut p = Pair::greeted(config(true), vault());
    p.activate(&[], Some(&ALL));
    p.received.clear();
    p.on(|s, _| s.leave());
    assert!(!p.sent("client/leave"));
}

#[test]
fn what_a_server_may_ask_depends_on_its_key() {
    let paired = || {
        let mut v = vault();
        v.approved.clear();
        v.records.push(Record {
            server_id: server().id(),
            psk: key(9),
        });
        v
    };
    let ended = |mut p: Pair, activities: &[&str], roles: &[&str]| {
        p.activate(activities, Some(roles));
        let said = p.received.pop().unwrap_or_default()["payload"]["reason"].clone();
        let expected = match p.closed {
            Some(Why::Goodbye(Goodbye::PairingRequired)) => "pairing_required",
            Some(Why::Goodbye(Goodbye::Unauthorized)) => "unauthorized",
            None if said == "method_not_supported" => return "aborted",
            None => return "stays",
            other => panic!("{other:?}"),
        };
        assert_eq!(said, expected);
        expected
    };
    // The published key, where servers never paired are let in and where not.
    for (open, activities, roles, end) in [
        (true, &["playback"][..], &ALL[..], "stays"),
        (true, &[], &ALL[..], "stays"),
        (true, &["pairing"], &[], "aborted"),
        (true, &["playback", "pairing"], &ALL[..], "aborted"),
        (true, &["management"], &[], "unauthorized"),
        (false, &[], &[], "stays"),
        (false, &["playback"], &ALL[..], "pairing_required"),
        (false, &[], &ALL[..], "pairing_required"),
        (false, &["pairing"], &[], "aborted"),
        (false, &["pairing"], &ALL[..], "unauthorized"),
    ] {
        let p = Pair::greeted(config(open), vault());
        assert_eq!(ended(p, activities, roles), end, "{open} {activities:?}");
    }
    // A pairing: plays also where the others may not, and needs nobody's yes.
    for (activities, roles, end) in [
        (&["playback"][..], &ALL[..], "stays"),
        (&["pairing"], &[], "unauthorized"),
    ] {
        let p = Pair::new(config(false), paired())
            .handshake("lt", &key(9))
            .hello();
        assert_eq!(ended(p, activities, roles), end, "{activities:?}");
    }
    let mut p = Pair::new(config(false), paired())
        .handshake("lt", &key(9))
        .hello();
    p.activate(&["playback"], Some(&ALL));
    let events = p.take_events();
    assert!(matches!(events[0], Event::Admitted { paired: true, .. }));
    assert_eq!(events[1], Event::LastServer(server().id()));
    // It asks to be forgotten.
    p.send("server/unpair", json!({}));
    assert_eq!(p.take_events(), [Event::Unpaired(server().id())]);
    assert_eq!(p.last("client/goodbye")["reason"], "unpaired");
    assert_eq!(p.closed, Some(Why::Goodbye(Goodbye::Unpaired)));
    // From one that is not paired it means nothing.
    let mut p = Pair::playing(vault());
    p.send("server/unpair", json!({}));
    assert_eq!(p.closed, None);
}

#[test]
fn a_key_that_is_not_here() {
    // The pairing was lost: the Sentinel takes its place and the server sees it.
    let mut p = Pair::new(config(true), vault())
        .handshake("lt", &key(9))
        .hello();
    p.activate(&[], Some(&[]));
    assert!(matches!(
        p.take_events()[0],
        Event::Admitted {
            paired: false,
            lost_pairing: true,
            ..
        }
    ));
    // Named as another kind it is not here either: a token's key is not a pairing.
    let v = vault();
    let token = v.pairing_psk.clone();
    let mut p = Pair::new(config(false), v).handshake("lt", &token).hello();
    p.activate(&["playback"], Some(&ALL));
    assert_eq!(p.closed, Some(Why::Goodbye(Goodbye::PairingRequired)));
    // A pairing of another server, used by this one.
    let mut v = vault();
    v.records.push(Record {
        server_id: v.identity.id(),
        psk: key(9),
    });
    let p = Pair::new(config(true), v).handshake("lt", &key(9));
    assert_eq!(p.closed, Some(Why::WrongKey));
    // A kind that does not exist.
    let p = Pair::new(config(true), vault()).handshake("xx", &sentinel());
    assert!(matches!(p.closed, Some(Why::Protocol(_))));
}

#[test]
fn an_unpaired_server_does_not_move_the_delay_of_a_paired_player() {
    let mut v = vault();
    v.records.push(Record {
        server_id: v.identity.id(),
        psk: key(9),
    });
    let mut p = Pair::greeted(config(true), v);
    p.activate(&["playback"], Some(&ALL));
    p.wait(2_000_000);
    assert_eq!(
        p.last("client/state")["player"]["supported_commands"],
        json!(["volume", "mute"])
    );
    p.take_events();
    p.send(
        "server/command",
        json!({"player": {"command": "set_output_delay", "output_delay_ms": MAX_DELAY_MS}}),
    );
    assert_eq!((p.take_events(), p.closed), (vec![], None));
}

#[test]
fn the_keys_change_while_it_plays() {
    let mut v = vault();
    v.records.push(Record {
        server_id: server().id(),
        psk: key(9),
    });
    let mut p = Pair::playing(v);
    p.audio(10);
    p.take_events();
    p.new_keys("lt", &key(9));
    // Until the server/activate nothing goes out: what is wanted meanwhile waits.
    p.on(|s, c| {
        s.set_volume(77, false, c.now);
        s.leave();
        s.tick(c.now + 9_000_000);
    });
    assert_eq!(p.received, Vec::<Value>::new());
    p.activate(&["playback"], None);
    assert_eq!(p.last("client/leave"), json!({}));
    let state = p.last("client/state");
    assert_eq!(state["player"]["volume"], 77);
    // Paired now: it may.
    assert_eq!(state["player"]["supported_commands"][2], "set_output_delay");
    assert_eq!(p.closed, None);

    // The stream goes on with its data across the change.
    let mut p = Pair::playing(vault());
    p.new_keys("sn", &sentinel());
    p.activate(&["playback"], None);
    p.take_events();
    p.audio(10);
    assert!(is_audio(&p.take_events()[0]));

    // Here a key that is not known has nothing in its place.
    let mut p = Pair::playing(vault());
    p.new_keys("lt", &key(8));
    assert_eq!(p.closed, Some(Why::WrongKey));
    // Something else than the server/activate after it.
    let mut p = Pair::playing(vault());
    p.new_keys("sn", &sentinel());
    p.audio(1);
    assert!(matches!(p.closed, Some(Why::Protocol(_))));
    // Or nothing at all.
    let mut p = Pair::playing(vault());
    p.new_keys("sn", &sentinel());
    p.silence(OPENING_TIMEOUT);
    assert_eq!(p.closed, Some(Why::TooSlow));
}

#[test]
fn the_token_key_does_not_play_where_strangers_may_not() {
    // It was playing as a paired server; with new keys it is one that wants to pair.
    let mut v = vault();
    v.records.push(Record {
        server_id: server().id(),
        psk: key(9),
    });
    let token = v.pairing_psk.clone();
    let mut p = Pair::new(config(false), v).handshake("lt", &key(9)).hello();
    p.activate(&["playback"], Some(&ALL));
    p.wait(2_000_000);
    p.start(&Format::MONO);
    p.new_keys("pr", &token);
    p.take_events();
    p.activate(&["pairing"], None);
    assert_eq!(p.take_events(), [Event::End]);
    assert_eq!(p.last("pair/abort")["reason"], "method_not_supported");
    p.audio(1);
    assert_eq!((p.take_events(), p.closed), (vec![], None));
}

#[test]
fn a_pairing_attempt_does_not_keep_what_the_old_key_gave() {
    // Paired and playing, never approved; then the token's key, with the music declared to go on.
    let mut v = vault();
    v.approved.clear();
    v.records.push(Record {
        server_id: server().id(),
        psk: key(9),
    });
    let token = v.pairing_psk.clone();
    let mut p = Pair::new(config(true), v).handshake("lt", &key(9)).hello();
    p.activate(&["playback"], Some(&ALL));
    p.wait(2_000_000);
    p.start(&Format::MONO);
    assert!(p.session.is_playing() && p.session.holds().unwrap().trusted);
    p.new_keys("pr", &token);
    p.take_events();
    p.activate(&["playback", "pairing"], Some(&ALL[..2]));
    assert_eq!(p.last("pair/abort")["reason"], "method_not_supported");
    // Not trusted any more: silent, and somebody has to say yes.
    assert!(!p.session.holds().unwrap().trusted);
    p.audio(10);
    let events = p.take_events();
    assert_eq!(events[0], Event::End);
    assert!(matches!(events[1], Event::Consent { .. }));
    assert_eq!(events.len(), 2, "{events:?}");
    // And not one to move the delay, with a pairing kept here.
    p.wait(1000);
    let state = p.last("client/state");
    assert_eq!(
        state["player"]["supported_commands"],
        json!(["volume", "mute"])
    );
}

#[test]
fn a_known_server_is_seen_as_such_after_its_handshake() {
    let mut p = Pair::new(config(true), vault());
    let id = server().id();
    // Anybody can write a name in a server/init.
    p.text(&json!({"type":"server/init","payload":{"server_id": id, "version": 1}}).to_string());
    assert!(!p.session.is_known(&p.vault));
    let p = Pair::new(config(true), vault()).handshake("sn", &sentinel());
    assert!(p.session.is_known(&p.vault));
    assert!(!p.session.is_known(&Vault::generate().unwrap()));
}

#[test]
fn one_server_at_a_time() {
    let mut p = Pair::greeted(config(true), vault());
    p.holder = Some(Contender {
        server_id: "other".into(),
        playback: true,
        trusted: true,
    });
    assert_eq!(p.session.holds(), None);
    p.activate(&[], Some(&ALL));
    assert_eq!(p.last("client/goodbye")["reason"], "concurrent_attempt");
    assert_eq!(p.closed, Some(Why::Goodbye(Goodbye::ConcurrentAttempt)));
    assert_eq!(p.take_events(), []);

    let mut p = Pair::greeted(config(true), vault());
    p.holder = Some(Contender {
        server_id: "other".into(),
        playback: true,
        trusted: true,
    });
    p.activate(&["playback"], Some(&ALL));
    assert!(p.session.holds().unwrap().playback);
    assert!(matches!(p.take_events()[0], Event::Admitted { .. }));
    // Later it is this one that is sent away.
    p.on(|s, _| s.goodbye(Goodbye::AnotherServer));
    assert_eq!(p.last("client/goodbye")["reason"], "another_server");
    assert_eq!(p.session.holds(), None);
}

#[test]
fn an_opening_that_does_not_arrive() {
    // At every point of it.
    let mut stages = vec![
        Pair::new(config(true), vault()),
        Pair::new(config(true), vault()).handshake("sn", &sentinel()),
        Pair::greeted(config(true), vault()),
    ];
    // Also one that only asks for a pairing.
    let mut p = Pair::greeted(config(true), vault());
    p.activate(&["pairing"], Some(&[]));
    stages.push(p);
    for (n, mut p) in stages.into_iter().enumerate() {
        p.silence(OPENING_TIMEOUT - 1_000_001);
        assert_eq!(p.closed, None, "{n}");
        p.silence(2_000_000);
        assert_eq!(p.closed, Some(Why::TooSlow), "{n}");
    }
}

#[test]
fn a_server_that_stops_telling_the_time_is_left() {
    let mut p = Pair::playing(vault());
    p.silence(CLOCK_LOST - 2_000_000);
    assert_eq!(p.closed, None);
    p.silence(20_000_000);
    assert_eq!(p.closed, Some(Why::Goodbye(Goodbye::Restart)));
    // Without a stream there is no hurry.
    let mut p = Pair::greeted(config(true), vault());
    p.activate(&[], Some(&ALL));
    p.silence(CLOCK_LOST * 4);
    assert_eq!(p.closed, None);
}

#[test]
fn an_opening_with_something_wrong() {
    let after = |texts: &[&str]| {
        let mut p = Pair::new(config(true), vault());
        for t in texts {
            p.text(t);
        }
        p.closed
    };
    let id = server().id();
    let init = format!(r#"{{"type":"server/init","payload":{{"server_id":"{id}","version":1}}}}"#);
    assert_eq!(after(&[&init]), None);
    let newer = init.replace("\"version\":1", "\"version\":2");
    assert!(matches!(after(&[&newer]), Some(Why::Incompatible(_))));
    let error = r#"{"type":"server/error","payload":{"reason":"unsupported_version"}}"#;
    assert!(matches!(after(&[error]), Some(Why::Incompatible(_))));
    let hs = |d: &str| format!(r#"{{"type":"noise/handshake","payload":{{"data":"{d}"}}}}"#);
    for bad in [
        &["{}"][..],
        &["nothing"],
        &[&init.replace(&id, "short")],
        &[&init.replace("\"version\":1", "\"version\":true")],
        &[&hs("AAAA")],
        &[&init, &init],
        &[&init, &hs("not base64!")],
        &[&" ".repeat(MAX_OPENING + 1)],
    ] {
        assert!(matches!(after(bad), Some(Why::Protocol(_))), "{bad:?}");
    }
    for forged in ["", "AAAA", &"A".repeat(144)] {
        assert_eq!(after(&[&init, &hs(forged)]), Some(Why::Forged));
    }
    // Binary before the keys, text after them.
    let mut p = Pair::new(config(true), vault());
    p.on(|s, c| s.on_binary(vec![0; 40], c));
    assert!(matches!(p.closed, Some(Why::Protocol(_))));
    let mut p = Pair::greeted(config(true), vault());
    p.text(r#"{"type":"server/activate","payload":{"activities":[]}}"#);
    assert!(matches!(p.closed, Some(Why::Protocol(_))));
    // Nothing is said while closing, and nothing is taken after.
    assert!(!p.sent("client/goodbye"));
    p.on(|s, c| {
        s.on_text("{}", c);
        s.on_binary(vec![1; 50], c);
        s.tick(c.now * 100);
        s.set_volume(1, true, c.now);
        s.leave();
        s.approve(&server().id());
        s.goodbye(Goodbye::Shutdown);
    });
    assert_eq!(p.session.next_tick(), None);
}

#[test]
fn messages_out_of_place() {
    let first = |kind: &str, payload: Value| {
        let mut p = Pair::greeted(config(true), vault());
        p.send(kind, payload);
        p.closed
    };
    // Before the first server/activate not even what is unknown is let through.
    assert!(first("server/tomorrow", json!({})).is_some());
    assert!(first("stream/start", json!({})).is_some());
    let mut p = Pair::greeted(config(true), vault());
    p.raw(vec![200, 1]);
    assert!(p.closed.is_some());

    let then = |plain: Vec<u8>| {
        let mut p = Pair::playing(vault());
        p.raw(plain);
        p.closed
    };
    assert_eq!(then(vec![200, 1]), None);
    assert_eq!(then(vec![9, 1, 2, 3]), None);
    assert_eq!(then(b"\0{\"type\":\"x/y\",\"payload\":{}}".to_vec()), None);
    for bad in [&b""[..], b"\0", b"\0{}", b"\0\xff", b"\x04short", b"\x01"] {
        assert!(
            matches!(then(bad.to_vec()), Some(Why::Protocol(_))),
            "{bad:?}"
        );
    }
    let mut p = Pair::playing(vault());
    p.send("server/hello", json!({"name": "again"}));
    assert!(p.closed.is_some());
    // A format nobody offered.
    let mut p = Pair::playing(vault());
    let odd = Format {
        sample_rate: 44_100,
        ..Format::MONO
    };
    p.start(&odd);
    assert!(p.closed.is_some());
    // Something that was not encrypted by the server.
    let mut p = Pair::playing(vault());
    p.on(|s, c| s.on_binary(vec![7; 100], c));
    assert_eq!(p.closed, Some(Why::Forged));
}

#[test]
fn objects_of_roles_that_are_not_active_are_not_even_read() {
    let mut p = Pair::greeted(config(true), vault());
    p.activate(&["playback"], Some(&[]));
    p.take_events();
    p.send("server/state", json!({"metadata": 1, "controller": 2}));
    p.send("server/command", json!({"player": 3, "client": 4}));
    p.send("stream/start", json!({"player": 5}));
    p.raw(vec![kind::AUDIO]);
    // The player's role without the playback has no stream.
    p.activate(&[], Some(&ALL));
    p.send("stream/start", json!({"player": 5}));
    assert_eq!((p.take_events(), p.closed), (vec![], None));
}

#[test]
fn a_role_taken_away_and_given_back() {
    let mut p = Pair::playing(vault());
    p.take_events();
    p.activate(&["playback"], Some(&ALL[1..]));
    assert_eq!(p.take_events(), [Event::End]);
    p.received.clear();
    p.activate(&["playback"], Some(&ALL));
    // The server sends nothing until it has the state again.
    assert_eq!(p.last("client/state")["player"]["volume"], 40);
    p.start(&Format::MONO);
    p.activate(&[], None);
    assert_eq!(p.take_events(), [Event::Start(Format::MONO), Event::End]);
}

/// Good messages with something changed, cut, doubled or put in, from a server that holds the keys:
/// whatever they are, the connection goes on or closes. A hundred, for the time a handshake takes in a
/// debug build; more is a matter of the number.
#[test]
fn damaged_messages_never_do_worse_than_close() {
    let json = |kind: &str, payload: Value| {
        let text = json!({"payload": payload, "type": kind}).to_string();
        [&[kind::JSON], text.as_bytes()].concat()
    };
    let good = [
        json(
            "server/activate",
            json!({"activities": ["playback"], "active_roles": ALL}),
        ),
        json(
            "server/time",
            json!({"client_transmitted": 1, "server_received": 2, "server_transmitted": 3}),
        ),
        json(
            "server/state",
            json!({"metadata": {"timestamp": 1, "title": "Títle", "progress":
                {"track_progress": 1, "track_duration": 2, "playback_speed": 1000}},
                "controller": {"supported_commands": ["next"], "volume": 1, "muted": false}}),
        ),
        json(
            "server/command",
            json!({"player": {"command": "set_output_delay", "output_delay_ms": 120}}),
        ),
        json(
            "stream/start",
            json!({"player": {"codec": "pcm", "channels": 1, "sample_rate": 48000,
                "bit_depth": 16}}),
        ),
        json(
            "stream/clear",
            json!({"from_timestamp": 5, "roles": ["player"]}),
        ),
        json(
            "group/update",
            json!({"playback_state": "playing", "group_name": "G"}),
        ),
        json("noise/handshake", json!({"data": "AAAA"})),
        [&[kind::AUDIO][..], &[0; 12], &[1, 2, 3, 4]].concat(),
        [&[kind::FRAGMENT, 3, kind::JSON][..], b"{}"].concat(),
    ];
    let mut seed = 7u32;
    let mut random = |below: usize| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 8) as usize % below
    };
    let with = [
        &b"-"[..],
        b"9999999999999999999",
        b"1e999",
        b"null",
        b"[[[[",
        b"\"",
        b"\xff",
        b"\\u0000",
    ];
    let mut pair = Pair::playing(vault());
    let (mut closed, mut lived) = (0, 0);
    for _ in 0..100 {
        let mut m = good[random(good.len())].clone();
        for _ in 0..=random(3) {
            let at = random(m.len().max(1)).min(m.len());
            match random(4) {
                0 => m.truncate(at),
                1 if at < m.len() => m[at] = random(256) as u8,
                2 => m.extend_from_within(at..),
                _ => drop(m.splice(at..at, with[random(with.len())].iter().copied())),
            }
        }
        pair.raw(m);
        // Also with times that make no sense in it, the clockwork goes on.
        let now = pair.now + 1000;
        pair.on(|s, _| s.tick(now));
        pair.session.next_tick();
        pair.take_events();
        pair.received.clear();
        if pair.closed.is_some() {
            closed += 1;
            pair = Pair::playing(vault());
        } else {
            lived += 1;
        }
    }
    assert!(closed > 10 && lived > 10, "{closed} closed, {lived} lived");
}
