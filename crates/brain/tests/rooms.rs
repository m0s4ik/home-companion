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
        assert!(e.contains(w.rooms[0]) && !e.contains("without area"), "{e}");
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
    // By its kind, or by the room it is in.
    for args in [
        fan.clone(),
        json!({"domain": "fan", "area": "Kitchen", "service": "turn_on"}),
    ] {
        let r = h.control(args);
        assert_eq!(r["done"], json!(["Ceiling fan"]), "{r}");
    }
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

// ---- a sentence with more than one place, or a place in another way ------------------------

const THIRD: [&str; 2] = ["light.named", "light.third"];
const NONE: [&str; 0] = [];
/// The whole house, as a model says it.
const WHOLE: [&str; 4] = ["whole house", "tutta la casa", "ganzes Haus", "hele huis"];

/// The lights of every room but the second, and of every room.
fn lights(second: bool) -> Vec<&'static str> {
    let mut all = [&HERE[..], &THIRD].concat();
    if second {
        all.extend(SECOND);
    }
    all.sort_unstable();
    all
}

/// The home of [`WORDS`] with other rooms and lights.
fn home(i: usize, rooms: [&'static str; 3], lights: [&'static str; 6]) -> &'static Words {
    Box::leak(Box::new(Words {
        rooms,
        lights,
        ..WORDS[i]
    }))
}

fn add(f: &mut Fake, id: &'static str, name: &str, area: &'static str) {
    let mut e = f.exposed.lock().unwrap();
    e.push((id.into(), name.into(), String::new()));
    if !area.is_empty() {
        f.areas.push((id, area));
    }
}

impl H {
    /// For each sentence, a command for `domain` with this `area` goes to these devices.
    fn all(&mut self, cases: &[(&str, &str, &[&str])]) {
        for (said, area, devices) in cases {
            self.say(said, false);
            self.turns_on(json!({"area": area}), devices);
        }
    }
}

/// "All but the kitchen": what is left out is never what the command is for.
#[test]
fn what_is_left_out_stays_as_it_is() {
    let (rest, second) = (lights(false), &SECOND[..]);
    for (i, said) in [
        (0, "Turn off all the lights except in the kitchen"),
        (0, "Turn off all the lights but not the kitchen"),
        (0, "Turn off all the lights and leave the kitchen on"),
        (1, "Spegni tutte le luci tranne quelle della cucina"),
        (1, "Tranne la cucina, spegni tutte le luci"),
        (1, "Spegni tutte le luci, cucina esclusa"),
        (1, "Spegni tutte le luci ma lascia accesa la cucina"),
        (2, "Mach alle Lichter aus außer in der Küche"),
        (2, "Schalte alle Lichter bis auf die Küche aus"),
        (3, "Doe alle lampen uit behalve in de keuken"),
        (3, "Doe alle lampen uit, maar niet in de keuken"),
    ] {
        let w = &WORDS[i];
        // A group of lights of both: not as a whole.
        let mut h = H::with("except", w, |f| {
            add(f, "light.group", "Everything", "");
            f.groups = vec![("light.group", vec![HERE[0], SECOND[0]])];
        });
        h.all(&[
            (said, "", &rest),
            (said, WHOLE[i], &rest),
            (said, w.rooms[0], &HERE),
            (said, w.rooms[2], &THIRD),
            (said, w.rooms[1], &NONE),
        ]);
        h.turns_on(json!({"entity_ids": [HERE[0], SECOND[0]]}), &[]);
        h.turns_on(json!({"entity_ids": rest}), &rest);
    }
    let mut h = H::new("except-one", &WORDS[1]);
    let no_named = [HERE[0], HERE[1], SECOND[0], SECOND[1], "light.third"];
    let faro = "Spegni tutte le luci tranne la luce faro";
    h.all(&[
        (faro, "", &no_named),
        (faro, "Sala giochi", &HERE),
        (faro, "Soffitta", &["light.third"]),
        ("Spegni tutte le luci tranne qui", "Sala giochi", &NONE),
        // Not known what is left out, or of what: asked.
        ("Spegni tutte le luci tranne in cantina", "", &NONE),
        ("Spegni le luci tranne in cucina", "", &NONE),
        ("Spegni le luci tranne in cucina", "tutta la casa", &rest),
        (
            "Spegni tutte le luci in cucina tranne la luce tavolo",
            "",
            &["light.second_1"],
        ),
        // Nothing left out.
        ("Accendi la luce senza svegliare i bambini", "", &HERE),
        ("Accendi la luce in cucina, non in soffitta", "", second),
    ]);
    h.say(
        "Spegni tutte le luci tranne la luce faro e accendi la luce faro",
        false,
    );
    h.turns_on(json!({"entity_id": "luce faro"}), &[NAMED]);
}

/// "Here" beside another room: a place the user goes to, or the one of another command.
#[test]
fn here_and_another_room() {
    for (i, going, two) in [
        (
            0,
            "I'm going to the kitchen, turn off the light here",
            "Turn off the light here and turn it on in the kitchen",
        ),
        (
            1,
            "Vado in cucina, spegni la luce qui",
            "Spegni la luce qui e accendila in cucina",
        ),
        (
            2,
            "Ich gehe in die Küche, mach das Licht hier aus",
            "Mach das Licht hier aus und in der Küche an",
        ),
        (
            3,
            "Ik ga naar de keuken, doe het licht hier uit",
            "Doe het licht hier uit en in de keuken aan",
        ),
    ] {
        let [here, second, third] = WORDS[i].rooms;
        let mut h = H::new("here-there", &WORDS[i]);
        h.all(&[
            (going, "", &HERE),
            (going, here, &HERE),
            (two, "", &HERE),
            (two, here, &HERE),
            (two, second, &SECOND),
            (two, third, &NONE),
        ]);
    }
    // Without "here": this room if the model says it, else it has to say which.
    for (i, said) in [
        (0, "Turn off the light, I'm going to the kitchen"),
        (0, "Turn off the light and turn on the one in the kitchen"),
        (1, "Vado in cucina, spegni la luce"),
        (1, "Spegni la luce e accendila in cucina"),
        (2, "Ich gehe in die Küche, mach das Licht aus"),
        (2, "Mach das Licht aus und in der Küche an"),
        (3, "Ik ga naar de keuken, doe het licht uit"),
        (3, "Doe het licht uit en in de keuken aan"),
    ] {
        let [here, second, third] = WORDS[i].rooms;
        let mut h = H::new("goes-there", &WORDS[i]);
        h.all(&[
            (said, here, &HERE),
            (said, second, &SECOND),
            (said, "", &NONE),
            (said, third, &NONE),
        ]);
    }
    // One place for both commands, or for the only one.
    let mut h = H::new("same-place", &WORDS[0]);
    for said in [
        "Turn on the light in the kitchen and set it to 20%",
        "Please make sure to turn on the light in the kitchen",
        "I'm in the kitchen, turn on the light",
    ] {
        h.all(&[(said, "", &SECOND), (said, "Playroom", &SECOND)]);
    }
    h.all(&[(
        "I'm going to bed, turn off all the lights",
        "",
        &lights(true),
    )]);
}

/// "The children's bedroom" is not the "Bedroom", when there is a "Kids room".
#[test]
fn a_room_inside_a_longer_name() {
    for (i, rooms, said) in [
        (
            0,
            ["Playroom", "Bedroom", "Kids room"],
            "Turn on the light in the kids bedroom",
        ),
        (
            1,
            ["Sala giochi", "Camera", "Cameretta"],
            "Spegni la luce nella camera dei bambini",
        ),
        (
            1,
            ["Sala giochi", "Bagno", "Bagno piccolo"],
            "Spegni la luce del bagno di servizio",
        ),
        (
            2,
            ["Spielzimmer", "Bad", "Gäste-WC"],
            "Mach das Licht im Bad für Gäste aus",
        ),
        (
            3,
            ["Speelkamer", "Slaapkamer", "Kinderkamer"],
            "Doe het licht in de slaapkamer van de kinderen uit",
        ),
    ] {
        let mut h = H::new("longer", home(i, rooms, WORDS[i].lights));
        h.all(&[(said, rooms[2], &THIRD), (said, rooms[1], &SECOND)]);
        if i != 2 {
            // Which one? Never the shorter by itself.
            h.all(&[(said, "", &NONE), (said, rooms[0], &NONE)]);
        }
    }
    // What follows a room's name is not always a part of it.
    let mut h = H::new("not-longer", &WORDS[0]);
    let dinner = "Turn on the light in the kitchen for dinner";
    h.all(&[(dinner, "", &SECOND), (dinner, "Attic", &SECOND)]);
}

/// Two rooms with the same word in their names: the other word tells, or it is asked.
#[test]
fn rooms_with_a_word_in_common() {
    let parents = "Turn off the light in the parents bedroom";
    let doppia = "Spegni la luce nella camera matrimoniale";
    for (i, rooms, said) in [
        (0, ["Guest bedroom", "Main bedroom", "Attic"], parents),
        (1, ["Camera ospiti", "Camera da letto", "Soffitta"], doppia),
    ] {
        let mut h = H::new("common", home(i, rooms, WORDS[i].lights));
        h.all(&[(said, rooms[1], &SECOND), (said, "", &NONE)]);
    }
    let guests = home(
        0,
        ["Guest bedroom", "Main bedroom", "Attic"],
        WORDS[0].lights,
    );
    let mut h = H::new("common-here", guests);
    let any = "Turn off the light in the bedroom";
    h.all(&[(any, "", &HERE), (any, "Main bedroom", &HERE)]);
    // "One" after a name is its number.
    for (i, rooms, said) in [
        (
            0,
            ["Bedroom 2", "Bedroom 1", "Attic"],
            "Turn off the light in bedroom one",
        ),
        (
            1,
            ["Bagno 2", "Bagno 1", "Soffitta"],
            "Spegni la luce del bagno uno",
        ),
        (
            2,
            ["Bad 2", "Bad 1", "Dachboden"],
            "Mach das Licht im Bad eins aus",
        ),
        (
            3,
            ["Badkamer 2", "Badkamer 1", "Zolder"],
            "Doe het licht in badkamer één uit",
        ),
    ] {
        let mut h = H::new("one", home(i, rooms, WORDS[i].lights));
        h.all(&[
            (said, rooms[1], &SECOND),
            (said, "", &SECOND),
            (said, rooms[0], &SECOND),
        ]);
    }
}

/// A place nobody has here, or "the other room": never this room instead.
#[test]
fn an_unknown_place_is_not_this_room() {
    for w in &WORDS {
        let mut h = H::new("no-such-place", w);
        h.all(&[(w.unknown, "", &NONE)]);
        let e = h.control(json!({"service": "turn_off"}))["error"].to_string();
        assert!(!e.contains("without area"), "{e}");
    }
    for (i, said) in [
        (0, "Turn off the light in the other room"),
        (0, "Turn off the lights upstairs"),
        (0, "Turn off the cellar light"),
        (0, "Turn off the stove"),
        (1, "Spegni la luce nell'altra stanza"),
        (1, "Spegni la luce di là"),
        (2, "Mach das Licht im anderen Zimmer aus"),
        (2, "Mach oben das Licht aus"),
        (3, "Doe het licht in de andere kamer uit"),
    ] {
        H::new("other-place", &WORDS[i]).all(&[(said, "", &NONE)]);
    }
    // No place: how, when, or something else that is said.
    for (i, said) in [
        (0, "Turn on the light, it's dark outside"),
        (0, "Turn the light on darling"),
        (1, "Accendi la luce al massimo"),
        (1, "Accendi subito la luce nella stanza"),
        (1, "Accendi la luce velocemente"),
        (2, "Mach das Licht auf volle Helligkeit"),
        (3, "Zet het licht op rood"),
    ] {
        H::new("no-place", &WORDS[i]).all(&[(said, "", &HERE)]);
    }
}

/// A room by a word that means the same.
#[test]
fn a_room_by_a_synonym() {
    for (i, room, said) in [
        (0, "Living room", "Turn off the light in the lounge"),
        (1, "Soggiorno", "Spegni la luce del salone"),
        (2, "Wohnzimmer", "Mach das Licht in der Stube aus"),
        (3, "Woonkamer", "Doe het licht in de huiskamer uit"),
    ] {
        let [here, _, third] = WORDS[i].rooms;
        let mut h = H::new("synonym", home(i, [here, room, third], WORDS[i].lights));
        h.all(&[(said, room, &SECOND), (said, "", &SECOND)]);
    }
}

/// Two commands, and only one of them for a device by its name.
#[test]
fn the_light_and_another_device() {
    for (i, name, said) in [
        (
            0,
            "Coffee maker",
            "Turn off the light and turn off the coffee maker",
        ),
        (0, "Coffee maker", "Turn on the light and the coffee maker"),
        (1, "Stufa", "Accendi la luce e la stufa"),
        (1, "Stufa", "Spegni la luce e accendi la stufa"),
        (
            2,
            "Kaffeemaschine",
            "Mach das Licht aus und die Kaffeemaschine an",
        ),
        (
            3,
            "Koffiezetapparaat",
            "Doe het licht uit en het koffiezetapparaat aan",
        ),
    ] {
        let w = &WORDS[i];
        let mut h = H::with("and", w, |f| add(f, "switch.coffee", name, w.rooms[1]));
        let done = |h: &H| {
            let all = services(&h.f);
            all.iter().filter(|s| s.contains("switch.coffee")).count()
        };
        h.all(&[(said, "", &HERE), (said, w.rooms[0], &HERE)]);
        assert_eq!(done(&h), 0, "{said}");
        h.control(json!({"domain": "switch", "service": "turn_on"}));
        h.control(json!({"entity_id": name, "service": "turn_on"}));
        assert_eq!(done(&h), 2, "{said}");
        // A lamp on a switch: its name is the only light that was said.
        let mut h = H::with("on-a-switch", w, |f| {
            add(f, "switch.coffee", w.lights[5], w.rooms[1]);
            f.exposed.lock().unwrap().retain(|e| e.0 != NAMED);
        });
        h.say(w.later_named, false);
        h.control(json!({"domain": "light", "service": "turn_off"}));
        assert_eq!(done(&h), 1, "{}", w.lang);
    }
}

/// "All the lights" with something else said beside.
#[test]
fn all_the_lights_and_good_night() {
    let every = lights(true);
    for (i, said) in [
        (0, "Turn off all the lights, goodnight"),
        (0, "Turn off all the lights, I'm going to bed"),
        (0, "Turn off all the lights that are on"),
        (0, "Turn all the lights blue"),
        (0, "Every evening turn off all the lights"),
        (1, "Ogni sera spegni tutte le luci"),
        (1, "Spegni tutte le luci, buonanotte"),
        (1, "Spegni tutte le luci buonanotte"),
        (1, "Spegni tutte le luci, vado a letto"),
        (1, "Spegni tutte le luci rimaste accese"),
        (1, "Metti tutte le luci rosse"),
        (2, "Mach alle Lichter aus, gute Nacht"),
        (3, "Doe alle lampen uit, welterusten"),
        (3, "Alle lampen uit, ik ga slapen"),
    ] {
        let w = &WORDS[i];
        H::new("all-and", w).all(&[
            (said, "", &every),
            (said, WHOLE[i], &every),
            (said, w.rooms[1], &SECOND),
        ]);
    }
    // Some of them only: which?
    let mut h = H::new("all-some", &WORDS[1]);
    let some = "Spegni tutte le luci esterne";
    h.all(&[(some, "", &NONE), (some, "tutta la casa", &every)]);
    let cellar = "Spegni tutte le luci della cantina";
    for area in ["", "Cucina", "tutta la casa"] {
        h.all(&[(cellar, area, &NONE)]);
    }
}

/// What a sentence that goes on from another has of its own is a colour, not a place.
#[test]
fn a_colour_is_not_a_place() {
    for (i, said) in [
        (0, "Make the light blue"),
        (0, "Set it to warm white"),
        (1, "Mettila rossa"),
        (1, "Impostala su rosso"),
        (1, "Falla diventare blu"),
        (2, "Mach das Licht wärmer"),
        (2, "Mach es gemütlich"),
        (3, "Maak het blauw"),
        (3, "Zet hem op rood"),
        (3, "Doe hem maar zachter"),
    ] {
        let w = &WORDS[i];
        let mut h = H::new("colour", w);
        h.say(w.on_second, false);
        h.answers("OK.");
        h.say(said, true);
        h.turns_on(json!({"data": {"brightness_pct": 40}}), &SECOND);
    }
}

/// The same name in every room: the one of the room that was said, else of this one.
#[test]
fn one_name_in_every_room() {
    for (i, name, said) in [
        (0, "Ceiling light", "Turn off the ceiling light"),
        (1, "Lampadario", "Spegni il lampadario"),
        (2, "Deckenlampe", "Mach die Deckenlampe aus"),
        (3, "Plafondlamp", "Doe de plafondlamp uit"),
    ] {
        let l = WORDS[i].lights;
        let w = home(i, WORDS[i].rooms, [name, l[1], name, l[3], name, l[5]]);
        let mut h = H::new("same-name", w);
        let there = format!("{said}, {}", w.rooms[1]);
        h.all(&[
            (said, "", &["light.here_1"]),
            (said, w.rooms[0], &["light.here_1"]),
            (&there, "", &["light.second_1"]),
            (&there, w.rooms[1], &["light.second_1"]),
        ]);
        h.turns_on(json!({"entity_id": name}), &["light.second_1"]);
        h.say(said, false);
        h.turns_on(json!({"entity_id": name}), &["light.here_1"]);
        // Nothing heard: the list says where each one is.
        h.answers("OK.");
        let e = h.control(json!({"entity_id": name, "service": "turn_on"}));
        assert!(e["error"].as_str().unwrap().contains(w.rooms[2]), "{e}");
    }
}

/// The only device that fits the name (or the id) the model gives, and it is not where it was said.
#[test]
fn a_device_that_is_not_where_it_was_said() {
    for (i, said, name) in [
        (0, "Turn off the lamp in the kitchen", "lamp"),
        (1, "Spegni la lampada in cucina", "lampada"),
        (2, "Mach die Lampe in der Küche aus", "Lampe"),
        (3, "Doe de lamp in de keuken uit", "lamp."),
    ] {
        let mut h = H::new("not-there", &WORDS[i]);
        h.say(said, false);
        h.turns_on(
            json!({"entity_id": format!("light.{}", name.trim_end_matches('.'))}),
            &[],
        );
        h.turns_on(json!({"entity_id": SECOND[0]}), &SECOND[..1]);
    }
    for w in &WORDS {
        // "The light", and an id of a room that nobody said.
        let mut h = H::new("id-elsewhere", w);
        h.say(w.on, false);
        h.turns_on(json!({"entity_id": SECOND[0]}), &[]);
        h.turns_on(json!({"entity_ids": SECOND}), &[]);
        h.turns_on(json!({"entity_id": HERE[1]}), &HERE[1..]);
        // Said a moment ago, by either: it may be meant.
        h.answers(w.asks.0);
        h.say(w.on, true);
        h.turns_on(json!({"entity_id": SECOND[0]}), &SECOND[..1]);
    }
    // By a word of its name.
    let mut h = H::new("id-word", &WORDS[0]);
    h.say("Turn on the light over the sink", false);
    h.turns_on(json!({"entity_id": SECOND[0]}), &SECOND[..1]);
}

/// Said in a question before the wake word: "the light" is this room's again.
#[test]
fn a_question_is_not_a_place_for_the_next_command() {
    let mut h = H::new("question", &WORDS[0]);
    h.say("How warm is it in the kitchen?", false);
    h.answers("It is 21 degrees in the kitchen.");
    h.say("Turn on the light", false);
    h.turns_on(json!({"area": "Kitchen"}), &HERE);
    h.answers("OK.");
    h.say("Turn it off", false);
    h.turns_on(json!({"area": "Kitchen"}), &SECOND);
}

/// A room and its floor in one sentence; words that only look like a name.
#[test]
fn a_room_and_its_floor() {
    let mut h = H::with("floor", &WORDS[1], |f| {
        f.floors = vec![("Cucina", "Piano terra"), ("Soffitta", "Piano terra")];
    });
    let said = "Spegni la luce in cucina al piano terra";
    h.all(&[
        (said, "", &SECOND),
        (said, "Cucina", &SECOND),
        (said, "Piano terra", &SECOND),
    ]);
    let night = home(
        0,
        WORDS[0].rooms,
        [
            "Lamp",
            "Shelf",
            "Night light",
            "Table light",
            "Beam",
            "Spot",
        ],
    );
    H::new("night", night).all(&[
        ("Turn off the light at night", "", &HERE),
        ("Turn off the night light", "", &SECOND[..1]),
    ]);
}

/// "Every day at eight turn it on", and then something to do once.
#[test]
fn a_repeat_is_not_for_the_next_command() {
    let plan = |h: &mut H, repeat: &str| {
        let when = "2026-11-08T16:10:00+01:00";
        h.plans(json!({"entity_id": NAMED, "repeat": repeat, "when": when}))
    };
    for (i, then) in [
        (0, "And in ten minutes turn it off"),
        (0, "And tomorrow at nine turn it off"),
        (0, "And at nine turn it off"),
        (1, "E tra dieci minuti spegnila"),
        (1, "E fra mezz'ora spegnila"),
        (1, "E domani alle nove spegnila"),
        (2, "Und in zehn Minuten mach es aus"),
        (3, "En over tien minuten doe hem uit"),
    ] {
        let mut h = H::new("then-once", &WORDS[i]);
        let every_day = WORDS[i].repeats[4].0;
        h.say(every_day, false);
        h.answers("OK.");
        h.say(then, true);
        let (r, ids) = plan(&mut h, "once");
        assert_eq!(ids, [NAMED], "{then}: {r}");
        if !then.contains("at nine turn") {
            h.say(&format!("{every_day} {then}"), false);
            let (r, _) = plan(&mut h, "once");
            assert!(r["error"].is_null(), "{then}: {r}");
        }
        // The time alone, or no time at all: still the sentence before.
        for answer in ["8:00", "OK"] {
            h.say(every_day, false);
            h.answers("?");
            h.say(answer, true);
            let (r, _) = plan(&mut h, "once");
            assert!(r["error"].as_str().unwrap().contains("\"daily\""), "{r}");
        }
    }
}

/// What people say every day, word for word.
#[test]
fn everyday_sentences() {
    let (every, rest) = (lights(true), lights(false));
    let mut no_shelf = lights(true);
    no_shelf.retain(|l| *l != HERE[1]);
    H::new("everyday", &WORDS[1]).all(&[
        ("Accendi la luce", "", &HERE),
        ("Accendi un po' la luce", "", &HERE),
        ("Accendi la luce al cinquanta per cento", "", &HERE),
        ("Mi accendi la luce per cortesia", "", &HERE),
        ("Accendi la luce che non ci vedo", "", &HERE),
        ("Potresti spegnere la luce?", "", &HERE),
        ("Spegni la luce che andiamo a dormire", "", &HERE),
        ("Spegni le luci della stanza", "", &HERE),
        ("Accendi la luce in questa stanza", "Cucina", &HERE),
        ("Accendi le luci in cucina e in soffitta", "", &NONE),
        ("Accendi le luci in cucina e in soffitta", "Cucina", &SECOND),
        (
            "Accendi la luce in cucina e spegni quella in soffitta",
            "Soffitta",
            &THIRD,
        ),
        ("Accendi la luce della cucina, grazie", "", &SECOND),
        ("In cucina accendi la luce", "", &SECOND),
        ("Accendi la luce cucina", "", &SECOND),
        ("Sono in cucina, accendi la luce", "", &SECOND),
        (
            "Accendi la luce in cucina che devo preparare la cena",
            "",
            &SECOND,
        ),
        (
            "Accendi la luce della cucina al trenta per cento",
            "",
            &SECOND,
        ),
        (
            "Accendi in cucina la luce del tavolo",
            "",
            &["light.second_2"],
        ),
        ("Accendi la luce del tavolo", "", &["light.second_2"]),
        ("Spegni tutto", "", &HERE),
        ("Spegni tutto in cucina", "", &SECOND),
        ("Spegni tutte le luci di casa", "", &every),
        ("Spegni tutte le luci in casa", "", &every),
        ("Spegni la luce in tutte le stanze", "", &every),
        ("Spegni tutte le luci tranne la mia", "", &NONE),
        ("Esco di casa, spegni la luce", "", &HERE),
        ("Esco di casa, spegni tutte le luci", "", &every),
        ("Alfred, accendi la luce", "", &HERE),
        ("Accendi la luce Alfred", "", &HERE),
        ("Accendi di nuovo la luce", "", &HERE),
        ("Accendi la luce per favore Alfred, è buio", "", &HERE),
        ("Accendi la luce dal lato sinistro", "", &NONE),
        (
            "Non spegnere la luce in cucina, spegni quella in soffitta",
            "Soffitta",
            &THIRD,
        ),
        ("Abbassa la luce al minimo", "", &HERE),
        ("Metti la luce sul rosso", "", &HERE),
        ("Accendi la luce nella sala giochi", "", &HERE),
        ("Spegni la luce del bagno", "", &NONE),
        ("Accendi la luce prima di cena", "", &HERE),
        ("Spegni la luce, sto guardando un film", "", &HERE),
        ("Spegni la luce, guardo la tv in salotto", "", &NONE),
        ("Spegni la luce senza fare rumore", "", &HERE),
        (
            "Accendi tutte le luci tranne quelle della cucina e della soffitta",
            "",
            &HERE,
        ),
        (
            "Spegni tutte le luci escluse la cucina e la mensola",
            "",
            &["light.here_1", "light.named", "light.third"],
        ),
        ("Accendi la luce ma non troppo forte", "", &HERE),
        ("Accendi la luce in cucina ma non troppo forte", "", &SECOND),
    ]);
    H::new("everyday", &WORDS[0]).all(&[
        ("Lights on", "", &HERE),
        ("Lights off please", "", &HERE),
        ("Could you turn the lights off in here", "", &HERE),
        ("Turn on the light in this room", "", &HERE),
        ("Kitchen lights off", "", &SECOND),
        ("Turn off the kitchen lights", "", &SECOND),
        ("Turn the kitchen light on", "Kitchen", &SECOND),
        ("Kill the lights", "", &HERE),
        ("Turn on the lights at fifty percent", "", &HERE),
        ("Turn on the light for the kids", "", &HERE),
        ("Turn on the light in five minutes", "", &HERE),
        ("Turn off every light in the house", "", &every),
        ("Turn off all lights", "", &every),
        ("Turn everything off", "", &HERE),
        ("Turn off all of the lights in the kitchen", "", &SECOND),
        ("Turn off all lights except the shelf", "", &no_shelf),
        (
            "Turn off all the lights apart from the ones in the kitchen",
            "",
            &rest,
        ),
        ("Turn on the light but not too bright", "", &HERE),
        (
            "Turn off the lights when you're done in the kitchen",
            "Kitchen",
            &SECOND,
        ),
        ("Make it brighter in here", "", &HERE),
        ("Turn on the bathroom light", "", &NONE),
        ("I'm leaving the house, turn off all the lights", "", &every),
        ("I'm coming home, turn on the light", "", &HERE),
        ("Turn on the ceiling light", "", &NONE),
        ("Turn on the light and leave it on", "", &HERE),
        ("Turn on the lights in the kitchen and attic", "", &NONE),
    ]);
    H::new("everyday", &WORDS[2]).all(&[
        ("Mach das Licht an", "", &HERE),
        ("Licht aus", "", &HERE),
        ("Mach mal das Licht heller", "", &HERE),
        ("Schalte das Küchenlicht aus", "", &NONE),
        ("Licht in der Küche an", "", &SECOND),
        ("Kannst du bitte das Licht ausschalten", "", &HERE),
        ("Mach alle Lichter in der Küche aus", "", &SECOND),
        ("Mach überall das Licht aus", "", &every),
        ("Mach das Licht im Zimmer an", "", &HERE),
        ("Mach alle Lichter an, nur nicht in der Küche", "", &rest),
        ("Mach das Licht ein bisschen dunkler", "", &HERE),
        ("Mach das Licht im Bad an", "", &NONE),
        ("Mach das Licht auf 50 Prozent", "", &HERE),
    ]);
    H::new("everyday", &WORDS[3]).all(&[
        ("Doe het licht aan", "", &HERE),
        ("Licht uit", "", &HERE),
        ("Doe de lampen in de keuken uit", "", &SECOND),
        ("Doe het keukenlicht uit", "", &NONE),
        ("Kun je het licht uitdoen", "", &HERE),
        ("Zet het licht op vijftig procent", "", &HERE),
        ("Doe alle lampen in huis uit", "", &every),
        ("Doe het licht een beetje zachter", "", &HERE),
        ("Doe het licht in de badkamer aan", "", &NONE),
        ("Doe alle lampen uit, behalve de plank", "", &no_shelf),
    ]);
}

/// The same with a time, another command or something else beside, and the room of a good model.
#[test]
fn everyday_sentences_with_something_else() {
    let every = lights(true);
    H::new("everyday-more", &WORDS[1]).all(&[
        ("Ogni sera alle dieci spegni tutte le luci", "", &every),
        ("Alle otto accendi la luce in cucina", "", &SECOND),
        ("Tra dieci minuti spegni la luce", "", &HERE),
        ("Domani mattina alle sette accendi la luce", "", &HERE),
        ("Domattina presto accendi la luce", "", &HERE),
        ("Accendi la luce tra mezz'ora", "", &HERE),
        ("Spegni la luce fra un quarto d'ora", "", &HERE),
        ("Accendi la luce al tramonto", "", &HERE),
        ("Accendi la luce e metti un po' di musica", "", &HERE),
        ("Accendi la luce e dimmi che tempo fa a Roma", "", &HERE),
        ("Accendi la luce e metti la radio", "", &HERE),
        (
            "Metti un timer di dieci minuti e accendi la luce in cucina",
            "",
            &SECOND,
        ),
        (
            "Ricordami di chiamare in ufficio e accendi la luce",
            "",
            &HERE,
        ),
        ("Accendi la luce, devo andare in bagno", "", &HERE),
        ("C'è buio in cucina, accendi la luce", "", &SECOND),
        ("La luce in cucina, spegnila", "", &SECOND),
        (
            "Spegni la luce in cucina e chiudi la tapparella",
            "",
            &SECOND,
        ),
        (
            "Chiudi la tapparella e spegni la luce in cucina",
            "",
            &SECOND,
        ),
        (
            "Accendi la luce della cucina e quella della soffitta",
            "Soffitta",
            &THIRD,
        ),
        (
            "Spegni la luce della cucina e lascia accesa quella della soffitta",
            "",
            &SECOND,
        ),
        ("Accendi la luce qui e in cucina", "Sala giochi", &HERE),
        ("Accendi la luce qui e in cucina", "Cucina", &SECOND),
        ("Spegni tutte le luci di sotto", "", &NONE),
        ("Vai, accendi la luce", "", &HERE),
        ("Allora accendi la luce", "", &HERE),
        ("Accendi la luce che è tardi", "", &HERE),
        ("Accendi un attimo la luce", "", &HERE),
        ("Accendi la luce della camera", "", &NONE),
        ("Spegni la luce del soggiorno", "Cucina", &NONE),
        (
            "Spegni tutte le luci tranne la mensola e il lavello",
            "",
            &[
                "light.here_1",
                "light.named",
                "light.second_2",
                "light.third",
            ],
        ),
        ("Accendi tutte le luci qui", "", &HERE),
        ("Accendi tutte le luci della stanza", "", &HERE),
        ("Accendi tutte le luci di questa stanza", "", &HERE),
    ]);
    H::new("everyday-more", &WORDS[0]).all(&[
        ("Every night at eleven turn off all the lights", "", &every),
        ("Turn on the light at sunset", "", &HERE),
        ("Turn on the light and play some music", "", &HERE),
        (
            "Turn the lights on in the kitchen at seven tomorrow",
            "",
            &SECOND,
        ),
        ("Set the lights to half brightness", "", &HERE),
        ("Turn off the lights in ten minutes", "", &HERE),
        ("Turn on the light, I can't see anything", "", &HERE),
        ("It's dark in the kitchen, turn on the light", "", &SECOND),
        ("Turn on all the lights in here", "", &HERE),
        ("Turn on all the lights in this room", "", &HERE),
        ("Turn off all the lights in the room", "", &HERE),
        ("Turn on the light in my room", "", &HERE),
        (
            "Turn on the light and the one in the kitchen too",
            "Playroom",
            &HERE,
        ),
        (
            "Turn off the lights except in this room",
            "whole house",
            &[
                "light.named",
                "light.second_1",
                "light.second_2",
                "light.third",
            ],
        ),
    ]);
    H::new("everyday-more", &WORDS[2]).all(&[
        ("Mach in zehn Minuten das Licht aus", "", &HERE),
        ("Mach alle Lichter im Zimmer aus", "", &HERE),
        ("Mach jeden Abend alle Lichter aus", "", &every),
        ("Mach das Licht an und spiel Musik", "", &HERE),
    ]);
    H::new("everyday-more", &WORDS[3]).all(&[
        ("Doe over tien minuten het licht uit", "", &HERE),
        ("Doe alle lampen in de kamer uit", "", &HERE),
        ("Doe elke avond alle lampen uit", "", &every),
        ("Doe het licht aan en zet muziek op", "", &HERE),
    ]);
}
