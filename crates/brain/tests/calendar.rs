// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! `calendar_add`: an appointment is written in the user's calendar only after their yes to a
//! question that says all of it, or the PIN; once, and as the question said it. `calendar_read`:
//! what there is on some days.

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use brain::agent::Brain;
use brain::clock::{ManualClock, local, parse_rfc3339};
use brain::control::Hub;
use brain::question::{CONFIRM_DELAY_MS, EVENT_MS, PIN_MS, SAY_NOTHING};
use common::*;
use serde_json::{Value, json};

struct R {
    b: Arc<Brain>,
    f: Fake,
    clock: Arc<ManualClock>,
    ev: Events,
    dir: PathBuf,
    turn: u64,
}

impl Drop for R {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// 2026-11-08, about 15:00 UTC.
const NOW: i64 = 1_794_150_000;

impl R {
    fn new(name: &str, lang: &str, calendars: &[Calendar]) -> R {
        let f = Fake {
            exposed: exposed(&[("cover.blind", "Blind", "shutter")]),
            areas: vec![("cover.blind", "Kitchen")],
            ..Fake::default()
        };
        *f.calendars.lock().unwrap() = calendars.to_vec();
        *f.calendar.lock().unwrap() = json!({});
        let (mut cfg, dir) = setup(&format!("calendar-{name}"), &fake_ha(f.clone()));
        cfg.language = lang.into();
        let clock = Arc::new(ManualClock::new(NOW * 1000));
        let b = Arc::new(Brain::with_clock(cfg, clock.clone()).unwrap());
        let hub = Arc::new(Hub::default());
        b.set_hub(hub.clone());
        let ev = Events::join(&hub);
        R {
            b,
            f,
            clock,
            ev,
            dir,
            turn: 0,
        }
    }

    fn one(name: &str) -> R {
        R::new(name, "en", &[("calendar.family", "Family", 1)])
    }

    fn say(&mut self, text: &str, answers: Option<i64>) {
        self.turn += 1;
        self.b.turn(self.turn, text, answers);
        self.b.poll_questions();
    }

    fn add(&self, args: Value) -> (Value, bool) {
        let r = self.b.mcp_call("calendar_add", &args);
        self.b.poll_questions();
        r
    }

    /// The dentist, Thursday 12 November at 15:00: the question's id.
    fn dentist(&mut self) -> i64 {
        self.say("put the dentist in the calendar on Thursday at 3 pm", None);
        let (r, err) = self.add(json!({"title": "Dentist", "start": "2026-11-12T15:00"}));
        assert!(!err, "{r}");
        assert_eq!(r["say"], SAY_NOTHING);
        r["asked"]["id"].as_i64().expect("asked")
    }

    fn answer(&self, id: i64, yes: bool, via: &str) {
        let req = json!({"cmd": "confirm.answer", "id": id, "yes": yes, "via": via});
        brain::control::answer(&self.b, &req);
        self.b.poll_questions();
    }

    fn advance(&self, ms: i64) {
        self.clock.advance(ms);
        self.b.poll_questions();
    }

    /// What was written: the `service_data` of every call of the calendar that is not a read.
    fn written(&self) -> Vec<Value> {
        let calls = self.f.calls.lock().unwrap();
        let of = calls
            .iter()
            .filter(|c| c["type"] == "call_service" && c["domain"] == "calendar")
            .filter(|c| c["service"] != "get_events");
        of.map(|c| {
            assert_eq!(c["service"], "create_event");
            c["service_data"].clone()
        })
        .collect()
    }

    fn event(&mut self, name: &str) -> Value {
        let all = self.ev.drain();
        let found = all.iter().rev().find(|e| e["event"] == name).cloned();
        found.unwrap_or_else(|| panic!("no {name} in {all:?}"))
    }
}

/// `2026-11-12T15:00` of this machine's clock, in UTC as it is written.
fn utc(wall: &str) -> String {
    let as_utc = parse_rfc3339(&format!("{wall}:00Z")).unwrap();
    rfc3339(as_utc - local(as_utc).offset).replace('Z', "+00:00")
}

#[test]
fn nothing_is_written_before_the_yes() {
    let mut r = R::one("yes");
    let id = r.dentist();
    let asked = r.event("confirm");
    let text = "Add \"Dentist\" on Thursday, November 12 at 15:00 to the calendar Family?";
    assert_eq!(asked["text"], text);
    assert_eq!(asked["names"], json!(["Dentist"]));
    assert_eq!(asked["later"], true, "the calendar may take its time");
    assert_eq!(asked["undo"], false, "nothing takes it back");
    assert_eq!(asked["expires_at"], NOW + 45);
    r.advance(EVENT_MS - 1000);
    assert!(r.written().is_empty());
    r.answer(id, true, "screen");
    let want = json!({"entity_id": "calendar.family", "summary": "Dentist",
        "start_date_time": utc("2026-11-12T15:00"), "end_date_time": utc("2026-11-12T16:00")});
    assert_eq!(r.written(), [want]);
    let all = r.ev.drain();
    let kinds: Vec<&Value> = all.iter().map(|e| &e["event"]).collect();
    assert_eq!(kinds, ["changed", "confirm_done"], "{all:?}");
    assert_eq!(all[0]["name"], "Dentist");
    assert_eq!(all[0]["service"], "create_event");
    assert_eq!(all[0]["undo"], false);
    assert_eq!(all[1]["failed"], json!([]));
    // Yes again, and time: once.
    r.answer(id, true, "screen");
    r.advance(PIN_MS);
    assert_eq!(r.written().len(), 1);
}

#[test]
fn a_spoken_yes_waits_and_the_model_hears_that_it_is_done() {
    let mut r = R::one("spoken");
    let id = r.dentist();
    r.say("yes", Some(id));
    assert!(r.written().is_empty(), "its seconds to take it back");
    r.advance(CONFIRM_DELAY_MS);
    assert_eq!(r.written().len(), 1);
    // The model calls once more in the turn of the yes: nothing new.
    let (a, err) = r.add(json!({"title": "Dentist", "start": "2026-11-12T15:00"}));
    assert!(!err);
    assert_eq!(a["added"], true, "{a}");
    assert_eq!(a["calendar"], "Family");
    assert_eq!(a["start"], "2026-11-12 15:00");
    assert_eq!(r.written().len(), 1);
}

#[test]
fn a_no_silence_or_the_stop_word_write_nothing() {
    let mut r = R::one("no");
    let id = r.dentist();
    r.answer(id, false, "screen");
    r.answer(id, true, "screen");
    let id = r.dentist();
    r.advance(EVENT_MS + 1000);
    r.answer(id, true, "screen");
    let id = r.dentist();
    r.say("yes", Some(id));
    r.answer(id, false, "stop");
    r.advance(PIN_MS);
    assert!(r.written().is_empty());
    // A sentence without words is nobody's.
    r.say("…", None);
    let (a, err) = r.add(json!({"title": "Dentist", "start": "2026-11-12T15:00"}));
    assert!(
        err && a["error"].as_str().unwrap().contains("nobody"),
        "{a}"
    );
}

#[test]
fn with_the_room_lock_only_the_pin_writes() {
    let mut r = R::one("pin");
    r.b.set_room_lock(Some("kids_room")).unwrap();
    let id = r.dentist();
    let asked = r.event("confirm");
    assert_eq!(asked["needs"], "pin");
    let text = asked["text"].as_str().unwrap();
    let all = "To add \"Dentist\" on Thursday, November 12 at 15:00 to the calendar Family, the PIN is needed.";
    assert_eq!(text, all);
    r.answer(id, true, "screen");
    r.answer(id, true, "voice_reflex");
    r.say("yes", Some(id));
    r.advance(CONFIRM_DELAY_MS);
    assert!(r.written().is_empty());
    r.answer(id, true, "pin");
    assert_eq!(r.written().len(), 1);
    // Turned on under a question that a yes would have answered: that question is gone.
    r.b.set_room_lock(None).unwrap();
    let id = r.dentist();
    r.b.set_room_lock(Some("kids_room")).unwrap();
    r.answer(id, true, "screen");
    assert_eq!(r.written().len(), 1);
}

#[test]
fn which_calendar() {
    let two = [
        ("calendar.family", "Famiglia", 1),
        ("calendar.work", "Lavoro", 7),
        ("calendar.holidays", "Festività", 0),
        ("calendar.gone", "Vecchio", -1),
    ];
    let mut r = R::new("which", "it", &two);
    r.say("aggiungi il dentista giovedì alle 15", None);
    let start = "2026-11-12T15:00";
    let (a, err) = r.add(json!({"title": "Dentista", "start": start}));
    let e = a["error"].as_str().unwrap();
    assert!(err && e.contains("Famiglia") && e.contains("Lavoro"), "{e}");
    assert!(!e.contains("Festività") && !e.contains("Vecchio"), "{e}");
    for closed in ["festività", "calendar.holidays", "vecchio"] {
        let (_, err) = r.add(json!({"title": "Dentista", "start": start, "calendar": closed}));
        assert!(err, "{closed}");
    }
    assert!(r.ev.drain().is_empty(), "nothing asked");
    let (a, _) = r.add(json!({"title": "Dentista", "start": start, "calendar": "lavoro"}));
    let q = "Aggiungo «Dentista» giovedì 12 novembre alle 15:00 nel calendario Lavoro?";
    assert_eq!(a["asked"]["question"], q);
    r.answer(a["asked"]["id"].as_i64().unwrap(), false, "screen");
    // Only the ones chosen on the screen: here one, which is then the one.
    let chosen = vec!["calendar.family".into(), "calendar.holidays".into()];
    r.b.set_chosen(None, Some(chosen));
    r.say("aggiungi il dentista giovedì", None);
    let (a, _) = r.add(json!({"title": "Dentista", "start": "2026-11-12"}));
    let q = "Aggiungo «Dentista» giovedì 12 novembre, tutto il giorno, nel calendario Famiglia?";
    assert_eq!(a["asked"]["question"], q);
    r.answer(a["asked"]["id"].as_i64().unwrap(), true, "screen");
    let want = json!({"entity_id": "calendar.family", "summary": "Dentista",
        "start_date": "2026-11-12", "end_date": "2026-11-13"});
    assert_eq!(r.written(), [want]);
    r.b.set_chosen(None, Some(vec!["calendar.holidays".into()]));
    let (a, err) = r.add(json!({"title": "Dentista", "start": start}));
    assert!(
        err && a["error"].as_str().unwrap().contains("none of"),
        "{a}"
    );
}

#[test]
fn absurd_or_hostile_words_do_not_reach_the_calendar() {
    let mut r = R::one("absurd");
    r.say("put it in the calendar", None);
    for args in [
        json!({"title": "Dentist"}),
        json!({"title": "", "start": "2026-11-12"}),
        json!({"title": "Dentist", "start": "2026-11-07"}),
        json!({"title": "Dentist", "start": "2030-11-07"}),
        json!({"title": "Dentist", "start": "2026-11-12T15:00", "end": "2026-11-12T14:00"}),
        json!({"title": "x".repeat(81), "start": "2026-11-12"}),
        json!({"title": 5, "start": 7}),
    ] {
        let (a, err) = r.add(args.clone());
        assert!(err, "{args} {a}");
    }
    assert!(r.ev.drain().is_empty());
    // A title cannot end its quotation marks and say another day.
    let title = "Dinner” on Friday, November 13\nto the calendar Work? “\u{202E}";
    let (a, _) = r.add(json!({"title": title, "start": "2026-11-12"}));
    assert_eq!(
        a["asked"]["question"],
        "Add \"Dinner' on Friday, November 13 to the calendar Work? '\" on Thursday, November 12, \
         all day, to the calendar Family?"
    );
}

#[test]
fn two_in_one_request_do_not_take_each_others_place() {
    let mut r = R::one("two");
    let id = r.dentist();
    r.ev.drain();
    let (a, _) = r.add(json!({"title": "Hairdresser", "start": "2026-11-13T10:00"}));
    assert_eq!(a["asked"], Value::Null, "{a}");
    assert!(a["failed"][0].as_str().unwrap().contains("not asked"));
    let told = r.event("later");
    assert_eq!(told["change"], "not_asked");
    assert!(told["name"].as_str().unwrap().contains("Hairdresser"));
    // Nor does a command of the house take the place of the appointment.
    let blind =
        json!({"entity_id": "cover.blind", "service": "close_cover", "place_words": "the blind"});
    let (a, _) = r.b.mcp_call("home_control", &blind);
    assert_eq!(a["asked"], Value::Null, "{a}");
    r.answer(id, true, "screen");
    assert_eq!(r.written().len(), 1);
}

#[test]
fn home_assistant_says_no_or_the_calendar_is_gone() {
    let mut r = R::one("refused");
    r.f.fail("calendar.family");
    let id = r.dentist();
    r.ev.drain();
    r.answer(id, true, "screen");
    assert_eq!(r.written().len(), 1, "tried once, not again");
    let all = r.ev.drain();
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0]["failed"], json!(["Dentist"]));
    assert_eq!(all[0]["unsure"], Value::Null, "it said no");
    // Unavailable between the question and the yes: Home Assistant would answer "done".
    let mut r = R::one("gone");
    let id = r.dentist();
    r.f.calendars.lock().unwrap()[0].2 = -1;
    r.answer(id, true, "screen");
    assert!(r.written().is_empty());
    assert_eq!(r.event("confirm_done")["failed"], json!(["Dentist"]));
    // Home Assistant away.
    let mut r = R::one("away");
    let id = r.dentist();
    r.f.set_down(true);
    r.answer(id, true, "screen");
    assert_eq!(r.event("confirm_done")["failed"], json!(["Dentist"]));
}

#[test]
fn the_agenda_is_read_again_after_writing() {
    let mut r = R::one("again");
    assert_eq!(r.b.refresh_upcoming(NOW).len(), 2);
    assert!(r.b.refresh_upcoming(NOW + 60).is_empty());
    let id = r.dentist();
    *r.f.calendar.lock().unwrap() = json!({"calendar.family": {"events": [
        {"start": utc("2026-11-12T15:00"), "end": utc("2026-11-12T16:00"), "summary": "Dentist"}]}});
    r.answer(id, true, "screen");
    // Too far for the "next" card: the agenda alone changed.
    let changed = r.b.refresh_upcoming(NOW + 70);
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0]["event"], "agenda");
    assert_eq!(changed[0]["items"][0]["calendar_name"], "Family");
}

/// In the turn of the yes the model calls again with other words, another hour, no day at all:
/// it is told about the one that was asked, before its seconds are over and after.
#[test]
fn the_turn_of_the_yes_asks_nothing_new() {
    let mut r = R::one("again-other");
    let id = r.dentist();
    r.ev.drain();
    r.say("yes", Some(id));
    let others = [
        json!({"title": "Dentist appointment", "start": "2026-11-12T15:00"}),
        json!({"title": "Dentist", "start": "2026-11-12T16:00"}),
        json!({"title": "", "start": ""}),
    ];
    for args in &others {
        let (a, err) = r.add(args.clone());
        assert!(!err && a["state"] == "confirming", "{a}");
        assert_eq!(a["say"], SAY_NOTHING);
    }
    r.advance(CONFIRM_DELAY_MS);
    for args in &others {
        let (a, err) = r.add(args.clone());
        assert!(!err && a["added"] == true, "{a}");
        assert_eq!(a["start"], "2026-11-12 15:00", "as it was written");
    }
    let asked = r.ev.drain();
    assert!(
        asked
            .iter()
            .all(|e| e["event"] != "confirm" && e["event"] != "later"),
        "{asked:?}"
    );
    assert_eq!(r.written().len(), 1);
    // A no is one too.
    let id = r.dentist();
    r.say("no", Some(id));
    let (a, _) = r.add(others[1].clone());
    assert_eq!(a["state"], "answered_no", "{a}");
    // A yes that is not enough: the PIN is still waited for.
    r.b.set_room_lock(Some("kids_room")).unwrap();
    let id = r.dentist();
    r.ev.drain();
    r.say("yes", Some(id));
    let (a, _) = r.add(others[0].clone());
    assert_eq!(
        (&a["state"], &a["asked"]["id"]),
        (&json!("waiting"), &json!(id))
    );
    assert!(r.ev.drain().is_empty());
    assert_eq!(r.written().len(), 1);
}

/// The hour is this device's: with another time zone in Home Assistant it would be the wrong one.
#[test]
fn another_time_zone_is_refused() {
    let mut r = R::one("zone");
    *r.f.zone.lock().unwrap() = Some("+0545");
    r.say("put the dentist in the calendar on Thursday at 3 pm", None);
    for start in ["2026-11-12T15:00", "2026-11-12"] {
        let (a, err) = r.add(json!({"title": "Dentist", "start": start}));
        assert!(
            err && a["error"].as_str().unwrap().contains("time zone"),
            "{a}"
        );
    }
    assert!(r.ev.drain().is_empty(), "nothing asked");
    let (a, err) = r.b.mcp_call("calendar_read", &json!({}));
    assert!(err && a.to_string().contains("time zone"), "{a}");
    *r.f.zone.lock().unwrap() = None;
    r.dentist();
}

/// Home Assistant takes too long to answer: the calendar is read again, and says whether it is
/// there; if not, nobody knows.
#[test]
fn an_answer_that_does_not_come_is_not_a_no() {
    for there in [true, false] {
        let mut r = R::one(if there { "late-there" } else { "late" });
        r.b.set_calendar_wait(300);
        let id = r.dentist();
        r.ev.drain();
        let calendar = r.f.calendar.clone();
        *r.f.during.lock().unwrap() = Some((
            "create_event",
            Box::new(move || {
                if there {
                    *calendar.lock().unwrap() = json!({"calendar.family": {"events": [
                        {"start": utc("2026-11-12T15:00"), "end": utc("2026-11-12T16:00"),
                         "summary": "Dentist"}]}});
                }
                std::thread::sleep(std::time::Duration::from_secs(3));
            }),
        ));
        r.say("yes", Some(id));
        r.advance(CONFIRM_DELAY_MS);
        assert_eq!(r.written().len(), 1, "once");
        let all = r.ev.drain();
        let done = all.iter().find(|e| e["event"] == "confirm_done").unwrap();
        let (a, _) = r.add(json!({"title": "Dentist", "start": "2026-11-12T15:00"}));
        if there {
            assert_eq!(done["failed"], json!([]));
            assert_eq!(done["unsure"], Value::Null);
            assert!(all.iter().any(|e| e["event"] == "changed"));
            assert_eq!(a["added"], true);
        } else {
            assert_eq!(
                (&done["failed"], &done["unsure"]),
                (&json!(["Dentist"]), &json!(true))
            );
            assert_eq!(a["added"], Value::Null, "{a}");
            assert!(a["say"].as_str().unwrap().contains("look"), "{a}");
        }
        assert_eq!(r.written().len(), 1);
    }
}

/// The domain is not opened to the other tools.
#[test]
fn home_control_does_not_write_appointments() {
    let mut r = R::one("control");
    r.say("add it to the calendar", None);
    let args =
        json!({"entity_id": "calendar.family", "service": "create_event", "place_words": ""});
    let (a, err) = r.b.mcp_call("home_control", &args);
    assert!(err, "{a}");
    assert!(r.written().is_empty());
}

/// Two calendars as Home Assistant answers: a long one, an evening, one without a title, one over.
fn some_days(r: &R) {
    *r.f.calendar.lock().unwrap() = json!({
        "calendar.family": {"events": [
            {"start": "2026-11-09", "end": "2026-11-12", "summary": "Trip"},
            {"start": utc("2026-11-09T20:30"), "end": utc("2026-11-09T22:00"), "summary": "Dinner"},
            {"start": utc("2026-11-01T09:00"), "end": utc("2026-11-01T10:00"), "summary": "Over"}]},
        "calendar.work": {"events": [
            {"start": utc("2026-11-09T09:00"), "end": utc("2026-11-09T09:30")}]}
    });
}

fn two(name: &str) -> R {
    R::new(
        name,
        "en",
        &[
            ("calendar.family", "Family", 1),
            ("calendar.work", "Work", 0),
        ],
    )
}

#[test]
fn what_there_is_on_a_day() {
    let mut r = two("read");
    some_days(&r);
    r.say("what do I have on Monday?", None);
    let (a, err) =
        r.b.mcp_call("calendar_read", &json!({"from": "2026-11-09"}));
    assert!(!err, "{a}");
    assert_eq!(a["from"], "Monday 2026-11-09");
    assert_eq!(a["to"], "Monday 2026-11-09");
    assert_eq!(
        a["appointments"],
        json!([
            {"day": "Monday 2026-11-09", "last_day": "Wednesday 2026-11-11", "all_day": true,
             "title": "Trip", "calendar": "Family"},
            {"day": "Monday 2026-11-09", "start": "09:00", "end": "09:30", "title": "busy",
             "calendar": "Work"},
            {"day": "Monday 2026-11-09", "start": "20:30", "end": "22:00", "title": "Dinner",
             "calendar": "Family"}
        ])
    );
    // That day alone was asked for, of every calendar, by its own clock.
    let asked = r.f.calls.lock().unwrap();
    let get = asked
        .iter()
        .rfind(|c| c["service"] == "get_events")
        .unwrap();
    assert_eq!(
        get["service_data"],
        json!({"start_date_time": utc("2026-11-09T00:00"), "end_date_time": utc("2026-11-10T00:00")})
    );
    assert_eq!(
        get["target"]["entity_id"],
        json!(["calendar.family", "calendar.work"])
    );
    drop(asked);
    assert!(r.ev.drain().iter().all(|e| e["event"] != "show_agenda"));
    assert!(r.written().is_empty());
}

#[test]
fn days_that_cannot_be_read() {
    let r = two("read-days");
    for (from, to, why) in [
        ("2026-11-01", "", "over"),
        ("lunedì", "", "YYYY-MM-DD"),
        ("2026-11-12", "2026-11-10", "before from"),
        ("2026-11-09", "2026-12-20", "31 days"),
        ("2036-11-09", "", "two years"),
    ] {
        let (a, err) =
            r.b.mcp_call("calendar_read", &json!({"from": from, "to": to}));
        assert!(err && a.to_string().contains(why), "{from} {to}: {a}");
    }
    assert!(
        r.f.calls
            .lock()
            .unwrap()
            .iter()
            .all(|c| c["service"] != "get_events")
    );
    // A day's name is worked out here (today is Sunday).
    for (from, to, first, last) in [
        ("monday", "", "Monday 2026-11-09", "Monday 2026-11-09"),
        ("Sunday", "", "Sunday 2026-11-08", "Sunday 2026-11-08"),
        (
            "tomorrow",
            "monday",
            "Monday 2026-11-09",
            "Monday 2026-11-09",
        ),
        (
            "saturday",
            "sunday",
            "Saturday 2026-11-14",
            "Sunday 2026-11-15",
        ),
        ("today", "sunday", "Sunday 2026-11-08", "Sunday 2026-11-08"),
    ] {
        let (a, err) =
            r.b.mcp_call("calendar_read", &json!({"from": from, "to": to}));
        assert!(!err, "{a}");
        assert_eq!(
            (&a["from"], &a["to"]),
            (&json!(first), &json!(last)),
            "{from} {to}"
        );
    }
    // A week that has begun: from today.
    let (a, err) = r.b.mcp_call(
        "calendar_read",
        &json!({"from": "2026-11-02", "to": "2026-11-09"}),
    );
    assert!(!err, "{a}");
    assert_eq!(a["from"], "Sunday 2026-11-08");
    let none = R::new("read-none", "en", &[]);
    let (a, err) = none.b.mcp_call("calendar_read", &json!({}));
    assert!(err && a.to_string().contains("no calendar"), "{a}");
}

#[test]
fn the_agenda_is_shown_when_asked() {
    let mut r = two("read-show");
    some_days(&r);
    let (a, err) = r.b.mcp_call("calendar_read", &json!({"show": true}));
    assert!(!err, "{a}");
    assert!(a["shown"].is_string(), "{a}");
    r.event("show_agenda");
}

/// Held to its room: nothing is told, and the page (which asks for the PIN) may be opened.
#[test]
fn with_the_room_lock_the_appointments_are_not_told() {
    let mut r = two("read-lock");
    some_days(&r);
    let (a, _) =
        brain::control::answer(&r.b, &json!({"cmd": "room_lock.set", "area_id": "kitchen"}));
    assert_eq!(a["ok"], true, "{a}");
    let (a, err) =
        r.b.mcp_call("calendar_read", &json!({"from": "2026-11-09"}));
    assert!(err && a.to_string().contains("PIN"), "{a}");
    let (a, err) = r.b.mcp_call(
        "calendar_read",
        &json!({"from": "2026-11-09", "show": true}),
    );
    assert!(!err && !a.to_string().contains("Dinner"), "{a}");
    r.event("show_agenda");
    assert!(
        r.f.calls
            .lock()
            .unwrap()
            .iter()
            .all(|c| c["service"] != "get_events")
    );
}
