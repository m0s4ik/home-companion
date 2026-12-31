// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

use super::*;
use crate::ha::still::tests::jpeg;

#[test]
fn a_picture_is_whole_in_its_frame() {
    assert_eq!(fitted((960, 540), (672, 378)), (672, 378));
    // 4:3, a doorbell's upright one, a small one made larger, a line.
    assert_eq!(fitted((640, 480), (672, 378)), (504, 378));
    assert_eq!(fitted((720, 1280), (672, 378)), (213, 378));
    assert_eq!(fitted((160, 90), (672, 378)), (672, 378));
    assert_eq!(fitted((4000, 1), (672, 378)), (672, 1));
}

#[test]
fn a_still_becomes_the_panels_picture() {
    let subject = Subject {
        camera: "camera.front_door".into(),
        size: (175, 98),
        radius: 9.6,
    };
    let p = picture(&jpeg(480, 270), &subject, &mut Vec::new()).unwrap();
    assert_eq!((p.width(), p.height()), (174, 98));
    let px = p.as_slice();
    // Its corners round, the rest opaque.
    assert_eq!((px[0].a, px[174 * 49 + 87].a), (0, 255));
    assert!(picture(b"no picture", &subject, &mut Vec::new()).is_err());
}

/// What a round costs: `cargo test --release -p home-companion --lib -- --ignored --nocapture
/// house_camera_cost`.
#[test]
#[ignore = "a measure"]
fn house_camera_cost() {
    let resident = || {
        let s = std::fs::read_to_string("/proc/self/status").unwrap();
        let of = |k: &str| {
            let line = s.lines().find(|l| l.starts_with(k)).unwrap();
            line.split_whitespace()
                .nth(1)
                .unwrap()
                .parse::<u64>()
                .unwrap()
        };
        (of("VmRSS:"), of("VmHWM:"))
    };
    for (from, frame) in [
        ((480, 270), (175, 98)),
        ((480, 270), (292, 164)),
        ((960, 540), (529, 298)),
        ((960, 540), (808, 455)),
        ((1920, 1080), (808, 455)),
    ] {
        let still = jpeg(from.0, from.1);
        let subject = Subject {
            camera: String::new(),
            size: frame,
            radius: 16.0,
        };
        let mut rgba = Vec::new();
        // The peak of this size only.
        std::fs::write("/proc/self/clear_refs", "5").unwrap();
        let before = resident().0;
        let t = Instant::now();
        for _ in 0..20 {
            picture(&still, &subject, &mut rgba).unwrap();
        }
        let ms = t.elapsed().as_secs_f64() * 1e3 / 20.0;
        let (after, peak) = resident();
        println!(
            "{from:?} ({} KB) on {frame:?}: {ms:.1} ms, peak +{} KB, kept +{} KB",
            still.len() / 1024,
            peak.saturating_sub(before),
            after.saturating_sub(before)
        );
    }
}

/// The memory of a card's life, a full HD camera behind it, alone in its process and on its main
/// thread, as the screen is: `cargo test --release -p home-companion --lib -- --ignored --exact
/// --nocapture --test-threads=1 ui::house_camera::tests::house_camera_memory`.
#[test]
#[ignore = "a measure"]
fn house_camera_memory() {
    let rss = || {
        let s = std::fs::read_to_string("/proc/self/status").unwrap();
        let line = s.lines().find(|l| l.starts_with("VmRSS:")).unwrap();
        line.split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<u64>()
            .unwrap()
    };
    let dir = std::env::temp_dir().join(format!("house-camera-memory-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ha =
        crate::ha::still::tests::FakeCameras::start(crate::ha::still::tests::picture(1920, 1080));
    let subject = Subject {
        camera: "camera.front_door".into(),
        size: (529, 298),
        radius: 9.6,
    };
    println!("before: {} KB", rss());
    for card in 1..=5 {
        let w = Watch::start(ha.cameras(&dir), subject.clone()).unwrap();
        let (mut shown, mut most, t) = (None, 0, Instant::now());
        while t.elapsed() < Duration::from_secs(5) {
            if let Some(Seen::Picture(p)) = w.take() {
                shown = Some(p);
            }
            most = most.max(rss());
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(shown.is_some());
        println!("card {card}: {most} KB at most, {} KB between two", rss());
        drop((w, shown));
        std::thread::sleep(Duration::from_millis(500));
        println!("card {card} closed: {} KB", rss());
    }
    let _ = std::fs::remove_dir_all(dir);
}
