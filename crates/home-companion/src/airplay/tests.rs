// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;

#[test]
fn the_patchs_lines() {
    assert_eq!(
        parse_event("@hc client iPhone di Test"),
        Some(Event::Client("iPhone di Test".into()))
    );
    assert_eq!(
        parse_event("@hc volume -12.500000"),
        Some(Event::Volume(-12.5))
    );
    assert_eq!(
        parse_event("@hc dacp 1A2B3C4D5E6F7788 123456789"),
        Some(Event::Dacp {
            id: "1A2B3C4D5E6F7788".into(),
            active_remote: "123456789".into()
        })
    );
    assert_eq!(
        parse_event("@hc meta minm Via con me"),
        Some(Event::Title("Via con me".into()))
    );
    assert_eq!(
        parse_event("@hc meta asar Paolo Conte"),
        Some(Event::Artist("Paolo Conte".into()))
    );
    assert_eq!(
        parse_event("@hc meta asal Gli anni"),
        Some(Event::Album("Gli anni".into()))
    );
    assert_eq!(parse_event("@hc meta asgn Jazz"), None);
    assert_eq!(parse_event("@hc meta-end"), Some(Event::MetaEnd));
    assert_eq!(
        parse_event("@hc cover /var/lib/home-companion/airplay/cover.jpg"),
        Some(Event::Cover(Some(
            "/var/lib/home-companion/airplay/cover.jpg".into()
        )))
    );
    assert_eq!(parse_event("@hc cover"), Some(Event::Cover(None)));
    assert_eq!(parse_event("@hc stop"), Some(Event::Stop));
    assert_eq!(parse_event("@hc flush"), Some(Event::Flush));
    assert_eq!(parse_event("@hc mirror start"), Some(Event::Mirror(true)));
    assert_eq!(parse_event("@hc mirror stop"), Some(Event::Mirror(false)));
    assert_eq!(
        parse_event("@hc mirror-size 1112 1600 556 800"),
        Some(Event::MirrorAspect(1112.0 / 1600.0))
    );
    assert_eq!(
        parse_event("@hc mirror-size 0 0 556 800"),
        Some(Event::MirrorAspect(556.0 / 800.0))
    );
    assert_eq!(parse_event("@hc mirror-size"), None);
    assert_eq!(parse_event("@hc end\r"), Some(Event::End));
    assert_eq!(parse_event("@hc volume loud"), None);
    assert_eq!(parse_event("connection request from iPhone"), None);
    assert_eq!(parse_event("Title: @hc end"), None);
}

/// The radio replaces AirPlay (drop_session) while UxPlay's last lines are still in the
/// pipe: they announce nothing, so the radio is not stopped by them (m7 of the review).
#[test]
fn lines_after_the_session_was_dropped_are_not_news() {
    let a = audio::Audio::start(
        &audio::AudioConfig {
            backend: audio::Backend::Null,
            realtime: false,
            ..Default::default()
        },
        Box::new(|_| {}),
    )
    .unwrap();
    let got = Arc::new(Mutex::new(Vec::new()));
    let g = got.clone();
    let m = Music::build(
        &AirplayCfg::default(),
        "Example",
        std::env::temp_dir(),
        a.player(),
        move |e| g.lock().unwrap().push(e),
    );
    m.on_line("@hc client iPhone");
    m.0.state.lock().unwrap().now.playing = true;
    m.on_line("@hc meta minm Azzurro");
    m.on_line("@hc meta-end");
    let playing_news = |g: &[MusicEvent]| {
        g.iter()
            .filter(|e| matches!(e, MusicEvent::Now(n) if n.playing))
            .count()
    };
    assert_eq!(playing_news(&got.lock().unwrap()), 1);
    m.drop_session();
    m.on_line("@hc meta minm Another");
    m.on_line("@hc meta-end");
    assert_eq!(
        playing_news(&got.lock().unwrap()),
        1,
        "nothing after the drop"
    );
}

#[test]
fn a_track_with_its_sender() {
    let mut now = NowPlaying::default();
    let evs: Vec<MusicEvent> = [
        "@hc client iPhone",
        "@hc meta minm Azzurro",
        "@hc meta asar Paolo Conte",
        "@hc meta asal Gli anni",
        "@hc meta-end",
    ]
    .iter()
    .filter_map(|l| parse_event(l))
    .filter_map(|e| apply(&mut now, &e))
    .collect();
    assert_eq!(evs.len(), 2);
    let MusicEvent::Now(n) = &evs[1] else {
        panic!()
    };
    assert_eq!(
        (n.title.as_str(), n.artist.as_str(), n.album.as_str()),
        ("Azzurro", "Paolo Conte", "Gli anni")
    );
    assert_eq!(n.source, "iPhone");
}

#[test]
fn the_senders_slider_is_a_percentage() {
    assert_eq!(volume_percent(-30.0), 0);
    assert_eq!(volume_percent(-15.0), 50);
    assert_eq!(volume_percent(0.0), 100);
    assert_eq!(volume_percent(-144.0), 0);
    let mut now = NowPlaying::default();
    assert_eq!(
        apply(&mut now, &Event::Volume(-7.5)),
        Some(MusicEvent::Volume(75))
    );
}

#[test]
fn a_cover_just_before_the_title_stays_an_old_one_goes() {
    let mut now = NowPlaying::default();
    apply(&mut now, &Event::Title("First".into()));
    apply(&mut now, &Event::Cover(Some("/x/cover.jpg".into())));
    apply(&mut now, &Event::Title("Second".into()));
    assert!(
        now.cover.is_some(),
        "the cover sent just before the new title"
    );
    now.cover_at = Some(Instant::now() - Duration::from_secs(10));
    apply(&mut now, &Event::Title("Third".into()));
    assert!(now.cover.is_none(), "an old cover is not the new track's");
}

#[test]
fn problems_reach_the_log() {
    assert!(is_problem(
        "0:00:01.2 1 0x1 ERROR   v4l2 gstv4l2object.c: error"
    ));
    assert!(is_problem(
        "*** ERROR: Failed to initialize GStreamer video renderer 1"
    ));
    assert!(!is_problem("Accepted IPv4 client on socket 22"));
}

#[test]
fn command_line() {
    let a = uxplay_args(
        "Alfred",
        6010,
        Path::new("/var/lib/home-companion/airplay"),
        true,
    );
    let pos = |s: &str| a.iter().position(|x| x == s).unwrap();
    assert_eq!(a[pos("-n") + 1], "Alfred");
    assert_eq!(a[pos("-p") + 1], "6010");
    assert_eq!(
        a[pos("-vs") + 1],
        "unixfdsink socket-path=/var/lib/home-companion/airplay/video.sock"
    );
    assert!(a[pos("-vd") + 1].starts_with("v4l2h264dec capture-io-mode=dmabuf"));
    assert_eq!(a[pos("-as") + 1], AUDIO_SINK);
    assert_eq!(a[pos("-hc") + 1], "/var/lib/home-companion/airplay");
    assert_eq!(
        a[pos("-key") + 1],
        "/var/lib/home-companion/airplay/uxplay.pem"
    );
    assert!(a.contains(&"-nh".to_string()) && a.contains(&"-nohold".to_string()));
    assert!(
        a.contains(&"-async".to_string()),
        "packets played at their own time"
    );
    let reset = a.iter().position(|x| x == "-reset").unwrap();
    assert_eq!(a[reset + 1], "120", "a sender that dozes off is waited for");
}

/// Music only: no decoder, no video element, no socket; everything else as with the video.
#[test]
fn command_line_without_the_video() {
    let dir = Path::new("/var/lib/home-companion/airplay");
    let with = uxplay_args("Alfred", 6010, dir, true);
    let without = uxplay_args("Alfred", 6010, dir, false);
    let vs = without.iter().position(|x| x == "-vs").unwrap();
    assert_eq!(without[vs + 1], "0");
    let video = ["-s", "-fps", "-srgb", "-vp", "-vd", "-vc", "-vs"];
    assert!(
        without
            .iter()
            .all(|x| x == "-vs" || !video.contains(&x.as_str()))
    );
    for word in ["h264", "v4l2", "unixfdsink", "DMABuf"] {
        assert!(!without.iter().any(|x| x.contains(word)), "{word}");
    }
    // each of the video's options has one value
    let mut rest = Vec::new();
    let mut i = 0;
    while i < with.len() {
        if video.contains(&with[i].as_str()) {
            i += 2;
        } else {
            rest.push(with[i].clone());
            i += 1;
        }
    }
    let mut other = without.clone();
    other.drain(vs..vs + 2);
    assert_eq!(rest, other);
}

#[test]
fn the_video_is_on_unless_switched_off() {
    let c: AirplayCfg = toml::from_str("enabled = true").unwrap();
    assert!(c.enabled && c.video);
    let c: AirplayCfg = toml::from_str("enabled = true\nvideo = false").unwrap();
    assert!(c.enabled && !c.video);
}

/// A Mac takes over from an iPhone: UxPlay says no `end`, and the Mac's own sound has no title.
/// Nothing of the iPhone's stays; the remote is the Mac's, or none.
#[test]
fn another_sender_takes_over() {
    let a = audio::Audio::start(
        &audio::AudioConfig {
            backend: audio::Backend::Null,
            realtime: false,
            ..Default::default()
        },
        Box::new(|_| {}),
    )
    .unwrap();
    for remote in [true, false] {
        let got = Arc::new(Mutex::new(Vec::new()));
        let g = got.clone();
        let m = Music::build(
            &AirplayCfg::default(),
            "Example",
            std::env::temp_dir(),
            a.player(),
            move |e| g.lock().unwrap().push(e),
        );
        for l in [
            "@hc dacp 1A2B 1",
            "@hc client iPhone",
            "@hc cover /x/cover.jpg",
            "@hc meta minm Azzurro",
            "@hc meta asar Someone",
            "@hc meta asal An album",
            "@hc meta-end",
        ] {
            m.on_line(l);
        }
        m.on_pcm(&[0; 4096]);
        assert_eq!(m.0.state.lock().unwrap().dacp.as_ref().unwrap().id, "1A2B");
        if remote {
            m.on_line("@hc dacp 3C4D 2");
        }
        m.on_line("@hc client Mac");
        let now = |playing| NowPlaying {
            source: "Mac".into(),
            playing,
            ..Default::default()
        };
        let last = || got.lock().unwrap().last().cloned();
        assert_eq!(last(), Some(MusicEvent::Now(now(false))));
        {
            let st = m.0.state.lock().unwrap();
            assert_eq!(
                st.dacp.as_ref().map(|d| d.id.as_str()),
                remote.then_some("3C4D")
            );
            assert!(st.stream.is_none(), "the iPhone's queued sound is gone");
        }
        m.on_pcm(&[0; 4096]);
        let news = got.lock().unwrap();
        assert!(news.contains(&MusicEvent::Now(now(true))), "{news:?}");
    }
}

/// Music only: the mirroring page never opens, whatever UxPlay says; the music is as ever.
#[test]
fn without_the_video_a_mirrored_screen_is_not_shown() {
    let a = audio::Audio::start(
        &audio::AudioConfig {
            backend: audio::Backend::Null,
            realtime: false,
            ..Default::default()
        },
        Box::new(|_| {}),
    )
    .unwrap();
    for video in [true, false] {
        let got = Arc::new(Mutex::new(Vec::new()));
        let g = got.clone();
        let m = Music::build(
            &AirplayCfg {
                video,
                ..Default::default()
            },
            "Example",
            std::env::temp_dir(),
            a.player(),
            move |e| g.lock().unwrap().push(e),
        );
        assert_eq!(m.audio_only(), !video);
        for l in [
            "@hc client iPhone",
            "@hc mirror-size 1112 1600 556 800",
            "@hc mirror start",
            "@hc meta minm Azzurro",
            "@hc cover /x/cover.jpg",
            "@hc volume -15.0",
            "@hc mirror stop",
            "@hc end",
        ] {
            m.on_line(l);
        }
        let got = got.lock().unwrap();
        let mirrored = got
            .iter()
            .filter(|e| matches!(e, MusicEvent::Mirror(_) | MusicEvent::MirrorAspect(_)))
            .count();
        assert_eq!(mirrored, if video { 3 } else { 0 });
        assert!(got.contains(&MusicEvent::Volume(50)));
        assert!(
            got.iter().any(
                |e| matches!(e, MusicEvent::Now(n) if n.title == "Azzurro" && n.cover.is_some())
            )
        );
        assert_eq!(got.last(), Some(&MusicEvent::Gone));
    }
}

#[test]
fn avahi_answer() {
    let j = r#"{"type":"iissssisqaayu","data":[4,0,"iTunes_Ctrl_0D5FBE6CF5C2BE3C","_dacp._tcp","local","phone.example",0,"192.0.2.7",49813,[],5]}"#;
    assert_eq!(parse_resolved(j), Some("192.0.2.7:49813".parse().unwrap()));
    assert_eq!(
        dacp_service("D5FBE6CF5C2BE3C"),
        "iTunes_Ctrl_0D5FBE6CF5C2BE3C"
    );
    assert_eq!(
        dacp_service("1A2B3C4D5E6F7788"),
        "iTunes_Ctrl_1A2B3C4D5E6F7788"
    );
    assert_eq!(parse_resolved("{}"), None);
}

#[test]
fn dacp_http() {
    let r = dacp_request("192.0.2.7:3689".parse().unwrap(), "nextitem", "42");
    assert!(r.starts_with("GET /ctrl-int/1/nextitem HTTP/1.1\r\n"));
    assert!(r.contains("\r\nActive-Remote: 42\r\n") && r.ends_with("\r\n\r\n"));
    assert_eq!(http_status(b"HTTP/1.1 204 No Content\r\n"), Some(204));
    assert_eq!(
        http_status(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0"),
        Some(400)
    );
    assert_eq!(http_status(b"garbage"), None);
    assert_eq!(Remote::VolumeDown.command(), "volumedown");
}
