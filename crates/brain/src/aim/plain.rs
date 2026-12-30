// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! A sentence that is only "turn on" or "turn off" and what to turn on or off, in Italian and
//! English: the brain can do it by itself, without waiting for the model (agent/direct.rs). A word
//! more, a question, two commands, another language: None, and the model does it.

use super::words::{ARTICLES, LIGHT, is, is_kind, key, small};
use crate::intercom::words;

/// Before the verb: "Alfred, please turn on…".
const BEFORE: &str = "alfred ehi hey ok okay mi please";
/// After the rest of the command: "… now, thanks".
const AFTER: &str = "alfred grazie ora adesso subito please now thanks";
/// Before or after, in two words.
const COURTESIES: [[&str; 2]; 4] = [
    ["per", "favore"],
    ["per", "piacere"],
    ["per", "cortesia"],
    ["thank", "you"],
];

/// What a sentence does not end with, unless it was cut ("turn on the light in"); beside the
/// small words.
const GOES_ON: &str = "per e o fra tra tranne con for and or until with except";

const ON: &str = "accendi accendere accenda accendimi";
const OFF: &str = "spegni spegnere spenga spegnimi";

#[derive(Debug, Clone, PartialEq)]
pub struct Plain {
    /// `turn_on` or `turn_off`.
    pub service: &'static str,
    /// The words for the device or the room, all of them.
    pub place: String,
    /// They are only "the light": this room's.
    pub here: bool,
}

impl Plain {
    pub fn of(text: &str) -> Option<Plain> {
        if text.contains('?') {
            return None;
        }
        let all = words(text);
        let mut rest = all.as_slice();
        let two = |a: &str, b: &str| COURTESIES.contains(&[a, b]);
        loop {
            rest = match rest {
                [a, b, more @ ..] if two(a, b) => more,
                [w, more @ ..] if is(BEFORE, w) => more,
                _ => break,
            };
        }
        loop {
            rest = match rest {
                [more @ .., a, b] if two(a, b) => more,
                [more @ .., w] if is(AFTER, w) => more,
                _ => break,
            };
        }
        let (service, place) = command(rest)?;
        if place.last().is_some_and(|w| small(w) || is(GOES_ON, w)) {
            return None;
        }
        let named = match place {
            [article, more @ ..] if is(ARTICLES, article) => more,
            all => all,
        };
        let here = matches!(named, [w] if is(LIGHT, w));
        let place = place.join(" ");
        // "The light over there": its words name nothing here ([`key`]), and it is not this room's.
        (here || !key(&place).iter().all(|w| is_kind(w))).then_some(Plain {
            service,
            place,
            here,
        })
    }

    /// They are the light, the lights of this room, and nothing else: not "the light at eight".
    /// Without "the light" they may be anything there: "turn on the kitchen".
    pub fn is_light_of(&self, room: &str) -> bool {
        let mut place = key(&self.place);
        let all = place.len();
        place.retain(|w| !is(LIGHT, w));
        place.len() < all && !place.is_empty() && place == key(room)
    }

    /// They are the whole of this name.
    pub fn is_name(&self, name: &str) -> bool {
        key(name) == key(&self.place)
    }

    /// Something the user wants remembered speaks of it ("when I say the light I mean the floor
    /// lamp"): the model knows what they mean.
    pub fn is_in(&self, fact: &str) -> bool {
        let fact = words(fact);
        key(&self.place).iter().all(|w| fact.contains(w))
    }
}

/// The verb, in one of its two ends, and the rest.
fn command(said: &[String]) -> Option<(&'static str, &[String])> {
    let service = |w: &str| match w {
        "on" => Some("turn_on"),
        "off" => Some("turn_off"),
        _ => None,
    };
    let (verb, rest) = said.split_first()?;
    let (service, place) = match verb.as_str() {
        v if is(ON, v) => ("turn_on", rest),
        v if is(OFF, v) => ("turn_off", rest),
        "turn" | "switch" => match rest {
            [end, place @ ..] if service(end).is_some() => (service(end)?, place),
            [place @ .., end] => (service(end)?, place),
            [] => return None,
        },
        _ => return None,
    };
    (!place.is_empty()).then_some((service, place))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_command_and_its_place() {
        for (text, service, place, here) in [
            ("Accendi la luce prova.", "turn_on", "la luce prova", false),
            ("Spegni la luce, per favore", "turn_off", "la luce", true),
            (
                "Alfred, per favore accendi le luci!",
                "turn_on",
                "le luci",
                true,
            ),
            (
                "Mi accendi la luce in cucina, grazie",
                "turn_on",
                "la luce in cucina",
                false,
            ),
            ("Turn on the light", "turn_on", "the light", true),
            (
                "Please turn the test lamp off now, thank you.",
                "turn_off",
                "the test lamp",
                false,
            ),
            (
                "Switch off the kitchen lights",
                "turn_off",
                "the kitchen lights",
                false,
            ),
        ] {
            let want = Plain {
                service,
                place: place.into(),
                here,
            };
            assert_eq!(Plain::of(text), Some(want), "{text}");
        }
    }

    #[test]
    fn anything_else_is_the_models() {
        for text in [
            "",
            "Accendi",
            "Turn on",
            "Turn the light",
            "Non accendere la luce",
            "Puoi accendere la luce?",
            "Accendi la luce?",
            "Accendila",
            "Accendi la luce per",
            "Accendi la luce prova e",
            "Turn on the light in the",
            "Accendi la lampada",
            "Accendi la luce di là",
            "Hai acceso la luce",
            "La luce prova",
            "Chiudi la tapparella",
            "Mach das Licht an",
        ] {
            assert_eq!(Plain::of(text), None, "{text}");
        }
    }
}
