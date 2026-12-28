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
//! - words that were said, and no target given with them: the one device of the kind they are the
//!   whole name of, or the room; anything less sure is refused, with the devices they may be.
//!
//! The target is never swapped for another: a call is carried out, or it means this room because
//! nothing was named, or it is refused with what to do instead. All of it comes before the gates,
//! which judge the devices chosen here. Without a sentence (Home Assistant's text chat) there is
//! nothing to check, and the model is taken at its word; the name of one device in `place_words` is
//! then as good as its `entity_id`.

use std::ops::Range;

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
        self.find(quote).is_some()
    }

    /// The first sentence that has them.
    fn find(&self, quote: &[String]) -> Option<&str> {
        let own = words(&self.text).iter().any(|w| is_kind(w));
        let user = self.talk.iter().position(|(his, _)| !his);
        let last = user.filter(|_| !own).map_or(0, |i| i + 1);
        let last = self.talk[..last].iter().map(|(_, s)| s.as_str());
        self.sentences().chain(last).find(|s| all_in(quote, s))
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
        let all = |(i, w): (usize, &String)| is(EACH, w) && (w != "alle" || all_days(&q[i + 1..]));
        let each = q.iter().enumerate().any(all) || any("volta once einmal keer fine");
        let each_day = each && (any(DAY) || any(NIGHT));
        let each_week = each && any(WEEK);
        let named = any(WEEKDAYS) || (any("fine") && any(WEEK));
        if known && !each_day && !each_week && !named && !any(OFTEN) && !any(WORKING_DAYS) {
            return Err(
                "repeat_words do not say how often: nothing was set. Copy the user's exact words for it (\"every \
                 day\", \"on Mondays\"); if they said none, repeat is \"once\" and repeat_words \"\""
                    .into(),
            );
        }
        // "Every morning from Monday to Friday" is some days, "every day, also on Sunday" all.
        let some_days = match named {
            true => !whole_week(&q) && !(each_day && any(ALSO)),
            false => each_week && !each_day,
        };
        if daily && (any(WORKING_DAYS) || some_days) {
            return Err(
                "the user said some days, not every day: nothing was set. Call again with repeat \"weekdays\" (Monday \
                 to Friday), \"weekend\" (Saturday and Sunday) or \"weekly\" (one day), one call for each"
                    .into(),
            );
        }
        Ok(())
    }
}

/// What comes after "alle" makes it "every": "alle Tage", "alle dagen", and not the Italian "alle
/// otto di sera" (at eight in the evening).
fn all_days(next: &[String]) -> bool {
    let next = next.first();
    next.is_some_and(|w| [DAY, WEEK, NIGHT, WEEKDAYS].iter().any(|l| is(l, w)))
}

/// From one day of the week round to the one before it: "dal lunedì alla domenica", "Sunday
/// through Saturday"; not "Monday and Sunday".
fn whole_week(quote: &[String]) -> bool {
    let day = |w: &String| WEEKDAYS.split(' ').take(4 * 7).position(|d| is(d, w));
    let days = quote.iter().enumerate();
    let days: Vec<_> = days.filter_map(|(i, w)| Some((i, day(w)? % 7))).collect();
    days.windows(2).any(|two| {
        let ((i, from), (j, to)) = (two[0], two[1]);
        let between = &quote[i + 1..j];
        (to + 1) % 7 == from
            && between.iter().any(|w| is(TO, w))
            && between.iter().all(|w| is(TO, w) || is(UP_TO, w))
    })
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

/// What the user's words are the whole name of.
#[derive(Debug, Clone, Copy)]
enum Means<'a> {
    Device(&'a Entity),
    Room(&'a Room),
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

/// Whatever gives light, and no lamp in particular.
const LIGHT: &str = "luce luci light lights licht lichter lichten";

/// This room, said as such.
const HERE: &str =
    "qui qua questa questo stanza here this room hier diesem dieser raum zimmer deze kamer";

/// Small words beside the ones before a room's name ([`intercom::SMALL`]): "the lamp on the desk".
const SMALL: &str = "of on from sul sullo sulla sui sulle da dal dalla dei degli delle d negli von vom am an \
     auf beim zum zur van op bij aan";

const ARTICLES: &str = "il lo la i gli le l the der die das den het de";

/// The whole house, and not a room.
const HOUSE: &str = "casa house home haus wohnung huis woning";

/// All of it; [`EACH`] too.
const ALL: &str = "tutto tutti tutta tutte casa ovunque dappertutto all everything everywhere whole entire \
     house alle alles uberall haus ganz* gesamt* overal huis hele heel";
const EACH: &str = "ogni tutti tutte every each jede* alle elke elk iedere ieder";
/// The ones of [`ALL`] that go with one thing: "the whole house", but "the whole blind" is one, and
/// "das Licht ganz aus" is no more than off.
const WHOLE: &str = "tutto tutta whole entire ganz* gesamt* hele heel";
/// One device of a kind; what is one for the whole house (the heating) is not here.
const ONE: &str = "luce lampada lampadina light lamp bulb licht lampe gluhbirne tapparella serranda persiana \
     avvolgibile tenda blind shutter shade curtain rollladen rolladen rollo jalousie vorhang rolluik gordijn \
     ventilatore fan ventilator termostato condizionatore climatizzatore termosifone radiatore thermostat \
     radiator conditioner tv tele televisione televisore television telly fernseher televisie";
/// How far, after "ganz", "heel", "tutta": "ganz runter", "heel zacht", "tutta giù".
const HOW: &str = "aus an ein hell dunkel runter hoch rauf herunter hinunter zu auf leise langsam uit aan open \
     dicht zacht fel donker helder omhoog omlaag su giu aperta chiusa accesa spenta bassa alta";
/// Every room, said as a room ("every room", "alle Zimmer").
const ROOMS: &str = "stanze rooms raume kamers";
/// All but some.
const BUT: &str = "tranne eccetto salvo meno esclus* fuorche except but minus apart excluding außer ausser \
     ohne behalve";

/// Another command, or why this one, begins here ("and close the blind", "because I go to bed").
const AND: &str = "e ed and und en poi then dann dan";
const SINCE: &str = "che perche quando mentre prima dopo because when while before after weil wenn bevor \
     nachdem omdat als wanneer voordat nadat";
/// But "the lights that are in the kitchen", and "leave the kitchen on", are still of the command.
const ARE: &str = "sono ci c stanno are";
const LEAVE: &str = "lasci* leave keep lass laat";
const NOT: &str = "no non not nicht nein niet nee";
/// Before a room's name: "in the kitchen", "di Marco".
const IN: &str = "in nel nello nella nei nelle nell del dello della dei delle dell di da dal dalla sul sulla im \
     vom von of on auf op van";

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
/// "At night" is a time, "the night light" and "das Nachtlicht" are devices.
const NIGHT: &str = "notte notti night nights nacht nachts";
/// Every seven from Monday to Sunday ([`whole_week`] counts on it), then the others.
const WEEKDAYS: &str = "luned* marted* mercoled* gioved* venerd* sabat* domenic* monday* tuesday* wednesday* \
     thursday* friday* saturday* sunday* montag* dienstag* mittwoch* donnerstag* freitag* samstag* \
     sonntag* maandag* dinsdag* woensdag* donderdag* vrijdag* zaterdag* zondag* weekend* wochenend* \
     sonnabend*";
/// From a day to another ("t/m" in Dutch), and what goes with it ("tot en met", "bis zum").
const TO: &str = "a al alla fino to till until through thru bis tot t";
const UP_TO: &str = "en met m zum";
/// Of a day that every day has too: "every day, weekends included".
const ALSO: &str = "anche pure compres* inclus* also too even included including auch sogar inklusive \
     einschließlich ook zelfs inbegrepen";
const WORKING_DAYS: &str = "ferial* lavorativ* weekday* workday* werktag* wochentag* werkdag* \
     weekdag* doordeweeks*";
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
    let how = |i: usize| i > 0 && is(HOW, &quote[i]) && is("ganz heel tutto tutta", &quote[i - 1]);
    let left = quote.iter().enumerate();
    let left = left.filter(|(i, w)| !aside(w) && !how(*i));
    left.map(|(_, w)| w.clone()).collect()
}

/// The words say all of them: "all the lights", "the whole house"; not "all day", "alle otto"
/// (Italian: at eight) or "all the lights in this room".
fn says_all(s: &str) -> bool {
    let all = words(s);
    all_of_them(&all, says_here(&all))
}

/// [`says_all`]; `here`: this room was said too.
fn all_of_them(all: &[String], here: bool) -> bool {
    all.iter().enumerate().any(|(i, w)| {
        if (!is(ALL, w) && !is(EACH, w)) || no_more_than_one(all, i) {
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

/// What is all of them is of this domain, or of no kind: neither "all the blinds", nor "all"
/// quoted from it, is for the lights.
fn of_kind(quote: &[String], clause: &[String], domain: &str) -> bool {
    let of_all = |(i, w): (usize, &String)| {
        let next = clause[i + 1..].iter().find(|w| !small(w));
        (is(ALL, w) || is(EACH, w))
            && quote.contains(w)
            && next.is_none_or(|n| !is_kind(n) || is_kind_of(domain, n))
    };
    match quote.iter().any(|w| is_kind(w)) {
        true => quote.iter().any(|w| is_kind_of(domain, w)),
        false => clause.iter().enumerate().any(of_all),
    }
}

/// "All" that is not all of them: "del tutto", "first of all", "ganz aus", "the whole blind",
/// "la tapparella tutta giù".
fn no_more_than_one(all: &[String], i: usize) -> bool {
    let w = all[i].as_str();
    let before = |n: usize| i.checked_sub(n).map_or("", |i| all[i].as_str());
    match (before(2), before(1), w) {
        (_, "del", "tutto") | ("prima", "di", "tutto") => return true,
        ("first", "of", "all") | (_, "after" | "at", "all") => return true,
        _ => {}
    }
    if !is(WHOLE, w) {
        return false;
    }
    let next = all[i + 1..].iter().find(|w| !small(w) && !is(WAYS, w));
    if next.is_some_and(|n| is(HOUSE, n)) {
        return false;
    }
    let mut back = all[..i].iter().rev().take_while(|w| !is(AND, w));
    ["ganz", "heel"].contains(&w) || next.is_some_and(|n| is(ONE, n)) || back.any(|w| is(ONE, w))
}

/// This room is said as such; not "every room", "this house" or "this evening".
fn says_here(all: &[String]) -> bool {
    all.iter().enumerate().any(|(i, w)| {
        let before = all[..i].iter().rev().find(|w| !small(w));
        let next = all.get(i + 1).map_or("", String::as_str);
        let this = is("questa questo this diesem dieser deze", w);
        let other = [HOUSE, DAY, NIGHT, WEEK, WEEKDAYS, "volta time"];
        is(HERE, w)
            && !before.is_some_and(|b| is(EACH, b))
            && !(this && other.iter().any(|l| is(l, next)))
    })
}

/// A sentence in its commands and its reasons; whether each begins after a comma.
fn clauses(sentence: &str) -> Vec<(bool, Vec<String>)> {
    let mut found = Vec::new();
    for piece in sentence.split([',', '.', ';', ':', '!', '?']) {
        let w = words(piece);
        let begins = |i: usize| {
            let rest = &w[i + 1..];
            let mut verbs = rest.iter().take_while(|w| !is(AND, w));
            let verb = verbs.find(|w| is(VERBS, w));
            (is(AND, &w[i]) && verb.is_some_and(|v| !is(LEAVE, v)))
                || (is(SINCE, &w[i]) && !rest.first().is_some_and(|n| is(ARE, n)))
        };
        let mut from = 0;
        for i in 1..=w.len() {
            if i == w.len() || begins(i) {
                found.push((from == 0, w[from..i].to_vec()));
                from = i;
            }
        }
    }
    found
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
    if let Some(i) = all.windows(3).position(|w| w == ["first", "of", "all"]) {
        all.drain(i..i + 3);
    }
    all.retain(|w| !small(w) || (there && w == "la"));
    all
}

/// Whether a name (not only a kind) is all in the quote.
fn quoted(name: &str, quote: &[String]) -> bool {
    let name = key(name);
    !name.iter().all(|w| is_kind(w)) && name.iter().all(|w| quote.contains(w))
}

/// Something is left out in the sentence, or what begins at `at` is not wanted: "all but the
/// kitchen", "not the desk lamp".
fn leaves_out(text: &[String], at: usize) -> bool {
    let before = text[..at].iter().rev().find(|w| !small(w));
    text.iter().any(|w| is(BUT, w)) || before.is_some_and(|w| is(NOT, w))
}

/// Neither the quote nor the sentence is for another kind: "the kitchen blind" is not its lights.
fn of_this_kind(said: &Said, q: &[String], domain: &str) -> bool {
    let text = said.find(q).map(words).unwrap_or_default();
    let mut kinds = text.iter().filter(|w| is_kind(w)).peekable();
    q.iter().all(|w| !is_kind(w) || is_kind_of(domain, w))
        && (kinds.peek().is_none() || kinds.any(|w| is_kind_of(domain, w)))
}

/// The words are together in what was said, whatever the small ones between them, and are not what
/// to leave out. The kind may be the model's own, when the sentence has none.
fn in_one_piece(said: &Said, q: &[String]) -> bool {
    let place: Vec<String> = q.iter().filter(|w| !is_kind(w)).cloned().collect();
    let Some(sentence) = said.find(q).or_else(|| said.find(&place)) else {
        return false;
    };
    let text = words(sentence);
    let own = text.iter().any(|w| is_kind(w));
    let quote = if own { q } else { &place };
    let big = text.iter().enumerate().filter(|(_, w)| !small(w));
    let big: Vec<(usize, &String)> = big.collect();
    let mut at = big.windows(quote.len().max(1));
    at.any(|t| t.iter().map(|(_, w)| *w).eq(quote) && !leaves_out(&text, t[0].0))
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

/// The whole house is given, and the command has a room in it.
fn not_the_house(place: &str) -> String {
    format!(
        "this call is for the whole house, and the user said {place} in the same command: nothing was done. If they \
         meant only that, call again with that room in area and their exact words for it in place_words (this \
         device's room: place_words \"\", without area and entity_id); if they want it left out, put it in except; \
         if you are not sure, ask"
    )
}

const LEFT_OUT: &str =
    "everything there is in except: nothing was done. Go on with the others, if any";

impl Aim<'_> {
    /// The devices a command is for; `can`: the ones that take its service.
    pub fn targets(&self, call: &Call, can: &dyn Fn(&Entity) -> bool) -> Targets {
        let found = match &self.said {
            None => self.at_its_word(call)?,
            Some(said) => {
                let quote = self.quote(said, call)?;
                let named = self.only_quoted(said, &quote, call, can)?;
                let call = named.as_ref().unwrap_or(call);
                let quote = named
                    .as_ref()
                    .map_or(Ok(quote), |call| self.quote(said, call))?;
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
                    if !call.ids.is_empty() && says_all(given) {
                        self.all_in_its_rooms(said, q, call, &found)?;
                    }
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
            let given = call.words.as_deref().unwrap_or("");
            let q = key(given);
            let named = self.fully_named(&q, given, call.domain);
            let sure = !says_all(given) && call.except.is_empty();
            return match named.as_slice() {
                [Means::Device(e)] if sure => Ok(vec![(*e).clone()]),
                _ => Err(format!(
                    "entity_id, entity_ids or area: which devices? Nothing was done. Call again with one device's \
                     name in entity_id, or a room in area (and domain){}",
                    self.close_to(&q, call.domain)
                )),
            };
        }
        let area = call.area.to_lowercase();
        self.all(call, |e| e.area.trim().to_lowercase() == area)
    }

    /// The call with its target, when the model gave only the user's words for it. Those are the
    /// whole name of one device, or of a room, or an error says what they may be; None: nothing
    /// was named, or the call has a target.
    fn only_quoted<'s>(
        &'s self,
        said: &Said,
        quote: &Quote,
        call: &Call<'s>,
        can: &dyn Fn(&Entity) -> bool,
    ) -> Result<Option<Call<'s>>, String> {
        if !call.ids.is_empty() || !call.area.is_empty() || !call.except.is_empty() {
            return Ok(None);
        }
        let given = call.words.as_deref().unwrap_or("");
        let to = |e: &Entity, words: &str| Call {
            ids: vec![e.entity_id.clone()],
            words: Some(words.to_string()),
            area: "",
            domain: call.domain,
            except: vec![],
        };
        let Quote::Named(q) = quote else {
            // "The blind", of "lower the test blind": the rest of the name is in the sentence.
            let (all, sure) = self.in_full(said, quote, call.domain);
            let mut left: Vec<&Entity> = all.iter().map(|(e, _)| *e).collect();
            keep(&mut left, can);
            keep(&mut left, |e| self.is_here(e));
            return match left.as_slice() {
                [] => Ok(None),
                [e] if sure => Ok(Some(to(e, &all[0].1))),
                many if sure => Err(self.which(many)),
                left if left.iter().any(|e| self.is_here(e)) => Ok(None),
                left => Err(self.said_and_not_given(left)),
            };
        };
        if says_all(given) || !in_one_piece(said, q) {
            return Ok(None);
        }
        let named = self.fully_named(q, given, call.domain);
        let mut devices: Vec<&Entity> = Vec::new();
        let mut rooms: Vec<&Room> = Vec::new();
        for n in &named {
            match n {
                Means::Device(e) => devices.push(e),
                Means::Room(r) => rooms.push(r),
            }
        }
        match (devices.as_slice(), rooms.as_slice()) {
            ([], [room])
                if of_this_kind(said, q, call.domain)
                    && self.all_so_called(room, q, call.domain) =>
            {
                Ok(room.names.first().map(|name| Call {
                    area: name,
                    words: call.words.clone(),
                    ids: vec![],
                    domain: call.domain,
                    except: vec![],
                }))
            }
            ([], _) => Ok(None),
            (_, []) => match self.closest(quote, call, devices, can).as_slice() {
                [e] => Ok(Some(to(e, given))),
                many => Err(self.which(many)),
            },
            _ => Err(format!(
                "place_words may be the room {} or a device: nothing was done. Call again with the room in area, or \
                 with the device in entity_id: {}",
                rooms[0].names.first().map_or("", String::as_str),
                devices
                    .iter()
                    .map(|e| listed(e))
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }

    /// "The lamp in the study" may be the one there that is called a lamp, not all its lights.
    fn all_so_called(&self, room: &Room, q: &[String], domain: &str) -> bool {
        let there = |e: &&Entity| e.domain() == domain && e.area_id == room.id;
        let there: Vec<&Entity> = self.exposed.iter().filter(there).collect();
        let mut kinds = q.iter().filter(|w| is_kind(w) && !is(LIGHT, w));
        kinds.all(|w| {
            let called = there.iter().filter(|e| key(&e.name).contains(w)).count();
            called == 0 || called == there.len()
        })
    }

    /// What of a kind these words are the whole name of, with no word left over: its devices, and
    /// the room. The very name of a device ("la luce cucina") is not the room's.
    fn fully_named(&self, q: &[String], given: &str, domain: &str) -> Vec<Means<'_>> {
        let given = words(given);
        let is_it = |e: &&Entity| {
            let mut room = self.rooms.iter().filter(|r| r.id == e.area_id);
            let names = room.next().into_iter().flat_map(|r| &r.names);
            let names = names.chain([&e.area, &e.device]);
            let own: Vec<String> = names.chain([&e.name]).flat_map(|n| key(n)).collect();
            quoted(&e.name, q) && bare(q).iter().all(|w| own.contains(w))
        };
        let kind = self.exposed.iter().filter(|e| e.domain() == domain);
        let devices: Vec<&Entity> = kind.filter(is_it).collect();
        let exactly = |e: &&&Entity| words(&e.name).len() > 1 && is_called(e, &given);
        let exact: Vec<&Entity> = devices.iter().filter(exactly).copied().collect();
        if !exact.is_empty() {
            return exact.into_iter().map(Means::Device).collect();
        }
        let ids = self.called(&place(&bare(q)));
        let there = self.rooms.iter().filter(|r| ids.contains(&r.id));
        // The only one of its kind in there is the same either way.
        let all_there = |r: &Room| {
            let mut kind = self.exposed.iter().filter(|e| e.domain() == domain);
            kind.all(|e| e.area_id != r.id || devices.iter().any(|d| d.entity_id == e.entity_id))
        };
        let there = there.filter(|r| devices.is_empty() || !all_there(r));
        let rooms = there.map(Means::Room);
        rooms
            .chain(devices.iter().copied().map(Means::Device))
            .collect()
    }

    /// The devices of a kind whose whole name (more than a word) is in what was just said, and the
    /// name; whether the quote, cut short, can only be for them: its kind is said nowhere else, and
    /// they are not what to leave out. A comma may be the transcription's own ("la luce, prova."),
    /// but not in "la luce, Marco dorme", and it is never sure.
    fn in_full(&self, said: &Said, quote: &Quote, domain: &str) -> (Vec<(&Entity, String)>, bool) {
        let pieces = said.text.split([',', '.', ';', ':', '!', '?']).map(words);
        let pieces = pieces.enumerate();
        let text: Vec<(usize, String)> = pieces
            .flat_map(|(i, p)| p.into_iter().map(move |w| (i, w)))
            .collect();
        let whole = |at: &Range<usize>| text[at.start].0 == text[at.end - 1].0;
        let apart = |at: &Range<usize>| {
            let (first, last) = (text[at.start].0, text[at.end - 1].0);
            first != last && text.get(at.end).is_none_or(|(i, _)| *i != last)
        };
        let mut found: Vec<(&Entity, String, Range<usize>)> = Vec::new();
        for e in self.exposed.iter().filter(|e| e.domain() == domain) {
            for name in [e.name.clone(), e.full_name()] {
                let w = words(&name);
                if w.len() < 2 || key(&name).iter().all(|w| is_kind(w)) {
                    continue;
                }
                let same = |t: &[(usize, String)]| t.iter().map(|(_, w)| w).eq(&w);
                let at = text.windows(w.len()).position(same);
                let at = at.map(|i| i..i + w.len());
                let at = at.filter(|at| whole(at) || apart(at));
                found.extend(at.map(|at| (e, name, at)));
            }
        }
        // "Luce tavolo", of "luce tavolo grande", is not what was said.
        let longest = found.iter().map(|(_, _, at)| at.len()).max().unwrap_or(0);
        found.retain(|(_, _, at)| at.len() == longest);
        found.dedup_by(|a, b| a.0.entity_id == b.0.entity_id);
        let sure = match (quote, found.as_slice()) {
            (Quote::Nothing(q), [(_, name, at), rest @ ..]) => {
                let kinds = text.iter().enumerate();
                let mut kinds = kinds.filter(|(_, (_, w))| is_kind_of(domain, w));
                let name = words(name);
                whole(at)
                    && rest.iter().all(|(_, _, other)| other == at)
                    && !q.is_empty()
                    && q.iter().all(|w| name.contains(w))
                    && kinds.all(|(i, _)| at.contains(&i))
                    && !leaves_out(
                        &text.iter().map(|(_, w)| w.clone()).collect::<Vec<_>>(),
                        at.start,
                    )
            }
            _ => false,
        };
        (found.into_iter().map(|(e, n, _)| (e, n)).collect(), sure)
    }

    /// The user said a device's name, and the model neither quotes nor gives it.
    fn said_and_not_given(&self, named: &[&Entity]) -> String {
        let named: Vec<String> = named.iter().map(|e| listed(e)).collect();
        format!(
            "the user said the name of {}, and there is no entity_id: nothing was done. If this command is for it, \
             call again with it in entity_id and its whole name in place_words; if it is for this device's room, \
             with that room in area and place_words \"\"",
            named.join(", ")
        )
    }

    /// The devices that some of these words may be for, to go on from an error.
    fn close_to(&self, q: &[String], domain: &str) -> String {
        let some = |e: &&Entity| {
            let name = key(&e.full_name());
            e.domain() == domain && name.iter().any(|w| !is_kind(w) && q.contains(w))
        };
        let whole = |e: &&Entity| quoted(&e.name, q);
        let mut close: Vec<&Entity> = self
            .exposed
            .iter()
            .filter(|e| some(e) || whole(e))
            .collect();
        close.truncate(8);
        if close.is_empty() {
            return String::new();
        }
        let close: Vec<String> = close.iter().map(|e| listed(e)).collect();
        format!(
            ". Devices with such a name, for entity_id: {}",
            close.join(", ")
        )
    }

    fn quote(&self, said: &Said, call: &Call) -> Result<Quote, String> {
        let Some(given) = &call.words else {
            return Ok(Quote::Missing);
        };
        let mut q = key(given);
        // "Tutto", of "del tutto" or of "tutto il giorno", is not all of them.
        let all =
            says_all(given) && (!said.has(&q) || all_of_them(&self.quoted_clause(said, &q), false));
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
            let all = call.words.as_deref().is_some_and(says_all) || !call.except.is_empty();
            let house = match all {
                true => " (\"whole house\" for all of them)",
                false => "",
            };
            return Err(format!(
                "place_words name something, and there is no area or entity_id for it: nothing was done. Call \
                 again with the room in area{house} or the device in entity_id; if it \
                 is this device's room, with place_words \"\"; if there is no such room or device here, ask the \
                 user which one they mean{}. Areas: {}",
                match quote {
                    Quote::Named(q) => self.close_to(q, call.domain),
                    _ => String::new(),
                },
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
        if house {
            self.all_said(said, quote, call)?;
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

    /// The whole house was said: all of the kind, and no room; or all but some. The words around
    /// the quote count too: "all the lights" of "turn on all the lights in here" is this room.
    fn all_said(&self, said: &Said, quote: &Quote, call: &Call) -> Result<(), String> {
        let but = |w: &String| is(BUT, w);
        let except = said.sentences().find(|s| words(s).iter().any(but));
        let except = except.filter(|_| !call.except.is_empty());
        if let Some(sentence) = except {
            let in_it = |c: &[String]| c.iter().any(but);
            self.no_room(&self.clause(sentence, &in_it), call)?;
        }
        let Quote::Named(q) = quote else {
            return except.map(|_| ()).ok_or(NOT_ALL_OF_IT.into());
        };
        let clause = self.quoted_clause(said, q);
        self.no_room(&clause, call)?;
        if except.is_some() {
            return Ok(());
        }
        let mut rooms = self.rooms.iter().flat_map(|r| &r.names);
        let all = call.words.as_deref().is_some_and(says_all)
            && all_of_them(&clause, false)
            && !rooms.any(|n| !is_house(n) && quoted(n, q))
            && of_kind(q, &clause, call.domain);
        all.then_some(()).ok_or(NOT_ALL_OF_IT.into())
    }

    /// The command the quoted words are in.
    fn quoted_clause(&self, said: &Said, q: &[String]) -> Vec<String> {
        let place: Vec<String> = q.iter().filter(|w| !is_kind(w)).cloned().collect();
        let place = if place.is_empty() { q } else { &place };
        let has = |quote: &[String], c: &[String]| quote.iter().all(|w| c.contains(w));
        let sentence = said.find(place).unwrap_or_default();
        let full = clauses(sentence).iter().any(|(_, c)| has(q, c));
        self.clause(sentence, &|c| has(if full { q } else { place }, c))
    }

    /// The words of the first command of a sentence for which `test` holds, with the places said
    /// before and after it ("in the kitchen, turn off all the lights"); without one, all of them.
    fn clause(&self, sentence: &str, test: &dyn Fn(&[String]) -> bool) -> Vec<String> {
        let all = clauses(sentence);
        let Some(mut first) = all.iter().position(|(_, c)| test(c)) else {
            return words(sentence);
        };
        let mut end = first + 1;
        let verb = all[first].1.iter().any(|w| is(VERBS, w));
        while first > 0 && all[first].0 && self.is_a_place(&all[first - 1].1, verb) {
            first -= 1;
        }
        while end < all.len() && all[end].0 && self.is_a_place(&all[end].1, verb) {
            end += 1;
        }
        all[first..end]
            .iter()
            .flat_map(|(_, c)| c.clone())
            .collect()
    }

    /// Nothing but a place is said ("in the kitchen", "not here"); `verb`: the command has its own.
    fn is_a_place(&self, clause: &[String], verb: bool) -> bool {
        let names = self
            .rooms
            .iter()
            .flat_map(|r| r.names.iter().chain(&r.floor));
        let rooms: Vec<String> = names.flat_map(|n| key(n)).collect();
        let more = "anche solo also too only auch nur ook alleen";
        let place = |w: &String, verb: bool| {
            small(w)
                || rooms.contains(w)
                || is_kind(w)
                || [
                    HERE,
                    ASIDE,
                    BUT,
                    NOT,
                    "quella quelle quelli though pero ma aber maar",
                ]
                .iter()
                .any(|l| is(l, w))
                || (!verb && is(VERBS, w))
        };
        // "But leave the kitchen on" is still of the command.
        let verb = verb && !clause.iter().any(|w| is(LEAVE, w));
        let place = |w: &String| place(w, verb);
        let i_am = clause.windows(2).any(|w| w == ["i", "am"]);
        // "Not only here" is more than here; "nur nicht hier" is all but here.
        let not = |i: usize| clause.get(i + 1).is_some_and(|w| is(NOT, w));
        let mut words = clause.iter().enumerate();
        !i_am && !words.any(|(i, w)| is(more, w) && !not(i)) && clause.iter().all(place)
    }

    /// The rooms a command has in it, by id, and what to call them; without those of `except`,
    /// which with "but" are what comes after it.
    fn rooms_in(&self, clause: &[String], except: &[String]) -> (Vec<String>, String) {
        let mut out: Vec<String> = except.iter().flat_map(|n| self.called(n)).collect();
        if except.iter().any(|n| is_here(n)) {
            out.push(self.here.into());
        }
        let but = clause.iter().position(|w| is(BUT, w));
        let mut left = clause.to_vec();
        if let Some(but) = but.filter(|_| !except.is_empty()) {
            // "All but the lamp, turn off the lights": up to the verb.
            let verb = clause[but..].iter().position(|w| is(VERBS, w));
            let end = verb.filter(|_| but == 0).unwrap_or(clause.len());
            left.drain(but..end);
        }
        let names = self.rooms.iter().filter(|r| out.contains(&r.id));
        for name in names.flat_map(|r| &r.names).chain(except) {
            let k = key(name);
            if k.iter().all(|w| left.contains(w)) {
                left.retain(|w| !k.contains(w));
            }
        }
        let after_in = |w: &String| {
            let at = left.iter().position(|l| l == w).unwrap_or(0);
            let mut before = left[..at].iter().rev();
            before.find(|w| !is(ARTICLES, w)).is_some_and(|w| is(IN, w))
        };
        // "In camera" may be the "Camera da letto".
        let part = |name: &String| {
            let k = key(name);
            let mut ends = k.first().into_iter().chain(k.last());
            ends.any(|w| {
                left.contains(w)
                    && ![HERE, ALL].iter().any(|l| is(l, w))
                    && !is_kind(w)
                    && after_in(w)
            })
        };
        let said = |n: &String| !is_house(n) && (quoted(n, &left) || part(n));
        let rooms = self.rooms.iter().filter(|r| !out.contains(&r.id));
        let rooms: Vec<&Room> = rooms
            .filter(|r| r.names.iter().chain(&r.floor).any(said))
            .collect();
        let mut names: Vec<&str> = rooms
            .iter()
            .flat_map(|r| r.names.first())
            .map(|n| n.as_str())
            .collect();
        let mut ids: Vec<String> = rooms.iter().map(|r| r.id.clone()).collect();
        if rooms.is_empty() && says_here(&left) && !out.iter().any(|r| r == self.here) {
            ids.push(self.here.into());
            names.push("this room");
        }
        (ids, names.join(", "))
    }

    fn no_room(&self, clause: &[String], call: &Call) -> Result<(), String> {
        match self.rooms_in(clause, &call.except) {
            (rooms, _) if rooms.is_empty() => Ok(()),
            (_, names) => Err(not_the_house(&names)),
        }
    }

    /// "All the lights in here", and a list of devices for it: they are lights, all in there.
    fn all_in_its_rooms(
        &self,
        said: &Said,
        q: &[String],
        call: &Call,
        found: &[Entity],
    ) -> Result<(), String> {
        // "All the blinds" is not for the lights.
        let clause = self.quoted_clause(said, q);
        let other = |e: &Entity| {
            let has_kind = KINDS.iter().any(|(d, _)| *d == e.domain());
            has_kind && !of_kind(q, &clause, e.domain())
        };
        if found.iter().any(|e| !self.is_here(e) && other(e)) {
            return Err(NOT_ALL_OF_IT.into());
        }
        let (rooms, names) = self.rooms_in(&clause, &call.except);
        let there = |e: &Entity| {
            e.area_id.is_empty()
                || rooms.contains(&e.area_id)
                || e.reach.iter().any(|r| rooms.contains(r))
        };
        if rooms.is_empty() || found.iter().all(there) {
            return Ok(());
        }
        Err(not_the_house(&names))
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
        let left = self.closest(quote, call, left, can);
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

    /// Of several devices called the same, the ones of the room given, or quoted, that can do it;
    /// this room's, when the user's words say no more than the name.
    fn closest<'e>(
        &self,
        quote: &Quote,
        call: &Call,
        mut left: Vec<&'e Entity>,
        can: &dyn Fn(&Entity) -> bool,
    ) -> Vec<&'e Entity> {
        if left.len() > 1 {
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
        left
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

    /// The name without the words of its room: "Lampadario cucina", in the kitchen, is "lampadario".
    /// A kind alone ("Luce cucina") keeps them.
    fn own_name(&self, e: &Entity) -> Vec<String> {
        let mut room = self.rooms.iter().filter(|r| r.id == e.area_id);
        let names = room.next().into_iter();
        let names = names.flat_map(|r| r.names.iter().chain(&r.floor));
        let room: Vec<String> = names.flat_map(|n| key(n)).collect();
        let name = key(&e.name);
        let own: Vec<String> = name.iter().filter(|w| !room.contains(w)).cloned().collect();
        if own.iter().all(|w| is_kind(w)) {
            name
        } else {
            own
        }
    }

    /// The devices of a domain these words are the very name of, when they are in several rooms.
    fn homonyms(&self, q: &[String], domain: &str) -> Vec<&Entity> {
        let named = |q: &[String]| {
            let kind = self.exposed.iter().filter(|e| e.domain() == domain);
            let same = |e: &&Entity| {
                let same = |k: &[String]| k == q || (!place(q).is_empty() && place(k) == place(q));
                same(&key(&e.name)) || same(&self.own_name(e))
            };
            let mut same: Vec<&Entity> = kind.filter(same).collect();
            keep(&mut same, |e| key(&e.name) == q || self.own_name(e) == q);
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
