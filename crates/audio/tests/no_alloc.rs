// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What a timed stream asks of the playback thread's memory: nothing. Alone in its file, because the
//! allocator is the whole program's.

mod common;

use audio::{AudioConfig, AudioEvent, Backend, Clip, raw_micros};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::sync_channel;
use std::time::Duration;

/// The playback thread, once it is known.
static WATCHED: AtomicI64 = AtomicI64::new(0);
static CALLS: AtomicUsize = AtomicUsize::new(0);
static LARGE: AtomicUsize = AtomicUsize::new(0);

struct Counting;

fn this_thread() -> i64 {
    // SAFETY: no arguments, no memory.
    unsafe { libc::syscall(libc::SYS_gettid) as i64 }
}

fn count(size: usize) {
    if WATCHED.load(SeqCst) == this_thread() {
        CALLS.fetch_add(1, SeqCst);
        if size > 64 * 1024 {
            LARGE.fetch_add(1, SeqCst);
        }
    }
}

// SAFETY: the system's allocator does it all.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        count(l.size());
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        count(l.size());
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn the_playback_thread_neither_allocates_nor_frees() {
    let (tx, rx) = sync_channel(8);
    let cfg = AudioConfig {
        backend: Backend::Null,
        realtime: false,
        ..AudioConfig::default()
    };
    // The events come from the playback thread.
    let tell = move |e: AudioEvent| {
        if matches!(e, AudioEvent::Finished(_)) {
            let _ = tx.try_send(this_thread());
        }
    };
    let a = audio::Audio::start(&cfg, Box::new(tell)).unwrap();
    let p = a.player();
    p.play(&Clip::silence(20));
    let thread = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    // Let it go through the end of that sound.
    std::thread::sleep(Duration::from_millis(200));

    WATCHED.store(thread, SeqCst);
    let gain = audio::Gain::default();
    let mut s = p.open_timed_stream(Duration::from_secs(5), &gain);
    let start = p.output_clock().unwrap().frame_at(raw_micros() + 200_000) as u64;
    for n in 0..40u64 {
        s.push_at(start + n * 1200, &[500; 1200]);
        gain.set(if n % 2 == 0 { 0.2 } else { 1.0 });
        if n == 20 {
            s.clear();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(CALLS.load(SeqCst), 0, "while it plays");
    drop(s);
    rx.recv_timeout(Duration::from_secs(5)).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    // The end of any sound has its small lists; the buffer is not freed there.
    assert_eq!(LARGE.load(SeqCst), 0, "when it ends");
    a.stop();
}
