// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The parts `go` (main.rs) starts, one function each. The order they start in is `go`'s.

use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use home_companion::airplay::Music;
use home_companion::config::Config;
use home_companion::core::{CoreEvent, UiEvent};
use home_companion::ha::hub::{HubCmd, HubMsg};
use home_companion::ha::presence::Presence;
use home_companion::ha::setup::{Learned, Setup};
use home_companion::intercom::Link;
use home_companion::radio::Radio;
use home_companion::reflex::Reflexes;
use home_companion::sendspin::{Sendspin, Starter};
use home_companion::settings::Settings;
use home_companion::signals;
use home_companion::sounds::Sounds;
use home_companion::ui::Screen;
use home_companion::ui::backlight::WakeSource;
use home_companion::ui::renderer::{Kind, Prepared};
use home_companion::ui::screen::UiOptions;
use home_companion::ui::touch::TouchEvent;
use home_companion::ui::webview::WebOptions;
use home_companion::voice::VoiceLink;

/// What Home Assistant's cards and lists thread gives the screen: what it says, what it is told,
/// the lists chosen at first.
type Hub = (Receiver<HubMsg>, Sender<HubCmd>, Vec<String>);

/// The touch panel (device only).
pub fn touch_input<S: Screen>(
    cfg: &Config,
    prepared: &Prepared<S>,
) -> Option<Receiver<TouchEvent>> {
    if matches!(prepared.kind, Kind::Gpu | Kind::Software) && !cfg.ui.touch.is_empty() {
        let dev = if cfg.ui.touch == "auto" {
            home_companion::ui::touch::find_device()
        } else {
            Some(cfg.ui.touch.clone().into())
        };
        match dev {
            Some(d) => {
                let (tx, rx) = mpsc::channel();
                let size = prepared.logical_size();
                match home_companion::ui::touch::spawn(&d, prepared.rotation, size, tx, || {}) {
                    Ok(_) => Some(rx),
                    Err(e) => {
                        log::warn!("touch: {e}");
                        None
                    }
                }
            }
            None => {
                log::warn!("touch: no multi-touch device in /dev/input");
                None
            }
        }
    } else {
        None
    }
}

/// Volume keys (volume and wake) and the accelerometer (wake), device only.
pub fn wake_sources(
    cfg: &Config,
    kind: Kind,
    core_tx: &Sender<CoreEvent>,
) -> Option<Receiver<WakeSource>> {
    if matches!(kind, Kind::Gpu | Kind::Software) {
        let (tx, rx) = mpsc::channel();
        if cfg.screen.keys {
            home_companion::ui::sensors::spawn_keys(
                &home_companion::ui::sensors::find_key_devices(),
                &tx,
                Some(core_tx.clone()),
            );
        }
        // The light sensor, read by the motion thread every 2 s (automatic brightness).
        let light = if cfg.screen.auto_brightness {
            match home_companion::ui::light::find_bus() {
                Some(bus) => match home_companion::ui::light::Als::open(&bus) {
                    Ok(a) => Some(a),
                    Err(e) => {
                        log::warn!("light sensor: {e}: fixed brightness");
                        None
                    }
                },
                None => {
                    log::info!("light sensor: none found (fixed brightness)");
                    None
                }
            }
        } else {
            None
        };
        if cfg.screen.motion_threshold > 0.0 {
            match home_companion::ui::sensors::find_accelerometer(&cfg.screen.accelerometer) {
                Some(dir) => home_companion::ui::sensors::spawn_motion(
                    dir,
                    cfg.screen.motion_threshold,
                    Duration::from_millis(500),
                    tx,
                    light,
                ),
                None if !cfg.screen.accelerometer.is_empty() => {
                    log::info!("accelerometer: none found")
                }
                None => {}
            }
        }
        Some(rx)
    } else {
        None
    }
}

/// The stop words ("basta", "stop"): optional; without them Stop is a touch only. Each model
/// keeps its own cutoff and window from its manifest.
pub fn stop_words(cfg: &Config) -> Vec<wakeword::Detector> {
    let mut stop_detectors = Vec::new();
    if cfg.wake_word.stop_model != "off" {
        for path in cfg
            .wake_word
            .stop_model
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            let loaded = wakeword::Model::load(std::path::Path::new(path))
                .map_err(|e| e.to_string())
                .and_then(|m| {
                    let mut dc = cfg.detector_config();
                    dc.cutoff = None;
                    wakeword::Detector::new(&m, &dc)
                        .map(|d| (m, d))
                        .map_err(|e| e.to_string())
                });
            match loaded {
                Ok((m, d)) => {
                    log::info!(event = "stop_model", name = m.name.as_str(), arena_used = d.arena_used() as u64; "stop word {} \"{}\": arena {} of {} bytes, heard while thinking, speaking or ringing", m.name, m.phrase(), d.arena_used(), d.arena_size());
                    stop_detectors.push(d);
                }
                Err(e) => log::warn!(event = "stop_model_error"; "stop word {path}: {e}: skipped"),
            }
        }
    }
    stop_detectors
}

/// Local reflexes: the helper starts now (its model loads in a few seconds) and the core holds
/// utterances back for it only once it is ready.
pub fn reflexes(cfg: &Config, language: &str, core_tx: &Sender<CoreEvent>) -> Option<Reflexes> {
    cfg.reflexes.enabled.then(|| {
        let tx = core_tx.clone();
        let grammar_dir = Path::new(&cfg.character.dir).join("grammar");
        let link = home_companion::reflex::ReflexClient::start(
            home_companion::reflex::HelperPaths {
                helper: home_companion::reflex::helper_path(&cfg.reflexes.helper),
                model_dir: cfg.reflexes.model_dir.clone().into(),
                grammar_dir: grammar_dir.clone(),
            },
            language,
            move |e| {
                let _ = tx.send(CoreEvent::Reflex(e));
            },
        );
        home_companion::reflex::Reflexes::new(Box::new(link), &cfg.reflexes, grammar_dir, language)
    })
}

/// AirPlay.
pub fn airplay(cfg: &Config, player: &audio::Player, core_tx: &Sender<CoreEvent>) -> Option<Music> {
    if cfg.airplay.enabled {
        let tx = core_tx.clone();
        match home_companion::airplay::Music::start(
            &cfg.airplay,
            &cfg.satellite.name,
            &cfg.state_dir(),
            player.clone(),
            move |e| {
                let _ = tx.send(CoreEvent::Music(e));
            },
        ) {
            Ok(m) => Some(m),
            Err(e) => {
                log::warn!(event = "airplay_error"; "AirPlay: {e}: off");
                None
            }
        }
    } else {
        None
    }
}

/// Music Assistant's player: what starts it, now or when it is switched on.
pub fn sendspin(
    cfg: &Config,
    player: &audio::Player,
    core_tx: &Sender<CoreEvent>,
) -> Option<Starter> {
    // Without Home Assistant's address yet the home network is not known: the body starts again
    // when it is.
    let ha = home_companion::ha::endpoint(&cfg.home_assistant.url).ok()?;
    let mut player_cfg = cfg.sendspin.clone();
    player_cfg.enabled = true;
    let setup = home_companion::sendspin::Setup {
        name: cfg.satellite.name.clone(),
        state_dir: cfg.state_dir(),
        home: (ha.host, ha.port),
        volume: 0,
    };
    let (player, core) = (player.clone(), core_tx.clone());
    Some(Box::new(move |volume| {
        let events = home_companion::core::sendspin_events(core.clone());
        let setup = home_companion::sendspin::Setup {
            volume,
            ..setup.clone()
        };
        Sendspin::start(&player_cfg, setup, player.clone(), events)
    }))
}

/// The internet radio.
pub fn radio(cfg: &Config, player: &audio::Player, core_tx: &Sender<CoreEvent>) -> Option<Radio> {
    cfg.radio.enabled.then(|| {
        let tx = core_tx.clone();
        let radio = home_companion::radio::Radio::start(
            &cfg.radio,
            player.clone(),
            Some(Settings::in_dir(&cfg.state_dir())),
            move |e| {
                let _ = tx.send(CoreEvent::Radio(e));
            },
        );
        // Whose news, when no source is chosen.
        radio.set_language(&cfg.character.language);
        radio
    })
}

/// The background sounds.
pub fn sounds(cfg: &Config, player: &audio::Player, core_tx: &Sender<CoreEvent>) -> Option<Sounds> {
    cfg.sounds.enabled.then(|| {
        let tx = core_tx.clone();
        home_companion::sounds::Sounds::start(
            &cfg.sounds,
            std::path::Path::new(&cfg.sounds.dir),
            player.clone(),
            Some(Settings::in_dir(&cfg.state_dir())),
            move |e| {
                let _ = tx.send(CoreEvent::Sounds(e));
            },
        )
    })
}

/// The brain's sounds tool: the body answers its `sounds` events (sounds/asks.rs); with the
/// sounds off there is no subscription, and the brain does not offer the tool.
pub fn answer_sounds(s: &Sounds, core_tx: &Sender<CoreEvent>) {
    let tx = core_tx.clone();
    home_companion::sounds::asks::start(
        s.clone(),
        move |c| {
            let _ = tx.send(CoreEvent::Ui(UiEvent::Sounds(c)));
        },
        home_companion::brain_link::socket_path(),
    );
}

/// The brain's tools for the timers: the core answers its events (alarm_asks.rs).
pub fn answer_alarms(core_tx: &Sender<CoreEvent>) {
    let tx = core_tx.clone();
    home_companion::alarm_asks::start(
        move |id, ask| {
            let _ = tx.send(CoreEvent::Ask(id, ask));
        },
        home_companion::brain_link::socket_path(),
    );
}

/// The brain's radio tool: the body answers its `radio` events (radio/asks.rs).
pub fn answer_radio(r: &Radio, core_tx: &Sender<CoreEvent>) {
    let (tx, tx2) = (core_tx.clone(), core_tx.clone());
    home_companion::radio::asks::start(
        r.clone(),
        move |c| {
            let _ = tx.send(CoreEvent::Ui(UiEvent::Radio(c)));
        },
        move |minutes| {
            let (done, said) = std::sync::mpsc::channel();
            let _ = tx2.send(CoreEvent::MusicTimer(minutes, done));
            said.recv_timeout(Duration::from_secs(2)).unwrap_or(false)
        },
        home_companion::brain_link::socket_path(),
    );
}

/// The reflexes' answers in the pipeline's voice (Home Assistant's TTS, cached on disk).
pub fn voice(cfg: &Config, core_tx: &Sender<CoreEvent>) -> Option<Box<dyn VoiceLink>> {
    let tx = core_tx.clone();
    home_companion::voice::Voice::start(
        home_companion::voice::VoiceConfig {
            url: cfg.home_assistant.url.clone(),
            auth: std::sync::Arc::new(cfg.ha_auth()),
            state_dir: cfg.state_dir(),
        },
        move |r| {
            let _ = tx.send(CoreEvent::Voice(r));
        },
    )
    .map_err(|e| log::warn!("voice thread: {e}"))
    .ok()
    .map(|v| Box::new(v) as Box<dyn home_companion::voice::VoiceLink>)
}

/// The other rooms, through the brain and Home Assistant.
pub fn other_rooms(cfg: &Config, core_tx: &Sender<CoreEvent>) -> Box<dyn Link> {
    let tx = std::sync::Mutex::new(core_tx.clone());
    Box::new(home_companion::intercom::BrainWay::start(
        home_companion::brain_link::socket_path(),
        cfg.state_dir().join(home_companion::ha::setup::STATE_FILE),
        move |c| {
            if let Ok(tx) = tx.lock() {
                let _ = tx.send(CoreEvent::Ui(UiEvent::Intercom(c)));
            }
        },
    )) as Box<dyn Link>
}

/// The way to the other devices that hear the wake word (`[wake_word] nearest_only`): its own
/// connection to the same Home Assistant as the hub's, with the same token.
pub fn other_devices(
    cfg: &Config,
    core_tx: &Sender<CoreEvent>,
) -> Option<Box<dyn home_companion::nearest::link::Link>> {
    let auth = cfg.ha_auth();
    let tx = core_tx.clone();
    home_companion::nearest::link::HaWay::start(
        &cfg.home_assistant.url,
        move || auth.access_token().map_err(|e| e.to_string()),
        move |e, at| {
            let _ = tx.send(CoreEvent::Nearest(e, at));
        },
    )
    .map_err(|e| log::warn!("the other devices: {e}"))
    .ok()
    .map(|l| Box::new(l) as Box<dyn home_companion::nearest::link::Link>)
}

/// What the brain (home-companion-brain) needs from the body: Home Assistant with the body's
/// tokens, and what the agent always knows.
pub fn feed_brain(cfg: &Config) {
    home_companion::brain_link::feed_ha_token(
        home_companion::brain_link::socket_path(),
        std::sync::Arc::new(cfg.ha_auth()),
        cfg.home_assistant.url.clone(),
        cfg.state_dir().join(home_companion::ha::setup::STATE_FILE),
        Settings::in_dir(&cfg.state_dir()),
        cfg.character.language.clone(),
        cfg.satellite.name.clone(),
    );
    // What the agent always knows, as a state in Home Assistant (ha/memory.rs).
    home_companion::ha::memory::spawn(
        home_companion::brain_link::socket_path(),
        std::sync::Arc::new(cfg.ha_auth()),
        cfg.home_assistant.url.clone(),
        cfg.satellite.name.clone(),
        cfg.state_dir().join(home_companion::ha::setup::STATE_FILE),
    );
}

/// Cards and shopping lists from Home Assistant (one WebSocket connection, its own thread):
/// the lists the user chose on the screen, else `[lists] shopping`, else every `todo.*`.
pub fn hub(cfg: &Config, character: &character::Character) -> Option<Hub> {
    let settings_lists = Settings::in_dir(&cfg.state_dir()).lists();
    let hub_lists = if !settings_lists.is_empty() {
        settings_lists
    } else if !cfg.lists.shopping.is_empty() {
        vec![cfg.lists.shopping.clone()]
    } else {
        Vec::new()
    };
    let hc = home_companion::ha::hub::HubConfig {
        url: cfg.home_assistant.url.clone(),
        auth: std::sync::Arc::new(cfg.ha_auth()),
        // With its room in the name the device is told apart from the others.
        device: match Settings::in_dir(&cfg.state_dir()).room() {
            Some(r) if !r.called.is_empty() => cfg.satellite.name.clone(),
            _ => character.name.clone(),
        },
        lists: hub_lists.clone(),
    };
    match home_companion::ha::hub::spawn(hc, signals::stop_requested) {
        Ok((rx, tx, _)) => Some((rx, tx, hub_lists)),
        Err(e) => {
            log::warn!("Home Assistant hub thread: {e}");
            None
        }
    }
}

/// Settings → Home Assistant: the setup after the QR link and its checks (own thread).
pub fn ha_setup(cfg: &Config, learned: &Learned, presence: &Presence) -> Option<Setup> {
    let mut sc = cfg
        .setup_config(std::sync::Arc::new(cfg.ha_auth()))
        .map_err(|e| log::warn!("Home Assistant setup: {e}"))
        .ok()?;
    sc.learned = Some(learned.clone());
    sc.presence = presence.clone();
    home_companion::ha::setup::spawn(sc, signals::stop_requested)
        .map_err(|e| log::warn!("Home Assistant setup thread: {e}"))
        .ok()
}

/// Home Assistant's view. Without its address (the first start has not found it yet) it waits.
pub fn web_view(cfg: &Config, opts: &UiOptions) -> Option<WebOptions> {
    (cfg.web.enabled && !cfg.home_assistant.url.is_empty()).then(|| {
        home_companion::ui::webview::WebOptions {
            cfg: cfg.web.clone(),
            locales: opts.locales.clone(),
            language: opts.language.clone(),
            state_dir: cfg.state_dir(),
            gpu: false,
            page: home_companion::ui::webview::page_url(&cfg.home_assistant.url, &cfg.web.path)
                .unwrap_or_default(),
        }
    })
}
