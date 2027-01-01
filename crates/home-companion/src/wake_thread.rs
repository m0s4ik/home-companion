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
use crate::nearest::measure::RoomFloor;

/// Frames of audio from before a detection sent with the utterance (8 x 20 ms).
pub const PRE_ROLL_FRAMES: usize = 8;

/// Samples before a detection handed to the core for the wake check (reflex::wake_check).
const CHECK_SAMPLES: usize = (reflex::wake_check::AUDIO_S * audio::CAPTURE_RATE as f32) as usize;

pub fn spawn(
    frames: Receiver<CaptureFrame>,
    mut detector: Option<wakeword::Detector>,
    mut stop_detectors: Vec<wakeword::Detector>,
    mic: Arc<MicControl>,
    core: Sender<CoreEvent>,
    stats: Arc<Mutex<Option<wakeword::Stats>>>,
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
            // The room's own level, for the score of a detection.
            let mut room = RoomFloor::default();
            // Ends when the audio subsystem stops (its sender is dropped).
            while let Ok(frame) = frames.recv() {
                room.push(frame.level.rms_dbfs, mic.sounding());
                if mic.take_reset() {
                    heard.clear();
                    if let Some(d) = &mut detector {
                        d.reset();
                    }
                }
                // Settings → the wake word's sensitivity: a step around the detector's own cutoff.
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
                let stop_on = mic.hears_stop();
                let mut gone = false;
                if stop_on {
                    for s in &mut stop_detectors {
                        if !stop_was_on {
                            s.reset();
                        }
                        match s.feed(frame.for_wake()) {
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
                match mic.mode() {
                    MicMode::Wake => {
                        let Some(d) = &mut detector else { continue };
                        let result = d.feed(frame.for_wake());
                        let near = d.take_near();
                        heard.extend(frame.for_wake().iter().copied());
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
                                if core.send(CoreEvent::WakeWord(det, audio, room.dbfs())).is_err() {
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
                            Ok(None) => {
                                // Almost heard: the core may lower the music for the next try.
                                if let Some(mean) = near
                                    && core.send(CoreEvent::WakeNear(mean)).is_err()
                                {
                                    break;
                                }
                            }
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
    use std::sync::mpsc::channel;

    /// The stop word heard in this microphone mode. The wake word's model and a voice of its tests
    /// stand for it: how a model hears is not what is tried here.
    fn stop_heard(mode: MicMode, wanted: bool) -> bool {
        let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let model = repo.join("characters/alfred/wakeword/okay_alfred.json");
        let model = wakeword::Model::load(&model).unwrap();
        let stop = wakeword::Detector::new(&model, &wakeword::DetectorConfig::default()).unwrap();
        let voice = repo.join("crates/wakeword/fixtures/alfred/paola_okay_alfred.wav");
        let voice = hound::WavReader::open(voice).unwrap();
        assert_eq!(voice.spec().sample_rate, audio::CAPTURE_RATE);
        // The detector wants some audio before its first answer.
        let mut samples = vec![0; 32_000];
        samples.extend(voice.into_samples::<i16>().map(Result::unwrap));
        samples.extend([0; 16_000]);

        let (mic, (frames, rx), (core, events)) =
            (Arc::new(MicControl::default()), channel(), channel());
        mic.set(mode);
        mic.set_stop_listening(wanted);
        let t = spawn(rx, None, vec![stop], mic, core, Arc::default()).unwrap();
        for (index, s) in samples.chunks_exact(320).enumerate() {
            let (samples, level) = (s.into(), audio::Level::of(s));
            let index = index as u64;
            frames
                .send(CaptureFrame {
                    samples,
                    index,
                    level,
                    clean: None,
                })
                .unwrap();
        }
        drop(frames);
        t.join().unwrap();
        events.iter().any(|e| matches!(e, CoreEvent::StopWord(_)))
    }

    #[test]
    fn the_stop_word_is_heard_during_a_wake_check_too() {
        assert!(stop_heard(MicMode::Wake, true));
        assert!(stop_heard(MicMode::Stream, true));
        assert!(!stop_heard(MicMode::Stream, false));
        assert!(!stop_heard(MicMode::Off, true));
    }
}
