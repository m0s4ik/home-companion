// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Which devices a house command is for. The model understands the sentence and gives the room or
//! the device; here only facts are checked, so that a room nobody named is not touched:
//!
//! - with the target the model quotes the user's own words for it (`place_words`), and they must
//!   be in what was heard: this sentence, or the ones it goes on from;
//! - no words, or words that name nothing ("turn on the light", "please", "at eight"): this
//!   device's room is meant, and a target anywhere else is refused;
//! - words that were said: what the model gives is done as it is. It is refused only when they
//!   are the very name of another room or device, or of devices in several rooms;
//! - the whole house: the words say all of it, or the sentence leaves something out.
//!
//! The target is never swapped for another: a call is carried out, or it means this room because
//! nothing was named, or it is refused with what to do instead. All of it comes before the gates,
//! which judge the devices chosen here. Without a sentence (Home Assistant's text chat) there is
//! nothing to check, and the model is taken at its word.

use crate::agent::{candidates, is_time, resolve_entity};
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
        let own = words(&self.text).iter().any(|w| is_kind(w));
        let user = self.talk.iter().position(|(his, _)| !his);
        let last = user.filter(|_| !own).map_or(0, |i| i + 1);
        let last = self.talk[..last].iter().map(|(_, s)| s.as_str());
        self.sentences().chain(last).any(|s| all_in(quote, s))
    }

    /// Checks how often a command is for: `quote` are the user's words for it, as the model gives
    /// them. The error says what to do instead. `known`: the language has its words here.
    pub fn repeats(&self, daily: bool, quote: &str, known: bool) -> Result<(), String> {
        let q = words(quote);
        if q.is_empty() {
            return Err(
                "repeat_words is empty, and repeat is not once: nothing was set. If the user said how often, call \
                 again with their exact words in repeat_words; if they did not, with repeat \"once\""
                    .into(),
            );
        }
        if !self.sentences().any(|s| all_in(&q, s)) {
            return Err(
                "repeat_words are not in what the user said: nothing was set. Copy their exact words for how often; \
                 if they said none, repeat is \"once\" and repeat_words \"\""
                    .into(),
            );
        }
        let any = |list: &str| q.iter().any(|w| is(list, w));
        // "Every day", "once a day"; "every week", "fine settimana".
        let each = any(EACH) || any("volta once einmal keer fine");
        let each_day = each && (any(DAY) || any(NIGHT));
        let some_days = any(WEEKDAYS) || (each && any(WEEK));
        if known && !each_day && !some_days && !any(OFTEN) && !any(WORKING_DAYS) {
            return Err(
                "repeat_words do not say how often: nothing was set. Copy the user's exact words for it (\"every \
                 day\", \"on Mondays\"); if they said none, repeat is \"once\" and repeat_words \"\""
                    .into(),
            );
        }
        if daily && (any(WORKING_DAYS) || (some_days && !each_day)) {
            return Err(
                "the user said some days, not every day: nothing was set. Call again with repeat \"weekdays\" (Monday \
                 to Friday), \"weekend\" (Saturday and Sunday) or \"weekly\" (one day), one call for each"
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

/// What the devices of a domain are called by their kind, in the four languages: that names none of
/// them ("turn on the light"). In these lists "x*" is every word that begins so.
const KINDS: [(&str, &str); 5] = [
    (
        "light",
        "luce luci lampada lampade lampadina lampadine light lights lamp lamps bulb bulbs licht lichter \
         lichten lampe lampen gluhbirne gluhbirnen",
    ),
    (
        "cover",
        "tapparella tapparelle serranda serrande persiana persiane avvolgibile avvolgibili tenda tende \
         blind blinds shutter shutters shade shades curtain curtains rollladen rolladen rollo rollos \
         jalousie jalousien vorhang vorhange rolluik rolluiken gordijn gordijnen",
    ),
    (
        "fan",
        "ventilatore ventilatori fan fans ventilator ventilatoren",
    ),
    (
        "climate",
        "termostato riscaldamento condizionatore condizionatori clima climatizzatore aria condizionata \
         termosifone termosifoni radiatore radiatori thermostat radiator radiators heating ac air \
         conditioner conditioning heizung heizkorper klimaanlage klima verwarming airco",
    ),
    (
        "media_player",
        "tv tele televisione televisore television telly fernseher fernsehen televisie",
    ),
];

/// This room, said as such.
const HERE: &str =
    "qui qua questa questo stanza here this room hier diesem dieser raum zimmer deze kamer";

/// Small words beside the ones before a room's name ([`intercom::SMALL`]): "the lamp on the desk".
const SMALL: &str = "of on from sul sullo sulla sui sulle da dal dalla dei degli delle d negli von vom am an \
     auf beim zum zur van op bij aan";

const ARTICLES: &str = "il lo la i gli le l the der die das den het de";

/// All of it; [`EACH`] too.
const ALL: &str = "tutto tutti tutta tutte casa ovunque dappertutto all everything everywhere whole entire \
     house alle alles uberall haus ganz* gesamt* overal huis hele heel";
const EACH: &str = "ogni tutti tutte every each jede* alle elke elk iedere ieder";
/// Every room, said as a room ("every room", "alle Zimmer").
const ROOMS: &str = "stanze rooms raume kamers";
/// All but some.
const BUT: &str = "tranne eccetto salvo meno esclus* fuorche except but minus apart excluding außer ausser \
     ohne behalve";

/// What there is in a sentence beside the devices and the places: the verb of the command.
const VERBS: &str = "spegn* speng* spent* accend* acceso accesa accesi accese chiud* chius* apri apre aprir* \
     aperta aperte alza* alzi abbass* tir* mett* impost* regol* lasci* fai fa fare puoi puo potresti potete \
     vorrei voglio vuoi turn* switch* put set dim dimmer kill shut close closed open opened lower raise pull \
     make get keep leave can could would will mach mache machen schalte schalten schalt stell stellen dreh \
     drehe drehen schließ* schliess* offne* fahr fahre lass ausmach* anmach* ausschalt* einschalt* kannst \
     konntest wurdest doe doen zet zetten mag kun kan schakel schakelen sluit sluiten draai uitdoen aandoen \
     uitzetten aanzetten dimmen";
/// Its small words, courtesies, and what a time or a value is said with.
const ASIDE: &str = "per favore piacere cortesia gentil* grazie mille prego ehi senti dai alfred mi me ci si \
     un una po pochino proprio little bisschen beetje poco sta pure anche solo ancora se con ora adesso \
     subito poi che e ed fra tra entro verso circa mezz mezza mezzo oretta quarto prima dopo cena pranzo \
     before after dinner lunch vor nach voor na cento percento gradi buonanotte buongiorno please kindly \
     thanks thank you hey hi now just only then and a an one bit sec for with off half past percent degrees \
     bitte danke mal nur kurz jetzt gleich mir du sie es aus ein und fur mit um uhr halb viertel prozent \
     grad ubermorgen fruh spater taglich alsjeblieft alstublieft graag bedankt even alleen eens nu uit u je \
     en om over dicht zu procent graden";
/// The other half of a verb ("pull down the blind"), or a place ("the light down there").
const MOVES: &str = "tir* alza* abbass* mett* turn* pull* put raise* lower* mach* dreh* fahr* lass doe laat \
     haal trek";
const WAYS: &str = "su giu up down hoch runter rauf herunter omhoog omlaag";

const DAY: &str = "giorno giorni sera sere mattin* pomerigg* day days morning* evening* afternoon* tag tage \
     tagen abend* morgen* nachmittag* vormittag* dag dagen avond* ochtend* middag*";
const WEEK: &str = "settiman* week weeks woche wochen weken";
/// "At night" is a time, "the night light" a device.
const NIGHT: &str = "notte notti night* nacht* nachts";
const WEEKDAYS: &str = "luned* marted* mercoled* gioved* venerd* sabat* domenic* monday* tuesday* wednesday* \
     thursday* friday* saturday* sunday* montag* dienstag* mittwoch* donnerstag* freitag* samstag* \
     sonnabend* sonntag* maandag* dinsdag* woensdag* donderdag* vrijdag* zaterdag* zondag* weekend* \
     wochenend*";
const WORKING_DAYS: &str = "ferial* lavorativ* weekday* workday* werktag* wochentag* werkdag* \
     weekdag* doordeweeks";
const OFTEN: &str = "sempre quotidian* giornalment* settimanal* always daily everyday weekly mornings \
     evenings nights immer taglich* wochentlich* altijd dagelijks* wekelijks*";

fn is(list: &str, word: &str) -> bool {
    list.split(' ').any(|w| match w.strip_suffix('*') {
        Some(start) => word.starts_with(start),
        None => w == word,
    })
}

fn is_kind(word: &str) -> bool {
    KINDS.iter().any(|(_, list)| is(list, word))
}

/// The word is what this domain's devices are called.
fn is_kind_of(domain: &str, word: &str) -> bool {
    KINDS.iter().any(|(d, list)| *d == domain && is(list, word))
}

/// Without the verb of the command, its courtesies and its time: "please turn off the light at
/// eight" is "light".
fn bare(quote: &[String]) -> Vec<String> {
    let moves = quote.iter().any(|w| is(MOVES, w));
    let kind = quote.iter().any(|w| is_kind(w));
    let aside = |w: &str| {
        [VERBS, ASIDE, DAY, WEEK, WEEKDAYS].iter().any(|l| is(l, w))
            || (moves && is(WAYS, w))
            || (!kind && is(NIGHT, w))
            || is_time(w)
    };
    quote.iter().filter(|w| !aside(w)).cloned().collect()
}

/// The words say all of them: "all the lights", "the whole house"; not "all day", "alle otto"
/// (Italian: at eight) or "all the lights in this room".
fn says_all(s: &str) -> bool {
    let all = words(s);
    let here = all.iter().any(|w| is(HERE, w));
    all.iter().enumerate().any(|(i, w)| {
        if !is(ALL, w) && !is(EACH, w) {
            return false;
        }
        let small = |w: &&String| !small(w) && !is("altre altri other anderen andere", w);
        let Some(next) = all[i + 1..].iter().find(small) else {
            return is(ALL, w) && !here;
        };
        let what = is_kind(next) || is(ROOMS, next);
        if is(HERE, next) {
            return is(EACH, w);
        }
        !here
            && if ["all", "alle"].contains(&w.as_str()) || !is(ALL, w) {
                what || is("off aus uit", next)
            } else {
                !is(DAY, next) && !is(NIGHT, next)
            }
    })
}

fn small(w: &str) -> bool {
    w != "my" && (intercom::SMALL.contains(&w) || is(SMALL, w))
}

/// The words of a name or of a quote that count: "in the kitchen" is "kitchen". "My room" is not
/// this one, nor is "di là" (Italian: over there).
fn key(s: &str) -> Vec<String> {
    let mut written = s.split(|c: char| !c.is_alphanumeric());
    let there = written.any(|w| w.to_lowercase() == "là");
    let mut all = words(s);
    all.retain(|w| !small(w) || (there && w == "la"));
    all
}

/// Whether a name (not only a kind) is all in the quote.
fn quoted(name: &str, quote: &[String]) -> bool {
    let name = key(name);
    !name.iter().all(|w| is_kind(w)) && name.iter().all(|w| quote.contains(w))
}

/// Without the kind: "the kitchen lights" are of the kitchen.
fn place(key: &[String]) -> String {
    let place = key.iter().map(String::as_str).filter(|w| !is_kind(w));
    place.collect::<Vec<_>>().join(" ")
}

fn is_here(s: &str) -> bool {
    let k = key(s);
    !k.is_empty() && k.iter().all(|w| is(HERE, w)) && !is_house(s)
}

/// The whole house, as a model says it ("whole house", "tutta la casa", "alle Zimmer").
fn is_house(area: &str) -> bool {
    let house = |w: &String| is_kind(w) || [ALL, EACH, ROOMS, HERE].iter().any(|l| is(l, w));
    intercom::everyone(area) || (says_all(area) && key(area).iter().all(house))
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

const NOT_ALL_OF_IT: &str = "area is the whole house, and place_words do not say all of it: nothing was done. If the user \
     said so, call again with their exact words for it (\"all the lights\"); if they named a room or a device, with \
     that one; if they named none, with place_words \"\" and without area and entity_id";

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
                    self.not_homonyms(q, &found)?;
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
        let (mut q, all) = (key(given), says_all(given));
        let rooms = self.called(call.area);
        let mut names = self.rooms.iter().filter(|r| rooms.contains(&r.id));
        let mut ids = call.ids.iter().flat_map(|id| candidates(self.exposed, id));
        let its_name = names.any(|r| r.names.iter().any(|n| quoted(n, &q)))
            || ids.any(|e| quoted(&e.name, &q));
        let nothing = |w: &String| [HERE, ALL, EACH].iter().any(|l| is(l, w)) || is_kind(w);
        if !all && !its_name && bare(&q).iter().all(nothing) && self.called(given).is_empty() {
            q.retain(|w| is_kind(w) || is(HERE, w));
            return Ok(Quote::Nothing(q));
        }
        if all {
            // Also small words ("all'ingresso").
            q.extend(
                words(given)
                    .into_iter()
                    .filter(|w| w == "all" || w == "alle"),
            );
        }
        // The kind may be the model's own: "and in the bathroom?" is of the light.
        let place: Vec<String> = q.iter().filter(|w| !is_kind(w)).cloned().collect();
        if !said.has(if place.is_empty() { &q } else { &place }) {
            return Err(NOT_SAID.into());
        }
        // The whole of a command does not say what in it is the place, unless the name is there.
        let text = key(&said.text);
        let whole = !said.follows && text.len() > 1 && text.iter().all(|w| q.contains(w));
        if whole && !its_name && !(all && is_house(call.area)) {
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
        let text = key(&said.text);
        let other = |r: &&Room| r.id != self.here && r.names.iter().any(|n| quoted(n, &text));
        if area.is_empty()
            && *quote == Quote::Missing
            && let Some(name) = self.rooms.iter().find(other).and_then(|r| r.names.first())
        {
            return Err(format!(
                "place_words is missing, and the user said {name}: nothing was done. If this command is for it, call \
                 again with it in area and the user's exact words for it in place_words; if they named no room or \
                 device for this command, with place_words \"\""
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
        if house && !self.all_said(said, quote, call) {
            return Err(NOT_ALL_OF_IT.into());
        }
        let named = house
            || match quote {
                Quote::Named(_) => true,
                Quote::Missing => {
                    self.here.is_empty()
                        || self.is_in(said, area, &rooms)
                        || self.only(said, quote, call.domain, there)
                }
                Quote::Nothing(_) => self.only(said, quote, call.domain, there),
            };
        if !named {
            return Err(self.not_named(quote, area));
        }
        self.all(call, there)
    }

    /// The whole house was said: all of the kind, and no room; or all but some.
    fn all_said(&self, said: &Said, quote: &Quote, call: &Call) -> bool {
        let but = |s: &str| words(s).iter().any(|w| is(BUT, w));
        if !call.except.is_empty() && said.sentences().any(but) {
            return true;
        }
        let (Quote::Named(q), Some(given)) = (quote, &call.words) else {
            return false;
        };
        let mut rooms = self.rooms.iter().flat_map(|r| &r.names);
        says_all(given)
            && !rooms.any(|n| !is_house(n) && quoted(n, q))
            && (!q.iter().any(|w| is_kind(w)) || q.iter().any(|w| is_kind_of(call.domain, w)))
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
                Quote::Named(q) => bare(q).iter().all(|w| is(HERE, w) || in_name(w)),
            };
            if no_more {
                keep(&mut left, |e| self.is_here(e));
            }
        }
        let e = match left.as_slice() {
            [one] => *one,
            [] => return resolve_entity(self.exposed, asked).cloned(),
            many => return Err(self.which(many)),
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
                        || self.only(said, quote, e.domain(), same)
                }
                Quote::Nothing(q) => {
                    self.only(said, quote, e.domain(), same)
                        || (*q == key(&e.name)
                            && !self.has_such_here(q)
                            && self.homonyms(q, e.domain()).is_empty())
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

    /// "The blind" may be the blinds of another room when there are no others in the house. The
    /// only heating or TV needs no word at all ("set it to 21 degrees"), unless "here" was said,
    /// or the sentence is for another kind.
    fn only(
        &self,
        said: &Said,
        quote: &Quote,
        domain: &str,
        found: impl Fn(&Entity) -> bool,
    ) -> bool {
        let text = words(&said.text);
        let quoted = match quote {
            Quote::Nothing(q) => q,
            _ => &text,
        };
        let own = |w: &String| is_kind_of(domain, w);
        let free = !["light", "cover"].contains(&domain)
            && !quoted.iter().any(|w| is_kind(w) || is(HERE, w))
            && (text.iter().any(own) || !text.iter().any(|w| is_kind(w)));
        let mut all = self.exposed.iter().filter(|e| e.domain() == domain);
        (free || quoted.iter().any(own)) && all.all(found)
    }

    /// The devices of a domain these words are the very name of, when they are in several rooms.
    fn homonyms(&self, q: &[String], domain: &str) -> Vec<&Entity> {
        let named = |q: &[String]| {
            let kind = self.exposed.iter().filter(|e| e.domain() == domain);
            let same = |e: &&Entity| {
                let k = key(&e.name);
                k == q || (!place(q).is_empty() && place(&k) == place(q))
            };
            let mut same: Vec<&Entity> = kind.filter(same).collect();
            keep(&mut same, |e| key(&e.name) == q);
            same
        };
        let mut same = named(q);
        if same.is_empty() {
            same = named(&bare(q));
        }
        if same.iter().all(|e| e.area_id == same[0].area_id) {
            same.clear();
        }
        same
    }

    /// The words are the name of devices in several rooms, and do not say which: only the one
    /// of this room may be meant.
    fn not_homonyms(&self, q: &[String], found: &[Entity]) -> Result<(), String> {
        let many = found
            .first()
            .map_or(vec![], |e| self.homonyms(q, e.domain()));
        let room = !self.called(&place(q)).is_empty();
        if many.is_empty() || room || found.iter().all(|e| self.is_here(e)) {
            return Ok(());
        }
        Err(self.which(&many))
    }

    fn which(&self, many: &[&Entity]) -> String {
        let here: Vec<&&Entity> = many.iter().filter(|e| self.is_here(e)).collect();
        let next = match here.as_slice() {
            [e] => format!("Without a room, this device's is meant: {}", e.entity_id),
            _ => "Ask the user which one".into(),
        };
        let many: Vec<String> = many.iter().map(|e| listed(e)).collect();
        format!(
            "ambiguous, these match the name: {}. Nothing was done. {next}. If the user did say which, call again with \
             its entity_id and, in place_words, their words for the room too",
            many.join(", ")
        )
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
        let name = self.is_said(said, &e.name) || self.is_said(said, asked);
        (name && self.homonyms(&key(&e.name), e.domain()).is_empty())
            || self.is_in(said, &e.area, std::slice::from_ref(&e.area_id))
    }

    fn is_said(&self, said: &Said, name: &str) -> bool {
        let k = key(name);
        !k.iter().all(|w| is_kind(w)) && said.has(&k)
    }

    /// When the words are the very name of a room or of a device, the target is it, or in it.
    fn agree(&self, q: &[String], given: &[String], found: &[Entity]) -> Result<(), String> {
        let mut rooms = self.called(&place(q));
        if rooms.is_empty() {
            rooms = self.called(&place(&bare(q)));
        }
        let called = self.exposed.iter().filter(|e| is_called(e, given));
        let devices: Vec<&Entity> = called.collect();
        let of_room = |e: &Entity| {
            rooms.contains(&e.area_id)
                || e.area_id.is_empty()
                || e.reach.iter().any(|r| rooms.contains(r))
        };
        // "Küchenlicht" is of the kitchen, and may be all of its lights.
        let quote = q.concat();
        let part = |n: &String| quote.contains(&key(n).concat());
        let in_word = |e: &Entity| {
            let mut room = self.rooms.iter().filter(|r| r.id == e.area_id);
            room.any(|r| r.names.iter().any(part))
        };
        let of_device = |e: &Entity| {
            devices.iter().any(|d| {
                let room = !d.area_id.is_empty() && d.area_id == e.area_id;
                (room && (d.domain() != e.domain() || in_word(e)))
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

    /// There is something here that these words may be for: "the lamp" is of this room.
    fn has_such_here(&self, q: &[String]) -> bool {
        let mut here = self.exposed.iter().filter(|e| self.is_here(e));
        here.any(|e| key(&e.name) == q || q.iter().any(|w| is_kind_of(e.domain(), w)))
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
