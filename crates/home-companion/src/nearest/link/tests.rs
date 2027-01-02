// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The link against a fake Home Assistant on this machine.

use super::*;
use crate::ha::ws::{decode_frame, encode_frame};
use crate::nearest::Nearest;
use std::net::TcpListener;
use std::sync::mpsc::Receiver;

const WAIT: Duration = Duration::from_secs(5);

/// Home Assistant's end of one connection.
struct Server {
    tcp: TcpStream,
    buf: Vec<u8>,
}

impl Server {
    /// Takes a connection up to the subscription, and answers this one with `admin`.
    fn accept(l: &TcpListener, admin: bool) -> Server {
        let (tcp, _) = l.accept().unwrap();
        tcp.set_nodelay(true).unwrap();
        tcp.set_read_timeout(Some(WAIT)).unwrap();
        let mut s = Server {
            tcp,
            buf: Vec::new(),
        };
        while !s.buf.ends_with(b"\r\n\r\n") {
            s.more();
        }
        s.buf.clear();
        s.tcp
            .write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n")
            .unwrap();
        s.put(json!({"type": "auth_required"}));
        assert_eq!(s.next()["access_token"], "a-token");
        s.put(json!({"type": "auth_ok"}));
        let sub = s.next();
        assert_eq!(sub["type"], "subscribe_events");
        assert_eq!(sub["event_type"], EVENT);
        s.put(json!({"id": sub["id"], "type": "result", "success": admin}));
        s
    }

    fn more(&mut self) {
        let mut chunk = [0u8; 4096];
        let n = self.tcp.read(&mut chunk).unwrap();
        assert!(n > 0, "closed");
        self.buf.extend_from_slice(&chunk[..n]);
    }

    fn put(&mut self, v: Value) {
        let frame = encode_frame(1, v.to_string().as_bytes(), [0; 4]);
        self.tcp.write_all(&frame).unwrap();
    }

    fn next(&mut self) -> Value {
        loop {
            if let Some(f) = decode_frame(&self.buf).unwrap() {
                self.buf.drain(..f.used);
                return serde_json::from_slice(&f.payload).unwrap();
            }
            self.more();
        }
    }
}

fn start(l: &TcpListener) -> (HaWay, Receiver<Event>) {
    let (tx, rx) = channel();
    let way = HaWay::start_with(
        &format!("http://{}", l.local_addr().unwrap()),
        || Ok("a-token".into()),
        move |e, _| {
            let _ = tx.send(e);
        },
        Duration::from_millis(20),
    );
    (way.unwrap(), rx)
}

fn a_message(from: u64) -> Msg {
    let mut d = Nearest::new(from, "okay_alfred");
    let now = Instant::now();
    d.step(now, super::super::In::Link(true), &mut Vec::new());
    d.introduce(now, false).unwrap()
}

#[test]
fn messages_go_and_come_also_after_a_connection_lost() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let (way, rx) = start(&l);
    let (mine, theirs) = (a_message(1), a_message(2));
    for _ in 0..2 {
        // Before the connection: dropped, not kept for later.
        way.send(theirs.clone());
        // Also by a writer that was busy until now.
        std::thread::sleep(TOO_LATE);
        let mut s = Server::accept(&l, true);
        assert_eq!(rx.recv_timeout(WAIT), Ok(Event::Up));
        for id in 2..4 {
            way.send(mine.clone());
            let m = s.next();
            assert_eq!((&m["id"], &m["type"]), (&id.into(), &"fire_event".into()));
            assert_eq!(m["event_type"], EVENT);
            assert_eq!(m["event_data"], mine.to_json());
            s.put(json!({"id": id, "type": "result", "success": true}));
        }
        // What is not a device's message is nothing; the server's ping is answered.
        let event = |data: Value| {
            json!({"id": 1, "type": "event", "event":
                {"event_type": EVENT, "data": data}})
        };
        s.put(event(json!({"from": "someone else"})));
        s.put(event(theirs.to_json()));
        assert_eq!(rx.recv_timeout(WAIT), Ok(Event::Msg(theirs.clone())));
        drop(s);
        assert_eq!(rx.recv_timeout(WAIT), Ok(Event::Down));
    }
}

#[test]
fn a_user_who_may_not_follow_events_gets_no_link() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let (way, rx) = start(&l);
    let _s = Server::accept(&l, false);
    // It tries again.
    let _t = Server::accept(&l, false);
    assert!(rx.try_recv().is_err(), "never up");
    drop(way);
}

/// Nobody connects without an address, and what is said of a failure has no token in it.
#[test]
fn a_failure_does_not_say_the_token() {
    assert!(HaWay::start("", || Ok("a-token".into()), |_, _| {}).is_err());
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let ep = endpoint(&format!("http://{}", l.local_addr().unwrap())).unwrap();
    let h = std::thread::spawn(move || {
        let (mut tcp, _) = l.accept().unwrap();
        let mut b = [0u8; 4096];
        let _ = tcp.read(&mut b).unwrap();
        tcp.write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n")
            .unwrap();
        for v in [
            json!({"type": "auth_required"}),
            json!({"type": "auth_invalid", "message": "no"}),
        ] {
            let _ = tcp.write_all(&encode_frame(1, v.to_string().as_bytes(), [0; 4]));
        }
        let _ = tcp.read(&mut b);
    });
    let stop = AtomicBool::new(false);
    let e = session(&ep, "a-token", &|_, _| {}, &Desk::default(), &stop).unwrap_err();
    let Lost::Failed(e) = e else {
        panic!("{e:?}");
    };
    assert!(!e.contains("a-token"), "{e}");
    h.join().unwrap();
}

#[test]
fn a_refusal_is_said_once_and_a_failure_when_it_changes() {
    let failed = |t: &str| Lost::Failed(t.into());
    let mut told = Told::default();
    let said = [
        (Lost::Refused, true),
        (Lost::Refused, false),
        (failed("away"), true),
        (failed("away"), false),
        (Lost::Refused, false),
        (failed("away"), true),
    ];
    for (why, news) in said {
        assert_eq!(told.news(&why), news, "{why:?}");
    }
}
