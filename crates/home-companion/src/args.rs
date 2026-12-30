// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The command line (hand-rolled).

use std::path::PathBuf;

pub const USAGE: &str =
    "usage: home-companion [--config FILE] [--simulator] [--renderer auto|gpu|software|window|headless]
           [--state home|listening|thinking|speaking|error|offline|ringing|volume] [--screenshot FILE.png]
           [--size WxH] [--exit-after SECONDS] [--print-config] [--version] [--reset-console]
       home-companion audio-probe [--config FILE]
       home-companion mic-levels [--seconds N] [--config FILE]
       home-companion wake-test FILE.wav... [--config FILE]
       home-companion wake-score FILE.wav... [--playing] [--floor DBFS] [--config FILE]
       home-companion bus-ping [--count N] [--config FILE]
       home-companion check-config [--config FILE] [--simulator]
       home-companion web-login [--config FILE]
       home-companion web-url [--config FILE]
       home-companion ha-setup check|repair [ROW]|unlink [--config FILE]
       home-companion radio search TEXT...|country CC|tag GENRE|play URL [--seconds N] [--config FILE]
       home-companion sounds list|play KEY[:LEVEL]... [--seconds N] [--config FILE]

  --simulator     a window and the laptop's microphone and speaker; Home Assistant may also
                  connect from 127.0.0.1; the repository's characters and locales
  --state S       show state S with fixed sample data (golden screenshots, docs); volume =
                  the home with the volume bar
  --screenshot F  save the screen as PNG at exit (with --exit-after)
  --size WxH      the screen of --renderer headless, in pixels (1280x800)
  --exit-after N  quit after N seconds
  wake-score      how clearly the wake word is heard in the recordings, in dB over the room's noise;
                  --playing: the device played meanwhile; --floor: the room's level (else the file's)
  bus-ping        how long an event takes over Home Assistant's bus and back (N = 40, one a second)
  web-login       print the login line for `home-companion-web --token-stdin` (pipe it, never log it)
  web-url         print the page for `home-companion-web --url` ([home_assistant] url + [web] path);
                  fails while [web] enabled is false
  ha-setup        Home Assistant set up for the body, as Settings → Home Assistant does it:
                  check (read only), repair (what is missing; ROW = also that row's choice),
                  unlink (remove what the body made, then the link)
  radio           the internet radio from the shell: a list from Radio Browser (search by name,
                  a country's or a genre's most voted), or play an address for N seconds (30)
                  through the configured audio
  sounds          the background sounds from the shell: the list (key, file or made, default level),
                  or up to four played together at their levels (0-100) for N seconds (30)";

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Run,
    AudioProbe,
    MicLevels {
        seconds: f64,
    },
    WakeTest {
        files: Vec<PathBuf>,
    },
    WakeScore {
        files: Vec<PathBuf>,
        playing: bool,
        /// The room's level, dBFS.
        floor: Option<f32>,
    },
    BusPing {
        count: u32,
    },
    CheckConfig,
    WebLogin,
    WebUrl,
    HaSetup {
        action: String,
        row: Option<String>,
    },
    /// `radio search|country|tag|play <words>`.
    Radio {
        action: String,
        arg: String,
        seconds: f64,
    },
    /// `sounds list` / `sounds play rain:70 fireplace:40`.
    Sounds {
        play: Option<Vec<(String, Option<u8>)>>,
        seconds: f64,
    },
    PrintConfig,
    Version,
    ResetConsole,
}

#[derive(Debug, Clone)]
pub struct Args {
    pub command: Command,
    pub config: Option<PathBuf>,
    pub simulator: bool,
    pub renderer: Option<String>,
    /// The screen of `--renderer headless`, in pixels (None = 1280x800).
    pub size: Option<(u32, u32)>,
    pub state: Option<String>,
    pub screenshot: Option<PathBuf>,
    pub exit_after: Option<f64>,
    /// Hidden: press Talk this many seconds after run-satellite (tests without a wake word).
    pub auto_talk_at: Option<f64>,
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut a = Args {
        command: Command::Run,
        config: None,
        simulator: false,
        renderer: None,
        size: None,
        state: None,
        screenshot: None,
        exit_after: None,
        auto_talk_at: None,
    };
    let mut it = args.into_iter().peekable();
    let mut seconds: Option<f64> = None;
    let mut count: Option<u32> = None;
    let mut playing = false;
    let mut floor: Option<f32> = None;
    let mut files = Vec::new();
    let mut sub: Option<String> = None;
    if let Some(first) = it.peek() {
        if !first.starts_with('-') {
            sub = it.next();
        }
    }
    while let Some(flag) = it.next() {
        let mut value = || it.next().ok_or_else(|| format!("{flag} needs a value"));
        let num = |v: String, name: &str| -> Result<f64, String> {
            v.parse::<f64>()
                .ok()
                .filter(|x| x.is_finite() && *x >= 0.0)
                .ok_or_else(|| format!("{name}: not a number: {v}"))
        };
        match flag.as_str() {
            "--config" => a.config = Some(value()?.into()),
            "--simulator" => a.simulator = true,
            "--renderer" => {
                let r = value()?;
                if !["auto", "gpu", "software", "window", "headless"].contains(&r.as_str()) {
                    return Err(format!(
                        "--renderer {r}: auto, gpu, software, window or headless"
                    ));
                }
                a.renderer = Some(r);
            }
            "--size" => {
                let v = value()?;
                let size = v
                    .split_once('x')
                    .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                    .filter(|(w, h)| (320..=4096).contains(w) && (240..=4096).contains(h));
                a.size = Some(size.ok_or_else(|| format!("--size {v}: WIDTHxHEIGHT"))?);
            }
            "--state" => {
                let s = value()?;
                if crate::ui::screen::Demo::parse(&s).is_none() {
                    return Err(format!(
                        "--state {s}: home, listening, thinking, speaking, error, offline, ringing or volume"
                    ));
                }
                a.state = Some(s);
            }
            "--screenshot" => a.screenshot = Some(value()?.into()),
            "--exit-after" => a.exit_after = Some(num(value()?, "--exit-after")?),
            "--auto-talk-at" => a.auto_talk_at = Some(num(value()?, "--auto-talk-at")?),
            "--seconds" => seconds = Some(num(value()?, "--seconds")?),
            "--playing" => playing = true,
            "--floor" => {
                let v = value()?;
                let f = v.parse().ok().filter(|f| (-120.0..=0.0).contains(f));
                floor = Some(f.ok_or_else(|| format!("--floor {v}: -120 to 0 dBFS"))?);
            }
            "--count" => {
                let v = value()?;
                let n = v.parse().ok().filter(|n| (1..=1000).contains(n));
                count = Some(n.ok_or_else(|| format!("--count {v}: 1 to 1000"))?);
            }
            "--print-config" => a.command = Command::PrintConfig,
            "--version" | "-V" => a.command = Command::Version,
            "--reset-console" => a.command = Command::ResetConsole,
            "--help" | "-h" => return Err(String::new()),
            f if !f.starts_with('-')
                && matches!(
                    sub.as_deref(),
                    Some("wake-test" | "wake-score" | "ha-setup" | "radio" | "sounds")
                ) =>
            {
                files.push(PathBuf::from(f))
            }
            _ => return Err(format!("unknown option {flag}")),
        }
    }
    if let Some(s) = sub {
        a.command = match s.as_str() {
            "audio-probe" => Command::AudioProbe,
            "mic-levels" => Command::MicLevels {
                seconds: seconds.unwrap_or(10.0),
            },
            "radio" => {
                let words: Vec<String> = files
                    .iter()
                    .map(|f| f.to_string_lossy().into_owned())
                    .collect();
                match words.split_first() {
                    Some((a, rest))
                        if ["search", "country", "tag", "play"].contains(&a.as_str())
                            && !rest.is_empty() =>
                    {
                        Command::Radio {
                            action: a.clone(),
                            arg: rest.join(" "),
                            seconds: seconds.unwrap_or(30.0),
                        }
                    }
                    _ => return Err("radio search TEXT|country CC|tag GENRE|play URL".into()),
                }
            }
            "sounds" => {
                let words: Vec<String> = files
                    .iter()
                    .map(|f| f.to_string_lossy().into_owned())
                    .collect();
                let usage = || "sounds list|play KEY[:LEVEL]...".to_string();
                match words.split_first() {
                    Some((a, [])) if a == "list" => Command::Sounds {
                        play: None,
                        seconds: 0.0,
                    },
                    Some((a, rest)) if a == "play" && !rest.is_empty() => {
                        let mut play = Vec::new();
                        for w in rest {
                            let (k, l) = match w.split_once(':') {
                                Some((k, l)) => {
                                    (k, Some(l.parse::<u8>().map_err(|_| usage())?.min(100)))
                                }
                                None => (w.as_str(), None),
                            };
                            play.push((k.to_string(), l));
                        }
                        Command::Sounds {
                            play: Some(play),
                            seconds: seconds.unwrap_or(30.0),
                        }
                    }
                    _ => return Err(usage()),
                }
            }
            "wake-test" if files.is_empty() => {
                return Err("wake-test needs at least one WAV file".into());
            }
            "wake-test" => Command::WakeTest { files },
            "wake-score" if files.is_empty() => {
                return Err("wake-score needs at least one WAV file".into());
            }
            "wake-score" => Command::WakeScore {
                files,
                playing,
                floor,
            },
            "bus-ping" => Command::BusPing {
                count: count.unwrap_or(40),
            },
            "check-config" => Command::CheckConfig,
            "web-login" => Command::WebLogin,
            "web-url" => Command::WebUrl,
            "ha-setup" => {
                let words: Vec<String> = files
                    .iter()
                    .map(|f| f.to_string_lossy().into_owned())
                    .collect();
                match words.as_slice() {
                    [a] if ["check", "repair", "unlink"].contains(&a.as_str()) => {
                        Command::HaSetup {
                            action: a.clone(),
                            row: None,
                        }
                    }
                    [a, r] if a == "repair" && crate::ha::setup::ROWS.contains(&r.as_str()) => {
                        Command::HaSetup {
                            action: a.clone(),
                            row: Some(r.clone()),
                        }
                    }
                    _ => return Err("ha-setup check|repair [ROW]|unlink".into()),
                }
            }
            _ => return Err(format!("unknown command {s}")),
        };
    }
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Result<Args, String> {
        parse(s.split_whitespace().map(String::from))
    }

    #[test]
    fn run_options() {
        let a = p("--config x.toml --simulator --state thinking --screenshot o.png --exit-after 2")
            .unwrap();
        assert_eq!(a.command, Command::Run);
        assert!(a.simulator);
        assert_eq!(a.state.as_deref(), Some("thinking"));
        assert_eq!(a.exit_after, Some(2.0));
        assert!(p("--state nap").is_err());
        assert!(p("--renderer vulkan").is_err());
        assert!(p("--bogus").is_err());
    }

    #[test]
    fn subcommands() {
        assert_eq!(
            p("mic-levels --seconds 5").unwrap().command,
            Command::MicLevels { seconds: 5.0 }
        );
        assert_eq!(
            p("radio search jazz radio").unwrap().command,
            Command::Radio {
                action: "search".into(),
                arg: "jazz radio".into(),
                seconds: 30.0
            }
        );
        assert_eq!(
            p("radio play http://radio.example/live --seconds 5")
                .unwrap()
                .command,
            Command::Radio {
                action: "play".into(),
                arg: "http://radio.example/live".into(),
                seconds: 5.0
            }
        );
        assert!(p("radio play").is_err());
        assert_eq!(
            p("sounds play rain:70 fireplace --seconds 5")
                .unwrap()
                .command,
            Command::Sounds {
                play: Some(vec![("rain".into(), Some(70)), ("fireplace".into(), None)]),
                seconds: 5.0
            }
        );
        assert_eq!(
            p("sounds list").unwrap().command,
            Command::Sounds {
                play: None,
                seconds: 0.0
            }
        );
        assert!(p("sounds play").is_err());
        assert!(p("sounds play rain:x").is_err());
        assert!(p("radio dance x").is_err());
        assert_eq!(
            p("wake-test a.wav b.wav --config c.toml").unwrap().command,
            Command::WakeTest {
                files: vec!["a.wav".into(), "b.wav".into()]
            }
        );
        assert!(p("wake-test").is_err());
        assert_eq!(
            p("wake-score a.wav --playing --floor -62.5")
                .unwrap()
                .command,
            Command::WakeScore {
                files: vec!["a.wav".into()],
                playing: true,
                floor: Some(-62.5)
            }
        );
        assert!(p("wake-score").is_err());
        assert!(p("wake-score a.wav --floor 3").is_err());
        assert_eq!(
            p("bus-ping").unwrap().command,
            Command::BusPing { count: 40 }
        );
        assert_eq!(
            p("bus-ping --count 5").unwrap().command,
            Command::BusPing { count: 5 }
        );
        assert!(p("bus-ping --count 0").is_err());
        assert!(p("frobnicate").is_err());
        assert_eq!(p("check-config").unwrap().command, Command::CheckConfig);
        assert_eq!(p("web-url").unwrap().command, Command::WebUrl);
        assert_eq!(
            p("ha-setup repair vad").unwrap().command,
            Command::HaSetup {
                action: "repair".into(),
                row: Some("vad".into())
            }
        );
        assert!(p("ha-setup repair nothing").is_err());
        assert!(p("ha-setup").is_err());
    }
}
