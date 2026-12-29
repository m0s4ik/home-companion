// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The words of a sentence that name a room, a device, all of them or none.

use super::*;

/// What the devices of a domain are called by their kind, in the four languages: that names none of
/// them ("turn on the light"). In these lists "x*" is every word that begins so.
pub(super) const KINDS: [(&str, &str); 5] = [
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
pub(super) const LIGHT: &str = "luce luci light lights licht lichter lichten";

/// This room, said as such.
pub(super) const HERE: &str =
    "qui qua questa questo stanza here this room hier diesem dieser raum zimmer deze kamer";

/// Small words beside the ones before a room's name ([`intercom::SMALL`]): "the lamp on the desk".
const SMALL: &str = "of on from sul sullo sulla sui sulle da dal dalla dei degli delle d negli von vom am an \
     auf beim zum zur van op bij aan";

pub(super) const ARTICLES: &str = "il lo la i gli le l the der die das den het de";

/// The whole house, and not a room.
const HOUSE: &str = "casa house home haus wohnung huis woning";

/// All of it; [`EACH`] too.
pub(super) const ALL: &str = "tutto tutti tutta tutte casa ovunque dappertutto all everything everywhere whole entire \
     house alle alles uberall haus ganz* gesamt* overal huis hele heel";

pub(super) const EACH: &str = "ogni tutti tutte every each jede* alle elke elk iedere ieder";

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
pub(super) const BUT: &str = "tranne eccetto salvo meno esclus* fuorche except but minus apart excluding außer ausser \
     ohne behalve";

/// Another command, or why this one, begins here ("and close the blind", "because I go to bed").
const AND: &str = "e ed and und en poi then dann dan";

const SINCE: &str = "che perche quando mentre prima dopo because when while before after weil wenn bevor \
     nachdem omdat als wanneer voordat nadat";

/// But "the lights that are in the kitchen", and "leave the kitchen on", are still of the command.
const ARE: &str = "sono ci c stanno are";

pub(super) const LEAVE: &str = "lasci* leave keep lass laat";

pub(super) const NOT: &str = "no non not nicht nein niet nee";

/// Before a room's name: "in the kitchen", "di Marco".
pub(super) const IN: &str = "in nel nello nella nei nelle nell del dello della dei delle dell di da dal dalla sul sulla im \
     vom von of on auf op van";

/// What there is in a sentence beside the devices and the places: the verb of the command.
pub(super) const VERBS: &str = "spegn* speng* spegg* spent* accend* acceso accesa accesi accese chiud* chius* apri apre aprir* \
     aperta aperte alza* alzi abbass* tir* mett* impost* regol* lasci* fai fa fare puoi puo potresti potete \
     vorrei voglio vuoi turn* switch* put set dim dimmer kill shut close closed open opened lower raise pull \
     make get keep leave can could would will mach mache machen schalte schalten schalt stell stellen dreh \
     drehe drehen schließ* schliess* offne* fahr fahre lass ausmach* anmach* ausschalt* einschalt* kannst \
     konntest wurdest doe doen zet zetten mag kun kan schakel schakelen sluit sluiten draai uitdoen aandoen \
     uitzetten aanzetten dimmen";

/// Its small words, courtesies, and what a time or a value is said with.
pub(super) const ASIDE: &str = "per favore piacere cortesia gentil* grazie mille prego ehi senti dai alfred mi me ci si \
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

/// Beside a name in a command and its verb ([`only_a_command`]): courtesies, but not "only", which is
/// about the others too,
const COURTESY: &str = "favore piacere cortesia grazie alfred ehi ora adesso subito pure anche si mi ci please \
     thanks thank you hey now too yes bitte danke jetzt gleich mal auch ja du mir alsjeblieft alstublieft graag \
     nu ook je even ok okay buonanotte buongiorno goodnight";

/// the other half of a verb,
const PARTICLES: &str = "on off an aus ein uit aan";

/// when ("tomorrow", "every day"),
const WHEN: &str = "domani dopodomani domattina oggi stasera stanotte stamattina tomorrow today tonight heute \
     morgen ubermorgen vandaag vanavond vannacht overmorgen";

/// before an hour, a while or a value ("at half past eight", "in an hour", "to 50 percent").
const UNTIL: &str = "a al all alla alle allo dalle nel nella fino entro verso fra tra per in at to by for from \
     until um im am auf fur bis ab gegen om op over voor tot tegen vanaf";

const ABOUT: &str =
    "un una mezz mezza an half about circa ein eine einer einem einen halben etwa een ongeveer";

const HOW_MUCH: &str = "ora quarto fine massimo minimo meta maximum minimum max min maximal cento cent hundred \
     hundert honderd";

/// Of a share or a temperature, after its number.
const PERCENT: &str =
    "percent percento prozent procent gradi grado degrees degree grad graden graad";

/// The two ends of an order: with both, one is for something else ("the lights off, the lamp on").
const ENDS: [(&str, &str); 2] = [
    (
        "accend* acces* on an ein aan anmach* einschalt* aandoen aanzetten",
        "spegn* speng* spegg* spent* off aus uit ausmach* ausschalt* uitdoen uitzetten",
    ),
    (
        "apri apre aprir* apert* open opened offne*",
        "chiud* chius* close closed shut schließ* schliess* sluit*",
    ),
];

pub(super) const DAY: &str = "giorno giorni sera sere mattin* pomerigg* day days morning* evening* afternoon* tag tage \
     tagen abend* morgen* nachmittag* vormittag* dag dagen avond* ochtend* middag*";

pub(super) const WEEK: &str = "settiman* week weeks woche wochen weken";

/// "At night" is a time, "the night light" and "das Nachtlicht" are devices.
pub(super) const NIGHT: &str = "notte notti night nights nacht nachts";

/// Every seven from Monday to Sunday ([`whole_week`] counts on it), then the others.
pub(super) const WEEKDAYS: &str = "luned* marted* mercoled* gioved* venerd* sabat* domenic* monday* tuesday* wednesday* \
     thursday* friday* saturday* sunday* montag* dienstag* mittwoch* donnerstag* freitag* samstag* \
     sonntag* maandag* dinsdag* woensdag* donderdag* vrijdag* zaterdag* zondag* weekend* wochenend* \
     sonnabend*";

/// From a day to another ("t/m" in Dutch), and what goes with it ("tot en met", "bis zum").
pub(super) const TO: &str = "a al alla fino to till until through thru bis tot t";

pub(super) const UP_TO: &str = "en met m zum";

/// Of a day that every day has too: "every day, weekends included".
pub(super) const ALSO: &str = "anche pure compres* inclus* also too even included including auch sogar inklusive \
     einschließlich ook zelfs inbegrepen";

pub(super) const WORKING_DAYS: &str = "ferial* lavorativ* weekday* workday* werktag* wochentag* werkdag* \
     weekdag* doordeweeks*";

pub(super) const OFTEN: &str = "sempre quotidian* giornalment* settimanal* always daily everyday weekly mornings \
     evenings nights immer taglich* wochentlich* altijd dagelijks* wekelijks*";

pub(super) fn is(list: &str, word: &str) -> bool {
    list.split(' ').any(|w| match w.strip_suffix('*') {
        Some(start) => word.starts_with(start),
        None => w == word,
    })
}

pub(super) fn is_kind(word: &str) -> bool {
    KINDS.iter().any(|(_, list)| is(list, word))
}

/// The word is what this domain's devices are called.
pub(super) fn is_kind_of(domain: &str, word: &str) -> bool {
    KINDS.iter().any(|(d, list)| *d == domain && is(list, word))
}

/// Without the verb of the command, its courtesies and its time: "please turn off the light at
/// eight" is "light".
pub(super) fn bare(quote: &[String]) -> Vec<String> {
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
pub(super) fn says_all(s: &str) -> bool {
    let all = words(s);
    all_of_them(&all, says_here(&all))
}

/// [`says_all`]; `here`: this room was said too.
pub(super) fn all_of_them(all: &[String], here: bool) -> bool {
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
pub(super) fn of_kind(quote: &[String], clause: &[String], domain: &str) -> bool {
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
pub(super) fn says_here(all: &[String]) -> bool {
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
pub(super) fn clauses(sentence: &str) -> Vec<(bool, Vec<String>)> {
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

pub(super) fn small(w: &str) -> bool {
    w != "my" && (intercom::SMALL.contains(&w) || is(SMALL, w))
}

/// The words of a name or of a quote that count: "in the kitchen" is "kitchen". "My room" is not
/// this one, nor is "di là" (Italian: over there).
pub(super) fn key(s: &str) -> Vec<String> {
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
pub(super) fn quoted(name: &str, quote: &[String]) -> bool {
    let name = key(name);
    !name.iter().all(|w| is_kind(w)) && name.iter().all(|w| quote.contains(w))
}

/// The words of a sentence, "%" and "°" too.
pub(super) fn heard(sentence: &str) -> Vec<String> {
    let s = sentence.replace("°C", "°").replace('%', " percent ");
    words(&s.replace(['°', 'º'], " degrees "))
}

/// A share or a temperature ends here: "percent", "per cento".
pub(super) fn percent(after: &[String]) -> bool {
    match after {
        [w, ..] if is(PERCENT, w) => true,
        [per, w, ..] => per == "per" && ["cento", "cent"].contains(&w.as_str()),
        _ => false,
    }
}

/// "The lights off, the lamp on": which of the two is for the name nobody can tell here.
fn both_ends(said: &[String]) -> bool {
    let has = |list: &str| said.iter().any(|w| is(list, w));
    ENDS.iter().any(|(on, off)| has(on) && has(off))
}

/// These words are a command of a domain, its time and its courtesies, and nothing else. A number,
/// or "day", is of a time or of a value that has begun ("at eight", "every day", "50 percent"), and
/// never by itself ("lamp two"). For a room its kind may be said ("the light in the kitchen"); for a
/// device that is another one, and only another kind may be there ("and close the blind").
fn only_a_command(said: &[String], domain: &str, room: bool) -> bool {
    let time = |w: &String| {
        is_time(w)
            || [DAY, NIGHT, WEEK, HOW_MUCH, PERCENT]
                .iter()
                .any(|l| is(l, w))
    };
    let days = |w: &String| [WEEKDAYS, WORKING_DAYS].iter().any(|l| is(l, w));
    let mut value = false;
    said.iter().enumerate().all(|(i, w)| {
        let after = &said[i + 1..];
        if is_kind(w) {
            value = false;
            let one = i > 0 && is(ABOUT, &said[i - 1]);
            return !one && is_kind_of(domain, w) == room;
        }
        if is(EACH, w) || w == "all" {
            let next = after.iter().position(|w| !small(w));
            value = next
                .is_some_and(|n| time(&after[n]) || days(&after[n]) || percent(&after[n + 1..]));
            // "All the lights in the kitchen", and not "all the lights ... the desk lamp".
            return value || (room && next.is_some_and(|n| is_kind(&after[n])));
        }
        if days(w) || percent(after) || [UNTIL, WHEN, OFTEN].iter().any(|l| is(l, w)) {
            value = true;
            return true;
        }
        if time(w) || (value && (is(AND, w) || is(ABOUT, w))) {
            return value;
        }
        if small(w) {
            return true;
        }
        value = false;
        [VERBS, COURTESY, PARTICLES, AND].iter().any(|l| is(l, w)) && !is(LEAVE, w)
            || (domain == "cover" && is(WAYS, w))
    })
}

/// The words are together in what was said, whatever the small ones between them, and the rest is
/// [`only_a_command`] for them, with nothing beside them that they may belong to.
pub(super) fn stand_alone(said: &Said, q: &[String], domain: &str, room: bool) -> bool {
    let sentence = said.find(q).unwrap_or_default();
    // "Yes, turn it off", after the sentence with the name.
    if sentence != said.text && !only_a_command(&heard(&said.text), domain, room) {
        return false;
    }
    let text = heard(sentence);
    let big = text.iter().enumerate().filter(|(_, w)| !small(w));
    let big: Vec<(usize, &String)> = big.collect();
    let (mut from, mut pieces) = (0, Vec::new());
    for t in big.windows(q.len().max(1)) {
        if t.iter().map(|(_, w)| *w).eq(q) {
            pieces.push(&text[from..t[0].0]);
            from = t[t.len() - 1].0 + 1;
        }
    }
    // "The light for the bed", "one of the kitchen", "the lamp bed".
    let of_it = |w: Option<&String>, lists: &[&str]| {
        w.is_some_and(|w| (!room && is_kind(w)) || lists.iter().any(|l| is(l, w)))
    };
    let before = |p: &&[String]| of_it(p.iter().rev().find(|w| !small(w)), &[UNTIL, ABOUT]);
    let after = |p: &&[String]| of_it(p.iter().find(|w| !small(w)), &[]);
    if pieces.is_empty() || pieces.iter().any(before) {
        return false;
    }
    pieces.push(&text[from..]);
    !pieces[1..].iter().any(after)
        && !both_ends(&pieces.concat())
        && pieces.iter().all(|p| only_a_command(p, domain, room))
}

/// One after the other in the text.
pub(super) fn has_run(text: &[String], run: &[String]) -> bool {
    !run.is_empty() && text.windows(run.len()).any(|t| t == run)
}

/// Without the kind: "the kitchen lights" are of the kitchen.
pub(super) fn place(key: &[String]) -> String {
    let place = key.iter().map(String::as_str).filter(|w| !is_kind(w));
    place.collect::<Vec<_>>().join(" ")
}

pub(super) fn is_here(s: &str) -> bool {
    let k = key(s);
    !k.is_empty() && k.iter().all(|w| is(HERE, w)) && !is_house(s)
}

/// The whole house, as a model says it ("whole house", "tutta la casa", "alle Zimmer").
pub(super) fn is_house(area: &str) -> bool {
    let house = |w: &String| is_kind(w) || [ALL, EACH, ROOMS, HERE].iter().any(|l| is(l, w));
    intercom::everyone(area) || (says_all(area) && key(area).iter().all(house))
}
