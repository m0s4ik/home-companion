// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

mod alarm;
mod board;
mod conversation;
mod ha_setup;
mod home;
mod house_camera;
mod intercom;
mod lamp;
mod layout;
mod panel;
mod player;
mod radio;
mod recipe;
mod settings;
mod sounds;
mod widget;

use super::brain_ui::memory_answer;
use super::brain_ui::{memories_count, memories_tile, memory_lines};
use super::control_ui::usage_view;
use super::figure::home_look_of;
use super::figure::{CORD_CLIPS, HomeMoment, home_state_of};
use super::ha_ui::ha_picks;
use super::home_ui::city_as_weather;
use super::setup_ui::cannot_link;
use crate::ui::bridge::state::by_name::States;

#[test]
fn u1_the_memories_page_reads_the_brain() {
    let a = serde_json::json!({"ok": true, "shown": 1, "profile": "", "notes": "", "facts": [
        {"id": 1, "text": "Il gatto si chiama Neve", "updated": 10, "status": "active"},
        {"id": 2, "text": "La caldaia è in cantina", "updated": 20, "status": "active"},
        {"id": 3, "text": "La vicina si chiama Greta", "updated": 30, "status": "candidate"}
    ]});
    let (facts, confirm, over) = memory_lines(&a, |t| t.to_string());
    assert_eq!(
        facts.iter().map(|f| (f.id, f.dim)).collect::<Vec<_>>(),
        vec![(1, false), (2, true)]
    );
    assert_eq!(confirm.len(), 1);
    assert_eq!((confirm[0].id, confirm[0].date.as_str()), (3, "30"));
    assert_eq!(over, 1);
    // An older brain (no shown, no status): every fact known, none dimmed.
    let old = serde_json::json!({"facts": [{"id": 1, "text": "x", "updated": 1}]});
    let (facts, confirm, over) = memory_lines(&old, |t| t.to_string());
    assert_eq!(
        (facts.len(), confirm.len(), over, facts[0].dim),
        (1, 0, 0, false)
    );
    // Right confirms, Wrong rejects.
    assert_eq!(memory_answer(3, true)["cmd"], "memory.confirm");
    assert_eq!(memory_answer(3, false)["cmd"], "memory.delete");
    assert_eq!(memory_answer(3, false)["id"], 3);
}

use super::*;

use crate::ha::discover::{Found, Outcome};

pub(in crate::ui) fn headless_ui(name: &str) -> (Rc<Ui<crate::ui::sw::CompanionWindow>>, PathBuf) {
    let (ui, dir, _rx) = headless_ui_rx(name);
    (ui, dir)
}

/// [`headless_ui`] with what it sends to the core.
pub(super) fn headless_ui_rx(
    name: &str,
) -> (
    Rc<Ui<crate::ui::sw::CompanionWindow>>,
    PathBuf,
    std::sync::mpsc::Receiver<CoreEvent>,
) {
    headless_ui_with(name, true, |_| {})
}

/// The same with the radio on or off, `before` given the state directory first (settings
/// written before the screen starts).
pub(super) fn headless_ui_with(
    name: &str,
    radio: bool,
    before: impl FnOnce(&Path),
) -> (
    Rc<Ui<crate::ui::sw::CompanionWindow>>,
    PathBuf,
    std::sync::mpsc::Receiver<CoreEvent>,
) {
    let alfred = character::load(&character::repo_characters().join("alfred")).unwrap();
    headless_ui_of(name, alfred, false, radio, None, before)
}

/// The picture `--state` makes ([`Demo::parse`]).
pub(super) fn headless_demo(state: &str) -> (Rc<Ui<crate::ui::sw::CompanionWindow>>, PathBuf) {
    let alfred = character::load(&character::repo_characters().join("alfred")).unwrap();
    let demo = Demo::parse(state);
    assert!(demo.is_some(), "{state}");
    let (ui, dir, _rx) =
        headless_ui_of(&format!("demo-{state}"), alfred, false, true, demo, |_| {});
    (ui, dir)
}

/// The picture `--state` makes on a small panel (960x480 as the first Echo Show 5), and what it is drawn
/// on. Its touches: [`layout::Small::tap`].
pub(super) fn headless_small(state: &str) -> layout::Small {
    layout::Small::demo(state, "auto")
}

/// The same with any character, its animations on or off, or a picture.
fn headless_ui_of(
    name: &str,
    character: Character,
    animations: bool,
    radio: bool,
    demo: Option<Demo>,
    before: impl FnOnce(&Path),
) -> (
    Rc<Ui<crate::ui::sw::CompanionWindow>>,
    PathBuf,
    std::sync::mpsc::Receiver<CoreEvent>,
) {
    let prepared =
        crate::ui::renderer::prepare_fb(crate::ui::renderer::Kind::Headless, Path::new(""), 0)
            .unwrap();
    headless_ui_on(
        prepared.screen,
        name,
        character,
        animations,
        radio,
        demo,
        before,
    )
}

/// The same in a window made already.
fn headless_ui_on(
    screen: crate::ui::sw::CompanionWindow,
    name: &str,
    character: Character,
    animations: bool,
    radio: bool,
    demo: Option<Demo>,
    before: impl FnOnce(&Path),
) -> (
    Rc<Ui<crate::ui::sw::CompanionWindow>>,
    PathBuf,
    std::sync::mpsc::Receiver<CoreEvent>,
) {
    let dir = std::env::temp_dir().join(format!("home-companion-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    before(&dir);
    // Asked by `before`: the updates' page as on a device, with no check of its own.
    let update = crate::update::dir(&dir)
        .exists()
        .then(|| crate::update::UpdateCfg {
            check: false,
            ..Default::default()
        });
    let character = Rc::new(character);
    let (tx, rx) = std::sync::mpsc::channel();
    let opts = UiOptions {
        locales: locale::repo_locales(),
        language: "en".into(),
        sample_weather: false,
        demo,
        screen: ScreenOptions {
            animations,
            ..Default::default()
        },
        state_dir: Some(dir.clone()),
        ha_linked: false,
        ha_host: None,
        setup_at_start: false,
        can_suspend: true,
        first_start: crate::settings::FirstStart {
            language: false,
            home_assistant: false,
            pick: true,
        },
        link: None,
        update,
        panel: None,
        radio,
        sounds: true,
        music_assistant: false,
        brain: dir.join("brain.sock"),
    };
    (Ui::new(screen, character, opts, tx).unwrap(), dir, rx)
}

fn tap_on(w: &crate::ui::sw::CompanionWindow, x: f32, y: f32) {
    use slint::LogicalPosition;
    use slint::platform::{PointerEventButton, WindowEvent};
    let position = LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    w.window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    w.window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
    slint::platform::update_timers_and_animations();
}

/// The settings model on a real (headless) screen: every item set through it (as the browser
/// panel does) changes what the screen shows or does, and the file.
#[test]
fn settings_model_applies_on_the_screen() {
    let (ui, dir) = headless_ui("model");
    let set = |k: &str, v: serde_json::Value| model::set(&*ui, k, &v).unwrap();
    set("home_compact", json!(true));
    assert!(ui.home_compact.get());
    assert!(ui.screen.home().get_home_compact());
    set("home_bare", json!(true));
    assert!(ui.home_bare.get());
    set("night_start", json!(21));
    set("night_on", json!(false));
    assert_eq!(ui.desk.borrow().night, (false, 21, 7));
    set("widgets", json!(["weather"]));
    assert_eq!(*ui.widget_on.borrow(), [WidgetKind::Weather]);
    set("widgets_every", json!("0"));
    assert_eq!(ui.widget_every.get(), None);
    set("keep_conversations", json!(false));
    assert!(!ui.history.borrow().keeps());
    set("wake_sensitivity", json!("less"));
    assert_eq!(ui.screen.get_wake_step(), -1);
    set("listen_sound", json!("never"));
    assert_eq!(ui.screen.get_listen_step(), 2);
    assert_eq!(model::get(&*ui, "listen_sound"), Some(json!("never")));
    set("conversation_mode", json!(true));
    assert!(ui.screen.get_conversation_mode());
    assert_eq!(model::get(&*ui, "conversation_mode"), Some(json!(true)));
    set("conversation_max", json!(5));
    assert_eq!(ui.screen.get_conversation_max(), 5);
    set("volume", json!(55));
    assert_eq!(ui.volume.get(), 55);
    assert_eq!(model::get(&*ui, "volume"), Some(json!(55)));
    set("language", json!("it"));
    assert_eq!(ui.locale.borrow().code, "it");
    assert_eq!(model::get(&*ui, "language"), Some(json!("it")));
    ui.choice.borrow_mut().known.todo =
        vec![("todo.a".into(), "A".into()), ("todo.b".into(), "B".into())];
    set("lists", json!(["todo.b"]));
    assert_eq!(ui.choice.borrow().lists, ["todo.b"]);
    // Written a second later, all at once.
    assert!(!Settings::in_dir(&dir).home_compact());
    ui.flush_settings();
    let saved = Settings::in_dir(&dir);
    assert!(saved.home_compact());
    assert!(saved.home_bare());
    assert_eq!(saved.night(), (false, 21, 7));
    assert!(saved.conversation_mode());
    assert_eq!(saved.conversation_max(), 5);
    assert_eq!(saved.widgets(), (vec![WidgetKind::Weather.into()], 0));
    assert_eq!(saved.lists(), ["todo.b"]);
    assert_eq!(saved.language().as_deref(), Some("it"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(test)]
mod wifi_tests {
    #[test]
    fn wifi_bars_from_iw_link() {
        use super::parse_wifi_level as p;
        assert_eq!(p("Not connected."), 0);
        assert_eq!(
            p("Connected to x (on wlan0)\n\tSSID: Casa\n\tsignal: -26 dBm\n"),
            4
        );
        assert_eq!(p("\tsignal: -61 dBm"), 3);
        assert_eq!(p("\tsignal: -70 dBm"), 2);
        assert_eq!(p("\tsignal: -82 dBm"), 1);
    }

    #[test]
    fn wifi_name_from_iw_link() {
        use super::super::setup_ui::parse_ssid as p;
        assert_eq!(p("Not connected."), None);
        assert_eq!(p(""), None);
        let link = "Connected to x (on wlan0)\n\tSSID: My network: 5 GHz\n\tfreq: 5180\n\tsignal: -61 dBm\n";
        assert_eq!(p(link).as_deref(), Some("My network: 5 GHz"));
        // a hidden network has no name to show
        assert_eq!(p("Connected to x (on wlan0)\n\tSSID: \n"), None);
    }
}

#[test]
fn the_use_says_whether_it_is_an_estimate() {
    use crate::usage::{Precise, Source, VIEW_DAYS, View};
    let it = locale::load(&locale::repo_locales(), "it").unwrap();
    let text = |k: &str| super::word(&it, k, "Alfred");
    let mut days: Vec<(u32, f64)> = (1..=VIEW_DAYS as u32).map(|d| (d, 0.0)).collect();
    days[10].1 = 0.2;
    days[VIEW_DAYS - 1].1 = 0.05;
    let est = View {
        today_cost: 0.05,
        month_cost: 1.25,
        days: days.clone(),
        source: Source::Estimate,
        ..Default::default()
    };
    let u = usage_view(&est, text);
    assert_eq!(u.line, "oggi ~0,05 $ (stima)");
    assert_eq!(u.today_label, "Oggi · stima");
    assert_eq!(u.today, "~0,05 $");
    assert_eq!(u.month, "Questo mese ~1,2 $");
    assert_eq!(u.max, "~0,20 $");
    assert!(
        u.note.contains("github.com/m0s4ik/ha-openai-usage"),
        "{}",
        u.note
    );
    assert!(u.note.contains("Alfred") && !u.precise);
    assert_eq!(u.detail, "", "no questions today");
    // Labels: today and every week before it.
    let labelled: Vec<usize> = (0..VIEW_DAYS)
        .filter(|&i| !u.bars[i].0.is_empty())
        .collect();
    assert_eq!(labelled, [1, 8, 15, 22, 29]);
    assert_eq!(u.bars[10].1, 1.0);
    let p = Precise {
        today_cost: 0.0181,
        month_cost: 1.234,
        requests: Some(7),
        tokens: Some(21_500),
        days,
    };
    let u = usage_view(&View::choose(&est, Some(&p)), text);
    assert_eq!(u.line, "oggi 0,018 $");
    assert_eq!(u.today_label, "Oggi");
    assert_eq!(u.month, "Questo mese 1,23 $");
    assert_eq!(u.detail, "7 richieste · 21500 token");
    assert!(u.note.starts_with("Numeri precisi") && u.precise);
    let en = locale::load(&locale::repo_locales(), "en").unwrap();
    let u = usage_view(&est, |k: &str| super::word(&en, k, "Alfred"));
    assert_eq!(u.line, "today ~0.05 $ (estimate)");
    assert_eq!(u.today_label, "Today · estimated");
}
