// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The fake Music Assistant and the player over a real socket, on this machine only.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use sendspin::admit::{MAX_CONNECTIONS, Room, make_room};
use sendspin::conn::{Conn, Ended};
use sendspin::fake_server::{Caller, FakeMa, ROLES, sine};
use sendspin::keys::{Secret, sentinel};
use sendspin::msg::{Format, Goodbye, Hello, Remote};
use sendspin::noise::Wire;
use sendspin::session::{Config, Context, Event, Session, Why};
use sendspin::store::{Approved, Record, Vault};
use sendspin::ws::Op;

type Ask = Box<dyn FnOnce(&mut Session) + Send>;

/// A player on a thread, as small as one can be: it accepts, reads, writes, sends the loser away.
struct Player {
    address: SocketAddr,
    /// What happened, with the number of the connection and when (microseconds of its clock).
    events: Receiver<(usize, Happened)>,
    ask: Sender<Ask>,
}

#[derive(Debug)]
enum Happened {
    Event(Event),
    Ended(Ended),
}

fn config() -> Config {
    Config {
        wire: Wire::default(),
        hello: Hello {
            name: "Player".into(),
            product: "Test".into(),
            manufacturer: "Test".into(),
            version: "1".into(),
            formats: vec![Format::MONO, Format::STEREO],
            buffer_capacity: 512 * 1024,
            unpaired: true,
        },
        lead_ms: 300,
        min_buffer_ms: 300,
    }
}

struct Open {
    number: usize,
    socket: TcpStream,
    conn: Conn,
}

impl Player {
    fn start(vault: Vault) -> Player {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let (tell, events) = channel();
        let (ask, asked) = channel::<Ask>();
        thread::spawn(move || {
            let epoch = Instant::now();
            let now = || epoch.elapsed().as_micros() as i64 + 1;
            let mut open: Vec<Open> = Vec::new();
            let mut number = 0;
            loop {
                if let Ok((socket, _)) = listener.accept() {
                    let seats: Vec<_> = open.iter().map(|o| o.conn.seat(&vault)).collect();
                    let room = make_room(&seats);
                    if let Room::Close(i) = room {
                        open.remove(i);
                    }
                    if room != Room::None {
                        socket.set_nonblocking(true).unwrap();
                        let conn = Conn::new(config(), 40, false, now());
                        open.push(Open {
                            number,
                            socket,
                            conn,
                        });
                    }
                    number += 1;
                }
                while let Ok(ask) = asked.try_recv() {
                    let holder = open
                        .iter_mut()
                        .find(|o| o.conn.session().is_some_and(|s| s.holds().is_some()));
                    if let Some(o) = holder {
                        o.conn.with(ask);
                    }
                }
                for i in 0..open.len() {
                    let holders = open.iter().enumerate().filter(|(n, _)| *n != i);
                    let holder = holders
                        .filter_map(|(_, o)| o.conn.session()?.holds())
                        .next();
                    let o = &mut open[i];
                    let mut b = [0; 2048];
                    match o.socket.read(&mut b) {
                        Ok(0) => o.conn.on_closed(),
                        Ok(n) => {
                            let context = Context {
                                now: now(),
                                vault: &vault,
                                holder: holder.as_ref(),
                            };
                            o.conn.on_bytes(&b[..n], &context);
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                        Err(_) => o.conn.on_closed(),
                    }
                    if o.conn.next_tick().is_some_and(|t| t <= now()) {
                        o.conn.tick(now());
                    }
                    let mut admitted = false;
                    for e in o.conn.take_events() {
                        admitted |= matches!(e, Event::Admitted { .. });
                        if tell.send((o.number, Happened::Event(e))).is_err() {
                            return;
                        }
                    }
                    if admitted {
                        for (n, other) in open.iter_mut().enumerate() {
                            if n != i {
                                other.conn.with(|s| {
                                    if s.holds().is_some() {
                                        s.goodbye(Goodbye::AnotherServer);
                                    }
                                });
                            }
                        }
                    }
                }
                open.retain_mut(|o| {
                    match o.socket.write(o.conn.pending()) {
                        Ok(n) => o.conn.written(n),
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                        Err(_) => o.conn.on_closed(),
                    }
                    let end = o.conn.ended().filter(|_| o.conn.pending().is_empty());
                    if let Some(end) = end {
                        // The other end may be gone with the test.
                        let _ = tell.send((o.number, Happened::Ended(end)));
                    }
                    end.is_none()
                });
                thread::sleep(Duration::from_micros(200));
            }
        });
        Player {
            address,
            events,
            ask,
        }
    }

    /// The next thing on this connection; what happens on the others is let go.
    fn next(&self, connection: usize) -> Happened {
        loop {
            let (n, h) = self
                .events
                .recv_timeout(Duration::from_secs(10))
                .expect("something should happen");
            if n == connection {
                return h;
            }
        }
    }

    fn event(&self, connection: usize) -> Event {
        match self.next(connection) {
            Happened::Event(e) => e,
            other => panic!("{other:?}"),
        }
    }

    /// The end of a connection, whatever comes before.
    fn end(&self, connection: usize) -> Ended {
        loop {
            if let Happened::Ended(e) = self.next(connection) {
                return e;
            }
        }
    }

    fn ask(&self, f: impl FnOnce(&mut Session) + Send + 'static) {
        self.ask.send(Box::new(f)).unwrap();
    }
}

/// A player that says yes to these.
fn approving(callers: &[&Caller]) -> Vault {
    let mut v = Vault::generate().unwrap();
    let approved = callers.iter().map(|c| Approved {
        server_id: c.identity.id(),
        name: c.name.clone(),
    });
    v.approved = approved.collect();
    v
}

/// Called and playing, with the player's first events taken.
fn playing(player: &Player, caller: &Caller, connection: usize) -> FakeMa {
    let mut ma = FakeMa::call(player.address, caller.clone()).unwrap();
    ma.activate(&["playback"], Some(&ROLES)).unwrap();
    ma.group(true).unwrap();
    assert!(matches!(player.event(connection), Event::Admitted { .. }));
    assert!(matches!(player.event(connection), Event::LastServer(_)));
    assert!(matches!(player.event(connection), Event::Group(_)));
    ma.expect("client/state").unwrap();
    ma
}

#[test]
fn a_note_arrives_whole_and_in_time() {
    let caller = Caller::named("one");
    let player = Player::start(approving(&[&caller]));
    let mut ma = playing(&player, &caller, 0);
    assert_eq!(ma.hello["name"], "Player");
    ma.start_stream(&Format::STEREO).unwrap();
    assert_eq!(player.event(0), Event::Start(Format::STEREO));

    let start = ma.now() + 300_000;
    let mut first = None;
    for n in 0..20u64 {
        let sent = sine(&Format::STEREO, 440.0, n * 1200, 1200);
        ma.audio(start + n as i64 * 25_000, &sent).unwrap();
        let Event::Audio { at, pcm } = player.event(0) else {
            panic!("no audio");
        };
        assert_eq!(pcm, sent);
        assert_eq!(at.server_us, start + n as i64 * 25_000);
        // The clocks are two, but of the same machine: the distances are the same.
        let first = *first.get_or_insert(at.local_us);
        let off = at.local_us - first - n as i64 * 25_000;
        assert!(off.abs() < 1000, "{off}");
        ma.idle(Duration::from_millis(2)).unwrap();
    }

    // The commands, both ways.
    ma.volume(33).unwrap();
    assert_eq!(player.event(0), Event::Volume(33));
    let state = ma.expect("client/state").unwrap();
    assert_eq!(state["player"]["volume"], 33);
    ma.controls(&["next"]).unwrap();
    assert!(matches!(player.event(0), Event::Controls(c) if c.next));
    player.ask(|s| assert!(s.remote(Remote::Next)));
    let command = ma.expect("client/command").unwrap();
    assert_eq!(command["controller"]["command"], "next");
    let now = ma.now();
    ma.title(now, "Title", "Artist").unwrap();
    assert!(matches!(player.event(0), Event::Track(t) if t.title.as_deref() == Some("Title")));

    let from = ma.now() + 100_000;
    ma.clear_stream(Some(from)).unwrap();
    assert!(matches!(player.event(0), Event::Clear(Some(m)) if m.server_us == from));
    ma.clear_stream(None).unwrap();
    assert_eq!(player.event(0), Event::Clear(None));
    ma.end_stream().unwrap();
    assert_eq!(player.event(0), Event::End);
}

#[test]
fn a_server_that_falls_ends_its_music_and_may_come_back() {
    let caller = Caller::named("one");
    let player = Player::start(approving(&[&caller]));
    let mut ma = playing(&player, &caller, 0);
    ma.start_stream(&Format::MONO).unwrap();
    assert_eq!(player.event(0), Event::Start(Format::MONO));
    drop(ma);
    assert_eq!(player.event(0), Event::End);
    assert_eq!(player.end(0), Ended::Peer);
    // It starts again, and calls also while its old connection is still open.
    let _old = playing(&player, &caller, 1);
    let _new = playing(&player, &caller, 2);
}

#[test]
fn two_servers_and_one_player() {
    let (one, two) = (Caller::named("one"), Caller::named("two"));
    let player = Player::start(approving(&[&one, &two]));
    let mut first = playing(&player, &one, 0);
    // The second is only there: it waits its turn.
    let mut idle = FakeMa::call(player.address, two.clone()).unwrap();
    idle.activate(&[], Some(&ROLES)).unwrap();
    let bye = idle.expect("client/goodbye").unwrap();
    assert_eq!(bye["reason"], "concurrent_attempt");
    // It plays: the first is sent away.
    let _second = playing(&player, &two, 2);
    let bye = first.expect("client/goodbye").unwrap();
    assert_eq!(bye["reason"], "another_server");
    assert!(first.idle(Duration::from_secs(5)).is_err());
}

#[test]
fn new_keys_in_the_middle_of_a_note() {
    let caller = Caller::named("one");
    let psk = Secret::new([7; 32]);
    let mut vault = approving(&[&caller]);
    vault.records.push(Record {
        server_id: caller.identity.id(),
        psk: psk.clone(),
    });
    let player = Player::start(vault);
    let mut ma = playing(&player, &caller, 0);
    ma.start_stream(&Format::MONO).unwrap();
    player.event(0);
    for (psk, category) in [(psk, "lt"), (sentinel(), "sn")] {
        ma.change_keys(psk, category).unwrap();
        ma.activate(&["playback"], None).unwrap();
        let at = ma.now() + 300_000;
        ma.audio(at, &[1, 2]).unwrap();
        assert!(matches!(player.event(0), Event::Audio { .. }));
    }
    // To a pairing that is not there.
    assert!(ma.change_keys(Secret::new([8; 32]), "lt").is_err());
    assert_eq!(player.event(0), Event::End);
    assert_eq!(player.end(0), Ended::Session(Why::WrongKey));
}

#[test]
fn a_pairing_is_used_and_a_lost_one_is_noticed() {
    let mut caller = Caller::named("one");
    let mut vault = Vault::generate().unwrap();
    let psk = Secret::new([7; 32]);
    vault.records.push(Record {
        server_id: caller.identity.id(),
        psk: psk.clone(),
    });
    let player = Player::start(vault);
    for (n, key, paired) in [(0, psk, true), (1, Secret::new([8; 32]), false)] {
        caller.psk = (key, "lt");
        let mut ma = FakeMa::call(player.address, caller.clone()).unwrap();
        ma.activate(&[], Some(&ROLES)).unwrap();
        let Event::Admitted {
            paired: p,
            lost_pairing,
            ..
        } = player.event(n)
        else {
            panic!("not admitted");
        };
        assert_eq!((p, lost_pairing), (paired, !paired));
    }
}

#[test]
fn a_long_message_comes_in_pieces() {
    let caller = Caller::named("one");
    let player = Player::start(approving(&[&caller]));
    let mut ma = playing(&player, &caller, 0);
    // A cover, which this player does not take: let go, and the connection stays.
    ma.plain(&vec![8; 200_000]).unwrap();
    ma.volume(12).unwrap();
    assert_eq!(player.event(0), Event::Volume(12));
    // A JSON message as long is nobody's. The player may hang up before the last piece is written.
    let _ = ma.plain(&vec![0; 200_000]);
    assert!(matches!(
        player.end(0),
        Ended::Session(Why::Protocol("a message too long"))
    ));
}

#[test]
fn who_talks_nonsense_does_not_disturb_the_music() {
    let caller = Caller::named("one");
    let player = Player::start(approving(&[&caller]));
    let mut ma = playing(&player, &caller, 0);
    // A browser, a scanner, somebody who stays silent.
    let mut browser = TcpStream::connect(player.address).unwrap();
    browser
        .write_all(b"GET /sendspin HTTP/1.1\r\nOrigin: http://ha.example\r\n\r\n")
        .unwrap();
    let mut answer = String::new();
    browser.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 403 "), "{answer}");
    let mut scanner = TcpStream::connect(player.address).unwrap();
    scanner
        .write_all(&[0x16, 3, 1, 0, 0xff, 13, 10, 13, 10])
        .unwrap();
    assert!(matches!(player.end(2), Ended::Refused(_)));
    let _silent = TcpStream::connect(player.address).unwrap();
    // A server that breaks its frames, one that breaks its messages.
    let mut broken = FakeMa::call(player.address, Caller::named("two")).unwrap();
    broken.frame(Op::Binary, &[1; 60]).unwrap();
    assert_eq!(player.end(4), Ended::Session(Why::Forged));
    let mut broken = FakeMa::call(player.address, Caller::named("two")).unwrap();
    broken.frame(Op::Text, b"{}").unwrap();
    assert!(matches!(player.end(5), Ended::Session(Why::Protocol(_))));

    ma.volume(12).unwrap();
    assert_eq!(player.event(0), Event::Volume(12));
}

#[test]
fn silent_connections_do_not_keep_a_server_out() {
    let caller = Caller::named("one");
    let player = Player::start(approving(&[&caller]));
    let silent: Vec<_> = (0..MAX_CONNECTIONS + 2)
        .map(|_| TcpStream::connect(player.address).unwrap())
        .collect();
    let mut ma = playing(&player, &caller, silent.len());
    // Nor do they send away one that is here.
    let _more: Vec<_> = (0..MAX_CONNECTIONS + 2)
        .map(|_| TcpStream::connect(player.address).unwrap())
        .collect();
    ma.volume(12).unwrap();
    assert_eq!(player.event(silent.len()), Event::Volume(12));
}
