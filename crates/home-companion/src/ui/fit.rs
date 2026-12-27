// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! How the screen's layout fits a panel. The layout is 800 logical pixels high and at least 1280 wide
//! (companion.slint); a panel of another size gets a scale, and a wider one a wider desk column.

/// The layout's height, and its width on the reference panel (logical pixels).
pub const LAYOUT_W: f32 = 1280.0;
pub const LAYOUT_H: f32 = 800.0;

thread_local! {
    /// The layout's width on this screen; the screen lives on one thread (as each test's does).
    static WIDTH: std::cell::Cell<f32> = const { std::cell::Cell::new(LAYOUT_W) };
    /// See [`scale`].
    static SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
}

/// The layout's width on this screen: 1280, or more on a panel wider than 16:10.
pub fn layout_width() -> f32 {
    WIDTH.get()
}

pub fn set_layout_width(w: f32) {
    WIDTH.set(w);
}

/// The scale pictures are reduced to here (ui/picture.rs), as the software renderer draws them
/// badly at any but their own size; 1 on the reference panel, in a window and with the GPU.
pub fn scale() -> f32 {
    SCALE.get()
}

pub fn set_scale(scale: f32) {
    SCALE.set(scale);
}

/// A length of the layout in whole panel pixels (as `Fit.snap` of design/tokens.slint).
pub fn pixels(length: f32) -> u32 {
    (length * scale()).round().max(1.0) as u32
}

/// The layout on one panel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    /// Physical pixels per logical pixel.
    pub scale: f32,
    /// The window in logical pixels: `height` is 800, or more on a panel narrower than 16:10 (the
    /// layout stays at the top).
    pub width: f32,
    pub height: f32,
}

/// The layout on a landscape panel of `w` x `h` physical pixels: the largest scale at which all of
/// it is on the panel, the reference 1280x800 being exactly 1.
pub fn fit(w: u32, h: u32) -> Fit {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let mut scale = (w / LAYOUT_W).min(h / LAYOUT_H);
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
                let f = fit(w, h);
                assert_eq!(
                    ((f.width * f.scale) as u32, (f.height * f.scale) as u32),
                    (w, h)
                );
            }
        }
    }
}
