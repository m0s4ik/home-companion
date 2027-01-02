// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;

struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1 << 23) as f32 - 1.0
    }
}

/// A sound like a voice: noise through a low-pass, louder and softer four times a second.
fn sound(n: usize, seed: u32, level: f32) -> Vec<f32> {
    let (mut noise, mut low) = (Noise(seed), 0.0);
    (0..n)
        .map(|i| {
            low += 0.4 * (noise.next() - low);
            let beat = (i as f32 / 16_000.0 * 4.0 * std::f32::consts::TAU).sin();
            low * level * (0.55 + 0.45 * beat)
        })
        .collect()
}

/// A room: the sound after 5 ms, then a tail that dies out in about 80 ms.
fn room(x: &[f32], seed: u32) -> Vec<f32> {
    let mut noise = Noise(seed);
    let path: Vec<f32> = (0..1280)
        .map(|i| {
            if i < 80 {
                0.0
            } else {
                noise.next() * 0.2 * (-((i - 80) as f32) / 250.0).exp()
            }
        })
        .collect();
    (0..x.len())
        .map(|i| {
            path.iter()
                .take(i + 1)
                .enumerate()
                .map(|(k, h)| h * x[i - k])
                .sum()
        })
        .collect()
}

fn run(f: &mut EchoFilter, mic: &[f32], reference: &[f32]) -> Vec<f32> {
    let mut all = Vec::new();
    for (m, r) in mic.chunks_exact(N).zip(reference.chunks_exact(N)) {
        let mut out = [0.0; N];
        f.process(m.try_into().unwrap(), r.try_into().unwrap(), &mut out);
        all.extend(out);
    }
    all
}

fn db(a: &[f32], b: &[f32]) -> f32 {
    10.0 * (energy(a) / energy(b)).log10()
}

fn add(a: &[f32], b: &[f32]) -> Vec<f32> {
    a.iter().zip(b).map(|(a, b)| a + b).collect()
}

#[test]
fn it_takes_its_own_sound_away() {
    let x = sound(16_000 * 12, 1, 8000.0);
    let mic = room(&x, 2);
    let out = run(&mut EchoFilter::new(), &mic, &x);
    let gone = db(&mic[160_000..], &out[160_000..]);
    assert!(gone > 15.0, "{gone} dB");
}

#[test]
fn a_voice_in_the_room_passes_as_it_is() {
    let x = sound(16_000 * 14, 1, 8000.0);
    let echo = room(&x, 2);
    let mut voice = vec![0.0; x.len()];
    voice[176_000..208_000].copy_from_slice(&sound(32_000, 9, 1500.0));
    let out = run(&mut EchoFilter::new(), &add(&echo, &voice), &x);
    let said = 176_000..208_000;
    let wrong: Vec<f32> = out[said.clone()]
        .iter()
        .zip(&voice[said.clone()])
        .map(|(o, v)| o - v)
        .collect();
    // What is added to the voice, or missing from it, is well below it; without the filter the echo is
    // above it.
    assert!(
        db(&voice[said.clone()], &wrong) > 6.0,
        "{}",
        db(&voice[said.clone()], &wrong)
    );
    assert!(db(&voice[said.clone()], &echo[said]) < 0.0);
}

#[test]
fn a_voice_alone_is_not_touched() {
    let voice = sound(64_000, 9, 1500.0);
    let out = run(&mut EchoFilter::new(), &voice, &vec![0.0; 64_000]);
    assert_eq!(out, voice);
}

#[test]
fn it_never_makes_things_louder() {
    // Pure tones that come and go, the worst to learn from, and a path that changes half way.
    let n = 16_000 * 20;
    let x: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / 16_000.0;
            let note = [220.0, 277.2, 329.6, 440.0][(t * 2.0) as usize % 4];
            let on = if (t * 2.0).fract() < 0.7 { 1.0 } else { 0.0 };
            on * 6000.0 * (t * note * std::f32::consts::TAU).sin()
        })
        .collect();
    let (one, other) = (room(&x, 2), room(&x, 77));
    let mic = [&one[..n / 2], &other[n / 2..]].concat();
    let out = run(&mut EchoFilter::new(), &mic, &x);
    for (i, (m, o)) in mic
        .chunks_exact(8000)
        .zip(out.chunks_exact(8000))
        .enumerate()
    {
        let more = db(o, m);
        assert!(more < 3.0, "half second {i}: {more} dB more");
    }
    let gone = db(&mic[n - 32_000..], &out[n - 32_000..]);
    assert!(gone > 6.0, "{gone} dB at the end");
}

#[test]
fn it_learns_again_after_nonsense() {
    let x = sound(16_000 * 10, 1, 8000.0);
    let mic = room(&x, 2);
    let mut f = EchoFilter::new();
    let mut out = [0.0; N];
    f.process(&[f32::NAN; N], &[f32::INFINITY; N], &mut out);
    for _ in 0..PARTS + 1 {
        f.process(&[0.0; N], &[0.0; N], &mut out);
    }
    let out = run(&mut f, &mic, &x);
    assert!(out.iter().all(|s| s.is_finite()));
    assert!(db(&mic[128_000..], &out[128_000..]) > 12.0);
}

#[test]
fn the_reference_is_read_by_frame() {
    let r = Reference::new();
    let stereo: Vec<i16> = (1..=960).flat_map(|i| [i, -1]).collect();
    r.write(0, &stereo, 2);
    // The pcm was closed for a while.
    r.write(5000, &stereo, 2);
    let mut got = [0.0; 4];
    r.read(-2, &mut got);
    assert_eq!(got, [0.0, 0.0, 1.0, 2.0]);
    r.read(958, &mut got);
    assert_eq!(got, [959.0, 960.0, 0.0, 0.0]);
    r.read(4998, &mut got);
    assert_eq!(got, [0.0, 0.0, 1.0, 2.0]);
    r.read(5958, &mut got);
    assert_eq!(got, [959.0, 960.0, 0.0, 0.0]);
    // Gone by now.
    r.write(5960 + KEPT as u64, &stereo, 2);
    r.read(5000, &mut got);
    assert_eq!(got, [0.0; 4]);
}

#[test]
fn the_low_pass_keeps_the_voice_and_cuts_what_would_fold() {
    let h = low_pass(3);
    let gain = |hz: f32| {
        let w = std::f32::consts::TAU * hz / 48_000.0;
        let sum: f32 = h
            .iter()
            .enumerate()
            .map(|(i, h)| h * (w * (i as f32 - TAPS as f32)).cos())
            .sum();
        20.0 * sum.abs().max(1e-6).log10()
    };
    assert!(
        gain(300.0).abs() < 0.2 && gain(5500.0).abs() < 1.0,
        "{} {}",
        gain(300.0),
        gain(5500.0)
    );
    assert!(gain(10_000.0) < -35.0, "{}", gain(10_000.0));
}

#[test]
fn the_alignment_stands_late_threads_and_moves_when_sound_is_lost() {
    let mut a = Alignment::new(288);
    // A thread is late by up to 20 ms, and on time now and then.
    let late = |i: i64| [900, 300, 0, 620, 40][i as usize % 5];
    let moves =
        |a: &mut Alignment, from: i64, n: i64| (0..n).filter(|i| a.note(from + late(*i))).count();
    assert_eq!(moves(&mut a, 5000, FIRST_WINDOW as i64), 1);
    assert_eq!(a.offset, Some(5000));
    assert_eq!(moves(&mut a, 5000, 2000), 0);
    // A little further off: not worth learning again. A period lost: it is.
    assert_eq!(moves(&mut a, 5200, 200), 0);
    assert_eq!(moves(&mut a, 5960, 200), 1);
    assert_eq!(a.offset, Some(5960));
    // The pcm was closed: nothing is known, then soon again.
    a.lost();
    assert_eq!(a.offset, None);
    assert_eq!(moves(&mut a, 100, FIRST_WINDOW as i64), 1);
    assert_eq!(a.offset, Some(100));
}

#[test]
fn a_frame_without_the_echo_is_the_clean_one_where_there_is_one() {
    use crate::{CaptureFrame, Level};
    let (loud, soft): (Vec<i16>, Vec<i16>) = (vec![8000; N], vec![80; N]);
    let frame = |clean: Option<&Vec<i16>>| CaptureFrame {
        samples: loud.as_slice().into(),
        index: 7,
        level: Level::of(&loud),
        clean: clean.map(|c| c.as_slice().into()),
    };
    let f = frame(Some(&soft)).without_echo();
    assert_eq!(
        (&f.samples[..], f.index, f.level),
        (&soft[..], 7, Level::of(&soft))
    );
    assert_eq!(f.for_wake(), &soft[..]);
    let f = frame(None).without_echo();
    assert_eq!((&f.samples[..], f.level), (&loud[..], Level::of(&loud)));
}
