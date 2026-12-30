// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Music Assistant's music (crate::sendspin) among the others: whose turn it is, the commands, the volume
//! both ways.
//!
//! One music at a time, the last one started wins. Its music starting turns the radio off and ends an
//! AirPlay session; one of those starting takes this device out of the server's group, which goes on in
//! the other rooms. The background sounds are not music: they stay under either.

use super::*;
use crate::airplay::{MusicSource, NowPlaying, Remote as Ask};
use crate::sendspin::{Event, Events, FromScreen, Now, Remote};

/// The way of its events to the core.
pub fn sendspin_events(core: ChanSender<CoreEvent>) -> Events {
    Box::new(move |e| core.send(CoreEvent::Sendspin(e)).is_ok())
}

/// What the core remembers of it.
#[derive(Default)]
pub(super) struct MaMusic {
    /// What plays, or is paused.
    now: Option<Now>,
    /// When it paused: like a paused station it is not the music for ever.
    paused: Option<Instant>,
    /// Another music took its place, and [`Event::Left`] has not come yet: what is still said of the
    /// music that was playing must not end the one that replaced it.
    leaving: bool,
}

impl Core {
    pub(super) fn on_sendspin(&mut self, e: Event) {
        match e {
            Event::Now(_) if self.ma.leaving => return,
            Event::Now(n) => {
                if n.playing {
                    self.radio_off("music assistant");
                    if let Some(m) = self.d.music.as_ref().filter(|m| m.session()) {
                        log::info!(event = "sendspin_over_airplay"; "Music Assistant: the AirPlay session ends");
                        m.drop_session();
                    }
                    self.now_playing = None;
                    self.ma.paused = None;
                } else {
                    self.ma.paused.get_or_insert_with(Instant::now);
                }
                self.ma.now = Some(n);
            }
            Event::Gone => {
                self.ma = MaMusic {
                    leaving: self.ma.leaving,
                    ..Default::default()
                }
            }
            Event::Left => self.ma = MaMusic::default(),
            Event::Volume(p) => {
                self.change_volume(VolumeRequest::Exact(p));
                if let (Some(s), Some(v)) = (&self.d.sendspin, &self.d.volume) {
                    // Always: the lowest step is not zero, and a key pressed here meanwhile may have
                    // told the server a level that this one replaced.
                    s.set_volume_state(v.percent(), false);
                }
                return;
            }
            // The screen's.
            e @ (Event::Consent { .. }
            | Event::ConsentOver { .. }
            | Event::Status(_)
            | Event::Down) => {
                self.ui(UiCommand::Player(e));
                return;
            }
        }
        self.send_music();
        self.send_control();
    }

    /// Asked on the screen, by touch.
    pub(super) fn sendspin_from_screen(&mut self, e: FromScreen) {
        if let FromScreen::On(on) = e {
            return self.sendspin_switched(on);
        }
        let Some(s) = &self.d.sendspin else { return };
        match e {
            FromScreen::On(_) => {}
            FromScreen::Shown(id, on) => s.shown(&id, on),
            FromScreen::Answer(id, yes) => s.answer(&id, yes),
            FromScreen::Forget(id) => s.forget(&id),
        }
    }

    /// The switch in the settings, which the screen saves. The first time it is on the player starts; off,
    /// it stays without port, child or connection until the body starts again.
    fn sendspin_switched(&mut self, on: bool) {
        self.ma_on = on;
        if let Some(s) = &self.d.sendspin {
            s.set_enabled(on);
        } else if on {
            let volume = self.d.volume.as_ref().map_or(100, |v| v.percent());
            self.d.sendspin = self.d.sendspin_start.as_ref().and_then(|f| f(volume));
            self.duck_music(self.phase);
        }
    }

    /// Another music starts: this one leaves it the loudspeaker.
    pub(super) fn sendspin_off(&mut self, why: &str) {
        if self.ma.now.take().is_none() {
            return;
        }
        self.ma.paused = None;
        if let Some(s) = &self.d.sendspin {
            log::info!(event = "sendspin_leave", by = why; "Music Assistant: out of the group for {why}");
            self.ma.leaving = true;
            s.yield_to_other();
        }
    }

    /// It is coming out of the speaker.
    pub(super) fn sendspin_sounds(&self) -> bool {
        self.d.sendspin.as_ref().is_some_and(|s| s.playing())
    }

    /// It is what the music page shows, and its buttons drive.
    pub(super) fn sendspin_is_music(&self) -> bool {
        let now = self.ma.now.as_ref();
        now.is_some_and(|n| n.playing || self.now_playing.is_none()) && !self.radio_is_music()
    }

    pub(super) fn sendspin_music(&self) -> Option<NowPlaying> {
        self.ma.now.as_ref().map(sendspin_now_playing)
    }

    /// A button of the music page, or a voice. False: the server does not take it now.
    pub(super) fn sendspin_remote(&mut self, ask: Ask) -> bool {
        let (Some(s), Some(n)) = (&self.d.sendspin, &self.ma.now) else {
            return false;
        };
        let r = match ask {
            Ask::Play if n.playing => return true,
            Ask::PlayPause if n.playing => Remote::Pause,
            Ask::Pause => Remote::Pause,
            Ask::Play | Ask::PlayPause => Remote::Play,
            Ask::Next => Remote::Next,
            Ask::Previous => Remote::Previous,
            Ask::VolumeUp | Ask::VolumeDown => return false,
        };
        if n.controls.allow(r) {
            match r {
                Remote::Pause => s.pause(),
                _ => s.remote(r),
            }
            return true;
        }
        if r != Remote::Pause || !n.playing {
            return false;
        }
        // It cannot be paused, but whoever asks for silence gets it.
        self.sendspin_off("a pause it does not take");
        self.send_music();
        self.send_control();
        true
    }

    /// Paused for as long as a station may be, it is not shown any more; playing again, it is back.
    pub(super) fn sendspin_expire(&mut self, now: Instant) {
        let due = |t: Instant| now.saturating_duration_since(t) >= crate::radio::IDLE_OFF;
        if self.ma.paused.is_some_and(due) {
            self.ma.now = None;
            self.ma.paused = None;
            self.send_music();
        }
    }
}

/// On the music road: the server is the source.
fn sendspin_now_playing(n: &Now) -> NowPlaying {
    let text = |t: &Option<String>| t.clone().unwrap_or_default();
    NowPlaying {
        kind: MusicSource::Sendspin,
        title: text(&n.track.title),
        artist: text(&n.track.artist),
        album: text(&n.track.album),
        source: n.server.clone(),
        playing: n.playing,
        no_next: !n.controls.next,
        no_previous: !n.controls.previous,
        ..Default::default()
    }
}
