// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! A camera of the house on the screen (a card with `camera:`, its page): Home Assistant's still
//! ([`crate::ha::still`]) asked again about once a second by a thread that lives as long as the
//! [`Watch`] does. It is decoded and brought to its size on the panel there, so the screen's thread
//! only draws it, and only that small copy outlives the round. Not the device's own camera
//! ([`super::camera`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use slint::{Rgba8Pixel, SharedPixelBuffer};

use crate::ha::Backoff;
use crate::ha::still::{self, Cameras, NoStill};

pub type Picture = SharedPixelBuffer<Rgba8Pixel>;

/// From one request to the next.
pub const EVERY: Duration = Duration::from_secs(1);
/// At least this long between an answer and the next request, however slow the camera is.
const REST: Duration = Duration::from_millis(300);
/// A camera that does not answer is asked again after this long, then twice as long…
const RETRY: (Duration, Duration) = (Duration::from_secs(2), Duration::from_secs(15));

/// Which camera, and where its picture goes.
#[derive(Debug, Clone, PartialEq)]
pub struct Subject {
    pub camera: String,
    /// The frame it must be whole in, in panel pixels.
    pub size: (u32, u32),
    /// Its corners' radius there.
    pub radius: f32,
}

/// What came last.
#[derive(Debug)]
pub enum Seen {
    Picture(Picture),
    /// No picture this time; it goes on asking.
    Away,
    /// The token was refused: it asks no more.
    Refused,
}

/// A camera being looked at; dropped, nothing more is asked.
pub struct Watch {
    stop: Arc<AtomicBool>,
    latest: Arc<Mutex<Option<Seen>>>,
    thread: std::thread::Thread,
}

impl Watch {
    pub fn start(cameras: Cameras, subject: Subject) -> std::io::Result<Watch> {
        let stop = Arc::new(AtomicBool::new(false));
        let latest = Arc::new(Mutex::new(None));
        let (over, keep) = (stop.clone(), latest.clone());
        // Where the stills are decoded, asked for here and not on the camera's thread: glibc gives
        // back what is free at the end of the main arena, never of a thread's. What a smaller still
        // does not use is never touched, so it costs nothing.
        let rgba = Vec::with_capacity(still::MAX_PIXELS as usize * 4);
        let thread = std::thread::Builder::new()
            .name("house-camera".into())
            .spawn(move || look(&cameras, &subject, rgba, &over, &keep))?;
        Ok(Watch {
            stop,
            latest,
            thread: thread.thread().clone(),
        })
    }

    /// What came since the last call.
    pub fn take(&self) -> Option<Seen> {
        lock(&self.latest).take()
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.unpark();
    }
}

fn lock(m: &Mutex<Option<Seen>>) -> MutexGuard<'_, Option<Seen>> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The rounds, then what they used goes back to the system: glibc would keep it for later.
fn look(
    cameras: &Cameras,
    subject: &Subject,
    mut rgba: Vec<u8>,
    stop: &AtomicBool,
    latest: &Mutex<Option<Seen>>,
) {
    rounds(cameras, subject, &mut rgba, stop, latest);
    drop(rgba);
    super::screen::give_back_memory();
}

fn rounds(
    cameras: &Cameras,
    subject: &Subject,
    rgba: &mut Vec<u8>,
    stop: &AtomicBool,
    latest: &Mutex<Option<Seen>>,
) {
    let over = || stop.load(Ordering::Relaxed);
    let camera = subject.camera.as_str();
    let mut retry = Backoff::new(RETRY.0, RETRY.1);
    let mut told = String::new();
    while !over() {
        let asked = Instant::now();
        let got = cameras
            .still(camera, subject.size, &over)
            .and_then(|s| picture(&s, subject, rgba).map_err(NoStill::Away));
        if over() {
            return;
        }
        let (seen, wait) = match got {
            Ok(p) => {
                retry.reset();
                if !told.is_empty() {
                    log::info!(event = "house_camera"; "{camera}: its picture is back");
                    told.clear();
                }
                let wait = EVERY.saturating_sub(asked.elapsed()).max(REST);
                (Seen::Picture(p), Some(wait))
            }
            Err(e) => {
                let why = e.to_string();
                if why != told {
                    log::info!(event = "house_camera"; "{camera}: no picture: {why}");
                    told = why;
                }
                match e {
                    NoStill::Refused => (Seen::Refused, None),
                    NoStill::Away(_) => (Seen::Away, Some(retry.next_delay())),
                }
            }
        };
        *lock(latest) = Some(seen);
        let Some(wait) = wait else { return };
        let until = Instant::now() + wait;
        while !over() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            std::thread::park_timeout(left);
        }
    }
}

/// The still whole in its frame, at the size it has there; `rgba`: where it is decoded.
fn picture(still: &[u8], subject: &Subject, rgba: &mut Vec<u8>) -> Result<Picture, String> {
    let from = still::decode(still, rgba)?;
    let to = fitted(from, subject.size);
    let pixels = |(w, h): (u32, u32)| (w as usize, h as usize);
    Ok(super::picture::reduce_rgba(
        rgba,
        pixels(from),
        pixels(to),
        subject.radius,
    ))
}

/// The largest size of `from`'s shape inside `frame`.
fn fitted(from: (u32, u32), frame: (u32, u32)) -> (u32, u32) {
    let (w, h) = (f64::from(from.0), f64::from(from.1));
    let k = (f64::from(frame.0) / w).min(f64::from(frame.1) / h);
    let side = |v: f64, most: u32| ((v * k).round() as u32).clamp(1, most.max(1));
    (side(w, frame.0), side(h, frame.1))
}

#[cfg(test)]
mod tests;
