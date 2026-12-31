// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Small things done to words, shared by the reflexes, the body and the brain.

/// A lower case letter without its accent; any other character as it is.
pub fn unaccented(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ä' | 'ã' | 'å' => 'a',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ò' | 'ó' | 'ô' | 'ö' | 'õ' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        c => c,
    }
}

/// Lower case, no accents, letters and digits only: the words of `s`. An accent written on its own
/// ("u" and a diaeresis) goes too.
pub fn words(s: &str) -> Vec<String> {
    let folded: String = s
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '\u{300}'..='\u{36f}'))
        .map(|c| match unaccented(c) {
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    folded.split_whitespace().map(String::from).collect()
}

/// One line: line breaks and tabs become spaces, other control characters and the bidirectional
/// overrides go, spaces are squeezed. None when nothing is left, or more than `max` characters.
pub fn one_line(text: &str, max: usize) -> Option<String> {
    let mut out = String::new();
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if c.is_control()
            || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}')
        {
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    (1..=max).contains(&out.chars().count()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_lose_case_accents_and_punctuation() {
        assert_eq!(words("  Città, ALTA: n.2 "), ["citta", "alta", "n", "2"]);
        assert_eq!(words("Bu\u{308}ro São"), ["buro", "sao"]);
        assert!(words("…").is_empty());
    }

    #[test]
    fn one_line_is_one_line() {
        let text = " a\n\tb\u{202e}\u{7}  c ";
        assert_eq!(one_line(text, 5).as_deref(), Some("a b c"));
        assert_eq!(one_line(text, 4), None);
        assert_eq!(one_line(" \n\u{200e}", 5), None);
    }
}
