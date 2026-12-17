// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! WebRTC AEC3 + Noise Suppression + AGC2 on the audio paths, features `webrtc` / `webrtc-system`.
//!
//! One `Processor` is shared by the playback and capture threads: playback feeds the far-end
//! reference via `render_mono_i16` and capture cleans the microphone via `capture_16k`.
//! Frames are 10 ms mono f32 in `[-1, 1]`.

/// Which WebRTC audio-processing modules to enable.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ApmConfig {
    /// Acoustic echo cancellation (AEC3).
    pub aec: bool,
    /// Noise suppression.
    pub noise_suppression: bool,
    /// Automatic gain control (AGC2, adaptive digital).
    pub agc: bool,
}

#[cfg(any(feature = "webrtc", feature = "webrtc-system"))]
mod imp {
    use super::ApmConfig;
    use crate::Error;
    use std::sync::{Arc, Mutex};
    use webrtc_audio_processing::Processor;
    use webrtc_audio_processing::config::{
        AdaptiveDigital, Config, EchoCanceller, GainController, GainController2, HighPassFilter,
        NoiseSuppression, NoiseSuppressionLevel,
    };

    pub(crate) struct Apm {
        p: Processor,
        render_scratch: Mutex<Vec<f32>>,
    }

    impl Apm {
        pub fn new(capture_rate: u32, cfg: ApmConfig) -> Result<Arc<Self>, Error> {
            let p =
                Processor::new(capture_rate).map_err(|e| Error::Device(format!("webrtc: {e}")))?;

            let need_hpf = cfg.aec || cfg.noise_suppression;
            p.set_config(Config {
                high_pass_filter: need_hpf.then(HighPassFilter::default),
                echo_canceller: cfg.aec.then_some(EchoCanceller::Full {
                    stream_delay_ms: None,
                }),
                noise_suppression: cfg.noise_suppression.then(|| NoiseSuppression {
                    level: NoiseSuppressionLevel::Moderate,
                    ..Default::default()
                }),
                gain_controller: cfg.agc.then(|| {
                    GainController::GainController2(GainController2 {
                        adaptive_digital: Some(AdaptiveDigital::default()),
                        ..Default::default()
                    })
                }),
                ..Default::default()
            });

            let n = p.num_samples_per_frame();
            Ok(Arc::new(Self {
                p,
                render_scratch: Mutex::new(Vec::with_capacity(n * 2)),
            }))
        }

        /// Feeds far-end (playback) mono `i16` samples at `rate`, resampled to 16 kHz.
        pub fn render_mono_i16(&self, samples: &[i16], rate: u32) -> Result<(), Error> {
            if samples.is_empty() || rate == 0 {
                return Ok(());
            }
            let frame_size = self.p.num_samples_per_frame();
            let target_rate = crate::CAPTURE_RATE;

            let mut scratch = self
                .render_scratch
                .lock()
                .map_err(|_| Error::Device("render_scratch poisoned".into()))?;
            scratch.clear();
            downsample_to_16k_f32(samples, rate, target_rate, &mut scratch);

            for chunk in scratch.chunks_exact(frame_size) {
                self.p
                    .analyze_render_frame([chunk])
                    .map_err(|e| Error::Device(format!("webrtc render: {e}")))?;
            }
            Ok(())
        }

        /// Processes a capture frame in place (`samples.len()` must be a multiple of 10 ms).
        pub fn capture_16k(&self, samples: &mut [i16]) -> Result<(), Error> {
            let n = self.p.num_samples_per_frame();
            if n <= 160 {
                let mut buf = [0.0f32; 160];
                let frame = &mut buf[..n];
                for chunk in samples.chunks_exact_mut(n) {
                    for (f, &s) in frame.iter_mut().zip(chunk.iter()) {
                        *f = s as f32 / 32768.0;
                    }
                    self.p
                        .process_capture_frame([&mut *frame])
                        .map_err(|e| Error::Device(format!("webrtc capture: {e}")))?;
                    for (s, &f) in chunk.iter_mut().zip(frame.iter()) {
                        *s = (f * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
                    }
                }
            } else {
                let mut buf = vec![0.0f32; n];
                for chunk in samples.chunks_exact_mut(n) {
                    for (f, &s) in buf.iter_mut().zip(chunk.iter()) {
                        *f = s as f32 / 32768.0;
                    }
                    self.p
                        .process_capture_frame([buf.as_mut_slice()])
                        .map_err(|e| Error::Device(format!("webrtc capture: {e}")))?;
                    for (s, &f) in chunk.iter_mut().zip(buf.iter()) {
                        *s = (f * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
                    }
                }
            }
            Ok(())
        }

        pub fn aec_stats(&self) -> Option<(Option<u32>, Option<f64>, Option<f64>)> {
            let s = self.p.get_stats();
            Some((
                s.delay_ms,
                s.echo_return_loss,
                s.echo_return_loss_enhancement,
            ))
        }
    }

    pub(crate) fn downsample_to_16k_f32(
        samples: &[i16],
        rate: u32,
        target_rate: u32,
        out: &mut Vec<f32>,
    ) {
        if rate == target_rate {
            out.extend(samples.iter().map(|&s| s as f32 / 32768.0));
        } else if rate == 48_000 && target_rate == 16_000 {
            for g in samples.chunks_exact(3) {
                let sum = g[0] as f32 + g[1] as f32 + g[2] as f32;
                out.push(sum / 3.0 / 32768.0);
            }
        } else {
            let total_out = (samples.len() as u64 * target_rate as u64 / rate as u64) as usize;
            if total_out == 0 {
                return;
            }
            let ratio = rate as f64 / target_rate as f64;
            out.reserve(total_out);
            for i in 0..total_out {
                let src_pos = i as f64 * ratio;
                let idx = src_pos as usize;
                let frac = (src_pos - idx as f64) as f32;
                let s0 = samples[idx.min(samples.len() - 1)] as f32 / 32768.0;
                let s1 = samples[(idx + 1).min(samples.len() - 1)] as f32 / 32768.0;
                out.push(s0 + (s1 - s0) * frac);
            }
        }
    }
}

#[cfg(not(any(feature = "webrtc", feature = "webrtc-system")))]
mod imp {
    use super::ApmConfig;
    use crate::Error;
    use std::sync::Arc;

    pub(crate) enum Apm {}

    impl Apm {
        pub fn new(_capture_rate: u32, _cfg: ApmConfig) -> Result<Arc<Self>, Error> {
            Err(Error::Feature("webrtc"))
        }

        pub fn render_mono_i16(&self, _samples: &[i16], _rate: u32) -> Result<(), Error> {
            match *self {}
        }

        pub fn capture_16k(&self, _samples: &mut [i16]) -> Result<(), Error> {
            match *self {}
        }

        pub fn aec_stats(&self) -> Option<(Option<u32>, Option<f64>, Option<f64>)> {
            match *self {}
        }
    }
}

pub(crate) use imp::Apm;

#[cfg(test)]
mod tests {
    #[test]
    fn apm_config_defaults_off() {
        let c = super::ApmConfig::default();
        assert!(!c.aec && !c.noise_suppression && !c.agc);
    }

    #[cfg(any(feature = "webrtc", feature = "webrtc-system"))]
    #[test]
    fn downsample_48k_to_16k_exact() {
        let mut out = Vec::new();
        let input = vec![16384i16, 16384, 16384, -16384, -16384, -16384];
        super::imp::downsample_to_16k_f32(&input, 48_000, 16_000, &mut out);
        assert_eq!(out.len(), 2);
        assert!((out[0] - 0.5).abs() < 1e-4);
        assert!((out[1] + 0.5).abs() < 1e-4);

        out.clear();
        let zeros = vec![0i16; 960];
        super::imp::downsample_to_16k_f32(&zeros, 48_000, 16_000, &mut out);
        assert_eq!(out.len(), 320);
    }
}
