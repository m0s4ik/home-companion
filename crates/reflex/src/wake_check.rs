// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The second check of a wake word detection: the small wake word model also fires on ordinary
//! speech in the room, so the audio that woke the character is decoded once more by Vosk against
//! a grammar made of the wake phrase alone (the whole phrase, the name, anything else as `[unk]`).
//! The detection stands when the name is heard.
//!
//! Measured on the ThinkSmart View's recordings (16/11/2026, "okay alfred", the last 2 s before
//! the detection, vosk-model-small-it): 44 of 44 real wakes kept, 45 of 50 false ones dropped;
//! the English model gave the same.
//!
//! Those were said close by. Said softly or from afar the same words often decode to nothing at
//! all, so an audio without the name is decoded once more made louder ([`louder`]), and then the
//! whole phrase is wanted ([`heard_phrase`]): the name alone lets several times as many false
//! wakes through. Measured on 28/12/2026 in docs/design.md, section 5.

/// Seconds of audio before the detection that are checked (1.5-2.5 s gave the same results;
/// 1 s lost real wakes, 3.5 s let more false ones through).
pub const AUDIO_S: f32 = 2.0;

/// The phrase as the grammar has it: lower case, single spaces.
pub fn normalize(phrase: &str) -> String {
    phrase
        .split_whitespace()
        .map(|w| w.to_lowercase())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The name: the phrase's last word ("alfred" in "okay alfred").
pub fn name(phrase: &str) -> String {
    normalize(phrase)
        .rsplit(' ')
        .next()
        .unwrap_or_default()
        .to_string()
}

/// Vosk's grammar for the check: the whole phrase, the name alone, anything else.
pub fn grammar_json(phrase: &str) -> String {
    let (p, n) = (normalize(phrase), name(phrase));
    let mut list = vec![p.clone()];
    if n != p {
        list.push(n);
    }
    list.push("[unk]".into());
    serde_json::to_string(&list).unwrap_or_else(|_| "[]".into())
}

/// Every word of the phrase is in the model's vocabulary (`in_vocabulary`); otherwise Vosk drops
/// it from the grammar and the check would refuse every wake.
pub fn known(phrase: &str, in_vocabulary: impl Fn(&str) -> bool) -> bool {
    let p = normalize(phrase);
    !p.is_empty() && p.split(' ').all(in_vocabulary)
}

/// The check's text has the name in it.
pub fn heard_name(phrase: &str, text: &str) -> bool {
    let n = name(phrase);
    !n.is_empty() && text.split_whitespace().any(|w| w.eq_ignore_ascii_case(&n))
}

/// The loudness of the second decoding: the audio's loudest 0.1 s, in dBFS. With -10 more false
/// wakes pass, with -20 fewer real ones; no big difference.
const LOUD_DB: f32 = -15.0;
/// At most this much louder (40 dB): below, there is only the microphone's own noise.
const MAX_GAIN: f32 = 100.0;

/// The audio of a detection in which the name was not heard, made louder for a second decoding.
/// None when it is loud already (it would decode the same), and for a phrase of one word, which
/// has nothing but the name to be recognized by.
pub fn louder(phrase: &str, samples: &[i16]) -> Option<Vec<i16>> {
    const FRAME: usize = crate::vad::FRAME;
    if name(phrase) == normalize(phrase) {
        return None;
    }
    let mut power: Vec<f32> = samples
        .chunks_exact(FRAME)
        .map(|f| f.iter().map(|&x| (x as f32).powi(2)).sum::<f32>() / FRAME as f32)
        .collect();
    power.sort_by(|a, b| b.total_cmp(a));
    power.truncate(5);
    let rms = (power.iter().sum::<f32>() / power.len().max(1) as f32).sqrt();
    let gain = (32768.0 * 10f32.powf(LOUD_DB / 20.0) / rms.max(1.0)).min(MAX_GAIN);
    (gain > 1.0).then(|| samples.iter().map(|&x| (x as f32 * gain) as i16).collect())
}

/// The text is the phrase, whole and alone: what the louder decoding has to hear.
pub fn heard_phrase(phrase: &str, text: &str) -> bool {
    !text.trim().is_empty() && normalize(text) == normalize(phrase)
}

/// The whole phrase is in the text, among other words or not: for a detection over the character's
/// own voice, in which the name alone is found much more often.
pub fn holds_phrase(phrase: &str, text: &str) -> bool {
    let (p, t) = (normalize(phrase), normalize(text));
    !p.is_empty() && format!(" {t} ").contains(&format!(" {p} "))
}

/// The check heard words that are not the phrase's: somebody was talking.
pub fn other_words(text: &str) -> bool {
    text.split_whitespace().any(|w| w == "[unk]")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_phrase_among_other_words() {
        for yes in ["okay alfred", "[unk] Okay  Alfred [unk]"] {
            assert!(holds_phrase("Okay Alfred", yes), "{yes}");
        }
        for no in ["", "alfred", "okay", "alfred okay", "okay [unk] alfred"] {
            assert!(!holds_phrase("Okay Alfred", no), "{no}");
        }
        assert!(!holds_phrase("", "okay"));
    }

    #[test]
    fn grammar_has_the_phrase_the_name_and_the_rest() {
        assert_eq!(
            grammar_json("Okay  Alfred"),
            r#"["okay alfred","alfred","[unk]"]"#
        );
        assert_eq!(grammar_json("alfred"), r#"["alfred","[unk]"]"#);
    }

    #[test]
    fn the_name_is_the_last_word() {
        assert_eq!(name("okay alfred"), "alfred");
        assert_eq!(name("hey  Jarvis "), "jarvis");
        assert_eq!(name(""), "");
    }

    #[test]
    fn heard_only_with_the_name() {
        assert!(heard_name("okay alfred", "okay alfred"));
        assert!(heard_name("okay alfred", "alfred"));
        assert!(heard_name("okay alfred", "alfred okay alfred"));
        assert!(!heard_name("okay alfred", "okay"));
        assert!(!heard_name("okay alfred", ""));
        assert!(!heard_name("okay alfred", "alfredo"));
        assert!(!heard_name("", "alfred"));
    }

    #[test]
    fn the_phrase_is_heard_whole_and_alone() {
        assert!(heard_phrase("Okay Alfred", "okay alfred"));
        for t in ["alfred", "okay", "", "okay alfred [unk]", "alfred okay"] {
            assert!(!heard_phrase("okay alfred", t), "{t:?}");
        }
        assert!(!heard_phrase("", ""));
    }

    #[test]
    fn a_soft_audio_is_made_louder() {
        let tone = |amp: f32| -> Vec<i16> {
            let at = |i: usize| ((i as f32 * 0.2).sin() * amp) as i16;
            (0..32_000)
                .map(|i| if i < 16_000 { at(i) / 8 } else { at(i) })
                .collect()
        };
        let rms = |s: &[i16]| {
            let e = s.iter().map(|&x| (x as f64).powi(2)).sum::<f64>() / s.len() as f64;
            10.0 * (e / 32768f64.powi(2)).log10()
        };
        let soft = louder("okay alfred", &tone(300.0)).unwrap();
        assert_eq!(soft.len(), 32_000);
        assert!((rms(&soft[16_000..]) - LOUD_DB as f64).abs() < 0.2);
        // Loud peaks are cut, not wrapped around.
        let mut click = vec![100i16; 32_000];
        click[0] = 30_000;
        click[1] = -30_000;
        let l = louder("okay alfred", &click).unwrap();
        assert!(l[0] > 30_000 && l[1] < -30_000);
        // The microphone's own noise stays far from a voice.
        assert_eq!(louder("okay alfred", &[1; 32_000]).unwrap()[0], 100);
        // Loud already; the name alone; too little audio.
        assert_eq!(louder("okay alfred", &tone(20_000.0)), None);
        assert_eq!(louder("alfred", &tone(300.0)), None);
        assert!(louder("okay alfred", &[]).is_none_or(|l| l.is_empty()));
    }

    #[test]
    fn other_words_are_told_from_nothing_heard() {
        assert!(other_words("okay [unk]"));
        assert!(!other_words("okay"));
        assert!(!other_words(""));
    }

    #[test]
    fn known_needs_every_word() {
        let vocab = |w: &str| ["okay", "alfred"].contains(&w);
        assert!(known("Okay Alfred", vocab));
        assert!(!known("hey alfred", vocab));
        assert!(!known("", vocab));
    }
}
