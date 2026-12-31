// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;

const H: i64 = 3600;
const DAY: i64 = 86400;
/// Monday 1 June 2026, midnight UTC.
const MON: i64 = 1_780_272_000;

fn utc(t: i64) -> (String, i64) {
    let s = t.rem_euclid(DAY);
    (format!("{:02}:{:02}", s / H, s % H / 60), t.div_euclid(DAY))
}

/// Two hours ahead of UTC until Thursday 01:00 UTC, one hour after: a clock put back.
fn put_back(t: i64) -> (String, i64) {
    utc(t + if t < MON + 3 * DAY + H { 2 * H } else { H })
}

fn ev(start: i64, end: i64, title: &str) -> AgendaItem {
    AgendaItem {
        start,
        end,
        title: title.into(),
        calendar: "calendar.family".into(),
        calendar_name: "Family".into(),
        ..Default::default()
    }
}

fn whole(start: i64, days: i64, title: &str) -> AgendaItem {
    AgendaItem {
        all_day: true,
        ..ev(start, start + days * DAY, title)
    }
}

fn english() -> Locale {
    locale::load(&locale::repo_locales(), "en").unwrap()
}

/// (day's offset, title) as the page orders them.
fn order(items: &[AgendaItem], now: i64, local: Local) -> Vec<(i64, String)> {
    by_day(items, now, local)
        .into_iter()
        .map(|(d, e)| (d, e.title.clone()))
        .collect()
}

#[test]
fn grouped_by_day_the_whole_ones_first() {
    let now = MON + 10 * H;
    let items = [
        ev(MON + 8 * H, MON + 9 * H, "over"),
        ev(MON - 2 * H, MON + 11 * H, "since yesterday"),
        ev(MON + 15 * H, MON + 16 * H, "today"),
        whole(MON, 1, "holiday"),
        ev(MON + DAY, MON + DAY + H, "midnight"),
        ev(MON + 6 * DAY + 23 * H, MON + 7 * DAY + H, "the last"),
        ev(MON + 7 * DAY, MON + 7 * DAY + H, "too far"),
    ];
    let want = [
        (0, "holiday"),
        (0, "since yesterday"),
        (0, "today"),
        (1, "midnight"),
        (6, "the last"),
    ];
    assert_eq!(
        order(&items, now, &utc),
        want.map(|(d, t)| (d, t.to_string()))
    );
    assert_eq!(left_today(&items, now, &utc), 3);
}

/// On each of the days it covers, of the seven; its notice stays one.
#[test]
fn several_days_are_on_each_of_them() {
    let now = MON + 10 * H;
    let days = |e: AgendaItem| -> Vec<i64> {
        by_day(&[e], now, &utc)
            .into_iter()
            .map(|(d, _)| d)
            .collect()
    };
    assert_eq!(days(whole(MON - DAY, 4, "trip")), [0, 1, 2]);
    assert_eq!(days(whole(MON + 5 * DAY, 9, "holidays")), [5, 6]);
    assert_eq!(
        days(ev(MON + DAY + 22 * H, MON + 2 * DAY + 2 * H, "night")),
        [1, 2]
    );
    assert_eq!(
        days(ev(MON + DAY + 22 * H, MON + 2 * DAY, "till midnight")),
        [1]
    );
    assert!(days(whole(MON + 7 * DAY, 2, "too far")).is_empty());
    let night = [ev(now + 600, now + 2 * DAY, "night")];
    assert_eq!(notices_due(&night, now, 10, Some(now - 60), &[]).len(), 1);
    // Forty of a week each: the page does not grow without an end.
    let l = english();
    let many: Vec<_> = (0..40).map(|_| whole(MON, 7, "")).collect();
    let (page, cut) = rows(&many, now, &l, &utc);
    assert!(cut && page.iter().filter(|r| r.day.is_empty()).count() == ON_PAGE);
    assert_eq!(page[1].title, l.text("agenda_busy"));
    assert!(!rows(&many[..2], now, &l, &utc).1);
}

/// The days are the wall's, also the week the clock changes.
#[test]
fn the_days_when_the_clock_changes() {
    // Wednesday, 23:30 on the wall. Friday 00:30 there is Thursday 23:30 UTC, 49 hours later.
    let now = MON + 2 * DAY + 21 * H + H / 2;
    assert_eq!(put_back(now), ("23:30".into(), MON / DAY + 2));
    let items = [
        ev(MON + 2 * DAY + 22 * H, MON + 2 * DAY + 23 * H, "midnight"),
        ev(
            MON + 3 * DAY + 22 * H + H / 2,
            MON + 3 * DAY + 23 * H,
            "23:30",
        ),
        ev(MON + 3 * DAY + 23 * H + H / 2, MON + 4 * DAY, "00:30"),
    ];
    let want = [(1, "midnight"), (1, "23:30"), (2, "00:30")];
    assert_eq!(
        order(&items, now, &put_back),
        want.map(|(d, t)| (d, t.to_string()))
    );
    assert_eq!(put_back(items[2].start).0, "00:30");
}

#[test]
fn the_page_says_the_day_and_the_hour() {
    let l = english();
    let now = MON + 10 * H;
    let items = [
        whole(MON, 1, "holiday"),
        whole(MON - DAY, 4, "trip"),
        ev(MON - 2 * H, MON + 11 * H, "night shift"),
        ev(MON + 15 * H, MON + DAY + H, "party"),
        ev(MON + DAY + 9 * H, 0, "school"),
        ev(MON + 3 * DAY + 9 * H, MON + 3 * DAY + 10 * H, "dentist"),
    ];
    let got: Vec<(String, String, String)> = rows(&items, now, &l, &utc)
        .0
        .into_iter()
        .map(|r| (r.day, r.when, r.title))
        .collect();
    let day = |d: &str| (d.to_string(), String::new(), String::new());
    let row = |w: &str, t: &str| (String::new(), w.to_string(), t.to_string());
    // `short_date` is the machine's zone: only the weekday is checked here.
    assert_eq!(got[0], day("Today"));
    assert!(
        got[1].1.starts_with("until ") && got[1].2 == "trip",
        "{got:?}"
    );
    assert_eq!(got[2], row("all day", "holiday"));
    assert_eq!(got[3], row("until 11:00", "night shift"));
    assert_eq!(got[4], row("15:00", "party"));
    assert_eq!(got[5], day("Tomorrow"));
    // The trip's other days, and the party's end.
    assert_eq!(got[6].2, "trip");
    assert_eq!(got[7], row("until 01:00", "party"));
    assert_eq!(got[8], row("09:00", "school"));
    assert!(got[9].0.starts_with("Wednesday "), "{got:?}");
    assert_eq!(got[10], row("all day", "trip"));
    assert!(got[11].0.starts_with("Thursday "), "{got:?}");
    assert_eq!(got[12], row("09:00", "dentist"));
    assert_eq!(got.len(), 13);
}

#[test]
fn a_notice_comes_once_and_sounds_only_on_time() {
    let start = MON + 15 * H;
    let items = [ev(start, start + H, "dentist"), whole(MON, 1, "holiday")];
    let due = start - 600;
    let at = |now, last| notices_due(&items, now, 10, last, &[]);
    assert_eq!(at(due - 1, Some(due - 60)), []);
    let n = at(due, Some(due - 60));
    assert_eq!(n.len(), 1, "never for a whole day");
    assert!(n[0].sounds);
    assert_eq!(n[0].seconds, 600 + 300);
    // Already told; the notice off.
    assert_eq!(
        notices_due(&items, due + 60, 10, Some(due), &[n[0].id.clone()]),
        []
    );
    assert_eq!(notices_due(&items, due, 0, Some(due - 60), &[]), []);
    // After a restart, or for one made in the meantime: the card alone. Begun: nothing.
    assert!(!at(due + 60, None)[0].sounds);
    assert!(!at(due + 60, Some(due + 30))[0].sounds);
    assert_eq!(at(start, Some(due)), []);
}

#[test]
fn a_cancelled_appointment_takes_its_notice_away() {
    let start = MON + 15 * H;
    let mut a = Agenda {
        lead: 10,
        ..Default::default()
    };
    assert_eq!(a.look(start - 700).0, [], "not read yet");
    a.items = Some(vec![ev(start, start + H, "dentist")]);
    a.look(start - 660);
    let (due, gone) = a.look(start - 600);
    assert_eq!((due.len(), gone.len()), (1, 0));
    assert!(due[0].sounds);
    assert_eq!(a.look(start - 540), (vec![], vec![]));
    // Moved by five minutes: another appointment, and the old card goes.
    a.items = Some(vec![ev(start + 300, start + H, "dentist")]);
    let (moved, gone) = a.look(start - 480);
    assert_eq!(gone, [due[0].id.clone()]);
    assert_eq!(moved.len(), 0, "not due yet");
    let (again, _) = a.look(start - 300);
    assert!(again.len() == 1 && again[0].sounds);
    // Begun and left out by the brain: its card stays its five minutes.
    a.items = Some(vec![]);
    assert_eq!(a.look(start + 360), (vec![], vec![]));
}

/// "Nothing" is said only of a calendar that was read.
#[test]
fn what_an_empty_page_says() {
    let l = english();
    let mut a = Agenda::default();
    assert_eq!(a.empty(&l, false), "");
    assert_eq!(a.note(&l, &utc), l.text("agenda_offline"));
    a.brain(true, MON);
    a.link(true, MON);
    assert_eq!(a.empty(&l, true), l.text("agenda_reading"));
    assert_eq!(a.empty(&l, false), l.text("agenda_no_calendars"));
    a.items = Some(vec![]);
    assert_eq!(a.empty(&l, true), l.text("agenda_empty"));
    assert_eq!(a.note(&l, &utc), "");
    a.link(false, MON + 10 * H + 40 * 60);
    a.link(false, MON + 12 * H);
    assert!(a.note(&l, &utc).contains("10:40"));
    a.link(true, MON + 13 * H);
    assert_eq!(a.note(&l, &utc), "");
    // The brain reads the calendars: without it nothing is up to date either.
    a.brain(false, MON + 14 * H);
    a.link(false, MON + 15 * H);
    a.link(true, MON + 16 * H);
    assert!(a.note(&l, &utc).contains("14:00"));
}

#[test]
fn the_notice_steps_through_its_leads() {
    assert_eq!(
        (step(0, -1), step(0, 1), step(60, 1), step(7, 1)),
        (0, 5, 60, 5)
    );
    for l in LEADS {
        assert_eq!(lead_from_key(&lead_key(l)), Some(l));
    }
    assert_eq!(lead_from_key("7"), None);
}
