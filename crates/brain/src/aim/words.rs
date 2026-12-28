// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The words a command is read by (lower case, no accents; the four languages), and a sentence
//! taken apart: its words, the clauses its commas make, what it leaves out ("all but the
//! kitchen"). Nothing here knows the house.

use std::ops::Range;

use crate::agent::{TIMES, is_number};
use crate::house::Lang;
use crate::intercom::{SMALL, words};

/// More small words than the ones before a room's name: "the lamp on the desk".
const MORE_SMALL: &str = "of on from sul sullo sulla sui sulle da dal dalla dei degli delle d negli von vom am an \
     auf beim zum zur van op bij aan";

/// What devices are called, by their domain: no name by itself ("the light"). The last ones are of
/// any.
const KINDS: [(&str, &str); 8] = [
    (
        "light",
        "luce luci lampada lampade lampadina lampadine faretto faretti light lights lamp lamps bulb bulbs \
         licht lichter lampe lampen leuchte leuchten beleuchtung lichten verlichting",
    ),
    (
        "cover",
        "tapparella tapparelle serranda serrande tenda tende persiana persiane blind blinds shutter \
         shutters curtain curtains shade shades cover covers rollladen rolladen rollo rollos jalousie \
         jalousien vorhang vorhange rolluik rolluiken gordijn gordijnen jaloezie jaloezieen",
    ),
    (
        "switch",
        "presa prese interruttore interruttori switch switches socket sockets plug plugs schalter steckdose \
         steckdosen schakelaar schakelaars stopcontact stopcontacten",
    ),
    (
        "fan",
        "ventilatore ventilatori fan fans ventilator ventilatoren",
    ),
    (
        "climate",
        "termosifone termosifoni riscaldamento condizionatore clima termostato heating heater heaters \
         thermostat heizung verwarming thermostaat",
    ),
    (
        "media_player",
        "tv televisione televisore television fernseher televisie",
    ),
    (
        "valve",
        "valvola valvole valve valves ventil ventile klep kleppen",
    ),
    (
        "",
        "dispositivo dispositivi scena device devices scene gerat gerate szene apparaat apparaten",
    ),
];

const VERBS: [&str; 4] = [
    "accendi accendila accendilo accendile accendili accendere accendimi riaccendi riaccendila spegni \
     spegnila spegnilo spegnile spegnili spegnere spegnimi apri aprila aprile aprire riapri chiudi \
     chiudila chiudile chiudere richiudi abbassa abbassala abbassale alza alzala alzale metti mettila \
     mettile porta imposta impostala impostale regola regolala attiva disattiva ferma fermala fai falla \
     falle",
    "turn switch put set open close shut lower raise make dim start stop move bring",
    "schalte schalt mach mache stell stelle offne schließe schließ fahr fahre dreh drehe setz setze",
    "doe zet sluit maak draai schakel stel",
];

/// Words of a command that name nothing.
const PLAIN: [&str; 4] = [
    "adesso ora subito per favore piacere grazie che e o ma poi anche piu meno po poco un una uno mi \
     ti si ci se come cosi tutto tutta tutti tutte ogni solo ancora nuovo prego cento percento gradi \
     su giu acceso accesa accesi accese spento spenta spenti spente quella quello quelle quelli questa \
     questo queste questi ok va bene tra fra dopo prima verso entro fino alle dalle ore quando sono \
     massimo minimo vorrei puoi potresti ehi giorno giorni notte sera mattina mezz mezza mezzo quarto \
     rimasta rimaste rimasti rimasto ancora buonanotte buonasera buongiorno casa mio mia miei mie \
     luminosita intensita temperatura colore volume altra altro altre altri quante quanti intera intero",
    "please now off out up down back when after before until brighter darker i again just only and or but then also too for me us it its them that \
     this those these is are with bit little more less all every each everything yes ok okay thanks \
     thank you can could would percent degrees hey day night evening morning half quarter past clock \
     here some any goodnight good house home big small main nice brightness temperature color colour \
     heat volume other over still left one ones whole entire",
    "bitte fur jetzt aus zu ein nach vor gegen wenn kann kannst heller dunkler anmachen ausmachen \
     einschalten ausschalten sofort und oder aber dann auch nur noch mal mir uns es sie ihn ist sind \
     um prozent grad mehr weniger etwas bisschen wieder danke ja genau alle hier tag tage nacht abend \
     morgen halb halbe viertel schnell gleich ganz gute guten haus hause grosse große großen kleine \
     kleinen helligkeit temperatur farbe andere anderen eins ganze ganzen gesamten",
    "alsjeblieft alstublieft nu uit over na voor tegen rond als kun kan je aandoen uitdoen \
     aanzetten uitzetten neer omhoog omlaag dicht en maar dan ook nog even eens mij ons \
     die dat deze dit zijn om procent graden meer minder iets beetje weer dank bedankt graag dag \
     avond nacht ochtend halve kwart hem haar hun snel huis welterusten goedenacht grote helderheid \
     temperatuur kleur hele heel",
];

/// How a light is, or is to be: no place ("set it to red").
const LOOKS: [&str; 4] = [
    "bianco bianca bianchi bianche rosso rossa rossi rosse blu azzurro azzurra azzurri azzurre verde \
     verdi giallo gialla gialli gialle arancione arancioni arancio viola rosa lilla turchese caldo calda \
     caldi calde freddo fredda freddi fredde neutro neutra naturale tenue tenui soffuso soffusa soffuse \
     chiaro chiara chiare scuro scura scure forte fioco fioca",
    "white red blue green yellow orange purple violet pink cyan magenta turquoise warm warmer cool cooler \
     cold colder neutral soft softer bright dimmer dark gold amber",
    "weiß weiße weiss rot rote blau blaue grun grune gelb gelbe lila violett turkis warme warmes kalt \
     kalte kalter kaltes hell dunkel gemutlich sanft sanfter warmweiß kaltweiß warmweiss kaltweiss",
    "wit witte rood rode blauw blauwe groen groene geel gele oranje paars paarse roze koud koude kouder \
     koel koeler neutraal zacht zachte zachter fel feller donker donkerder gezellig warmwit koudwit",
];

/// After "in", "at", "to the" and no place either: "al volo", "at once", "auf volle Helligkeit".
const NO_PLACE: &str = "volo fretta attimo secondo momento punto modo modalita forza solito letto dormire tramonto alba cena pranzo colazione \
     moment second minute once least most full course time bed itself mode hurry sunset sunrise dawn dusk dinner lunch breakfast \
     augenblick besten modus volle voller stufe lesen schlafen kochen essen bett sonnenuntergang sonnenaufgang abendessen mittagessen fruhstuck \
     slag stand sterkte volle vol slapen lezen koken eten zonsondergang zonsopkomst avondeten";

/// What stands before the name of a place.
const PLACE: &str = "in nel nello nella nell nei negli nelle di del dello della dell dei degli delle al allo alla \
     all ai agli sul sullo sulla sull da dal dalla of at on by near inside im ins am vom von beim auf \
     van op bij";
/// The ones that are also half of a verb ("turn the light on, darling"): before a place they have
/// an article after them.
const PARTICLES: &str = "on an auf aan";
const ARTICLES: &str = "il lo la i gli le l the a an my der die das den dem de het een mijn";
/// "The bedroom *of* the children".
const WHOSE: &str = "di del dello della dell dei degli delle of von van der des";
/// "The bathroom *for* guests"; also "for dinner".
const FOR: &str = "per for fur voor";

/// "All" ("alle" is "at" in Italian: by language).
const ALL: [&str; 4] = [
    "tutti tutte tutto tutta ogni",
    "all every everything each",
    "alle alles jede jedes jeden samtliche",
    "alle alles elke elk iedere",
];
/// "All *these* lights".
const OF_THEM: &str = "quante quanti quelle quelli queste questi mie miei my those these other diese meine die \
     deze mijn";
/// The whole house.
const HOUSE: [&str; 4] = [
    "tutta la casa|tutta casa|intera casa|casa intera|di casa|della casa|tutte le stanze|ogni stanza|ovunque|dappertutto",
    "whole house|entire house|all over the house|in the house|of the house|all rooms|all the rooms|every room|everywhere",
    "ganzen haus|ganze haus|gesamten haus|im haus|allen zimmern|allen raumen|jedem zimmer|jedem raum|uberall",
    "hele huis|in huis|in het huis|alle kamers|elke kamer|overal",
];
const HERE: &str = "qui|qua|questa stanza|here|this room|hier|diesem zimmer|diesem raum|deze kamer";
/// This room too, when no name follows ("in the room of the children").
const THE_ROOM: &str = "della stanza|nella stanza|in stanza|nella mia stanza|della mia stanza|in the room|of the room|\
     in my room|im zimmer|im raum|in meinem zimmer|in de kamer|van de kamer|in mijn kamer";
/// Another room, without its name.
const ELSEWHERE: &str = "altra stanza|altra camera|altre stanze|di la|di sopra|di sotto|piano sopra|piano sotto|\
     other room|other rooms|another room|next room|upstairs|downstairs|next door|anderen zimmer|\
     anderen raum|andere zimmer|nebenzimmer|nebenraum|nebenan|oben|unten|andere kamer|andere kamers|\
     hiernaast|boven|beneden";
/// Before "oben", "beneden": which way a blind goes.
const WAY: &str = "nach naar ganz helemaal";
/// No room by itself.
const ROOM: &str = "room rooms stanza stanze zimmer raum kamer area zona floor piano";
/// "I'm going to the kitchen": where the user goes, not what the command is for.
const GOING: &str = "vado andiamo andando esco usciamo torno arrivo salgo scendo sposto going go heading headed \
     coming leaving gehe gehen geh komme ga gaan loop";
/// The two halves of "turn the light off and the fan on".
const HALVES: &str = "off on aus an ein zu auf uit aan dicht open";
const AND: &str = "e ed and then und dann en dan";
/// "And *the one* in the kitchen": after "and", another thing of the same kind.
const THE_ONE: &str = "quella|quelle|quello|quelli|the one|the ones|das in|das im|die in|die im|das auf|die auf|\
     dat in|die op|dat op";
/// "Turn it off": the thing is one said before.
const IT: &str = "it es hem";
const ONE: &str = "uno one eins een";

/// Rooms with more than one name: a word of a group is any other of it, when only one room has one.
const SYNONYMS: [&str; 9] = [
    "salone|soggiorno|salotto|living|living room|lounge|sitting room|family room|wohnzimmer|stube|\
     wohnstube|woonkamer|huiskamer|zitkamer",
    "studio|ufficio",
    "study|office|home office",
    "buro|arbeitszimmer",
    "kantoor|werkkamer|studeerkamer",
    "hall|hallway|corridor",
    "cantina|seminterrato",
    "cellar|basement",
    "soffitta|mansarda|sottotetto",
];

/// "But for": what comes after stays as it is. The ones of `LEFT_OUT` say nothing else; the others
/// count when a room or a device follows.
const LEFT_OUT: &str = "tranne|eccetto|salvo|fuorche|a parte|escluso|esclusa|esclusi|escluse|except|excepting|\
     excluding|excluded|apart from|aside from|other than|außer|ausser|ausgenommen|behalve|uitgezonderd|\
     sauf|hormis|excepto|exceto";
const NOT_THESE: &str = "senza|ma non|non in|non nel|non nella|non la|non il|non le|non quella|non quelle|without|\
     but not|but the|but for|but those|not in|not the|ohne|bis auf|aber nicht|nicht in|nicht im|\
     nicht die|nicht das|zonder|maar niet|niet in|niet de|niet het";
/// "Leave the kitchen on": only beside another command.
const LEAVE: &str = "lascia|lasciando|leave|leaving|keep|lass|lasse|laat";

const DAYTIME: &str = "giorno giorni notte notti sera sere mattina mattine day night evening morning time tag \
     nacht abend dag avond ochtend";

fn has(list: &str, word: &str) -> bool {
    list.split_whitespace().any(|w| w == word)
}

fn has_any(lists: &[&str], word: &str) -> bool {
    lists.iter().any(|l| has(l, word))
}

pub(super) fn is_kind(word: &str) -> bool {
    KINDS.iter().any(|(_, l)| has(l, word))
}

/// The word is what the devices of `domain` are called.
pub(super) fn is_kind_of(domain: &str, word: &str) -> bool {
    KINDS
        .iter()
        .any(|(d, l)| !d.is_empty() && *d == domain && has(l, word))
}

pub(super) fn is_room_word(word: &str) -> bool {
    has(ROOM, word)
}

fn small(word: &str) -> bool {
    SMALL.contains(&word) || has(MORE_SMALL, word)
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
        || has(DAYTIME, word)
        || TIMES
            .iter()
            .any(|l| l.split(' ').any(|t| words(t).iter().any(|t| t == word)))
}

/// "Night", "evening": when, or a word of a name ("Night light").
pub(super) fn is_daytime(word: &str) -> bool {
    has(DAYTIME, word)
}

/// Names nothing by itself, whatever the house has.
fn plain(word: &str) -> bool {
    small(word)
        || has(ARTICLES, word)
        || has(PLACE, word)
        || has(ROOM, word)
        || is_kind(word)
        || has_any(&VERBS, word)
        || has_any(&PLAIN, word)
        || has_any(&LOOKS, word)
        || has_any(&ALL, word)
        || is_time(word)
}

/// The whole house, as a model says it ("whole house", "ganzes Haus").
pub(super) fn is_house(area: &str) -> bool {
    let w = words(area);
    crate::intercom::everyone(area)
        || HOUSE.iter().any(|l| l.split('|').any(|p| w.join(" ") == p))
        || (w.iter().any(|w| has("casa house home haus huis", w))
            && w.iter().all(|w| {
                small(w)
                    || has(
                        "casa house home haus huis tutta intera whole entire all ganzes ganze ganzen gesamte \
                         gesamtes hele heel",
                        w,
                    )
            }))
}

/// Whether a sentence is more than an answer: it has a command.
pub(crate) fn commands(text: &str) -> bool {
    words(text).iter().any(|w| has_any(&VERBS, w))
}

// ---- names ---------------------------------------------------------------------------------

/// The words that count in a name: no small ones, numbers in digits (speech-to-text writes "lamp
/// two").
pub(super) fn key(s: &str) -> Vec<String> {
    let all = words(s);
    let kept: Vec<String> = all
        .iter()
        .filter(|w| !small(w))
        .map(|w| digits(w))
        .collect();
    ones(&if kept.is_empty() { all } else { kept })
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

/// "Bedroom one" is "Bedroom 1": after a name only, the word is an article too.
fn ones(words: &[String]) -> Vec<String> {
    let one = |(i, w): (usize, &String)| {
        if i > 0 && has(ONE, w) {
            "1".into()
        } else {
            w.clone()
        }
    };
    words.iter().enumerate().map(one).collect()
}

/// Where a name is in a sentence (both as [`key`]): its words together in any order, or the
/// same letters ("living room", "livingroom").
pub(super) fn find(sentence: &[String], name: &[String]) -> Option<Range<usize>> {
    let letters = name.concat();
    if letters.is_empty() {
        return None;
    }
    let numbered;
    let sentence = if name.iter().any(|w| w == "1") {
        numbered = ones(sentence);
        &numbered
    } else {
        sentence
    };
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
pub(super) fn alike(a: &str, b: &str) -> bool {
    let same = a.chars().zip(b.chars()).take_while(|(a, b)| a == b).count();
    a == b || (same >= 4 && a.chars().count().max(b.chars().count()) <= same + 2)
}

/// Two words with the same beginning: "camera" and "Cameretta", "kinderen" and "Kinderkamer".
pub(super) fn akin(a: &str, b: &str) -> bool {
    a == b || a.chars().zip(b.chars()).take_while(|(a, b)| a == b).count() >= 4
}

/// The names that mean the same room as `name` (a [`key`]), it too.
pub(super) fn synonyms() -> impl Iterator<Item = Vec<Vec<String>>> {
    SYNONYMS.iter().map(|g| g.split('|').map(key).collect())
}

// ---- a sentence ----------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Word {
    text: String,
    /// Its place among the clauses: words of two are not beside each other.
    clause: usize,
}

/// A sentence, and the words of it that count in names.
#[derive(Debug, Clone, Default)]
pub(super) struct Sentence {
    words: Vec<Word>,
    /// As [`key`], and where each word is among the words.
    pub key: Vec<String>,
    at: Vec<usize>,
}

/// What a sentence leaves out: the words after "but for".
#[derive(Debug)]
pub(super) struct LeftOut {
    pub what: Sentence,
    /// The words say nothing else: something is left out, known here or not.
    pub sure: bool,
}

/// A word that is nothing known here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Unknown {
    /// Where, or what, the command is for: "in the cellar", "the other room", "the stove".
    Named(String),
    /// Beside the thing: "the light, darling".
    Beside(String),
}

impl Sentence {
    pub fn new(text: &str) -> Sentence {
        let mut out = Vec::new();
        let mut clause = 0;
        let mut part = String::new();
        let mut chars = text.chars().peekable();
        loop {
            let c = chars.next();
            // "20:30" and "20.5" are one thing.
            let ends = match c {
                None | Some(',' | ';' | '!' | '?' | '\n') => true,
                Some('.' | ':') => chars.peek().is_none_or(|n| n.is_whitespace()),
                _ => false,
            };
            if ends {
                let said = words(&std::mem::take(&mut part));
                out.extend(said.into_iter().map(|text| Word { text, clause }));
                clause += 1;
            }
            match c {
                None => break,
                Some(c) if !ends => part.push(c),
                _ => {}
            }
        }
        Sentence::of(out)
    }

    fn of(words: Vec<Word>) -> Sentence {
        let mut at: Vec<usize> = (0..words.len())
            .filter(|i| !small(&words[*i].text))
            .collect();
        if at.is_empty() {
            at = (0..words.len()).collect();
        }
        let key = at.iter().map(|i| digits(&words[*i].text)).collect();
        Sentence { words, key, at }
    }

    fn word(&self, i: usize) -> &str {
        &self.words[i].text
    }

    /// The words a part of the key goes over.
    pub fn span(&self, key: &Range<usize>) -> Range<usize> {
        self.at[key.start]..self.at[key.end - 1] + 1
    }

    /// The words before `i` in its clause, the nearest first.
    fn before(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        let clause = self.words[i].clause;
        (0..i)
            .rev()
            .take_while(move |j| self.words[*j].clause == clause)
    }

    fn after(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        let clause = self.words[i].clause;
        (i + 1..self.words.len()).take_while(move |j| self.words[*j].clause == clause)
    }

    /// Where one of `phrases` ("a|b c") is.
    fn phrases<'a>(&'a self, phrases: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
        (0..self.words.len()).filter_map(move |i| {
            phrases.split('|').find_map(|p| {
                let mut n = 0;
                for w in p.split(' ') {
                    let there = self.words.get(i + n)?;
                    if there.text != w || there.clause != self.words[i].clause {
                        return None;
                    }
                    n += 1;
                }
                Some(i..i + n)
            })
        })
    }

    /// `known`: the parts of the sentence with a room or a device.
    pub fn says_here(&self, known: &[Range<usize>]) -> bool {
        let the_room = |at: Range<usize>| {
            !known.iter().any(|r| r.contains(&(at.end - 1)))
                && self.after(at.end - 1).next().is_none_or(|i| {
                    let w = self.word(i);
                    plain(w) && !has(WHOSE, w)
                })
        };
        self.phrases(HERE).next().is_some() || self.phrases(THE_ROOM).any(the_room)
    }

    pub fn has_kind(&self) -> bool {
        self.words.iter().any(|w| is_kind(&w.text))
    }

    /// What the devices of `domain` are called, outside these parts of the sentence.
    pub fn has_kind_of(&self, domain: &str, but: &[Range<usize>]) -> bool {
        (0..self.words.len())
            .any(|i| is_kind_of(domain, self.word(i)) && !but.iter().any(|r| r.contains(&i)))
    }

    /// The word is where the user is going ("I'm going to the kitchen").
    pub fn going(&self, i: usize) -> bool {
        self.before(i)
            .map(|j| self.word(j))
            .take_while(|w| !has_any(&VERBS, w))
            .any(|w| has(GOING, w))
    }

    /// The words of a name, one after the other, as they were said.
    pub fn together(&self, name: &str) -> bool {
        let name = words(name);
        self.words
            .windows(name.len().max(1))
            .any(|w| w.iter().map(|w| &w.text).eq(&name))
    }

    // ---- the commands in it

    /// Where each command starts.
    fn commands(&self) -> Vec<Range<usize>> {
        let ones: Vec<usize> = self.phrases(THE_ONE).map(|at| at.start).collect();
        let mut starts = vec![0];
        let mut verb = false;
        for i in 0..self.words.len() {
            let w = self.word(i);
            // "Turn the light off *and* the fan on", "the light *and* the one in the kitchen".
            let half =
                i > 0 && has(AND, w) && (has(HALVES, self.word(i - 1)) || ones.contains(&(i + 1)));
            let is_verb = has_any(&VERBS, w);
            // "I am in the office *and* turn the light on".
            if half || (is_verb && (verb || (i > 0 && has(AND, self.word(i - 1))))) {
                starts.push(i);
            }
            // The verb of this command is still to come, or it has none.
            verb = is_verb || (verb && !half);
        }
        let ends = starts.iter().skip(1).copied().chain([self.words.len()]);
        starts
            .iter()
            .copied()
            .zip(ends)
            .map(|(a, b)| a..b)
            .collect()
    }

    /// Whether the sentence has another command for a device of `domain`, that is not said to be
    /// at `place` (a part of the sentence): "turn off the light and turn on the one in the
    /// kitchen".
    pub fn also_elsewhere(&self, place: &Range<usize>, domain: &str) -> bool {
        self.commands().into_iter().any(|c| {
            if c.contains(&place.start) {
                return false;
            }
            let thing = |w: &str| {
                is_kind_of(domain, w)
                    || (c.end <= place.start
                        && (has(IT, w)
                            || (has(VERBS[0], w)
                                && ["la", "lo", "le", "li"].iter().any(|e| w.ends_with(e)))))
            };
            c.clone().any(|i| thing(self.word(i)))
        })
    }

    // ---- all of them

    /// "All", but for "all day" and "every evening": what there is all of, "" when it is not said.
    fn after_all(&self, lang: Lang) -> Option<&str> {
        let all = (0..self.words.len()).filter(|i| has(ALL[index(lang)], self.word(*i)));
        all.map(|i| {
            let mut next = self.after(i).map(|j| self.word(j));
            next.find(|w| !small(w) && !has(OF_THEM, w)).unwrap_or("")
        })
        .find(|next| !is_time(next))
    }

    pub fn says_house(&self, lang: Lang) -> bool {
        self.phrases(HOUSE[index(lang)])
            .any(|at| !self.going(at.start))
    }

    pub fn says_all(&self, lang: Lang) -> bool {
        self.says_house(lang) || self.after_all(lang).is_some()
    }

    /// "All the lights".
    pub fn all_of_a_kind(&self, lang: Lang) -> bool {
        self.after_all(lang).is_some_and(is_kind)
    }

    // ---- what is not known here

    /// The first word that is a place or a thing not known here; `known`: the parts of the sentence
    /// with a room or a device, `own`: the character's name.
    pub fn unknown(&self, known: &[Range<usize>], own: &[String]) -> Option<Unknown> {
        let covered = |i: usize| known.iter().any(|r| r.contains(&i));
        // "Turn on the light and play some music", "…, I have to go to the bathroom": only what is
        // said with the thing, or a place by itself ("in the cellar, …").
        let thing = |i: usize| is_kind(self.word(i)) || covered(i);
        let commands = self.commands();
        let about = |i: usize| {
            let its_command = commands.iter().find(|c| c.contains(&i));
            let with = its_command.cloned().unwrap_or(0..0);
            let clause = self.words[i].clause;
            let mut same = with.filter(|j| self.words[*j].clause == clause);
            let first = self.before(i).last().unwrap_or(i);
            let place = has(PLACE, self.word(first)) || first == i;
            !(0..self.words.len()).any(thing) || place || same.any(thing)
        };
        let elsewhere = self.phrases(ELSEWHERE).find(|at| {
            let way = self.before(at.start).take(2);
            !covered(at.start)
                && about(at.start)
                && !self.going(at.start)
                && !way.into_iter().any(|j| has(WAY, self.word(j)))
        });
        if let Some(at) = elsewhere {
            let said: Vec<&str> = at.map(|i| self.word(i)).collect();
            return Some(Unknown::Named(said.join(" ")));
        }
        let strange = |i: usize| {
            let w = self.word(i);
            !plain(w) && !covered(i) && !own.iter().any(|o| o == w)
        };
        let all: Vec<usize> = (0..self.words.len())
            .filter(|i| strange(*i) && about(*i) && !self.going(*i))
            .collect();
        let kind = self.has_kind() || !known.is_empty();
        let named = all.iter().find(|i| {
            let i = **i;
            if has(NO_PLACE, self.word(i)) {
                return false;
            }
            let mut before = self.before(i).map(|j| self.word(j)).peekable();
            let article = before.peek().is_some_and(|w| has(ARTICLES, w));
            // "The cellar light".
            let first = before.peek().is_none_or(|w| {
                has(ARTICLES, w) || has_any(&VERBS, w) || has(HALVES, w) || has_any(&ALL, w)
            });
            if first && self.after(i).next().is_some_and(|n| is_kind(self.word(n))) {
                return true;
            }
            let mut before = before.skip_while(|w| has(ARTICLES, w));
            let Some(w) = before.next() else {
                return false;
            };
            // "In the cellar"; "turn off the stove".
            (has(PLACE, w) && (article || !has(PARTICLES, w)))
                || (article
                    && !kind
                    && (has_any(&VERBS, w)
                        || (has(HALVES, w) && before.next().is_some_and(|v| has_any(&VERBS, v)))))
        });
        if let Some(i) = named {
            return Some(Unknown::Named(self.word(*i).to_string()));
        }
        let beside = all.into_iter().find(|i| {
            let mut before = self.before(*i).map(|j| self.word(j)).peekable();
            before.peek().is_some_and(|w| is_kind(w))
                || before
                    .find(|w| !has(ARTICLES, w))
                    .is_some_and(|w| has(PLACE, w) || has_any(&VERBS, w))
        })?;
        Some(Unknown::Beside(self.word(beside).to_string()))
    }

    /// Every word that is nothing known here.
    pub fn strangers(&self, known: &[Range<usize>], own: &[String]) -> Vec<&str> {
        let covered = |i: usize| known.iter().any(|r| r.contains(&i));
        (0..self.words.len())
            .filter(|i| !covered(*i))
            .map(|i| self.word(i))
            .filter(|w| !plain(w) && !own.iter().any(|o| o == w))
            .collect()
    }

    /// A word that makes another room of the one at `place`: "the *kids* bedroom", "the bedroom of
    /// the *children*"; true: it is surely a part of the name ("in the kitchen for *dinner*" is
    /// not).
    pub fn more_of_a_name(&self, place: &Range<usize>, own: &[String]) -> Option<(String, bool)> {
        let strange = |i: &usize| {
            let w = self.word(*i);
            !plain(w) && !has(NO_PLACE, w) && !own.iter().any(|o| o == w)
        };
        if let Some(i) = self.before(place.start).next().filter(strange) {
            return Some((self.word(i).to_string(), true));
        }
        let mut whose = false;
        let mut beside = true;
        for i in self.after(place.end - 1) {
            let w = self.word(i);
            if strange(&i) {
                return Some((w.to_string(), whose && !beside));
            }
            if !(has(WHOSE, w) || has(FOR, w) || (!beside && has(ARTICLES, w))) {
                return None;
            }
            whose |= has(WHOSE, w);
            beside = false;
        }
        None
    }

    /// The words beside one that `test` holds for: "parents" in "the parents bedroom".
    pub fn beside(&self, test: impl Fn(&str) -> bool) -> bool {
        (0..self.words.len())
            .filter(|i| test(self.word(*i)))
            .any(|i| {
                let strange = |j: Option<usize>| {
                    j.map(|j| self.word(j))
                        .is_some_and(|w| !plain(w) && !test(w))
                };
                strange(self.before(i).next())
                    || strange(self.after(i).find(|j| {
                        let w = self.word(*j);
                        !has(WHOSE, w) && !has(FOR, w) && !has(ARTICLES, w)
                    }))
            })
    }

    // ---- what is left out

    /// The sentence without what it leaves out, and that.
    pub fn split(&self, lang: Option<Lang>) -> (Sentence, Option<LeftOut>) {
        let sure = self.phrases(LEFT_OUT).next().map(|at| (at, true));
        let maybe = || self.phrases(NOT_THESE).next().map(|at| (at, false));
        let leave = || {
            let at = self.phrases(LEAVE).next()?;
            let rest = self.without(&self.left_out(&at, lang));
            let other = rest.words.iter().any(|w| has_any(&VERBS, &w.text));
            other.then_some((at, false))
        };
        let Some((at, sure)) = sure.or_else(maybe).or_else(leave) else {
            return (self.clone(), None);
        };
        let span = self.left_out(&at, lang);
        let what: Vec<Word> = span
            .clone()
            .filter(|i| !at.contains(i))
            .map(|i| self.words[i].clone())
            .collect();
        let what = Sentence::of(what);
        (self.without(&span), Some(LeftOut { what, sure }))
    }

    /// From "but for" to the next command, or to "all" ("but for the kitchen, all the lights").
    fn left_out(&self, at: &Range<usize>, lang: Option<Lang>) -> Range<usize> {
        let stops = |i: &usize| {
            let w = self.word(*i);
            has_any(&VERBS, w) || lang.is_some_and(|l| has(ALL[index(l)], w))
        };
        // "The kitchen excluded".
        if self.after(at.end - 1).next().is_none() {
            let from = self
                .before(at.start)
                .take_while(|i| !stops(i) && !is_kind(self.word(*i)))
                .last();
            return from.unwrap_or(at.start)..at.end;
        }
        let end = (at.end..self.words.len()).find(stops);
        at.start..end.unwrap_or(self.words.len())
    }

    fn without(&self, span: &Range<usize>) -> Sentence {
        let far = self.words.len() + 1;
        let kept = self.words.iter().enumerate();
        let kept = kept.filter(|(i, _)| !span.contains(i)).map(|(i, w)| Word {
            text: w.text.clone(),
            // What was around it is not together.
            clause: w.clause + if i >= span.end { far } else { 0 },
        });
        Sentence::of(kept.collect())
    }
}
