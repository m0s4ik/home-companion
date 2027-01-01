// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;

#[test]
fn curl_gets_only_http_and_the_url_last() {
    let a = stream_args("ua/1", "https://radio.example/live?token=x", 15, false);
    assert_eq!(a[0], "-q");
    let pos = |s: &str| a.iter().position(|x| x == s).unwrap();
    assert_eq!(a[pos("--proto") + 1], "=http,https");
    assert_eq!(a[pos("--proto-redir") + 1], "=http,https");
    assert_eq!(a[pos("--speed-time") + 1], "15");
    assert_eq!(a[pos("-H") + 1], "Icy-MetaData: 1");
    assert_eq!(a[pos("-D") + 1], "-");
    assert_eq!(a[a.len() - 2], "--url");
    assert_eq!(a.last().unwrap(), "https://radio.example/live?token=x");
    assert!(a.contains(&"-L".to_string()));
    // Brackets and braces are part of the address, not curl's globs.
    assert!(a.contains(&"-g".to_string()));
    let b = stream_args("ua/1", "http://radio.example/[1-9]/{a,b}", 15, false);
    assert_eq!(b.last().unwrap(), "http://radio.example/[1-9]/{a,b}");
    assert!(
        b[..b.len() - 1]
            .iter()
            .all(|x| !x.contains('[') && !x.contains('{'))
    );
    // A built-in source of news: nothing but https, the redirects too.
    let c = stream_args("ua/1", "https://news.example/", 15, true);
    assert_eq!(c.iter().filter(|x| *x == "=https").count(), 2);
    assert!(!c.iter().any(|x| x == "=http,https"));
}

#[test]
fn what_a_response_is() {
    use playlist::Kind;
    assert_eq!(
        body_kind("http://radio.example/x", "audio/mpeg"),
        Body::Audio
    );
    assert_eq!(
        body_kind("http://radio.example/x.m3u", "audio/mpeg"),
        Body::Audio,
        "the content type wins over the extension"
    );
    assert_eq!(
        body_kind("http://radio.example/x.m3u", ""),
        Body::Playlist(Kind::M3u)
    );
    assert_eq!(
        body_kind("http://radio.example/x", "audio/x-mpegurl"),
        Body::Playlist(Kind::M3u)
    );
    assert_eq!(
        body_kind("http://radio.example/x.pls", "text/plain"),
        Body::Playlist(Kind::Pls)
    );
    assert_eq!(
        body_kind("http://radio.example/x", "text/html"),
        Body::NotAudio
    );
    assert_eq!(body_kind("http://radio.example/x", ""), Body::Audio);
    assert_eq!(hint_of("audio/aacp"), Some("aac"));
    assert_eq!(hint_of("application/ogg"), Some("ogg"));
    assert_eq!(hint_of("text/html"), None);
    assert!(he_aac(true, 22_050) && he_aac(true, 24_000));
    assert!(!he_aac(true, 44_100) && !he_aac(false, 22_050));
}

// ---- sessions with a fake curl --------------------------------------------------------

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/radio")
        .join(name)
}

/// A fake curl in a directory of its own (`body` is the script after the shebang); its
/// pid goes to `pid` in that directory.
fn fake_curl(tag: &str, body: &str) -> (std::path::PathBuf, String) {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("hc-radio-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let prog = dir.join("curl");
    std::fs::write(
        &prog,
        format!("#!/bin/sh\necho $$ >> '{}/pids'\n{body}\n", dir.display()),
    )
    .unwrap();
    std::fs::set_permissions(&prog, std::fs::Permissions::from_mode(0o755)).unwrap();
    let p = prog.to_str().unwrap().to_string();
    (dir, p)
}

fn alive(pid: &str) -> bool {
    // A zombie still has a /proc entry; its state says so.
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .map(|s| !s.split_whitespace().nth(2).is_some_and(|st| st == "Z"))
        .unwrap_or(false)
}

fn quick(program: &str) -> Opts {
    Opts {
        program: program.into(),
        user_agent: "test".into(),
        max_queued: Duration::from_millis(300),
        waits: [Duration::from_millis(50); 3],
        stall_s: 15,
        played_resets: Duration::from_secs(60),
        connect_deadline: Duration::from_secs(5),
        once: false,
        secure: false,
    }
}

fn player() -> (audio::Audio, audio::Player) {
    // The null backend: silence, paced in real time like a sound card.
    let cfg = audio::AudioConfig {
        backend: audio::Backend::Null,
        realtime: false,
        ..Default::default()
    };
    let a = audio::Audio::start(&cfg, Box::new(|_| {})).unwrap();
    let p = a.player();
    (a, p)
}

fn collect() -> (
    Arc<Mutex<Vec<Report>>>,
    impl Fn(Report) + Send + Sync + 'static,
) {
    let got = Arc::new(Mutex::new(Vec::new()));
    let g = got.clone();
    (got, move |r| lock(&g).push(r))
}

fn wait_for(got: &Mutex<Vec<Report>>, what: impl Fn(&[Report]) -> bool) -> bool {
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(10) {
        if what(&lock(got)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

/// A chained Ogg stream with ICY metadata after every 1000 bytes, then a server that keeps
/// the connection open: titles, Playing; stop kills curl and joins at once.
#[test]
fn a_station_plays_and_stops_leaving_nothing_behind() {
    let ogg = fixture("tone.ogg");
    let ogg2 = fixture("tone2.ogg");
    let (dir, prog) = fake_curl(
        "play",
        &format!(
            "printf 'HTTP/1.1 302 Found\\r\\nLocation: x\\r\\n\\r\\nHTTP/1.1 200 OK\\r\\nContent-Type: application/ogg\\r\\nicy-name: Example FM\\r\\n\\r\\n'\ncat '{}' '{}'\nexec sleep 30",
            ogg.display(),
            ogg2.display()
        ),
    );
    let (_audio, p) = player();
    let (got, report) = collect();
    let s = Session::start(
        "https://radio.example/live".into(),
        p,
        quick(&prog),
        1.0,
        report,
    );
    assert!(
        wait_for(&got, |r| r.contains(&Report::State(PlayState::Playing))),
        "{:?}",
        lock(&got)
    );
    assert!(lock(&got).contains(&Report::Name("Example FM".into())));
    let pid = std::fs::read_to_string(dir.join("pids")).unwrap();
    let pid = pid.trim().to_string();
    assert!(alive(&pid));
    let t0 = Instant::now();
    s.stop();
    assert!(t0.elapsed() < Duration::from_secs(2), "stop is quick");
    assert!(!alive(&pid), "curl is gone");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn icy_titles_reach_the_owner() {
    // 4537 bytes of Ogg, a metadata block after every 1024.
    let ogg = std::fs::read(fixture("tone.ogg")).unwrap();
    let mut body = Vec::new();
    for (i, c) in ogg.chunks(1024).enumerate() {
        body.extend_from_slice(c);
        if c.len() == 1024 {
            let meta = if i == 1 {
                b"StreamTitle='Band - Song';".to_vec()
            } else {
                Vec::new()
            };
            let mut m = meta.clone();
            m.resize(meta.len().div_ceil(16) * 16, 0);
            body.push((m.len() / 16) as u8);
            body.extend_from_slice(&m);
        }
    }
    let dir0 = std::env::temp_dir().join(format!("hc-radio-icybody-{}", std::process::id()));
    std::fs::create_dir_all(&dir0).unwrap();
    let file = dir0.join("body");
    std::fs::write(&file, &body).unwrap();
    let (dir, prog) = fake_curl(
        "icy",
        &format!(
            "printf 'ICY 200 OK\\r\\nicy-metaint: 1024\\r\\ncontent-type: audio/ogg\\r\\n\\r\\n'\ncat '{}'\nexec sleep 30",
            file.display()
        ),
    );
    let (_audio, p) = player();
    let (got, report) = collect();
    let s = Session::start("http://radio.example/".into(), p, quick(&prog), 1.0, report);
    assert!(
        wait_for(&got, |r| r.contains(&Report::Title("Band - Song".into()))),
        "{:?}",
        lock(&got)
    );
    assert!(wait_for(&got, |r| r.contains(&Report::State(PlayState::Playing))));
    s.stop();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dir0);
}

fn shared() -> Arc<Shared> {
    Arc::new(Shared {
        stop: AtomicBool::new(false),
        timed_out: AtomicBool::new(false),
        child: Mutex::new(None),
        stream: Mutex::new(None),
        gain: AtomicU32::new(1.0f32.to_bits()),
        sounds: AtomicU32::new(0),
        began: AtomicBool::new(false),
    })
}

/// `blocks` blocks of `metaint` audio bytes, each followed by a title that changes every
/// time; read through a Source: the audio comes out whole, the titles counted.
fn flood(metaint: usize, blocks: usize) -> (usize, Vec<Report>) {
    let mut body = Vec::new();
    let mut audio_len = 0;
    for i in 0..blocks {
        body.extend(std::iter::repeat_n(b'a', metaint));
        audio_len += metaint;
        let t = format!("StreamTitle='T{}';", i % 2);
        let mut m = t.into_bytes();
        m.resize(m.len().div_ceil(16) * 16, 0);
        body.push((m.len() / 16) as u8);
        body.extend_from_slice(&m);
    }
    let (got, report) = collect();
    let mut src = Source::new(
        Box::new(std::io::Cursor::new(body)),
        None,
        Vec::new(),
        Some(metaint),
        shared(),
        Instant::now() + Duration::from_secs(60),
        Arc::new(report),
    );
    let mut out = Vec::new();
    src.read_to_end(&mut out).unwrap();
    assert_eq!(out.len(), audio_len);
    assert!(out.iter().all(|b| *b == b'a'));
    let r = lock(&got).clone();
    (blocks, r)
}

/// A station that sends a metadata block every byte, or a new title in every block: the
/// owner hears of a title at most once a second (M1 of the review).
#[test]
fn a_flood_of_titles_is_not_passed_on() {
    let (_, r) = flood(1, 20_000);
    assert!(
        r.is_empty(),
        "a metaint of 1 is not a station's: {} titles",
        r.len()
    );
    let (_, r) = flood(2048, 2_000);
    assert!(
        (1..=2).contains(&r.len()),
        "one title a second at most: {r:?}"
    );
    assert_eq!(r[0], Report::Title("T0".into()));
}

/// A file with its length (a podcast's MP3 added by hand) ends: one curl, then Ended, not
/// played again from its start.
#[test]
fn a_file_ends_and_is_not_played_again() {
    let ogg = fixture("tone.ogg");
    let len = std::fs::metadata(&ogg).unwrap().len();
    let (dir, prog) = fake_curl(
        "file",
        &format!(
            "printf 'HTTP/1.1 200 OK\\r\\nContent-Type: audio/ogg\\r\\nContent-Length: {len}\\r\\n\\r\\n'\ncat '{}'",
            ogg.display()
        ),
    );
    let (_audio, p) = player();
    let (got, report) = collect();
    let s = Session::start(
        "http://radio.example/x.ogg".into(),
        p,
        quick(&prog),
        1.0,
        report,
    );
    assert!(
        wait_for(&got, |r| r.contains(&Report::Ended)),
        "{:?}",
        lock(&got)
    );
    assert!(lock(&got).contains(&Report::State(PlayState::Playing)));
    std::thread::sleep(Duration::from_millis(200));
    let pids = std::fs::read_to_string(dir.join("pids")).unwrap();
    assert_eq!(pids.lines().count(), 1, "played once");
    s.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Heads that never end, or audio heads with no audio after them: each attempt gives up
/// at its deadline, then the station fails (it never stays "connecting").
#[test]
fn an_attempt_that_never_plays_gives_up() {
    for (tag, script) in [
        (
            "trickle",
            "printf 'HTTP/1.1 200 OK\\r\\nX: '\nexec sleep 30",
        ),
        (
            "mute",
            "printf 'HTTP/1.1 200 OK\\r\\nContent-Type: audio/mpeg\\r\\n\\r\\n'\nexec sleep 30",
        ),
    ] {
        let (dir, prog) = fake_curl(tag, script);
        let (_audio, p) = player();
        let (got, report) = collect();
        let opts = Opts {
            connect_deadline: Duration::from_millis(300),
            ..quick(&prog)
        };
        let t0 = Instant::now();
        let s = Session::start("http://radio.example/".into(), p, opts, 1.0, report);
        assert!(
            wait_for(&got, |r| r.iter().any(|x| matches!(
                x,
                Report::State(PlayState::Failed(Failure::Network(_)))
            ))),
            "{tag}: {:?}",
            lock(&got)
        );
        assert!(t0.elapsed() < Duration::from_secs(5), "{tag}");
        s.stop();
        let pids = std::fs::read_to_string(dir.join("pids")).unwrap();
        assert_eq!(pids.lines().count(), 4, "{tag}");
        for pid in pids.lines() {
            assert!(!alive(pid.trim()), "{tag}: {pid}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A server that ends at once, every time: three attempts with their waits, then Failed.
#[test]
fn three_attempts_then_failed() {
    let (dir, prog) = fake_curl("lost", "exit 7");
    let (_audio, p) = player();
    let (got, report) = collect();
    let s = Session::start("http://radio.example/".into(), p, quick(&prog), 1.0, report);
    assert!(wait_for(&got, |r| r.iter().any(|x| matches!(
        x,
        Report::State(PlayState::Failed(Failure::Network(_)))
    ))));
    let pids = std::fs::read_to_string(dir.join("pids")).unwrap();
    assert_eq!(pids.lines().count(), 4, "the first try and three more");
    let states: Vec<_> = lock(&got).clone();
    assert!(states.contains(&Report::State(PlayState::Connecting { attempt: 3 })));
    s.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn not_audio_and_not_found_are_not_retried() {
    for (tag, head, want) in [
        (
            "html",
            "HTTP/1.1 200 OK\\r\\nContent-Type: text/html\\r\\n\\r\\n<html>",
            Failure::NotAudio,
        ),
        (
            "404",
            "HTTP/1.1 404 Not Found\\r\\n\\r\\n",
            Failure::Http(404),
        ),
        (
            "hls",
            "HTTP/1.1 200 OK\\r\\nContent-Type: application/vnd.apple.mpegurl\\r\\n\\r\\n#EXTM3U",
            Failure::Unsupported("HLS".into()),
        ),
    ] {
        let (dir, prog) = fake_curl(tag, &format!("printf '{head}'"));
        let (_audio, p) = player();
        let (got, report) = collect();
        let s = Session::start("http://radio.example/".into(), p, quick(&prog), 1.0, report);
        let w = want.clone();
        assert!(
            wait_for(&got, |r| r
                .contains(&Report::State(PlayState::Failed(w.clone())))),
            "{tag}: {:?}",
            lock(&got)
        );
        s.stop();
        let pids = std::fs::read_to_string(dir.join("pids")).unwrap();
        assert_eq!(pids.lines().count(), 1, "{tag}: no retry");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A playlist answer: its first entry is opened (the same fake answers it with audio).
#[test]
fn a_playlist_is_followed() {
    let ogg = fixture("tone.ogg");
    let (dir, prog) = fake_curl(
        "pls",
        &format!(
            "for a in \"$@\"; do last=\"$a\"; done\ncase \"$last\" in\n*.pls) printf 'HTTP/1.1 200 OK\\r\\nContent-Type: audio/x-scpls\\r\\n\\r\\n[playlist]\\nFile1=http://radio.example/stream\\n';;\n*) printf 'HTTP/1.1 200 OK\\r\\nContent-Type: audio/ogg\\r\\n\\r\\n'; cat '{}'; exec sleep 30;;\nesac",
            ogg.display()
        ),
    );
    let (_audio, p) = player();
    let (got, report) = collect();
    let s = Session::start(
        "http://radio.example/list.pls".into(),
        p,
        quick(&prog),
        1.0,
        report,
    );
    assert!(
        wait_for(&got, |r| r.contains(&Report::State(PlayState::Playing))),
        "{:?}",
        lock(&got)
    );
    s.stop();
    let pids = std::fs::read_to_string(dir.join("pids")).unwrap();
    for pid in pids.lines() {
        assert!(!alive(pid.trim()), "{pid}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A station faster than real time: the mixer never holds more than the cap.
#[test]
fn the_mixer_queue_is_capped() {
    let ogg = fixture("tone.ogg");
    // Twenty seconds of tone at once.
    let mut cat = String::new();
    for _ in 0..20 {
        cat.push_str(&format!(" '{}'", ogg.display()));
    }
    let (dir, prog) = fake_curl(
        "burst",
        &format!(
            "printf 'HTTP/1.1 200 OK\\r\\nContent-Type: audio/ogg\\r\\n\\r\\n'\ncat{cat}\nexec sleep 30"
        ),
    );
    let (_audio, p) = player();
    let (got, report) = collect();
    let opts = quick(&prog);
    let cap = opts.max_queued;
    let s = Session::start("http://radio.example/".into(), p, opts, 1.0, report);
    assert!(wait_for(&got, |r| r.contains(&Report::State(PlayState::Playing))));
    for _ in 0..20 {
        if let Some(st) = lock(&s.shared.stream).as_ref() {
            // One decoded packet may go over the cap.
            assert!(
                st.queued() <= cap + Duration::from_millis(200),
                "{:?}",
                st.queued()
            );
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    s.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- a bulletin taken ahead of its sound ------------------------------------------------

/// Gives `left` bytes, counts what was taken and says when it is dropped.
struct Counted {
    left: usize,
    given: usize,
    taken: Arc<std::sync::atomic::AtomicUsize>,
    gone: Arc<AtomicBool>,
}

impl Read for Counted {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let n = out.len().min(self.left);
        for (i, b) in out[..n].iter_mut().enumerate() {
            *b = ((self.given + i) % 251) as u8;
        }
        self.given += n;
        self.left -= n;
        self.taken.store(self.given, Ordering::Relaxed);
        Ok(n)
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.gone.store(true, Ordering::Relaxed);
    }
}

fn soon(what: impl Fn() -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(5);
    while !what() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    what()
}

#[test]
fn a_bulletin_is_taken_whole_before_it_is_heard() {
    const MAX: usize = 256 * 1024;
    let taken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let gone = Arc::new(AtomicBool::new(false));
    let pipe = |left| {
        gone.store(false, Ordering::Relaxed);
        Box::new(Counted {
            left,
            given: 0,
            taken: taken.clone(),
            gone: gone.clone(),
        })
    };
    // Shorter than the most that waits: the server is done with at once, nothing read yet.
    let mut a = Ahead::new(pipe(MAX / 2), MAX).unwrap();
    assert!(soon(|| gone.load(Ordering::Relaxed)));
    let mut all = Vec::new();
    a.read_to_end(&mut all).unwrap();
    assert_eq!(all.len(), MAX / 2);
    assert!(all.iter().enumerate().all(|(i, b)| *b == (i % 251) as u8));
    // Longer: it waits for room, and nothing is lost.
    let mut a = Ahead::new(pipe(4 * MAX), MAX).unwrap();
    assert!(soon(|| taken.load(Ordering::Relaxed) >= MAX));
    std::thread::sleep(Duration::from_millis(50));
    assert!(taken.load(Ordering::Relaxed) <= MAX + 16 * 1024);
    all.clear();
    a.read_to_end(&mut all).unwrap();
    assert_eq!(all.len(), 4 * MAX);
    assert!(all.iter().enumerate().all(|(i, b)| *b == (i % 251) as u8));
    // In small pieces: as few blocks as whole ones would be, twice as many at most.
    struct Small(Box<Counted>);
    impl Read for Small {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            let n = out.len().min(500);
            self.0.read(&mut out[..n])
        }
    }
    let mut a = Ahead::new(Box::new(Small(pipe(MAX / 2))), MAX).unwrap();
    assert!(soon(|| gone.load(Ordering::Relaxed)));
    assert!(lock(&a.shared.0).blocks.len() <= 2 * (MAX / 2) / AHEAD_BLOCK);
    all.clear();
    a.read_to_end(&mut all).unwrap();
    assert_eq!(all.len(), MAX / 2);
    assert!(all.iter().enumerate().all(|(i, b)| *b == (i % 251) as u8));
    // Left in the middle: the thread goes too.
    let a = Ahead::new(pipe(usize::MAX / 2), MAX).unwrap();
    assert!(soon(|| taken.load(Ordering::Relaxed) >= MAX));
    assert!(!gone.load(Ordering::Relaxed));
    drop(a);
    assert!(soon(|| gone.load(Ordering::Relaxed)));
}
