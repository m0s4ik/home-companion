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

/// With an alarm at this time, the clock two seconds before the next minute: what the screen is told
/// of the cap.
fn cap_after_an_alarm(
    name: &str,
    hour: u8,
    minute: u8,
    what: Option<Utt>,
    end: Press,
) -> Vec<bool> {
    let d = Dir::new(name);
    let mut a = Alarms::load(&d.0.join("alarms.json"));
    a.add(hour, minute, 0);
    let ring = a.next_ring(1_800_000_000).unwrap();
    a.due(ring - 3600, 300);
    let (at, since) = ((ring + 58) as f64, Instant::now());
    let mut s = device(&d, hour, 0, 30, vec![end]);
    s.clock = Some(Clock::new(
        move || at + since.elapsed().as_secs_f64(),
        || true,
    ));
    s.scenario = quiet(8000);
    s.alarms = Some(d.0.join("alarms.json"));
    s.timers = Some(d.0.join("timers.json"));
    if let Some(what) = what {
        s.wakes = vec![(When::View(Phase::Ringing), 500)];
        s = s.utts(vec![what]);
    }
    let r = run_setup(s);
    assert_eq!(r.summary.rung.len(), 1, "{:?}", r.summary.rung);
    (r.ui.iter())
        .filter_map(|c| match c {
            UiCommand::NightCapLifted(on) => Some(*on),
            _ => None,
        })
        .collect()
}

/// Who stops an alarm at night is awake: no cap until morning. Who puts it off is not; and there is
/// none to take away once the night is over, also if it ended as the alarm rang.
#[test]
fn an_alarm_stopped_takes_the_cap_away() {
    let over = |ms, what| press(When::View(Phase::Ringing), ms, what);
    let stop = || UiEvent::Stop;
    let nothing = || UiEvent::Notice(false);
    let cap = cap_after_an_alarm;
    assert_eq!(cap("touch", 3, 0, None, over(500, stop)), [true]);
    let time = Some(Utt::says("che ore sono"));
    assert_eq!(cap("voice", 3, 0, time, over(0, nothing)), [true]);
    let hello = Some(Utt::says("buongiorno"));
    assert_eq!(cap("hello", 3, 0, hello, over(0, nothing)), [true]);
    let later = Some(Utt::says("rimanda la sveglia"));
    assert!(cap("later", 3, 0, later, over(0, nothing)).is_empty());
    let snooze = || UiEvent::Snooze;
    assert!(cap("snooze", 3, 0, None, over(500, snooze)).is_empty());
    // The night ends at seven, two seconds after this one begins.
    assert!(cap("dawn", 6, 59, None, over(3500, stop)).is_empty());
}

/// «Try it» is heard with do not disturb too: a finger asked for it. Other words are not.
#[test]
fn a_try_is_said_with_do_not_disturb() {
    let said = |name: &str, what: fn() -> UiEvent| {
        let d = Dir::new(name);
        let presses = vec![
            press(When::View(Phase::Home), 200, || {
                UiEvent::DoNotDisturb(Some(u64::MAX))
            }),
            press(When::Ms(800), 0, what),
        ];
        let mut s = device(&d, 12, 0, 0, presses);
        s.voice = true;
        run_setup(s).said
    };
    let sentence = || "This is how I sound".to_string();
    assert_eq!(
        said("try", || UiEvent::SayAnyway("This is how I sound".into())),
        [sentence()]
    );
    assert!(said("say", || UiEvent::Say("All set".into())).is_empty());
}
