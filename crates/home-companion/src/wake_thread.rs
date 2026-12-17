// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The wake word thread: consumes the capture frames. In `Wake` mode it runs the detector
//! and reports detections; in `Stream` mode it bypasses the detector and forwards the frames
//! to the core (which writes them to Home Assistant); in `Off` mode it drops them.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use audio::CaptureFrame;

use crate::core::{CoreEvent, MicControl, MicMode};

/// Frames of audio from before a detection sent with the utterance (8 x 20 ms).
const PRE_ROLL_FRAMES: usize = 8;

/// Samples before a detection handed to the core for the wake check (reflex::wake_check).
const CHECK_SAMPLES: usize = (reflex::wake_check::AUDIO_S * audio::CAPTURE_RATE as f32) as usize;

/// Pre-roll frames kept for VAD barge-in (25 x 20 ms = 500 ms).
const BARGE_PRE_ROLL_FRAMES: usize = 25;

/// Frame length in milliseconds (20 ms at 16 kHz).
const BARGE_FRAME_MS: u32 = audio::FRAME_MS;

/// Configuration for the VAD-based barge-in (interruption) detector.
#[derive(Debug, Clone, Copy)]
pub struct BargeInConfig {
    /// Whether barge-in detection is active.
    pub enabled: bool,
    /// Minimum sustained speech duration (ms) before triggering a barge-in.
    pub min_speech_ms: u32,
    /// Grace period (ms) after entering barge-in listening where only the noise floor adapts.
    pub grace_ms: u32,
    /// How many dB above the adaptive noise floor counts as speech.
    pub margin_db: f32,
    /// Absolute minimum RMS dBFS below which a frame is never considered speech.
    pub min_db: f32,
}

impl Default for BargeInConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            min_speech_ms: 160,
            grace_ms: 350,
            margin_db: 10.0,
            min_db: -58.0,
        }
    }
}

/// Lightweight energy-based VAD that detects sustained user speech during playback.
pub struct BargeInDetector {
    cfg: BargeInConfig,
    floor_db: f32,
    frames: u32,
    speech_run: u32,
    max_speech_run: u32,
    max_db: f32,
    miss_run: u32,
    pre_roll: VecDeque<CaptureFrame>,
    triggered: bool,
}

impl BargeInDetector {
    pub fn new(cfg: BargeInConfig) -> Self {
        Self {
            cfg,
            floor_db: -55.0,
            frames: 0,
            speech_run: 0,
            max_speech_run: 0,
            max_db: -120.0,
            miss_run: 0,
            pre_roll: VecDeque::with_capacity(BARGE_PRE_ROLL_FRAMES + 1),
            triggered: false,
        }
    }

    pub fn reset(&mut self) {
        self.floor_db = -55.0;
        self.frames = 0;
        self.speech_run = 0;
        self.max_speech_run = 0;
        self.max_db = -120.0;
        self.miss_run = 0;
        self.pre_roll.clear();
        self.triggered = false;
    }

    pub fn summary(&self) -> (u32, f32, f32, u32, bool) {
        (
            self.frames,
            self.max_db,
            self.floor_db,
            self.max_speech_run * BARGE_FRAME_MS,
            self.triggered,
        )
    }

    /// Feeds one 20 ms capture frame; returns `(pre_roll, rms_db, speech_ms)` when triggered.
    pub fn push(&mut self, frame: &CaptureFrame) -> Option<(Vec<CaptureFrame>, f32, u32)> {
        if self.triggered {
            return None;
        }
        let db = frame.level.rms_dbfs;
        self.max_db = self.max_db.max(db);

        self.pre_roll.push_back(frame.clone());
        if self.pre_roll.len() > BARGE_PRE_ROLL_FRAMES {
            self.pre_roll.pop_front();
        }

        if self.frames == 0 {
            self.floor_db = db.clamp(-85.0, -25.0);
        }
        self.frames += 1;
        if self.frames * BARGE_FRAME_MS < self.cfg.grace_ms {
            self.floor_db = 0.80 * self.floor_db + 0.20 * db.clamp(-85.0, -20.0);
            return None;
        }

        let is_speech = db > self.cfg.min_db && db > self.floor_db + self.cfg.margin_db;
        if !is_speech {
            if db < self.floor_db {
                self.floor_db = 0.75 * self.floor_db + 0.25 * db.max(-85.0);
            } else {
                self.floor_db += 0.04;
            }
        }

        if is_speech {
            self.speech_run += 1;
            self.miss_run = 0;
            self.max_speech_run = self.max_speech_run.max(self.speech_run);
        } else {
            self.miss_run += 1;
            if self.miss_run > 3 {
                self.speech_run = 0;
            }
        }

        if self.speech_run * BARGE_FRAME_MS >= self.cfg.min_speech_ms {
            self.triggered = true;
            let frames_out: Vec<CaptureFrame> = self.pre_roll.drain(..).collect();
            let speech_ms = self.speech_run * BARGE_FRAME_MS;
            Some((frames_out, db, speech_ms))
        } else {
            None
        }
    }
}

pub fn spawn(
    frames: Receiver<CaptureFrame>,
    detector: Option<wakeword::Detector>,
    stop_detectors: Vec<wakeword::Detector>,
    mic: Arc<MicControl>,
    core: Sender<CoreEvent>,
    stats: Arc<Mutex<Option<wakeword::Stats>>>,
) -> std::io::Result<JoinHandle<()>> {
    spawn_with_barge_in(
        frames,
        detector,
        stop_detectors,
        mic,
        core,
        stats,
        BargeInConfig::default(),
    )
}

pub fn spawn_with_barge_in(
    frames: Receiver<CaptureFrame>,
    mut detector: Option<wakeword::Detector>,
    mut stop_detectors: Vec<wakeword::Detector>,
    mic: Arc<MicControl>,
    core: Sender<CoreEvent>,
    stats: Arc<Mutex<Option<wakeword::Stats>>>,
    barge_in: BargeInConfig,
) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("wakeword".into())
        .spawn(move || {
            let mut last_stats = Instant::now();
            let mut stop_was_on = false;
            // The last frames heard by the detector: sent after a detection, so the phrase keeps
            // a first word said without a pause (the detector fires a little after "Alfred").
            let mut recent: VecDeque<CaptureFrame> = VecDeque::with_capacity(PRE_ROLL_FRAMES + 1);
            // The last CHECK_SAMPLES heard by the detector, for the wake check.
            let mut heard: VecDeque<i16> = VecDeque::with_capacity(CHECK_SAMPLES + 1024);
            let mut barge_det = BargeInDetector::new(barge_in);
            let mut barge_was_on = false;
            // Ends when the audio subsystem stops (its sender is dropped).
            while let Ok(frame) = frames.recv() {
                if mic.take_reset() {
                    heard.clear();
                    if let Some(d) = &mut detector {
                        d.reset();
                    }
                }
                // Settings -> the wake word's sensitivity: a step around the detector's own cutoff.
                if let Some(s) = mic.take_wake_sensitivity()
                    && let Some(d) = &mut detector
                {
                    let (was, cutoff) = (d.cutoff(), s.cutoff(d.base_cutoff()));
                    d.set_cutoff(cutoff);
                    log::info!(
                        event = "wake_sensitivity", sensitivity = s.key(), cutoff = cutoff as f64;
                        "wake word {}: {} sensitivity, cutoff {was:.2} -> {cutoff:.2}", d.name(), s.key()
                    );
                }
                // The stop words: only while the core asks for them, from a clean state each time;
                // any of them stops.
                let stop_on = mic.stop_listening() && mic.mode() == MicMode::Wake;
                let mut gone = false;
                if stop_on {
                    for s in &mut stop_detectors {
                        if !stop_was_on {
                            s.reset();
                        }
                        match s.feed(&frame.samples) {
                            Ok(Some(det)) => {
                                if core.send(CoreEvent::StopWord(det)).is_err() {
                                    gone = true;
                                }
                            }
                            Ok(None) => {}
                            Err(e) => log::warn!("stop word: {e}"),
                        }
                    }
                }
                if gone {
                    break;
                }
                stop_was_on = stop_on;

                let barge_on =
                    barge_in.enabled && mic.barge_in_listening() && mic.mode() == MicMode::Wake;
                if barge_was_on && !barge_on {
                    let (n, max_db, floor_db, max_speech_ms, triggered) = barge_det.summary();
                    log::info!(
                        event = "barge_in_session",
                        frames = n,
                        max_db = max_db as f64,
                        floor_db = floor_db as f64,
                        max_speech_ms = max_speech_ms,
                        triggered = triggered;
                        "barge-in session: frames={n} max={max_db:.1} dBFS floor={floor_db:.1} dBFS max_speech={max_speech_ms} ms triggered={triggered}"
                    );
                }
                if barge_on && !barge_was_on {
                    barge_det.reset();
                }
                if barge_on {
                    if let Some((pre_roll, rms_db, speech_ms)) = barge_det.push(&frame) {
                        mic.set(MicMode::Stream);
                        if core
                            .send(CoreEvent::BargeIn {
                                pre_roll,
                                rms_db,
                                speech_ms,
                            })
                            .is_err()
                        {
                            break;
                        }
                        recent.clear();
                        heard.clear();
                        barge_was_on = true;
                        continue;
                    }
                }
                barge_was_on = barge_on;

                match mic.mode() {
                    MicMode::Wake => {
                        let Some(d) = &mut detector else { continue };
                        let result = d.feed(&frame.samples);
                        heard.extend(frame.samples.iter().copied());
                        if heard.len() > CHECK_SAMPLES {
                            heard.drain(..heard.len() - CHECK_SAMPLES);
                        }
                        recent.push_back(frame);
                        if recent.len() > PRE_ROLL_FRAMES {
                            recent.pop_front();
                        }
                        match result {
                            Ok(Some(det)) => {
                                // Forward the very next frame: people often go on speaking right
                                // after "Okay Alfred", and the frames until the core has started
                                // the conversation used to go to the detector and be lost (the
                                // first word of "che ore sono"). The core puts the mode back to
                                // Wake if it does not start one.
                                mic.set(MicMode::Stream);
                                let audio = heard.drain(..).collect();
                                if core.send(CoreEvent::WakeWord(det, audio)).is_err() {
                                    break;
                                }
                                let mut gone = false;
                                for f in recent.drain(..) {
                                    if core.send(CoreEvent::MicFrame(f)).is_err() {
                                        gone = true;
                                        break;
                                    }
                                }
                                if gone {
                                    break;
                                }
                            }
                            Ok(None) => {}
                            Err(e) => log::warn!("wake word: {e}"),
                        }
                    }
                    MicMode::Stream => {
                        recent.clear();
                        heard.clear();
                        if core.send(CoreEvent::MicFrame(frame)).is_err() {
                            break;
                        }
                    }
                    MicMode::Off => {
                        recent.clear();
                        heard.clear();
                    }
                }
                if last_stats.elapsed() >= Duration::from_secs(1) {
                    last_stats = Instant::now();
                    if let (Some(d), Ok(mut s)) = (&detector, stats.lock()) {
                        *s = Some(d.stats());
                    }
                }
            }
            if let (Some(d), Ok(mut s)) = (&detector, stats.lock()) {
                *s = Some(d.stats());
            }
            log::debug!("wake word thread stopped");
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_frame(index: u64, amplitude: i16) -> CaptureFrame {
        let samples: Vec<i16> = (0..audio::FRAME_SAMPLES)
            .map(|i| {
                let phase = (i as f32 * std::f32::consts::TAU) / 32.0;
                (phase.sin() * amplitude as f32) as i16
            })
            .collect();
        let level = audio::Level::of(&samples);
        CaptureFrame {
            samples: Arc::from(samples),
            index,
            level,
        }
    }

    fn make_silent_frame(index: u64) -> CaptureFrame {
        let samples = vec![0i16; audio::FRAME_SAMPLES];
        let level = audio::Level::of(&samples);
        CaptureFrame {
            samples: Arc::from(samples),
            index,
            level,
        }
    }

    #[test]
    fn grace_period_suppresses_trigger() {
        let cfg = BargeInConfig {
            enabled: true,
            min_speech_ms: 100,
            grace_ms: 200,
            margin_db: 12.0,
            min_db: -42.0,
        };
        let mut det = BargeInDetector::new(cfg);
        for i in 0..9 {
            assert!(det.push(&make_frame(i, 6000)).is_none());
        }
    }

    #[test]
    fn sustained_speech_triggers_with_pre_roll_and_disarms() {
        let cfg = BargeInConfig {
            enabled: true,
            min_speech_ms: 120,
            grace_ms: 200,
            margin_db: 12.0,
            min_db: -42.0,
        };
        let mut det = BargeInDetector::new(cfg);
        // 15 silent frames (300 ms, past grace_ms)
        for i in 0..15 {
            assert!(det.push(&make_silent_frame(i)).is_none());
        }
        // 6 loud frames (120 ms) -> triggers on frame 6
        let mut fired = None;
        for i in 15..21 {
            fired = det.push(&make_frame(i, 8000));
        }
        let (pre_roll, rms_db, speech_ms) = fired.expect("barge-in should trigger");
        assert!(speech_ms >= 120);
        assert!(rms_db > -20.0);
        assert_eq!(pre_roll.len(), 21);
        // Disarmed until reset()
        assert!(det.push(&make_frame(21, 8000)).is_none());
        det.reset();
        for i in 0..15 {
            assert!(det.push(&make_silent_frame(i)).is_none());
        }
        let mut refired = None;
        for i in 15..21 {
            refired = det.push(&make_frame(i, 8000));
        }
        assert!(refired.is_some());
    }

    #[test]
    fn brief_impulse_does_not_trigger() {
        let cfg = BargeInConfig {
            enabled: true,
            min_speech_ms: 260,
            grace_ms: 200,
            margin_db: 12.0,
            min_db: -42.0,
        };
        let mut det = BargeInDetector::new(cfg);
        for i in 0..12 {
            assert!(det.push(&make_silent_frame(i)).is_none());
        }
        for i in 12..16 {
            assert!(det.push(&make_frame(i, 8000)).is_none());
        }
        for i in 16..20 {
            assert!(det.push(&make_silent_frame(i)).is_none());
        }
    }

    #[test]
    fn consonant_dip_bridges_and_triggers() {
        let cfg = BargeInConfig {
            enabled: true,
            min_speech_ms: 160,
            grace_ms: 200,
            margin_db: 10.0,
            min_db: -58.0,
        };
        let mut det = BargeInDetector::new(cfg);
        for i in 0..12 {
            assert!(det.push(&make_silent_frame(i)).is_none());
        }
        // 4 speech frames (80 ms)
        for i in 12..16 {
            assert!(det.push(&make_frame(i, 600)).is_none());
        }
        // 2 quiet frames (40 ms dip <= 60 ms tolerance)
        for i in 16..18 {
            assert!(det.push(&make_silent_frame(i)).is_none());
        }
        // 4 more speech frames (total 8 -> 160 ms) triggers
        let mut fired = None;
        for i in 18..22 {
            fired = det.push(&make_frame(i, 600));
        }
        let (_, _, speech_ms) = fired.expect("barge-in should bridge 40 ms dip");
        assert!(speech_ms >= 160);
    }

    #[test]
    fn room_level_speech_at_minus_50_dbfs_triggers() {
        let cfg = BargeInConfig {
            enabled: true,
            ..BargeInConfig::default()
        };
        let mut det = BargeInDetector::new(cfg);
        // ~ -73 dBFS ambient floor during/after grace (350 ms)
        for i in 0..20 {
            assert!(det.push(&make_frame(i, 10)).is_none());
        }
        // ~ -50 dBFS room-distance speech for 160 ms (8 frames)
        let mut fired = None;
        for i in 20..28 {
            fired = det.push(&make_frame(i, 146));
        }
        let (_, rms_db, speech_ms) = fired.expect("-50 dBFS speech should trigger");
        assert!(rms_db > -55.0 && rms_db < -45.0);
        assert!(speech_ms >= 160);
    }
}
