// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The echo filter on the running threads: a microphone that hears, a little later and softer, what is
//! played. Paced like a card; nothing is opened.

mod common;

use audio::{Audio, AudioConfig, Backend, Clip, Level, wav};
use std::time::{Duration, Instant};

/// Noise, louder and softer, at 16 kHz.
fn sound(seconds: usize) -> Vec<i16> {
    let (mut seed, mut low) = (7u32, 0.0f32);
    (0..seconds * 16_000)
        .map(|i| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            low += 0.3 * ((seed >> 8) as f32 / (1 << 23) as f32 - 1.0 - low);
            let beat = (i as f32 / 16_000.0 * 3.0 * std::f32::consts::TAU).sin();
            (low * 9000.0 * (0.6 + 0.4 * beat)) as i16
        })
        .collect()
}

#[test]
fn the_wake_word_frames_are_without_what_is_played() {
    let dir = std::env::temp_dir().join(format!("audio-echo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (played, heard) = (dir.join("played.wav"), dir.join("heard.wav"));
    let x = sound(9);
    wav::write_mono(&played, 16_000, &x).unwrap();
    // It begins 0.5 s into the output, and the microphone hears it 60 ms later at a third. After it, silence.
    let mut mic = vec![0i16; 8960];
    mic.extend(x.iter().map(|s| s / 3));
    wav::write_mono(&heard, 16_000, &mic).unwrap();

    let cfg = AudioConfig {
        backend: Backend::File {
            capture: Some(heard),
            playback: None,
            realtime: true,
        },
        capture_channels: 1,
        echo_filter: true,
        realtime: false,
        volume: 1.0,
        ..AudioConfig::default()
    };
    let clip = Clip::from_wav(&played).unwrap();
    let audio = Audio::start(&cfg, Box::new(|_| {})).unwrap();
    let frames = audio.subscribe(64);
    audio.player().play_at(&clip, Duration::from_millis(500));
    let (mut before, mut after, mut last) = (Vec::new(), Vec::new(), None);
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(15) {
        let f = frames.recv_timeout(Duration::from_secs(2)).unwrap();
        // Seconds 6 to 9.
        if (300..450).contains(&f.index) {
            before.extend_from_slice(&f.samples);
            after.extend_from_slice(f.for_wake());
        }
        if f.index >= 525 {
            last = Some(f);
            break;
        }
    }
    audio.stop();
    let _ = std::fs::remove_dir_all(&dir);
    let (b, a) = (Level::of(&before).rms_dbfs, Level::of(&after).rms_dbfs);
    assert!(b - a > 10.0, "{b} -> {a} dBFS");
    // Nothing plays any more: the microphone as it is, at no cost.
    assert!(last.unwrap().clean.is_none());
}
