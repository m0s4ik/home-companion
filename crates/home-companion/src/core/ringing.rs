// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The timers and alarms that ring.

use super::waking::Waking;
use super::*;

/// What the core keeps of the alarms besides their list.
#[derive(Debug, Default)]
pub(super) struct Watch {
    /// The clock can be believed (crate::clock); once it can, it stays so.
    settled: bool,
    /// It was set from the network (Clock::sure): it stays so too.
    sure: bool,
    /// The last look: the wall clock and the steady one, to see the time jump.
    looked: Option<(f64, Instant)>,
    pub(super) manner: crate::alarms::Manner,
    /// The snoozed alarms last sent to the screen.
    snoozed: Vec<crate::timers::Snoozed>,
    /// The brain's next reminder (UiEvent::NextReminder).
    pub(super) reminder: Option<i64>,
    /// The next alarm as Home Assistant was last told (None: not yet).
    pub(super) next_told: Option<Option<(String, i64)>>,
    /// Who stopped what rang before the conversation ([`Core::rang_heard`]).
    rang_by: &'static str,
}

/// A timer or an alarm that was ringing when the user began to talk.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Rang {
    /// As the timer's; an alarm's is its time.
    pub(super) name: Option<String>,
    pub(super) alarm: bool,
    /// An alarm's, if it wakes with one.
    pub(super) station: Option<crate::radio::Station>,
    /// A timer's that another room asked for.
    origin: Option<crate::timers::Origin>,
}

/// The time jumped if the wall clock moved this much more, or less, than the steady one (which
/// stands still while the device sleeps), in seconds.
const JUMP: f64 = 30.0;

/// How long the bell of an alarm takes to rise.
pub(super) const RISE: Duration = Duration::from_secs(30);
/// How much softer than the alarm's volume it starts, in dB.
const RISE_DB: f32 = 18.0;
/// An alarm, and nothing else, sounds at least at this volume (percent; its bell starts softer and
/// rises to it): at the lowest step, 38 dB under the highest, it would wake nobody.
const ALARM_FLOOR: u8 = 50;

/// How much under the alarm's volume its bell sounds `since` its start (dB), even steps to the ear.
pub(super) fn risen(since: Duration, rise: Duration) -> f32 {
    if since >= rise {
        return 0.0;
    }
    RISE_DB * (since.as_secs_f32() / rise.as_secs_f32() - 1.0)
}

impl Watch {
    pub(super) fn settled(&self) -> bool {
        self.settled
    }
}

impl Core {
    /// The wall clock, seconds since the epoch.
    pub(super) fn now(&self) -> f64 {
        self.cfg.clock.now()
    }

    /// Whether the alarms can be judged by the clock now; after a jump of the time, those that
    /// would have rung meanwhile are told.
    fn watch_clock(&mut self, now: f64) -> bool {
        let steady = Instant::now();
        let mut jumped = (self.watch.looked.replace((now, steady)))
            .is_some_and(|(n, t)| ((now - n) - (steady - t).as_secs_f64()).abs() > JUMP);
        if !self.watch.settled {
            if !self.cfg.clock.settled() {
                return false;
            }
            self.watch.settled = true;
            jumped = true;
            log::info!(event = "clock_settled"; "the clock can be believed: the alarms go by it");
        }
        self.watch.sure = self.watch.sure || self.cfg.clock.sure();
        (self.d.alarms).clock_is(self.watch.sure, jumped, now as i64);
        if jumped {
            let ring = self.cfg.alarm_ring.as_secs_f64();
            for time in self.d.timers.alarms_over(now, ring, &self.ringing) {
                self.tell_passed(time);
            }
        }
        true
    }

    fn tell_passed(&self, time: String) {
        log::warn!(event = "alarm_passed"; "alarm {time}: its time passed with the device off, asleep or its clock wrong");
        self.tell_alarm(&time, AlarmFact::Missed { rang: false });
        self.ui(UiCommand::AlarmPassed(time));
    }

    pub(super) fn ring_due(&mut self) {
        let now = self.now();
        let settled = self.watch_clock(now);
        if settled {
            // Alarms become timers that are already over (they ring once the conversation ends).
            // Its whole minute at least: an alarm set for this very one rings.
            let late = self.cfg.alarm_ring.as_secs().max(60) as i64;
            let found = self.d.alarms.due(now as i64, late);
            for a in &found.rings {
                log::info!(event = "alarm_rung", id = a.id; "alarm {} rings", a.time());
                let id = self.d.timers.start_alarm(a.time(), now);
                self.d.timers.wakes_with(&id, a.station.clone());
            }
            for a in &found.missed {
                self.tell_passed(a.time());
            }
            for (a, at) in &found.skipped {
                log::info!(event = "alarm_skipped", id = a.id; "alarm {}: skipped, as asked", a.time());
                if now as i64 - at <= late {
                    self.tell_alarm(&a.time(), AlarmFact::Skipped);
                }
            }
            if found != Default::default() {
                self.ui(UiCommand::Alarms(self.d.alarms.list().to_vec()));
            }
        }
        let mut due = self.d.timers.due(now);
        if !settled {
            due.retain(|id| !self.d.timers.is_alarm(id));
        }
        if !due.is_empty() && self.recipe_gives_way() {
            // Back home, which came here again and had them ring.
            return;
        }
        if self.phase.in_conversation() {
            return;
        }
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
        let only_timers = self.alarm_until.is_none();
        let new: Vec<String> = (ids.iter())
            .filter(|id| !self.ringing.contains(id))
            .filter_map(|id| self.d.timers.get(id).filter(|t| t.alarm))
            .map(|t| t.label())
            .collect();
        for id in ids {
            self.d.timers.mark_rung(&id);
            log::info!(event = "timer_rung", id = id.as_str(), connected = connected; "timer {id} rings");
            self.summary.rung.push(id.clone());
            let (now, ring) = (self.now(), self.cfg.alarm_ring);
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
        if only_timers && self.alarm_until.is_some() {
            // The one stopped before it, if any, has nothing more to say.
            self.morning_wait_for_stop();
            // From here on it sounds as an alarm, also if a timer was ringing.
            self.hush();
            self.waking = self.waking_wanted();
            let lead =
                (self.d.volume.as_mut()).map_or(Duration::ZERO, |v| v.alarm_begins(ALARM_FLOOR));
            let rise = match self.watch.manner.rising {
                true => self.cfg.alarm_rise,
                false => Duration::ZERO,
            };
            let at = Instant::now() + lead;
            // Softly the bell alone; the words once it has risen.
            self.rise = Some((at, rise));
            self.bell_at = Some(at);
        } else if self.radio_wakes() {
            // A timer over the station is only on the card; an alarm without one wants the bell.
            if !matches!(self.waking_wanted(), Waking::Radio(_)) {
                self.bell_instead(super::waking::OTHER_ALARM);
            }
        } else if self.bell.is_none() && !waiting {
            self.say_ringing();
        }
        self.show_ringing();
        self.refresh_rows(true);
        self.set_phase(Phase::Ringing);
        let radio = self.radio_wakes();
        for time in new {
            self.tell_alarm(&time, AlarmFact::Ringing { radio });
        }
    }

    /// What sounds of the ringing stops.
    fn hush(&mut self) {
        if let Some(b) = self.bell.take() {
            self.d.player.stop(b);
        }
        if let Some(s) = self.ring_speech.take() {
            s.abort();
        }
        self.end_waking();
        self.ring_wait = None;
        self.bell_at = None;
        self.rise = None;
    }

    /// The speaker for the ringing: an alarm's has its own volume, raised from now on; a timer's is
    /// that of the music, which nothing holds back at night.
    pub(super) fn ring_player(&mut self) -> audio::Player {
        if self.alarm_until.is_none() {
            return self.d.player.for_rest();
        }
        if let Some(v) = &mut self.d.volume {
            v.alarm_sounds();
        }
        self.d.player.for_alarm()
    }

    /// First the words ("Il timer «Pasta» è finito"), then the bell; without a voice in time, the
    /// bell at once.
    fn say_ringing(&mut self) {
        let text = self.ring_words();
        match &self.d.voice {
            Some(v) if !text.is_empty() => {
                let id = self.next_voice_id;
                self.next_voice_id += 1;
                v.say(id, &text, self.ha.is_connected());
                self.speaking_text = text;
                self.ring_wait = Some((id, Instant::now() + RING_VOICE_WAIT));
            }
            // Not at once: the bell plays only in the ringing phase.
            _ => self.bell_at = Some(Instant::now()),
        }
    }

    pub(super) fn start_bell(&mut self) {
        // The words are over: "basta" is the user's again.
        self.speaking_text.clear();
        self.speaking_since = None;
        self.speaking_len = None;
        if self.start_radio_ring() {
            return;
        }
        if self.bell.is_none() && self.phase == Phase::Ringing {
            let player = self.ring_player();
            let percent = self.d.volume.as_ref().map_or(100, |v| v.alarm_percent());
            if let Some((since, rise)) = self.rise {
                let db = risen(since.elapsed(), rise);
                if db < 0.0 {
                    // One ring at a time, each louder.
                    self.summary.bells.push((percent, db));
                    self.bell = Some(player.play(&self.cues.bell.softer(db)));
                } else {
                    self.rise = None;
                    self.say_ringing();
                }
                return;
            }
            self.summary.bells.push((percent, 0.0));
            self.bell = Some(player.play_repeated(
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
                        .map_or_else(|| "Timer".into(), |t| self.timer_label(t)),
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
                self.tell_alarm(&t.label(), AlarmFact::Missed { rang: true });
                self.ui(UiCommand::AlarmMissed(t.label()));
            }
        }
    }

    pub(super) fn stop_bell(&mut self) {
        self.clear_ringing();
    }

    /// Stop, by touch or with the stop word.
    pub(super) fn stop_ringing(&mut self, by: &'static str) {
        let rang = self.what_rings();
        self.stop_bell();
        self.stays_stopped(&rang, by);
    }

    /// Somebody stopped these, and they stay so.
    fn stays_stopped(&mut self, rang: &[Rang], by: &'static str) {
        for r in rang.iter().filter(|r| r.alarm) {
            self.tell_alarm(r.name.as_deref().unwrap_or(""), AlarmFact::Stopped { by });
        }
        if rang.iter().any(|r| r.alarm) {
            self.awake_at_night();
            self.alarm_stopped();
        }
    }

    /// One of those that ring stops, and the others ring on.
    pub(super) fn silence_one(&mut self, id: &str, by: &'static str) {
        if self.ringing.iter().all(|r| r == id) {
            self.stop_ringing(by);
            return;
        }
        self.ringing.retain(|r| r != id);
        self.d.timers.remove(id);
        log::info!(event = "timer_removed", id = id, by = by; "timer {id} done, others ring");
        self.show_ringing();
        self.refresh_rows(true);
    }

    /// The bell is over (stopped or played out): the rung timers are done.
    pub(super) fn clear_ringing(&mut self) {
        self.hush();
        self.alarm_until = None;
        if let Some(v) = &mut self.d.volume
            && v.alarm_over()
        {
            let percent = v.percent();
            self.ui(UiCommand::VolumeNow(percent));
        }
        // The night may have ended while it rang.
        self.hold_for_the_night();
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

    fn what_rings(&self) -> Vec<Rang> {
        (self.ringing.iter())
            .filter_map(|id| self.d.timers.get(id))
            .map(|t| Rang {
                name: t.name.clone(),
                alarm: t.alarm,
                station: t.station.clone(),
                origin: t.origin.clone(),
            })
            .collect()
    }

    /// The wake word, or Talk, over what rings: it stops, and is remembered until the conversation
    /// is over ([`Core::rang_is_over`]), for "snooze" and "five more minutes".
    pub(super) fn talk_over_the_bell(&mut self, trigger: Trigger) {
        let rang = self.what_rings();
        // On the disk before it is stopped, as snoozed: a crash or a power cut while they talk does
        // not lose it.
        let (now, seconds) = (self.now(), u64::from(self.watch.manner.snooze) * 60);
        for r in rang.iter().filter(|r| r.alarm) {
            let name = r.name.clone().unwrap_or_default();
            self.d.timers.hold_alarm(name, seconds, now);
        }
        self.stop_bell();
        self.start_conversation(trigger);
        self.rang_unsure = !rang.is_empty();
        self.rang = rang;
    }

    /// What rang was stopped by a person: a reflex, a house command done, the agent's `alarms` tool,
    /// the stop word, a touch on Stop. Never the mere words of an answer: a model answers the
    /// television just as well.
    pub(super) fn rang_heard(&mut self, by: &'static str) {
        if std::mem::take(&mut self.rang_unsure) {
            self.watch.rang_by = by;
        }
        self.d.timers.let_go();
    }

    /// The stop word over a station that wakes: somebody on the radio may have said it, so the
    /// alarm is not over, it rings again after the minutes chosen (the home and the page say
    /// when), then with the bell: over that the stop word ends it. A touch on Stop ends it now.
    pub(super) fn snooze_the_station(&mut self, why: &str) {
        let alarms = with_the_bell(self.what_rings());
        log::info!(event = "alarm_radio_snoozed", by = why; "{why} over the alarm's station: it rings again");
        self.stop_bell();
        self.ring_again(alarms, None, by::STOP_WORD);
    }

    /// Nothing is said any more about what rang. The one place that decides it: once something was
    /// understood ([`Core::rang_heard`]) it stays stopped, an alarm too; if not, an alarm rings again.
    pub(super) fn rang_is_over(&mut self) {
        if self.rang.is_empty() || self.phase.in_conversation() || self.rang_not_understood() {
            return;
        }
        log::info!(event = "rang_over", n = self.rang.len(); "what rang before the conversation stays stopped");
        let rang = std::mem::take(&mut self.rang);
        self.stays_stopped(&rang, self.watch.rang_by);
    }

    /// The wake word over an alarm and then no words, an answer that is only words, an error or no
    /// Home Assistant: it may have been the television, or somebody half asleep. The alarm rings again
    /// after the minutes chosen (the home and the page say when); a timer does not.
    pub(super) fn rang_not_understood(&mut self) -> bool {
        if !std::mem::take(&mut self.rang_unsure) || !self.rang.iter().any(|r| r.alarm) {
            return false;
        }
        log::info!(event = "alarm_not_understood"; "nothing understood after the wake word over the alarm: it rings again");
        let alarms = with_the_bell(std::mem::take(&mut self.rang));
        self.ring_again(alarms, None, by::NOT_UNDERSTOOD);
        self.d.timers.let_go();
        true
    }

    /// "Snooze", "+1 minute": what rings stops, and each rings again as what it is.
    pub(super) fn snooze(&mut self) {
        if self.phase != Phase::Ringing {
            return;
        }
        let rang = self.what_rings();
        self.stop_bell();
        self.ring_again(rang, None, by::TOUCH);
    }

    /// Each rings again as what it is after so many minutes; None: a timer in one, an alarm after
    /// those chosen. After how long the first does, in seconds.
    pub(super) fn ring_again(
        &mut self,
        rang: Vec<Rang>,
        minutes: Option<u32>,
        by: &'static str,
    ) -> Option<u64> {
        if rang.iter().any(|r| r.alarm) {
            self.morning_not_yet();
        }
        let now = self.now();
        let mut first = None;
        for Rang {
            name,
            alarm,
            station,
            origin,
        } in rang
        {
            let or = if alarm { self.watch.manner.snooze } else { 1 };
            let seconds = u64::from(minutes.unwrap_or(or)) * 60;
            first = Some(first.map_or(seconds, |f: u64| f.min(seconds)));
            let id = if alarm {
                let time = name.unwrap_or_default();
                let until = now as i64 + seconds as i64;
                self.tell_alarm(&time, AlarmFact::Snoozed { by, until });
                let id = (self.d.timers).snooze_alarm(time, seconds, now);
                self.d.timers.wakes_with(&id, station);
                id
            } else {
                let id = self.d.timers.start_local(name, seconds, now);
                // A new one of this room's: only its label tells where it came from.
                self.d.timers.comes_from(&id, None, origin);
                id
            };
            log::info!(event = "timer_snoozed", id = id.as_str(), alarm = alarm, seconds = seconds; "{id} rings again in {seconds} s");
        }
        self.refresh_rows(true);
        first
    }

    /// The alarm of this time is gone, or off: it does not ring again if it was snoozed, and so it
    /// is stopped (what Home Assistant does after an alarm waits for that).
    pub(super) fn drop_snoozed(&mut self, time: &str, by: &'static str) {
        for s in self.d.timers.snoozed().iter().filter(|s| s.time == time) {
            self.d.timers.cancel(&s.id);
            log::info!(event = "timer_cancelled", id = s.id.as_str(), by = "alarm"; "snoozed alarm {time}: not again");
            self.tell_alarm(time, AlarmFact::Stopped { by });
        }
        self.refresh_rows(true);
    }

    pub(super) fn refresh_rows(&mut self, force: bool) {
        let mut rows = self.d.timers.rows(self.now());
        for r in &mut rows {
            if let Some(t) = self.d.timers.get(&r.id) {
                r.name = self.timer_label(t);
            }
        }
        if force || rows != self.last_rows {
            self.last_rows = rows.clone();
            self.ui(UiCommand::Timers(rows));
        }
        let snoozed = self.d.timers.snoozed();
        if snoozed != self.watch.snoozed {
            self.watch.snoozed = snoozed.clone();
            self.ui(UiCommand::Snoozed(snoozed));
        }
    }
}

/// The alarms of these, to ring again though nobody asked for it: with the bell, or a station that
/// says "stop" or the wake word itself would put them off for ever.
fn with_the_bell(rang: Vec<Rang>) -> Vec<Rang> {
    let alarms = rang.into_iter().filter(|r| r.alarm);
    alarms.map(|r| Rang { station: None, ..r }).collect()
}

/// How long a timer's words may keep its bell waiting (a phrase not in the cache comes from
/// Home Assistant in 1-2 s).
const RING_VOICE_WAIT: Duration = Duration::from_millis(3000);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bell_rises_to_the_volume_and_no_further() {
        let at = |s| risen(Duration::from_secs(s), RISE);
        assert_eq!(at(0), -RISE_DB);
        assert_eq!(at(15), -RISE_DB / 2.0);
        assert!((0..30).all(|s| at(s) < at(s + 1)));
        assert_eq!((at(30), at(300)), (0.0, 0.0));
    }

    /// Even at the start it is not under the lowest step of the volume (2 dB each 5 %).
    #[test]
    fn it_starts_where_the_lowest_volume_is() {
        let c = crate::volume::Curve {
            min_amp: 47,
            max_amp: 85,
            step: 5,
        };
        assert!(c.amp(ALARM_FLOOR) as f32 - RISE_DB >= c.amp(5) as f32);
    }
}
