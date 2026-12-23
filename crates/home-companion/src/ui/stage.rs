// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Where a pose and its frames stand on the stage (the left third of the screen). Every pose is
//! drawn as tall as the character, its crop centred: a figure alone fits. A scene that is wider
//! than the stage (a deck chair under its umbrella, open arms) would be cut by the screen's edge
//! and run under the desk: it is drawn smaller, whole, standing on the same floor.

use character::{Crop, Rgb};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// Free on each side of a scene that had to be fitted.
const MARGIN: f32 = 8.0;

/// The stage: it starts at x 0, the character centred on it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stage {
    pub width: f32,
    /// The top and the height of a pose drawn as tall as the character.
    pub top: f32,
    pub height: f32,
}

/// The crop's top left corner on screen, and screen pixels per picture pixel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub left: f32,
    pub top: f32,
    pub scale: f32,
}

impl Place {
    /// A box of the pose pictures (x0, y0, x1, y1) on screen: x, y, width, height.
    pub fn rect(&self, crop: Crop, [x0, y0, x1, y1]: [f32; 4]) -> (f32, f32, f32, f32) {
        (
            self.left + (x0 - crop.x0 as f32) * self.scale,
            self.top + (y0 - crop.y0 as f32) * self.scale,
            (x1 - x0) * self.scale,
            (y1 - y0) * self.scale,
        )
    }
}

/// Places a pose cut at `crop`; `figure` = the box of what is drawn in it, in the pose
/// pictures' pixels.
pub fn place(s: Stage, crop: Crop, figure: Option<[f32; 4]>) -> Place {
    let scale = s.height / crop.height() as f32;
    let plain = Place {
        left: s.width / 2.0 - crop.width() as f32 * scale / 2.0,
        top: s.top,
        scale,
    };
    let Some(f) = figure else { return plain };
    let (x, y, w, h) = plain.rect(crop, f);
    if x >= 0.0 && x + w <= s.width {
        return plain;
    }
    let shrink = ((s.width - 2.0 * MARGIN) / w).min(1.0);
    let scale = scale * shrink;
    Place {
        // The figure centred, its lowest point where it was.
        left: (s.width - w * shrink) / 2.0 - (f[0] - crop.x0 as f32) * scale,
        top: y + h - (f[3] - crop.y0 as f32) * scale,
        scale,
    }
}

/// The box of what is drawn in a pose picture cut at `crop` (in the uncut picture's pixels):
/// what differs from the background.
pub fn figure(image: &Image, crop: Crop, bg: Rgb) -> Option<[f32; 4]> {
    let buf: SharedPixelBuffer<Rgba8Pixel> = image.to_rgba8()?;
    let w = buf.width() as usize;
    let far = |a: u8, b: u8| a.abs_diff(b) > 20;
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for (i, p) in buf.as_slice().iter().enumerate() {
        if p.a > 20 && (far(p.r, bg.0) || far(p.g, bg.1) || far(p.b, bg.2)) {
            let (x, y) = (i % w, i / w);
            x0 = x0.min(x);
            x1 = x1.max(x + 1);
            y0 = y0.min(y);
            y1 = y1.max(y + 1);
        }
    }
    (x1 > 0).then(|| {
        let (cx, cy) = (crop.x0 as f32, crop.y0 as f32);
        [
            cx + x0 as f32,
            cy + y0 as f32,
            cx + x1 as f32,
            cy + y1 as f32,
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAGE: Stage = Stage {
        width: 424.0,
        top: 30.0,
        height: 740.0,
    };

    #[test]
    fn a_figure_that_fits_is_not_moved() {
        let crop = Crop {
            x0: 212,
            y0: 0,
            x1: 812,
            y1: 1024,
        };
        let plain = place(STAGE, crop, None);
        assert_eq!(place(STAGE, crop, Some([345.0, 49.0, 671.0, 980.0])), plain);
        assert_eq!((plain.top, plain.scale), (30.0, 740.0 / 1024.0));
    }

    /// Every pose of the repo's character with its own frames: whole on the stage, on its floor.
    #[test]
    fn no_pose_is_cut_by_the_stage() {
        let c = character::load(&character::repo_characters().join("alfred")).unwrap();
        let mut fitted = Vec::new();
        for state in character::State::ALL {
            let (path, crop) = c.pose(state);
            let image = crate::ui::screen::load_pose(path, crop, c.background).unwrap();
            let f = figure(&image, crop, c.background)
                .unwrap_or_else(|| panic!("{state:?}: nothing drawn in {}", path.display()));
            let p = place(STAGE, crop, Some(f));
            let (x, y, w, h) = p.rect(crop, f);
            assert!(x >= -0.5 && x + w <= 424.5, "{state:?}: {x} {w}");
            let floor = 30.0 + f[3] * 740.0 / 1024.0;
            assert!((y + h - floor).abs() < 0.5, "{state:?}");
            if p.scale < 740.0 / 1024.0 {
                fitted.push(state.name());
            }
            // Its frames, whose cells have a few empty pixels around the figure. (The night's
            // are drawn with idle, in one cell with putting the cap on.)
            if state != character::State::Sleeping
                && let Some(a) = c.animation(state.name())
            {
                let (x, _, w, _) = p.rect(crop, a.rect);
                assert!(x >= -12.0 && x + w <= 436.0, "{state:?}: {x} {w}");
            }
        }
        fitted.dedup();
        fitted.sort();
        assert_eq!(fitted, ["error", "offline"]);
    }
}
