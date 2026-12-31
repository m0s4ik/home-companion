// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The timers and alarms that ring.

use super::*;

impl Core {
    pub(super) fn ring_due(&mut self) {
        // Alarms become timers that are already over (they ring once the conversation ends).
        let rung = self.d.alarms.due(crate::alarms::Now::local());
        if !rung.is_empty() {
            for a in &rung {
                log::info!(event = "alarm_rung", id = a.id; "alarm {} rings", a.time());
                self.d.timers.start_alarm(a.time(), now_unix());
            }
            self.ui(UiCommand::Alarms(self.d.alarms.list().to_vec()));
        }
        if self.phase.in_conversation() {
            return;
        }
        let due = self.d.timers.due(now_unix());
        if !due.is_empty() {
            self.ring(due);
        }
    }

    pub(super) fn ring(&mut self, ids: Vec<String>) {
        let connected = self.ha_ready();
        // A wake word said over an answer that ended meanwhile was not for this bell.
        if self.checking.as_ref().is_some_and(|c| c.interrupts) {
            self.cancel_check("ringing");
        }
        for id in ids {
            self.d.timers.mark_rung(&id);
            log::info!(event = "timer_rung", id = id.as_str(), connected = connected; "timer {id} rings");
            self.summary.rung.push(id.clone());
            let (now, ring) = (now_unix(), self.cfg.alarm_ring);
            if let Some(until) = self.d.timers.alarm_rings(&id, now + ring.as_secs_f64()) {
                // Begun before a restart: only what is left (and never more, whatever the clock).
                let left = (until - now).clamp(0.0, ring.as_secs_f64());
                let end = Instant::now() + Duration::from_secs_f64(left);
                self.alarm_until = self.alarm_until.max(Some(end));
            }
            if !self.ringing.contains(&id) {
                self.ringing.push(id);
            }
        }
        let waiting =
            self.ring_wait.is_some() || self.bell_at.is_some() || self.ring_speech.is_some();
        if self.bell.is_none() && !waiting {
            // First the words ("Il timer «Pasta» è finito"), then the bell; without a voice in
            // time, the bell at once.
            let text = self.ring_words();
            match &self.d.voice {
                Some(v) if !text.is_empty() => {
                    let id = self.next_voice_id;
                    self.next_voice_id += 1;
                    v.say(id, &text, self.ha.is_connected());
                    self.speaking_text = text;
                    self.ring_wait = Some((id, Instant::now() + RING_VOICE_WAIT));
                }
                // Not at once: the bell plays only in the ringing phase, set below.
                _ => self.bell_at = Some(Instant::now()),
            }
        }
        self.show_ringing();
        self.refresh_rows(true);
        self.set_phase(Phase::Ringing);
    }

    pub(super) fn start_bell(&mut self) {
        // The words are over: "basta" is the user's again.
        self.speaking_text.clear();
        self.speaking_since = None;
        self.speaking_len = None;
        if self.bell.is_none() && self.phase == Phase::Ringing {
            self.bell = Some(self.d.player.play_repeated(
                &self.cues.bell,
                self.cfg.bell_repeats.max(1),
                self.cfg.bell_gap,
            ));
        }
    }

    /// What the ringing says: each timer by its name (or its length), each alarm by its time.
    fn ring_words(&self) -> String {
        let words: Vec<String> = self
            .ringing
            .iter()
            .filter_map(|id| {
                let t = self.d.timers.get(id)?;
                Some(if self.d.timers.is_alarm(id) {
                    // "7:30", not "07:30" (said "zero sette").
                    let l = t.label();
                    let time = l
                        .strip_prefix('0')
                        .filter(|r| r.starts_with(|c: char| c.is_ascii_digit()))
                        .unwrap_or(&l);
                    self.reflex_text("ring_alarm", &[("time", time)])
                } else if t.name.as_ref().is_some_and(|n| !n.trim().is_empty()) {
                    self.reflex_text("ring_timer_named", &[("name", &t.label())])
                } else {
                    let d = self.said_duration(t.total_seconds as f64);
                    self.reflex_text("ring_timer", &[("duration", &d)])
                })
            })
            .collect();
        words.join(" ")
    }

    pub(super) fn show_ringing(&self) {
        let cards = self
            .ringing
            .iter()
            .map(|id| {
                (
                    self.d
                        .timers
                        .get(id)
                        .map_or_else(|| "Timer".into(), |t| t.label()),
                    if self.d.timers.is_alarm(id) {
                        "alarm"
                    } else {
                        "timer"
                    }
                    .to_string(),
                )
            })
            .collect();
        self.ui(UiCommand::Messages(cards));
    }

    /// Nobody stopped the alarms that rang to their end: a card says so.
    pub(super) fn tell_missed_alarms(&self) {
        for id in self.ringing.iter().filter(|id| self.d.timers.is_alarm(id)) {
            if let Some(t) = self.d.timers.get(id) {
                log::warn!(event = "alarm_missed", id = id.as_str(); "alarm {} rang to its end, nobody stopped it", t.label());
                self.ui(UiCommand::AlarmMissed(t.label()));
            }
        }
    }

    pub(super) fn stop_bell(&mut self) {
        if let Some(b) = self.bell.take() {
            self.d.player.stop(b);
        }
        self.clear_ringing();
    }

    /// The bell is over (stopped or played out): the rung timers are done.
    pub(super) fn clear_ringing(&mut self) {
        if let Some(b) = self.bell.take() {
            self.d.player.stop(b);
        }
        self.ring_wait = None;
        self.bell_at = None;
        self.alarm_until = None;
        if let Some(s) = self.ring_speech.take() {
            s.abort();
        }
        for id in std::mem::take(&mut self.ringing) {
            self.d.timers.remove(&id);
            log::info!(event = "timer_removed", id = id.as_str(); "timer {id} done");
        }
        self.ui(UiCommand::Messages(Vec::new()));
        self.refresh_rows(true);
        if self.phase == Phase::Ringing {
            self.go_idle();
        }
    }

    pub(super) fn refresh_rows(&mut self, force: bool) {
        let rows = self.d.timers.rows(now_unix());
        if force || rows != self.last_rows {
            self.last_rows = rows.clone();
            self.ui(UiCommand::Timers(rows));
        }
    }
}

/// How long a timer's words may keep its bell waiting (a phrase not in the cache comes from
/// Home Assistant in 1-2 s).
const RING_VOICE_WAIT: Duration = Duration::from_millis(3000);
