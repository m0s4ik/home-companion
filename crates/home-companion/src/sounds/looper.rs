// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! A recording played in a loop without a gap or a click, decoded as it plays (a sound is
//! endless: nothing holds the whole file).
//!
//! The files' edges are not ready to loop (measured 2026-12-14 on the ten in `sounds/ambient`):
//! fireplace and summer night start with ~50 ms of near-silence and end on a 10-20 ms fade,
//! coffee shop and wind jump at the seam (a step bigger than any inside the file), birds ends
//! 15 dB quieter than it starts. So at every seam the player
//!
//! 1. leaves out the quiet lead and tail (10 ms windows 20 dB under the edge's median, at most
//!    [`MAX_TRIM`]), and
//! 2. crossfades the last [`XFADE`] with the first at equal power (cos/sin: noise-like
//!    material keeps its level through the seam).
//!
//! How: the first pass keeps the file's first [`XFADE`] (after the lead) as the `head` and plays
//! everything through a delay of [`XFADE`] + [`MAX_TRIM`]; at the end of the file the delay holds
//! the tail: its quiet end is dropped, its last [`XFADE`] crossfaded with the head, and the next
//! pass skips the lead and the head (already heard in the crossfade). A file too short for that
//! (under [`XFADE`] * 2 + [`MAX_TRIM`] + 1 s) is kept whole and looped as it is.

use super::mix::Source;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// The seam's crossfade.
pub const XFADE_MS: usize = 500;
/// The most silence left out at either edge.
pub const MAX_TRIM_MS: usize = 250;
/// The level windows that find the quiet edges.
const WINDOW_MS: usize = 10;
/// How much of the start is measured to find its median level.
const REF_MS: usize = 1000;
/// A window this far under the edge's median is "quiet".
const QUIET_DB: f32 = 20.0;

/// Mono samples from a file, from its start again on [`Decode::rewind`].
pub trait Decode: Send {
    /// Appends some samples; false at the end of the file (nothing appended then).
    fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, String>;
    fn rewind(&mut self) -> Result<(), String>;
}

/// Durations in samples for a rate.
#[derive(Debug, Clone, Copy)]
struct Lens {
    xfade: usize,
    trim: usize,
    window: usize,
    reference: usize,
}

impl Lens {
    fn at(rate: u32) -> Lens {
        let ms = |m: usize| rate as usize * m / 1000;
        Lens {
            xfade: ms(XFADE_MS),
            trim: ms(MAX_TRIM_MS),
            window: ms(WINDOW_MS).max(1),
            reference: ms(REF_MS),
        }
    }
}

pub struct Looper<D: Decode> {
    d: D,
    lens: Lens,
    /// Samples left out at the start (after the first pass: the lead and the head).
    lead: usize,
    head: Vec<f32>,
    delay: VecDeque<f32>,
    ready: VecDeque<f32>,
    /// To drop at the start of this pass.
    skip: usize,
    /// Samples this pass produced (a pass with none: the file is gone).
    pass_samples: usize,
    /// A short file, whole: looped as it is.
    whole: Option<(Vec<f32>, usize)>,
    primed: bool,
    failed: bool,
    scratch: Vec<f32>,
}

impl<D: Decode> Looper<D> {
    pub fn new(d: D, rate: u32) -> Looper<D> {
        Looper {
            d,
            lens: Lens::at(rate),
            lead: 0,
            head: Vec::new(),
            delay: VecDeque::new(),
            ready: VecDeque::new(),
            skip: 0,
            pass_samples: 0,
            whole: None,
            primed: false,
            failed: false,
            scratch: Vec::new(),
        }
    }

    fn fail(&mut self, why: &str) {
        if !self.failed {
            log::warn!(event = "sounds_error"; "sounds: {why}: silence");
        }
        self.failed = true;
    }

    /// The first pass's start: the lead found, the head kept.
    fn prime(&mut self) {
        self.primed = true;
        let l = self.lens;
        let need = l.trim + l.xfade * 2 + l.reference;
        let mut pre = Vec::new();
        while pre.len() < need {
            match self.d.read(&mut pre) {
                Ok(true) => {}
                Ok(false) => break,
                Err(e) => return self.fail(&e),
            }
        }
        if pre.len() < need {
            // Short: whole, without its quiet edges.
            let lead = quiet_lead(&pre, l.window, l.trim);
            let tail = quiet_lead_rev(&pre[lead..], l.window, l.trim);
            let body = pre[lead..pre.len() - tail].to_vec();
            if body.is_empty() {
                return self.fail("an empty sound");
            }
            self.whole = Some((body, 0));
            return;
        }
        self.lead = quiet_lead(&pre[..l.trim + l.reference], l.window, l.trim);
        self.head = pre[self.lead..self.lead + l.xfade].to_vec();
        self.pass_samples = pre.len();
        let body = pre.split_off(self.lead);
        self.through_delay(&body);
    }

    fn through_delay(&mut self, samples: &[f32]) {
        let cap = self.lens.xfade + self.lens.trim;
        for &s in samples {
            self.delay.push_back(s);
            if self.delay.len() > cap {
                self.ready.extend(self.delay.pop_front());
            }
        }
    }

    /// The end of the file: the tail crossfaded into the head, then the start again.
    fn seam(&mut self) {
        if self.pass_samples == 0 {
            return self.fail("a sound file gave nothing");
        }
        let l = self.lens;
        let tail: Vec<f32> = self.delay.drain(..).collect();
        let end = tail.len() - quiet_lead_rev(&tail, l.window, l.trim);
        let x = l.xfade.min(end).min(self.head.len());
        self.ready.extend(&tail[..end - x]);
        let n = x.max(1) as f32;
        for i in 0..x {
            let t = (i as f32 + 0.5) / n * std::f32::consts::FRAC_PI_2;
            self.ready
                .push_back(tail[end - x + i] * t.cos() + self.head[i] * t.sin());
        }
        // A tail shorter than the crossfade (never with the files here): the rest of the head
        // as it is.
        self.ready.extend(&self.head[x..]);
        if let Err(e) = self.d.rewind() {
            return self.fail(&e);
        }
        self.skip = self.lead + self.head.len();
        self.pass_samples = 0;
    }

    /// Decodes until `n` samples are ready.
    fn produce(&mut self, n: usize) {
        if !self.primed {
            self.prime();
        }
        while self.ready.len() < n && !self.failed && self.whole.is_none() {
            self.scratch.clear();
            match self.d.read(&mut self.scratch) {
                Ok(true) => {
                    self.pass_samples += self.scratch.len();
                    let drop = self.skip.min(self.scratch.len());
                    self.skip -= drop;
                    let s = std::mem::take(&mut self.scratch);
                    self.through_delay(&s[drop..]);
                    self.scratch = s;
                }
                Ok(false) => self.seam(),
                Err(e) => self.fail(&e),
            }
        }
    }
}

impl<D: Decode> Source for Looper<D> {
    fn fill(&mut self, out: &mut [f32]) {
        self.produce(out.len());
        if let Some((body, pos)) = &mut self.whole {
            for o in out.iter_mut() {
                *o = body[*pos];
                *pos = (*pos + 1) % body.len();
            }
            return;
        }
        let k = self.ready.len().min(out.len());
        for (o, s) in out.iter_mut().zip(self.ready.drain(..k)) {
            *o = s;
        }
        out[k..].fill(0.0);
    }

    fn failed(&self) -> bool {
        self.failed && self.ready.is_empty()
    }
}

fn window_db(w: &[f32]) -> f32 {
    let p = w.iter().map(|s| s * s).sum::<f32>() / w.len().max(1) as f32;
    10.0 * (p + 1e-20).log10()
}

/// Samples to leave out at the start: whole windows 20 dB under the median window of `s`,
/// at most `max`.
pub fn quiet_lead(s: &[f32], window: usize, max: usize) -> usize {
    let levels: Vec<f32> = s.chunks_exact(window).map(window_db).collect();
    if levels.is_empty() {
        return 0;
    }
    let mut sorted = levels.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let quiet = sorted[sorted.len() / 2] - QUIET_DB;
    let n = levels.iter().take_while(|&&d| d < quiet).count();
    (n * window).min(max)
}

/// The same at the end.
pub fn quiet_lead_rev(s: &[f32], window: usize, max: usize) -> usize {
    let r: Vec<f32> = s.iter().rev().copied().collect();
    quiet_lead(&r, window, max)
}

// ---- the files ------------------------------------------------------------------------------

/// An Ogg Vorbis (or FLAC, MP3) file at the sounds' rate, mono or downmixed to mono.
pub struct FileDecoder {
    path: PathBuf,
    format: Box<dyn symphonia::core::formats::FormatReader>,
    decoder: Box<dyn symphonia::core::codecs::audio::AudioDecoder>,
    track: u32,
    rate: u32,
    buf: Vec<f32>,
}

impl FileDecoder {
    pub fn open(path: &Path, rate: u32) -> Result<FileDecoder, String> {
        use symphonia::core::codecs::audio::AudioDecoderOptions;
        use symphonia::core::formats::probe::Hint;
        use symphonia::core::formats::{FormatOptions, TrackType};
        use symphonia::core::io::MediaSourceStream;
        use symphonia::core::meta::MetadataOptions;
        let name = path.display();
        let file = std::fs::File::open(path).map_err(|e| format!("{name}: {e}"))?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let format = symphonia::default::get_probe()
            .probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|e| format!("{name}: {e}"))?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| format!("{name}: no audio"))?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .cloned()
            .ok_or_else(|| format!("{name}: no audio"))?;
        if params.sample_rate.is_some_and(|r| r != rate) {
            return Err(format!(
                "{name}: {} Hz, not {rate} (convert it: the sounds are not resampled)",
                params.sample_rate.unwrap_or(0)
            ));
        }
        let track = track.id;
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default())
            .map_err(|e| format!("{name}: {e}"))?;
        Ok(FileDecoder {
            path: path.to_path_buf(),
            format,
            decoder,
            track,
            rate,
            buf: Vec::new(),
        })
    }
}

impl Decode for FileDecoder {
    fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        use symphonia::core::errors::Error as SymError;
        let mut bad = 0;
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return Ok(false),
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(false);
                }
                Err(e) => return Err(format!("{}: {e}", self.path.display())),
            };
            if packet.track_id != self.track {
                continue;
            }
            let b = match self.decoder.decode(&packet) {
                Ok(b) => b,
                Err(SymError::DecodeError(_)) if bad < 50 => {
                    bad += 1;
                    continue;
                }
                Err(e) => return Err(format!("{}: {e}", self.path.display())),
            };
            let ch = b.spec().channels().count().max(1);
            if b.frames() == 0 {
                continue;
            }
            self.buf.resize(b.samples_interleaved(), 0.0);
            b.copy_to_slice_interleaved(&mut self.buf);
            if ch == 1 {
                out.extend_from_slice(&self.buf);
            } else {
                out.extend(
                    self.buf
                        .chunks_exact(ch)
                        .map(|f| f.iter().sum::<f32>() / ch as f32),
                );
            }
            return Ok(true);
        }
    }

    fn rewind(&mut self) -> Result<(), String> {
        *self = FileDecoder::open(&self.path, self.rate)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sounds::RATE;

    /// A "file" in memory, read in packets of 1024.
    struct Mem {
        data: Vec<f32>,
        pos: usize,
        rewinds: usize,
    }

    impl Mem {
        fn new(data: Vec<f32>) -> Mem {
            Mem {
                data,
                pos: 0,
                rewinds: 0,
            }
        }
    }

    impl Decode for Mem {
        fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
            if self.pos >= self.data.len() {
                return Ok(false);
            }
            let end = (self.pos + 1024).min(self.data.len());
            out.extend_from_slice(&self.data[self.pos..end]);
            self.pos = end;
            Ok(true)
        }
        fn rewind(&mut self) -> Result<(), String> {
            self.pos = 0;
            self.rewinds += 1;
            Ok(())
        }
    }

    fn noise(n: usize, seed: u32) -> Vec<f32> {
        let mut r = crate::sounds::noise::XorShift::new(seed);
        (0..n).map(|_| r.next_sample() * 0.1).collect()
    }

    fn ms(m: usize) -> usize {
        RATE as usize * m / 1000
    }

    /// Noise with 50 ms of silence at the start and 20 ms at the end (as fireplace): played
    /// over twenty loops, no 10 ms window ever drops under the noise's level by 3 dB (no gap)
    /// nor rises over it by 3 dB.
    #[test]
    fn many_loops_without_a_gap() {
        let mut f = vec![0.0; ms(50)];
        f.extend(noise(ms(3000), 5));
        f.extend(vec![0.0; ms(20)]);
        let mut l = Looper::new(Mem::new(f), RATE);
        let mut out = vec![0.0; ms(3000) * 20];
        for chunk in out.chunks_mut(ms(50)) {
            l.fill(chunk);
        }
        assert!(l.d.rewinds >= 19, "{} loops", l.d.rewinds);
        let level = 20.0 * (0.1f32 / 3f32.sqrt()).log10();
        for (i, w) in out.chunks_exact(ms(10)).enumerate() {
            let db = window_db(w);
            assert!(
                (db - level).abs() < 3.0,
                "window {i} ({} ms): {db} dB",
                i * 10
            );
        }
    }

    /// A slow sine that does not fit the file (a big jump at its seam): looped, no sample
    /// steps more than the sine's own steepest step does (no click).
    #[test]
    fn no_click_at_the_seam() {
        let n = ms(2700) + 123;
        let f: Vec<f32> = (0..n)
            .map(|i| 0.5 * (i as f32 * 2.0 * std::f32::consts::PI * 97.0 / RATE as f32).sin())
            .collect();
        let own = f
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        let seam = (f[n - 1] - f[0]).abs();
        assert!(seam > own * 10.0, "the file itself clicks at its seam");
        let mut l = Looper::new(Mem::new(f), RATE);
        let mut out = vec![0.0; n * 6];
        for c in out.chunks_mut(997) {
            l.fill(c);
        }
        let worst = out
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(
            worst <= own * 1.5,
            "a step of {worst} (the sine's own: {own})"
        );
    }

    /// The order of the samples: the first pass from the lead on, then the crossfade, then the
    /// file again from after the head; every pass the same length.
    #[test]
    fn the_passes_follow_each_other() {
        let n = ms(4000);
        // Loud, distinct values: sample i = 0.1 + i / n (no quiet edge).
        let f: Vec<f32> = (0..n).map(|i| 0.1 + i as f32 / n as f32 * 0.8).collect();
        let mut l = Looper::new(Mem::new(f.clone()), RATE);
        let mut out = vec![0.0; n * 3];
        for c in out.chunks_mut(4096) {
            l.fill(c);
        }
        let x = ms(XFADE_MS);
        let first = n - x;
        assert_eq!(&out[..first], &f[..first], "the first pass, as it is");
        let mid = first + x / 2;
        let t = (x as f32 / 2.0 + 0.5) / x as f32 * std::f32::consts::FRAC_PI_2;
        let want = f[n - x + x / 2] * t.cos() + f[x / 2] * t.sin();
        assert!((out[mid] - want).abs() < 1e-5, "the crossfade's middle");
        let period = n - x;
        assert_eq!(
            &out[first + x..first + x + 100],
            &f[x..x + 100],
            "then after the head"
        );
        assert_eq!(
            &out[first + period..first + period + 100],
            &out[first..first + 100],
            "every pass the same"
        );
    }

    #[test]
    fn a_short_file_loops_whole_and_an_empty_one_is_silence() {
        let f = noise(ms(300), 9);
        let mut l = Looper::new(Mem::new(f.clone()), RATE);
        let mut out = vec![0.0; f.len() * 3];
        l.fill(&mut out);
        assert_eq!(&out[f.len()..f.len() * 2], &f[..]);
        let mut l = Looper::new(Mem::new(vec![0.0; 100]), RATE);
        let mut out = vec![1.0; 500];
        l.fill(&mut out);
        assert!(out.iter().all(|&s| s == 0.0));
        let mut l = Looper::new(Mem::new(Vec::new()), RATE);
        l.fill(&mut out);
        assert!(l.failed);
        assert!(Source::failed(&l));
    }

    /// A file that breaks while it plays: what was decoded plays out, then the looper says it
    /// failed (the sounds turn it off).
    #[test]
    fn a_file_that_breaks_while_playing_says_so() {
        struct Breaks(Mem);
        impl Decode for Breaks {
            fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
                if self.0.rewinds > 0 {
                    return Err("broken".into());
                }
                self.0.read(out)
            }
            fn rewind(&mut self) -> Result<(), String> {
                self.0.rewind()
            }
        }
        let mut l = Looper::new(Breaks(Mem::new(noise(ms(4000), 3))), RATE);
        let mut out = vec![0.0; ms(1000)];
        l.fill(&mut out);
        assert!(!Source::failed(&l));
        for _ in 0..6 {
            l.fill(&mut out);
        }
        assert!(Source::failed(&l));
    }

    #[test]
    fn quiet_edges_are_found() {
        let w = ms(10);
        let mut s = vec![0.0; w * 5];
        s.extend(noise(w * 100, 1));
        s.extend(vec![0.0001; w * 2]);
        assert_eq!(quiet_lead(&s, w, ms(250)), w * 5);
        assert_eq!(quiet_lead_rev(&s, w, ms(250)), w * 2);
        assert_eq!(quiet_lead(&s, w, w * 3), w * 3, "at most max");
        assert_eq!(quiet_lead(&noise(w * 10, 2), w, ms(250)), 0);
    }

    /// The shipped files: each decodes, at 48 kHz mono, as long as it says.
    #[test]
    fn the_shipped_sounds_decode() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sounds/ambient");
        let mut found = 0;
        for key in crate::sounds::catalogue::FILE_KEYS {
            let p = dir.join(format!("{key}.ogg"));
            let mut d = FileDecoder::open(&p, RATE).unwrap_or_else(|e| panic!("{e}"));
            let mut all = Vec::new();
            while d.read(&mut all).unwrap() {}
            let secs = all.len() as f32 / RATE as f32;
            assert!((5.0..200.0).contains(&secs), "{key}: {secs} s");
            let peak = all.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            assert!(peak > 0.05 && peak <= 1.0, "{key}: peak {peak}");
            found += 1;
        }
        assert_eq!(found, 10);
    }
}
