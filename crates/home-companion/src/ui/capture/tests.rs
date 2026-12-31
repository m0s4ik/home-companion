// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;

fn buffer(w: u32, h: u32, stride: usize, f: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let mut v = vec![0u8; stride * h as usize];
    for y in 0..h {
        for x in 0..w {
            let [r, g, b] = f(x, y);
            let o = y as usize * stride + x as usize * 4;
            v[o..o + 4].copy_from_slice(&[b, g, r, 255]);
        }
    }
    v
}

#[test]
fn half_averages_pairs_and_skips_rows() {
    let data = buffer(4, 4, 20, |x, y| [(x * 10) as u8, (y * 50) as u8, 7]);
    let raw = Raw {
        data: &data,
        width: 4,
        height: 4,
        stride: 20,
        bgr: true,
    };
    let (out, w, h) = half(&raw, &mut Vec::new());
    assert_eq!((w, h), (2, 2));
    // Row 0 and row 2 read; x pairs (0,10) → 5, (20,30) → 25.
    assert_eq!(&out[..6], &[5, 0, 7, 25, 0, 7]);
    assert_eq!(&out[6..], &[5, 100, 7, 25, 100, 7]);
}

#[test]
fn rotation_turns_clockwise() {
    // 2x1: A B → 90 cw: a column A over B.
    let rgb = [1, 1, 1, 2, 2, 2];
    let (o, w, h) = rotate(&rgb, 2, 1, 90);
    assert_eq!((w, h), (1, 2));
    assert_eq!(o, [1, 1, 1, 2, 2, 2]);
    // 270 cw: B over A.
    let (o, _, _) = rotate(&rgb, 2, 1, 270);
    assert_eq!(o, [2, 2, 2, 1, 1, 1]);
    // 2x2 [[1,2],[3,4]] cw → [[3,1],[4,2]].
    let rgb: Vec<u8> = [1u8, 2, 3, 4].iter().flat_map(|v| [*v; 3]).collect();
    let (o, _, _) = rotate(&rgb, 2, 2, 90);
    let px: Vec<u8> = o.chunks(3).map(|c| c[0]).collect();
    assert_eq!(px, [3, 1, 4, 2]);
    let (o, _, _) = rotate(&rgb, 2, 2, 180);
    let px: Vec<u8> = o.chunks(3).map(|c| c[0]).collect();
    assert_eq!(px, [4, 3, 2, 1]);
    assert_eq!(upright(270), 90);
    assert_eq!(upright(90), 270);
    assert_eq!(upright(0), 0);
}

#[test]
fn a_portrait_buffer_comes_out_landscape_and_only_changes_are_encoded() {
    // The panel's buffer: 800x1280, the screen drawn turned by 270.
    let data = buffer(800, 1280, 800 * 4 + 64, |x, y| {
        [(x / 4) as u8, (y / 6) as u8, 0]
    });
    let raw = Raw {
        data: &data,
        width: 800,
        height: 1280,
        stride: 800 * 4 + 64,
        bgr: true,
    };
    let mut p = Pipeline::default();
    let f = p.process(&raw, 270).unwrap().expect("a first frame");
    assert_eq!((f.width, f.height, f.seq), (640, 400, 1));
    assert_eq!(&f.jpeg[..2], &[0xFF, 0xD8]);
    assert!(p.process(&raw, 270).unwrap().is_none(), "nothing changed");
    p.forget();
    assert_eq!(p.process(&raw, 270).unwrap().unwrap().seq, 2);
}

/// What it costs on this machine: `cargo test --release -p home-companion capture_cost --
/// --ignored --nocapture` (the ThinkSmart View's Cortex-A53 is several times slower).
#[test]
#[ignore]
fn capture_cost() {
    let mut data = buffer(800, 1280, 800 * 4, |x, y| {
        [(x ^ y) as u8, (x / 3) as u8, (y / 5) as u8]
    });
    let mut p = Pipeline::default();
    let n = 20;
    let (mut read, mut enc) = (Duration::ZERO, Duration::ZERO);
    for i in 0..n {
        data[i * 4096] ^= 0xFF;
        let raw = Raw {
            data: &data,
            width: 800,
            height: 1280,
            stride: 3200,
            bgr: true,
        };
        let f = p.process(&raw, 270).unwrap().unwrap();
        read += p.took.0;
        enc += p.took.1;
        if i == 0 {
            println!("jpeg {} bytes", f.jpeg.len());
        }
    }
    println!(
        "read+half+rotate {:.2} ms, encode {:.2} ms per frame",
        read.as_secs_f64() * 1e3 / n as f64,
        enc.as_secs_f64() * 1e3 / n as f64
    );
}

#[test]
fn base64_as_the_rfc_says() {
    assert_eq!(base64(b""), "");
    assert_eq!(base64(b"f"), "Zg==");
    assert_eq!(base64(b"fo"), "Zm8=");
    assert_eq!(base64(b"foo"), "Zm9v");
    assert_eq!(base64(b"foobar"), "Zm9vYmFy");
}

struct Fake {
    id: u32,
    reads: Arc<Mutex<u32>>,
}

impl Source for Fake {
    fn current(&mut self) -> Result<u32, String> {
        Ok(self.id)
    }
    fn read(&mut self, f: &mut dyn FnMut(&Raw) -> Result<(), String>) -> Result<(), String> {
        *self.reads.lock().unwrap() += 1;
        let data = buffer(8, 8, 32, |x, y| [x as u8, y as u8, 0]);
        f(&Raw {
            data: &data,
            width: 8,
            height: 8,
            stride: 32,
            bgr: true,
        })
    }
}

#[test]
fn the_thread_runs_only_while_wanted() {
    let reads = Arc::new(Mutex::new(0));
    let r = reads.clone();
    let c = Capture::new(0, move || {
        Ok(Box::new(Fake {
            id: 1,
            reads: r.clone(),
        }) as Box<dyn Source>)
    });
    assert!(!c.running());
    c.want();
    let t = Instant::now();
    while c.latest().is_none() && t.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(5));
    }
    let f = c.latest().expect("a frame");
    assert_eq!((f.width, f.height), (4, 4));
    assert_eq!(c.status(), Status::Running);
    c.stop();
    let t = Instant::now();
    while c.running() && t.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!c.running(), "stopped");
    assert!(c.latest().is_none());
    // The same id, read once (then again only after RECHECK).
    assert_eq!(*reads.lock().unwrap(), 1);
}

#[test]
fn an_unreadable_screen_says_so() {
    let c = Capture::unavailable("renderer");
    c.want();
    assert_eq!(c.status(), Status::Unavailable("renderer"));
    assert!(!c.running(), "no thread for nothing");
    // A source that fails to open says why once its thread tried.
    let c = Capture::new(270, || Err("no_drm"));
    c.want();
    let t = Instant::now();
    while c.status() != Status::Unavailable("no_drm") && t.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(c.status(), Status::Unavailable("no_drm"));
}

#[test]
fn the_gate_publishes_only_fresh_frames() {
    let t = Instant::now();
    let mut g = Gate::new();
    assert!(g.allows(0, 5, Some(5), t));
    // Hidden: nothing; read under an older generation: nothing.
    g.hidden = true;
    g.generation = 1;
    assert!(!g.allows(1, 6, Some(5), t));
    g.hidden = false;
    g.generation = 2;
    g.revealed = Some(t);
    assert!(
        !g.allows(1, 6, Some(5), t + REVEAL_AFTER),
        "older generation"
    );
    // Shown again: a new framebuffer and REVEAL_AFTER, or REVEAL_AT_MOST whatever.
    assert!(!g.allows(2, 6, Some(5), t), "too soon");
    assert!(
        !g.allows(2, 5, Some(5), t + REVEAL_AFTER),
        "the same framebuffer"
    );
    assert!(g.allows(2, 6, Some(5), t + REVEAL_AFTER));
    assert!(g.allows(2, 5, Some(5), t + REVEAL_AT_MOST));
}

/// A source whose framebuffer id and content the test moves.
struct Moving {
    id: Arc<std::sync::atomic::AtomicU32>,
}

impl Source for Moving {
    fn current(&mut self) -> Result<u32, String> {
        Ok(self.id.load(Ordering::Acquire))
    }
    fn read(&mut self, f: &mut dyn FnMut(&Raw) -> Result<(), String>) -> Result<(), String> {
        let v = self.id.load(Ordering::Acquire) as u8;
        let data = buffer(8, 8, 32, |x, y| [x as u8 ^ v, y as u8, v]);
        f(&Raw {
            data: &data,
            width: 8,
            height: 8,
            stride: 32,
            bgr: true,
        })
    }
}

fn until(what: impl Fn() -> bool) -> bool {
    let t = Instant::now();
    while !what() && t.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(5));
    }
    what()
}

/// Finding: a page that must not be sent (a QR code) captured, then the remote goes home and
/// asks again: the cached frame must never come back.
#[test]
fn a_hidden_page_never_leaks_through_the_last_frame() {
    let id = Arc::new(std::sync::atomic::AtomicU32::new(1));
    let i = id.clone();
    let c = Capture::new(0, move || {
        Ok(Box::new(Moving { id: i.clone() }) as Box<dyn Source>)
    });
    c.want();
    assert!(until(|| c.latest().is_some()));
    // The private page comes on screen: hidden at once, the last frame gone.
    c.set_hidden(true);
    assert!(c.latest().is_none());
    id.store(2, Ordering::Release);
    std::thread::sleep(Duration::from_millis(700));
    assert!(c.latest().is_none(), "nothing read while hidden");
    // Back home: the framebuffer still shows the private page for a moment.
    c.set_hidden(false);
    std::thread::sleep(Duration::from_millis(200));
    assert!(c.latest().is_none(), "not before a new frame");
    let shown_at = Instant::now();
    id.store(3, Ordering::Release);
    assert!(until(|| c.latest().is_some()));
    assert!(shown_at.elapsed() >= REVEAL_AFTER - Duration::from_millis(200));
    // What it publishes was read from the new framebuffer.
    let f = c.latest().unwrap();
    let mut p = Pipeline::default();
    let data = buffer(8, 8, 32, |x, y| [x as u8 ^ 3, y as u8, 3]);
    let mine = p
        .process(
            &Raw {
                data: &data,
                width: 8,
                height: 8,
                stride: 32,
                bgr: true,
            },
            0,
        )
        .unwrap()
        .unwrap();
    assert_eq!(f.jpeg, mine.jpeg);
    c.stop();
}

#[test]
fn news_wakes_the_waiter() {
    let n = news();
    let t = Instant::now();
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(50));
        tell_news();
    });
    wait_news(n, Duration::from_secs(2));
    assert!(t.elapsed() < Duration::from_secs(1));
}
