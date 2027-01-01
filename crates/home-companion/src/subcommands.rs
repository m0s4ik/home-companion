// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The runbook's helpers: `audio-probe`, `mic-levels`, `wake-test`, `wake-score`, `bus-ping`,
//! `check-config`, `radio`, `sounds`.
//! None of them plays a sound but `radio play`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::config::{Config, Source};

/// What the pcm devices accept (hw_params only: nothing changes, nothing sounds).
pub fn audio_probe(cfg: &Config) -> Result<(), String> {
    for (dev, playback) in [
        (&cfg.audio.playback_device, true),
        (&cfg.audio.capture_device, false),
    ] {
        let dir = if playback { "playback" } else { "capture" };
        match audio::probe::alsa_formats(dev, playback) {
            Ok(json) => println!("{dir} {dev}:\n{json}"),
            Err(e) => println!("{dir} {dev}: {e}"),
        }
    }
    Ok(())
}

/// Levels of the left, right and average channel every second (to choose
/// `audio.capture_channel`): one JSON line per second, then a summary.
pub fn mic_levels(cfg: &Config, seconds: f64) -> Result<(), String> {
    let acfg = cfg.audio_config();
    let mut rows = Vec::new();
    audio::meter::capture_levels(
        &acfg,
        Duration::from_secs_f64(seconds),
        Duration::from_secs(1),
        |l| {
            println!(
                "{}",
                serde_json::json!({
                    "at_s": l.at_s,
                    "left_rms_dbfs": l.left_rms_dbfs, "left_peak": l.left_peak,
                    "right_rms_dbfs": l.right_rms_dbfs, "right_peak": l.right_peak,
                    "average_rms_dbfs": l.average_rms_dbfs, "average_peak": l.average_peak,
                })
            );
            rows.push((l.left_rms_dbfs, l.right_rms_dbfs, l.average_rms_dbfs));
        },
    )
    .map_err(|e| format!("mic-levels: {e}"))?;
    if !rows.is_empty() {
        let n = rows.len() as f32;
        let mean = |f: fn(&(f32, f32, f32)) -> f32| rows.iter().map(f).sum::<f32>() / n;
        println!(
            "mean rms dBFS over {} s: left {:.1}, right {:.1}, average {:.1} (now: capture_channel = {:?})",
            rows.len(),
            mean(|r| r.0),
            mean(|r| r.1),
            mean(|r| r.2),
            cfg.audio.capture_channel
        );
    }
    Ok(())
}

/// The microphone's channel of a 16 kHz WAV file.
fn read_wav(cfg: &Config, f: &Path) -> Result<Vec<i16>, String> {
    let channel = match cfg.audio.capture_channel.as_str() {
        "right" => Some(1),
        _ => Some(0),
    };
    wakeword::wav::read_16k(f, channel).map_err(|e| format!("{}: {e}", f.display()))
}

/// Runs the wake word detector over WAV files (16 kHz; channel = `audio.capture_channel`
/// for stereo files) and prints every detection, then the totals.
pub fn wake_test(cfg: &Config, files: &[PathBuf]) -> Result<u32, String> {
    let model = crate::wake_model(cfg)?;
    let mut total = 0;
    for f in files {
        let samples = read_wav(cfg, f)?;
        let mut d =
            wakeword::Detector::new(&model, &cfg.detector_config()).map_err(|e| e.to_string())?;
        let mut n = 0;
        let mut max_p = 0f32;
        for chunk in samples.chunks(audio::FRAME_SAMPLES) {
            if let Some(det) = d.feed(chunk).map_err(|e| e.to_string())? {
                println!(
                    "{}: {} at {:.2} s (p {:.3})",
                    f.display(),
                    det.name,
                    det.at.as_secs_f64(),
                    det.probability
                );
                n += 1;
            }
            max_p = max_p.max(d.last_probability());
        }
        let s = d.stats();
        let audio_s = s.samples as f64 / wakeword::SAMPLE_RATE as f64;
        println!(
            "{}: {n} detection(s) in {audio_s:.1} s, max probability {max_p:.3}, cpu {:.4} s per audio second, arena {} of {} bytes",
            f.display(),
            if audio_s > 0.0 {
                s.cpu_s / audio_s
            } else {
                0.0
            },
            d.arena_used(),
            d.arena_size()
        );
        total += n;
    }
    println!("total detections: {total}");
    Ok(total)
}

/// How clearly the wake word is heard in WAV files ([`crate::nearest::measure`]), at every
/// detection as the wake word thread measures it, or at the end of a file without one. `floor`:
/// the room's level, else what the file has before.
pub fn wake_score(
    cfg: &Config,
    files: &[PathBuf],
    playing: bool,
    floor: Option<f32>,
) -> Result<(), String> {
    use crate::nearest::measure::{RoomFloor, score};
    let model = crate::wake_model(cfg)?;
    let cal = cfg.mic_cal();
    let window = (reflex::wake_check::AUDIO_S * audio::CAPTURE_RATE as f32) as usize;
    for f in files {
        let samples = read_wav(cfg, f)?;
        let mut d =
            wakeword::Detector::new(&model, &cfg.detector_config()).map_err(|e| e.to_string())?;
        let mut room = RoomFloor::default();
        let show = |end: usize, room: &RoomFloor, what: &str| {
            let audio = &samples[end.saturating_sub(window)..end];
            let s = score(audio, floor.or(room.dbfs()), playing, &cal);
            println!(
                "{}: {what} at {:.2} s: {:.1} dB (word {:.1}, under it {:.1}, room {:.1} dBFS)",
                f.display(),
                end as f64 / audio::CAPTURE_RATE as f64,
                s.db(),
                s.word,
                s.now,
                s.room
            );
        };
        let mut heard = false;
        for (i, chunk) in samples.chunks_exact(audio::FRAME_SAMPLES).enumerate() {
            room.push(audio::Level::of(chunk).rms_dbfs, playing);
            if let Some(det) = d.feed(chunk).map_err(|e| e.to_string())? {
                show((i + 1) * audio::FRAME_SAMPLES, &room, &det.name);
                heard = true;
            }
        }
        if !heard {
            show(samples.len(), &room, "no wake word, the end");
        }
    }
    Ok(())
}

/// How long an event takes over Home Assistant's bus and back ([`crate::nearest::ping`]).
pub fn bus_ping(cfg: &Config, count: u32) -> Result<(), String> {
    use crate::nearest::ping;
    if cfg.home_assistant.url.is_empty() {
        return Err("no [home_assistant] url".into());
    }
    let ep = crate::ha::endpoint(&cfg.home_assistant.url)?;
    let token = cfg.ha_auth().access_token().map_err(|e| e.to_string())?;
    let timeout = Duration::from_secs(10);
    let mut ws = crate::ha::ws::WebSocket::connect(&ep.host, ep.port, &ep.path, timeout)
        .map_err(|e| format!("bus-ping: {e}"))?;
    ws.log_in(&token, timeout)?;
    ws.set_read_timeout(Duration::from_millis(100))
        .map_err(|e| e.to_string())?;
    let (every, wait) = (Duration::from_secs(1), Duration::from_secs(2));
    let t = ping::run(&mut ws, count, every, wait, |n, ms| match ms {
        Some(ms) => println!("{:>4}  {ms:.1} ms", n + 1),
        None => println!("{:>4}  lost", n + 1),
    })?;
    ws.close();
    let show = |p| {
        t.within(p)
            .map_or("never".into(), |ms| format!("{ms:.0} ms"))
    };
    println!(
        "{} back, {} lost; half within {}, 95 % within {}, all within {}: {} (95 % must be back within {} ms)",
        t.ms.len(),
        t.lost,
        show(50),
        show(95),
        show(100),
        if t.good() { "good" } else { "TOO SLOW" },
        ping::TARGET.as_millis()
    );
    Ok(())
}

/// Loads everything a run needs and says what it found.
pub fn check_config(cfg: &Config, source: &Source) -> Result<(), String> {
    match source {
        Source::File(p) => println!("config: {}", p.display()),
        Source::Missing(p) => println!("config: {} not found, defaults used", p.display()),
    }
    let c = character::load(Path::new(&cfg.character.dir))
        .map_err(|e| format!("character {}: {}", cfg.character.dir, e.join("; ")))?;
    println!(
        "character: {} ({}), languages {}",
        c.name,
        cfg.character.dir,
        c.languages().collect::<Vec<_>>().join(", ")
    );
    let l = locale::load_or_english(Path::new(&cfg.paths.locales_dir), &cfg.character.language)
        .map_err(|e| format!("locale: {}", e.join("; ")))?;
    println!("locale: {} ({})", l.code, cfg.paths.locales_dir);
    let m = crate::wake_model(cfg)?;
    let d = wakeword::Detector::new(&m, &cfg.detector_config()).map_err(|e| e.to_string())?;
    println!(
        "wake word: {} \"{}\" ({}), arena {} of {} bytes",
        m.name,
        m.phrase(),
        cfg.wake_word.model,
        d.arena_used(),
        d.arena_size()
    );
    let nets = cfg.allowed_nets()?;
    println!(
        "listen: {}, allowed: {}",
        cfg.satellite.bind,
        if nets.is_empty() {
            "NOBODY (set satellite.allowed)".into()
        } else {
            cfg.satellite.allowed.join(", ")
        }
    );
    println!(
        "audio: {} (playback {}, capture {} x{} {})",
        cfg.audio.backend,
        cfg.audio.playback_device,
        cfg.audio.capture_device,
        cfg.audio.capture_channels,
        cfg.audio.capture_channel
    );
    println!(
        "ui: renderer {}, rotation {}, touch {:?}",
        cfg.ui.renderer, cfg.ui.rotation, cfg.ui.touch
    );
    println!("state: {}", cfg.paths.state_dir);
    println!("ok");
    Ok(())
}

/// `home-companion ha-setup check|repair [ROW]|unlink`: Settings → Home Assistant from the shell (each
/// row printed in the configured language as it changes).
pub fn ha_setup(cfg: &Config, action: &str, row: Option<&str>) -> Result<(), String> {
    use crate::ha::setup::{self, Level, Row, Scope};
    if cfg.home_assistant.url.is_empty() {
        return Err("no [home_assistant] url".into());
    }
    let locale =
        locale::load_or_english(Path::new(&cfg.paths.locales_dir), &cfg.character.language)
            .map_err(|e| e.join("; "))?;
    let name = cfg.satellite.name.clone();
    let show = |rows: &[Row]| {
        for r in rows {
            let mark = match r.level {
                Level::Ok => "ok  ",
                Level::Warn => "WARN",
                Level::Bad => "BAD ",
                Level::Skipped => "--  ",
                Level::Unknown => "?   ",
            };
            let label = locale
                .text(&format!("ha_row_{}", r.id))
                .replace("{name}", &name);
            let detail = r.detail(|k| locale.text(k).replace("{name}", &name));
            let repair = if r.repair { "  [repair]" } else { "" };
            println!("{mark} {label}: {detail}{repair}");
        }
        println!();
    };
    let auth = std::sync::Arc::new(cfg.ha_auth());
    let sc = cfg.setup_config(auth.clone())?;
    let url = &cfg.home_assistant.url;
    let ep = crate::ha::endpoint(url)?;
    let host = crate::ha::link::local_address(&ep.host, ep.port).map_err(|e| e.to_string())?;
    let body = setup::Body {
        name: sc.name.clone(),
        host: host.to_string(),
        wyoming_port: sc.wyoming_port,
        mcp_port: sc.mcp_port,
        prompt: sc.prompt.clone(),
        choice: sc.settings.assistant(),
        room: crate::settings::Settings::in_dir(&cfg.state_dir())
            .room()
            .map(|r| r.id)
            .unwrap_or_default(),
        voices: sc.voices.clone(),
        language: sc.language.clone(),
        // The body is another process: its connections are the system's.
        presence: crate::ha::presence::Presence::of_port(sc.wyoming_port),
    };
    let token = auth.access_token().map_err(|e| e.to_string())?;
    let mut api = setup::HaApi::connect(url, &token)?;
    let mut st = setup::State::load(&sc.state_file);
    let brain = crate::brain_link::brain_info;
    match action {
        "check" => show(&setup::check(&mut api, &st, &body, brain)),
        "repair" => {
            let scope = row.map_or(Scope::Missing, |r| Scope::Row(r.to_string()));
            let mut last = String::new();
            let mut progress = |rows: &[Row]| {
                let now = format!("{rows:?}");
                if now != last {
                    show(rows);
                    last = now;
                }
            };
            setup::repair(
                &mut api,
                &mut st,
                &sc.state_file,
                &body,
                brain,
                scope,
                &mut progress,
            )?;
        }
        "unlink" => {
            let errors = setup::unlink(&mut api, &st, &body.name);
            if !errors.is_empty() {
                return Err(errors.join("; "));
            }
            let _ = std::fs::remove_file(&sc.state_file);
            drop(api);
            sc.settings.forget_assistant();
            auth.unlink();
            println!("unlinked");
        }
        _ => unreachable!(),
    }
    Ok(())
}

/// `radio search|country|tag <words>`: a list from Radio Browser, one station a line;
/// `radio play <url>`: the address through the configured audio for `seconds` (its states and
/// titles printed), as the body would play it.
pub fn radio(cfg: &Config, action: &str, arg: &str, seconds: f64) -> Result<(), String> {
    use crate::radio::{Command, Event, PlayState, Query, directory::Directory};
    let query = match action {
        "search" => Some(Query::Name(arg.into())),
        "country" => Some(Query::Country(arg.into())),
        "tag" => Some(Query::Tag(arg.into())),
        _ => None,
    };
    if let Some(q) = query {
        let mut d = Directory::new(crate::feeds::http::Curl::default());
        let list = d.stations(&q, 30).map_err(|e| format!("radio: {e}"))?;
        for s in &list {
            println!(
                "{}\t{} {}k\t{}\t{}\t{}\t{}",
                s.name,
                s.codec,
                s.bitrate,
                s.country,
                s.tags.join(","),
                s.uuid,
                s.url
            );
        }
        eprintln!("{} stations", list.len());
        return Ok(());
    }
    let audio = audio::Audio::start(&cfg.audio_config(), Box::new(|_| {}))
        .map_err(|e| format!("audio: {e}"))?;
    let (tx, rx) = std::sync::mpsc::channel();
    let radio = crate::radio::Radio::start(&cfg.radio, audio.player(), None, move |e| {
        let _ = tx.send(e);
    });
    radio.command(Command::PlayUrl(arg.into()));
    let until = std::time::Instant::now() + Duration::from_secs_f64(seconds);
    let mut failed = None;
    while let Some(left) = until.checked_duration_since(std::time::Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(Event::Status(Some(s))) => {
                println!(
                    "{:?} {} | {} - {}",
                    s.state, s.station.name, s.artist, s.title
                );
                if let PlayState::Failed(f) = s.state {
                    failed = Some(f);
                    break;
                }
            }
            Ok(Event::Refused(r)) => return Err(format!("radio: {r:?}")),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    radio.shutdown();
    audio.stop();
    match failed {
        Some(f) => Err(format!("radio: {f:?}")),
        None => Ok(()),
    }
}

/// `sounds list` (the catalogue) or `sounds play KEY[:LEVEL]...` (through the configured audio,
/// `[audio] playback = "null"` for a measurement without a speaker): the CPU it took is printed.
pub fn sounds(
    cfg: &Config,
    play: Option<&[(String, Option<u8>)]>,
    seconds: f64,
) -> Result<(), String> {
    use crate::sounds::{Catalogue, Command, Event, catalogue::Kind};
    let dir = std::path::Path::new(&cfg.sounds.dir);
    let Some(play) = play else {
        for e in Catalogue::load(dir).entries() {
            let what = match &e.kind {
                Kind::File(p) => p.display().to_string(),
                Kind::White => "made: white noise".into(),
                Kind::Pink => "made: pink noise".into(),
            };
            println!("{}\t{}\t{}", e.key, e.level, what);
        }
        return Ok(());
    };
    let audio = audio::Audio::start(&cfg.audio_config(), Box::new(|_| {}))
        .map_err(|e| format!("audio: {e}"))?;
    let (tx, rx) = std::sync::mpsc::channel();
    let sounds = crate::sounds::Sounds::start(&cfg.sounds, dir, audio.player(), None, move |e| {
        let _ = tx.send(e);
    });
    let cpu0 = audio::process_cpu_seconds();
    let t0 = std::time::Instant::now();
    for (k, l) in play {
        if let Some(l) = l {
            sounds.command(Command::Level {
                key: k.clone(),
                level: *l,
            });
        }
        sounds.command(Command::On(k.clone()));
    }
    let until = t0 + Duration::from_secs_f64(seconds);
    let mut refused = None;
    while let Some(left) = until.checked_duration_since(std::time::Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(Event::Refused(r)) => {
                eprintln!("sounds: refused: {r:?}");
                refused.get_or_insert(r);
            }
            Ok(Event::Status(_)) => {}
            Err(_) => break,
        }
    }
    let on: Vec<String> = sounds
        .status()
        .sounds
        .into_iter()
        .filter(|s| s.on)
        .map(|s| format!("{}:{}", s.key, s.level))
        .collect();
    let wall = t0.elapsed().as_secs_f64();
    let cpu = audio::process_cpu_seconds() - cpu0;
    let t = std::time::Instant::now();
    sounds.shutdown();
    let stop = t.elapsed();
    audio.stop();
    println!(
        "sounds {}: {:.1} s, CPU {:.2} s = {:.1}% of a core (the whole process); stopped in {} ms",
        on.join(" "),
        wall,
        cpu,
        100.0 * cpu / wall,
        stop.as_millis()
    );
    match refused {
        Some(r) => Err(format!("sounds: {r:?}")),
        None => Ok(()),
    }
}
