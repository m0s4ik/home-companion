// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::brain_ui::memory_answer;
use super::brain_ui::{memories_tile, memory_lines};
use super::control_ui::usage_view;
use super::figure::home_look_of;
use super::figure::{CORD_CLIPS, HomeMoment, home_state_of};
use super::ha_ui::ha_picks;
use super::home_ui::city_as_weather;
use super::link_ui::cannot_link;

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
    assert_eq!(memories_tile(&l, "6 ricordi", 0), "6 ricordi");
    assert_eq!(memories_tile(&l, "6 ricordi", 2), "2 da confermare");
}
use crate::ha::discover::{Found, Outcome};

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
    assert!(!super::super::webview::present());
    ui.ha_linked.set(true);
    w.set_page("home".into());
    // Home Assistant answers and nothing is to fix (its own page comes first otherwise).
    ui.link_state.set(ha_ui::Link::Fine);
    w.invoke_home_assistant_clicked();
    assert_eq!(w.get_page(), "board");
    w.set_page("home".into());
    ui.ha_linked.set(false);
    w.invoke_home_assistant_clicked();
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
        SetupEvent::Choices(Choices {
            model: Some(Box::new(m)),
            ..Default::default()
        })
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
    w.set_page("ha".into());
    tell(vec![ok(), model(hidden()), SetupEvent::Busy(false)]);
    let row = w.get_ha_picks().row_data(0).unwrap();
    assert_eq!(
        (row.label.as_str(), row.value.as_str()),
        ("Model", "Recommended by Home Assistant")
    );
    let _ = asked();
    w.invoke_ha_pick("model".into());
    assert_eq!(w.get_page(), "ha-pick");
    assert_eq!(asked(), [SetupCmd::Models]);
    assert!(w.get_ha_pick_hint().starts_with("Asking"));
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
    assert_eq!(w.get_ha_pick_rows().row_count(), 2);
    // A check meanwhile does not take the list away.
    tell(vec![model(hidden())]);
    assert_eq!(w.get_ha_pick_rows().row_count(), 2);

    // The one in use: nothing to do.
    w.invoke_ha_picked(RECOMMENDED.into());
    assert_eq!(asked(), []);
    w.invoke_ha_pick("model".into());
    assert_eq!(asked(), [], "the list is there");
    w.set_page("ha".into());
    let _ = asked();
    w.invoke_ha_picked("new".into());
    assert_eq!(asked(), [SetupCmd::Choose("model".into(), "new".into())]);
    assert!(w.get_ha_popup() && w.get_ha_step().contains("NEW"));
    let _ = rx.try_iter().count();
    tell(vec![
        SetupEvent::Failed("ha_failed_model\u{1f}model_not_supported".into()),
        ok(),
        SetupEvent::Busy(false),
    ]);
    assert!(w.get_ha_line().contains("model_not_supported"));
    assert!(!w.get_ha_busy() && !w.get_ha_done());
    assert!(!ui.ha_page.borrow().tried);
    let said = |e| matches!(e, CoreEvent::Ui(UiEvent::Say(_)));
    assert!(!rx.try_iter().any(said));

    // Done: as after any other choice.
    w.invoke_ha_dismiss();
    w.invoke_ha_pick("model".into());
    w.set_page("ha".into());
    w.invoke_ha_picked("new".into());
    tell(vec![ok(), SetupEvent::Busy(false)]);
    assert!(w.get_ha_done());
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
        SetupEvent::Choices(Choices {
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
        })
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
        w.invoke_ha_pick("model".into());
        w.invoke_ha_picked("new".into());
    };
    let refused = || SetupEvent::Failed("ha_failed_model\u{1f}not_supported".into());

    w.set_page("ha".into());
    run(&check, vec![row(Level::Ok, "ha_agent_ok"), model(false)]);
    let _ = (asked(), words());
    // The check of the page, still at work when the model is picked.
    ui.ha_page_opened();
    tell(vec![
        SetupEvent::Started(check.clone()),
        SetupEvent::Busy(true),
    ]);
    pick();
    w.set_page("ha".into());
    ui.ha_page_opened();
    tell(vec![SetupEvent::Busy(false)]);
    let sent = asked();
    assert_eq!(sent.last(), Some(&choose), "{sent:?}");
    // Another check that was on its way before the choice.
    run(&check, vec![row(Level::Ok, "ha_agent_ok")]);
    assert!(!w.get_ha_done() && w.get_ha_popup(), "not tried yet");
    assert_eq!(words(), Vec::<String>::new());
    run(&choose, vec![refused(), row(Level::Ok, "ha_agent_ok")]);
    assert!(w.get_ha_line().contains("not_supported"));
    assert!(!w.get_ha_done() && !w.get_ha_busy());
    assert_eq!(words(), Vec::<String>::new());
    w.invoke_ha_dismiss();

    // A failed check before it is not its failure.
    pick();
    run(
        &check,
        vec![SetupEvent::Failed("ha_failed\u{1f}gone".into())],
    );
    run(&choose, vec![row(Level::Ok, "ha_agent_ok")]);
    assert!(w.get_ha_done() && w.get_ha_line().is_empty());
    assert_eq!(words(), ["All set."]);

    // Changed, with something else to fix as before: said, and it is not "all set".
    w.invoke_ha_dismiss();
    pick();
    run(&choose, vec![row(Level::Bad, "ha_mcp_missing")]);
    assert!(!w.get_ha_done() && !w.get_ha_busy());
    assert!(words()[0].starts_with("The model is changed"));

    // The list of the models: awaited until its own run is over, and then said not to have come.
    tell(vec![SetupEvent::Choices(Choices::default())]);
    run(&check, vec![model(true)]);
    let _ = asked();
    w.invoke_ha_pick("model".into());
    assert_eq!(asked(), [SetupCmd::Models]);
    run(&check, vec![model(true)]);
    assert!(w.get_ha_pick_hint().starts_with("Asking"));
    run(&SetupCmd::Models, Vec::new());
    let hint = w.get_ha_pick_hint();
    assert!(hint.contains("did not give the list"), "{hint}");
    // Opened again, asked again.
    w.invoke_ha_pick("model".into());
    assert_eq!(asked(), [SetupCmd::Models]);
    assert!(w.get_ha_pick_hint().starts_with("Asking"));
    run(&SetupCmd::Models, vec![model(false)]);
    assert_eq!(slint::Model::row_count(&w.get_ha_pick_rows()), 2);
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
    w.set_page("ha".into());
    events
        .send(SetupEvent::Choices(Choices {
            room: vec![Pick {
                id: "kitchen".into(),
                name: "Kitchen".into(),
            }],
            ..Default::default()
        }))
        .unwrap();
    ui.poll_ha();
    assert_eq!(w.get_page(), "ha-pick");
    // Nobody there: home by itself, and "Set up" asks again, once.
    ui.room_left();
    w.set_page("ha".into());
    let _ = asked();
    w.invoke_ha_check();
    assert_eq!(w.get_page(), "ha-pick");
    assert_eq!(asked(), []);

    // Left without a choice, "Set up" again: the plain name is wanted.
    w.set_page("ha".into());
    let _ = asked();
    w.invoke_ha_check();
    assert_eq!(asked(), [SetupCmd::Repair]);
    assert!(ui.settings.as_ref().unwrap().room_left_out());
    ui.settings.as_ref().unwrap().save_room_left_out(false);
    // Started some other way: the setup sends back to the room, without a word.
    events.send(SetupEvent::Busy(true)).unwrap();
    events.send(SetupEvent::AskRoom).unwrap();
    events.send(SetupEvent::Busy(false)).unwrap();
    ui.poll_ha();
    assert_eq!(w.get_page(), "ha-pick");
    assert!(!w.get_ha_busy());

    w.invoke_ha_picked("kitchen".into());
    assert_eq!(asked(), [SetupCmd::Choose("room".into(), "kitchen".into())]);
    w.set_page("ha".into());
    events.send(SetupEvent::Busy(true)).unwrap();
    events
        .send(SetupEvent::Renamed("Alfred Kitchen".into()))
        .unwrap();
    ui.poll_ha();
    let _ = rx.try_iter().count();
    w.invoke_ha_check();
    ui.poll_ha();
    assert_eq!(asked(), [], "nothing more with the old name");
    // The notice, over the page: why, and a countdown; not the setup's own pop-up under it.
    assert!(w.get_ha_busy() && !w.get_ha_popup());
    assert!(w.get_restart_shown());
    assert_eq!(
        w.get_restart_text(),
        "Now called \"Alfred Kitchen\". Restarting to take the new name…"
    );
    assert_eq!(w.get_restart_seconds(), 5);
    let now = Instant::now();
    assert!(!ui.tick_restart(now + Duration::from_secs(3)));
    assert_eq!(w.get_restart_seconds(), 2);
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
    assert!(!w.get_restart_shown());
    ui.update_restart_check(&st("installing", 5), 1001);
    assert!(w.get_restart_shown());
    assert_eq!(
        w.get_restart_text(),
        "Version 1.2.3 is installed. Restarting to use it…"
    );
    assert_eq!(w.get_restart_seconds(), 4);
    assert!(ui.house_overlay(1.0, 1.0), "over Home Assistant's view too");
    let now = Instant::now();
    assert!(!ui.tick_restart(now + RESTART_IN), "not the body's restart");
    assert!(w.get_restart_shown());
    ui.update_restart_check(&st("rolled-back", 0), 1008);
    assert!(!w.get_restart_shown());
    ui.update_restart_check(&st("installing", 5), 1001);
    assert!(!ui.tick_restart(now + Duration::from_secs(60)));
    assert!(!w.get_restart_shown(), "it never came");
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
    assert!(w.get_starting());
    assert_eq!(
        w.get_phrase_starting(),
        "Restarted: going on from where we were…"
    );
    ui.ha_linked.set(true);
    let (setup, cmds, events) = Setup::by_hand();
    ui.set_ha_setup(setup);
    ui.resume_ha();
    assert!(!w.get_starting());
    assert_eq!(w.get_page(), "ha");
    assert!(!ui.settings.as_ref().unwrap().ha_resume(), "once");
    events
        .send(SetupEvent::Choices(Choices {
            room: vec![Pick {
                id: "kitchen".into(),
                name: "Kitchen".into(),
            }],
            current: Choice {
                room: "kitchen".into(),
                ..Default::default()
            },
            ..Default::default()
        }))
        .unwrap();
    ui.poll_ha();
    assert_eq!(w.get_page(), "ha", "the room is known");
    let _ = cmds.try_iter().count();
    w.invoke_ha_check();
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
        let c = w.get_cards().row_data(0);
        c.map(|c| c.title.to_string()).unwrap_or_default()
    };

    // Away: the scene and today's card.
    ui.show(Phase::Offline);
    assert_eq!(card(), "Home Assistant is not answering");
    assert!(w.get_offline() && ui.view.get() == Phase::Offline);
    // It is back, its integrations are starting: nothing to say yet.
    ui.hub_link(true);
    assert_eq!((card().as_str(), ui.view.get()), ("", Phase::Home));
    assert!(!w.get_offline());
    // It does not find the satellite.
    ui.hub_up
        .set(Instant::now().checked_sub(Duration::from_secs(60)));
    ui.tick_link(Instant::now());
    assert_eq!(card(), "Home Assistant cannot find Alfred");
    assert_eq!(ui.view.get(), Phase::Home, "not the scene of an absence");

    // The card: the page, repairing already, once.
    w.invoke_ha_fix();
    assert_eq!(asked(), [SetupCmd::Repair]);
    ui.on_page("ha");
    assert_eq!(asked(), []);
    assert_eq!(w.get_page(), "ha");
    assert!(w.get_ha_busy() && w.get_ha_popup());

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
    assert_eq!(w.get_ha_summary_title(), "One thing needs fixing");
    assert!(w.get_ha_summary_text().starts_with("I tried"));
    let why = w.get_ha_urgent().row_data(0).unwrap();
    assert!(why.detail.contains("192.0.2.99"), "{}", why.detail);
    assert_eq!(w.get_ha_rows().row_count(), 1);
    assert!(w.get_ha_to_repair() && !w.get_ha_done());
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
    w.invoke_ha_check();
    assert_eq!(asked(), [SetupCmd::Repair]);
    events
        .send(SetupEvent::Rows(vec![row(Level::Ok, "ha_wyoming_moved")]))
        .unwrap();
    events.send(SetupEvent::Attention(false)).unwrap();
    events.send(SetupEvent::Busy(false)).unwrap();
    ui.poll_ha();
    assert_eq!(w.get_ha_summary_title(), "All set");
    assert!(w.get_ha_done() && !w.get_ha_to_repair());
    assert_eq!(w.get_ha_urgent().row_count(), 0);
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
    w.invoke_ha_fix();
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
    let prepared = super::super::renderer::prepare_fb(
        super::super::renderer::Kind::Headless,
        Path::new(""),
        0,
    )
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
        brain: dir.join("brain.sock"),
    };
    let ui = Ui::new(prepared.screen, character, opts, tx).unwrap();
    let w = &ui.screen;
    // A device that cannot be suspended: no Suspend in Settings.
    assert!(!w.get_suspend_shown());
    // The welcome page first, with every locale.
    assert_eq!(w.get_page(), "welcome");
    assert!(w.get_welcome_rows().row_count() >= 2);
    assert!(w.get_welcome_title().contains("Benvenuto"));
    // A language: applied, told to the core (which saves it and switches the reflexes),
    // then Home Assistant's page, searching at once.
    w.invoke_language_chosen("it".into());
    assert_eq!(w.get_language_name(), "Italiano");
    assert!(
        rx.try_iter()
            .any(|e| matches!(e, CoreEvent::Ui(UiEvent::Language(ref c)) if c == "it"))
    );
    assert_eq!(w.get_page(), "find-ha");
    assert_eq!(w.get_find_state(), "searching");
    // A search's outcome shows rows; "Search again" searches again.
    ui.find.borrow_mut().take();
    let rows = vec![("Home".to_string(), "http://192.0.2.10:8123".to_string())];
    w.set_find("found", &rows, "");
    w.invoke_find_search();
    assert_eq!(w.get_find_state(), "searching");
    // A pick: saved for the next start, "saving" on screen.
    w.invoke_find_pick("http://192.0.2.10:8123".into());
    let s = Settings::in_dir(&dir);
    assert_eq!(s.ha_url().as_deref(), Some("http://192.0.2.10:8123"));
    assert_eq!(w.get_find_state(), "saving");
    assert!(w.get_restart_shown());
    assert_eq!(
        w.get_restart_text(),
        "Mi riavvio per collegarmi a questo Home Assistant…"
    );
    assert_eq!(w.get_restart_seconds(), 5);
    ui.restart_off();
    assert!(!w.get_restart_shown());
    // "Later": not again at start; a pick afterwards brings the link page back.
    w.invoke_setup_later();
    assert!(s.setup_later());
    w.invoke_find_pick("http://192.0.2.11:8123".into());
    assert!(!s.setup_later());
    assert_eq!(s.ha_url().as_deref(), Some("http://192.0.2.11:8123"));
    ui.restart_off();
    // Settings → how readily he answers to his name: normal at first, one step at a time,
    // never past the ends; each step told to the core (which saves it and applies it).
    assert_eq!(w.get_wake_step(), 0);
    let _ = rx.try_iter().count();
    w.invoke_wake_step_changed(1);
    assert_eq!(w.get_wake_step(), 1);
    w.invoke_wake_step_changed(5);
    assert_eq!(w.get_wake_step(), 1, "clamped");
    w.invoke_wake_step_changed(-1);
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
    // Settings → conversation mode: off at first; the switch shows it, tells the core and
    // writes it.
    assert!(!w.get_conversation_mode());
    w.invoke_conversation_mode_changed(true);
    assert!(w.get_conversation_mode());
    w.invoke_conversation_mode_changed(false);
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
    w.invoke_conversation_max_changed(4);
    assert_eq!(w.get_conversation_max(), 4);
    w.invoke_conversation_max_changed(0);
    assert_eq!(w.get_conversation_max(), 1, "clamped");
    w.invoke_conversation_max_changed(11);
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

/// The intercom's buttons pressed from the remote screen: none that opens the room's
/// microphone, from its widget or from a message's window; what only listens or closes, yes.
#[test]
fn the_remote_screen_never_opens_the_intercoms_microphone() {
    use crate::intercom::{Button, Cmd, Press, Shown, View};
    let (ui, dir, rx) = headless_ui_rx("remote-intercom");
    let w = &ui.screen;
    let sent = || -> Vec<Cmd> {
        rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Ui(UiEvent::Intercom(c)) => Some(c),
                _ => None,
            })
            .collect()
    };
    let press = || {
        for (action, room) in [
            ("call", "Kitchen"),
            ("message", "Kitchen"),
            ("all", ""),
            ("reply", ""),
            ("listen", ""),
        ] {
            w.invoke_intercom_action(action.into(), room.into());
        }
        ui.apply(UiCommand::Intercom(Some(View {
            shown: Shown::Message {
                heard: true,
                again: true,
            },
            name: "Kitchen".into(),
        })));
        w.invoke_intercom_answered(true);
        w.invoke_intercom_answered(false);
        w.invoke_intercom_closed();
    };
    ui.press_starts(true);
    press();
    // The widget's Listen, the window's Repeat (it only plays) and its cross.
    let listen = Cmd::Press(Press::Listen);
    let (again, close) = (Cmd::Button(Button::No), Cmd::Button(Button::Close));
    assert_eq!(sent(), [listen, again, close]);
    // The finger of someone in the room: all of them.
    ui.press_starts(false);
    press();
    assert_eq!(sent().len(), 8);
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
    w.set_page("setup".into());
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
    assert_eq!(w.get_find_state(), "searching");
    // An https address (saved before, or the configuration's) is not blamed on the network.
    assert_eq!(cannot_link("https://ha.example"), "setup_https");
    assert_eq!(cannot_link("http://ha.example:8123"), "setup_cannot");
    drop(ui);
    let _ = std::fs::remove_dir_all(&dir);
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
            .get_cards()
            .iter()
            .find(|c| c.kind == "music")
            .expect("the music's card");
        assert_eq!(card.paused, !playing);
        assert_eq!(ui.screen.get_music_paused(), !playing);
    }
    drop(ui);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The mirror's swipe home from the home button's edge exists only while mirroring: with the
/// edge on the right it was a 36 px strip at x >= 1244 on every page, which took every touch
/// there (a swipe from the right edge of any page went home).
#[test]
fn the_mirrors_edge_swipe_only_while_mirroring() {
    use super::super::webview::CasaScreen as _;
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
        w.set_page(page.into());
        drag((1270.0, 400.0), (1000.0, 400.0));
        assert_eq!(w.get_page(), page, "a swipe from the right edge of {page}");
    }
    // The mirror's own swipe in from the home button's edge still goes home.
    w.set_mirror(true, "Phone", 1280, 800);
    w.set_page("mirror".into());
    drag((1270.0, 400.0), (1000.0, 400.0));
    assert_eq!(w.get_page(), "home", "the mirror's edge swipe");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The board follows the finger: pulled in from the home's edge, across its pages and out
/// to the right from its first page. Let go short of a quarter of the screen (slowly), it
/// springs back; past it, it goes on. A drag that starts on a tile never taps it.
#[test]
fn the_board_follows_the_finger() {
    use super::super::webview::CasaScreen as _;
    use slint::LogicalPosition;
    use slint::Model;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir) = headless_ui("board-drag");
    let w = &ui.screen;
    let (hub, cmds) = std::sync::mpsc::channel();
    *ui.hub_tx.borrow_mut() = Some(hub);
    ui.show_demo_board(1);
    w.casa_set_edge("bottom");
    let button = PointerEventButton::Left;
    let tick = |ms: u64| {
        std::thread::sleep(Duration::from_millis(ms));
        slint::platform::update_timers_and_animations();
    };
    let at = |p: (f32, f32)| LogicalPosition::new(p.0, p.1);
    // Down, eight moves, `hold` ms still, then up (a slow drag is no flick).
    let press = |from: (f32, f32), to: (f32, f32)| {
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
    };
    let lift = |to: (f32, f32)| {
        w.window().dispatch_event(WindowEvent::PointerReleased {
            position: at(to),
            button,
        });
    };
    let slow = |from: (f32, f32), to: (f32, f32)| {
        press(from, to);
        tick(300);
        lift(to);
    };
    let calls = || {
        cmds.try_iter()
            .filter(|c| matches!(c, HubCmd::Call { .. }))
            .count()
    };
    w.set_page("home".into());
    tick(450);
    // From the home's edge: under the finger while it moves.
    press((1265.0, 400.0), (1065.0, 400.0));
    assert!(w.get_board_finger());
    assert_eq!(w.get_board_pull(), 200.0);
    assert_eq!(w.get_page(), "home");
    tick(300);
    lift((1065.0, 400.0));
    assert_eq!(w.get_page(), "home", "200 px, slowly: back");
    assert!(!w.get_board_finger());
    assert_eq!(w.get_board_pull(), 0.0);
    tick(450);
    slow((1265.0, 400.0), (865.0, 400.0));
    assert_eq!(w.get_page(), "board", "400 px: in");
    tick(450);
    let _ = calls();
    // Across the pages, starting on a tile (the floor lamp).
    press((220.0, 340.0), (20.0, 340.0));
    assert_eq!(w.get_board_slide(), -200.0, "the pages follow the finger");
    tick(300);
    lift((20.0, 340.0));
    assert_eq!(w.get_board_slide(), 0.0, "200 px, slowly: back");
    tick(450);
    assert_eq!(
        (w.get_board_index(), w.get_board_title().as_str()),
        (0, "Living room")
    );
    slow((620.0, 340.0), (220.0, 340.0));
    assert_eq!(w.get_board_slide(), -1280.0, "on its way to the next page");
    tick(300);
    assert_eq!(w.get_board_slide(), 0.0);
    assert_eq!(
        (w.get_board_index(), w.get_board_title().as_str()),
        (1, "Night")
    );
    assert_eq!(
        w.get_board_prev_tiles().row_count(),
        15,
        "the first page beside it"
    );
    assert_eq!(w.get_board_next_tiles().row_count(), 0);
    assert_eq!(calls(), 0, "no tile tapped by a drag");
    // Past the last page: it only gives a little.
    press((620.0, 500.0), (220.0, 500.0));
    assert_eq!(w.get_board_slide(), -100.0);
    lift((220.0, 500.0));
    tick(450);
    assert_eq!(w.get_board_index(), 1);
    // Back to the first, then out to the right: a short one stays, a long one goes home.
    slow((220.0, 500.0), (620.0, 500.0));
    tick(450);
    assert_eq!(w.get_board_index(), 0);
    press((220.0, 500.0), (420.0, 500.0));
    assert_eq!(
        w.get_board_back(),
        200.0,
        "the page goes out with the finger"
    );
    assert_eq!(w.get_board_slide(), 0.0);
    tick(300);
    lift((420.0, 500.0));
    assert_eq!(w.get_page(), "board", "200 px, slowly: back in");
    assert_eq!(w.get_board_back(), 0.0);
    tick(450);
    slow((220.0, 500.0), (620.0, 500.0));
    assert_eq!(w.get_page(), "home", "400 px: home");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A page left alone goes home after a minute; the board stays, like Home Assistant's view.
#[test]
fn the_board_stays_when_left_alone() {
    let (ui, dir) = headless_ui("board-alone");
    let w = &ui.screen;
    let long_ago = Instant::now().checked_sub(PAGE_IDLE + Duration::from_secs(1));
    for (page, after) in [("more", "home"), ("board", "board")] {
        w.set_page(page.into());
        ui.desk.borrow_mut().touched = long_ago;
        ui.tick_clock();
        assert_eq!(w.get_page(), after, "{page} left alone");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The board's home button: shown by a touch on the board where Home Assistant's view's
/// rests, gone 4 s after the last touch; dragged, it rests on the nearest edge, saved for
/// the view too.
#[test]
fn the_boards_home_button() {
    use crate::ui::webview::{controls::Place, saved_place};
    let (ui, dir) = headless_ui("board-home");
    let w = &ui.screen;
    w.set_page("board".into());
    ui.wake(WakeSource::Touch);
    assert!(w.get_board_home_shown());
    let (x, y) = Place::default().xy();
    assert_eq!((w.get_board_home_x(), w.get_board_home_y()), (x, y));
    ui.tick_clock();
    assert!(
        w.get_board_home_shown(),
        "still there right after the touch"
    );
    ui.desk.borrow_mut().touched = Instant::now().checked_sub(Duration::from_secs(5));
    ui.tick_clock();
    assert!(!w.get_board_home_shown(), "gone after a while");
    ui.board_home_moved(30.0, 300.0);
    let p = saved_place(&dir);
    assert_eq!((p.edge.name(), p.offset), ("left", 300.0));
    assert_eq!((w.get_board_home_x(), w.get_board_home_y()), p.xy());
    // A touch on another page does not bring it.
    w.set_page("more".into());
    ui.wake(WakeSource::Touch);
    assert!(!w.get_board_home_shown());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A headless Ui on its own state directory, Home Assistant not linked, no first start.
/// The board on a real (headless) screen: replaced and saved, followed by the hub, a tap
/// sent at once and waiting for its state, a failure shown, a shutter asking first, a
/// level sent at most every 300 ms and when the finger lifts, and one question at a time
/// with the brain's.
/// The empty board explains itself the first time only.
#[test]
fn the_empty_boards_first_time() {
    let (ui, dir) = headless_ui("board-intro");
    let w = &ui.screen;
    w.set_page("board".into());
    ui.on_page("board");
    assert_eq!(w.get_dialog(), "board-intro");
    w.set_dialog("".into());
    ui.on_page("home");
    ui.on_page("board");
    assert_eq!(w.get_dialog(), "", "once");
    assert!(Settings::in_dir(&dir).board_intro_seen());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_board_with_tiles_needs_no_introduction() {
    let (ui, dir) = headless_ui("board-intro-tiles");
    let (b, ..) = board_ui::demo_board(false);
    assert!(ui.replace_board(b).is_empty());
    ui.on_page("board");
    assert_eq!(ui.screen.get_dialog(), "");
    assert!(!Settings::in_dir(&dir).board_intro_seen());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_boards_taps_levels_and_question() {
    use board_ui::Place;
    use slint::Model;
    let (ui, dir) = headless_ui("board");
    let w = &ui.screen;
    let (hub, cmds) = std::sync::mpsc::channel();
    *ui.hub_tx.borrow_mut() = Some(hub);
    let (b, states, curves) = board_ui::demo_board(false);
    ui.ha_curves.borrow_mut().extend(curves);
    assert!(ui.replace_board(b).is_empty());
    assert_eq!(Settings::in_dir(&dir).board().pages.len(), 2, "saved");
    assert!(w.get_board_handle());
    let want = cmds
        .try_iter()
        .filter_map(|c| match c {
            HubCmd::SetWidgets(w) => Some(w),
            _ => None,
        })
        .last()
        .unwrap();
    assert!(want.tiles.contains(&"cover.living_room".to_string()));
    assert_eq!(
        want.tile_curves,
        [
            "sensor.outdoor_temperature",
            "sensor.power",
            "sensor.indoor_humidity"
        ]
    );
    ui.apply_hub(HubMsg::Tiles(states));
    w.set_page("board".into());
    ui.render_board(false);
    assert_eq!(w.get_board_title(), "Living room");
    assert_eq!((w.get_board_index(), w.get_board_count()), (0, 2));
    let tile = |i: usize| w.get_board_tiles().row_data(i).unwrap();
    assert_eq!(w.get_board_tiles().row_count(), 15);
    assert_eq!(
        (tile(1).name.as_str(), tile(1).state.as_str()),
        ("Floor lamp", "on")
    );
    // A light: at once, then it waits for its state.
    ui.board_tap(Place::Page(0), 2);
    let sent = |cmds: &std::sync::mpsc::Receiver<HubCmd>| {
        cmds.try_iter()
            .filter_map(|c| match c {
                HubCmd::Call {
                    id,
                    domain,
                    service,
                    entity_id,
                    data,
                } => Some((id, format!("{domain}.{service}"), entity_id, data)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let calls = sent(&cmds);
    assert_eq!(calls.len(), 1);
    assert_eq!(
        (calls[0].1.as_str(), calls[0].2.as_str()),
        ("homeassistant.toggle", "light.ceiling")
    );
    assert_eq!(tile(2).state, "pending");
    // Refused by Home Assistant: the tile says so.
    ui.apply_hub(HubMsg::Called {
        id: calls[0].0,
        ok: false,
        error: Some("no".into()),
    });
    assert_eq!(
        (tile(2).state.as_str(), tile(2).status.as_str()),
        ("failed", "Didn't work")
    );
    // The shutter asks first; No does nothing, Yes sends it.
    ui.board_tap(Place::Page(0), 6);
    assert!(sent(&cmds).is_empty());
    assert!(w.get_ask_shown());
    assert_eq!(w.get_ask_text(), "Close Shutter?");
    assert_eq!(w.get_ask_names(), "Living room");
    assert!(!w.get_ask_icon_path().is_empty());
    ui.board_answer(true, "screen");
    assert!(!w.get_ask_shown());
    let calls = sent(&cmds);
    // What was asked ("Close …?"), not a toggle: a Yes after a wall switch closed it
    // does not open it.
    assert_eq!(
        (calls[0].1.as_str(), calls[0].2.as_str()),
        ("cover.close_cover", "cover.living_room")
    );
    // A level: the first value at once, the next within 300 ms waits, the finger's lift goes.
    ui.board_level(Place::Page(0), 0, 40, false);
    ui.board_level(Place::Page(0), 0, 45, false);
    ui.board_level(Place::Page(0), 0, 55, true);
    let calls = sent(&cmds);
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert_eq!(calls[0].3, json!({"brightness_pct": 40}));
    assert_eq!(calls[1].3, json!({"brightness_pct": 55}));
    // One question at a time: the brain's wins over a tile's, and a tile's waits for none.
    ui.board_tap(Place::Page(0), 6);
    assert!(w.get_ask_shown());
    ui.house.borrow_mut().confirm(
        9,
        "Open the valve?".into(),
        Vec::new(),
        now_unix() as i64 + 30,
        false,
        ui.now(),
    );
    ui.render_house();
    assert_eq!(w.get_ask_text(), "Open the valve?");
    assert_eq!(w.get_ask_icon_path(), "");
    assert!(ui.tile_board.borrow().ask.is_none(), "the tile's is a No");
    ui.board_tap(Place::Page(0), 6);
    assert!(
        ui.tile_board.borrow().ask.is_none(),
        "refused while the brain asks"
    );
    assert_eq!(w.get_ask_text(), "Open the valve?");
    assert!(sent(&cmds).is_empty());
    // Swiping across the pages.
    ui.house.borrow_mut().clear_question();
    ui.render_house();
    w.invoke_board_swiped(1);
    assert_eq!(w.get_board_title(), "Night");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The board reached with a finger on a real (headless) screen, as on the device: Home
/// Assistant's view hidden, its home button on the right edge, the normal and the compact
/// home. A swipe in from the home's right edge opens the board; there a tap on a tile, a
/// drag on a level's bar and a swipe to the right reach their handlers.
#[test]
fn the_board_by_touch_from_the_right_edge() {
    use super::super::webview::CasaScreen as _;
    use slint::LogicalPosition;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir) = headless_ui("board-touch");
    let w = &ui.screen;
    let (hub, cmds) = std::sync::mpsc::channel();
    *ui.hub_tx.borrow_mut() = Some(hub);
    ui.show_demo_board(1);
    assert!(w.get_board_handle());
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
    // The board's page slides in (400 ms): let it come to its place.
    let settle = || {
        std::thread::sleep(Duration::from_millis(450));
        slint::platform::update_timers_and_animations();
    };
    let calls = || {
        cmds.try_iter()
            .filter_map(|c| match c {
                HubCmd::Call { entity_id, .. } => Some(entity_id),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for edge in ["bottom", "right"] {
        w.casa_set_edge(edge);
        for compact in [false, true] {
            w.set_home_compact(compact);
            let case = format!("edge {edge}, compact {compact}");
            w.set_page("home".into());
            settle();
            // A swipe in from the right edge, even one starting on its outer half.
            for x in [1260.0, 1275.0] {
                w.set_page("home".into());
                settle();
                drag((x, 400.0), (1000.0, 400.0));
                assert_eq!(w.get_page(), "board", "{case}, from {x}");
            }
            settle();
            let _ = calls();
            // A tap on a tile (the floor lamp).
            drag((120.0, 340.0), (120.0, 340.0));
            assert_eq!(calls(), ["light.floor_lamp"], "{case}: tap");
            // A drag along a level's bar (the living room's lights, four cells of the
            // first row).
            drag((300.0, 200.0), (700.0, 200.0));
            assert!(
                calls().iter().any(|e| e == "light.living_room"),
                "{case}: level"
            );
            // A swipe to the right on the first page: back home.
            drag((500.0, 700.0), (800.0, 700.0));
            assert_eq!(w.get_page(), "home", "{case}: back");
            // A tap on the edge strip opens nothing.
            drag((1260.0, 500.0), (1260.0, 500.0));
            assert_eq!(w.get_page(), "home", "{case}: tap");
        }
    }
    // The mirror's own swipe in from the home button's edge (here the right one) goes home.
    w.set_mirror(true, "Phone", 1280, 800);
    w.set_page("mirror".into());
    settle();
    drag((1270.0, 400.0), (1000.0, 400.0));
    assert_eq!(w.get_page(), "home", "the mirror's edge swipe");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The done card's pop-up and its strip over Home Assistant's view take their touches: the
/// pop-up all of them (its Undo, its ✕, a tap around it), whichever window it comes from;
/// the strip where it is drawn, on a wider layout too.
#[test]
fn the_done_cards_touches_over_home_assistants_view() {
    let (ui, dir) = headless_ui("house-overlay");
    assert!(!ui.house_overlay(640.0, 400.0));
    let now = Instant::now();
    ui.house
        .borrow_mut()
        .changed(1, "Kitchen light: off".into(), true, now);
    assert!(ui.house.borrow().popup());
    for (x, y) in [(640.0, 480.0), (640.0, 60.0), (20.0, 780.0)] {
        assert!(ui.house_overlay(x, y), "the pop-up at {x}, {y}");
    }
    // Its window closed: the strip at the top, its own touches only.
    assert!(ui.house.borrow_mut().close_popup());
    assert!(ui.house_overlay(310.0, 60.0) && ui.house_overlay(970.0, 60.0));
    for (x, y) in [(640.0, 480.0), (300.0, 60.0), (980.0, 60.0), (640.0, 120.0)] {
        assert!(!ui.house_overlay(x, y), "beside the strip at {x}, {y}");
    }
    // The same question's window once it is done (a shutter after its yes).
    ui.house
        .borrow_mut()
        .confirm(2, "Close?".into(), Vec::new(), 100, false, 0.0);
    ui.house.borrow_mut().pending(2, 0);
    ui.house
        .borrow_mut()
        .changed(2, "Blind: closed".into(), true, now);
    ui.house
        .borrow_mut()
        .confirm_done(2, Some(true), "voice", Vec::new(), now);
    assert!(ui.house.borrow().ask.is_none() && ui.house.borrow().popup_from_ask());
    assert!(
        ui.house_overlay(640.0, 480.0),
        "the question's window, done"
    );
    // A panel wider than 16:10 (1600 logical pixels): the strip is centred there.
    ui.house.borrow_mut().close_popup();
    super::super::fit::set_layout_width(1600.0);
    let hits = [320.0, 470.0, 1130.0, 1140.0].map(|x| ui.house_overlay(x, 60.0));
    super::super::fit::set_layout_width(super::super::fit::LAYOUT_W);
    assert_eq!(hits, [false, true, true, false]);
    let _ = std::fs::remove_dir_all(dir);
}

/// The intercom's window over Home Assistant's view takes every touch, as its dialog does
/// anywhere else: its buttons, and a tap around a card that only tells, which closes it.
#[test]
fn the_intercoms_touches_over_home_assistants_view() {
    use crate::intercom::{Shown, View};
    let (ui, dir) = headless_ui("intercom-overlay");
    for shown in [
        Shown::Incoming,
        Shown::Theirs,
        Shown::Message {
            heard: false,
            again: true,
        },
        Shown::MissedCall,
    ] {
        ui.show_intercom(Some(&View {
            shown,
            name: "Kitchen".into(),
        }));
        for (x, y) in [(640.0, 480.0), (450.0, 520.0), (20.0, 780.0)] {
            assert!(ui.house_overlay(x, y), "{shown:?} at {x}, {y}");
        }
        ui.show_intercom(None);
        assert!(!ui.house_overlay(640.0, 480.0), "{shown:?} closed");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A finger on a level's bar keeps it while the board is drawn again under it (its own
/// calls, a state from Home Assistant): the last value goes, and its lift is no tap on the
/// icon (which would switch the light off).
#[test]
fn a_level_keeps_the_finger_while_its_board_changes() {
    use slint::platform::{PointerEventButton, WindowEvent};
    use slint::{LogicalPosition, Model as _};
    let (ui, dir) = headless_ui("board-drag");
    let w = &ui.screen;
    let (hub, cmds) = std::sync::mpsc::channel();
    *ui.hub_tx.borrow_mut() = Some(hub);
    ui.show_demo_board(1);
    w.set_page("board".into());
    ui.render_board(true);
    std::thread::sleep(Duration::from_millis(450));
    slint::platform::update_timers_and_animations();
    let _ = cmds.try_iter().count();
    let button = PointerEventButton::Left;
    let at = |x: f32| LogicalPosition::new(x, 200.0);
    let moved = |x: f32| {
        w.window()
            .dispatch_event(WindowEvent::PointerMoved { position: at(x) })
    };
    moved(300.0);
    w.window().dispatch_event(WindowEvent::PointerPressed {
        position: at(300.0),
        button,
    });
    for (i, x) in [350.0, 450.0, 550.0, 650.0, 700.0].into_iter().enumerate() {
        moved(x);
        // Home Assistant tells the light's new level meanwhile.
        let mut states = ui.tile_board.borrow().states.clone();
        states
            .by_id
            .get_mut("light.living_room")
            .unwrap()
            .brightness = Some(60.0 + i as f64);
        ui.board_states(states);
    }
    w.window().dispatch_event(WindowEvent::PointerReleased {
        position: at(700.0),
        button,
    });
    let calls: Vec<(String, i64)> = cmds
        .try_iter()
        .filter_map(|c| match c {
            HubCmd::Call {
                domain,
                service,
                entity_id,
                data,
                ..
            } => {
                assert_eq!(entity_id, "light.living_room");
                Some((
                    format!("{domain}.{service}"),
                    data["brightness_pct"].as_i64().unwrap_or(-1),
                ))
            }
            _ => None,
        })
        .collect();
    assert!(
        calls.len() >= 2 && calls.iter().all(|(s, _)| s == "light.turn_on"),
        "{calls:?}"
    );
    let (first, last) = (calls[0].1, calls[calls.len() - 1].1);
    assert!((38..=41).contains(&first), "{calls:?}");
    assert!((83..=86).contains(&last), "where it was let go: {calls:?}");
    // The widget's tiles: the same rows while they are the same tiles, a new model for others.
    let (b, states, curves) = board_ui::demo_board(false);
    let words = super::super::board::BoardWords::from_locale(&ui.locale.borrow());
    let icons = super::super::board::icons::Icons::default();
    let mut draws = super::super::board::draw::draws(
        &super::super::board::view(
            &b.widgets[0],
            &states,
            &curves,
            &Default::default(),
            &words,
            Instant::now(),
        ),
        super::super::board::draw::widget(),
        &icons,
        false,
    );
    let set = |d: &[super::super::board::draw::TileDraw]| {
        super::super::Screen::set_widget_tiles(w, d);
        w.get_widget_tiles()
    };
    let before = set(&draws);
    draws[0].state = "pending";
    assert!(set(&draws) == before, "the same tiles: their rows");
    assert_eq!(before.row_data(0).unwrap().state, "pending");
    draws[0].name = "Another".into();
    assert!(set(&draws) != before, "another tile: a new model");
    let _ = std::fs::remove_dir_all(dir);
}

/// The deck chair's scene has the desk column make room for it, on any page; a conversation
/// and the pages that set Home Assistant up have the usual one.
#[test]
fn the_desk_makes_room_for_the_scene_of_an_absence() {
    use slint::ComponentHandle;
    let (ui, dir) = headless_ui("wide-stage");
    let w = &ui.screen;
    let wide = || w.global::<super::super::sw::Grid>().get_wide_stage();
    ui.end_loading();
    ui.show(Phase::Home);
    assert!(!wide());
    ui.show(Phase::Offline);
    assert!(wide());
    ui.show(Phase::Listening);
    assert!(!wide());
    ui.show(Phase::Offline);
    w.set_page("timers".into());
    ui.on_page("timers");
    assert!(wide());
    w.set_page("welcome".into());
    ui.on_page("welcome");
    assert!(!wide());
    ui.show(Phase::Home);
    assert!(!wide());
    let _ = std::fs::remove_dir_all(dir);
}

pub(super) fn headless_ui(name: &str) -> (Rc<Ui<super::super::sw::CompanionWindow>>, PathBuf) {
    let (ui, dir, _rx) = headless_ui_rx(name);
    (ui, dir)
}

/// [`headless_ui`] with what it sends to the core.
pub(super) fn headless_ui_rx(
    name: &str,
) -> (
    Rc<Ui<super::super::sw::CompanionWindow>>,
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
    Rc<Ui<super::super::sw::CompanionWindow>>,
    PathBuf,
    std::sync::mpsc::Receiver<CoreEvent>,
) {
    let alfred = character::load(&character::repo_characters().join("alfred")).unwrap();
    headless_ui_of(name, alfred, false, radio, None, before)
}

/// The picture `--state` makes ([`Demo::parse`]).
pub(super) fn headless_demo(state: &str) -> (Rc<Ui<super::super::sw::CompanionWindow>>, PathBuf) {
    let alfred = character::load(&character::repo_characters().join("alfred")).unwrap();
    let demo = Demo::parse(state);
    assert!(demo.is_some(), "{state}");
    let (ui, dir, _rx) =
        headless_ui_of(&format!("demo-{state}"), alfred, false, true, demo, |_| {});
    (ui, dir)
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
    Rc<Ui<super::super::sw::CompanionWindow>>,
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
    let prepared = super::super::renderer::prepare_fb(
        super::super::renderer::Kind::Headless,
        Path::new(""),
        0,
    )
    .unwrap();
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
        brain: dir.join("brain.sock"),
    };
    (
        Ui::new(prepared.screen, character, opts, tx).unwrap(),
        dir,
        rx,
    )
}

fn mic(on: bool) -> UiCommand {
    UiCommand::Control {
        airplay: None,
        airplay_audio_only: false,
        mic_on: on,
        mic_switch_off: false,
    }
}

/// The lamp's light arrived, whether it is drawn.
fn lamp_drawn(ui: &Ui<super::super::sw::CompanionWindow>) -> bool {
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
        w.set_page(page.into());
        ui.on_page(page);
        for lit in [true, false] {
            ui.apply(mic(!lit));
            let lamp = ui.motion.borrow().seq.lamp();
            assert_eq!((lamp, w.get_mic_off()), (lit, lit), "{page}");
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
    use super::super::sw::CasaBridge;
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
    assert!(w.get_mic_off() && w.get_lamp().size().width == 0);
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
    w.set_page("settings".into());
    ui.on_page("settings");
    ui.apply(mic(false));
    assert!(ui.motion.borrow().seq.lamp() && !ui.motion.borrow().seq.uses(&CORD_CLIPS));
    ui.apply(mic(true));
    assert!(!lamp_drawn(&ui));

    w.set_page("home".into());
    ui.on_page("home");
    ui.apply(mic(false));
    // The words at once, the lamp at the pull.
    assert!(w.get_mic_off() && w.get_lamp().size().width == 0);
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

/// The radio's controls on a real (headless) screen reach the core: the widget's disc and
/// chips, a tap elsewhere opens the Radio page, its favourites and All stations, the
/// Stations page's rows, hearts and chips; the turn holds on the radio while it plays.
#[test]
fn radio_controls_reach_the_core() {
    use crate::radio::{Command, Event};
    use slint::LogicalPosition;
    use slint::Model;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir, rx) = headless_ui_rx("radio-taps");
    let w = &ui.screen;
    let tap = |x: f32, y: f32| {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        w.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        w.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
        slint::platform::update_timers_and_animations();
    };
    let sent = || -> Vec<Command> {
        rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Ui(UiEvent::Radio(c)) => Some(c),
                _ => None,
            })
            .collect()
    };
    let l = ui.locale.borrow().clone();
    let favs = samples::radio_favourites(&l);
    // Home Assistant there (no status card): the widget has the three slots.
    ui.view.set(Phase::Home);
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Next.into(), WidgetKind::Radio.into()];
    ui.desk.borrow_mut().upcoming = vec![(now_unix() as i64 + 3600, "Dentist".into())];
    ui.on_radio_event(Event::Favourites(favs.clone()));
    ui.refresh_home();
    // Silent: a page of the turn among the others.
    assert_eq!(w.get_widget_count(), 2);
    // A station starts: the turn goes to the radio and stays.
    ui.on_radio_event(Event::Status(Some(samples::radio_status(&l))));
    assert_eq!(ui.widget.borrow().kind(), Some(WidgetKind::Radio));
    assert!(w.get_widget_live_shown());
    assert_eq!(w.get_widget_live().note, "playing");
    assert!(ui.radio.borrow().on());
    assert_eq!((w.get_widget_slots(), ui.card_kinds.borrow().len()), (3, 0));
    let _ = sent();
    // The disc, the second chip.
    tap(1100.0, 442.0);
    assert_eq!(sent(), [Command::Toggle]);
    tap(731.0, 540.0);
    assert_eq!(sent(), [Command::PlayStation(favs[1].clone())]);
    assert_eq!(w.get_page(), "home");
    // The widget's volume keys, right of the chips: a step down and a step up of the device
    // volume, and the home stays.
    let volume = || -> Vec<crate::volume::VolumeRequest> {
        rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Volume(r) => Some(r),
                _ => None,
            })
            .collect()
    };
    let at = w.get_volume();
    tap(1104.0, 540.0);
    assert_eq!(
        volume(),
        [crate::volume::VolumeRequest::Set((at - 5) as u8)]
    );
    tap(1176.0, 540.0);
    assert_eq!(
        volume(),
        [crate::volume::VolumeRequest::Set((at + 5) as u8)]
    );
    assert_eq!(w.get_page(), "home");
    // Elsewhere: the Radio page.
    tap(700.0, 420.0);
    assert_eq!(w.get_page(), "radio");
    ui.on_page("radio");
    assert_eq!(w.get_radio_now().name, favs[0].name.as_str());
    assert_eq!(w.get_radio_favourites().row_count(), 6);
    // The second favourite's tile.
    tap(1021.0, 398.0);
    assert_eq!(sent(), [Command::PlayStation(favs[1].clone())]);
    w.invoke_radio_action("next".into(), "".into());
    assert_eq!(sent(), [Command::Next]);
    // The bar's stop key: off for good (the toggle only pauses).
    tap(932.0, 708.0);
    assert_eq!(sent(), [Command::Stop]);
    // All stations: the favourites' chip first.
    tap(1150.0, 334.0);
    assert_eq!(w.get_page(), "stations");
    ui.on_page("stations");
    assert_eq!(w.get_stations_state(), "ready");
    assert_eq!(w.get_stations_rows().row_count(), 6);
    // The first row's heart: a favourite, removed; the second row: played.
    tap(1180.0, 230.0);
    assert_eq!(sent(), [Command::RemoveFavourite(favs[0].key().into())]);
    tap(700.0, 322.0);
    assert_eq!(sent(), [Command::PlayStation(favs[1].clone())]);
    // A genre: asked for, its answer drawn; an older answer dropped.
    w.invoke_radio_action("chip".into(), "2".into());
    let asked = sent();
    let [Command::Search { request, .. }] = asked[..] else {
        panic!("{asked:?}")
    };
    assert_eq!(w.get_stations_state(), "loading");
    ui.on_radio_event(Event::List {
        request: request - 1,
        query: crate::radio::Query::Tag("jazz".into()),
        result: Ok(Vec::new()),
    });
    assert_eq!(w.get_stations_state(), "loading");
    ui.on_radio_event(Event::List {
        request,
        query: crate::radio::Query::Tag("jazz".into()),
        result: Ok(samples::radio_list(&l)),
    });
    assert_eq!(w.get_stations_state(), "ready");
    assert_eq!(
        w.get_stations_rows().row_data(1).unwrap().name,
        "Smooth Corner"
    );
    assert!(!w.get_stations_rows().row_data(1).unwrap().favourite);
    tap(1180.0, 322.0);
    assert!(matches!(&sent()[..], [Command::AddFavourite(st)] if st.name == "Smooth Corner"));
    // 24 favourites at most: a short line.
    ui.on_radio_event(Event::Refused(crate::radio::Refusal::FavouritesFull));
    assert!(!w.get_radio_notice().is_empty());
    // The panel hears of it too (its answer had come before the radio did the change).
    assert_eq!(
        ui.radio.borrow().refused(std::time::Instant::now()),
        Some("list_full")
    );
    // The music's ways lead to the Radio page while the radio is what plays.
    assert!(w.get_radio_on());
    // More's tile says it.
    ui.refresh_tiles();
    assert!(
        w.get_tile_widgets().contains("Radio on air"),
        "{}",
        w.get_tile_widgets()
    );
    // Stopped: the turn goes on.
    ui.on_radio_event(Event::Status(None));
    assert!(!w.get_radio_on());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The Radio page with a station on: its bar (x 448..1208, y 664..752) holds the volume.
fn radio_page_on(
    name: &str,
) -> (
    Rc<Ui<super::super::sw::CompanionWindow>>,
    PathBuf,
    std::sync::mpsc::Receiver<CoreEvent>,
) {
    use crate::radio::Event;
    let (ui, dir, rx) = headless_ui_rx(name);
    ui.show(Phase::Home);
    let l = ui.locale.borrow().clone();
    ui.on_radio_event(Event::Favourites(samples::radio_favourites(&l)));
    ui.on_radio_event(Event::Status(Some(samples::radio_status(&l))));
    ui.screen.set_page("radio".into());
    ui.on_page("radio");
    slint::platform::update_timers_and_animations();
    (ui, dir, rx)
}

/// A tap and a drag on the Radio page's volume bar set the device volume, as the control
/// centre's bar does (the same request the core snaps, saves and shows).
#[test]
fn radio_volume_reaches_the_core() {
    use crate::volume::VolumeRequest;
    use slint::LogicalPosition;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir, rx) = radio_page_on("radio-volume");
    let w = &ui.screen;
    assert!(!w.get_radio_empty());
    let _ = rx.try_iter().count();
    let sent = || -> Vec<VolumeRequest> {
        rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Volume(r) => Some(r),
                _ => None,
            })
            .collect()
    };
    let button = PointerEventButton::Left;
    let win = w.window();
    // The bar: x 456..884 (a quarter in: 25%), y 672..744.
    let at = |x: f32| LogicalPosition::new(x, 708.0);
    win.dispatch_event(WindowEvent::PointerPressed {
        position: at(563.0),
        button,
    });
    win.dispatch_event(WindowEvent::PointerReleased {
        position: at(563.0),
        button,
    });
    slint::platform::update_timers_and_animations();
    assert_eq!(sent(), [VolumeRequest::Set(25)]);
    // A drag to three quarters.
    win.dispatch_event(WindowEvent::PointerPressed {
        position: at(563.0),
        button,
    });
    win.dispatch_event(WindowEvent::PointerMoved {
        position: at(670.0),
    });
    win.dispatch_event(WindowEvent::PointerMoved {
        position: at(777.0),
    });
    win.dispatch_event(WindowEvent::PointerReleased {
        position: at(777.0),
        button,
    });
    slint::platform::update_timers_and_animations();
    assert_eq!(sent().last(), Some(&VolumeRequest::Set(75)));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The background sounds' controls on a real (headless) screen reach the core: the widget's
/// pads and All off, a tap elsewhere opens the Sounds page, its tiles, a level bar, the
/// sleep timer (the choice lit cancels it) and All off; the status that comes back lights
/// them; a fifth sound refused says so.
/// The turn goes to the sounds' page and holds there when one comes on (the radio's pin).
#[test]
fn the_widget_holds_on_the_sounds_while_one_is_on() {
    use crate::sounds::Event;
    let (ui, dir, _rx) = headless_ui_rx("sounds-pin");
    ui.view.set(Phase::Home);
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Next.into(), WidgetKind::Sounds.into()];
    ui.desk.borrow_mut().upcoming = vec![(now_unix() as i64 + 3600, "Dentist".into())];
    ui.refresh_home();
    ui.on_sounds_event(Event::Status(samples::sounds_status(false)));
    assert_eq!(ui.widget.borrow().kind(), Some(WidgetKind::Next));
    ui.on_sounds_event(Event::Status(samples::sounds_status(true)));
    assert_eq!(ui.widget.borrow().kind(), Some(WidgetKind::Sounds));
    // The radio sounding with its page turned off: the sounds' page still holds the turn.
    let l = ui.locale.borrow().clone();
    ui.on_radio_event(crate::radio::Event::Status(Some(samples::radio_status(&l))));
    ui.refresh_home();
    assert_eq!(ui.widget.borrow().kind(), Some(WidgetKind::Sounds));
    // Held there: the turn does not go on (after a swipe's hold it comes back).
    let t0 = Instant::now();
    let every = Some(Duration::from_secs(10));
    for k in 1..4u64 {
        ui.widget
            .borrow_mut()
            .tick(t0 + Duration::from_secs(600 * k), false, every, false);
        assert_eq!(ui.widget.borrow().kind(), Some(WidgetKind::Sounds), "{k}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Every button of the intercom's page, touched on a real (headless) screen, asks the core.
#[test]
fn intercom_buttons_reach_the_core() {
    use crate::intercom::{Cmd, Press};
    use slint::LogicalPosition;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir, rx) = headless_ui_rx("intercom-taps");
    let w = &ui.screen;
    let tap = |x: f32, y: f32| {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        w.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        w.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
        slint::platform::update_timers_and_animations();
        rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Ui(UiEvent::Intercom(Cmd::Press(p))) => Some(p),
                _ => None,
            })
            .collect::<Vec<Press>>()
    };
    ui.show(Phase::Home);
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Next.into(), WidgetKind::Intercom.into()];
    ui.desk.borrow_mut().upcoming = vec![(now_unix() as i64 + 3600, "Dentist".into())];
    ui.refresh_home();
    assert_eq!(w.get_widget_count(), 1, "the rooms are not known yet");
    let home = |rooms, last| {
        let h = samples::intercom_home(&ui.locale.borrow(), rooms, last);
        ui.apply(UiCommand::IntercomHome(h));
    };
    home(2, None);
    assert_eq!(w.get_widget_count(), 2);
    let shown = ui.widget.borrow_mut().swipe(1, Instant::now()).unwrap();
    ui.show_widget(&shown);
    assert_eq!(w.get_widget_kind(), "intercom");
    let (a, b) = ("Kitchen".to_string(), "Living room".to_string());
    // The header, then the two tiles' keys at the bottom of the panel (y 312..584).
    assert_eq!(tap(1060.0, 348.0), [Press::All]);
    assert_eq!(tap(538.0, 530.0), [Press::Message(a.clone())]);
    assert_eq!(tap(723.0, 530.0), [Press::Call(a.clone())]);
    assert_eq!(tap(932.0, 530.0), [Press::Message(b.clone())]);
    assert_eq!(tap(1117.0, 530.0), [Press::Call(b)]);
    // A room's name, the title: nothing.
    assert_eq!(tap(500.0, 420.0), []);
    assert_eq!(tap(500.0, 340.0), []);
    // One room under the last message.
    home(1, Some(false));
    assert_eq!(tap(934.0, 416.0), [Press::Listen]);
    assert_eq!(tap(1126.0, 416.0), [Press::Reply]);
    assert_eq!(tap(940.0, 512.0), [Press::Message(a.clone())]);
    assert_eq!(tap(1120.0, 512.0), [Press::Call(a)]);
    // Nobody else: nothing to touch.
    home(0, None);
    assert_eq!(tap(1060.0, 348.0), []);
    assert_eq!(w.get_page(), "home");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The widget's one line, touched away from its key, opens the Intercom page: every room,
/// the same buttons; back and a minute alone go home. The full size opens nothing.
#[test]
fn the_intercoms_line_opens_its_page() {
    use crate::intercom::{Cmd, Press};
    let (ui, dir, rx) = headless_ui_rx("intercom-page");
    let w = &ui.screen;
    let asked = || {
        rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Ui(UiEvent::Intercom(c)) => Some(c),
                _ => None,
            })
            .collect::<Vec<Cmd>>()
    };
    let home = |rooms, last| {
        let h = samples::intercom_home(&ui.locale.borrow(), rooms, last);
        ui.apply(UiCommand::IntercomHome(h));
    };
    ui.show(Phase::Home);
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Intercom.into()];
    home(2, None);
    assert_eq!(
        (w.get_widget_slots(), w.get_widget_kind()),
        (3, "intercom".into())
    );
    assert!(!w.get_widget_tappable());
    tap_on(w, 500.0, 420.0);
    assert_eq!((w.get_page(), asked()), ("home".into(), vec![]));
    // A timer's card: one line is left, at y 412.
    ui.desk.borrow_mut().timers = vec![TimerView {
        id: "a".into(),
        name: "Eggs".into(),
        left: "07:42".into(),
        fraction: 0.5,
        paused: false,
        due_unix: 0.0,
    }];
    ui.refresh_home();
    assert_eq!(w.get_widget_slots(), 1);
    // Its key still acts by itself.
    tap_on(w, 1090.0, 456.0);
    assert_eq!(
        (w.get_page(), asked()),
        ("home".into(), vec![Cmd::Press(Press::All)])
    );
    let open = || {
        tap_on(w, 600.0, 456.0);
        assert_eq!(w.get_page(), "intercom");
        assert_eq!(asked(), [Cmd::AskRooms { now: true }], "as they are now");
    };
    open();
    assert_eq!(
        ui.widget_opened.get(),
        Some(WidgetPage::from(WidgetKind::Intercom))
    );
    assert_eq!(w.get_intercom_page_title(), "Intercom");
    let rooms = || slint::Model::row_count(&w.get_intercom_rooms());
    assert_eq!((rooms(), w.get_intercom_last_shown()), (2, false));
    let press = |x: f32, y: f32| {
        tap_on(w, x, y);
        asked()
    };
    let (a, b) = ("Kitchen".to_string(), "Living room".to_string());
    assert_eq!(press(600.0, 148.0), [Cmd::Press(Press::All)]);
    assert_eq!(press(538.0, 346.0), [Cmd::Press(Press::Message(a.clone()))]);
    assert_eq!(press(1117.0, 346.0), [Cmd::Press(Press::Call(b))]);
    assert_eq!(press(500.0, 230.0), [], "a room's name");
    assert_eq!(w.get_page(), "intercom", "it stays, as the other pages do");
    // It follows what happens: a message comes, a room goes.
    home(1, Some(false));
    assert_eq!((rooms(), w.get_intercom_last_shown()), (1, true));
    assert_eq!(press(934.0, 216.0), [Cmd::Press(Press::Listen)]);
    assert_eq!(press(1126.0, 216.0), [Cmd::Press(Press::Reply)]);
    // More rooms than the widget holds: all of them.
    home(7, Some(true));
    assert_eq!(rooms(), 7);
    tap_on(w, 440.0, 64.0);
    assert_eq!(w.get_page(), "home");
    // The line of the last message opens it too, away from Listen and Reply.
    open();
    ui.desk.borrow_mut().touched = Instant::now().checked_sub(PAGE_IDLE + Duration::from_secs(1));
    ui.tick_clock();
    assert_eq!(w.get_page(), "home", "left alone");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Home Assistant says that its satellites changed, or is back (they may have changed
/// meanwhile): the rooms are asked again, and this device's own satellite looked for.
#[test]
fn a_change_in_home_assistant_asks_the_rooms_again() {
    use crate::ha::setup::{Setup, SetupCmd};
    let (ui, dir, rx) = headless_ui_rx("intercom-rooms");
    let (setup, cmds, _events) = Setup::by_hand();
    ui.set_ha_setup(setup);
    let link = |up| HubMsg::Link { up, last_seen: 0 };
    for (msg, asked) in [
        (HubMsg::RoomsChanged, true),
        (link(false), false),
        (link(true), true),
    ] {
        let what = format!("{msg:?}");
        ui.apply_hub(msg);
        let rooms = rx.try_iter().any(|e| {
            matches!(
                e,
                CoreEvent::Ui(UiEvent::Intercom(crate::intercom::Cmd::AskRooms {
                    now: false
                }))
            )
        });
        let own = cmds.try_iter().any(|c| c == SetupCmd::Satellite);
        assert_eq!((rooms, own), (asked, asked), "{what}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A message's window, touched on a real (headless) screen: Repeat only where its voice is
/// kept, and with it the window still closes, by its cross and by a tap around it.
#[test]
fn a_messages_window_repeats_and_closes() {
    use crate::intercom::{Button, Cmd, Shown, View};
    use slint::LogicalPosition;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir, rx) = headless_ui_rx("intercom-message-taps");
    let w = &ui.screen;
    let tap = |x: f32, y: f32| {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        w.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        w.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
        slint::platform::update_timers_and_animations();
        rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Ui(UiEvent::Intercom(Cmd::Button(b))) => Some(b),
                _ => None,
            })
            .collect::<Vec<Button>>()
    };
    ui.show(Phase::Home);
    let window = |heard, again| {
        ui.apply(UiCommand::Intercom(Some(View {
            shown: Shown::Message { heard, again },
            name: "Kitchen".into(),
        })))
    };
    let (left, right) = ((646.0, 489.0), (938.0, 489.0));
    let (cross, around) = ((1118.0, 279.0), (830.0, 120.0));
    for heard in [true, false] {
        window(heard, true);
        assert_eq!(w.get_intercom_no(), "Repeat");
        assert_eq!(w.get_intercom_text().contains("Repeat"), !heard);
        assert_eq!(tap(left.0, left.1), [Button::No]);
        assert_eq!(tap(right.0, right.1), [Button::Yes]);
        assert_eq!(tap(cross.0, cross.1), [Button::Close]);
        assert_eq!(tap(around.0, around.1), [Button::Close]);
        // No voice to play: Reply alone, on the whole width.
        window(heard, false);
        assert_eq!(w.get_intercom_no(), "");
        assert!(!w.get_intercom_text().contains("Repeat"));
        assert_eq!(tap(left.0, left.1), [Button::Yes]);
        assert_eq!(tap(cross.0, cross.1), [Button::Close]);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A pad stays under the finger that lights it; the ones on go first when the pads come back
/// on screen (another page, the turn, the screen asleep, a conversation).
#[test]
fn the_sounds_pads_move_only_out_of_sight() {
    use crate::sounds::Event;
    use slint::Model;
    let (ui, dir, _rx) = headless_ui_rx("sounds-pads");
    let w = &ui.screen;
    let status = |on: &[&str]| {
        let mut s = samples::sounds_status(false);
        for x in &mut s.sounds {
            x.on = on.contains(&x.key.as_str());
        }
        s.on = on.len();
        ui.on_sounds_event(Event::Status(s));
        ui.poll();
    };
    // The first three pads on screen, and how many of the six are lit.
    let pads = || {
        let rows: Vec<_> = w.get_widget_rows().iter().collect();
        let first: Vec<String> = rows[..3].iter().map(|r| r.key.to_string()).collect();
        (
            first.join(" "),
            rows.iter().filter(|r| r.trend == 1).count(),
        )
    };
    let is = |first: &str, lit: usize| assert_eq!(pads(), (first.to_string(), lit));
    ui.show(Phase::Home);
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Next.into(), WidgetKind::Sounds.into()];
    ui.desk.borrow_mut().upcoming = vec![(now_unix() as i64 + 3600, "Dentist".into())];
    ui.refresh_home();
    let turn = |dir: i32| {
        let shown = ui.widget.borrow_mut().swipe(dir, Instant::now()).unwrap();
        ui.show_widget(&shown);
        ui.poll();
    };
    status(&[]);
    turn(1);
    is("rain fireplace storm", 0);
    // The third pad on: still the third, also at a new minute.
    status(&["storm"]);
    is("rain fireplace storm", 1);
    ui.refresh_widget();
    is("rain fireplace storm", 1);
    // The browser's preview has the same order.
    let views = crate::panel::protocol::PanelHost::widget_views(&*ui, "en");
    let v = views.iter().find(|x| x.0.kind == WidgetKind::Sounds);
    let rows = &v.unwrap().1.as_ref().unwrap().rows;
    assert_eq!((rows[2].key.as_str(), rows[2].trend), ("storm", 1));
    // The control centre over the home is not leaving it.
    w.set_control_open(true);
    ui.poll();
    w.set_control_open(false);
    ui.poll();
    is("rain fireplace storm", 1);
    // Another page and back: first. Then off: it stays there.
    w.set_page("altro".into());
    ui.poll();
    w.set_page("home".into());
    ui.poll();
    is("storm rain fireplace", 1);
    status(&[]);
    is("storm rain fireplace", 0);
    // The turn goes on and comes back.
    turn(1);
    turn(-1);
    is("rain fireplace storm", 0);
    // The screen asleep, then awake.
    status(&["fireplace"]);
    is("rain fireplace storm", 1);
    ui.motion.borrow_mut().awake.sleep(Instant::now());
    ui.poll();
    ui.motion.borrow_mut().awake.end_sleep();
    ui.poll();
    is("fireplace rain storm", 1);
    // Turned off and another one on during a conversation (by voice).
    ui.show(Phase::Listening);
    ui.poll();
    status(&["storm"]);
    ui.show(Phase::Home);
    ui.poll();
    is("storm rain fireplace", 1);
    // One without a pad, with the pads on screen: it comes.
    status(&["storm", "pink-noise"]);
    is("storm pink-noise rain", 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sounds_controls_reach_the_core() {
    use crate::sounds::{Command, Event, Refusal};
    use slint::LogicalPosition;
    use slint::Model;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir, rx) = headless_ui_rx("sounds-taps");
    let w = &ui.screen;
    let tap = |x: f32, y: f32| {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        w.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        w.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
        slint::platform::update_timers_and_animations();
    };
    let sent = || -> Vec<Command> {
        rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Ui(UiEvent::Sounds(c)) => Some(c),
                _ => None,
            })
            .collect()
    };
    // Home Assistant there (no status card): the widget has the three slots.
    ui.show(Phase::Home);
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Next.into(), WidgetKind::Sounds.into()];
    ui.desk.borrow_mut().upcoming = vec![(now_unix() as i64 + 3600, "Dentist".into())];
    ui.refresh_home();
    // Before the first status there is nothing to show.
    assert_eq!(w.get_widget_count(), 1);
    ui.on_sounds_event(Event::Status(samples::sounds_status(false)));
    assert_eq!(w.get_widget_count(), 2);
    let shown = ui.widget.borrow_mut().swipe(1, Instant::now()).unwrap();
    ui.show_widget(&shown);
    assert_eq!(ui.widget.borrow().kind(), Some(WidgetKind::Sounds));
    assert_eq!(w.get_widget_rows().row_count(), 6);
    assert!(!w.get_widget_live_shown());
    let _ = sent();
    // The panel from y 318: the first pad, the second.
    tap(506.0, 428.0);
    assert_eq!(sent(), [Command::Toggle("rain".into())]);
    tap(635.0, 428.0);
    assert_eq!(sent(), [Command::Toggle("fireplace".into())]);
    assert_eq!(w.get_page(), "home");
    // The status that comes back lights the pads, says what is on, offers All off.
    ui.on_sounds_event(Event::Status(samples::sounds_status(true)));
    let rows = w.get_widget_rows();
    assert_eq!(
        (0..6)
            .map(|i| rows.row_data(i).unwrap().trend)
            .collect::<Vec<_>>(),
        [1, 1, 0, 0, 0, 0]
    );
    assert!(w.get_widget_live_shown());
    assert_eq!(w.get_widget_aside(), "2 on · off in 42 min");
    tap(1150.0, 546.0);
    assert_eq!(sent(), [Command::AllOff]);
    // A fifth sound: refused, a short line says so.
    ui.on_sounds_event(Event::Refused(Refusal::TooMany));
    assert!(!w.get_sounds_notice().is_empty());
    // Elsewhere on the widget: the Sounds page.
    tap(700.0, 350.0);
    assert_eq!(w.get_page(), "sounds");
    ui.on_page("sounds");
    assert_eq!(w.get_sounds_tiles().row_count(), 12);
    assert!(w.get_sounds_tiles().row_data(0).unwrap().on);
    assert!(!w.get_sounds_tiles().row_data(2).unwrap().on);
    assert_eq!(w.get_sounds_bar(), "Rain, Fireplace · 42 min");
    // The second tile's glyph; the first tile's level bar, a quarter in.
    tap(870.0, 152.0);
    assert_eq!(sent(), [Command::Toggle("fireplace".into())]);
    tap(604.5, 152.0);
    assert_eq!(
        sent(),
        [Command::Level {
            key: "rain".into(),
            level: 25
        }]
    );
    // The same level again (a drag within one step): nothing more is sent; set elsewhere
    // since, it is sent again.
    tap(604.5, 152.0);
    assert!(sent().is_empty());
    ui.on_sounds_event(Event::Status(samples::sounds_status(true)));
    tap(604.5, 152.0);
    assert_eq!(sent().len(), 1);
    // The sleep timer: 60 min, then 60 again (lit) cancels it; All off.
    let mut st = samples::sounds_status(true);
    st.timer = None;
    st.timer_minutes = None;
    ui.on_sounds_event(Event::Status(st));
    assert_eq!(w.get_sounds_timer(), 0);
    tap(940.0, 708.0);
    assert_eq!(sent(), [Command::Timer(Some(60))]);
    ui.on_sounds_event(Event::Status(samples::sounds_status(true)));
    assert_eq!(w.get_sounds_timer(), 60);
    tap(940.0, 708.0);
    assert_eq!(sent(), [Command::Timer(None)]);
    // A timer set by voice (half an hour) lights its own choice; 60 then starts 60.
    let mut st = samples::sounds_status(true);
    st.timer_minutes = Some(30);
    ui.on_sounds_event(Event::Status(st));
    assert_eq!(w.get_sounds_timer(), 30);
    tap(940.0, 708.0);
    assert_eq!(sent(), [Command::Timer(Some(60))]);
    tap(1148.0, 708.0);
    assert_eq!(sent(), [Command::AllOff]);
    // A level that comes back moves the bar without making the tiles again.
    let before = w.get_sounds_tiles();
    let mut st = samples::sounds_status(true);
    st.sounds[0].level = 25;
    ui.on_sounds_event(Event::Status(st));
    assert_eq!(w.get_sounds_tiles().row_data(0).unwrap().level, 25);
    assert!(
        before.row_data(0).unwrap().level == 25,
        "the same model, row by row"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A volume changed elsewhere (the Vol± keys, a reflex) moves the Radio page's bar while it
/// is open: the fill reaches past the middle only at the higher level.
#[test]
fn radio_volume_follows_the_device() {
    let (ui, dir, _rx) = radio_page_on("radio-volume-follows");
    let w = &ui.screen;
    // Three quarters along the bar, in its fill's row (clear of the icon and the figure).
    let probe = || {
        let snap = w.window().take_snapshot().unwrap();
        let (x, y) = (456 + 428 * 3 / 4, 690);
        let p = snap.as_slice()[y * snap.width() as usize + x];
        (p.r, p.g, p.b)
    };
    ui.apply(UiCommand::VolumeNow(20));
    slint::platform::update_timers_and_animations();
    let low = probe();
    ui.apply(UiCommand::Volume(90));
    slint::platform::update_timers_and_animations();
    let high = probe();
    assert_ne!(low, high, "the bar did not follow the volume");
    ui.apply(UiCommand::VolumeNow(20));
    slint::platform::update_timers_and_animations();
    assert_eq!(probe(), low);
    let _ = std::fs::remove_dir_all(&dir);
}

fn tap_on(w: &super::super::sw::CompanionWindow, x: f32, y: f32) {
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

/// Stations opened from More → Widgets goes back to Widgets, from the Radio page back to
/// the Radio page; a page's own `page-back` is not touched (M2 of the review).
#[test]
fn back_from_stations_goes_where_it_came_from() {
    use slint::Model;
    let (ui, dir, _rx) = headless_ui_rx("stations-back");
    let w = &ui.screen;
    let l = ui.locale.borrow().clone();
    ui.on_radio_event(crate::radio::Event::Favourites(samples::radio_favourites(
        &l,
    )));
    ui.show(Phase::Home);
    // The Radio row first: on the screen without scrolling.
    ui.widget_order
        .borrow_mut()
        .sort_by_key(|p| p.kind != WidgetKind::Radio);
    ui.refresh_widget_settings();
    w.set_page_back("altro".into());
    w.set_page("widgets".into());
    ui.on_page("widgets");
    slint::platform::update_timers_and_animations();
    // The Radio row: the second group starts at 220 px, rows of 76 px (104 with a hint).
    let pages = w.get_widget_pages();
    let i = (0..pages.row_count())
        .find(|i| pages.row_data(*i).unwrap().key == "radio")
        .unwrap();
    let top: f32 = (0..i)
        .map(|k| {
            if pages.row_data(k).unwrap().hint.is_empty() {
                76.0
            } else {
                104.0
            }
        })
        .sum();
    tap_on(w, 600.0, 220.0 + top + 38.0);
    assert_eq!(w.get_page(), "stations");
    ui.on_page("stations");
    tap_on(w, 440.0, 64.0);
    assert_eq!(w.get_page(), "widgets", "back to Widgets");
    assert_eq!(w.get_page_back(), "altro", "page-back untouched");
    // From the Radio page: All stations, then back to the Radio page.
    w.set_page("radio".into());
    ui.on_page("radio");
    tap_on(w, 1150.0, 334.0);
    assert_eq!(w.get_page(), "stations");
    tap_on(w, 440.0, 64.0);
    assert_eq!(w.get_page(), "radio");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Few favourites: the tiles of the widget and of the Radio page fill the room down to the
/// bottom (a tap low on a lone one plays it), and an odd one has beside it the place for one
/// more, which opens the Stations page; back goes where it came from. On air too, in the
/// widget's chips.
#[test]
fn few_favourites_fill_the_room_and_offer_one_more() {
    use crate::radio::{Command, Event};
    let (ui, dir, rx) = headless_ui_rx("radio-few");
    let w = &ui.screen;
    let l = ui.locale.borrow().clone();
    let favs = samples::radio_favourites(&l);
    let sent = || -> Vec<Command> {
        rx.try_iter()
            .filter_map(|e| match e {
                CoreEvent::Ui(UiEvent::Radio(c)) => Some(c),
                _ => None,
            })
            .collect()
    };
    let opens_stations = |x: f32, y: f32, back: &str| {
        tap_on(w, x, y);
        assert_eq!(w.get_page(), "stations", "{x} {y}");
        ui.on_page("stations");
        // On a list to choose from, not on the favourites already there.
        assert_eq!(w.get_stations_chosen(), 1);
        tap_on(w, 440.0, 64.0);
        assert_eq!(w.get_page(), back);
        ui.on_page(back);
    };
    // Home Assistant there, also after a page: no status card, the widget has the three slots.
    ui.show(Phase::Home);
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Radio.into()];
    ui.on_radio_event(Event::Favourites(favs[..1].to_vec()));
    ui.refresh_home();
    w.set_page("home".into());
    // Silent, one: its tile down to the widget's bottom, the place for one more beside it.
    let _ = sent();
    tap_on(w, 640.0, 570.0);
    assert_eq!(sent(), [Command::PlayStation(favs[0].clone())]);
    opens_stations(1020.0, 480.0, "home");
    // Asked for once, by the tap; the page's opening does not ask again.
    assert!(matches!(&sent()[..], [Command::Search { .. }]));
    // Three: the fourth place.
    ui.on_radio_event(Event::Favourites(favs[..3].to_vec()));
    opens_stations(1020.0, 540.0, "home");
    // On air with one: its chip and the place for one more share the row.
    ui.on_radio_event(Event::Favourites(favs[..1].to_vec()));
    ui.on_radio_event(Event::Status(Some(samples::radio_status(&l))));
    assert!(w.get_widget_live_shown());
    opens_stations(920.0, 534.0, "home");
    // The Radio page: one, then none (the place takes the whole row).
    w.set_page("radio".into());
    ui.on_page("radio");
    let _ = sent();
    tap_on(w, 640.0, 610.0);
    assert_eq!(sent(), [Command::PlayStation(favs[0].clone())]);
    opens_stations(1020.0, 610.0, "radio");
    ui.on_radio_event(Event::Favourites(Vec::new()));
    opens_stations(640.0, 480.0, "radio");
    // A genre left chosen stays: it is a list to choose from too.
    w.invoke_radio_action("chip".into(), "2".into());
    w.invoke_radio_action("add".into(), "".into());
    assert_eq!(w.get_stations_chosen(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// No favourite yet: the widget's Radio page invites, and a tap on it opens the Stations
/// page; back goes home.
#[test]
fn the_empty_radio_widget_opens_the_stations() {
    let (ui, dir, _rx) = headless_ui_rx("radio-invite");
    let w = &ui.screen;
    ui.show(Phase::Home);
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Radio.into()];
    ui.refresh_home();
    assert_eq!(ui.widget.borrow().kind(), Some(WidgetKind::Radio));
    assert_eq!(w.get_widget_title(), "Radio");
    assert!(!w.get_widget_live_shown());
    let rows = w.get_widget_rows();
    assert_eq!(slint::Model::row_count(&rows), 1);
    assert_eq!(
        slint::Model::row_data(&rows, 0).unwrap().text,
        "Choose a station"
    );
    w.set_page("home".into());
    tap_on(w, 800.0, 500.0);
    assert_eq!(w.get_page(), "stations");
    ui.on_page("stations");
    tap_on(w, 440.0, 64.0);
    assert_eq!(w.get_page(), "home");
    // Its row in More → Widgets says the same.
    ui.refresh_widget_settings();
    let pages = w.get_widget_pages();
    let radio = (0..slint::Model::row_count(&pages))
        .map(|i| slint::Model::row_data(&pages, i).unwrap())
        .find(|p| p.key == "radio")
        .unwrap();
    assert_eq!(radio.hint, "Choose a station · Tap here");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `[radio] enabled = false` with favourites saved before: no Radio page in the widget's
/// turn nor in Widgets, the radio's pages are never shown (M3 of the review).
#[test]
fn the_radio_turned_off_is_nowhere_on_the_screen() {
    use slint::Model;
    let favs = samples::radio_favourites(&locale::load(&locale::repo_locales(), "en").unwrap());
    let (ui, dir, rx) = headless_ui_with("radio-off", false, |d| {
        crate::settings::Settings::in_dir(d).save_radio_favourites(&favs);
    });
    let w = &ui.screen;
    ui.view.set(Phase::Home);
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Next.into(), WidgetKind::Radio.into()];
    ui.desk.borrow_mut().upcoming = vec![(now_unix() as i64 + 3600, "Dentist".into())];
    ui.refresh_home();
    assert_eq!(w.get_widget_count(), 1, "only Next in the turn");
    ui.refresh_widget_settings();
    let pages = w.get_widget_pages();
    assert!((0..pages.row_count()).all(|i| pages.row_data(i).unwrap().key != "radio"));
    assert_eq!(pages.row_count(), WidgetKind::ALL.len() - 1);
    for p in ["radio", "stations"] {
        w.set_page(p.into());
        ui.on_page(p);
        assert_eq!(w.get_page(), "home", "{p}");
    }
    assert!(
        !rx.try_iter()
            .any(|e| matches!(e, CoreEvent::Ui(UiEvent::Radio(_))))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The widget on a real (headless) screen: it turns every 20 s on the home and only there,
/// writes nothing between two turns, and with no page on the home is as before.
#[test]
fn widget_turns_on_the_home_only() {
    let (ui, dir) = headless_ui("widget");
    let w = &ui.screen;
    let now = now_unix() as i64;
    {
        let mut d = ui.desk.borrow_mut();
        d.upcoming = vec![(now + 3600, "Dentist".into())];
        d.shopping = Some(vec![ShopList {
            entity: "todo.shopping".into(),
            name: "Shopping".into(),
            items: vec![("1".into(), "Bread".into()), ("2".into(), "Milk".into())],
        }]);
    }
    // No page on: cards as before, no widget.
    ui.widget_on.borrow_mut().clear();
    ui.refresh_home();
    assert!(!w.get_widget_shown());
    // (Home Assistant is not linked: its status card is first.)
    assert_eq!(*ui.card_kinds.borrow(), ["link", "upcoming", "shopping"]);
    // All pages on: those two cards become the widget's pages, in the two slots left
    // (the radio's invitation left out: a third page).
    *ui.widget_on.borrow_mut() = WidgetPage::all()
        .into_iter()
        .filter(|p| p.kind != WidgetKind::Radio)
        .collect();
    ui.refresh_home();
    assert_eq!(*ui.card_kinds.borrow(), ["link"]);
    assert!(w.get_widget_shown());
    assert_eq!(w.get_widget_kind(), "next");
    // Two slots free: the one-line size (never a shorter full widget, widgets::size).
    assert_eq!((w.get_widget_slots(), w.get_widget_count()), (1, 2));
    let seq = w.get_widget_seq();
    let t0 = Instant::now();
    let at = |s: u64| t0 + Duration::from_secs(s);
    for s in 1..20 {
        ui.tick_widget(at(s), false);
        assert_eq!(
            (w.get_widget_kind().as_str(), w.get_widget_seq()),
            ("next", seq)
        );
    }
    ui.tick_widget(at(20), false);
    assert_eq!(w.get_widget_kind(), "shopping");
    assert_eq!(w.get_widget_seq(), seq + 1);
    // Another page: the turn stands still.
    w.set_page("altro".into());
    for s in 21..120 {
        ui.tick_widget(at(s), s % 60 == 0);
    }
    assert_eq!(w.get_widget_kind(), "shopping");
    // Back home: a whole interval, then the next page.
    w.set_page("home".into());
    ui.tick_widget(at(120), false);
    ui.tick_widget(at(139), false);
    assert_eq!(w.get_widget_kind(), "shopping");
    ui.tick_widget(at(140), false);
    assert_eq!(w.get_widget_kind(), "next");
    // A timer card: one slot left.
    ui.desk.borrow_mut().timers = vec![TimerView {
        id: "a".into(),
        name: "Eggs".into(),
        left: "07:42".into(),
        fraction: 0.5,
        paused: false,
        due_unix: 0.0,
    }];
    ui.refresh_home();
    assert_eq!(w.get_widget_slots(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The settings model on a real (headless) screen: every item set through it (as the browser
/// panel does) changes what the screen shows or does, and the file.
#[test]
fn settings_model_applies_on_the_screen() {
    let (ui, dir) = headless_ui("model");
    let set = |k: &str, v: serde_json::Value| model::set(&*ui, k, &v).unwrap();
    set("home_compact", json!(true));
    assert!(ui.home_compact.get());
    assert!(ui.screen.get_home_compact());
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
    assert_eq!(saved.night(), (false, 21, 7));
    assert!(saved.conversation_mode());
    assert_eq!(saved.conversation_max(), 5);
    assert_eq!(saved.widgets(), (vec![WidgetKind::Weather.into()], 0));
    assert_eq!(saved.lists(), ["todo.b"]);
    assert_eq!(saved.language().as_deref(), Some("it"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The browser panel on a real (headless) screen, touched where a finger would: the switch,
/// a request with its dialog (Allow, Refuse), the QR code's ticket, Revoke (twice), and the
/// cases where nothing may be asked.
#[test]
fn panel_access_from_the_screen() {
    use slint::LogicalPosition;
    use slint::Model;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir) = headless_ui("panel");
    let w = &ui.screen;
    let tap = |x: f32, y: f32| {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        w.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        w.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    let ask = |peer: &str| {
        ui.panel_sessions.borrow_mut().skip_pause();
        ui.panel_call(&json!({"op": "pair.request", "peer": peer,
                "agent": {"browser": "Chrome", "os": "macOS"}}))
    };
    // Off by default: nothing is asked.
    assert_eq!(ask("192.0.2.24")["error"], "off");
    assert_eq!(w.get_dialog(), "");
    // Settings → Access from the browser → the switch.
    w.set_page("panel".into());
    ui.refresh_settings();
    assert!(!w.get_panel_on());
    tap(1172.0, 150.0);
    assert!(w.get_panel_on());
    ui.flush_settings();
    assert!(Settings::in_dir(&dir).panel_on());
    assert!(w.get_panel_address().starts_with("http://"));
    // A request: the dialog with the code; Allow lets the browser in.
    let r = ask("192.0.2.24");
    assert_eq!(w.get_dialog(), "panel-ask");
    assert_eq!(w.get_panel_ask_code(), r["code"].as_str().unwrap());
    assert_eq!(w.get_panel_ask_line(), "Chrome on macOS · 192.0.2.24");
    // A second one while it waits: busy, the dialog stays the first's.
    assert_eq!(ask("192.0.2.25")["error"], "busy");
    // Just appeared: a tap does not answer it yet (700 ms, a timer in the real loop).
    tap(975.0, 572.0);
    assert_eq!(w.get_dialog(), "panel-ask");
    w.set_panel_ask_ready(true);
    tap(975.0, 572.0);
    assert_eq!(w.get_dialog(), "");
    let st = ui.panel_call(&json!({"op": "pair.status", "id": r["id"]}));
    assert_eq!(st["status"], "allowed");
    let token = st["token"].as_str().unwrap().to_string();
    let hello = ui.panel_call(&json!({"op": "hello", "token": token}));
    assert_eq!(hello["session"], true);
    ui.poll_panel();
    assert_eq!(w.get_panel_devices().row_count(), 1);
    // Refuse (the page closed: with it open, requests are let through again).
    w.set_page("settings".into());
    let r = ask("192.0.2.26");
    w.set_panel_ask_ready(true);
    tap(680.0, 572.0);
    assert_eq!(w.get_dialog(), "");
    let st = ui.panel_call(&json!({"op": "pair.status", "id": r["id"]}));
    assert_eq!(st["status"], "refused");
    // Unanswered: the dialog goes when the minute is over.
    let r = ask("192.0.2.27");
    assert_eq!(w.get_dialog(), "panel-ask");
    ui.panel_sessions
        .borrow_mut()
        .expire(crate::panel::sessions::Now::system().plus(Duration::from_secs(61)));
    ui.tick_panel();
    assert_eq!(w.get_dialog(), "");
    let st = ui.panel_call(&json!({"op": "pair.status", "id": r["id"]}));
    assert_eq!(st["status"], "expired");
    // Two failures, then a third: requests stop and the home has a card.
    ui.panel.borrow_mut().blocked = false;
    let r = ask("192.0.2.28");
    assert!(r["ok"].as_bool().unwrap());
    w.set_panel_ask_ready(true);
    tap(680.0, 572.0);
    ui.tick_panel();
    assert!(ui.panel.borrow().blocked);
    assert!(ui.card_kinds.borrow().contains(&"panel"));
    assert_eq!(ask("192.0.2.29")["error"], "blocked");
    // Opening the page lets requests through again.
    w.set_page("panel".into());
    ui.tick_panel();
    assert!(!ui.panel.borrow().blocked);
    // The QR code's ticket lets in once.
    w.set_page("panel".into());
    ui.refresh_panel();
    let ticket = ui.panel.borrow().ticket_shown.clone().unwrap();
    let q = ui.panel_call(&json!({"op": "pair.qr", "ticket": ticket, "peer": "192.0.2.40"}));
    assert_eq!(q["ok"], true);
    let again = ui.panel_call(&json!({"op": "pair.qr", "ticket": ticket, "peer": "192.0.2.41"}));
    assert_eq!(again["error"], "bad_ticket");
    ui.poll_panel();
    assert_eq!(w.get_panel_devices().row_count(), 2);
    // A new ticket on the next tick.
    ui.tick_panel();
    assert_ne!(
        ui.panel.borrow().ticket_shown.as_deref(),
        Some(ticket.as_str())
    );
    // Revoke: the first touch arms it, the second revokes.
    let first = w.get_panel_devices().row_data(0).unwrap().id.to_string();
    w.invoke_panel_revoke(first.clone().into());
    assert_eq!(w.get_panel_armed(), first.as_str());
    assert_eq!(w.get_panel_devices().row_count(), 2);
    w.invoke_panel_revoke(first.into());
    assert_eq!(w.get_panel_devices().row_count(), 1);
    // Switched off: everything answers off, the devices stay.
    tap(1172.0, 150.0);
    assert!(!w.get_panel_on());
    assert_eq!(
        ui.panel_call(&json!({"op": "state", "token": token}))["error"],
        "off"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A browser asks to come in, then for the screen, while the board is on it: both questions
/// are over the board and answered with a finger; with the device held to its room too.
#[test]
fn a_browsers_questions_by_touch_over_the_board() {
    use room_lock_ui::tests::{open_board, pin_by_touch, tap_down, turned_on};
    let (ui, dir) = headless_ui("ask-board");
    let w = &ui.screen;
    ui.end_loading();
    crate::settings_model::commit(&*ui, Change::Panel(true));
    crate::settings_model::commit(&*ui, Change::PanelScreen(true));
    ui.show_demo_board(1);
    open_board(&ui);
    let ask_in = || {
        ui.panel_sessions.borrow_mut().skip_pause();
        let r = ui.panel_call(&json!({"op": "pair.request", "peer": "192.0.2.24",
                "agent": {"browser": "Chrome", "os": "macOS"}}));
        assert_eq!(w.get_dialog(), "panel-ask", "{r}");
        assert!(ui.house_overlay(640.0, 400.0));
        r["id"].clone()
    };
    let status = |id: &serde_json::Value| ui.panel_call(&json!({"op": "pair.status", "id": id}));
    // Allow is the button on the right, once the question takes touches.
    let id = ask_in();
    w.set_panel_ask_ready(true);
    assert!(tap_down(&ui, 800.0, 400.0), "Allow of the access");
    let r = status(&id);
    assert_eq!(r["status"], "allowed");
    let token = r["token"].as_str().unwrap().to_string();

    let start = json!({"op": "screen.start", "token": token, "peer": "192.0.2.24"});
    assert_eq!(ui.panel_call(&start)["waiting"], true);
    assert_eq!(w.get_dialog(), "remote-ask");
    w.set_remote_ask_ready(true);
    assert!(tap_down(&ui, 800.0, 400.0), "Allow of the screen");
    assert_eq!(w.get_remote_sign(), "Controlled by Chrome on macOS");
    ui.remote_end(crate::panel::remote::End::Screen);

    turned_on(&ui);
    let id = ask_in();
    ui.render_pin();
    std::thread::sleep(panel_ui::ASK_READY_AFTER);
    assert_eq!(pin_by_touch(&ui, 640.0), 4);
    assert_eq!(status(&id)["status"], "allowed");
    assert_eq!(w.get_page(), "board");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The remote screen: its switch on the panel's page, the sign while a device is in
/// control, Stop on the screen, touches back into the loop, private pages never sent.
#[test]
fn remote_screen_from_the_screen() {
    use slint::LogicalPosition;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir) = headless_ui("remote");
    let w = &ui.screen;
    let tap = |x: f32, y: f32| {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        w.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        w.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    let rx = crate::ui::remote_input::TouchQueue::default();
    ui.set_remote_io(
        crate::ui::capture::Capture::unavailable("renderer"),
        rx.clone(),
    );
    crate::settings_model::commit(&*ui, Change::Panel(true));
    ui.panel_sessions.borrow_mut().skip_pause();
    let r = ui.panel_call(&json!({"op": "pair.request", "peer": "192.0.2.24",
            "agent": {"browser": "Chrome", "os": "macOS"}}));
    ui.panel_answered_for_test(true);
    w.set_dialog("".into());
    let token = ui.panel_call(&json!({"op": "pair.status", "id": r["id"]}))["token"]
        .as_str()
        .unwrap()
        .to_string();
    let call = |op: &str, extra: serde_json::Value| {
        let mut r = json!({"op": op, "token": token, "peer": "192.0.2.24"});
        for (k, v) in extra.as_object().unwrap() {
            r[k] = v.clone();
        }
        ui.panel_call(&r)
    };
    // Off by default.
    assert_eq!(call("screen.start", json!({}))["error"], "screen_off");
    // The switch under the panel's.
    w.set_page("panel".into());
    ui.refresh_settings();
    assert!(!w.get_remote_on());
    tap(1172.0, 234.0);
    assert!(w.get_remote_on());
    ui.flush_settings();
    assert!(Settings::in_dir(&dir).panel_screen());
    // Asked on the screen first (on unless switched off): the question, no sign yet,
    // nothing sent nor touched; the question itself is never sent.
    assert!(w.get_remote_confirm());
    assert_eq!(call("screen.start", json!({}))["waiting"], true);
    assert_eq!(w.get_dialog(), "remote-ask");
    assert_eq!(w.get_remote_ask_line(), "Chrome on macOS · 192.0.2.24");
    assert_eq!(w.get_remote_sign(), "");
    assert_eq!(call("screen.frame", json!({}))["waiting"], true);
    // Deny: gone, and the browser is told.
    w.invoke_remote_answered(false);
    assert_eq!(call("screen.frame", json!({}))["error"], "screen_denied");
    assert_eq!(call("screen.start", json!({}))["error"], "screen_denied");
    ui.panel_sessions.borrow_mut().remote = Default::default();
    // Allow: in control.
    assert_eq!(call("screen.start", json!({}))["waiting"], true);
    w.set_dialog("".into());
    w.invoke_remote_answered(true);
    // The panel's page is never sent (its QR code lets in).
    assert_eq!(w.get_remote_sign(), "Controlled by Chrome on macOS");
    // Where the sign is, for the real finger's Stop over Home Assistant's view.
    let (sx, sy, sw, sh) = w.remote_sign_rect().unwrap();
    assert!(sw > 200.0 && sh >= 56.0, "{sw}x{sh}");
    assert!(ui.remote_sign_hit(sx + sw - 20.0, sy + sh / 2.0));
    assert!(!ui.remote_sign_hit(sx - 5.0, sy + sh / 2.0));
    assert!(!ui.remote_sign_hit(sx + 10.0, sy + sh + 5.0));
    assert_eq!(call("screen.frame", json!({}))["hidden"], "code");
    assert_eq!(
        call(
            "screen.input",
            json!({"events": [{"k": "d", "x": 0.5, "y": 0.5}]})
        )["error"],
        "screen_hidden"
    );
    // Not off the access page (its Revoke waits for a second touch of whoever is there)...
    assert_eq!(call("screen.home", json!({}))["error"], "screen_home_here");
    assert_eq!(w.get_page(), "panel");
    // ...nor over a finger on the device, nor twice in a row.
    w.set_page("camera".into());
    ui.remote_real_touch();
    assert_eq!(call("screen.home", json!({}))["error"], "screen_in_use");
    ui.remote.borrow_mut().real_touch = None;
    assert_eq!(call("screen.home", json!({}))["ok"], true);
    assert_eq!(w.get_page(), "home");
    w.set_page("camera".into());
    assert_eq!(call("screen.home", json!({}))["error"], "slow_down");
    ui.remote.borrow_mut().home_at = None;
    w.set_page("home".into());
    // Home: frames (none on this renderer), touches into the loop in logical pixels.
    assert_eq!(
        call("screen.frame", json!({}))["error"],
        "screen_unavailable"
    );
    assert_eq!(
        call(
            "screen.input",
            json!({"events": [{"k": "d", "x": 0.5, "y": 0.25}]})
        )["ok"],
        true
    );
    let (epoch, t) = rx.pop().unwrap();
    assert_eq!((t.x, t.y), (640.0, 200.0));
    assert!(ui.remote_accepts(epoch));
    // The queue toward the loop is bounded: a request that does not fit is refused whole.
    let moves = json!({"events": vec![json!({"k": "m", "x": 0.5, "y": 0.5}); 32]});
    assert_eq!(call("screen.input", moves.clone())["ok"], true);
    assert_eq!(call("screen.input", moves.clone())["ok"], true);
    assert_eq!(call("screen.input", moves)["error"], "slow_down");
    assert_eq!(rx.len(), 64);
    while rx.pop().is_some() {}
    // The confirmations of an update and of Home Assistant's unlink: not sent, not touched,
    // and a touch queued before the dialog opened is not dispatched.
    // So are the other confirmations (forget, clear, suspend, a photo, revoking every
    // device): only the dialogs named as allowed are sent and touched.
    for d in [
        "update",
        "unlink",
        "forget",
        "clear",
        "suspend",
        "photo-delete",
        "panel-revoke-all",
        "a-dialog-added-later",
    ] {
        w.set_dialog(d.into());
        assert_eq!(call("screen.frame", json!({}))["hidden"], "confirm", "{d}");
        assert!(!ui.remote_accepts(epoch), "{d}");
    }
    w.set_dialog("new-timer".into());
    assert!(ui.remote_accepts(epoch));
    w.set_dialog("".into());
    assert!(ui.remote_accepts(epoch));
    // A Yes/No question of the house, a board tile's or the brain's: not sent, not touched
    // (a remote finger never answers it).
    let (b, states, _) = board_ui::demo_board(false);
    ui.tile_board.borrow_mut().states = states;
    ui.apply_board(b);
    ui.board_tap(board_ui::Place::Page(0), 6);
    assert!(w.get_ask_shown());
    assert_eq!(call("screen.frame", json!({}))["hidden"], "confirm");
    assert!(!ui.remote_accepts(epoch));
    ui.board_answer(false, "screen");
    assert!(!w.get_ask_shown());
    assert!(ui.remote_accepts(epoch));
    ui.house.borrow_mut().confirm(
        7,
        "Close the shutter?".into(),
        Vec::new(),
        now_unix() as i64 + 30,
        false,
        ui.now(),
    );
    ui.render_house();
    assert!(w.get_ask_shown());
    assert_eq!(call("screen.frame", json!({}))["hidden"], "confirm");
    assert!(!ui.remote_accepts(epoch));
    ui.house.borrow_mut().clear_question();
    ui.render_house();
    assert!(ui.remote_accepts(epoch));
    // The intercom ringing, listening or in a call: the room's microphone, only for who is
    // there.
    use crate::intercom::{Shown, View};
    let window = |shown| {
        ui.apply(UiCommand::Intercom(Some(View {
            shown,
            name: "Kitchen".into(),
        })))
    };
    for shown in [
        Shown::Incoming,
        Shown::Calling { rings: true },
        Shown::Record { listening: true },
        Shown::Mine { listening: false },
        Shown::Theirs,
    ] {
        window(shown);
        assert_eq!(call("screen.frame", json!({}))["hidden"], "confirm");
        assert_eq!(
            call(
                "screen.input",
                json!({"events": [{"k": "d", "x": 0.5, "y": 0.5}]})
            )["error"],
            "screen_hidden"
        );
        assert!(!ui.remote_accepts(epoch));
    }
    // One that only tells (a message stays ten minutes) does not hide the screen.
    for shown in [
        Shown::Message {
            heard: false,
            again: true,
        },
        Shown::MissedCall,
        Shown::Sent,
    ] {
        window(shown);
        assert!(ui.remote_accepts(epoch), "{shown:?}");
    }
    ui.apply(UiCommand::Intercom(None));
    assert!(ui.remote_accepts(epoch));
    // The memories and the conversations: read only on the device.
    for page in ["memories", "chat"] {
        w.set_page(page.into());
        assert_eq!(
            call("screen.frame", json!({}))["hidden"],
            "private",
            "{page}"
        );
        assert!(!ui.remote_accepts(epoch), "{page}");
    }
    // Installing an update and Home Assistant's link: in front of the device only.
    for (page, why) in [("update", "update"), ("ha", "ha_setup")] {
        w.set_page(page.into());
        assert_eq!(call("screen.frame", json!({}))["hidden"], why, "{page}");
        assert!(!ui.remote_accepts(epoch), "{page}");
    }
    w.set_page("board".into());
    assert!(ui.remote_accepts(epoch));
    w.set_page("home".into());
    assert!(ui.remote_accepts(epoch));
    // Touches still queued when a session ends go with it (the next one starts empty).
    let tap_ev =
        json!({"events": [{"k": "d", "x": 0.5, "y": 0.5}, {"k": "u", "x": 0.5, "y": 0.5}]});
    assert_eq!(call("screen.input", tap_ev)["ok"], true);
    assert_eq!(rx.len(), 2);
    // Ended while the sessions were busy answering: no sign, no frame, then the tick ends it.
    {
        let _busy = ui.panel_sessions.borrow_mut();
        ui.remote_end(crate::panel::remote::End::Screen);
    }
    assert_eq!(w.get_remote_sign(), "");
    assert!(
        !ui.remote_accepts(epoch),
        "touches of the old session dropped"
    );
    assert_eq!(ui.remote_hidden_now(), Some("ended"));
    assert!(rx.is_empty(), "the ended session's touches are dropped");
    assert!(ui.panel_sessions.borrow().remote.active());
    ui.tick_remote();
    assert!(!ui.panel_sessions.borrow().remote.active());
    assert_eq!(call("screen.start", json!({}))["error"], "screen_stopped");
    ui.panel_sessions.borrow_mut().remote = Default::default();
    assert_eq!(call("screen.start", json!({}))["ok"], true);
    // Stop on the sign: gone at once, and nobody may start for a while.
    w.invoke_remote_stop();
    assert_eq!(w.get_remote_sign(), "");
    assert_eq!(call("screen.start", json!({}))["error"], "screen_stopped");
    // The switch off ends a session too.
    ui.panel_sessions.borrow_mut().remote = Default::default();
    assert_eq!(call("screen.start", json!({}))["ok"], true);
    crate::settings_model::commit(&*ui, Change::PanelScreen(false));
    assert_eq!(w.get_remote_sign(), "");
    assert!(!ui.panel_sessions.borrow().remote.active());
    // Ask first: switched off only through the warning; then a start is in control at once.
    crate::settings_model::commit(&*ui, Change::PanelScreen(true));
    w.set_page("panel".into());
    ui.refresh_settings();
    w.set_dialog("".into());
    tap(1172.0, 318.0);
    assert_eq!(w.get_dialog(), "remote-confirm-off");
    assert!(
        w.get_remote_confirm(),
        "not before the warning is confirmed"
    );
    // The warning is the screen's own: never sent, never touched.
    assert!(!remote_ui::remote_dialog_allowed(&w.get_dialog()));
    w.set_dialog("".into());
    w.invoke_remote_confirm_toggled(false);
    assert!(!w.get_remote_confirm());
    ui.flush_settings();
    assert!(!Settings::in_dir(&dir).panel_screen_confirm());
    ui.panel_sessions.borrow_mut().remote = Default::default();
    w.set_page("home".into());
    assert_eq!(call("screen.start", json!({}))["ok"], true);
    assert!(call("screen.start", json!({})).get("waiting").is_none());
    assert_eq!(w.get_remote_sign(), "Controlled by Chrome on macOS");
    // On again at once.
    crate::settings_model::commit(&*ui, Change::PanelScreenConfirm(true));
    assert!(w.get_remote_confirm());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Nothing is asked at night, with do not disturb, during a conversation or over a dialog.
#[test]
fn panel_asks_only_when_it_may() {
    let (ui, dir) = headless_ui("panel-quiet");
    assert!(ui.screen.get_suspend_shown());
    crate::settings_model::commit(&*ui, Change::Panel(true));
    let ask = |peer: &str| ui.panel_call(&json!({"op": "pair.request", "peer": peer}));
    ui.desk.borrow_mut().night_now = true;
    assert_eq!(ask("192.0.2.1")["error"], "cannot_ask");
    ui.desk.borrow_mut().night_now = false;
    ui.view.set(Phase::Speaking);
    assert_eq!(ask("192.0.2.1")["error"], "cannot_ask");
    ui.view.set(Phase::Home);
    ui.screen.set_dialog("suspend".into());
    assert_eq!(ask("192.0.2.1")["error"], "cannot_ask");
    ui.screen.set_dialog("".into());
    ui.set_dnd(Some(now_unix() as u64 + 600));
    assert_eq!(ask("192.0.2.1")["error"], "cannot_ask");
    ui.set_dnd(None);
    // Put to sleep with Vol+ and Vol−: nothing lights it up until it wakes.
    ui.panel.borrow_mut().keys_asleep = true;
    assert_eq!(ask("192.0.2.1")["error"], "cannot_ask");
    ui.panel.borrow_mut().keys_asleep = false;
    let r = ask("192.0.2.1");
    assert_eq!(r["ok"], true);
    assert_eq!(ui.screen.get_dialog(), "panel-ask");
    // Switched off while it waits: the dialog goes, the browser hears no, nobody counted.
    crate::settings_model::commit(&*ui, Change::Panel(false));
    assert_eq!(ui.screen.get_dialog(), "");
    crate::settings_model::commit(&*ui, Change::Panel(true));
    let st = ui.panel_call(&json!({"op": "pair.status", "id": r["id"]}));
    assert_eq!(st["status"], "refused");
    ui.panel_sessions.borrow_mut().skip_pause();
    assert_eq!(ask("192.0.2.1")["ok"], true);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A tap on the markets' widget opens their page with a card each; on the cities' widget,
/// the city page, whose chips change the city; on now playing, nothing.
#[test]
fn widget_taps_open_their_pages() {
    use slint::LogicalPosition;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir) = headless_ui("widget-taps");
    let w = &ui.screen;
    let tap = |x: f32, y: f32| {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        w.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        w.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
        slint::platform::update_timers_and_animations();
    };
    // Under the card "Home Assistant is not answering", with the cards' own gap: one line.
    let show = |kind: WidgetKind| {
        *ui.widget_on.borrow_mut() = vec![kind.into()];
        ui.refresh_home();
        assert_eq!(ui.widget.borrow().kind(), Some(kind));
        w.set_page("home".into());
    };
    ui.widget_data.borrow_mut().quotes = demo_quotes()
        .into_iter()
        .map(|mut t| {
            t.at = now_unix() as i64;
            t
        })
        .collect();
    let choice = |t: &widgets::Trend| crate::feeds::QuoteChoice {
        source: crate::feeds::Source::Yahoo,
        id: t.key["yahoo:".len()..].to_string(),
        name: t.name.clone(),
    };
    let demo: Vec<_> = demo_quotes().iter().map(choice).collect();
    *ui.widget_quotes.borrow_mut() = Lists::one(demo.clone());
    show(WidgetKind::Quotes);
    tap(800.0, 456.0);
    assert_eq!(w.get_page(), "trends");
    assert_eq!(w.get_trends_kind(), "quotes");
    ui.on_page("trends");
    assert_eq!(slint::Model::row_count(&w.get_trend_rows()), 5);
    // A second markets' page with its own two: its own page in the turn, and a tap on it
    // opens its own markets.
    let second = WidgetPage::new(WidgetKind::Quotes, 2);
    ui.widget_order.borrow_mut().push(second);
    ui.widget_quotes.borrow_mut().set(1, demo[..3].to_vec());
    ui.widget_quotes.borrow_mut().set(2, demo[3..].to_vec());
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Quotes.into(), second];
    w.set_page("home".into());
    ui.refresh_home();
    assert_eq!(w.get_widget_count(), 2);
    if ui.widget.borrow().page() != Some(second) {
        let s = ui.widget.borrow_mut().swipe(1, Instant::now()).unwrap();
        ui.screen.set_widget(&s);
    }
    assert_eq!(ui.widget.borrow().page(), Some(second));
    assert_eq!(w.get_widget_title(), "Markets 2");
    tap(800.0, 456.0);
    assert_eq!(w.get_page(), "trends");
    ui.on_page("trends");
    assert_eq!(slint::Model::row_count(&w.get_trend_rows()), 2);
    assert_eq!(w.get_trends_title(), "Markets 2");
    ui.widget_order.borrow_mut().retain(|p| *p != second);
    let (choices, mut weather) = demo_cities();
    for c in &mut weather {
        c.at = now_unix() as i64;
    }
    *ui.widget_cities.borrow_mut() = Lists::one(choices);
    *ui.city_weather.borrow_mut() = weather;
    show(WidgetKind::Cities);
    tap(800.0, 456.0);
    assert_eq!(w.get_page(), "city");
    ui.on_page("city");
    assert_eq!(w.get_city_title(), "Berlin");
    // The second chip: Tokyo.
    tap(796.0, 144.0);
    assert_eq!(w.get_city_title(), "Tokyo");
    // What to check: the windows and the batteries, each in its group.
    ui.widget_data.borrow_mut().check = demo_ha(&ui.locale.borrow().clone()).0.check;
    show(WidgetKind::Check);
    tap(800.0, 456.0);
    assert_eq!(w.get_page(), "to-check");
    ui.on_page("to-check");
    assert_eq!(slint::Model::row_count(&w.get_check_openings()), 1);
    let low = slint::Model::row_data(&w.get_check_batteries(), 0).unwrap();
    assert!(low.right.ends_with('%'), "{}", low.right);
    // The board: its page from the widget, a note removed waits for Undo.
    *ui.board.borrow_mut() = vec![
        brain_link::Note {
            id: 4,
            text: "Water the plants".into(),
            created: 1,
        },
        brain_link::Note {
            id: 5,
            text: "Call the plumber".into(),
            created: 2,
        },
    ];
    ui.refresh_notes();
    show(WidgetKind::Notes);
    tap(800.0, 456.0);
    assert_eq!(w.get_page(), "notes");
    assert_eq!(slint::Model::row_count(&w.get_note_rows()), 2);
    ui.remove_later(Undo::Note(4));
    assert_eq!(slint::Model::row_count(&w.get_note_rows()), 1);
    assert_eq!(w.get_undo_text(), "Note removed");
    ui.undo_timer.stop();
    ui.desk.borrow_mut().undo = None;
    ui.refresh_notes();
    assert_eq!(slint::Model::row_count(&w.get_note_rows()), 2);
    ui.widget_data.borrow_mut().playing = Some(widgets::Playing {
        title: "Song".into(),
        artist: "Band".into(),
        player: "Speaker".into(),
    });
    show(WidgetKind::Playing);
    assert!(!w.get_widget_tappable());
    tap(800.0, 456.0);
    assert_eq!(w.get_page(), "home");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The other cities follow the home's unit when Home Assistant's weather tells it.
#[test]
fn cities_follow_the_home_s_unit() {
    let (ui, dir) = headless_ui("cities-unit");
    assert!(!ui.fahrenheit.get());
    let mut w = Weather::sample();
    w.unit = "°F".into();
    ui.set_weather(Some(w));
    assert!(ui.fahrenheit.get());
    ui.set_weather(None);
    assert!(ui.fahrenheit.get(), "a weather gone keeps the unit");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Home Assistant's data reaches the widget: each page from its message, a sensor's curve
/// when it comes; only what the pages that are on show is asked.
#[test]
fn home_assistant_data_in_the_widget() {
    let (ui, dir) = headless_ui("widget-ha");
    let (data, curves) = demo_ha(&ui.locale.borrow());
    ui.apply_hub(HubMsg::Widgets(data));
    {
        let d = ui.widget_data.borrow();
        assert_eq!(d.sensors.len(), 4);
        assert!(d.sensors[0].points.is_empty() && d.sensors[0].prev.is_none());
        assert_eq!(d.check.len(), 2);
        assert!(d.playing.is_some());
    }
    let (k, c) = curves
        .into_iter()
        .find(|(k, _)| k == "sensor.outdoor")
        .unwrap();
    let first = c.first;
    ui.apply_hub(HubMsg::Curve(k, Some(c)));
    let d = ui.widget_data.borrow();
    assert_eq!(d.sensors[0].prev, Some(first));
    assert!(!d.sensors[0].points.is_empty());
    drop(d);
    *ui.widget_ha.borrow_mut() = crate::ha::widgets::Want {
        sensors: vec!["sensor.a".into()],
        player: "media_player.b".into(),
        people: Some(vec![]),
        openings: true,
        batteries: true,
        ..Default::default()
    };
    *ui.widget_on.borrow_mut() = vec![WidgetKind::Sensors.into()];
    let w = ui.widget_want();
    assert_eq!(w.sensors, ["sensor.a"]);
    assert!(w.player.is_empty() && w.people.is_none() && !w.openings && !w.batteries);
    let _ = std::fs::remove_dir_all(&dir);
}

/// More → Widgets, touched where a finger would: each switch takes its page
/// out of the turn (and Next and Shopping back to cards), the stepper changes the interval,
/// both saved.
#[test]
fn widget_settings_switches_do_something() {
    use slint::LogicalPosition;
    use slint::platform::{PointerEventButton, WindowEvent};
    let (ui, dir) = headless_ui("widget-settings");
    let w = &ui.screen;
    let tap = |x: f32, y: f32| {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        w.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        w.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    ui.desk.borrow_mut().shopping = Some(vec![ShopList {
        entity: "todo.shopping".into(),
        name: "Shopping".into(),
        items: vec![("1".into(), "Bread".into())],
    }]);
    ui.refresh_home();
    assert!(!ui.card_kinds.borrow().contains(&"shopping"));
    use slint::Model;
    w.set_page("widgets".into());
    ui.refresh_settings();
    let on = |i: usize| w.get_widget_pages().row_data(i).unwrap().on;
    let key = |i: usize| w.get_widget_pages().row_data(i).unwrap().key.to_string();
    assert_eq!(w.get_widget_pages().row_count(), WidgetKind::ALL.len());
    assert_eq!(
        (key(0), key(1), key(2), key(3), key(12)),
        (
            "next".into(),
            "weather".into(),
            "radio".into(),
            "sounds".into(),
            "home".into()
        )
    );
    assert!((0..4).all(on) && !on(12));
    assert_eq!(w.get_widget_summary(), "13 on");
    // The pages chosen from the browser say so under their switch.
    assert_eq!(key(10), "quotes");
    assert_eq!(
        w.get_widget_pages().row_data(10).unwrap().hint,
        "0 chosen · in Settings > Access from the browser"
    );
    // The first switch: Next off, a card again.
    tap(1172.0, 258.0);
    assert!(!on(0));
    assert!(!ui.widget_on.borrow().contains(&WidgetKind::Next.into()));
    assert_eq!(w.get_widget_summary(), "12 on");
    // The weather and the radio (a taller row).
    tap(1172.0, 334.0);
    tap(1172.0, 424.0);
    assert!(!on(1) && !on(2));
    assert_eq!(
        ui.widget_on.borrow()[..2],
        [WidgetKind::Sounds, WidgetKind::Intercom]
    );
    tap(1172.0, 334.0);
    assert!(on(1));
    assert_eq!(ui.widget_on.borrow()[0], WidgetKind::Weather);
    // "Change every": + to 30 s, 1 min, by hand (and no further), − back.
    assert_eq!(w.get_widget_every(), 20);
    tap(1184.0, 166.0);
    assert_eq!(w.get_widget_every(), 30);
    tap(1184.0, 166.0);
    tap(1184.0, 166.0);
    tap(1184.0, 166.0);
    assert_eq!(w.get_widget_every(), 0);
    assert_eq!(ui.widget_every.get(), None);
    tap(960.0, 166.0);
    assert_eq!(w.get_widget_every(), 60);
    // Saved.
    ui.flush_settings();
    let saved = Settings::in_dir(&dir).widgets();
    assert_eq!(saved.1, 60);
    assert_eq!(saved.0[0], WidgetKind::Weather);
    assert!(
        !saved.0.contains(&WidgetKind::Next.into()) && !saved.0.contains(&WidgetKind::Home.into())
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The audio did not start after the reboot for it (crate::audio_down): home shows its
/// status card, one card also over an offline Home Assistant.
#[test]
fn audio_down_puts_its_card_on_the_home() {
    let dir = std::env::temp_dir().join(format!("home-companion-audiodown-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prepared = super::super::renderer::prepare_fb(
        super::super::renderer::Kind::Headless,
        Path::new(""),
        0,
    )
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
    use crate::ha::events::{CardEvent, HaCard};
    let dir = std::env::temp_dir().join(format!("home-companion-cardok-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prepared = super::super::renderer::prepare_fb(
        super::super::renderer::Kind::Headless,
        Path::new(""),
        0,
    )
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
            icon: None,
            seconds: None,
            pose: None,
            quiet: false,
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
            .filter(|e| matches!(e, CoreEvent::Ui(UiEvent::Reminder)))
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
