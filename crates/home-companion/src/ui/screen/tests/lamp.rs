// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The lamp of the microphone off.

use super::*;

fn mic(on: bool) -> UiCommand {
    UiCommand::Control {
        airplay: None,
        airplay_audio_only: false,
        mic_on: on,
        mic_switch_off: false,
    }
}

/// The lamp's light arrived, whether it is drawn.
fn lamp_drawn(ui: &Ui<crate::ui::sw::CompanionWindow>) -> bool {
    while ui.motion.borrow().seq.lamp_changing(Instant::now()) {
        std::thread::sleep(Duration::from_millis(5));
    }
    ui.step();
    ui.screen.get_lamp().size().width > 0
}

/// The microphone's lamp is lit on every page and in every state, always at the place the
/// character gives it, and goes out with it.
#[test]
fn the_lamp_is_lit_wherever_the_character_is() {
    let (ui, dir, _rx) = headless_ui_rx("lamp");
    let w = &ui.screen;
    ui.end_loading();
    // x 250..428, y 14..198 of the pose, drawn 740 px tall from y 30, its crop on x 212.
    let k = 740.0 / 1024.0;
    let near = |a: f32, b: f32| assert!((a - b).abs() < 0.01, "{a} {b}");
    near(212.0 + w.get_lamp_x() * 740.0, 212.0 + (250.0 - 512.0) * k);
    near(w.get_lamp_y() * 740.0, 14.0 * k);
    near(w.get_lamp_w() * 740.0, 178.2 * k);
    // Longer than the lamp's own box by the room for its cord, in the same proportions.
    near(w.get_lamp_h() * 740.0, 183.6 * k * 232.0 / 184.0);
    ui.show(Phase::Home);
    assert!(!lamp_drawn(&ui));
    // Not at once: half lit first, then as it stays.
    ui.apply(mic(false));
    assert!(ui.motion.borrow().seq.lamp_light(Instant::now()).0 < 1.0);
    assert_eq!(
        (w.get_lamp().size().width, w.get_lamp().size().height),
        (178, 232)
    );
    assert!(lamp_drawn(&ui));
    assert_eq!(ui.lamp_drawn.get(), (255, 255, None));
    ui.apply(mic(true));
    assert!(w.get_lamp().size().width > 0);
    assert!(!lamp_drawn(&ui));
    for page in ["home", "settings", "altro", "ha", "timers", "home"] {
        w.set_page(page);
        ui.on_page(page);
        for lit in [true, false] {
            ui.apply(mic(!lit));
            let lamp = ui.motion.borrow().seq.lamp();
            assert_eq!((lamp, w.control().get_mic_off()), (lit, lit), "{page}");
        }
    }
    ui.apply(mic(false));
    for p in [
        Phase::Listening,
        Phase::Thinking,
        Phase::Speaking,
        Phase::Error,
        Phase::Ringing,
        Phase::Offline,
        Phase::Home,
    ] {
        ui.show(p);
        assert!(lamp_drawn(&ui), "{p:?}");
    }
    // The home's pose is the usual one under it.
    assert_eq!(ui.home_look(), Look::Own(State::Idle));
    let _ = std::fs::remove_dir_all(dir);
}

/// Drawn too: over the stage, and over the character of Home Assistant's view when it cannot
/// open (the same place), only while it is lit.
#[test]
fn the_lamp_is_drawn_over_the_view_s_notice_too() {
    use crate::ui::sw::CasaBridge;
    let (ui, dir, _rx) = headless_ui_rx("lamp-drawn");
    let w = &ui.screen;
    ui.end_loading();
    ui.show(Phase::Home);
    // The globe, beside the crossed-out microphone: nearly white, or the flat background.
    let globe = || {
        slint::platform::update_timers_and_animations();
        let snap = w.window().take_snapshot().unwrap();
        snap.as_slice()[(117 * snap.width() + 80) as usize].r
    };
    for view in [false, true] {
        let casa = slint::ComponentHandle::global::<CasaBridge>(w);
        casa.set_visible(view);
        casa.set_status("error".into());
        for lit in [false, true] {
            ui.apply(mic(!lit));
            assert_eq!(lamp_drawn(&ui), lit);
            let g = globe();
            assert!(if lit { g > 200 } else { g < 20 }, "{view} {lit}: {g}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_character_without_a_lamp() {
    let mut c = character::load(&character::repo_characters().join("alfred")).unwrap();
    c.lamp = None;
    let (ui, dir, _rx) = headless_ui_of("no-lamp", c, true, true, None, |_| {});
    let w = &ui.screen;
    ui.end_loading();
    ui.show(Phase::Home);
    ui.apply(mic(false));
    // Only the words; no picture to draw, no pull.
    assert!(w.control().get_mic_off() && w.get_lamp().size().width == 0);
    assert!(!ui.motion.borrow().seq.uses(&CORD_CLIPS));
    let _ = std::fs::remove_dir_all(dir);
}

/// With the animations on: on the home the lamp waits for the pull at its cord, whose sheet is
/// decoded for it; on a page it changes at once.
#[test]
fn the_cord_is_pulled_on_the_home_only() {
    let c = character::load(&character::repo_characters().join("alfred")).unwrap();
    let pull = c.lamp.as_ref().unwrap().pull;
    let (ui, dir, _rx) = headless_ui_of("cord", c, true, true, None, |_| {});
    let w = &ui.screen;
    ui.end_loading();
    ui.show(Phase::Home);
    w.set_page("settings");
    ui.on_page("settings");
    ui.apply(mic(false));
    assert!(ui.motion.borrow().seq.lamp() && !ui.motion.borrow().seq.uses(&CORD_CLIPS));
    ui.apply(mic(true));
    assert!(!lamp_drawn(&ui));

    w.set_page("home");
    ui.on_page("home");
    ui.apply(mic(false));
    // The words at once, the lamp at the pull.
    assert!(w.control().get_mic_off() && w.get_lamp().size().width == 0);
    let end = Instant::now() + Duration::from_secs(60);
    let mut last = None;
    while w.get_lamp().size().width == 0 {
        assert!(Instant::now() < end, "no pull: {last:?}");
        std::thread::sleep(Duration::from_millis(5));
        ui.poll();
        ui.step();
        last = Some(ui.motion.borrow().shown);
    }
    assert!(
        matches!(last, Some(Show::Frame { clip: anim::CORD, index }) if index >= pull),
        "{last:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}
