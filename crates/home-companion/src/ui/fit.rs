// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! How the screen's layouts fit a panel. There are two (ui/companion.slint): the desk, 800 logical pixels
//! high and at least 1280 wide, and the small one, for low and wide panels, 480 high and at least 960
//! wide. A panel of another size gets a scale, and a wider one a wider column. On a small panel a page
//! that has no small layout yet is drawn with the desk's, scaled: the scale of the window follows what is
//! on screen (`small-wanted` of companion.slint, [`super::Screen::apply_layout`]).

use std::cell::Cell;

/// The desk layout's height, and its width on the reference panel (logical pixels).
pub const LAYOUT_W: f32 = 1280.0;
pub const LAYOUT_H: f32 = 800.0;
/// The same of the small layout (the first Echo Show 5's own pixels).
pub const SMALL_W: f32 = 960.0;
pub const SMALL_H: f32 = 480.0;

/// What the small layout's column leaves free: the stage on its left, the actions on its right
/// (`Grid.col-x`, `col-width` of design/tokens.slint).
const SMALL_BESIDE: f32 = 256.0 + 160.0;

thread_local! {
    /// The desk layout's width on this screen; the screen lives on one thread (as each test's does).
    static WIDTH: Cell<f32> = const { Cell::new(LAYOUT_W) };
    /// See [`scale`].
    static SCALE: Cell<f32> = const { Cell::new(1.0) };
    /// See [`small_panel`]: its size in pixels.
    static SMALL: Cell<Option<(u32, u32)>> = const { Cell::new(None) };
    /// The small layout is the one drawn now.
    static SMALL_NOW: Cell<bool> = const { Cell::new(false) };
}

#[cfg(test)]
thread_local! {
    /// How many times the layout changed.
    pub static CHANGES: Cell<u32> = const { Cell::new(0) };
}

/// The desk layout's width on this screen: 1280, or more on a panel wider than 16:10. The same while
/// the small layout is drawn: who asks (the board, the trends, Home Assistant's view) has the desk's only.
pub fn layout_width() -> f32 {
    WIDTH.get()
}

pub fn set_layout_width(w: f32) {
    WIDTH.set(w);
}

/// The width of the column everything but the character is in, as it is drawn now (`Grid.col-width`).
pub fn column_width() -> f32 {
    match SMALL.get() {
        Some((w, h)) if SMALL_NOW.get() => fit_small(w, h).width - SMALL_BESIDE,
        _ => layout_width() - 472.0,
    }
}

/// The scale pictures are reduced to here (ui/picture.rs), as the software renderer draws them
/// badly at any but their own size; 1 on the reference panel, in a window and with the GPU.
pub fn scale() -> f32 {
    SCALE.get()
}

pub fn set_scale(scale: f32) {
    SCALE.set(scale);
}

/// The panel takes the small layout, page by page ([`choose`]). It never changes while the body runs.
pub fn small_panel() -> bool {
    SMALL.get().is_some()
}

/// The small layout is the one drawn now.
pub fn small_now() -> bool {
    SMALL_NOW.get()
}

/// This screen's panel is a small one, of `w` x `h` pixels (None: it is not).
pub fn set_small_panel(size: Option<(u32, u32)>) {
    SMALL.set(size);
    SMALL_NOW.set(false);
}

/// The layout drawn from now on; how it fits the panel. None: not a small panel.
pub fn take_layout(small: bool) -> Option<Fit> {
    let (w, h) = SMALL.get()?;
    SMALL_NOW.set(small);
    #[cfg(test)]
    CHANGES.set(CHANGES.get() + 1);
    let f = if small { fit_small(w, h) } else { fit(w, h) };
    set_scale(f.scale);
    Some(f)
}

/// Pictures are asked for at the size they have on the panel, also at scale 1 (`Fit.resample`).
pub fn resample() -> bool {
    small_panel()
}

/// A touch as the panel's reader sends it (ui/touch.rs: in the desk layout's pixels, the ones the screen
/// starts with), in the pixels of the layout drawn now.
pub fn touched(x: f32, y: f32) -> (f32, f32) {
    match SMALL.get() {
        Some((w, h)) if SMALL_NOW.get() => {
            let k = fit(w, h).scale / fit_small(w, h).scale;
            (x * k, y * k)
        }
        _ => (x, y),
    }
}

/// A length of the layout in whole panel pixels (as `Fit.snap` of design/tokens.slint).
pub fn pixels(length: f32) -> u32 {
    (length * scale()).round().max(1.0) as u32
}

/// A layout on one panel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    /// Physical pixels per logical pixel.
    pub scale: f32,
    /// The window in logical pixels: `height` is the layout's, or more on a panel narrower than it
    /// (the layout stays at the top).
    pub width: f32,
    pub height: f32,
}

/// The desk layout on a landscape panel of `w` x `h` physical pixels: the largest scale at which all of
/// it is on the panel, the reference 1280x800 being exactly 1.
pub fn fit(w: u32, h: u32) -> Fit {
    fit_of((LAYOUT_W, LAYOUT_H), w, h)
}

/// The same of the small layout, 960x480 being exactly 1.
pub fn fit_small(w: u32, h: u32) -> Fit {
    fit_of((SMALL_W, SMALL_H), w, h)
}

/// Whether the small layout is the one for this panel: the one whose scale is nearer to 1 (the layouts'
/// sizes are for the eye and the finger: the nearer to 1, the nearer to what they were drawn for). Never
/// on a panel that cannot have it ([`may_be_small`]).
pub fn choose(w: u32, h: u32) -> bool {
    let far = |f: Fit| f.scale.ln().abs();
    may_be_small(w, h) && far(fit_small(w, h)) < far(fit(w, h))
}

/// Whether a panel may have the small layout at all: at least twice as wide as high. There the height
/// gives both layouts their scale, and the desk's is 0.6 of the small one's: the 0.6 of design/tokens.slint
/// and state/stage.slint, by which the character stays where it is from a page to the next.
pub fn may_be_small(w: u32, h: u32) -> bool {
    w >= 2 * h
}

fn fit_of((layout_w, layout_h): (f32, f32), w: u32, h: u32) -> Fit {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let mut scale = (w / layout_w).min(h / layout_h);
    // Slint cuts logical size x scale to whole pixels: with a scale that does not come back to the
    // panel's size (960 / 0.6 x 0.6 = 959.99994) the last column or row is never drawn. One of the
    // next few numbers does.
    for _ in 0..64 {
        if (w / scale * scale) as u32 == w as u32 && (h / scale * scale) as u32 == h as u32 {
            break;
        }
        scale = f32::from_bits(scale.to_bits() + 1);
    }
    Fit {
        scale,
        width: w / scale,
        height: h / scale,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panels() {
        let same = |w, h, scale: f32, lw: f32, lh: f32| {
            let f = fit(w, h);
            assert!((f.scale - scale).abs() < 1e-4, "{f:?}");
            assert!((f.width - lw).abs() < 0.05, "{f:?}");
            assert!((f.height - lh).abs() < 0.05, "{f:?}");
        };
        // The ThinkSmart View: nothing changes.
        assert_eq!(
            fit(1280, 800),
            Fit {
                scale: 1.0,
                width: 1280.0,
                height: 800.0
            }
        );
        // The first Echo Show 5: smaller, and wider than 16:10.
        same(960, 480, 0.6, 1600.0, 800.0);
        same(1920, 1200, 1.5, 1280.0, 800.0);
        // Narrower than 16:10: the width decides.
        same(1024, 768, 0.8, 1280.0, 960.0);
    }

    #[test]
    fn the_layout_of_a_panel() {
        // The Echo Show 5 at its own pixels, and panels near it.
        for (w, h) in [(960, 480), (1024, 480), (1024, 500), (1280, 480)] {
            assert!(choose(w, h), "{w}x{h}");
            // The character's size is the same in both.
            let (desk, small) = (fit(w, h).scale, fit_small(w, h).scale);
            assert!((desk - 0.6 * small).abs() < 1e-4, "{w}x{h}");
        }
        let desk = [(1280, 800), (1920, 1200), (1280, 720), (1024, 768)];
        for (w, h) in desk.into_iter().chain([(800, 480), (1024, 600)]) {
            assert!(!choose(w, h), "{w}x{h}");
        }
        assert_eq!(
            fit_small(960, 480),
            Fit {
                scale: 1.0,
                width: 960.0,
                height: 480.0
            }
        );
    }

    #[test]
    fn a_small_panel_changes_layout() {
        assert_eq!((take_layout(true), resample()), (None, false));
        set_small_panel(Some((960, 480)));
        set_layout_width(1600.0);
        assert!((take_layout(false).unwrap().scale - 0.6).abs() < 1e-4);
        assert_eq!(touched(1000.0, 500.0), (1000.0, 500.0));
        assert_eq!(column_width(), 1128.0);
        assert_eq!(take_layout(true).unwrap().scale, 1.0);
        assert_eq!(
            (scale(), column_width(), layout_width()),
            (1.0, 544.0, 1600.0)
        );
        let (x, y) = touched(1000.0, 500.0);
        assert!((x - 600.0).abs() < 0.01 && (y - 300.0).abs() < 0.01);
        set_small_panel(None);
        set_layout_width(LAYOUT_W);
        assert_eq!(touched(1000.0, 500.0), (1000.0, 500.0));
    }

    #[test]
    fn lengths_in_whole_pixels() {
        assert_eq!((pixels(264.0), pixels(0.2)), (264, 1));
        set_scale(0.6);
        assert_eq!((pixels(264.0), pixels(96.0)), (158, 58));
        set_scale(1.0);
    }

    /// Every pixel of the panel is drawn: the size survives Slint's way to logical pixels and back.
    #[test]
    fn whole_panel() {
        for w in (320..=2560).step_by(8) {
            for h in (240..=1600).step_by(8) {
                let small = choose(w, h).then(|| fit_small(w, h));
                for f in [Some(fit(w, h)), small].into_iter().flatten() {
                    assert_eq!(
                        ((f.width * f.scale) as u32, (f.height * f.scale) as u32),
                        (w, h)
                    );
                }
            }
        }
    }
}
