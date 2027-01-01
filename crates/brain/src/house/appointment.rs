// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The question before an appointment is written in a calendar. It is all the user has to catch a
//! day or an hour the model got wrong, and nothing can take the appointment back: so it always
//! says the day of the week, the date, the time and the calendar.

use super::{Lang, date_text, quoted, weekday_name};
use crate::calendar::{NewEvent, Span};
use crate::later::Zone;

const DAY: i64 = 86_400;

fn clock(second: i64) -> String {
    format!("{}:{:02}", second / 3600, second % 3600 / 60)
}

/// "alle 15:00", "all'1:00"; `prefix`: before a vowel and not.
fn it_clock(prefix: (&str, &str), second: i64) -> String {
    let clock = clock(second);
    if second / 3600 == 1 {
        format!("{}{clock}", prefix.1)
    } else {
        format!("{} {clock}", prefix.0)
    }
}

/// "giovedì 7 gennaio", "Thursday, January 7", "donderdag 7 januari", "Donnerstag, dem 7. Januar",
/// with the year when it is not this one.
fn day_text(day: i64, today: i64, lang: Lang) -> String {
    let weekday = weekday_name(day + 3, lang);
    let date = date_text(day, today, lang);
    match lang {
        Lang::It | Lang::Nl => format!("{weekday} {date}"),
        Lang::En => format!("{weekday}, {date}"),
        Lang::De => format!("{weekday}, dem {date}"),
    }
}

/// When it is, inside a sentence. An hour's length goes without saying; any other end is said.
fn span_text(span: &Span, now: i64, zone: Zone, lang: Lang) -> String {
    let local = |t: i64| t + zone(t);
    let today = local(now).div_euclid(DAY);
    let day = |d: i64| day_text(d, today, lang);
    let all_day = lang.pick("tutto il giorno", "all day", "de hele dag", "ganztägig");
    match *span {
        Span::Days { first, last } if first == last => {
            let on = lang.pick("", "on ", "op ", "am ");
            format!("{on}{}, {all_day},", day(first))
        }
        Span::Days { first, last } => {
            let (first, last) = (day(first), day(last));
            match lang {
                Lang::It => format!("da {first} a {last}, {all_day},"),
                Lang::En => format!("from {first} to {last}, {all_day},"),
                Lang::Nl => format!("van {first} tot en met {last}, {all_day},"),
                Lang::De => format!("von {first}, bis {last}, {all_day},"),
            }
        }
        Span::Timed { start, end } => {
            let split = |t: i64| (local(t).div_euclid(DAY), local(t).rem_euclid(DAY));
            let ((d1, s1), (d2, s2)) = (split(start), split(end));
            let (day1, day2, from, to) = (day(d1), day(d2), clock(s1), clock(s2));
            let at = |s| it_clock(("alle", "all'"), s);
            if end - start == 3600 {
                return match lang {
                    Lang::It => format!("{day1} {}", at(s1)),
                    Lang::En => format!("on {day1} at {from}"),
                    Lang::Nl => format!("op {day1} om {from}"),
                    Lang::De => format!("am {day1}, um {from} Uhr"),
                };
            }
            if d1 == d2 {
                return match lang {
                    Lang::It => {
                        format!("{day1} {} {}", it_clock(("dalle", "dall'"), s1), at(s2))
                    }
                    Lang::En => format!("on {day1} from {from} to {to}"),
                    Lang::Nl => format!("op {day1} van {from} tot {to}"),
                    Lang::De => format!("am {day1}, von {from} bis {to} Uhr"),
                };
            }
            match lang {
                Lang::It => format!("da {day1} {} a {day2} {}", at(s1), at(s2)),
                Lang::En => format!("from {day1} at {from} to {day2} at {to}"),
                Lang::Nl => format!("van {day1} om {from} tot {day2} om {to}"),
                Lang::De => format!("von {day1}, {from} Uhr bis {day2}, {to} Uhr"),
            }
        }
    }
}

/// The title between quotes the screen's fonts have.
fn titled(title: &str, lang: Lang) -> String {
    match lang {
        Lang::It => quoted(title, lang),
        _ => format!("\"{title}\""),
    }
}

/// "Aggiungo «Dentista» giovedì 7 gennaio alle 15:00 nel calendario Famiglia?"
pub fn event_question(new: &NewEvent, now: i64, zone: Zone, lang: Lang) -> String {
    let (title, calendar) = (titled(&new.title, lang), &new.calendar_name);
    let when = span_text(&new.span, now, zone, lang);
    match lang {
        Lang::It => format!("Aggiungo {title} {when} nel calendario {calendar}?"),
        Lang::En => format!("Add {title} {when} to the calendar {calendar}?"),
        Lang::Nl => format!("{title} {when} in de agenda {calendar} zetten?"),
        Lang::De => format!("{title} {when} in den Kalender {calendar} eintragen?"),
    }
}

/// The same for a device that keeps to its room.
pub fn event_pin_text(new: &NewEvent, now: i64, zone: Zone, lang: Lang) -> String {
    let (title, calendar) = (titled(&new.title, lang), &new.calendar_name);
    let when = span_text(&new.span, now, zone, lang);
    match lang {
        Lang::It => {
            format!("Per aggiungere {title} {when} nel calendario {calendar} serve il PIN.")
        }
        Lang::En => format!("To add {title} {when} to the calendar {calendar}, the PIN is needed."),
        Lang::Nl => {
            format!("Om {title} {when} in de agenda {calendar} te zetten is de pincode nodig.")
        }
        Lang::De => {
            format!("Um {title} {when} in den Kalender {calendar} einzutragen, ist die PIN nötig.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-31 20:00 in Rome.
    const NOW: i64 = 1_798_743_600;
    /// Rome: the clocks go forward on 2027-03-28.
    fn rome(t: i64) -> i64 {
        if (1_806_195_600..1_824_944_400).contains(&t) {
            7200
        } else {
            3600
        }
    }

    fn at(day: i64, h: i64, m: i64) -> i64 {
        let wall = day * DAY + h * 3600 + m * 60;
        let t = wall - 3600;
        wall - rome(t)
    }

    fn new(span: Span) -> NewEvent {
        NewEvent {
            calendar: "calendar.family".into(),
            calendar_name: "Famiglia".into(),
            title: "Dentista".into(),
            span,
        }
    }

    fn both(span: Span) -> (String, String) {
        let n = new(span);
        (
            event_question(&n, NOW, &rome, Lang::It),
            event_question(&n, NOW, &rome, Lang::En),
        )
    }

    #[test]
    fn always_the_weekday_the_date_the_time_and_the_calendar() {
        // 2027-01-07, a Thursday.
        let d = 20_825;
        let timed = |s, e| Span::Timed { start: s, end: e };
        for (span, it, en) in [
            (
                timed(at(d, 15, 0), at(d, 16, 0)),
                "Aggiungo «Dentista» giovedì 7 gennaio 2027 alle 15:00 nel calendario Famiglia?",
                "Add \"Dentista\" on Thursday, January 7, 2027 at 15:00 to the calendar Famiglia?",
            ),
            (
                timed(at(d, 1, 0), at(d, 3, 30)),
                "Aggiungo «Dentista» giovedì 7 gennaio 2027 dall'1:00 alle 3:30 nel calendario Famiglia?",
                "Add \"Dentista\" on Thursday, January 7, 2027 from 1:00 to 3:30 to the calendar Famiglia?",
            ),
            (
                timed(at(d, 22, 0), at(d + 1, 1, 0)),
                "Aggiungo «Dentista» da giovedì 7 gennaio 2027 alle 22:00 a venerdì 8 gennaio 2027 all'1:00 nel calendario Famiglia?",
                "Add \"Dentista\" from Thursday, January 7, 2027 at 22:00 to Friday, January 8, 2027 at 1:00 to the calendar Famiglia?",
            ),
            (
                Span::Days { first: d, last: d },
                "Aggiungo «Dentista» giovedì 7 gennaio 2027, tutto il giorno, nel calendario Famiglia?",
                "Add \"Dentista\" on Thursday, January 7, 2027, all day, to the calendar Famiglia?",
            ),
            (
                Span::Days {
                    first: d,
                    last: d + 2,
                },
                "Aggiungo «Dentista» da giovedì 7 gennaio 2027 a sabato 9 gennaio 2027, tutto il giorno, nel calendario Famiglia?",
                "Add \"Dentista\" from Thursday, January 7, 2027 to Saturday, January 9, 2027, all day, to the calendar Famiglia?",
            ),
        ] {
            assert_eq!(both(span), (it.to_string(), en.to_string()));
        }
        // Summer time: the hour of that day.
        let (it, _) = both(timed(at(20_920, 9, 0), at(20_920, 10, 0)));
        assert!(it.contains("lunedì 12 aprile 2027 alle 9:00"), "{it}");
    }

    #[test]
    fn the_same_with_the_pin() {
        let n = new(Span::Days {
            first: 20_825,
            last: 20_825,
        });
        assert_eq!(
            event_pin_text(&n, NOW, &rome, Lang::It),
            "Per aggiungere «Dentista» giovedì 7 gennaio 2027, tutto il giorno, nel calendario Famiglia serve il PIN."
        );
        let pin = |lang| event_pin_text(&n, NOW, &rome, lang);
        assert_eq!(
            pin(Lang::Nl),
            "Om \"Dentista\" op donderdag 7 januari 2027, de hele dag, in de agenda Famiglia te zetten is de pincode nodig."
        );
        assert_eq!(
            pin(Lang::De),
            "Um \"Dentista\" am Donnerstag, dem 7. Januar 2027, ganztägig, in den Kalender Famiglia einzutragen, ist die PIN nötig."
        );
    }

    #[test]
    fn in_dutch_and_german() {
        let d = 20_825;
        let timed = |s, e| Span::Timed { start: s, end: e };
        for (span, nl, de) in [
            (
                timed(at(d, 15, 0), at(d, 16, 0)),
                "op donderdag 7 januari 2027 om 15:00",
                "am Donnerstag, dem 7. Januar 2027, um 15:00 Uhr",
            ),
            (
                timed(at(d, 1, 0), at(d, 3, 30)),
                "op donderdag 7 januari 2027 van 1:00 tot 3:30",
                "am Donnerstag, dem 7. Januar 2027, von 1:00 bis 3:30 Uhr",
            ),
            (
                timed(at(d, 22, 0), at(d + 1, 1, 0)),
                "van donderdag 7 januari 2027 om 22:00 tot vrijdag 8 januari 2027 om 1:00",
                "von Donnerstag, dem 7. Januar 2027, 22:00 Uhr bis Freitag, dem 8. Januar 2027, 1:00 Uhr",
            ),
            (
                Span::Days {
                    first: d,
                    last: d + 2,
                },
                "van donderdag 7 januari 2027 tot en met zaterdag 9 januari 2027, de hele dag,",
                "von Donnerstag, dem 7. Januar 2027, bis Samstag, dem 9. Januar 2027, ganztägig,",
            ),
        ] {
            let n = new(span);
            assert_eq!(
                event_question(&n, NOW, &rome, Lang::Nl),
                format!("\"Dentista\" {nl} in de agenda Famiglia zetten?")
            );
            assert_eq!(
                event_question(&n, NOW, &rome, Lang::De),
                format!("\"Dentista\" {de} in den Kalender Famiglia eintragen?")
            );
        }
    }
}
