// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The home: its cards, the character's poses, the notices of the body.

use super::*;
use crate::ha::events::CardEvent;

#[test]
fn a_city_s_days_in_its_own_time() {
    assert_eq!(crate::logger::civil_from_days(0), (1970, 1, 1));
    assert_eq!(crate::logger::civil_from_days(20395), (2025, 11, 3));
    assert_eq!(crate::logger::civil_from_days(-1), (1969, 12, 31));
    let (_, cities) = demo_cities();
    // Tokyo, nine hours ahead: at 14:25 UTC it is already the next day there.
    let (w, today) = city_as_weather(&cities[1], DEMO_NOW as i64);
    assert_eq!(today, "2026-11-03");
    assert_eq!(w.unit, "°C");
    let late = DEMO_NOW as i64 + 10 * 3600;
    assert_eq!(city_as_weather(&cities[1], late).1, "2026-11-04");
    assert!(w.today.is_some() && w.next_days.len() == 4);
}

#[test]
fn the_home_pose_of_the_moment() {
    let m = HomeMoment::default();
    assert_eq!(home_state_of(m), State::Idle);
    assert_eq!(home_state_of(HomeMoment { nod: true, ..m }), State::Nod);
    assert_eq!(
        home_state_of(HomeMoment {
            satisfied: true,
            nod: true,
            ..m
        }),
        State::Satisfied
    );
    assert_eq!(
        home_state_of(HomeMoment {
            working: true,
            satisfied: true,
            ..m
        }),
        State::Working
    );
    assert_eq!(
        home_state_of(HomeMoment {
            linking: true,
            working: true,
            ..m
        }),
        State::Link
    );
}

#[test]
fn a_card_asks_for_a_downloaded_pose_then_one_of_the_character() {
    let alfred = |s: State| s != State::TimerFinished;
    // Downloaded first, even with a state's name.
    assert_eq!(
        card_look_of("laundry", true, alfred),
        Some(Look::Downloaded("laundry".into()))
    );
    assert_eq!(
        card_look_of("working", true, alfred),
        Some(Look::Downloaded("working".into()))
    );
    // Else the character's own pose by its state's name.
    assert_eq!(
        card_look_of("working", false, alfred),
        Some(Look::Own(State::Working))
    );
    assert_eq!(
        card_look_of("offline", false, alfred),
        Some(Look::Own(State::Offline))
    );
    // A state without a pose of its own, or no such name: the card shows alone.
    assert_eq!(card_look_of("timer_finished", false, alfred), None);
    assert_eq!(card_look_of("laundry", false, alfred), None);
    // Nor is the microphone off a pose any more: it is the lamp.
    assert_eq!(card_look_of("muted", false, alfred), None);
}

#[test]
fn a_card_s_pose_in_place_of_the_moment_s() {
    let card = Some(Look::Own(State::Thinking));
    // On the home a card's pose over any moment's pose.
    for moment in [State::Idle, State::Satisfied, State::Working, State::Nod] {
        assert_eq!(
            home_look_of(card.clone(), false, moment),
            card.clone().unwrap()
        );
    }
    assert_eq!(
        home_look_of(None, false, State::Satisfied),
        Look::Own(State::Satisfied)
    );
    // The settings and More pages keep theirs: the moment's (idle, link, working).
    assert_eq!(
        home_look_of(card.clone(), true, State::Idle),
        Look::Own(State::Idle)
    );
    assert_eq!(
        home_look_of(Some(Look::Downloaded("bbq".into())), true, State::Working),
        Look::Own(State::Working)
    );
}

#[test]
fn a_pose_animation_table() {
    let dir = Path::new("/x/poses");
    let a = pose_animation(
            "file = \"laundry-anim.png\"\nsize = [454, 880]\nframes = [0, 80]\nfps = 16\nrect = [271.0, 44.8, 755.1, 983.5]\n",
            dir,
        )
        .unwrap();
    assert_eq!(a.name, anim::CARD_POSE);
    assert_eq!(a.file, dir.join("laundry-anim.png"));
    assert_eq!(
        (a.size, a.first, a.end, a.fps, a.pause),
        ((454, 880), 0, 80, 16.0, 0.0)
    );
    for bad in [
        "file = \"../poses/idle.png\"\nsize = [1, 1]\nframes = [0, 2]\nfps = 16\nrect = [0.0, 0.0, 1.0, 1.0]\n",
        "file = \"a.png\"\nsize = [1, 1]\nframes = [2, 2]\nfps = 16\nrect = [0.0, 0.0, 1.0, 1.0]\n",
        "file = \"a.png\"\nsize = [1, 1]\nframes = [0, 2]\nfps = 0\nrect = [0.0, 0.0, 1.0, 1.0]\n",
        "file = \"a.png\"\nsize = [1, 1]\nframes = [0, 2]\nfps = 16\nrect = [0.0, 0.0, 1.0, 1.0]\nname = \"idle\"\n",
    ] {
        assert!(pose_animation(bad, dir).is_err(), "{bad}");
    }
}

#[test]
fn memories_tile_says_what_waits() {
    let l = locale::load(&locale::repo_locales(), "it").unwrap();
    assert_eq!(memories_count(&l, 0), "0 ricordi");
    assert_eq!(memories_count(&l, 1), "1 ricordo");
    assert_eq!(memories_count(&l, 6), "6 ricordi");
    assert_eq!(memories_tile(&l, "6 ricordi", 0), "6 ricordi");
    assert_eq!(memories_tile(&l, "6 ricordi", 2), "2 da confermare");
}

/// An update: the installer says when it restarts the body, and the same notice counts down;
/// it goes if the install fails instead, or if the restart never comes.
#[test]
fn the_notice_of_an_updates_restart() {
    let (ui, dir) = headless_ui("update-restart");
    let w = &ui.screen;
    let st = |phase: &str, left| crate::update::Status {
        phase: phase.into(),
        version: "1.2.3".into(),
        left,
        at: 1000,
        ..Default::default()
    };
    ui.update_restart_check(&st("installing", 0), 1001);
    assert!(!w.update().get_restart_shown());
    ui.update_restart_check(&st("installing", 5), 1001);
    assert!(w.update().get_restart_shown());
    assert_eq!(
        w.update().get_restart_text(),
        "Version 1.2.3 is installed. Restarting to use it…"
    );
    assert_eq!(w.update().get_restart_seconds(), 4);
    assert!(ui.house_overlay(1.0, 1.0), "over Home Assistant's view too");
    let now = Instant::now();
    assert!(!ui.tick_restart(now + RESTART_IN), "not the body's restart");
    assert!(w.update().get_restart_shown());
    ui.update_restart_check(&st("rolled-back", 0), 1008);
    assert!(!w.update().get_restart_shown());
    ui.update_restart_check(&st("installing", 5), 1001);
    assert!(!ui.tick_restart(now + Duration::from_secs(60)));
    assert!(!w.update().get_restart_shown(), "it never came");
    let _ = std::fs::remove_dir_all(dir);
}

/// The home's music card shows the play glyph while the music is paused, as the music page.
#[test]
fn the_homes_music_card_follows_the_pause() {
    use slint::Model;
    let (ui, dir) = headless_ui("music-card-pause");
    for playing in [true, false, true] {
        ui.apply(UiCommand::Music(Some(crate::airplay::NowPlaying {
            title: "Azzurro".into(),
            source: "iPhone".into(),
            playing,
            ..Default::default()
        })));
        let card = ui
            .screen
            .home()
            .get_cards()
            .iter()
            .find(|c| c.kind == "music")
            .expect("the music's card");
        assert_eq!(card.paused, !playing);
        assert_eq!(ui.screen.music().get_music_paused(), !playing);
    }
    drop(ui);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The mirror's swipe home from the home button's edge exists only while mirroring: with the
/// edge on the right it was a 36 px strip at x >= 1244 on every page, which took every touch
/// there (a swipe from the right edge of any page went home).
#[test]
fn the_mirrors_edge_swipe_only_while_mirroring() {
    use crate::ui::webview::CasaScreen as _;
    use slint::LogicalPosition;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir) = headless_ui("mirror-edge");
    let w = &ui.screen;
    let button = PointerEventButton::Left;
    let drag = |from: (f32, f32), to: (f32, f32)| {
        let at = |p: (f32, f32)| LogicalPosition::new(p.0, p.1);
        w.window()
            .dispatch_event(WindowEvent::PointerMoved { position: at(from) });
        w.window().dispatch_event(WindowEvent::PointerPressed {
            position: at(from),
            button,
        });
        for i in 1..=8 {
            let f = i as f32 / 8.0;
            let p = (from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f);
            w.window()
                .dispatch_event(WindowEvent::PointerMoved { position: at(p) });
        }
        w.window().dispatch_event(WindowEvent::PointerReleased {
            position: at(to),
            button,
        });
    };
    w.casa_set_edge("right");
    for page in ["more", "settings"] {
        w.set_page(page);
        drag((1270.0, 400.0), (1000.0, 400.0));
        assert_eq!(w.get_page(), page, "a swipe from the right edge of {page}");
    }
    // The mirror's own swipe in from the home button's edge still goes home.
    w.set_mirror(true, "Phone", 1280, 800);
    w.set_page("mirror");
    drag((1270.0, 400.0), (1000.0, 400.0));
    assert_eq!(w.get_page(), "home", "the mirror's edge swipe");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The deck chair's scene has the desk column make room for it, on any page; a conversation
/// and the pages that set Home Assistant up have the usual one.
#[test]
fn the_desk_makes_room_for_the_scene_of_an_absence() {
    use slint::ComponentHandle;
    let (ui, dir) = headless_ui("wide-stage");
    let w = &ui.screen;
    let wide = || w.global::<crate::ui::sw::Grid>().get_wide_stage();
    ui.end_loading();
    ui.show(Phase::Home);
    assert!(!wide());
    ui.show(Phase::Offline);
    assert!(wide());
    ui.show(Phase::Listening);
    assert!(!wide());
    ui.show(Phase::Offline);
    w.set_page("timers");
    ui.on_page("timers");
    assert!(wide());
    w.set_page("welcome");
    ui.on_page("welcome");
    assert!(!wide());
    ui.show(Phase::Home);
    assert!(!wide());
    let _ = std::fs::remove_dir_all(dir);
}

/// The audio did not start after the reboot for it (crate::audio_down): home shows its
/// status card, one card also over an offline Home Assistant.
#[test]
fn audio_down_puts_its_card_on_the_home() {
    let dir = std::env::temp_dir().join(format!("home-companion-audiodown-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prepared =
        crate::ui::renderer::prepare_fb(crate::ui::renderer::Kind::Headless, Path::new(""), 0)
            .unwrap();
    let character = Rc::new(character::load(&character::repo_characters().join("alfred")).unwrap());
    let (tx, _events) = std::sync::mpsc::channel();
    let opts = UiOptions {
        locales: locale::repo_locales(),
        language: locale::DEFAULT.into(),
        sample_weather: false,
        demo: None,
        screen: ScreenOptions {
            animations: false,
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
        update: None,
        panel: None,
        radio: true,
        sounds: true,
        music_assistant: false,
        brain: dir.join("brain.sock"),
    };
    let ui = Ui::new(prepared.screen, character, opts, tx).unwrap();
    let status = |ui: &Ui<_>| ui.card_kinds.borrow().contains(&"status");
    // Home with Home Assistant answering: no status card.
    ui.apply(UiCommand::View(Phase::Home));
    assert!(!status(&ui));
    // What main sends when the audio does not start after the reboot for it.
    ui.apply(UiCommand::AudioDown);
    assert!(status(&ui));
    assert!(ui.audio_down.get());
    // The card stays over a Home Assistant that is not answering (one card, the audio's).
    ui.apply(UiCommand::View(Phase::Offline));
    let kinds = ui.card_kinds.borrow().clone();
    assert_eq!(kinds.iter().filter(|k| **k == "status").count(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// An alarm nobody stopped leaves its card until the OK, which Home Assistant is not told.
#[test]
fn a_missed_alarm_leaves_a_card() {
    let (ui, dir) = headless_ui("missed-alarm");
    let (hub, fired) = std::sync::mpsc::channel();
    ui.set_hub(hub, Vec::new());
    let missed = |t: &str| ui.apply(UiCommand::AlarmMissed(t.into()));
    let cards = || ui.desk.borrow().ha_cards.views("");
    missed("07:00");
    missed("07:10");
    // The day after: the same card, not one more.
    missed("07:00");
    assert_eq!(
        cards(),
        ["07:00", "07:10"].map(|t| (
            format!("The {t} alarm"),
            "It rang, but nobody stopped it.".to_string(),
            "hc-alarm"
        ))
    );
    // One whose time passed with the device off: its card, with other words.
    ui.apply(UiCommand::AlarmPassed("07:10".into()));
    assert!(cards()[1].1.starts_with("It did not ring"), "{:?}", cards());
    let i = ui
        .card_kinds
        .borrow()
        .iter()
        .position(|k| *k == "hc-alarm")
        .expect("the card on the home");
    assert!(ui.ha_card_ok(i));
    assert_eq!(cards().len(), 1);
    assert!(!fired.try_iter().any(|c| matches!(c, HubCmd::Fire { .. })));
    let _ = std::fs::remove_dir_all(dir);
}

/// The OK on one of Home Assistant's cards fires `home_companion_card_ok` with the card's id:
/// by day, with do not disturb on and with the night layout; never for a card without an id,
/// one that Home Assistant takes away, or a second tap on a card that is gone.
#[test]
fn card_ok_tells_home_assistant() {
    use crate::ha::events::HaCard;
    let dir = std::env::temp_dir().join(format!("home-companion-cardok-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prepared =
        crate::ui::renderer::prepare_fb(crate::ui::renderer::Kind::Headless, Path::new(""), 0)
            .unwrap();
    let character = Rc::new(character::load(&character::repo_characters().join("alfred")).unwrap());
    let (tx, events) = std::sync::mpsc::channel();
    let opts = UiOptions {
        locales: locale::repo_locales(),
        language: locale::DEFAULT.into(),
        sample_weather: false,
        demo: None,
        screen: ScreenOptions {
            animations: false,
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
        update: None,
        panel: None,
        radio: true,
        sounds: true,
        music_assistant: false,
        brain: dir.join("brain.sock"),
    };
    let ui = Ui::new(prepared.screen, character, opts, tx).unwrap();
    let (hub, fired) = std::sync::mpsc::channel();
    ui.set_hub(hub, Vec::new());
    let show = |id: Option<&str>| {
        HubMsg::Card(CardEvent::Show(HaCard {
            id: id.map(String::from),
            title: Some("Task".into()),
            text: "Text".into(),
            ..Default::default()
        }))
    };
    // The OK of the first card of Home Assistant on the home, whatever else is shown.
    let tap = |ui: &Ui<_>| {
        let i = ui
            .card_kinds
            .borrow()
            .iter()
            .position(|k| cards::HA_KINDS.contains(k))
            .expect("a card of Home Assistant on the home");
        ui.ha_card_ok(i)
    };
    let ids = |rx: &std::sync::mpsc::Receiver<HubCmd>| -> Vec<(String, serde_json::Value)> {
        rx.try_iter()
            .filter_map(|c| match c {
                HubCmd::Fire { event_type, data } => Some((event_type, data)),
                _ => None,
            })
            .collect()
    };
    let ok = |id: &str| {
        vec![(
            "home_companion_card_ok".to_string(),
            serde_json::json!({"id": id}),
        )]
    };

    // By day: the tap takes the card away and tells Home Assistant its id.
    ui.apply_hub(show(Some("a")));
    assert!(tap(&ui));
    assert_eq!(ids(&fired), ok("a"));
    // Taken away by Home Assistant: nothing fired.
    ui.apply_hub(show(Some("b")));
    ui.apply_hub(HubMsg::Card(CardEvent::Dismiss("b".into())));
    assert!(ids(&fired).is_empty());
    // A card without an id: the tap works, no event.
    ui.apply_hub(show(None));
    assert!(tap(&ui));
    assert!(ids(&fired).is_empty());
    // A card sounds; the same card sent again `quiet` (fresh values) does not, nor a new
    // quiet one, and it still replaces the card by its id.
    let reminders = |rx: &std::sync::mpsc::Receiver<CoreEvent>| {
        rx.try_iter()
            .filter(|e| matches!(e, CoreEvent::Ui(UiEvent::CardSound { .. })))
            .count()
    };
    let quiet = |id: &str, text: &str| {
        HubMsg::Card(CardEvent::Show(HaCard {
            id: Some(id.into()),
            text: text.into(),
            quiet: true,
            ..Default::default()
        }))
    };
    reminders(&events);
    ui.apply_hub(show(Some("kamado")));
    assert_eq!(reminders(&events), 1);
    ui.apply_hub(quiet("kamado", "T1 180 °C"));
    ui.apply_hub(quiet("kamado", "T1 182 °C"));
    ui.apply_hub(quiet("pool", "36 °C"));
    assert_eq!(reminders(&events), 0);
    let texts: Vec<String> = ui
        .desk
        .borrow()
        .ha_cards
        .views("")
        .into_iter()
        .map(|(_, text, _)| text)
        .collect();
    assert_eq!(texts, ["T1 182 °C", "36 °C"]);
    ui.apply_hub(HubMsg::Card(CardEvent::Dismiss("kamado".into())));
    ui.apply_hub(HubMsg::Card(CardEvent::Dismiss("pool".into())));
    ids(&fired);

    // Do not disturb: the tap is what counts.
    ui.set_dnd(Some(now_unix() as u64 + 3600));
    assert!(ui.dnd_on());
    ui.apply_hub(show(Some("c")));
    assert!(tap(&ui));
    assert_eq!(ids(&fired), ok("c"));
    ui.set_dnd(None);
    // The night layout (dimmed): the same. A toggle: at night (the CI ran at 23:05) it is on
    // already and one toggle would turn it off.
    if !ui.desk.borrow().night_now {
        ui.toggle_night();
    }
    assert!(ui.desk.borrow().night_now);
    ui.apply_hub(show(Some("d")));
    assert!(tap(&ui));
    assert_eq!(ids(&fired), ok("d"));
    drop(ui);
    let _ = std::fs::remove_dir_all(&dir);
}

use crate::ha::events::NotFired;

/// A home with a card of these buttons on it, Home Assistant connected.
struct Asked {
    ui: Rc<Ui<crate::ui::sw::CompanionWindow>>,
    dir: PathBuf,
    core: std::sync::mpsc::Receiver<CoreEvent>,
    fired: std::sync::mpsc::Receiver<HubCmd>,
}

impl Asked {
    fn new(name: &str) -> Asked {
        let (ui, dir, core) = headless_ui_rx(name);
        let (hub, fired) = std::sync::mpsc::channel();
        ui.set_hub(hub, Vec::new());
        ui.end_loading();
        let a = Asked {
            ui,
            dir,
            core,
            fired,
        };
        a.link(true);
        // By day, whatever the hour of the test.
        a.night(false);
        a
    }

    fn link(&self, up: bool) {
        self.ui.apply_hub(HubMsg::Link { up, last_seen: 0 });
    }

    fn night(&self, on: bool) {
        if self.ui.desk.borrow().night_now != on {
            self.ui.toggle_night();
        }
        assert_eq!(self.ui.desk.borrow().night_now, on);
    }

    fn card(&self, card: crate::ha::events::HaCard) {
        self.ui.apply_hub(HubMsg::Card(CardEvent::Show(card)));
    }

    /// The cards of the home: words, buttons, and whether it takes two places.
    fn rows(&self) -> Vec<(String, usize, bool)> {
        use slint::Model;
        let cards = self.ui.screen.home().get_cards();
        (cards.iter())
            .map(|c| (c.text.to_string(), c.buttons.row_count(), c.tall))
            .collect()
    }

    /// What was told to Home Assistant's bus about cards.
    fn told(&self) -> Vec<(String, serde_json::Value)> {
        (self.fired.try_iter())
            .filter_map(|c| match c {
                HubCmd::Fire { event_type, data } => Some((event_type, data)),
                HubCmd::FireFresh {
                    event_type,
                    data,
                    until,
                } => {
                    assert!(until <= Instant::now() + Duration::from_secs(60));
                    Some((event_type, data))
                }
                _ => None,
            })
            .collect()
    }

    fn touch(&self, card: usize, button: i32) {
        self.ui
            .screen
            .home()
            .invoke_card_action(card as i32, button);
    }

    /// The buttons touched, as Home Assistant's thread is asked: the question's number, its data.
    fn asks(&self) -> Vec<(u64, serde_json::Value)> {
        (self.fired.try_iter())
            .filter_map(|c| match c {
                HubCmd::Ask {
                    id,
                    event_type,
                    data,
                    until,
                } => {
                    assert_eq!(event_type, "home_companion_card_action");
                    assert!(until < Instant::now() + Duration::from_secs(5));
                    Some((id, data))
                }
                _ => None,
            })
            .collect()
    }

    fn answer(&self, id: u64, done: Result<(), NotFired>) {
        self.ui.apply_hub(HubMsg::Fired { id, done });
    }

    /// The button of each card that waits (-1: none).
    fn waiting(&self) -> Vec<i32> {
        use slint::Model;
        let cards = self.ui.screen.home().get_cards();
        cards.iter().map(|c| c.asked).collect()
    }

    /// The sounds asked of the core: (doorbell, urgent).
    fn sounds(&self) -> Vec<(bool, bool)> {
        (self.core.try_iter())
            .filter_map(|e| match e {
                CoreEvent::Ui(UiEvent::CardSound { doorbell, urgent }) => Some((doorbell, urgent)),
                _ => None,
            })
            .collect()
    }
}

impl Drop for Asked {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn washing() -> crate::ha::events::HaCard {
    let b = |id: &str, label: &str| crate::ha::events::CardButton {
        id: id.into(),
        label: label.into(),
    };
    crate::ha::events::HaCard {
        id: Some("washing".into()),
        text: "The washing machine is done".into(),
        buttons: vec![b("taken", "Taken out"), b("later", "In an hour")],
        ..Default::default()
    }
}

/// A touch on a button tells Home Assistant which: the card waits, its buttons dead, and goes once Home
/// Assistant has it.
#[test]
fn a_button_of_a_card_is_told_to_home_assistant() {
    let a = Asked::new("card-buttons");
    a.card(washing());
    assert_eq!(a.rows(), [("The washing machine is done".into(), 2, true)]);
    a.told();
    // Under the finger as it came: not for this card.
    a.touch(0, 1);
    assert!(a.told().is_empty());
    a.ui.cards_settled();
    a.touch(0, 1);
    let data = serde_json::json!({"id": "washing", "action": "later"});
    let asks = a.asks();
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].1, data);
    assert_eq!((a.rows().len(), a.waiting()), (1, vec![1]));
    // Another touch meanwhile is nothing, on the same or on the other.
    a.touch(0, 1);
    a.touch(0, 0);
    // Nor does a card sent again with the same buttons begin anew.
    a.card(washing());
    a.touch(0, 0);
    assert_eq!((a.asks().len(), a.waiting()), (0, vec![1]));
    a.answer(asks[0].0 + 7, Ok(()));
    assert_eq!(a.rows().len(), 1, "another's answer");
    a.answer(asks[0].0, Ok(()));
    assert!(a.rows().is_empty());
    a.touch(0, 1);
    a.card(washing());
    a.ui.cards_settled();
    a.touch(0, 2);
    assert!(a.asks().is_empty(), "a button that is not there");
}

/// Not done: the card stays, says why, and its OK takes it away here only. The buttons are back with
/// Home Assistant.
#[test]
fn a_button_that_did_nothing_says_so() {
    let a = Asked::new("card-buttons-failed");
    let card = ("The washing machine is done".to_string(), 2, true);
    let away = ("Home Assistant is not connected".to_string(), 0, false);
    let touched = || {
        a.card(washing());
        a.ui.cards_settled();
        a.touch(0, 0);
        a.asks().pop().unwrap().0
    };
    // Refused.
    let ask = touched();
    a.answer(ask, Err(NotFired::Refused));
    let refused = ("Needs a Home Assistant administrator".to_string(), 0, false);
    assert_eq!(a.rows(), [refused]);
    a.told();
    // The OK is where a button may have been a moment ago.
    a.ui.screen.home().invoke_message_ok(0);
    assert_eq!(a.rows().len(), 1);
    a.ui.cards_settled();
    a.ui.screen.home().invoke_message_ok(0);
    assert!(a.rows().is_empty() && a.told().is_empty(), "no event");

    // No answer in time; one that comes late still counts.
    let ask = touched();
    let late = Instant::now() + Duration::from_secs(5);
    assert!(
        !a.ui
            .desk
            .borrow_mut()
            .ha_cards
            .give_up(late - Duration::from_secs(1))
    );
    assert!(a.ui.desk.borrow_mut().ha_cards.give_up(late));
    a.ui.ha_cards_changed();
    assert_eq!(a.rows()[..], *std::slice::from_ref(&away));
    a.answer(ask, Ok(()));
    assert!(a.rows().is_empty());

    // Lost while it waited, or away from the start: under the card that says it is away.
    touched();
    a.link(false);
    assert_eq!(a.rows()[1], away);
    a.link(true);
    assert_eq!(a.rows()[..], *std::slice::from_ref(&card));
    a.link(false);
    a.ui.cards_settled();
    a.touch(1, 0);
    assert_eq!(a.rows()[1], away);
    a.link(true);
    assert_eq!(a.rows(), [card]);
    assert!(a.asks().is_empty() && a.told().is_empty(), "nothing later");
}

/// A card that comes before the one the finger is on: the touch is not for it. A moment later it is.
#[test]
fn a_touch_is_for_the_card_that_was_there() {
    let a = Asked::new("card-moved");
    a.card(washing());
    a.ui.cards_settled();
    let door = crate::ha::events::HaCard {
        id: Some("door".into()),
        urgent: true,
        ..washing()
    };
    a.card(door.clone());
    a.touch(0, 0);
    a.ui.screen.home().invoke_message_ok(0);
    assert!(a.asks().is_empty() && a.rows().len() == 2);
    a.ui.cards_settled();
    // The same with a new text stays where it is; with other buttons it is another.
    let text = "Somebody rang".to_string();
    a.card(crate::ha::events::HaCard {
        text,
        ..door.clone()
    });
    assert!(!a.ui.card_moved(0));
    a.card(crate::ha::events::HaCard {
        buttons: door.buttons[..1].to_vec(),
        ..door
    });
    a.touch(0, 0);
    assert!(a.asks().is_empty());
    a.ui.cards_settled();
    a.touch(0, 0);
    assert_eq!(a.asks()[0].1["id"], "door");
}

/// A device held to its room has no buttons: the card has its OK, and a touch that comes anyway does
/// nothing.
#[test]
fn no_buttons_where_the_device_is_held_to_its_room() {
    let a = Asked::new("card-buttons-locked");
    a.card(washing());
    a.told();
    (a.ui.room_lock.borrow_mut())
        .lock
        .enable(
            "kids_room",
            "Kids room",
            "2580",
            &mut crate::panel::sessions::system_random,
        )
        .unwrap();
    a.ui.refresh_home();
    assert_eq!(a.rows(), [("The washing machine is done".into(), 0, false)]);
    a.ui.cards_settled();
    a.touch(0, 0);
    assert!(a.asks().is_empty());
    a.ui.screen.home().invoke_message_ok(0);
    let ok = serde_json::json!({"id": "washing"});
    assert_eq!(a.told(), [("home_companion_card_ok".to_string(), ok)]);
}

/// Which card sounds, and wakes the screen: by day all but the quiet ones; at night and with do not
/// disturb the urgent ones only, once each.
#[test]
fn an_urgent_card_is_heard_at_night() {
    use crate::ha::events::{CardSound, HaCard};
    let a = Asked::new("card-urgent");
    let of = |id: &str, urgent, sound| HaCard {
        id: Some(id.into()),
        text: "Water under the sink".into(),
        urgent,
        sound,
        ..Default::default()
    };
    let asleep = || {
        (a.ui.motion.borrow_mut().awake).sleep(Instant::now());
        a.sounds();
    };
    let awake = || !a.ui.motion.borrow().awake.is_asleep();
    let comes = |c: HaCard| {
        asleep();
        a.card(c);
        (a.sounds(), awake())
    };
    let a_minute_later = || a.ui.desk.borrow_mut().ha_cards.urgent_long_ago();
    // By day.
    assert_eq!(
        comes(of("a", false, CardSound::Default)),
        (vec![(false, false)], true)
    );
    assert_eq!(
        comes(of("a", false, CardSound::Doorbell)),
        (vec![(true, false)], true)
    );
    assert_eq!(comes(of("a", false, CardSound::None)), (vec![], true));
    // At night.
    a.night(true);
    assert_eq!(comes(of("a", false, CardSound::Doorbell)), (vec![], false));
    let leak = || of("leak", true, CardSound::Default);
    assert_eq!(comes(leak()), (vec![(false, true)], true));
    assert_eq!(
        *a.ui.card_kinds.borrow(),
        ["hc-alert", "message"],
        "before the others"
    );
    // Sent again with the same id it has called already; taken away and sent, it calls.
    assert_eq!(comes(leak()), (vec![], false));
    a.ui.apply_hub(HubMsg::Card(CardEvent::Dismiss("leak".into())));
    a_minute_later();
    assert_eq!(comes(leak()), (vec![(false, true)], true));
    // Another within the minute, with an id or without, shows and calls nobody.
    let nameless = HaCard {
        id: None,
        ..of("", true, CardSound::Doorbell)
    };
    assert_eq!(comes(nameless), (vec![], false));
    assert_eq!(a.ui.desk.borrow().ha_cards.views("").len(), 3);
    a_minute_later();
    let quiet = HaCard {
        quiet: true,
        ..of("other", true, CardSound::Default)
    };
    assert_eq!(comes(quiet), (vec![], false));
    // Do not disturb, by day.
    a.night(false);
    a.ui.set_dnd(Some(now_unix() as u64 + 3600));
    assert_eq!(comes(of("b", false, CardSound::Default)).0, []);
    a_minute_later();
    assert_eq!(
        comes(of("c", true, CardSound::Doorbell)),
        (vec![(true, true)], true)
    );
}

// ---- The small layout (960x480, ui/layouts/small/home.slint). Places in pixels of the panel.

/// The contents' column and its first place under the date.
const SMALL_X: f32 = 256.0;
const SMALL_END: f32 = 800.0;
const SMALL_CARDS: f32 = 176.0;

/// What the screen asked for, in order: filled by the handlers a test puts in place of Rust's.
type Told = Rc<RefCell<Vec<String>>>;

fn asked_since(asked: &Told) -> Vec<String> {
    std::mem::take(&mut asked.borrow_mut())
}

/// A finger from one place to another, on the small home.
fn small_drag(s: &mut layout::Small, from: (f32, f32), to: (f32, f32)) {
    use slint::LogicalPosition;
    use slint::platform::{PointerEventButton, WindowEvent};
    assert!(s.is_small());
    let button = PointerEventButton::Left;
    let at =
        |f: f32| LogicalPosition::new(from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f);
    let w = slint::ComponentHandle::window(&s.ui.screen);
    w.dispatch_event(WindowEvent::PointerMoved { position: at(0.0) });
    w.dispatch_event(WindowEvent::PointerPressed {
        position: at(0.0),
        button,
    });
    for i in 1..=8 {
        let position = at(i as f32 / 8.0);
        w.dispatch_event(WindowEvent::PointerMoved { position });
    }
    w.dispatch_event(WindowEvent::PointerReleased {
        position: at(1.0),
        button,
    });
    s.settle();
}

/// Each screen in a thread of its own: Slint has one platform a thread.
fn apart(f: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::spawn(f).join() {
        std::panic::resume_unwind(e);
    }
}

/// The top of the widget: under the cards.
fn small_widget_top(s: &layout::Small) -> f32 {
    SMALL_CARDS + s.ui.screen.home().get_cards_slots() as f32 * 100.0
}

#[test]
fn the_small_homes_actions_and_weather() {
    use crate::ui::sw;
    use slint::ComponentHandle;
    let mut s = headless_small("home");
    assert!(s.is_small());
    let asked = Told::default();
    let app = s.ui.screen.global::<sw::AppState>();
    let a = asked.clone();
    app.on_talk_clicked(move || a.borrow_mut().push("talk".into()));
    let a = asked.clone();
    app.on_home_assistant_clicked(move || a.borrow_mut().push("ha".into()));
    // Each at its disc, its label and the edges of its place.
    for y in [10.0, 52.0, 120.0, 150.0] {
        for x in [812.0, 872.0, 930.0] {
            s.tap(x, y);
            assert_eq!(asked_since(&asked), ["ha"], "{x}, {y}");
            s.tap(x, 160.0 + y);
            assert_eq!(asked_since(&asked), ["talk"], "{x}, {y}");
        }
    }
    s.tap(872.0, 400.0);
    assert_eq!(s.ui.screen.get_page(), "altro");
    s.ui.screen.set_page("home");
    s.settle();
    assert!(s.ui.screen.home().get_weather_shown());
    s.tap(600.0, 144.0);
    assert_eq!(s.ui.screen.get_page(), "weather");
    assert!(asked_since(&asked).is_empty());
}

#[test]
fn the_small_homes_cards() {
    use crate::ui::sw;
    use slint::{ComponentHandle, Model};
    let mut s = headless_small("cards");
    let asked = Told::default();
    let a = asked.clone();
    let home = s.ui.screen.global::<sw::HomeState>();
    home.on_message_ok(move |i| a.borrow_mut().push(format!("ok {i}")));
    let music = s.ui.screen.global::<sw::MusicState>();
    let a = asked.clone();
    music.on_music_toggle(move || a.borrow_mut().push("toggle".into()));
    let a = asked.clone();
    music.on_music_next(move || a.borrow_mut().push("next".into()));
    let cards: Vec<_> = s.ui.screen.home().get_cards().iter().collect();
    assert_eq!(cards.len(), 3, "never a fourth here");
    let mut seen = Vec::new();
    for (i, c) in cards.iter().enumerate() {
        let y = SMALL_CARDS + 100.0 * i as f32 + 44.0;
        seen.push(c.kind.to_string());
        match c.kind.as_str() {
            "reminder" => {
                s.tap(SMALL_END - 60.0, y);
                assert_eq!(asked_since(&asked), [format!("ok {i}")]);
            }
            "music" => {
                s.tap(SMALL_END - 136.0, y);
                s.tap(SMALL_END - 48.0, y);
                assert_eq!(asked_since(&asked), ["toggle", "next"]);
            }
            _ => {}
        }
        let page = match c.kind.as_str() {
            "timer" => "timers",
            "music" => "music",
            _ => "reminders",
        };
        s.tap(SMALL_X + 120.0, y);
        assert_eq!(s.ui.screen.get_page(), page);
        s.ui.screen.set_page("home");
        s.settle();
        assert!(s.is_small());
    }
    seen.sort();
    assert_eq!(seen, ["music", "reminder", "timer"]);
}

#[test]
fn the_small_homes_tall_cards() {
    use crate::ui::sw;
    use slint::{ComponentHandle, Model};
    let check = |state: &'static str| {
        let mut s = headless_small(state);
        let asked = Told::default();
        let home = s.ui.screen.global::<sw::HomeState>();
        let a = asked.clone();
        home.on_card_action(move |i, n| a.borrow_mut().push(format!("{i} {n}")));
        let a = asked.clone();
        home.on_message_ok(move |i| a.borrow_mut().push(format!("ok {i}")));
        let house = s.ui.screen.global::<sw::HouseCameraState>();
        let a = asked.clone();
        house.on_open(move |i| a.borrow_mut().push(format!("open {i}")));
        let mut top = SMALL_CARDS;
        let cards: Vec<_> = s.ui.screen.home().get_cards().iter().collect();
        let i = cards.iter().position(|c| c.tall).expect("a tall card");
        for c in &cards[..i] {
            top += if c.tall { 200.0 } else { 100.0 };
        }
        let n = cards[i].buttons.row_count();
        // The buttons are in the card's last 76 px, one after the other to its right edge, each as wide
        // as its word needs: a finger every 8 px finds them all, in order, none narrower than 64 px.
        let mut found: Vec<(String, usize)> = Vec::new();
        for k in 0..65 {
            s.tap(
                SMALL_END - 12.0 - 516.0 + 8.0 * k as f32,
                top + 188.0 - 44.0,
            );
            // (Between two of them the camera's card opens its picture.)
            let of_button = |a: &String| a.starts_with(&format!("{i} "));
            for a in asked_since(&asked).into_iter().filter(of_button) {
                match found.last_mut() {
                    Some((last, hits)) if *last == a => *hits += 1,
                    _ => found.push((a, 1)),
                }
            }
        }
        if n > 0 {
            let all: Vec<_> = (0..n).map(|b| format!("{i} {b}")).collect();
            let keys: Vec<_> = found.iter().map(|(a, _)| a.clone()).collect();
            assert_eq!(keys, all, "{state}");
            assert!(
                found.iter().all(|(_, hits)| *hits >= 7),
                "{state}: {found:?}"
            );
        }
        if n == 0 {
            s.tap(SMALL_END - 60.0, top + 188.0 - 44.0);
            assert_eq!(asked_since(&asked), [format!("ok {i}")], "{state}");
        }
        if cards[i].camera {
            s.tap(SMALL_X + 60.0, top + 50.0);
            assert_eq!(asked_since(&asked), [format!("open {i}")], "{state}");
        }
    };
    for state in ["home-card-buttons", "camera-card-buttons", "camera-card"] {
        apart(move || check(state));
    }
}

#[test]
fn the_small_homes_widget_opens_its_pages() {
    let pages = [
        ("widget", "reminders"),
        ("widget-line", "reminders"),
        ("widget-weather", "weather"),
        ("widget-weather-line", "weather"),
        ("widget-quotes", "trends"),
        ("widget-sensors", "trends"),
        ("widget-cities", "city"),
        ("widget-shopping", "shopping"),
        ("widget-notes", "notes"),
        ("widget-check", "to-check"),
        ("widget-radio", "radio"),
        ("widget-radio-empty", "stations"),
        ("widget-sounds", "sounds"),
    ];
    let check = |state: &'static str, page: &'static str| {
        let mut s = headless_small(state);
        assert!(s.is_small(), "{state}");
        let top = small_widget_top(&s);
        // On its title (or its one line).
        s.tap(SMALL_X + 110.0, top + 40.0);
        assert_eq!(s.ui.screen.get_page(), page, "{state}");
        s.ui.screen.set_page("home");
        s.settle();
        // A swipe across it turns it, and opens nothing.
        small_drag(&mut s, (600.0, top + 30.0), (400.0, top + 30.0));
        assert_eq!(s.ui.screen.get_page(), "home", "{state}");
    };
    for (state, page) in pages {
        apart(move || check(state, page));
    }
}

/// The widget follows a finger, the page beside it coming in; let go too early it comes back, past a quarter of
/// the way or flicked it goes on. What is under the finger is not touched.
#[test]
fn the_widget_follows_the_finger() {
    let (mut s, asked) = recorded("widget-sounds");
    let y = small_widget_top(&s) + 110.0;
    // On a pad.
    let from = (SMALL_X + 24.0 + 127.0 + 57.0, y);
    let on = |s: &layout::Small| {
        let h = s.ui.screen.home();
        (h.get_widget_kind().to_string(), h.get_widget_index())
    };
    let hold = |s: &mut layout::Small, dx: f32| {
        s.press(from);
        // Without haste: no flick.
        for n in 1..=20 {
            s.move_to((from.0 + dx * n as f32 / 20.0, y));
        }
    };
    let still = s.picture();
    let start = on(&s);
    let n = s.ui.screen.home().get_widget_count();
    assert!(n > 2);
    for dir in [1, -1] {
        let to = -dir as f32;
        // Not far enough: the other page is there beside it, and goes away again.
        hold(&mut s, 100.0 * to);
        let h = s.ui.screen.home();
        assert!(h.get_widget_beside_shown());
        assert_eq!(h.get_widget_beside_index(), (start.1 + dir).rem_euclid(n));
        assert_eq!(on(&s), start);
        assert!(s.picture() != still, "nothing moved");
        s.lift((from.0 + 100.0 * to, y));
        s.settle();
        assert_eq!(on(&s), start);
        assert!(s.picture() == still, "not back in its place");
        // Far enough: it stays until the other is in its place, then it is the other.
        hold(&mut s, 170.0 * to);
        let kind = s.ui.screen.home().get_widget_beside().kind;
        s.lift((from.0 + 170.0 * to, y));
        s.round();
        assert_eq!(on(&s), start);
        s.settle();
        assert_eq!(on(&s), (kind.to_string(), (start.1 + dir).rem_euclid(n)));
        // And back.
        hold(&mut s, -170.0 * to);
        s.lift((from.0 - 170.0 * to, y));
        s.settle();
        assert_eq!(on(&s), start);
    }
    // There and back under the finger: the side it ends on.
    s.press(from);
    s.move_to((from.0 - 60.0, y));
    s.move_to((from.0 + 60.0, y));
    let h = s.ui.screen.home();
    assert_eq!(h.get_widget_beside_index(), (start.1 - 1).rem_euclid(n));
    s.lift((from.0 + 60.0, y));
    s.settle();
    // Two flicks, the second before the first has ended: two pages.
    let start = on(&s);
    for _ in 0..2 {
        s.press(from);
        s.move_to((from.0 - 30.0, y));
        s.move_to((from.0 - 60.0, y));
        s.lift((from.0 - 60.0, y));
        s.round();
    }
    s.settle();
    assert_eq!(on(&s).1, (start.1 + 2).rem_euclid(n));
    assert_eq!(asked_since(&asked), [""; 0]);
    assert_eq!(s.ui.screen.get_page(), "home");
}

/// A picture of the home whose widget's keys only say what they ask.
fn recorded(state: &str) -> (layout::Small, Told) {
    use crate::ui::sw;
    use slint::ComponentHandle;
    let s = headless_small(state);
    let asked = Told::default();
    let a = asked.clone();
    let radio = s.ui.screen.global::<sw::RadioState>();
    radio.on_radio_action(move |w, k| a.borrow_mut().push(format!("{w} {k}")));
    let a = asked.clone();
    let sounds = s.ui.screen.global::<sw::SoundsState>();
    sounds.on_sounds_action(move |w, k| a.borrow_mut().push(format!("{w} {k}")));
    let a = asked.clone();
    let rooms = s.ui.screen.global::<sw::IntercomState>();
    rooms.on_intercom_action(move |w, k| a.borrow_mut().push(format!("{w} {k}")));
    let a = asked.clone();
    let control = s.ui.screen.global::<sw::ControlState>();
    control.on_control_volume(move |v| a.borrow_mut().push(format!("volume {v}")));
    (s, asked)
}

fn widget_keys(s: &layout::Small) -> Vec<String> {
    use slint::Model;
    let rows = s.ui.screen.home().get_widget_rows();
    rows.iter().map(|r| r.key.to_string()).collect()
}

#[test]
fn the_small_homes_widget_on_air() {
    // The station on: its controls, two favourites, the volume.
    let (mut s, asked) = recorded("widget-radio");
    let (top, k) = (small_widget_top(&s), widget_keys(&s));
    assert!(k.len() >= 2);
    let v = s.ui.screen.control().get_volume();
    let taps = [
        (SMALL_END - 208.0, 124.0, "previous ".to_string()),
        (SMALL_END - 132.0, 124.0, "toggle ".to_string()),
        (SMALL_END - 56.0, 124.0, "next ".to_string()),
        (SMALL_X + 100.0, 222.0, format!("play {}", k[0])),
        (SMALL_X + 270.0, 222.0, format!("play {}", k[1])),
        (SMALL_END - 128.0, 222.0, format!("volume {}", v - 5)),
        (SMALL_END - 56.0, 222.0, format!("volume {}", v + 5)),
    ];
    for (x, y, what) in taps {
        s.tap(x, top + y);
        assert_eq!(asked_since(&asked), [what.as_str()], "{what}");
        assert_eq!(s.ui.screen.get_page(), "home");
    }
}

#[test]
fn the_small_homes_widget_silent_radio() {
    // Silent: a favourite.
    let (mut s, asked) = recorded("widget-radio-idle");
    let (top, k) = (small_widget_top(&s), widget_keys(&s));
    s.tap(SMALL_X + 100.0, top + 100.0);
    s.tap(SMALL_END - 100.0, top + 100.0);
    assert_eq!(
        asked_since(&asked),
        [format!("play {}", k[0]), format!("play {}", k[1])]
    );
}

#[test]
fn the_small_homes_widget_sounds() {
    // Four sounds, and no hidden one under a finger; all off.
    let (mut s, asked) = recorded("widget-sounds");
    let (top, k) = (small_widget_top(&s), widget_keys(&s));
    assert_eq!(k.len(), 4);
    for (n, k) in k.iter().enumerate() {
        s.tap(SMALL_X + 24.0 + 127.0 * n as f32 + 57.0, top + 110.0);
        assert_eq!(asked_since(&asked), [format!("toggle {k}")]);
    }
    s.tap(SMALL_END - 80.0, top + 244.0 - 16.0);
    assert_eq!(asked_since(&asked), ["all-off "]);
    // The sixth sound turned on by voice: among the four at once; six pads while the screen is drawn
    // in the desk layout, four again after it, and the sound still there.
    let mut st = samples::sounds_status(false);
    let sixth = st.sounds[5].key.clone();
    st.sounds[5].on = true;
    st.on = 1;
    s.ui.on_sounds_event(crate::sounds::Event::Status(st));
    assert_eq!(widget_keys(&s).len(), 4);
    assert!(widget_keys(&s).contains(&sixth));
    s.ui.screen.set_dialog("briefing");
    s.settle();
    assert!(!s.is_small());
    assert_eq!(widget_keys(&s).len(), 6);
    s.ui.screen.set_dialog("");
    s.settle();
    assert!(s.is_small());
    assert_eq!(widget_keys(&s).len(), 4);
    assert!(widget_keys(&s).contains(&sixth));
}

#[test]
fn the_small_homes_widget_rooms() {
    // The rooms: everyone, and a room's two keys.
    let (mut s, asked) = recorded("widget-intercom-two");
    let (top, k) = (small_widget_top(&s), widget_keys(&s));
    s.tap(SMALL_END - 140.0, top + 36.0);
    assert_eq!(asked_since(&asked), ["all "]);
    let bottom = top + 272.0 - 14.0 - 40.0;
    for (n, k) in k.iter().enumerate() {
        let x = SMALL_X + 16.0 + 262.0 * n as f32;
        s.tap(x + 65.0, bottom);
        s.tap(x + 185.0, bottom);
        assert_eq!(
            asked_since(&asked),
            [format!("message {k}"), format!("call {k}")]
        );
    }
}

#[test]
fn the_small_homes_tiles() {
    use crate::ui::sw;
    use slint::{ComponentHandle, Model};
    let check = |state: &'static str| {
        let mut s = headless_small(state);
        let asked = Told::default();
        let board = s.ui.screen.global::<sw::BoardState>();
        let a = asked.clone();
        board.on_board_tapped(move |w, id| a.borrow_mut().push(format!("{w} {id}")));
        let top = small_widget_top(&s);
        let tiles: Vec<_> = board.get_widget_tiles().iter().collect();
        let mut tapped = 0;
        for t in tiles.iter().filter(|t| t.tappable && t.kind == "button") {
            let x = SMALL_X + t.x as f32 * 139.0 + 60.0;
            s.tap(x, top + t.y as f32 * 142.0 + 44.0);
            assert_eq!(asked_since(&asked), [format!("widget {}", t.id)], "{state}");
            tapped += 1;
        }
        assert!(tapped > 0, "{state}");
    };
    for state in ["widget-custom", "widget-custom-line"] {
        apart(move || check(state));
    }
}

/// The board has the desk's layout only: it does not come in under the finger, 48 px open it at the lift.
#[test]
fn the_small_homes_edge_opens_the_board() {
    let mut s = headless_small("home");
    s.ui.show_demo_board(1);
    s.settle();
    assert!(s.ui.screen.board().get_board_handle());
    small_drag(&mut s, (950.0, 240.0), (950.0, 240.0));
    assert_eq!(s.ui.screen.get_page(), "home", "a tap");
    small_drag(&mut s, (950.0, 240.0), (915.0, 240.0));
    assert_eq!(s.ui.screen.get_page(), "home", "too short");
    small_drag(&mut s, (950.0, 240.0), (880.0, 240.0));
    assert_eq!(s.ui.screen.get_page(), "board");
    assert!(!s.is_small());
    s.ui.screen.set_page("home");
    s.settle();
    assert!(s.is_small());
}

/// The night, the start and the absence have the small layout too; what comes over the home that has none
/// (the good morning's words) the desk's, until it closes.
#[test]
fn the_small_homes_other_faces() {
    for state in ["night", "starting", "offline", "mic-off", "volume"] {
        apart(move || assert!(headless_small(state).is_small(), "{state}"));
    }
    let mut s = headless_small("good-morning");
    assert!(s.is_small());
    s.tap(SMALL_X + 120.0, SMALL_CARDS + 44.0);
    assert_eq!(s.ui.screen.get_dialog(), "briefing");
    s.settle();
    assert!(!s.is_small());
    s.ui.screen.set_dialog("");
    s.settle();
    assert!(s.is_small());
}

/// The keys that have another place or size in the narrow column, one by one: (x from the column's left
/// edge, y from the widget's top, what it asks, the page after it).
#[test]
fn the_small_homes_narrow_keys() {
    type Key = (f32, f32, &'static str, &'static str);
    let check = |state: &'static str, taps: &[Key]| {
        let (mut s, asked) = recorded(state);
        let top = small_widget_top(&s);
        let first = widget_keys(&s)[0].clone();
        for (x, y, what, page) in taps {
            s.tap(SMALL_X + x, top + y);
            let what = what.replace("{first}", &first);
            assert_eq!(asked_since(&asked), [what.as_str()], "{state}: {what}");
            assert_eq!(s.ui.screen.get_page(), *page, "{state}: {what}");
        }
    };
    let keys: [(&'static str, &'static [Key]); 7] = [
        (
            "widget-intercom",
            &[
                (420.0, 104.0, "listen ", "home"),
                (496.0, 104.0, "reply ", "home"),
                (314.0, 201.0, "message {first}", "home"),
                (438.0, 201.0, "call {first}", "home"),
            ],
        ),
        (
            "widget-intercom-many",
            &[
                (170.0, 170.0, "message {first}", "home"),
                (234.0, 170.0, "call {first}", "home"),
                (440.0, 36.0, "all ", "home"),
            ],
        ),
        (
            "widget-intercom-line",
            &[
                (424.0, 44.0, "listen ", "home"),
                (496.0, 44.0, "reply ", "home"),
            ],
        ),
        (
            "widget-intercom-line-many",
            &[(428.0, 44.0, "all ", "home")],
        ),
        (
            "widget-radio-line",
            &[
                (424.0, 44.0, "toggle ", "home"),
                (496.0, 44.0, "next ", "home"),
            ],
        ),
        ("widget-radio-1", &[(270.0, 222.0, "add ", "stations")]),
        ("widget-radio-idle-3", &[(444.0, 215.0, "add ", "stations")]),
    ];
    for (state, taps) in keys {
        apart(move || check(state, taps));
    }
}

/// A level's bar in the narrow tiles.
#[test]
fn the_small_homes_level() {
    use crate::ui::sw;
    use slint::{ComponentHandle, Model};
    let mut s = headless_small("widget-custom");
    let asked = Told::default();
    let board = s.ui.screen.global::<sw::BoardState>();
    let a = asked.clone();
    board.on_board_level(move |w, id, v, done| {
        a.borrow_mut().push(format!("{w} {id} {v} {done}"));
    });
    let top = small_widget_top(&s);
    let tiles = board.get_widget_tiles();
    let t = tiles.iter().find(|t| t.kind == "level").expect("a level");
    // 150 of the 242 px of its bar.
    let x = SMALL_X + t.x as f32 * 139.0 + 12.0 + 150.0;
    s.tap(x, top + t.y as f32 * 142.0 + 130.0 - 38.0);
    assert_eq!(asked_since(&asked), [format!("widget {} 62 true", t.id)]);
}

/// Without the big buttons (Settings → Screen → Home), on both layouts: a touch on the character talks, the other
/// two are at the sides of the clock, where the buttons were nothing is; the cards have the room.
#[test]
fn the_home_without_its_buttons() {
    use crate::ui::sw;
    use slint::ComponentHandle;
    fn listen(w: &sw::CompanionWindow) -> Told {
        let asked = Told::default();
        let app = w.global::<sw::AppState>();
        let a = asked.clone();
        app.on_talk_clicked(move || a.borrow_mut().push("talk".into()));
        let a = asked.clone();
        app.on_character_tapped(move || a.borrow_mut().push("talk".into()));
        let a = asked.clone();
        app.on_home_assistant_clicked(move || a.borrow_mut().push("ha".into()));
        asked
    }
    apart(|| {
        let mut s = headless_small("home-bare");
        assert!(s.is_small());
        let asked = listen(&s.ui.screen);
        // The character, the mouth too; its old place is a card's now.
        s.tap(125.0, 300.0);
        s.tap(125.0, 95.0);
        assert_eq!(asked_since(&asked), ["talk", "talk"]);
        // Not a hand that rests on it, nor one that passes over.
        s.press((125.0, 300.0));
        for _ in 0..60 {
            s.move_to((125.0, 300.0));
        }
        s.lift((125.0, 300.0));
        s.drag((125.0, 200.0), (125.0, 300.0));
        assert_eq!(asked_since(&asked), [""; 0]);
        // Over the clock, where the button was (the line under it is the weather's).
        s.tap(740.0, 60.0);
        s.tap(288.0, 60.0);
        assert_eq!(asked_since(&asked), ["ha"]);
        s.tap(904.0, 60.0);
        assert_eq!(s.ui.screen.get_page(), "altro");
        // On another page the character is only looked at.
        s.tap(125.0, 300.0);
        assert_eq!(asked_since(&asked), [""; 0]);
        assert_eq!(s.ui.max_cards(), cards::MAX_CARDS);
    });
    apart(|| {
        let (ui, dir) = headless_demo("home-bare");
        let w = &ui.screen;
        let asked = listen(w);
        tap_on(w, 212.0, 500.0);
        tap_on(w, 828.0, 750.0);
        tap_on(w, 468.0, 145.0);
        assert_eq!(asked_since(&asked), ["talk", "ha"]);
        assert_eq!(ui.max_cards(), cards::MAX_CARDS + 1);
        tap_on(w, 1188.0, 145.0);
        assert_eq!(w.get_page(), "altro");
        // The buttons again, at once.
        w.set_page("home");
        model::set(&*ui, "home_bare", &serde_json::json!(false)).unwrap();
        tap_on(w, 212.0, 500.0);
        assert_eq!(asked_since(&asked), [""; 0]);
        tap_on(w, 828.0, 700.0);
        assert_eq!(asked_since(&asked), ["talk"]);
        assert_eq!(ui.max_cards(), cards::MAX_CARDS);
        let _ = std::fs::remove_dir_all(dir);
    });
}

/// The touch that finds the night or a dark screen only wakes it: the next one talks.
#[test]
fn a_touch_that_wakes_does_not_talk() {
    let (ui, dir, rx) = headless_ui_rx("home-bare-night");
    ui.end_loading();
    ui.show(Phase::Home);
    model::set(&*ui, "home_bare", &serde_json::json!(true)).unwrap();
    let talks = || {
        let talk = |e: CoreEvent| matches!(e, CoreEvent::Ui(UiEvent::Talk));
        rx.try_iter().filter_map(|e| talk(e).then_some(())).count()
    };
    let touch = || {
        tap_on(&ui.screen, 212.0, 500.0);
        talks()
    };
    talks();
    ui.desk.borrow_mut().night_shown = true;
    ui.press_starts(false);
    // (As the wake that comes with the press.)
    ui.desk.borrow_mut().night_shown = false;
    assert_eq!(touch(), 0, "the night");
    ui.press_starts(false);
    assert_eq!(touch(), 1);
    ui.sleep();
    ui.press_starts(false);
    ui.wake(WakeSource::Touch);
    assert_eq!(touch(), 0, "the dark screen");
    ui.press_starts(false);
    assert_eq!(touch(), 1);
    let _ = std::fs::remove_dir_all(dir);
}
