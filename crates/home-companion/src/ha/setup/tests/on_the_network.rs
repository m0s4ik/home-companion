// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The setup's thread against the fake Home Assistant on a real socket.

use super::*;

/// The fake on this machine's network. The body it knows is at 192.0.2.7: the addresses are
/// changed on the way, both ways.
fn on_the_network(ha: Arc<Mutex<FakeHa>>) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in l.incoming() {
            let ha = ha.clone();
            std::thread::spawn(move || serve(s.unwrap(), &ha));
        }
    });
    url
}

fn serve(mut s: std::net::TcpStream, ha: &Mutex<FakeHa>) -> Option<()> {
    use std::io::{Read, Write};
    fn more(s: &mut std::net::TcpStream, buf: &mut Vec<u8>) -> Option<()> {
        let mut c = [0u8; 4096];
        let n = s.read(&mut c).ok().filter(|n| *n > 0)?;
        buf.extend_from_slice(&c[..n]);
        Some(())
    }
    fn send(s: &mut std::net::TcpStream, v: &Value) -> Option<()> {
        let text = v.to_string().replace("192.0.2.7", "127.0.0.1");
        let mut f = vec![0x81u8, 127];
        f.extend_from_slice(&(text.len() as u64).to_be_bytes());
        f.extend_from_slice(text.as_bytes());
        s.write_all(&f).ok()
    }
    let there = |b: &[u8]| -> Value {
        let text = String::from_utf8_lossy(b).replace("127.0.0.1", "192.0.2.7");
        serde_json::from_str(&text).unwrap_or(Value::Null)
    };
    let mut buf = Vec::new();
    let end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        more(&mut s, &mut buf)?;
    };
    let head = String::from_utf8_lossy(&buf[..end]).to_string();
    buf.drain(..end);
    let mut first = head.split(' ');
    let (method, path) = (first.next()?, first.next()?);
    if path == "/api/websocket" {
        s.write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n")
            .ok()?;
        send(&mut s, &json!({"type": "auth_required"}))?;
        let mut known = false;
        loop {
            let Some(f) = crate::ha::ws::decode_frame(&buf).ok()? else {
                more(&mut s, &mut buf)?;
                continue;
            };
            buf.drain(..f.used);
            if f.opcode != 1 {
                continue;
            }
            let v = there(&f.payload);
            if !std::mem::replace(&mut known, true) {
                send(&mut s, &json!({"type": "auth_ok"}))?;
                continue;
            }
            let id = v["id"].clone();
            let r = ha.lock().unwrap().ws(v);
            let mut out = json!({"id": id, "type": "result", "success": r.is_ok()});
            match r {
                Ok(r) => out["result"] = r,
                Err(e) => out["error"] = json!({"code": "failed", "message": e}),
            }
            send(&mut s, &out)?;
        }
    }
    let long = head
        .lines()
        .find_map(|l| l.strip_prefix("Content-Length: "));
    let long: usize = long.map_or(0, |n| n.trim().parse().unwrap());
    while buf.len() < long {
        more(&mut s, &mut buf)?;
    }
    let body = (long > 0).then(|| there(&buf));
    let (status, v) = match ha.lock().unwrap().rest(method, path, body) {
        Ok(r) => r,
        Err(e) => (400, json!({"message": e})),
    };
    let text = v.to_string().replace("192.0.2.7", "127.0.0.1");
    let head = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n",
        text.len()
    );
    s.write_all(format!("{head}{text}").as_bytes()).ok()
}

/// With a long-lived token (not linked).
fn config_on(url: &str, file: &Path, presence: &Presence) -> SetupConfig {
    let dir = file.parent().unwrap();
    std::fs::write(dir.join("token"), "test-token").unwrap();
    SetupConfig {
        url: url.into(),
        auth: Arc::new(Auth::new(url, &dir.join("token"), dir)),
        state_file: file.into(),
        name: "Alfred".into(),
        wyoming_port: 10700,
        mcp_port: 10701,
        prompt: "Sei Alfred.".into(),
        voices: Vec::new(),
        language: "it".into(),
        brain,
        learned: None,
        presence: presence.clone(),
        settings: crate::settings::Settings::in_dir(dir),
    }
}

/// The thread as the body starts it.
fn thread_on(url: &str, file: &Path, presence: &Presence) -> Setup {
    spawn(config_on(url, file, presence), || false).unwrap()
}

/// Set up at this machine's address and sealed, and on the network.
fn sealed_on_the_network(name: &str) -> (Arc<Mutex<FakeHa>>, String, PathBuf, String) {
    let (ha, _, file, ai) = with_ai(name);
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("192.0.2.7", "127.0.0.1")).unwrap();
    let ha = Arc::new(Mutex::new(ha));
    let url = on_the_network(ha.clone());
    (ha, url, file, ai)
}

const LONG: Duration = Duration::from_secs(30);

/// A real check and a real repair by the thread: the outcome to who asked, to the core, to
/// the file, and the reason to the screen.
#[test]
fn the_threads_outcome_reaches_the_core_and_the_screen() {
    let (ha, url, file, ai) = sealed_on_the_network("seal-net");
    std::fs::write(file.with_file_name(crate::room_lock::FILE), "{}").unwrap();
    let own = format!("mcp-{}", State::load(&file).mcp_entry);
    let presence = Presence::default();
    presence.set(true);
    let setup = thread_on(&url, &file, &presence);

    let seal = setup.check_seal().recv_timeout(LONG).unwrap();
    assert_eq!(seal.gaps(), []);
    assert!(presence.sealed());

    set_tools(&mut ha.lock().unwrap(), &ai, json!(["assist", own]));
    let _ = setup.rx.try_iter().count();
    let seal = setup.check_seal().recv_timeout(LONG).unwrap();
    assert_eq!(seal.gaps(), [Gap::OtherTools]);
    assert!(!presence.sealed());
    assert_eq!(State::load(&file).seal, seal);
    let told: Vec<_> = setup.rx.try_iter().collect();
    assert!(told.contains(&SetupEvent::Attention(true)), "{told:?}");
    assert!(
        told.iter().any(|e| matches!(e, SetupEvent::Rows(rows)
                if level(rows, "agent") == (Level::Bad, "ha_agent_more_tools".into()))),
        "{told:?}"
    );

    let seal = setup.repair_seal().recv_timeout(LONG).unwrap();
    assert_eq!(seal.gaps(), []);
    assert!(presence.sealed());
    let tools = ha.lock().unwrap().subs[&ai][0]["data"]["llm_hass_api"].clone();
    assert_eq!(tools, json!([own]));
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn the_check_of_the_day_whatever_the_date_did() {
    let t = Instant::now();
    let at = |s: u64| t + Duration::from_secs(s);
    const DAY: u64 = ByItself::DAY;
    let wall = 1_700_000_000;
    let mut b = ByItself::new(t);
    assert!(!b.is_due(0, at(59), wall));
    assert!(b.is_due(wall, at(60), wall), "at every start");
    b.first_done = true;
    // The last one was another process's.
    assert!(!b.is_due(wall - 10, at(61), wall));
    assert!(b.is_due(wall - DAY, at(61), wall));
    assert!(
        b.is_due(wall + 90 * DAY, at(61), wall),
        "the clock was ahead"
    );
    // This one's: the date went back, or did not move, or the device slept.
    b.last = Some((at(60), wall + 90 * DAY));
    assert!(!b.is_due(0, at(70), wall));
    assert!(!b.is_due(0, at(59 + DAY), wall));
    assert!(b.is_due(0, at(60 + DAY), wall));
    assert!(b.is_due(0, at(70), wall + 91 * DAY));
}

/// With a long-lived token, "sealed" is not for ever: checked at start and every day, with
/// the mode on; with it off nothing is asked of Home Assistant, as always.
#[test]
fn with_a_long_lived_token_the_voice_is_checked_every_day() {
    let (ha, url, file, ai) = sealed_on_the_network("seal-token");
    let presence = Presence::default();
    presence.set(true);
    let cfg = config_on(&url, &file, &presence);
    assert!(cfg.auth.has_token() && !cfg.auth.is_linked());
    let own = format!("mcp-{}", State::load(&file).mcp_entry);
    let (ev, told) = channel();
    // Both clocks read once: a second that ended in between would make the day's check early.
    let (t, wall) = (Instant::now(), auth::now_secs());
    let mut unsaved = Unsaved::default();
    let mut by_itself = ByItself::new(t);
    let mut turn = |s: u64| {
        let mut st = State::load(&file);
        unsaved.put_over(&mut st, &file);
        let now = (t + Duration::from_secs(s), wall + s);
        by_itself.turn(&cfg, &mut st, &mut unsaved, &ev, now);
        (State::load(&file).seal, told.try_iter().count() > 0)
    };
    let sealed = Seal::of(vec![]);
    let spoiled = Seal::of(vec![Gap::OtherTools]);

    set_tools(&mut ha.lock().unwrap(), &ai, json!(["assist", own]));
    assert_eq!(turn(61), (sealed.clone(), false), "the mode is off");
    std::fs::write(file.with_file_name(crate::room_lock::FILE), "{}").unwrap();
    assert_eq!(turn(62), (spoiled.clone(), true));
    assert!(!presence.sealed());

    // Put right: seen by the check after a while. Then only once a day.
    set_tools(&mut ha.lock().unwrap(), &ai, json!([own]));
    assert_eq!(turn(63), (spoiled.clone(), false));
    assert_eq!(turn(80), (sealed.clone(), true));
    assert!(presence.sealed());
    set_tools(&mut ha.lock().unwrap(), &ai, json!(["assist", own]));
    assert_eq!(turn(61 + ByItself::DAY), (sealed, false));
    assert_eq!(turn(62 + ByItself::DAY), (spoiled, true));
    assert!(!presence.sealed());
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// A check by itself that Home Assistant did not answer: the voice goes off, and the screen
/// says why; not a word with the mode off.
#[test]
fn a_check_by_itself_that_fails_is_said_with_the_mode_on() {
    let file = tmp("seal-silent");
    State {
        configured: true,
        seal: Seal::of(vec![]),
        ..Default::default()
    }
    .save(&file)
    .unwrap();
    let presence = Presence::default();
    let cfg = config_on("http://127.0.0.1:1", &file, &presence);
    let (ev, told) = channel();
    for locked in [false, true] {
        if locked {
            std::fs::write(file.with_file_name(crate::room_lock::FILE), "{}").unwrap();
        }
        let mut st = State::load(&file);
        background(&cfg, &mut st, &mut Unsaved::default(), false, &ev);
        assert!(!presence.sealed() && !State::load(&file).seal.is_sealed());
        let told: Vec<_> = told.try_iter().collect();
        assert_eq!(told.contains(&SetupEvent::Attention(true)), locked);
        let rows = told.iter().find_map(|e| match e {
            SetupEvent::Rows(r) => Some(level(r, "link").0),
            _ => None,
        });
        assert_eq!(rows, locked.then_some(Level::Bad), "{told:?}");
    }
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// A model chosen while Home Assistant does not answer was not changed, and that is said; each
/// run says what it is for.
#[test]
fn a_model_chosen_with_home_assistant_away() {
    let file = tmp("model-away");
    let setup = thread_on("http://127.0.0.1:1", &file, &Presence::default());
    let choose = SetupCmd::Choose("model".into(), "m-new".into());
    for (cmd, fails) in [(SetupCmd::Check, false), (choose, true)] {
        setup.tx.send(cmd.clone()).unwrap();
        let mut told = Vec::new();
        while told.last() != Some(&SetupEvent::Busy(false)) {
            told.push(setup.rx.recv_timeout(LONG).unwrap());
        }
        assert_eq!(told[0], SetupEvent::Started(cmd));
        let failed = told.iter().any(
            |e| matches!(e, SetupEvent::Failed(why) if why.starts_with("ha_failed_model\u{1f}")),
        );
        assert_eq!(failed, fails, "{told:?}");
    }
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// The repair before the first setup stops to ask for the room: whatever an earlier check
/// said is not its outcome.
#[test]
fn a_repair_that_asks_for_the_room_seals_nothing() {
    let mut ha = FakeHa::new();
    ha.areas = vec![json!({"area_id": "kids_room", "name": "Kids room"})];
    let file = tmp("seal-room");
    State {
        seal: Seal::of(vec![]),
        ..Default::default()
    }
    .save(&file)
    .unwrap();
    let presence = Presence::default();
    presence.set(true);
    let url = on_the_network(Arc::new(Mutex::new(ha)));
    let setup = thread_on(&url, &file, &presence);
    let seal = setup.repair_seal().recv_timeout(LONG).unwrap();
    assert!(!seal.is_sealed());
    let told: Vec<_> = setup.rx.try_iter().collect();
    assert!(told.contains(&SetupEvent::AskRoom), "{told:?}");
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// The disk is full or read-only: the file still says "sealed" and is read again twice a
/// second, the last check does not.
#[test]
fn an_outcome_that_cannot_be_saved_holds_all_the_same() {
    let file = tmp("seal-unsaved");
    State {
        configured: true,
        seal: Seal::of(vec![]),
        ..Default::default()
    }
    .save(&file)
    .unwrap();
    // Where the new file is written before it takes the old one's place (root writes
    // through any permission, not through this).
    let blocked = file.with_extension("json.tmp");
    std::fs::create_dir(&blocked).unwrap();
    let presence = Presence::default();
    let setup = thread_on("http://127.0.0.1:1", &file, &presence);
    assert!(!setup.check_seal().recv_timeout(LONG).unwrap().is_sealed());
    assert!(State::load(&file).seal.is_sealed(), "not saved");
    let until = Instant::now() + Duration::from_millis(1600);
    while Instant::now() < until {
        assert!(!presence.sealed());
        std::thread::sleep(Duration::from_millis(10));
    }
    // It can be written again: the next check, with the same outcome, does.
    std::fs::remove_dir(&blocked).unwrap();
    assert!(!setup.check_seal().recv_timeout(LONG).unwrap().is_sealed());
    assert!(!State::load(&file).seal.is_sealed());
    // Another process (`home-companion ha-setup repair`) says otherwise: that one holds.
    let mut st = State::load(&file);
    st.seal = Seal::of(vec![]);
    st.save(&file).unwrap();
    let until = Instant::now() + LONG;
    while !presence.sealed() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(presence.sealed());
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// The thread: the last outcome is the core's from the start; a check that cannot reach Home
/// Assistant answers "not sealed", tells the core and keeps it.
#[test]
fn a_check_that_cannot_be_made_is_not_sealed() {
    let file = tmp("seal-thread");
    let dir = file.parent().unwrap().to_path_buf();
    State {
        configured: true,
        seal: Seal::of(vec![]),
        ..Default::default()
    }
    .save(&file)
    .unwrap();
    let presence = Presence::default();
    // Nobody listens there.
    let url = "http://127.0.0.1:1";
    let setup = thread_on(url, &file, &presence);
    let until = Instant::now() + Duration::from_secs(10);
    while !presence.sealed() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(presence.sealed(), "as the last check left it");
    let seal = setup.check_seal().recv_timeout(LONG).unwrap();
    assert_eq!(seal.gaps(), [Gap::Unchecked]);
    assert!(!presence.sealed());
    assert!(!State::load(&file).seal.is_sealed());
    let seal = setup.repair_seal().recv_timeout(LONG).unwrap();
    assert!(!seal.is_sealed());
    let _ = std::fs::remove_dir_all(dir);
}

/// The thread tries again by itself what waited, and calls nobody for it.
#[test]
fn what_waits_for_a_server_is_written_when_it_is_back() {
    let (ha, url, file, ai) = sealed_on_the_network("agent-again");
    let other = ha.lock().unwrap().add_server(&ai);
    ha.lock().unwrap().set_state(&other, "setup_retry");
    let presence = Presence::default();
    presence.set(true);
    let mut cfg = config_on(&url, &file, &presence);
    cfg.prompt = "Sei Alfred, dai del Lei.".into();
    let (ev, told) = channel();
    let mut st = State::load(&file);
    background(&cfg, &mut st, &mut Unsaved::default(), true, &ev);
    assert_eq!(State::load(&file).agent_waits, "Other");
    let told: Vec<_> = told.try_iter().collect();
    assert!(told.contains(&SetupEvent::Attention(false)), "{told:?}");

    let (ev, told) = channel();
    let (t, wall) = (Instant::now(), auth::now_secs());
    let mut by_itself = ByItself::new(t);
    by_itself.first_done = true;
    let mut turn = |s: u64| {
        let mut st = State::load(&file);
        let now = (t + Duration::from_secs(s), wall + s);
        by_itself.turn(&cfg, &mut st, &mut Unsaved::default(), &ev, now);
        let d = ha.lock().unwrap().subs[&ai][0]["data"].clone();
        (d["prompt"] == cfg.prompt.as_str(), State::load(&file))
    };
    // Tried at 90, and still away.
    for s in [60, 90] {
        let (written, st) = turn(s);
        assert!(!written && st.agent_waits == "Other");
    }
    ha.lock().unwrap().set_state(&other, "loaded");
    assert!(!turn(91).0, "not at every turn");
    let (written, st) = turn(200);
    assert!(written && st.agent_waits.is_empty());
    assert_eq!(st.prompt_written, cfg.prompt);
    let own = mcp_api(&st.mcp_entry);
    assert_eq!(
        ha.lock().unwrap().subs[&ai][0]["data"]["llm_hass_api"],
        json!([own, mcp_api(&other)])
    );
    assert_eq!(told.try_iter().count(), 0);
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}
