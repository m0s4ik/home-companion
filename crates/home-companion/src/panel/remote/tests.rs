// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;
use serde_json::json;

#[test]
fn off_unless_switched_on() {
    let mut r = Remote::default();
    let t = Instant::now();
    assert_eq!(
        r.start("a", &Agent::default(), "", false, Confirm::No, t),
        Err(Refusal::Off)
    );
    assert_eq!(
        r.start("a", &Agent::default(), "", true, Confirm::No, t),
        Ok(Start::Live)
    );
    assert!(r.active());
}

#[test]
fn one_controller_at_a_time() {
    let mut r = Remote::default();
    let t = Instant::now();
    r.start("a", &Agent::default(), "", true, Confirm::No, t)
        .unwrap();
    assert_eq!(
        r.start("b", &Agent::default(), "", true, Confirm::No, t),
        Err(Refusal::Busy)
    );
    assert_eq!(r.check("b", t), Err(Refusal::NotController));
    // The same device from another tab takes over.
    assert_eq!(
        r.start("a", &Agent::default(), "", true, Confirm::No, t),
        Ok(Start::Replaced)
    );
    // Gone quiet: the other may.
    let later = t + IDLE;
    assert_eq!(
        r.start("b", &Agent::default(), "", true, Confirm::No, later),
        Ok(Start::Live)
    );
    assert_eq!(r.check("a", later), Err(Refusal::NotController));
}

#[test]
fn frames_keep_it_alive_silence_ends_it() {
    let mut r = Remote::default();
    let t = Instant::now();
    r.start("a", &Agent::default(), "", true, Confirm::No, t)
        .unwrap();
    let mut now = t;
    for _ in 0..5 {
        now += Duration::from_secs(5);
        assert!(r.check("a", now).is_ok());
    }
    assert!(r.expire(now + IDLE).is_some());
    assert!(!r.active());
}

#[test]
fn stop_on_the_screen_holds_everyone_off_a_while() {
    let mut r = Remote::default();
    let t = Instant::now();
    let at = |s: u64| t + Duration::from_secs(s);
    r.start("a", &Agent::default(), "", true, Confirm::No, t)
        .unwrap();
    assert!(r.stop(End::Screen, t).is_some());
    assert_eq!(
        r.start("a", &Agent::default(), "", true, Confirm::No, at(5)),
        Err(Refusal::Stopped)
    );
    assert_eq!(
        r.start("b", &Agent::default(), "", true, Confirm::No, at(5)),
        Err(Refusal::Stopped)
    );
    // After the cooldown another device may, the one stopped may not: not by trying again.
    assert!(
        r.start("b", &Agent::default(), "", true, Confirm::No, t + COOLDOWN)
            .is_ok()
    );
    r.stop(End::Browser, t + COOLDOWN);
    assert_eq!(
        r.start(
            "a",
            &Agent::default(),
            "",
            true,
            Confirm::No,
            t + COOLDOWN * 10
        ),
        Err(Refusal::Stopped)
    );
    // The switch off and on again on the device lets it back.
    r.stop(End::Off, t + COOLDOWN * 10);
    assert!(
        r.start(
            "a",
            &Agent::default(),
            "",
            true,
            Confirm::No,
            t + COOLDOWN * 10
        )
        .is_ok()
    );
    // Stop in the browser: no wait.
    r.stop(End::Browser, t + COOLDOWN * 10);
    assert!(
        r.start(
            "a",
            &Agent::default(),
            "",
            true,
            Confirm::No,
            t + COOLDOWN * 10
        )
        .is_ok()
    );
}

#[test]
fn a_revoked_device_loses_control() {
    let mut r = Remote::default();
    let t = Instant::now();
    r.start("a", &Agent::default(), "", true, Confirm::No, t)
        .unwrap();
    assert!(r.keep_only(&["a".into(), "b".into()]).is_none());
    assert!(r.keep_only(&["b".into()]).is_some());
    assert!(!r.active());
}

#[test]
fn touches_are_limited() {
    let mut r = Remote::default();
    let t = Instant::now();
    assert!(r.allow_events(100, t));
    assert!(r.allow_events(20, t + Duration::from_millis(500)));
    assert!(!r.allow_events(1, t + Duration::from_millis(600)));
    assert!(r.allow_events(30, t + Duration::from_millis(1100)));
}

#[test]
fn asked_on_the_screen_nothing_before_allow() {
    let mut r = Remote::default();
    let t = Instant::now();
    let at = |s: u64| t + Duration::from_secs(s);
    let a = Agent::default();
    // The screen cannot ask now: refused, nothing kept.
    assert_eq!(
        r.start("a", &a, "", true, Confirm::CannotAsk, t),
        Err(Refusal::CannotAsk)
    );
    assert!(!r.active());
    assert_eq!(r.start("a", &a, "", true, Confirm::Ask, t), Ok(Start::Ask));
    assert!(r.active());
    assert_eq!(r.asking().map(|c| c.hash.as_str()), Some("a"));
    // Waiting: no frame, no touch; asking again does not ask twice; nobody else meanwhile.
    assert_eq!(r.check("a", at(1)), Err(Refusal::Waiting));
    assert_eq!(
        r.start("a", &a, "", true, Confirm::Ask, at(2)),
        Ok(Start::Asking)
    );
    assert_eq!(
        r.start("b", &a, "", true, Confirm::Ask, at(2)),
        Err(Refusal::Busy)
    );
    // Allow: in control from now.
    let c = r.allow(at(5)).unwrap();
    assert!(c.allowed);
    assert_eq!(c.since, at(5));
    assert!(r.check("a", at(6)).is_ok());
    assert!(r.allow(at(6)).is_none(), "nothing to allow any more");
    // Another tab of the device allowed: not asked again.
    assert_eq!(
        r.start("a", &a, "", true, Confirm::Ask, at(7)),
        Ok(Start::Replaced)
    );
    assert!(r.check("a", at(7)).is_ok());
}

#[test]
fn a_browser_quiet_while_asked_counts_as_unanswered() {
    let mut r = Remote::default();
    let t = Instant::now();
    let a = Agent::default();
    r.start("a", &a, "", true, Confirm::Ask, t).unwrap();
    let (_, why) = r.expire(t + IDLE).unwrap();
    assert_eq!(why, End::Unanswered);
    assert_eq!(
        r.start("a", &a, "", true, Confirm::Ask, t + IDLE),
        Err(Refusal::Unanswered)
    );
    assert_eq!(
        r.start("a", &a, "", true, Confirm::Ask, t + IDLE + ASK_AGAIN_AFTER),
        Ok(Start::Ask)
    );
}

#[test]
fn denied_or_unanswered_on_the_screen() {
    let mut r = Remote::default();
    let t = Instant::now();
    let at = |s: u64| t + Duration::from_secs(s);
    let a = Agent::default();
    // Deny: that device is told, and held out until the switch goes off; the others for
    // the cooldown, as after Stop.
    r.start("a", &a, "", true, Confirm::Ask, t).unwrap();
    assert!(r.stop(End::Denied, at(3)).is_some());
    assert_eq!(r.check("a", at(4)), Err(Refusal::Denied));
    assert_eq!(
        r.start("a", &a, "", true, Confirm::Ask, at(3) + COOLDOWN * 5),
        Err(Refusal::Denied)
    );
    assert_eq!(
        r.start("b", &a, "", true, Confirm::Ask, at(4)),
        Err(Refusal::Stopped)
    );
    assert_eq!(
        r.start("b", &a, "", true, Confirm::Ask, at(3) + COOLDOWN),
        Ok(Start::Ask)
    );
    // Nobody answers b: it ends after ASK_FOR even while b keeps asking for frames.
    let asked = at(3) + COOLDOWN;
    for s in [8, 15] {
        assert_eq!(
            r.check("b", asked + Duration::from_secs(s)),
            Err(Refusal::Waiting)
        );
    }
    assert!(
        r.expire(asked + ASK_FOR / 2 + Duration::from_secs(5))
            .is_none()
    );
    let (c, why) = r.expire(asked + ASK_FOR).unwrap();
    assert_eq!((c.hash.as_str(), why), ("b", End::Unanswered));
    assert_eq!(r.check("b", asked + ASK_FOR), Err(Refusal::Unanswered));
    // It may ask again a minute later; meanwhile not.
    assert_eq!(
        r.start("b", &a, "", true, Confirm::Ask, asked + ASK_FOR),
        Err(Refusal::Unanswered)
    );
    assert_eq!(
        r.start(
            "b",
            &a,
            "",
            true,
            Confirm::Ask,
            asked + ASK_FOR + ASK_AGAIN_AFTER
        ),
        Ok(Start::Ask)
    );
    // The switch off and on lets the denied device ask again.
    r.stop(End::Off, asked + ASK_FOR + ASK_AGAIN_AFTER);
    assert_eq!(
        r.start(
            "a",
            &a,
            "",
            true,
            Confirm::Ask,
            asked + ASK_FOR + ASK_AGAIN_AFTER
        ),
        Ok(Start::Ask)
    );
}

#[test]
fn home_not_off_the_access_page_nor_over_a_finger_nor_in_a_row() {
    let t = Instant::now();
    let s = |n: u64| Duration::from_millis(n);
    assert_eq!(home_allowed("settings", None, None, t), Ok(()));
    assert_eq!(home_allowed("panel", None, None, t), Err(Refusal::HomeHere));
    assert_eq!(
        home_allowed("camera", Some(t), None, t + s(2900)),
        Err(Refusal::InUse)
    );
    assert_eq!(home_allowed("camera", Some(t), None, t + s(3000)), Ok(()));
    assert_eq!(
        home_allowed("camera", None, Some(t), t + s(1500)),
        Err(Refusal::SlowDown)
    );
    assert_eq!(home_allowed("camera", None, Some(t), t + s(2000)), Ok(()));
}

#[test]
fn events_are_checked_whole() {
    let ok = parse_events(&json!([{"k": "d", "x": 0.5, "y": 0.25}, {"k": "u", "x": 1, "y": 0}]))
        .unwrap();
    assert_eq!(ok.len(), 2);
    assert_eq!(ok[0].kind, TouchKind::Down);
    assert_eq!(ok[1].x, 1.0);
    for bad in [
        json!([]),
        json!({"k": "d"}),
        json!([{"k": "d", "x": 1.5, "y": 0}]),
        json!([{"k": "d", "x": -0.1, "y": 0}]),
        json!([{"k": "x", "x": 0, "y": 0}]),
        json!([{"k": "d", "x": "0", "y": 0}]),
        json!([{"k": "d", "x": 0}]),
        Value::Array(vec![json!({"k": "m", "x": 0, "y": 0}); MAX_EVENTS + 1]),
    ] {
        assert!(parse_events(&bad).is_none(), "{bad}");
    }
}
