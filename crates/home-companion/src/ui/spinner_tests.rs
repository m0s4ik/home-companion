// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The sign of something under way (`Spinner`, design/components.slint), looked at on the pixels: it
//! turns evenly and all the way round, on the page that needs it longest (an update being
//! installed, written again every second) and on the panel where it is hardest (the Echo Show 5:
//! the software renderer, the layout at 0.6, the panel turned).

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PhysicalRegion, RepaintBufferType,
};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use super::platform_fb::{Bgrx, Output, draw};
use super::{Screen, UpdateStepView, UpdateView, bridge::rewrite, fit, sw};

/// The framebuffer's platform with a clock of the test's.
struct TestPlatform {
    window: Rc<MinimalSoftwareWindow>,
    now: Rc<Cell<Duration>>,
}

impl Platform for TestPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.window.clone())
    }
    fn duration_since_start(&self) -> Duration {
        self.now.get()
    }
}

/// A box on the panel: x, y, width, height.
type Area = (usize, usize, usize, usize);

/// The Updates page, an install under way.
struct Page {
    screen: sw::CompanionWindow,
    window: Rc<MinimalSoftwareWindow>,
    now: Rc<Cell<Duration>>,
    out: Output,
    stride: usize,
}

/// The loop looks at the clock at least this often (renderer.rs: the timer that drains the commands).
const LOOP: Duration = Duration::from_millis(20);
/// Slint's clock when the page opens: a body on for forty days.
const UP: Duration = Duration::from_secs(40 * 24 * 3600);

impl Page {
    /// Open and at rest (its coming in is over), on a panel of that size mounted turned.
    fn open(size: (u32, u32), rotation: u32) -> Page {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
        let now = Rc::new(Cell::new(UP));
        slint::platform::set_platform(Box::new(TestPlatform {
            window: window.clone(),
            now: now.clone(),
        }))
        .unwrap();
        let out = Output::sized(None, rotation, size);
        let fit = fit::fit(size.0, size.1);
        window.dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: fit.scale,
        });
        window.set_size(out.window_size());
        let screen = <sw::CompanionWindow as Screen>::create().unwrap();
        screen.set_screen_size(fit.width, fit.height);
        if fit.scale != 1.0 {
            screen.set_scale(fit.scale);
        }
        Screen::set_page(&screen, "update");
        ComponentHandle::show(&screen).unwrap();
        let mut page = Page {
            screen,
            window,
            now,
            out,
            stride: if rotation % 180 == 90 { size.1 } else { size.0 } as usize,
        };
        page.write(0);
        for _ in 0..50 {
            page.round();
        }
        page
    }

    /// The page as the body writes it every second, so far into the download.
    fn write(&self, mb: u32) {
        let step = |label: &str, detail: String, state| UpdateStepView {
            label: label.into(),
            detail,
            state,
        };
        self.screen.set_update(&UpdateView {
            state: "Installing 9.9.9".into(),
            busy: true,
            steps: vec![
                step("Download", format!("{mb} of 44 MB"), "now"),
                step("Check", String::new(), "todo"),
                step("Install", String::new(), "todo"),
            ],
            progress: mb as f32 / 44.0,
            ..Default::default()
        });
    }

    /// A round of the loop: what it drew.
    fn round(&mut self) -> Option<PhysicalRegion> {
        self.now.set(self.now.get() + LOOP);
        slint::platform::update_timers_and_animations();
        draw(&self.window, &mut self.out)
    }

    /// Where the sign is: what is drawn when nothing else changes.
    fn sign(&mut self) -> Area {
        let r = (0..10)
            .find_map(|_| self.round())
            .expect("the sign does not turn");
        let (at, size) = (r.bounding_box_origin(), r.bounding_box_size());
        (
            at.x as usize,
            at.y as usize,
            size.width as usize,
            size.height as usize,
        )
    }

    /// Which way the sign points (degrees, clockwise, modulo half a turn: its two halves are alike): the
    /// second harmonic of its ink around the centre.
    fn angle(&mut self, (x, y, w, h): Area) -> f64 {
        let (cx, cy) = (x as f64 + w as f64 / 2.0, y as f64 + h as f64 / 2.0);
        let stride = self.stride;
        let back = self.out.back();
        let ground = back[y * stride + x].g as f64;
        let (mut re, mut im) = (0.0, 0.0);
        for j in y..y + h {
            for i in x..x + w {
                let ink = back[j * stride + i].g as f64 - ground;
                let a = 2.0 * (j as f64 + 0.5 - cy).atan2(i as f64 + 0.5 - cx);
                re += ink * a.cos();
                im += ink * a.sin();
            }
        }
        im.atan2(re).to_degrees() / 2.0
    }

    /// The whole panel as a renderer with nothing kept from before draws it. The next round draws it
    /// all too.
    fn drawn_whole(&mut self) -> Vec<Bgrx> {
        let mut full = vec![Bgrx::BLACK; self.out.back().len()];
        let (rotation, stride) = (self.out.rendering_rotation(), self.stride);
        self.window.request_redraw();
        self.window.draw_if_needed(|renderer| {
            renderer.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
            renderer.set_rendering_rotation(rotation);
            renderer.render(&mut full, stride);
        });
        full
    }
}

/// From one angle to the next, the short way (they are modulo half a turn).
fn turned(from: f64, to: f64) -> f64 {
    (to - from + 90.0).rem_euclid(180.0) - 90.0
}

fn drawn(region: &PhysicalRegion) -> u32 {
    region.iter().map(|(_, s)| s.width * s.height).sum()
}

/// Three seconds of the page, written again every second: the steps of the sign (degrees).
fn steps_of(page: &mut Page) -> Vec<f64> {
    let sign = page.sign();
    let mut last = page.angle(sign);
    let mut steps = Vec::new();
    for n in 1..=150 {
        if n % 50 == 0 {
            page.write(n / 50);
        }
        if page.round().is_some() {
            let angle = page.angle(sign);
            steps.push(turned(last, angle));
            last = angle;
        }
    }
    steps
}

/// The angle is read on a picture some 17 pixels wide.
const READING: f64 = 3.0;

fn even(steps: &[f64], most: f64) {
    for (n, s) in steps.iter().enumerate() {
        assert!(
            (-READING..most + READING).contains(s),
            "step {n} is of {s:.0} degrees: {steps:.0?}"
        );
    }
    // 1.4 s a turn.
    let (all, wanted) = (steps.iter().sum::<f64>(), 3000.0 / 1400.0 * 360.0);
    assert!((all - wanted).abs() < 25.0, "{all:.0} degrees in 3 s");
}

/// It went half way round, then back to where it started, every second: the page's rows were made
/// again each time the page was written, and the sign counted its steps from its own birth.
#[test]
fn it_turns_all_the_way_round_while_the_page_is_written_again() {
    let mut page = Page::open((960, 480), 90);
    let steps = steps_of(&mut page);
    even(&steps, 15.0);
    // One in 33 ms; these rounds of 20 ms make it 40.
    assert!(steps.len() >= 74, "{} steps in 3 s", steps.len());
}

/// With the GPU, at every frame, as smooth after forty days.
#[test]
fn it_follows_every_frame_with_the_gpu() {
    let mut page = Page::open((1280, 800), 0);
    page.screen.global::<sw::Motion>().set_every_frame(true);
    let steps = steps_of(&mut page);
    assert_eq!(steps.len(), 150);
    even(&steps, 20.0 / 1400.0 * 360.0);
}

/// Between two steps only the sign is drawn, nothing of the one before stays, and a page written
/// again as it is draws nothing more.
#[test]
fn only_the_sign_is_drawn() {
    // The same rounds twice, each with its own Slint: as the panel gets them, and every one of them
    // drawn whole.
    let rounds = |rotation, whole: bool| {
        let run = move || {
            let mut page = Page::open((960, 480), rotation);
            let (_, _, w, h) = page.sign();
            assert!(w <= 18 && h <= 18, "{w}x{h}");
            let mut pictures = Vec::new();
            for n in 0..45 {
                if n % 10 == 0 {
                    page.write(0);
                }
                let region = page.round();
                if whole {
                    pictures.push(page.drawn_whole());
                } else {
                    let area = region.as_ref().map_or(0, drawn);
                    assert!(area <= (w * h) as u32, "round {n}: {region:?}");
                    pictures.push(page.out.back().to_vec());
                }
            }
            pictures
        };
        std::thread::spawn(run).join().unwrap()
    };
    for rotation in [0, 90, 270] {
        let (got, wanted) = (rounds(rotation, false), rounds(rotation, true));
        for (n, (got, wanted)) in got.iter().zip(&wanted).enumerate() {
            let old = got.iter().zip(wanted).filter(|(a, b)| a != b).count();
            assert_eq!(old, 0, "pixels of before at {rotation} degrees, round {n}");
        }
        assert!(wanted[0] != wanted[44], "it turned");
    }
}

/// The golden screenshots: always the same picture.
#[test]
fn it_stands_still_when_asked() {
    let mut page = Page::open((960, 480), 0);
    Screen::set_still(&page.screen, true);
    page.round();
    assert!((0..50).all(|_| page.round().is_none()));
}

#[test]
fn a_list_as_long_keeps_its_rows() {
    let shown = ModelRc::new(VecModel::from(vec![1, 2, 3]));
    assert!(rewrite(&shown, vec![1, 5, 3]).is_none());
    assert_eq!(shown.iter().collect::<Vec<_>>(), [1, 5, 3]);
    let new = rewrite(&shown, vec![7]).expect("another list");
    assert_eq!(new.iter().collect::<Vec<_>>(), [7]);
}
