// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Whether the user said a time, or asked to cancel.

use super::*;

/// Words that say a time or a while by themselves.
const TIMES: [&str; 4] = [
    // Italian
    "domani dopodomani domattina oggi stasera stanotte stamattina stamani stamane mattina mattino \
     pomeriggio serata mezzogiorno mezzanotte mezzora mezzoretta oretta ore minuto minuti secondi \
     giorni sere notti settimana settimane feriali tardi lunedì lunedi martedì martedi mercoledì \
     mercoledi giovedì giovedi venerdì venerdi sabato domenica",
    // English
    "tomorrow today tonight afternoon noon midday midnight hour hours minute minutes seconds later \
     mornings evenings nights days daily week weeks weekly weekday weekdays weekend weekends monday \
     tuesday wednesday thursday friday saturday sunday mondays tuesdays wednesdays thursdays \
     fridays saturdays sundays",
    // Dutch
    "morgen overmorgen vandaag vanavond vannacht vanochtend vanmorgen vanmiddag ochtend ochtends \
     middag middags avonds nachts middernacht uur uren uurtje minuut minuten seconden kwartier \
     kwartiertje straks dagen dagelijks werkdagen doordeweeks maandag dinsdag woensdag donderdag \
     vrijdag zaterdag zondag",
    // German
    "heute übermorgen früh morgens vormittag vormittags nachmittag nachmittags mittag mittags \
     abends nachts mitternacht uhr stunde stunden sekunden viertelstunde später tage tagen täglich \
     woche wochen wöchentlich werktags wochentags wochenende montag dienstag mittwoch donnerstag \
     freitag samstag sonntag",
];

/// The same in more words, "#" being a number: what "eight" or "night" need beside them to be a
/// time ("the two lamps", "the night light" and "ogni luce" are none).
const TIME_PHRASES: [&str; 4] = [
    "alle #|all una|dalle #|ore #|verso le #|dopo le #|entro le #|per le #|prima delle #|tra #|\
     fra #|tra poco|fra poco|# ora|un ora|mezz ora|mezza ora|quarto d ora|di sera|di notte|\
     di giorno|la sera|la notte|questa sera|questa notte|ogni sera|ogni notte|ogni giorno",
    "at #|at one|in #|by #|by one|until #|till #|before #|after #|around #|# am|# pm|# a m|# p m|\
     o clock|half past|quarter past|quarter to|at night|in the morning|in the evening|\
     in the night|this morning|this evening|every morning|every evening|every night|every day|\
     each morning|each evening|each night|each day",
    "om #|om één|over #|tegen #|rond #|vanaf #|na #|half #|kwart voor|kwart over|in de avond|\
     in de nacht|deze avond|deze nacht|elke avond|elke nacht|elke dag|iedere avond|iedere nacht|\
     iedere dag",
    "um #|um eins|gegen #|ab #|nach #|halb #|viertel nach|viertel vor|am abend|in der nacht|\
     diesen abend|diese nacht|jeden abend|jede nacht|jeden tag",
];

/// Whether a sentence says a time or a while ("at eight", "in ten minutes", "tomorrow"), in
/// Italian, English, Dutch or German. Only a brake on a model that plans what nobody asked for: it
/// is loose on purpose, a time refused is worse than one let through.
pub(super) fn names_a_time(text: &str) -> bool {
    let t = text.to_lowercase();
    // "20:30": the one number that is a time by itself.
    let digits = |s: Option<char>| s.is_some_and(|c| c.is_ascii_digit());
    let clock = |(i, _): (usize, &str)| {
        digits(t[..i].chars().next_back()) && digits(t[i + 1..].chars().next())
    };
    if t.match_indices(':').any(clock) {
        return true;
    }
    let t = t.replace('%', " % ").replace('°', " ° ");
    let words: Vec<&str> = t
        .split(|c: char| !c.is_alphanumeric() && c != '%' && c != '°')
        .filter(|w| !w.is_empty())
        .collect();
    let time = |w: &str| {
        let unit = w.trim_matches(|c: char| c.is_ascii_digit());
        // "8pm", "20h30", "30min"
        (digits(w.chars().next()) && ["am", "pm", "h", "u", "uhr", "uur", "min"].contains(&unit))
            || TIMES.iter().any(|l| l.split(' ').any(|k| k == w))
    };
    let phrase = |p: &str| {
        let p: Vec<&str> = p.split(' ').collect();
        (0..words.len()).any(|i| {
            words[i..].len() >= p.len()
                && p.iter()
                    .zip(&words[i..])
                    .all(|(p, w)| if *p == "#" { is_number(w) } else { p == w })
                && !(p.last() == Some(&"#") && is_measure(&words[i + p.len()..]))
        })
    };
    // "Eight and a half", to "when?".
    const AROUND: &str = "le e un una uno mezza quarto meno circa in punto one and a half quarter past \
         to about een één en over voor kwart eins und halb viertel vor nach dopo";
    let bare = |w: &&str| is_number(w) || AROUND.split(' ').any(|k| k == *w);
    words.iter().any(|w| time(w))
        || TIME_PHRASES.iter().any(|l| l.split('|').any(phrase))
        || (!words.is_empty() && words.iter().all(bare))
        // "Spegnila dopo".
        || words.last() == Some(&"dopo")
}

/// 0 to 59, in digits or in words, but for "one", which is also an article.
pub(crate) fn is_number(w: &str) -> bool {
    use reflex::slots::{de_number, en_number, it_number, nl_number};
    static WORDS: LazyLock<HashSet<String>> = LazyLock::new(|| {
        let all = |n| [it_number(n), en_number(n), nl_number(n), de_number(n)];
        (2..=59).flat_map(all).map(|w| fold(&w)).collect()
    });
    w.bytes().all(|b| b.is_ascii_digit()) || WORDS.contains(&fold(w))
}

/// Whatever its accents: "fünf" is "funf".
fn fold(w: &str) -> String {
    crate::intercom::words(w).concat()
}

/// A word that says a time by itself, or a number.
pub(crate) fn is_time(w: &str) -> bool {
    is_number(w) || TIMES.iter().any(|l| l.split(' ').any(|k| k == w))
}

/// What follows a number is a share or a temperature: "at 20%", "um 21 Grad".
fn is_measure(next: &[&str]) -> bool {
    const UNITS: &str = "% ° percent percento procent prozent gradi grado degrees degree graden graad \
         grad kelvin";
    next.first()
        .is_some_and(|w| UNITS.split(' ').any(|u| u == *w))
        || matches!(next, ["per", "cento" | "cent", ..])
}

/// Words of a request to take a command away, or to change it (the old one goes and a new one is
/// made): Italian, English, Dutch and German, a word's start is enough.
const ASK_CANCEL: [&str; 4] = [
    "annull|disdi|cancell|togli|rimuov|elimin|leva |lascia |non |ferma|basta|smett|disattiv|sposta|\
     cambi|modific|anticip|posticip|rimand|ritard|anzi|invece|meglio|facciamo",
    "cancel|remove|delete|call off|get rid|drop|scrap|clear|forget|never mind|nevermind|don't|\
     don’t|do not|not |no longer|stop|skip|undo|change|move|postpone|delay|push|earlier|instead|\
     rather|actually|better|make it",
    "annule|verwijder|schrap|haal|niet|geen|hoeft|laat maar|vergeet|wijzig|verander|verzet|verplaats|\
     verschuif|uitstel|stel uit|eerder|liever|toch|beter|maak er",
    "absag|abbrech|brich|storn|lösch|entfern|streich|nimm|nicht|kein|vergiss|änder|verschieb|\
     verleg|früher|später|lieber|doch|stattdessen|besser",
];

pub(super) fn asks_to_cancel(text: &str) -> bool {
    let t = text.to_lowercase();
    ASK_CANCEL.iter().any(|l| l.split('|').any(|w| t.contains(w)))
        // "Sag den Rollladen um acht ab".
        || t.trim_end_matches(|c: char| !c.is_alphanumeric()).ends_with(" ab")
}
