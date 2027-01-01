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
                // AirPlay started after another music: the last one started plays. What was playing
                // already does not end the news that are only looked for.
                let goes_on = self.now_playing.as_ref().is_some_and(|n| n.playing);
                if n.playing && !(goes_on && self.news_awaited()) {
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

    /// The news were asked and do not sound yet: the other music goes on meanwhile.
    fn news_awaited(&self) -> bool {
        let status = self.d.radio.as_ref().and_then(|r| r.status());
        status.is_some_and(|s| s.news && s.state != crate::radio::PlayState::Playing)
    }

    /// A command for the radio. One music at a time: one that starts sound ends an AirPlay
    /// session first, as the mirroring page's Stop does; the news end it when they are there
    /// ([`Self::on_radio`]).
    pub(super) fn radio_command(&mut self, c: crate::radio::Command) {
        let Some(r) = self.d.radio.clone() else {
            log::info!(event = "radio_off"; "radio: not enabled, {c:?} ignored");
            return;
        };
        use crate::radio::Command;
        if (c.starts_playing() && c != Command::News) || (c == Command::Toggle && !r.sounding()) {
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
            // The bulletin is there: now the other music ends.
            if s.as_ref().is_some_and(news_sound) {
                self.airplay_off("radio");
                self.sendspin_off("radio");
            }
            self.send_music();
            self.send_control();
        }
        self.news_asked.hear(&e);
        self.news_told_step();
        self.ui(UiCommand::Radio(e));
    }

    /// What there is to tell who asked the news by voice ("I can't get the news right now"): once
    /// the answer that announced them is over.
    pub(super) fn news_told_step(&mut self) {
        if self.phase.in_conversation() || self.bell.is_some() {
            return;
        }
        let text = match self.news_asked.tell.take() {
            None => return,
            Some(NewsTold::Failed) => self.reflex_text("reflex_news_failed", &[]),
            Some(NewsTold::Old) => self.reflex_text("reflex_news_old", &[]),
            Some(NewsTold::From(at)) => self.news_when(at, "reflex_news_from"),
        };
        self.say_later(&text);
    }

    fn news_when(&self, at: i64, key: &str) -> String {
        let t = |k: &str| self.reflex_text(k, &[]);
        crate::radio::news::when(at, crate::timers::now_unix() as i64, key, &t)
    }

    /// What the music page shows: the radio while a station is current, else Music
    /// Assistant's or AirPlay's.
    pub(super) fn shown_music(&self) -> Option<crate::airplay::NowPlaying> {
        if let Some(s) = self.d.radio.as_ref().and_then(|r| r.status()) {
            let mut now = radio_now_playing(&s);
            if let Some(at) = s.from {
                now.artist = self.news_when(at, "news_from");
            }
            return Some(now);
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

fn news_sound(s: &crate::radio::Status) -> bool {
    s.news && s.state == crate::radio::PlayState::Playing
}

/// The news asked by voice, until they play, are not had, or something else is asked: whoever
/// asked is told aloud what the answer could not say yet. The radio gives them up by itself
/// ([`crate::radio::NEWS_LIMIT`]), so they never wait for ever.
#[derive(Debug, Default, PartialEq)]
pub(super) struct NewsAsked {
    waiting: bool,
    tell: Option<NewsTold>,
}

#[derive(Debug, PartialEq)]
enum NewsTold {
    Failed,
    /// The newest bulletin is too old to play.
    Old,
    /// It plays, and is from this moment.
    From(i64),
}

impl NewsAsked {
    pub(super) fn by_voice() -> NewsAsked {
        NewsAsked {
            waiting: true,
            tell: None,
        }
    }

    fn hear(&mut self, e: &crate::radio::Event) {
        use crate::radio::{Event, PlayState, Refusal};
        let tell = match e {
            Event::Refused(Refusal::NoNews) => Some(NewsTold::Failed),
            Event::Refused(Refusal::OldNews) => Some(NewsTold::Old),
            Event::Status(Some(s)) if news_sound(s) => s.from.map(NewsTold::From),
            // Stopped, or a station started or paused: they are not looked for any more, and the
            // failure of later ones is not this request's.
            Event::Status(s)
                if s.as_ref().is_none_or(|s| {
                    !s.news
                        && matches!(
                            s.state,
                            PlayState::Paused | PlayState::Connecting { attempt: 0 }
                        )
                }) =>
            {
                self.waiting = false;
                self.tell.take_if(|t| matches!(t, NewsTold::From(_)));
                return;
            }
            _ => return,
        };
        if std::mem::take(&mut self.waiting) {
            self.tell = tell;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::radio::{Event, PlayState, Refusal, Status};

    fn status(news: bool, state: PlayState, from: Option<i64>) -> Event {
        Event::Status(Some(Status {
            station: Default::default(),
            state,
            artist: String::new(),
            title: String::new(),
            news,
            from,
        }))
    }

    /// What is left to tell after these events, of news asked by voice.
    fn told(events: &[Event]) -> NewsAsked {
        let mut n = NewsAsked::by_voice();
        events.iter().for_each(|e| n.hear(e));
        n
    }

    #[test]
    fn the_news_asked_by_voice() {
        let first = PlayState::Connecting { attempt: 0 };
        let looked_for = || status(true, first.clone(), None);
        let station = |state| status(false, state, None);
        let failed = || Event::Refused(Refusal::NoNews);
        let tell = |t| NewsAsked {
            waiting: false,
            tell: Some(t),
        };
        // Not had: said, whatever comes back after them.
        for after in [Event::Status(None), station(first.clone())] {
            assert_eq!(
                told(&[looked_for(), failed(), after]),
                tell(NewsTold::Failed)
            );
        }
        let old = Event::Refused(Refusal::OldNews);
        assert_eq!(told(&[old]), tell(NewsTold::Old));
        // They play: nothing to say, or when they are from.
        let plays = |from| status(true, PlayState::Playing, from);
        assert_eq!(told(&[looked_for(), plays(None)]), NewsAsked::default());
        assert_eq!(told(&[plays(Some(7))]), tell(NewsTold::From(7)));
        // The station under them says something while they are looked for.
        let n = told(&[station(PlayState::Playing), looked_for()]);
        assert_eq!(n, NewsAsked::by_voice());
        // Dropped for something else: later news that fail, by touch, are not told.
        for other in [
            Event::Status(None),
            station(first.clone()),
            station(PlayState::Paused),
        ] {
            assert_eq!(
                told(&[looked_for(), other.clone(), failed()]),
                NewsAsked::default()
            );
            assert_eq!(told(&[plays(Some(7)), other]), NewsAsked::default());
        }
    }
}
