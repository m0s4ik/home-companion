// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Which devices a house command means, when the model does not say it or cannot know it: it
//! leaves the room out, picks one nobody named, or gives a name that fits several devices. What
//! the user said decides, not the model's guess, and what cannot be told is never done in
//! another room: the model is told what to do instead. Pure, and before every gate: a gate
//! judges the devices chosen here.
//!
//! First of all, what the sentence leaves out ("all but the kitchen") is taken away from it, and
//! from whatever is chosen. Then, for `area` ([`Aim::area`]), the first of these that it has:
//!
//! 1. the room the model says, by its name, an alias, a synonym or its floor;
//! 2. "here", when the model says no other room;
//! 3. a device by its full name: that one (of several called so, the one in the room that was
//!    said, else in this one); of another kind only when the kind asked for is not said too;
//! 4. another room: that one. But when it is where the user is going, or the place of another
//!    command, the model has to say which; and "the children's bedroom" is not the "Bedroom";
//! 5. "all the lights", "the whole house": the house, or the room the model says (it may go room
//!    by room);
//! 6. a word of the room the model says ("the guest room" for "Guest bedroom").
//!
//! A sentence with none of them ("turn it off", "yes, that one") is read with what was said just
//! before, by the user or the assistant. Then no room was said: it is this device's. But when
//! the sentence does name a place or a thing not known here ("the light in the cellar"), nothing
//! is done, unless the model says that it is this room.
//!
//! Without a sentence (Home Assistant's text chat) there is nothing to judge by, and the model is
//! taken at its word; in a language without words here, only a room it says is.

mod words;

use std::ops::Range;

use crate::agent::{candidates, resolve_entity};
use crate::ha::{Entity, Room};
use crate::house::Lang;
use crate::intercom;
use crate::safety::acts_anywhere;
pub(crate) use words::commands;
use words::{Sentence, Unknown, find, is_kind, is_room_word, key};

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
    /// Where, in the sentence's key and in its words.
    at: Range<usize>,
    span: Range<usize>,
    /// The areas' ids: several for a floor.
    ids: Vec<String>,
    name: String,
    floor: bool,
    /// The user is going there: the command may be for it or not.
    going: bool,
}

/// What a sentence names.
struct Named<'a> {
    /// The devices, and where each name is in the sentence's key.
    devices: Vec<(Range<usize>, &'a Entity)>,
    places: Vec<Mention>,
    /// The words of all that is known here.
    spans: Vec<Range<usize>>,
}

impl Named<'_> {
    fn is_in(&self, ids: &[String]) -> bool {
        !ids.is_empty()
            && ids
                .iter()
                .all(|g| self.places.iter().any(|m| m.ids.contains(g)))
    }
}

/// What stays as it is: the ids of the rooms and of the devices left out.
#[derive(Default)]
struct LeftOut {
    rooms: Vec<String>,
    devices: Vec<String>,
}

impl LeftOut {
    fn is_empty(&self) -> bool {
        self.rooms.is_empty() && self.devices.is_empty()
    }

    /// The device, or something in the group it is.
    fn has(&self, e: &Entity) -> bool {
        self.devices
            .iter()
            .any(|d| *d == e.entity_id || e.members.contains(d))
            || self
                .rooms
                .iter()
                .any(|r| *r == e.area_id || e.reach.contains(r))
    }

    fn from(&self, targets: Targets) -> Targets {
        let mut left = targets?;
        left.retain(|e| !self.has(e));
        if left.is_empty() {
            return Err(LEFT_OUT.into());
        }
        Ok(left)
    }
}

const LEFT_OUT: &str = "the user left these out (\"all but …\"): nothing was done to them, and they stay as they \
     are. Go on with the others, if any";

type Targets = Result<Vec<Entity>, String>;

fn listed<T: AsRef<str>>(names: impl IntoIterator<Item = T>, and: &str) -> String {
    let v: Vec<String> = names.into_iter().map(|n| n.as_ref().to_string()).collect();
    v.join(and)
}

/// `a` is a part of the longer `b`.
fn within(a: &Range<usize>, b: &Range<usize>) -> bool {
    b.start <= a.start && a.end <= b.end && a.len() < b.len()
}

/// The ones for which `test` holds, if any does.
fn keep<'e>(left: &mut Vec<&'e Entity>, test: impl Fn(&Entity) -> bool) -> bool {
    let some: Vec<&'e Entity> = left.iter().copied().filter(|e| test(e)).collect();
    let any = !some.is_empty();
    if any {
        *left = some;
    }
    any
}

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
        let (s, out) = self.left_out(&Sentence::new(&said.text))?;
        out.from(self.heard(said, &s, &out, area, &given, domain, can))
    }

    /// [`Aim::area`] for the sentence `s`, without what it leaves out.
    #[allow(clippy::too_many_arguments)]
    fn heard(
        &self,
        said: &Said,
        s: &Sentence,
        out: &LeftOut,
        area: &str,
        given: &[String],
        domain: &str,
        can: &dyn Fn(&Entity) -> bool,
    ) -> Targets {
        if let Some(found) = self.look(s, false, out, area, given, domain, can) {
            return found;
        }
        let unknown = self.unknown(s);
        let named = matches!(unknown, Some(Unknown::Named(_)));
        // Newest first: the first that says something is what the command goes on from. After the
        // wake word, only "it" is a thing said before, in a room the model still has from there.
        let goes_on = !named && (said.follows || (unknown.is_none() && !s.has_kind()));
        for (his, before) in said.talk.iter().filter(|_| goes_on) {
            let mut before = Sentence::new(before);
            let mut out = LeftOut::default();
            if !his {
                let Ok(it) = self.left_out(&before) else {
                    continue;
                };
                (before, out) = it;
            }
            // "All the lights", a moment ago, is not this sentence's.
            let all = said.follows && !his && self.lang.is_some_and(|l| before.says_all(l));
            if !given.is_empty() && (all || self.named(&before, &|_| true).is_in(given)) {
                return out.from(self.of(given, area, domain));
            }
            if said.follows
                && let Some(found) = self.look(&before, *his, &out, "", &[], domain, can)
            {
                return out.from(found);
            }
        }
        match unknown {
            // A language without words here: nothing is known of it.
            _ if area.is_empty() && self.lang.is_none() => self.this_room(domain),
            _ if given == [self.here] => self.this_room(domain),
            Some(Unknown::Named(what)) => Err(self.not_known(&what)),
            Some(Unknown::Beside(_)) if !area.is_empty() => Err(format!(
                "the user did not say {area:?}: nothing was done. Never guess a room. If they named no room, \
                 call again without area: {} is meant. If they named a device, give its name in entity_id as \
                 they said it. If they named a room that is not in the list, ask which one they mean; \
                 areas: {}",
                self.here_name(),
                self.areas()
            )),
            // "The fan", and the only ones are in the room the model says.
            None if !given.is_empty() && self.only_in(given, domain) => {
                self.of(given, area, domain)
            }
            _ => self.this_room(domain),
        }
    }

    /// The devices one sentence means (see the module); None when it does not say. `his`: the
    /// assistant's own words, where only names count.
    #[allow(clippy::too_many_arguments)]
    fn look(
        &self,
        s: &Sentence,
        his: bool,
        out: &LeftOut,
        area: &str,
        given: &[String],
        domain: &str,
        can: &dyn Fn(&Entity) -> bool,
    ) -> Option<Targets> {
        let named = self.named(s, can);
        let here = !his && s.says_here(&named.spans);
        let all = !his && self.lang.is_some_and(|l| s.says_all(l));
        let spans: Vec<Range<usize>> = named.devices.iter().map(|(at, _)| s.span(at)).collect();
        // "The light and the coffee maker": the kind asked for is said by itself too.
        let kind = s.has_kind_of(domain, &spans);
        let mut devices: Vec<_> = named.devices.to_vec();
        if kind || devices.iter().any(|(_, e)| e.domain() == domain) {
            devices.retain(|(_, e)| e.domain() == domain);
        }
        if named.is_in(given) {
            let there = devices.iter().map(|(_, e)| *e);
            let there: Vec<Entity> = there
                .filter(|e| given.contains(&e.area_id))
                .cloned()
                .collect();
            return Some(if there.is_empty() || kind || all {
                self.of(given, area, domain)
            } else {
                Ok(there)
            });
        }
        let this = given == [self.here];
        if (here && (area.is_empty() || this) && (kind || devices.is_empty()))
            || (this && kind && !devices.is_empty())
        {
            return Some(self.this_room(domain));
        }
        // Where the assistant says it goes is a room like the others.
        let (going, places): (Vec<&Mention>, Vec<&Mention>) =
            named.places.iter().partition(|m| m.going && !his);
        match self.nearest(devices, &places).as_slice() {
            [] => {}
            [one] => return Some(Ok(vec![(*one).clone()])),
            many => {
                return Some(Err(format!(
                    "the user named {}: call again with the ones meant in entity_ids",
                    with_rooms(many)
                )));
            }
        }
        match places.as_slice() {
            [] if going.is_empty() || all => {}
            [] if this => return Some(self.this_room(domain)),
            [] => return Some(Err(self.which(&going))),
            [one] => {
                if !his {
                    if let Some((word, sure)) = s.more_of_a_name(&one.span, &self.own_words()) {
                        if self.akin(given, one, &word) {
                            return Some(self.of(given, area, domain));
                        }
                        if sure {
                            return Some(Err(format!(
                                "the user said more than {:?} (\"{word}\"), and it may be another room: \
                                 nothing was done. Say in area which one it is, or ask; areas: {}",
                                one.name,
                                self.areas()
                            )));
                        }
                    }
                    let also = s.also_elsewhere(&one.span, domain);
                    if also && this {
                        return Some(self.this_room(domain));
                    }
                    if also || here {
                        return Some(Err(self.which(&places)));
                    }
                }
                return Some(self.of(&one.ids, &one.name, domain));
            }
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
        let house = words::is_house(area);
        if !area.is_empty() && given.is_empty() && !house && find(&s.key, &key(area)).is_some() {
            return Some(Err(self.no_such(area, domain)));
        }
        if here {
            return Some(self.this_room(domain));
        }
        let unknown = self.unknown(s);
        let says_house = self.lang.is_some_and(|l| s.says_house(l));
        if all && (says_house || !matches!(unknown, Some(Unknown::Named(_)))) {
            if !given.is_empty() {
                return Some(self.of(given, area, domain));
            }
            let kind = self.lang.is_some_and(|l| s.all_of_a_kind(l));
            match unknown {
                _ if house || says_house => return Some(self.house(domain)),
                None if kind => return Some(self.house(domain)),
                Some(Unknown::Beside(word)) if kind => {
                    return Some(Err(format!(
                        "all of them, or only some (\"{word}\")? Nothing was done. For every room, call again \
                         with area \"whole house\"; for some, with their entity_ids"
                    )));
                }
                _ => {}
            }
        }
        if !out.is_empty() {
            if !given.is_empty() {
                return Some(self.of(given, area, domain));
            }
            if house {
                return Some(self.house(domain));
            }
            if out.rooms.iter().any(|r| r != self.here) {
                return Some(Err(
                    "the user left a room out: of which others? Nothing was done. Call again with area \
                     \"whole house\", or with the room they mean: what they left out is not touched"
                        .into(),
                ));
            }
        }
        self.part_of_a_name(s, area, given, unknown, domain)
    }

    /// "The guest room" for the "Guest bedroom" the model says: the room with the most words of
    /// the sentence in its names. Several with as many: the model's if the sentence has another
    /// word for it ("the parents bedroom"), else this device's own, or it must be asked. Without
    /// a room from the model the words must be a place, and all there is of its name.
    fn part_of_a_name(
        &self,
        s: &Sentence,
        area: &str,
        given: &[String],
        unknown: Option<Unknown>,
        domain: &str,
    ) -> Option<Targets> {
        let counts = |w: &String| !is_room_word(w) && !is_kind(w);
        let shared = |r: &Room| {
            let in_name = |n: &String| {
                let mut n = key(n);
                n.dedup();
                n.iter()
                    .filter(|w| counts(w) && s.key.iter().any(|s| words::alike(s, w)))
                    .count()
            };
            r.names.iter().map(in_name).max().unwrap_or(0)
        };
        let most = self.rooms.iter().map(shared).max().filter(|n| *n > 0)?;
        let best: Vec<&Room> = self.rooms.iter().filter(|r| shared(r) == most).collect();
        let theirs: Vec<String> = best
            .iter()
            .flat_map(|r| &r.names)
            .flat_map(|n| key(n))
            .filter(counts)
            .collect();
        let in_names = |w: &str| theirs.iter().any(|t| words::alike(t, w));
        let more = s.beside(in_names);
        if given.is_empty() {
            let place = matches!(unknown, Some(Unknown::Named(w)) if in_names(&w));
            if !place || more {
                return None;
            }
        } else if !best.iter().any(|r| given.contains(&r.id)) {
            return None;
        } else if best.len() == 1 || more {
            return Some(self.of(given, area, domain));
        }
        if let [one] = best.as_slice() {
            let ids = std::slice::from_ref(&one.id);
            return Some(self.of(ids, one.names.first().map_or("", |n| n), domain));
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
    /// room if the sentence does not say another place. Never one that is not where the sentence
    /// says, or that it leaves out.
    pub fn device(
        &self,
        asked: &str,
        area: &str,
        can: &dyn Fn(&Entity) -> bool,
    ) -> Result<Entity, String> {
        let mut left = candidates(self.exposed, asked);
        if left.is_empty() {
            return resolve_entity(self.exposed, asked).cloned();
        }
        let given = self.called(area);
        let Some(said) = &self.said else {
            if left.len() > 1 {
                keep(&mut left, |e| given.contains(&e.area_id));
                keep(&mut left, can);
            }
            return match left.as_slice() {
                [one] => Ok((*one).clone()),
                many => Err(ambiguous(asked, many)),
            };
        };
        let whole = Sentence::new(&said.text);
        let (s, out) = self
            .left_out(&whole)
            .unwrap_or_else(|_| (whole.split(self.lang).0, LeftOut::default()));
        if left.len() > 1 {
            let mut elsewhere = false;
            let before = said.talk.iter().filter(|_| said.follows);
            let before = before.map(|(his, s)| (*his, Sentence::new(s)));
            for (his, s) in std::iter::once((false, s.clone())).chain(before) {
                let named = self.named(&s, &|_| true);
                let is_named = |e: &Entity| {
                    let mut all = named.devices.iter();
                    all.any(|(_, d)| d.entity_id == e.entity_id)
                };
                // A name that all of them have says nothing of where.
                let several = left.len();
                let known = keep(&mut left, is_named);
                let by_name = known && left.len() < several;
                let places: Vec<&Mention> = named.places.iter().filter(|m| !m.going).collect();
                let here = !his && s.says_here(&named.spans);
                if !places.is_empty() {
                    let there = |e: &Entity| places.iter().any(|m| m.ids.contains(&e.area_id));
                    // One command here and one there: the model says which this is.
                    let two = here
                        || places
                            .iter()
                            .any(|m| s.also_elsewhere(&m.span, left[0].domain()));
                    let ours = left.iter().any(|e| e.area_id == self.here);
                    if two && ours && left.iter().any(|e| there(e)) {
                        if !keep(&mut left, |e| given.contains(&e.area_id)) {
                            return Err(ambiguous(asked, &left));
                        }
                    } else if !keep(&mut left, there) && !by_name {
                        return Err(ambiguous(asked, &left));
                    }
                }
                let all = self.lang.is_some_and(|l| s.says_all(l));
                elsewhere = by_name
                    || !places.is_empty()
                    || (!his
                        && !here
                        && (all || s.unknown(&named.spans, &self.own_words()).is_some()));
                if elsewhere || here {
                    break;
                }
            }
            keep(&mut left, can);
            if !elsewhere && !self.here.is_empty() {
                keep(&mut left, |e| e.area_id == self.here);
            }
        }
        match left.as_slice() {
            [one] => self.fits(one, said, &s, &out).map(|()| (*one).clone()),
            many => Err(ambiguous(asked, many)),
        }
    }

    /// Whether the one device that the model's name or id is for may be what the sentence means.
    fn fits(&self, e: &Entity, said: &Said, s: &Sentence, out: &LeftOut) -> Result<(), String> {
        let named = self.named(s, &|_| true);
        if named
            .devices
            .iter()
            .any(|(_, d)| d.entity_id == e.entity_id)
        {
            return Ok(());
        }
        if out.has(e) {
            return Err(LEFT_OUT.into());
        }
        // A word of its name was said, or nobody can say where it is.
        let own: Vec<String> = [key(&e.full_name()), key(&e.name)].concat();
        let by_word = |s: &Sentence| {
            let mut own = own.iter().filter(|w| !is_kind(w));
            own.any(|w| s.key.iter().any(|s| words::alike(s, w)))
        };
        if e.area_id.is_empty() || acts_anywhere(&e.entity_id) || self.lang.is_none() || by_word(s)
        {
            return Ok(());
        }
        let there = |n: &Named| n.places.iter().any(|m| m.ids.contains(&e.area_id));
        let places: Vec<&Mention> = named.places.iter().filter(|m| !m.going).collect();
        if !places.is_empty() {
            let also = |m: &&Mention| s.also_elsewhere(&m.span, e.domain());
            if there(&named) || s.says_here(&named.spans) || places.iter().any(also) {
                return Ok(());
            }
            return Err(format!(
                "{} ({}) is in {}, and the user said {}: nothing was done. Call again with area and domain, or \
                 with the device they mean",
                e.entity_id,
                e.full_name(),
                e.area,
                listed(places.iter().map(|m| &m.name), " and ")
            ));
        }
        // "The light", and an id of another room that nobody has spoken of.
        let elsewhere = !self.here.is_empty() && e.area_id != self.here;
        let bare = s.has_kind_of(e.domain(), &named.spans)
            && !self.lang.is_some_and(|l| s.says_all(l))
            && self.unknown(s).is_none();
        let ours = self
            .exposed
            .iter()
            .any(|o| o.area_id == self.here && o.domain() == e.domain());
        let spoken_of = || {
            said.talk.iter().any(|(_, before)| {
                let before = Sentence::new(before);
                let all = self.lang.is_some_and(|l| before.says_all(l));
                all || by_word(&before) || there(&self.named(&before, &|_| true))
            })
        };
        if elsewhere && bare && ours && !there(&named) && !spoken_of() {
            return Err(format!(
                "{} is in {}, and the user did not say so: nothing was done. Without a room {} is meant: call \
                 again without entity_id and area, with domain",
                e.entity_id,
                e.area,
                self.here_name()
            ));
        }
        Ok(())
    }

    // ---- what a sentence has

    /// The sentence says a room, or something not known here.
    pub fn says_where(&self) -> bool {
        self.said.as_ref().is_some_and(|said| {
            let s = Sentence::new(&said.text);
            !self.mentions(&s).is_empty() || self.unknown(&s).is_some()
        })
    }

    fn own_words(&self) -> Vec<String> {
        intercom::words(self.name)
    }

    fn unknown(&self, s: &Sentence) -> Option<Unknown> {
        s.unknown(&self.named(s, &|_| true).spans, &self.own_words())
    }

    /// The sentence without what it leaves out, and that. An error: it leaves out something not
    /// known here.
    fn left_out(&self, s: &Sentence) -> Result<(Sentence, LeftOut), String> {
        let (rest, but) = s.split(self.lang);
        let Some(but) = but else {
            return Ok((rest, LeftOut::default()));
        };
        let named = self.named(&but.what, &|_| true);
        let mut out = LeftOut::default();
        let mut strange = false;
        for m in &named.places {
            let more = but.what.more_of_a_name(&m.span, &self.own_words());
            strange |= more.is_some_and(|(_, sure)| sure);
            // "The lamp in the kitchen" is the lamp.
            if !named
                .devices
                .iter()
                .any(|(_, e)| m.ids.contains(&e.area_id))
            {
                out.rooms.extend(m.ids.iter().cloned());
            }
        }
        if but.what.says_here(&named.spans) && !self.here.is_empty() {
            out.rooms.push(self.here.to_string());
        }
        let ids = named.devices.iter().map(|(_, e)| e.entity_id.clone());
        out.devices.extend(ids);
        if out.is_empty() {
            // "But for the lamp", when one is called just so.
            let called = self
                .exposed
                .iter()
                .filter(|e| find(&but.what.key, &key(&e.name)).is_some());
            out.devices.extend(called.map(|e| e.entity_id.clone()));
        }
        if but.sure {
            // "But for the beacon", of the "Lamp beacon"; a word of nothing known here is asked.
            for w in but.what.strangers(&named.spans, &self.own_words()) {
                let called = |e: &&Entity| key(&e.name).iter().any(|n| words::alike(n, w));
                let ids = self.exposed.iter().filter(called);
                let before = out.devices.len();
                out.devices.extend(ids.map(|e| e.entity_id.clone()));
                strange |= out.devices.len() == before;
            }
        }
        if but.sure && (strange || out.is_empty()) {
            return Err(format!(
                "the user left something out that is not known here: nothing was done. Ask what they mean, or \
                 give the entity_ids of the others; areas: {}",
                self.areas()
            ));
        }
        Ok((rest, out))
    }

    /// The devices a sentence names in full and the rooms it names. A device called like a room
    /// or by its kind alone ("Kitchen light", "Lamp") is not named by "the light in the kitchen";
    /// a room inside a device's name is not named by it.
    fn named(&self, s: &Sentence, can: &dyn Fn(&Entity) -> bool) -> Named<'a> {
        let mut places = self.mentions(s);
        let in_rooms: Vec<String> = places
            .iter()
            .flat_map(|m| s.key[m.at.clone()].to_vec())
            .collect();
        let own_word = |w: &&String| !is_kind(w) && !in_rooms.contains(w);
        let mut devices: Vec<(Range<usize>, &'a Entity)> = Vec::new();
        for e in self.exposed {
            let at = [e.full_name(), e.name.clone()].iter().find_map(|name| {
                let words = key(name);
                let mut own = words.iter().filter(own_word).peekable();
                own.peek()?;
                // "The light at night" is not the "Night light".
                if own.all(|w| words::is_daytime(w)) && !s.together(name) {
                    return None;
                }
                find(&s.key, &words)
            });
            devices.extend(at.map(|at| (at, e)));
        }
        let mut spans: Vec<Range<usize>> = places.iter().map(|m| m.span.clone()).collect();
        spans.extend(devices.iter().map(|(at, _)| s.span(at)));
        let all: Vec<Range<usize>> = devices.iter().map(|(at, _)| at.clone()).collect();
        devices.retain(|(at, e)| can(e) && !all.iter().any(|s| within(at, s)));
        places.retain(|m| !devices.iter().any(|(at, _)| within(&m.at, at)));
        Named {
            devices,
            places,
            spans,
        }
    }

    /// Of the devices with one name, the ones in the rooms that were said, else in this one.
    fn nearest(
        &self,
        devices: Vec<(Range<usize>, &'a Entity)>,
        places: &[&Mention],
    ) -> Vec<&'a Entity> {
        let mut out: Vec<&'a Entity> = Vec::new();
        for (at, e) in &devices {
            if out.iter().any(|o| o.entity_id == e.entity_id) {
                continue;
            }
            let same = devices.iter().filter(|(a, _)| a == at).map(|(_, e)| *e);
            let mut same: Vec<&'a Entity> = same.collect();
            if same.len() > 1
                && !keep(&mut same, |e| {
                    places.iter().any(|m| m.ids.contains(&e.area_id))
                })
                && places.is_empty()
                && !self.here.is_empty()
            {
                keep(&mut same, |e| e.area_id == self.here);
            }
            if same.iter().any(|o| o.entity_id == e.entity_id) {
                out.push(e);
            }
        }
        out
    }

    fn mentions(&self, s: &Sentence) -> Vec<Mention> {
        let mut out: Vec<Mention> = Vec::new();
        let mention = |at: Range<usize>, ids: Vec<String>, name: &str, floor| Mention {
            span: s.span(&at),
            going: s.going(s.span(&at).start),
            at,
            ids,
            name: name.to_string(),
            floor,
        };
        let first = |names: &[String]| {
            names
                .iter()
                .filter_map(|n| find(&s.key, &key(n)))
                .max_by_key(|r| r.len())
        };
        for r in self.rooms {
            if let Some(at) = first(&r.names) {
                let name = r.names.first().map_or("", |n| n);
                out.push(mention(at, vec![r.id.clone()], name, false));
            }
            if let Some(at) = first(&r.floor) {
                let name = &r.floor[0];
                match out.iter_mut().find(|m| m.floor && m.name == *name) {
                    Some(m) => m.ids.push(r.id.clone()),
                    None => out.push(mention(at, vec![r.id.clone()], name, true)),
                }
            }
        }
        // "The lounge" for the only "Living room".
        for group in words::synonyms() {
            let is_one = |n: &String| group.contains(&key(n));
            let called = |r: &&Room| r.names.iter().any(is_one);
            let mut rooms = self.rooms.iter().filter(called);
            if let (Some(r), None) = (rooms.next(), rooms.next())
                && !out.iter().any(|m| m.ids.contains(&r.id))
            {
                let at = group.iter().filter_map(|n| find(&s.key, n));
                if let Some(at) = at.max_by_key(|at| at.len())
                    && !out
                        .iter()
                        .any(|m| m.at.start < at.end && at.start < m.at.end)
                {
                    let name = r.names.first().map_or("", |n| n);
                    out.push(mention(at, vec![r.id.clone()], name, false));
                }
            }
        }
        // The longer name; of a room and a floor the room, also when both are said.
        let spans: Vec<(Range<usize>, bool, Vec<String>)> = out
            .iter()
            .map(|m| (m.at.clone(), m.floor, m.ids.clone()))
            .collect();
        out.retain(|m| {
            !spans.iter().any(|(at, floor, ids)| {
                within(&m.at, at)
                    || (m.floor && !floor && (m.at == *at || ids.iter().all(|i| m.ids.contains(i))))
            })
        });
        out
    }

    /// The room the model says has a word like the ones that were said: "Cameretta" for "la camera
    /// dei bambini", "Kids room" for "the kids bedroom".
    fn akin(&self, given: &[String], said: &Mention, more: &str) -> bool {
        let mut words = key(&said.name);
        words.push(more.to_string());
        words.retain(|w| !is_room_word(w));
        let rooms = self.rooms.iter().filter(|r| given.contains(&r.id));
        rooms
            .flat_map(|r| &r.names)
            .flat_map(|n| key(n))
            .any(|n| words.iter().any(|w| words::akin(w, &n)))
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

    fn house(&self, domain: &str) -> Targets {
        let all = self.exposed.iter().filter(|e| e.domain() == domain);
        self.some(all.cloned().collect(), "the house", domain)
    }

    /// Every device of `domain` is in one of these rooms.
    fn only_in(&self, ids: &[String], domain: &str) -> bool {
        let mut all = self.exposed.iter().filter(|e| e.domain() == domain);
        all.all(|e| ids.contains(&e.area_id))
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

    // ---- what the model is told

    fn no_such(&self, area: &str, domain: &str) -> String {
        format!(
            "no exposed {domain} in area {area:?}; areas: {}",
            self.areas()
        )
    }

    /// The sentence has `places` and something else: this room, or another command.
    fn which(&self, places: &[&Mention]) -> String {
        format!(
            "is this command for {} or for {}? Nothing was done: call again with the one meant in area",
            listed(places.iter().map(|m| &m.name), ", "),
            self.here_name()
        )
    }

    fn not_known(&self, what: &str) -> String {
        format!(
            "the user said \"{what}\", which is no room or device known here: nothing was done. Never guess: ask \
             which one they mean. If it is a device by another name, give its entity_id; if it is {}, call \
             again with that room in area; areas: {}",
            self.here_name(),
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

/// "light.desk (Desk lamp, Office)".
fn with_rooms(many: &[&Entity]) -> String {
    let one = |e: &&Entity| {
        let room = if e.area.is_empty() { "" } else { ", " };
        format!("{} ({}{room}{})", e.entity_id, e.full_name(), e.area)
    };
    listed(many.iter().map(one), ", ")
}

/// Several devices are called so.
pub fn ambiguous(asked: &str, many: &[&Entity]) -> String {
    format!(
        "{asked} is ambiguous, these match its name: {}. Call home_control with one of these entity_id",
        with_rooms(many)
    )
}
