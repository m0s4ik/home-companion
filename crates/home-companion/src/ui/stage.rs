// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Where a pose and its frames stand on the stage (the left third of the screen). Every pose is
//! drawn as tall as the character, its crop centred: a figure alone fits. A scene that is wider
//! than the stage (a deck chair under its umbrella, open arms) would be cut by the screen's edge
//! and run under the desk. One that stays on screen gets a wider stage, the desk column making
//! room for it ([`place_wide`]); one that lasts a moment is drawn smaller, whole, standing on the
//! same floor ([`place`]).

use character::{Crop, Rgb, State};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// Free on each side of a scene that had to be fitted, for a character [`TALL`].
const MARGIN: f32 = 8.0;
/// The character on the desk layout; the small one's is smaller, its margins with it.
const TALL: f32 = 740.0;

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

impl Stage {
    fn margin(&self) -> f32 {
        MARGIN * self.height / TALL
    }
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

/// What is drawn in a pose picture, in its (uncut) pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Figure {
    /// Its box: x0, y0, x1, y1.
    pub bounds: [f32; 4],
    /// Its right edge on each row of the box, from the top (None: an empty row).
    pub right: Vec<Option<f32>>,
}

/// How far right a scene on the wide stage may reach: `beside` the desk's column down to y
/// `split`, `below` it from there (the first action; the band's left is free).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Room {
    pub beside: f32,
    pub split: f32,
    pub below: f32,
}

/// A scene on the wide stage: its place on the home, and on the pages, whose content fills the
/// column to the bottom, how much smaller it is (from its left edge and its floor).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wide {
    pub place: Place,
    pub page_scale: f32,
    pub left: f32,
    pub floor: f32,
}

/// A pose that may stay for long. The others last a conversation, or a ringing timer.
pub fn rests(state: State) -> bool {
    !matches!(
        state,
        State::Listening | State::Thinking | State::Speaking | State::Error | State::TimerFinished
    )
}

/// Places a scene wider than the stage on the wide one: from the left edge, on its floor, as
/// tall as the character's other poses, or as large as its outline leaves the desk free. None:
/// it fits the stage as it is.
pub fn place_wide(s: Stage, crop: Crop, figure: &Figure, room: Room) -> Option<Wide> {
    let plain = place(s, crop, None);
    let f = figure.bounds;
    let (x, y, w, h) = plain.rect(crop, f);
    if x >= 0.0 && x + w <= s.width {
        return None;
    }
    let floor = y + h;
    let at = |scale: f32| Place {
        left: s.margin() - (f[0] - crop.x0 as f32) * scale,
        top: floor - (f[3] - crop.y0 as f32) * scale,
        scale,
    };
    let clear = |p: &Place, room: Room| {
        figure.right.iter().enumerate().all(|(i, right)| {
            let Some(right) = right else { return true };
            let row = f[1] + i as f32;
            let (x, y, w, _) = p.rect(crop, [f[0], row, *right, row + 1.0]);
            let limit = if y < room.split {
                room.beside
            } else {
                room.below
            };
            x + w <= limit
        })
    };
    // By half a hundredth, down to half its size.
    let largest = |room: Room| {
        (0..=100)
            .map(|step| at(plain.scale * (1.0 - step as f32 / 200.0)))
            .find(|p| clear(p, room))
    };
    let home = largest(room)?;
    let page = largest(Room {
        below: room.beside,
        ..room
    })?;
    Some(Wide {
        place: home,
        page_scale: page.scale / home.scale,
        left: s.margin(),
        floor,
    })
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
    let shrink = ((s.width - 2.0 * s.margin()) / w).min(1.0);
    let scale = scale * shrink;
    Place {
        // The figure centred, its lowest point where it was.
        left: (s.width - w * shrink) / 2.0 - (f[0] - crop.x0 as f32) * scale,
        top: y + h - (f[3] - crop.y0 as f32) * scale,
        scale,
    }
}

/// What is drawn in a pose picture cut at `crop`: what differs from the background.
pub fn figure(image: &Image, crop: Crop, bg: Rgb) -> Option<Figure> {
    let buf: SharedPixelBuffer<Rgba8Pixel> = image.to_rgba8()?;
    let w = buf.width() as usize;
    let far = |a: u8, b: u8| a.abs_diff(b) > 20;
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    let mut right = vec![None; buf.height() as usize];
    for (i, p) in buf.as_slice().iter().enumerate() {
        if p.a > 20 && (far(p.r, bg.0) || far(p.g, bg.1) || far(p.b, bg.2)) {
            let (x, y) = (i % w, i / w);
            x0 = x0.min(x);
            x1 = x1.max(x + 1);
            y0 = y0.min(y);
            y1 = y1.max(y + 1);
            right[y] = Some((crop.x0 as usize + x + 1) as f32);
        }
    }
    (x1 > 0).then(|| {
        let (cx, cy) = (crop.x0 as f32, crop.y0 as f32);
        Figure {
            bounds: [
                cx + x0 as f32,
                cy + y0 as f32,
                cx + x1 as f32,
                cy + y1 as f32,
            ],
            right: right[y0..y1].to_vec(),
        }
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
    const ROOM: Room = Room {
        beside: 464.0,
        split: 608.0,
        below: 556.0,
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
        let mut wide_percent = Vec::new();
        for state in character::State::ALL {
            let (path, crop) = c.pose(state);
            let image = crate::ui::screen::load_pose(path, crop, c.background).unwrap();
            let f = figure(&image, crop, c.background)
                .unwrap_or_else(|| panic!("{state:?}: nothing drawn in {}", path.display()));
            let outline = f;
            let f = outline.bounds;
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
            // On the wide stage: a scene only, whole, clear of the desk.
            let wide = place_wide(STAGE, crop, &outline, ROOM);
            assert_eq!(wide.is_some(), p.scale < 740.0 / 1024.0, "{state:?}");
            if let Some(wide) = wide.filter(|_| rests(state)) {
                let p = wide.place;
                let (x, y, w, h) = p.rect(crop, f);
                assert!(x >= 0.0 && x + w <= ROOM.below, "{state:?}: {x} {w}");
                assert!((y + h - floor).abs() < 0.5, "{state:?}");
                assert!(x + w * wide.page_scale <= ROOM.beside, "{state:?}");
                wide_percent.push((state.name(), (p.scale * 102400.0 / 740.0).round()));
            }
        }
        fitted.dedup();
        fitted.sort();
        assert_eq!(fitted, ["error", "offline"]);
        // The deck chair at the scale of every other pose.
        assert_eq!(wide_percent, [("offline", 100.0)]);
    }

    /// What sticks out beside the desk's column makes the scene smaller; under it, where only
    /// the actions stand, it does not.
    #[test]
    fn a_wide_scene_leaves_the_desk_free() {
        let crop = Crop {
            x0: 0,
            y0: 0,
            x1: 1024,
            y1: 1024,
        };
        let scene = |wide_from: usize| Figure {
            bounds: [100.0, 0.0, 800.0, 1000.0],
            right: (0..1000)
                .map(|y| Some(if y >= wide_from { 800.0 } else { 600.0 }))
                .collect(),
        };
        let s = 740.0 / 1024.0;
        let wide = place_wide(STAGE, crop, &scene(900), ROOM).unwrap();
        let p = wide.place;
        assert_eq!((p.scale, p.left), (s, 8.0 - 100.0 * s));
        // On a page that fills the column it does.
        assert!(8.0 + 700.0 * p.scale * wide.page_scale <= ROOM.beside);
        let wide = place_wide(STAGE, crop, &scene(300), ROOM).unwrap();
        assert_eq!(wide.page_scale, 1.0);
        let p = wide.place;
        assert!(p.scale < s && 8.0 + 700.0 * p.scale <= ROOM.beside);
        assert!((p.top + 1000.0 * p.scale - (30.0 + 1000.0 * s)).abs() < 0.01);
    }
}
