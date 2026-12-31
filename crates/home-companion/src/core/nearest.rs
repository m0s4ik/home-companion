// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The wake word heard by other devices too (crate::nearest): a detection that stands waits to
//! know who answers, and one answered elsewhere leaves no trace here: no sound, nothing on the
//! screen, nothing to Home Assistant. Without `Deps::nearest` a detection goes straight on.

use super::*;
use crate::nearest::link::Event;
use crate::nearest::wire::Kind;
use crate::nearest::{BONUS, Detected, In, Out, Why};

/// Who was just spoken to is spoken to again.
const JUST_SPOKE: Duration = Duration::from_secs(8);

impl Core {
    pub(super) fn on_nearest(&mut self, e: Event, at: Instant) {
        let what = match e {
            Event::Up => In::Link(true),
            Event::Down => In::Link(false),
            Event::Msg(m) => {
                // Home Assistant gives this device's own back too: a free measure of the bus.
                if self.nearest.as_ref().is_some_and(|n| n.is_mine(&m)) {
                    let echo = self.nearest.as_ref().and_then(|n| n.echo(&m, at));
                    if let Some(t) = echo {
                        let ms = t.as_millis() as u64;
                        log::info!(event = "wake_echo", bus_ms = ms; "this device's own message came back in {ms} ms");
                    }
                    return;
                }
                if m.kind != Kind::Here {
                    let asked = self.checking.as_ref().map(|c| c.asked);
                    log::info!(
                        event = "wake_claim", kind = format!("{:?}", m.kind).to_lowercase().as_str(),
                        db = m.score as f64 / 10.0, bonus_db = m.bonus as f64 / 10.0, age_ms = m.age_ms, flags = m.flags,
                        late_ms = asked.map(|t| at.saturating_duration_since(t).as_millis() as u64);
                        "another device heard the wake word: {:?}, {:.1} dB", m.kind, m.score as f64 / 10.0
                    );
                }
                In::Msg(m)
            }
        };
        self.nearest_step(at, what);
    }

    pub(super) fn nearest_deadline(&self) -> Option<Instant> {
        self.nearest.as_ref()?.deadline()
    }

    /// "I am here", when it is time.
    pub(super) fn nearest_here(&mut self, now: Instant) {
        let mic_off = self.mic_off();
        if let (Some(n), Some(l)) = (&mut self.nearest, &self.d.nearest)
            && let Some(m) = n.introduce(now, mic_off)
        {
            l.send(m);
        }
    }

    pub(super) fn nearest_step(&mut self, at: Instant, what: In) {
        let Some(n) = &mut self.nearest else { return };
        let mut out = Vec::new();
        n.step(at, what, &mut out);
        for o in out {
            match o {
                Out::Send(m) => {
                    if let Some(l) = &self.d.nearest {
                        l.send(m);
                    }
                }
                Out::Answer { late } => {
                    if let Some(c) = self.checking.take_if(|c| c.kept) {
                        log::info!(event = "wake_here", late = late, waited_ms = c.asked.elapsed().as_secs_f64() * 1000.0; "this device answers");
                        self.wake_accepted(c.det, c.frames);
                    }
                    // Something else may have begun meanwhile (an announcement), or Home Assistant
                    // may be gone: the others are told, or nobody would answer.
                    let listens = self.phase == Phase::Listening
                        && self
                            .conv
                            .as_ref()
                            .is_some_and(|c| c.trigger == Trigger::Wake);
                    if !listens {
                        log::info!(event = "wake_not_taken", phase = self.phase.name(); "this device cannot answer now: left to the others");
                    }
                    self.nearest_step(Instant::now(), In::Started(listens));
                }
                Out::Quiet(Why::Elsewhere) => self.wake_elsewhere(),
                Out::Quiet(Why::GaveWay) => self.give_way(),
                Out::Quiet(Why::Dropped | Why::Busy) => {}
            }
        }
        self.nearest_here(Instant::now());
    }

    /// The other devices are told of a detection. `busy`: it is not for this device to answer.
    pub(super) fn nearest_detected(&mut self, at: Instant, busy: bool, checking: bool) {
        let recent =
            |t: Option<Instant>, d| t.is_some_and(|t| at.saturating_duration_since(t) <= d);
        let retry = self.cfg.wake_check.as_ref().map_or(WAKE_RETRY, |w| w.retry);
        let favoured = busy
            || self.interruptible()
            || self.phase == Phase::Ringing
            || self.noticing
            || self.question.is_some()
            || recent(self.spoke_at, JUST_SPOKE)
            || recent(self.wake_dropped, retry);
        // Without a score (no audio came with the detection) any other device hears better.
        let score = self
            .wake_score
            .unwrap_or_else(|| crate::nearest::measure::score(&[], None, false, &self.cfg.mic_cal));
        self.nearest_step(
            at,
            In::Detected(Detected {
                score,
                bonus: if favoured { BONUS } else { 0 },
                busy,
                checking,
            }),
        );
    }

    /// A detection that no check runs for. `answers`: this phase takes a wake word.
    pub(super) fn nearest_unchecked(&mut self, at: Instant, d: wakeword::Detection, answers: bool) {
        if answers && self.nearest.is_some() && self.checking.is_none() {
            self.checking = Some(WakeChecking {
                id: 0,
                det: d,
                audio: Vec::new(),
                frames: Vec::new(),
                asked: at,
                until: at,
                first: None,
                kept: true,
                interrupts: self.interruptible(),
                over_voice: false,
            });
            self.nearest_detected(at, false, false);
            return;
        }
        self.nearest_busy(at);
        self.wake_accepted(d, Vec::new());
    }

    /// A detection this device does not take, but the others are told of.
    pub(super) fn nearest_busy(&mut self, at: Instant) {
        // Thinking or speaking to somebody: who calls is likely the same person, and the others
        // must not answer instead. An announcement talks to nobody.
        if matches!(self.phase, Phase::Thinking | Phase::Speaking)
            && self
                .conv
                .as_ref()
                .is_some_and(|c| c.trigger != Trigger::Announcement && !c.policy.swallows())
        {
            self.nearest_detected(at, true, false);
        }
    }

    /// The wake check kept a detection: it goes on now, or when it is known who answers.
    pub(super) fn nearest_kept(&mut self, mut c: WakeChecking) {
        if self.nearest.is_none() {
            self.wake_accepted(c.det, c.frames);
            return;
        }
        c.kept = true;
        self.checking = Some(c);
        self.nearest_step(Instant::now(), In::Checked { kept: true });
    }

    /// Another device answers: back to the wake word as if nothing had been heard. It is no
    /// false wake: with the recordings on its audio stays among them, to compare the devices.
    fn wake_elsewhere(&mut self) {
        let Some(c) = self.checking.take() else {
            return;
        };
        self.wake_dropped = None;
        let score = self.wake_score.take();
        log::info!(
            event = "wake_elsewhere", db = score.map(|s| s.db() as f64), waited_ms = c.asked.elapsed().as_secs_f64() * 1000.0;
            "wake word {} answered by another device", c.det.name
        );
        if let Some(p) = (self.d.recorder.as_ref()).and_then(|r| r.save_context("elsewhere")) {
            let info = serde_json::json!({
                "answered": "elsewhere", "wake_word": c.det.name, "probability": c.det.probability,
                "wake_score": score.map(|s| s.json()),
            });
            let _ = std::fs::write(p.with_extension("json"), format!("{info:#}\n"));
        }
        self.wake_over();
    }

    /// A better device answers too: this one stops listening, if it only listened so far.
    fn give_way(&mut self) {
        let listens = self.phase == Phase::Listening
            && self
                .conv
                .as_ref()
                .is_some_and(|c| c.trigger == Trigger::Wake)
            && self.gate.as_ref().is_some_and(|g| g.want.is_none());
        log::info!(event = "wake_elsewhere", why = "gave way", done = listens; "a better device answers too: {}", if listens { "this one stops listening" } else { "too late to stop here" });
        if listens {
            self.drop_held("elsewhere");
        }
    }
}
