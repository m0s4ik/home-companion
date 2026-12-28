// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Which devices a house command means, when the model does not say it or cannot know it: it
//! leaves the room out, picks one nobody named, or gives a name that fits several devices. What
//! the user said decides, not the model's guess, and what cannot be told is never done in
//! another room: the model is told what to do instead. Pure, and before every gate: a gate
//! judges the devices chosen here.
//!
//! For `area` ([`Aim::area`]), the first of these that the sentence has:
//!
//! 1. the room the model says, by its name, an alias or its floor;
//! 2. a device by its full name: that one;
//! 3. another room: that one;
//! 4. "here": this device's room; "all the lights", "the whole house": the house, or the room
//!    the model says (it may go room by room);
//! 5. a word of the room the model says ("the guest room" for "Guest bedroom").
//!
//! A sentence with none of them ("turn it off", "yes, that one") is read with what was said just
//! before, by the user or the assistant. Then no room was said: it is this device's. But when
//! the sentence does name something ("the light in the cellar"), a room the model picked is
//! refused.
//!
//! Without a sentence (Home Assistant's text chat) there is nothing to judge by, and the model is
//! taken at its word; in a language without words here, only a room it says is.

use std::ops::Range;

use crate::agent::{TIMES, candidates, is_number, resolve_entity};
use crate::ha::{Entity, Room};
use crate::house::Lang;
use crate::intercom::{SMALL, everyone, words};
use crate::safety::acts_anywhere;

/// What was heard.
#[derive(Debug, Clone, Default)]
pub struct Said {
    pub text: String,
    /// What was said in the two minutes before, newest first: (by the assistant, the words).
    pub talk: Vec<(bool, String)>,
    /// The sentence goes on from there (the microphone had opened by itself).
    pub follows: bool,
}

/// The house, this device's room and the sentence: what a command is aimed with.
pub struct Aim<'a> {
    pub exposed: &'a [Entity],
    pub rooms: &'a [Room],
    /// The id of this device's area ("" = not known).
    pub here: &'a str,
    pub said: Option<Said>,
    /// The language spoken; None: one without words here.
    pub lang: Option<Lang>,
    /// The character's name, which may be in the sentence.
    pub name: &'a str,
}

/// A room or a floor named in a sentence.
struct Mention {
    at: Range<usize>,
    /// The areas' ids: several for a floor.
    ids: Vec<String>,
    name: String,
    floor: bool,
}

type Targets = Result<Vec<Entity>, String>;

// ---- words (lower case, no accents) --------------------------------------------------------

/// More small words than the ones before a room's name: "the lamp on the desk".
const MORE_SMALL: &str = "of on from sul sullo sulla sui sulle da dal dalla dei degli delle d negli von vom am an \
     auf beim zum zur van op bij aan";

/// What devices are called: no name by itself ("the light").
const KINDS: [&str; 4] = [
    "luce luci lampada lampade lampadina lampadine faretto faretti tapparella tapparelle serranda \
     serrande tenda tende persiana persiane presa prese interruttore interruttori ventilatore \
     ventilatori termosifone termosifoni riscaldamento condizionatore clima termostato tv televisione \
     televisore valvola valvole dispositivo dispositivi scena",
    "light lights lamp lamps bulb bulbs blind blinds shutter shutters curtain curtains shade shades \
     switch switches socket sockets plug plugs fan fans heating heater heaters thermostat television \
     valve valves cover covers device devices scene",
    "licht lichter lampe lampen leuchte leuchten beleuchtung rollladen rolladen rollo rollos jalousie \
     jalousien vorhang vorhange schalter steckdose steckdosen ventilator ventilatoren heizung \
     fernseher ventil ventile gerat gerate szene",
    "lichten lamp verlichting rolluik rolluiken gordijn gordijnen jaloezie jaloezieen schakelaar \
     schakelaars stopcontact stopcontacten verwarming thermostaat televisie klep kleppen apparaat \
     apparaten",
];

const VERBS: [&str; 4] = [
    "accendi accendila accendilo accendile accendili accendere accendimi riaccendi riaccendila spegni \
     spegnila spegnilo spegnile spegnili spegnere spegnimi apri aprila aprile aprire riapri chiudi \
     chiudila chiudile chiudere richiudi abbassa abbassala abbassale alza alzala alzale metti mettila \
     mettile porta imposta regola attiva disattiva ferma fermala fai",
    "turn switch put set open close shut lower raise make dim start stop move bring",
    "schalte schalt mach mache stell stelle offne schließe schließ fahr fahre dreh drehe setz setze",
    "doe zet sluit maak draai schakel stel",
];

/// Words of a command that name nothing.
const PLAIN: [&str; 4] = [
    "adesso ora subito per favore piacere grazie che e o ma poi anche piu meno po poco un una uno mi \
     ti si ci se come cosi tutto tutta tutti tutte ogni solo ancora nuovo prego cento percento gradi \
     su giu acceso accesa spento spenta quella quello quelle quelli questa questo queste questi ok va \
     bene tra fra dopo prima verso entro fino alle dalle ore quando sono massimo minimo vorrei puoi potresti ehi giorno giorni notte sera mattina mezz mezza mezzo quarto",
    "please now off out up down back when after before until brighter darker i again just only and or but then also too for me us it its them that \
     this those these is are with bit little more less all every each everything yes ok okay thanks \
     thank you can could would percent degrees hey day night evening morning half quarter past clock \
     here",
    "bitte jetzt aus zu ein nach vor gegen wenn kann kannst heller dunkler anmachen ausmachen \
     einschalten ausschalten sofort und oder aber dann auch nur noch mal mir uns es sie ihn ist sind \
     um prozent grad mehr weniger etwas bisschen wieder danke ja genau alle hier tag tage nacht abend \
     morgen halb halbe viertel",
    "alsjeblieft alstublieft nu uit over na voor tegen rond als kun kan je aandoen uitdoen \
     aanzetten uitzetten neer omhoog omlaag dicht en maar dan ook nog even eens mij ons \
     die dat deze dit zijn om procent graden meer minder iets beetje weer dank bedankt graag dag \
     avond nacht ochtend halve kwart",
];

/// What stands before the name of a place.
const PLACE: &str = "in nel nello nella nell nei negli nelle di del dello della dell dei degli delle al allo alla \
     all ai agli sul sullo sulla sull da dal dalla of at on by near inside im ins am vom von beim auf \
     van op bij";
const ARTICLES: &str = "il lo la i gli le l the a an my der die das den dem de het een mijn";

/// "All" ("alle" is "at" in Italian: by language).
const ALL: [&str; 4] = [
    "tutti tutte tutto tutta ogni",
    "all every everything each",
    "alle alles jede jedes jeden samtliche",
    "alle alles elke elk iedere",
];
/// The whole house.
const HOUSE: [&str; 4] = [
    "tutta la casa|tutta casa|intera casa|casa intera|di casa|della casa|ovunque|dappertutto",
    "whole house|entire house|all over the house|in the house|of the house|everywhere",
    "ganzen haus|ganze haus|gesamten haus|im haus|uberall",
    "hele huis|in huis|in het huis|overal",
];
const HERE: &str = "qui|qua|questa stanza|here|this room|hier|diesem zimmer|diesem raum|deze kamer";
/// No room by itself.
const ROOM: &str = "room stanza zimmer raum kamer area zona floor piano";

fn has(list: &str, word: &str) -> bool {
    list.split_whitespace().any(|w| w == word)
}

fn has_any(lists: &[&str], word: &str) -> bool {
    lists.iter().any(|l| has(l, word))
}

fn small(word: &str) -> bool {
    SMALL.contains(&word) || has(MORE_SMALL, word)
}

/// One of `phrases` ("a|b c") is in the sentence.
fn says(sentence: &[String], phrases: &str) -> bool {
    phrases.split('|').any(|p| {
        let p: Vec<&str> = p.split(' ').collect();
        sentence.windows(p.len()).any(|w| w == p)
    })
}

fn index(lang: Lang) -> usize {
    match lang {
        Lang::It => 0,
        Lang::En => 1,
        Lang::De => 2,
        Lang::Nl => 3,
    }
}

fn is_time(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_digit())
        || is_number(word)
        || TIMES
            .iter()
            .any(|l| l.split(' ').any(|t| words(t).iter().any(|t| t == word)))
}

/// The words that count in a name or in a sentence with names: no small ones, numbers in digits
/// (speech-to-text writes "lamp two").
fn key(s: &str) -> Vec<String> {
    let all = words(s);
    let kept: Vec<String> = all
        .iter()
        .filter(|w| !small(w))
        .map(|w| digits(w))
        .collect();
    if kept.is_empty() { all } else { kept }
}

fn digits(word: &str) -> String {
    use reflex::slots::{de_number, en_number, it_number, nl_number};
    (2..=20)
        .find(|n| {
            [it_number(*n), en_number(*n), nl_number(*n), de_number(*n)]
                .iter()
                .any(|w| w == word)
        })
        .map_or_else(|| word.to_string(), |n| n.to_string())
}

/// Where a name is in a sentence (both as [`key`]): its words together in any order, or the
/// same letters ("living room", "livingroom").
fn find(sentence: &[String], name: &[String]) -> Option<Range<usize>> {
    let letters = name.concat();
    if letters.is_empty() {
        return None;
    }
    let mut sorted = name.to_vec();
    sorted.sort_unstable();
    (0..sentence.len()).find_map(|i| {
        let same = |n: &usize| {
            let part = &sentence[i..i + n];
            if part.iter().map(String::len).sum::<usize>() != letters.len() {
                return false;
            }
            let mut p = part.to_vec();
            p.sort_unstable();
            p == sorted || part.concat() == letters
        };
        let most = (sentence.len() - i).min(name.len() + 2);
        (1..=most).find(same).map(|n| i..i + n)
    })
}

/// The same word but for its ending: "bagni" for "Bagno", "kitchens".
fn alike(a: &str, b: &str) -> bool {
    let same = a.chars().zip(b.chars()).take_while(|(a, b)| a == b).count();
    a == b || (same >= 4 && a.chars().count().max(b.chars().count()) <= same + 2)
}

/// `a` is a part of the longer `b`.
fn within(a: &Range<usize>, b: &Range<usize>) -> bool {
    b.start <= a.start && a.end <= b.end && a.len() < b.len()
}

fn listed<T: AsRef<str>>(names: impl IntoIterator<Item = T>, and: &str) -> String {
    let v: Vec<String> = names.into_iter().map(|n| n.as_ref().to_string()).collect();
    v.join(and)
}

// ---- which ---------------------------------------------------------------------------------

impl<'a> Aim<'a> {
    /// Without a sentence or a room of its own: the model is taken at its word.
    pub fn unheard(exposed: &'a [Entity], rooms: &'a [Room]) -> Aim<'a> {
        Aim {
            exposed,
            rooms,
            here: "",
            said: None,
            lang: None,
            name: "",
        }
    }

    /// The devices of `domain` that a command for a room means; `area`: the room as the model
    /// says it ("" = it does not), `can`: the devices that take the service, or are to be named
    /// as refused.
    pub fn area(&self, area: &str, domain: &str, can: &dyn Fn(&Entity) -> bool) -> Targets {
        let given = self.called(area);
        let Some(said) = &self.said else {
            return match (area.is_empty(), given.is_empty()) {
                (true, _) => Err("entity_id, entity_ids or area: which devices?".into()),
                (_, true) => Err(self.no_such(area, domain)),
                _ => self.of(&given, area, domain),
            };
        };
        // No words to judge the model's room by.
        if self.lang.is_none() && !area.is_empty() {
            return if given.is_empty() {
                Err(self.no_such(area, domain))
            } else {
                self.of(&given, area, domain)
            };
        }
        if let Some(found) = self.look(&said.text, false, area, &given, domain, can) {
            return found;
        }
        let something = self.names_something(&said.text);
        // Newest first: the first that says something is what the command goes on from. After the
        // wake word, only a room the model still has from there.
        for (his, s) in said.talk.iter().filter(|_| said.follows || !something) {
            // "All the lights", a moment ago, is not this sentence's.
            let all = said.follows && !his && self.all(s);
            if !given.is_empty() && (all || self.within_mentions(&given, &self.mentions(&key(s)))) {
                return self.of(&given, area, domain);
            }
            if said.follows
                && !something
                && let Some(found) = self.look(s, *his, "", &[], domain, can)
            {
                return found;
            }
        }
        if area.is_empty() || !something || given == [self.here] {
            return self.this_room(domain);
        }
        Err(format!(
            "the user did not say {area:?}: nothing was done. Never guess a room. If they named no room, call \
             again without area: {} is meant. If they named a device, give its name in entity_id as they \
             said it. If they named a room that is not in the list, ask which one they mean; areas: {}",
            self.here_name(),
            self.areas()
        ))
    }

    /// The devices one sentence means (see the module); None when it does not say. `his`: the
    /// assistant's own words, where only names count.
    fn look(
        &self,
        sentence: &str,
        his: bool,
        area: &str,
        given: &[String],
        domain: &str,
        can: &dyn Fn(&Entity) -> bool,
    ) -> Option<Targets> {
        let k = key(sentence);
        let (devices, mentions) = self.named(&k, can);
        if self.within_mentions(given, &mentions) {
            return Some(self.of(given, area, domain));
        }
        let same: Vec<&Entity> = devices
            .iter()
            .copied()
            .filter(|e| e.domain() == domain)
            .collect();
        let devices = if same.is_empty() { devices } else { same };
        match devices.as_slice() {
            [] => {}
            [one] => return Some(Ok(vec![(*one).clone()])),
            many => {
                let names = many
                    .iter()
                    .map(|e| format!("{} ({})", e.entity_id, e.full_name()));
                return Some(Err(format!(
                    "the user named {}: call again with the ones meant in entity_ids",
                    listed(names, ", ")
                )));
            }
        }
        match mentions.as_slice() {
            [] => {}
            [one] => return Some(self.of(&one.ids, &one.name, domain)),
            many => {
                return Some(Err(format!(
                    "the user named {}: call once for each one meant, with it in area",
                    listed(many.iter().map(|m| &m.name), " and ")
                )));
            }
        }
        if his {
            return None;
        }
        if !area.is_empty() && given.is_empty() && !everyone(area) && find(&k, &key(area)).is_some()
        {
            return Some(Err(self.no_such(area, domain)));
        }
        let w = words(sentence);
        if says(&w, HERE) {
            return Some(self.this_room(domain));
        }
        if self.all(sentence) && !given.is_empty() {
            return Some(self.of(given, area, domain));
        }
        if self.whole_house(sentence) {
            let all = self.exposed.iter().filter(|e| e.domain() == domain);
            return Some(self.some(all.cloned().collect(), "the house", domain));
        }
        self.part_of_a_name(&k, area, given, domain)
    }

    /// "The guest room" for the "Guest bedroom" the model says: the room with the most words of
    /// the sentence in its names. Several with as many: this device's own, or it must be asked.
    fn part_of_a_name(
        &self,
        sentence: &[String],
        area: &str,
        given: &[String],
        domain: &str,
    ) -> Option<Targets> {
        let shared = |r: &Room| {
            let in_name = |n: &String| {
                let mut n = key(n);
                n.dedup();
                n.iter()
                    .filter(|w| {
                        !has(ROOM, w) && !has_any(&KINDS, w) && sentence.iter().any(|s| alike(s, w))
                    })
                    .count()
            };
            r.names.iter().map(in_name).max().unwrap_or(0)
        };
        let most = self.rooms.iter().map(shared).max().filter(|n| *n > 0)?;
        let best: Vec<&Room> = self.rooms.iter().filter(|r| shared(r) == most).collect();
        if !best.iter().any(|r| given.contains(&r.id)) {
            return None;
        }
        if best.len() == 1 {
            return Some(self.of(given, area, domain));
        }
        if best.iter().any(|r| r.id == self.here) {
            return Some(self.this_room(domain));
        }
        Some(Err(format!(
            "the user may mean {}: nothing was done, ask which",
            listed(best.iter().filter_map(|r| r.names.first()), " or ")
        )))
    }

    /// The device a name (or an id) of the model's means. When several are called so: the ones the
    /// sentence names or puts in a room, then the ones that `can` do it, then the one of this
    /// room if the sentence does not say another place.
    pub fn device(
        &self,
        asked: &str,
        area: &str,
        can: &dyn Fn(&Entity) -> bool,
    ) -> Result<Entity, String> {
        let mut left = candidates(self.exposed, asked);
        if left.len() < 2 {
            return resolve_entity(self.exposed, asked).cloned();
        }
        // The ones for which `test` holds, if any does.
        fn keep<'e>(left: &mut Vec<&'e Entity>, test: impl Fn(&Entity) -> bool) -> bool {
            let some: Vec<&'e Entity> = left.iter().copied().filter(|e| test(e)).collect();
            let any = !some.is_empty();
            if any {
                *left = some;
            }
            any
        }
        let mut elsewhere = false;
        match &self.said {
            None => {
                let given = self.called(area);
                keep(&mut left, |e| given.contains(&e.area_id));
                elsewhere = true;
            }
            Some(said) => {
                let before = said.talk.iter().filter(|_| said.follows);
                let all = std::iter::once((false, &said.text)).chain(before.map(|(h, s)| (*h, s)));
                for (his, s) in all {
                    let (devices, mentions) = self.named(&key(s), &|_| true);
                    let ids: Vec<&str> = devices.iter().map(|e| e.entity_id.as_str()).collect();
                    let by_name = keep(&mut left, |e| ids.contains(&e.entity_id.as_str()));
                    if !mentions.is_empty() {
                        let there =
                            |e: &Entity| mentions.iter().any(|m| m.ids.contains(&e.area_id));
                        if !keep(&mut left, there) && !by_name {
                            return Err(ambiguous(asked, &left));
                        }
                    }
                    let here = !his && says(&words(s), HERE);
                    elsewhere = by_name
                        || !mentions.is_empty()
                        || (!his && !here && (self.names_something(s) || self.all(s)));
                    if elsewhere || here {
                        break;
                    }
                }
            }
        }
        keep(&mut left, can);
        if !elsewhere && !self.here.is_empty() {
            keep(&mut left, |e| e.area_id == self.here);
        }
        match left.as_slice() {
            [one] => Ok((*one).clone()),
            many => Err(ambiguous(asked, many)),
        }
    }

    // ---- what a sentence has

    /// The sentence says a room, or something not known here.
    pub fn says_where(&self) -> bool {
        self.said.as_ref().is_some_and(|s| {
            !self.mentions(&key(&s.text)).is_empty() || self.names_something(&s.text)
        })
    }

    /// The devices a sentence names in full and the rooms it names. A device called like a room
    /// or by its kind alone ("Kitchen light", "Lamp") is not named by "the light in the kitchen";
    /// a room inside a device's name is not named by it.
    fn named(
        &self,
        sentence: &[String],
        can: &dyn Fn(&Entity) -> bool,
    ) -> (Vec<&'a Entity>, Vec<Mention>) {
        let mut mentions = self.mentions(sentence);
        let in_rooms: Vec<String> = mentions
            .iter()
            .flat_map(|m| sentence[m.at.clone()].to_vec())
            .collect();
        let own_word = |w: &String| !has_any(&KINDS, w) && !in_rooms.contains(w);
        let mut devices: Vec<(Range<usize>, &'a Entity)> = Vec::new();
        for e in self.exposed {
            let names = [key(&e.full_name()), key(&e.name)];
            let at = names
                .iter()
                .filter(|n| n.iter().any(own_word))
                .find_map(|n| find(sentence, n));
            devices.extend(at.map(|at| (at, e)));
        }
        let spans: Vec<Range<usize>> = devices.iter().map(|(at, _)| at.clone()).collect();
        devices.retain(|(at, e)| can(e) && !spans.iter().any(|s| within(at, s)));
        mentions.retain(|m| !devices.iter().any(|(at, _)| within(&m.at, at)));
        (devices.into_iter().map(|(_, e)| e).collect(), mentions)
    }

    fn mentions(&self, sentence: &[String]) -> Vec<Mention> {
        let mut out: Vec<Mention> = Vec::new();
        let first = |names: &[String]| {
            names
                .iter()
                .filter_map(|n| find(sentence, &key(n)))
                .max_by_key(|r| r.len())
        };
        for r in self.rooms {
            if let Some(at) = first(&r.names) {
                out.push(Mention {
                    at,
                    ids: vec![r.id.clone()],
                    name: r.names.first().cloned().unwrap_or_default(),
                    floor: false,
                });
            }
            if let Some(at) = first(&r.floor) {
                let name = &r.floor[0];
                match out.iter_mut().find(|m| m.floor && m.name == *name) {
                    Some(m) => m.ids.push(r.id.clone()),
                    None => out.push(Mention {
                        at,
                        ids: vec![r.id.clone()],
                        name: name.clone(),
                        floor: true,
                    }),
                }
            }
        }
        let spans: Vec<(Range<usize>, bool)> =
            out.iter().map(|m| (m.at.clone(), m.floor)).collect();
        out.retain(|m| {
            !spans
                .iter()
                .any(|(at, floor)| within(&m.at, at) || (m.floor && !floor && m.at == *at))
        });
        out
    }

    fn within_mentions(&self, given: &[String], mentions: &[Mention]) -> bool {
        !given.is_empty()
            && given
                .iter()
                .all(|g| mentions.iter().any(|m| m.ids.contains(g)))
    }

    /// "All", but for "all day".
    fn all(&self, sentence: &str) -> bool {
        self.whole_house(sentence) || self.after_all(sentence).is_some()
    }

    /// "All the lights", "the whole house".
    fn whole_house(&self, sentence: &str) -> bool {
        let Some(lang) = self.lang else { return false };
        says(&words(sentence), HOUSE[index(lang)])
            || (self
                .after_all(sentence)
                .is_some_and(|w| has_any(&KINDS, &w))
                && !self.names_something(sentence))
    }

    /// What there is all of: the word after "all the" ("" at the end), if it is no time.
    fn after_all(&self, sentence: &str) -> Option<String> {
        let all = ALL[index(self.lang?)];
        let w = words(sentence);
        let i = w.iter().position(|w| has(all, w))?;
        let next = w[i + 1..]
            .iter()
            .find(|w| !small(w))
            .cloned()
            .unwrap_or_default();
        let time = "giorno giorni notte notti sera sere mattina mattine day night evening morning time tag nacht abend dag avond ochtend";
        (!is_time(&next) && !has(time, &next)).then_some(next)
    }

    /// Whether a sentence names a place or a thing that is not known here: a word that belongs to
    /// no command after "in the", "turn on the" or "the light".
    fn names_something(&self, sentence: &str) -> bool {
        let w = words(sentence);
        let own = words(self.name);
        let known = |w: &str| {
            small(w)
                || has(ARTICLES, w)
                || has(PLACE, w)
                || has_any(&KINDS, w)
                || has_any(&VERBS, w)
                || has_any(&PLAIN, w)
                || is_time(w)
                || own.iter().any(|o| o == w)
        };
        (1..w.len()).filter(|i| !known(&w[*i])).any(|i| {
            has_any(&KINDS, &w[i - 1])
                || w[..i]
                    .iter()
                    .rev()
                    .find(|w| !has(ARTICLES, w))
                    .is_some_and(|w| has(PLACE, w) || has_any(&VERBS, w))
        })
    }

    // ---- rooms

    /// The areas a name of the model's is for: a room, by any of its names or its id, or a floor.
    fn called(&self, area: &str) -> Vec<String> {
        let asked = key(area);
        if area.trim().is_empty() {
            return Vec::new();
        }
        let is = |n: &String| {
            let n_key = key(n);
            n.trim().to_lowercase() == area.trim().to_lowercase()
                || (!n_key.is_empty() && n_key.concat() == asked.concat())
        };
        let of = |test: &dyn Fn(&Room) -> bool| -> Vec<String> {
            self.rooms
                .iter()
                .filter(|r| test(r))
                .map(|r| r.id.clone())
                .collect()
        };
        let rooms = of(&|r| r.id == area || r.names.iter().any(is));
        if rooms.is_empty() {
            of(&|r| r.floor.iter().any(is))
        } else {
            rooms
        }
    }

    fn of(&self, ids: &[String], name: &str, domain: &str) -> Targets {
        let there = |e: &&Entity| e.domain() == domain && ids.contains(&e.area_id);
        self.some(
            self.exposed.iter().filter(there).cloned().collect(),
            name,
            domain,
        )
    }

    fn some(&self, found: Vec<Entity>, name: &str, domain: &str) -> Targets {
        if found.is_empty() {
            return Err(self.no_such(name, domain));
        }
        // Every scene of a room, or of the house, is never what was meant.
        if acts_anywhere(&found[0].entity_id) && found.len() > 1 && self.said.is_some() {
            return Err(format!(
                "entity_id: which {domain}? Its name as the user said it"
            ));
        }
        Ok(found)
    }

    fn this_room(&self, domain: &str) -> Targets {
        if self.here.is_empty() {
            return Err(format!(
                "entity_id, entity_ids or area: which devices? The user named none and this device's room is \
                 not known: ask which room; areas: {}",
                self.areas()
            ));
        }
        let there = |e: &&Entity| e.domain() == domain && e.area_id == self.here;
        let found: Vec<Entity> = self.exposed.iter().filter(there).cloned().collect();
        if found.is_empty() {
            return Err(format!(
                "the user named no room and there is no exposed {domain} in {}: ask which room; areas: {}",
                self.here_name(),
                self.areas()
            ));
        }
        self.some(found, "", domain)
    }

    fn here_name(&self) -> String {
        let room = self.rooms.iter().find(|r| r.id == self.here);
        match room.and_then(|r| r.names.first()) {
            Some(name) => format!("this device's room ({name})"),
            None => "this device's room".into(),
        }
    }

    fn no_such(&self, area: &str, domain: &str) -> String {
        format!(
            "no exposed {domain} in area {area:?}; areas: {}",
            self.areas()
        )
    }

    /// The areas with something exposed in them.
    fn areas(&self) -> String {
        let mut areas: Vec<&str> = self
            .exposed
            .iter()
            .map(|e| e.area.as_str())
            .filter(|a| !a.is_empty())
            .collect();
        areas.sort_unstable();
        areas.dedup();
        areas.join(", ")
    }
}

/// Several devices are called so.
pub fn ambiguous(asked: &str, many: &[&Entity]) -> String {
    format!(
        "{asked} is ambiguous, these match its name: {}. Call home_control with one of these entity_id",
        listed(
            many.iter()
                .map(|e| format!("{} ({})", e.entity_id, e.full_name())),
            ", "
        )
    )
}
