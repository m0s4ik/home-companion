// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Timed streams from the caller to the WAV file, and the clock of the output.

mod common;

use audio::{Audio, AudioConfig, Backend, Clip, ClockFit, raw_micros};
use common::*;
use std::time::{Duration, Instant};

/// Waits until the clock of the output is known.
fn clock(a: &Audio) -> ClockFit {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(c) = a.player().output_clock() {
            return c;
        }
        assert!(Instant::now() < end, "no clock");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Clicks asked for at a time come out at the frame of that time, in both modes of the file.
#[test]
fn a_click_comes_out_at_its_frame() {
    for realtime in [true, false] {
        let wav = tmpdir(&format!("timed-{realtime}")).join("out.wav");
        let (a, rx) = start(&file_cfg(None, Some(wav.clone()), realtime));
        let mut s = a
            .player()
            .open_timed_stream(Duration::from_secs(2), &Default::default());
        let frame = clock(&a).frame_at(raw_micros() + 400_000) as u64;
        for n in 0..5 {
            assert_eq!(s.push_at(frame + n * 1234, &[9000]), 1, "{realtime}");
        }
        // Another sound does not move the timeline.
        a.player().play(&Clip::silence(300));
        let id = s.id();
        drop(s);
        let mut seen = Vec::new();
        assert!(wait_event(
            &rx,
            &mut seen,
            Duration::from_secs(5),
            is_finished(id)
        ));
        a.stop();
        let (left, _) = read_left(&wav);
        for n in 0..5 {
            assert_eq!(left[(frame + n * 1234) as usize], 9000, "{realtime} {n}");
        }
        let clicks = left.iter().filter(|s| **s == 9000).count();
        assert_eq!(clicks, 5, "{realtime}");
    }
}

/// The clock moves as the time does, and its frames are the ones being played.
#[test]
fn the_clock_is_that_of_the_card() {
    let (a, _rx) = start(&AudioConfig {
        backend: Backend::Null,
        realtime: false,
        ..AudioConfig::default()
    });
    let early = clock(&a);
    std::thread::sleep(Duration::from_millis(2500));
    let late = clock(&a);
    let now = raw_micros();
    // Within 5 ms, on a machine that may be busy with other tests.
    let moved = late.frame_at(now) - early.frame_at(now);
    assert!(moved.abs() < 240, "{moved} frames");
    assert!(late.ppm().abs() <= 1000.0);
    let played = a.stats().playback_audio_s * 48_000.0;
    let queued = a.stats().queued_ms.unwrap() * 48.0;
    let off = late.frame_at(raw_micros()) as f64 - (played - queued);
    assert!(off.abs() < 1500.0, "{off} frames");
    a.stop();
}

/// With the pcm closed there is no clock; a timed stream opens it and keeps it open.
#[test]
fn a_timed_stream_keeps_the_pcm_open() {
    let (a, _rx) = start(&AudioConfig {
        backend: Backend::Null,
        keep_open: false,
        idle_close: Duration::from_millis(50),
        realtime: false,
        ..AudioConfig::default()
    });
    let end = Instant::now() + Duration::from_secs(5);
    while a.stats().pcm_open && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(a.player().output_clock(), None);
    let s = a
        .player()
        .open_timed_stream(Duration::from_secs(1), &Default::default());
    clock(&a);
    std::thread::sleep(Duration::from_millis(300));
    assert!(a.stats().pcm_open);
    // Its floor follows the output: what the clock says is playing is behind it.
    let playing = clock(&a).frame_at(raw_micros());
    assert!(playing <= s.floor() as i64 + 960, "{playing} {}", s.floor());
    a.stop();
}
