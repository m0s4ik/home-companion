// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! "Good morning": after an alarm somebody stopped (if so chosen, Timers and alarms), or asked by
//! voice, the character says the time, the weather and what the day has. The words are the brain's
//! (`briefing.now`), asked for shortly before the alarm rings, the time is said here. They are said
//! only if they are ready within a few seconds; later, or with no voice, they are a card on the
//! home. An alarm that is snoozed, skipped, moved or that nobody stops gives none: what was asked
//! for it is thrown away. Once a day after an alarm; whenever a voice asks for it.

use super::*;
use crate::alarms::Now;
use crate::voice::Speech;

/// Asked for this long before the alarm (seconds).
const AHEAD: i64 = 90;
/// After Stop, said only within this time.
const SAID_WITHIN: Duration = Duration::from_secs(6);
/// Asked by voice: somebody waits for it.
const ASKED_WITHIN: Duration = Duration::from_secs(20);
/// After this the card is not worth it either; and without an answer it is asked for again.
const CARD_WITHIN: Duration = Duration::from_secs(120);
const AGAIN: Duration = Duration::from_secs(60);
/// The local hours in which an alarm is a morning's.
const HOURS: std::ops::Range<u32> = 4..12;

#[derive(Default)]
pub(super) struct Morning {
    asked: Option<Asked>,
    wanted: Option<Wanted>,
    last_id: i64,
    /// The local day of the last one given in the morning (also before a restart).
    pub(super) given: String,
}

/// The day's words, asked of the brain.
struct Asked {
    id: i64,
    at: Instant,
    text: Option<String>,
}

/// To be said, or shown.
struct Wanted {
    since: Instant,
    /// Said until then.
    until: Instant,
    /// "Good morning. It's 7:32." (None: said already).
    hello: Option<Line>,
    day: Option<Line>,
}

/// Words of his own, asked of the voice.
pub(super) struct Line {
    pub(super) voice: u64,
    pub(super) words: String,
    pub(super) speech: Option<Speech>,
}

fn is_morning(at: f64) -> bool {
    HOURS.contains(&Now::at(at as i64).hour)
}

impl Core {
    /// Once a second: the words are asked for while they may be needed, and thrown away when they
    /// are not any more.
    pub(super) fn morning_tick(&mut self) {
        if !self.morning_needed() {
            self.morning.asked = None;
            return;
        }
        let late = |a: &Asked| a.text.is_none() && a.at.elapsed() >= AGAIN;
        if self.morning.asked.as_ref().is_none_or(late) {
            self.morning_ask();
        }
    }

    /// Today's was given: a second alarm gives none, a voice that asks always has it.
    fn morning_done(&self) -> bool {
        self.morning.given == crate::usage::local_day(self.now() as i64)
    }

    fn morning_needed(&self) -> bool {
        if self.morning.wanted.is_some() {
            return true;
        }
        if !self.watch.manner.morning || self.morning_done() || !self.watch.settled() {
            return false;
        }
        let now = self.now();
        if is_morning(now) && (self.alarm_until.is_some() || self.rang.iter().any(|r| r.alarm)) {
            return true;
        }
        let soon = |t: i64| (0..=AHEAD).contains(&(t - now as i64)) && is_morning(t as f64);
        self.d.alarms.coming(now as i64).any(|(_, t)| soon(t))
            || (self.d.timers.snoozed().iter()).any(|s| soon(s.due_unix as i64))
    }

    fn morning_ask(&mut self) {
        self.morning.last_id += 1;
        let id = self.morning.last_id;
        self.morning.asked = Some(Asked {
            id,
            at: Instant::now(),
            text: None,
        });
        log::info!(event = "morning_asked", id = id; "good morning: the day's words asked of the brain");
        self.brain_send(crate::brain_link::briefing_now(
            id,
            &self.cfg.weather_entity,
        ));
    }

    /// The brain's words.
    pub(super) fn on_briefing(&mut self, id: i64, text: String) {
        let Some(a) = self.morning.asked.as_mut().filter(|a| a.id == id) else {
            log::info!(event = "morning_dropped", id = id; "good morning: words nobody waits for any more");
            return;
        };
        if text.trim().is_empty() {
            return;
        }
        // In its voice by the time it is needed.
        if let Some(v) = &self.d.voice {
            v.prepare(&text);
        }
        a.text = Some(text);
    }

    /// Somebody stopped an alarm, and it stays stopped.
    pub(super) fn alarm_stopped(&mut self) {
        if !self.watch.manner.morning || !is_morning(self.now()) || self.morning_done() {
            return;
        }
        let hello = self.good_morning();
        let hello = self.own_line(hello, true);
        self.morning_wanted(SAID_WITHIN, hello);
    }

    /// "Buongiorno" said to him: he has greeted, the day comes after.
    pub(super) fn morning_by_voice(&mut self) {
        // The alarm stopped by the same conversation gives no second one.
        self.rang.clear();
        self.morning_wanted(ASKED_WITHIN, None);
    }

    fn morning_wanted(&mut self, within: Duration, hello: Option<Line>) {
        let since = Instant::now();
        self.morning.wanted = Some(Wanted {
            since,
            until: since + within,
            hello,
            day: None,
        });
        self.morning_tick();
    }

    /// Another alarm rings meanwhile: after that one.
    pub(super) fn morning_wait_for_stop(&mut self) {
        self.morning.wanted = None;
    }

    /// The alarm rings again later: then, and with fresh words.
    pub(super) fn morning_not_yet(&mut self) {
        self.morning.wanted = None;
        self.morning.asked = None;
    }

    /// "Good morning. It's 7:32."
    pub(super) fn good_morning(&self) -> String {
        let n = Now::at(self.now() as i64);
        let time = format!("{}:{:02}", n.hour, n.minute);
        self.reflex_text("reflex_good_morning", &[("time", &time)])
    }

    /// Asked of the voice (None: there is none); `keep`: in its cache, for another time.
    pub(super) fn own_line(&mut self, words: String, keep: bool) -> Option<Line> {
        let v = self.d.voice.as_ref()?;
        let voice = self.next_voice_id;
        self.next_voice_id += 1;
        let online = self.ha.is_connected();
        match keep {
            true => v.say(voice, &words, online),
            false => v.say_once(voice, &words, online),
        }
        Some(Line {
            voice,
            words,
            speech: None,
        })
    }

    /// A voice that came, if it is this one's.
    pub(super) fn morning_voice(&mut self, r: &crate::voice::VoiceReply) -> bool {
        let Some(w) = &mut self.morning.wanted else {
            return false;
        };
        let lines = w.hello.iter_mut().chain(w.day.iter_mut());
        let Some(line) = lines.into_iter().find(|l| l.voice == r.id) else {
            return false;
        };
        line.speech = r.speech.clone();
        if line.speech.is_none() {
            // No voice now: only the card.
            w.until = Instant::now();
        }
        true
    }

    pub(super) fn morning_deadline(&self) -> Option<Instant> {
        let w = self.morning.wanted.as_ref()?;
        let shown = w.since + CARD_WITHIN;
        Some(if w.until > Instant::now() {
            w.until.min(shown)
        } else {
            shown
        })
    }

    /// After every event: said as soon as it can be, or shown when it cannot.
    pub(super) fn morning_step(&mut self) {
        let Some(w) = &self.morning.wanted else {
            return;
        };
        let now = Instant::now();
        if now >= w.since + CARD_WITHIN {
            log::info!(event = "morning_over"; "good morning: no words from the brain");
            self.morning_not_yet();
            return;
        }
        let Some(text) = self.morning.asked.as_ref().and_then(|a| a.text.clone()) else {
            return;
        };
        if now >= w.until || self.d.voice.is_none() {
            self.morning_not_yet();
            self.morning_given(text, false);
            return;
        }
        if w.day.is_none() {
            let line = self.own_line(text, true);
            if let Some(w) = &mut self.morning.wanted {
                w.day = line;
            }
            return;
        }
        let ready = |l: &Option<Line>| l.as_ref().is_none_or(|l| l.speech.is_some());
        let free = matches!(self.phase, Phase::Home | Phase::Offline)
            && !self.speaker_busy()
            && self.checking.is_none();
        if ready(&w.hello)
            && ready(&w.day)
            && free
            && let Some(w) = self.morning.wanted.take()
        {
            self.morning.asked = None;
            self.say_own(w.hello.into_iter().chain(w.day).collect(), Trigger::Morning);
            self.morning_given(text, true);
        }
    }

    /// Said as an answer of his: Stop, the stop word and the wake word end it. The words of a
    /// recipe stay on its page; the others take the screen as an answer does.
    pub(super) fn say_own(&mut self, lines: Vec<Line>, trigger: Trigger) {
        if self.conv.is_some() {
            // A stopped conversation still waiting for its late answer.
            self.close("stopped");
        }
        self.conv = Some(Conversation::new(self.next_id, trigger));
        self.next_id += 1;
        let words: Vec<&str> = lines.iter().map(|l| l.words.as_str()).collect();
        let words = words.join(" ");
        let speech: Vec<Speech> = lines.into_iter().filter_map(|l| l.speech).collect();
        log::info!(event = "own_words", trigger = trigger.name(); "said aloud: {}", trigger.name());
        self.speaking_text = words.clone();
        if trigger == Trigger::Recipe {
            self.ui(UiCommand::Recipe(RecipeDo::Reading));
        } else {
            self.ui(UiCommand::Heard(String::new()));
            self.ui(UiCommand::Answer(words.clone()));
        }
        self.wave.clear();
        self.play_own(&speech, &words);
        self.set_phase(Phase::Speaking);
    }

    /// Its card, and the brain knows: today's summary is not given twice.
    fn morning_given(&mut self, text: String, said: bool) {
        log::info!(event = "morning_card", said = said; "good morning on the screen");
        let now = self.now();
        if is_morning(now) && !self.morning_done() {
            self.morning.given = crate::usage::local_day(now as i64);
            if let Some(s) = &self.d.settings {
                s.save_good_morning(&self.morning.given);
            }
        }
        self.ui(UiCommand::Morning { text, said });
        self.brain_send(crate::brain_link::briefing_done());
    }
}
