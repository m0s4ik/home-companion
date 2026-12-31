// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Plays a soft note on a Sendspin player, as Music Assistant would, and prints what the player says:
//!
//! ```sh
//! cargo run -p sendspin --bin fake-ma -- 127.0.0.1:8928 --seconds 5
//! ```
//!
//! With the same `--name` it is always the same server, so that a yes given to it holds.

use std::process::ExitCode;
use std::time::Duration;

use sendspin::fake_server::{Caller, FakeMa, ROLES, sine};
use sendspin::msg::Format;

const USAGE: &str =
    "usage: fake-ma <address:port> [--seconds <n>] [--volume <0-100>] [--name <name>]";

struct Args {
    address: String,
    seconds: u32,
    volume: Option<u8>,
    name: String,
}

fn args() -> Option<Args> {
    let mut all = std::env::args().skip(1);
    let mut a = Args {
        address: all.next().filter(|a| !a.starts_with('-'))?,
        seconds: 5,
        volume: None,
        name: "Fake Music Assistant".into(),
    };
    while let Some(option) = all.next() {
        let value = all.next()?;
        match option.as_str() {
            "--seconds" => a.seconds = value.parse().ok()?,
            "--volume" => a.volume = Some(value.parse().ok().filter(|v| *v <= 100)?),
            "--name" => a.name = value,
            _ => return None,
        }
    }
    Some(a)
}

fn run(a: &Args) -> std::io::Result<()> {
    let mut ma = FakeMa::call(&a.address, Caller::named(&a.name))?;
    println!("client/hello {}", ma.hello);
    ma.activate(&["playback"], Some(&ROLES))?;
    ma.group(true)?;
    // The player sends its state once it knows our clock.
    println!("client/state {}", ma.expect("client/state")?);
    if let Some(v) = a.volume {
        ma.volume(v)?;
    }
    ma.title(ma.now(), "A440", "Fake Music Assistant")?;
    ma.start_stream(&Format::MONO)?;

    // Chunks of 25 ms, as Music Assistant makes them, half a second ahead.
    const FRAMES: usize = 1200;
    let start = ma.now() + 500_000;
    for n in 0..u64::from(a.seconds) * 40 {
        let pcm = sine(&Format::MONO, 440.0, n * FRAMES as u64, FRAMES);
        let at = start + n as i64 * 25_000;
        ma.audio(at, &pcm)?;
        let ahead = (at - ma.now() - 450_000).max(0);
        for (kind, payload) in ma.idle(Duration::from_micros(ahead as u64))? {
            println!("{kind} {payload}");
        }
    }
    for (kind, payload) in ma.idle(Duration::from_millis(600))? {
        println!("{kind} {payload}");
    }
    ma.end_stream()?;
    ma.group(false)?;
    ma.activate(&[], None)?;
    ma.idle(Duration::from_millis(200))?;
    Ok(())
}

fn main() -> ExitCode {
    let Some(a) = args() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match run(&a) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("fake-ma: {e}");
            ExitCode::FAILURE
        }
    }
}
