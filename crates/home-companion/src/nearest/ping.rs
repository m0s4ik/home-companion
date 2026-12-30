// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! `home-companion bus-ping`: how long an event fired on Home Assistant's bus takes to come back
//! here. It is the way a claim between two devices goes (this device to Home Assistant, Home
//! Assistant to a device), so it says whether the bus is quick enough for them to agree before
//! one answers.
//!
//! The events are of a type of their own, that nothing else listens to; Home Assistant lets only
//! an administrator fire them.

use std::io::{Read, Write};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::ha::ws::{Message, WebSocket, random_u64};

/// The event fired: not the one the devices agree with, so no device takes a ping for a claim.
pub const EVENT: &str = "home_companion_ping";

/// 95 of 100 events must be back within this for the bus to carry the claims: the wake check
/// they run beside takes longer.
pub const TARGET: Duration = Duration::from_millis(150);

/// The times of a run.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Times {
    /// Milliseconds, in the order fired.
    pub ms: Vec<f64>,
    /// Fired and not back in time.
    pub lost: usize,
}

impl Times {
    /// Within how many milliseconds `percent` of the events were back; a lost one counts as
    /// never (None: that many were not).
    pub fn within(&self, percent: usize) -> Option<f64> {
        let mut ms = self.ms.clone();
        ms.sort_by(f64::total_cmp);
        let rank = ((ms.len() + self.lost) * percent).div_ceil(100).max(1);
        ms.get(rank - 1).copied()
    }

    /// Quick enough for the claims ([`TARGET`]).
    pub fn good(&self) -> bool {
        self.within(95)
            .is_some_and(|ms| ms < TARGET.as_secs_f64() * 1000.0)
    }
}

/// Fires `count` events, one every `every`, and waits at most `timeout` for each to come back.
/// `ws` is logged in, with a read timeout well under `timeout`.
pub fn run<S: Read + Write>(
    ws: &mut WebSocket<S>,
    count: u32,
    every: Duration,
    timeout: Duration,
    mut each: impl FnMut(u32, Option<f64>),
) -> Result<Times, String> {
    let from = format!("{:016x}", random_u64());
    let (subscribe, first) = (1u64, 2u64);
    send(
        ws,
        &json!({"id": subscribe, "type": "subscribe_events", "event_type": EVENT}),
    )?;
    let ready = wait(ws, Instant::now() + Duration::from_secs(10), |v| {
        (v["type"] == "result" && v["id"] == subscribe).then(|| accepted(v))
    })?;
    ready.ok_or("no answer to the subscription")??;

    let mut out = Times::default();
    for n in 0..count {
        let id = first + n as u64;
        let sent = Instant::now();
        // As long as a claim is.
        let data = json!({"v": 1, "kind": "ping", "from": from, "round": format!("{n:04x}"),
            "word": "okay_alfred", "score": 312, "bonus": 0, "age_ms": 0, "flags": 0});
        send(
            ws,
            &json!({"id": id, "type": "fire_event", "event_type": EVENT, "event_data": data}),
        )?;
        let back = wait(ws, sent + timeout, |v| {
            if v["type"] == "result" && v["id"] == id && v["success"] != true {
                return Some(accepted(v));
            }
            (v["event"]["event_type"] == EVENT && v["event"]["data"] == data).then_some(Ok(()))
        })?;
        let ms = match back {
            Some(r) => {
                r?;
                Some(sent.elapsed().as_secs_f64() * 1000.0)
            }
            None => None,
        };
        match ms {
            Some(ms) => out.ms.push(ms),
            None => out.lost += 1,
        }
        each(n, ms);
        if n + 1 < count {
            // The radio of the device goes to sleep between two calls: so it does here.
            std::thread::sleep(every.saturating_sub(sent.elapsed()));
        }
    }
    Ok(out)
}

fn send<S: Read + Write>(ws: &mut WebSocket<S>, v: &Value) -> Result<(), String> {
    ws.send_text(&v.to_string()).map_err(|e| e.to_string())
}

/// Home Assistant's `result`: done, or why not.
fn accepted(v: &Value) -> Result<(), String> {
    if v["success"] == true {
        return Ok(());
    }
    let e = &v["error"];
    Err(format!(
        "refused by Home Assistant ({}): the linked user must be an administrator",
        e["message"].as_str().unwrap_or("no reason given")
    ))
}

/// The first message `f` takes, or None at `until`.
fn wait<S: Read + Write, T>(
    ws: &mut WebSocket<S>,
    until: Instant,
    mut f: impl FnMut(&Value) -> Option<T>,
) -> Result<Option<T>, String> {
    while Instant::now() < until {
        match ws.read().map_err(|e| e.to_string())? {
            Some(Message::Text(t)) => {
                let v: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
                if let Some(out) = f(&v) {
                    return Ok(Some(out));
                }
            }
            Some(Message::Close) => return Err("Home Assistant closed the connection".into()),
            None => {}
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ha::ws::{decode_frame, encode_frame};
    use std::net::{TcpListener, TcpStream};

    /// Home Assistant's side: accepts the subscription (or not), then gives every event back
    /// after its result, but those `lose` names.
    fn fake(l: TcpListener, admin: bool, lose: &'static [u64]) {
        let (mut s, _) = l.accept().unwrap();
        s.set_nodelay(true).unwrap();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = s.read(&mut chunk).unwrap();
            buf.extend_from_slice(&chunk[..n]);
        }
        buf.clear();
        s.write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n")
            .unwrap();
        let put = |s: &mut TcpStream, v: Value| {
            s.write_all(&encode_frame(1, v.to_string().as_bytes(), [0; 4]))
                .unwrap();
        };
        put(&mut s, json!({"type": "auth_required"}));
        let mut next = move |s: &mut TcpStream| -> Option<Value> {
            loop {
                if let Some(f) = decode_frame(&buf).unwrap() {
                    buf.drain(..f.used);
                    return serde_json::from_slice(&f.payload).ok();
                }
                match s.read(&mut chunk) {
                    Ok(n) if n > 0 => buf.extend_from_slice(&chunk[..n]),
                    _ => return None,
                }
            }
        };
        let auth = next(&mut s).unwrap();
        assert_eq!(auth["access_token"], "a-token");
        put(&mut s, json!({"type": "auth_ok"}));
        let mut n = 0;
        while let Some(m) = next(&mut s) {
            let refused = json!({"message": "Unauthorized"});
            put(
                &mut s,
                json!({"id": m["id"], "type": "result", "success": admin, "error": refused}),
            );
            if m["type"] == "fire_event" {
                if !lose.contains(&n) {
                    // Another device's ping first: not ours.
                    let event = |data: &Value| {
                        json!({"id": 1, "type": "event", "event":
                        {"event_type": m["event_type"], "data": data}})
                    };
                    put(&mut s, event(&json!({"from": "someone else"})));
                    put(&mut s, event(&m["event_data"]));
                }
                n += 1;
            }
        }
    }

    fn ping(admin: bool, lose: &'static [u64], count: u32) -> Result<Times, String> {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let h = std::thread::spawn(move || fake(l, admin, lose));
        let mut ws = WebSocket::connect("127.0.0.1", port, "/", Duration::from_secs(5)).unwrap();
        ws.log_in("a-token", Duration::from_secs(5)).unwrap();
        ws.set_read_timeout(Duration::from_millis(20)).unwrap();
        let r = run(
            &mut ws,
            count,
            Duration::from_millis(1),
            Duration::from_millis(300),
            |_, _| {},
        );
        drop(ws);
        h.join().unwrap();
        r
    }

    #[test]
    fn every_event_is_timed_and_a_lost_one_counted() {
        let t = ping(true, &[1], 4).unwrap();
        assert_eq!((t.ms.len(), t.lost), (3, 1));
        assert!(t.ms.iter().all(|&ms| (0.0..300.0).contains(&ms)), "{t:?}");
    }

    #[test]
    fn a_user_who_may_not_fire_events_is_told_so() {
        let e = ping(false, &[], 1).unwrap_err();
        assert!(e.contains("administrator"), "{e}");
    }

    #[test]
    fn the_95th_percentile_counts_the_lost_ones() {
        let t = |n: usize, lost: usize| Times {
            ms: (1..=n).map(|i| i as f64).collect(),
            lost,
        };
        assert_eq!(t(100, 0).within(95), Some(95.0));
        assert_eq!(t(100, 0).within(50), Some(50.0));
        assert!(t(100, 0).good());
        assert_eq!(t(95, 5).within(95), Some(95.0));
        assert_eq!(t(94, 6).within(95), None);
        assert!(!t(94, 6).good());
        assert!(!t(200, 0).good(), "95 % within 190 ms is too slow");
        assert_eq!(t(0, 0).within(95), None);
    }
}
