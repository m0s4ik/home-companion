// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The slot vocabularies of each language: every spoken form of a duration, a time of day and a
//! percentage, with its value. A grammar template like "metti un timer di {duration}" expands
//! to one phrase per entry. Kept finite on purpose: Vosk's closed grammar is a list of phrases.

/// The values a slot can take, each with all its spoken forms.
#[derive(Debug, Clone, Default)]
pub struct Slots {
    /// "dodici minuti e mezzo" → 750 s.
    pub durations: Vec<(String, u64)>,
    /// With its preposition: "alle sette e mezza" → (7, 30), "all'una di notte" → (1, 0).
    pub times: Vec<(String, (u8, u8))>,
    /// "cinquanta per cento", "cinquanta" → 50.
    pub percents: Vec<(String, u8)>,
    /// The `durations` in whole minutes up to three hours ("dieci minuti", "un'ora e mezza"):
    /// the `{whole_duration}` slot, for templates multiplied by other slots (a named timer, do
    /// not disturb) where every second would make the grammar too big for Vosk.
    pub whole_durations: Vec<(String, u64)>,
    /// The `{sleep}` slot: the background sounds' sleep timer, only the [`SLEEP_MINUTES`]
    /// ("mezz'ora", "un'ora", "novanta minuti").
    pub sleep: Vec<(String, u64)>,
    /// The `{snooze}` slot: [`SNOOZE_MINUTES`] ("dieci minuti").
    pub snooze: Vec<(String, u64)>,
    /// The `{time:of}` slot: the `times` in steps of five minutes, as an alarm that is there is
    /// named ("delle sette e mezza", "at half past seven"). Italian and English only. Without
    /// those that are only of the morning: who says "delle sette" may mean 19:00.
    pub times_of: Vec<(String, (u8, u8))>,
    /// The `{time:five}` slot: the `times` in steps of five minutes, said as they are ("alle sette e
    /// mezza"), for templates that have others like them. Italian and English only.
    pub times_five: Vec<(String, (u8, u8))>,
}

/// How long a ringing alarm is put off by voice, in minutes: what the settings offer (the body's
/// `alarms::SNOOZES`, a test there keeps them the same).
pub const SNOOZE_MINUTES: [u32; 3] = [5, 10, 15];

fn snooze(number: fn(u32) -> String, minutes: &str) -> Vec<(String, u64)> {
    (SNOOZE_MINUTES.iter())
        .map(|m| (format!("{} {minutes}", number(*m)), *m as u64 * 60))
        .collect()
}

/// The times in steps of five minutes (none that ends in `morning`), with `name` for how each is said of an alarm.
fn times_of(
    times: &[(String, (u8, u8))],
    morning: &[&str],
    name: impl Fn(&str) -> String,
) -> Vec<(String, (u8, u8))> {
    (times.iter())
        .filter(|(s, (h, m))| m % 5 == 0 && !(*h < 12 && morning.iter().any(|p| s.ends_with(p))))
        .map(|(s, t)| (name(s), *t))
        .collect()
}

/// The background sounds' sleep timer by voice: the choices the screen offers (the body's
/// `ui::sounds_view::TIMER_CHOICES`, a test there keeps them the same).
pub const SLEEP_MINUTES: [u32; 3] = [30, 60, 90];

/// The durations of [`SLEEP_MINUTES`], plus "<n> <minutes>" for each when the durations do not
/// already have it ("sessanta minuti", "ninety minutes": no duration says those).
fn sleep(
    durations: &[(String, u64)],
    number: fn(u32) -> String,
    minutes: &str,
) -> Vec<(String, u64)> {
    let mut out: Vec<(String, u64)> = durations
        .iter()
        .filter(|(_, v)| SLEEP_MINUTES.iter().any(|m| *m as u64 * 60 == *v))
        .cloned()
        .collect();
    for m in SLEEP_MINUTES {
        let p = format!("{} {minutes}", number(m));
        if !out.iter().any(|(s, _)| *s == p) {
            out.push((p, m as u64 * 60));
        }
    }
    out
}

/// Whole minutes up to three hours; past an hour, quarters only.
fn whole(durations: &[(String, u64)]) -> Vec<(String, u64)> {
    durations
        .iter()
        .filter(|(_, v)| *v % 60 == 0 && *v <= 3 * 3600 && (*v < 3600 || *v % 900 == 0))
        .cloned()
        .collect()
}

/// The slots of a language ("it", "en", "nl", "de"); None for a language without reflexes.
pub fn for_language(code: &str) -> Option<Slots> {
    match code {
        "it" => Some(italian()),
        "en" => Some(english()),
        "nl" => Some(dutch()),
        "de" => Some(german()),
        _ => None,
    }
}

// ---- Italian ------------------------------------------------------------------------------

const IT_UNITS: [&str; 20] = [
    "zero",
    "uno",
    "due",
    "tre",
    "quattro",
    "cinque",
    "sei",
    "sette",
    "otto",
    "nove",
    "dieci",
    "undici",
    "dodici",
    "tredici",
    "quattordici",
    "quindici",
    "sedici",
    "diciassette",
    "diciotto",
    "diciannove",
];

const IT_TENS: [&str; 10] = [
    "",
    "",
    "venti",
    "trenta",
    "quaranta",
    "cinquanta",
    "sessanta",
    "settanta",
    "ottanta",
    "novanta",
];

/// 0..=100 in Italian words: "ventuno", "ventotto", "trentatré", "cento".
pub fn it_number(n: u32) -> String {
    match n {
        0..=19 => IT_UNITS[n as usize].to_string(),
        100 => "cento".to_string(),
        20..=99 => {
            let tens = IT_TENS[(n / 10) as usize];
            let u = n % 10;
            if u == 0 {
                return tens.to_string();
            }
            // The tens lose their last vowel before "uno" and "otto"; "tre" takes the accent.
            let tens = if u == 1 || u == 8 {
                &tens[..tens.len() - 1]
            } else {
                tens
            };
            let unit = if u == 3 { "tré" } else { IT_UNITS[u as usize] };
            format!("{tens}{unit}")
        }
        _ => n.to_string(),
    }
}

fn italian() -> Slots {
    let w = it_number;
    let mut d: Vec<(String, u64)> = Vec::new();
    // Seconds.
    for n in 2..=59 {
        d.push((format!("{} secondi", w(n)), n as u64));
    }
    // Minutes, half minutes, a few "N minuti e S secondi".
    d.push(("un minuto".into(), 60));
    d.push(("un minuto e mezzo".into(), 90));
    for n in 2..=59 {
        d.push((format!("{} minuti", w(n)), n as u64 * 60));
        d.push((format!("{} minuti e mezzo", w(n)), n as u64 * 60 + 30));
    }
    for s in [10u32, 15, 20, 30, 40, 45, 50] {
        d.push((format!("un minuto e {} secondi", w(s)), 60 + s as u64));
        for n in 2..=9 {
            d.push((
                format!("{} minuti e {} secondi", w(n), w(s)),
                n as u64 * 60 + s as u64,
            ));
        }
    }
    // Hours and their parts.
    d.push(("mezz'ora".into(), 1800));
    d.push(("un quarto d'ora".into(), 900));
    d.push(("tre quarti d'ora".into(), 2700));
    d.push(("un'ora".into(), 3600));
    d.push(("un'ora e mezza".into(), 5400));
    d.push(("un'ora e un quarto".into(), 4500));
    d.push(("un'ora e un minuto".into(), 3660));
    for m in 2..=59 {
        d.push((format!("un'ora e {} minuti", w(m)), 3600 + m as u64 * 60));
    }
    for h in 2..=12 {
        d.push((format!("{} ore", w(h)), h as u64 * 3600));
        d.push((format!("{} ore e mezza", w(h)), h as u64 * 3600 + 1800));
    }
    for h in 2..=3 {
        for m in [5u32, 10, 15, 20, 25, 30, 40, 45, 50] {
            d.push((
                format!("{} ore e {} minuti", w(h), w(m)),
                h as u64 * 3600 + m as u64 * 60,
            ));
        }
    }

    // Times of day, with the preposition ("alle", "all'", "a").
    let hour = |h: u32| -> String {
        match h {
            1 => "all'una".into(),
            _ => format!("alle {}", w(h)),
        }
    };
    let mut t: Vec<(String, (u8, u8))> = Vec::new();
    let mut push_time = |s: String, h: u32, m: u32| t.push((s, ((h % 24) as u8, m as u8)));
    for h in 1..=23u32 {
        let base = hour(h);
        push_time(base.clone(), h, 0);
        push_time(format!("{base} in punto"), h, 0);
        push_time(format!("{base} e mezza"), h, 30);
        push_time(format!("{base} e mezzo"), h, 30);
        push_time(format!("{base} e un quarto"), h, 15);
        push_time(format!("{base} meno un quarto"), (h + 23) % 24, 45);
        for m in 1..=59 {
            push_time(format!("{base} e {}", w(m)), h, m);
        }
        for m in [5u32, 10, 20] {
            push_time(format!("{base} meno {}", w(m)), (h + 23) % 24, 60 - m);
        }
    }
    // Midnight and noon.
    for (word, h) in [("a mezzanotte", 0u32), ("a mezzogiorno", 12)] {
        push_time(word.to_string(), h, 0);
        push_time(format!("{word} e mezza"), h, 30);
        push_time(format!("{word} e un quarto"), h, 15);
        push_time(format!("{word} meno un quarto"), (h + 23) % 24, 45);
    }
    // The 12-hour forms with a part of the day: "alle sette di sera" = 19:00.
    for h in 1..=12u32 {
        let base = hour(h);
        for (suffix, m, back) in [
            ("", 0u32, false),
            (" e mezza", 30, false),
            (" e un quarto", 15, false),
            (" meno un quarto", 45, true),
        ] {
            let at = if back { (h + 11) % 12 } else { h % 12 };
            // "Alle dodici di mattina" is not said (noon is "mezzogiorno"); "meno un quarto" is fine.
            let mut parts = Vec::new();
            if h != 12 || back {
                parts.push((" di mattina", at));
            }
            if (1..=11).contains(&h) {
                parts.push((" di sera", at + 12));
            }
            if (1..=7).contains(&h) {
                parts.push((" del pomeriggio", at + 12));
            }
            if (9..=12).contains(&h) {
                parts.push((" di notte", if h == 12 && !back { 0 } else { at + 12 }));
            } else if (1..=5).contains(&h) {
                parts.push((" di notte", at));
            }
            for (part, hh) in parts {
                push_time(format!("{base}{suffix}{part}"), hh, m);
            }
        }
    }

    let mut p: Vec<(String, u8)> = Vec::new();
    for n in 0..=100u32 {
        p.push((format!("{} per cento", w(n)), n as u8));
        p.push((w(n), n as u8));
    }
    Slots {
        whole_durations: whole(&d),
        sleep: sleep(&d, it_number, "minuti"),
        snooze: snooze(it_number, "minuti"),
        times_five: times_of(&t, &[], str::to_string),
        times_of: times_of(&t, &[" di mattina", " di notte"], |s| {
            // "alle sette", "all'una", "a mezzanotte".
            match (s.strip_prefix("all"), s.strip_prefix("a ")) {
                (Some(rest), _) => format!("dell{rest}"),
                (_, Some(rest)) => format!("di {rest}"),
                _ => s.to_string(),
            }
        }),
        durations: d,
        times: t,
        percents: p,
    }
}

// ---- English ------------------------------------------------------------------------------

const EN_UNITS: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];

const EN_TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

/// 0..=100 in English words as Vosk writes them ("twenty one", "one hundred").
pub fn en_number(n: u32) -> String {
    match n {
        0..=19 => EN_UNITS[n as usize].to_string(),
        100 => "one hundred".to_string(),
        20..=99 => {
            let tens = EN_TENS[(n / 10) as usize];
            match n % 10 {
                0 => tens.to_string(),
                u => format!("{tens} {}", EN_UNITS[u as usize]),
            }
        }
        _ => n.to_string(),
    }
}

fn english() -> Slots {
    let w = en_number;
    let mut d: Vec<(String, u64)> = Vec::new();
    for n in 2..=59 {
        d.push((format!("{} seconds", w(n)), n as u64));
    }
    d.push(("one minute".into(), 60));
    d.push(("a minute".into(), 60));
    d.push(("a minute and a half".into(), 90));
    d.push(("one and a half minutes".into(), 90));
    for n in 2..=59 {
        d.push((format!("{} minutes", w(n)), n as u64 * 60));
        d.push((format!("{} and a half minutes", w(n)), n as u64 * 60 + 30));
    }
    d.push(("half an hour".into(), 1800));
    d.push(("a quarter of an hour".into(), 900));
    d.push(("an hour".into(), 3600));
    d.push(("one hour".into(), 3600));
    d.push(("an hour and a half".into(), 5400));
    for h in 2..=12 {
        d.push((format!("{} hours", w(h)), h as u64 * 3600));
    }

    let mut t: Vec<(String, (u8, u8))> = Vec::new();
    for h in 1..=12u32 {
        let base = format!("at {}", w(h));
        // (phrase, minute, back): `back` = a quarter before the named hour.
        let mut forms: Vec<(String, u32, bool)> = vec![
            (base.clone(), 0, false),
            (format!("{base} o'clock"), 0, false),
            (format!("at half past {}", w(h)), 30, false),
            (format!("at quarter past {}", w(h)), 15, false),
            (format!("at a quarter past {}", w(h)), 15, false),
            (format!("at quarter to {}", w(h)), 0, true),
            (format!("at a quarter to {}", w(h)), 0, true),
        ];
        for m in 1..=59 {
            let mw = if m < 10 { format!("oh {}", w(m)) } else { w(m) };
            forms.push((format!("{base} {mw}"), m, false));
        }
        // The named hour on the 24-hour clock for each part of the day: bare and "in the morning"
        // keep it, "in the afternoon/evening" add 12. Twelve is noon, bare or "in the afternoon";
        // "twelve in the morning/evening" is ambiguous and not generated.
        let parts: [(&str, Option<u32>); 4] = if h == 12 {
            [
                ("", Some(12)),
                (" in the morning", None),
                (" in the afternoon", Some(12)),
                (" in the evening", None),
            ]
        } else {
            [
                ("", Some(h)),
                (" in the morning", Some(h)),
                (" in the afternoon", Some(h + 12)),
                (" in the evening", Some(h + 12)),
            ]
        };
        for (s, m, back) in forms {
            for (part, at) in parts {
                let Some(at) = at else { continue };
                let total = (at * 60 + m + 24 * 60 - if back { 15 } else { 0 }) % (24 * 60);
                t.push((
                    format!("{s}{part}"),
                    ((total / 60) as u8, (total % 60) as u8),
                ));
            }
        }
    }
    t.push(("at midnight".into(), (0, 0)));
    t.push(("at noon".into(), (12, 0)));

    let mut p: Vec<(String, u8)> = Vec::new();
    for n in 0..=100u32 {
        p.push((format!("{} percent", w(n)), n as u8));
        p.push((w(n), n as u8));
    }
    Slots {
        whole_durations: whole(&d),
        sleep: sleep(&d, en_number, "minutes"),
        snooze: snooze(en_number, "minutes"),
        times_five: times_of(&t, &[], str::to_string),
        times_of: times_of(&t, &[" in the morning"], str::to_string),
        durations: d,
        times: t,
        percents: p,
    }
}

// ---- Dutch --------------------------------------------------------------------------------

const NL_UNITS: [&str; 20] = [
    "nul",
    "een",
    "twee",
    "drie",
    "vier",
    "vijf",
    "zes",
    "zeven",
    "acht",
    "negen",
    "tien",
    "elf",
    "twaalf",
    "dertien",
    "veertien",
    "vijftien",
    "zestien",
    "zeventien",
    "achttien",
    "negentien",
];

const NL_TENS: [&str; 10] = [
    "", "", "twintig", "dertig", "veertig", "vijftig", "zestig", "zeventig", "tachtig", "negentig",
];

/// 0..=100 in Dutch words as the Vosk model writes them: one word, "en" between the unit and
/// the tens, "ën" after a unit ending in "e" ("eenentwintig", "tweeëntwintig", "honderd").
pub fn nl_number(n: u32) -> String {
    match n {
        0..=19 => NL_UNITS[n as usize].to_string(),
        100 => "honderd".to_string(),
        20..=99 => {
            let tens = NL_TENS[(n / 10) as usize];
            match n % 10 {
                0 => tens.to_string(),
                u => {
                    let unit = NL_UNITS[u as usize];
                    let and = if unit.ends_with('e') { "ën" } else { "en" };
                    format!("{unit}{and}{tens}")
                }
            }
        }
        _ => n.to_string(),
    }
}

fn dutch() -> Slots {
    let w = nl_number;
    let mut d: Vec<(String, u64)> = Vec::new();
    for n in 2..=59 {
        d.push((format!("{} seconden", w(n)), n as u64));
    }
    // Minutes, half minutes ("anderhalve minuut", "tweeënhalve minuut", "drie en een halve
    // minuut"), a few "N minuten en S seconden". The model has "tweeënhalve" but not
    // "drieënhalve" and up: those are said as three words.
    d.push(("een minuut".into(), 60));
    d.push(("één minuut".into(), 60));
    d.push(("anderhalve minuut".into(), 90));
    d.push(("tweeënhalve minuut".into(), 150));
    for n in 2..=59 {
        d.push((format!("{} minuten", w(n)), n as u64 * 60));
        d.push((format!("{} en een halve minuut", w(n)), n as u64 * 60 + 30));
    }
    for s in [10u32, 15, 20, 30, 40, 45, 50] {
        d.push((format!("een minuut en {} seconden", w(s)), 60 + s as u64));
        for n in 2..=9 {
            d.push((
                format!("{} minuten en {} seconden", w(n), w(s)),
                n as u64 * 60 + s as u64,
            ));
        }
    }
    // Hours and their parts. "Twee uur" is a duration here and a time of day only with "om".
    d.push(("een kwartier".into(), 900));
    d.push(("drie kwartier".into(), 2700));
    d.push(("een half uur".into(), 1800));
    d.push(("een halfuur".into(), 1800));
    d.push(("een uur".into(), 3600));
    d.push(("één uur".into(), 3600));
    d.push(("anderhalf uur".into(), 5400));
    d.push(("een uur en een kwartier".into(), 4500));
    d.push(("een uur en een minuut".into(), 3660));
    for m in 2..=59 {
        d.push((format!("een uur en {} minuten", w(m)), 3600 + m as u64 * 60));
    }
    for h in 2..=12 {
        d.push((format!("{} uur", w(h)), h as u64 * 3600));
        d.push((format!("{} en een half uur", w(h)), h as u64 * 3600 + 1800));
    }
    // The one-word forms the model knows.
    for (word, h) in [
        ("tweeënhalf", 2u64),
        ("drieënhalf", 3),
        ("vierenhalf", 4),
        ("vijfenhalf", 5),
    ] {
        d.push((format!("{word} uur"), h * 3600 + 1800));
    }
    for h in 2..=3 {
        for m in [5u32, 10, 15, 20, 25, 30, 40, 45, 50] {
            d.push((
                format!("{} uur en {} minuten", w(h), w(m)),
                h as u64 * 3600 + m as u64 * 60,
            ));
        }
    }

    // Times of day, with "om". The 24-hour clock: "om negentien uur", "om zeven uur dertig".
    let mut t: Vec<(String, (u8, u8))> = Vec::new();
    for h in 13..=23u32 {
        t.push((format!("om {} uur", w(h)), (h as u8, 0)));
    }
    for h in 0..=23u32 {
        for m in 1..=59u32 {
            t.push((format!("om {} uur {}", w(h), w(m)), (h as u8, m as u8)));
        }
    }
    t.push(("om middernacht".into(), (0, 0)));
    // The 12-hour clock names an hour H and counts from it, "half H" being half an hour BEFORE
    // H: "om half acht" = 7:30, "om vijf voor half acht" = 7:25, "om tien over half acht" = 7:40,
    // "om kwart voor acht" = 7:45. A part of the day says which H: bare and "'s ochtends" keep
    // it, "'s middags" and "'s avonds" add 12, "'s nachts" keeps it (and makes twaalf 0).
    for h in 1..=12u32 {
        let hw = w(h);
        // (phrase, minutes from the named hour)
        let mut forms: Vec<(String, i32)> = vec![
            (format!("om {hw} uur"), 0),
            (format!("om half {hw}"), -30),
            (format!("om kwart over {hw}"), 15),
            (format!("om kwart voor {hw}"), -15),
            (format!("om kwart over half {hw}"), -15),
            (format!("om kwart voor half {hw}"), -45),
        ];
        // Five and ten only (what an alarm is set to); any other minute through the 24-hour
        // form above: every time here is multiplied by the alarm phrases in Vosk's grammar.
        for m in [5i32, 10] {
            let mw = w(m as u32);
            forms.push((format!("om {mw} over {hw}"), m));
            forms.push((format!("om {mw} voor {hw}"), -m));
            forms.push((format!("om {mw} over half {hw}"), m - 30));
            forms.push((format!("om {mw} voor half {hw}"), -m - 30));
        }
        // The named hour on the 24-hour clock for each part of the day; None = not said.
        let parts: [(&str, Option<u32>); 6] = [
            ("", Some(h)),
            (" 's ochtends", (h <= 11).then_some(h)),
            (" 's morgens", (h <= 11).then_some(h)),
            (
                " 's middags",
                if h == 12 {
                    Some(12)
                } else {
                    (h <= 6).then_some(h + 12)
                },
            ),
            (" 's avonds", (5..=11).contains(&h).then_some(h + 12)),
            (
                " 's nachts",
                match h {
                    12 => Some(0),
                    1..=5 => Some(h),
                    10 | 11 => Some(h + 12),
                    _ => None,
                },
            ),
        ];
        for (s, offset) in &forms {
            for (part, at) in parts {
                let Some(at) = at else { continue };
                let total = (at as i32 * 60 + offset).rem_euclid(24 * 60);
                t.push((
                    format!("{s}{part}"),
                    ((total / 60) as u8, (total % 60) as u8),
                ));
            }
        }
    }

    let mut p: Vec<(String, u8)> = Vec::new();
    for n in 0..=100u32 {
        p.push((format!("{} procent", w(n)), n as u8));
        p.push((w(n), n as u8));
    }
    Slots {
        whole_durations: whole(&d),
        sleep: sleep(&d, nl_number, "minuten"),
        snooze: snooze(nl_number, "minuten"),
        times_of: Vec::new(),
        times_five: Vec::new(),
        durations: d,
        times: t,
        percents: p,
    }
}

// ---- German -------------------------------------------------------------------------------

const DE_UNITS: [&str; 20] = [
    "null",
    "eins",
    "zwei",
    "drei",
    "vier",
    "fünf",
    "sechs",
    "sieben",
    "acht",
    "neun",
    "zehn",
    "elf",
    "zwölf",
    "dreizehn",
    "vierzehn",
    "fünfzehn",
    "sechzehn",
    "siebzehn",
    "achtzehn",
    "neunzehn",
];

const DE_TENS: [&str; 10] = [
    "", "", "zwanzig", "dreißig", "vierzig", "fünfzig", "sechzig", "siebzig", "achtzig", "neunzig",
];

/// 0..=100 in German words as Vosk writes them ("einundzwanzig", "dreißig", "hundert").
pub fn de_number(n: u32) -> String {
    match n {
        0..=19 => DE_UNITS[n as usize].to_string(),
        100 => "hundert".to_string(),
        20..=99 => {
            let tens = DE_TENS[(n / 10) as usize];
            match n % 10 {
                0 => tens.to_string(),
                1 => format!("einund{tens}"),
                u => format!("{}und{tens}", DE_UNITS[u as usize]),
            }
        }
        _ => n.to_string(),
    }
}

/// The hour of a clock time: "ein" before "uhr" ("um ein uhr"), "eins" everywhere else
/// ("um halb eins", "um eins").
fn de_hour(h: u32, before_uhr: bool) -> String {
    match (h, before_uhr) {
        (1, true) => "ein".to_string(),
        _ => de_number(h),
    }
}

fn german() -> Slots {
    let w = de_number;
    let mut d: Vec<(String, u64)> = Vec::new();
    // Seconds.
    for n in 2..=59 {
        d.push((format!("{} sekunden", w(n)), n as u64));
    }
    // Minutes, a minute and a half, "zweieinhalb minuten", a few "N minuten und S sekunden".
    d.push(("eine minute".into(), 60));
    d.push(("anderthalb minuten".into(), 90));
    d.push(("eineinhalb minuten".into(), 90));
    for n in 2..=59 {
        d.push((format!("{} minuten", w(n)), n as u64 * 60));
    }
    for n in 2..=9 {
        d.push((format!("{}einhalb minuten", w(n)), n as u64 * 60 + 30));
    }
    for s in [10u32, 15, 20, 30, 40, 45, 50] {
        d.push((format!("eine minute und {} sekunden", w(s)), 60 + s as u64));
        for n in 2..=9 {
            d.push((
                format!("{} minuten und {} sekunden", w(n), w(s)),
                n as u64 * 60 + s as u64,
            ));
        }
    }
    // Hours and their parts.
    d.push(("eine halbe stunde".into(), 1800));
    d.push(("eine viertelstunde".into(), 900));
    d.push(("eine dreiviertelstunde".into(), 2700));
    d.push(("eine stunde".into(), 3600));
    d.push(("anderthalb stunden".into(), 5400));
    d.push(("eineinhalb stunden".into(), 5400));
    d.push(("eine stunde und eine minute".into(), 3660));
    for m in 2..=59 {
        d.push((
            format!("eine stunde und {} minuten", w(m)),
            3600 + m as u64 * 60,
        ));
    }
    for h in 2..=12 {
        d.push((format!("{} stunden", w(h)), h as u64 * 3600));
    }
    for h in 2..=11 {
        d.push((format!("{}einhalb stunden", w(h)), h as u64 * 3600 + 1800));
    }
    for h in 2..=3 {
        for m in [5u32, 10, 15, 20, 25, 30, 40, 45, 50] {
            d.push((
                format!("{} stunden und {} minuten", w(h), w(m)),
                h as u64 * 3600 + m as u64 * 60,
            ));
        }
    }

    // Times of day, with the preposition "um".
    let mut t: Vec<(String, (u8, u8))> = Vec::new();
    let mut add = |s: String, minutes: i32| {
        let m = minutes.rem_euclid(24 * 60) as u32;
        t.push((s, ((m / 60) as u8, (m % 60) as u8)));
    };
    // The 24-hour clock past noon, and midnight: "um neunzehn uhr dreißig", "um null uhr zehn".
    for h in (13..=23u32).chain([0u32]) {
        let hw = w(h);
        add(format!("um {hw} uhr"), h as i32 * 60);
        if h != 0 {
            add(format!("um {hw}"), h as i32 * 60);
        }
        for m in 1..=59u32 {
            add(format!("um {hw} uhr {}", w(m)), (h * 60 + m) as i32);
            if m < 10 {
                add(format!("um {hw} uhr null {}", w(m)), (h * 60 + m) as i32);
            }
        }
    }
    // The 12-hour clock: the named hour, an offset in minutes from it, and the part of the day.
    // "um halb sieben" is 6:30 (half an hour before the named hour); bare, the morning hour is
    // meant, and twelve is noon.
    for h12 in 1..=12u32 {
        let hu = de_hour(h12, true);
        let hs = de_hour(h12, false);
        // (phrase, offset in minutes, whether the parts of the day are generated for it)
        let mut forms: Vec<(String, i32, bool)> = vec![
            (format!("{hu} uhr"), 0, true),
            (hs.clone(), 0, true),
            (format!("halb {hs}"), -30, true),
            (format!("viertel nach {hs}"), 15, true),
            (format!("viertel vor {hs}"), -15, true),
            (format!("dreiviertel {hs}"), -15, true),
            (format!("fünf nach {hs}"), 5, true),
            (format!("zehn nach {hs}"), 10, true),
            (format!("zwanzig nach {hs}"), 20, true),
            (format!("fünf vor {hs}"), -5, true),
            (format!("zehn vor {hs}"), -10, true),
            (format!("zwanzig vor {hs}"), -20, true),
            (format!("fünf vor halb {hs}"), -35, true),
            (format!("fünf nach halb {hs}"), -25, true),
        ];
        for m in 1..=59u32 {
            forms.push((format!("{hu} uhr {}", w(m)), m as i32, m % 5 == 0));
            if m < 10 {
                forms.push((format!("{hu} uhr null {}", w(m)), m as i32, false));
            }
        }
        // The 24-hour hour of the named hour for each part of the day (None: not meant).
        let at = |part: &str| -> Option<u32> {
            match part {
                "" => Some(h12),
                " morgens" | " früh" | " vormittags" => (h12 != 12).then_some(h12),
                " mittags" => match h12 {
                    12 => Some(12),
                    1 => Some(13),
                    _ => None,
                },
                " nachmittags" => (1..=6).contains(&h12).then_some(h12 + 12),
                " abends" => (4..=11).contains(&h12).then_some(h12 + 12),
                " nachts" => match h12 {
                    12 => Some(24),
                    1..=5 => Some(h12),
                    9..=11 => Some(h12 + 12),
                    _ => None,
                },
                _ => None,
            }
        };
        for (phrase, offset, parted) in forms {
            for part in [
                "",
                " morgens",
                " früh",
                " vormittags",
                " mittags",
                " nachmittags",
                " abends",
                " nachts",
            ] {
                if !part.is_empty() && !parted {
                    continue;
                }
                let Some(hour) = at(part) else { continue };
                add(format!("um {phrase}{part}"), hour as i32 * 60 + offset);
            }
        }
    }
    // Midnight and noon.
    add("um mitternacht".into(), 0);
    add("um mittag".into(), 12 * 60);

    let mut p: Vec<(String, u8)> = Vec::new();
    for n in 0..=100u32 {
        p.push((format!("{} prozent", w(n)), n as u8));
        p.push((w(n), n as u8));
    }
    Slots {
        whole_durations: whole(&d),
        sleep: sleep(&d, de_number, "minuten"),
        snooze: snooze(de_number, "minuten"),
        times_of: Vec::new(),
        times_five: Vec::new(),
        durations: d,
        times: t,
        percents: p,
    }
}

#[cfg(test)]
mod tests;
