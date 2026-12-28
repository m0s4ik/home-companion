// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Which devices a command means when the model leaves the room out, or makes one up
//! (`home_control`, `home_later`): the words the user said decide, in four languages, and what
//! nobody said is never done in another room. The home is in Rome; it is Sunday 8 November
//! 2026, four in the afternoon.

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
    /// A blind in each of the first two rooms.
    blinds: [&'static str; 2],
    on: &'static str,
    /// "Turn on the light in the" second room.
    on_second: &'static str,
    /// "In two minutes turn off the" named light.
    later_named: &'static str,
    /// "Set the blind to 20% at eight", and what the model calls the blind.
    blind: (&'static str, &'static str),
    all: &'static str,
    whole_house: &'static str,
    /// A room nobody has.
    unknown: &'static str,
    /// "And in the" third room?
    and_third: &'static str,
    now_off: &'static str,
    /// The assistant asks about the second room; the user's yes.
    asks: (&'static str, &'static str),
    /// Sentences and the repeat they say.
    repeats: [(&'static str, &'static str); 5],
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
        blinds: ["Blind left", "Blind right"],
        on: "Turn on the light, please",
        on_second: "Turn on the light in the kitchen",
        later_named: "In two minutes turn off the lamp beacon",
        blind: ("At eight set the blind to 20%", "blind"),
        all: "Turn off all the lights",
        whole_house: "Turn off the lights in the whole house",
        unknown: "Turn off the light in the cellar",
        and_third: "And in the attic?",
        now_off: "Now turn it off",
        asks: ("Do you mean the kitchen?", "Yes, that one"),
        repeats: [
            ("Every weekday at eight turn on the lamp beacon", "weekdays"),
            (
                "From Monday to Friday at eight turn on the lamp beacon",
                "weekdays",
            ),
            ("At eight every weekend turn on the lamp beacon", "weekend"),
            ("Every Monday at eight turn on the lamp beacon", "weekly"),
            ("Every day at eight turn on the lamp beacon", "daily"),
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
        blinds: ["Tapparella sinistra", "Tapparella destra"],
        on: "Accendi la luce, per favore",
        on_second: "Accendi la luce in cucina",
        later_named: "Fra due minuti spegni la luce faro",
        blind: (
            "Alle otto metti la tapparella al venti per cento",
            "tapparella",
        ),
        all: "Spegni tutte le luci",
        whole_house: "Spegni le luci in tutta la casa",
        unknown: "Spegni la luce della cantina",
        and_third: "E in soffitta?",
        now_off: "Ora spegnila",
        asks: ("Intende la cucina?", "Sì, quella"),
        repeats: [
            (
                "Ogni giorno feriale alle otto accendi la luce faro",
                "weekdays",
            ),
            (
                "Dal lunedì al venerdì alle otto accendi la luce faro",
                "weekdays",
            ),
            (
                "Ogni fine settimana alle otto accendi la luce faro",
                "weekend",
            ),
            ("Ogni lunedì alle otto accendi la luce faro", "weekly"),
            ("Tutti i giorni alle otto accendi la luce faro", "daily"),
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
        blinds: ["Rollladen links", "Rollladen rechts"],
        on: "Mach bitte das Licht an",
        on_second: "Mach das Licht in der Küche an",
        later_named: "Schalte in zwei Minuten das Licht Leuchtturm aus",
        blind: ("Stell um acht den Rollladen auf 20 Prozent", "rollladen"),
        all: "Schalte alle Lichter aus",
        whole_house: "Mach das Licht im ganzen Haus aus",
        unknown: "Mach das Licht im Keller aus",
        and_third: "Und auf dem Dachboden?",
        now_off: "Jetzt mach es aus",
        asks: ("Meinen Sie die Küche?", "Ja, genau die"),
        repeats: [
            (
                "Schalte werktags um acht das Licht Leuchtturm an",
                "weekdays",
            ),
            (
                "Schalte Montag bis Freitag um acht das Licht Leuchtturm an",
                "weekdays",
            ),
            (
                "Schalte jedes Wochenende um acht das Licht Leuchtturm an",
                "weekend",
            ),
            (
                "Schalte jeden Montag um acht das Licht Leuchtturm an",
                "weekly",
            ),
            ("Schalte jeden Tag um acht das Licht Leuchtturm an", "daily"),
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
        blinds: ["Rolluik links", "Rolluik rechts"],
        on: "Doe het licht aan, alsjeblieft",
        on_second: "Doe het licht in de keuken aan",
        later_named: "Doe over twee minuten de lamp vuurtoren uit",
        blind: ("Zet om acht uur het rolluik op 20 procent", "rolluik"),
        all: "Doe alle lampen uit",
        whole_house: "Doe het licht in het hele huis uit",
        unknown: "Doe het licht in de kelder uit",
        and_third: "En op zolder?",
        now_off: "Doe het nu uit",
        asks: ("Bedoelt u de keuken?", "Ja, die"),
        repeats: [
            (
                "Doe op werkdagen om acht uur de lamp vuurtoren aan",
                "weekdays",
            ),
            (
                "Doe van maandag tot en met vrijdag om acht uur de lamp vuurtoren aan",
                "weekdays",
            ),
            (
                "Doe elk weekend om acht uur de lamp vuurtoren aan",
                "weekend",
            ),
            (
                "Doe elke maandag om acht uur de lamp vuurtoren aan",
                "weekly",
            ),
            ("Doe elke dag om acht uur de lamp vuurtoren aan", "daily"),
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

/// "Turn on the light": here, whether the model leaves the room out, makes one up that there is
/// not, or says another one.
#[test]
fn no_room_said_is_this_one() {
    for w in &WORDS {
        let mut h = H::new("here", w);
        h.say(w.on, false);
        for args in [
            json!({}),
            json!({"entity_id": "light"}),
            json!({"area": "Lounge"}),
            json!({"area": w.rooms[1]}),
            json!({"area": w.rooms[0]}),
        ] {
            h.turns_on(args, &HERE);
        }
        // For later the same.
        for args in [json!({}), json!({"area": w.rooms[1]})] {
            h.say(&format!("{} 20:30", w.on), false);
            let (r, ids) = h.plans(args);
            if ids.is_empty() {
                assert!(r["scheduled"][0]["already"].is_string(), "{}: {r}", w.lang);
            } else {
                assert_eq!(ids, HERE, "{}: {r}", w.lang);
            }
        }
        assert_eq!(h.f.automations().len(), 1);
    }
}

/// The room that was said is the one, also when the model says another or none.
#[test]
fn the_room_said_is_the_one() {
    for w in &WORDS {
        let mut h = H::new("said", w);
        h.say(w.on_second, false);
        for args in [
            json!({"area": w.rooms[1]}),
            json!({"area": w.rooms[1].to_uppercase()}),
            json!({}),
            json!({"area": w.rooms[2]}),
            json!({"area": "Lounge"}),
            json!({"entity_id": "light"}),
        ] {
            h.turns_on(args, &SECOND);
        }
        // Two rooms: the model says which, one call each.
        h.say(&format!("{} / {}", w.on_second, w.rooms[2]), false);
        h.turns_on(json!({"area": w.rooms[1]}), &SECOND);
        h.turns_on(json!({"area": w.rooms[2]}), &[NAMED, "light.third"]);
        h.turns_on(json!({"area": w.rooms[0]}), &[]);
        h.turns_on(json!({}), &[]);
    }
}

/// The grave one: "in two minutes turn off the lamp beacon", and the model plans the lights of
/// a room nobody named.
#[test]
fn a_device_said_by_name_is_the_one() {
    for w in &WORDS {
        let mut h = H::new("named", w);
        h.say(w.later_named, false);
        let (r, ids) = h.plans(json!({"area": w.rooms[1], "domain": "light"}));
        assert_eq!(ids, [NAMED], "{}: {r}", w.lang);
        for args in [
            json!({}),
            json!({"area": w.rooms[1]}),
            json!({"area": "Lounge"}),
        ] {
            h.turns_on(args, &[NAMED]);
        }
        // A word of its name alone.
        let word = w.lights[5].rsplit(' ').next().unwrap();
        h.turns_on(json!({"entity_id": word}), &[NAMED]);
    }
}

/// Several are called so: the ones that can do it, then the one in this room.
#[test]
fn an_ambiguous_name() {
    for w in &WORDS {
        let mut h = H::new("ambiguous", w);
        let (said, name) = w.blind;
        let set =
            json!({"entity_id": name, "service": "set_cover_position", "data": {"position": 20}});
        h.say(said, false);
        let (r, _) = h.plans(set.clone());
        let q = r["asked"]["question"]
            .as_str()
            .unwrap_or_else(|| panic!("{}: {r}", w.lang));
        assert!(q.contains(w.blinds[0]), "{q}");
        // In the room that was said, not here.
        h.say(&format!("{said}, {}", w.rooms[1]), false);
        let r = h.control(set.clone());
        let q = r["asked"]["question"]
            .as_str()
            .unwrap_or_else(|| panic!("{}: {r}", w.lang));
        assert!(q.contains(w.blinds[1]), "{q}");
        // None there: never the one of another room.
        h.say(&format!("{said}, {}", w.rooms[2]), false);
        let r = h.control(set.clone());
        assert!(r["error"].as_str().unwrap().contains("ambiguous"), "{r}");
    }
    // Nothing heard: as before, which one?
    let h = H::new("ambiguous-text", &WORDS[0]);
    let r = h.control(json!({"entity_id": "blind", "service": "close_cover"}));
    assert!(r["error"].as_str().unwrap().contains("ambiguous"), "{r}");
}

/// Things of several kinds with the same word in their names: the service tells them apart, and
/// the words before it, so that a garage door asked for is refused and no blind moves for it.
#[test]
fn a_name_and_what_can_be_done_with_it() {
    let house = |f: &mut Fake| {
        let mut e = f.exposed.lock().unwrap();
        for (id, name, class) in [
            ("cover.demo", "Demo blind", "shutter"),
            ("light.demo", "Demo lamp", ""),
            ("lock.demo", "Demo lock", ""),
        ] {
            e.push((id.into(), name.into(), class.into()));
        }
    };
    let h = H::with("service", &WORDS[0], house);
    let close = json!({"entity_id": "demo", "service": "close_cover"});
    let r = h.control(close.clone());
    assert_eq!(r["asked"]["question"], "Close Demo blind?", "{r}");

    let mut h = H::with("service-never", &WORDS[0], |f| {
        house(f);
        let garage = ("cover.demo_garage", "Demo garage", "garage");
        let mut e = f.exposed.lock().unwrap();
        e.push((garage.0.into(), garage.1.into(), garage.2.into()));
    });
    h.say("Close the demo blind", false);
    let r = h.control(close.clone());
    assert_eq!(r["asked"]["question"], "Close Demo blind?", "{r}");
    h.say("Close the demo garage", false);
    let r = h.control(close.clone());
    assert_eq!(
        (&r["refused"], &r["asked"]),
        (&json!(["Demo garage"]), &json!(null)),
        "{r}"
    );
    // By the words alone nobody can tell.
    h.say("Close the demo", false);
    let e = h.control(close)["error"].as_str().unwrap().to_string();
    assert!(
        e.contains("cover.demo ") && e.contains("cover.demo_garage"),
        "{e}"
    );
    assert!(!e.contains("light.demo") && !e.contains("lock.demo"), "{e}");
}

/// "All the lights", "the whole house": every room, by one call or by one for each room.
#[test]
fn the_whole_house_goes_on_working() {
    for w in &WORDS {
        let mut h = H::new("all", w);
        let mut all = vec![HERE[0], HERE[1], SECOND[0], SECOND[1], "light.third", NAMED];
        all.sort_unstable();
        for said in [w.all, w.whole_house] {
            h.say(said, false);
            h.turns_on(json!({}), &all);
            h.turns_on(json!({"area": "tutta la casa"}), &all);
            h.turns_on(json!({"area": w.rooms[1]}), &SECOND);
            h.turns_on(json!({"area": w.rooms[0]}), &HERE);
            h.turns_on(json!({"entity_ids": all}), &all);
        }
        // All, of one room.
        h.say(&format!("{}: {}", w.all, w.rooms[1]), false);
        h.turns_on(json!({}), &SECOND);
        // Never every scene, or the lights for a word about the time.
        h.say(w.all, false);
        let r = h.control(json!({"domain": "scene", "service": "turn_on"}));
        assert!(r["error"].is_string(), "{r}");
    }
    // A moment later "the light" is this room's again, whatever the model has in mind.
    for w in &WORDS {
        let mut h = H::new("after-all", w);
        h.say(w.all, false);
        h.answers("OK.");
        h.say(w.on, false);
        h.turns_on(json!({"area": w.rooms[1]}), &HERE);
    }
    let mut h = H::new("all-day", &WORDS[1]);
    for said in [
        "Accendi la luce tutto il giorno",
        "Sono a casa, accendi la luce",
    ] {
        h.say(said, false);
        h.turns_on(json!({}), &HERE);
    }
}

/// Another room was said, one that is not there: nothing happens in the one the model picked.
#[test]
fn a_room_that_is_not_there() {
    for w in &WORDS {
        let mut h = H::new("unknown", w);
        h.say(w.unknown, false);
        for area in [w.rooms[1], "Lounge"] {
            h.turns_on(json!({"area": area}), &[]);
        }
        let r = h.control(json!({"area": w.rooms[1], "service": "turn_off"}));
        let e = r["error"].as_str().unwrap();
        assert!(e.contains("without area") && e.contains(w.rooms[0]), "{e}");
        let (_, ids) = {
            h.say(&format!("{} 20:30", w.unknown), false);
            h.plans(json!({"area": w.rooms[1]}))
        };
        assert_eq!(ids, Vec::<String>::new());
    }
}

/// A conversation goes on: what was said before counts, by either of the two.
#[test]
fn what_a_conversation_goes_on_from() {
    for w in &WORDS {
        let mut h = H::new("goes-on", w);
        h.say(w.on_second, false);
        h.answers("OK.");
        h.say(w.now_off, true);
        for args in [
            json!({}),
            json!({"area": w.rooms[1]}),
            json!({"area": w.rooms[2]}),
        ] {
            h.turns_on(args, &SECOND);
        }
        h.answers("OK.");
        h.say(w.and_third, true);
        for args in [
            json!({}),
            json!({"area": w.rooms[1]}),
            json!({"area": w.rooms[2]}),
        ] {
            h.turns_on(args, &[NAMED, "light.third"]);
        }
        h.answers("OK.");
        // He asks, and the answer is a yes.
        h.say(w.unknown, false);
        h.turns_on(json!({"area": w.rooms[1]}), &[]);
        h.answers(w.asks.0);
        h.say(w.asks.1, true);
        h.turns_on(json!({"area": w.rooms[1]}), &SECOND);
        // The wake word again, a moment later: the model still knows.
        h.answers("OK.");
        h.say(w.now_off, false);
        h.turns_on(json!({"area": w.rooms[1]}), &SECOND);
        // A device by name.
        h.answers("OK.");
        h.say(w.later_named, false);
        h.answers("OK.");
        h.say(w.now_off, true);
        h.turns_on(json!({"area": w.rooms[1]}), &[NAMED]);
    }
}

/// Nothing heard (Home Assistant's text chat), or a language without words here: the model is
/// taken at its word, as ever.
#[test]
fn without_words_nothing_changes() {
    for w in &WORDS {
        let mut h = H::new("silent", w);
        h.turns_on(json!({"area": w.rooms[1]}), &SECOND);
        h.turns_on(json!({}), &[]);
        h.turns_on(json!({"area": "Lounge"}), &[]);
        // The turn is over: the call is somebody else's.
        h.say(w.on, false);
        h.answers("OK.");
        h.turns_on(json!({"area": w.rooms[1]}), &SECOND);
    }
    let mut h = H::new("french", &WORDS[0]);
    h.b.set_language("fr");
    h.say("Allume la lumière de la cuisine", false);
    h.turns_on(json!({"area": "Kitchen"}), &SECOND);
    h.turns_on(json!({}), &HERE);
}

/// A room by another of its names, a part of it, its floor; "here".
#[test]
fn a_room_by_its_other_names() {
    let mut h = H::with("names", &WORDS[0], |f| {
        f.aliases = vec![("Kitchen", "Galley")];
        f.floors = vec![
            ("Kitchen", "Ground floor"),
            ("Attic", "Top floor"),
            ("Playroom", "Top floor"),
        ];
        for (area, id) in [
            ("Guest bedroom", "light.guest"),
            ("Main bedroom", "light.main"),
        ] {
            f.areas.push((id, area));
            let mut e = f.exposed.lock().unwrap();
            e.push((id.into(), format!("Glow {id}"), String::new()));
        }
    });
    let top = [HERE[0], HERE[1], NAMED, "light.third"];
    for (said, area, devices) in [
        ("Light on in the galley", "Attic", &SECOND[..]),
        ("Light on in the galley", "galley", &SECOND),
        ("Lights on on the top floor", "", &top),
        ("Lights on on the top floor", "Top floor", &top),
        (
            "Lights on on the top floor",
            "Attic",
            &[NAMED, "light.third"],
        ),
        ("Lights on on the top floor", "Kitchen", &top),
        ("Light on here", "Kitchen", &HERE),
        (
            "Light on in the guest room",
            "Guest bedroom",
            &["light.guest"],
        ),
        // Which of the two?
        ("Light on in the bedroom", "Guest bedroom", &[]),
        ("Lights on in the kitchens", "Kitchen", &SECOND),
        (
            "Light on in the main bedroom",
            "Guest bedroom",
            &["light.main"],
        ),
    ] {
        h.say(said, false);
        h.turns_on(json!({"area": area}), devices);
    }
}

/// "Every weekday" is not every day.
#[test]
fn a_repeat_that_is_not_what_was_said() {
    for w in &WORDS {
        let mut h = H::new("repeat", w);
        for (said, right) in w.repeats {
            for repeat in ["once", "daily", "weekly", "weekdays", "weekend"] {
                h.say(said, false);
                let (r, ids) = h.plans(json!({"entity_id": NAMED, "repeat": repeat}));
                if repeat == right {
                    // Saturday and Sunday, or a Monday: whatever the day, it is made.
                    let made = r["scheduled"][0]["repeat"] == right;
                    assert!(made, "{said}: {repeat}: {r}");
                } else {
                    let e = r["error"]
                        .as_str()
                        .unwrap_or_else(|| panic!("{said}: {repeat}: {r}"));
                    assert!(e.contains(&format!("\"{right}\"")), "{said}: {repeat}: {e}");
                    assert_eq!(ids, Vec::<String>::new());
                }
            }
        }
    }
    // Not sure: the model is taken at its word.
    let mut h = H::new("repeat-unsure", &WORDS[0]);
    for (said, repeat) in [
        (
            "Every day except at the weekend at eight turn it on",
            "weekdays",
        ),
        ("Every Saturday and Sunday at eight turn it on", "weekend"),
        ("Every Saturday and Sunday at eight turn it on", "weekly"),
        ("This weekend at eight turn it on", "once"),
        ("Tomorrow at eight turn it on", "once"),
        (
            "Every evening turn it off, and tomorrow at eight on",
            "once",
        ),
    ] {
        h.say(said, false);
        let (r, _) = h.plans(json!({"entity_id": NAMED, "repeat": repeat}));
        assert_eq!(r["scheduled"][0]["repeat"], repeat, "{said}: {r}");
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

/// The room is chosen before the gates: what was said decides, and the PIN is asked for
/// whatever is outside this room.
#[test]
fn the_room_lock_holds() {
    for w in &WORDS {
        let mut h = H::new("lock", w);
        let area = w.rooms[0].to_lowercase().replace(' ', "_");
        h.b.set_room_lock(Some(&area)).unwrap();
        h.say(w.on, false);
        h.turns_on(json!({"area": w.rooms[1]}), &HERE);
        for (said, args) in [
            (w.on_second, json!({"service": "turn_on"})),
            (
                w.on_second,
                json!({"service": "turn_on", "area": w.rooms[0]}),
            ),
            (
                w.later_named,
                json!({"service": "turn_on", "area": w.rooms[0]}),
            ),
        ] {
            h.say(said, false);
            let r = h.control(args);
            assert_eq!(r["asked"]["needs"], "pin", "{said}: {r}");
            assert_eq!(h.done(), Vec::<String>::new(), "{said}");
        }
        h.say(w.all, false);
        let r = h.control(json!({"service": "turn_on"}));
        assert_eq!(r["asked"]["needs"], "pin", "{r}");
        assert_eq!(h.done(), HERE);
    }
}

/// "The fan", and the only one is in another room: the model calls it by its kind.
#[test]
fn the_only_one_of_its_kind() {
    let house = |f: &mut Fake| {
        let fan = ("fan.second", "Ceiling fan", "");
        let mut e = f.exposed.lock().unwrap();
        e.push((fan.0.into(), fan.1.into(), fan.2.into()));
        f.areas.push((fan.0, "Kitchen"));
    };
    let mut h = H::with("only", &WORDS[0], house);
    let fan = json!({"entity_id": "fan", "service": "turn_on"});
    h.say("Turn on the fan", false);
    let r = h.control(fan.clone());
    assert_eq!(r["done"], json!(["Ceiling fan"]), "{r}");
    for said in [
        "Turn on the fan in the attic",
        "Turn on the fan in the cellar",
    ] {
        h.say(said, false);
        let r = h.control(fan.clone());
        assert!(r["error"].is_string(), "{said}: {r}");
    }
}

/// Two commands in a sentence, each with what the model leaves out or makes up.
#[test]
fn two_commands_in_a_sentence() {
    let mut h = H::new("two", &WORDS[1]);
    h.say("Accendi la luce faro e chiudi la tapparella", false);
    h.turns_on(json!({"area": "Cucina"}), &[NAMED]);
    let r = h.control(json!({"service": "close_cover"}));
    assert_eq!(r["asked"]["question"], "Chiudo Tapparella sinistra?", "{r}");
    // Two by name: the model says which goes with which.
    h.say("Accendi la luce faro e spegni la luce tavolo", false);
    h.turns_on(json!({"area": "Soffitta"}), &[]);
    h.turns_on(json!({"entity_id": "luce faro"}), &[NAMED]);
}
