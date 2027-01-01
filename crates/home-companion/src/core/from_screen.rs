// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What the screen asks, and the brain's questions on it.

use super::*;

impl Core {
    pub(super) fn on_ui(&mut self, e: UiEvent) {
        log::debug!("ui: {e:?}");
        match e {
            UiEvent::Talk if self.mic_switch_off => {
                // It would listen to silence: the card says why.
                self.ui(UiCommand::MicSwitch(false));
            }
            UiEvent::Talk => match self.phase {
                Phase::Home | Phase::Offline | Phase::Error => {
                    self.start_conversation(Trigger::Talk)
                }
                Phase::Ringing => self.talk_over_the_bell(Trigger::Talk),
                _ => {}
            },
            UiEvent::Stop => {
                self.rang_heard(by::TOUCH);
                let trigger = self.conv.as_ref().map(|c| c.trigger);
                if stop_is_a_false_wake(self.phase, trigger) {
                    // Andrea, 2026-11-15: Stop right after the wake word means it woke by mistake.
                    log::info!(event = "false_wake", via = "stop"; "Stop while listening after the wake word: a false alarm");
                    self.on_false_wake("stop");
                } else {
                    self.on_stop(by::TOUCH);
                }
            }
            UiEvent::FalseWake => self.on_false_wake("button"),
            UiEvent::Intercom(c) => self.on_intercom(c),
            UiEvent::Question(id, text) => self.on_question(id, text, false, false),
            UiEvent::PinQuestion(id, text) => self.on_question(id, text, true, false),
            UiEvent::CancelQuestion { id, text, pin } => self.on_question(id, text, pin, true),
            UiEvent::QuestionAnswer { id, yes } => {
                self.on_question_answer(id, yes, crate::brain_link::Via::Screen)
            }
            UiEvent::PinAnswer(id) => {
                self.on_question_answer(id, true, crate::brain_link::Via::Pin)
            }
            UiEvent::QuestionPending(id, until_ms) => self.on_question_pending(id, until_ms),
            UiEvent::QuestionClosed { id, yes, via } => self.on_question_closed(id, yes, &via),
            UiEvent::MessageOk(_) => {
                if !self.ringing.is_empty() {
                    log::info!(event = "bell_stopped", by = "ok"; "bell stopped (OK)");
                    self.stop_ringing(by::TOUCH);
                }
            }
            UiEvent::Language(code) => {
                if let Some(s) = &self.d.settings {
                    s.save_language(&code);
                }
                self.words = load_words(&self.cfg.locales_dir, &code);
                if let Some(r) = &mut self.d.reflexes {
                    r.set_language(&code);
                }
            }
            UiEvent::HomeAssistant => log::info!("Home Assistant button: dashboards are M6"),
            UiEvent::Suspend => self.suspend(),
            UiEvent::WakeSensitivity(s) => {
                if let Some(st) = &self.d.settings {
                    st.save_wake_sensitivity(s);
                }
                self.d.mic.set_wake_sensitivity(s);
            }
            UiEvent::ListenSound(s) => {
                log::info!(event = "listen_sound", value = s.key(); "listening sound: {}", s.key());
                self.listen_sound = s;
            }
            UiEvent::ConversationMode(on) => {
                log::info!(event = "conversation_mode", on = on; "conversation mode {}", if on { "on" } else { "off" });
                self.conversation_mode = on;
            }
            UiEvent::ConversationMax(n) => {
                log::info!(event = "conversation_max", times = n; "conversation mode: {n} in a row at most");
                self.follow_up_max = n;
            }
            UiEvent::VoiceOffset(steps) => {
                log::info!(event = "voice_offset", steps = steps; "his voice: {steps:+} steps from the volume");
                if let Some(v) = &mut self.d.volume {
                    v.set_voice_steps(steps);
                }
            }
            UiEvent::NightCap(percent) => {
                log::info!(event = "night_cap", percent = percent; "his voice at night: {percent}% at most (0: as by day)");
                self.night_cap = percent;
                self.hold_for_the_night();
            }
            UiEvent::ControlTile(k) => self.on_control_tile(&k),
            UiEvent::MusicToggle if self.radio_is_music() => {
                self.radio_command(crate::radio::Command::Toggle)
            }
            UiEvent::MusicNext if self.radio_is_music() => {
                self.radio_command(crate::radio::Command::Next)
            }
            UiEvent::MusicPrevious if self.radio_is_music() => {
                self.radio_command(crate::radio::Command::Previous)
            }
            UiEvent::Radio(c) => self.radio_command(c),
            UiEvent::Sounds(c) => self.sounds_command(c),
            UiEvent::Player(e) => self.sendspin_from_screen(e),
            UiEvent::MusicToggle => self.on_music_toggle(),
            UiEvent::MusicTimer(minutes) => {
                self.set_music_timer(minutes);
            }
            UiEvent::MusicNext => self.music_remote(crate::airplay::Remote::Next),
            UiEvent::HouseDone => self.on_house_done(),
            UiEvent::SentenceDone(conv) => self.on_sentence_done(conv),
            UiEvent::LaterSet => {
                if let Some(c) = &mut self.conv {
                    c.for_later = true;
                }
                self.on_house_done();
            }
            UiEvent::LaterNotSet(text) if self.question.is_some() => {
                self.after_question.push(text);
            }
            UiEvent::LaterNotSet(text) => {
                if self.phase != Phase::Ringing && !self.dnd(now_unix()) {
                    self.cue("error");
                }
                self.notice(&text);
            }
            UiEvent::MirrorStop => {
                if let Some(m) = &self.d.music {
                    m.drop_session();
                }
            }
            UiEvent::MusicPrevious => self.music_remote(crate::airplay::Remote::Previous),
            // The screen's tile: as the reflex would (the core's side of it, the sounds, is
            // the reflexes'; the screen hears it back as UiCommand::DoNotDisturb).
            UiEvent::DoNotDisturb(until) => {
                log::info!(event = "dnd", on = until.is_some(), by = "control"; "do not disturb {}", if until.is_some() { "on" } else { "off" });
                self.set_dnd(until);
                self.ui(UiCommand::DoNotDisturb(until));
            }
            UiEvent::TimerStart(secs, name) => {
                let now = self.now();
                let id = self.d.timers.start_local(name, secs, now);
                log::info!(event = "timer_started", id = id.as_str(), seconds = secs, by = "touch"; "timer {id}: {secs} s (touch)");
                self.refresh_rows(true);
            }
            UiEvent::TimerPause(id) => {
                let now = self.now();
                self.d.timers.toggle_pause(&id, now);
                self.refresh_rows(true);
            }
            UiEvent::TimerCancel(id) => {
                let snoozed = self.d.timers.snoozed().into_iter().find(|s| s.id == id);
                if self.d.timers.cancel(&id).is_some() {
                    if let Some(s) = snoozed {
                        self.tell_alarm(&s.time, AlarmFact::Stopped { by: by::TOUCH });
                    }
                    log::info!(event = "timer_cancelled", id = id.as_str(), by = "touch"; "timer {id} cancelled (touch)");
                }
                self.refresh_rows(true);
            }
            UiEvent::Snooze => self.snooze(),
            UiEvent::RecipeState { open, timer } => self.recipe_state(open, timer),
            UiEvent::RecipeSay { words, step } => self.recipe_say(words, step),
            UiEvent::RecipeQuiet => self.recipe_quiet(),
            UiEvent::RecipeTimer {
                step,
                seconds,
                name,
            } => {
                let now = self.now();
                let id = self.d.timers.start_local(Some(name), seconds, now);
                log::info!(event = "timer_started", id = id.as_str(), seconds = seconds, by = "recipe"; "timer {id}: {seconds} s (recipe)");
                // Before its row, which the screen looks for by this id.
                self.ui(UiCommand::RecipeTimer { step, id });
                self.refresh_rows(true);
            }
            UiEvent::Alarms(m) => {
                log::info!(event = "alarm_manner"; "alarms: {m:?}");
                self.watch.manner = m;
            }
            UiEvent::AlarmSave(h, m, days, sound) => {
                self.set_alarm((h, m), days, sound, "screen");
            }
            UiEvent::AlarmToggle(id, on) => {
                self.d.alarms.set_on(id, on);
                let time = (self.d.alarms.list().iter().find(|a| a.id == id)).map(|a| a.time());
                if let Some(time) = time.filter(|_| !on) {
                    self.drop_snoozed(&time, by::TOUCH);
                }
                self.ui(UiCommand::Alarms(self.d.alarms.list().to_vec()));
            }
            UiEvent::AlarmsBack(undo) => self.alarms_back(undo),
            UiEvent::NextReminder(at) => self.watch.reminder = at,
            UiEvent::Notice(on) => {
                self.noticing = on;
                self.refresh_stop_listening();
            }
            UiEvent::AlarmDelete(id) => {
                if let Some(a) = self.d.alarms.remove(id) {
                    self.drop_snoozed(&a.time(), by::TOUCH);
                }
                self.ui(UiCommand::Alarms(self.d.alarms.list().to_vec()));
            }
            UiEvent::CountdownTick => {
                if !self.speaker_busy() {
                    self.cue("tick");
                }
            }
            UiEvent::Tap => {
                // Not over an answer, the bell or a stream (the speaker is busy then), and not
                // with do not disturb (the buttons are silent then, as the cards).
                if !self.speaker_busy()
                    && !matches!(self.phase, Phase::Speaking | Phase::Ringing)
                    && !self.dnd(now_unix())
                {
                    self.cue("tap");
                }
            }
            UiEvent::Home => {
                if !self.speaker_busy()
                    && !matches!(self.phase, Phase::Speaking | Phase::Ringing)
                    && !self.dnd(now_unix())
                {
                    self.cue("home");
                }
            }
            UiEvent::Say(text) => {
                let quiet = self.dnd(now_unix());
                self.say_of_the_screen(&text, quiet);
            }
            UiEvent::SayAnyway(text) => self.say_of_the_screen(&text, false),
            UiEvent::Failed => {
                if !self.speaker_busy()
                    && !matches!(self.phase, Phase::Speaking | Phase::Ringing)
                    && !self.dnd(now_unix())
                {
                    self.cue("error");
                }
            }
            UiEvent::Success => {
                if !self.speaker_busy() && !matches!(self.phase, Phase::Speaking | Phase::Ringing) {
                    self.cue("success");
                }
            }
            UiEvent::Reminder => {
                if self.dnd(now_unix()) {
                    log::info!("card sound muted (do not disturb)");
                } else if !self.speaker_busy() {
                    self.cue("reminder");
                }
            }
            UiEvent::CardSound { doorbell, urgent } => {
                let cue = match (doorbell, urgent) {
                    (true, _) => "doorbell",
                    (_, true) => "urgent",
                    _ => "reminder",
                };
                // An alarm is never covered, by nothing.
                if self.phase == Phase::Ringing || self.bell.is_some() || self.radio_wakes() {
                    log::info!("card sound muted (the bell rings)");
                } else if urgent {
                    if let Some(clip) = self.clip(cue) {
                        // At the volume of the device, the night's cap left out.
                        self.d.player.for_rest().play(&clip);
                        self.summary.cues.push(cue);
                    }
                } else if self.dnd(now_unix()) {
                    log::info!("card sound muted (do not disturb)");
                } else if !self.speaker_busy() {
                    self.cue(cue);
                }
            }
            UiEvent::Screenshot => {
                let ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0);
                // Keep the last 20 (SIGUSR2 on the device can be sent at any time).
                if let Ok(rd) = std::fs::read_dir(&self.cfg.screenshot_dir) {
                    let mut old: Vec<PathBuf> = rd
                        .flatten()
                        .map(|e| e.path())
                        .filter(|p| {
                            p.file_name()
                                .is_some_and(|n| n.to_string_lossy().starts_with("home-companion-"))
                        })
                        .collect();
                    old.sort();
                    let extra = old.len().saturating_sub(19);
                    for p in old.into_iter().take(extra) {
                        let _ = std::fs::remove_file(p);
                    }
                }
                self.ui(UiCommand::Screenshot(
                    self.cfg
                        .screenshot_dir
                        .join(format!("home-companion-{ms}.png")),
                ));
            }
        }
    }

    /// The whole device to sleep (suspend.rs), from the home screen only. Blocks the core
    /// until the device is back: nothing runs while it sleeps anyway.
    pub(super) fn suspend(&mut self) {
        if !matches!(self.phase, Phase::Home | Phase::Offline) {
            log::info!("suspend: not now ({})", self.phase.name());
            return;
        }
        let now = self.now();
        let reminder = self.watch.reminder.map(|t| t as f64);
        let next = crate::suspend::next_ring(
            &self.d.timers,
            &self.d.alarms,
            self.watch.manner.sunrise,
            reminder,
            now,
        );
        let alarm = crate::suspend::alarm_in(now, next);
        let dry = crate::suspend::dry_run();
        log::info!(
            event = "suspend", rtc_alarm_s = alarm.map_or(-1, |a| a as i64), dry_run = dry;
            "suspend: going to sleep{}{}",
            alarm.map_or(String::new(), |a| format!(", RTC alarm in {a} s for the next timer, alarm or reminder")),
            if dry { " (dry run)" } else { "" }
        );
        self.summary.suspends.push(alarm);
        self.ui(UiCommand::Suspending);
        if let Some(s) = &self.d.sendspin {
            s.set_enabled(false);
        }
        // Let the screen go dark first, and Music Assistant get its goodbye.
        std::thread::sleep(Duration::from_millis(400));
        match crate::suspend::suspend(alarm, dry) {
            Ok(slept) => {
                log::info!(event = "resume", slept_s = slept.as_secs_f64(); "resume: slept {:.0} s", slept.as_secs_f64())
            }
            Err(e) => log::error!("suspend: {e}"),
        }
        if dry {
            std::thread::sleep(Duration::from_secs(2));
        }
        // The key that woke the device is not a volume step.
        crate::ui::keycombo::resumed_shared();
        if let Some(s) = self.d.sendspin.as_ref().filter(|_| self.ma_on) {
            s.set_enabled(true);
        }
        self.ui(UiCommand::Resumed);
        self.refresh_rows(true);
    }

    /// The words of a [`UiEvent::Say`]: the success sound now, the words when they come, or not (`quiet`).
    fn say_of_the_screen(&mut self, text: &str, quiet: bool) {
        if !self.speaker_busy() && !matches!(self.phase, Phase::Speaking | Phase::Ringing) {
            self.cue("success");
        }
        if let Some(v) = self.d.voice.as_ref().filter(|_| !quiet) {
            let id = self.next_voice_id;
            self.next_voice_id += 1;
            v.say(id, text, self.ha.is_connected());
            self.say_wait = Some((id, Instant::now() + Duration::from_secs(6)));
        }
    }

    /// A notice about the question said aloud ("Chiudo la tapparella.", "Va bene, lascio
    /// stare."), never with do not disturb (the cues are enough there).
    pub(super) fn notice(&mut self, text: &str) {
        if !self.dnd(now_unix()) {
            self.say_later(text);
        }
    }

    /// The same with Do Not Disturb on too: the end of what somebody just asked by voice.
    pub(super) fn say_later(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if let Some(v) = &self.d.voice {
            let id = self.next_voice_id;
            self.next_voice_id += 1;
            v.say(id, text, self.ha.is_connected());
            self.notice_wait = Some((id, Instant::now() + Duration::from_secs(4)));
        }
    }
}
