// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Settings and More, touched where a finger would: every row and tile opens its page, on one
//! screen, and every page goes back where it was opened from.

use super::super::room_lock_ui::tests::open;
use super::*;

/// The back arrow's middle, and a settings row's (they start at y 128, 76 px each).
const BACK: (f32, f32) = (440.0, 64.0);
fn row(i: usize) -> (f32, f32) {
    (700.0, 166.0 + 76.0 * i as f32)
}

type Window = crate::ui::sw::CompanionWindow;

/// From `from`, a tap at `at`: the page (or the dialog) it opens.
fn leads(ui: &Rc<Ui<Window>>, from: &str, at: (f32, f32)) -> String {
    let w = &ui.screen;
    w.set_page(from);
    ui.on_page(from);
    // (The page's refresh says it is not: nothing is linked here.)
    w.set_ha_linked(true);
    slint::platform::update_timers_and_animations();
    tap_on(w, at.0, at.1);
    let dialog = w.get_dialog();
    w.app().set_dialog("".into());
    if dialog.is_empty() {
        w.get_page()
    } else {
        dialog
    }
}

fn linked(
    name: &str,
) -> (
    Rc<Ui<Window>>,
    PathBuf,
    std::sync::mpsc::Receiver<CoreEvent>,
) {
    let (ui, dir, rx) = headless_ui_rx(name);
    ui.end_loading();
    ui.show(Phase::Home);
    (ui, dir, rx)
}

#[test]
fn every_row_of_settings_opens_its_page_and_comes_back() {
    let (ui, dir, _rx) = linked("settings-rows");
    let rows = SETTINGS_ROWS;
    assert!(rows.len() <= 8, "Settings is one screen of eight rows");
    for (i, page) in rows.iter().enumerate() {
        assert_eq!(leads(&ui, "settings", row(i)), *page, "row {i}");
        ui.screen.set_page_back("settings");
        assert_eq!(leads(&ui, page, BACK), "settings", "back from {page}");
    }
    // Nothing under the last row, which ends on the screen.
    assert_eq!(leads(&ui, "settings", row(rows.len())), "settings");
    const { assert!(128 + 76 * SETTINGS_ROWS.len() <= 800) };
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_rows_that_moved_open_from_their_new_page() {
    let (ui, dir, _rx) = linked("settings-moved");
    for (i, page) in ["player", "room-lock", "poses", "suspend"]
        .iter()
        .enumerate()
    {
        assert_eq!(leads(&ui, "advanced", row(i)), *page, "row {i}");
        if *page != "suspend" {
            assert_eq!(leads(&ui, page, BACK), "advanced", "back from {page}");
        }
    }
    assert_eq!(leads(&ui, "voice", row(0)), "language");
    assert_eq!(leads(&ui, "language", BACK), "voice");
    // Its rows still set what they set, "Times in a row" between the last two or not.
    let w = &ui.screen;
    let keeps = ui.history.borrow().keeps();
    leads(&ui, "voice", (1172.0, row(4).1));
    assert_eq!(ui.history.borrow().keeps(), !keeps);
    leads(&ui, "voice", (1172.0, row(3).1));
    assert!(w.get_conversation_mode());
    leads(&ui, "voice", (1172.0, row(5).1));
    assert_eq!(ui.history.borrow().keeps(), keeps);
    let times = w.get_conversation_max();
    leads(&ui, "voice", (1184.0, row(4).1));
    assert_eq!(w.get_conversation_max(), times + 1);
    assert_eq!(
        w.settings().get_voice_summary(),
        "English · answers: normal"
    );
    leads(&ui, "voice", (1184.0, row(1).1));
    assert_eq!(
        w.settings().get_voice_summary(),
        "English · answers: more often"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_volume_page_sets_the_volume() {
    use crate::volume::VolumeRequest;
    let (ui, dir, rx) = linked("settings-volume");
    let _ = rx.try_iter().count();
    // The bar: x 424..1232, a quarter in.
    assert_eq!(leads(&ui, "volume", (626.0, 164.0)), "volume");
    let asked: Vec<_> = rx
        .try_iter()
        .filter_map(|e| match e {
            CoreEvent::Volume(r) => Some(r),
            _ => None,
        })
        .collect();
    assert_eq!(asked, [VolumeRequest::Set(25)]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_settings_page_left_alone_goes_home() {
    let (ui, dir, _rx) = linked("settings-idle");
    for page in ["voice", "volume", "advanced"] {
        open(&ui, page);
        ui.desk.borrow_mut().touched = Some(Instant::now());
        ui.tick_clock();
        assert_eq!(ui.screen.get_page(), page);
        ui.desk.borrow_mut().touched =
            Instant::now().checked_sub(PAGE_IDLE + Duration::from_secs(1));
        ui.tick_clock();
        assert_eq!(ui.screen.get_page(), "home", "{page}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Everything there is, and the radio on: never more tiles than fit, all on the page as it opens.
#[test]
fn more_never_scrolls() {
    let (ui, dir) = headless_demo("more-full");
    let mut pages = Vec::new();
    for y in [184.0, 308.0, 432.0, 556.0] {
        for x in [600.0, 1000.0] {
            pages.push(leads(&ui, "altro", (x, y)));
        }
    }
    assert_eq!(pages, MORE_TILES);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The radio has its door while it is silent, and the sounds theirs beside it; another music
/// takes the tile while it plays.
#[test]
fn the_radio_and_the_sounds_open_from_more() {
    let (ui, dir, _rx) = linked("more-radio");
    let w = &ui.screen;
    ui.refresh_radio();
    assert_eq!(w.radio().get_radio_tile(), "No station yet");
    let l = ui.locale.borrow().clone();
    ui.on_radio_event(crate::radio::Event::Favourites(samples::radio_favourites(
        &l,
    )));
    assert_eq!(w.radio().get_radio_tile(), "6 favourites");
    // Timers, Radio, Conversations, Settings: four large tiles.
    let radio = (1000.0, 220.0);
    assert_eq!(leads(&ui, "altro", radio), "radio");
    assert_eq!(leads(&ui, "radio", (910.0, 64.0)), "sounds");
    assert_eq!(leads(&ui, "sounds", BACK), "altro");
    assert_eq!(leads(&ui, "sounds", (747.0, 64.0)), "radio");
    assert_eq!(leads(&ui, "radio", BACK), "altro");
    w.music().set_music_playing(true);
    assert_eq!(leads(&ui, "altro", radio), "music");
    let _ = std::fs::remove_dir_all(&dir);
}

/// With the radio off on the device the tile is the sounds', without tabs on their page; with
/// both off there is none.
#[test]
fn without_the_radio_the_tile_is_the_sounds() {
    let (ui, dir, _rx) = headless_ui_with("more-radio-off", false, |_| {});
    ui.end_loading();
    ui.show(Phase::Home);
    ui.refresh_radio();
    let w = &ui.screen;
    let second = (1000.0, 220.0);
    assert_eq!(leads(&ui, "altro", second), "sounds");
    assert_eq!(leads(&ui, "sounds", (747.0, 64.0)), "sounds", "no tabs");
    assert_eq!(leads(&ui, "sounds", BACK), "altro");
    w.music().set_music_playing(true);
    assert_eq!(leads(&ui, "altro", second), "music");
    w.music().set_music_playing(false);
    w.set_radio_offered(false, false, "");
    assert_eq!(leads(&ui, "altro", second), "chat");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Advanced has the poses and Suspend: opening it counts the poses anew and asks the brain for
/// the reminders that wake the device; opening Settings asks nothing.
#[test]
fn advanced_reads_its_own_again() {
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixListener;
    let (tx, asked) = std::sync::mpsc::channel::<String>();
    let (ui, dir, _rx) = headless_ui_with("settings-advanced", true, |dir| {
        let brain = UnixListener::bind(dir.join("brain.sock")).unwrap();
        std::thread::spawn(move || {
            for c in brain.incoming() {
                let mut line = String::new();
                let _ = BufReader::new(c.unwrap()).read_line(&mut line);
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
    });
    ui.end_loading();
    ui.show(Phase::Home);
    // What the brain is asked until `end` (a request of the test's own) comes.
    let until = |end: &str| {
        ui.brain.as_ref().unwrap().ask(end);
        let mut jobs = 0;
        loop {
            let line = asked.recv_timeout(Duration::from_secs(5)).unwrap();
            if line.contains(end) {
                return jobs;
            }
            jobs += usize::from(line.contains("jobs.list"));
        }
    };
    until("test-start");
    let poses = crate::poses::dir(&dir, &ui.character.id);
    std::fs::create_dir_all(&poses).unwrap();
    std::fs::write(poses.join("laundry.png"), b"").unwrap();
    open(&ui, "settings");
    assert_eq!(until("test-settings"), 0);
    let shown = slint::ComponentHandle::global::<crate::ui::sw::PosesState>(&ui.screen);
    let count = || shown.get_poses_value().to_string();
    assert_eq!(count(), "");
    open(&ui, "advanced");
    assert_eq!(until("test-advanced"), 1);
    assert_eq!(count(), "1 installed");
    let _ = std::fs::remove_dir_all(&dir);
}

/// More's Settings tile says when Home Assistant is not fine, and Settings' row in as few words.
#[test]
fn the_settings_tile_tells_of_home_assistant() {
    let (ui, dir, _rx) = linked("settings-tile");
    let tile = || {
        ui.refresh_settings();
        ui.screen.settings().get_tile_settings().to_string()
    };
    // Never set up ("Later" at the first start): what is inside. Once it was, that it is missing.
    ui.ha_linked.set(false);
    assert_eq!(tile(), "Voice, screen, widgets, HA");
    let state = dir.join(crate::ha::setup::STATE_FILE);
    std::fs::write(&state, r#"{"configured": true}"#).unwrap();
    assert_eq!(tile(), "HA · Not linked");
    ui.ha_linked.set(true);
    ui.link_state.set(ha_ui::Link::Away);
    assert_eq!(tile(), "HA · Not answering");
    ui.ha_page.borrow_mut().attention = true;
    assert_eq!(tile(), "HA · Needs a look");
    assert_eq!(ui.screen.ha().get_ha_status(), "Needs a look");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Settings → Screen → Home: its page, its two switches (one on a small panel), and back.
#[test]
fn the_homes_own_settings() {
    let (ui, dir, _rx) = linked("settings-home-look");
    let w = &ui.screen;
    assert_eq!(leads(&ui, "home-look", BACK), "screen");
    assert_eq!(leads(&ui, "home-look", (1172.0, row(0).1)), "home-look");
    assert!(ui.home_bare.get());
    assert!(!ui.home_compact.get());
    assert_eq!(leads(&ui, "home-look", (1172.0, row(1).1)), "home-look");
    assert!(ui.home_compact.get());
    assert_eq!(leads(&ui, "home-look", (1172.0, row(0).1)), "home-look");
    assert!(!ui.home_bare.get());
    assert!(w.home().get_home_compact());
    let _ = std::fs::remove_dir_all(&dir);
}

const SETTINGS_ROWS: [&str; 8] = [
    "voice", "volume", "screen", "widgets", "panel", "ha", "advanced", "update",
];
const MORE_TILES: [&str; 8] = [
    "timers",
    "reminders",
    "radio",
    "shopping",
    "memories",
    "chat",
    // Seven tiles: the last one has the whole row.
    "settings",
    "settings",
];
