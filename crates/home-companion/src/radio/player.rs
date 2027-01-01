// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! One station playing: a `curl` child (http and https only, redirects too) writes the response
//! heads and then the stream on its stdout; the ICY metadata is taken out (crate::radio::icy),
//! symphonia decodes the rest on this session's thread, and the PCM goes into a mixer stream with
//! its own gain (ducked like AirPlay's). A playlist (`.m3u`, `.pls`) is read and its first entry
//! opened instead.
//!
//! No unbounded buffer: the mixer holds at most [`Opts::max_queued`] of this stream; while it is
//! full the thread waits, the pipe fills, curl stops reading and TCP slows the server down (a
//! station's first burst included). A stalled stream (less than one byte a second for
//! `stall_s`) ends curl (`--speed-limit`); the stream ending or failing is retried three times
//! with growing waits, then the session reports [`Failure`]. An attempt that has not played
//! within [`Opts::connect_deadline`] (heads or a playlist that trickle, a probe that never ends)
//! is lost like a dropped connection. A file (a `content-length`) that ends cleanly is over:
//! [`Report::Ended`], never played again from its start. Stopping kills curl, which ends every
//! read at once: the thread is joined before `stop` returns.

use super::icy::{self, HeadScan, IcyDemux, TitleGate};
use super::playlist;
use super::{Failure, PlayState};
use std::io::Read;
use std::os::fd::{AsRawFd, RawFd};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::codecs::audio::well_known::CODEC_ID_AAC;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSourceStream, ReadOnlySource};
use symphonia::core::meta::{MetadataOptions, MetadataRevision, StandardTag};

/// How a session runs (the defaults are the device's; the tests shorten them).
#[derive(Debug, Clone)]
pub struct Opts {
    /// The program run (`curl` in PATH; a fake one in the tests).
    pub program: String,
    pub user_agent: String,
    /// The most audio queued in the mixer.
    pub max_queued: Duration,
    /// Waits before the reconnections, one per attempt.
    pub waits: [Duration; 3],
    /// Seconds below one byte a second before curl gives up (a stalled stream).
    pub stall_s: u32,
    /// After this long playing, a lost stream gets its three attempts again.
    pub played_resets: Duration,
    /// An attempt that does not play within this long (heads, playlists, probe) is lost.
    pub connect_deadline: Duration,
    /// It plays once (a news bulletin): any end after its sound began is its end, and only
    /// what never sounded is tried again.
    pub once: bool,
    /// Only https, redirects included, and never an address of the home network
    /// ([`playlist::outside`]).
    pub secure: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            program: "curl".into(),
            user_agent: crate::feeds::http::user_agent(),
            max_queued: Duration::from_millis(1500),
            waits: [
                Duration::from_secs(2),
                Duration::from_secs(5),
                Duration::from_secs(10),
            ],
            stall_s: 15,
            played_resets: Duration::from_secs(60),
            connect_deadline: Duration::from_secs(30),
            once: false,
            secure: false,
        }
    }
}

/// What a session tells its owner.
#[derive(Debug, Clone, PartialEq)]
pub enum Report {
    State(PlayState),
    /// The station's StreamTitle (or an Ogg stream's title/artist), cleaned; "" = none.
    Title(String),
    /// The station's own name (`icy-name`), for a station played from a bare address.
    Name(String),
    /// A file of known length played to its end: the session is over (the radio goes off).
    Ended,
}

/// curl's arguments for a stream: fixed options, the URL last after `--url` and only there.
/// `secure`: https alone, the redirects too.
pub fn stream_args(ua: &str, url: &str, stall_s: u32, secure: bool) -> Vec<String> {
    let protocols = if secure { "=https" } else { "=http,https" };
    let mut a: Vec<String> = [
        "-q",
        "-sS",
        "-N",
        // The address is literal: `[` `]` `{` `}` are not curl's ranges and lists.
        "-g",
        "-L",
        "--max-redirs",
        "5",
        "--proto",
        protocols,
        "--proto-redir",
        protocols,
        "--connect-timeout",
        "10",
        "--speed-limit",
        "1",
        "--speed-time",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    a.push(stall_s.max(1).to_string());
    for s in ["-H", "Icy-MetaData: 1", "-D", "-", "-A"] {
        a.push(s.into());
    }
    a.push(ua.into());
    a.push("--url".into());
    a.push(url.into());
    a
}

/// symphonia's hint from the content type.
pub fn hint_of(content_type: &str) -> Option<&'static str> {
    Some(match content_type {
        "audio/mpeg" | "audio/mp3" | "audio/mpeg3" | "audio/x-mpeg" => "mp3",
        "audio/aac" | "audio/aacp" | "audio/x-aac" => "aac",
        "audio/ogg" | "application/ogg" | "audio/vorbis" | "audio/x-ogg" => "ogg",
        "audio/flac" | "audio/x-flac" => "flac",
        _ => return None,
    })
}

/// What a response is, by its content type and address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Body {
    Audio,
    Playlist(playlist::Kind),
    NotAudio,
}

pub fn body_kind(url: &str, content_type: &str) -> Body {
    if let Some(k) = playlist::kind("", content_type) {
        return Body::Playlist(k);
    }
    if content_type.starts_with("audio/") || content_type == "application/ogg" {
        return Body::Audio;
    }
    if let Some(k) = playlist::kind(url, content_type) {
        return Body::Playlist(k);
    }
    match content_type {
        // Servers that say nothing useful: the decoder decides.
        "" | "application/octet-stream" | "text/plain" => Body::Audio,
        _ => Body::NotAudio,
    }
}

/// An AAC stream at 24 kHz or less is taken for HE-AAC's core (its SBR doubles the rate):
/// symphonia has no SBR, it would play muffled (measured: 6-10 kHz of bandwidth). A plain
/// AAC-LC station at 22.05 or 24 kHz is refused with it: stations signal HE-AAC implicitly (the
/// ADTS profile says LC, the rate is the core's, the SBR data sits in fill elements of the
/// frames), and symphonia 0.6 exposes neither the profile nor what its decoder finds there.
pub fn he_aac(codec_is_aac: bool, rate: u32) -> bool {
    codec_is_aac && rate <= 24_000
}

/// The title of an Ogg stream's comments ("ARTIST - TITLE", or the title alone).
fn ogg_title(rev: &MetadataRevision) -> Option<String> {
    let mut title = None;
    let mut artist = None;
    let tags = rev
        .media
        .tags
        .iter()
        .chain(rev.per_track.iter().flat_map(|t| t.metadata.tags.iter()));
    for t in tags {
        match &t.std {
            Some(StandardTag::TrackTitle(s)) => title = Some(icy::clean_text(s.as_bytes())),
            Some(StandardTag::Artist(s)) => artist = Some(icy::clean_text(s.as_bytes())),
            _ => {}
        }
    }
    let title = title?;
    Some(match artist {
        Some(a) if !a.is_empty() => format!("{a} - {title}"),
        _ => title,
    })
}

/// What a session and its owner share.
pub(crate) struct Shared {
    stop: AtomicBool,
    /// This attempt ran past its deadline (curl was killed for it).
    timed_out: AtomicBool,
    child: Mutex<Option<Child>>,
    stream: Mutex<Option<Arc<audio::Stream>>>,
    gain: AtomicU32,
    /// The packets that went to the speaker and were not silence.
    sounds: AtomicU32,
    /// Something went to the speaker, in this attempt or in one before.
    began: AtomicBool,
}

/// A packet whose loudest sample is under this is silence (-54 dB: no programme stays there).
const SILENCE: f32 = 0.002;

impl Shared {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn gain(&self) -> f32 {
        f32::from_bits(self.gain.load(Ordering::Relaxed))
    }

    /// Kills the child, if any, and waits for it.
    fn kill_child(&self) {
        if let Some(mut c) = lock(&self.child).take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// A station playing (or connecting, or retrying). Dropping it stops it.
pub struct Session {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Session {
    pub fn start(
        url: String,
        player: audio::Player,
        opts: Opts,
        gain: f32,
        report: impl Fn(Report) + Send + Sync + 'static,
    ) -> Session {
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            timed_out: AtomicBool::new(false),
            child: Mutex::new(None),
            stream: Mutex::new(None),
            gain: AtomicU32::new(gain.to_bits()),
            sounds: AtomicU32::new(0),
            began: AtomicBool::new(false),
        });
        let s = shared.clone();
        let report: Arc<dyn Fn(Report) + Send + Sync> = Arc::new(report);
        let thread = std::thread::Builder::new()
            .name("radio".into())
            .spawn(move || run(&s, &url, &player, &opts, &report))
            .map_err(|e| log::warn!(event = "radio_error"; "radio: thread: {e}"))
            .ok();
        Session { shared, thread }
    }

    /// The stream's own gain (ducked under the character's voice), at once.
    pub fn set_gain(&self, g: f32) {
        self.shared.gain.store(g.to_bits(), Ordering::Relaxed);
        if let Some(s) = lock(&self.shared.stream).as_ref() {
            s.set_gain(g);
        }
    }

    /// How many packets it played that were not silence: it grows while the station is heard.
    pub fn sounds(&self) -> u32 {
        self.shared.sounds.load(Ordering::Relaxed)
    }

    /// Silence now, without waiting for the thread as [`Session::stop`] and dropping it do.
    pub fn silence(&self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(s) = lock(&self.shared.stream).take() {
            s.abort();
        }
    }

    /// Silence now: curl killed, the queued audio dropped, the thread joined (every wait of
    /// the thread is a read curl's death ends, or a short sleep that checks the flag).
    pub fn stop(mut self) {
        self.halt();
    }

    fn halt(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(s) = lock(&self.shared.stream).take() {
            s.abort();
        }
        self.shared.kill_child();
        if let Some(t) = self.thread.take() {
            // Never from its own thread (the last handle dropped while it reports).
            if t.thread().id() != std::thread::current().id() {
                let _ = t.join();
            }
        }
        // The thread may have spawned a child between the kill and its own check.
        self.shared.kill_child();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.halt();
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// How one connection ended.
#[derive(Debug)]
enum End {
    Stopped,
    /// Worth another attempt (the network, the server's end, a 5xx): why, and how long it
    /// played.
    Lost(String, Duration),
    /// A file of known length played to its end.
    Finished,
    /// Not worth retrying.
    Fatal(Failure),
}

/// Sleeps `d` unless stopped; true if stopped.
fn wait_stoppable(shared: &Shared, d: Duration) -> bool {
    let until = Instant::now() + d;
    while Instant::now() < until {
        if shared.stopped() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(40).min(until - Instant::now()));
    }
    shared.stopped()
}

fn run(
    shared: &Arc<Shared>,
    url: &str,
    player: &audio::Player,
    opts: &Opts,
    report: &Arc<dyn Fn(Report) + Send + Sync>,
) {
    let mut attempt: u8 = 0;
    loop {
        report(Report::State(PlayState::Connecting { attempt }));
        shared.timed_out.store(false, Ordering::Relaxed);
        let until = Instant::now() + opts.connect_deadline;
        let end = connect(shared, url, player, opts, report, 0, until);
        shared.kill_child();
        if let Some(s) = lock(&shared.stream).take() {
            s.finish();
        }
        // What plays once is over when its sound is, however it ended: again, it would start
        // from its beginning.
        let end = match end {
            End::Lost(why, _) if opts.once && shared.began.load(Ordering::Relaxed) => {
                log::info!(event = "radio_cut", reason = why.as_str(); "radio: {} ended ({why})", playlist::for_log(url));
                End::Finished
            }
            End::Fatal(f) if opts.once && shared.began.load(Ordering::Relaxed) => {
                log::info!(event = "radio_cut", reason = format!("{f:?}").as_str(); "radio: {} ended: {f:?}", playlist::for_log(url));
                End::Finished
            }
            end => end,
        };
        match end {
            End::Stopped => return,
            End::Finished => {
                log::info!(event = "radio_ended", url = playlist::for_log(url).as_str(); "radio: {} played to its end", playlist::for_log(url));
                report(Report::Ended);
                return;
            }
            End::Fatal(f) => {
                log::info!(event = "radio_failed", reason = format!("{f:?}").as_str(); "radio: {} failed: {f:?}", playlist::for_log(url));
                report(Report::State(PlayState::Failed(f)));
                return;
            }
            End::Lost(why, played) => {
                if shared.stopped() {
                    return;
                }
                if played >= opts.played_resets {
                    attempt = 0;
                }
                if attempt as usize >= opts.waits.len() {
                    log::info!(event = "radio_failed", reason = why.as_str(); "radio: {} lost: {why}", playlist::for_log(url));
                    report(Report::State(PlayState::Failed(Failure::Network(why))));
                    return;
                }
                let wait = opts.waits[attempt as usize];
                attempt += 1;
                log::info!(event = "radio_retry", attempt = attempt, reason = why.as_str(); "radio: {} lost ({why}): again in {} s", playlist::for_log(url), wait.as_secs_f32());
                report(Report::State(PlayState::Connecting { attempt }));
                if wait_stoppable(shared, wait) {
                    return;
                }
            }
        }
    }
}

/// curl with `args`, its stdout ours; registered so `stop` can kill it.
fn spawn(shared: &Shared, opts: &Opts, url: &str) -> Result<ChildStdout, End> {
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
    let mut c = Command::new(&opts.program);
    c.args(stream_args(
        &opts.user_agent,
        url,
        opts.stall_s,
        opts.secure,
    ))
    .env_clear()
    .env("PATH", path)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            c.pre_exec(|| {
                // The child goes with us, even if we are killed.
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
    }
    let mut child = crate::feeds::http::spawn(&mut c)
        .map_err(|e| End::Fatal(Failure::Network(format!("curl: {e}"))))?;
    let out = child.stdout.take();
    *lock(&shared.child) = Some(child);
    if shared.stopped() {
        shared.kill_child();
        return Err(End::Stopped);
    }
    out.ok_or_else(|| End::Lost("no stdout".into(), Duration::ZERO))
}

/// curl's exit once its stdout ended: why the stream is over. The child is taken out of the
/// lock first: `stop` never waits behind this wait.
fn exit_reason(shared: &Shared) -> String {
    if shared.timed_out.load(Ordering::Relaxed) {
        return "no sound in time".into();
    }
    let child = lock(&shared.child).take();
    let code = child.and_then(|mut c| c.wait().ok()).and_then(|s| s.code());
    match code {
        Some(28) => "stalled".into(),
        Some(0) => "ended".into(),
        Some(c) => format!("curl {c}"),
        None => "killed".into(),
    }
}

/// A read that gives up at `until` (`TimedOut`); with no `fd` (a test's reader) only the time
/// before the read is checked.
fn read_by(
    r: &mut dyn Read,
    fd: Option<RawFd>,
    buf: &mut [u8],
    until: Instant,
) -> std::io::Result<usize> {
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        let Some(fd) = fd else { break };
        let mut p = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let ms = left.as_millis().clamp(1, 1000) as libc::c_int;
        let n = unsafe { libc::poll(&mut p, 1, ms) };
        if n > 0 {
            break;
        }
        if n < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            break;
        }
    }
    r.read(buf)
}

/// One connection: heads, then a playlist (once more, `depth` + 1) or the audio; all of it,
/// until the first sound, before `until`.
fn connect(
    shared: &Arc<Shared>,
    url: &str,
    player: &audio::Player,
    opts: &Opts,
    report: &Arc<dyn Fn(Report) + Send + Sync>,
    depth: u8,
    until: Instant,
) -> End {
    if !playlist::http_url(url) || (opts.secure && !playlist::outside(url)) {
        return End::Fatal(Failure::BadAddress);
    }
    let mut out = match spawn(shared, opts, url) {
        Ok(o) => o,
        Err(e) => return e,
    };
    let fd = Some(out.as_raw_fd());
    let mut buf = Vec::with_capacity(8192);
    let mut chunk = [0u8; 8192];
    let (head, at) = loop {
        if let HeadScan::Final(h, at) = icy::scan_heads(&buf) {
            break (h, at);
        }
        if icy::scan_heads(&buf) == HeadScan::Bad {
            return End::Fatal(Failure::NotAudio);
        }
        match read_by(&mut out, fd, &mut chunk, until) {
            Ok(0) | Err(_) if shared.stopped() => return End::Stopped,
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                return End::Lost("no answer in time".into(), Duration::ZERO);
            }
            Ok(0) | Err(_) => return End::Lost(exit_reason(shared), Duration::ZERO),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    match head.status {
        200 => {}
        s @ (500..=599 | 429) => return End::Lost(format!("HTTP {s}"), Duration::ZERO),
        s => return End::Fatal(Failure::Http(s)),
    }
    let rest = buf.split_off(at);
    match body_kind(url, &head.content_type) {
        Body::NotAudio => End::Fatal(Failure::NotAudio),
        Body::Playlist(playlist::Kind::Hls) => End::Fatal(Failure::Unsupported("HLS".into())),
        Body::Playlist(k) => {
            let mut body = rest;
            let mut late = false;
            while body.len() < playlist::MAX_PLAYLIST {
                match read_by(&mut out, fd, &mut chunk, until) {
                    Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                        late = true;
                        break;
                    }
                    Ok(0) | Err(_) => break,
                    Ok(n) => body.extend_from_slice(&chunk[..n]),
                }
            }
            shared.kill_child();
            if shared.stopped() {
                return End::Stopped;
            }
            if late {
                return End::Lost("playlist not in time".into(), Duration::ZERO);
            }
            body.truncate(playlist::MAX_PLAYLIST);
            match playlist::first_entry(k, &String::from_utf8_lossy(&body)) {
                Some(next) if depth < 2 => {
                    log::info!(event = "radio_playlist", entry = playlist::for_log(&next).as_str(); "radio: playlist → {}", playlist::for_log(&next));
                    connect(shared, &next, player, opts, report, depth + 1, until)
                }
                _ => End::Fatal(Failure::Playlist),
            }
        }
        Body::Audio => {
            if !head.name.is_empty() {
                report(Report::Name(head.name.clone()));
            }
            let mut source = Source::new(
                Box::new(out),
                fd,
                rest,
                head.metaint,
                shared.clone(),
                until,
                report.clone(),
            );
            source.whole = opts.once;
            let file = head.length.is_some();
            decode(
                shared,
                source,
                &head.content_type,
                file,
                player,
                opts,
                report,
            )
        }
    }
}

/// The audio bytes of the stream, metadata taken out, for symphonia.
struct Source {
    pipe: Box<dyn Read + Send + Sync>,
    /// The pipe's descriptor, to wait on it with a deadline (None: a test's reader).
    fd: Option<RawFd>,
    audio: Vec<u8>,
    pos: usize,
    demux: IcyDemux,
    raw: Vec<u8>,
    /// The blocks' titles are believed (`icy-metaint` at least [`icy::MIN_METAINT`]).
    titles: bool,
    gate: TitleGate,
    report: Arc<dyn Fn(Report) + Send + Sync>,
    shared: Arc<Shared>,
    /// Until the first sound: the attempt's deadline.
    until: Instant,
    /// Sound came out (set by the decoder): no deadline any more.
    sounding: Arc<AtomicBool>,
    /// The pipe ended (curl's stdout closed).
    eof: Arc<AtomicBool>,
    /// What plays once is taken from the server at its speed, not at the sound's ([`Ahead`]),
    /// from the first sound on.
    whole: bool,
}

/// At most this much of a bulletin waits in memory (13 minutes at 160 kbit/s); the rest of a
/// longer one is read as the sound makes room, and a server may close before.
const AHEAD_MAX: usize = 16 << 20;
const AHEAD_BLOCK: usize = 16 * 1024;

#[derive(Default)]
struct Waiting {
    blocks: std::collections::VecDeque<Vec<u8>>,
    bytes: usize,
    /// The pipe ended.
    ended: bool,
    /// Nobody reads any more.
    left: bool,
}

/// A pipe read as fast as it comes, by a thread of its own, and given at the reader's speed: a
/// server may close a connection that takes minutes for a file of a few megabytes, and the
/// bulletin would end in the middle. The thread ends with the pipe (curl killed) or the reader.
struct Ahead {
    shared: Arc<(Mutex<Waiting>, std::sync::Condvar)>,
    block: Vec<u8>,
    pos: usize,
}

impl Ahead {
    fn new(mut pipe: Box<dyn Read + Send + Sync>, max: usize) -> std::io::Result<Ahead> {
        let shared = Arc::new((Mutex::new(Waiting::default()), std::sync::Condvar::new()));
        let theirs = shared.clone();
        std::thread::Builder::new()
            .name("radio-ahead".into())
            .spawn(move || {
                let (waiting, changed) = &*theirs;
                let mut buf = vec![0; AHEAD_BLOCK];
                loop {
                    let n = pipe.read(&mut buf).unwrap_or(0);
                    let mut w = lock(waiting);
                    if n == 0 {
                        w.ended = true;
                        changed.notify_all();
                        return;
                    }
                    w.bytes += n;
                    // The network's pieces may be small: together, so that what waits is what
                    // is counted.
                    match w.blocks.back_mut() {
                        Some(b) if b.len() + n <= AHEAD_BLOCK => b.extend_from_slice(&buf[..n]),
                        _ => {
                            let mut b = Vec::with_capacity(AHEAD_BLOCK);
                            b.extend_from_slice(&buf[..n]);
                            w.blocks.push_back(b);
                        }
                    }
                    changed.notify_all();
                    while w.bytes >= max && !w.left {
                        w = changed.wait(w).unwrap_or_else(|e| e.into_inner());
                    }
                    if w.left {
                        return;
                    }
                }
            })?;
        Ok(Ahead {
            shared,
            block: Vec::new(),
            pos: 0,
        })
    }
}

impl Read for Ahead {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.pos == self.block.len() {
            let (waiting, changed) = &*self.shared;
            let mut w = lock(waiting);
            self.block = loop {
                if let Some(b) = w.blocks.pop_front() {
                    break b;
                }
                if w.ended {
                    return Ok(0);
                }
                w = changed.wait(w).unwrap_or_else(|e| e.into_inner());
            };
            self.pos = 0;
            w.bytes -= self.block.len();
            changed.notify_all();
        }
        let n = out.len().min(self.block.len() - self.pos);
        out[..n].copy_from_slice(&self.block[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        lock(&self.shared.0).left = true;
        self.shared.1.notify_all();
    }
}

impl Source {
    #[allow(clippy::too_many_arguments)]
    fn new(
        pipe: Box<dyn Read + Send + Sync>,
        fd: Option<RawFd>,
        first: Vec<u8>,
        metaint: Option<usize>,
        shared: Arc<Shared>,
        until: Instant,
        report: Arc<dyn Fn(Report) + Send + Sync>,
    ) -> Source {
        let mut s = Source {
            pipe,
            fd,
            audio: Vec::new(),
            pos: 0,
            demux: IcyDemux::new(metaint),
            raw: vec![0; 16 * 1024],
            titles: metaint.is_some_and(|m| m >= icy::MIN_METAINT),
            gate: TitleGate::default(),
            report,
            shared,
            until,
            sounding: Arc::new(AtomicBool::new(false)),
            eof: Arc::new(AtomicBool::new(false)),
            whole: false,
        };
        s.absorb(&first);
        s
    }

    fn absorb(&mut self, data: &[u8]) {
        let now = Instant::now();
        for block in self.demux.feed(data, &mut self.audio) {
            if self.titles
                && let Some(t) = icy::stream_title(&block)
                && let Some(t) = self.gate.offer(t, now)
            {
                (self.report)(Report::Title(t));
            }
        }
        if let Some(t) = self.gate.due(now) {
            (self.report)(Report::Title(t));
        }
    }
}

impl Read for Source {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if self.pos < self.audio.len() {
                let n = out.len().min(self.audio.len() - self.pos);
                out[..n].copy_from_slice(&self.audio[self.pos..self.pos + n]);
                self.pos += n;
                if self.pos == self.audio.len() {
                    self.audio.clear();
                    self.pos = 0;
                }
                return Ok(n);
            }
            if self.whole && self.sounding.load(Ordering::Relaxed) {
                self.whole = false;
                let pipe = std::mem::replace(&mut self.pipe, Box::new(std::io::empty()));
                self.pipe = Box::new(Ahead::new(pipe, AHEAD_MAX)?);
            }
            let read = if self.sounding.load(Ordering::Relaxed) {
                self.pipe.read(&mut self.raw)
            } else {
                read_by(&mut *self.pipe, self.fd, &mut self.raw, self.until)
            };
            let n = match read {
                Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                    // Not one sound in time (a trickle, a probe that never ends).
                    self.shared.timed_out.store(true, Ordering::Relaxed);
                    self.shared.kill_child();
                    self.eof.store(true, Ordering::Relaxed);
                    return Ok(0);
                }
                Ok(0) | Err(_) => {
                    self.eof.store(true, Ordering::Relaxed);
                    return Ok(0);
                }
                Ok(n) => n,
            };
            let raw = std::mem::take(&mut self.raw);
            self.absorb(&raw[..n]);
            self.raw = raw;
        }
    }
}

/// Decodes until the stream ends, the session stops or the data is not audio. `file`: the
/// answer had a length, its clean end is the end.
fn decode(
    shared: &Shared,
    source: Source,
    content_type: &str,
    file: bool,
    player: &audio::Player,
    opts: &Opts,
    report: &Arc<dyn Fn(Report) + Send + Sync>,
) -> End {
    let eof = source.eof.clone();
    let sounding = source.sounding.clone();
    let mss = MediaSourceStream::new(Box::new(ReadOnlySource::new(source)), Default::default());
    let mut hint = Hint::new();
    if let Some(h) = hint_of(content_type) {
        hint.with_extension(h);
    }
    let lost_or = |f: Failure| {
        if shared.stopped() {
            End::Stopped
        } else if eof.load(Ordering::Relaxed) {
            End::Lost(exit_reason(shared), Duration::ZERO)
        } else {
            End::Fatal(f)
        }
    };
    let mut format = match symphonia::default::get_probe().probe(
        &hint,
        mss,
        FormatOptions::default(),
        MetadataOptions::default(),
    ) {
        Ok(f) => f,
        Err(_) => return lost_or(Failure::Unsupported("format".into())),
    };
    let mut playing_since: Option<Instant> = None;
    let mut pcm: Vec<u8> = Vec::new();
    let mut samples: Vec<f32> = Vec::new();
    let mut fmt: Option<audio::StreamFormat> = None;
    let mut bad_packets = 0u32;
    // New chained streams (Ogg) since the last decoded packet: headers only is not a station.
    let mut resets = 0u32;
    'track: loop {
        let Some(track) = format.default_track(TrackType::Audio) else {
            return lost_or(Failure::Unsupported("no audio".into()));
        };
        let track_id = track.id;
        let Some(params) = track.codec_params.as_ref().and_then(|p| p.audio()).cloned() else {
            return lost_or(Failure::Unsupported("no audio".into()));
        };
        if he_aac(
            params.codec == CODEC_ID_AAC,
            params.sample_rate.unwrap_or(48_000),
        ) {
            return End::Fatal(Failure::Unsupported("HE-AAC".into()));
        }
        let mut decoder = match symphonia::default::get_codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default())
        {
            Ok(d) => d,
            Err(_) => return End::Fatal(Failure::Unsupported(format!("{}", params.codec))),
        };
        if let Some(t) = format.metadata().skip_to_latest().and_then(ogg_title) {
            report(Report::Title(t));
        }
        loop {
            if shared.stopped() {
                return End::Stopped;
            }
            let packet = match format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) | Err(SymError::IoError(_)) => {
                    let played = playing_since.map_or(Duration::ZERO, |t| t.elapsed());
                    if shared.stopped() {
                        return End::Stopped;
                    }
                    let why = exit_reason(shared);
                    if file && why == "ended" && playing_since.is_some() {
                        return End::Finished;
                    }
                    return End::Lost(why, played);
                }
                // A chained Ogg stream (Icecast starts a new one at each song): new decoder.
                Err(SymError::ResetRequired) => {
                    resets += 1;
                    if resets > 50 {
                        return lost_or(Failure::NotAudio);
                    }
                    continue 'track;
                }
                Err(_) => {
                    bad_packets += 1;
                    if bad_packets > 50 {
                        return lost_or(Failure::NotAudio);
                    }
                    continue;
                }
            };
            if packet.track_id != track_id {
                continue;
            }
            let buf = match decoder.decode(&packet) {
                Ok(b) => b,
                Err(SymError::DecodeError(_)) | Err(SymError::IoError(_)) => {
                    bad_packets += 1;
                    if bad_packets > 50 {
                        return lost_or(Failure::NotAudio);
                    }
                    continue;
                }
                Err(_) => return lost_or(Failure::NotAudio),
            };
            bad_packets = 0;
            resets = 0;
            let rate = buf.spec().rate();
            let ch = buf.spec().channels().count().max(1);
            if buf.frames() == 0 || !(8_000..=192_000).contains(&rate) {
                continue;
            }
            samples.resize(buf.samples_interleaved(), 0.0);
            buf.copy_to_slice_interleaved(&mut samples);
            let out_ch = ch.min(2);
            pcm.clear();
            for frame in samples.chunks_exact(ch) {
                for s in &frame[..out_ch] {
                    let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
                    pcm.extend_from_slice(&v.to_le_bytes());
                }
            }
            let want = audio::StreamFormat {
                rate,
                width: 2,
                channels: out_ch as u16,
            };
            if fmt != Some(want) {
                // A new rate or layout (rare: a chained stream): a stream of its own.
                if let Some(old) = lock(&shared.stream).take() {
                    old.finish();
                }
                let s = Arc::new(player.open_stream(want));
                s.set_gain(shared.gain());
                *lock(&shared.stream) = Some(s);
                fmt = Some(want);
            }
            let Some(stream) = lock(&shared.stream).clone() else {
                return End::Stopped;
            };
            // Never more than `max_queued` in the mixer: wait for it to play.
            while stream.queued() > opts.max_queued {
                if wait_stoppable(shared, Duration::from_millis(40)) {
                    return End::Stopped;
                }
            }
            if stream.push(&pcm).is_err() {
                return End::Stopped;
            }
            if samples.iter().any(|s| s.abs() >= SILENCE) {
                shared.sounds.fetch_add(1, Ordering::Relaxed);
            }
            if playing_since.is_none() {
                playing_since = Some(Instant::now());
                sounding.store(true, Ordering::Relaxed);
                shared.began.store(true, Ordering::Relaxed);
                report(Report::State(PlayState::Playing));
            }
        }
    }
}

#[cfg(test)]
mod tests;
