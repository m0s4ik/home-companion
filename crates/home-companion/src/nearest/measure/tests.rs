// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The score on the recordings of `crates/wakeword/fixtures`, with noise and music made here.

use super::*;
use std::path::Path;

const RATE: f64 = 16_000.0;

/// splitmix64: the same noise at every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// A room: noise at `dbfs`, a little darker than white.
fn noise(seed: u64, n: usize, dbfs: f32) -> Vec<f64> {
    let mut r = Rng(seed);
    let mut last = 0.0;
    let raw: Vec<f64> = (0..n)
        .map(|_| {
            last = 0.6 * last + (r.next() - 0.5);
            last
        })
        .collect();
    at_level(raw, dbfs)
}

/// Music: a bass, a chord that changes every half second, and a beat every quarter.
fn music(n: usize, dbfs: f32) -> Vec<f64> {
    let mut r = Rng(7);
    let raw = (0..n)
        .map(|i| {
            let t = i as f64 / RATE;
            let bar = (t * 2.0) as usize;
            let root = [220.0, 174.6, 196.0, 164.8][bar % 4];
            let tone = |f: f64| (t * f * std::f64::consts::TAU).sin();
            let held = (-(t * 2.0).fract() * 1.5).exp();
            let beat = (-(t * 4.0).fract() * 12.0).exp();
            tone(root / 2.0)
                + held * (tone(root) + tone(root * 1.26) + tone(root * 1.5))
                + beat * 3.0 * (r.next() - 0.5)
        })
        .collect();
    at_level(raw, dbfs)
}

/// The mean level of all of it brought to `dbfs`.
fn at_level(mut v: Vec<f64>, dbfs: f32) -> Vec<f64> {
    let p = v.iter().map(|x| x * x).sum::<f64>() / v.len() as f64;
    let g = (power(dbfs) / p).sqrt();
    v.iter_mut().for_each(|x| *x *= g);
    v
}

fn mix(parts: &[&[f64]], gain: f64) -> Vec<i16> {
    (0..parts[0].len())
        .map(|i| (parts.iter().map(|p| p[i]).sum::<f64>() * gain).round() as i16)
        .collect()
}

struct Word {
    name: String,
    /// As recorded, and where the wake word was detected in it.
    speech: Vec<f64>,
    end: usize,
}

const QUIET_ROOM: f32 = -60.0;

fn detector() -> wakeword::Detector {
    let model = wakeword::Model::load(
        &character::repo_characters().join("alfred/wakeword/okay_alfred.json"),
    )
    .unwrap();
    wakeword::Detector::new(&model, &wakeword::DetectorConfig::default()).unwrap()
}

/// Where the wake word is detected (samples, at the end of a frame).
fn detected(samples: &[i16]) -> Option<usize> {
    let mut d = detector();
    samples
        .chunks_exact(FRAME)
        .enumerate()
        .find_map(|(i, c)| d.feed(c).unwrap().map(|_| (i + 1) * FRAME))
}

/// The fixtures that wake the device in a quiet room (looked for once).
fn words() -> &'static [Word] {
    static WORDS: std::sync::OnceLock<Vec<Word>> = std::sync::OnceLock::new();
    WORDS.get_or_init(find_words)
}

fn find_words() -> Vec<Word> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../wakeword/fixtures/alfred");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    let out: Vec<Word> = files
        .iter()
        .filter_map(|f| {
            let speech: Vec<f64> = wakeword::wav::read_16k(f, None)
                .unwrap()
                .iter()
                .map(|&x| x as f64)
                .collect();
            let n = noise(1, speech.len(), QUIET_ROOM);
            Some(Word {
                name: f.file_stem()?.to_string_lossy().into_owned(),
                end: detected(&mix(&[&speech, &n], 1.0))?,
                speech,
            })
        })
        .collect();
    assert!(out.len() >= 3, "too few fixtures wake the device");
    out
}

/// The room's level as the wake word thread has it, after half a minute of `samples`.
fn room_of(samples: &[i16]) -> Option<f32> {
    let mut r = RoomFloor::default();
    for f in samples.chunks_exact(FRAME) {
        r.push(audio::Level::of(f).rms_dbfs, false);
    }
    r.dbfs()
}

fn last_2s(samples: &[i16], end: usize) -> &[i16] {
    &samples[end.saturating_sub(32_000)..end]
}

fn quiet_room(gain: f64) -> Option<f32> {
    room_of(&mix(&[&noise(2, 30 * 16_000, QUIET_ROOM)], gain))
}

#[test]
fn the_microphones_gain_does_not_count() {
    // A microphone better than the noise at every gain tried, and a word that is not cut at four
    // times its level (one that is loses about 1 dB: the microphone was too loud, not the measure).
    let cal = MicCal {
        floor_dbfs: -90.0,
        ..MicCal::default()
    };
    for w in words() {
        let n = noise(1, w.speech.len(), QUIET_ROOM);
        let soft: Vec<f64> = w.speech.iter().map(|x| x / 5.0).collect();
        let at = |gain: f64| {
            let s = mix(&[&soft, &n], gain);
            assert!(!s.contains(&i16::MAX), "cut");
            score(last_2s(&s, w.end), quiet_room(gain), false, &cal)
        };
        let one = at(1.0);
        for gain in [0.25, 4.0] {
            let s = at(gain);
            assert!(
                (s.db() - one.db()).abs() <= 0.5,
                "{}: {s:?} {one:?}",
                w.name
            );
        }
    }
}

#[test]
fn a_softer_word_scores_as_much_less() {
    let cal = MicCal::default();
    for w in words() {
        let n = noise(1, w.speech.len(), QUIET_ROOM);
        let at = |down: i32| {
            let g = 10f64.powf(-down as f64 / 20.0);
            let soft: Vec<f64> = w.speech.iter().map(|x| x * g).collect();
            let s = mix(&[&soft, &n], 1.0);
            score(last_2s(&s, w.end), quiet_room(1.0), false, &cal).db()
        };
        let full = at(0);
        let off: Vec<f32> = (3..=21)
            .step_by(3)
            .map(|d| full - at(d) - d as f32)
            .collect();
        assert!(off.iter().all(|o| o.abs() <= 2.0), "{}: {off:?}", w.name);
    }
}

/// The device's own music, taken out of the word: the loudest moments of the word less the loudest
/// ones before it. How far that is from the score without music, in dB, where the wake word was
/// still detected, over 88 mixes a line (30/12/2026; "talk": people talking on the radio):
///
/// | | detected | lowest | median | highest |
/// |---|---|---|---|---|
/// | music, 10 dB under the word | 55 | -13.3 | -0.3 | 0.3 |
/// | talk, 10 dB under | 50 | -6.3 | -2.4 | 1.0 |
/// | noise, 10 dB under | 64 | -0.3 | 0.0 | 0.1 |
/// | music, as loud | 5 | -9.5 | -2.1 | -0.2 |
/// | talk, as loud | 7 | -6.1 | -5.6 | 6.2 |
/// | talk, 5 dB louder | 4 | -2.8 | -2.3 | -1.9 |
///
/// Louder than that, nothing was detected. It errs down but for one of 185 (the 6.2), so nothing
/// more is taken from it. The quietest fifth of the audio in place of what was before the word gave
/// up to 9 dB too much with talk.
#[test]
fn the_devices_own_music_does_not_raise_the_score() {
    let cal = MicCal::default();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../wakeword/fixtures/negatives");
    let talk: Vec<f64> = ["fuori1", "fuori2", "fuori3", "ora"]
        .iter()
        .flat_map(|f| wakeword::wav::read_16k(&dir.join(f).with_extension("wav"), None).unwrap())
        .map(|x| x as f64)
        .collect();
    for w in words() {
        let len = w.speech.len();
        let n = noise(1, len, QUIET_ROOM);
        let speech: Vec<f64> = w.speech.iter().map(|x| x / 2.0).collect();
        let under = |m: &[f64], playing| {
            let s = mix(&[&speech, &n, m], 1.0);
            score(last_2s(&s, w.end), quiet_room(1.0), playing, &cal)
        };
        let alone = under(&vec![0.0; len], false);
        let talking = |l| at_level(talk.iter().cycle().take(len).copied().collect(), l);
        let soft = alone.word - 10.0;
        for m in [music(len, soft), noise(9, len, soft), talking(soft)] {
            let s = under(&m, true);
            let off = s.db() - alone.db();
            assert!((-7.0..=1.5).contains(&off), "{}: {off:.1} {s:?}", w.name);
            assert_eq!(s.flags, PLAYING);
        }
        // Nothing really plays: the same.
        let silent = under(&vec![0.0; len], true);
        assert!((silent.db() - alone.db()).abs() < 0.2, "{silent:?}");
    }
}

#[test]
fn silence_and_short_audio_give_a_number() {
    let cal = MicCal::default();
    for (samples, room) in [
        (vec![], None),
        (vec![0; 100], Some(-120.0)),
        (vec![0; 32_000], None),
        (vec![i16::MIN; 32_000], Some(f32::NEG_INFINITY)),
        (vec![5; 700], Some(f32::NAN)),
    ] {
        let s = score(&samples, room, true, &cal);
        assert_eq!(s.db10, 0, "{s:?}");
        assert!(s.word.is_finite() && s.now.is_finite(), "{s:?}");
    }
    // As loud as it can be over nothing: the highest score, no more.
    let mut loud = vec![0i16; 32_000];
    for (i, x) in loud[28_000..].iter_mut().enumerate() {
        *x = if i % 2 == 0 { i16::MAX } else { i16::MIN };
    }
    assert_eq!(score(&loud, None, false, &cal).db10, SCORE_MAX);
}

#[test]
fn the_kind_of_microphone_counts() {
    let w = &words()[0];
    let n = noise(1, w.speech.len(), QUIET_ROOM);
    let s = mix(&[&w.speech, &n], 1.0);
    let of = |cal: MicCal| score(last_2s(&s, w.end), Some(-70.0), false, &cal);
    let plain = of(MicCal::default());
    assert_eq!(plain.room, -70.0);
    let cal = MicCal {
        floor_dbfs: -65.0,
        offset_db: 2.0,
        agc: true,
    };
    let s = of(cal);
    assert_eq!((s.room, s.flags), (-65.0, AGC));
    assert!((plain.db10 - s.db10 - 30).abs() <= 1, "{plain:?} {s:?}");
}

/// `seconds` seconds of frames at `level`, but the first of each at `first`.
fn hear(r: &mut RoomFloor, seconds: usize, level: f32, first: f32, playing: bool) {
    for i in 0..seconds * SECOND as usize {
        let l = if i % SECOND as usize == 0 {
            first
        } else {
            level
        };
        r.push(l, playing);
    }
}

#[test]
fn the_rooms_level_is_its_quiet_moments_and_not_the_music() {
    let mut r = RoomFloor::default();
    assert_eq!(r.dbfs(), None);
    // People talk: the pauses count.
    hear(&mut r, 5, -30.0, -58.0, false);
    assert_eq!(r.dbfs(), Some(-58.0));
    // The device plays for a minute, and the last second of it only in part.
    hear(&mut r, 60, -20.0, -20.0, true);
    r.push(-20.0, true);
    for _ in 1..SECOND {
        r.push(-50.0, false);
    }
    // The microphone switched off gives zeros.
    hear(&mut r, 60, -120.0, -120.0, false);
    assert_eq!(r.dbfs(), Some(-58.0));
    // Another room: after half a minute only that.
    hear(&mut r, 14, -45.0, -45.0, false);
    assert_eq!(r.dbfs(), Some(-45.0));
    hear(&mut r, 30, -40.0, -40.0, false);
    assert_eq!(r.dbfs(), Some(-40.0));
    assert_eq!(r.seconds.len(), SECONDS);
}
