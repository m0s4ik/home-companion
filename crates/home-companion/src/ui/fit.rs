// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! How the screen's layout fits a panel. The layout is 800 logical pixels high and at least 1280 wide
//! (companion.slint); a panel of another size gets a scale, and a wider one a wider desk column.

/// The layout's height, and its width on the reference panel (logical pixels).
pub const LAYOUT_W: f32 = 1280.0;
pub const LAYOUT_H: f32 = 800.0;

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
    let scale = (w / LAYOUT_W).min(h / LAYOUT_H);
    if scale == 1.0 {
        return Fit {
            scale,
            width: w,
            height: h,
        };
    }
    // Slint cuts logical x scale to whole pixels: a hair more, or the last row and column are lost.
    Fit {
        scale,
        width: (w + 0.01) / scale,
        height: (h + 0.01) / scale,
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
}
