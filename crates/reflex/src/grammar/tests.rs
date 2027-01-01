// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera


    #[test]
    fn answers_to_a_question_also_said_twice() {
        let g = Grammar::load(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../characters/alfred/grammar/it.toml"
        )))
        .unwrap();
        assert_eq!(g.answer_of("no", false), Some(Command::No));
        assert_eq!(g.answer_of("no no", false), Some(Command::No));
        assert_eq!(g.answer_of("sì", false), Some(Command::Yes));
        assert_eq!(g.answer_of("sì sì", false), Some(Command::Yes));
        assert_eq!(g.answer_of("no grazie", false), Some(Command::No));
        assert_eq!(g.answer_of("no sì", false), None);
        assert_eq!(g.answer_of("no [unk]", false), None);
        assert_eq!(g.answer_of("", false), None);
        let j: Vec<String> = serde_json::from_str(&g.answer_vosk_json(false)).unwrap();
        assert!(j.contains(&"no".to_string()) && j.contains(&"sì".to_string()));
        assert!(j.contains(&"[unk]".to_string()) && j.len() < 40, "{j:?}");
    }
    use super::*;

    const IT: &str = r#"
format = 1
language = "it"
[commands]
time = ["che ore sono"]
timer_start = ["metti un timer di {duration}"]
timer_cancel = ["annulla il timer"]
alarm_set = ["metti la sveglia {time}"]
volume_set = ["volume al {percent}"]
volume_up = ["alza il volume"]
silence = ["silenzio"]
"#;

    fn w(word: &str, conf: f32) -> Word {
        Word {
            word: word.into(),
            conf,
            start: 0.0,
            end: 0.0,
        }
    }

    fn words(s: &str, conf: f32) -> Vec<Word> {
        s.split(' ').map(|x| w(x, conf)).collect()
    }

    #[test]
    fn expands_and_parses() {
        let g = Grammar::parse(IT).unwrap();
        assert_eq!(g.command("che ore sono"), Some(Command::Time));
        assert_eq!(
            g.command("metti un timer di dodici minuti e mezzo"),
            Some(Command::TimerStart {
                seconds: 750,
                name: None
            })
        );
        assert_eq!(
            g.command("metti la sveglia alle sette e mezza"),
            Some(Command::AlarmSet {
                hour: 7,
                minute: 30
            })
        );
        assert_eq!(
            g.command("volume al cinquanta per cento"),
            Some(Command::VolumeSet { percent: 50 })
        );
        assert!(g.len() > 1000);
        assert!(g.vosk_json().ends_with("\"[unk]\"]"));
        assert!(g.vosk_json().contains("ventitré"));
    }

    #[test]
    fn the_rule() {
        let g = Grammar::parse(IT).unwrap();
        let t = "metti un timer di un minuto";
        assert_eq!(
            g.decide(t, &words(t, 1.0), 0.97),
            Decision::Accept(Command::TimerStart {
                seconds: 60,
                name: None
            })
        );
        // One unsure word.
        let mut ws = words(t, 1.0);
        ws[3].conf = 0.9;
        assert_eq!(g.decide(t, &ws, 0.97), Decision::Reject("unsure"));
        // Part of a phrase, or [unk] in it.
        assert_eq!(
            g.decide("metti un timer", &words("metti un timer", 1.0), 0.97),
            Decision::Reject("not one phrase")
        );
        assert_eq!(
            g.decide(
                "[unk] che ore sono",
                &words("[unk] che ore sono", 1.0),
                0.97
            ),
            Decision::Reject("not in the grammar")
        );
        assert_eq!(g.decide("", &[], 0.97), Decision::Empty);
    }

    #[test]
    fn errors() {
        assert!(
            Grammar::parse("format = 1\nlanguage = \"xx\"\n[commands]\ntime = [\"x\"]").is_err()
        );
        assert!(
            Grammar::parse("format = 1\nlanguage = \"it\"\n[commands]\ntimer_start = [\"timer\"]")
                .is_err()
        );
        assert!(
            Grammar::parse("format = 1\nlanguage = \"it\"\n[commands]\ntime = [\"a {time}\"]")
                .is_err()
        );
        assert!(
            Grammar::parse("format = 1\nlanguage = \"it\"\n[commands]\nfly = [\"vola\"]").is_err()
        );
        let both =
            "format = 1\nlanguage = \"it\"\n[commands]\ntime = [\"ora\"]\nsilence = [\"ora\"]";
        assert!(Grammar::parse(both).unwrap_err().contains("both"));
    }

    #[test]
    fn min_confidence() {
        assert_eq!(min_conf(&[w("a", 0.5), w("b", 0.9)]), 0.5);
        assert_eq!(min_conf(&[]), 1.0);
    }

    #[test]
    fn the_wake_tail_before_a_phrase_is_dropped() {
        let g = Grammar::parse(include_str!("../../../../characters/alfred/grammar/it.toml")).unwrap();
        let w = |word: &str, start: f32, end: f32| Word {
            word: word.into(),
            conf: 1.0,
            start,
            end,
        };
        let words = [
            w("e", 0.0, 0.12),
            w("che", 0.13, 0.3),
            w("ore", 0.3, 0.5),
            w("sono", 0.5, 0.9),
        ];
        let vad = crate::vad::Vad::new();
        assert!(matches!(
            g.decide_covered("e che ore sono", &words, 0.8, &vad),
            Decision::Accept(_)
        ));
        // A word after the wake tail is not dropped.
        let words = [
            w("e", 0.6, 0.7),
            w("che", 0.7, 0.9),
            w("ore", 0.9, 1.1),
            w("sono", 1.1, 1.4),
        ];
        assert!(!matches!(
            g.decide_covered("e che ore sono", &words, 0.8, &vad),
            Decision::Accept(_)
        ));
    }

    fn alfred(lang: &str) -> Grammar {
        let path = format!(
            "{}/../../characters/alfred/grammar/{lang}.toml",
            env!("CARGO_MANIFEST_DIR")
        );
        Grammar::load(Path::new(&path)).unwrap()
    }

    fn named(seconds: u64, name: &str) -> Option<Command> {
        Some(Command::TimerStart {
            seconds,
            name: Some(name.into()),
        })
    }

    #[test]
    fn alfred_italian_v02_reflexes() {
        let g = alfred("it");
        let c = |p: &str| g.command(p);
        assert_eq!(c("ripeti"), Some(Command::Repeat));
        assert_eq!(c("cosa hai detto"), Some(Command::Repeat));
        assert_eq!(c("spegni lo schermo"), Some(Command::ScreenOff));
        assert_eq!(c("fammi una foto"), Some(Command::TakePhoto));
        assert_eq!(c("scatta una foto"), Some(Command::TakePhoto));
        assert_eq!(
            c("non disturbare"),
            Some(Command::DoNotDisturb { seconds: None })
        );
        assert_eq!(
            c("non disturbare per un'ora"),
            Some(Command::DoNotDisturb {
                seconds: Some(3600)
            })
        );
        assert_eq!(
            c("non disturbarmi per due ore"),
            Some(Command::DoNotDisturb {
                seconds: Some(7200)
            })
        );
        assert_eq!(
            c("non disturbare per mezz'ora"),
            Some(Command::DoNotDisturb {
                seconds: Some(1800)
            })
        );
        assert_eq!(
            c("non disturbare fino a domattina"),
            Some(Command::DoNotDisturbMorning)
        );
        assert_eq!(
            c("disattiva non disturbare"),
            Some(Command::DoNotDisturbOff)
        );
        assert_eq!(c("buonanotte"), Some(Command::GoodNight));
        assert_eq!(c("buona notte"), Some(Command::GoodNight));
        assert_eq!(c("buongiorno"), Some(Command::GoodMorning));
        for s in ["apri l'agenda", "mostra l'agenda", "fammi vedere il calendario"] {
            assert_eq!(c(s), Some(Command::AgendaShow));
        }
        assert_eq!(c("fammi vedere il calendario di domani"), None);
        assert_eq!(c("timer pasta dieci minuti"), named(600, "Pasta"));
        assert_eq!(
            c("metti un timer per la pasta di dieci minuti"),
            named(600, "Pasta")
        );
        assert_eq!(c("timer delle uova nove minuti"), named(540, "Uova"));
        assert_eq!(
            c("metti un timer per il forno di un'ora e mezza"),
            named(5400, "Forno")
        );
        assert_eq!(c("timer tè tre minuti"), named(180, "Tè"));
        assert_eq!(c("metti un timer pasta di un minuto"), named(60, "Pasta"));
        assert_eq!(c("metti timer un minuto pasta"), named(60, "Pasta"));
        assert_eq!(
            c("metti un timer di dieci minuti per le uova"),
            named(600, "Uova")
        );
        assert_eq!(
            c("metti un timer del forno di venti minuti"),
            named(1200, "Forno")
        );
        assert_eq!(
            c("annulla il timer della pasta"),
            Some(Command::TimerCancel {
                name: Some("Pasta".into())
            })
        );
        assert_eq!(
            c("annulla il timer"),
            Some(Command::TimerCancel { name: None })
        );
        assert_eq!(
            c("quanto manca alla pasta"),
            Some(Command::TimerLeft {
                name: Some("Pasta".into())
            })
        );
        assert_eq!(
            c("quanto manca per le uova"),
            Some(Command::TimerLeft {
                name: Some("Uova".into())
            })
        );
        assert_eq!(c("quanto manca"), Some(Command::TimerLeft { name: None }));
        assert_eq!(c("che timer ho"), Some(Command::TimerList));
        assert_eq!(c("quali timer ci sono"), Some(Command::TimerList));
        // Named timers take whole minutes only: the grammar stays small.
        assert_eq!(c("timer pasta dieci secondi"), None);
        assert_eq!(c("timer pasta dieci minuti e mezzo"), None);
        // The plain ones still take every duration.
        assert_eq!(
            c("timer dieci minuti e mezzo"),
            Some(Command::TimerStart {
                seconds: 630,
                name: None
            })
        );
    }

    #[test]
    fn alfred_english_v02_reflexes() {
        let g = alfred("en");
        let c = |p: &str| g.command(p);
        assert_eq!(c("repeat that"), Some(Command::Repeat));
        assert_eq!(c("what did you say"), Some(Command::Repeat));
        assert_eq!(c("turn off the screen"), Some(Command::ScreenOff));
        assert_eq!(c("take a photo"), Some(Command::TakePhoto));
        assert_eq!(c("take a picture of me"), Some(Command::TakePhoto));
        assert_eq!(
            c("do not disturb"),
            Some(Command::DoNotDisturb { seconds: None })
        );
        assert_eq!(
            c("do not disturb for an hour"),
            Some(Command::DoNotDisturb {
                seconds: Some(3600)
            })
        );
        assert_eq!(
            c("do not disturb for two hours"),
            Some(Command::DoNotDisturb {
                seconds: Some(7200)
            })
        );
        assert_eq!(
            c("do not disturb until tomorrow morning"),
            Some(Command::DoNotDisturbMorning)
        );
        assert_eq!(c("turn off do not disturb"), Some(Command::DoNotDisturbOff));
        assert_eq!(c("good night"), Some(Command::GoodNight));
        assert_eq!(c("good morning"), Some(Command::GoodMorning));
        for s in ["show the calendar", "open the calendar", "show my agenda"] {
            assert_eq!(c(s), Some(Command::AgendaShow));
        }
        assert_eq!(c("set a pasta timer for ten minutes"), named(600, "Pasta"));
        assert_eq!(c("set an egg timer for nine minutes"), named(540, "Eggs"));
        assert_eq!(
            c("set a timer for the pasta for ten minutes"),
            named(600, "Pasta")
        );
        assert_eq!(c("rice timer for twenty minutes"), named(1200, "Rice"));
        assert_eq!(
            c("cancel the pasta timer"),
            Some(Command::TimerCancel {
                name: Some("Pasta".into())
            })
        );
        assert_eq!(
            c("how long for the eggs"),
            Some(Command::TimerLeft {
                name: Some("Eggs".into())
            })
        );
        assert_eq!(c("what timers do i have"), Some(Command::TimerList));
        assert_eq!(c("set a pasta timer for ten seconds"), None);
    }

    #[test]
    fn name_slots_and_their_errors() {
        let ok = r#"
format = 1
language = "it"
[commands]
timer_start = ["timer {name:bare} {whole_duration}"]
timer_cancel = ["annulla il timer {name:of}"]
[timer_names]
Pasta = { bare = "pasta", of = "della pasta" }
Uova = { bare = "uova" }
"#;
        let g = Grammar::parse(ok).unwrap();
        assert_eq!(g.command("timer uova un minuto"), named(60, "Uova"));
        // A name without the form is left out of that template.
        assert_eq!(g.command("annulla il timer delle uova"), None);
        let bad = |commands: &str| {
            Grammar::parse(&format!(
                "format = 1\nlanguage = \"it\"\n[commands]\n{commands}\n[timer_names]\nPasta = {{ bare = \"pasta\" }}\n"
            ))
            .unwrap_err()
        };
        assert!(bad(r#"timer_start = ["timer {name:of} {duration}"]"#).contains("no timer name"));
        assert!(bad(r#"time = ["ora {name:bare}"]"#).contains("takes no slot"));
        assert!(bad(r#"timer_cancel = ["annulla {duration}"]"#).contains("name"));
        assert!(bad(r#"dnd_on = ["zitto {name:bare}"]"#).contains("whole_duration"));
        assert!(bad(r#"timer_start = ["timer {minutes}"]"#).contains("unknown slot"));
        assert!(bad(r#"timer_start = ["timer {duration} {whole_duration}"]"#).contains("two"));
    }

    #[test]
    fn whole_sentences_as_answers() {
        let w = answer_words(
            include_str!("../../../../characters/alfred/grammar/it.toml"),
            false,
        )
        .unwrap();
        for y in [
            "Sì.",
            "sì sì",
            "Sì, confermo",
            "si",
            "Va bene!",
            "sì va bene",
        ] {
            assert_eq!(w.classify(y), Some(true), "{y}");
        }
        for n in ["No.", "no, lascia stare", "No, grazie.", "annulla"] {
            assert_eq!(w.classify(n), Some(false), "{n}");
        }
        for x in [
            "Si può sapere che ore sono?",
            "sì però aspetta",
            "no anzi sì",
            "sicuro che piove?",
            "che ore sono",
            "",
            "  ?! ",
        ] {
            assert_eq!(w.classify(x), None, "{x}");
        }
        let en = answer_words(
            include_str!("../../../../characters/alfred/grammar/en.toml"),
            false,
        )
        .unwrap();
        assert_eq!(en.classify("Yes, go ahead."), Some(true));
        assert_eq!(en.classify("No thanks."), Some(false));
        assert_eq!(en.classify("yes but wait"), None);
        assert_eq!(AnswerWords::minimum().classify("Sì!"), Some(true));
        assert!(
            answer_words(
                "format = 1\nlanguage = \"it\"\n[commands]\ntime = [\"ora\"]",
                false
            )
            .is_err()
        );
    }

    /// The question before something is cancelled, in all the languages. A transcript is judged
    /// whole, and there "annulla" is a yes; the reflexes decide only what has no word for
    /// cancelling: of "annulla l'altra" Vosk may hear the first word alone.
    #[test]
    fn to_cancel_is_a_yes_when_that_is_the_question() {
        let (yes, no) = (Some(Command::Yes), Some(Command::No));
        for (lang, reflex_yes, only_yes, reflex_no, only_no, neither, verbs) in [
            (
                "it",
                "sì|sì sì|va bene|sì certo|certo|sì va bene|vai pure",
                "annulla|sì annulla|annullala|sì annullala|toglila|sì toglila|togli|cancellala|annullala pure|\
                 sì annulla pure|togli pure|sì per favore|sì quella|ok|ok annulla|annullale tutte|sì tutte|\
                 rimuovila|annulla tutto",
                "no|no no|lascia|lasciala|tienila|no tienila|lascia stare|no lascia|no grazie|no aspetta|\
                 non va bene|va bene così|no va bene così|non quella|no quella no|lasciala stare|non farlo",
                "non annullare|non cancellarla|no non toglierle|no non annullarla",
                "no annulla|sì no|annulla quella delle sette|no quella delle dieci|no va bene|no ok|[unk] sì||\
                 annulla l'altra|annulla solo la luce|annulla tutto tranne la luce|togli l'altra|\
                 togli i piedi dal divano|sì annulla l'altra|annulla solo la prima|annulla la luce non la tapparella",
                "annulla annullala annullare annullarla togli toglila togliere cancella cancellarla elimina \
                 eliminarla rimuovi rimuoverla",
            ),
            (
                "en",
                "yes|yes yes|yes please|sure|go ahead|do it",
                "cancel|cancel it|yes cancel|yes cancel it|remove it|delete it|yes cancel it please|please cancel it|\
                 yes that one|yeah|yeah cancel it|okay|cancel them all|yes all of them|take it away|get rid of it",
                "no|keep it|leave it|no keep it|never mind|no wait|no not that one|please don't|don't do it|\
                 leave it alone",
                "don't cancel it|do not cancel|don't delete it|do not remove it|no don't cancel it",
                "no cancel|cancel the lamp|no the one at ten|no do it|cancel the other one|cancel only the lamp|\
                 cancel everything but the lamp|cancel everything except the lamp|take your feet off the sofa|\
                 yes cancel the other one|cancel just the first one",
                "cancel remove delete away rid",
            ),
            (
                "nl",
                "ja|ja ja|ja graag|prima|doe maar|ja prima",
                "annuleer|annuleren|ja annuleer|ja annuleren|verwijder|ja verwijderen|ja verwijder maar|\
                 annuleer maar|oké|haal het weg|ja die|annuleer ze allemaal|annuleer alles",
                "nee|laat staan|nee laat staan|laat maar|doe maar niet|nee die niet|nee wacht|liever niet",
                "niet annuleren|niet verwijderen|annuleer het niet|nee verwijder hem niet|haal het niet weg",
                "nee annuleer|nee die van tien uur|nee doe maar|annuleer de andere|annuleer alleen de lamp|\
                 annuleer alles behalve de lamp|haal je voeten van de bank|ja annuleer de andere|\
                 annuleer het rolluik niet",
                "annuleer annuleren verwijder verwijderen weg",
            ),
            (
                "de",
                "ja|ja ja|ja bitte|klar|genau|mach das",
                "lösch|löschen|ja löschen|ja lösch ihn|storniere|ja lösch den|ja lösch das|ja abbrechen|okay|\
                 alle löschen|ja den|lösch ihn bitte|lösch alles|nimm es weg|entferne sie",
                "nein|behalten|nein behalten|lass es|bitte nicht|den nicht|nein warte|mach das nicht",
                "abbrechen|nicht löschen|bitte nicht löschen|nein bitte nicht löschen|lösch ihn nicht|\
                 lösche das nicht|nicht abbrechen",
                "nein löschen|nein den um zehn|nein mach das|lösch den anderen|lösch die andere|lösch nur die lampe|\
                 lösch alles außer der lampe|nimm die füße vom sofa|ja lösch den anderen|lösch den rollladen nicht",
                "lösch lösche löschen storniere stornieren entferne entfernen weg abbrechen",
            ),
        ] {
            let path = format!(
                "{}/../../characters/alfred/grammar/{lang}.toml",
                env!("CARGO_MANIFEST_DIR")
            );
            let g = alfred(lang);
            let w = answer_words(&std::fs::read_to_string(path).unwrap(), true).unwrap();
            let known: Vec<String> = serde_json::from_str(&g.answer_vosk_json(true)).unwrap();
            let in_vosk = |w: &str| known.iter().any(|p| p.split(' ').any(|k| k == w));
            for (texts, reflex, whole) in [
                (reflex_yes, &yes, &yes),
                (only_yes, &None, &yes),
                (reflex_no, &no, &no),
                (only_no, &None, &no),
                (neither, &None, &None),
            ] {
                for text in texts.split('|') {
                    assert_eq!(g.answer_of(text, true), *reflex, "{lang}: {text}");
                    let heard = w
                        .classify(text)
                        .map(|y| if y { Command::Yes } else { Command::No });
                    assert_eq!(heard, *whole, "{lang}: {text}");
                    assert!(
                        *whole == yes || !g.clear_yes(text, true),
                        "{lang}: {text}: a clear yes"
                    );
                    assert!(
                        whole.is_none() || text.split(' ').all(in_vosk),
                        "{lang}: {text}: Vosk has no word for it"
                    );
                }
            }
            // Heard for what they are, not as the nearest no, and never decided here.
            for verb in verbs.split(' ') {
                assert!(in_vosk(verb) && g.names_cancel(verb), "{lang}: {verb}");
                assert_eq!(g.answer_of(verb, true), None, "{lang}: {verb}");
            }
            // Vosk's phrases are spelled as its model has them.
            assert!(
                known
                    .iter()
                    .all(|p| p == "[unk]" || !p.contains(['{', '[']))
            );
            // Any other question.
            let first = only_yes.split('|').next().unwrap();
            assert_ne!(g.answer_of(first, false), yes, "{lang}: {first}");
            assert_ne!(g.command(first), yes, "{lang}: {first}");
        }
        let it = alfred("it");
        assert!(it.clear_yes("Sì, annullala.", true) && it.clear_yes("Annulla", true));
        assert!(!it.clear_yes("Annulla", false) && it.clear_yes("Sì.", false));
        // What a transcription makes up for a noise is still no yes.
        for noise in [
            "Va bene.",
            "Grazie.",
            "",
            "Sì, grazie.",
            "Ok.",
            "Okay, okay.",
        ] {
            assert!(!it.clear_yes(noise, true), "{noise}");
        }
        assert!(it.clear_yes("Ok, annullala pure.", true));
        assert!(!alfred("en").clear_yes("Yeah.", true));
    }

    #[test]
    fn a_plain_yes_is_one_word() {
        for yes in [
            "sì",
            "Sì.",
            "si",
            "SÌ!",
            "sí",
            "si\u{300}",
            " Sì… ",
            "Yes.",
            "yes",
            "Ja",
            "ja!",
        ] {
            assert!(plain_yes(yes), "{yes:?}");
        }
        for no in [
            "",
            ".",
            "Va bene.",
            "ok",
            "Okay.",
            "Grazie.",
            "Sì, grazie.",
            "sì sì",
            "certo",
            "confermo",
            "No.",
            "Sia",
            "sure",
            "yes please",
            "Jawel",
            "S. I.",
        ] {
            assert!(!plain_yes(no), "{no:?}");
        }
    }

    #[test]
    fn alfred_yes_and_no_reflexes() {
        let it = alfred("it");
        assert_eq!(it.command("no"), Some(Command::No));
        assert_eq!(it.command("lascia stare"), Some(Command::No));
        assert_eq!(it.command("va bene"), Some(Command::Yes));
        assert_eq!(it.command("basta"), Some(Command::Silence));
        let en = alfred("en");
        assert_eq!(en.command("no thanks"), Some(Command::No));
        assert_eq!(en.command("never mind"), Some(Command::No));
        assert_eq!(en.command("thank you"), Some(Command::Silence));
    }

    #[test]
    fn alfred_in_dutch() {
        let nl = alfred("nl");
        let c = |s: &str| nl.command(s);
        assert_eq!(c("hoe laat is het"), Some(Command::Time));
        assert_eq!(
            c("zet een timer op tien minuten"),
            Some(Command::TimerStart {
                seconds: 600,
                name: None
            })
        );
        assert_eq!(
            c("zet een timer van anderhalve minuut"),
            Some(Command::TimerStart {
                seconds: 90,
                name: None
            })
        );
        assert_eq!(
            c("timer pasta acht minuten"),
            Some(Command::TimerStart {
                seconds: 480,
                name: Some("Pasta".into())
            })
        );
        assert_eq!(
            c("zet een timer voor de eieren op negen minuten"),
            Some(Command::TimerStart {
                seconds: 540,
                name: Some("Eieren".into())
            })
        );
        assert_eq!(
            c("zet een wekker om half acht"),
            Some(Command::AlarmSet {
                hour: 7,
                minute: 30
            })
        );
        assert_eq!(
            c("maak me wakker om kwart voor zeven"),
            Some(Command::AlarmSet {
                hour: 6,
                minute: 45
            })
        );
        assert_eq!(
            c("maak me om zeven uur wakker"),
            Some(Command::AlarmSet { hour: 7, minute: 0 })
        );
        assert_eq!(
            c("zet de wekker om zeven uur 's avonds"),
            Some(Command::AlarmSet {
                hour: 19,
                minute: 0
            })
        );
        assert_eq!(
            c("zet het volume op vijftig procent"),
            Some(Command::VolumeSet { percent: 50 })
        );
        assert_eq!(
            c("volume maximaal"),
            Some(Command::VolumeSet { percent: 100 })
        );
        assert_eq!(
            c("stop de timer van de pasta"),
            Some(Command::TimerCancel {
                name: Some("Pasta".into())
            })
        );
        assert_eq!(
            c("hoe lang moet de pasta nog"),
            Some(Command::TimerLeft {
                name: Some("Pasta".into())
            })
        );
        assert_eq!(
            c("niet storen voor een uur"),
            Some(Command::DoNotDisturb {
                seconds: Some(3600)
            })
        );
        assert_eq!(c("ja graag"), Some(Command::Yes));
        assert_eq!(c("nee laat maar"), Some(Command::No));
        assert_eq!(c("dank je wel"), Some(Command::Silence));
        assert_eq!(c("maak een foto"), Some(Command::TakePhoto));
        assert_eq!(c("maak een foto van mij"), Some(Command::TakePhoto));
        assert_eq!(c("doe de lampen aan"), None);
        let words = super::answer_words(
            include_str!("../../../../characters/alfred/grammar/nl.toml"),
            false,
        )
        .unwrap();
        assert_eq!(words.classify("Ja, graag."), Some(true));
        assert_eq!(words.classify("nee"), Some(false));
    }

    #[test]
    fn alfred_in_german() {
        let de = alfred("de");
        let c = |s: &str| de.command(s);
        assert_eq!(c("wie spät ist es"), Some(Command::Time));
        assert_eq!(
            c("stell einen timer auf zehn minuten"),
            Some(Command::TimerStart {
                seconds: 600,
                name: None
            })
        );
        assert_eq!(
            c("timer auf anderthalb stunden"),
            Some(Command::TimerStart {
                seconds: 5400,
                name: None
            })
        );
        assert_eq!(
            c("timer nudeln acht minuten"),
            Some(Command::TimerStart {
                seconds: 480,
                name: Some("Nudeln".into())
            })
        );
        assert_eq!(
            c("stell einen timer für eier auf neun minuten"),
            Some(Command::TimerStart {
                seconds: 540,
                name: Some("Eier".into())
            })
        );
        assert_eq!(
            c("stell einen wecker um halb acht"),
            Some(Command::AlarmSet {
                hour: 7,
                minute: 30
            })
        );
        assert_eq!(
            c("weck mich um viertel vor sieben"),
            Some(Command::AlarmSet {
                hour: 6,
                minute: 45
            })
        );
        assert_eq!(
            c("stell einen wecker um sieben uhr abends"),
            Some(Command::AlarmSet {
                hour: 19,
                minute: 0
            })
        );
        assert_eq!(
            c("stell die lautstärke auf fünfzig prozent"),
            Some(Command::VolumeSet { percent: 50 })
        );
        assert_eq!(
            c("maximale lautstärke"),
            Some(Command::VolumeSet { percent: 100 })
        );
        assert_eq!(
            c("stoppe den timer für nudeln"),
            Some(Command::TimerCancel {
                name: Some("Nudeln".into())
            })
        );
        assert_eq!(
            c("nicht stören für eine stunde"),
            Some(Command::DoNotDisturb {
                seconds: Some(3600)
            })
        );
        assert_eq!(c("ja bitte"), Some(Command::Yes));
        assert_eq!(c("nein danke"), Some(Command::No));
        assert_eq!(c("vielen dank"), Some(Command::Silence));
        assert_eq!(c("mach das licht an"), None);
        let words = super::answer_words(
            include_str!("../../../../characters/alfred/grammar/de.toml"),
            false,
        )
        .unwrap();
        assert_eq!(words.classify("Ja, bitte."), Some(true));
        assert_eq!(words.classify("nein"), Some(false));
    }

    /// The radio's phrases in Italian and English; the music phrases (phase 1 wired them to the
    /// radio) still mean the music; Dutch and German have none yet.
    #[test]
    fn alfred_radio_reflexes() {
        let it = alfred("it");
        for p in ["radio", "metti la radio", "accendi la radio"] {
            assert_eq!(it.command(p), Some(Command::RadioOn), "{p}");
        }
        for p in [
            "cambia stazione",
            "prossima stazione",
            "stazione successiva",
        ] {
            assert_eq!(it.command(p), Some(Command::RadioNext), "{p}");
        }
        for p in ["ferma la radio", "spegni la radio"] {
            assert_eq!(it.command(p), Some(Command::RadioOff), "{p}");
        }
        assert_eq!(it.command("ferma la musica"), Some(Command::MusicPause));
        assert_eq!(it.command("riprendi la musica"), Some(Command::MusicPlay));
        assert_eq!(it.command("prossima canzone"), Some(Command::MusicNext));
        let en = alfred("en");
        for p in [
            "radio",
            "play the radio",
            "turn on the radio",
            "turn the radio on",
        ] {
            assert_eq!(en.command(p), Some(Command::RadioOn), "{p}");
        }
        for p in ["change station", "change the station", "next station"] {
            assert_eq!(en.command(p), Some(Command::RadioNext), "{p}");
        }
        for p in ["stop the radio", "turn off the radio", "turn the radio off"] {
            assert_eq!(en.command(p), Some(Command::RadioOff), "{p}");
        }
        assert_eq!(en.command("stop the music"), Some(Command::MusicPause));
        assert_eq!(en.command("next song"), Some(Command::MusicNext));
        for lang in ["nl", "de"] {
            assert_eq!(alfred(lang).command("radio"), None, "{lang}");
        }
    }

    /// The news in Italian and English only; a question about the news, or about what the radio
    /// has on, is Home Assistant's.
    #[test]
    fn alfred_news_reflexes() {
        for (lang, yes, no) in [
            (
                "it",
                &[
                    "le notizie",
                    "il notiziario",
                    "il giornale radio",
                    "dimmi le notizie",
                    "metti le notizie",
                ][..],
                &[
                    "notizie",
                    "il giornale",
                    "che notizie ci sono sul calcio",
                    "cosa danno alla radio",
                ][..],
            ),
            (
                "en",
                &["the news", "what is the news", "what's the news", "play the news"],
                &[
                    "news",
                    "what is the news about football",
                    "what's on the radio",
                    "what is on the radio tonight",
                ],
            ),
        ] {
            let g = alfred(lang);
            for p in yes {
                assert_eq!(g.command(p), Some(Command::News), "{lang} {p}");
            }
            for p in no {
                assert_eq!(g.command(p), None, "{lang} {p}");
            }
        }
        for (lang, p) in [
            ("nl", "het nieuws"),
            ("nl", "wat is het nieuws"),
            ("de", "die nachrichten"),
            ("de", "was gibt es neues"),
        ] {
            assert_eq!(alfred(lang).command(p), None, "{lang} {p}");
        }
    }

    /// "radio" alone is a reflex only as the whole, sure utterance: a sentence that mentions the
    /// radio comes from Vosk's closed grammar with `[unk]` around the word, or (when Vosk drops
    /// the words it cannot place) as the word alone inside longer speech; neither is acted on.
    #[test]
    fn radio_alone_and_sentences_that_mention_it() {
        let vad_with_speech = |from: f32, to: f32| {
            let mut v = crate::vad::Vad::new();
            let mut t = 0.0f32;
            let mut seed = 1u32;
            while t < to + 1.0 {
                let speaking = t + 0.01 >= from && t + 0.01 < to;
                let f: Vec<i16> = (0..crate::vad::FRAME)
                    .map(|i| {
                        if speaking {
                            ((i as f32 * 0.2).sin() * 0.05 * 32767.0) as i16
                        } else {
                            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                            (((seed >> 16) as f32 / 32768.0 - 1.0) * 0.001 * 32767.0) as i16
                        }
                    })
                    .collect();
                v.push(&f);
                t += 0.02;
            }
            v
        };
        let word = |w: &str, conf: f32, start: f32, end: f32| Word {
            word: w.into(),
            conf,
            start,
            end,
        };
        for lang in ["it", "en"] {
            let g = alfred(lang);
            // The word alone, sure, the speech it covers: the radio.
            let alone = [word("radio", 0.97, 0.6, 1.0)];
            assert_eq!(
                g.decide_covered("radio", &alone, 0.8, &vad_with_speech(0.6, 1.0)),
                Decision::Accept(Command::RadioOn),
                "{lang}"
            );
            // Unsure: Home Assistant's.
            let unsure = [word("radio", 0.6, 0.6, 1.0)];
            assert_eq!(
                g.decide_covered("radio", &unsure, 0.8, &vad_with_speech(0.6, 1.0)),
                Decision::Reject("unsure")
            );
            // A sentence around the word: [unk] before and after.
            let around = [
                word("[unk]", 0.9, 0.6, 1.4),
                word("radio", 1.0, 1.5, 1.9),
                word("[unk]", 0.9, 2.0, 2.8),
            ];
            assert_eq!(
                g.decide_covered(
                    "[unk] radio [unk]",
                    &around,
                    0.8,
                    &vad_with_speech(0.6, 2.8)
                ),
                Decision::Reject("not in the grammar")
            );
            // Only the words before it: [unk] after the wake tail stays.
            let before = [word("[unk]", 0.9, 0.6, 1.4), word("radio", 1.0, 1.5, 1.9)];
            assert_eq!(
                g.decide_covered("[unk] radio", &before, 0.8, &vad_with_speech(0.6, 1.9)),
                Decision::Reject("not in the grammar")
            );
            // Vosk dropped the rest and wrote only "radio": the speech goes on around it.
            for (from, to) in [(0.6, 2.8), (1.5, 3.2), (0.6, 1.9)] {
                let only = [word("radio", 1.0, 1.5, 1.9)];
                assert_eq!(
                    g.decide_covered("radio", &only, 0.8, &vad_with_speech(from, to)),
                    Decision::Reject("speech outside the words"),
                    "{lang} speech {from}..{to}"
                );
            }
        }
        // The sentences themselves are no phrase of the grammar.
        let it = alfred("it");
        for s in [
            "ho sentito alla radio che domani piove",
            "cosa danno alla radio",
            "la radio",
            "radio radio",
        ] {
            assert_eq!(it.command(s), None, "{s}");
        }
        let en = alfred("en");
        for s in ["what is on the radio tonight", "the radio", "radio station"] {
            assert_eq!(en.command(s), None, "{s}");
        }
    }

    /// An alarm that wakes with the radio, every five minutes; any other time is not a reflex.
    #[test]
    fn an_alarm_with_the_radio() {
        let set = |hour, minute| Some(Command::AlarmSetRadio { hour, minute });
        let it = alfred("it");
        for (p, c) in [
            ("svegliami alle sette con la radio", set(7, 0)),
            ("svegliami alle sei e mezza con la radio", set(6, 30)),
            ("svegliami alle sette e venticinque con la radio", set(7, 25)),
            ("svegliami alle sette meno un quarto con la radio", set(6, 45)),
            ("svegliami alle sette", Some(Command::AlarmSet { hour: 7, minute: 0 })),
            ("svegliami alle sette e ventisei con la radio", None),
            ("svegliami con la radio", None),
        ] {
            assert_eq!(it.command(p), c, "{p}");
        }
        let en = alfred("en");
        for (p, c) in [
            ("wake me up at seven with the radio", set(7, 0)),
            ("wake me up at half past six with the radio", set(6, 30)),
            ("wake me up at seven", Some(Command::AlarmSet { hour: 7, minute: 0 })),
        ] {
            assert_eq!(en.command(p), c, "{p}");
        }
    }

    /// The music off after a while, whichever it is, and not any more; "the radio off" is still at once.
    #[test]
    fn the_music_off_after_a_while() {
        let timer = |minutes| Some(Command::MusicTimer { minutes });
        let it = alfred("it");
        for (p, c) in [
            ("spegni la radio fra mezz'ora", timer(Some(30))),
            ("spegni la musica tra un'ora", timer(Some(60))),
            ("spegni la musica fra novanta minuti", timer(Some(90))),
            ("lascia accesa la radio", timer(None)),
            ("spegni la radio", Some(Command::RadioOff)),
            ("spegni i suoni fra mezz'ora", Some(Command::SoundsTimer { minutes: 30 })),
            // Not offered, or the house's: Home Assistant's.
            ("spegni la radio fra dieci minuti", None),
            ("lascia accesa la luce", None),
            ("spegni la luce fra mezz'ora", None),
            ("lascia accesa", None),
        ] {
            assert_eq!(it.command(p), c, "{p}");
        }
        let en = alfred("en");
        for (p, c) in [
            ("turn off the radio in half an hour", timer(Some(30))),
            ("turn the music off in an hour", timer(Some(60))),
            ("leave the radio on", timer(None)),
            ("turn off the radio", Some(Command::RadioOff)),
            ("leave the light on", None),
            ("turn off the light in half an hour", None),
        ] {
            assert_eq!(en.command(p), c, "{p}");
        }
    }

    /// The background sounds by voice in Italian and English: one on or off by any of its
    /// names, all off, the sleep timer at the screen's choices only; Dutch and German have none.
    #[test]
    fn alfred_sounds_reflexes() {
        let on = |s: &str| Some(Command::SoundOn { sound: s.into() });
        let off = |s: &str| Some(Command::SoundOff { sound: s.into() });
        let timer = |m| Some(Command::SoundsTimer { minutes: m });
        let it = alfred("it");
        for (p, c) in [
            ("metti la pioggia", on("rain")),
            ("metti il camino", on("fireplace")),
            ("aggiungi le onde", on("waves")),
            ("metti il mare", on("waves")),
            ("aggiungi gli uccellini", on("birds")),
            ("metti il rumore della pioggia", on("rain")),
            ("metti il rumore del treno", on("train")),
            ("metti la notte d'estate", on("summer-night")),
            ("aggiungi i grilli", on("summer-night")),
            ("metti il bar", on("coffee-shop")),
            ("metti il temporale", on("storm")),
            ("metti il vento", on("wind")),
            ("metti il ruscello", on("stream")),
            ("metti il rumore bianco", on("white-noise")),
            ("metti il rumore rosa", on("pink-noise")),
            ("togli la pioggia", off("rain")),
            ("togli il camino", off("fireplace")),
            ("ferma le onde", off("waves")),
            ("spegni il suono del vento", off("wind")),
            ("togli il rumore bianco", off("white-noise")),
            ("spegni i suoni", Some(Command::SoundsOff)),
            ("ferma i suoni", Some(Command::SoundsOff)),
            ("spegni tutti i suoni", Some(Command::SoundsOff)),
            ("spegni i suoni fra mezz'ora", timer(30)),
            ("spegni i suoni tra trenta minuti", timer(30)),
            ("spegni i suoni fra un'ora", timer(60)),
            ("ferma i suoni fra sessanta minuti", timer(60)),
            ("spegni i suoni fra un'ora e mezza", timer(90)),
            ("spegni i suoni fra novanta minuti", timer(90)),
        ] {
            assert_eq!(it.command(p), c, "{p}");
        }
        let en = alfred("en");
        for (p, c) in [
            ("play the rain", on("rain")),
            ("add the fireplace", on("fireplace")),
            ("put on the waves", on("waves")),
            ("play ocean sounds", on("waves")),
            ("add the birds", on("birds")),
            ("play the sound of the rain", on("rain")),
            ("play cricket sounds", on("summer-night")),
            ("play the coffee shop", on("coffee-shop")),
            ("play the thunderstorm", on("storm")),
            ("play white noise", on("white-noise")),
            ("play the pink noise", on("pink-noise")),
            ("stop the rain", off("rain")),
            ("stop the fireplace", off("fireplace")),
            ("remove the train", off("train")),
            ("stop rain sounds", off("rain")),
            ("turn the sounds off", Some(Command::SoundsOff)),
            ("stop the sounds", Some(Command::SoundsOff)),
            ("turn off all sounds", Some(Command::SoundsOff)),
            ("turn the sounds off in half an hour", timer(30)),
            ("stop the sounds in thirty minutes", timer(30)),
            ("turn off the sounds in an hour", timer(60)),
            ("turn the sounds off in sixty minutes", timer(60)),
            ("turn the sounds off in an hour and a half", timer(90)),
            ("turn the sounds off in ninety minutes", timer(90)),
        ] {
            assert_eq!(en.command(p), c, "{p}");
        }
        for lang in ["nl", "de"] {
            assert_eq!(alfred(lang).command("metti la pioggia"), None, "{lang}");
        }
    }

    /// The sounds' phrases take nothing from the commands that were there: the house stays
    /// Home Assistant's ("accendi/spegni il camino", "turn off the fireplace" may be a stove: no
    /// sound is turned on or off with the house's verbs), the music, the radio, the timers and a bare stop mean what they meant,
    /// and a sleep timer the screen does not offer is no phrase.
    #[test]
    fn sounds_phrases_leave_the_others_alone() {
        let it = alfred("it");
        for p in [
            "accendi la luce",
            "spegni la luce",
            "spegni il fuoco",
            "accendi il fuoco",
            "accendi il camino",
            "spegni il camino",
            "spegni il vento",
            "accendi il rumore bianco",
            "metti la pioggia in cucina",
            "la pioggia",
            "pioggia",
            "metti il caffè",
            "spegni i suoni fra dieci minuti",
            "spegni i suoni fra due ore",
            "spegni i suoni fra quarantacinque minuti",
        ] {
            assert!(
                !matches!(
                    it.command(p),
                    Some(
                        Command::SoundOn { .. }
                            | Command::SoundOff { .. }
                            | Command::SoundsOff
                            | Command::SoundsTimer { .. }
                    )
                ),
                "{p}"
            );
        }
        assert_eq!(it.command("accendi la luce"), None);
        assert_eq!(it.command("stop"), Some(Command::MusicPause));
        assert_eq!(it.command("ferma"), Some(Command::MusicPause));
        assert_eq!(it.command("ferma la musica"), Some(Command::MusicPause));
        assert_eq!(it.command("spegni la radio"), Some(Command::RadioOff));
        assert_eq!(it.command("metti la radio"), Some(Command::RadioOn));
        assert_eq!(
            it.command("timer cinque minuti"),
            Some(Command::TimerStart {
                seconds: 300,
                name: None
            })
        );
        assert_eq!(
            it.command("spegni il timer"),
            Some(Command::TimerCancel { name: None })
        );
        assert_eq!(it.command("spegni lo schermo"), Some(Command::ScreenOff));
        let en = alfred("en");
        for p in [
            "turn on the light",
            "turn off the fire",
            "turn off the fireplace",
            "turn on the fireplace",
            "turn on the rain",
            "play the rain in the kitchen",
            "rain",
            "turn the sounds off in ten minutes",
            "turn the sounds off in two hours",
        ] {
            assert_eq!(en.command(p), None, "{p}");
        }
        assert_eq!(en.command("stop"), Some(Command::MusicPause));
        assert_eq!(en.command("stop the music"), Some(Command::MusicPause));
        assert_eq!(en.command("play the music"), Some(Command::MusicPlay));
        assert_eq!(en.command("turn on the radio"), Some(Command::RadioOn));
        assert_eq!(
            en.command("stop the timer"),
            Some(Command::TimerCancel { name: None })
        );
    }

    /// Every word the sounds' phrases add is in the vocabulary of vosk-model-small-it-0.22 and
    /// vosk-model-small-en-us-0.15 (checked against the word tables in their graph/Gr.fst, as
    /// tools/slim-vosk-model.py reads them, when this was written): listed here so that a change
    /// adding a word shows up and gets checked.
    #[test]
    fn sounds_words_are_the_known_ones() {
        let words = |lang: &str| {
            let g = alfred(lang);
            let mut w = std::collections::BTreeSet::new();
            for (p, c) in &g.phrases {
                if matches!(
                    c,
                    Command::SoundOn { .. }
                        | Command::SoundOff { .. }
                        | Command::SoundsOff
                        | Command::SoundsTimer { .. }
                ) {
                    w.extend(p.split(' ').map(String::from));
                }
            }
            w.into_iter().collect::<Vec<_>>().join(" ")
        };
        assert_eq!(
            words("it"),
            "aggiungi bar bianco caffetteria camino d'estate degli dei del della delle di \
             ferma fra gli grilli i il la le mare metti mezz'ora mezza notte novanta \
             onde pioggia rosa rumore ruscello sessanta sottofondo spegni suoni suono \
             temporale togli tra treno trenta tutti uccelli uccellini un'ora \
             vento e minuti"
                .split_whitespace()
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>()
                .join(" ")
        );
        assert_eq!(
            words("en"),
            "a add all an and background bird birds cafe coffee cricket crickets fireplace half \
             hour in minutes night ninety noise ocean of off on one pink play put rain remove river \
             sea shop sixty sound sounds stop storm stream summer the thirty thunder \
             thunderstorm train turn wave waves white wind"
                .split_whitespace()
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>()
                .join(" ")
        );
    }

    /// More time, a pause and going on, of the timer or of one by name; what is near them stays what it
    /// was, or Home Assistant's.
    #[test]
    fn a_timer_is_changed_by_voice() {
        let add = |seconds, name: Option<&str>| Command::TimerAdd {
            seconds,
            name: name.map(Into::into),
        };
        let of = |name: &str| Some(name.to_string());
        let (it, en) = (alfred("it"), alfred("en"));
        for (g, phrase, want) in [
            (&it, "aggiungi cinque minuti al timer", add(300, None)),
            (&it, "aggiungi un'ora e mezza al timer", add(5400, None)),
            (
                &it,
                "aggiungi dieci minuti al timer della pasta",
                add(600, Some("Pasta")),
            ),
            (
                &it,
                "metti in pausa il timer",
                Command::TimerPause { name: None },
            ),
            (
                &it,
                "riprendi il timer del forno",
                Command::TimerResume { name: of("Forno") },
            ),
            (&it, "metti in pausa", Command::MusicPause),
            (&it, "riprendi", Command::MusicPlay),
            (&it, "ferma il timer", Command::TimerCancel { name: None }),
            (&en, "add five minutes to the timer", add(300, None)),
            (
                &en,
                "add an hour to the oven timer",
                add(3600, Some("Oven")),
            ),
            (
                &en,
                "pause the pasta timer",
                Command::TimerPause { name: of("Pasta") },
            ),
            (&en, "resume the timer", Command::TimerResume { name: None }),
            (&en, "pause", Command::MusicPause),
            (&en, "resume", Command::MusicPlay),
        ] {
            assert_eq!(g.command(phrase), Some(want), "{phrase}");
        }
        for p in [
            "togli due minuti al timer",
            "aggiungi un minuto e dieci secondi al timer",
            "aggiungi il latte alla lista",
            "aggiungi dieci minuti",
            "metti in pausa il film",
            "metti in pausa la lavatrice",
            "riprendi il film",
            "riprendi il timer della luce",
        ] {
            assert_eq!(it.command(p), None, "{p}");
        }
        for p in [
            "take two minutes off the timer",
            "add milk to the list",
            "add five minutes",
            "pause the film",
            "pause the vacuum",
            "resume the vacuum",
        ] {
            assert_eq!(en.command(p), None, "{p}");
        }
    }

    /// The alarms by voice, and what sounds like them and is somebody else's.
    #[test]
    fn alarms_by_voice() {
        let at = |hour, minute| Command::AlarmCancelAt { hour, minute };
        let snooze = |minutes| Command::Snooze { minutes };
        let (it, en) = (alfred("it"), alfred("en"));
        for (g, phrase, want) in [
            (&it, "cancella la sveglia", Command::AlarmCancel),
            (&it, "cancella la sveglia delle sette", at(7, 0)),
            (&it, "cancella la sveglia delle sette e mezza", at(7, 30)),
            (&it, "cancella la sveglia delle otto meno dieci", at(7, 50)),
            (&it, "cancella la sveglia delle sette di sera", at(19, 0)),
            (&it, "cancella la sveglia dell'una e un quarto", at(1, 15)),
            (&it, "cancella la sveglia di mezzogiorno", at(12, 0)),
            (&it, "salta la prossima sveglia", Command::AlarmSkip),
            (&it, "domani non svegliarmi", Command::AlarmSkipTomorrow),
            (&it, "che sveglie ho", Command::AlarmList),
            (&it, "a che ora è la sveglia", Command::AlarmList),
            (&it, "rimanda", snooze(None)),
            (&it, "ancora dieci minuti", snooze(Some(10))),
            (&it, "altri cinque minuti", snooze(Some(5))),
            (&en, "cancel the alarm at seven", at(7, 0)),
            (&en, "cancel the alarm at half past seven", at(7, 30)),
            (&en, "cancel the alarm at seven in the evening", at(19, 0)),
            (&en, "cancel the alarm at seven oh five", at(7, 5)),
            (&en, "skip the next alarm", Command::AlarmSkip),
            (&en, "don't wake me up tomorrow", Command::AlarmSkipTomorrow),
            (&en, "what alarms do i have", Command::AlarmList),
            (&en, "snooze", snooze(None)),
            (&en, "snooze for fifteen minutes", snooze(Some(15))),
            (&en, "skip song", Command::MusicNext),
        ] {
            assert_eq!(g.command(phrase), Some(want), "{phrase}");
        }
        for p in [
            // Who says these means the morning's one, and may not be given the evening's.
            "cancella la sveglia delle sette di mattina",
            "cancella la sveglia delle sette e tre",
            "ancora venti minuti",
            "ancora",
            "altri due minuti",
            "rimanda la riunione",
            "salta la prossima",
            "salta la prossima riunione",
            "non svegliarmi",
            "domani non svegliare i bambini",
            "disattiva l'allarme",
            "salta l'allarme",
        ] {
            assert_eq!(it.command(p), None, "{p}");
        }
        for p in [
            "cancel the alarm at seven in the morning",
            "cancel the alarm at seven oh three",
            "skip",
            "skip the alarm",
            "ten more minutes",
            "another minute",
            "disarm the alarm",
            "turn off the alarm system",
            "don't wake me",
        ] {
            assert_eq!(en.command(p), None, "{p}");
        }
    }

    #[test]
    fn a_recipe_has_its_words_and_the_music_keeps_its_own() {
        let (it, en) = (alfred("it"), alfred("en"));
        for (g, phrase, want) in [
            (&it, "avanti", Command::RecipeNext),
            (&it, "prossimo passo", Command::RecipeNext),
            (&it, "indietro", Command::RecipeBack),
            (&it, "avvia il timer", Command::RecipeTimer),
            (&it, "ingredienti", Command::RecipeIngredients),
            (&it, "chiudi la ricetta", Command::RecipeClose),
            (&it, "passa alla prossima", Command::MusicNext),
            (&it, "canzone successiva", Command::MusicNext),
            (&it, "canzone precedente", Command::MusicPrevious),
            (&it, "stazione successiva", Command::RadioNext),
            (&en, "next step", Command::RecipeNext),
            (&en, "go back", Command::RecipeBack),
            (&en, "start the timer", Command::RecipeTimer),
            (&en, "ingredients", Command::RecipeIngredients),
            (&en, "close the recipe", Command::RecipeClose),
            (&en, "next song", Command::MusicNext),
            (&en, "go back to the previous song", Command::MusicPrevious),
            (&en, "next station", Command::RadioNext),
            (&en, "go ahead", Command::Yes),
        ] {
            assert_eq!(g.command(phrase), Some(want), "{phrase}");
        }
        for p in [
            "avanti tutta",
            "torna indietro di due canzoni",
            "prossima",
            "successiva",
            "passo",
            "vai avanti di dieci minuti",
        ] {
            assert_eq!(it.command(p), None, "{p}");
        }
        for p in [
            "next",
            "back",
            "go",
            "go back two songs",
            "start the timer for the pasta",
        ] {
            assert_eq!(en.command(p), None, "{p}");
        }
    }

    /// The phrases of the spoken test set, as words: a `p` is a command, an `n` is not.
    #[test]
    fn the_test_set_is_right_about_the_grammar() {
        for (lang, set) in [
            ("it", include_str!("../../fixtures/phrases-it.tsv")),
            ("en", include_str!("../../fixtures/phrases-en.tsv")),
        ] {
            let g = alfred(lang);
            for l in set.lines().filter(|l| l.starts_with(['p', 'n'])) {
                let (id, text) = l.split_once('\t').unwrap();
                assert_eq!(g.command(text).is_some(), id.starts_with('p'), "{lang} {id} {text}");
            }
        }
    }

    #[test]
    fn alfred_grammars_stay_small() {
        // Vosk compiles the phrase list at start: keep it within reach of the device.
        // (15 % more than in version 0.8 at the most).
        for (lang, most) in [
            ("it", 34_400),
            ("en", 20_000),
            ("nl", 25_000),
            ("de", 30_000),
        ] {
            let n = alfred(lang).len();
            eprintln!("{lang}: {n} phrases");
            assert!(n < most, "{lang}: {n} phrases");
        }
    }
