// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The one place that asks the internet for the widget's data: `curl` as a child process (the
//! body has no TLS of its own; Debian keeps curl and the certificates up to date, as for
//! update.rs). The host is a constant per source; what the user typed only ever travels as a
//! query value we percent-encode, inside the one `--url` argument; no redirects, no shell, no
//! environment but `PATH`, one request at a time, never from the screen's thread.

use std::process::{Command, Stdio};

/// The hosts the widget's data comes from: nothing else is ever asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host {
    /// Yahoo Finance's chart and search (unofficial).
    Yahoo,
    /// The same API on Yahoo's second host: the fallback when the first refuses us.
    Yahoo2,
    CoinGecko,
    OpenMeteo,
    OpenMeteoGeo,
    /// Radio Browser's directory of stations (crate::radio::directory): the name that lists its
    /// servers; a request goes to one of them ([`Url::on_server`]).
    RadioBrowser,
}

impl Host {
    pub fn name(self) -> &'static str {
        match self {
            Host::Yahoo => "query1.finance.yahoo.com",
            Host::Yahoo2 => "query2.finance.yahoo.com",
            Host::CoinGecko => "api.coingecko.com",
            Host::OpenMeteo => "api.open-meteo.com",
            Host::OpenMeteoGeo => "geocoding-api.open-meteo.com",
            Host::RadioBrowser => "all.api.radio-browser.info",
        }
    }
}

/// What a request gave.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// HTTP 200 and its body.
    Ok(Vec<u8>),
    /// Another status, and Retry-After in seconds when the server sent one.
    Http(u16, Option<u64>),
    Timeout,
    Failed(String),
}

/// Something that fetches a URL (curl; a fake in the tests).
pub trait Fetch: Send {
    fn get(&mut self, url: &Url) -> Outcome;
}

/// A URL we built: `https://<host constant>/<path>?<encoded query>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    pub host: Host,
    text: String,
}

impl Url {
    /// `path` is ours (a constant, or a symbol we checked: [`path_segment`]); every query value is
    /// percent-encoded here.
    pub fn new(host: Host, path: &str, query: &[(&str, &str)]) -> Url {
        let mut text = format!("https://{}/{}", host.name(), path.trim_start_matches('/'));
        for (i, (k, v)) in query.iter().enumerate() {
            text.push(if i == 0 { '?' } else { '&' });
            text.push_str(&encode(k));
            text.push('=');
            text.push_str(&encode(v));
        }
        Url { host, text }
    }

    /// The same, on one server of a host that has several: only Radio Browser's, whose servers are
    /// `<name>.api.radio-browser.info` ([`radio_browser_server`]); None for anything else.
    pub fn on_server(host: Host, server: &str, path: &str, query: &[(&str, &str)]) -> Option<Url> {
        if host != Host::RadioBrowser || !radio_browser_server(server) {
            return None;
        }
        let mut u = Url::new(host, path, query);
        u.text = u.text.replacen(host.name(), server, 1);
        Some(u)
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
}

/// One of Radio Browser's servers, as its list names them: `<letters, digits, ->.api.radio-browser.info`.
pub fn radio_browser_server(name: &str) -> bool {
    name.strip_suffix(".api.radio-browser.info")
        .is_some_and(|n| {
            !n.is_empty()
                && n.len() <= 32
                && n.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

/// Percent-encoding of a query value or a path segment: only `A-Z a-z 0-9 - . _ ~` stay.
pub fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A symbol as one path segment (Yahoo's chart takes it in the path): encoded, so `/`, `..` or
/// `?` can never leave the segment.
pub fn path_segment(s: &str) -> String {
    let e = encode(s);
    if e.is_empty() || e.chars().all(|c| c == '.') {
        return "_".into();
    }
    e
}

/// The body's user agent.
pub fn user_agent() -> String {
    format!("home-companion/{}", env!("CARGO_PKG_VERSION"))
}

/// The longest answer read (512 KiB): a bigger one is an error, never half a datum.
pub const MAX_BODY: u64 = 512 * 1024;

/// curl's arguments for one GET: fixed options, then the URL as the last argument and only
/// there (`--url`, so it can never be taken for an option).
pub fn curl_args(ua: &str, url: &Url) -> Vec<String> {
    let mut a: Vec<String> = [
        "-q",
        "-sS",
        "--proto",
        "=https",
        "--tlsv1.2",
        "--max-time",
        "10",
        "--connect-timeout",
        "5",
        "--max-filesize",
        "524288",
        "--compressed",
        "-A",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    a.push(ua.to_string());
    a.push("-w".into());
    a.push("\n%{http_code} %header{retry-after}".into());
    a.push("--url".into());
    a.push(url.as_str().to_string());
    a
}

/// curl's exit and output → the outcome: the last line is "<status> <retry-after>".
pub fn outcome(code: Option<i32>, stdout: &[u8], stderr: &[u8]) -> Outcome {
    match code {
        Some(0) => {}
        Some(28) => return Outcome::Timeout,
        Some(63) => return Outcome::Failed("answer too big".into()),
        other => {
            let e = String::from_utf8_lossy(stderr);
            let e: String = e.trim().chars().take(160).collect();
            return Outcome::Failed(format!("curl {other:?}: {e}"));
        }
    }
    let Some(nl) = stdout.iter().rposition(|b| *b == b'\n') else {
        return Outcome::Failed("no status".into());
    };
    let (body, tail) = (&stdout[..nl], &stdout[nl + 1..]);
    let tail = String::from_utf8_lossy(tail);
    let mut parts = tail.split_whitespace();
    let status: u16 = match parts.next().and_then(|s| s.parse().ok()) {
        Some(s) => s,
        None => return Outcome::Failed("no status".into()),
    };
    if body.len() as u64 > MAX_BODY {
        return Outcome::Failed("answer too big".into());
    }
    if status == 200 {
        return Outcome::Ok(body.to_vec());
    }
    let retry = parts.next().and_then(|s| s.parse::<u64>().ok());
    Outcome::Http(status, retry)
}

/// `cmd.spawn()`, again a few times while the program is "busy" (ETXTBSY: another thread of
/// this process was forking while the program's file was still open for writing, as when a
/// test has just written its fake curl).
pub fn spawn(cmd: &mut Command) -> std::io::Result<std::process::Child> {
    let mut tries = 0;
    loop {
        match cmd.spawn() {
            Err(e) if e.raw_os_error() == Some(libc::ETXTBSY) && tries < 20 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            r => return r,
        }
    }
}

/// Ends a [`Curl`]'s work from another thread: the curl running is killed, every later
/// request fails at once (a body that is stopping does not wait on the network).
#[derive(Default)]
pub struct Cancel {
    closing: std::sync::atomic::AtomicBool,
    /// The curl running, until it has stopped writing (never after it was reaped: its pid
    /// cannot have been given to another process yet).
    pid: std::sync::Mutex<Option<u32>>,
}

impl Cancel {
    pub fn closing(&self) -> bool {
        self.closing.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn cancel(&self) {
        self.closing
            .store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(pid) = *self.pid.lock().unwrap_or_else(|e| e.into_inner()) {
            unsafe {
                libc::kill(pid as libc::pid_t, libc::SIGKILL);
            }
        }
    }

    fn running(&self, pid: Option<u32>) {
        *self.pid.lock().unwrap_or_else(|e| e.into_inner()) = pid;
    }
}

/// The real thing: one curl per request.
pub struct Curl {
    ua: String,
    /// The program run (`curl` in PATH; a fake one in the tests).
    program: String,
    cancel: Option<std::sync::Arc<Cancel>>,
}

impl Default for Curl {
    fn default() -> Self {
        Curl {
            ua: user_agent(),
            program: "curl".into(),
            cancel: None,
        }
    }
}

impl Curl {
    /// Another program than `curl` (the tests' fake ones).
    pub fn with_program(program: &str) -> Curl {
        Curl {
            ua: user_agent(),
            program: program.into(),
            cancel: None,
        }
    }

    /// The same, stopped by `cancel`.
    pub fn with_cancel(mut self, cancel: std::sync::Arc<Cancel>) -> Curl {
        self.cancel = Some(cancel);
        self
    }

    pub fn user_agent(&self) -> &str {
        &self.ua
    }

    /// curl with `args` (the caller's whole command line: not one of the hosts above), its answer
    /// read until `done` says that is enough or `cap` bytes came; then curl is killed. Err: curl
    /// failed before that.
    pub fn read_until(
        &self,
        args: &[String],
        cap: usize,
        done: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<Vec<u8>, String> {
        use std::io::Read;
        if self.cancel.as_ref().is_some_and(|c| c.closing()) {
            return Err("closing".into());
        }
        let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
        let mut child = spawn(
            Command::new(&self.program)
                .args(args)
                .env_clear()
                .env("PATH", path)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null()),
        )
        .map_err(|e| format!("curl: {e}"))?;
        if let Some(c) = &self.cancel {
            c.running(Some(child.id()));
            // Cancelled between the check and the spawn.
            if c.closing() {
                let _ = child.kill();
            }
        }
        let mut got = Vec::new();
        let mut chunk = [0u8; 8192];
        let mut enough = false;
        if let Some(out) = child.stdout.as_mut() {
            while !enough {
                match out.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => got.extend_from_slice(&chunk[..n]),
                }
                enough = got.len() >= cap || done(&got);
            }
        }
        if let Some(c) = &self.cancel {
            c.running(None);
        }
        if enough {
            got.truncate(cap);
            let _ = child.kill();
            let _ = child.wait();
            return Ok(got);
        }
        match child.wait() {
            Ok(st) if st.success() => Ok(got),
            Ok(st) => Err(format!("curl {:?}", st.code())),
            Err(e) => Err(format!("curl: {e}")),
        }
    }
}

impl Fetch for Curl {
    /// The answer is read through a cap ([`MAX_BODY`] and the status line): `--max-filesize`
    /// counts the bytes on the wire, and with `--compressed` a small gzip can grow a
    /// hundredfold; past the cap curl is killed and nothing is kept.
    fn get(&mut self, url: &Url) -> Outcome {
        use std::io::Read;
        if self.cancel.as_ref().is_some_and(|c| c.closing()) {
            return Outcome::Failed("closing".into());
        }
        let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
        let child = spawn(
            Command::new(&self.program)
                .args(curl_args(&self.ua, url))
                .env_clear()
                .env("PATH", path)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped()),
        );
        let mut child = match child {
            Ok(c) => c,
            Err(e) => return Outcome::Failed(format!("curl: {e}")),
        };
        if let Some(c) = &self.cancel {
            c.running(Some(child.id()));
            // Cancelled between the check and the spawn.
            if c.closing() {
                let _ = child.kill();
            }
        }
        // stderr: its first lines kept, the rest drained (curl never blocks on it).
        let err_reader = child.stderr.take().map(|mut e| {
            std::thread::spawn(move || {
                let mut kept = Vec::new();
                let _ = (&mut e).take(4096).read_to_end(&mut kept);
                let _ = std::io::copy(&mut e, &mut std::io::sink());
                kept
            })
        });
        let cap = MAX_BODY + 64;
        let mut out = Vec::new();
        let read = child
            .stdout
            .take()
            .map(|o| o.take(cap + 1).read_to_end(&mut out));
        if let Some(c) = &self.cancel {
            c.running(None);
        }
        if out.len() as u64 > cap {
            let _ = child.kill();
            let _ = child.wait();
            return Outcome::Failed("answer too big".into());
        }
        let status = child.wait();
        let err = err_reader.and_then(|h| h.join().ok()).unwrap_or_default();
        match (read, status) {
            (Some(Err(e)), _) => Outcome::Failed(format!("curl: {e}")),
            (_, Ok(st)) => outcome(st.code(), &out, &err),
            (_, Err(e)) => Outcome::Failed(format!("curl: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_text_stays_a_value() {
        assert_eq!(encode("S&P 500"), "S%26P%20500");
        assert_eq!(encode("^GSPC"), "%5EGSPC");
        assert_eq!(encode("EURUSD=X"), "EURUSD%3DX");
        assert_eq!(encode("Zürich"), "Z%C3%BCrich");
        assert_eq!(path_segment("../etc"), "..%2Fetc");
        assert_eq!(path_segment(".."), "_");
        assert_eq!(path_segment(""), "_");
        let u = Url::new(
            Host::Yahoo,
            "v1/finance/search",
            &[("q", "-o /etc/passwd"), ("quotesCount", "6")],
        );
        assert_eq!(
            u.as_str(),
            "https://query1.finance.yahoo.com/v1/finance/search?q=-o%20%2Fetc%2Fpasswd&quotesCount=6"
        );
        let a = curl_args("ua", &u);
        // The URL is the last argument, after --url, and nothing else holds user text.
        assert_eq!(a[a.len() - 2], "--url");
        assert_eq!(a.last().unwrap(), u.as_str());
        assert!(
            a.last()
                .unwrap()
                .starts_with("https://query1.finance.yahoo.com/")
        );
        assert!(a[..a.len() - 1].iter().all(|x| !x.contains("passwd")));
        assert_eq!(a[0], "-q");
        assert!(!a.iter().any(|x| x == "-L" || x == "--location"));
        for host in [
            Host::Yahoo,
            Host::Yahoo2,
            Host::CoinGecko,
            Host::OpenMeteo,
            Host::OpenMeteoGeo,
            Host::RadioBrowser,
        ] {
            assert!(
                Url::new(host, "x", &[])
                    .as_str()
                    .starts_with(&format!("https://{}/", host.name()))
            );
        }
    }

    #[test]
    fn radio_browser_servers() {
        let u = Url::on_server(
            Host::RadioBrowser,
            "de1.api.radio-browser.info",
            "json/stations/search",
            &[("name", "jazz & blues")],
        )
        .unwrap();
        assert_eq!(
            u.as_str(),
            "https://de1.api.radio-browser.info/json/stations/search?name=jazz%20%26%20blues"
        );
        for bad in [
            "evil.example",
            "api.radio-browser.info",
            ".api.radio-browser.info",
            "x.evil.example/.api.radio-browser.info",
            "a.b.api.radio-browser.info",
            "DE1.api.radio-browser.info",
        ] {
            assert!(!radio_browser_server(bad), "{bad}");
            assert!(Url::on_server(Host::RadioBrowser, bad, "x", &[]).is_none());
        }
        assert!(Url::on_server(Host::Yahoo, "de1.api.radio-browser.info", "x", &[]).is_none());
    }

    #[test]
    fn outcomes() {
        assert_eq!(
            outcome(Some(0), b"{\"a\":1}\n200 ", b""),
            Outcome::Ok(b"{\"a\":1}".to_vec())
        );
        assert_eq!(
            outcome(Some(0), b"slow down\n429 30", b""),
            Outcome::Http(429, Some(30))
        );
        assert_eq!(outcome(Some(0), b"\n404 ", b""), Outcome::Http(404, None));
        assert_eq!(outcome(Some(28), b"", b"timeout"), Outcome::Timeout);
        assert!(matches!(
            outcome(Some(6), b"", b"could not resolve"),
            Outcome::Failed(_)
        ));
        assert!(matches!(
            outcome(Some(0), b"no newline", b""),
            Outcome::Failed(_)
        ));
        assert!(matches!(outcome(None, b"", b""), Outcome::Failed(_)));
        let big = vec![b'x'; MAX_BODY as usize + 1];
        let mut out = big.clone();
        out.extend_from_slice(b"\n200 ");
        assert!(matches!(outcome(Some(0), &out, b""), Outcome::Failed(_)));
    }

    /// A body that grows past the cap (a small gzip, decompressed): curl is stopped, nothing kept.
    #[test]
    fn a_body_past_the_cap_is_cut_and_curl_killed() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("hc-fake-curl-big-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let prog = dir.join("curl");
        // Endless output: only the cap can stop it.
        std::fs::write(
            &prog,
            "#!/bin/sh\nexec yes aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n",
        )
        .unwrap();
        std::fs::set_permissions(&prog, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut c = Curl::with_program(prog.to_str().unwrap());
        let t0 = std::time::Instant::now();
        let o = c.get(&Url::new(Host::CoinGecko, "x", &[]));
        assert_eq!(o, Outcome::Failed("answer too big".into()));
        assert!(t0.elapsed() < std::time::Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A fake curl in a directory of its own: it prints its arguments and the status line, so
    /// the arguments as the program received them can be checked.
    #[test]
    fn a_fake_curl_gets_our_arguments_and_nothing_of_the_environment() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("hc-fake-curl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let prog = dir.join("curl");
        std::fs::write(
            &prog,
            "#!/bin/sh\nfor a in \"$@\"; do printf '%s|' \"$a\"; done\nprintf 'HOME=%s|' \"$HOME\"\nprintf '\\n200 '\n",
        )
        .unwrap();
        std::fs::set_permissions(&prog, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut c = Curl::with_program(prog.to_str().unwrap());
        let u = Url::new(
            Host::OpenMeteoGeo,
            "v1/search",
            &[("name", "Berlin; rm -rf /")],
        );
        let Outcome::Ok(body) = c.get(&u) else {
            panic!("no answer");
        };
        let body = String::from_utf8(body).unwrap();
        assert!(body.contains(
            "|--url|https://geocoding-api.open-meteo.com/v1/search?name=Berlin%3B%20rm%20-rf%20%2F|"
        ));
        assert!(body.contains("HOME=|"), "{body}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
