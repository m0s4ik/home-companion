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
                s.does(json!({"area": area}), here);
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
        // "The lamp" is of this room.
        if !["", "lampada"].contains(&s.quote) {
            s.refused(json!({"place_words": s.quote}));
        }
        for room in &s.home.rooms {
            let (name, there) = (&room.names[0], s.home.at(domain, &room.names[0]));
            if there.is_empty() || name == s.here {
                continue;
            }
            s.refused(json!({"area": name, "place_words": ""}));
            s.refused(json!({"entity_id": there[0], "place_words": ""}));
            s.refused(json!({"entity_ids": there, "place_words": ""}));
            if !s.has(name) {
                s.refused(json!({"area": name, "place_words": name}));
                // "The fan", and all of them are there.
                if there.len() < s.home.at(domain, "*").len() {
                    s.refused(json!({"area": name}));
                }
                if !s.said.follows {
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
