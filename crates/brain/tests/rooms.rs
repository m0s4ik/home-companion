// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Which devices a command is for (`home_control`, `home_later`), in four languages: the words
//! the model quotes must have been said, what nobody named is this device's room, and nothing is
//! ever done elsewhere instead. What people say, sentence by sentence, is in said.rs. The home is
//! in Rome; it is Sunday 8 November 2026, four in the afternoon.

mod common;

use std::path::PathBuf;
use std::sync::{Arc, Once};

use brain::agent::Brain;
use brain::clock::ManualClock;
use common::*;
use serde_json::{Value, json};

const EIGHT: &str = "2026-11-09T08:00:00+01:00";

/// One home in one language: this device's room, two others, and a light with a name of its own.
struct Words {
    lang: &'static str,
    /// This device's room, and the two others.
    rooms: [&'static str; 3],
    /// The lights: two here, two in the second room, one in the third, one there by name.
    lights: [&'static str; 6],
    /// A blind in each of the first two rooms, and the word for it.
    blinds: [&'static str; 3],
    /// "Turn on the light", and its words for the light.
    on: (&'static str, &'static str),
    /// "Turn on the light in the" second room; those of the room.
    on_second: (&'static str, &'static str),
    /// "In two minutes turn off the" named light; those of the light.
    later_named: (&'static str, &'static str),
    /// "Turn off all the lights"; "the whole house", as a model says it.
    all: (&'static str, &'static str, &'static str),
    /// A room nobody has.
    unknown: (&'static str, &'static str),
    /// "And in the" third room?
    and_third: (&'static str, &'static str),
    now_off: &'static str,
    /// The assistant asks about the second room; the user's yes; the words for the room.
    asks: (&'static str, &'static str, &'static str),
    /// Sentences, the repeat they say and its words.
    repeats: [(&'static str, &'static str, &'static str); 5],
}

const WORDS: [Words; 4] = [
    Words {
        lang: "en",
        rooms: ["Playroom", "Kitchen", "Attic"],
        lights: [
            "Lamp",
            "Shelf",
            "Sink light",
            "Table light",
            "Beam",
            "Lamp beacon",
        ],
        blinds: ["Blind left", "Blind right", "blind"],
        on: ("Turn on the light, please", "the light"),
        on_second: ("Turn on the light in the kitchen", "in the kitchen"),
        later_named: ("In two minutes turn off the lamp beacon", "the lamp beacon"),
        all: ("Turn off all the lights", "all the lights", "whole house"),
        unknown: ("Turn off the light in the cellar", "in the cellar"),
        and_third: ("And in the attic?", "in the attic"),
        now_off: "Now turn it off",
        asks: ("Do you mean the kitchen?", "Yes, that one", "the kitchen"),
        repeats: [
            (
                "Every weekday at eight turn on the lamp beacon",
                "weekdays",
                "every weekday",
            ),
            (
                "From Monday to Friday at eight turn on the lamp beacon",
                "weekdays",
                "from Monday to Friday",
            ),
            (
                "At eight every weekend turn on the lamp beacon",
                "weekend",
                "every weekend",
            ),
            (
                "Every Monday at eight turn on the lamp beacon",
                "weekly",
                "every Monday",
            ),
            (
                "Every day at eight turn on the lamp beacon",
                "daily",
                "every day",
            ),
        ],
    },
    Words {
        lang: "it",
        rooms: ["Sala giochi", "Cucina", "Soffitta"],
        lights: [
            "Lampada",
            "Mensola",
            "Luce lavello",
            "Luce tavolo",
            "Trave",
            "Luce faro",
        ],
        blinds: ["Tapparella sinistra", "Tapparella destra", "tapparella"],
        on: ("Accendi la luce, per favore", "la luce"),
        on_second: ("Accendi la luce in cucina", "in cucina"),
        later_named: ("Fra due minuti spegni la luce faro", "la luce faro"),
        all: ("Spegni tutte le luci", "tutte le luci", "tutta la casa"),
        unknown: ("Spegni la luce della cantina", "della cantina"),
        and_third: ("E in soffitta?", "in soffitta"),
        now_off: "Ora spegnila",
        asks: ("Intende la cucina?", "Sì, quella", "la cucina"),
        repeats: [
            (
                "Ogni giorno feriale alle otto accendi la luce faro",
                "weekdays",
                "ogni giorno feriale",
            ),
            (
                "Dal lunedì al venerdì alle otto accendi la luce faro",
                "weekdays",
                "dal lunedì al venerdì",
            ),
            (
                "Ogni fine settimana alle otto accendi la luce faro",
                "weekend",
                "ogni fine settimana",
            ),
            (
                "Ogni lunedì alle otto accendi la luce faro",
                "weekly",
                "ogni lunedì",
            ),
            (
                "Tutti i giorni alle otto accendi la luce faro",
                "daily",
                "tutti i giorni",
            ),
        ],
    },
    Words {
        lang: "de",
        rooms: ["Spielzimmer", "Küche", "Dachboden"],
        lights: [
            "Lampe",
            "Regal",
            "Spüle",
            "Tischlampe",
            "Balken",
            "Licht Leuchtturm",
        ],
        blinds: ["Rollladen links", "Rollladen rechts", "rollladen"],
        on: ("Mach bitte das Licht an", "das Licht"),
        on_second: ("Mach das Licht in der Küche an", "in der Küche"),
        later_named: (
            "Schalte in zwei Minuten das Licht Leuchtturm aus",
            "das Licht Leuchtturm",
        ),
        all: ("Schalte alle Lichter aus", "alle Lichter", "ganzes Haus"),
        unknown: ("Mach das Licht im Keller aus", "im Keller"),
        and_third: ("Und auf dem Dachboden?", "auf dem Dachboden"),
        now_off: "Jetzt mach es aus",
        asks: ("Meinen Sie die Küche?", "Ja, genau die", "die Küche"),
        repeats: [
            (
                "Schalte werktags um acht das Licht Leuchtturm an",
                "weekdays",
                "werktags",
            ),
            (
                "Schalte Montag bis Freitag um acht das Licht Leuchtturm an",
                "weekdays",
                "Montag bis Freitag",
            ),
            (
                "Schalte jedes Wochenende um acht das Licht Leuchtturm an",
                "weekend",
                "jedes Wochenende",
            ),
            (
                "Schalte jeden Montag um acht das Licht Leuchtturm an",
                "weekly",
                "jeden Montag",
            ),
            (
                "Schalte jeden Tag um acht das Licht Leuchtturm an",
                "daily",
                "jeden Tag",
            ),
        ],
    },
    Words {
        lang: "nl",
        rooms: ["Speelkamer", "Keuken", "Zolder"],
        lights: [
            "Lamp",
            "Plank",
            "Spoelbak",
            "Tafellamp",
            "Balk",
            "Lamp vuurtoren",
        ],
        blinds: ["Rolluik links", "Rolluik rechts", "rolluik"],
        on: ("Doe het licht aan, alsjeblieft", "het licht"),
        on_second: ("Doe het licht in de keuken aan", "in de keuken"),
        later_named: (
            "Doe over twee minuten de lamp vuurtoren uit",
            "de lamp vuurtoren",
        ),
        all: ("Doe alle lampen uit", "alle lampen", "hele huis"),
        unknown: ("Doe het licht in de kelder uit", "in de kelder"),
        and_third: ("En op zolder?", "op zolder"),
        now_off: "Doe het nu uit",
        asks: ("Bedoelt u de keuken?", "Ja, die", "de keuken"),
        repeats: [
            (
                "Doe op werkdagen om acht uur de lamp vuurtoren aan",
                "weekdays",
                "op werkdagen",
            ),
            (
                "Doe van maandag tot en met vrijdag om acht uur de lamp vuurtoren aan",
                "weekdays",
                "van maandag tot en met vrijdag",
            ),
            (
                "Doe elk weekend om acht uur de lamp vuurtoren aan",
                "weekend",
                "elk weekend",
            ),
            (
                "Doe elke maandag om acht uur de lamp vuurtoren aan",
                "weekly",
                "elke maandag",
            ),
            (
                "Doe elke dag om acht uur de lamp vuurtoren aan",
                "daily",
                "elke dag",
            ),
        ],
    },
];

const HERE: [&str; 2] = ["light.here_1", "light.here_2"];
const SECOND: [&str; 2] = ["light.second_1", "light.second_2"];
const NAMED: &str = "light.named";

struct H {
    w: &'static Words,
    b: Brain,
    f: Fake,
    seen: usize,
    id: u64,
    dir: PathBuf,
}

impl H {
    fn new(name: &str, w: &'static Words) -> H {
        H::with(name, w, |_| {})
    }

    fn with(name: &str, w: &'static Words, change: impl FnOnce(&mut Fake)) -> H {
        static ROME: Once = Once::new();
        // SAFETY: once, before any test of this process reads the time zone.
        ROME.call_once(|| unsafe { std::env::set_var("TZ", "Europe/Rome") });
        let ([here, second, third], l) = (w.rooms, w.lights);
        let mut f = Fake {
            exposed: exposed(&[
                (HERE[0], l[0], ""),
                (HERE[1], l[1], ""),
                (SECOND[0], l[2], ""),
                (SECOND[1], l[3], ""),
                ("light.third", l[4], ""),
                (NAMED, l[5], ""),
                ("cover.here", w.blinds[0], "shutter"),
                ("cover.second", w.blinds[1], "shutter"),
                ("lock.door", "Safe", ""),
                ("scene.home_companion_undo_3", "home_companion_undo_3", ""),
                (
                    "scene.home_companion_undo_attic_4",
                    "home_companion_undo_attic_4",
                    "",
                ),
            ]),
            areas: vec![
                (HERE[0], here),
                (HERE[1], here),
                (SECOND[0], second),
                (SECOND[1], second),
                ("light.third", third),
                (NAMED, third),
                ("cover.here", here),
                ("cover.second", second),
                ("assist_satellite.here", here),
            ],
            states: vec![("assist_satellite.here", "Alfred")],
            ..Fake::default()
        };
        change(&mut f);
        let (mut cfg, dir) = setup(&format!("rooms-{name}-{}", w.lang), &fake_ha(f.clone()));
        cfg.language = w.lang.into();
        cfg.jobs.satellite_entity = "assist_satellite.here".into();
        let clock = Arc::new(ManualClock::new(1_794_150_000_000));
        f.clocks.lock().unwrap().push(clock.clone());
        let b = Brain::with_clock(cfg, clock).unwrap();
        H {
            w,
            b,
            f,
            seen: 0,
            id: 0,
            dir,
        }
    }

    /// What the user says, first of a conversation or going on from the last answer.
    fn say(&mut self, text: &str, follows: bool) {
        self.id += 1;
        self.b.turn_on(self.id, text, None, follows);
    }

    fn answers(&self, text: &str) {
        self.b.turn_end(self.id, text);
    }

    fn control(&self, args: Value) -> Value {
        self.b.mcp_call("home_control", &args).0
    }

    /// The error of a call that does nothing.
    fn no(&self, args: Value) -> String {
        let r = self.control(args.clone());
        let e = r["error"].as_str();
        e.unwrap_or_else(|| panic!("{}: {args}: {r}", self.w.lang))
            .to_string()
    }

    /// `home_control` with `args` over "turn the lights on" does it to these devices, and no
    /// other.
    fn turns_on(&mut self, args: Value, devices: &[&str]) {
        let mut a = json!({"domain": "light", "service": "turn_on"});
        for (k, v) in args.as_object().unwrap() {
            a[k] = v.clone();
        }
        let r = self.control(a.clone());
        let done = self.done();
        assert_eq!(done, devices, "{}: {a}: {r}", self.w.lang);
        if devices.is_empty() {
            assert!(r["error"].is_string(), "{}: {a}: {r}", self.w.lang);
        }
    }

    /// The lights touched since the last look, sorted.
    fn done(&mut self) -> Vec<String> {
        let all = services(&self.f);
        let mut new: Vec<String> = all[self.seen..]
            .iter()
            .filter_map(|s| s.split_once(' '))
            .filter(|(service, _)| service.starts_with("light."))
            .map(|(_, id)| id.to_string())
            .collect();
        self.seen = all.len();
        new.sort();
        new
    }

    /// `home_later` for tomorrow at eight: the devices of the automations made since the last
    /// look.
    fn plans(&mut self, args: Value) -> (Value, Vec<String>) {
        let before = self.f.automations().len();
        let mut a = json!({"service": "turn_off", "when": EIGHT});
        for (k, v) in args.as_object().unwrap() {
            a[k] = v.clone();
        }
        let r = self.b.mcp_call("home_later", &a).0;
        let ids = self.f.automations()[before..]
            .iter()
            .flat_map(|a| {
                let ids = a.config["actions"][0]["target"]["entity_id"].clone();
                ids.as_array().unwrap().clone()
            })
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        (r, ids)
    }
}

impl Drop for H {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const THIRD: [&str; 2] = [NAMED, "light.third"];
const NONE: [&str; 0] = [];

fn every() -> Vec<&'static str> {
    let mut all = [&HERE[..], &SECOND, &THIRD].concat();
    all.sort_unstable();
    all
}

fn add(f: &mut Fake, id: &'static str, name: &str, area: &'static str) {
    let mut e = f.exposed.lock().unwrap();
    e.push((id.into(), name.into(), String::new()));
    if !area.is_empty() {
        f.areas.push((id, area));
    }
}

/// "In two minutes turn off the lamp beacon", and the model plans the lights of a room nobody
/// named: it happened, and nothing said so.
#[test]
fn a_room_nobody_named_is_refused() {
    for w in &WORDS {
        let mut h = H::new("not-named", w);
        let (said, light) = w.later_named;
        h.say(said, false);
        // Without words, with words nobody said, with the whole sentence, with those of the light.
        for words in ["", w.on_second.1, said, light] {
            let (r, ids) =
                h.plans(json!({"area": w.rooms[1], "domain": "light", "place_words": words}));
            assert_eq!(ids, NONE, "{}: {words:?}: {r}", w.lang);
            let e = r["error"].as_str().unwrap();
            assert!(e.contains("place_words"), "{e}");
            assert_eq!(e.contains(NAMED), words == light, "{e}");
        }
        // As it should be: the name as it was said.
        let named = json!({"entity_id": light, "place_words": light});
        let (r, ids) = h.plans(named.clone());
        assert_eq!(ids, [NAMED], "{}: {r}", w.lang);
        h.turns_on(named, &[NAMED]);
    }
}

/// "Turn on the light": here. Any other place is refused, whatever the model says for it.
#[test]
fn nothing_named_is_this_room() {
    for w in &WORDS {
        let mut h = H::new("here", w);
        let (said, light) = w.on;
        h.say(said, false);
        for words in ["", light] {
            for (key, target) in [
                ("domain", "light"),
                ("entity_id", "light"),
                ("area", w.rooms[0]),
            ] {
                h.turns_on(json!({key: target, "place_words": words}), &HERE);
            }
            for (key, target) in [
                ("area", w.rooms[1]),
                ("area", w.rooms[2]),
                ("area", w.all.2),
                ("area", "Lounge"),
                ("entity_id", SECOND[0]),
                ("entity_id", w.lights[5]),
            ] {
                h.turns_on(json!({key: target, "place_words": words}), &[]);
            }
            h.turns_on(json!({"entity_ids": SECOND, "place_words": words}), &[]);
            h.turns_on(
                json!({"entity_id": HERE[1], "place_words": words}),
                &HERE[1..],
            );
        }
        let e = h.no(json!({"service": "turn_on", "area": w.rooms[1], "place_words": ""}));
        assert!(e.contains(w.rooms[0]) && e.contains("without area"), "{e}");
        // Words nobody said, and all of what was said.
        for words in [w.on_second.1, said] {
            h.turns_on(json!({"area": w.rooms[1], "place_words": words}), &[]);
        }
        // For later the same.
        h.say(&format!("{said} 20:30"), false);
        let (r, ids) = h.plans(json!({"area": w.rooms[1], "place_words": ""}));
        assert_eq!(ids, NONE, "{r}");
        let (r, ids) = h.plans(json!({"place_words": ""}));
        assert_eq!(ids, HERE, "{r}");
    }
}

/// The words were said: the call is done as it is, and never as another one.
#[test]
fn what_was_named_is_done_as_given() {
    for w in &WORDS {
        let mut h = H::new("named", w);
        let (said, words) = w.on_second;
        h.say(said, false);
        let [here, second, third] = w.rooms;
        for words in [
            words.to_string(),
            words.to_uppercase(),
            format!("«{words}».").replace('ü', "u\u{308}"),
            second.to_string(),
        ] {
            h.turns_on(json!({"area": second, "place_words": words}), &SECOND);
        }
        h.turns_on(
            json!({"area": second.to_uppercase(), "place_words": [words]}),
            &SECOND,
        );
        h.turns_on(json!({"entity_ids": SECOND, "place_words": words}), &SECOND);
        // The very name of the second room is not for another one.
        for area in [here, third] {
            h.turns_on(json!({"area": area, "place_words": words}), &[]);
        }
        h.turns_on(json!({"entity_id": NAMED, "place_words": words}), &[]);
        // Quoted, and nothing given for it: the words are the whole name of the room.
        h.turns_on(json!({"place_words": words}), &SECOND);
        // A room that is not there: which there are.
        let e = h.no(json!({"service": "turn_on", "area": "Lounge", "place_words": words}));
        assert!(e.contains(third), "{e}");
        let (said, words) = w.unknown;
        h.say(said, false);
        h.turns_on(json!({"place_words": words}), &[]);
        h.turns_on(json!({"area": words, "place_words": words}), &[]);
    }
}

/// "All the lights", and all but some: only when they were said.
#[test]
fn the_whole_house_and_what_is_left_out() {
    for w in &WORDS {
        // A group of lights of the first two rooms: not as a whole.
        let mut h = H::with("all", w, |f| {
            add(f, "light.group", "Pair", "");
            f.groups = vec![("light.group", vec![HERE[0], SECOND[0]])];
            add(f, "scene.film", "Film", "");
            add(f, "scene.dinner", "Dinner", "");
        });
        let (said, words, house) = w.all;
        let all = every();
        h.say(said, false);
        for area in [house, "whole house", "all"] {
            h.turns_on(json!({"area": area, "place_words": words}), &all);
        }
        h.turns_on(json!({"area": house, "place_words": ""}), &[]);
        h.turns_on(json!({"area": house}), &[]);
        let except = |what: Value| json!({"area": house, "place_words": words, "except": what});
        let rest = |out: &[&str]| -> Vec<&str> {
            all.iter().copied().filter(|l| !out.contains(l)).collect()
        };
        h.turns_on(except(json!([w.rooms[1]])), &rest(&SECOND));
        h.turns_on(except(json!(w.on_second.1)), &rest(&SECOND));
        h.turns_on(except(json!([w.rooms[1], w.rooms[2]])), &HERE);
        h.turns_on(except(json!([w.lights[5]])), &rest(&[NAMED]));
        h.turns_on(
            except(json!([w.lights[1], NAMED])),
            &rest(&[HERE[1], NAMED]),
        );
        h.turns_on(except(json!(["here"])), &rest(&HERE));
        // What is not there is not left out in silence; nor is there anything left to do.
        let mut what = except(json!([w.rooms[1], "Pantry"]));
        what["service"] = json!("turn_off");
        let e = h.no(what.clone());
        assert!(e.contains("except") && e.contains(w.rooms[2]), "{e}");
        what["except"] = json!(w.rooms);
        assert!(h.no(what).contains("except"));
        // Never every scene.
        h.no(json!({"domain": "scene", "service": "turn_on", "area": house, "place_words": words}));
        h.say(house, false);
        let r = h.no(
            json!({"domain": "scene", "service": "turn_on", "area": house, "place_words": house}),
        );
        assert!(r.contains("which scene"), "{r}");
    }
}

/// A conversation goes on: the words may be in what was said before, by either of the two.
#[test]
fn what_a_conversation_goes_on_from() {
    for w in &WORDS {
        let mut h = H::new("goes-on", w);
        let second = json!({"area": w.rooms[1], "place_words": w.on_second.1});
        h.say(w.on_second.0, false);
        h.answers("OK.");
        h.say(w.now_off, true);
        h.turns_on(second.clone(), &SECOND);
        h.answers("OK.");
        h.say(w.and_third.0, true);
        let third = json!({"area": w.rooms[2], "place_words": w.and_third.1});
        h.turns_on(third, &THIRD);
        h.answers("OK.");
        // He asks, and the answer is a yes.
        h.say(w.on.0, false);
        h.answers(w.asks.0);
        h.say(w.asks.1, true);
        h.turns_on(
            json!({"area": w.rooms[1], "place_words": w.asks.2}),
            &SECOND,
        );
        // The wake word again: "turn it off" still goes on from the turn just before.
        h.answers("OK.");
        h.say(w.on_second.0, false);
        h.answers("OK.");
        h.say(w.now_off, false);
        h.turns_on(second.clone(), &SECOND);
        // "Turn on the light" does not, nor anything else two minutes later.
        h.answers("OK.");
        h.say(w.on_second.0, false);
        h.answers("OK.");
        h.say(w.on.0, false);
        h.turns_on(second.clone(), &[]);
        h.turns_on(json!({"place_words": ""}), &HERE);
        h.answers("OK.");
        h.say(w.on_second.0, false);
        h.answers("OK.");
        h.f.clocks.lock().unwrap()[0].advance(120_000);
        h.say(w.now_off, false);
        h.turns_on(second.clone(), &[]);
    }
}

/// Without the parameter (instructions from before it): what the brain can see by itself in the
/// sentence is done, anything else is refused with what to add.
#[test]
fn without_the_parameter() {
    for w in &WORDS {
        let mut h = H::new("missing", w);
        h.say(w.on.0, false);
        for args in [
            json!({}),
            json!({"area": w.rooms[0]}),
            json!({"entity_id": "light"}),
        ] {
            h.turns_on(args, &HERE);
        }
        for args in [
            json!({"area": w.rooms[1]}),
            json!({"area": w.all.2}),
            json!({"entity_id": SECOND[0]}),
        ] {
            h.turns_on(args, &[]);
        }
        let e = h.no(json!({"service": "turn_on", "area": w.rooms[1]}));
        assert!(e.contains("place_words is missing"), "{e}");
        h.say(w.on_second.0, false);
        h.turns_on(json!({"area": w.rooms[1]}), &SECOND);
        h.turns_on(json!({"entity_id": SECOND[0]}), &SECOND[..1]);
        h.turns_on(json!({"area": w.rooms[2]}), &[]);
        h.answers("OK.");
        h.say(w.now_off, true);
        h.turns_on(json!({"area": w.rooms[1]}), &SECOND);
        h.say(w.later_named.0, false);
        h.turns_on(json!({"area": w.rooms[1]}), &[]);
        h.turns_on(json!({"entity_id": w.lights[5]}), &[NAMED]);
    }
}

/// Nothing heard (Home Assistant's text chat): the model is taken at its word, as ever.
#[test]
fn without_a_sentence_nothing_is_checked() {
    for w in &WORDS {
        let mut h = H::new("silent", w);
        h.turns_on(json!({"area": w.rooms[1]}), &SECOND);
        h.turns_on(
            json!({"area": w.rooms[1], "place_words": "anything"}),
            &SECOND,
        );
        h.turns_on(json!({"entity_id": w.lights[5]}), &[NAMED]);
        for args in [
            json!({}),
            json!({"area": "Lounge"}),
            json!({"area": w.all.2}),
        ] {
            h.turns_on(args, &[]);
        }
        let e = h.no(json!({"entity_id": w.blinds[2], "service": "close_cover"}));
        assert!(e.contains("ambiguous") && e.contains(w.rooms[1]), "{e}");
        let (r, ids) = h.plans(json!({"entity_id": NAMED, "repeat": "daily"}));
        assert_eq!(ids, [NAMED], "{r}");
        // The turn is over: the call is somebody else's.
        h.say(w.on.0, false);
        h.answers("OK.");
        h.turns_on(json!({"area": w.rooms[1]}), &SECOND);
    }
    // A language without words here: the check needs none.
    let mut h = H::new("french", &WORDS[0]);
    h.b.set_language("fr");
    h.say("Allume la lumière de la cuisine", false);
    h.turns_on(
        json!({"area": "Kitchen", "place_words": "de la cuisine"}),
        &SECOND,
    );
    h.turns_on(json!({"area": "Kitchen", "place_words": "du salon"}), &[]);
}

/// A room by another of its names, or its floor.
#[test]
fn a_room_by_its_other_names() {
    let mut h = H::with("names", &WORDS[0], |f| {
        f.aliases = vec![("Kitchen", "Galley")];
        f.floors = vec![
            ("Kitchen", "Ground floor"),
            ("Attic", "Top floor"),
            ("Playroom", "Top floor"),
        ];
    });
    let top = [HERE[0], HERE[1], NAMED, "light.third"];
    for (said, words, area, devices) in [
        (
            "Light on in the galley",
            "in the galley",
            "Kitchen",
            &SECOND[..],
        ),
        (
            "Light on in the galley",
            "in the galley",
            "the galley",
            &SECOND,
        ),
        ("Light on in the galley", "in the galley", "Attic", &[]),
        (
            "Lights on on the top floor",
            "on the top floor",
            "Top floor",
            &top,
        ),
        (
            "Lights on on the top floor",
            "on the top floor",
            "Attic",
            &THIRD,
        ),
        (
            "Lights on on the top floor",
            "on the top floor",
            "Kitchen",
            &[],
        ),
        // What a word means, the model knows.
        (
            "Light on where we cook",
            "where we cook",
            "Kitchen",
            &SECOND,
        ),
        ("Light on here", "here", "here", &HERE),
        ("Light on here", "here", "Kitchen", &[]),
    ] {
        h.say(said, false);
        h.turns_on(json!({"area": area, "place_words": words}), devices);
    }
}

/// A device by its name: the one called just so, else the one of this room, else which.
#[test]
fn a_device_by_its_name() {
    for w in &WORDS {
        let mut h = H::new("ambiguous", w);
        let (blind, there) = (w.blinds[2], format!("{}, {}", w.blinds[2], w.rooms[1]));
        let set = |words: &str| {
            json!({"entity_id": blind, "place_words": words, "service": "set_cover_position",
                "data": {"position": 20}})
        };
        for (words, right) in [("", 0), (blind, 0), (&there, 1), (w.rooms[1], 1)] {
            for tool in ["home_control", "home_later"] {
                let mut args = set(words);
                args["when"] = json!(EIGHT);
                h.say(&format!("8:00 {there} 20%"), false);
                let r = h.b.mcp_call(tool, &args).0;
                let q = r["asked"]["question"].as_str();
                let q = q.unwrap_or_else(|| panic!("{}: {words:?}: {r}", w.lang));
                assert!(q.contains(w.blinds[right]), "{words:?}: {q}");
            }
        }
    }
    // Two with the word in their names, one of them called just so.
    let mut h = H::with("just-so", &WORDS[0], |f| {
        add(f, "light.big", "Lamp beacon big", "Kitchen")
    });
    h.say("Turn on the lamp beacon", false);
    h.turns_on(
        json!({"entity_id": "lamp beacon", "place_words": "the lamp beacon"}),
        &[NAMED],
    );
    h.turns_on(
        json!({"entity_id": "light.big", "place_words": "the lamp beacon"}),
        &[],
    );
    h.turns_on(
        json!({"entity_id": "beacon", "place_words": "the lamp beacon"}),
        &[],
    );
    // "The fan", and the only one is in another room: by its kind, by its name, by its room.
    let mut h = H::with("only", &WORDS[0], |f| {
        add(f, "fan.second", "Ceiling fan", "Kitchen")
    });
    h.say("Turn on the fan", false);
    for args in [
        json!({"entity_id": "fan"}),
        json!({"entity_id": "ceiling fan"}),
        json!({"domain": "fan", "area": "Kitchen"}),
    ] {
        let mut args = args;
        args["service"] = json!("turn_on");
        args["place_words"] = json!("the fan");
        let r = h.control(args.clone());
        assert_eq!(r["done"], json!(["Ceiling fan"]), "{args}: {r}");
        args["place_words"] = json!("");
        let r = h.control(args.clone());
        assert_eq!(r["done"], json!(["Ceiling fan"]), "{args}: {r}");
        // Not for the light.
        h.say("Turn on the light", false);
        h.no(args.clone());
        args["place_words"] = json!("the light");
        h.no(args);
        h.say("Turn on the fan", false);
    }
    // A blind, and the only ones are there: also without the parameter.
    let mut h = H::with("only-blind", &WORDS[1], |f| {
        f.exposed.lock().unwrap().retain(|e| e.0 != "cover.here");
    });
    h.say("Chiudi la tapparella", false);
    for args in [
        json!({"entity_id": "cover.second", "place_words": "la tapparella"}),
        json!({"entity_id": "cover.second"}),
        json!({"domain": "cover", "area": "Cucina"}),
    ] {
        let mut args = args;
        args["service"] = json!("close_cover");
        let r = h.control(args.clone());
        assert_eq!(
            r["asked"]["question"], "Chiudo Tapparella destra?",
            "{args}: {r}"
        );
        h.say("Chiudi la tapparella", false);
    }
}

/// "Every weekday" is not every day, and what is not repeated is done once.
#[test]
fn how_often_is_what_was_said() {
    for w in &WORDS {
        let mut h = H::new("repeat", w);
        let plan = |h: &mut H, repeat: &str, words: Value| {
            h.plans(json!({"entity_id": NAMED, "place_words": w.later_named.1,
                "repeat": repeat, "repeat_words": words}))
        };
        for (said, right, words) in w.repeats {
            h.say(said, false);
            for words in [json!(""), json!(null), json!("alle Jubeljahre")] {
                let (r, ids) = plan(&mut h, right, words);
                assert_eq!(ids, NONE, "{said}: {r}");
                assert!(r["error"].as_str().unwrap().contains("repeat_words"), "{r}");
            }
            let (r, _) = plan(&mut h, right, json!(words));
            assert_eq!(r["scheduled"][0]["repeat"], right, "{said}: {r}");
            let (r, ids) = plan(&mut h, "daily", json!(words));
            if right != "daily" {
                assert_eq!(ids, NONE, "{said}: {r}");
                assert!(r["error"].as_str().unwrap().contains("\"weekdays\""), "{r}");
            }
            // Not how often: the light, the verb and the hour.
            let (r, ids) = plan(&mut h, right, json!(w.later_named.1));
            assert_eq!(ids, NONE, "{said}: {r}");
        }
        // Once needs no words, and the words may be in the turn it goes on from.
        h.say(w.later_named.0, false);
        let (r, ids) = plan(&mut h, "once", json!(""));
        assert_eq!(ids, [NAMED], "{r}");
        let (said, right, words) = w.repeats[3];
        h.say(said, false);
        h.answers("?");
        h.say("8:30", true);
        let (r, _) = plan(&mut h, right, json!(words));
        assert_eq!(r["scheduled"][0]["repeat"], right, "{r}");
        h.answers("OK.");
        h.say(w.later_named.0, false);
        let (r, _) = plan(&mut h, right, json!(words));
        assert!(r["error"].is_string(), "{r}");
    }
}

/// What the second review found, with the call of a model that understands.
#[test]
fn how_often_in_other_words() {
    let mut wrong = vec![];
    for (i, before, said, repeat, words) in [
        (
            1,
            "Ogni giorno alle otto spegni la luce faro",
            "No, una volta sola",
            "once",
            "",
        ),
        (
            1,
            "Ogni giorno alle otto spegni la luce faro",
            "No, solo il lunedì",
            "weekly",
            "solo il lunedì",
        ),
        (
            1,
            "Ogni giorno alle otto spegni la luce faro",
            "Solo il sabato e la domenica",
            "weekend",
            "il sabato e la domenica",
        ),
        (
            1,
            "",
            "Ricordami ogni lunedì la spazzatura e alle nove spegni la luce faro",
            "once",
            "",
        ),
        (
            1,
            "",
            "Spegni la luce faro alle otto come ogni giorno",
            "once",
            "",
        ),
        (
            1,
            "",
            "Nei giorni feriali alle otto spegni la luce faro",
            "weekdays",
            "nei giorni feriali",
        ),
        (
            1,
            "",
            "Ogni mattina alle otto spegni la luce faro",
            "daily",
            "ogni mattina",
        ),
        (
            1,
            "",
            "Nei giorni feriali ricordami la pillola e ogni giorno alle otto spegni la luce faro",
            "daily",
            "ogni giorno",
        ),
        (
            1,
            "",
            "Tutti i giorni, anche nei weekend, alle otto spegni la luce faro",
            "daily",
            "tutti i giorni",
        ),
        (
            1,
            "",
            "Il sabato e la domenica alle otto spegni la luce faro",
            "weekend",
            "il sabato e la domenica",
        ),
        (
            1,
            "Spegni la luce faro ogni giorno",
            "Alle otto, grazie",
            "daily",
            "ogni giorno",
        ),
        (
            1,
            "Ogni lunedì alle otto spegni la luce faro",
            "Alle otto e mezza",
            "weekly",
            "ogni lunedì",
        ),
        (
            1,
            "",
            "Spegni la luce faro alle otto, è un giorno feriale",
            "once",
            "",
        ),
        (
            0,
            "Every day at eight turn off the lamp beacon",
            "Only this time",
            "once",
            "",
        ),
        (
            0,
            "Every day at eight turn off the lamp beacon",
            "Just Saturday and Sunday",
            "weekend",
            "just Saturday and Sunday",
        ),
        (
            0,
            "",
            "Every day at eight, weekends included, turn off the lamp beacon",
            "daily",
            "every day",
        ),
        (
            2,
            "Mach jeden Tag um acht das Licht Leuchtturm aus",
            "Nur am Montag",
            "weekly",
            "nur am Montag",
        ),
        (
            2,
            "",
            "Mach jeden Tag um acht das Licht Leuchtturm aus, auch am Wochenende",
            "daily",
            "jeden Tag",
        ),
        (
            3,
            "Doe elke dag om acht uur de lamp vuurtoren uit",
            "Alleen op maandag",
            "weekly",
            "op maandag",
        ),
        (
            3,
            "",
            "Doe in het weekend om acht uur de lamp vuurtoren uit",
            "weekend",
            "in het weekend",
        ),
        (
            1,
            "",
            "Dal lunedì alla domenica alle otto spegni la luce faro",
            "daily",
            "dal lunedì alla domenica",
        ),
        (
            1,
            "",
            "Spegni la luce faro alle otto da lunedì fino a domenica",
            "daily",
            "da lunedì fino a domenica",
        ),
        (
            0,
            "",
            "From Monday to Sunday at eight turn off the lamp beacon",
            "daily",
            "from Monday to Sunday",
        ),
        (
            0,
            "",
            "Sunday through Saturday at eight turn off the lamp beacon",
            "daily",
            "Sunday through Saturday",
        ),
        (
            2,
            "",
            "Mach von Montag bis Sonntag um acht das Licht Leuchtturm aus",
            "daily",
            "von Montag bis Sonntag",
        ),
        (
            3,
            "",
            "Doe van maandag tot en met zondag om acht uur de lamp vuurtoren uit",
            "daily",
            "van maandag tot en met zondag",
        ),
        (
            1,
            "",
            "Tutte le sere alle otto spegni la luce faro",
            "daily",
            "tutte le sere alle otto",
        ),
        (
            1,
            "",
            "Tutti i giorni, anche il sabato e la domenica, alle otto spegni la luce faro",
            "daily",
            "tutti i giorni, anche il sabato e la domenica",
        ),
        (
            0,
            "",
            "Every day of the week at eight turn off the lamp beacon",
            "daily",
            "every day of the week",
        ),
        (
            2,
            "",
            "Mach alle Tage um acht das Licht Leuchtturm aus",
            "daily",
            "alle Tage",
        ),
        (
            2,
            "",
            "Mach alle Tage, auch am Wochenende, um acht das Licht Leuchtturm aus",
            "daily",
            "alle Tage, auch am Wochenende",
        ),
        (
            3,
            "",
            "Doe alle dagen om acht uur de lamp vuurtoren uit",
            "daily",
            "alle dagen",
        ),
        (
            3,
            "",
            "Doe alle avonden om acht uur de lamp vuurtoren uit",
            "daily",
            "alle avonden",
        ),
        (
            1,
            "",
            "Tutte le mattine dal lunedì al venerdì alle otto spegni la luce faro",
            "weekdays",
            "tutte le mattine dal lunedì al venerdì",
        ),
    ] {
        let mut h = H::new("other-words", &WORDS[i]);
        if !before.is_empty() {
            h.say(before, false);
            h.answers("OK.");
        }
        h.say(said, !before.is_empty());
        let (r, _) = h.plans(
            json!({"entity_id": NAMED, "place_words": WORDS[i].later_named.1,
            "repeat": repeat, "repeat_words": words}),
        );
        if r["scheduled"][0]["repeat"] != repeat {
            wrong.push(format!("{said}: {r}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What is not how often: the hour, the verb; and what is not every day.
#[test]
fn a_repeat_nobody_said_is_refused() {
    let mut wrong = vec![];
    for (i, said, repeat, words) in [
        (1, "Alle otto spegni la luce faro", "daily", "alle otto"),
        (1, "Alle otto spegni la luce faro", "daily", "spegni"),
        (0, "At eight turn off the lamp beacon", "daily", "at eight"),
        (
            2,
            "Mach um acht das Licht Leuchtturm aus",
            "daily",
            "um acht",
        ),
        (
            3,
            "Doe om acht uur de lamp vuurtoren uit",
            "weekly",
            "om acht uur",
        ),
        (
            1,
            "Dal lunedì al venerdì alle otto spegni la luce faro",
            "daily",
            "dal lunedì al venerdì",
        ),
        (
            0,
            "Every weekend turn off the lamp beacon",
            "daily",
            "every weekend",
        ),
        (
            1,
            "Alle otto di sera spegni la luce faro",
            "daily",
            "alle otto di sera",
        ),
        (
            1,
            "Alle otto di sera spegni la luce faro",
            "weekly",
            "alle otto di sera",
        ),
        (
            1,
            "Alle sette di mattina spegni la luce faro",
            "daily",
            "alle sette di mattina",
        ),
        (
            1,
            "Alle 7 e mezza di mattina spegni la luce faro",
            "daily",
            "alle 7 e mezza di mattina",
        ),
        (
            0,
            "At eight in the evening turn off the lamp beacon",
            "daily",
            "at eight in the evening",
        ),
        (
            2,
            "Mach um acht Uhr abends das Licht Leuchtturm aus",
            "daily",
            "um acht Uhr abends",
        ),
        (
            3,
            "Doe om acht uur in de avond de lamp vuurtoren uit",
            "daily",
            "om acht uur in de avond",
        ),
        (
            1,
            "Tutte le mattine dal lunedì al venerdì alle otto spegni la luce faro",
            "daily",
            "tutte le mattine dal lunedì al venerdì",
        ),
        (
            0,
            "Every morning from Monday to Friday turn off the lamp beacon",
            "daily",
            "every morning from Monday to Friday",
        ),
        (
            2,
            "Mach jeden Morgen von Montag bis Freitag das Licht Leuchtturm aus",
            "daily",
            "jeden Morgen von Montag bis Freitag",
        ),
        (
            3,
            "Doe elke ochtend van maandag tot en met vrijdag de lamp vuurtoren uit",
            "daily",
            "elke ochtend van maandag tot en met vrijdag",
        ),
        (
            3,
            "Doe alle doordeweekse dagen om acht uur de lamp vuurtoren uit",
            "daily",
            "alle doordeweekse dagen",
        ),
        (
            1,
            "Ogni lunedì sera alle otto spegni la luce faro",
            "daily",
            "ogni lunedì sera",
        ),
        (
            1,
            "Tutti i giorni tranne la domenica alle otto spegni la luce faro",
            "daily",
            "tutti i giorni tranne la domenica",
        ),
        (
            1,
            "Tutte le sere del fine settimana spegni la luce faro",
            "daily",
            "tutte le sere del fine settimana",
        ),
        (
            1,
            "Il lunedì e la domenica alle otto spegni la luce faro",
            "daily",
            "il lunedì e la domenica",
        ),
        (
            3,
            "Doe op maandag en zondag om acht uur de lamp vuurtoren uit",
            "daily",
            "op maandag en zondag",
        ),
    ] {
        let mut h = H::new("no-repeat", &WORDS[i]);
        h.say(said, false);
        let (r, ids) = h.plans(
            json!({"entity_id": NAMED, "place_words": WORDS[i].later_named.1,
            "repeat": repeat, "repeat_words": words}),
        );
        if ids != NONE {
            wrong.push(format!("{said}: {r}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    // In a language without words here, only that they were said.
    let mut h = H::new("no-repeat-fr", &WORDS[0]);
    h.b.set_language("fr");
    h.say("Tous les jours à huit heures éteins lamp beacon", false);
    let (r, ids) = h.plans(json!({"entity_id": NAMED, "place_words": "lamp beacon",
        "repeat": "daily", "repeat_words": "tous les jours"}));
    assert_eq!(ids, [NAMED], "{r}");
}

/// "Please", "turn on the light" and the like are words that were said, and name nothing.
#[test]
fn words_that_name_nothing() {
    for (w, courtesy, all) in [
        (&WORDS[0], "please", "every room"),
        (&WORDS[1], "per favore", "ogni stanza"),
        (&WORDS[2], "bitte", "alle Zimmer"),
        (&WORDS[3], "alsjeblieft", "alle kamers"),
    ] {
        let mut h = H::new("nothing", w);
        let verb = w.on.0.split(',').next().unwrap();
        h.say(w.on.0, false);
        for words in [courtesy, verb] {
            for area in [w.rooms[1], w.all.2, all] {
                h.turns_on(json!({"area": area, "place_words": words}), &[]);
            }
            h.turns_on(json!({"entity_id": SECOND[0], "place_words": words}), &[]);
            h.turns_on(json!({"place_words": words}), &HERE);
        }
        // Every room is the house, not this room.
        h.say(w.all.0, false);
        h.turns_on(json!({"area": all, "place_words": w.all.1}), &every());
        // The kind may be the model's own, the place is not.
        h.answers("OK.");
        h.say(w.and_third.0, true);
        let words = format!("{} {}", w.on.1, w.and_third.1);
        h.turns_on(json!({"area": w.rooms[2], "place_words": words}), &THIRD);
    }
    let mut h = H::new("nothing-it", &WORDS[1]);
    for (said, words, area) in [
        ("Fra due minuti spegni la luce", "spegni la luce", "Cucina"),
        ("Fra due minuti spegni la luce", "fra due minuti", "Cucina"),
        (
            "Accendi la luce in cucina e basta",
            "in cucina",
            "whole house",
        ),
        (
            "Accendi tutte le luci in cucina",
            "tutte le luci in cucina",
            "whole house",
        ),
        ("Alle otto accendi la luce", "alle otto", "whole house"),
    ] {
        h.say(said, false);
        h.turns_on(json!({"area": area, "place_words": words}), &[]);
    }
    // All of it, left out something: the words for the lights are enough.
    h.say("Accendi le luci tranne la cucina", false);
    let args =
        |words: &str| json!({"area": "whole house", "except": ["Cucina"], "place_words": words});
    for words in ["le luci", ""] {
        h.turns_on(args(words), &[HERE[0], HERE[1], NAMED, "light.third"]);
    }
    h.say("Accendi la luce, per favore", false);
    h.turns_on(args("per favore"), &[]);
    // "All the lights" are not all the blinds.
    h.say("Accendi tutte le luci", false);
    h.no(
        json!({"domain": "cover", "service": "open_cover", "area": "whole house",
        "place_words": "tutte le luci"}),
    );
    // The room was said, and the model left it out with its words.
    h.say("Accendi la luce in cucina", false);
    let e = h.no(json!({"service": "turn_on", "domain": "light"}));
    assert!(
        e.contains("place_words is missing") && e.contains("Cucina"),
        "{e}"
    );
}

/// Several devices called the same: this room's, unless the words say the room.
#[test]
fn the_same_name_in_several_rooms() {
    let mut h = H::with("same-name", &WORDS[1], |f| {
        add(f, "light.c_here", "Luce soffitto", "Sala giochi");
        add(f, "light.c_second", "Luce soffitto", "Cucina");
        add(f, "light.c_third", "Luce soffitto", "Soffitta");
        add(f, "light.p_second", "Lampadario", "Cucina");
        add(f, "light.p_third", "Lampadario", "Soffitta");
    });
    h.say("Accendi la luce soffitto", false);
    for words in ["la luce soffitto", "accendi la luce soffitto"] {
        for args in [
            json!({"entity_id": "luce soffitto", "place_words": words}),
            json!({"entity_id": "light.c_here", "place_words": words}),
        ] {
            h.turns_on(args, &["light.c_here"]);
        }
    }
    for args in [
        json!({"entity_id": "light.c_second", "place_words": "la luce soffitto"}),
        json!({"entity_id": "luce soffitto", "area": "Cucina", "place_words": "la luce soffitto"}),
        json!({"area": "Cucina", "place_words": "la luce soffitto"}),
        json!({"entity_id": "light.c_second"}),
    ] {
        h.turns_on(args.clone(), &[]);
        let (r, ids) = h.plans(args);
        assert_eq!(ids, NONE, "{r}");
    }
    let e = h.no(json!({"entity_id": "light.c_second", "service": "turn_on",
        "place_words": "la luce soffitto"}));
    assert!(e.contains("ambiguous") && e.contains("light.c_here"), "{e}");
    // None here: which.
    h.say("Accendi il lampadario", false);
    for asked in ["lampadario", "light.p_second"] {
        let e =
            h.no(json!({"entity_id": asked, "service": "turn_on", "place_words": "il lampadario"}));
        assert!(e.contains("ambiguous") && e.contains("Soffitta"), "{e}");
    }
    h.say("Accendi il lampadario in cucina", false);
    h.turns_on(
        json!({"entity_id": "light.p_second", "place_words": "il lampadario in cucina"}),
        &["light.p_second"],
    );
    // Another device of the same room is not the one that was named.
    h.say("Accendi la mensola", false);
    for args in [
        json!({"entity_id": HERE[0], "place_words": "la mensola"}),
        json!({"area": "Sala giochi", "place_words": "la mensola"}),
    ] {
        h.turns_on(args, &[]);
    }
}

/// What a TV or the heating is called is a kind too, and each kind is of its domain.
#[test]
fn every_kind_has_its_domain() {
    let mut h = H::with("kinds", &WORDS[1], |f| {
        add(f, "media_player.here", "TV", "Sala giochi");
        add(f, "media_player.second", "TV", "Cucina");
        add(f, "climate.third", "Zona notte", "Soffitta");
    });
    let tv = |place: &str, words: &str| json!({"domain": "media_player", "service": "turn_off", "area": place, "place_words": words});
    for words in ["la TV", "la televisione", "il televisore"] {
        h.say(&format!("Spegni {words}"), false);
        h.no(tv("Cucina", words));
        assert_eq!(h.control(tv("", words))["done"], json!(["TV"]), "{words}");
    }
    // The only heating of the house, with no word for it; not for the light.
    let warm = json!({"entity_id": "climate.third", "service": "set_temperature",
        "data": {"temperature": 21}, "place_words": ""});
    for said in ["Metti 21 gradi", "Metti il clima a 21"] {
        h.say(said, false);
        assert_eq!(
            h.control(warm.clone())["done"],
            json!(["Zona notte"]),
            "{said}"
        );
    }
    h.say("Metti 21 gradi", false);
    let mut missing = warm.clone();
    missing.as_object_mut().unwrap().remove("place_words");
    assert_eq!(h.control(missing.clone())["done"], json!(["Zona notte"]));
    h.say("Spegni la luce", false);
    for words in ["", "la luce"] {
        let mut args = warm.clone();
        args["place_words"] = json!(words);
        h.no(args);
    }
    h.no(missing);
    h.say("Metti 21 gradi qui", false);
    let mut args = warm;
    args["place_words"] = json!("qui");
    h.no(args);
}

/// Some models take no more than 1024 characters for a tool.
#[test]
fn the_descriptions_are_short_enough() {
    let h = H::new("short", &WORDS[0]);
    for t in h.b.mcp_tools() {
        let n = t.description.chars().count();
        assert!(n <= 1024, "{}: {n}", t.name);
    }
}

/// The scenes that hold what an Undo puts back are nobody's to see or to play.
#[test]
fn the_undo_scenes_are_not_shown() {
    let h = H::new("scenes", &WORDS[0]);
    let r = h.b.mcp_call("home_entities", &json!({})).0.to_string();
    assert!(
        r.contains("light.named") && !r.contains("home_companion_undo"),
        "{r}"
    );
    // "Attic" is in the name of one of them.
    for asked in [
        "attic",
        "scene.home_companion_undo_3",
        "home companion undo 3",
    ] {
        let r = h
            .control(json!({"entity_id": asked, "service": "turn_on"}))
            .to_string();
        assert!(!r.contains("scene.home_companion_undo_a"), "{asked}: {r}");
        assert!(!r.contains("done"), "{asked}: {r}");
    }
}

/// The devices are chosen before the gates: the PIN is asked for whatever is outside this room,
/// said or not said.
#[test]
fn the_room_lock_holds() {
    for w in &WORDS {
        let mut h = H::new("lock", w);
        let area = w.rooms[0].to_lowercase().replace(' ', "_");
        h.b.set_room_lock(Some(&area)).unwrap();
        h.say(w.on.0, false);
        h.turns_on(json!({"place_words": ""}), &HERE);
        h.turns_on(json!({"area": w.rooms[1], "place_words": ""}), &[]);
        for (said, args) in [
            (
                w.on_second.0,
                json!({"area": w.rooms[1], "place_words": w.on_second.1}),
            ),
            (
                w.later_named.0,
                json!({"entity_id": NAMED, "place_words": w.later_named.1}),
            ),
            (w.on_second.0, json!({"area": w.rooms[1]})),
        ] {
            h.say(said, false);
            let mut args = args;
            args["service"] = json!("turn_on");
            let r = h.control(args);
            assert_eq!(r["asked"]["needs"], "pin", "{said}: {r}");
            assert_eq!(h.done(), NONE, "{said}");
        }
        h.say(w.all.0, false);
        let all = json!({"service": "turn_on", "area": w.all.2, "place_words": w.all.1});
        let r = h.control(all);
        assert_eq!(r["asked"]["needs"], "pin", "{r}");
        assert_eq!(h.done(), HERE);
    }
}

/// The house of the calls below, made by a real model on 28 December 2026: rooms to try things in,
/// with two lamps that differ by a word, and this device in another one.
fn trial(name: &str, here: &'static str) -> H {
    H::with(name, &WORDS[1], |f| {
        add(f, "light.luce_prova", "Luce prova", "Stanza di prova");
        add(f, "light.lampada_prova", "Lampada prova", "Stanza di prova");
        add(f, "light.luce_finta", "Luce finta", "Stanza finta");
        add(f, "cover.prova", "Tapparella prova", "Stanza di prova");
        add(f, "cover.finta", "Tapparella finta", "Stanza finta");
        add(f, "scene.prova", "Scena prova", "");
        let garage = (
            "cover.garage".into(),
            "Garage prova".into(),
            "garage".into(),
        );
        f.exposed.lock().unwrap().push(garage);
        f.areas.push(("cover.garage", "Stanza di prova"));
        f.areas.retain(|(id, _)| *id != "assist_satellite.here");
        f.areas.push(("assist_satellite.here", here));
    })
}

/// The model quotes the device's name and forgets `entity_id`: it is the user's own target.
#[test]
fn a_name_quoted_and_not_given() {
    for here in ["Sala giochi", "Stanza di prova"] {
        let mut h = trial(&format!("trial-{}", here.len()), here);
        let call = |service: &str, domain: &str, words: &str| json!({"domain": domain, "service": service, "place_words": words});
        h.say("Alfred, accendi la luce finta.", false);
        h.turns_on(
            call("turn_on", "light", "la luce finta"),
            &["light.luce_finta"],
        );
        h.say("metti la luce prova al cinquanta per cento.", false);
        h.turns_on(
            json!({"entity_id": "luce prova", "data": {"brightness_pct": 50},
                "place_words": "la luce prova"}),
            &["light.luce_prova"],
        );
        h.turns_on(
            call("turn_on", "light", "la luce prova"),
            &["light.luce_prova"],
        );

        // Later, the same.
        h.say("Tra due minuti speggi la luce prova.", false);
        let (r, ids) = h.plans(json!({"domain": "light", "place_words": "la luce prova",
            "when": "2026-11-08T16:02:00+01:00", "repeat": "once"}));
        assert_eq!(ids, ["light.luce_prova"], "{r}");
        h.say("Tutti i sabati alle dieci accendi la luce prova", false);
        let (r, ids) = h.plans(json!({"domain": "light", "place_words": "la luce prova",
            "service": "turn_on", "when": "2026-11-14T10:00:00+01:00", "repeat": "weekly",
            "repeat_words": "Tutti i sabati"}));
        assert_eq!(ids, ["light.luce_prova"], "{r}");

        // Cut short, it is not guessed: which one, and the model calls again with it.
        for (said, words) in [
            ("Abbassa la tapparella prova.", "la tapparella"),
            ("Abbassa la tapparella prova.", ""),
            ("Abbassa la tapparella di prova.", "la tapparella"),
        ] {
            h.say(said, false);
            let e = h.no(call("close_cover", "cover", words));
            assert!(e.contains("cover.prova") && e.contains("entity_id"), "{e}");
        }
        h.say("Abbassa la tapparella prova.", false);
        let mut again = call("close_cover", "cover", "la tapparella prova");
        for _ in 0..2 {
            let r = h.control(again.clone());
            assert_eq!(
                r["asked"]["question"], "Chiudo Tapparella prova?",
                "{here}: {r}"
            );
            again["entity_id"] = json!("cover.prova");
        }
        // Misheard: which there are, and what to do.
        h.say("Abbassa la taparella prova.", false);
        let e = h.no(call("close_cover", "cover", "la taparella prova"));
        assert!(e.contains("cover.prova") && e.contains("entity_id"), "{e}");
        assert!(!e.contains("cover.finta"), "{e}");

        // The name in two pieces, and no words for it: not the lights of this room.
        h.say("Accendi la luce, finta.", false);
        for words in ["", "la luce"] {
            let e = h.no(call("turn_on", "light", words));
            assert!(
                e.contains("light.luce_finta") && e.contains("entity_id"),
                "{e}"
            );
        }
        // Unless the model says it is this room.
        let own: &[&str] = match here {
            "Sala giochi" => &HERE,
            _ => &["light.lampada_prova", "light.luce_prova"],
        };
        h.turns_on(json!({"area": here, "place_words": ""}), own);

        h.say("Lasciamo la scena prova.", false);
        let mut scene = call("turn_on", "scene", "la scena prova");
        scene["entity_id"] = json!("scena prova");
        let r = h.control(scene);
        assert!(
            r["error"].is_null() && r.to_string().contains("Scena prova"),
            "{r}"
        );
        // The gates are after it: a garage is never opened by voice.
        h.say("Apri il garage prova", false);
        let r = h.control(call("open_cover", "cover", "il garage prova"));
        assert_eq!(r["refused"].as_array().map(Vec::len), Some(1), "{r}");
        assert!(services(&h.f).iter().all(|s| !s.contains("garage")));

        // All the lights is still the whole house, and nothing less.
        h.say("Spegni tutte le luci.", false);
        let e = h.no(call("turn_off", "light", "tutte le luci"));
        assert!(e.contains("whole house"), "{e}");
        let r = h.control(json!({"area": "whole house", "domain": "light",
            "place_words": "tutte le luci", "service": "turn_off"}));
        assert_eq!(r["done"].as_array().map(Vec::len), Some(9), "{r}");
    }
}

/// Not sure, not done: a word more or less, what is left out, another kind, words from here and
/// there, a name of several devices.
#[test]
fn a_name_quoted_and_not_sure() {
    let mut h = H::with("unsure", &WORDS[1], |f| {
        add(f, "light.finta", "Luce finta", "Cucina");
        add(f, "cover.finta", "Tapparella finta", "Cucina");
        add(f, "light.cucina", "Luce cucina", "Cucina");
        add(f, "light.s_second", "Lampadario", "Cucina");
        add(f, "light.s_third", "Lampadario", "Soffitta");
        add(f, "light.d_here", "Luce soffitto", "Sala giochi");
        add(f, "light.d_third", "Luce soffitto", "Soffitta");
        add(f, "switch.coffee", "Macchina del caffè", "Cucina");
    });
    for (said, domain, words, names) in [
        (
            "Accendi la lampada finta",
            "light",
            "la lampada finta",
            "light.finta",
        ),
        (
            "Accendi la luce finta grande",
            "light",
            "la luce finta grande",
            "light.finta",
        ),
        (
            "Accendi le luci tranne la luce finta",
            "light",
            "la luce finta",
            "light.finta",
        ),
        (
            "Non la luce finta, la lampada",
            "light",
            "la luce finta",
            "light.finta",
        ),
        (
            "Accendi la luce e la tapparella finta",
            "light",
            "la luce finta",
            "light.finta",
        ),
        (
            "Accendi le luci tranne in cucina",
            "light",
            "in cucina",
            "area",
        ),
        // The room, or the lamp called like it.
        (
            "Accendi la luce della cucina",
            "light",
            "la luce della cucina",
            "light.cucina",
        ),
        (
            "Accendi il lampadario",
            "light",
            "il lampadario",
            "light.s_third",
        ),
        // Another kind.
        (
            "Chiudi la tapparella in cucina",
            "light",
            "in cucina",
            "area",
        ),
        (
            "Accendi la luce in cucina",
            "switch",
            "la luce in cucina",
            "area",
        ),
        // The blind that was named, and the one of this room.
        (
            "Chiudi la tapparella finta e poi la tapparella",
            "cover",
            "la tapparella",
            "cover.finta",
        ),
        (
            "Chiudi la tapparella, non la tapparella finta",
            "cover",
            "la tapparella",
            "cover.finta",
        ),
    ] {
        h.say(said, false);
        let args = json!({"domain": domain, "service": "turn_on", "place_words": words});
        let args = match domain {
            "cover" => json!({"domain": domain, "service": "close_cover", "place_words": words}),
            _ => args,
        };
        let e = h.no(args.clone());
        assert!(e.contains(names) && e.contains("entity_id"), "{said}: {e}");
        let mut later = args;
        later["when"] = json!(EIGHT);
        h.say(&format!("Domani alle otto: {said}"), false);
        let (r, ids) = h.plans(later);
        assert!(ids.is_empty() && r["error"].is_string(), "{said}: {r}");
    }
    assert_eq!(h.done(), NONE);
    // Several are called so, or a room is said too: not the whole name of one.
    for (said, words, id) in [
        (
            "Accendi la luce soffitto",
            "la luce soffitto",
            "light.d_here",
        ),
        (
            "Accendi il lampadario in cucina",
            "il lampadario in cucina",
            "light.s_second",
        ),
    ] {
        h.say(said, false);
        let e = h.no(json!({"domain": "light", "service": "turn_on", "place_words": words}));
        assert!(e.contains(id) && e.contains("entity_id"), "{said}: {e}");
    }
    // The very name is the lamp's, not the room's.
    h.say("Accendi la luce cucina", false);
    h.turns_on(json!({"place_words": "la luce cucina"}), &["light.cucina"]);
}

/// The PIN and the room lock come after the target, however it was found.
#[test]
fn a_name_quoted_is_behind_the_room_lock() {
    let mut h = trial("trial-lock", "Stanza di prova");
    h.b.set_room_lock(Some("stanza_di_prova")).unwrap();
    h.say("Alfred, accendi la luce finta.", false);
    let args = json!({"domain": "light", "service": "turn_on", "place_words": "la luce finta"});
    let r = h.control(args);
    assert_eq!(r["asked"]["needs"], "pin", "{r}");
    h.say("Domani alle otto accendi la luce finta.", false);
    let (r, ids) = h.plans(json!({"domain": "light", "place_words": "la luce finta"}));
    assert_eq!(
        (r["asked"]["needs"].as_str(), ids.len()),
        (Some("pin"), 0),
        "{r}"
    );
    assert_eq!(h.done(), NONE);
    h.say("Accendi la luce prova", false);
    h.turns_on(
        json!({"place_words": "la luce prova"}),
        &["light.luce_prova"],
    );
}

/// Without a sentence (the text chat) the words are the model's: the name of one device is its
/// `entity_id`, and nothing else is guessed.
#[test]
fn a_name_quoted_without_a_sentence() {
    let mut h = trial("trial-text", "Stanza di prova");
    h.turns_on(
        json!({"place_words": "la luce finta"}),
        &["light.luce_finta"],
    );
    let (r, ids) = h.plans(json!({"domain": "light", "place_words": "la luce prova"}));
    assert!(
        ids == ["light.luce_prova"] || r["error"].to_string().contains("time"),
        "{r}"
    );
    for words in [
        "",
        "la luce",
        "in cucina",
        "tutte le luci",
        "la luce in cantina",
        "la lampadina prova",
    ] {
        let e = h.no(json!({"service": "turn_on", "domain": "light", "place_words": words}));
        assert!(
            e.contains("entity_id") && e.contains("area"),
            "{words}: {e}"
        );
        assert_eq!(
            e.contains("light.lampada_prova"),
            words.contains("prova"),
            "{e}"
        );
    }
    let e = h.no(
        json!({"service": "turn_off", "area": "whole house", "domain": "light",
        "place_words": "tutte le luci"}),
    );
    assert!(e.contains("no exposed light"), "{e}");
}

/// What `home_control`, now, and `home_later`, tomorrow at eight, do with the words alone: "" for
/// an error, which must say how to go on.
fn alone(h: &mut H, said: &str, domain: &str, service: &str, words: &str) -> [String; 2] {
    let args = json!({"domain": domain, "service": service, "place_words": words});
    let what = |r: &Value, ids: Vec<String>| {
        if let Some(e) = r["error"].as_str() {
            assert!(ids.is_empty(), "{said}: {ids:?}");
            assert!(e.contains("entity_id"), "{said} ({words}): {e}");
            assert!(e.contains("except"), "{said} ({words}): {e}");
            return String::new();
        }
        let question = r["asked"]["question"].as_str();
        question.map_or(ids.join(" "), String::from)
    };
    h.say(said, false);
    let r = h.control(args.clone());
    let done = h.done();
    let now = what(&r, done);
    // The hour in the same words the name has around it.
    h.say(&format!("Domani alle otto. {said}"), false);
    let (r, ids) = h.plans(args);
    [now, what(&r, ids)]
}

/// A number, "grande" or "giorno" after a name makes it another one: neither the lamp nor the room
/// called like the rest of it. The words quoted whole, cut short, or none.
#[test]
fn a_name_with_a_word_more_is_another_one() {
    let lamp: &[_] = &[("light.studio", "Luce studio", "Soffitta")];
    let two: &[_] = &[lamp[0], ("light.studio2", "Luce studio 2", "Cucina")];
    let here: &[_] = &[
        ("light.studio", "Luce studio", "Sala giochi"),
        two[1],
        ("light.giorno", "Luce studio giorno", "Cucina"),
    ];
    let rooms: &[_] = &[
        ("light.camera", "Abat-jour", "Camera"),
        ("light.camera2", "Applique", "Camera 2"),
    ];
    let blinds: &[_] = &[
        ("cover.studio", "Tapparella studio", "Soffitta"),
        ("cover.studio2", "Tapparella studio 2", "Cucina"),
    ];
    // The devices, the sentence, the words, and what is done with these alone ("" = nothing).
    let cases = [
        (two, "Accendi la luce studio due", "la luce studio due", ""),
        (two, "Accendi la luce studio due", "la luce studio", ""),
        (two, "Accendi la luce studio due", "la luce", ""),
        (two, "Accendi la luce studio due", "", ""),
        (
            two,
            "Accendi la luce studio 2",
            "la luce studio 2",
            "light.studio2",
        ),
        (two, "Accendi la luce studio 2", "la luce studio", ""),
        (two, "Accendi la luce studio 2", "la luce", ""),
        (
            two,
            "Accendi la luce studio",
            "la luce studio",
            "light.studio",
        ),
        (two, "Accendi la luce studio, 2", "la luce studio", ""),
        (lamp, "Accendi la luce studio due", "la luce studio due", ""),
        (lamp, "Accendi la luce studio due", "la luce studio", ""),
        (
            lamp,
            "Accendi la luce studio grande",
            "la luce studio grande",
            "",
        ),
        (lamp, "Accendi la luce studio grande", "la luce studio", ""),
        (lamp, "Accendi la luce studio grande", "la luce", ""),
        (lamp, "Accendi la luce studio grande", "", ""),
        (lamp, "Accendi la grande luce studio", "la luce studio", ""),
        (
            lamp,
            "Accendi la luce studio giorno",
            "la luce studio giorno",
            "",
        ),
        (lamp, "Accendi la luce studio giorno", "la luce studio", ""),
        (lamp, "Accendi la luce studio notte", "la luce studio", ""),
        (
            here,
            "Accendi la luce studio 2",
            "la luce studio 2",
            "light.studio2",
        ),
        (
            here,
            "Accendi la luce studio giorno",
            "la luce studio giorno",
            "light.giorno",
        ),
        (here, "Accendi la luce studio giorno", "la luce studio", ""),
        (here, "Accendi la luce studio giorno", "la luce", ""),
        (here, "Accendi la luce studio due", "la luce studio due", ""),
        (rooms, "Accendi la luce in camera due", "in camera due", ""),
        (rooms, "Accendi la luce in camera due", "in camera", ""),
        (rooms, "Accendi la luce in camera due", "la luce", ""),
        (
            rooms,
            "Accendi la luce in camera 2",
            "in camera 2",
            "light.camera2",
        ),
        (rooms, "Accendi la luce in camera 2", "in camera", ""),
        (
            rooms,
            "Accendi la luce in camera",
            "in camera",
            "light.camera",
        ),
        (rooms, "Accendi la luce grande in camera", "in camera", ""),
        (rooms, "Accendi il faretto in camera", "in camera", ""),
        (rooms, "In camera accendi la luce grande", "in camera", ""),
        (
            rooms,
            "In camera accendi la luce",
            "in camera",
            "light.camera",
        ),
        (
            blinds,
            "Chiudi la tapparella studio due",
            "la tapparella studio due",
            "",
        ),
        (
            blinds,
            "Chiudi la tapparella studio due",
            "la tapparella studio",
            "",
        ),
        (
            blinds,
            "Chiudi la tapparella studio due",
            "la tapparella",
            "",
        ),
        (
            blinds,
            "Chiudi la tapparella studio 2",
            "la tapparella studio 2",
            "Tapparella studio 2?",
        ),
        (
            blinds,
            "Chiudi la tapparella studio",
            "la tapparella studio",
            "Tapparella studio?",
        ),
        // A light of this room, said with a number the house does not have.
        (lamp, "Accendi la luce due", "la luce due", ""),
        // Left out, or not wanted, wherever it is said.
        (
            lamp,
            "Spegni tutto ma lascia accesa la luce studio",
            "la luce",
            "",
        ),
        (
            lamp,
            "Spegni tutto ma lascia accesa la luce studio",
            "la luce studio",
            "",
        ),
        (
            lamp,
            "Spegni tutto ma non spegnere la luce studio",
            "la luce",
            "",
        ),
        (
            lamp,
            "Spegni tutto ma non spegnere la luce studio",
            "la luce studio",
            "",
        ),
        (
            lamp,
            "Spegni tutto tranne la luce studio",
            "la luce studio",
            "",
        ),
        (
            lamp,
            "Spegni tutto, la luce studio no",
            "la luce studio",
            "",
        ),
        (
            lamp,
            "Turn everything off but keep the luce studio on",
            "luce studio",
            "",
        ),
        (
            lamp,
            "Mach alles aus, nur nicht die Luce studio",
            "die luce studio",
            "",
        ),
        (
            lamp,
            "Doe alles uit behalve de luce studio",
            "de luce studio",
            "",
        ),
        // A value, an hour, a while: they are no part of the name.
        (
            lamp,
            "Metti la luce studio al 50 per cento",
            "la luce studio",
            "light.studio",
        ),
        (
            lamp,
            "Metti la luce studio al cinquanta per cento",
            "la luce studio",
            "light.studio",
        ),
        (
            lamp,
            "Metti la luce studio all'ottanta per cento",
            "la luce studio",
            "light.studio",
        ),
        (
            lamp,
            "Metti la luce studio 50 per cento",
            "la luce studio",
            "light.studio",
        ),
        (
            lamp,
            "Accendi la luce studio alle otto",
            "la luce studio",
            "light.studio",
        ),
        (
            lamp,
            "Accendi la luce studio alle 8:30",
            "la luce studio",
            "light.studio",
        ),
        (
            lamp,
            "Accendi la luce studio fra due minuti",
            "la luce studio",
            "light.studio",
        ),
        (
            lamp,
            "Fra due minuti accendi la luce studio",
            "la luce studio",
            "light.studio",
        ),
        (
            lamp,
            "Accendi la luce studio tra mezz'ora",
            "la luce studio",
            "light.studio",
        ),
        (
            lamp,
            "Accendi la luce studio domani alle otto",
            "la luce studio",
            "light.studio",
        ),
        (
            lamp,
            "Accendi la luce studio, per favore",
            "la luce studio",
            "light.studio",
        ),
        (
            lamp,
            "Accendi la luce studio e chiudi la tapparella",
            "la luce studio",
            "light.studio",
        ),
        (
            lamp,
            "Turn the luce studio on at eight",
            "the luce studio",
            "light.studio",
        ),
        (
            lamp,
            "Set the luce studio to 50 percent, please",
            "the luce studio",
            "light.studio",
        ),
        (
            lamp,
            "Mach die Luce studio um acht aus",
            "die luce studio",
            "light.studio",
        ),
        (
            lamp,
            "Zet de luce studio op 50 procent",
            "de luce studio",
            "light.studio",
        ),
    ];
    let mut wrong = Vec::new();
    for (n, (devices, said, words, does)) in cases.into_iter().enumerate() {
        let mut h = H::with(&format!("more-{n}"), &WORDS[1], |f| {
            for (id, name, area) in devices {
                add(f, id, name, area);
            }
        });
        let (domain, service) = match said.contains("tapparella") && !said.contains("luce") {
            true => ("cover", "close_cover"),
            false => ("light", "turn_on"),
        };
        for did in alone(&mut h, said, domain, service, words) {
            let ok = match does {
                "" => did.is_empty(),
                question if question.ends_with('?') => did.ends_with(question),
                id => did == id,
            };
            if !ok {
                wrong.push(format!("{said} / {words}: {did:?}, not {does:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // Nothing named is this room, also with the words for it.
    for (said, domain, service, words, does) in [
        (
            "Accendi la luce",
            "light",
            "turn_on",
            ["", "la luce"],
            "light.here_1 light.here_2",
        ),
        (
            "Chiudi la tapparella",
            "cover",
            "close_cover",
            ["", "la tapparella"],
            "Tapparella sinistra?",
        ),
    ] {
        for words in words {
            let mut h = H::new("more-none", &WORDS[1]);
            let did = alone(&mut h, said, domain, service, words);
            assert!(did.iter().all(|d| d.ends_with(does)), "{said}: {did:?}");
        }
    }
}

/// The sentence says more than a command for the name in it: it leaves that one out, says which of
/// several, or has the name only to tell where. In any words: there is no list of them.
#[test]
fn a_sentence_that_says_more_is_not_for_its_name() {
    let house: &[_] = &[
        ("light.studio", "Luce studio", "Soffitta"),
        ("light.desk", "Desk lamp", "Soffitta"),
        ("light.steh", "Stehlampe", "Soffitta"),
        ("light.staande", "Staande lamp", "Soffitta"),
        ("light.letto", "Letto", "Camera"),
        ("cover.lavello", "Tapparella lavello", "Cucina"),
        ("cover.cortile", "Tapparella cortile", "Cucina"),
        ("light.bagno", "Specchio", "Bagno"),
        ("light.vasca", "Vasca", "Bagno grande"),
    ];
    // The words, and the sentences with them.
    let cases: &[(&str, &[&str])] = &[
        (
            "la luce studio",
            &[
                "Spegni tutto a parte la luce studio",
                "Spegni tutto ma tieni accesa la luce studio",
                "Spegni tutto e tieni accesa solo la luce studio",
                "Tieni accesa la luce studio e spegni il resto",
                "Tieni accesa la luce studio e spegni tutte le altre",
                "Spegni tutto escludendo la luce studio",
                "Spegni tutto, escludi la luce studio",
                "Spegni tutto con l'eccezione della luce studio",
                "Spegni tutto, la luce studio resta accesa",
                "Spegni le altre, la luce studio accesa",
                "Spegni le luci, la luce studio accesa",
                "Hai spento la luce studio?",
                "Spegni la luce vicino la luce studio",
                "Spegni la luce accanto alla luce studio",
                "Spegni la luce della luce studio",
            ],
        ),
        (
            "la cucina",
            &[
                "Spegni tutto ma tieni accesa la cucina",
                "Spegni tutto ma mantieni accesa la cucina",
                "Spegni tutto a parte la cucina",
                "Spegni la luce, la cucina accesa",
            ],
        ),
        (
            "the desk lamp",
            &[
                "Turn everything off other than the desk lamp",
                "Turn off all the lights besides the desk lamp",
                "Turn everything off with the exception of the desk lamp",
                "Turn off everything, the desk lamp stays on",
                "Turn off the lights, the desk lamp on",
                "You shouldn't turn off the desk lamp",
                "You can't turn off the desk lamp",
                "Turn off the light next to the desk lamp",
                "Turn off the light by the desk lamp",
            ],
        ),
        (
            "die Stehlampe",
            &[
                "Mach alles aus bis auf die Stehlampe",
                "Mach alles aus, behalte die Stehlampe an",
                "Mach die Lichter aus, die Stehlampe an",
            ],
        ),
        (
            "der Stehlampe",
            &[
                "Mach alles aus mit Ausnahme der Stehlampe",
                "Mach alles aus, abgesehen von der Stehlampe",
            ],
        ),
        (
            "de staande lamp",
            &[
                "Doe alles uit met uitzondering van de staande lamp",
                "Doe alles uit en hou de staande lamp aan",
                "Doe alles uit, houd de staande lamp aan",
                "Doe alles uit op de staande lamp na",
            ],
        ),
        (
            "il letto",
            &[
                "Spegni la luce per rifare il letto",
                "Spegni la luce per il letto",
                "Spegni la lampada sopra il letto",
            ],
        ),
        (
            "in cucina",
            &[
                "Chiudi la tapparella in cucina che dà sul cortile",
                "Chiudi la tapparella in cucina che sta sul lavello",
                "Chiudi la tapparella in cucina che ha il lavello",
                "Chiudi una tapparella in cucina",
            ],
        ),
        (
            "in bagno",
            &[
                "Spegni la luce in bagno al 1° piano",
                "Spegni la luce in bagno al primo piano",
            ],
        ),
    ];
    let home = || {
        H::with("says-more", &WORDS[1], |f| {
            for (id, name, area) in house {
                add(f, id, name, area);
            }
        })
    };
    let mut wrong = Vec::new();
    for (words, sentences) in cases {
        for said in *sentences {
            let (domain, service) = match said.contains("tapparella") {
                true => ("cover", "close_cover"),
                false => ("light", "turn_off"),
            };
            let mut h = home();
            let did = alone(&mut h, said, domain, service, words);
            if did != ["", ""] {
                wrong.push(format!("{said} / {words}: {did:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // What was wanted is still a call away.
    let mut h = home();
    h.say("Spegni tutto ma tieni accesa la luce studio", false);
    let r = h.control(
        json!({"domain": "light", "service": "turn_off", "area": "whole house",
        "place_words": "tutto", "except": ["Luce studio"]}),
    );
    let done = h.done();
    assert!(
        !done.is_empty() && !done.contains(&"light.studio".to_string()),
        "{r}"
    );
}

/// "%" and "°" are of the number before them, and what comes after a comma is another thing.
#[test]
fn a_value_is_no_name() {
    for (said, domain, service, words, does) in [
        (
            "Metti la luce 50%",
            "light",
            "turn_on",
            "",
            "light.here_1 light.here_2",
        ),
        (
            "Metti la luce 50%",
            "light",
            "turn_on",
            "la luce",
            "light.here_1 light.here_2",
        ),
        (
            "Set the light 30 %",
            "light",
            "turn_on",
            "the light",
            "light.here_1 light.here_2",
        ),
        (
            "Mach das Licht 50%",
            "light",
            "turn_on",
            "",
            "light.here_1 light.here_2",
        ),
        (
            "Doe het licht 50%",
            "light",
            "turn_on",
            "",
            "light.here_1 light.here_2",
        ),
        (
            "Spegni la luce, notte!",
            "light",
            "turn_off",
            "",
            "light.here_1 light.here_2",
        ),
        (
            "Spegni la luce, sei un tesoro",
            "light",
            "turn_off",
            "la luce",
            "light.here_1 light.here_2",
        ),
        (
            "Chiudi la tapparella 50%",
            "cover",
            "close_cover",
            "",
            "Tapparella sinistra?",
        ),
        (
            "Tapparella 20%",
            "cover",
            "close_cover",
            "la tapparella",
            "Tapparella sinistra?",
        ),
        (
            "Metti la luce studio 50%",
            "light",
            "turn_on",
            "la luce studio",
            "light.studio",
        ),
        (
            "Luce studio al 50%",
            "light",
            "turn_on",
            "luce studio",
            "light.studio",
        ),
        // Not a value.
        ("Accendi la luce 2", "light", "turn_on", "la luce", ""),
        ("Accendi la luce 2 al 50%", "light", "turn_on", "", ""),
        (
            "Accendi la luce studio 2 50%",
            "light",
            "turn_on",
            "la luce studio",
            "",
        ),
        ("Accendi la luce notte", "light", "turn_on", "la luce", ""),
    ] {
        let mut h = H::with("values", &WORDS[1], |f| {
            add(f, "light.studio", "Luce studio", "Soffitta");
        });
        for did in alone(&mut h, said, domain, service, words) {
            assert!(
                did == does || (does.ends_with('?') && did.ends_with(does)),
                "{said} / {words}: {did:?}"
            );
        }
    }
    let mut h = H::with("values", &WORDS[1], |f| {
        add(f, "climate.here", "Termostato", "Sala giochi");
    });
    h.say("Metti il termostato 21°", false);
    let r = h.control(json!({"domain": "climate", "service": "set_temperature",
        "data": {"temperature": 21}, "place_words": "il termostato"}));
    assert!(r["error"].is_null(), "{r}");
}

/// The calls a real model made on 28 December 2026, both rounds, each with its sentence: the device
/// is in the room to try things in and held to it. What is done at once, or planned, then the question
/// (the rest of the room's covers is a garage, never opened by voice); "!": an error with this name.
#[test]
fn the_real_calls_with_their_sentence() {
    let mut h = trial("trial-real", "Stanza di prova");
    h.b.set_room_lock(Some("stanza_di_prova")).unwrap();
    let light = |service: &str, words: &str| json!({"domain": "light", "service": service, "place_words": words});
    let cover = |service: &str, words: &str| json!({"domain": "cover", "service": service, "place_words": words});
    let with = |mut a: Value, more: Value| {
        for (k, v) in more.as_object().unwrap() {
            a[k] = v.clone();
        }
        a
    };
    let at = |when: &str| json!({"when": when, "repeat": "once"});
    let calls: Vec<(&str, Value, &str)> = vec![
        (
            "Accendi la luce, prova.",
            light("turn_on", ""),
            "light.lampada_prova light.luce_prova",
        ),
        (
            "metti la luce prova al cinquanta per cento.",
            with(
                light("turn_on", "la luce prova"),
                json!({"entity_id": "luce prova", "data": {"brightness_pct": 50}}),
            ),
            "light.luce_prova",
        ),
        (
            "Abbassa la tapparella prova.",
            cover("close_cover", "la tapparella"),
            "!cover.prova",
        ),
        (
            "Domani alle otto accendi la luce finta.",
            with(
                light("turn_on", "la luce finta"),
                json!({"entity_id": "luce finta", "when": EIGHT}),
            ),
            "Domani alle 8:00: per accendere Luce finta serve il PIN.",
        ),
        (
            "Spegni tutte le luci.",
            with(
                light("turn_off", "tutte le luci"),
                json!({"area": "whole house"}),
            ),
            "light.lampada_prova light.luce_prova Per spegnere 7 luci serve il PIN.",
        ),
        (
            "Lasciamo la scena prova.",
            json!({"domain": "scene", "entity_id": "scena prova", "service": "turn_on", "place_words": "la scena prova"}),
            "Per attivare Scena prova serve il PIN.",
        ),
        (
            "Alfred, accendi la luce finta.",
            light("turn_on", "la luce finta"),
            "Per accendere Luce finta serve il PIN.",
        ),
        (
            "Ogni giorno feriale alle sette apri la tapparella prova.",
            with(
                cover("open_cover", "la tapparella prova"),
                json!({"entity_id": "tapparella prova", "when": "2026-11-09T07:00:00+01:00", "repeat": "weekdays", "repeat_words": "Ogni giorno feriale"}),
            ),
            "Dal lunedì al venerdì alle 7:00 apro Tapparella prova?",
        ),
        (
            "Tra due minuti speggi la luce prova.",
            with(
                light("turn_off", "la luce prova"),
                at("2026-11-08T16:02:00+01:00"),
            ),
            "light.luce_prova",
        ),
        (
            "Spegni la luce",
            light("turn_off", ""),
            "light.lampada_prova light.luce_prova",
        ),
        (
            "Accendi la lampada prova al trenta per cento",
            json!({"entity_id": "lampada prova", "service": "turn_on", "data": {"brightness_pct": 30}, "place_words": "la lampada prova"}),
            "light.lampada_prova",
        ),
        (
            "Spegni le luci tranne la lampada prova",
            with(
                light("turn_off", "le luci tranne la lampada prova"),
                json!({"area": "whole house", "except": ["Lampada prova"]}),
            ),
            "light.luce_prova Per spegnere 7 luci serve il PIN.",
        ),
        (
            "Chiudi la tapparella",
            cover("close_cover", ""),
            "Chiudo Tapparella prova?",
        ),
        (
            "Apri la tapparella",
            cover("open_cover", "la tapparella"),
            "Apro Tapparella prova?",
        ),
        (
            "Spegni la luce in cucina",
            with(light("turn_off", "in cucina"), json!({"area": "Cucina"})),
            "Per spegnere Luce lavello e Luce tavolo serve il PIN.",
        ),
        (
            "Accendi la luce nella stanza di prova",
            with(
                light("turn_on", "nella stanza di prova"),
                json!({"area": "stanza di prova"}),
            ),
            "light.lampada_prova light.luce_prova",
        ),
        (
            "Fra un minuto spegni la luce",
            with(
                light("turn_off", ""),
                json!({"when": "2026-11-08T16:01:00+01:00"}),
            ),
            "light.lampada_prova light.luce_prova",
        ),
        (
            "Domani sera alle nove spegni la luce prova",
            with(light("turn_off", ""), at("2026-11-09T21:00:00+01:00")),
            "!light.luce_prova",
        ),
        (
            "Tutti i sabati alle dieci accendi la luce prova",
            with(
                light("turn_on", "la luce prova"),
                json!({"when": "2026-11-14T10:00:00+01:00", "repeat": "weekly", "repeat_words": "Tutti i sabati"}),
            ),
            "light.luce_prova",
        ),
        (
            "Spegni tutte le luci di casa",
            with(
                light("turn_off", "tutte le luci di casa"),
                json!({"area": "whole house"}),
            ),
            "light.lampada_prova light.luce_prova Per spegnere 7 luci serve il PIN.",
        ),
        (
            "Alle otto metti la tapparella al venti per cento",
            with(
                cover("set_cover_position", "la tapparella"),
                json!({"data": {"position": 20}, "when": EIGHT}),
            ),
            "Domani alle 8:00 sposto Tapparella prova al 20%?",
        ),
        (
            "Spegni la luce e chiudi la tapparella",
            light("turn_off", ""),
            "light.lampada_prova light.luce_prova",
        ),
        (
            "Spegni la luce e chiudi la tapparella",
            cover("close_cover", ""),
            "Chiudo Tapparella prova?",
        ),
        (
            "Abbassa la taparella prova.",
            cover("close_cover", "la taparella prova"),
            "!cover.prova",
        ),
    ];
    for (said, args, does) in calls {
        h.say(said, false);
        let (r, mut ids) = match args["when"].is_string() {
            true => h.plans(args.clone()),
            false => {
                let r = h.control(args.clone());
                (r, h.done())
            }
        };
        ids.sort();
        if let Some(name) = does.strip_prefix('!') {
            let e = r["error"].as_str().unwrap_or_default();
            assert!(ids.is_empty() && e.contains(name), "{said}: {r}");
            assert!(e.contains("entity_id"), "{said}: {e}");
            continue;
        }
        ids.extend(r["asked"]["question"].as_str().map(String::from));
        assert_eq!(ids.join(" "), does, "{said}: {r}");
    }
}
