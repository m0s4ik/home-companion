// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The speaker volume in percent, as the volume keys, the screen and (later) Home Assistant
//! see it, put on the card's amplifier control (`[audio] volume_control`, on the ThinkSmart View
//! the TAS5782M's 'Speaker Amp Master': 0-85, 1 dB per step, 85 = 0 dB).
//!
//! The percentage moves in `volume_step` steps between `volume_step` % and 100 %. The curve is
//! linear in the control's steps, so linear in dB on a dB control: the lowest step is
//! `volume_min_amp`, 100 % is `volume_max_amp` (the ceiling: the body never writes more). With
//! the defaults (5 %, 47, 85) every step is exactly 2 dB, 5 % = -38 dB and 100 % = 0 dB (the
//! level Lenovo's own firmware always played at; the ceiling was chosen by ear, 2026-11-04).
//!
//! Without the control (the simulator, another card, `volume_control = ""`) the same curve
//! goes on the software gain of the mix: 100 % = `[audio] volume`, every step below it the same
//! dB lower. The audio crate never touches mixer controls (its own rule): this module does.

use std::time::{Duration, Instant};

use audio::Player;

/// What asks for a change: a volume key (one step) or a value (Home Assistant over MQTT, M2b;
/// nothing sends it yet).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeRequest {
    /// +1 up, -1 down; `repeat` = generated while the key is held.
    Step { dir: i32, repeat: bool },
    /// A percentage (snapped to the steps).
    Set(u8),
    /// A percentage as it is, off the steps (the AirPlay sender's slider: its 16 steps of
    /// 6.25 % would land 5 and 10 % apart on ours). Within the lowest step..100.
    Exact(u8),
}

/// Percent ↔ control value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Curve {
    /// The control's value at the lowest step.
    pub min_amp: i64,
    /// The control's value at 100 % (the ceiling).
    pub max_amp: i64,
    /// Step in percent (also the lowest percentage).
    pub step: u8,
}

impl Curve {
    fn lowest(&self) -> u8 {
        self.step.clamp(1, 100)
    }

    /// `p` snapped to the steps, within lowest..=100.
    pub fn snap(&self, p: u8) -> u8 {
        let s = self.lowest() as u32;
        let p = p.min(100) as u32;
        (((p + s / 2) / s) * s).clamp(s, 100) as u8
    }

    /// The control's value for `p` percent.
    pub fn amp(&self, p: u8) -> i64 {
        let lo = self.lowest() as f64;
        let p = (p.min(100) as f64).max(lo);
        if lo >= 100.0 {
            return self.max_amp;
        }
        let k = (p - lo) / (100.0 - lo);
        let v = self.min_amp as f64 + (self.max_amp - self.min_amp) as f64 * k;
        (v.round() as i64).min(self.max_amp)
    }

    /// The percentage (on the steps) closest to the control's value `amp`.
    pub fn percent(&self, amp: i64) -> u8 {
        let lo = self.lowest() as f64;
        if self.max_amp <= self.min_amp {
            return 100;
        }
        let k = (amp - self.min_amp) as f64 / (self.max_amp - self.min_amp) as f64;
        let p = lo + k * (100.0 - lo);
        self.snap(p.clamp(0.0, 100.0).round() as u8)
    }

    /// One step up (`dir` > 0) or down from `p` (a value off the steps goes to the next one).
    pub fn step_from(&self, p: u8, dir: i32) -> u8 {
        let s = self.lowest() as i32;
        let p = p.min(100) as i32;
        let n = if dir > 0 {
            (p / s + 1) * s
        } else if dir < 0 {
            ((p + s - 1) / s - 1) * s
        } else {
            p
        };
        n.clamp(s, 100) as u8
    }
}

/// Where the level goes.
pub enum Output {
    /// The card's control (ALSA simple mixer element).
    #[cfg(target_os = "linux")]
    Amp(Amp),
    /// The software gain of the mix: 100 % = `base`.
    Gain { player: Player, base: f32 },
    /// Nowhere (tests): the value is only remembered.
    Memory(i64),
}

/// The amplifier control through the ALSA mixer API.
#[cfg(target_os = "linux")]
pub struct Amp {
    mixer: alsa::mixer::Mixer,
    id: alsa::mixer::SelemId,
    name: String,
    card: String,
    range: (i64, i64),
}

#[cfg(target_os = "linux")]
impl Amp {
    pub fn open(card: &str, control: &str) -> Result<Amp, String> {
        use alsa::mixer::{Mixer, SelemId};
        let mixer = Mixer::new(card, false).map_err(|e| format!("mixer {card}: {e}"))?;
        let id = SelemId::new(control, 0);
        let range = {
            let s = mixer
                .find_selem(&id)
                .ok_or_else(|| format!("mixer {card}: no control '{control}'"))?;
            if !s.has_playback_volume() {
                return Err(format!("mixer {card}: '{control}' has no playback volume"));
            }
            s.get_playback_volume_range()
        };
        Ok(Amp {
            mixer,
            id,
            name: control.into(),
            card: card.into(),
            range,
        })
    }

    pub fn range(&self) -> (i64, i64) {
        self.range
    }

    /// The control's value now (re-read: someone may have used amixer).
    pub fn get(&self) -> Result<i64, String> {
        let _ = self.mixer.handle_events();
        let s = self
            .mixer
            .find_selem(&self.id)
            .ok_or_else(|| format!("'{}' is gone", self.name))?;
        s.get_playback_volume(alsa::mixer::SelemChannelId::mono())
            .map_err(|e| format!("'{}': {e}", self.name))
    }

    /// The control's value in dB, if it has a dB scale.
    pub fn db(&self, v: i64) -> Option<f32> {
        let s = self.mixer.find_selem(&self.id)?;
        s.ask_playback_vol_db(v).ok().map(|m| m.to_db())
    }

    pub fn set(&self, v: i64) -> Result<(), String> {
        let s = self
            .mixer
            .find_selem(&self.id)
            .ok_or_else(|| format!("'{}' is gone", self.name))?;
        s.set_playback_volume_all(v)
            .map_err(|e| format!("'{}' = {v}: {e}", self.name))
    }
}

/// The volume settings (`[audio]`).
#[derive(Debug, Clone)]
pub struct VolumeConfig {
    /// "" = the software gain.
    pub control: String,
    pub card: String,
    pub curve: Curve,
    /// `[audio] volume`: the software gain at 100 % when there is no control.
    pub base_gain: f32,
}

/// An alarm that rings has a volume of its own. The output goes to the louder of the two, and what
/// should be softer (a call, the music) is held back in the mix: it sounds as before.
#[derive(Debug, Clone, Copy)]
struct Alarm {
    percent: u8,
    /// The output is there; before that only the rest has been held back.
    sounds: bool,
    /// The keys have changed it.
    stepped: bool,
}

/// The rest is held back in the mix this long before the output goes up: what was mixed before is
/// still in the card's buffer (four periods of 20 ms), and would jump.
pub const ALARM_LEAD: Duration = Duration::from_millis(150);

/// How far the voice may be from the rest, in steps of the volume.
pub const VOICE_STEPS: i8 = 3;
/// What the voice may be held under at night, in percent (0: nothing).
pub const NIGHT_CAPS: [u8; 5] = [0, 20, 30, 40, 50];

/// The current volume and where it goes (owned by the core thread). It is that of the music, the
/// radio and a timer's bell; the character's voice may have one some steps from it, and a cap by
/// night. The output goes to the loudest and the mix holds back the others, always and not
/// only while he speaks: nothing jumps when he begins. An alarm's knows nothing of either.
pub struct Volume {
    curve: Curve,
    percent: u8,
    /// The voice is so many steps over the rest (under it, if negative).
    voice_steps: i8,
    /// The voice's cap now, in percent (None: by day, or none chosen).
    cap: Option<u8>,
    /// Taken away until the night ends ([`Volume::cap_lifted`]).
    cap_lifted: bool,
    /// The volume of the alarm that rings ([`Volume::alarm_begins`]).
    alarm: Option<Alarm>,
    /// The mix, where an alarm, the voice and the rest have each their gain (None: tests).
    player: Option<Player>,
    out: Output,
    /// The control's value written last.
    written: Option<i64>,
    /// The output is to go up then ([`Volume::raise`]): the mix holds back already what would jump.
    raise_at: Option<Instant>,
    /// Every number told, in its order: the control's value and the gains.
    #[cfg(test)]
    trail: Vec<(i64, [f32; 3])>,
    /// Changed and not saved yet (saved a second after the last change).
    dirty_since: Option<Instant>,
}

impl Volume {
    /// Opens the output and applies the saved level; without one, the level found on the
    /// control (above the ceiling it is lowered to the ceiling).
    pub fn open(cfg: &VolumeConfig, player: &Player, saved: Option<u8>) -> Volume {
        let gain = || Output::Gain {
            player: player.clone(),
            base: cfg.base_gain,
        };
        #[cfg(target_os = "linux")]
        let out = if cfg.control.is_empty() {
            gain()
        } else {
            match Amp::open(&cfg.card, &cfg.control) {
                Ok(a) => Output::Amp(a),
                Err(e) => {
                    log::warn!("volume: {e}; the software gain is used");
                    gain()
                }
            }
        };
        #[cfg(not(target_os = "linux"))]
        let out = gain();
        Volume::with_output(cfg.curve, out, saved).mixed_by(player)
    }

    pub fn with_output(curve: Curve, out: Output, saved: Option<u8>) -> Volume {
        let mut curve = curve;
        #[cfg(target_os = "linux")]
        if let Output::Amp(a) = &out {
            let (lo, hi) = a.range();
            curve.max_amp = curve.max_amp.clamp(lo, hi);
            curve.min_amp = curve.min_amp.clamp(lo, curve.max_amp);
        }
        let mut v = Volume {
            curve,
            percent: 100,
            voice_steps: 0,
            cap: None,
            cap_lifted: false,
            alarm: None,
            player: None,
            out,
            written: None,
            raise_at: None,
            #[cfg(test)]
            trail: Vec::new(),
            dirty_since: None,
        };
        let found = v.read();
        match (saved, found) {
            (Some(p), _) => {
                v.percent = curve.snap(p);
                v.write();
                v.log("restored");
            }
            (None, Some(a)) => {
                v.percent = curve.percent(a);
                if a > curve.max_amp {
                    v.write();
                    v.log("lowered to the ceiling");
                } else {
                    v.log("found");
                }
            }
            (None, None) => {
                v.write();
                v.log("set");
            }
        }
        v
    }

    fn read(&self) -> Option<i64> {
        match &self.out {
            #[cfg(target_os = "linux")]
            Output::Amp(a) => a.get().map_err(|e| log::warn!("volume: {e}")).ok(),
            Output::Gain { .. } => None,
            Output::Memory(v) => Some(*v),
        }
    }

    /// The mix that holds back what is to be softer than the output.
    pub fn mixed_by(mut self, player: &Player) -> Volume {
        self.player = Some(player.clone());
        self
    }

    fn write(&mut self) {
        let amp = self.amp();
        // First what makes it softer, then what makes it louder.
        if self.written.is_some_and(|w| amp > w) {
            // The software gain is in the mix too: both at once.
            let softer = self.write_gains() && !matches!(self.out, Output::Gain { .. });
            // An alarm waits for nothing: it had its time before it began to sound.
            if self.alarm.is_none() && (softer || self.raise_at.is_some()) {
                if softer {
                    self.raise_at = Some(Instant::now() + ALARM_LEAD);
                }
                return;
            }
            self.write_amp(amp);
        } else {
            self.write_amp(amp);
            self.write_gains();
        }
        self.written = Some(amp);
        self.raise_at = None;
    }

    /// When [`Volume::raise`] is due, if the output waits to go up.
    pub fn raise_at(&self) -> Option<Instant> {
        self.raise_at
    }

    /// The output goes up: what was mixed before the gains went down has been played.
    pub fn raise(&mut self) {
        if self.raise_at.take().is_some() {
            let amp = self.amp();
            self.write_amp(amp);
            self.written = Some(amp);
        }
    }

    /// Tells the mix the gains; true if one of them went down.
    fn write_gains(&mut self) -> bool {
        let Some(p) = &self.player else { return false };
        let top = self.curve.amp(self.loudest());
        let gain = |percent| 10f32.powf((self.db(self.curve.amp(percent)) - self.db(top)) / 20.0);
        let [alarm, voice, rest] =
            [self.alarm_percent(), self.voice_percent(), self.percent].map(gain);
        let was = p.gains();
        p.set_gains(alarm, voice, rest);
        let softer = (was.iter().zip([alarm, voice, rest])).any(|(was, now)| now < was - 1e-4);
        #[cfg(test)]
        self.trail_grows();
        softer
    }

    #[cfg(test)]
    fn trail_grows(&mut self) {
        if let (Some(amp), Some(p)) = (self.memory(), &self.player) {
            self.trail.push((amp, p.gains()));
        }
    }

    /// The dB of a control's value (its steps are of one, where it does not say).
    fn db(&self, amp: i64) -> f32 {
        let db = match &self.out {
            #[cfg(target_os = "linux")]
            Output::Amp(a) => a.db(amp),
            _ => None,
        };
        db.unwrap_or(amp as f32)
    }

    fn write_amp(&mut self, amp: i64) {
        match &mut self.out {
            #[cfg(target_os = "linux")]
            Output::Amp(a) => {
                if let Err(e) = a.set(amp) {
                    log::warn!("volume: {e}");
                }
            }
            Output::Gain { player, base } => {
                let db = (amp - self.curve.max_amp) as f32;
                player.set_volume(*base * 10f32.powf(db / 20.0));
            }
            Output::Memory(v) => *v = amp,
        }
        #[cfg(test)]
        self.trail_grows();
    }

    fn log(&self, what: &str) {
        let amp = self.amp();
        let (to, db) = match &self.out {
            #[cfg(target_os = "linux")]
            Output::Amp(a) => (format!("{} '{}'", a.card, a.name), a.db(amp)),
            Output::Gain { .. } => ("software gain".to_string(), None),
            Output::Memory(_) => ("memory".to_string(), None),
        };
        let db = db.map_or(String::new(), |d| format!(", {d:.0} dB"));
        log::info!(
            event = "volume",
            percent = self.percent as u64,
            amp = amp;
            "volume {}% ({what}): {to} = {amp}{db}",
            self.percent
        );
    }

    pub fn percent(&self) -> u8 {
        self.percent
    }

    pub fn curve(&self) -> Curve {
        self.curve
    }

    /// The volume of the alarm that rings (the chosen one, without).
    pub fn alarm_percent(&self) -> u8 {
        self.alarm.map_or(self.percent, |a| a.percent)
    }

    pub fn alarm_rings(&self) -> bool {
        self.alarm.is_some()
    }

    /// The voice's volume, whatever the night says.
    fn voice_uncapped(&self) -> u8 {
        if self.voice_steps == 0 {
            // As it is: it may be off the steps ([`VolumeRequest::Exact`]).
            return self.percent;
        }
        let by = i32::from(self.voice_steps) * i32::from(self.curve.step);
        let p = (i32::from(self.percent) + by).clamp(0, 100);
        self.curve.snap(p as u8)
    }

    /// The volume of the character's voice.
    pub fn voice_percent(&self) -> u8 {
        let p = self.voice_uncapped();
        match self.cap.filter(|_| !self.cap_lifted) {
            Some(cap) => p.min(cap),
            None => p,
        }
    }

    /// Somebody who is awake took the night's cap away: with the keys, or by stopping an alarm.
    pub fn cap_lifted(&self) -> bool {
        self.cap_lifted
    }

    /// The night's cap, if there is one, goes until the night is over.
    pub fn lift_cap(&mut self) {
        if self.cap.is_some() && !self.cap_lifted {
            self.cap_lifted = true;
            self.write();
        }
    }

    /// The voice so many steps over the rest, or under it (at most [`VOICE_STEPS`]). At 100 % it
    /// cannot be louder: there is nothing over it.
    pub fn set_voice_steps(&mut self, steps: i8) {
        let steps = steps.clamp(-VOICE_STEPS, VOICE_STEPS);
        if steps != self.voice_steps {
            self.voice_steps = steps;
            self.write();
        }
    }

    /// The voice is held under so many percent (None: it is not night, or no cap was chosen). One
    /// that was taken away stays away until there is none, or another.
    pub fn set_cap(&mut self, cap: Option<u8>) {
        if cap != self.cap {
            self.cap = cap;
            self.cap_lifted = false;
            self.write();
        }
    }

    fn loudest(&self) -> u8 {
        self.settled().max(self.alarm_percent())
    }

    /// The loudest of what sounds without an alarm.
    fn settled(&self) -> u8 {
        self.percent.max(self.voice_percent())
    }

    /// The control's value for what sounds now.
    pub fn amp(&self) -> i64 {
        self.curve.amp(match self.alarm {
            Some(a) if a.sounds => self.loudest(),
            _ => self.settled(),
        })
    }

    /// An alarm is about to ring, at `least` percent or at the volume chosen if that is more. Returns
    /// how long to wait before [`Volume::alarm_sounds`] and its first sound.
    pub fn alarm_begins(&mut self, least: u8) -> Duration {
        // What waited to go up does not wait: the alarm comes first.
        self.raise();
        let percent = self.percent.max(least);
        self.alarm = Some(Alarm {
            percent,
            sounds: percent == self.percent,
            stepped: false,
        });
        self.write_gains();
        match percent == self.percent {
            true => Duration::ZERO,
            false => ALARM_LEAD,
        }
    }

    /// Its sounds come now.
    pub fn alarm_sounds(&mut self) {
        if let Some(a) = &mut self.alarm
            && !a.sounds
        {
            a.sounds = true;
            self.write();
            self.log("raised for an alarm");
        }
    }

    /// The alarm is over; true if the keys had changed its volume.
    pub fn alarm_over(&mut self) -> bool {
        let Some(a) = self.alarm.take() else {
            return false;
        };
        self.write();
        a.stepped
    }

    /// The keys while an alarm rings are for the alarm, down to the lowest step: who presses them is
    /// awake. The volume chosen stays. Returns whether it changed.
    pub fn step_alarm(&mut self, dir: i32) -> bool {
        let Some(a) = &mut self.alarm else {
            return false;
        };
        let new = self.curve.step_from(a.percent, dir);
        if new == a.percent {
            return false;
        }
        (a.percent, a.stepped) = (new, true);
        self.write();
        true
    }

    /// Applies a request; returns whether the level changed. A key, or the bar, that would take the
    /// voice over the night's cap takes the cap away: who turns it up wants to hear him. Not the
    /// slider of a phone that plays here ([`VolumeRequest::Exact`]).
    pub fn apply(&mut self, req: VolumeRequest, now: Instant) -> bool {
        let new = match req {
            VolumeRequest::Step { dir, .. } => self.curve.step_from(self.percent, dir),
            VolumeRequest::Set(p) => self.curve.snap(p),
            VolumeRequest::Exact(p) => p.clamp(self.curve.step.clamp(1, 100), 100),
        };
        let was = (self.percent, self.cap_lifted);
        self.percent = new;
        let up = match req {
            VolumeRequest::Step { dir, .. } => dir > 0,
            VolumeRequest::Set(_) => new > was.0,
            VolumeRequest::Exact(_) => false,
        };
        if up {
            self.cap_lifted |= self.cap.is_some_and(|cap| self.voice_uncapped() > cap);
        }
        if (self.percent, self.cap_lifted) == was {
            return false;
        }
        self.write();
        if self.percent != was.0 {
            self.dirty_since = Some(now);
        }
        log::debug!("volume {}% = {}", new, self.amp());
        true
    }

    /// The percentage to save, once `quiet` passed since the last change (or at once with
    /// `quiet` = 0, at shutdown).
    pub fn take_unsaved(&mut self, now: Instant, quiet: Duration) -> Option<u8> {
        let t = self.dirty_since?;
        if now.duration_since(t) < quiet {
            return None;
        }
        self.dirty_since = None;
        self.log("saved");
        Some(self.percent)
    }

    #[cfg(test)]
    fn memory(&self) -> Option<i64> {
        match self.out {
            Output::Memory(v) => Some(v),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: Curve = Curve {
        min_amp: 47,
        max_amp: 85,
        step: 5,
    };

    #[test]
    fn two_db_per_step_up_to_the_ceiling() {
        assert_eq!(C.amp(5), 47);
        assert_eq!(C.amp(40), 61);
        assert_eq!(C.amp(100), 85);
        for p in (5..100).step_by(5) {
            assert_eq!(C.amp(p + 5) - C.amp(p), 2, "{p}");
        }
        // Never above the ceiling, never below the floor.
        assert_eq!(C.amp(0), 47);
        assert_eq!(C.amp(255), 85);
    }

    #[test]
    fn percent_is_the_inverse_on_the_steps() {
        for p in (5..=100).step_by(5) {
            assert_eq!(C.percent(C.amp(p)), p);
        }
        assert_eq!(C.percent(0), 5);
        assert_eq!(C.percent(61), 40);
        assert_eq!(C.percent(85), 100);
        assert_eq!(C.percent(120), 100);
    }

    #[test]
    fn steps_snap_and_clamp() {
        assert_eq!(C.step_from(40, 1), 45);
        assert_eq!(C.step_from(40, -1), 35);
        assert_eq!(C.step_from(42, 1), 45);
        assert_eq!(C.step_from(42, -1), 40);
        assert_eq!(C.step_from(100, 1), 100);
        assert_eq!(C.step_from(5, -1), 5);
        assert_eq!(C.snap(0), 5);
        assert_eq!(C.snap(42), 40);
        assert_eq!(C.snap(43), 45);
        assert_eq!(C.snap(200), 100);
    }

    #[test]
    fn a_coarser_curve_stays_monotonic() {
        let c = Curve {
            min_amp: 47,
            max_amp: 61,
            step: 5,
        };
        let mut last = 0;
        for p in (5..=100).step_by(5) {
            assert!(c.amp(p) >= last);
            last = c.amp(p);
        }
        assert_eq!(last, 61);
    }

    /// What the music and the alarm sound like (percent), with what the output and the mix do to them.
    fn heard(v: &Volume) -> (u8, u8) {
        let (alarm, _, rest) = all_heard(v);
        (rest, alarm)
    }

    /// The same of an alarm, the voice and the music.
    fn all_heard(v: &Volume) -> (u8, u8, u8) {
        let gains = v.player.as_ref().unwrap().gains();
        let percent = |gain: f32| {
            let amp = v.memory().unwrap() as f32 + 20.0 * gain.log10();
            assert!(
                (amp - amp.round()).abs() < 0.01 && gain <= 1.0,
                "{amp} {gain}"
            );
            C.percent(amp.round() as i64)
        };
        let [alarm, voice, rest] = gains.map(percent);
        (alarm, voice, rest)
    }

    fn mixed(percent: u8) -> (audio::Audio, Volume) {
        let cfg = audio::AudioConfig {
            backend: audio::Backend::Null,
            ..Default::default()
        };
        let a = audio::Audio::start(&cfg, Box::new(|_| {})).unwrap();
        let v = Volume::with_output(C, Output::Memory(61), Some(percent)).mixed_by(&a.player());
        (a, v)
    }

    #[test]
    fn an_alarm_is_louder_and_a_call_is_not() {
        let (_a, mut v) = mixed(5);
        assert_eq!(v.alarm_begins(50), ALARM_LEAD);
        // The rest is held back first: softer for a moment, never louder.
        assert_eq!(v.memory(), Some(C.amp(5)));
        assert!(v.player.as_ref().unwrap().gains()[2] < 0.13);
        v.alarm_sounds();
        assert_eq!(v.memory(), Some(C.amp(50)));
        assert_eq!(heard(&v), (5, 50));
        // The volume set meanwhile (the AirPlay sender's slider) is not the alarm's.
        v.apply(VolumeRequest::Set(20), Instant::now());
        assert_eq!(heard(&v), (20, 50));
        v.apply(VolumeRequest::Set(70), Instant::now());
        assert_eq!(heard(&v), (70, 50));
        assert!(!v.alarm_over());
        assert_eq!((v.memory(), v.percent()), (Some(C.amp(70)), 70));
        assert_eq!(v.player.as_ref().unwrap().gains(), [1.0; 3]);
        // Loud enough already: as it is.
        assert_eq!(v.alarm_begins(50), Duration::ZERO);
        assert_eq!(heard(&v), (70, 70));
    }

    /// What the output and the mix are told: the control's value, the gain of an alarm, the gain of
    /// the music.
    fn told(v: &Volume) -> (i64, f32, f32) {
        let [alarm, _, rest] = v.player.as_ref().unwrap().gains();
        (v.memory().unwrap(), alarm, rest)
    }

    /// An alarm from its first moment to its last, at a volume chosen of 5, 20 and 70 %, with the keys
    /// pressed: every number told.
    fn an_alarm_from_start_to_end(mut set: impl FnMut(&mut Volume)) -> Vec<(i64, f32, f32)> {
        let mut all = Vec::new();
        for percent in [5, 20, 70] {
            let (_a, mut v) = mixed(percent);
            set(&mut v);
            v.alarm_begins(50);
            all.push(told(&v));
            v.alarm_sounds();
            all.push(told(&v));
            v.step_alarm(1);
            all.push(told(&v));
            v.step_alarm(-1);
            v.step_alarm(-1);
            all.push(told(&v));
            v.alarm_over();
            all.push(told(&v));
        }
        all
    }

    /// The numbers of 0.8.0, written before the voice had a volume of its own: whatever is added to
    /// the volume, an alarm sounds as loud as it did.
    const ALARM_NUMBERS: [(i64, f32, f32); 15] = [
        (47, 1.0, 0.12589255),
        (65, 1.0, 0.12589255),
        (67, 1.0, 0.1),
        (63, 1.0, 0.15848932),
        (47, 1.0, 1.0),
        (53, 1.0, 0.25118864),
        (65, 1.0, 0.25118864),
        (67, 1.0, 0.19952624),
        (63, 1.0, 0.31622776),
        (53, 1.0, 1.0),
        (73, 1.0, 1.0),
        (73, 1.0, 1.0),
        (75, 1.0, 0.7943282),
        (73, 0.7943282, 1.0),
        (73, 1.0, 1.0),
    ];

    #[test]
    fn an_alarm_is_told_these_numbers() {
        let now = an_alarm_from_start_to_end(|_| {});
        same(&now, &ALARM_NUMBERS);
    }

    /// With the voice under the music and the night's cap on, the very same numbers; with the voice
    /// over it the output is higher and the alarm held back: heard the same, never under what it was.
    #[test]
    fn an_alarm_ignores_voice_and_cap() {
        let quiet = |v: &mut Volume| {
            v.set_voice_steps(-3);
            v.set_cap(Some(20));
        };
        same(&an_alarm_from_start_to_end(quiet), &ALARM_NUMBERS);
        for (steps, cap) in [(3, None), (3, Some(20)), (0, Some(20)), (-3, None)] {
            for percent in [5, 20, 45, 50, 70, 100] {
                let run = |steps, cap| {
                    let (_a, mut v) = mixed(percent);
                    v.set_voice_steps(steps);
                    v.set_cap(cap);
                    let lead = v.alarm_begins(50);
                    v.alarm_sounds();
                    let mut all = vec![heard(&v)];
                    for dir in [1, -1, -1] {
                        v.step_alarm(dir);
                        all.push(heard(&v));
                    }
                    (lead, all)
                };
                assert_eq!(run(steps, cap), run(0, None), "{steps} {cap:?} {percent}");
            }
        }
    }

    #[test]
    fn the_voice_has_its_steps() {
        let (_a, mut v) = mixed(40);
        v.set_voice_steps(3);
        v.raise();
        assert_eq!((v.voice_percent(), v.memory()), (55, Some(C.amp(55))));
        assert_eq!(all_heard(&v), (40, 55, 40));
        v.set_voice_steps(-3);
        assert_eq!((v.voice_percent(), v.memory()), (25, Some(C.amp(40))));
        assert_eq!(all_heard(&v), (40, 25, 40));
        assert_eq!(v.percent(), 40, "the volume is what it was");
        assert_eq!(v.take_unsaved(Instant::now(), Duration::ZERO), None);
        // No louder than the top, no softer than the lowest step, no further than three steps.
        v.apply(VolumeRequest::Set(100), Instant::now());
        v.set_voice_steps(9);
        v.raise();
        assert_eq!(all_heard(&v), (100, 100, 100));
        v.apply(VolumeRequest::Set(5), Instant::now());
        assert_eq!(all_heard(&v), (5, 20, 5));
        v.set_voice_steps(-3);
        assert_eq!(all_heard(&v), (5, 5, 5));
        // As before: the voice where the rest is, off the steps too.
        v.set_voice_steps(0);
        v.apply(VolumeRequest::Exact(58), Instant::now());
        assert_eq!(v.voice_percent(), 58);
        assert_eq!(v.player.as_ref().unwrap().gains(), [1.0; 3]);
    }

    #[test]
    fn the_night_holds_the_voice_until_a_key() {
        let key = |v: &mut Volume, dir| {
            let step = VolumeRequest::Step { dir, repeat: false };
            v.apply(step, Instant::now())
        };
        let (_a, mut v) = mixed(40);
        v.set_voice_steps(3);
        v.set_cap(Some(30));
        assert_eq!(all_heard(&v), (40, 30, 40), "the music stays");
        assert_eq!(v.memory(), Some(C.amp(40)));
        // Down, or the sender's slider: the cap is still there.
        assert!(key(&mut v, -1));
        v.apply(VolumeRequest::Exact(60), Instant::now());
        assert_eq!((v.voice_percent(), v.cap_lifted()), (30, false));
        // Up: away, until the night is over.
        assert!(key(&mut v, 1));
        assert_eq!((v.percent(), v.voice_percent()), (65, 80));
        v.set_cap(Some(30));
        assert!(v.cap_lifted());
        v.set_cap(None);
        assert!(!v.cap_lifted());
        v.set_cap(Some(30));
        assert_eq!(v.voice_percent(), 30);
        // The bar of the screen turned up is as the key, turned down it is not.
        v.apply(VolumeRequest::Set(50), Instant::now());
        assert_eq!((v.voice_percent(), v.cap_lifted()), (30, false));
        v.apply(VolumeRequest::Set(55), Instant::now());
        assert_eq!((v.voice_percent(), v.cap_lifted()), (70, true));
        // An alarm stopped: away too, if there is one.
        v.set_cap(None);
        v.lift_cap();
        assert!(!v.cap_lifted());
        v.set_cap(Some(30));
        v.lift_cap();
        assert_eq!((v.voice_percent(), v.cap_lifted()), (70, true));
        // At the top the key changes nothing else, and is heard.
        let (_a, mut v) = mixed(100);
        v.set_cap(Some(20));
        assert!(key(&mut v, 1));
        assert_eq!((v.voice_percent(), v.percent()), (100, 100));
        assert_eq!(v.take_unsaved(Instant::now(), Duration::ZERO), None);
        // Under the cap there is nothing to take away.
        let (_a, mut v) = mixed(10);
        v.set_cap(Some(20));
        key(&mut v, 1);
        assert!(!v.cap_lifted());
    }

    /// What the output and the mix are told by one change, in its order: the control's value, the
    /// gains of the voice and of the rest in dB.
    fn trail(v: &mut Volume, change: impl FnOnce(&mut Volume)) -> Vec<(i64, i32, i32)> {
        v.trail.clear();
        change(v);
        let db = |g: f32| (20.0 * g.log10()).round() as i32;
        let all = v.trail.iter();
        all.map(|(amp, [_, voice, rest])| (*amp, db(*voice), db(*rest)))
            .collect()
    }

    /// The output goes up only after the mix has held back the rest, and what was mixed before has
    /// been played; down, at once and first. Nothing is ever louder than it is to be.
    #[test]
    fn the_output_goes_up_last_and_down_first() {
        let (_a, mut v) = mixed(40);
        let before = Instant::now();
        assert_eq!(trail(&mut v, |v| v.set_voice_steps(3)), [(61, 0, -6)]);
        assert!(v.raise_at().unwrap() >= before + ALARM_LEAD);
        assert_eq!(trail(&mut v, Volume::raise), [(67, 0, -6)]);
        assert_eq!((v.raise_at(), trail(&mut v, Volume::raise)), (None, vec![]));
        assert_eq!(
            trail(&mut v, |v| v.set_voice_steps(0)),
            [(61, 0, -6), (61, 0, 0)]
        );
        assert_eq!(v.raise_at(), None);
        // The cap comes and goes.
        v.set_voice_steps(3);
        v.raise();
        assert_eq!(
            trail(&mut v, |v| v.set_cap(Some(30))),
            [(61, 0, -6), (61, -4, 0)]
        );
        assert_eq!(trail(&mut v, |v| v.set_cap(None)), [(61, 0, -6)]);
        // Back before its time: nothing is left to wait for.
        assert_eq!(
            trail(&mut v, |v| v.set_cap(Some(30))),
            [(61, 0, -6), (61, -4, 0)]
        );
        assert_eq!(v.raise_at(), None);
        // A key moves all of it alike: nothing is held back, and it is heard at once.
        v.set_cap(None);
        v.raise();
        let key = |v: &mut Volume| {
            v.apply(VolumeRequest::Set(45), Instant::now());
        };
        assert_eq!(trail(&mut v, key), [(67, 0, -6), (69, 0, -6)]);
        assert_eq!(v.raise_at(), None);
    }

    /// An alarm that begins while the output waits to go up: it does not wait, and has its numbers.
    #[test]
    fn an_alarm_does_not_wait_for_the_output() {
        for percent in [5, 40, 50, 70] {
            let run = |waits: bool| {
                let (_a, mut v) = mixed(percent);
                v.set_voice_steps(3);
                assert!(v.raise_at().is_some());
                if !waits {
                    v.raise();
                }
                let lead = v.alarm_begins(50);
                assert_eq!(v.raise_at(), None);
                let begins = told(&v);
                v.alarm_sounds();
                // Nor for what changes while it rings.
                v.step_alarm(1);
                v.set_voice_steps(0);
                v.set_voice_steps(3);
                assert_eq!(v.raise_at(), None);
                (lead, begins, told(&v))
            };
            assert_eq!(run(true), run(false), "{percent}");
        }
    }

    fn same(a: &[(i64, f32, f32)], b: &[(i64, f32, f32)]) {
        assert_eq!(a.len(), b.len());
        for (i, (a, b)) in a.iter().zip(b).enumerate() {
            let near = |x: f32, y: f32| (x - y).abs() < 1e-4;
            assert!(
                a.0 == b.0 && near(a.1, b.1) && near(a.2, b.2),
                "{i}: {a:?} {b:?}"
            );
        }
    }

    #[test]
    fn the_keys_are_the_alarms_while_it_rings() {
        let (_a, mut v) = mixed(40);
        assert!(!v.step_alarm(-1), "no alarm");
        v.alarm_begins(50);
        v.alarm_sounds();
        for soft in [45, 40, 35] {
            assert!(v.step_alarm(-1));
            assert_eq!(heard(&v), (40, soft));
        }
        for _ in 0..10 {
            v.step_alarm(-1);
        }
        assert_eq!(heard(&v), (40, 5));
        assert!(!v.step_alarm(-1), "the lowest step");
        assert!(v.alarm_over());
        assert_eq!((v.percent(), v.memory()), (40, Some(C.amp(40))));
        assert_eq!(v.take_unsaved(Instant::now(), Duration::ZERO), None);
    }

    #[test]
    fn found_level_and_ceiling() {
        // No saved level: the control's value is kept (as a percentage).
        let v = Volume::with_output(C, Output::Memory(61), None);
        assert_eq!(v.percent(), 40);
        assert_eq!(v.memory(), Some(61));
        // Above the ceiling (a control with a wider range): lowered to 100 % = 85.
        let v = Volume::with_output(C, Output::Memory(100), None);
        assert_eq!(v.percent(), 100);
        assert_eq!(v.memory(), Some(85));
    }

    #[test]
    fn save_and_restore() {
        let t0 = Instant::now();
        let mut v = Volume::with_output(C, Output::Memory(85), Some(30));
        assert_eq!((v.percent(), v.memory()), (30, Some(57)));
        assert!(v.apply(
            VolumeRequest::Step {
                dir: 1,
                repeat: false
            },
            t0
        ));
        assert!(v.apply(
            VolumeRequest::Step {
                dir: 1,
                repeat: true
            },
            t0
        ));
        assert_eq!((v.percent(), v.memory()), (40, Some(61)));
        let quiet = Duration::from_secs(1);
        assert_eq!(v.take_unsaved(t0 + Duration::from_millis(500), quiet), None);
        assert_eq!(v.take_unsaved(t0 + quiet, quiet), Some(40));
        assert_eq!(v.take_unsaved(t0 + quiet * 2, quiet), None);
        // At the top nothing changes and nothing is to be saved.
        let mut v = Volume::with_output(C, Output::Memory(85), Some(100));
        assert!(!v.apply(
            VolumeRequest::Step {
                dir: 1,
                repeat: false
            },
            t0
        ));
        assert_eq!(v.take_unsaved(t0, Duration::ZERO), None);
        assert!(v.apply(VolumeRequest::Set(42), t0));
        assert_eq!((v.percent(), v.memory()), (40, Some(61)));
    }

    #[test]
    fn exact_is_not_snapped() {
        let mut v = Volume::with_output(C, Output::Memory(0), Some(40));
        assert!(v.apply(VolumeRequest::Exact(58), Instant::now()));
        assert_eq!(v.percent(), 58);
        v.apply(VolumeRequest::Exact(0), Instant::now());
        assert_eq!(v.percent(), C.step);
        v.apply(VolumeRequest::Exact(58), Instant::now());
        v.apply(
            VolumeRequest::Step {
                dir: 1,
                repeat: false,
            },
            Instant::now(),
        );
        assert_eq!(v.percent(), 60);
    }
}
