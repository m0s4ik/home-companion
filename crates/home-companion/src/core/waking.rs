// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What wakes when an alarm rings: the bell, a station, or the bell in the station's place. An
//! alarm always rings: a station that does not sound in time, that stops, that falls silent or
//! that says anything but "playing" gives way to the bell, and does not come back until the alarm
//! rings again. The station has a session of its own (crate::radio::player), at the alarm's volume:
//! the radio on the screen, its last station and its state know nothing of it.

use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::radio::player::{Report, Session};
use crate::radio::{PlayState, Station};

/// What sounds of the alarms that ring. One at a time: whatever asks what rings asks this.
#[derive(Default)]
pub(super) enum Waking {
    #[default]
    Bell,
    Radio(Box<RadioRing>),
    /// The bell, from now to the end, instead of a station that failed.
    Reserve,
}

/// A station that wakes.
pub(super) struct RadioRing {
    station: Station,
    /// None: the volume of the alarm is not there yet.
    playing: Option<Playing>,
}

struct Playing {
    session: Session,
    /// The session said something else than "playing".
    failed: Arc<AtomicBool>,
    since: Instant,
    /// The sounds that came so far, and when the last one did.
    heard: (u32, Instant),
}

/// An alarm that woke, or tried to, with a station (for the tests).
#[derive(Debug, Clone, PartialEq)]
pub struct RadioRang {
    pub station: String,
    /// The volume it sounded at.
    pub percent: u8,
    /// The bell came instead: so many seconds after the station was asked for, and why.
    pub bell: Option<(f32, &'static str)>,
}

/// Why the bell comes over a station that plays: an alarm that has none rings too.
pub(super) const OTHER_ALARM: &str = "another alarm has the bell";

/// How often a station that wakes is looked after, and gets louder.
const LOOK: Duration = Duration::from_millis(200);

/// How a station that wakes is played: it sounds within 8 seconds, and there is no second try, the
/// bell is better. curl's own patience is longer than that: the core listens for the silence.
pub(super) fn alarm_radio() -> crate::radio::player::Opts {
    crate::radio::player::Opts {
        connect_deadline: Duration::from_secs(8),
        stall_s: 10,
        waits: [Duration::ZERO; 3],
        ..Default::default()
    }
}

/// The session goes as it should.
fn as_it_should(r: &Report) -> bool {
    match r {
        Report::State(PlayState::Connecting { attempt }) => *attempt == 0,
        Report::State(s) => *s == PlayState::Playing,
        Report::Title(_) | Report::Name(_) => true,
        Report::Ended => false,
    }
}

impl Core {
    /// What the alarms ringing now want: the station of the first, if every one has a station.
    pub(super) fn waking_wanted(&self) -> Waking {
        let mut alarms = (self.ringing.iter())
            .filter_map(|id| self.d.timers.get(id))
            .filter(|t| t.alarm)
            .map(|t| t.station.as_ref());
        let first = alarms.next().flatten();
        match first {
            Some(station) if self.d.radio.is_some() && alarms.all(|s| s.is_some()) => {
                Waking::Radio(Box::new(RadioRing {
                    station: station.clone(),
                    playing: None,
                }))
            }
            _ => Waking::Bell,
        }
    }

    /// A station wakes, or is about to.
    pub(super) fn radio_wakes(&self) -> bool {
        matches!(self.waking, Waking::Radio(_))
    }

    /// The station is asked for: in place of the bell. False: the bell it is.
    pub(super) fn start_radio_ring(&mut self) -> bool {
        if !self.radio_wakes() {
            return false;
        }
        let player = self.ring_player();
        let percent = self.d.volume.as_ref().map_or(100, |v| v.alarm_percent());
        let gain = self.waking_gain();
        let opts = self.cfg.alarm_radio.clone();
        let Waking::Radio(r) = &mut self.waking else {
            return false;
        };
        if r.playing.is_some() {
            return true;
        }
        let failed = Arc::new(AtomicBool::new(false));
        let told = failed.clone();
        let session = Session::start(r.station.url.clone(), player, opts, gain, move |report| {
            if !as_it_should(&report) {
                told.store(true, Ordering::Relaxed);
            }
        });
        let now = Instant::now();
        let name = r.station.name.clone();
        r.playing = Some(Playing {
            session,
            failed,
            since: now,
            heard: (0, now),
        });
        self.ui(UiCommand::WakesWith(Some(WakesWith {
            station: name.clone(),
            bell: false,
        })));
        log::info!(event = "alarm_radio", percent = percent as u64; "the alarm wakes with {name}");
        self.summary.radio_rings.push(RadioRang {
            station: name,
            percent,
            bell: None,
        });
        true
    }

    /// How loud the station is under the alarm's volume now: it rises as the bell does.
    fn waking_gain(&self) -> f32 {
        let db = (self.rise).map_or(0.0, |(at, rise)| ringing::risen(at.elapsed(), rise));
        10f32.powf(db / 20.0)
    }

    /// When the station that wakes is to be looked after.
    pub(super) fn radio_ring_deadline(&self) -> Option<Instant> {
        match &self.waking {
            Waking::Radio(r) if r.playing.is_some() => Some(Instant::now() + LOOK),
            _ => None,
        }
    }

    /// The station that wakes: louder, over after its time, or the bell instead.
    pub(super) fn radio_ring_step(&mut self) {
        let gain = self.waking_gain();
        let start = self.cfg.alarm_radio.connect_deadline;
        let silence = self.cfg.alarm_silence;
        let Waking::Radio(r) = &mut self.waking else {
            return;
        };
        let Some(p) = &mut r.playing else { return };
        let now = Instant::now();
        if self.alarm_until.is_none_or(|t| now >= t) {
            self.tell_missed_alarms();
            self.clear_ringing();
            return;
        }
        let sounds = p.session.sounds();
        if sounds != p.heard.0 {
            p.heard = (sounds, now);
        }
        let why = if p.failed.load(Ordering::Relaxed) {
            "failed"
        } else if p.heard.0 == 0 && now - p.since >= start {
            "no sound in time"
        } else if p.heard.0 > 0 && now - p.heard.1 >= silence {
            "silent"
        } else {
            p.session.set_gain(gain);
            return;
        };
        self.bell_instead(why);
    }

    /// The bell rings instead of the station, from now to the end.
    pub(super) fn bell_instead(&mut self, why: &'static str) {
        let Waking::Radio(r) = std::mem::replace(&mut self.waking, Waking::Reserve) else {
            return;
        };
        log::warn!(event = "alarm_radio_failed", reason = why; "the alarm's station: {why}: the bell");
        if let (Some(p), Some(rang)) = (&r.playing, self.summary.radio_rings.last_mut()) {
            rang.bell = Some((p.since.elapsed().as_secs_f32(), why));
        }
        self.ui(UiCommand::WakesWith((why != OTHER_ALARM).then(|| {
            WakesWith {
                station: r.station.name.clone(),
                bell: true,
            }
        })));
        hush_radio(*r);
        // It goes on rising from where it was; risen already, the bell comes before any word.
        if self.waking_gain() >= 1.0 {
            self.rise = None;
        }
        self.bell_at = self.bell_at.or(Some(Instant::now()));
    }

    /// Nothing wakes any more.
    pub(super) fn end_waking(&mut self) {
        let was = std::mem::take(&mut self.waking);
        if !matches!(was, Waking::Bell) {
            self.ui(UiCommand::WakesWith(None));
        }
        if let Waking::Radio(r) = was {
            hush_radio(*r);
        }
    }
}

/// Silent at once; its thread and its curl end on their own, nobody waits for them here.
fn hush_radio(r: RadioRing) {
    let Some(p) = r.playing else { return };
    p.session.silence();
    let end = std::thread::Builder::new().name("alarm-radio".into());
    if let Err(e) = end.spawn(move || drop(p.session)) {
        log::warn!("the alarm's station: thread: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::radio::Failure;

    #[test]
    fn anything_but_playing_is_the_bell() {
        use PlayState::*;
        for ok in [Connecting { attempt: 0 }, Playing] {
            assert!(as_it_should(&Report::State(ok)));
        }
        assert!(as_it_should(&Report::Title("x".into())));
        for no in [
            Connecting { attempt: 1 },
            Paused,
            Failed(Failure::Http(404)),
            Failed(Failure::NotAudio),
        ] {
            assert!(!as_it_should(&Report::State(no)));
        }
        assert!(!as_it_should(&Report::Ended));
        let c = CoreConfig::default();
        assert_eq!(c.alarm_radio.connect_deadline.as_secs(), 8);
        assert_eq!(c.alarm_silence.as_secs(), 5);
    }
}
