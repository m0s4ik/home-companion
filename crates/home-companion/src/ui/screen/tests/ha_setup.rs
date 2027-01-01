// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Home Assistant: the first start, the link, the setup's page.

use super::*;

#[test]
fn the_home_assistant_page_offers_what_has_more_than_one_option() {
    use crate::ha::setup::{Choice, Choices, Pick};
    let pick = |id: &str, name: &str| Pick {
        id: id.into(),
        name: name.into(),
    };
    let c = Choices {
        ai: vec![pick("a", "Gemini"), pick("b", "Claude")],
        stt: vec![pick("stt.one", "Cloud")],
        tts: vec![pick("tts.one", "Cloud"), pick("tts.two", "Piper")],
        voice: vec![pick("cedar", "Cedar"), pick("marin", "Marin")],
        current: Choice {
            ai: "b".into(),
            stt: "stt.one".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let rows = ha_picks(&c, |k| format!("[{k}]"));
    assert_eq!(
        rows,
        [
            ("ai".into(), "[ha_choice_ai]".into(), "Claude".into()),
            ("tts".into(), "[ha_choice_tts]".into(), "—".into()),
            (
                "voice".into(),
                "[ha_choice_voice]".into(),
                "[ha_choice_voice_default]".into()
            ),
        ]
    );
    assert!(ha_picks(&Choices::default(), |k| k.into()).is_empty());
    let dir = locale::repo_locales();
    for lang in ["it", "en", "nl", "de"] {
        let l = locale::load(&dir, lang).unwrap();
        for k in crate::ha::setup::CHOICES {
            for key in [format!("ha_choice_{k}"), format!("ha_choice_{k}_hint")] {
                assert_ne!(l.text(&key), key, "{lang}");
            }
        }
        assert_ne!(l.text("ha_choice_voice_default"), "ha_choice_voice_default");
    }
}

/// A device without Home Assistant's view: its button opens the board; not linked, the link page.
#[test]
fn without_the_view_the_home_assistant_button_opens_the_board() {
    let (ui, dir, rx) = headless_ui_rx("ha-board");
    let w = &ui.screen;
    ui.end_loading();
    assert!(!crate::ui::webview::present());
    ui.ha_linked.set(true);
    w.set_page("home");
    // Home Assistant answers and nothing is to fix (its own page comes first otherwise).
    ui.link_state.set(ha_ui::Link::Fine);
    w.app().invoke_home_assistant_clicked();
    assert_eq!(w.get_page(), "board");
    w.set_page("home");
    ui.ha_linked.set(false);
    w.app().invoke_home_assistant_clicked();
    assert_ne!(w.get_page(), "board");
    drop(rx);
    let _ = std::fs::remove_dir_all(dir);
}

/// Another model for the agent: its list asked when it is behind the switch, the choice sent, a
/// refusal in its pop-up and nothing "left to fix".
#[test]
fn the_model_is_chosen_on_the_home_assistant_page() {
    use crate::ha::setup::model::{Model, RECOMMENDED};
    use crate::ha::setup::{Choices, Level, Pick, Row, Setup, SetupCmd, SetupEvent};
    use slint::Model as _;
    let (ui, dir, rx) = headless_ui_rx("ha-model");
    let w = &ui.screen;
    ui.end_loading();
    ui.ha_linked.set(true);
    let (setup, cmds, events) = Setup::by_hand();
    ui.set_ha_setup(setup);
    let asked = || -> Vec<SetupCmd> { cmds.try_iter().filter(|c| *c != SetupCmd::Usage).collect() };
    let tell = |evs: Vec<SetupEvent>| {
        for e in evs {
            events.send(e).unwrap();
        }
        ui.poll_ha();
    };
    let model = |m: Model| {
        SetupEvent::Choices(Box::new(Choices {
            model: Some(Box::new(m)),
            ..Default::default()
        }))
    };
    let ok = || {
        SetupEvent::Rows(vec![Row {
            id: "agent".into(),
            level: Level::Ok,
            key: "ha_agent_ok".into(),
            args: Vec::new(),
            repair: false,
        }])
    };
    let hidden = || Model {
        recommended: Some(String::new()),
        unread: true,
        ..Default::default()
    };
    w.set_page("ha");
    tell(vec![ok(), model(hidden()), SetupEvent::Busy(false)]);
    let row = w.ha().get_ha_picks().row_data(0).unwrap();
    assert_eq!(
        (row.label.as_str(), row.value.as_str()),
        ("Model", "Recommended by Home Assistant")
    );
    let _ = asked();
    w.ha().invoke_ha_pick("model".into());
    assert_eq!(w.get_page(), "ha-pick");
    assert_eq!(asked(), [SetupCmd::Models]);
    assert!(w.ha().get_ha_pick_hint().starts_with("Asking"));
    let pick = |id: &str| Pick {
        id: id.into(),
        name: id.to_uppercase(),
    };
    let read = Model {
        now: "best".into(),
        recommended: Some("best".into()),
        offered: vec![pick("best"), pick("new")],
        ..Default::default()
    };
    tell(vec![
        SetupEvent::Busy(true),
        model(read),
        SetupEvent::Busy(false),
    ]);
    assert_eq!(w.ha().get_ha_pick_rows().row_count(), 2);
    // A check meanwhile does not take the list away.
    tell(vec![model(hidden())]);
    assert_eq!(w.ha().get_ha_pick_rows().row_count(), 2);

    // The one in use: nothing to do.
    w.ha().invoke_ha_picked(RECOMMENDED.into());
    assert_eq!(asked(), []);
    w.ha().invoke_ha_pick("model".into());
    assert_eq!(asked(), [], "the list is there");
    w.set_page("ha");
    let _ = asked();
    w.ha().invoke_ha_picked("new".into());
    assert_eq!(asked(), [SetupCmd::Choose("model".into(), "new".into())]);
    assert!(w.ha().get_ha_popup() && w.ha().get_ha_step().contains("NEW"));
    let _ = rx.try_iter().count();
    tell(vec![
        SetupEvent::Failed("ha_failed_model\u{1f}model_not_supported".into()),
        ok(),
        SetupEvent::Busy(false),
    ]);
    assert!(w.ha().get_ha_line().contains("model_not_supported"));
    assert!(!w.ha().get_ha_busy() && !w.ha().get_ha_done());
    assert!(!ui.ha_page.borrow().tried);
    let said = |e| matches!(e, CoreEvent::Ui(UiEvent::Say(_)));
    assert!(!rx.try_iter().any(said));

    // Done: as after any other choice.
    w.ha().invoke_ha_dismiss();
    w.ha().invoke_ha_pick("model".into());
    w.set_page("ha");
    w.ha().invoke_ha_picked("new".into());
    tell(vec![ok(), SetupEvent::Busy(false)]);
    assert!(w.ha().get_ha_done());
    let _ = std::fs::remove_dir_all(dir);
}

/// A model picked while the page's own check is at work: the outcome is said once the model was
/// tried, not at the end of a check; and what is left to fix is not taken for a refusal.
#[test]
fn the_outcome_of_a_model_is_its_own() {
    use crate::ha::setup::model::Model;
    use crate::ha::setup::{Choices, Level, Pick, Row, Setup, SetupCmd, SetupEvent};
    let (ui, dir, rx) = headless_ui_rx("ha-model-run");
    let w = &ui.screen;
    ui.end_loading();
    ui.ha_linked.set(true);
    let (setup, cmds, events) = Setup::by_hand();
    ui.set_ha_setup(setup);
    let asked = || -> Vec<SetupCmd> { cmds.try_iter().filter(|c| *c != SetupCmd::Usage).collect() };
    let tell = |evs: Vec<SetupEvent>| {
        for e in evs {
            events.send(e).unwrap();
        }
        ui.poll_ha();
    };
    // What the setup's thread says of one run.
    let run = |cmd: &SetupCmd, said: Vec<SetupEvent>| {
        tell(vec![
            SetupEvent::Started(cmd.clone()),
            SetupEvent::Busy(true),
        ]);
        tell(said);
        tell(vec![SetupEvent::Busy(false)]);
    };
    let row = |level, key: &str| {
        SetupEvent::Rows(vec![Row {
            id: "agent".into(),
            level,
            key: key.into(),
            args: Vec::new(),
            repair: false,
        }])
    };
    let model = |unread| {
        let pick = |id: &str| Pick {
            id: id.into(),
            name: id.to_uppercase(),
        };
        SetupEvent::Choices(Box::new(Choices {
            model: Some(Box::new(Model {
                now: if unread { "" } else { "old" }.into(),
                recommended: Some(if unread { "" } else { "old" }.into()),
                offered: if unread {
                    Vec::new()
                } else {
                    vec![pick("old"), pick("new")]
                },
                unread,
                ..Default::default()
            })),
            ..Default::default()
        }))
    };
    let words = || -> Vec<String> {
        rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Ui(UiEvent::Say(s)) => Some(s),
                _ => None,
            })
            .collect()
    };
    let check = SetupCmd::Check;
    let choose = SetupCmd::Choose("model".into(), "new".into());
    let pick = || {
        w.ha().invoke_ha_pick("model".into());
        w.ha().invoke_ha_picked("new".into());
    };
    let refused = || SetupEvent::Failed("ha_failed_model\u{1f}not_supported".into());

    w.set_page("ha");
    run(&check, vec![row(Level::Ok, "ha_agent_ok"), model(false)]);
    let _ = (asked(), words());
    // The check of the page, still at work when the model is picked.
    ui.ha_page_opened();
    tell(vec![
        SetupEvent::Started(check.clone()),
        SetupEvent::Busy(true),
    ]);
    pick();
    w.set_page("ha");
    ui.ha_page_opened();
    tell(vec![SetupEvent::Busy(false)]);
    let sent = asked();
    assert_eq!(sent.last(), Some(&choose), "{sent:?}");
    // Another check that was on its way before the choice.
    run(&check, vec![row(Level::Ok, "ha_agent_ok")]);
    assert!(
        !w.ha().get_ha_done() && w.ha().get_ha_popup(),
        "not tried yet"
    );
    assert_eq!(words(), Vec::<String>::new());
    run(&choose, vec![refused(), row(Level::Ok, "ha_agent_ok")]);
    assert!(w.ha().get_ha_line().contains("not_supported"));
    assert!(!w.ha().get_ha_done() && !w.ha().get_ha_busy());
    assert_eq!(words(), Vec::<String>::new());
    w.ha().invoke_ha_dismiss();

    // A failed check before it is not its failure.
    pick();
    run(
        &check,
        vec![SetupEvent::Failed("ha_failed\u{1f}gone".into())],
    );
    run(&choose, vec![row(Level::Ok, "ha_agent_ok")]);
    assert!(w.ha().get_ha_done() && w.ha().get_ha_line().is_empty());
    assert_eq!(words(), ["All set."]);

    // Changed, with something else to fix as before: said, and it is not "all set".
    w.ha().invoke_ha_dismiss();
    pick();
    run(&choose, vec![row(Level::Bad, "ha_mcp_missing")]);
    assert!(!w.ha().get_ha_done() && !w.ha().get_ha_busy());
    assert!(words()[0].starts_with("The model is changed"));

    // The list of the models: awaited until its own run is over, and then said not to have come.
    tell(vec![SetupEvent::Choices(Box::default())]);
    run(&check, vec![model(true)]);
    let _ = asked();
    w.ha().invoke_ha_pick("model".into());
    assert_eq!(asked(), [SetupCmd::Models]);
    run(&check, vec![model(true)]);
    assert!(w.ha().get_ha_pick_hint().starts_with("Asking"));
    run(&SetupCmd::Models, Vec::new());
    let hint = w.ha().get_ha_pick_hint();
    assert!(hint.contains("did not give the list"), "{hint}");
    // Opened again, asked again.
    w.ha().invoke_ha_pick("model".into());
    assert_eq!(asked(), [SetupCmd::Models]);
    assert!(w.ha().get_ha_pick_hint().starts_with("Asking"));
    run(&SetupCmd::Models, vec![model(false)]);
    assert_eq!(slint::Model::row_count(&w.ha().get_ha_pick_rows()), 2);
    let _ = std::fs::remove_dir_all(dir);
}

/// The first setup: the room is asked once by itself after the link, again if nobody answered,
/// and the name it gives keeps the page busy until the body starts again.
#[test]
fn the_room_is_asked_before_the_first_setup() {
    use crate::ha::setup::{Choices, Pick, Setup, SetupCmd, SetupEvent};
    let (ui, dir, rx) = headless_ui_rx("ha-room");
    let w = &ui.screen;
    ui.end_loading();
    ui.ha_linked.set(true);
    let (setup, cmds, events) = Setup::by_hand();
    ui.set_ha_setup(setup);
    let asked = || -> Vec<SetupCmd> { cmds.try_iter().filter(|c| *c != SetupCmd::Usage).collect() };
    ui.ha_page.borrow_mut().after_link = true;
    w.set_page("ha");
    events
        .send(SetupEvent::Choices(Box::new(Choices {
            room: vec![Pick {
                id: "kitchen".into(),
                name: "Kitchen".into(),
            }],
            ..Default::default()
        })))
        .unwrap();
    ui.poll_ha();
    assert_eq!(w.get_page(), "ha-pick");
    // Nobody there: home by itself, and "Set up" asks again, once.
    ui.room_left();
    w.set_page("ha");
    let _ = asked();
    w.ha().invoke_ha_check();
    assert_eq!(w.get_page(), "ha-pick");
    assert_eq!(asked(), []);

    // Left without a choice, "Set up" again: the plain name is wanted.
    w.set_page("ha");
    let _ = asked();
    w.ha().invoke_ha_check();
    assert_eq!(asked(), [SetupCmd::Repair]);
    assert!(ui.settings.as_ref().unwrap().room_left_out());
    ui.settings.as_ref().unwrap().save_room_left_out(false);
    // Started some other way: the setup sends back to the room, without a word.
    events.send(SetupEvent::Busy(true)).unwrap();
    events.send(SetupEvent::AskRoom).unwrap();
    events.send(SetupEvent::Busy(false)).unwrap();
    ui.poll_ha();
    assert_eq!(w.get_page(), "ha-pick");
    assert!(!w.ha().get_ha_busy());

    w.ha().invoke_ha_picked("kitchen".into());
    assert_eq!(asked(), [SetupCmd::Choose("room".into(), "kitchen".into())]);
    w.set_page("ha");
    events.send(SetupEvent::Busy(true)).unwrap();
    events
        .send(SetupEvent::Renamed("Alfred Kitchen".into()))
        .unwrap();
    ui.poll_ha();
    let _ = rx.try_iter().count();
    w.ha().invoke_ha_check();
    ui.poll_ha();
    assert_eq!(asked(), [], "nothing more with the old name");
    // The notice, over the page: why, and a countdown; not the setup's own pop-up under it.
    assert!(w.ha().get_ha_busy() && !w.ha().get_ha_popup());
    assert!(w.update().get_restart_shown());
    assert_eq!(
        w.update().get_restart_text(),
        "Now called \"Alfred Kitchen\". Restarting to take the new name…"
    );
    assert_eq!(w.update().get_restart_seconds(), 5);
    let now = Instant::now();
    assert!(!ui.tick_restart(now + Duration::from_secs(3)));
    assert_eq!(w.update().get_restart_seconds(), 2);
    assert!(
        ui.tick_restart(now + RESTART_IN),
        "the body restarts itself"
    );
    assert!(ui.settings.as_ref().is_some_and(|s| s.ha_resume()));
    assert!(
        !rx.try_iter()
            .any(|e| matches!(e, CoreEvent::Ui(UiEvent::Say(_))))
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Back after the restart for the name: the start-up says so, then Home Assistant's page at
/// once (nothing connects to a satellite not set up yet), the room not asked again.
#[test]
fn the_setup_goes_on_after_the_restart() {
    use crate::ha::setup::{Choice, Choices, Pick, Setup, SetupCmd, SetupEvent};
    let alfred = character::load(&character::repo_characters().join("alfred")).unwrap();
    let (ui, dir, _rx) = headless_ui_of("ha-resume", alfred, true, true, None, |d| {
        Settings::in_dir(d).save_ha_resume(true)
    });
    let w = &ui.screen;
    assert!(w.app().get_starting());
    assert_eq!(
        w.app().get_phrase_starting(),
        "Restarted: going on from where we were…"
    );
    ui.ha_linked.set(true);
    let (setup, cmds, events) = Setup::by_hand();
    ui.set_ha_setup(setup);
    ui.resume_ha();
    assert!(!w.app().get_starting());
    assert_eq!(w.get_page(), "ha");
    assert!(!ui.settings.as_ref().unwrap().ha_resume(), "once");
    events
        .send(SetupEvent::Choices(Box::new(Choices {
            room: vec![Pick {
                id: "kitchen".into(),
                name: "Kitchen".into(),
            }],
            current: Choice {
                room: "kitchen".into(),
                ..Default::default()
            },
            ..Default::default()
        })))
        .unwrap();
    ui.poll_ha();
    assert_eq!(w.get_page(), "ha", "the room is known");
    let _ = cmds.try_iter().count();
    w.ha().invoke_ha_check();
    assert!(cmds.try_iter().any(|c| c == SetupCmd::Repair));
    assert_eq!(w.get_page(), "ha");
    let _ = std::fs::remove_dir_all(dir);
}

/// Home Assistant up but not connected to the satellite: not "not answering", its own card;
/// the card and the Home Assistant button repair at once, and the page never ends mute.
#[test]
fn home_assistant_that_cannot_find_the_satellite() {
    use crate::ha::presence::{GRACE, Presence};
    use crate::ha::setup::{Level, Row, Setup, SetupCmd, SetupEvent};
    use slint::Model;
    let row = |level, key: &str| Row {
        id: key.split('_').nth(1).unwrap().into(),
        level,
        key: key.into(),
        args: vec![("address".into(), "192.0.2.99:10700".into())],
        repair: false,
    };
    let (ui, dir, rx) = headless_ui_rx("ha-lost");
    let w = &ui.screen;
    ui.end_loading();
    ui.widget_on.borrow_mut().clear();
    ui.ha_linked.set(true);
    let (setup, cmds, events) = Setup::by_hand();
    ui.set_ha_setup(setup);
    ui.set_presence(Presence::away_for(GRACE));
    let asked = || -> Vec<SetupCmd> { cmds.try_iter().filter(|c| *c != SetupCmd::Usage).collect() };
    let card = || {
        let c = w.home().get_cards().row_data(0);
        c.map(|c| c.title.to_string()).unwrap_or_default()
    };

    // Away: the scene and today's card.
    ui.show(Phase::Offline);
    assert_eq!(card(), "Home Assistant is not answering");
    assert!(w.app().get_offline() && ui.view.get() == Phase::Offline);
    // It is back, its integrations are starting: nothing to say yet.
    ui.hub_link(true);
    assert_eq!((card().as_str(), ui.view.get()), ("", Phase::Home));
    assert!(!w.app().get_offline());
    // It does not find the satellite.
    ui.hub_up
        .set(Instant::now().checked_sub(Duration::from_secs(60)));
    ui.tick_link(Instant::now());
    assert_eq!(card(), "Home Assistant cannot find Alfred");
    assert_eq!(ui.view.get(), Phase::Home, "not the scene of an absence");

    // The card: the page, repairing already, once.
    w.ha().invoke_ha_fix();
    assert_eq!(asked(), [SetupCmd::Repair]);
    ui.on_page("ha");
    assert_eq!(asked(), []);
    assert_eq!(w.get_page(), "ha");
    assert!(w.ha().get_ha_busy() && w.ha().get_ha_popup());

    // It could not: the page says so with the row's why, and stays.
    let bad = row(Level::Bad, "ha_wyoming_refused");
    events
        .send(SetupEvent::Rows(vec![
            bad.clone(),
            row(Level::Ok, "ha_mcp_ok"),
        ]))
        .unwrap();
    events.send(SetupEvent::Attention(true)).unwrap();
    events.send(SetupEvent::Busy(false)).unwrap();
    let _ = rx.try_iter().count();
    ui.poll_ha();
    assert_eq!(w.ha().get_ha_summary_title(), "One thing needs fixing");
    assert!(w.ha().get_ha_summary_text().starts_with("I tried"));
    let why = w.ha().get_ha_urgent().row_data(0).unwrap();
    assert!(why.detail.contains("192.0.2.99"), "{}", why.detail);
    assert_eq!(w.ha().get_ha_rows().row_count(), 1);
    assert!(w.ha().get_ha_to_repair() && !w.ha().get_ha_done());
    assert!(
        rx.try_iter()
            .any(|e| matches!(e, CoreEvent::Ui(UiEvent::Say(_))))
    );
    assert!(ui.ha_page_waits(None, Instant::now()), "not home by itself");

    // Repaired: all set, the button is an OK that goes back.
    crate::ha::setup::State {
        configured: true,
        ..Default::default()
    }
    .save(&dir.join(crate::ha::setup::STATE_FILE))
    .unwrap();
    w.ha().invoke_ha_check();
    assert_eq!(asked(), [SetupCmd::Repair]);
    events
        .send(SetupEvent::Rows(vec![row(Level::Ok, "ha_wyoming_moved")]))
        .unwrap();
    events.send(SetupEvent::Attention(false)).unwrap();
    events.send(SetupEvent::Busy(false)).unwrap();
    ui.poll_ha();
    assert_eq!(w.ha().get_ha_summary_title(), "All set");
    assert!(w.ha().get_ha_done() && !w.ha().get_ha_to_repair());
    assert_eq!(w.ha().get_ha_urgent().row_count(), 0);
    assert!(!ui.ha_page_waits(None, Instant::now()));
    ui.presence.borrow().set(true);
    ui.show(Phase::Home);
    assert_eq!(card(), "");

    // The Home Assistant button with something broken: the same, and then the view.
    ui.ha_page.borrow_mut().attention = true;
    assert!(ui.link_instead_of_home_assistant());
    assert!(ui.ha_page.borrow().wanted);
    assert_eq!(asked(), [SetupCmd::Repair]);
    // Asked while a check by itself runs: after it.
    ui.ha_page.borrow_mut().asked = false;
    w.ha().invoke_ha_fix();
    assert_eq!(asked(), []);
    events.send(SetupEvent::Busy(false)).unwrap();
    ui.poll_ha();
    assert_eq!(asked(), [SetupCmd::Repair]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The first-start pages' controls on a headless window: each one does what it says.
#[test]
fn first_start_controls_do_something() {
    use slint::Model;
    let dir = std::env::temp_dir().join(format!("home-companion-first-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prepared =
        crate::ui::renderer::prepare_fb(crate::ui::renderer::Kind::Headless, Path::new(""), 0)
            .unwrap();
    let character = Rc::new(character::load(&character::repo_characters().join("alfred")).unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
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
        setup_at_start: true,
        can_suspend: false,
        first_start: crate::settings::FirstStart {
            language: true,
            home_assistant: true,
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
    let w = &ui.screen;
    // A device that cannot be suspended: no Suspend in Settings.
    assert!(!w.settings().get_suspend_shown());
    // The welcome page first, with every locale.
    assert_eq!(w.get_page(), "welcome");
    assert!(w.setup().get_welcome_rows().row_count() >= 2);
    assert!(w.setup().get_welcome_title().contains("Benvenuto"));
    // A language: applied, told to the core (which saves it and switches the reflexes),
    // then Home Assistant's page, searching at once.
    w.settings().invoke_language_chosen("it".into());
    assert_eq!(w.settings().get_language_name(), "Italiano");
    assert!(
        rx.try_iter()
            .any(|e| matches!(e, CoreEvent::Ui(UiEvent::Language(ref c)) if c == "it"))
    );
    assert_eq!(w.get_page(), "find-ha");
    assert_eq!(w.setup().get_find_state(), "searching");
    // A search's outcome shows rows; "Search again" searches again.
    ui.find.borrow_mut().take();
    let rows = vec![("Home".to_string(), "http://192.0.2.10:8123".to_string())];
    w.set_find("found", &rows, "");
    w.setup().invoke_find_search();
    assert_eq!(w.setup().get_find_state(), "searching");
    // A pick: saved for the next start, "saving" on screen.
    w.setup().invoke_find_pick("http://192.0.2.10:8123".into());
    let s = Settings::in_dir(&dir);
    assert_eq!(s.ha_url().as_deref(), Some("http://192.0.2.10:8123"));
    assert_eq!(w.setup().get_find_state(), "saving");
    assert!(w.update().get_restart_shown());
    assert_eq!(
        w.update().get_restart_text(),
        "Mi riavvio per collegarmi a questo Home Assistant…"
    );
    assert_eq!(w.update().get_restart_seconds(), 5);
    ui.restart_off();
    assert!(!w.update().get_restart_shown());
    // "Later": not again at start; a pick afterwards brings the link page back.
    w.setup().invoke_setup_later();
    assert!(s.setup_later());
    w.setup().invoke_find_pick("http://192.0.2.11:8123".into());
    assert!(!s.setup_later());
    assert_eq!(s.ha_url().as_deref(), Some("http://192.0.2.11:8123"));
    ui.restart_off();
    // Settings → how readily he answers to his name: normal at first, one step at a time,
    // never past the ends; each step told to the core (which saves it and applies it).
    assert_eq!(w.get_wake_step(), 0);
    let _ = rx.try_iter().count();
    w.settings().invoke_wake_step_changed(1);
    assert_eq!(w.get_wake_step(), 1);
    w.settings().invoke_wake_step_changed(5);
    assert_eq!(w.get_wake_step(), 1, "clamped");
    w.settings().invoke_wake_step_changed(-1);
    assert_eq!(w.get_wake_step(), -1);
    let sent: Vec<WakeSensitivity> = rx
        .try_iter()
        .filter_map(|e| match e {
            CoreEvent::Ui(UiEvent::WakeSensitivity(s)) => Some(s),
            _ => None,
        })
        .collect();
    assert_eq!(
        sent,
        [
            WakeSensitivity::More,
            WakeSensitivity::More,
            WakeSensitivity::Less
        ]
    );
    // Settings → the listening sound: automatic at first, the core is told each step.
    assert_eq!(w.get_listen_step(), 1);
    w.settings().invoke_listen_step_changed(2);
    assert_eq!(w.get_listen_step(), 2);
    w.settings().invoke_listen_step_changed(3);
    assert_eq!(w.get_listen_step(), 2, "clamped");
    w.settings().invoke_listen_step_changed(0);
    let sent: Vec<ListenSound> = rx
        .try_iter()
        .filter_map(|e| match e {
            CoreEvent::Ui(UiEvent::ListenSound(s)) => Some(s),
            _ => None,
        })
        .collect();
    use ListenSound::{Always, Never};
    assert_eq!(sent, [Never, Never, Always]);
    // Settings → Language and voice → Conversation mode: off at first; the switch shows it, tells the core and
    // writes it.
    assert!(!w.get_conversation_mode());
    w.settings().invoke_conversation_mode_changed(true);
    assert!(w.get_conversation_mode());
    w.settings().invoke_conversation_mode_changed(false);
    let sent: Vec<bool> = rx
        .try_iter()
        .filter_map(|e| match e {
            CoreEvent::Ui(UiEvent::ConversationMode(on)) => Some(on),
            _ => None,
        })
        .collect();
    assert_eq!(sent, [true, false]);
    // … and how many times in a row: three at first, one at a time, never past the ends.
    assert_eq!(w.get_conversation_max(), 3);
    w.settings().invoke_conversation_max_changed(4);
    assert_eq!(w.get_conversation_max(), 4);
    w.settings().invoke_conversation_max_changed(0);
    assert_eq!(w.get_conversation_max(), 1, "clamped");
    w.settings().invoke_conversation_max_changed(11);
    assert_eq!(w.get_conversation_max(), 10, "clamped");
    let sent: Vec<u32> = rx
        .try_iter()
        .filter_map(|e| match e {
            CoreEvent::Ui(UiEvent::ConversationMax(n)) => Some(n),
            _ => None,
        })
        .collect();
    assert_eq!(sent, [4, 1, 10]);
    drop(ui);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The link page goes back to the search: the Home Assistant picked was the wrong one, moved,
/// or cannot be used. Not when its address is the configuration's, nor once linked.
#[test]
fn the_link_page_searches_again() {
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir) = headless_ui("setup-search");
    let w = &ui.screen;
    let tap = || {
        // The band's middle button.
        let position = slint::LogicalPosition::new(830.0, 708.0);
        let button = PointerEventButton::Left;
        w.window()
            .dispatch_event(WindowEvent::PointerMoved { position });
        w.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        w.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    w.set_page("setup");
    assert_eq!(w.get_page(), "setup", "an address is there");
    w.set_setup_search(false);
    tap();
    assert_eq!(w.get_page(), "setup", "the configuration's address");
    w.set_setup_search(true);
    w.set_setup_link(None, "", true);
    tap();
    assert_eq!(w.get_page(), "setup", "linked");
    w.set_setup_link(None, "", false);
    tap();
    assert_eq!(w.get_page(), "find-ha");
    assert_eq!(w.setup().get_find_state(), "searching");
    // An https address (saved before, or the configuration's) is not blamed on the network.
    assert_eq!(cannot_link("https://ha.example"), "setup_https");
    assert_eq!(cannot_link("http://ha.example:8123"), "setup_cannot");
    drop(ui);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn welcome_title_joins_each_word_once() {
    assert_eq!(
        welcome_title(["Welcome", "Benvenuto"].into_iter()),
        "Welcome · Benvenuto"
    );
    assert_eq!(
        welcome_title(["Welcome", "", "Welcome"].into_iter()),
        "Welcome"
    );
}

#[test]
fn find_view_per_outcome() {
    let w = |k: &str| k.to_string() + " {error}";
    let found = Outcome::Found(vec![Found {
        name: "Home".into(),
        url: "http://192.0.2.10:8123".into(),
        https: None,
        guessed: true,
    }]);
    let (st, rows, line) = find_view(&found, &w);
    assert_eq!((st, line.as_str()), ("found", ""));
    assert_eq!(
        rows,
        vec![("Home".to_string(), "http://192.0.2.10:8123".to_string())]
    );
    // One that speaks https only is shown with the reason it cannot be picked.
    let https = Outcome::Found(vec![Found {
        name: "Home".into(),
        url: "https://ha.example:8123".into(),
        https: Some("https://ha.example:8123".into()),
        guessed: true,
    }]);
    let (st, rows, line) = find_view(&https, &w);
    assert_eq!(
        (st, rows.len(), line.as_str()),
        ("found", 1, "setup_https {error}")
    );
    assert_eq!(
        find_view(&Outcome::Found(vec![]), &w).2,
        "find_none_text {error}"
    );
    assert_eq!(
        find_view(&Outcome::NotInstalled, &w).2,
        "find_missing {error}"
    );
    let (st, rows, line) = find_view(&Outcome::Failed("x".into()), &w);
    assert_eq!(
        (st, rows.len(), line.as_str()),
        ("none", 0, "find_failed x")
    );
}

/// Settings → Language and voice → Memory: on at first; the switch is in the file at once (the
/// brain is told from there), the setup has the tools read again, and the memories' page and tile
/// say it in place of the list.
#[test]
fn the_memory_switch() {
    use crate::ha::setup::{Setup, SetupCmd};
    let (ui, dir, _rx) = headless_ui_rx("memory-switch");
    let (setup, cmds, _events) = Setup::by_hand();
    ui.set_ha_setup(setup);
    let asked = || cmds.try_iter().filter(|c| *c == SetupCmd::Tools).count();
    let w = &ui.screen;
    {
        let mut d = ui.desk.borrow_mut();
        d.memories.present = true;
        d.memories.tile = "6".into();
    }
    ui.show_memories();
    assert!(w.settings().get_memory_on());
    assert_eq!(w.brain().get_memories_off(), "");
    assert_eq!(w.settings().get_tile_memories(), "6");
    w.settings().invoke_memory_toggled(false);
    assert!(!w.settings().get_memory_on());
    assert!(!Settings::in_dir(&dir).memory(), "written at once");
    assert_eq!(asked(), 1);
    let off = ui.locale.borrow().text("memories_off").to_string();
    assert_eq!(w.brain().get_memories_off(), off.as_str());
    assert_eq!(w.settings().get_tile_memories(), off.as_str());
    w.settings().invoke_memory_toggled(true);
    assert!(Settings::in_dir(&dir).memory());
    assert_eq!(asked(), 1);
    assert_eq!(w.brain().get_memories_off(), "");
    assert_eq!(w.settings().get_tile_memories(), "6");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Another assistant on the device: its row, the character's own AI and voice not shown meanwhile;
/// chosen before the setup it is only kept; not to be chosen with "only its own room" on.
#[test]
fn another_assistant_is_chosen_on_the_home_assistant_page() {
    use crate::ha::setup::{Choice, Choices, Pick, Setup, SetupCmd, SetupEvent};
    use slint::Model as _;
    let pick = |id: &str, name: &str| Pick {
        id: id.into(),
        name: name.into(),
    };
    let of = |assistant: &str, name: &str| Choices {
        assistant: vec![pick("", ""), pick("p1", "Jarvis")],
        assistant_name: name.into(),
        ai: vec![pick("a", "Gemini"), pick("b", "Claude")],
        stt: vec![pick("s1", "Cloud"), pick("s2", "Whisper")],
        current: Choice {
            assistant: assistant.into(),
            ai: "b".into(),
            stt: "s1".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let kinds = |c: &Choices| -> Vec<(String, String)> {
        let rows = ha_picks(c, |k| format!("[{k}]"));
        rows.into_iter().map(|(k, _, now)| (k, now)).collect()
    };
    let own = ("assistant".to_string(), "[ha_choice_assistant_own]".into());
    assert_eq!(kinds(&of("", ""))[0], own);
    assert_eq!(kinds(&of("", "")).len(), 3);
    let jarvis = [("assistant".to_string(), "Jarvis".to_string())];
    assert_eq!(kinds(&of("p1", "Jarvis")), jarvis);
    // Deleted in Home Assistant, nothing else to choose: still there, to go back.
    let mut gone = of("p9", "Jarvis");
    gone.assistant.truncate(1);
    assert_eq!(kinds(&gone), jarvis);

    let (ui, dir, _rx) = headless_ui_rx("ha-assistant");
    let w = &ui.screen;
    ui.end_loading();
    ui.ha_linked.set(true);
    let (setup, cmds, events) = Setup::by_hand();
    ui.set_ha_setup(setup);
    let asked = || -> Vec<SetupCmd> { cmds.try_iter().filter(|c| *c != SetupCmd::Usage).collect() };
    let choose = SetupCmd::Choose("assistant".into(), "p1".into());
    let tell = |c: Choices| {
        events.send(SetupEvent::Choices(Box::new(c))).unwrap();
        ui.poll_ha();
    };
    tell(of("", ""));
    asked();
    w.ha().invoke_ha_pick("assistant".into());
    assert_eq!(w.get_page(), "ha-pick");
    let rows = w.ha().get_ha_pick_rows();
    assert_eq!(
        rows.row_data(0).unwrap().name,
        "Alfred (made for this device)"
    );
    assert!(rows.row_data(0).unwrap().on);
    // Before the setup: kept, no run of it.
    w.ha().invoke_ha_picked("p1".into());
    assert_eq!(asked(), std::slice::from_ref(&choose));
    assert!(!w.ha().get_ha_busy());
    // Afterwards: the setup puts it on the satellite.
    crate::ha::setup::State {
        configured: true,
        ..Default::default()
    }
    .save(&dir.join(crate::ha::setup::STATE_FILE))
    .unwrap();
    w.ha().invoke_ha_pick("assistant".into());
    w.ha().invoke_ha_picked("p1".into());
    assert_eq!(asked(), [choose]);
    assert!(w.ha().get_ha_busy());

    events.send(SetupEvent::Busy(false)).unwrap();
    tell(of("", ""));
    assert!(!w.ha().get_assistant_fixed());
    super::room_lock_ui::tests::turned_on(&ui);
    ui.render_ha();
    assert!(w.ha().get_assistant_fixed());
    w.set_page("home");
    w.ha().invoke_ha_pick("assistant".into());
    assert_eq!(w.get_page(), "home", "it opens nothing");
    let _ = std::fs::remove_dir_all(&dir);
}
