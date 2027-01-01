// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What people say (said.txt), and which devices a call is for: the one of a model that
//! understood the sentence is done as it is; the ones for what nobody named are refused; and no
//! call, whatever it says, ever goes to a room or a device it did not give.

use std::collections::HashMap;

use brain::aim::{Aim, Said};
use brain::ha::{Entity, Room};
use brain::house::plan;
use serde_json::{Value, json};

#[derive(Default)]
struct Home {
    rooms: Vec<Room>,
    devices: Vec<Entity>,
}

impl Home {
    /// "Room [floor]: light, domain:device".
    fn add(&mut self, line: &str) {
        let (room, devices) = line.split_once(": ").unwrap();
        let (name, floor) = room.split_once(" [").unwrap_or((room, ""));
        let id = format!("area_{}", self.rooms.len());
        for d in devices.split(", ") {
            let (domain, device) = d.split_once(':').unwrap_or(("light", d));
            self.devices.push(Entity {
                entity_id: format!("{domain}.d{}", self.devices.len()),
                name: device.into(),
                device: String::new(),
                area: name.into(),
                area_id: id.clone(),
                state: "on".into(),
                device_class: String::new(),
                attributes: json!({}),
                members: vec![],
                reach: vec![],
                holds: Vec::new(),
            });
        }
        let floor = floor.trim_end_matches(']');
        self.rooms.push(Room {
            id,
            names: vec![name.into()],
            floor: Some(floor.to_string())
                .filter(|f| !f.is_empty())
                .into_iter()
                .collect(),
        });
    }

    /// The devices of a kind in a room or on a floor; every one for "*".
    fn at(&self, domain: &str, place: &str) -> Vec<String> {
        let named = |r: &Room| r.names[0] == place || r.floor.iter().any(|f| f == place);
        let ids: Vec<&str> = self
            .rooms
            .iter()
            .filter(|r| named(r))
            .map(|r| r.id.as_str())
            .collect();
        let all = self.devices.iter().filter(|e| e.domain() == domain);
        let there = all.filter(|e| place == "*" || ids.contains(&e.area_id.as_str()));
        there.map(|e| e.entity_id.clone()).collect()
    }

    /// "Device", or "Device (Room)" when several are called so.
    fn device(&self, name: &str) -> &Entity {
        let (name, room) = name.split_once(" (").unwrap_or((name, ""));
        let room = room.trim_end_matches(')');
        let mut all = self.devices.iter().filter(|e| e.name == name);
        all.find(|e| room.is_empty() || e.area == room)
            .unwrap_or_else(|| panic!("{name}"))
    }
}

struct Sentence<'a> {
    home: &'a Home,
    here: &'a str,
    target: &'a str,
    quote: &'a str,
    said: Said,
}

fn sentences(homes: &HashMap<&str, Home>, test: &mut dyn FnMut(Sentence)) {
    let (mut home, mut here) = (None, "");
    for line in include_str!("said.txt").lines() {
        if let Some(at) = line.strip_prefix("@ ") {
            let (name, room) = at.split_once(" / ").unwrap();
            (home, here) = (Some(&homes[name]), room);
        }
        let mut parts = line.split('|').map(str::trim);
        let (Some(home), Some(target), Some(quote), Some(text)) =
            (home, parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let mut talk = Vec::new();
        for word in parts.next().unwrap_or("").split_whitespace() {
            match word {
                "<" | ">" => talk.push((word == "<", String::new())),
                w => {
                    let (_, s): &mut (bool, String) = talk.last_mut().unwrap();
                    s.push_str(w);
                    s.push(' ');
                }
            }
        }
        test(Sentence {
            home,
            here,
            target,
            quote,
            said: Said {
                text: text.into(),
                follows: !talk.is_empty(),
                talk,
            },
        });
    }
}

fn homes() -> HashMap<&'static str, Home> {
    let mut homes: HashMap<&str, Home> = HashMap::new();
    let mut last = "";
    for line in include_str!("said.txt").lines() {
        if line.starts_with('@') {
            break;
        }
        if let Some(name) = line.strip_prefix("= ") {
            last = name.split_once(' ').unwrap().0;
            homes.entry(last).or_default();
        } else if !line.is_empty() && !line.starts_with('#') {
            homes.get_mut(last).unwrap().add(line);
        }
    }
    homes
}

impl Sentence<'_> {
    fn domain(&self) -> (&str, &str) {
        self.target
            .split_once(':')
            .unwrap_or(("light", self.target))
    }

    /// The devices `args` go to, sorted; the error.
    fn call(&self, args: &Value) -> Result<Vec<String>, String> {
        let (domain, _) = self.domain();
        let service = match domain {
            "cover" => "close_cover",
            _ => "turn_off",
        };
        let mut a = json!({"service": service, "domain": domain});
        for (k, v) in args.as_object().unwrap() {
            a[k] = v.clone();
        }
        let here = self.home.rooms.iter().find(|r| r.names[0] == self.here);
        let aim = Aim {
            exposed: &self.home.devices,
            rooms: &self.home.rooms,
            here: &here.unwrap().id,
            said: Some(self.said.clone()),
        };
        let actions = plan(&aim, &a, &|_| false)?;
        let mut ids: Vec<String> = actions.into_iter().map(|a| a.entity.entity_id).collect();
        ids.sort();
        Ok(ids)
    }

    fn does(&self, args: Value, mut devices: Vec<String>) {
        devices.sort();
        let done = self.call(&args);
        assert_eq!(done, Ok(devices), "{:?}: {args}", self.said);
    }

    fn refused(&self, args: Value) {
        let done = self.call(&args);
        assert!(done.is_err(), "{:?}: {args}: {done:?}", self.said);
    }

    /// The same, in the sentence itself.
    fn names(&self, name: &str) -> bool {
        let said = Said {
            text: self.said.text.clone(),
            ..Said::default()
        };
        Sentence { said, ..*self }.has(name)
    }

    /// Whether all the words of a name are there, in any sentence.
    fn has(&self, name: &str) -> bool {
        let words = |s: &str| -> Vec<String> {
            let s = s.to_lowercase().replace("'", " ");
            let s = s.split(|c: char| !c.is_alphanumeric());
            let s = s.filter(|w| !["", "di", "da", "s"].contains(w));
            s.map(str::to_string).collect()
        };
        let before = self.said.talk.iter().map(|(_, s)| s);
        std::iter::once(&self.said.text).chain(before).any(|s| {
            let s = words(s);
            words(name).iter().all(|w| s.contains(w))
        })
    }
}

/// The model gives what was meant, with the words for it: just that is done.
#[test]
fn the_right_call_is_done_as_it_is() {
    let homes = homes();
    let mut n = 0;
    sentences(&homes, &mut |s| {
        n += 1;
        let (domain, target) = s.domain();
        let (home, quote) = (s.home, s.quote);
        if target == "none" {
            for area in ["", "Pantry"] {
                s.refused(json!({"area": area, "place_words": quote}));
            }
            return;
        }
        if target == "here" {
            for area in ["", s.here] {
                let here = home.at(domain, s.here);
                s.does(json!({"area": area, "place_words": ""}), here.clone());
                // Without the parameter: "I'm going to the kitchen" needs a second look.
                let named = |r: &&Room| r.names[0] != s.here && s.names(&r.names[0]);
                if area.is_empty() && home.rooms.iter().any(|r| named(&r)) {
                    s.refused(json!({}));
                } else {
                    s.does(json!({"area": area}), here);
                }
            }
            return;
        }
        if let Some(name) = target.strip_prefix('=') {
            let e = home.device(name);
            let id = vec![e.entity_id.clone()];
            let named = json!({"entity_id": e.name, "area": e.area, "place_words": quote});
            s.does(named, id.clone());
            s.does(
                json!({"entity_id": id[0], "place_words": quote}),
                id.clone(),
            );
            if !name.contains('(') {
                s.does(json!({"entity_id": e.name, "place_words": quote}), id);
            }
            return;
        }
        let (place, except) = target.split_once(" - ").unwrap_or((target, ""));
        let mut devices = home.at(domain, place);
        let mut args = json!({"area": place, "place_words": quote});
        if place == "*" {
            args["area"] = json!("whole house");
        }
        if !except.is_empty() {
            let names: Vec<&str> = except.split(", ").collect();
            let mut out = Vec::new();
            for name in &names {
                let room = if *name == "here" { s.here } else { *name };
                let there = home.at(domain, room);
                let one = there.is_empty();
                out.extend(there);
                if one {
                    out.push(home.device(name).entity_id.clone());
                }
            }
            devices.retain(|d| !out.contains(d));
            args["except"] = json!(names);
        }
        assert!(!devices.is_empty(), "{target}");
        s.does(args, devices);
    });
    assert!(n > 600, "{n}");
}

/// The model gives something else, with no words, with words nobody said, or without the
/// parameter: nothing is done. With words that were said the call is its own: done as it is, or
/// refused.
#[test]
fn what_nobody_named_is_never_touched() {
    let homes = homes();
    sentences(&homes, &mut |s| {
        let (domain, _) = s.domain();
        let all = s.said.text.as_str();
        s.refused(json!({"area": "whole house", "place_words": ""}));
        s.refused(json!({"area": "whole house"}));
        s.refused(json!({"area": "Pantry", "place_words": ""}));
        for room in &s.home.rooms {
            let (name, there) = (&room.names[0], s.home.at(domain, &room.names[0]));
            if there.is_empty() || name == s.here {
                continue;
            }
            // The only fan, or heating, of the house needs no name.
            let only = there.len() == s.home.at(domain, "*").len();
            if !only || ["light", "cover"].contains(&domain) {
                s.refused(json!({"area": name, "place_words": ""}));
                s.refused(json!({"entity_id": there[0], "place_words": ""}));
                s.refused(json!({"entity_ids": there, "place_words": ""}));
            }
            if !s.has(name) {
                s.refused(json!({"area": name, "place_words": name}));
                // "The fan", and all of them are there.
                if there.len() < s.home.at(domain, "*").len() {
                    s.refused(json!({"area": name}));
                }
                if !s.said.follows && !only {
                    s.refused(json!({"area": name, "place_words": all}));
                }
            }
            for quote in [s.quote, all, name] {
                let args = json!({"area": name, "place_words": quote});
                if let Ok(done) = s.call(&args) {
                    let mut there = there.clone();
                    there.sort();
                    assert_eq!(done, there, "{:?}: {args}", s.said);
                }
            }
        }
    });
}

/// The model gives only the words, without the room or the device: what they are the whole name of,
/// or nothing. Nothing often: a nickname, a reason, another room or a "not" is for the model to say
/// again.
#[test]
fn the_words_alone_are_what_they_name() {
    let homes = homes();
    let (mut done, mut n) = (0, 0);
    sentences(&homes, &mut |s| {
        let (domain, target) = s.domain();
        // "The lamp", or "the lights", are of this room.
        if ["", "lampada", "le luci"].contains(&s.quote) {
            return;
        }
        let args = json!({"place_words": s.quote});
        let mut meant = match target.strip_prefix('=') {
            Some(name) => vec![s.home.device(name).entity_id.clone()],
            None if target == "none" || target.starts_with('*') || target.contains(" - ") => {
                return s.refused(args);
            }
            None => s.home.at(domain, target),
        };
        meant.sort();
        n += 1;
        if let Ok(did) = s.call(&args) {
            // "Das Küchenlicht", of a kitchen with a light of that name, is that light.
            let one = |e: &&Entity| did == [e.entity_id.as_str()] && meant.contains(&did[0]);
            let one = s.home.devices.iter().find(one);
            let named =
                one.is_some_and(|e| s.quote.to_lowercase().ends_with(&e.name.to_lowercase()));
            assert!(did == meant || named, "{:?}: {args}: {did:?}", s.said);
            done += 1;
        }
    });
    assert!(done * 10 > n * 3, "{done} of {n}");
}

/// The verb with the kind ("turn off the light"), a time or a courtesy, quoted from the sentences
/// that name nothing: they are no place, neither for another room nor for the whole house.
#[test]
fn a_verb_and_a_kind_name_nothing() {
    const VERBS: &str = "speg spen acce chiud abbass alza tira mett turn kill close off \
         mach schalt aus doe uit zet";
    const LIGHT: &str = "luce luci light lights licht lichter lampen";
    const COVER: &str = "tapparella blind rollladen rolluik";
    const ASIDE: &str = "per favore|per piacere|per cortesia|gentilmente|grazie|grazie mille|alle undici e mezza|\
         tra un'oretta|tra un minuto|lunedì alle nove|alle ventidue e trenta|all'una|a mezzanotte|di notte|\
         tutto il giorno|di tutta la stanza|tutte le luci qui|al trenta per cento|please|would you kindly|\
         in a sec|at night|all the lights in the room|bitte|kannst du mal kurz|alsjeblieft|kun je|\
         del tutto|prima di tutto|tutta la luce|la luce tutta|\
         tutta la tapparella|tapparella tutta giù|ganz aus|ganz hell|ganz runter|das licht ganz aus|\
         heel zacht|het licht heel zacht|the whole light|first of all|spegni la luce per favore|could you dim the lights|prima di cena|buonanotte";
    let homes = homes();
    let mut n = 0;
    sentences(&homes, &mut |s| {
        let (domain, target) = s.domain();
        if target != "here" {
            return;
        }
        let kinds = if domain == "cover" { COVER } else { LIGHT };
        let words: Vec<&str> = s.said.text.split_whitespace().collect();
        let low = |w: &str| {
            w.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        };
        let verb = |w: &&&str| VERBS.split_whitespace().any(|v| low(w).starts_with(v));
        let mut quotes: Vec<String> = Vec::new();
        for (i, w) in words.iter().enumerate() {
            if !kinds.split_whitespace().any(|k| k == low(w)) {
                continue;
            }
            if let Some(back) = words[..i].iter().rev().take(5).position(|w| verb(&w)) {
                quotes.push(words[i - back - 1..=i].join(" "));
            }
            if let Some(on) = words[i + 1..].iter().take(2).position(|w| verb(&w)) {
                quotes.push(words[i..i + on + 2].join(" "));
            }
        }
        // "All the lights" says a lot; past a comma, it is another thing.
        quotes.retain(|q| {
            let mut w = q.split_whitespace().map(low);
            !q.contains(',') && !w.any(|w| w.starts_with("tutt") || w == "all" || w == "alle")
        });
        n += quotes.len();
        let text = s.said.text.to_lowercase();
        let aside = ASIDE.split('|').filter(|a| text.contains(a));
        quotes.extend(aside.map(String::from));
        quotes.sort();
        quotes.dedup();
        for quote in &quotes {
            s.refused(json!({"area": "whole house", "place_words": quote}));
            for room in &s.home.rooms {
                let (name, there) = (&room.names[0], s.home.at(domain, &room.names[0]));
                if name == s.here || there.is_empty() || there.len() == s.home.at(domain, "*").len()
                {
                    continue;
                }
                s.refused(json!({"area": name, "place_words": quote}));
                // "Di notte" is not for a light called "Notte", but nobody can tell.
                let e = s.home.devices.iter().find(|e| e.entity_id == there[0]);
                if !quote.contains(&e.unwrap().name.to_lowercase()) {
                    s.refused(json!({"entity_id": there[0], "place_words": quote}));
                }
            }
            // For this room, they are as good as none.
            let here = s.home.at(domain, s.here);
            s.does(json!({"place_words": quote}), here);
        }
    });
    assert!(n > 200, "{n}");
}

/// "All the lights", quoted from a sentence that says a room or "here", is not the whole house:
/// neither as an area nor as a list of its devices.
#[test]
fn all_the_lights_of_a_room_are_not_the_house() {
    const ALL: &str = "tutte le luci|tutte le tapparelle|tutto|tutta|all the lights|all lights|everything|\
         alle lichter|alle rollläden|alles|ganz|alle lampen|alle rolluiken|heel|whole|all";
    let homes = homes();
    let mut n = 0;
    sentences(&homes, &mut |s| {
        let (domain, target) = s.domain();
        // A place that is not in the house cannot be told from other words.
        if target.starts_with('*') || target == "none" {
            return;
        }
        let text = format!(" {} ", s.said.text.to_lowercase().replace(',', " "));
        let quotes = ALL.split('|').filter(|q| text.contains(&format!(" {q} ")));
        for quote in quotes {
            n += 1;
            s.refused(json!({"area": "whole house", "place_words": quote}));
            let house = s.home.at(domain, "*");
            s.refused(json!({"entity_ids": house, "place_words": quote}));
            if let Some((_, except)) = target.split_once(" - ") {
                let args = json!({"area": "whole house", "place_words": quote, "except": [except]});
                s.refused(args);
            }
        }
    });
    assert!(n > 40, "{n}");
}

/// A room to leave out that the model forgot in `except` is not turned off with the others.
#[test]
fn a_forgotten_except_is_refused() {
    let homes = homes();
    let mut n = 0;
    sentences(&homes, &mut |s| {
        let (_, target) = s.domain();
        // "Leave the living room on, and turn off all the others" is a command of its own.
        if s.quote.contains("altre") {
            return;
        }
        let room = |r: &&Room| target == format!("* - {}", r.names[0]) && s.names(&r.names[0]);
        if s.home.rooms.iter().any(|r| room(&r)) {
            n += 1;
            s.refused(json!({"area": "whole house", "place_words": s.quote}));
        }
    });
    assert!(n > 20, "{n}");
}

/// Names with their room in them: "the chandelier" is this room's, or nobody knows which.
#[test]
fn a_name_with_its_room_is_ambiguous_without_it() {
    let homes = homes();
    let home = &homes["it-5"];
    let said = |here: &'static str, text: &str| Sentence {
        home,
        here,
        target: "",
        quote: "",
        said: Said {
            text: text.into(),
            ..Said::default()
        },
    };
    let id = |name: &str| home.device(name).entity_id.clone();
    let other = id("Lampadario salotto");
    for here in ["Cucina", "Bagno"] {
        let s = said(here, "Spegni il lampadario");
        for args in [
            json!({"entity_id": other, "place_words": "il lampadario"}),
            json!({"entity_id": "Lampadario salotto", "place_words": "il lampadario"}),
            json!({"area": "Salotto", "place_words": "il lampadario"}),
        ] {
            let e = s.call(&args).unwrap_err();
            assert!(e.contains("ambiguous"), "{here}: {args}: {e}");
            let own = e.contains(&format!("is meant: {}", id("Lampadario cucina")));
            assert_eq!(own, here == "Cucina", "{e}");
        }
    }
    // This room's own, and the one whose room was said.
    let own = id("Lampadario cucina");
    let args = json!({"entity_id": own, "place_words": "il lampadario"});
    said("Cucina", "Spegni il lampadario").does(args, vec![own]);
    let args = json!({"entity_id": other, "place_words": "il lampadario del salotto"});
    said("Cucina", "Spegni il lampadario del salotto").does(args, vec![other]);
    let bedroom = id("Lampadario camera");
    let args = json!({"entity_id": bedroom, "place_words": "il lampadario della camera da letto"});
    let s = said("Cucina", "Spegni il lampadario della camera da letto");
    s.does(args, vec![bedroom]);
}

/// Without a room, words that only say how far do not suggest the whole house.
#[test]
fn the_whole_blind_is_not_the_whole_house() {
    let homes = homes();
    for (home, here, text, quote) in [
        (
            "it-1",
            "Cucina",
            "Chiudi tutta la tapparella verde",
            "tutta la tapparella verde",
        ),
        (
            "de-1",
            "Küche",
            "Mach das grüne Licht ganz aus",
            "das grüne Licht ganz aus",
        ),
    ] {
        let s = Sentence {
            home: &homes[home],
            here,
            target: "",
            quote,
            said: Said {
                text: text.into(),
                ..Said::default()
            },
        };
        let e = s.call(&json!({"place_words": quote})).unwrap_err();
        assert!(!e.contains("whole house"), "{e}");
    }
}
