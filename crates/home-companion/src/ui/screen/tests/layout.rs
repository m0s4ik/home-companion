// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The two layouts on a small panel (ui/fit.rs): the window changes its scale with the page, and nobody
//! can tell from the pixels that it was ever another.

use slint::platform::software_renderer::MinimalSoftwareWindow;
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};

use super::*;
use crate::ui::platform_fb::{self, Bgrx, Output};
use crate::ui::renderer::{Kind, prepare_fb_sized};
use crate::ui::{fit, sw};

const W: usize = 960;
const H: usize = 480;
/// The stage: 254.4 of the panel's pixels.
const STAGE: usize = 254;
const FRAME: Duration = Duration::from_millis(16);

/// A small panel with the screen on it.
pub(in crate::ui::screen) struct Small {
    pub ui: Rc<Ui<sw::CompanionWindow>>,
    /// What the screen sends to the core.
    pub rx: std::sync::mpsc::Receiver<CoreEvent>,
    window: Rc<MinimalSoftwareWindow>,
    out: Output,
    dir: PathBuf,
}

impl Drop for Small {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
        fit::set_small_panel(None);
    }
}

impl Small {
    /// The picture `--state` makes, with `ui.layout`.
    pub fn demo(state: &str, layout: &str) -> Small {
        Small::made(state, layout, |_| {})
    }

    /// The same, the window touched before the screen's controller has it.
    fn made(state: &str, layout: &str, before: impl FnOnce(&sw::CompanionWindow)) -> Small {
        platform_fb::TEST_CLOCK.set(Some(Duration::ZERO));
        let size = (W as u32, H as u32);
        let mut p = prepare_fb_sized(Kind::Headless, Path::new(""), 0, size, layout).unwrap();
        let (window, out) = p.take_output();
        before(&p.screen);
        let alfred = character::load(&character::repo_characters().join("alfred")).unwrap();
        let demo = Demo::parse(state);
        assert!(demo.is_some(), "{state}");
        let name = format!("small-{state}-{layout}-{:?}", std::thread::current().id());
        let (ui, dir, rx) = headless_ui_on(p.screen, &name, alfred, false, true, demo, |_| {});
        ComponentHandle::show(&ui.screen).unwrap();
        window.set_size(out.window_size());
        let mut small = Small {
            ui,
            rx,
            window,
            out,
            dir,
        };
        small.settle();
        small
    }

    /// The home with nothing on it: small on a small panel, whatever is ready.
    fn empty_home(layout: &str) -> Small {
        let mut s = Small::demo("home", layout);
        s.empty();
        s
    }

    fn empty(&mut self) {
        Screen::set_cards(&self.ui.screen, &[]);
        self.ui.screen.home().set_widget_shown(false);
        self.settle();
    }

    /// A round of the loop, a frame later: what it drew, if anything.
    pub fn round(&mut self) -> bool {
        let now = platform_fb::TEST_CLOCK.get().unwrap();
        platform_fb::TEST_CLOCK.set(Some(now + FRAME));
        slint::platform::update_timers_and_animations();
        platform_fb::draw(&self.window, &mut self.out).is_some()
    }

    /// Until what moves is in its place (the longest is 400 ms).
    pub fn settle(&mut self) {
        for _ in 0..30 {
            self.round();
        }
    }

    pub fn picture(&mut self) -> Vec<Bgrx> {
        self.out.back().to_vec()
    }

    pub fn is_small(&self) -> bool {
        self.ui.screen.global::<sw::Layout>().get_small()
    }

    fn go(&mut self, page: &str) -> Vec<Bgrx> {
        let (was, changes) = (self.is_small(), fit::CHANGES.get());
        self.ui.screen.set_page(page);
        assert!(self.round(), "nothing drawn for {page}");
        // Once, or not at all: never there and back.
        let once = u32::from(was != self.is_small());
        assert_eq!(fit::CHANGES.get() - changes, once, "{page}");
        self.picture()
    }

    /// A finger on a pixel of the panel, by the way of a real one (ui/touch.rs, renderer.rs).
    fn finger(&self, (x, y): (f32, f32), what: impl Fn(LogicalPosition) -> WindowEvent) {
        let desk = fit::fit(W as u32, H as u32).scale;
        let (x, y) = fit::touched(x / desk, y / desk);
        self.window.dispatch_event(what(LogicalPosition::new(x, y)));
    }

    pub fn press(&self, at: (f32, f32)) {
        let button = PointerEventButton::Left;
        self.finger(at, |position| WindowEvent::PointerMoved { position });
        self.finger(at, |position| WindowEvent::PointerPressed {
            position,
            button,
        });
    }

    /// A finger already down goes to `at`, and the frame after it.
    pub fn move_to(&mut self, at: (f32, f32)) {
        self.finger(at, |position| WindowEvent::PointerMoved { position });
        self.round();
    }

    pub fn lift(&self, at: (f32, f32)) {
        let button = PointerEventButton::Left;
        self.finger(at, |position| WindowEvent::PointerReleased {
            position,
            button,
        });
    }

    /// A tap on a pixel of the panel, and the frame after it.
    pub fn tap(&mut self, x: f32, y: f32) {
        self.press((x, y));
        self.lift((x, y));
        self.round();
    }

    /// A finger from a pixel of the panel to another, without haste.
    pub fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        const STEPS: u8 = 20;
        self.press(from);
        for n in 1..=STEPS {
            let part = f32::from(n) / f32::from(STEPS);
            let at = (
                from.0 + (to.0 - from.0) * part,
                from.1 + (to.1 - from.1) * part,
            );
            self.finger(at, |position| WindowEvent::PointerMoved { position });
            self.round();
        }
        self.lift(to);
        self.round();
    }
}

/// How many pixels differ, and the box they are in.
fn differing(a: &[Bgrx], b: &[Bgrx]) -> Option<String> {
    assert_eq!(a.len(), b.len());
    let at: Vec<(usize, usize)> = (0..a.len())
        .filter(|&i| a[i] != b[i])
        .map(|i| (i % W, i / W))
        .collect();
    let (xs, ys) = (at.iter().map(|p| p.0), at.iter().map(|p| p.1));
    Some(format!(
        "{} pixels in x {}-{}, y {}-{}",
        at.len(),
        xs.clone().min()?,
        xs.max()?,
        ys.clone().min()?,
        ys.max()?
    ))
}

/// What `f` makes, with a Slint of its own.
pub(in crate::ui::screen) fn apart<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::spawn(f).join().unwrap()
}

/// A window that was at 0.6 a frame ago draws as one that was born at 1, to the pixel; and the other
/// way.
#[test]
fn a_change_of_scale_leaves_nothing_of_the_one_before() {
    let born_small = apart(|| {
        // At scale 1 before there is a page in it, and never at another.
        let mut s = Small::made("home", "small", |w| {
            let f = fit::take_layout(true).unwrap();
            assert_eq!(f.scale, 1.0);
            let window = ComponentHandle::window(w);
            window.dispatch_event(WindowEvent::ScaleFactorChanged {
                scale_factor: f.scale,
            });
            window.set_size(slint::PhysicalSize::new(W as u32, H as u32));
            w.global::<sw::Layout>().set_small(true);
            w.set_screen_size(f.width, f.height);
            Screen::set_scale(w, f.scale);
            // The demo's widget is there for a moment.
            Screen::set_cards(w, &[]);
        });
        s.empty();
        assert!(s.is_small());
        s.picture()
    });
    let born_desk = apart(|| {
        let mut s = Small::empty_home("desk");
        assert!(!fit::small_panel());
        let home = s.picture();
        (home, s.go("altro"))
    });
    let mut s = Small::empty_home("auto");
    assert!(s.is_small());
    assert_eq!(differing(&s.picture(), &born_small), None, "at the start");
    for turn in 0..3 {
        let altro = s.go("altro");
        assert!(!s.is_small());
        assert_eq!(differing(&altro, &born_desk.1), None, "to the desk, {turn}");
        let home = s.go("home");
        assert!(s.is_small());
        assert_eq!(differing(&home, &born_small), None, "to the small, {turn}");
    }
    // The two are not the same picture.
    assert!(differing(&born_small, &born_desk.0).is_some());
}

/// The character, its lamp and its props are the same pixels in the two layouts.
#[test]
fn the_character_stands_still() {
    let stage = |p: &[Bgrx]| -> Vec<Bgrx> {
        p.iter()
            .enumerate()
            .map(|(i, p)| if i % W < STAGE { *p } else { Bgrx::BLACK })
            .collect()
    };
    let cases = [
        ("home", "alone"),
        ("home", "with its props"),
        ("mic-off", "under its lamp"),
    ];
    for (state, what) in cases {
        let (small, desk) = apart(move || {
            let mut s = headless_small(state);
            s.empty();
            if what == "with its props" {
                Screen::set_dnd(&s.ui.screen, true, "Quiet");
                Screen::set_music(&s.ui.screen, Some(&MusicView::default()));
                s.settle();
            }
            assert!(s.is_small(), "{what}");
            let small = s.picture();
            let desk = s.go("altro");
            assert!(!s.is_small());
            (small, desk)
        });
        assert_eq!(differing(&stage(&small), &stage(&desk)), None, "{what}");
    }
}

/// The frames of an animation are read once, for both layouts.
#[test]
fn a_sheet_has_the_same_pixels_in_both() {
    let mut s = Small::empty_home("auto");
    let sizes = |s: &Small| -> Vec<(String, Option<(u32, u32)>)> {
        let c = &s.ui.character;
        let all = character::ANIMATIONS.iter().filter_map(|n| c.animation(n));
        all.filter(|a| a.name != "offline")
            .map(|a| (a.name.clone(), s.ui.reduced_size(a)))
            .collect()
    };
    let small = sizes(&s);
    assert!(small.iter().all(|(_, size)| size.is_some()));
    s.go("altro");
    assert_eq!(small, sizes(&s));
}

/// The first frame after a change is the one that stays.
#[test]
fn no_frame_is_wrong_at_a_change() {
    let mut s = Small::empty_home("auto");
    for page in ["altro", "home", "timers", "home", "settings", "home"] {
        let first = s.go(page);
        for n in 0..32 {
            s.round();
            assert_eq!(
                differing(&s.picture(), &first),
                None,
                "{page}, {n} frames later"
            );
        }
    }
}

/// What comes in over the home (the board, the control center) is from its first frame to its last what it
/// is with the desk layout alone: in from out of the screen, and out with the desk's home under it.
#[test]
fn the_board_and_the_control_center_come_in_and_go() {
    /// The first frame and the last of each way.
    fn frames(s: &mut Small) -> Vec<(&'static str, Vec<Bgrx>)> {
        let mut all = Vec::new();
        let set = |s: &Small, board: bool, on: bool| {
            if board {
                s.ui.screen.set_page(if on { "board" } else { "home" });
            } else {
                s.ui.screen.control().set_control_open(on);
            }
        };
        for board in [true, false] {
            let what = if board { "board" } else { "control center" };
            set(s, board, true);
            s.round();
            assert!(!s.is_small(), "{what}");
            all.push((what, s.picture()));
            s.settle();
            all.push((what, s.picture()));
            set(s, board, false);
            s.round();
            assert!(!s.is_small(), "{what}, on its way out");
            all.push((what, s.picture()));
            s.settle();
        }
        all
    }
    let desk = apart(|| frames(&mut Small::empty_home("desk")));
    let mut s = Small::empty_home("auto");
    let home = s.picture();
    for (n, (got, wanted)) in frames(&mut s).iter().zip(&desk).enumerate() {
        assert_eq!(differing(&got.1, &wanted.1), None, "{}, {n}", got.0);
    }
    assert!(s.is_small());
    assert_eq!(differing(&s.picture(), &home), None, "gone");
}

/// A finger finds what it sees, in both layouts and across a change.
#[test]
fn a_finger_finds_what_it_sees() {
    let mut s = Small::empty_home("auto");
    let page = |s: &Small| s.ui.screen.get_page();
    // More, the last of the actions; then the arrow back of the page, drawn at 0.6.
    s.tap(872.0, 400.0);
    assert_eq!(page(&s), "altro");
    assert!(!s.is_small());
    s.tap(264.0, 40.0);
    assert_eq!(page(&s), "home");
    assert!(s.is_small());
    // The page changes under a finger: its lift is nobody's, the next tap is whole.
    s.press((872.0, 400.0));
    s.go("altro");
    s.lift((872.0, 400.0));
    s.round();
    assert_eq!(page(&s), "altro");
    s.tap(264.0, 40.0);
    assert_eq!(page(&s), "home");
    // The pull down from the top, over the contents.
    s.press((500.0, 10.0));
    s.finger((500.0, 90.0), |position| WindowEvent::PointerMoved {
        position,
    });
    s.round();
    assert!(s.ui.screen.get_control_open());
}

/// `[ui] layout`, and a panel that is not small.
#[test]
fn the_layout_can_be_chosen() {
    for (layout, small) in [("auto", true), ("small", true), ("desk", false)] {
        let drawn = apart(move || Small::empty_home(layout).is_small());
        assert_eq!(drawn, small, "{layout}");
    }
    let (ui, dir) = headless_demo("home");
    assert!(!fit::small_panel());
    assert!(!ui.screen.apply_layout(true));
    assert!(!ui.screen.get_small_wanted());
    let _ = std::fs::remove_dir_all(dir);
}

/// The compact home's four cards have no room on a small panel.
#[test]
fn no_compact_home_on_a_small_panel() {
    let s = Small::empty_home("auto");
    s.ui.home_compact.set(true);
    s.ui.screen.set_home_compact(true);
    assert!(!s.ui.screen.global::<sw::Grid>().get_compact());
    assert_eq!(s.ui.max_cards(), cards::MAX_CARDS);
}
