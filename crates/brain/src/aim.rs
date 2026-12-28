// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Which devices a house command is for. The model understands the sentence and gives the room or
//! the device; here only facts are checked, so that a room nobody named is not touched:
//!
//! - with the target the model quotes the user's own words for it (`place_words`), and they must
//!   be in what was heard: this sentence, or the ones it goes on from;
//! - no words ("turn on the light"): this device's room is meant, and a target anywhere else is
//!   refused;
//! - words that were said: what the model gives is done as it is. It is refused only when they
//!   are the very name of another room or device.
//!
//! The target is never swapped for another: a call is carried out, or it means this room because
//! nothing was named, or it is refused with what to do instead. All of it comes before the gates,
//! which judge the devices chosen here. Without a sentence (Home Assistant's text chat) there is
//! nothing to check, and the model is taken at its word.

use crate::agent::{candidates, resolve_entity};
use crate::ha::{Entity, Room};
use crate::intercom::{self, words};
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

impl Said {
    /// This sentence and the ones it goes on from.
    fn sentences(&self) -> impl Iterator<Item = &str> {
        let before = self.talk.iter().filter(|_| self.follows);
        std::iter::once(self.text.as_str()).chain(before.map(|(_, s)| s.as_str()))
    }

    /// Whether one of the sentences has all these words. "Turn it off" goes on from the turn just
    /// before also after the wake word; one that says "the light" is a request of its own.
    fn has(&self, quote: &[String]) -> bool {
        let own = words(&self.text).iter().any(|w| is(KINDS, w));
        let user = self.talk.iter().position(|(his, _)| !his);
        let last = user.filter(|_| !own).map_or(0, |i| i + 1);
        let last = self.talk[..last].iter().map(|(_, s)| s.as_str());
        self.sentences().chain(last).any(|s| all_in(quote, s))
    }

    /// Checks how often a command is for: `quote` are the user's words for it, as the model gives
    /// them. The error says what to do instead.
    pub fn repeats(&self, daily: bool, quote: &str) -> Result<(), String> {
        let q = words(quote);
        if q.is_empty() {
            return Err(
                "repeat_words is empty, and repeat is not once: nothing was set. If the user said how often, call \
                 again with their exact words in repeat_words; if they did not, with repeat \"once\""
                    .into(),
            );
        }
        let Some(from) = self.sentences().find(|s| all_in(&q, s)) else {
            return Err(
                "repeat_words are not in what the user said: nothing was set. Copy their exact words for how often; \
                 if they said none, repeat is \"once\" and repeat_words \"\""
                    .into(),
            );
        };
        if daily && words(from).iter().any(|w| is(WORKING_DAYS, w)) {
            return Err(
                "the user said the working days, not every day: nothing was set. Call again with repeat \"weekdays\" \
                 (for Saturday and Sunday too, a second call with \"weekend\")"
                    .into(),
            );
        }
        Ok(())
    }
}

/// Whether a sentence has all these words, whatever its capitals, accents and punctuation.
fn all_in(quote: &[String], sentence: &str) -> bool {
    let s = words(sentence);
    quote.iter().all(|w| s.contains(w))
}

/// What a house command is for, as the model gives it.
#[derive(Debug, Clone, Default)]
pub struct Call<'a> {
    /// Entity ids, or names.
    pub ids: Vec<String>,
    /// "" = none given.
    pub area: &'a str,
    pub domain: &'a str,
    /// `place_words`; None: the model did not give it.
    pub words: Option<String>,
    /// The rooms and the devices to leave out.
    pub except: Vec<String>,
}

/// The house, this device's room and what was heard.
pub struct Aim<'a> {
    pub exposed: &'a [Entity],
    pub rooms: &'a [Room],
    /// The id of this device's area ("" = not known).
    pub here: &'a str,
    pub said: Option<Said>,
}

/// The user's words for the room or the device ([`key`]), as the model quotes them.
#[derive(Debug, Clone, PartialEq)]
enum Quote {
    /// The parameter is not there (older instructions, a model that skips it).
    Missing,
    /// They name nothing: none, "the light", "here".
    Nothing(Vec<String>),
    /// They were said.
    Named(Vec<String>),
}

type Targets = Result<Vec<Entity>, String>;

/// What a light, a blind, a fan or the heating is called by its kind, in the four languages: that
/// names none of them ("turn on the light").
const KINDS: &str = "luce luci lampada lampade light lights lamp lamps licht lichter lichten lampe lampen \
     tapparella tapparelle serranda serrande persiana persiane tenda tende blind blinds shutter shutters curtain \
     curtains rollladen rolladen rollo rollos jalousie jalousien vorhang vorhange rolluik rolluiken gordijn gordijnen \
     ventilatore ventilatori fan fans ventilator ventilatoren termostato riscaldamento thermostat heating heizung \
     verwarming";

/// This room, said as such.
const HERE: &str =
    "qui qua questa questo stanza here this room hier diesem dieser raum zimmer deze kamer";

/// Small words beside the ones before a room's name ([`intercom::SMALL`]): "the lamp on the desk".
const SMALL: &str = "of on from sul sullo sulla sui sulle da dal dalla dei degli delle d negli von vom am an auf beim zum \
     zur van op bij aan";

const ARTICLES: &str = "il lo la i gli le l the der die das den het de";

const WORKING_DAYS: &str = "feriale feriali lavorativo lavorativi weekday weekdays workday workdays werktag werktags \
     werktage werktagen wochentag wochentags wochentage wochentagen werkdag werkdagen weekdag weekdagen doordeweeks";

fn is(list: &str, word: &str) -> bool {
    list.split_whitespace().any(|w| w == word)
}

/// The words of a name or of a quote that count: "in the kitchen" is "kitchen". "My room" is not
/// this one, nor is "di là" (Italian: over there).
fn key(s: &str) -> Vec<String> {
    let mut written = s.split(|c: char| !c.is_alphanumeric());
    let there = written.any(|w| w.to_lowercase() == "là");
    let small = |w: &str| w != "my" && (intercom::SMALL.contains(&w) || is(SMALL, w));
    let mut all = words(s);
    all.retain(|w| !small(w) || (there && w == "la"));
    all
}

/// Whether a name (not only a kind) is all in the quote.
fn quoted(name: &str, quote: &[String]) -> bool {
    let name = key(name);
    !name.iter().all(|w| is(KINDS, w)) && name.iter().all(|w| quote.contains(w))
}

/// Without the kind: "the kitchen lights" are of the kitchen.
fn place(key: &[String]) -> String {
    let place = key.iter().map(String::as_str).filter(|w| !is(KINDS, w));
    place.collect::<Vec<_>>().join(" ")
}

fn is_here(s: &str) -> bool {
    let k = key(s);
    !k.is_empty() && k.iter().all(|w| is(HERE, w))
}

/// The whole house, as a model says it ("whole house", "tutta la casa", "ganzes Haus").
fn is_house(area: &str) -> bool {
    const HOUSE: &str = "ganzes ganzen gesamte gesamtes heel intera stanze rooms";
    let mut k = key(area);
    k.retain(|w| !is(KINDS, w));
    let house = |w: &String| is(HOUSE, w) || intercom::everyone(w);
    intercom::everyone(area) || (!k.is_empty() && k.iter().all(house))
}

/// The words are this device's name: "the test lamp" is "Test lamp". A name of one word may be a
/// place too: "the light in the study" is not the light called "Study".
fn is_called(e: &Entity, words_said: &[String]) -> bool {
    let bare = match words_said {
        [article, rest @ ..] if is(ARTICLES, article) => rest,
        all => all,
    };
    [&e.name, &e.full_name()].into_iter().any(|name| {
        let name = words(name);
        match name.len() {
            0 => false,
            1 => bare == name,
            n => bare.windows(n).any(|w| w == name),
        }
    })
}

/// The ones for which `test` holds, if any does.
fn keep(left: &mut Vec<&Entity>, test: impl Fn(&Entity) -> bool) {
    if left.iter().any(|e| test(e)) {
        left.retain(|e| test(e));
    }
}

const NOT_SAID: &str = "place_words are not in what the user said: nothing was done. Copy their exact words for the room or \
     the device. If they named none, call again with place_words \"\" and without area and entity_id; if you are \
     not sure what they mean, ask which room";

const NOT_ALL: &str = "place_words is the whole sentence: nothing was done. Call again with only the words for the room or \
     the device in it; if there are none, with place_words \"\" and without area and entity_id";

const LEFT_OUT: &str =
    "everything there is in except: nothing was done. Go on with the others, if any";

impl Aim<'_> {
    /// The devices a command is for; `can`: the ones that take its service.
    pub fn targets(&self, call: &Call, can: &dyn Fn(&Entity) -> bool) -> Targets {
        let found = match &self.said {
            None => self.at_its_word(call)?,
            Some(said) => {
                let quote = self.quote(said, call)?;
                let found = if call.ids.is_empty() {
                    self.room(said, &quote, call)?
                } else {
                    let ids = call.ids.iter();
                    ids.map(|id| self.device(said, &quote, call, id, can))
                        .collect::<Targets>()?
                };
                if let (Quote::Named(q), Some(given)) = (&quote, &call.words) {
                    self.agree(q, &words(given), &found)?;
                }
                found
            }
        };
        self.leave_out(&call.except, found)
    }

    /// "Light" given as the device, for "turn on the light", is a kind; but "fan" may be the one
    /// fan of the house.
    pub fn is_kind(&self, domain: &str, area: &str) -> bool {
        !area.is_empty() || self.has_here(domain) || candidates(self.exposed, domain).is_empty()
    }

    /// Without a sentence.
    fn at_its_word(&self, call: &Call) -> Targets {
        if !call.ids.is_empty() {
            let ids = call.ids.iter();
            return ids
                .map(|id| resolve_entity(self.exposed, id).cloned())
                .collect();
        }
        if call.area.is_empty() {
            return Err("entity_id, entity_ids or area: which devices?".into());
        }
        let area = call.area.to_lowercase();
        self.all(call, |e| e.area.trim().to_lowercase() == area)
    }

    fn quote(&self, said: &Said, call: &Call) -> Result<Quote, String> {
        let Some(given) = &call.words else {
            return Ok(Quote::Missing);
        };
        let mut q = key(given);
        if q.iter().all(|w| is(KINDS, w) || is(HERE, w)) && self.called(given).is_empty() {
            // "All the lights" says more than "the lights" ("all" is also a small word, "all'ingresso").
            let mut all = words(given);
            all.retain(|w| w == "all" || w == "alle");
            if all.is_empty() {
                return Ok(Quote::Nothing(q));
            }
            q.extend(all);
        }
        if !said.has(&q) {
            return Err(NOT_SAID.into());
        }
        // The whole of a command does not say what in it is the place, unless the name is there.
        let text = key(&said.text);
        let whole = !said.follows && text.len() > 1 && text.iter().all(|w| q.contains(w));
        let rooms = self.called(call.area);
        let mut names = self.rooms.iter().filter(|r| rooms.contains(&r.id));
        let mut ids = call.ids.iter().flat_map(|id| candidates(self.exposed, id));
        if whole
            && !names.any(|r| r.names.iter().any(|n| quoted(n, &q)))
            && !ids.any(|e| quoted(&e.name, &q))
        {
            return Err(NOT_ALL.into());
        }
        Ok(Quote::Named(q))
    }

    /// The devices of the kind in the room the model gives, or in this one.
    fn room(&self, said: &Said, quote: &Quote, call: &Call) -> Targets {
        let (area, named) = (call.area, matches!(quote, Quote::Named(_)));
        if area.is_empty() && named {
            return Err(format!(
                "place_words name something, and there is no area or entity_id for it: nothing was done. Call \
                 again with the room in area (\"whole house\" for all of them) or the device in entity_id; if it \
                 is this device's room, with place_words \"\"; if there is no such room or device here, ask the \
                 user which one they mean. Areas: {}",
                self.areas("")
            ));
        }
        let rooms = self.called(area);
        let here = rooms.is_empty() && (area.is_empty() || is_here(area));
        if here || rooms == [self.here] {
            if !self.has_here(call.domain) {
                return Err(self.none_here(call.domain));
            }
            return self.all(call, |e| e.area_id == self.here);
        }
        let house = rooms.is_empty() && is_house(area);
        let there = |e: &Entity| house || rooms.contains(&e.area_id);
        let named = match quote {
            Quote::Named(_) => true,
            Quote::Missing => {
                let said_so = self.is_in(said, area, &rooms)
                    || self.only(&words(&said.text), call.domain, there);
                !house && (self.here.is_empty() || said_so)
            }
            Quote::Nothing(q) => !house && self.only(q, call.domain, there),
        };
        if !named {
            return Err(self.not_named(quote, area));
        }
        self.all(call, there)
    }

    /// The device a name (or an id) of the model's means.
    fn device(
        &self,
        said: &Said,
        quote: &Quote,
        call: &Call,
        asked: &str,
        can: &dyn Fn(&Entity) -> bool,
    ) -> Result<Entity, String> {
        let mut left = candidates(self.exposed, asked);
        if left.is_empty() {
            // Without its article, in any language ("das Licht Flur").
            left = candidates(self.exposed, &key(asked).join(" "));
        }
        if left.len() > 1 {
            // Several are called so: the ones of the room given, or quoted, that can do it; this
            // room's, when the user's words say no more than the name.
            let rooms = self.called(call.area);
            keep(&mut left, |e| rooms.contains(&e.area_id));
            if let Quote::Named(q) = quote {
                keep(&mut left, |e| self.is_room_quoted(e, q));
            }
            keep(&mut left, can);
            let in_name = |w: &String| left.iter().all(|e| key(&e.name).contains(w));
            let no_more = match quote {
                Quote::Missing => false,
                Quote::Nothing(_) => true,
                Quote::Named(q) => q.iter().all(|w| is(HERE, w) || in_name(w)),
            };
            if no_more {
                keep(&mut left, |e| self.is_here(e));
            }
        }
        let e = match left.as_slice() {
            [one] => *one,
            [] => return resolve_entity(self.exposed, asked).cloned(),
            many => return Err(ambiguous(asked, many)),
        };
        let same = |o: &Entity| o.entity_id == e.entity_id;
        // A scene of no room is of every room.
        let no_place = e.area_id.is_empty() && acts_anywhere(&e.entity_id);
        let named = self.is_here(e)
            || no_place
            || match quote {
                Quote::Named(_) => true,
                Quote::Missing => {
                    self.here.is_empty()
                        || self.is_named(said, e, asked)
                        || self.only(&words(&said.text), e.domain(), same)
                }
                Quote::Nothing(q) => {
                    self.only(q, e.domain(), same)
                        || (*q == key(&e.name) && !self.has_here(e.domain()))
                }
            };
        if !named {
            return Err(self.not_named(quote, &listed(e)));
        }
        Ok(e.clone())
    }

    fn is_room_quoted(&self, e: &Entity, quote: &[String]) -> bool {
        let mut room = self.rooms.iter().filter(|r| r.id == e.area_id);
        room.any(|r| r.names.iter().any(|n| quoted(n, quote)))
    }

    /// "The blind" may be the blinds of another room when there are no others in the house.
    fn only(&self, kind: &[String], domain: &str, found: impl Fn(&Entity) -> bool) -> bool {
        let mut all = self.exposed.iter().filter(|e| e.domain() == domain);
        kind.iter().any(|w| is(KINDS, w)) && all.all(found)
    }

    /// The room's name was said (the parameter is missing).
    fn is_in(&self, said: &Said, area: &str, rooms: &[String]) -> bool {
        let these = self.rooms.iter().filter(|r| rooms == [r.id.as_str()]);
        let names = these.flat_map(|r| r.names.iter().map(String::as_str));
        names.chain([area]).any(|n| self.is_said(said, n))
    }

    /// The device's name was said, or its room's (the parameter is missing).
    fn is_named(&self, said: &Said, e: &Entity, asked: &str) -> bool {
        let asked = asked.split_once('.').map_or(asked, |(_, object)| object);
        self.is_said(said, &e.name)
            || self.is_said(said, asked)
            || self.is_in(said, &e.area, std::slice::from_ref(&e.area_id))
    }

    fn is_said(&self, said: &Said, name: &str) -> bool {
        let k = key(name);
        !k.iter().all(|w| is(KINDS, w)) && said.has(&k)
    }

    /// When the words are the very name of a room or of a device, the target is it, or in it.
    fn agree(&self, q: &[String], given: &[String], found: &[Entity]) -> Result<(), String> {
        let rooms = self.called(&place(q));
        let called = self.exposed.iter().filter(|e| is_called(e, given));
        let devices: Vec<&Entity> = called.collect();
        let of_room = |e: &Entity| {
            rooms.contains(&e.area_id)
                || e.area_id.is_empty()
                || e.reach.iter().any(|r| rooms.contains(r))
        };
        let of_device = |e: &Entity| {
            devices.iter().any(|d| {
                (!d.area_id.is_empty() && d.area_id == e.area_id)
                    || d.members.contains(&e.entity_id)
                    || e.members.contains(&d.entity_id)
            })
        };
        let agrees = |e: &Entity| {
            acts_anywhere(&e.entity_id)
                || quoted(&e.name, q)
                || devices.iter().any(|d| d.entity_id == e.entity_id)
                || of_device(e)
                || if rooms.is_empty() {
                    self.is_room_quoted(e, q)
                } else {
                    of_room(e)
                }
        };
        if (rooms.is_empty() && devices.is_empty()) || found.iter().all(agrees) {
            return Ok(());
        }
        let names = self.rooms.iter().filter(|r| rooms.contains(&r.id));
        let names = names.filter_map(|r| r.names.first()).cloned();
        let what: Vec<String> = names.chain(devices.iter().map(|e| listed(e))).collect();
        Err(format!(
            "place_words name {}, and this call is for something else: nothing was done. Call again with it in \
             area (a room) or in entity_id (a device), or with the user's words for what you mean",
            what.join(", ")
        ))
    }

    /// Without the rooms and the devices to leave out ("all but the kitchen"), and the groups
    /// they are in.
    fn leave_out(&self, except: &[String], mut found: Vec<Entity>) -> Targets {
        if except.is_empty() {
            return Ok(found);
        }
        let (mut rooms, mut devices) = (Vec::new(), Vec::new());
        for name in except {
            let k = key(name);
            let mut these = self.called(name);
            if these.is_empty() && is_here(name) && !self.here.is_empty() {
                these.push(self.here.to_string());
            }
            // "The kitchen lights", unless a device is called so.
            let same = self.exposed.iter().filter(|e| key(&e.name) == k);
            let same: Vec<&Entity> = same.collect();
            if these.is_empty() && same.is_empty() {
                these = self.called(&place(&k));
            }
            if these.is_empty() {
                let one = match same.as_slice() {
                    [one] => Ok(*one),
                    _ => resolve_entity(self.exposed, name),
                };
                let one = one.map_err(|e| {
                    format!("except: {e}. Nothing was done; areas: {}", self.areas(""))
                })?;
                devices.push(one.entity_id.clone());
            }
            rooms.extend(these);
        }
        found.retain(|e| {
            let device = |d: &String| *d == e.entity_id || e.members.contains(d);
            !rooms.contains(&e.area_id)
                && !e.reach.iter().any(|r| rooms.contains(r))
                && !devices.iter().any(device)
        });
        if found.is_empty() {
            return Err(LEFT_OUT.into());
        }
        Ok(found)
    }

    /// The areas a name is for: a room, by any of its names or its id, or a floor.
    fn called(&self, name: &str) -> Vec<String> {
        let name = name.trim();
        let k = key(name).concat();
        let is = |n: &String| {
            let same = n.trim().to_lowercase() == name.to_lowercase();
            same || (!k.is_empty() && key(n).concat() == k)
        };
        let ids = |test: &dyn Fn(&Room) -> bool| -> Vec<String> {
            let rooms = self.rooms.iter().filter(|r| !name.is_empty() && test(r));
            rooms.map(|r| r.id.clone()).collect()
        };
        let rooms = ids(&|r| r.id == name || r.names.iter().any(is));
        if rooms.is_empty() {
            return ids(&|r| r.floor.iter().any(is));
        }
        rooms
    }

    /// Every device of the call's kind that is `there`.
    fn all(&self, call: &Call, there: impl Fn(&Entity) -> bool) -> Targets {
        let (area, domain) = (call.area, call.domain);
        let kind = self.exposed.iter().filter(|e| e.domain() == domain);
        let found: Vec<Entity> = kind.filter(|e| there(e)).cloned().collect();
        if found.is_empty() {
            return Err(format!(
                "no exposed {domain} in area {area:?}; areas: {}",
                self.areas("")
            ));
        }
        // Every scene of a room, or of the house, is never what was meant.
        if self.said.is_some() && found.len() > 1 && acts_anywhere(&found[0].entity_id) {
            return Err(format!(
                "entity_id: which {domain}? Its name as the user said it"
            ));
        }
        Ok(found)
    }

    fn is_here(&self, e: &Entity) -> bool {
        !self.here.is_empty() && e.area_id == self.here
    }

    fn has_here(&self, domain: &str) -> bool {
        let mut kind = self.exposed.iter().filter(|e| e.domain() == domain);
        kind.any(|e| self.is_here(e))
    }

    fn none_here(&self, domain: &str) -> String {
        format!(
            "there is no exposed {domain} in {}: nothing was done. Ask the user which room they mean; areas with \
             one: {}",
            self.here_name(),
            self.areas(domain)
        )
    }

    /// The model gives `what`, and the user did not.
    fn not_named(&self, quote: &Quote, what: &str) -> String {
        let why = match quote {
            Quote::Missing => "place_words is missing",
            _ => "place_words name no room or device",
        };
        format!(
            "{why}, and this call is for {what}: nothing was done. If the user named it, call again with their \
             exact words in place_words. If they did not, never guess: {} is meant, call again with place_words \
             \"\" and domain, without area and entity_id",
            self.here_name()
        )
    }

    fn here_name(&self) -> String {
        let room = self.rooms.iter().find(|r| r.id == self.here);
        match room.and_then(|r| r.names.first()) {
            Some(name) => format!("this device's room ({name})"),
            None => "this device's room (not known: ask which one)".into(),
        }
    }

    /// The areas with something exposed in them (of this domain, if not "").
    fn areas(&self, domain: &str) -> String {
        let all = self.exposed.iter();
        let kind = all.filter(|e| domain.is_empty() || e.domain() == domain);
        let mut areas: Vec<&str> = kind.map(|e| e.area.as_str()).collect();
        areas.retain(|a| !a.is_empty());
        areas.sort_unstable();
        areas.dedup();
        areas.join(", ")
    }
}

/// "light.desk (Desk lamp, Office)".
fn listed(e: &Entity) -> String {
    let room = if e.area.is_empty() { "" } else { ", " };
    format!("{} ({}{room}{})", e.entity_id, e.full_name(), e.area)
}

/// Several devices are called so.
pub fn ambiguous(asked: &str, many: &[&Entity]) -> String {
    let many: Vec<String> = many.iter().map(|e| listed(e)).collect();
    format!(
        "{asked} is ambiguous, these match its name: {}. Call home_control with one of these entity_id",
        many.join(", ")
    )
}
