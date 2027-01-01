// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Music, the control center, the radio and the volume.

use super::*;

impl Core {
    pub(super) fn send_control(&self) {
        let airplay = self.d.music.as_ref().filter(|_| self.airplay_on).map(|_| {
            self.now_playing
                .as_ref()
                .filter(|n| n.playing && !n.source.is_empty())
                .map(|n| n.source.clone())
        });
        self.ui(UiCommand::Control {
            airplay,
            airplay_audio_only: self.d.music.as_ref().is_some_and(|m| m.audio_only()),
            mic_on: !self.mic_off(),
            mic_switch_off: self.mic_switch_off,
        });
    }

    /// The device's switch moved (or is read at start). Muted: whatever listens stops (Stop),
    /// the wake word waits; on: back to the wake word, the detector reset (the switch's click
    /// is in its window).
    pub(super) fn on_mic_switch(&mut self, on: bool, initial: bool) {
        if self.mic_switch_off == !on && !initial {
            return;
        }
        self.mic_switch_off = !on;
        log::info!(event = "mic_hw_switch", on = on, initial = initial; "microphone switch {}", if on { "on" } else { "muted" });
        if !on {
            self.cancel_check("microphone off");
        }
        if !on && self.phase == Phase::Listening {
            self.stop_conversation();
        }
        if !self.phase.in_conversation() {
            self.mic_idle();
            self.d.mic.request_reset();
        }
        self.send_control();
        if !initial {
            self.ui(UiCommand::MicSwitch(on));
        }
    }

    pub(super) fn on_control_tile(&mut self, key: &str) {
        match key {
            "mic" if self.mic_switch_off => {
                self.ui(UiCommand::MicSwitch(false));
            }
            "mic" => {
                self.mic_muted = !self.mic_muted;
                log::info!(event = "mic_switch", on = !self.mic_muted; "microphone {}", if self.mic_muted { "off" } else { "on" });
                if let Some(s) = &self.d.settings {
                    s.save_mic_muted(self.mic_muted);
                }
                if self.mic_muted {
                    self.cancel_check("microphone off");
                }
                if !self.phase.in_conversation() {
                    self.mic_idle();
                    self.d.mic.request_reset();
                }
            }
            "airplay" => {
                let Some(m) = &self.d.music else { return };
                self.airplay_on = !self.airplay_on;
                m.set_enabled(self.airplay_on);
                if let Some(s) = &self.d.settings {
                    s.save_airplay_on(self.airplay_on);
                }
                if !self.airplay_on {
                    self.now_playing = None;
                    self.send_music();
                }
            }
            _ => return,
        }
        self.send_control();
    }

    pub(super) fn music_remote(&mut self, cmd: crate::airplay::Remote) {
        if self.sendspin_is_music() {
            self.sendspin_remote(cmd);
            return;
        }
        if let Some(m) = &self.d.music {
            m.remote(cmd);
        }
    }

    /// Pause/play: the sender's own (the track stops there too, the screen follows its
    /// metadata). A local mute only while Alfred has muted it, or if the sender has no remote.
    pub(super) fn on_music_toggle(&mut self) {
        if self.sendspin_is_music() {
            self.sendspin_remote(crate::airplay::Remote::PlayPause);
            return;
        }
        let Some(m) = &self.d.music else { return };
        if !m.muted() {
            m.remote(crate::airplay::Remote::PlayPause);
            return;
        }
        self.music_mute_toggle();
    }

    fn music_mute_toggle(&mut self) {
        let Some(m) = &self.d.music else { return };
        let muted = m.toggle_mute();
        if let Some(n) = &mut self.now_playing {
            n.playing = !muted;
        }
        self.send_music();
        self.send_control();
    }

    pub(super) fn on_music(&mut self, e: crate::airplay::MusicEvent) {
        // Said before its session was ended for another music, which it must not end in turn.
        let news = matches!(
            e,
            crate::airplay::MusicEvent::Now(_) | crate::airplay::MusicEvent::Mirror(Some(_))
        );
        if news && self.airplay_leaving {
            return;
        }
        match e.clone() {
            crate::airplay::MusicEvent::Now(mut n) => {
                if self.d.music.as_ref().is_some_and(|m| m.muted()) {
                    n.playing = false;
                }
                // AirPlay started after another music: the last one started plays.
                if n.playing {
                    self.radio_off("airplay");
                    self.sendspin_off("airplay");
                }
                self.now_playing = Some(n.clone());
                self.send_music();
                log::info!(event = "airplay_now", playing = n.playing, title = n.title.as_str(), artist = n.artist.as_str(), source = n.source.as_str(); "AirPlay: {} \"{}\" {} ({})", if n.playing { "playing" } else { "paused" }, n.title, n.artist, n.source)
            }
            crate::airplay::MusicEvent::Spectrum(b, p) => {
                self.ui(UiCommand::MusicSpectrum(b.to_vec(), p.to_vec()));
            }
            crate::airplay::MusicEvent::Volume(p) => {
                // The sender's slider is the volume: same steps, bar and saving as the keys.
                log::info!(event = "airplay_volume", percent = p; "AirPlay: volume {p}% from the sender");
                self.on_volume(VolumeRequest::Exact(p));
                return;
            }
            crate::airplay::MusicEvent::RemoteFailed(cmd) => {
                // No remote on this sender: pause/play becomes a local mute.
                let muted = self.d.music.as_ref().is_some_and(|m| m.muted());
                match cmd {
                    crate::airplay::Remote::PlayPause => self.music_mute_toggle(),
                    crate::airplay::Remote::Pause if !muted => self.music_mute_toggle(),
                    crate::airplay::Remote::Play if muted => self.music_mute_toggle(),
                    _ => {}
                }
                return;
            }
            crate::airplay::MusicEvent::MirrorAspect(a) => {
                self.ui(UiCommand::MirrorAspect(a));
                return;
            }
            crate::airplay::MusicEvent::Mirror(m) => {
                // A mirrored screen brings its own sound: the other music goes.
                if m.is_some() {
                    self.radio_off("mirroring");
                    self.sendspin_off("mirroring");
                }
                // The mirroring page is wired with the screen (ui/mirror.rs).
                self.ui(UiCommand::MirrorVideo(m));
                return;
            }
            crate::airplay::MusicEvent::Gone => {
                self.airplay_leaving = false;
                self.now_playing = None;
                self.send_music();
                log::info!(event = "airplay_now", playing = false; "AirPlay: session over")
            }
        }
        self.send_control();
    }

    /// The radio is what the music page shows (and its buttons drive): a station is current.
    pub(super) fn radio_is_music(&self) -> bool {
        self.d.radio.as_ref().is_some_and(|r| r.is_on())
    }

    /// Another music starts: the AirPlay session ends.
    pub(super) fn airplay_off(&mut self, why: &str) {
        let Some(m) = self.d.music.as_ref().filter(|m| m.session()) else {
            return;
        };
        log::info!(event = "airplay_over", by = why; "the AirPlay session ends for {why}");
        self.airplay_leaving = true;
        m.drop_session();
        self.now_playing = None;
    }

    /// A command for the radio. One music at a time: one that starts sound ends an AirPlay
    /// session first, as the mirroring page's Stop does.
    pub(super) fn radio_command(&mut self, c: crate::radio::Command) {
        let Some(r) = self.d.radio.clone() else {
            log::info!(event = "radio_off"; "radio: not enabled, {c:?} ignored");
            return;
        };
        // News with no source play nothing: the other music goes on.
        let nothing = c == crate::radio::Command::News && r.news_source().is_none();
        let starts = (c.starts_playing() && !nothing)
            || (c == crate::radio::Command::Toggle && !r.sounding());
        if starts {
            self.airplay_off("radio");
            self.sendspin_off("radio");
        }
        r.command(c);
        self.send_music();
    }

    /// Another music started: the radio stops (off: the music page shows the other's).
    pub(super) fn radio_off(&mut self, why: &str) {
        if let Some(r) = self.d.radio.as_ref().filter(|r| r.is_on()) {
            log::info!(event = "radio_stop", by = why; "radio: off for {why}");
            r.command(crate::radio::Command::Stop);
        }
    }

    pub(super) fn on_radio(&mut self, e: crate::radio::Event) {
        if let crate::radio::Event::Status(s) = &e {
            log::debug!("radio: {s:?}");
            self.send_music();
            self.send_control();
        }
        use crate::radio::{Event, PlayState};
        // They came, or were stopped: a failure of later ones is not this request's.
        if let Event::Status(s) = &e
            && s.as_ref()
                .is_none_or(|s| s.news && s.state == PlayState::Playing)
        {
            self.news_by_voice = false;
        }
        if e == Event::Refused(crate::radio::Refusal::NoNews) {
            self.news_sorry |= std::mem::take(&mut self.news_by_voice);
            self.news_sorry_step();
        }
        self.ui(UiCommand::Radio(e));
    }

    /// "I can't get the news right now", to who asked by voice: once the answer that announced
    /// them is over.
    pub(super) fn news_sorry_step(&mut self) {
        if self.news_sorry && !self.phase.in_conversation() && self.bell.is_none() {
            self.news_sorry = false;
            let text = self.reflex_text("reflex_news_failed", &[]);
            self.say_later(&text);
        }
    }

    /// What the music page shows: the radio while a station is current, else Music
    /// Assistant's or AirPlay's.
    pub(super) fn shown_music(&self) -> Option<crate::airplay::NowPlaying> {
        if let Some(s) = self.d.radio.as_ref().and_then(|r| r.status()) {
            return Some(radio_now_playing(&s));
        }
        if self.sendspin_is_music() {
            return self.sendspin_music();
        }
        self.now_playing.clone()
    }

    /// The music to the screen, when it changed.
    pub(super) fn send_music(&mut self) {
        let now = self.shown_music();
        if now != self.music_shown {
            self.music_shown = now.clone();
            self.ui(UiCommand::Music(now));
        }
    }

    /// Something else is using the speaker (or the microphone is streaming): no beep.
    pub(super) fn speaker_busy(&self) -> bool {
        self.phase.in_conversation()
            || self.bell.is_some()
            || self.radio_wakes()
            || self.replay.is_some()
            || self.ring_speech.is_some()
            || self.conv.as_ref().is_some_and(|c| c.stream.is_some())
    }

    /// The device plays something: music, its voice, a bell.
    pub(super) fn sounding(&self) -> bool {
        self.music_sounds()
            || (self.speaker_busy() && !matches!(self.phase, Phase::Listening | Phase::Thinking))
    }

    /// The volume changed here (a key, a voice, the AirPlay sender): Music Assistant is told.
    pub(super) fn on_volume(&mut self, r: VolumeRequest) {
        self.change_volume(r);
        if let (Some(s), Some(v)) = (&self.d.sendspin, &self.d.volume) {
            s.set_volume_state(v.percent(), true);
        }
    }

    pub(super) fn change_volume(&mut self, r: VolumeRequest) {
        let Some(v) = &mut self.d.volume else {
            log::debug!("volume {r:?}: no volume control");
            return;
        };
        if let VolumeRequest::Step { dir, .. } = r
            && v.alarm_rings()
        {
            // For the alarm: heard at once, and on the bar.
            v.step_alarm(dir);
            let percent = v.alarm_percent();
            log::info!(event = "alarm_volume", percent = percent as u64; "the alarm at {percent}%");
            self.ui(UiCommand::Volume(percent));
            return;
        }
        let changed = v.apply(r, Instant::now());
        let percent = v.percent();
        self.ui(UiCommand::Volume(percent));
        self.tell_cap();
        // A beep at the new level; also at a fresh press at the end of the range (nothing
        // changed, but the press is heard), never for Home Assistant's own changes.
        let fresh = matches!(r, VolumeRequest::Step { repeat: false, .. });
        let is_key = matches!(r, VolumeRequest::Step { .. });
        // With AirPlay playing the keys also step the sender's slider, which sends its new
        // value back (`MusicEvent::Volume`): the phone and the device show the same volume.
        if let VolumeRequest::Step { dir, .. } = r {
            if let Some(m) = self.d.music.as_ref().filter(|m| m.playing()) {
                m.remote(if dir > 0 {
                    crate::airplay::Remote::VolumeUp
                } else {
                    crate::airplay::Remote::VolumeDown
                });
            }
        }
        if is_key && (changed || fresh) && !self.speaker_busy() {
            if let Some(b) = self.volume_beep.take() {
                self.d.player.stop(b);
            }
            // At the volume the bar shows, not at his voice's.
            self.volume_beep = Some(self.d.player.for_rest().play(&self.cues.volume));
        }
    }

    /// His voice under the cap chosen for the night, while it is night (Settings → Screen). Not
    /// while an alarm rings, whose output would move too: its end sees to it.
    pub(super) fn hold_for_the_night(&mut self) {
        let cap = (self.night_cap > 0 && self.night()).then_some(self.night_cap);
        if let Some(v) = self.d.volume.as_mut().filter(|v| !v.alarm_rings()) {
            v.set_cap(cap);
        }
        self.tell_cap();
    }

    /// Somebody stopped an alarm: he is awake, and may be heard as by day until morning.
    pub(super) fn awake_at_night(&mut self) {
        if let Some(v) = &mut self.d.volume {
            v.lift_cap();
        }
        self.tell_cap();
    }

    /// Whether the cap was taken away, to the screen when it changes.
    fn tell_cap(&mut self) {
        let lifted = self.d.volume.as_ref().is_some_and(|v| v.cap_lifted());
        if lifted != self.cap_lifted {
            self.cap_lifted = lifted;
            log::info!(event = "night_cap_lifted", on = lifted; "his voice at night: {}", if lifted { "as by day until morning" } else { "the cap holds again" });
            self.ui(UiCommand::NightCapLifted(lifted));
        }
    }

    /// Saves the volume a second after the last change (`quiet` = 0: now).
    pub(super) fn save_volume(&mut self, quiet: Duration) {
        let Some(v) = &mut self.d.volume else { return };
        if let Some(p) = v.take_unsaved(Instant::now(), quiet) {
            if let Some(s) = &self.d.settings {
                s.save_volume(p);
            }
        }
    }
}

/// The radio's status on the music road: the station is the source, its StreamTitle the
/// title and artist; playing while it plays or connects.
pub fn radio_now_playing(s: &crate::radio::Status) -> crate::airplay::NowPlaying {
    crate::airplay::NowPlaying {
        kind: crate::airplay::MusicSource::Radio,
        title: s.title.clone(),
        artist: s.artist.clone(),
        source: s.station.name.clone(),
        playing: s.sounding(),
        ..Default::default()
    }
}
