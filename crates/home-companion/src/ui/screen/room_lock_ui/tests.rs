// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::super::remote_ui::{remote_dialog_allowed, remote_page, tests::slint_pages};
use super::super::tests::{headless_demo, headless_ui, headless_ui_rx, headless_ui_with};
use super::*;
use crate::core::CoreEvent;
use crate::ha::setup::{Setup, SetupCmd};
use crate::room_lock::FILE;
use crate::ui::bridge::state::by_name::States;
use crate::ui::sw::CompanionWindow;
use crate::ui::webview::{Casa, WebCfg, WebOptions, visible};
use serde_json::json;
use std::path::{Path, PathBuf};

type Screen = Rc<Ui<CompanionWindow>>;

pub(in crate::ui::screen) fn turned_on(ui: &Screen) {
    ui.room_lock
        .borrow_mut()
        .lock
        .enable("kids_room", "Kids room", "2580", &mut system_random)
        .unwrap();
    ui.show_room_lock();
}

fn locked(name: &str) -> (Screen, PathBuf, Receiver<CoreEvent>) {
    let (ui, dir, rx) = headless_ui_rx(name);
    ui.end_loading();
    turned_on(&ui);
    (ui, dir, rx)
}

fn done(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
}

pub(in crate::ui::screen) fn type_pin(ui: &Screen, pin: &str) {
    // The pads that open by themselves take nothing for a moment.
    ui.render_pin();
    let long_ago = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .unwrap_or_else(Instant::now);
    ui.room_lock.borrow_mut().pad_since = long_ago;
    for d in pin.chars() {
        ui.screen.pin().invoke_pin_key(d.to_string().into());
    }
}

/// A finger opens `page`, as the layout does it: the page changes, then Rust hears of it.
pub(in crate::ui::screen) fn open(ui: &Screen, page: &str) {
    ui.screen.app().set_page(page.into());
    ui.on_page(page);
}

pub(in crate::ui::screen) fn sent(rx: &Receiver<CoreEvent>) -> Vec<UiEvent> {
    rx.try_iter()
        .filter_map(|e| match e {
            CoreEvent::Ui(e) => Some(e),
            _ => None,
        })
        .collect()
}

/// The setup's thread, by hand: what the page asks it comes here ([`answered`]).
fn with_setup(ui: &Screen) -> Receiver<SetupCmd> {
    let (setup, cmds, _events) = Setup::by_hand();
    ui.set_ha_setup(setup);
    cmds
}

/// The setup answers what the page asked: the check, or the repair; `gaps`: what is missing.
fn answered(ui: &Screen, cmds: &Receiver<SetupCmd>, repair: bool, gaps: &[Gap]) {
    let to = cmds.try_iter().find_map(|c| match c {
        SetupCmd::CheckSeal(to) if !repair => Some(to),
        SetupCmd::RepairSeal(to) if repair => Some(to),
        _ => None,
    });
    let to = to.expect("the page asked for it");
    to.0.send(Seal::of(gaps.to_vec())).unwrap();
    ui.tick_room_lock(Instant::now(), false);
}

fn protected() -> impl Iterator<Item = &'static str> {
    LOCK_PAGES.iter().filter(|(_, free)| !free).map(|(p, _)| *p)
}

#[test]
fn every_page_and_dialog_is_classified() {
    let pages = slint_pages();
    let missing: Vec<_> = pages
        .iter()
        .filter(|p| !LOCK_PAGES.iter().any(|(q, _)| q == p))
        .collect();
    assert!(
        missing.is_empty(),
        "pages not classified in LOCK_PAGES (free with the device held to its room, or behind the PIN?): {missing:?}"
    );
    for (p, _) in LOCK_PAGES {
        assert!(pages.contains(*p), "no such page any more: {p}");
    }
    // One nobody thought of asks for the PIN.
    assert!(!page_free("a-page-added-later"));
    let src = super::super::remote_ui::tests::slint_sources();
    for pat in ["dialog == \"", "dialog = \""] {
        for (i, _) in src.match_indices(pat) {
            let name = src[i + pat.len()..].split('"').next().unwrap();
            assert!(
                LOCK_DIALOGS.iter().any(|(d, _)| *d == name),
                "dialog not classified in LOCK_DIALOGS: {name}"
            );
        }
    }
}

/// The pad and its page are for a finger on the device, never for a browser.
#[test]
fn the_remote_screen_never_has_the_pad() {
    assert!(!remote_dialog_allowed("pin"));
    assert!(!remote_dialog_allowed("panel-ask"));
    assert_eq!(remote_page(PAGE), Some("code"));
}

#[test]
fn no_page_behind_the_pin_is_drawn_or_started_before_it() {
    let (ui, dir, _rx) = locked("lock-pages");
    let w = &ui.screen;
    let (setup, cmds, _events) = Setup::by_hand();
    ui.set_ha_setup(setup);
    ui.ha_linked.set(true);
    let _ = cmds.try_iter().count();
    for from in ["home", "altro", "board"] {
        open(&ui, from);
        assert_eq!(w.app().get_desk_page(), from);
        for page in protected() {
            w.app().set_page(page.into());
            assert_eq!(w.app().get_desk_page(), "", "{page} drawn before the PIN");
            ui.on_page(page);
            assert_eq!(
                (w.app().get_page(), w.app().get_dialog()),
                (from.into(), "pin".into())
            );
            assert!(ui.link.borrow().is_none() && ui.find.borrow().is_none());
            assert!(!ui.update_timer.running(), "{page}");
            assert_eq!(cmds.try_iter().count(), 0, "{page} started something");
            w.pin().invoke_pin_key("cancel".into());
            assert_eq!(
                (w.app().get_page(), w.app().get_dialog()),
                (from.into(), "".into())
            );
        }
    }
    // Under a mirrored screen neither.
    w.app().set_page("settings".into());
    w.app().set_page("mirror".into());
    assert_ne!(w.app().get_desk_page(), "settings");
    for (page, _) in LOCK_PAGES.iter().filter(|(_, free)| *free) {
        open(&ui, page);
        assert_eq!(w.app().get_dialog(), "", "{page} is free");
    }
    done(&dir);
}

#[test]
fn with_the_mode_off_nothing_asks() {
    let (ui, dir) = headless_ui("lock-off");
    ui.end_loading();
    for page in ["settings", "chat", "ha", PAGE] {
        open(&ui, page);
        assert_eq!(ui.screen.app().get_page(), page);
        assert_eq!(ui.screen.app().get_desk_page(), page);
        assert_eq!(ui.screen.app().get_dialog(), "");
    }
    assert!(ui.view_may_open());
    assert!(!dir.join(FILE).exists());
    done(&dir);
}

#[test]
fn the_pin_opens_the_pages_until_the_home_the_time_or_the_screen_off() {
    let (ui, dir, _rx) = locked("lock-open");
    let w = &ui.screen;
    let enter = || {
        open(&ui, "altro");
        open(&ui, "settings");
        type_pin(&ui, "2580");
        assert_eq!(
            (w.app().get_page(), w.app().get_dialog()),
            ("settings".into(), "".into())
        );
        assert_eq!(w.app().get_desk_page(), "settings");
        // Open too: every page behind the PIN, without another one.
        open(&ui, "language");
        assert_eq!(w.app().get_page(), "language");
    };
    enter();
    open(&ui, "home");
    open(&ui, "settings");
    assert_eq!(
        (w.app().get_page(), w.app().get_dialog()),
        ("home".into(), "pin".into())
    );
    w.pin().invoke_pin_key("cancel".into());

    // Two minutes without a touch: home, and a dialog of those pages goes too.
    enter();
    open(&ui, "settings");
    w.app().set_dialog("suspend".into());
    let now = Instant::now();
    ui.tick_room_lock(now + UNLOCK_IDLE - Duration::from_secs(1), false);
    assert_eq!(w.app().get_page(), "settings");
    ui.tick_room_lock(now + UNLOCK_IDLE + Duration::from_secs(1), false);
    assert_eq!(
        (w.app().get_page(), w.app().get_dialog()),
        ("home".into(), "".into())
    );
    assert!(!ui.page_allowed("settings"));

    // The screen off, or a phone mirrored: nothing to come back to.
    enter();
    ui.lock_away("the screen is off");
    assert_eq!(w.app().get_page(), "home");
    enter();
    ui.set_mirror(Some(crate::core::MirrorInfo {
        source: "Phone".into(),
        width: 1280,
        height: 800,
    }));
    assert!(!ui.page_allowed("settings"));
    ui.set_mirror(None);
    ui.on_page(&w.app().get_page());
    assert_eq!(
        (w.app().get_page(), w.app().get_dialog()),
        ("home".into(), "".into())
    );
    done(&dir);
}

/// The conversations and the widget go back to More, not to the home: free, so it locks too,
/// and whoever finds the screen there is asked again.
#[test]
fn a_free_page_locks_the_ones_behind_the_pin() {
    let (ui, dir, _rx) = locked("lock-back");
    let w = &ui.screen;
    for page in ["chat", "widgets"] {
        open(&ui, "altro");
        open(&ui, page);
        type_pin(&ui, "2580");
        assert_eq!(w.app().get_page(), page);
        open(&ui, "altro");
        assert_eq!(
            (w.app().get_page(), w.app().get_dialog()),
            ("altro".into(), "".into())
        );
        open(&ui, "settings");
        assert_eq!(
            (w.app().get_page(), w.app().get_dialog()),
            ("altro".into(), "pin".into()),
            "after {page}"
        );
        w.pin().invoke_pin_key("cancel".into());
    }
    done(&dir);
}

#[test]
fn wrong_pins_then_a_wait_and_the_pad_left_alone_closes() {
    let (ui, dir, rx) = locked("lock-wrong");
    let w = &ui.screen;
    open(&ui, "settings");
    w.pin().invoke_pin_key("1".into());
    w.pin().invoke_pin_key("2".into());
    assert_eq!(w.pin().get_pin_dots(), 2);
    w.pin().invoke_pin_key("delete".into());
    assert_eq!(w.pin().get_pin_dots(), 1);
    w.pin().invoke_pin_key("delete".into());
    for left in [4, 3, 2, 1] {
        type_pin(&ui, "0000");
        assert_eq!(w.pin().get_pin_dots(), 0);
        assert!(w.pin().get_pin_message_bad());
        assert!(w.pin().get_pin_message().contains(&left.to_string()));
    }
    assert!(!w.pin().get_pin_closed());
    let _ = rx.try_iter().count();
    type_pin(&ui, "0000");
    assert!(w.pin().get_pin_closed());
    assert!(["1:00", "0:59"].contains(&w.pin().get_pin_closed_big().as_str()));
    assert!(matches!(sent(&rx)[..], [UiEvent::Failed]));
    // The right one now: not looked at.
    type_pin(&ui, "2580");
    assert_eq!(
        (w.app().get_page(), w.app().get_dialog()),
        ("home".into(), "pin".into())
    );
    // Another door, another start of the body: the same wait.
    w.pin().invoke_pin_key("cancel".into());
    open(&ui, "chat");
    assert!(w.pin().get_pin_closed());
    assert!(
        RoomLock::load(&dir, Now::system())
            .wait_left(Now::system())
            .is_some()
    );
    ui.tick_room_lock(Instant::now() + PAD_IDLE, false);
    assert_eq!(w.app().get_dialog(), "");
    done(&dir);
}

/// "Repair" on the home's card starts the setup before its page: the PIN comes before both.
#[test]
fn the_repair_from_the_home_waits_for_the_pin() {
    let (ui, dir, _rx) = locked("lock-repair");
    let w = &ui.screen;
    let (setup, cmds, _events) = Setup::by_hand();
    ui.set_ha_setup(setup);
    ui.ha_linked.set(true);
    let _ = cmds.try_iter().count();
    w.ha().invoke_ha_fix();
    assert_eq!(
        (w.app().get_page(), w.app().get_dialog()),
        ("home".into(), "pin".into())
    );
    assert_eq!(cmds.try_iter().count(), 0);
    type_pin(&ui, "2580");
    assert_eq!(w.app().get_page(), "ha");
    assert!(cmds.try_iter().any(|c| c == SetupCmd::Repair));
    // The Home Assistant button with something to fix goes the same way.
    open(&ui, "home");
    ui.link_state.set(super::super::ha_ui::Link::Away);
    let _ = cmds.try_iter().count();
    w.app().invoke_home_assistant_clicked();
    assert_eq!(
        (w.app().get_page(), w.app().get_dialog()),
        ("home".into(), "pin".into())
    );
    assert_eq!(cmds.try_iter().count(), 0);
    done(&dir);
}

#[test]
fn the_view_of_home_assistant_waits_for_the_pin_and_locks_when_it_closes() {
    let (ui, dir, _rx) = locked("lock-view");
    let w = &ui.screen;
    assert!(!ui.view_may_open());
    assert_eq!(w.app().get_dialog(), "pin");
    type_pin(&ui, "2580");
    assert!(ui.view_allowed());
    // The pages stay shut behind it.
    assert!(!ui.page_allowed("settings"));
    ui.view_closed();
    assert!(!ui.view_allowed());

    // Asked by voice: the pad once the conversation is over, and not a minute later.
    ui.view_by_voice(View::Path("/lovelace/0".into()));
    assert_eq!(w.app().get_dialog(), "");
    ui.view.set(Phase::Speaking);
    ui.tick_room_lock(Instant::now(), false);
    assert_eq!(w.app().get_dialog(), "");
    ui.view.set(Phase::Home);
    ui.tick_room_lock(Instant::now(), false);
    assert_eq!(w.app().get_dialog(), "pin");
    assert!(!ui.view_allowed());
    w.pin().invoke_pin_key("cancel".into());
    ui.tick_room_lock(Instant::now(), false);
    assert_eq!(w.app().get_dialog(), "");

    // From a page that is open the view opens, and stays when the home locks the pages.
    open(&ui, "settings");
    type_pin(&ui, "2580");
    assert!(ui.view_may_open());
    open(&ui, "home");
    assert!(ui.view_allowed() && !ui.page_allowed("settings"));
    ui.tick_room_lock(Instant::now() + UNLOCK_IDLE + Duration::from_secs(1), false);
    assert!(!ui.view_allowed());
    done(&dir);
}

#[test]
fn a_browser_comes_in_with_the_pin_and_the_qr_code_only_from_its_page() {
    let (ui, dir, _rx) = locked("lock-browser");
    let w = &ui.screen;
    ui.panel.borrow_mut().on = true;
    let ask = || {
        ui.panel_sessions.borrow_mut().skip_pause();
        ui.panel_call(&json!({"op": "pair.request", "peer": "192.0.2.24",
                "agent": {"browser": "Chrome", "os": "macOS"}}))
    };
    let status =
        |r: &Value| ui.panel_call(&json!({"op": "pair.status", "id": r["id"]}))["status"].clone();
    let r = ask();
    assert_eq!(w.app().get_dialog(), "panel-ask");
    assert!(w.panel().get_panel_ask_pin());
    // Just appeared: a key meant for what was there before.
    w.pin().invoke_pin_key("cancel".into());
    assert_eq!(w.app().get_dialog(), "panel-ask");
    // The plain Allow is no answer.
    w.panel().invoke_panel_answered(true);
    assert_eq!(status(&r), "waiting");
    type_pin(&ui, "0000");
    assert_eq!(status(&r), "waiting");
    type_pin(&ui, "2580");
    assert_eq!(status(&r), "allowed");
    assert_eq!(w.app().get_dialog(), "");
    assert!(!ui.page_allowed("settings"), "the PIN was for the browser");
    let r = ask();
    type_pin(&ui, "");
    w.pin().invoke_pin_key("cancel".into());
    assert_eq!(status(&r), "refused");

    // The QR code's ticket: none while its page waits for the PIN, dead once it locks.
    let ticket = || ui.panel.borrow().ticket_shown.clone();
    w.app().set_page("panel".into());
    ui.tick_panel();
    ui.refresh_panel();
    assert_eq!(ticket(), None);
    ui.on_page("panel");
    type_pin(&ui, "2580");
    ui.refresh_panel();
    let t = ticket().expect("the page is open");
    ui.lock_away("the screen is off");
    let q = ui.panel_call(&json!({"op": "pair.qr", "ticket": t, "peer": "192.0.2.40"}));
    assert_eq!(q["ok"], false, "{q}");
    done(&dir);
}

#[test]
fn a_question_with_the_pin_takes_only_the_pin() {
    let (ui, dir, rx) = locked("lock-ask");
    let w = &ui.screen;
    let ask = |id: i64| {
        ui.house.borrow_mut().confirm(
            id,
            "Turn off the kitchen light?".into(),
            vec!["Kitchen light".into()],
            super::super::now_unix() as i64 + 60,
            true,
            ui.now(),
        );
        ui.render_house();
    };
    ask(42);
    assert!(w.ask().get_ask_needs_pin());
    assert!(
        sent(&rx)
            .iter()
            .any(|e| matches!(e, UiEvent::PinQuestion(42, _)))
    );
    w.ask().invoke_ask_answered(true);
    assert!(!w.ask().get_ask_working());
    type_pin(&ui, "0000");
    assert!(
        !sent(&rx)
            .iter()
            .any(|e| matches!(e, UiEvent::PinAnswer(_) | UiEvent::QuestionAnswer { .. }))
    );
    type_pin(&ui, "2580");
    assert!(w.ask().get_ask_working());
    assert!(
        sent(&rx)
            .iter()
            .any(|e| matches!(e, UiEvent::PinAnswer(42)))
    );
    assert!(!ui.page_allowed("settings"), "the PIN was for the question");
    assert_eq!(Via::Pin.as_str(), "pin");
    // Another one: Cancel is its No, and digits typed for one are not another's.
    ask(43);
    type_pin(&ui, "25");
    ask(44);
    type_pin(&ui, "80");
    assert_eq!(w.pin().get_pin_dots(), 2);
    w.pin().invoke_pin_key("cancel".into());
    assert!(
        sent(&rx)
            .iter()
            .any(|e| matches!(e, UiEvent::QuestionAnswer { id: 44, yes: false }))
    );
    // A question that needs none has its Yes and No.
    ui.house
        .borrow_mut()
        .confirm(45, "Close?".into(), vec![], i64::MAX, false, ui.now());
    ui.render_house();
    assert!(!w.ask().get_ask_needs_pin());
    w.ask().invoke_ask_answered(true);
    assert!(w.ask().get_ask_working());
    done(&dir);
}

#[test]
fn the_file_removed_opens_and_an_unreadable_one_says_so() {
    let (ui, dir, _rx) = locked("lock-file");
    let w = &ui.screen;
    std::fs::write(dir.join(FILE), "{").unwrap();
    open(&ui, "settings");
    assert_eq!(
        (w.app().get_page(), w.app().get_dialog()),
        ("home".into(), "pin".into())
    );
    assert!(w.pin().get_pin_closed());
    assert!(w.pin().get_pin_closed_text().contains(FILE));
    type_pin(&ui, "2580");
    assert!(!ui.page_allowed("settings"));
    // Reset from a terminal while the pad waits.
    std::fs::remove_file(dir.join(FILE)).unwrap();
    ui.tick_room_lock(Instant::now(), false);
    assert!(!ui.room_locked());
    w.pin().invoke_pin_key("cancel".into());
    open(&ui, "settings");
    assert_eq!(
        (w.app().get_page(), w.app().get_dialog()),
        ("settings".into(), "".into())
    );
    done(&dir);
}

/// The device's own page after a restart: neither asked for nor opened.
#[test]
fn what_the_device_opens_by_itself_stays_shut() {
    let (ui, dir, _rx) = locked("lock-start");
    assert_eq!(ui.first_page(), None);
    let s = ui.settings.as_ref().unwrap();
    s.save_ha_resume(true);
    let (setup, _cmds, _events) = Setup::by_hand();
    ui.set_ha_setup(setup);
    ui.ha_linked.set(true);
    ui.resume_ha();
    assert_eq!(ui.screen.app().get_page(), "home");
    assert_eq!(ui.screen.app().get_dialog(), "");
    done(&dir);
}

/// What the update service says, written `ago` seconds ago.
fn installing(dir: &Path, phase: &str, ago: i64) {
    let now = std::time::SystemTime::now();
    let now = now.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let version = env!("CARGO_PKG_VERSION");
    std::fs::write(
        crate::update::dir(dir).join("status"),
        format!(
            "phase={phase}\nversion={version}\nleft=38\nat={}\n",
            now - ago
        ),
    )
    .unwrap();
}

fn updated(name: &str, lock: bool) -> (Screen, PathBuf, Receiver<CoreEvent>) {
    let (ui, dir, rx) = headless_ui_with(name, true, |d| {
        std::fs::create_dir_all(crate::update::dir(d)).unwrap()
    });
    ui.end_loading();
    if lock {
        turned_on(&ui);
    }
    (ui, dir, rx)
}

/// Back from an update's restart: the steps to look at, no pad, and no way past the lock; at
/// the end how it went, over the home.
#[test]
fn an_update_goes_on_in_sight_and_the_lock_holds() {
    use slint::Model;
    let (ui, dir, _rx) = updated("lock-update", true);
    let w = &ui.screen;
    for phase in ["installing", "waiting"] {
        open(&ui, "home");
        installing(&dir, phase, 1);
        ui.back_after_update();
        assert_eq!(w.app().get_page(), "updating", "{phase}");
        assert_eq!(w.app().get_desk_page(), "updating", "drawn");
        assert_eq!(w.app().get_dialog(), "", "no pad");
        assert_eq!(w.update().get_update_steps().row_count(), 5);
        assert!(
            w.update()
                .get_update_state()
                .contains(env!("CARGO_PKG_VERSION"))
        );
    }
    assert!(ui.room_locked() && !ui.page_allowed("update"));
    // Left alone it stays, and lets nothing else through.
    ui.desk.borrow_mut().touched = Instant::now().checked_sub(Duration::from_secs(3600));
    ui.tick_clock();
    assert_eq!(w.app().get_page(), "updating");
    for page in ["update", "settings"] {
        open(&ui, page);
        assert_eq!(
            (w.app().get_page(), w.app().get_dialog()),
            ("updating".into(), "pin".into()),
            "{page}"
        );
        w.pin().invoke_pin_key("cancel".into());
    }
    // The service's last word.
    installing(&dir, "done", 0);
    ui.watch_update();
    assert_eq!(
        (w.app().get_page(), w.app().get_dialog()),
        ("home".into(), "update-result".into())
    );
    assert!(ui.room_locked());
    w.update().invoke_update_result_seen();
    w.app().set_dialog("".into());
    // Over: the page is not there for anybody, and the real one asks for the PIN.
    open(&ui, "updating");
    assert_eq!(
        (w.app().get_page(), w.app().get_dialog()),
        ("home".into(), "".into())
    );
    open(&ui, "update");
    assert_eq!(
        (w.app().get_page(), w.app().get_dialog()),
        ("home".into(), "pin".into())
    );
    done(&dir);
}

/// A finger everywhere on `page`, which comes back when the arrow leaves it: how often the
/// Updates page's commands were given, and how often the page was left.
fn touched_all_over(ui: &Screen, page: &str) -> (u32, u32) {
    use slint::platform::{PointerEventButton, WindowEvent};
    let w = &ui.screen;
    let calls = Rc::new(std::cell::Cell::new(0));
    let n = calls.clone();
    w.update().on_update_check(move || n.set(n.get() + 1));
    let n = calls.clone();
    w.update()
        .on_update_install_clicked(move || n.set(n.get() + 1));
    let n = calls.clone();
    w.update()
        .on_update_prerelease_changed(move |_| n.set(n.get() + 1));
    let window = slint::ComponentHandle::window(w);
    let mut left = 0;
    for y in (20..790).step_by(20) {
        for x in (560..1270).step_by(30) {
            let position = slint::LogicalPosition::new(x as f32, y as f32);
            let button = PointerEventButton::Left;
            window.dispatch_event(WindowEvent::PointerPressed { position, button });
            window.dispatch_event(WindowEvent::PointerReleased { position, button });
            if w.app().get_page() != page {
                left += 1;
                let to = w.app().get_page();
                assert!(
                    ["home", "settings"].contains(&to.as_str()),
                    "{to}: {x}, {y}"
                );
                w.app().set_page(page.into());
            }
            if w.app().get_dialog() == "update" {
                calls.set(calls.get() + 1);
            }
            w.app().set_dialog("".into());
            w.control().set_control_open(false);
        }
    }
    (calls.get(), left)
}

/// Nothing on it does anything, not even where the arrow is on the other pages.
#[test]
fn an_update_in_sight_has_nothing_to_touch() {
    let (ui, dir, _rx) = updated("lock-update-touch", true);
    installing(&dir, "waiting", 1);
    ui.back_after_update();
    assert_eq!(touched_all_over(&ui, "updating"), (0, 0));
    assert!(!crate::update::requested(&dir) && ui.room_locked());
    done(&dir);
}

/// The same fingers on the Updates page do find its buttons and its arrow; not while the new
/// version is put in.
#[test]
fn the_updates_page_has_something_to_touch() {
    let (ui, dir, _rx) = updated("update-touch", false);
    open(&ui, "update");
    let (calls, left) = touched_all_over(&ui, "update");
    assert!(calls > 0 && left > 0);
    installing(&dir, "installing", 1);
    ui.refresh_update();
    assert_eq!(touched_all_over(&ui, "update"), (0, 0));
    done(&dir);
}

/// A finger where the arrow is: the page it leads to, or the same one.
fn arrow(ui: &Screen) -> String {
    use slint::platform::{PointerEventButton, WindowEvent};
    let position = slint::LogicalPosition::new(576.0, 64.0);
    let button = PointerEventButton::Left;
    let window = slint::ComponentHandle::window(&ui.screen);
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    ui.screen.app().get_page().into()
}

/// The arrow goes while the new version is put in and checked, and is always back after:
/// however it ended, and when the service has said nothing for ten minutes (two, of the check
/// it writes every two seconds).
#[test]
fn the_arrow_goes_and_comes_back() {
    let (ui, dir, _rx) = updated("update-arrow", false);
    for (phase, ago, held) in [
        ("downloading", 1, false),
        ("checking", 1, false),
        ("installing", 1, true),
        ("installing", 590, true),
        ("installing", 601, false),
        ("waiting", 1, true),
        ("waiting", 110, true),
        ("waiting", 121, false),
        ("waiting", -3_600, false),
        ("done", 1, false),
        ("failed", 1, false),
        ("rolled-back", 1, false),
    ] {
        // Each from an install under way on the page, as its second goes by.
        installing(&dir, "installing", 1);
        open(&ui, "update");
        assert_eq!(arrow(&ui), "update");
        installing(&dir, phase, ago);
        ui.refresh_update();
        let to = if held { "update" } else { "settings" };
        assert_eq!(arrow(&ui), to, "{phase}, {ago} s ago");
    }
    // No status at all.
    installing(&dir, "installing", 1);
    open(&ui, "update");
    std::fs::remove_file(crate::update::dir(&dir).join("status")).unwrap();
    ui.refresh_update();
    assert_eq!(arrow(&ui), "settings");
    done(&dir);
}

/// A phone's mirroring starts: its page, over the one on screen.
fn mirrored(ui: &Screen) {
    ui.set_mirror(Some(crate::ui::screen::MirrorInfo {
        source: "Phone".into(),
        width: 1280,
        height: 720,
    }));
    assert_eq!(ui.screen.app().get_page(), "mirror");
    ui.on_page("mirror");
}

/// Neither the control center, nor the remote's home, nor a phone's mirroring leads away; the
/// voice does as ever.
fn keeps_its_page(name: &str, lock: bool, page: &str) {
    use crate::panel::remote::Refusal;
    let (ui, dir, _rx) = updated(name, lock);
    let w = &ui.screen;
    installing(&dir, "installing", 1);
    ui.back_after_update();
    for tile in ["ha", "camera"] {
        w.control().set_control_open(true);
        w.control().invoke_control_tile(tile.into());
        assert_eq!(
            (w.app().get_page(), w.app().get_dialog()),
            (page.into(), "".into())
        );
    }
    w.control().set_control_open(false);
    assert_eq!(ui.remote_home_now(), Err(Refusal::HomeHere));
    assert_eq!(w.app().get_page(), page);
    // The mirrored phone comes over it as ever; its Home button goes back to the install.
    mirrored(&ui);
    open(&ui, "home");
    assert_eq!(
        (w.app().get_page(), w.app().get_dialog()),
        (page.into(), "".into())
    );
    ui.set_mirror(None);
    assert_eq!(w.app().get_page(), page);
    // Over: everything leads where it did.
    mirrored(&ui);
    installing(&dir, "waiting", 121);
    open(&ui, "home");
    assert_eq!(w.app().get_page(), "home");
    ui.set_mirror(None);
    open(&ui, "altro");
    assert_eq!(ui.remote_home_now(), Ok(()));
    assert_eq!(w.app().get_page(), "home");
    done(&dir);
}

#[test]
fn an_update_under_way_keeps_its_page() {
    keeps_its_page("update-keeps", false, "update");
}

#[test]
fn an_update_in_sight_keeps_its_page() {
    keeps_its_page("lock-update-keeps", true, "updating");
}

/// Who left the mirrored phone and the Updates page while it downloaded is not taken back there
/// when the install starts, the phone still mirrored.
#[test]
fn an_update_left_under_the_mirror_does_not_call_back() {
    let (ui, dir, _rx) = updated("update-mirror-left", false);
    installing(&dir, "downloading", 1);
    open(&ui, "update");
    mirrored(&ui);
    for page in ["home", "timers"] {
        open(&ui, page);
        assert_eq!(ui.screen.app().get_page(), page);
    }
    installing(&dir, "installing", 1);
    open(&ui, "home");
    assert_eq!(ui.screen.app().get_page(), "home");
    done(&dir);
}

/// Opened with the PIN, the pages lock again (the screen off, nobody there): the install stays
/// in sight, on the page that needs none.
#[test]
fn the_pages_lock_with_an_update_under_way() {
    let (ui, dir, _rx) = updated("lock-update-again", true);
    let w = &ui.screen;
    open(&ui, "settings");
    type_pin(&ui, "2580");
    installing(&dir, "downloading", 1);
    open(&ui, "update");
    assert_eq!(w.app().get_page(), "update");
    installing(&dir, "installing", 1);
    ui.refresh_update();
    ui.lock_away("screen off");
    assert_eq!(
        (w.app().get_page(), w.app().get_dialog()),
        ("updating".into(), "".into())
    );
    assert!(ui.room_locked() && !ui.page_allowed("update"));
    assert_eq!(arrow(&ui), "updating");
    done(&dir);
}

/// A status an install left behind opens nothing, nor does one from a clock that went back.
#[test]
fn an_old_update_is_not_in_sight() {
    let (ui, dir, _rx) = updated("lock-update-old", true);
    let w = &ui.screen;
    let home = || {
        assert_eq!(
            (w.app().get_page(), w.app().get_dialog()),
            ("home".into(), "".into())
        )
    };
    for (phase, ago) in [
        ("waiting", 121),
        ("installing", 601),
        ("installing", 86_400),
        ("waiting", -3_600),
        ("downloading", 1),
        ("done", 1),
        ("failed", 1),
    ] {
        installing(&dir, phase, ago);
        ui.back_after_update();
        home();
        assert!(!ui.update_to_watch());
    }
    // It grows old with the page open: the service died.
    installing(&dir, "waiting", 1);
    ui.back_after_update();
    assert_eq!(w.app().get_page(), "updating");
    installing(&dir, "waiting", 121);
    ui.watch_update();
    home();
    assert!(ui.room_locked());
    done(&dir);
}

/// Without the lock it is the Updates page as ever.
#[test]
fn an_update_without_the_lock_is_on_its_page() {
    let (ui, dir, _rx) = updated("no-lock-update", false);
    installing(&dir, "waiting", 1);
    ui.back_after_update();
    assert_eq!(ui.screen.app().get_page(), "update");
    assert_eq!(ui.screen.app().get_dialog(), "");
    done(&dir);
}

/// And with its pages open.
#[test]
fn an_update_after_the_pin_is_on_its_page() {
    let (ui, dir, _rx) = updated("pin-update", true);
    open(&ui, "settings");
    type_pin(&ui, "2580");
    installing(&dir, "waiting", 1);
    ui.back_after_update();
    assert_eq!(ui.screen.app().get_page(), "update");
    assert_eq!(ui.screen.app().get_dialog(), "");
    done(&dir);
}

#[test]
pub(in crate::ui::screen) fn turned_on_and_off_from_its_page() {
    let (ui, dir, _rx) = headless_ui_rx("lock-page");
    ui.end_loading();
    let w = &ui.screen;
    let cmds = with_setup(&ui);
    ui.room_lock_brain(true);
    open(&ui, PAGE);
    answered(&ui, &cmds, false, &[]);
    // Until the brain says the room, and without a brain, it cannot be turned on.
    assert!(!w.pin().get_room_lock_can_turn_on());
    ui.room_lock_reply("room_lock.here", None);
    assert!(!w.pin().get_room_lock_can_turn_on() && w.pin().get_room_lock_can_retry());
    w.pin().invoke_room_lock_action("on".into());
    assert_eq!(w.pin().get_room_lock_view(), "off");
    ui.room_lock_reply(
        "room_lock.here",
        Some(&json!({"ok": false, "code": "no_area", "error": "none"})),
    );
    assert!(!w.pin().get_room_lock_can_turn_on() && w.pin().get_room_lock_can_retry());
    let no_room = w.pin().get_room_lock_trouble();
    assert!(no_room.contains("Choose it"), "{no_room}");
    // Not known now is not a room to choose.
    ui.room_lock_reply(
        "room_lock.here",
        Some(&json!({"ok": false, "error": "Home Assistant is not configured"})),
    );
    assert!(!w.pin().get_room_lock_can_turn_on() && w.pin().get_room_lock_can_retry());
    let unknown = w.pin().get_room_lock_trouble();
    assert!(!unknown.is_empty() && unknown != no_room, "{unknown}");
    ui.room_lock_reply(
        "room_lock.here",
        Some(&json!({"ok": false, "error": "unknown command room_lock.here"})),
    );
    assert!(!w.pin().get_room_lock_can_turn_on());
    let here = json!({"ok": true, "area_id": "kids_room", "room": "Kids room"});
    ui.room_lock_reply("room_lock.here", Some(&here));
    assert_eq!(w.pin().get_room_lock_name(), "Kids room");
    assert!(w.pin().get_room_lock_can_turn_on());

    // The PIN twice; two that differ start again, and leaving forgets the first.
    w.pin().invoke_room_lock_action("on".into());
    assert_eq!(w.pin().get_room_lock_view(), "new");
    type_pin(&ui, "2580");
    assert_eq!(w.pin().get_room_lock_view(), "again");
    type_pin(&ui, "2581");
    assert_eq!(w.pin().get_room_lock_view(), "new");
    assert!(w.pin().get_pin_message_bad());
    assert!(!ui.room_locked());
    type_pin(&ui, "2580");
    open(&ui, "settings");
    open(&ui, PAGE);
    assert_eq!(w.pin().get_room_lock_view(), "off");
    ui.room_lock_reply("room_lock.here", Some(&here));
    answered(&ui, &cmds, false, &[]);
    w.pin().invoke_room_lock_action("on".into());
    type_pin(&ui, "2580");
    type_pin(&ui, "2580");
    assert!(ui.room_locked() && dir.join(FILE).exists());
    assert_eq!(w.pin().get_room_lock_view(), "on");
    assert_eq!(w.pin().get_room_lock_summary(), "Kids room");
    assert_eq!(
        w.app().get_page(),
        PAGE,
        "whoever turned it on is still there"
    );
    // Checked again now that the mode is on: from here on the setup holds the voice to it.
    answered(&ui, &cmds, false, &[]);
    // Not in force by voice until the brain says so.
    assert_ne!(w.pin().get_room_lock_trouble(), "");
    // The first answer is to what it was told at the start (off).
    let ok = json!({"ok": true});
    ui.room_lock_reply("room_lock.set", Some(&ok));
    assert_ne!(w.pin().get_room_lock_trouble(), "");
    ui.room_lock_reply("room_lock.set", Some(&ok));
    assert_eq!(w.pin().get_room_lock_trouble(), "");

    // Another PIN, then off, from the same page: each after the PIN in use, whoever is there.
    let shown = || (w.pin().get_room_lock_view(), w.app().get_dialog());
    w.pin().invoke_room_lock_action("change".into());
    assert_eq!(shown(), ("on".into(), "pin".into()));
    type_pin(&ui, "1470");
    assert_eq!(shown(), ("on".into(), "pin".into()));
    type_pin(&ui, "2580");
    assert_eq!(shown(), ("new".into(), "".into()));
    type_pin(&ui, "1470");
    type_pin(&ui, "1470");
    open(&ui, "home");
    // Off the page its buttons do nothing.
    w.pin().invoke_room_lock_action("off".into());
    assert!(ui.room_locked());
    open(&ui, PAGE);
    type_pin(&ui, "2580");
    assert_eq!(w.app().get_page(), "home");
    type_pin(&ui, "1470");
    assert_eq!(w.app().get_page(), PAGE);
    w.pin().invoke_room_lock_action("off".into());
    assert_eq!(shown(), ("on".into(), "pin".into()));
    type_pin(&ui, "2580");
    w.pin().invoke_pin_key("cancel".into());
    assert_eq!(shown(), ("on".into(), "".into()));
    assert!(ui.room_locked());
    w.pin().invoke_room_lock_action("off".into());
    type_pin(&ui, "1470");
    assert!(!ui.room_locked() && !dir.join(FILE).exists());
    assert_eq!(w.pin().get_room_lock_view(), "off");
    open(&ui, "home");
    open(&ui, "settings");
    assert_eq!(w.app().get_page(), "settings");
    done(&dir);
}

/// Every picture of the page (`--state room-lock*`) is its own, and the others have its row.
#[test]
fn the_pictures_of_the_page_differ() {
    // Each on a thread of its own: a thread has one screen.
    let shown = |state: &'static str| {
        std::thread::spawn(move || {
            let (ui, dir) = headless_demo(state);
            let w = &ui.screen;
            assert_eq!(w.app().get_desk_page(), PAGE, "{state}");
            let v = (
                w.pin().get_room_lock_view().to_string(),
                w.pin().get_room_lock_name().to_string(),
                w.pin().get_room_lock_trouble().to_string(),
                w.pin().get_room_lock_can_turn_on(),
                w.pin().get_room_lock_can_retry(),
                w.pin().get_room_lock_can_repair(),
            );
            done(&dir);
            v
        })
        .join()
        .unwrap()
    };
    let off = shown("room-lock");
    assert_eq!((off.0.as_str(), off.3), ("off", true));
    assert_ne!(off.1, "");
    let no_room = shown("room-lock-no-room");
    assert!(no_room.4 && !no_room.3 && !no_room.2.is_empty());
    let repair = shown("room-lock-repair");
    assert!(repair.5 && !repair.3 && !repair.2.is_empty());
    assert_eq!(shown("room-lock-on").0, "on");
    assert_eq!(shown("room-lock-new").0, "again");
    let (ui, dir) = headless_demo("settings-advanced");
    assert_eq!(ui.screen.pin().get_room_lock_summary(), "Off");
    done(&dir);
}

/// Digits left in a pad that closed by itself are not the next one's, which takes nothing
/// for its first moment.
#[test]
fn a_pad_that_closed_leaves_no_digit() {
    let (ui, dir, _rx) = locked("lock-digits");
    let w = &ui.screen;
    ui.panel.borrow_mut().on = true;
    let ask = |peer: &str| {
        ui.panel_sessions.borrow_mut().skip_pause();
        ui.panel_call(&json!({"op": "pair.request", "peer": peer,
                "agent": {"browser": "Chrome", "os": "macOS"}}))
    };
    ask("192.0.2.24");
    type_pin(&ui, "258");
    assert_eq!(w.pin().get_pin_dots(), 3);
    // Nobody finished: the request runs out.
    let now = Now::system();
    ui.panel_sessions.borrow_mut().expire(Now {
        mono: now.mono + crate::panel::sessions::REQUEST_TTL,
        ..now
    });
    ui.tick_panel();
    assert_eq!(w.app().get_dialog(), "");
    let r = ask("192.0.2.25");
    assert_eq!(
        (w.app().get_dialog(), w.pin().get_pin_dots()),
        ("panel-ask".into(), 0)
    );
    w.pin().invoke_pin_key("0".into());
    assert_eq!(w.pin().get_pin_dots(), 0, "it just appeared");
    assert_eq!(
        ui.panel_call(&json!({"op": "pair.status", "id": r["id"]}))["status"],
        "waiting"
    );
    done(&dir);
}

/// Nor in the page that chooses the PIN, left with some digits in.
#[test]
fn a_new_pin_left_halfway_leaves_no_digit() {
    let (ui, dir, _rx) = headless_ui_rx("lock-digits-new");
    ui.end_loading();
    let w = &ui.screen;
    let cmds = with_setup(&ui);
    let here = json!({"ok": true, "area_id": "kids_room", "room": "Kids room"});
    for _ in 0..2 {
        open(&ui, PAGE);
        ui.room_lock_reply("room_lock.here", Some(&here));
        answered(&ui, &cmds, false, &[]);
        w.pin().invoke_room_lock_action("on".into());
        assert_eq!(
            (w.pin().get_room_lock_view(), w.pin().get_pin_dots()),
            ("new".into(), 0)
        );
        type_pin(&ui, "258");
        open(&ui, "settings");
    }
    done(&dir);
}

/// Home Assistant's view itself, without a helper (its own page says so).
pub(in crate::ui::screen) fn view_of(ui: &Screen, dir: &Path) -> Rc<Casa<CompanionWindow>> {
    Casa::new(
        ui.clone(),
        WebOptions {
            cfg: WebCfg {
                governor: String::new(),
                ..Default::default()
            },
            locales: locale::repo_locales(),
            language: "en".into(),
            state_dir: dir.into(),
            gpu: false,
            page: "http://ha.example/lovelace/0".into(),
        },
    )
}

/// A timer takes the view away and gives it back, whichever of the two clocks (the view's,
/// the screen's) looks first; once the pages lock it closes, and does not come back.
#[test]
fn the_view_comes_back_after_a_timer_and_closes_when_locked() {
    let (ui, dir, _rx) = locked("lock-view-back");
    let w = &ui.screen;
    let casa = view_of(&ui, &dir);
    ui.view.set(Phase::Home);
    casa.open();
    assert!(!visible());
    assert_eq!(w.app().get_dialog(), "pin");
    type_pin(&ui, "2580");
    casa.open();
    assert!(visible());
    ui.view.set(Phase::Ringing);
    casa.housekeeping();
    assert!(!visible());
    let later = Instant::now() + VIEW_OPENS + Duration::from_secs(1);
    ui.tick_room_lock(later, false);
    ui.view.set(Phase::Home);
    ui.tick_room_lock(later, false);
    casa.housekeeping();
    assert!(visible(), "back after the timer, without the PIN again");
    assert_eq!(w.app().get_dialog(), "");

    // Nobody there for two minutes: it closes.
    ui.tick_room_lock(Instant::now() + UNLOCK_IDLE + Duration::from_secs(1), false);
    casa.housekeeping();
    assert!(!visible());
    casa.housekeeping();
    assert!(!visible() && !ui.view_allowed());

    // Locked while the timer rings: it does not come back, nor asks.
    casa.open();
    type_pin(&ui, "2580");
    casa.open();
    ui.view.set(Phase::Ringing);
    casa.housekeeping();
    ui.lock_away("the screen is off");
    ui.view.set(Phase::Home);
    casa.housekeeping();
    assert!(!visible());
    assert_eq!(w.app().get_dialog(), "");
    // Nor is a pass that nothing opened good for long.
    ui.pass_view();
    ui.tick_room_lock(later, false);
    assert!(!ui.view_allowed());
    done(&dir);
}

/// Home Assistant is being linked from a phone: nobody touches the screen meanwhile.
#[test]
fn the_link_by_phone_has_time() {
    let (ui, dir, _rx) = locked("lock-link");
    let w = &ui.screen;
    open(&ui, "settings");
    type_pin(&ui, "2580");
    open(&ui, "setup");
    let now = Instant::now();
    ui.tick_room_lock(now + UNLOCK_IDLE + Duration::from_secs(1), false);
    assert_eq!(w.app().get_page(), "setup");
    ui.tick_room_lock(now + PAGE_HOLD + Duration::from_secs(1), false);
    assert_eq!(w.app().get_page(), "home", "not for ever");
    assert!(!ui.page_allowed("settings"));
    done(&dir);
}

/// With the pad open under a question the remote screen sends and takes nothing.
#[test]
fn the_remote_screen_is_hidden_while_a_question_needs_the_pin() {
    let (ui, dir, _rx) = locked("lock-remote");
    // Someone is looking (their sign is up).
    ui.remote.borrow_mut().sign = "Chrome".into();
    assert_eq!(ui.remote_hidden_now(), None);
    let until = super::super::now_unix() as i64 + 60;
    ui.house
        .borrow_mut()
        .confirm(42, "Turn it off?".into(), vec![], until, true, ui.now());
    ui.render_house();
    assert!(ui.screen.ask().get_ask_needs_pin());
    assert_eq!(ui.remote_hidden_now(), Some("confirm"));
    ui.house.borrow_mut().clear_question();
    ui.render_house();
    assert_eq!(ui.remote_hidden_now(), None);
    open(&ui, "settings");
    assert_eq!(ui.screen.app().get_dialog(), "pin");
    assert_eq!(ui.remote_hidden_now(), Some("confirm"));
    done(&dir);
}

/// A question about the whole house names a few of its devices: the pad fits the screen.
#[test]
fn a_question_about_many_devices_fits() {
    let (ui, dir, _rx) = locked("lock-many");
    let names: Vec<String> = (1..=40).map(|n| format!("Light number {n}")).collect();
    let until = super::super::now_unix() as i64 + 60;
    ui.house
        .borrow_mut()
        .confirm(42, "Turn them off?".into(), names, until, true, ui.now());
    ui.render_house();
    assert_eq!(
        ui.screen.ask().get_ask_names(),
        "Light number 1, Light number 2 and 38 more"
    );
    done(&dir);
}

/// The setup's check: no turning on before it has answered, with something missing, or when
/// nobody can tell; what is missing is said, with "Repair", which makes it so.
#[test]
fn it_turns_on_only_with_the_voice_sealed() {
    let (ui, dir, _rx) = headless_ui_rx("lock-seal");
    ui.end_loading();
    let w = &ui.screen;
    let l = locale::load(&locale::repo_locales(), "en").unwrap();
    let here = json!({"ok": true, "area_id": "kids_room", "room": "Kids room"});
    let refused = || {
        assert!(!w.pin().get_room_lock_can_turn_on());
        w.pin().invoke_room_lock_action("on".into());
        assert_eq!(w.pin().get_room_lock_view(), "off");
    };
    // No setup here (Home Assistant's address is not known): nobody can tell.
    open(&ui, PAGE);
    ui.room_lock_reply("room_lock.here", Some(&here));
    refused();
    assert_eq!(
        w.pin().get_room_lock_trouble(),
        l.text(Gap::Unchecked.key())
    );
    open(&ui, "settings");

    let cmds = with_setup(&ui);
    open(&ui, PAGE);
    ui.room_lock_reply("room_lock.here", Some(&here));
    // Asked, not answered yet: no "Repair" either.
    refused();
    assert_ne!(w.pin().get_room_lock_trouble(), "");
    assert!(!w.pin().get_room_lock_trouble_bad() && !w.pin().get_room_lock_can_repair());
    // Home Assistant's own tools next to the brain's: said in words, the first thing first.
    answered(&ui, &cmds, false, &[Gap::OtherTools, Gap::Satellite]);
    refused();
    assert_eq!(
        w.pin().get_room_lock_trouble(),
        l.text("seal_other_tools").replace("{name}", "Alfred")
    );
    assert!(w.pin().get_room_lock_trouble_bad() && w.pin().get_room_lock_can_repair());
    // "Repair" is the one that leaves the brain's tools alone, not the setup's usual one. It
    // may not be enough (no AI in Home Assistant): no turning on.
    w.pin().invoke_room_lock_action("repair".into());
    assert!(!w.pin().get_room_lock_can_repair(), "one at a time");
    answered(&ui, &cmds, true, &[Gap::NoAi]);
    refused();
    w.pin().invoke_room_lock_action("repair".into());
    answered(&ui, &cmds, true, &[]);
    assert_eq!(w.pin().get_room_lock_trouble(), "");
    assert!(w.pin().get_room_lock_can_turn_on());
    // The setup's thread gone without a word: not sealed.
    drop(cmds);
    w.pin().invoke_room_lock_action("check".into());
    ui.room_lock_reply("room_lock.here", Some(&here));
    ui.tick_room_lock(Instant::now(), false);
    refused();
    assert!(w.pin().get_room_lock_can_repair());
    done(&dir);
}

/// On already and something changed in Home Assistant: the page says what keeps the voice
/// off, and its "Repair" asks for the same repair.
#[test]
fn on_and_no_longer_sealed_the_page_says_why() {
    let (ui, dir, _rx) = locked("lock-unsealed");
    let w = &ui.screen;
    let cmds = with_setup(&ui);
    open(&ui, PAGE);
    assert_eq!(cmds.try_iter().count(), 0, "nothing before the PIN");
    type_pin(&ui, "2580");
    assert_eq!(w.pin().get_room_lock_view(), "on");
    answered(&ui, &cmds, false, &[Gap::LocalCommands]);
    let l = locale::load(&locale::repo_locales(), "en").unwrap();
    let why = l.text("seal_local_commands").replace("{name}", "Alfred");
    assert_eq!(w.pin().get_room_lock_trouble(), why);
    assert!(w.pin().get_room_lock_trouble_bad() && w.pin().get_room_lock_can_repair());
    w.pin().invoke_room_lock_action("repair".into());
    answered(&ui, &cmds, true, &[]);
    assert_ne!(w.pin().get_room_lock_trouble(), why);
    assert!(!w.pin().get_room_lock_can_repair());
    done(&dir);
}

/// The screen and the brain itself on their socket: turned on from the page, a command on
/// another room asks for the PIN on the pad and goes with it, turned off everything goes.
#[test]
fn with_the_brain_from_the_page_to_the_pin() {
    let rooms = house::Fake {
        exposed: house::exposed(&[
            ("light.living", "Living room light", ""),
            ("cover.living", "Living room blind", "shutter"),
        ]),
        areas: vec![
            ("light.living", "Living room"),
            ("cover.living", "Living room"),
            ("assist_satellite.kids", "Kids room"),
        ],
        states: vec![("assist_satellite.kids", "Alfred Kids")],
        ..house::Fake::default()
    };
    let (mut cfg, brain_dir) = house::setup("screen", &house::fake_ha(rooms.clone()));
    cfg.jobs.satellite_entity = "assist_satellite.kids".into();
    let b = std::sync::Arc::new(brain::agent::Brain::new(cfg).unwrap());
    // The socket is there before the screen looks for it.
    let (ui, dir, rx) = headless_ui_with("lock-brain", true, |dir| {
        let hub = std::sync::Arc::new(brain::control::Hub::default());
        b.set_hub(hub.clone());
        let sock = dir.join("brain.sock").display().to_string();
        brain::control::start(b.clone(), hub, &sock).unwrap();
    });
    ui.end_loading();
    let w = &ui.screen;
    let until = |what: &str, done: &dyn Fn() -> bool| {
        for _ in 0..1000 {
            b.poll_questions();
            ui.poll_brain();
            ui.tick_room_lock(Instant::now(), false);
            if done() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("never: {what}");
    };
    let moved = || {
        let mut all = house::services(&rooms);
        all.retain(|s| !s.starts_with("scene.create"));
        all
    };

    let cmds = with_setup(&ui);
    open(&ui, PAGE);
    answered(&ui, &cmds, false, &[]);
    until("its room", &|| w.pin().get_room_lock_name() == "Kids room");
    assert!(w.pin().get_room_lock_can_turn_on());
    w.pin().invoke_room_lock_action("on".into());
    type_pin(&ui, "2580");
    type_pin(&ui, "2580");
    assert_eq!(w.pin().get_room_lock_view(), "on");
    until("the brain held to it", &|| {
        b.room_lock().as_deref() == Some("kids_room")
    });
    // The voice goes out from here on.
    until("the body told so", &|| ui.presence.borrow().held());

    sent(&rx);
    let close = json!({"entity_id": "cover.living", "service": "close_cover"});
    b.mcp_call("home_control", &close);
    let mut asked = Vec::new();
    for _ in 0..1000 {
        ui.poll_brain();
        asked.extend(sent(&rx).into_iter().filter_map(|e| match e {
            UiEvent::PinQuestion(id, _) => Some(id),
            UiEvent::Question(..) => panic!("without the PIN"),
            _ => None,
        }));
        if !asked.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let [id] = asked[..] else {
        panic!("one question: {asked:?}")
    };
    let answers = || {
        let mut v = sent(&rx);
        v.retain(|e| matches!(e, UiEvent::PinAnswer(_) | UiEvent::QuestionAnswer { .. }));
        v
    };
    type_pin(&ui, "0000");
    assert_eq!(answers(), []);
    type_pin(&ui, "2580");
    assert_eq!(answers(), [UiEvent::PinAnswer(id)]);
    assert_eq!(moved(), Vec::<String>::new());
    // As the core sends it on.
    let yes = brain_link::confirm_answer(id, true, Via::Pin);
    ui.brain.as_ref().unwrap().send(yes);
    until("the blind", &|| !moved().is_empty());
    assert_eq!(moved(), ["cover.close_cover cover.living"]);
    until("the question over", &|| ui.asking.get().is_none());

    open(&ui, PAGE);
    if w.app().get_dialog() == "pin" {
        type_pin(&ui, "2580");
    }
    w.pin().invoke_room_lock_action("off".into());
    type_pin(&ui, "2580");
    until("the brain free", &|| b.room_lock().is_none());
    b.mcp_call(
        "home_control",
        &json!({"entity_id": "light.living", "service": "turn_off"}),
    );
    assert_eq!(moved().last().unwrap(), "light.turn_off light.living");
    done(&dir);
    done(&brain_dir);
}

/// The brain hears of the room at every connection and at every change, once, and again (at
/// the next minute) until it takes it.
#[test]
fn the_brain_is_told_until_it_takes_it() {
    let kids = || Some(Some("kids_room".to_string()));
    let ok = json!({"ok": true});
    let old = json!({"ok": false, "error": "unknown command room_lock.set"});
    let mut t = Told::default();
    // Not there: nothing is asked of it, minute after minute.
    assert_eq!(t.next(Some(None)), None);
    t.connected(false);
    assert_eq!(t.next(kids()), None);

    t.connected(true);
    assert_eq!(t.next(kids()), kids());
    assert_eq!(t.next(kids()), None, "on its way");
    assert_eq!(t.known, None);
    assert!(!t.answered(Some(&ok)));
    assert_eq!(t.known, kids());
    assert_eq!(t.next(kids()), None, "taken");

    // Turned off: one answer that does not come, said once, then asked again.
    assert_eq!(t.next(Some(None)), Some(None));
    assert!(t.answered(None));
    assert_eq!(t.known, None);
    assert_eq!(t.next(Some(None)), Some(None));
    assert!(!t.answered(None), "said already");
    assert_eq!(t.next(Some(None)), Some(None));
    assert!(!t.answered(Some(&old)), "an old brain holds nothing");
    assert_eq!(t.known, Some(None));
    // Which is not enough to hold it to a room.
    assert_eq!(t.next(kids()), kids());
    assert!(t.answered(Some(&old)));
    assert_eq!(t.known, None);

    // Another connection: told again, also with an answer of the one before still to come.
    assert_eq!(t.next(kids()), kids());
    t.connected(false);
    assert_eq!(t.next(kids()), None);
    t.connected(true);
    assert_eq!(t.next(kids()), kids());
    assert!(t.answered(None));
    assert_eq!(t.next(kids()), None, "the second is on its way");
    assert!(!t.answered(Some(&ok)));
    assert_eq!(t.known, kids());
    t.connected(true);
    assert_eq!(t.next(kids()), kids());
    assert!(!t.answered(Some(&ok)));

    // Two changes in a row: the answers are theirs, in order.
    assert_eq!(t.next(Some(None)), Some(None));
    assert_eq!(t.next(kids()), kids());
    t.answered(Some(&ok));
    assert_eq!(t.known, Some(None));
    t.answered(Some(&ok));
    assert_eq!(t.known, kids());
    // A file nobody can read: it keeps the room it knows.
    assert_eq!(t.next(None), None);

    // Turned off, and the brain cannot save it: it still holds the room, and is told again.
    let full = json!({"ok": false, "error": "the room lock was not saved: disk full"});
    assert_eq!(t.next(Some(None)), Some(None));
    assert!(t.answered(Some(&full)));
    assert_eq!(t.known, None);
    assert_eq!(t.next(Some(None)), Some(None));
    assert!(!t.answered(Some(&ok)));
    assert_eq!(t.known, Some(None));
}

/// The core sends no speech until the brain has said, on this connection, that it holds the
/// device to its room ([`crate::ha::presence::Presence::held`]).
#[test]
fn the_voice_waits_for_a_brain_that_holds_the_room() {
    let (ui, dir, _rx) = locked("lock-held");
    let held = || ui.presence.borrow().held();
    let set = |answer: Option<&Value>| ui.room_lock_reply("room_lock.set", answer);
    let ok = json!({"ok": true});
    let old = json!({"ok": false, "error": "unknown command \"room_lock.set\""});
    let minute = || ui.tick_room_lock(Instant::now(), true);
    assert!(!held());
    ui.room_lock_brain(true);
    assert!(!held(), "told, not answered");
    for refused in [None, Some(&old)] {
        set(refused);
        assert!(!held(), "{refused:?}");
        minute();
    }
    set(Some(&ok));
    assert!(held());
    // The brain gone, or another one there: not known until it answers.
    ui.room_lock_brain(false);
    assert!(!held());
    ui.room_lock_brain(true);
    assert!(!held());
    set(Some(&ok));
    assert!(held());
    // Another room of the same connection: neither until it is taken.
    ui.room_lock
        .borrow_mut()
        .lock
        .enable("attic", "Attic", "2580", &mut system_random)
        .unwrap();
    minute();
    assert!(!held());
    set(Some(&ok));
    assert!(held());
    // A file nobody can read says no room: the brain may hold one or none.
    std::fs::write(dir.join(FILE), "?").unwrap();
    minute();
    assert!(ui.room_locked() && !held());
    ui.room_lock_brain(true);
    assert!(!held());
    // Off: nothing to hold it to.
    std::fs::remove_file(dir.join(FILE)).unwrap();
    minute();
    set(Some(&ok));
    assert!(!ui.room_locked() && !held());
    done(&dir);
}

/// The mode turned off and the brain still held to the room (it cannot save it): the page
/// says so, and the brain is told again every minute.
#[test]
fn off_and_the_brain_not_yet_the_page_says_so() {
    let (ui, dir, _rx) = locked("lock-off-not-told");
    let w = &ui.screen;
    let cmds = with_setup(&ui);
    let ok = json!({"ok": true});
    let full = json!({"ok": false, "error": "the room lock was not saved: disk full"});
    let here = json!({"ok": true, "area_id": "kids_room", "room": "Kids room"});
    ui.room_lock_brain(true);
    ui.room_lock_reply("room_lock.set", Some(&ok));
    open(&ui, PAGE);
    type_pin(&ui, "2580");
    answered(&ui, &cmds, false, &[]);
    assert_eq!(w.pin().get_room_lock_trouble(), "");
    w.pin().invoke_room_lock_action("off".into());
    type_pin(&ui, "2580");
    ui.room_lock_reply("room_lock.here", Some(&here));
    assert_eq!(w.pin().get_room_lock_view(), "off");
    assert_eq!(w.pin().get_room_lock_trouble(), "", "on its way");
    ui.room_lock_reply("room_lock.set", Some(&full));
    assert_ne!(w.pin().get_room_lock_trouble(), "");
    ui.tick_room_lock(Instant::now(), true);
    ui.room_lock_reply("room_lock.set", Some(&ok));
    assert_eq!(w.pin().get_room_lock_trouble(), "");
    done(&dir);
}

/// The same from the screen: the connection, the minutes, a change of the mode.
#[test]
fn the_brain_is_told_from_the_screen() {
    let (ui, dir, _rx) = locked("lock-tell");
    let sent = || ui.room_lock.borrow().told.sent.clone();
    let ok = json!({"ok": true});
    ui.tick_room_lock(Instant::now(), true);
    assert!(sent().is_empty(), "no brain, no request");
    ui.room_lock_brain(true);
    assert_eq!(sent(), [Some("kids_room".to_string())]);
    ui.room_lock_reply("room_lock.set", None);
    ui.tick_room_lock(Instant::now(), false);
    assert!(sent().is_empty(), "not every second");
    ui.tick_room_lock(Instant::now(), true);
    assert_eq!(sent().len(), 1);
    ui.room_lock_reply("room_lock.set", Some(&ok));
    ui.tick_room_lock(Instant::now(), true);
    assert!(sent().is_empty(), "taken");
    // The file removed from a terminal: off for the brain too.
    std::fs::remove_file(dir.join(FILE)).unwrap();
    ui.tick_room_lock(Instant::now(), true);
    assert_eq!(sent(), [None]);
    done(&dir);
}

/// Never of a file nobody can read.
#[test]
fn what_the_brain_is_told() {
    let mut l = LockUi::new(None);
    assert_eq!(l.wanted_room(), Some(None));
    l.lock
        .enable("kids_room", "Kids room", "2580", &mut system_random)
        .unwrap();
    assert_eq!(l.wanted_room(), Some(Some("kids_room".into())));
    let dir = std::env::temp_dir().join(format!("hc-lock-told-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(FILE), "?").unwrap();
    assert_eq!(LockUi::new(Some(&dir)).wanted_room(), None);
    done(&dir);
}

/// A finger on the screen, 1280 x 800, at (x, y). Over Home Assistant's view it is the page's
/// unless [`Ui::house_overlay`] says otherwise, as on the device.
pub(in crate::ui::screen) fn tap(ui: &Screen, x: f32, y: f32) {
    use slint::ComponentHandle;
    use slint::platform::{PointerEventButton, WindowEvent};
    let w = ui.screen.window();
    let size = slint::LogicalSize::new(1280.0, 800.0);
    w.dispatch_event(WindowEvent::Resized { size });
    if visible() && !ui.house_overlay(x, y) {
        return;
    }
    let button = PointerEventButton::Left;
    let position = slint::LogicalPosition::new(x, y);
    w.dispatch_event(WindowEvent::PointerPressed { position, button });
    w.dispatch_event(WindowEvent::PointerReleased { position, button });
    for _ in 0..3 {
        slint::platform::update_timers_and_animations();
    }
}

/// Touches down the column at `x`, from `y`, until the dialog on screen changes: a button
/// found where it is drawn. False: no touch reached one.
pub(in crate::ui::screen) fn tap_down(ui: &Screen, x: f32, mut y: f32) -> bool {
    let before = ui.screen.app().get_dialog();
    while y < 790.0 && ui.screen.app().get_dialog() == before {
        tap(ui, x, y);
        y += 20.0;
    }
    ui.screen.app().get_dialog() != before
}

/// 2, 5, 8, 0 with a finger: the middle column of the pad drawn around `cx`, its keys found
/// by the dots. How many took their touch.
pub(in crate::ui::screen) fn pin_by_touch(ui: &Screen, cx: f32) -> usize {
    let w = &ui.screen;
    let dialog = w.app().get_dialog();
    let (mut found, mut y) = (0, 200.0);
    while y < 780.0 && found < 4 {
        let before = w.pin().get_pin_dots();
        tap(ui, cx, y);
        if w.pin().get_pin_dots() != before || w.app().get_dialog() != dialog {
            found += 1;
            // Past this key (84 high): one touch each.
            y += 90.0;
        } else {
            y += 10.0;
        }
    }
    found
}

/// The board opened, and slid to its place (400 ms).
pub(in crate::ui::screen) fn open_board(ui: &Screen) {
    open(ui, "board");
    slint::platform::update_timers_and_animations();
    std::thread::sleep(Duration::from_millis(450));
    slint::platform::update_timers_and_animations();
}

/// A finger on the keys, as drawn: on the pad over the settings.
#[test]
fn the_pad_by_touch() {
    let (ui, dir, _rx) = locked("lock-touch");
    let w = &ui.screen;
    // A tile of More as a finger opens it: the layout's own page change, with its handlers.
    open(&ui, "altro");
    tap(&ui, 1036.0, 450.0);
    assert_eq!(
        (
            w.app().get_page(),
            w.app().get_desk_page(),
            w.app().get_dialog()
        ),
        ("altro".into(), "altro".into(), "pin".into())
    );
    assert_eq!(pin_by_touch(&ui, 828.0), 4);
    assert_eq!(w.app().get_page(), "settings");
    done(&dir);
}

/// The empty board's "Open Access from the browser": the pad is over the board, not under it.
#[test]
fn the_pad_by_touch_from_the_empty_board() {
    let (ui, dir, _rx) = locked("lock-touch-board");
    let w = &ui.screen;
    open_board(&ui);
    assert_eq!(w.app().get_dialog(), "board-intro");
    assert!(tap_down(&ui, 860.0, 400.0));
    assert_eq!(
        (w.app().get_page(), w.app().get_dialog()),
        ("board".into(), "pin".into())
    );
    assert_eq!(pin_by_touch(&ui, 640.0), 4);
    assert_eq!(
        (w.app().get_page(), w.app().get_dialog()),
        ("panel".into(), "".into())
    );
    done(&dir);
}

/// A view asked by voice while the board is on screen.
#[test]
fn the_pad_by_touch_for_a_view_over_the_board() {
    let (ui, dir, _rx) = locked("lock-touch-view");
    ui.show_demo_board(1);
    open_board(&ui);
    ui.view_by_voice(View::Path("/lovelace/0".into()));
    ui.view.set(Phase::Home);
    ui.tick_room_lock(Instant::now(), false);
    assert_eq!(ui.screen.app().get_dialog(), "pin");
    assert_eq!(pin_by_touch(&ui, 640.0), 4);
    assert_eq!(ui.screen.app().get_dialog(), "");
    assert!(ui.view_allowed());
    done(&dir);
}

/// Someone rings from another room while the pad is open: their window is over it.
#[test]
fn a_call_is_answered_over_the_pad() {
    use crate::intercom::{Shown, View};
    let (ui, dir, rx) = locked("lock-touch-call");
    open(&ui, "settings");
    assert_eq!(ui.screen.app().get_dialog(), "pin");
    ui.show_intercom(Some(&View {
        shown: Shown::Incoming,
        name: "Kitchen".into(),
        what: String::new(),
    }));
    sent(&rx);
    for y in (400..700).step_by(20) {
        tap(&ui, 980.0, y as f32);
    }
    let calls = sent(&rx);
    assert!(
        calls.iter().any(|e| matches!(e, UiEvent::Intercom(_))),
        "{calls:?}"
    );
    done(&dir);
}
