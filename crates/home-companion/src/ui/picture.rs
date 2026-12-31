// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Pictures at the exact size they have on the panel. Slint's software renderer reduces a picture
//! by taking one pixel of every few (stair-stepped edges), so where the layout is scaled
//! (ui/fit.rs: the Echo Show, 0.6) each picture is reduced here once, averaging, and drawn 1:1.
//! On the reference panel, and with the GPU, nothing here is used.

use character::{Delta, Run, Sheet};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// Reduced pictures kept: the poses of a conversation, the props, a cover's sizes.
const KEEP: usize = 8;
/// The bits of a weight; those of a pixel's row are cut to 16 before its columns are summed.
const DOWN: u32 = 12;
const ACROSS: u32 = 14;

/// What a target pixel takes from the source along one axis: from which pixel, how much of each.
struct Share {
    from: usize,
    parts: Vec<u32>,
}

/// `to` target pixels over `len` source pixels from `start`, each the average of what it covers;
/// a pixel's parts sum to exactly 1 << `bits`, so a flat colour stays the same.
fn shares(source: usize, start: f64, len: f64, to: usize, bits: u32) -> Vec<Share> {
    let one = 1i64 << bits;
    let step = len / to as f64;
    let last = source.saturating_sub(1);
    (0..to)
        .map(|i| {
            let (a, b) = (start + i as f64 * step, start + (i + 1) as f64 * step);
            let from = (a.floor().max(0.0) as usize).min(last);
            let end = ((b - 1e-9).floor().max(0.0) as usize).clamp(from, last);
            let mut parts: Vec<i64> = (from..=end)
                .map(|p| {
                    let part = (b.min(p as f64 + 1.0) - a.max(p as f64)).max(0.0) / step;
                    (part * one as f64).round() as i64
                })
                .collect();
            let missing = one - parts.iter().sum::<i64>();
            let most = (0..parts.len()).max_by_key(|&i| parts[i]).unwrap_or(0);
            parts[most] += missing;
            Share {
                from,
                parts: parts.into_iter().map(|p| p.max(0) as u32).collect(),
            }
        })
        .collect()
}

/// A reduction from one size to another, used for a picture or for every frame of a sheet.
struct Reducer {
    /// Source pixels a row.
    stride: usize,
    across: Vec<Share>,
    down: Vec<Share>,
    row: Vec<u32>,
}

impl Reducer {
    /// All of a `sw` x `sh` picture on `w` x `h` pixels.
    fn new((sw, sh): (usize, usize), (w, h): (usize, usize)) -> Reducer {
        Reducer {
            stride: sw,
            across: shares(sw, 0.0, sw as f64, w, ACROSS),
            down: shares(sh, 0.0, sh as f64, h, DOWN),
            row: vec![0; sw * 4],
        }
    }

    /// As `new`, the picture cut at the sides or above and below to the target's shape
    /// (`image-fit: cover`).
    fn cover((sw, sh): (usize, usize), (w, h): (usize, usize)) -> Reducer {
        let k = (w as f64 / sw as f64).max(h as f64 / sh as f64);
        let (cw, ch) = (w as f64 / k, h as f64 / k);
        Reducer {
            stride: sw,
            across: shares(sw, (sw as f64 - cw) / 2.0, cw, w, ACROSS),
            down: shares(sh, (sh as f64 - ch) / 2.0, ch, h, DOWN),
            row: vec![0; sw * 4],
        }
    }

    /// The target pixels of columns `xs` and rows `ys`, into `out` (RGBA, the whole target).
    fn draw(
        &mut self,
        src: &[u8],
        out: &mut [u8],
        xs: std::ops::Range<usize>,
        ys: std::ops::Range<usize>,
    ) {
        if xs.is_empty() {
            return;
        }
        let width = self.across.len();
        let left = self.across[xs.start].from;
        let last = &self.across[xs.end - 1];
        let right = last.from + last.parts.len();
        for y in ys {
            let row = &mut self.row[left * 4..right * 4];
            row.fill(0);
            let share = &self.down[y];
            for (i, &k) in share.parts.iter().enumerate() {
                let at = (share.from + i) * self.stride;
                let line = src[(at + left) * 4..(at + right) * 4].chunks_exact(4);
                // Colours by their alpha: what is transparent has none to give.
                for (o, p) in row.chunks_exact_mut(4).zip(line) {
                    let a = p[3] as u32 * k;
                    o[0] += p[0] as u32 * a;
                    o[1] += p[1] as u32 * a;
                    o[2] += p[2] as u32 * a;
                    o[3] += 255 * a;
                }
            }
            for x in xs.clone() {
                let share = &self.across[x];
                let from = (share.from - left) * 4;
                let mut sum = [0u32; 4];
                let row = &row[from..from + share.parts.len() * 4];
                for (p, &k) in row.chunks_exact(4).zip(&share.parts) {
                    for c in 0..4 {
                        sum[c] += (p[c] >> DOWN) * k;
                    }
                }
                let o = &mut out[(y * width + x) * 4..][..4];
                const FULL: u32 = (255 * 255) << ACROSS;
                const ONE: u32 = 255 << ACROSS;
                if sum[3] == FULL {
                    for c in 0..3 {
                        o[c] = ((sum[c] + ONE / 2) / ONE) as u8;
                    }
                    o[3] = 255;
                } else if sum[3] == 0 {
                    o.fill(0);
                } else {
                    let a = sum[3] as u64;
                    for c in 0..3 {
                        o[c] = ((sum[c] as u64 * 255 + a / 2) / a).min(255) as u8;
                    }
                    o[3] = ((sum[3] + ONE / 2) / ONE) as u8;
                }
            }
        }
    }
}

/// How much of pixel (x, y) is inside a `w` x `h` rectangle with corners of radius `r`.
fn inside(x: usize, y: usize, (w, h): (usize, usize), r: f32) -> f32 {
    let off = |at: usize, len: usize| {
        let at = at as f32 + 0.5;
        (r - at).max(at - (len as f32 - r)).max(0.0)
    };
    let (dx, dy) = (off(x, w), off(y, h));
    if dx == 0.0 || dy == 0.0 {
        return 1.0;
    }
    (r + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0)
}

/// `src` covering `size` pixels, its corners rounded by `radius` (the software renderer cuts
/// pictures to a rectangle only).
fn reduce(
    src: &SharedPixelBuffer<Rgba8Pixel>,
    size: (usize, usize),
    radius: f32,
) -> SharedPixelBuffer<Rgba8Pixel> {
    let from = (src.width() as usize, src.height() as usize);
    reduce_rgba(src.as_bytes(), from, size, radius)
}

/// The same of `from` pixels (RGBA, row after row) that are in no Slint buffer.
pub(super) fn reduce_rgba(
    src: &[u8],
    from: (usize, usize),
    size: (usize, usize),
    radius: f32,
) -> SharedPixelBuffer<Rgba8Pixel> {
    let (w, h) = size;
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
    Reducer::cover(from, size).draw(src, out.make_mut_bytes(), 0..w, 0..h);
    if radius > 0.0 {
        let r = radius.min(w as f32 / 2.0).min(h as f32 / 2.0);
        for (i, p) in out.make_mut_slice().iter_mut().enumerate() {
            let k = inside(i % w, i / w, size, r);
            if k < 1.0 {
                p.a = (p.a as f32 * k).round() as u8;
            }
        }
    }
    out
}

struct Kept {
    /// Kept too: its address says which picture it is.
    source: SharedPixelBuffer<Rgba8Pixel>,
    size: (usize, usize),
    radius: f32,
    image: Image,
}

/// The screen's reduced pictures, the last used last.
#[derive(Default)]
pub struct Pictures(Vec<Kept>);

impl Pictures {
    /// `image` on `w` x `h` panel pixels; `keep`: it will be asked for again (a pose, not one
    /// frame of an animation).
    pub fn get(&mut self, image: Image, w: i32, h: i32, radius: f32, keep: bool) -> Image {
        // Larger than any panel: not a size.
        if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) {
            return image;
        }
        let from = image.size();
        let size = (w as usize, h as usize);
        if from.width == 0 || from.height == 0 {
            return image;
        }
        if radius <= 0.0 && (from.width as i32, from.height as i32) == (w, h) {
            return image;
        }
        let Some(source) = image.to_rgba8() else {
            return image;
        };
        let at = source.as_slice().as_ptr();
        if let Some(i) = self.0.iter().position(|k| {
            k.source.as_slice().as_ptr() == at && k.size == size && k.radius == radius
        }) {
            let k = self.0.remove(i);
            let image = k.image.clone();
            self.0.push(k);
            return image;
        }
        let image = Image::from_rgba8(reduce(&source, size, radius));
        if keep {
            if self.0.len() == KEEP {
                self.0.remove(0);
            }
            self.0.push(Kept {
                source,
                size,
                radius,
                image: image.clone(),
            });
        }
        image
    }
}

/// An animation's sheet with its frames `w` x `h`: only what changes in a frame is reduced, and
/// kept, as in the sheet itself.
pub fn reduce_sheet(sheet: &Sheet, w: u32, h: u32) -> Sheet {
    let (sw, sh) = (sheet.width as usize, sheet.height as usize);
    let (tw, th) = (w as usize, h as usize);
    let mut reducer = Reducer::new((sw, sh), (tw, th));
    let mut source = vec![0u8; sw * sh * 4];
    let mut shown = vec![0u8; tw * th * 4];
    let mut next = shown.clone();
    let frames = sheet.frames.iter().enumerate().map(|(i, d)| {
        d.apply(&mut source);
        let (Some((top, bottom)), Some((left, right))) = (d.rows, columns(d, sw)) else {
            return Delta::default();
        };
        // The target pixels that take something from what changed.
        let touched = |s: &[Share], a: usize, b: usize| {
            let from = s.partition_point(|s| s.from + s.parts.len() <= a);
            from..s.partition_point(|s| s.from <= b).max(from)
        };
        let xs = touched(&reducer.across, left, right);
        let ys = touched(&reducer.down, top as usize, bottom as usize);
        reducer.draw(&source, &mut next, xs.clone(), ys.clone());
        changes(&mut shown, &next, tw, xs, ys, i == 0)
    });
    let frames = frames.collect();
    Sheet {
        width: w,
        height: h,
        frames,
    }
}

/// A grey picture of `from` on `to` pixels, as [`reduce_sheet`] does the frames it covers.
pub fn reduce_grey(grey: &[u8], from: (u32, u32), to: (u32, u32)) -> Vec<u8> {
    let size = |(w, h): (u32, u32)| (w as usize, h as usize);
    let src: Vec<u8> = grey.iter().flat_map(|c| [*c, 0, 0, 255]).collect();
    let mut out = vec![0; size(to).0 * size(to).1 * 4];
    Reducer::new(size(from), size(to)).draw(&src, &mut out, 0..size(to).0, 0..size(to).1);
    out.chunks_exact(4).map(|p| p[0]).collect()
}

/// The first and the last column a change touches.
fn columns(d: &Delta, width: usize) -> Option<(usize, usize)> {
    d.runs
        .iter()
        .map(|r| {
            let x = r.start as usize % width;
            (x, x + r.len as usize - 1)
        })
        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

/// What differs in `next` from `shown` (`all`: everything), which follows it.
fn changes(
    shown: &mut [u8],
    next: &[u8],
    width: usize,
    xs: std::ops::Range<usize>,
    ys: std::ops::Range<usize>,
    all: bool,
) -> Delta {
    let mut d = Delta::default();
    for y in ys {
        let mut x = xs.start;
        while x < xs.end {
            let differs = |x: usize| {
                let at = (y * width + x) * 4;
                all || shown[at..at + 4] != next[at..at + 4]
            };
            if !differs(x) {
                x += 1;
                continue;
            }
            let start = x;
            while x < xs.end && differs(x) {
                x += 1;
            }
            let (a, b) = ((y * width + start) * 4, (y * width + x) * 4);
            shown[a..b].copy_from_slice(&next[a..b]);
            d.pixels.extend_from_slice(&next[a..b]);
            d.runs.push(Run {
                start: (y * width + start) as u32,
                len: (x - start) as u32,
            });
            let y = y as u32;
            d.rows = Some(d.rows.map_or((y, y), |(first, _)| (first, y)));
        }
    }
    d.runs.shrink_to_fit();
    d.pixels.shrink_to_fit();
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> SharedPixelBuffer<Rgba8Pixel> {
        let mut b = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
        for (i, p) in b.make_mut_slice().iter_mut().enumerate() {
            let [r, g, b, a] = f(i as u32 % w, i as u32 / w);
            *p = Rgba8Pixel { r, g, b, a };
        }
        b
    }

    fn px(b: &SharedPixelBuffer<Rgba8Pixel>, x: u32, y: u32) -> [u8; 4] {
        let p = b.as_slice()[(y * b.width() + x) as usize];
        [p.r, p.g, p.b, p.a]
    }

    /// The character's background stays the window's to the last bit, at any size.
    #[test]
    fn a_flat_colour_stays_the_same() {
        for a in [255, 180, 3] {
            let c = [3, 5, 13, a];
            let src = picture(61, 97, |_, _| c);
            for size in [(1, 1), (26, 44), (37, 59), (60, 97), (61, 97), (80, 120)] {
                let out = reduce(&src, size, 0.0);
                assert!((0..size.1 as u32).all(|y| px(&out, 0, y) == c), "{size:?}");
                assert!((0..size.0 as u32).all(|x| px(&out, x, 0) == c), "{size:?}");
            }
        }
    }

    #[test]
    fn a_pixel_is_the_average_of_what_it_covers() {
        // Columns of black and white, two to one.
        let src = picture(
            6,
            2,
            |x, _| if x % 2 == 0 { [0, 0, 0, 255] } else { [255; 4] },
        );
        let out = reduce(&src, (3, 1), 0.0);
        for x in 0..3 {
            assert_eq!(px(&out, x, 0), [128, 128, 128, 255]);
        }
        // Three pixels on two: the middle one is shared.
        let src = picture(3, 1, |x, _| {
            let v = [0, 90, 255][x as usize];
            [v, v, v, 255]
        });
        let out = Reducer::new((3, 1), (2, 1)).all(src.as_bytes());
        assert_eq!(out[0], 30);
        assert_eq!(out[4], 200);
    }

    impl Reducer {
        fn all(&mut self, src: &[u8]) -> Vec<u8> {
            let (w, h) = (self.across.len(), self.down.len());
            let mut out = vec![0; w * h * 4];
            self.draw(src, &mut out, 0..w, 0..h);
            out
        }
    }

    /// What is transparent leaves no dark edge around what is not.
    #[test]
    fn a_transparent_neighbour_gives_no_colour() {
        let src = picture(
            4,
            4,
            |x, _| if x < 1 { [200, 100, 50, 255] } else { [0; 4] },
        );
        let out = reduce(&src, (2, 2), 0.0);
        assert_eq!(px(&out, 0, 0), [200, 100, 50, 128]);
        assert_eq!(px(&out, 1, 0), [0; 4]);
    }

    #[test]
    fn a_picture_of_another_shape_is_cut_at_the_sides() {
        let src = picture(8, 4, |x, _| {
            if (2..6).contains(&x) {
                [255; 4]
            } else {
                [0, 0, 0, 255]
            }
        });
        let out = reduce(&src, (2, 2), 0.0);
        assert!(out.as_slice().iter().all(|p| p.r == 255));
    }

    #[test]
    fn round_corners() {
        let src = picture(40, 40, |_, _| [255; 4]);
        let out = reduce(&src, (20, 20), 10.0);
        assert_eq!(px(&out, 0, 0)[3], 0);
        // Where the circle touches the side its edge is 1/80 of a pixel in: 98.75 % covered.
        assert_eq!((px(&out, 10, 0)[3], px(&out, 0, 10)[3]), (252, 252));
        assert_eq!(px(&out, 10, 10), [255; 4]);
        // The four corners alike.
        for (x, y) in [(2, 3), (1, 5), (4, 2)] {
            let a = px(&out, x, y);
            assert_eq!(a, px(&out, 19 - x, y));
            assert_eq!(a, px(&out, x, 19 - y));
        }
    }

    #[test]
    fn a_kept_picture_is_reduced_once() {
        let image = Image::from_rgba8(picture(20, 20, |x, _| [x as u8, 0, 0, 255]));
        let mut p = Pictures::default();
        let at = |i: &Image| i.to_rgba8().unwrap().as_slice().as_ptr();
        // Already its size, or no size at all: the picture itself.
        assert_eq!(at(&p.get(image.clone(), 20, 20, 0.0, true)), at(&image));
        assert_eq!(at(&p.get(image.clone(), 0, 12, 0.0, true)), at(&image));
        let a = p.get(image.clone(), 12, 12, 0.0, true);
        assert_eq!((a.size().width, a.size().height), (12, 12));
        assert_eq!(at(&p.get(image.clone(), 12, 12, 0.0, true)), at(&a));
        // Another size, or round: another one.
        assert_ne!(at(&p.get(image.clone(), 11, 11, 0.0, true)), at(&a));
        assert_ne!(at(&p.get(image.clone(), 12, 12, 6.0, true)), at(&a));
        // Frames are not kept, and never more than a few pictures.
        p.get(image.clone(), 5, 5, 0.0, false);
        assert_eq!(p.0.len(), 3);
        for n in 1..=10 {
            p.get(image.clone(), n, n, 0.0, true);
        }
        assert_eq!(p.0.len(), KEEP);
    }

    /// Every frame of a reduced sheet is the frame reduced.
    #[test]
    fn a_sheets_frames_are_each_reduced() {
        let c = character::load(&character::repo_characters().join("alfred")).unwrap();
        let a = c.animation("thinking").unwrap();
        let sheet = Sheet::load(&a.file, a.size).unwrap();
        let (w, h) = (a.size.0 * 13 / 30, a.size.1 * 13 / 30);
        let small = reduce_sheet(&sheet, w, h);
        assert_eq!((small.width, small.height), (w, h));
        assert_eq!(small.frames.len(), sheet.frames.len());
        assert!(small.bytes() < sheet.bytes() / 2);
        let from = (sheet.width as usize, sheet.height as usize);
        let mut whole = Reducer::new(from, (w as usize, h as usize));
        for i in [0, 1, 7, sheet.frames.len() - 1] {
            assert!(small.frame(i) == whole.all(&sheet.frame(i)), "frame {i}");
        }
    }
}
