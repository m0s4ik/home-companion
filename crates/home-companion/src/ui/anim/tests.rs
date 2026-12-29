// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;

#[test]
fn a_loop_with_a_pause_rests_on_its_last_frame() {
    let t = Timing {
        frames: 80,
        fps: 16.0,
        pause: 10.0,
    };
    let s = Duration::from_secs_f32;
    assert_eq!(looped_frame(&t, s(0.0)), 0);
    assert_eq!(looped_frame(&t, s(2.5)), 40);
    // The clip lasts 5 s, then 10 s on its last frame.
    assert_eq!(looped_frame(&t, s(5.5)), 79);
    assert_eq!(looped_frame(&t, s(14.9)), 79);
    // The next round.
    assert_eq!(looped_frame(&t, s(15.1)), 1);
    // Without a pause: a plain loop, as before.
    let plain = Timing { pause: 0.0, ..t };
    assert_eq!(looped_frame(&plain, s(5.5)), 8);
}

#[test]
fn a_loop_keeps_its_frames_after_a_month() {
    // 2.5625 s into a round, 30 days on: frame 41 (an f32 of seconds gives 40, its step
    // there is 1/4 s). Both rounds (5 s + 10 s, and 5 s) divide 30 days.
    let month = Duration::from_secs(30 * 24 * 3600);
    let into = month + Duration::from_micros(2_562_500);
    let t = Timing {
        frames: 80,
        fps: 16.0,
        pause: 10.0,
    };
    assert_eq!(looped_frame(&t, into), 41);
    let plain = Timing { pause: 0.0, ..t };
    assert_eq!(looped_frame(&plain, into), 41);
    assert_eq!(t.at(Duration::from_micros(2_562_500)), 41);
}

#[test]
fn a_loop_resting_in_its_pause_stops_the_frame_timer() {
    let t0 = Instant::now();
    let mut s = Sequencer::new(t0);
    s.add(
        "offline",
        Timing {
            frames: 80,
            fps: 16.0,
            pause: 10.0,
        },
    );
    s.set_mode(Mode::Loop("offline"), t0);
    let at = |secs: f64| t0 + Duration::from_secs_f64(secs);
    // The clip plays (5 s): frames to draw.
    assert!(s.moving_now(at(2.0), true));
    // Resting on its last frame: nothing to draw...
    assert!(!s.moving_now(at(5.1), true));
    assert_eq!(s.show(at(5.1), true), frame("offline", 79));
    assert!(!s.moving_now(at(13.5), true));
    // ...until the last REST_WAKE of the pause, so the clock's tick (once a second) starts
    // the timer before the next round's first frame.
    assert!(s.moving_now(at(14.0), true));
    assert!(s.moving_now(at(15.1), true));
    assert_eq!(s.show(at(15.1), true), frame("offline", 1));
    // A loop without a pause always moves.
    s.add(
        "thinking",
        Timing {
            frames: 4,
            fps: 16.0,
            pause: 0.0,
        },
    );
    s.set_mode(Mode::Loop("thinking"), t0);
    assert!(s.moving_now(at(100.0), true));
}

const SETTINGS_CLIPS: [&str; 3] = ["settings_in", "settings_hold", "settings_out"];

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// 16 fps; wake 8 frames (0.5 s), idle 4 frames (0.25 s), pause 1 s.
fn seq(t0: Instant) -> Sequencer {
    let mut s = Sequencer::new(t0);
    s.add(
        "wake",
        Timing {
            frames: 8,
            fps: 16.0,
            pause: 0.0,
        },
    );
    s.add(
        "idle",
        Timing {
            frames: 4,
            fps: 16.0,
            pause: 1.0,
        },
    );
    s.add(
        "listening",
        Timing {
            frames: 4,
            fps: 16.0,
            pause: 0.0,
        },
    );
    s.set_mode(Mode::Home, t0);
    s
}

fn frame(clip: &'static str, index: u32) -> Show {
    Show::Frame { clip, index }
}

#[test]
fn home_asleep_is_the_pose() {
    let t0 = Instant::now();
    let mut s = seq(t0);
    assert_eq!(s.show(t0, false), Show::Pose);
    assert!(!s.moving(false));
}

#[test]
fn idle_gestures_take_turns() {
    let t0 = Instant::now();
    let mut s = seq(t0);
    let t = Timing {
        frames: 4,
        fps: 16.0,
        pause: 9.0, // not used: the pause is idle's
    };
    s.add("idle_2", t);
    s.add("idle_4", t);
    // wake (0.5 s), idle's pause (1 s), then a gesture (0.25 s) every 1.25 s.
    assert_eq!(s.show(t0, true), frame("wake", 0));
    assert_eq!(s.show(t0 + ms(1500), true), frame("idle", 0));
    assert_eq!(s.show(t0 + ms(2000), true), frame("idle", 3)); // pause
    assert_eq!(s.show(t0 + ms(2750), true), frame("idle_2", 0));
    assert_eq!(s.show(t0 + ms(3500), true), frame("idle_2", 3)); // pause
    assert_eq!(s.show(t0 + ms(4000), true), frame("idle_4", 0)); // no idle_3: skipped
    assert_eq!(s.show(t0 + ms(5250), true), frame("idle", 0));
    // One that went (its sheet freed) is left out.
    s.remove("idle_2");
    assert_eq!(s.show(t0 + ms(6500), true), frame("idle_4", 0));
    assert!(s.moving(true));
}

#[test]
fn awake_plays_wake_pause_idle_pause_idle() {
    let t0 = Instant::now();
    let mut s = seq(t0);
    assert_eq!(s.show(t0, true), frame("wake", 0));
    assert_eq!(s.show(t0 + ms(130), true), frame("wake", 2));
    // End of wake (0.5 s): still on its last frame for the idle pause (1 s).
    assert_eq!(s.show(t0 + ms(500), true), frame("wake", 7));
    assert_eq!(s.show(t0 + ms(1400), true), frame("wake", 7));
    // 1.5 s: idle from its first frame, 0.25 s long.
    assert_eq!(s.show(t0 + ms(1500), true), frame("idle", 0));
    assert_eq!(s.show(t0 + ms(1700), true), frame("idle", 3));
    assert_eq!(s.show(t0 + ms(2000), true), frame("idle", 3)); // pause
    assert_eq!(s.show(t0 + ms(2750), true), frame("idle", 0)); // again at 1.75 + 1
    assert!(s.moving(true));
}

#[test]
fn falling_asleep_finishes_the_clip_and_cuts_the_pause() {
    let t0 = Instant::now();
    let mut s = seq(t0);
    assert_eq!(s.show(t0, true), frame("wake", 0));
    // Asleep during the clip: it plays to the end, then the pose.
    assert_eq!(s.show(t0 + ms(250), false), frame("wake", 4));
    assert!(s.moving(false));
    assert_eq!(s.show(t0 + ms(600), false), Show::Pose);
    assert!(!s.moving(false));
    // Awake again: from wake.
    assert_eq!(s.show(t0 + ms(700), true), frame("wake", 0));
    // Asleep during the pause: the pose at once.
    assert_eq!(s.show(t0 + ms(1300), true), frame("wake", 7));
    assert_eq!(s.show(t0 + ms(1400), false), Show::Pose);
}

#[test]
fn a_late_tick_skips_through_the_sequence() {
    let t0 = Instant::now();
    let mut s = seq(t0);
    assert_eq!(s.show(t0, true), frame("wake", 0));
    // 1.6 s later in one step: wake (0.5) + pause (1.0) → idle frame 1.
    assert_eq!(s.show(t0 + ms(1600), true), frame("idle", 1));
}

#[test]
fn states_loop_and_restart_on_a_new_mode() {
    let t0 = Instant::now();
    let mut s = seq(t0);
    s.set_mode(Mode::Loop("listening"), t0);
    assert_eq!(s.show(t0 + ms(70), true), frame("listening", 1));
    assert_eq!(s.show(t0 + ms(320), true), frame("listening", 1)); // 5 % 4
    s.set_mode(Mode::Loop("listening"), t0 + ms(400)); // same mode: goes on
    assert_eq!(s.show(t0 + ms(400), true), frame("listening", 2));
    // No animation for a state, or still: the pose.
    s.set_mode(Mode::Loop("thinking"), t0);
    assert_eq!(s.show(t0, true), Show::Pose);
    assert!(!s.moving(true));
    s.set_mode(Mode::Still, t0);
    assert_eq!(s.show(t0, true), Show::Pose);
    // Back home awake: wake again from its first frame.
    s.set_mode(Mode::Home, t0 + ms(900));
    assert_eq!(s.show(t0 + ms(900), true), frame("wake", 0));
}

/// `seq` plus the night: fall_asleep 8 frames (0.5 s), sleeping 4 (0.25 s) every 2 s,
/// wake_from_sleep 8 (0.5 s).
fn night_seq(t0: Instant) -> Sequencer {
    let mut s = seq(t0);
    for (name, frames, pause) in [
        ("fall_asleep", 8, 0.0),
        ("sleeping", 4, 2.0),
        ("wake_from_sleep", 8, 0.0),
    ] {
        s.add(
            name,
            Timing {
                frames,
                fps: 16.0,
                pause,
            },
        );
    }
    s
}

#[test]
fn night_falls_asleep_then_sleeps_now_and_then() {
    let t0 = Instant::now();
    let mut s = night_seq(t0);
    assert_eq!(s.show(t0, false), Show::Pose);
    s.set_mode(Mode::Night, t0);
    assert_eq!(s.show(t0, false), frame("fall_asleep", 0));
    assert!(s.moving(false));
    assert_eq!(s.show(t0 + ms(440), false), frame("fall_asleep", 7));
    // Asleep: the still pose, nothing moves (no frame timer), for the pause (2 s).
    assert_eq!(s.show(t0 + ms(500), false), Show::Pose);
    assert!(!s.moving(false));
    assert_eq!(s.show(t0 + ms(2400), false), Show::Pose);
    // A round of sleeping from when it is seen (the clock's tick), then still again.
    assert_eq!(s.show(t0 + ms(2900), false), frame("sleeping", 0));
    assert!(s.moving(false));
    assert_eq!(s.show(t0 + ms(3100), false), frame("sleeping", 3));
    assert_eq!(s.show(t0 + ms(3150), false), Show::Pose);
    assert!(!s.moving(false));
    assert_eq!(s.show(t0 + ms(5100), false), Show::Pose);
    assert_eq!(s.show(t0 + ms(5150), false), frame("sleeping", 0));
}

#[test]
fn night_finishes_the_home_clip_first() {
    let t0 = Instant::now();
    let mut s = night_seq(t0);
    assert_eq!(s.show(t0, true), frame("wake", 0));
    // The night layout comes during wake (0.5 s): wake to its end, then fall_asleep.
    s.set_mode(Mode::Night, t0 + ms(250));
    assert_eq!(s.show(t0 + ms(250), false), frame("wake", 4));
    assert_eq!(s.show(t0 + ms(500), false), frame("fall_asleep", 0));
    assert_eq!(s.show(t0 + ms(1000), false), Show::Pose);
    // From the idle pause (or still): fall_asleep at once.
    let mut s = night_seq(t0);
    assert_eq!(s.show(t0, true), frame("wake", 0));
    assert_eq!(s.show(t0 + ms(600), true), frame("wake", 7));
    s.set_mode(Mode::Night, t0 + ms(700));
    assert_eq!(s.show(t0 + ms(700), false), frame("fall_asleep", 0));
}

#[test]
fn waking_at_night_plays_wake_from_sleep_then_idle() {
    let t0 = Instant::now();
    let mut s = night_seq(t0);
    s.set_mode(Mode::Night, t0);
    assert_eq!(s.show(t0 + ms(1000), false), Show::Pose);
    // A touch: wake_from_sleep, the idle pause on its last frame, then idle (not wake).
    s.set_mode(Mode::Home, t0 + ms(1000));
    assert_eq!(s.show(t0 + ms(1000), true), frame("wake_from_sleep", 0));
    assert_eq!(s.show(t0 + ms(1490), true), frame("wake_from_sleep", 7));
    assert_eq!(s.show(t0 + ms(2400), true), frame("wake_from_sleep", 7));
    assert_eq!(s.show(t0 + ms(2500), true), frame("idle", 0));
    // Awake time over, still night: fall_asleep, asleep.
    s.set_mode(Mode::Night, t0 + ms(2600));
    assert_eq!(s.show(t0 + ms(2600), false), frame("idle", 1));
    assert_eq!(s.show(t0 + ms(2750), false), frame("fall_asleep", 0));
    // The morning, nobody awake: wake_from_sleep, then the idle pose.
    s.set_mode(Mode::Home, t0 + ms(4000));
    assert_eq!(s.show(t0 + ms(4000), false), frame("wake_from_sleep", 0));
    assert!(s.moving(false));
    assert_eq!(s.show(t0 + ms(4500), false), Show::Pose);
    assert!(!s.moving(false));
}

#[test]
fn a_conversation_cuts_the_night_clips() {
    let t0 = Instant::now();
    let mut s = night_seq(t0);
    s.set_mode(Mode::Night, t0);
    assert_eq!(s.show(t0 + ms(100), false), frame("fall_asleep", 1));
    s.set_mode(Mode::Loop("listening"), t0 + ms(150));
    assert_eq!(s.show(t0 + ms(150), true), frame("listening", 0));
    // Woken during wake_from_sleep: listening at once too.
    s.set_mode(Mode::Night, t0 + ms(200));
    s.set_mode(Mode::Home, t0 + ms(800));
    assert_eq!(s.show(t0 + ms(850), true), frame("wake_from_sleep", 0));
    s.set_mode(Mode::Loop("listening"), t0 + ms(900));
    assert_eq!(s.show(t0 + ms(900), true), frame("listening", 0));
    // After the conversation, home as by day: wake.
    s.set_mode(Mode::Home, t0 + ms(1000));
    assert_eq!(s.show(t0 + ms(1000), true), frame("wake", 0));
}

#[test]
fn night_without_animations_is_the_pose() {
    let t0 = Instant::now();
    let mut s = seq(t0);
    s.set_mode(Mode::Night, t0);
    assert_eq!(s.show(t0, false), Show::Pose);
    assert!(!s.moving(false));
    // Back home: wake as usual (no wake_from_sleep).
    s.set_mode(Mode::Home, t0 + ms(100));
    assert_eq!(s.show(t0 + ms(100), true), frame("wake", 0));
}

#[test]
fn idle_alone_without_wake() {
    let t0 = Instant::now();
    let mut s = Sequencer::new(t0);
    s.add(
        "idle",
        Timing {
            frames: 4,
            fps: 16.0,
            pause: 1.0,
        },
    );
    s.set_mode(Mode::Home, t0);
    assert_eq!(s.show(t0, true), frame("idle", 0));
    assert_eq!(s.show(t0 + ms(500), true), frame("idle", 3));
    // Without any animation home is the pose even when awake.
    let mut empty = Sequencer::new(t0);
    empty.set_mode(Mode::Home, t0);
    assert_eq!(empty.show(t0, true), Show::Pose);
    assert!(!empty.moving(true));
}

#[test]
fn playhead_applies_changes_and_seeks() {
    let c = character::load(&character::repo_characters().join("alfred")).unwrap();
    let a = c.animation("wake").unwrap().clone();
    let sheet = Arc::new(Sheet::load(&a.file, a.size).unwrap());
    let clip = Arc::new(Clip::new(a.clone(), sheet.clone()));
    let mut p = Playhead::new(clip);
    for i in 1..10 {
        assert!(p.seek(i));
    }
    assert_eq!(p.pixels, sheet.frame(a.first as usize + 9));
    assert!(!p.seek(9));
    // Backwards: from the first frame again.
    assert!(p.seek(3));
    assert_eq!(p.pixels, sheet.frame(a.first as usize + 3));
    // Past the end: the last frame.
    p.seek(10_000);
    assert_eq!(p.index, a.frames() - 1);
}

#[test]
fn done_plays_on_the_home_now_or_when_it_comes_back() {
    let t0 = Instant::now();
    let mut s = Sequencer::new(t0);
    let t = Timing {
        frames: 48,
        fps: 16.0,
        pause: 5.0,
    };
    s.add("done", t);
    s.add("idle", t);
    s.add("thinking", t);
    // During the conversation: waits, then plays when the home comes back.
    s.set_mode(Mode::Loop("thinking"), t0);
    s.done(t0);
    s.set_mode(Mode::Home, t0 + ms(2000));
    assert_eq!(s.show(t0 + ms(2000), true), frame("done", 0));
    assert_eq!(s.show(t0 + ms(2500), true), frame("done", 8));
    // Too late: the home as usual.
    s.set_mode(Mode::Loop("thinking"), t0 + ms(10_000));
    s.done(t0 + ms(10_000));
    s.set_mode(Mode::Home, t0 + ms(10_000) + DONE_WAIT + ms(1));
    assert_ne!(
        s.show(t0 + ms(10_000) + DONE_WAIT + ms(1), true),
        frame("done", 0)
    );
    // Already home: at once.
    s.done(t0 + ms(40_000));
    assert_eq!(s.show(t0 + ms(40_000), true), frame("done", 0));
}

/// `seq` with the settings clips: in, hold (pause 1 s) and out, 4 frames (0.25 s) each.
fn tools_seq(t0: Instant) -> Sequencer {
    let mut s = seq(t0);
    for (name, pause) in [
        ("settings_in", 0.0),
        ("settings_hold", 1.0),
        ("settings_out", 0.0),
    ] {
        s.add(
            name,
            Timing {
                frames: 4,
                fps: 16.0,
                pause,
            },
        );
    }
    s
}

#[test]
fn settings_in_then_hold_now_and_then() {
    let t0 = Instant::now();
    let mut s = tools_seq(t0);
    s.set_mode(Mode::Settings, t0);
    assert!(s.uses(&SETTINGS_CLIPS));
    assert_eq!(s.show(t0, true), frame("settings_in", 0));
    assert!(s.moving(true));
    assert_eq!(s.show(t0 + ms(200), true), frame("settings_in", 3));
    // Over: still on its last frame (no frame timer) until the hold's pause is over.
    assert_eq!(s.show(t0 + ms(300), true), frame("settings_in", 3));
    assert!(!s.moving(true));
    assert_eq!(s.show(t0 + ms(1250), true), frame("settings_hold", 0));
    assert_eq!(s.show(t0 + ms(1400), true), frame("settings_hold", 2));
    assert_eq!(s.show(t0 + ms(1600), true), frame("settings_hold", 3));
    assert!(!s.moving(true));
    // Due again, but the screen is asleep: it waits, still.
    assert_eq!(s.show(t0 + ms(2600), false), frame("settings_hold", 3));
    assert_eq!(s.show(t0 + ms(2700), true), frame("settings_hold", 0));
}

#[test]
fn leaving_settings_puts_the_tools_away_then_home_as_by_day() {
    let t0 = Instant::now();
    let mut s = tools_seq(t0);
    s.set_mode(Mode::Settings, t0);
    assert_eq!(s.show(t0 + ms(300), true), frame("settings_in", 3));
    s.set_mode(Mode::Home, t0 + ms(400));
    assert_eq!(s.show(t0 + ms(400), true), frame("settings_out", 0));
    assert_eq!(s.show(t0 + ms(640), true), frame("settings_out", 3));
    // Then the idle pause on its last frame (the idle pose), and idle.
    assert_eq!(s.show(t0 + ms(700), true), frame("settings_out", 3));
    assert!(s.uses(&SETTINGS_CLIPS));
    assert_eq!(s.show(t0 + ms(1650), true), frame("idle", 0));
    assert!(!s.uses(&SETTINGS_CLIPS));
}

#[test]
fn quick_open_and_close_finish_the_clip_under_way() {
    let t0 = Instant::now();
    let mut s = tools_seq(t0);
    s.set_mode(Mode::Settings, t0);
    assert_eq!(s.show(t0 + ms(100), true), frame("settings_in", 1));
    // Left while the tools come out: they finish coming out, then go away.
    s.set_mode(Mode::Home, t0 + ms(100));
    assert_eq!(s.show(t0 + ms(200), true), frame("settings_in", 3));
    assert_eq!(s.show(t0 + ms(300), true), frame("settings_out", 0));
    // Opened again while they go away: put away first, then out again.
    s.set_mode(Mode::Settings, t0 + ms(350));
    assert_eq!(s.show(t0 + ms(400), true), frame("settings_out", 2));
    assert_eq!(s.show(t0 + ms(500), true), frame("settings_in", 0));
    // A conversation cuts at once; back on the page, the tools come out again.
    s.set_mode(Mode::Loop("listening"), t0 + ms(550));
    assert!(!s.uses(&SETTINGS_CLIPS));
    assert_eq!(s.show(t0 + ms(550), true), frame("listening", 0));
    s.set_mode(Mode::Settings, t0 + ms(900));
    assert_eq!(s.show(t0 + ms(900), true), frame("settings_in", 0));
}

#[test]
fn settings_wait_for_the_home_clip_and_for_the_sheet() {
    let t0 = Instant::now();
    let mut s = tools_seq(t0);
    assert_eq!(s.show(t0, true), frame("wake", 0));
    // Opened while wake plays: wake ends (0.5 s), then the tools.
    s.set_mode(Mode::Settings, t0 + ms(100));
    assert_eq!(s.show(t0 + ms(300), true), frame("wake", 4));
    assert_eq!(s.show(t0 + ms(500), true), frame("settings_in", 0));
    // Without the settings clips (the sheet not decoded yet): the pose, nothing moves; they
    // start when the sheet comes.
    let mut s = seq(t0);
    s.set_mode(Mode::Settings, t0);
    assert_eq!(s.show(t0, true), Show::Pose);
    assert!(!s.moving(true));
    s.add(
        "settings_in",
        Timing {
            frames: 4,
            fps: 16.0,
            pause: 0.0,
        },
    );
    assert_eq!(s.show(t0 + ms(800), true), frame("settings_in", 0));
    assert_eq!(s.show(t0 + ms(1200), true), frame("settings_in", 3));
    // No hold and no out: still on the last frame; leaving shows the pose at once.
    s.set_mode(Mode::Home, t0 + ms(1300));
    assert_eq!(s.show(t0 + ms(1300), false), Show::Pose);
    // The sheet freed under a clip: the pose, no panic.
    let mut s = tools_seq(t0);
    s.set_mode(Mode::Settings, t0);
    s.set_mode(Mode::Home, t0 + ms(50));
    s.remove("settings_in");
    s.remove("settings_out");
    assert_eq!(s.show(t0 + ms(100), true), Show::Pose);
}

#[test]
fn a_fixed_frame_for_the_demos() {
    let t0 = Instant::now();
    let mut s = tools_seq(t0);
    s.set_mode(Mode::Frame("settings_hold", 99), t0);
    assert_eq!(s.show(t0, true), frame("settings_hold", 3));
    assert!(!s.moving(true));
    s.set_mode(Mode::Frame("missing", 0), t0);
    assert_eq!(s.show(t0, true), Show::Pose);
}

/// `tools_seq` with the More page's clips too, 4 frames (0.25 s) each, hold pause 1 s.
fn both_seq(t0: Instant) -> Sequencer {
    let mut s = tools_seq(t0);
    for (name, pause) in [("more_in", 0.0), ("more_hold", 1.0), ("more_out", 0.0)] {
        s.add(
            name,
            Timing {
                frames: 4,
                fps: 16.0,
                pause,
            },
        );
    }
    s
}

#[test]
fn more_looks_at_the_tiles_and_back() {
    let t0 = Instant::now();
    let mut s = both_seq(t0);
    s.set_mode(Mode::More, t0);
    assert!(!s.uses(&SETTINGS_CLIPS));
    assert_eq!(s.show(t0, true), frame("more_in", 0));
    assert_eq!(s.show(t0 + ms(300), true), frame("more_in", 3));
    // Now and then: one round of more_hold.
    assert_eq!(s.show(t0 + ms(1250), true), frame("more_hold", 0));
    assert_eq!(s.show(t0 + ms(1600), true), frame("more_hold", 3));
    // Back home: looks ahead again, then the home.
    s.set_mode(Mode::Home, t0 + ms(1700));
    assert_eq!(s.show(t0 + ms(1700), true), frame("more_out", 0));
    assert_eq!(s.show(t0 + ms(1940), true), frame("more_out", 3));
}

#[test]
fn from_more_to_settings_he_looks_ahead_first() {
    let t0 = Instant::now();
    let mut s = both_seq(t0);
    s.set_mode(Mode::More, t0);
    assert_eq!(s.show(t0 + ms(300), true), frame("more_in", 3));
    // Settings opened from More: more_out, then the tools come out.
    s.set_mode(Mode::Settings, t0 + ms(400));
    assert!(s.uses(&SETTINGS_CLIPS));
    assert_eq!(s.show(t0 + ms(400), true), frame("more_out", 0));
    assert_eq!(s.show(t0 + ms(640), true), frame("more_out", 3));
    assert_eq!(s.show(t0 + ms(660), true), frame("settings_in", 0));
    // Back to More from the settings: the tools put away, then he turns to the tiles.
    assert_eq!(s.show(t0 + ms(950), true), frame("settings_in", 3));
    s.set_mode(Mode::More, t0 + ms(1000));
    assert!(s.uses(&SETTINGS_CLIPS));
    assert_eq!(s.show(t0 + ms(1000), true), frame("settings_out", 0));
    assert_eq!(s.show(t0 + ms(1260), true), frame("more_in", 0));
    assert!(!s.uses(&SETTINGS_CLIPS));
    // A More clip under way when Settings opens is finished, then put away.
    s.set_mode(Mode::Settings, t0 + ms(1300));
    assert_eq!(s.show(t0 + ms(1300), true), frame("more_in", 0));
    assert_eq!(s.show(t0 + ms(1520), true), frame("more_out", 0));
}

/// `seq` with the pull at the lamp's cord: 8 frames (0.5 s), the lamp changes at [`PULL`].
fn cord_seq(t0: Instant) -> Sequencer {
    let mut s = seq(t0);
    s.add(CORD, CORD_T);
    s
}

const PULL: u32 = 4;
const CORD_T: Timing = Timing {
    frames: 8,
    fps: 16.0,
    pause: 0.0,
};

#[test]
fn the_lamp_changes_at_the_pull_both_ways() {
    let t0 = Instant::now();
    let mut s = cord_seq(t0);
    // The screen asleep, the home on its still pose: the pull all the same.
    assert_eq!(s.show(t0, false), Show::Pose);
    s.set_lamp(true, Some(PULL), t0);
    assert!(s.uses(&[CORD]));
    assert_eq!(s.show(t0, false), frame(CORD, 0));
    assert!(s.moving(false) && !s.lamp());
    assert_eq!(s.show(t0 + ms(240), false), frame(CORD, 3));
    assert!(!s.lamp());
    assert_eq!(s.show(t0 + ms(251), false), frame(CORD, 4));
    assert!(s.lamp());
    assert_eq!(s.show(t0 + ms(600), false), Show::Pose);
    assert!(s.lamp() && !s.moving(false) && !s.uses(&[CORD]));
    // On again: the same clip, the lamp out at the same frame.
    s.set_lamp(false, Some(PULL), t0 + ms(1000));
    assert_eq!(s.show(t0 + ms(1000), true), frame(CORD, 0));
    assert_eq!(s.show(t0 + ms(1240), true), frame(CORD, 3));
    assert!(s.lamp());
    assert_eq!(s.show(t0 + ms(1251), true), frame(CORD, 4));
    assert!(!s.lamp());
    // Then the home goes on: idle's pause, idle.
    assert_eq!(s.show(t0 + ms(1600), true), frame(CORD, 7));
    assert_eq!(s.show(t0 + ms(2500), true), frame("idle", 0));
}

#[test]
fn the_pull_waits_for_the_clip_under_way_and_for_its_sheet() {
    let t0 = Instant::now();
    let mut s = cord_seq(t0);
    assert_eq!(s.show(t0, true), frame("wake", 0));
    assert_eq!(s.show(t0 + ms(300), true), frame("wake", 4));
    s.set_lamp(true, Some(PULL), t0 + ms(300));
    // A nod asked for meanwhile does not take its place, it follows.
    s.add("nod", CORD_T);
    s.once("nod", t0 + ms(310));
    assert_eq!(s.show(t0 + ms(490), true), frame("wake", 7));
    assert!(!s.lamp());
    assert_eq!(s.show(t0 + ms(500), true), frame(CORD, 0));
    assert_eq!(s.show(t0 + ms(800), true), frame(CORD, 4));
    assert!(s.lamp());
    assert_eq!(s.show(t0 + ms(1000), true), frame("nod", 0));

    // `wake` has only just begun (the switch woke the screen): the pull in its place, as soon
    // as the sheet is there.
    let mut s = seq(t0);
    assert_eq!(s.show(t0 + ms(100), true), frame("wake", 0));
    s.set_lamp(true, Some(PULL), t0 + ms(200));
    assert_eq!(s.show(t0 + ms(600), true), Show::Pose);
    assert!(s.uses(&[CORD]) && !s.lamp());
    s.add(CORD, CORD_T);
    assert_eq!(s.show(t0 + ms(700), true), frame(CORD, 0));

    // A sheet that never comes: the lamp without the pull, the home as before.
    let mut s = seq(t0);
    s.set_lamp(true, Some(PULL), t0);
    assert_eq!(s.show(t0 + ms(9_900), true), Show::Pose);
    assert!(!s.lamp());
    assert_eq!(s.show(t0 + ms(10_000), true), frame("wake", 0));
    assert!(s.lamp() && !s.uses(&[CORD]));
}

#[test]
fn a_change_of_mind_around_the_pull() {
    let t0 = Instant::now();
    // Before the pull: he pulls, and the lamp stays out.
    let mut s = cord_seq(t0);
    s.set_lamp(true, Some(PULL), t0);
    assert_eq!(s.show(t0, true), frame(CORD, 0));
    s.set_lamp(false, Some(PULL), t0 + ms(100));
    for at in [100, 260, 490] {
        s.show(t0 + ms(at), true);
        assert!(!s.lamp(), "{at}");
    }
    assert_eq!(s.show(t0 + ms(600), true), frame(CORD, 7));
    // Off, on and off again before the pull: lit at the pull.
    let mut s = cord_seq(t0);
    for (at, on) in [(0, true), (50, false), (100, true)] {
        s.set_lamp(on, Some(PULL), t0 + ms(at));
        s.show(t0 + ms(at), true);
        assert!(!s.lamp());
    }
    assert_eq!(s.show(t0 + ms(260), true), frame(CORD, 4));
    assert!(s.lamp());
    // After it: the arm goes down, then he pulls again.
    s.set_lamp(false, Some(PULL), t0 + ms(300));
    assert_eq!(s.show(t0 + ms(490), true), frame(CORD, 7));
    assert!(s.lamp());
    assert_eq!(s.show(t0 + ms(500), true), frame(CORD, 0));
    assert_eq!(s.show(t0 + ms(740), true), frame(CORD, 3));
    assert!(s.lamp());
    assert_eq!(s.show(t0 + ms(760), true), frame(CORD, 4));
    assert!(!s.lamp());
    // Asked for and taken back before it starts: nothing plays.
    let mut s = cord_seq(t0);
    s.show(t0, true);
    s.set_lamp(true, Some(PULL), t0 + ms(300));
    s.set_lamp(false, Some(PULL), t0 + ms(400));
    assert_eq!(s.show(t0 + ms(600), true), frame("wake", 7));
    assert!(!s.lamp());
}

#[test]
fn off_the_home_the_lamp_changes_at_once() {
    let t0 = Instant::now();
    for mode in [
        Mode::Still,
        Mode::Loading,
        Mode::Loop("listening"),
        Mode::Loop("offline"),
        Mode::Night,
        Mode::Settings,
        Mode::More,
        Mode::Ha,
        Mode::HaBusy,
        Mode::Link,
        Mode::Satisfied,
        Mode::Frame("idle", 1),
    ] {
        let mut s = cord_seq(t0);
        s.set_mode(mode, t0);
        for on in [true, false] {
            s.set_lamp(on, Some(PULL), t0);
            let shown = s.show(t0, true);
            assert_eq!(s.lamp(), on, "{mode:?}");
            assert!(!matches!(shown, Show::Frame { clip: CORD, .. }), "{mode:?}");
        }
    }
    // Nor on the home without the pull (another page, no such clip, no animations).
    let mut s = cord_seq(t0);
    s.set_lamp(true, None, t0);
    assert_eq!(s.show(t0, true), frame("wake", 0));
    assert!(s.lamp());
}

/// The lamp's light at each of its frames after `t`, until it has arrived.
fn lights(s: &mut Sequencer, t: Instant, awake: bool) -> Vec<(f32, f32)> {
    let mut seen = Vec::new();
    for k in 0..20 {
        let now = t + Duration::from_micros(62_500 * k + 5_000);
        s.show(now, awake);
        seen.push(s.lamp_light(now));
        if !s.lamp_changing(now) {
            break;
        }
        assert!(s.moving_now(now, awake));
    }
    seen
}

#[test]
fn the_light_comes_and_goes_in_a_few_frames() {
    let t0 = Instant::now();
    // With no pull too, whatever he does, the screen asleep or not.
    for mode in [Mode::Still, Mode::Loop("offline"), Mode::Night, Mode::Ha] {
        let mut s = cord_seq(t0);
        s.set_mode(mode, t0);
        s.show(t0, false);
        assert_eq!(s.lamp_light(t0), (0.0, 0.0));
        s.set_lamp(true, None, t0);
        assert_eq!(lights(&mut s, t0, false), LIGHT_ON, "{mode:?}");
        s.set_lamp(false, None, t0 + ms(1000));
        assert_eq!(lights(&mut s, t0 + ms(1000), false), LIGHT_OFF, "{mode:?}");
        assert_eq!(s.moving_now(t0 + ms(2000), false), s.moving(false));
    }
    // With the pull: its steps are the clip's frames, also when the tick at the pull is late.
    let mut s = cord_seq(t0);
    s.set_lamp(true, Some(PULL), t0);
    s.show(t0, true);
    s.show(t0 + ms(240), true);
    assert_eq!(s.lamp_light(t0 + ms(240)), (0.0, 0.0));
    assert_eq!(s.show(t0 + ms(320), true), frame(CORD, PULL + 1));
    assert_eq!(s.lamp_light(t0 + ms(320)), LIGHT_ON[1]);
    assert_eq!(s.lamp_light(t0 + ms(380)), LIGHT_ON[2]);
}

#[test]
fn the_light_turns_back_from_where_it_is() {
    let t0 = Instant::now();
    let mut s = cord_seq(t0);
    s.set_mode(Mode::Still, t0);
    s.set_lamp(true, None, t0);
    s.show(t0, false);
    assert_eq!(s.lamp_light(t0), LIGHT_ON[0]);
    // Hardly begun (0.35): out from under it, not from 0.70.
    s.set_lamp(false, None, t0 + ms(10));
    assert_eq!(lights(&mut s, t0 + ms(10), false), LIGHT_OFF[2..]);
    // And lit again from 0.70: from 0.83.
    s.set_lamp(true, None, t0 + ms(1000));
    s.show(t0 + ms(1000), false);
    s.set_lamp(false, None, t0 + ms(2000));
    s.show(t0 + ms(2000), false);
    s.set_lamp(true, None, t0 + ms(2010));
    assert_eq!(lights(&mut s, t0 + ms(2010), false), LIGHT_ON[2..]);
    // A demo's is still.
    s.hold_lamp(Some(1));
    s.set_lamp(false, None, t0 + ms(4000));
    s.show(t0 + ms(4000), false);
    assert_eq!(s.lamp_light(t0 + ms(9000)), LIGHT_OFF[1]);
    assert!(!s.lamp_changing(t0 + ms(4000)));
}

#[test]
fn a_pull_left_halfway() {
    let t0 = Instant::now();
    // A conversation cuts it: the lamp at once.
    let mut s = cord_seq(t0);
    s.set_lamp(true, Some(PULL), t0);
    assert_eq!(s.show(t0 + ms(100), true), frame(CORD, 0));
    s.set_mode(Mode::Loop("listening"), t0 + ms(150));
    s.show(t0 + ms(150), true);
    assert!(s.lamp());
    // The night and a page let it end: the lamp at the pull.
    for mode in [Mode::Night, Mode::Settings] {
        let mut s = cord_seq(t0);
        s.set_lamp(true, Some(PULL), t0);
        assert_eq!(s.show(t0, true), frame(CORD, 0));
        s.set_mode(mode, t0 + ms(100));
        assert_eq!(s.show(t0 + ms(200), true), frame(CORD, 3));
        assert!(!s.lamp(), "{mode:?}");
        assert_eq!(s.show(t0 + ms(260), true), frame(CORD, 4));
        assert!(s.lamp(), "{mode:?}");
    }
    // Still waiting for the clip under way when the page opens: at once.
    let mut s = cord_seq(t0);
    s.show(t0, true);
    s.set_lamp(true, Some(PULL), t0 + ms(300));
    s.set_mode(Mode::Settings, t0 + ms(350));
    s.show(t0 + ms(350), true);
    assert!(s.lamp());
}

/// `seq` with the laptop: ha_in and ha_out 8 frames (0.5 s), ha_hold 4 (0.25 s, a loop),
/// ha_type_in and ha_type_out 4, ha_type 4 (a loop).
fn ha_seq(t0: Instant) -> Sequencer {
    let mut s = seq(t0);
    for (name, frames) in [
        ("ha_in", 8),
        ("ha_hold", 4),
        ("ha_type_in", 4),
        ("ha_type", 4),
        ("ha_type_out", 4),
        ("ha_out", 8),
    ] {
        s.add(
            name,
            Timing {
                frames,
                fps: 16.0,
                pause: 0.0,
            },
        );
    }
    s
}

const HA_CLIPS: [&str; 6] = [
    "ha_in",
    "ha_hold",
    "ha_type_in",
    "ha_type",
    "ha_type_out",
    "ha_out",
];

fn fade(clip: &'static str, index: u32) -> Show {
    Show::Fade {
        clip,
        index,
        step: index + 1,
    }
}

#[test]
fn ha_laptop_out_held_typed_on_and_put_away() {
    let t0 = Instant::now();
    let mut s = ha_seq(t0);
    s.set_mode(Mode::Ha, t0);
    assert!(s.uses(&HA_CLIPS));
    assert_eq!(s.show(t0, true), frame("ha_in", 0));
    assert_eq!(s.show(t0 + ms(500), true), frame("ha_hold", 0));
    assert_eq!(s.show(t0 + ms(800), true), frame("ha_hold", 0)); // the loop again
    // A job: the fingers go to the keys at once, fading in over the breath's picture.
    s.set_mode(Mode::HaBusy, t0 + ms(820));
    assert_eq!(s.show(t0 + ms(820), true), fade("ha_type_in", 0));
    assert_eq!(s.show(t0 + ms(890), true), fade("ha_type_in", 1));
    assert_eq!(s.show(t0 + ms(1080), true), frame("ha_type", 0));
    // A short job, over already: the first round of typing plays whole all the same.
    s.set_mode(Mode::Ha, t0 + ms(1100));
    assert_eq!(s.show(t0 + ms(1300), true), frame("ha_type", 3));
    assert_eq!(s.show(t0 + ms(1330), true), frame("ha_type_out", 0));
    assert_eq!(s.show(t0 + ms(1580), true), frame("ha_hold", 0));
    // Another job: typing at once again; over after the first round, the hands leave the
    // keys at once.
    s.set_mode(Mode::HaBusy, t0 + ms(1600));
    assert_eq!(s.show(t0 + ms(1600), true), fade("ha_type_in", 0));
    assert_eq!(s.show(t0 + ms(1860), true), frame("ha_type", 0));
    assert_eq!(s.show(t0 + ms(2150), true), frame("ha_type", 0)); // the second round
    s.set_mode(Mode::Ha, t0 + ms(2160));
    assert_eq!(s.show(t0 + ms(2160), true), fade("ha_type_out", 0));
    // Leaving the page while the hands come back: they come back, the laptop goes.
    s.set_mode(Mode::Home, t0 + ms(2300));
    assert_eq!(s.show(t0 + ms(2500), true), frame("ha_out", 1));
    assert_eq!(s.show(t0 + ms(2950), true), frame("ha_out", 7));
    assert!(s.uses(&HA_CLIPS));
    assert_eq!(s.show(t0 + ms(3910), true), frame("idle", 0));
    assert!(!s.uses(&HA_CLIPS));
}

#[test]
fn ha_job_ends_while_the_fingers_go_to_the_keys() {
    let t0 = Instant::now();
    let mut s = ha_seq(t0);
    // The page opens with its check running: laptop out, then the keys.
    s.set_mode(Mode::HaBusy, t0);
    assert_eq!(s.show(t0, true), frame("ha_in", 0));
    assert_eq!(s.show(t0 + ms(500), true), frame("ha_type_in", 0));
    // The check ends halfway: the keys reached all the same, one round typed, then back.
    s.set_mode(Mode::Ha, t0 + ms(630));
    assert_eq!(s.show(t0 + ms(630), true), frame("ha_type_in", 2));
    assert_eq!(s.show(t0 + ms(760), true), frame("ha_type", 0));
    assert_eq!(s.show(t0 + ms(1010), true), frame("ha_type_out", 0));
    assert_eq!(s.show(t0 + ms(1260), true), frame("ha_hold", 0));
}

#[test]
fn leaving_the_ha_page_while_typing() {
    let t0 = Instant::now();
    let mut s = ha_seq(t0);
    s.set_mode(Mode::HaBusy, t0);
    assert_eq!(s.show(t0 + ms(800), true), frame("ha_type", 0));
    // Home while typing (even the first round): the hands off the keys at once, the laptop
    // away, the home.
    s.set_mode(Mode::Home, t0 + ms(850));
    assert_eq!(s.show(t0 + ms(850), true), fade("ha_type_out", 0));
    assert_eq!(s.show(t0 + ms(1110), true), frame("ha_out", 0));
    assert_eq!(s.show(t0 + ms(1550), true), frame("ha_out", 7));
    assert_eq!(s.show(t0 + ms(2600), true), frame("idle", 0));
    // Home while the fingers go to the keys: they come back from that picture.
    let mut s = ha_seq(t0);
    s.set_mode(Mode::HaBusy, t0);
    assert_eq!(s.show(t0 + ms(560), true), frame("ha_type_in", 0));
    s.set_mode(Mode::Home, t0 + ms(560));
    assert_eq!(s.show(t0 + ms(560), true), frame("ha_type_out", 3));
    assert_eq!(s.show(t0 + ms(600), true), frame("ha_out", 0));
    // Home halfway through a breath: the laptop goes at once, fading in.
    let mut s = ha_seq(t0);
    s.set_mode(Mode::Ha, t0);
    assert_eq!(s.show(t0 + ms(600), true), frame("ha_hold", 1));
    s.set_mode(Mode::Home, t0 + ms(600));
    assert_eq!(s.show(t0 + ms(600), true), fade("ha_out", 0));
    assert_eq!(s.show(t0 + ms(800), true), fade("ha_out", 3));
    assert_eq!(s.show(t0 + ms(850), true), frame("ha_out", 4));
    // The screen asleep: still once the laptop is out (no hold round); the page left: it goes
    // away at once.
    let mut s = ha_seq(t0);
    s.set_mode(Mode::Ha, t0);
    assert_eq!(s.show(t0 + ms(800), false), frame("ha_in", 7));
    assert!(!s.moving(false));
    s.set_mode(Mode::Home, t0 + ms(900));
    assert_eq!(s.show(t0 + ms(900), false), frame("ha_out", 0));
    assert_eq!(s.show(t0 + ms(1500), false), Show::Pose);
}

#[test]
fn from_ha_to_settings_the_laptop_goes_first() {
    let t0 = Instant::now();
    let mut s = ha_seq(t0);
    for (name, pause) in [
        ("settings_in", 0.0),
        ("settings_hold", 1.0),
        ("settings_out", 0.0),
    ] {
        s.add(
            name,
            Timing {
                frames: 4,
                fps: 16.0,
                pause,
            },
        );
    }
    s.set_mode(Mode::HaBusy, t0);
    assert_eq!(s.show(t0 + ms(800), true), frame("ha_type", 0));
    s.set_mode(Mode::Settings, t0 + ms(800));
    assert!(s.uses(&HA_CLIPS) && s.uses(&SETTINGS_CLIPS));
    assert_eq!(s.show(t0 + ms(800), true), fade("ha_type_out", 0));
    assert_eq!(s.show(t0 + ms(1060), true), frame("ha_out", 0));
    assert_eq!(s.show(t0 + ms(1560), true), frame("settings_in", 0));
    assert!(!s.uses(&HA_CLIPS));
    // And back: the tools away, then the laptop.
    assert_eq!(s.show(t0 + ms(1900), true), frame("settings_in", 3));
    s.set_mode(Mode::Ha, t0 + ms(1950));
    assert_eq!(s.show(t0 + ms(1950), true), frame("settings_out", 0));
    assert_eq!(s.show(t0 + ms(2210), true), frame("ha_in", 0));
}

/// `seq` with the moments: link and satisfied (in, hold loop, out: 4 frames each), nod 8.
fn moments_seq(t0: Instant) -> Sequencer {
    let mut s = seq(t0);
    for (name, frames) in [
        ("link_in", 4),
        ("link_hold", 4),
        ("link_out", 4),
        ("satisfied_in", 4),
        ("satisfied_hold", 4),
        ("satisfied_out", 4),
        ("nod", 8),
    ] {
        s.add(
            name,
            Timing {
                frames,
                fps: 16.0,
                pause: 0.0,
            },
        );
    }
    s
}

#[test]
fn link_comes_out_is_held_and_goes_without_a_cut() {
    let t0 = Instant::now();
    let mut s = moments_seq(t0);
    assert_eq!(s.show(t0, true), frame("wake", 0));
    // The link page while wake plays: wake ends, the plug comes out, held in a loop.
    s.set_mode(Mode::Link, t0 + ms(100));
    assert_eq!(s.show(t0 + ms(510), true), frame("link_in", 0));
    assert_eq!(s.show(t0 + ms(760), true), frame("link_hold", 0));
    assert_eq!(s.show(t0 + ms(1010), true), frame("link_hold", 0));
    // Linked, home: the plug goes at once, fading in over the loop's picture.
    assert_eq!(s.show(t0 + ms(1080), true), frame("link_hold", 1));
    s.set_mode(Mode::Home, t0 + ms(1080));
    assert_eq!(s.show(t0 + ms(1080), true), fade("link_out", 0));
    assert_eq!(s.show(t0 + ms(1340), true), frame("link_out", 3));
    assert_eq!(s.show(t0 + ms(2330), true), frame("idle", 0));
}

#[test]
fn satisfied_comes_after_the_bow_and_turns_back() {
    let t0 = Instant::now();
    let mut s = moments_seq(t0);
    s.add(
        "done",
        Timing {
            frames: 8,
            fps: 16.0,
            pause: 0.0,
        },
    );
    // The bow, then satisfied: the bow ends first.
    s.done(t0);
    assert_eq!(s.show(t0, true), frame("done", 0));
    s.set_mode(Mode::Satisfied, t0 + ms(100));
    assert_eq!(s.show(t0 + ms(510), true), frame("satisfied_in", 0));
    assert_eq!(s.show(t0 + ms(760), true), frame("satisfied_hold", 0));
    // Over halfway through a round: out at once (the loop hardly moves).
    s.set_mode(Mode::Home, t0 + ms(830));
    assert_eq!(s.show(t0 + ms(830), true), frame("satisfied_out", 0));
    // Again while it goes: back from the same picture (out is in backwards).
    s.set_mode(Mode::Satisfied, t0 + ms(900));
    assert_eq!(s.show(t0 + ms(900), true), frame("satisfied_in", 2));
}

#[test]
fn nod_plays_once_on_the_home_now_or_when_it_comes_back() {
    let t0 = Instant::now();
    let mut s = moments_seq(t0);
    s.once("nod", t0);
    assert_eq!(s.show(t0, true), frame("nod", 0));
    assert_eq!(s.show(t0 + ms(480), true), frame("nod", 7));
    // Then the home as after wake: the idle pause on its last frame, idle.
    assert_eq!(s.show(t0 + ms(1400), true), frame("nod", 7));
    assert_eq!(s.show(t0 + ms(1500), true), frame("idle", 0));
    // Asked while idle plays: at its end (nothing cut).
    assert_eq!(s.show(t0 + ms(1600), true), frame("idle", 1));
    s.once("nod", t0 + ms(1600));
    assert_eq!(s.show(t0 + ms(1700), true), frame("idle", 3));
    assert_eq!(s.show(t0 + ms(1750), true), frame("nod", 0));
    // Asked during a conversation: when the home comes back.
    s.set_mode(Mode::Loop("listening"), t0 + ms(2000));
    s.once("nod", t0 + ms(2000));
    s.set_mode(Mode::Home, t0 + ms(3000));
    assert_eq!(s.show(t0 + ms(3000), true), frame("nod", 0));
}
