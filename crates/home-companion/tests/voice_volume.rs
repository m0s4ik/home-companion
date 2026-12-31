// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! His voice with a volume of its own, and under a cap by night: what sounds as his and what does
//! not, through the core and the mixer.

mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::*;
use home_companion::alarms::Alarms;
use home_companion::clock::Clock;
use home_companion::core::{CoreEvent, Phase, UiCommand, UiEvent};
use home_companion::settings::Settings;
use home_companion::volume::VolumeRequest;
use wyoming::fake_ha::{Scenario, Step};

fn quiet(ms: u64) -> Scenario {
    Scenario {
        ping: false,
        steps: vec![
            Step::Connect,
            Step::RunSatellite,
            Step::Sleep { ms },
            Step::Disconnect,
        ],
    }
}

/// A clock that starts at this hour of some day.
fn at_hour(hour: u8) -> Clock {
    let mut a = Alarms::in_memory();
    a.add(hour, 0, 0);
    let (at, since) = (a.next_ring(1_800_000_000).unwrap() as f64, Instant::now());
    Clock::new(move || at + since.elapsed().as_secs_f64(), || true)
}

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("hc-voice-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// At 60 %, at this hour, with this voice and this cap: the device, `presses` done to it.
fn device(d: &Dir, hour: u8, steps: i8, cap: u8, presses: Vec<Press>) -> Setup {
    let s = Settings::in_dir(&d.0);
    s.save_voice_offset(steps);
    s.save_night_cap(cap);
    let mut setup = Setup::new(quiet(2500), presses);
    setup.volume = Some(60);
    setup.clock = Some(at_hour(hour));
    setup.state_dir = Some(d.0.clone());
    setup
}

/// `a` is so many dB over `b`.
fn over(a: f32, b: f32, db: f32) {
    let is = 20.0 * (a / b).log10();
    assert!(
        a > 0.0 && b > 0.0 && (is - db).abs() < 0.5,
        "{a} {b}: {is} dB"
    );
}

fn peak(name: &str, hour: u8, steps: i8, cap: u8, what: fn() -> UiEvent) -> f32 {
    let d = Dir::new(name);
    let presses = vec![press(When::View(Phase::Home), 200, what)];
    run_setup(device(&d, hour, steps, cap, presses)).loudest
}

/// A sound of his: four dB down at two steps under the music, and at night under the cap.
#[test]
fn his_sounds_have_his_volume() {
    let success = || UiEvent::Success;
    let same = peak("same", 12, 0, 30, success);
    over(same, peak("under", 12, -2, 0, success), 4.0);
    // From 60 % to 30 %: six steps of two dB.
    over(same, peak("night", 3, 0, 30, success), 12.0);
}

/// A timer rings as loud as before, whatever his voice does and at night too.
#[test]
fn a_timer_rings_at_the_volume() {
    let timer = || UiEvent::TimerStart(1, None);
    let before = peak("timer", 12, 0, 0, timer);
    over(before, peak("timer-night", 3, -3, 20, timer), 0.0);
}

/// A volume key at night: his voice is as by day, and the screen says so.
#[test]
fn a_key_takes_the_cap_away() {
    let d = Dir::new("key");
    let mut s = device(&d, 3, 0, 30, Vec::new());
    s.brain = Some(Box::new(move |core| {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1200));
            for dir in [-1, 1] {
                let r = VolumeRequest::Step { dir, repeat: false };
                core.send(CoreEvent::Volume(r)).unwrap();
            }
        });
        Box::new(FakeBrain::default())
    }));
    let r = run_setup(s);
    let told: Vec<&UiCommand> = (r.ui.iter())
        .filter(|c| matches!(c, UiCommand::Volume(_) | UiCommand::NightCapLifted(_)))
        .collect();
    assert_eq!(
        told,
        [
            &UiCommand::Volume(55),
            &UiCommand::Volume(60),
            &UiCommand::NightCapLifted(true)
        ]
    );
}
