// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

    use super::*;

    fn value<T: Copy>(list: &[(String, T)], s: &str) -> Option<T> {
        list.iter().find(|(k, _)| k == s).map(|(_, v)| *v)
    }

    #[test]
    fn italian_numbers() {
        assert_eq!(it_number(1), "uno");
        assert_eq!(it_number(21), "ventuno");
        assert_eq!(it_number(23), "ventitré");
        assert_eq!(it_number(28), "ventotto");
        assert_eq!(it_number(40), "quaranta");
        assert_eq!(it_number(59), "cinquantanove");
        assert_eq!(it_number(100), "cento");
    }

    #[test]
    fn english_numbers() {
        assert_eq!(en_number(21), "twenty one");
        assert_eq!(en_number(100), "one hundred");
    }

    #[test]
    fn italian_durations() {
        let s = italian();
        let d = |x| value(&s.durations, x);
        assert_eq!(d("dieci minuti"), Some(600));
        assert_eq!(d("un minuto e mezzo"), Some(90));
        assert_eq!(d("dodici minuti e mezzo"), Some(750));
        assert_eq!(d("un'ora"), Some(3600));
        assert_eq!(d("trenta secondi"), Some(30));
        assert_eq!(d("mezz'ora"), Some(1800));
        assert_eq!(d("un quarto d'ora"), Some(900));
        assert_eq!(d("tre minuti e trenta secondi"), Some(210));
        assert_eq!(d("un'ora e venti minuti"), Some(4800));
        assert_eq!(d("due ore e mezza"), Some(9000));
        assert_eq!(d("uno minuti"), None);
    }

    #[test]
    fn italian_times() {
        let s = italian();
        let t = |x| value(&s.times, x);
        assert_eq!(t("alle sette"), Some((7, 0)));
        assert_eq!(t("alle sette e mezza"), Some((7, 30)));
        assert_eq!(t("alle sei e quaranta"), Some((6, 40)));
        assert_eq!(t("all'una"), Some((1, 0)));
        assert_eq!(t("alle otto meno un quarto"), Some((7, 45)));
        assert_eq!(t("alle sette meno dieci"), Some((6, 50)));
        assert_eq!(t("alle sette di sera"), Some((19, 0)));
        assert_eq!(t("alle tre del pomeriggio"), Some((15, 0)));
        assert_eq!(t("alle undici di notte"), Some((23, 0)));
        assert_eq!(t("alle tre di notte"), Some((3, 0)));
        assert_eq!(t("a mezzanotte"), Some((0, 0)));
        assert_eq!(t("alle ventitré e trenta"), Some((23, 30)));
        assert_eq!(t("alle sette e un quarto di mattina"), Some((7, 15)));
    }

    #[test]
    fn english_slots() {
        let s = english();
        assert_eq!(value(&s.durations, "twelve and a half minutes"), Some(750));
        assert_eq!(value(&s.times, "at seven thirty"), Some((7, 30)));
        assert_eq!(value(&s.times, "at seven oh five"), Some((7, 5)));
        assert_eq!(value(&s.times, "at quarter to eight"), Some((7, 45)));
        assert_eq!(value(&s.times, "at seven in the evening"), Some((19, 0)));
        assert_eq!(value(&s.percents, "fifty percent"), Some(50));
    }

    #[test]
    fn dutch_numbers() {
        assert_eq!(nl_number(1), "een");
        assert_eq!(nl_number(13), "dertien");
        assert_eq!(nl_number(20), "twintig");
        assert_eq!(nl_number(21), "eenentwintig");
        assert_eq!(nl_number(22), "tweeëntwintig");
        assert_eq!(nl_number(33), "drieëndertig");
        assert_eq!(nl_number(35), "vijfendertig");
        assert_eq!(nl_number(59), "negenenvijftig");
        assert_eq!(nl_number(80), "tachtig");
        assert_eq!(nl_number(100), "honderd");
    }

    #[test]
    fn dutch_durations() {
        let s = dutch();
        let d = |x| value(&s.durations, x);
        assert_eq!(d("tien minuten"), Some(600));
        assert_eq!(d("anderhalve minuut"), Some(90));
        assert_eq!(d("twaalf en een halve minuut"), Some(750));
        assert_eq!(d("dertig seconden"), Some(30));
        assert_eq!(d("drie minuten en dertig seconden"), Some(210));
        assert_eq!(d("een kwartier"), Some(900));
        assert_eq!(d("een half uur"), Some(1800));
        assert_eq!(d("een uur"), Some(3600));
        assert_eq!(d("anderhalf uur"), Some(5400));
        assert_eq!(d("een uur en twintig minuten"), Some(4800));
        assert_eq!(d("tweeënhalf uur"), Some(9000));
        assert_eq!(d("zes en een half uur"), Some(23400));
        assert_eq!(d("een minuten"), None);
        assert_eq!(value(&s.whole_durations, "drie kwartier"), Some(2700));
        assert_eq!(value(&s.whole_durations, "dertig seconden"), None);
    }

    #[test]
    fn dutch_times() {
        let s = dutch();
        let t = |x| value(&s.times, x);
        assert_eq!(t("om zeven uur"), Some((7, 0)));
        assert_eq!(t("om half acht"), Some((7, 30)));
        assert_eq!(t("om kwart over zeven"), Some((7, 15)));
        assert_eq!(t("om kwart voor acht"), Some((7, 45)));
        assert_eq!(t("om vijf voor half acht"), Some((7, 25)));
        assert_eq!(t("om tien over half acht"), Some((7, 40)));
        assert_eq!(t("om tien voor zeven"), Some((6, 50)));
        assert_eq!(t("om zeven uur dertig"), Some((7, 30)));
        assert_eq!(t("om negentien uur"), Some((19, 0)));
        assert_eq!(t("om drieëntwintig uur vijfenveertig"), Some((23, 45)));
        assert_eq!(t("om zeven uur 's avonds"), Some((19, 0)));
        assert_eq!(t("om half acht 's avonds"), Some((19, 30)));
        assert_eq!(t("om drie uur 's middags"), Some((15, 0)));
        assert_eq!(t("om twaalf uur 's middags"), Some((12, 0)));
        assert_eq!(t("om half een 's middags"), Some((12, 30)));
        assert_eq!(t("om twaalf uur 's nachts"), Some((0, 0)));
        assert_eq!(t("om elf uur 's nachts"), Some((23, 0)));
        assert_eq!(t("om drie uur 's nachts"), Some((3, 0)));
        assert_eq!(t("om middernacht"), Some((0, 0)));
        assert_eq!(t("om kwart voor een"), Some((0, 45)));
        assert_eq!(t("om twaalf uur 's avonds"), None);
        assert_eq!(value(&s.percents, "vijftig procent"), Some(50));
        assert_eq!(value(&s.percents, "honderd"), Some(100));
    }

    /// Every word the Dutch slots produce is in the vocabulary of vosk-model-small-nl-0.22
    /// (checked against its graph/words.txt when this was written): the words are listed here so
    /// that a change adding a new one shows up.
    #[test]
    fn dutch_words_are_the_known_ones() {
        let s = dutch();
        let mut words = std::collections::BTreeSet::new();
        for k in s
            .durations
            .iter()
            .map(|(k, _)| k)
            .chain(s.times.iter().map(|(k, _)| k))
            .chain(s.percents.iter().map(|(k, _)| k))
        {
            for word in k.split(' ') {
                words.insert(word.to_string());
            }
        }
        let numbers: std::collections::BTreeSet<String> = (0..=100).map(nl_number).collect();
        let others: Vec<&String> = words.iter().filter(|w| !numbers.contains(*w)).collect();
        assert_eq!(
            others,
            [
                "'s",
                "anderhalf",
                "anderhalve",
                "avonds",
                "drieënhalf",
                "en",
                "half",
                "halfuur",
                "halve",
                "kwart",
                "kwartier",
                "middags",
                "middernacht",
                "minuten",
                "minuut",
                "morgens",
                "nachts",
                "ochtends",
                "om",
                "over",
                "procent",
                "seconden",
                "tweeënhalf",
                "tweeënhalve",
                "uur",
                "vierenhalf",
                "vijfenhalf",
                "voor",
                "één",
            ]
        );
    }

    #[test]
    fn german_numbers() {
        assert_eq!(de_number(0), "null");
        assert_eq!(de_number(1), "eins");
        assert_eq!(de_number(12), "zwölf");
        assert_eq!(de_number(21), "einundzwanzig");
        assert_eq!(de_number(30), "dreißig");
        assert_eq!(de_number(47), "siebenundvierzig");
        assert_eq!(de_number(59), "neunundfünfzig");
        assert_eq!(de_number(100), "hundert");
    }

    #[test]
    fn german_durations() {
        let s = german();
        let d = |x| value(&s.durations, x);
        assert_eq!(d("zehn minuten"), Some(600));
        assert_eq!(d("eine minute"), Some(60));
        assert_eq!(d("anderthalb minuten"), Some(90));
        assert_eq!(d("zweieinhalb minuten"), Some(150));
        assert_eq!(d("dreißig sekunden"), Some(30));
        assert_eq!(d("drei minuten und dreißig sekunden"), Some(210));
        assert_eq!(d("eine halbe stunde"), Some(1800));
        assert_eq!(d("eine viertelstunde"), Some(900));
        assert_eq!(d("eine stunde"), Some(3600));
        assert_eq!(d("eine stunde und zwanzig minuten"), Some(4800));
        assert_eq!(d("zwei stunden und dreißig minuten"), Some(9000));
        assert_eq!(d("eins minuten"), None);
    }

    #[test]
    fn german_times() {
        let s = german();
        let t = |x| value(&s.times, x);
        assert_eq!(t("um sieben uhr"), Some((7, 0)));
        assert_eq!(t("um sieben uhr dreißig"), Some((7, 30)));
        assert_eq!(t("um sieben uhr null fünf"), Some((7, 5)));
        assert_eq!(t("um ein uhr"), Some((1, 0)));
        assert_eq!(t("um halb sieben"), Some((6, 30)));
        assert_eq!(t("um viertel nach sieben"), Some((7, 15)));
        assert_eq!(t("um viertel vor acht"), Some((7, 45)));
        assert_eq!(t("um fünf vor halb acht"), Some((7, 25)));
        assert_eq!(t("um fünf nach halb acht"), Some((7, 35)));
        assert_eq!(t("um sieben uhr abends"), Some((19, 0)));
        assert_eq!(t("um halb sieben abends"), Some((18, 30)));
        assert_eq!(t("um drei uhr nachmittags"), Some((15, 0)));
        assert_eq!(t("um zwölf uhr mittags"), Some((12, 0)));
        assert_eq!(t("um halb eins mittags"), Some((12, 30)));
        assert_eq!(t("um zwölf uhr nachts"), Some((0, 0)));
        assert_eq!(t("um drei uhr nachts"), Some((3, 0)));
        assert_eq!(t("um elf uhr nachts"), Some((23, 0)));
        assert_eq!(t("um neunzehn uhr dreißig"), Some((19, 30)));
        assert_eq!(t("um null uhr zehn"), Some((0, 10)));
        assert_eq!(t("um mitternacht"), Some((0, 0)));
        assert_eq!(t("um mittag"), Some((12, 0)));
        assert_eq!(t("um acht uhr morgens"), Some((8, 0)));
        assert_eq!(t("um zwölf uhr morgens"), None);
    }

    #[test]
    fn german_percents() {
        let s = german();
        assert_eq!(value(&s.percents, "fünfzig prozent"), Some(50));
        assert_eq!(value(&s.percents, "fünfzig"), Some(50));
        assert_eq!(value(&s.percents, "hundert prozent"), Some(100));
        assert_eq!(value(&s.percents, "null"), Some(0));
    }

    #[test]
    fn no_spoken_form_twice() {
        for code in ["it", "en", "nl", "de"] {
            let s = for_language(code).unwrap();
            for list in [
                s.durations.iter().map(|(k, _)| k).collect::<Vec<_>>(),
                s.times.iter().map(|(k, _)| k).collect(),
                s.percents.iter().map(|(k, _)| k).collect(),
            ] {
                let mut seen = std::collections::HashSet::new();
                for k in list {
                    assert!(seen.insert(k), "{code}: {k:?} twice");
                }
            }
        }
    }

    // Added with agy (Gemini), checked by hand.
    #[test]
    fn italian_numbers_units_and_teens() {
        assert_eq!(it_number(0), "zero");
        assert_eq!(it_number(2), "due");
        assert_eq!(it_number(3), "tre");
        assert_eq!(it_number(10), "dieci");
        assert_eq!(it_number(14), "quattordici");
        assert_eq!(it_number(17), "diciassette");
        assert_eq!(it_number(19), "diciannove");
    }

    #[test]
    fn italian_numbers_tens_and_compounds() {
        assert_eq!(it_number(20), "venti");
        assert_eq!(it_number(30), "trenta");
        assert_eq!(it_number(31), "trentuno");
        assert_eq!(it_number(33), "trentatré");
        assert_eq!(it_number(38), "trentotto");
        assert_eq!(it_number(48), "quarantotto");
        assert_eq!(it_number(50), "cinquanta");
        assert_eq!(it_number(53), "cinquantatré");
    }

    #[test]
    fn english_numbers_0_to_59() {
        assert_eq!(en_number(0), "zero");
        assert_eq!(en_number(1), "one");
        assert_eq!(en_number(11), "eleven");
        assert_eq!(en_number(12), "twelve");
        assert_eq!(en_number(15), "fifteen");
        assert_eq!(en_number(20), "twenty");
        assert_eq!(en_number(30), "thirty");
        assert_eq!(en_number(45), "forty five");
        assert_eq!(en_number(59), "fifty nine");
    }

    #[test]
    fn italian_durations_minutes_and_seconds() {
        let s = italian();
        let d = |x| value(&s.durations, x);
        assert_eq!(d("un minuto"), Some(60));
        assert_eq!(d("due minuti"), Some(120));
        assert_eq!(d("due secondi"), Some(2));
        assert_eq!(d("cinquantanove secondi"), Some(59));
        assert_eq!(d("un minuto e dieci secondi"), Some(70));
        assert_eq!(d("un minuto e quarantacinque secondi"), Some(105));
        assert_eq!(d("nove minuti e cinquanta secondi"), Some(590));
    }

    #[test]
    fn italian_durations_hours_and_fractions() {
        let s = italian();
        let d = |x| value(&s.durations, x);
        assert_eq!(d("tre quarti d'ora"), Some(2700));
        assert_eq!(d("un'ora e mezza"), Some(5400));
        assert_eq!(d("un'ora e un quarto"), Some(4500));
        assert_eq!(d("un'ora e un minuto"), Some(3660));
        assert_eq!(d("due ore"), Some(7200));
        assert_eq!(d("dodici ore"), Some(43200));
        assert_eq!(d("dodici ore e mezza"), Some(45000));
    }

    #[test]
    fn italian_durations_hours_and_minutes() {
        let s = italian();
        let d = |x| value(&s.durations, x);
        assert_eq!(d("due ore e cinque minuti"), Some(7500));
        assert_eq!(d("due ore e dieci minuti"), Some(7800));
        assert_eq!(d("tre ore e quindici minuti"), Some(11700));
        assert_eq!(d("tre ore e cinquanta minuti"), Some(13800));
        assert_eq!(d("un'ora e due minuti"), Some(3720));
        assert_eq!(d("un'ora e cinquantanove minuti"), Some(7140));
    }

    #[test]
    fn italian_durations_rejected() {
        let s = italian();
        let d = |x| value(&s.durations, x);
        assert_eq!(d("un ora"), None);
        assert_eq!(d("un ora e mezza"), None);
        assert_eq!(d("un secondo"), None);
        assert_eq!(d("sessanta secondi"), None);
        assert_eq!(d("sessanta minuti"), None);
        assert_eq!(d("quattro ore e dieci minuti"), None);
        assert_eq!(d("due ore e sette minuti"), None);
        assert_eq!(d("due ore e un minuto"), None);
        assert_eq!(d("tredici ore"), None);
        assert_eq!(d("dieci minuti e trenta secondi"), None);
        assert_eq!(d("un minuto e cinque secondi"), None);
        assert_eq!(d("due ore e un quarto"), None);
    }

    #[test]
    fn italian_clock_times_basic_and_quarter() {
        let s = italian();
        let t = |x| value(&s.times, x);
        assert_eq!(t("alle sette e un quarto"), Some((7, 15)));
        assert_eq!(t("all'una in punto"), Some((1, 0)));
        assert_eq!(t("all'una e mezza"), Some((1, 30)));
        assert_eq!(t("all'una e un quarto"), Some((1, 15)));
        assert_eq!(t("alle due in punto"), Some((2, 0)));
        assert_eq!(t("alle tre e un quarto"), Some((3, 15)));
        assert_eq!(t("alle quattro e mezzo"), Some((4, 30)));
    }

    #[test]
    fn italian_clock_times_noon_and_midnight() {
        let s = italian();
        let t = |x| value(&s.times, x);
        assert_eq!(t("a mezzogiorno"), Some((12, 0)));
        assert_eq!(t("a mezzogiorno e mezza"), Some((12, 30)));
        assert_eq!(t("a mezzogiorno e un quarto"), Some((12, 15)));
        assert_eq!(t("a mezzogiorno meno un quarto"), Some((11, 45)));
        assert_eq!(t("a mezzanotte e mezza"), Some((0, 30)));
        assert_eq!(t("a mezzanotte e un quarto"), Some((0, 15)));
        assert_eq!(t("a mezzanotte meno un quarto"), Some((23, 45)));
    }

    #[test]
    fn italian_clock_times_subtraction_and_24h() {
        let s = italian();
        let t = |x| value(&s.times, x);
        assert_eq!(t("all'una meno un quarto"), Some((0, 45)));
        assert_eq!(t("all'una meno dieci"), Some((0, 50)));
        assert_eq!(t("all'una meno venti"), Some((0, 40)));
        assert_eq!(t("all'una meno cinque"), Some((0, 55)));
        assert_eq!(t("alle due meno cinque"), Some((1, 55)));
        assert_eq!(t("alle due meno venti"), Some((1, 40)));
        assert_eq!(t("alle venti"), Some((20, 0)));
        assert_eq!(t("alle ventidue in punto"), Some((22, 0)));
        assert_eq!(t("alle ventitré e cinquantanove"), Some((23, 59)));
    }

    #[test]
    fn italian_clock_times_parts_of_day() {
        let s = italian();
        let t = |x| value(&s.times, x);
        assert_eq!(t("all'una di notte"), Some((1, 0)));
        assert_eq!(t("alle quattro di mattina"), Some((4, 0)));
        assert_eq!(t("alle quattro del pomeriggio"), Some((16, 0)));
        assert_eq!(t("alle cinque e mezza del pomeriggio"), Some((17, 30)));
        assert_eq!(t("alle otto di sera"), Some((20, 0)));
        assert_eq!(t("alle nove e un quarto di sera"), Some((21, 15)));
        assert_eq!(t("alle dieci meno un quarto di sera"), Some((21, 45)));
        assert_eq!(t("alle dieci di notte"), Some((22, 0)));
        assert_eq!(t("alle dodici di notte"), Some((0, 0)));
    }

    #[test]
    fn italian_clock_times_rejected() {
        let s = italian();
        let t = |x| value(&s.times, x);
        assert_eq!(t("sette"), None);
        assert_eq!(t("sette e mezza"), None);
        assert_eq!(t("mezzogiorno"), None);
        assert_eq!(t("mezzanotte"), None);
        assert_eq!(t("alle zero"), None);
        assert_eq!(t("alle ventiquattro"), None);
        assert_eq!(t("alle venticinque"), None);
        assert_eq!(t("alle sette meno quindici"), None);
        assert_eq!(t("alle sette meno trenta"), None);
        assert_eq!(t("alle quattordici di sera"), None);
    }

    #[test]
    fn italian_percents() {
        let s = italian();
        let p = |x| value(&s.percents, x);
        assert_eq!(p("zero per cento"), Some(0));
        assert_eq!(p("zero"), Some(0));
        assert_eq!(p("uno per cento"), Some(1));
        assert_eq!(p("cinque per cento"), Some(5));
        assert_eq!(p("cento per cento"), Some(100));
        assert_eq!(p("cento"), Some(100));
        assert_eq!(p("ventuno per cento"), Some(21));
        assert_eq!(p("trentatré per cento"), Some(33));
        assert_eq!(p("quaranta"), Some(40));
        assert_eq!(p("centouno per cento"), None);
        assert_eq!(p("centouno"), None);
    }

    #[test]
    fn english_durations_seconds_and_minutes() {
        let s = english();
        let d = |x| value(&s.durations, x);
        assert_eq!(d("two seconds"), Some(2));
        assert_eq!(d("thirty seconds"), Some(30));
        assert_eq!(d("fifty nine seconds"), Some(59));
        assert_eq!(d("one minute"), Some(60));
        assert_eq!(d("a minute"), Some(60));
        assert_eq!(d("a minute and a half"), Some(90));
        assert_eq!(d("one and a half minutes"), Some(90));
        assert_eq!(d("two minutes"), Some(120));
        assert_eq!(d("two and a half minutes"), Some(150));
        assert_eq!(d("fifty nine minutes"), Some(3540));
    }

    #[test]
    fn english_durations_hours() {
        let s = english();
        let d = |x| value(&s.durations, x);
        assert_eq!(d("half an hour"), Some(1800));
        assert_eq!(d("a quarter of an hour"), Some(900));
        assert_eq!(d("an hour"), Some(3600));
        assert_eq!(d("one hour"), Some(3600));
        assert_eq!(d("an hour and a half"), Some(5400));
        assert_eq!(d("two hours"), Some(7200));
        assert_eq!(d("twelve hours"), Some(43200));
    }

    #[test]
    fn english_durations_rejected() {
        let s = english();
        let d = |x| value(&s.durations, x);
        assert_eq!(d("one second"), None);
        assert_eq!(d("a second"), None);
        assert_eq!(d("sixty seconds"), None);
        assert_eq!(d("sixty minutes"), None);
        assert_eq!(d("thirteen hours"), None);
        assert_eq!(d("three quarters of an hour"), None);
        assert_eq!(d("two and a half hours"), None);
        assert_eq!(d("two hours and a half"), None);
        assert_eq!(d("one hour and twenty minutes"), None);
        assert_eq!(d("one minute and thirty seconds"), None);
    }

    #[test]
    fn english_clock_times_basic() {
        let s = english();
        let t = |x| value(&s.times, x);
        assert_eq!(t("at one"), Some((1, 0)));
        assert_eq!(t("at one o'clock"), Some((1, 0)));
        assert_eq!(t("at half past two"), Some((2, 30)));
        assert_eq!(t("at quarter past three"), Some((3, 15)));
        assert_eq!(t("at a quarter past four"), Some((4, 15)));
        assert_eq!(t("at quarter to five"), Some((4, 45)));
        assert_eq!(t("at a quarter to six"), Some((5, 45)));
        assert_eq!(t("at quarter to one"), Some((0, 45)));
        assert_eq!(t("at noon"), Some((12, 0)));
        assert_eq!(t("at midnight"), Some((0, 0)));
    }

    #[test]
    fn english_clock_times_minutes_and_parts_of_day() {
        let s = english();
        let t = |x| value(&s.times, x);
        assert_eq!(t("at eight oh one"), Some((8, 1)));
        assert_eq!(t("at eight fifteen"), Some((8, 15)));
        assert_eq!(t("at eight forty five"), Some((8, 45)));
        assert_eq!(t("at eight fifty nine"), Some((8, 59)));
        assert_eq!(t("at eight in the morning"), Some((8, 0)));
        assert_eq!(t("at two in the afternoon"), Some((14, 0)));
        assert_eq!(t("at six in the evening"), Some((18, 0)));
        assert_eq!(t("at half past two in the afternoon"), Some((14, 30)));
        assert_eq!(t("at quarter past eight in the evening"), Some((20, 15)));
    }

    #[test]
    fn english_clock_times_rejected() {
        let s = english();
        let t = |x| value(&s.times, x);
        assert_eq!(t("seven"), None);
        assert_eq!(t("seven o'clock"), None);
        assert_eq!(t("at seven five"), None);
        assert_eq!(t("at thirteen"), None);
        assert_eq!(t("at thirteen o'clock"), None);
        assert_eq!(t("noon"), None);
        assert_eq!(t("midnight"), None);
        assert_eq!(t("at seven at night"), None);
        assert_eq!(t("at half to eight"), None);
        assert_eq!(t("at twenty to eight"), None);
    }

    #[test]
    fn for_language_and_english_percents() {
        assert!(for_language("it").is_some());
        assert!(for_language("en").is_some());
        assert!(for_language("fr").is_none());
        assert!(for_language("es").is_none());
        assert!(for_language("").is_none());

        let s = english();
        let p = |x| value(&s.percents, x);
        assert_eq!(p("zero percent"), Some(0));
        assert_eq!(p("zero"), Some(0));
        assert_eq!(p("one percent"), Some(1));
        assert_eq!(p("one hundred percent"), Some(100));
        assert_eq!(p("one hundred"), Some(100));
        assert_eq!(p("twenty five percent"), Some(25));
        assert_eq!(p("ninety nine"), Some(99));
        assert_eq!(p("one hundred and one percent"), None);
        assert_eq!(p("one hundred and one"), None);
    }

    #[test]
    fn twelve_is_noon_unless_said_otherwise() {
        let en = english();
        let t = |x| value(&en.times, x);
        assert_eq!(t("at twelve"), Some((12, 0)));
        assert_eq!(t("at twelve o'clock"), Some((12, 0)));
        assert_eq!(t("at half past twelve"), Some((12, 30)));
        assert_eq!(t("at quarter to twelve"), Some((11, 45)));
        assert_eq!(t("at quarter to twelve in the afternoon"), Some((11, 45)));
        assert_eq!(t("at twelve in the morning"), None);
        assert_eq!(t("at quarter to one"), Some((0, 45)));
        assert_eq!(t("at quarter to one in the afternoon"), Some((12, 45)));
        assert_eq!(t("at quarter to seven in the evening"), Some((18, 45)));
        let it = italian();
        let t = |x| value(&it.times, x);
        assert_eq!(t("alle dodici di mattina"), None);
        assert_eq!(t("alle dodici meno un quarto di mattina"), Some((11, 45)));
        assert_eq!(t("alle dodici di notte"), Some((0, 0)));
    }

    #[test]
    fn whole_durations_are_minutes_and_quarters() {
        let it = italian();
        let d = |x| value(&it.whole_durations, x);
        assert_eq!(d("un minuto"), Some(60));
        assert_eq!(d("dieci minuti"), Some(600));
        assert_eq!(d("mezz'ora"), Some(1800));
        assert_eq!(d("un'ora"), Some(3600));
        assert_eq!(d("un'ora e mezza"), Some(5400));
        assert_eq!(d("un'ora e un quarto"), Some(4500));
        assert_eq!(d("due ore"), Some(7200));
        assert_eq!(d("tre ore"), Some(10800));
        assert_eq!(d("dieci secondi"), None);
        assert_eq!(d("dieci minuti e mezzo"), None);
        assert_eq!(d("un'ora e cinque minuti"), None);
        assert_eq!(d("quattro ore"), None);
        let en = english();
        let d = |x| value(&en.whole_durations, x);
        assert_eq!(d("a minute"), Some(60));
        assert_eq!(d("ten minutes"), Some(600));
        assert_eq!(d("half an hour"), Some(1800));
        assert_eq!(d("an hour and a half"), Some(5400));
        assert_eq!(d("two hours"), Some(7200));
        assert_eq!(d("ten seconds"), None);
        assert_eq!(d("two and a half minutes"), None);
        assert!(it.whole_durations.len() < 100 && en.whole_durations.len() < 100);
    }
