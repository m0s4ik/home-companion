// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! A recorded message made ready to be heard, and the chime before it.

/// Silence kept around the speech (samples).
const KEEP: usize = 16_000 / 4;

/// The loud parts of a voice are brought to this level (dBFS), at most 18 dB up.
const LOUD_DB: f32 = -17.0;

const MAX_GAIN: f32 = 8.0;

/// Under this a frame is the room, not a voice (dBFS): in a quiet room the detector takes any
/// rustle for speech, and a turn would never end. Real sentences across a room are over -55.
const VOICE_DB: f32 = -56.0;

/// Feeds the speech detector with a recording, the frames too quiet to be a voice as silence.
pub fn hear(vad: &mut reflex::vad::Vad, samples: &[i16]) {
    for f in samples.chunks(reflex::vad::FRAME) {
        if levels(f).0 < VOICE_DB {
            vad.push(&[0; reflex::vad::FRAME][..f.len()]);
        } else {
            vad.push(f);
        }
    }
}

/// How loud a recording is, in dBFS: its loud parts and its quiet ones (90th and 10th
/// percentile of the 20 ms frames).
pub fn levels(pcm: &[i16]) -> (f32, f32) {
    let mut frames: Vec<f32> = pcm
        .chunks(reflex::vad::FRAME)
        .map(|f| {
            let e = f.iter().map(|s| (*s as f32).powi(2)).sum::<f32>() / f.len() as f32;
            20.0 * (e.sqrt() / 32768.0).max(1e-5).log10()
        })
        .collect();
    if frames.is_empty() {
        return (-100.0, -100.0);
    }
    frames.sort_by(f32::total_cmp);
    (frames[frames.len() * 9 / 10], frames[frames.len() / 10])
}

/// A recording ready to be played in another room: the silence around the speech cut, the voice
/// brought to a good level (a microphone across a room records it low). None: nobody spoke.
pub fn prepare(pcm: &[i16]) -> Option<Vec<i16>> {
    let mut v = reflex::vad::Vad::new();
    hear(&mut v, pcm);
    let (a, b) = v.span()?;
    if v.speech_ms() < reflex::vad::Vad::MIN_SPEECH_MS {
        return None;
    }
    let from = ((a * 16_000.0) as usize).saturating_sub(KEEP);
    let to = (((b * 16_000.0) as usize) + KEEP).min(pcm.len());
    let cut = &pcm[from.min(to)..to];
    let loud = 10f32.powf(levels(cut).0 / 20.0);
    let gain = (10f32.powf(LOUD_DB / 20.0) / loud).clamp(1.0, MAX_GAIN);
    Some(
        cut.iter()
            .map(|s| {
                // A soft knee instead of clipping the few peaks.
                let x = *s as f32 / 32768.0 * gain;
                let y = if x.abs() > 0.7 {
                    x.signum() * (0.7 + 0.28 * ((x.abs() - 0.7) / 0.28).tanh())
                } else {
                    x
                };
                (y * 32767.0) as i16
            })
            .collect(),
    )
}

/// Two soft notes before a message, so the room looks up before the words.
pub fn chime() -> Vec<i16> {
    let mut out = Vec::new();
    for (hz, ms) in [(659.3f32, 160usize), (880.0, 260)] {
        let n = ms * 16;
        for i in 0..n {
            let t = i as f32 / 16_000.0;
            let env = (i as f32 / 160.0).min(1.0) * ((n - i) as f32 / n as f32);
            out.push(((t * hz * std::f32::consts::TAU).sin() * env * 0.22 * 32767.0) as i16);
        }
    }
    out.extend(std::iter::repeat_n(0, 16_000 / 4));
    out
}

/// Whether a voice begins with [`chime`]'s two notes: every message does, and nothing else Home
/// Assistant plays here (its answers, its announcements, a turn of a call). None: not enough of
/// it yet; what is no message is mostly known after 60 ms.
pub fn begins_with_chime(pcm: &[u8], rate: u32, width: u16, channels: u16) -> Option<bool> {
    if width != 2 || rate == 0 {
        return Some(false);
    }
    let frame = 2 * channels.max(1) as usize;
    for (hz, from, to) in [(659.3f32, 0.01f32, 0.06f32), (880.0, 0.18, 0.26)] {
        let at = |s: f32| (s * rate as f32) as usize * frame;
        let part = pcm.get(at(from)..at(to))?;
        let (mut sin, mut cos, mut all) = (0f32, 0f32, 0f32);
        for (i, s) in part.chunks_exact(frame).enumerate() {
            let x = i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0;
            let a = i as f32 * hz / rate as f32 * std::f32::consts::TAU;
            sin += x * a.sin();
            cos += x * a.cos();
            all += x * x;
        }
        let n = (part.len() / frame).max(1) as f32;
        // Under -40 dBFS it is silence; a note alone has all of its energy at its pitch.
        if all / n < 1e-4 || 2.0 * (sin * sin + cos * cos) / n < 0.9 * all {
            return Some(false);
        }
    }
    Some(true)
}
