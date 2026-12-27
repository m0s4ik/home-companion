// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The picture of the character's lamp, lit while the microphone is off (`[lamp]` in
//! character.toml, characters/README.md): its layers (the lamp, its glow, its cord) put together
//! for the light of the moment ([`crate::ui::anim::Sequencer::lamp_light`]) and for where the hand
//! has the cord. One small picture, drawn again only when one of the two changes.

use character::Lamp;
use slint::{Rgba8Pixel, SharedPixelBuffer};

/// The knob let go: the frames of a swing, and those in which it falls to a third.
const SWING: (f32, f32) = (9.0, 6.0);

/// A layer, premultiplied, cut to what is drawn in it.
struct Layer {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    pixels: Vec<[f32; 4]>,
}

impl Layer {
    fn new(p: &SharedPixelBuffer<Rgba8Pixel>) -> Layer {
        let (pw, ph) = (p.width() as usize, p.height() as usize);
        let s = p.as_slice();
        let drawn = |x: usize, y: usize| s[y * pw + x].a > 0;
        let rows = |y: &usize| (0..pw).any(|x| drawn(x, *y));
        let cols = |x: &usize| (0..ph).any(|y| drawn(*x, y));
        let (Some(x), Some(y)) = ((0..pw).find(cols), (0..ph).find(rows)) else {
            return Layer {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
                pixels: Vec::new(),
            };
        };
        let w = (0..pw).rfind(cols).map_or(0, |e| e + 1 - x);
        let h = (0..ph).rfind(rows).map_or(0, |e| e + 1 - y);
        let mut pixels = Vec::with_capacity(w * h);
        for row in y..y + h {
            for p in &s[row * pw + x..row * pw + x + w] {
                let a = p.a as f32 / 255.0;
                pixels.push([p.r as f32 * a, p.g as f32 * a, p.b as f32 * a, a]);
            }
        }
        Layer { x, y, w, h, pixels }
    }

    fn at(&self, x: i32, y: i32) -> [f32; 4] {
        let (x, y) = (x - self.x as i32, y - self.y as i32);
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return [0.0; 4];
        }
        self.pixels[y as usize * self.w + x as usize]
    }

    /// Between the four pixels around (x, y), pixel centres at .5.
    fn sample(&self, x: f32, y: f32) -> [f32; 4] {
        let (x, y) = (x - 0.5, y - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as i32, y0 as i32);
        let mut o = [0.0; 4];
        for (dx, dy, k) in [
            (0, 0, (1.0 - fx) * (1.0 - fy)),
            (1, 0, fx * (1.0 - fy)),
            (0, 1, (1.0 - fx) * fy),
            (1, 1, fx * fy),
        ] {
            if k > 0.0 {
                let p = self.at(x0 + dx, y0 + dy);
                for c in 0..4 {
                    o[c] += p[c] * k;
                }
            }
        }
        o
    }
}

/// The frame of the pull on screen: the hand in it covers the cord.
pub struct Hand<'a> {
    /// The frame of the clip, counted from its first.
    pub index: u32,
    /// RGBA, `width` pixels a row.
    pub pixels: &'a [u8],
    pub width: usize,
    /// Its place in the pose pictures (the animation's `rect`).
    pub rect: [f32; 4],
}

impl Hand<'_> {
    /// How much of the hand (light, over the dark background) is at (x, y) of the pose pictures.
    fn covers(&self, x: f32, y: f32) -> f32 {
        let [x0, y0, x1, y1] = self.rect;
        let height = self.pixels.len() / 4 / self.width.max(1);
        let fx = (x - x0) / (x1 - x0) * self.width as f32;
        let fy = (y - y0) / (y1 - y0) * height as f32;
        if fx < 0.0 || fy < 0.0 || fx >= self.width as f32 || fy >= height as f32 {
            return 0.0;
        }
        let i = (fy as usize * self.width + fx as usize) * 4;
        let dark = self.pixels[i..i + 3].iter().min().copied().unwrap_or(0);
        ((dark as f32 - 85.0) / 40.0).clamp(0.0, 1.0)
    }
}

pub struct LampArt {
    lamp: Lamp,
    body: Layer,
    glow: Option<Layer>,
    cord: Option<Layer>,
    width: usize,
    height: usize,
    /// Pixels of the pictures in one of the pose's, across and down.
    scale: (f32, f32),
}

impl LampArt {
    /// `read`: the pixels of a picture (None: it cannot be read; the lamp goes without it).
    pub fn new(
        lamp: &Lamp,
        read: impl Fn(&std::path::Path) -> Option<SharedPixelBuffer<Rgba8Pixel>>,
    ) -> Option<LampArt> {
        let body = read(&lamp.file)?;
        let (w, h) = (body.width() as usize, body.height() as usize);
        let layer = |p: &std::path::PathBuf| read(p).map(|p| Layer::new(&p));
        let glow = lamp.glow.as_ref().and_then(layer);
        let cord = lamp.cord.as_ref().and_then(|c| layer(&c.file));
        let [x0, y0, x1, y1] = lamp.rect;
        let scale = (w as f32 / (x1 - x0), h as f32 / (y1 - y0));
        // Room under the lamp for the cord pulled down.
        let down = lamp.cord.iter().flat_map(|c| &c.pull).map(|p| p[1]);
        let down = (down.fold(0.0, f32::max) * scale.1).ceil() as usize;
        let foot = cord.as_ref().map_or(0, |c| c.y + c.h + down);
        Some(LampArt {
            lamp: lamp.clone(),
            body: Layer::new(&body),
            glow,
            cord,
            width: w,
            height: h.max(foot),
            scale,
        })
    }

    /// The picture's place in the pose pictures: the lamp's `rect`, longer for the cord.
    pub fn rect(&self) -> [f32; 4] {
        let [x0, y0, x1, _] = self.lamp.rect;
        [x0, y0, x1, y0 + self.height as f32 / self.scale.1]
    }

    /// How far the knob is from its place in frame `index` of the pull, and whether the hand
    /// holds it.
    fn pulled(&self, index: u32) -> ([f32; 2], bool) {
        let Some(c) = &self.lamp.cord else {
            return ([0.0; 2], false);
        };
        let Some(i) = index.checked_sub(c.first) else {
            return ([0.0; 2], false);
        };
        if let Some(p) = c.pull.get(i as usize) {
            return (*p, true);
        }
        // Let go: it swings, less and less.
        let t = (i as usize - c.pull.len()) as f32;
        let turn = std::f32::consts::TAU * (t + 1.0) / SWING.0;
        ([c.swing * (-t / SWING.1).exp() * turn.sin(), 0.0], false)
    }

    /// The picture with the lamp (and its cord) at `light` and its glow at `glow`, 0 to 1.
    pub fn draw(
        &self,
        light: f32,
        glow: f32,
        hand: Option<&Hand>,
    ) -> SharedPixelBuffer<Rgba8Pixel> {
        let mut sum = vec![[0f32; 4]; self.width * self.height];
        let layers = [(Some(&self.body), light), (self.glow.as_ref(), glow)];
        for (l, k) in layers.into_iter().filter_map(|(l, k)| Some((l?, k))) {
            for (y, row) in l.pixels.chunks_exact(l.w.max(1)).enumerate() {
                let at = (l.y + y) * self.width + l.x;
                for (o, p) in sum[at..at + l.w].iter_mut().zip(row) {
                    over(o, p, k);
                }
            }
        }
        if let (Some(l), Some(c)) = (&self.cord, &self.lamp.cord) {
            self.draw_cord(&mut sum, l, c, light, hand);
        }
        let mut out = SharedPixelBuffer::new(self.width as u32, self.height as u32);
        for (o, p) in out.make_mut_slice().iter_mut().zip(&sum) {
            if p[3] > 0.0 {
                let c = |v: f32| (v / p[3]).round().clamp(0.0, 255.0) as u8;
                *o = Rgba8Pixel {
                    r: c(p[0]),
                    g: c(p[1]),
                    b: c(p[2]),
                    a: (p[3] * 255.0).round().min(255.0) as u8,
                };
            }
        }
        out
    }

    fn draw_cord(
        &self,
        sum: &mut [[f32; 4]],
        l: &Layer,
        c: &character::LampCord,
        light: f32,
        hand: Option<&Hand>,
    ) {
        let (sx, sy) = self.scale;
        let [left, up, ..] = self.lamp.rect;
        let ([dx, dy], held) = hand.map_or(([0.0; 2], false), |h| self.pulled(h.index));
        let (dx, dy) = (dx * sx, dy * sy);
        // Hung at `top`; from there to the knob it stretches and leans, the knob only moves.
        let top = l.y as f32;
        let knob = ((c.knob - up) * sy).max(top + 1.0);
        let aside = dx.abs().ceil() as usize + 1;
        let foot = (l.y + l.h + dy.max(0.0).ceil() as usize).min(self.height);
        for x in l.x.saturating_sub(aside)..(l.x + l.w + aside).min(self.width) {
            // What the closed hand holds is behind it down to its foot, between the fingers too.
            let mut hidden = 0f32;
            for y in l.y..foot {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                if let Some(h) = hand {
                    let covered = h.covers(left + px / sx, up + py / sy);
                    hidden = if held { hidden.max(covered) } else { covered };
                }
                let (part, from) = if py >= knob + dy {
                    (1.0, py - dy)
                } else {
                    let part = (py - top) / (knob + dy - top);
                    let from = top + part * (knob - top);
                    // Whole at both ends, not half of what is beyond them.
                    (part, from.clamp(top + 0.5, knob - 0.5))
                };
                let p = l.sample(px - dx * part, from);
                over(&mut sum[y * self.width + x], &p, light * (1.0 - hidden));
            }
        }
    }
}

/// `p` (premultiplied) at `k` over `o`.
fn over(o: &mut [f32; 4], p: &[f32; 4], k: f32) {
    let rest = 1.0 - p[3] * k;
    for (o, p) in o.iter_mut().zip(p) {
        *o = p * k + *o * rest;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lamp of 20x20: its body the left column, its glow the right one, a cord 1 pixel wide at
    /// x 10 from y 4 with a knob (red) from y 10 to 12.
    fn art() -> LampArt {
        let picture = |f: &dyn Fn(u32, u32) -> Option<[u8; 4]>| {
            let mut b = SharedPixelBuffer::<Rgba8Pixel>::new(20, 20);
            for (i, p) in b.make_mut_slice().iter_mut().enumerate() {
                if let Some([r, g, b, a]) = f(i as u32 % 20, i as u32 / 20) {
                    *p = Rgba8Pixel { r, g, b, a };
                }
            }
            b
        };
        let lamp = Lamp {
            file: "body".into(),
            rect: [100.0, 50.0, 140.0, 90.0],
            pull: 5,
            glow: Some("glow".into()),
            cord: Some(character::LampCord {
                file: "cord".into(),
                knob: 70.0,
                first: 2,
                pull: vec![[0.0, 0.0], [0.0, 12.0], [4.0, 0.0]],
                swing: 0.0,
            }),
        };
        LampArt::new(&lamp, |p| {
            Some(match p.to_str().unwrap() {
                "body" => picture(&|x, _| (x == 0).then_some([200, 100, 0, 255])),
                "glow" => picture(&|x, _| (x == 19).then_some([250, 200, 100, 80])),
                _ => picture(&|x, y| match y {
                    4..10 => (x == 10).then_some([90, 90, 0, 255]),
                    10..13 => (x == 10).then_some([255, 0, 0, 255]),
                    _ => None,
                }),
            })
        })
        .unwrap()
    }

    fn px(b: &SharedPixelBuffer<Rgba8Pixel>, x: u32, y: u32) -> [u8; 4] {
        let p = b.as_slice()[(y * b.width() + x) as usize];
        [p.r, p.g, p.b, p.a]
    }

    /// A frame over the lamp, dark but for rows `from`.. of it.
    fn frame(from: usize) -> Vec<u8> {
        (0..40 * 60)
            .flat_map(|i| {
                let v = if i / 40 >= from { 240 } else { 5 };
                [v, v, v, 255]
            })
            .collect()
    }

    fn hand(index: u32, pixels: &[u8]) -> Hand<'_> {
        Hand {
            index,
            pixels,
            width: 40,
            rect: [100.0, 50.0, 140.0, 110.0],
        }
    }

    #[test]
    fn at_rest_the_layers_as_they_are() {
        let a = art();
        // 6 pixels of room for a pull of 12 in the pose.
        assert_eq!(a.rect(), [100.0, 50.0, 140.0, 90.0]);
        let p = a.draw(1.0, 1.0, None);
        assert_eq!((p.width(), p.height()), (20, 20));
        assert_eq!(px(&p, 0, 5), [200, 100, 0, 255]);
        assert_eq!(px(&p, 19, 5), [250, 200, 100, 80]);
        assert_eq!(px(&p, 10, 4), [90, 90, 0, 255]);
        assert_eq!(px(&p, 10, 10), [255, 0, 0, 255]);
        assert_eq!(px(&p, 10, 13)[3], 0);
        assert_eq!(px(&p, 10, 3)[3], 0);
        // The light of the lamp and of its cord, and that of its glow.
        let p = a.draw(0.5, 0.25, None);
        assert_eq!(px(&p, 0, 5), [200, 100, 0, 128]);
        assert_eq!(px(&p, 10, 5), [90, 90, 0, 128]);
        assert_eq!(px(&p, 19, 5), [250, 200, 100, 20]);
    }

    #[test]
    fn the_cord_follows_the_hand_that_holds_it() {
        let a = art();
        let dark = frame(60);
        // Pulled 6 pixels down: the cord longer, the knob lower, nothing between.
        let p = a.draw(1.0, 1.0, Some(&hand(3, &dark)));
        for y in 4..16 {
            assert_eq!(px(&p, 10, y), [90, 90, 0, 255], "{y}");
        }
        assert_eq!(px(&p, 10, 17), [255, 0, 0, 255]);
        assert_eq!(px(&p, 10, 19)[3], 0);
        // To the side: from where it hangs, more and more.
        let p = a.draw(1.0, 1.0, Some(&hand(4, &dark)));
        assert!(px(&p, 10, 4)[3] > 200 && px(&p, 10, 11)[3] == 0);
        assert_eq!(px(&p, 12, 11), [255, 0, 0, 255]);
        // Before the grip and once let go it hangs as ever.
        for i in [0, 1, 5, 9] {
            let p = a.draw(1.0, 1.0, Some(&hand(i, &dark)));
            assert_eq!(px(&p, 10, 10), [255, 0, 0, 255], "{i}");
        }
    }

    #[test]
    fn the_hand_covers_the_cord() {
        let a = art();
        // The hand from row 20 of the frame: 10 of the lamp's.
        let mut f = frame(20);
        let p = a.draw(1.0, 1.0, Some(&hand(2, &f)));
        assert_eq!(px(&p, 10, 9)[3], 255);
        assert_eq!(px(&p, 10, 10)[3], 0);
        // The lamp itself is over everything.
        assert_eq!(px(&p, 0, 15)[3], 255);
        // A dark line between two fingers: closed, the knob does not show through; open, it does.
        for b in &mut f[22 * 40 * 4..24 * 40 * 4] {
            *b = 5;
        }
        assert_eq!(px(&a.draw(1.0, 1.0, Some(&hand(2, &f))), 10, 11)[3], 0);
        assert_eq!(px(&a.draw(1.0, 1.0, Some(&hand(1, &f))), 10, 11)[3], 255);
    }

    #[test]
    fn let_go_the_knob_swings_and_stops() {
        let mut a = art();
        a.lamp.cord.as_mut().unwrap().swing = 4.0;
        let at = |i: u32| a.pulled(5 + i).0[0];
        assert!(at(0) > 2.0 && at(4) < -0.5 && at(60).abs() < 0.01);
        assert_eq!(a.pulled(1), ([0.0; 2], false));
    }
}
