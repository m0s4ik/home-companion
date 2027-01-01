// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The pictures of the sunrise before an alarm (screen/sunrise_ui.rs): the landscape, painted here as
//! one opaque picture the size of the panel (the same with every renderer, no gradient in bands),
//! and the character cut out of its plate, in the light of the hour. Everything is a function of how
//! far the sunrise is (`t`, 0 night to 1 the alarm).

use std::collections::HashMap;
use std::path::Path;

use character::Rgb;
use slint::{Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};

type Colour = [f32; 3];

const fn hex(c: u32) -> Colour {
    [
        (c >> 16 & 255) as f32,
        (c >> 8 & 255) as f32,
        (c & 255) as f32,
    ]
}

const fn row<const N: usize>(c: [u32; N]) -> [Colour; N] {
    let mut out = [[0.0; 3]; N];
    let mut i = 0;
    while i < N {
        out[i] = hex(c[i]);
        i += 1;
    }
    out
}

/// The hours the colours below are of.
const HOURS: [f32; 5] = [0.0, 0.22, 0.45, 0.70, 1.0];

/// The sky at [`SKY_AT`], hour by hour. Deep down to under the clock and what is written there:
/// light words are read on it at any hour.
const SKY: [[Colour; 4]; 5] = [
    row([0x03050d, 0x050915, 0x081122, 0x0b1730]),
    row([0x070b20, 0x11173a, 0x2c2450, 0x58304f]),
    row([0x14204a, 0x38376c, 0x8d4c70, 0xe0744e]),
    row([0x2a4a84, 0x52619a, 0xd99a90, 0xffb56a]),
    row([0x2f66a4, 0x4c83b3, 0xcfdad2, 0xffe3ab]),
];
const SKY_AT: [f32; 4] = [0.0, 350.0, 474.0, 592.0];

/// The hills, from the far one.
const HILLS: [[Colour; 3]; 5] = [
    row([0x050a17, 0x04070f, 0x03050b]),
    row([0x151530, 0x0d0e20, 0x070813]),
    row([0x4a3358, 0x2a2442, 0x15162a]),
    row([0x735a75, 0x48505c, 0x22322f]),
    row([0x5f7f7e, 0x47735f, 0x274636]),
];

const CLOUDS: [Colour; 5] = row([0x060914, 0x3c2242, 0xeb6e5a, 0xffbe96, 0xfff6e2]);

/// The sun's light around it, and the sun.
const WARM_AT: [f32; 4] = [0.0, 0.45, 0.75, 1.0];
const WARM: [Colour; 4] = row([0xbe4628, 0xeb6932, 0xffaa5a, 0xffe1a0]);
const SUN: [Colour; 4] = row([0xe6502d, 0xfa783c, 0xffcd78, 0xfff7d6]);
const SUN_R: f32 = 58.0;

/// x and y in the layout, half the width, how thick.
const CLOUDS_AT: [(f32, f32, f32, f32); 7] = [
    (520.0, 378.0, 150.0, 0.9),
    (640.0, 392.0, 110.0, 0.6),
    (1140.0, 380.0, 160.0, 0.9),
    (1060.0, 398.0, 90.0, 0.6),
    (420.0, 432.0, 150.0, 0.7),
    (1180.0, 440.0, 130.0, 0.7),
    (300.0, 262.0, 150.0, 0.45),
];
/// The rows of the layout with clouds.
const CLOUDY: (f32, f32) = (220.0, 480.0);

fn mix(a: Colour, b: Colour, k: f32) -> Colour {
    [
        a[0] + (b[0] - a[0]) * k,
        a[1] + (b[1] - a[1]) * k,
        a[2] + (b[2] - a[2]) * k,
    ]
}

/// From 0 at `a` to 1 at `b`, slow at both ends.
fn smooth(a: f32, b: f32, v: f32) -> f32 {
    let u = ((v - a) / (b - a)).clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// Where `v` is between `at`: the one before it, and how far to the next.
fn between(at: &[f32], v: f32) -> (usize, f32) {
    let i = at.partition_point(|a| *a <= v).clamp(1, at.len() - 1) - 1;
    (i, ((v - at[i]) / (at[i + 1] - at[i])).clamp(0.0, 1.0))
}

fn key(at: &[f32], colours: &[Colour], v: f32) -> Colour {
    let (i, k) = between(at, v);
    mix(colours[i], colours[i + 1], k)
}

fn keys<const N: usize>(rows: &[[Colour; N]; 5], t: f32) -> [Colour; N] {
    let (i, k) = between(&HOURS, t);
    std::array::from_fn(|n| mix(rows[i][n], rows[i + 1][n], k))
}

/// How far down the sun's light goes under the edge of a hill.
fn rim(hill: usize) -> f32 {
    16.0 + 10.0 * hill as f32
}

/// The light the sun gives around it.
fn glow(t: f32) -> f32 {
    smooth(0.1, 0.5, t)
}

/// The same numbers at every start: stars and clouds are always those.
struct Chance(u32);

impl Chance {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1 << 24) as f32
    }
    /// About a normal distribution.
    fn around(&mut self) -> f32 {
        (0..6).map(|_| self.next()).sum::<f32>() * 1.414 - 4.243
    }
}

/// Where things are on the screen (logical pixels), and how many panel pixels one is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    /// The middle of the character, and of what is written: the sun comes up under it.
    pub figure: f32,
    pub sun: f32,
    /// A character that is not cut out keeps its plate up to here: the landscape begins beyond.
    pub plate: Option<f32>,
}

/// What does not change with the hour.
pub struct Landscape {
    place: Place,
    plate: Colour,
    /// The top of each hill at each column, in panel pixels.
    hills: [Vec<f32>; 3],
    /// Its highest and its lowest row.
    tops: [(f32, f32); 3],
    stars: Vec<(usize, f32)>,
    /// How much cloud, 0-255, at the panel's rows from `cloudy`.
    clouds: Vec<u8>,
    cloudy: usize,
}

impl Landscape {
    pub fn new(place: Place, plate: Rgb) -> Landscape {
        let (w, h, k) = (place.width as usize, place.height as usize, place.scale);
        let hill = |f: fn(f32) -> f32| (0..w).map(|x| f((x as f32 + 0.5) / k) * k).collect();
        let hills: [Vec<f32>; 3] = [
            hill(|x| 552.0 + 26.0 * (x / 190.0 + 0.6).sin() + 13.0 * (x / 77.0 + 2.0).sin()),
            hill(|x| 606.0 + 24.0 * (x / 260.0 + 3.4).sin() + 9.0 * (x / 95.0).sin()),
            hill(|x| 668.0 + 20.0 * (x / 330.0 + 1.2).sin() + 6.0 * (x / 120.0 + 1.0).sin()),
        ];
        let mut chance = Chance(7);
        let mut stars = Vec::new();
        for _ in 0..(150.0 * w as f32 / k / 1280.0) as usize {
            let x = 2 + (chance.next() * (w - 4) as f32) as usize;
            let y = 2 + (chance.next().powf(1.4) * 500.0 * k) as usize;
            let light = 0.35 + 0.65 * chance.next();
            for (dx, dy, part) in [
                (0, 0, 0.9),
                (1, 0, 0.35),
                (2, 1, 0.35),
                (1, 2, 0.35),
                (0, 1, 0.35),
            ] {
                let (dx, dy) = if part > 0.5 { (1, 1) } else { (dx, dy) };
                stars.push(((y + dy) * w + x + dx, light * part));
            }
        }
        let cloudy = (CLOUDY.0 * k) as usize;
        let rows = ((CLOUDY.1 * k) as usize).min(h).saturating_sub(cloudy);
        let mut thick = vec![0f32; w * rows];
        for (cx, cy, half, most) in CLOUDS_AT {
            // Further apart on a wider screen.
            let cx = cx * w as f32 / k / 1280.0;
            for _ in 0..14 {
                let x = cx + chance.around() * half * 0.45;
                let r = half * (0.18 + 0.2 * chance.next());
                let y = cy + chance.around() * 5.0;
                let tall = r * 0.13 + 4.0;
                let from = (((x - 2.5 * r) * k).max(0.0) as usize).min(w);
                let to = (((x + 2.5 * r) * k).max(0.0) as usize).min(w);
                for (i, line) in thick.chunks_exact_mut(w).enumerate() {
                    let down = ((i + cloudy) as f32 / k - y) / tall;
                    if down.abs() > 2.5 {
                        continue;
                    }
                    for (px, o) in line[from..to].iter_mut().enumerate() {
                        let across = ((px + from) as f32 / k - x) / r;
                        *o = o.max(most * (-across * across - down * down).exp());
                    }
                }
            }
        }
        Landscape {
            place,
            plate: [plate.0 as f32, plate.1 as f32, plate.2 as f32],
            tops: std::array::from_fn(|n| {
                let ends = |(a, b): (f32, f32), y: &f32| (a.min(*y), b.max(*y));
                hills[n].iter().fold((f32::MAX, 0.0), ends)
            }),
            hills,
            stars,
            clouds: thick.iter().map(|c| (c * 255.0) as u8).collect(),
            cloudy,
        }
    }

    pub fn place(&self) -> Place {
        self.place
    }

    /// The landscape at `t`. At 0 it is the plate, the night as it always is.
    pub fn paint(&self, t: f32) -> SharedPixelBuffer<Rgb8Pixel> {
        let Place { scale: k, sun, .. } = self.place;
        let (w, h) = (self.place.width as usize, self.place.height as usize);
        let mut buf = SharedPixelBuffer::<Rgb8Pixel>::new(w as u32, h as u32);
        let out = buf.make_mut_slice();

        let sky = keys(&SKY, t);
        let hills = keys(&HILLS, t);
        let cloud = key(&HOURS, &CLOUDS, t);
        let warm = key(&WARM_AT, &WARM, t);
        let disc = key(&WARM_AT, &SUN, t);
        let (g, clear) = (glow(t), 0.62 * smooth(0.05, 0.4, t));
        let rises = smooth(0.2, 0.36, t);
        let sun_y = 690.0 - 255.0 * smooth(0.18, 1.0, t);
        // The night's plate becomes the night's landscape first.
        let there = smooth(0.0, 0.12, t);

        // The light around the sun falls off as a bell curve: across times down. The same for the
        // light under a hill's edge, as an exponential.
        let bell = |d: f32, r: f32| (-(d * d) / (r * r)).exp();
        let across: Vec<[f32; 2]> = (0..w)
            .map(|x| x as f32 / k - sun)
            .map(|d| [bell(d, 520.0) * 0.42 * g, bell(d, 230.0) * 0.45 * g])
            .collect();
        let rims: [Vec<f32>; 3] = std::array::from_fn(|n| {
            let at = |(x, top): (usize, &f32)| {
                (top / k / rim(n)).exp() * bell(x as f32 / k - sun, 520.0) * 0.36 * g
            };
            self.hills[n].iter().enumerate().map(at).collect()
        });
        let shown: Vec<f32> = (0..w)
            .map(|x| {
                let from = self.place.plate.unwrap_or(-1000.0);
                there * smooth(from, from + 190.0, x as f32 / k)
            })
            .collect();

        let row = |py: usize, line: &mut [Rgb8Pixel], c: &mut [Colour]| {
            let (y, fy) = (py as f32 / k, py as f32 + 0.5);
            let later = |n: usize| self.tops[n..].iter().any(|top| fy > top.1 + 1.0);
            if !later(0) {
                // Little of the sun's light on the sky the words are on.
                let low = 0.15 + 0.85 * smooth(330.0, 480.0, y);
                let down = [bell(y - sun_y, 520.0), bell(y - sun_y, 230.0)];
                let air = key(&SKY_AT, &sky, y);
                for (c, a) in c.iter_mut().zip(&across) {
                    let (far, near) = (a[0] * down[0], a[1] * down[1]);
                    *c = mix(air, warm, (far + near - far * near) * low);
                }
                let clouds = py
                    .checked_sub(self.cloudy)
                    .and_then(|i| self.clouds.get(i * w..(i + 1) * w));
                for (c, a) in c.iter_mut().zip(clouds.into_iter().flatten()) {
                    if *a > 0 {
                        *c = mix(*c, cloud, *a as f32 / 255.0 * clear);
                    }
                }
                let half = SUN_R + 2.0;
                if (y - sun_y).abs() < half && rises > 0.0 {
                    let from = (((sun - half) * k).max(0.0) as usize).min(w);
                    let to = (((sun + half) * k).max(0.0) as usize).min(w);
                    for (px, c) in c[from..to].iter_mut().enumerate() {
                        let r = ((px + from) as f32 / k - sun).hypot(y - sun_y);
                        *c = mix(*c, disc, ((SUN_R - r) * k + 0.5).clamp(0.0, 1.0) * rises);
                    }
                }
            }
            for n in 0..3 {
                if fy < self.tops[n].0 - 1.0 || later(n + 1) {
                    continue;
                }
                let deep = (-fy / k / rim(n)).exp();
                for ((c, top), light) in c.iter_mut().zip(&self.hills[n]).zip(&rims[n]) {
                    let under = (fy - top + 0.5).clamp(0.0, 1.0);
                    // At most as much as at the edge, half a pixel above it.
                    let hill = mix(hills[n], warm, (light * deep).min(0.36));
                    *c = mix(*c, hill, under);
                }
            }
            for (px, ((o, c), shown)) in line.iter_mut().zip(c.iter()).zip(&shown).enumerate() {
                *o = self.pixel(mix(self.plate, *c, *shown), px, py);
            }
        };
        // On all the cores: he breathes on meanwhile.
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
        let rows = h.div_ceil(cores);
        std::thread::scope(|s| {
            for (n, lines) in out.chunks_mut(rows * w).enumerate() {
                let row = &row;
                s.spawn(move || {
                    let mut c = vec![[0.0; 3]; w];
                    for (i, line) in lines.chunks_exact_mut(w).enumerate() {
                        row(n * rows + i, line, &mut c);
                    }
                });
            }
        });
        // What the character stands on, darker under its shoes.
        if self.place.plate.is_none() {
            let (cx, cy) = (self.place.figure, 727.0);
            for py in ((cy - 24.0) * k) as usize..(((cy + 24.0) * k) as usize).min(h) {
                for px in ((cx - 300.0) * k).max(0.0) as usize..(((cx + 300.0) * k) as usize).min(w)
                {
                    let across = (px as f32 / k - cx) / 125.0;
                    let down = (py as f32 / k - cy) / 9.0;
                    let a = 0.5 * there * (-across * across - down * down).exp();
                    let o = &mut out[py * w + px];
                    let c = [o.r as f32, o.g as f32, o.b as f32].map(|c| c * (1.0 - a));
                    *o = self.pixel(c, px, py);
                }
            }
        }
        let light = there * (1.0 - t / 0.42).max(0.0);
        for (at, a) in &self.stars {
            if let Some(o) = out.get_mut(*at)
                && light > 0.0
            {
                let a = a * light * shown[*at % w] / there.max(0.001);
                let add = |c: u8, by: f32| (c as f32 + by * a).min(255.0) as u8;
                *o = Rgb8Pixel::new(add(o.r, 225.0), add(o.g, 228.0), add(o.b, 240.0));
            }
        }
        buf
    }

    /// The colour in whole numbers, up or down by its place: no bands in a sky of few colours.
    fn pixel(&self, c: Colour, x: usize, y: usize) -> Rgb8Pixel {
        const ORDER: [[u8; 8]; 8] = [
            [0, 32, 8, 40, 2, 34, 10, 42],
            [48, 16, 56, 24, 50, 18, 58, 26],
            [12, 44, 4, 36, 14, 46, 6, 38],
            [60, 28, 52, 20, 62, 30, 54, 22],
            [3, 35, 11, 43, 1, 33, 9, 41],
            [51, 19, 59, 27, 49, 17, 57, 25],
            [15, 47, 7, 39, 13, 45, 5, 37],
            [63, 31, 55, 23, 61, 29, 53, 21],
        ];
        let up = (ORDER[y & 7][x & 7] as f32 + 0.5) / 64.0;
        // A whole number stays itself.
        let [r, g, b] = c.map(|c| (c + up * 0.998).clamp(0.0, 255.0) as u8);
        Rgb8Pixel::new(r, g, b)
    }
}

/// The figure in each frame of a sheet (`cut` in character.toml), as runs of the same cover: 12 bits
/// of length, 4 of cover. A row like one seen already is kept once.
pub struct Cutout {
    pub width: u32,
    height: u32,
    runs: Vec<u16>,
    /// Where each row of each frame starts in `runs`.
    rows: Vec<u32>,
}

impl Cutout {
    /// The frames of `size` at `path`, reduced to `shown` as the sheet's are.
    pub fn load(
        path: &Path,
        size: (u32, u32),
        shown: Option<(u32, u32)>,
    ) -> Result<Cutout, String> {
        let bad = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
        let file = std::fs::File::open(path).map_err(|e| bad(&e))?;
        let mut png = png::Decoder::new(std::io::BufReader::new(file))
            .read_info()
            .map_err(|e| bad(&e))?;
        let (w, h) = (png.info().width, png.info().height);
        if (png.info().color_type, png.info().bit_depth)
            != (png::ColorType::Grayscale, png::BitDepth::Eight)
            || w != size.0
            || h % size.1 != 0
        {
            return Err(bad(&"not grey frames of the sheet's size"));
        }
        let shown = shown.filter(|s| *s != size);
        let (width, height) = shown.unwrap_or(size);
        let mut me = Cutout {
            width,
            height,
            runs: Vec::new(),
            rows: Vec::new(),
        };
        let mut seen = HashMap::new();
        let mut frame = Vec::new();
        while let Some(row) = png.next_row().map_err(|e| bad(&e))? {
            if shown.is_none() {
                me.push(row.data(), &mut seen);
                continue;
            }
            frame.extend_from_slice(row.data());
            if frame.len() == (size.0 * size.1) as usize {
                let small = super::picture::reduce_grey(&frame, size, (width, height));
                for row in small.chunks_exact(width as usize) {
                    me.push(row, &mut seen);
                }
                frame.clear();
            }
        }
        me.runs.shrink_to_fit();
        Ok(me)
    }

    fn push(&mut self, row: &[u8], seen: &mut HashMap<Vec<u16>, u32>) {
        let runs: Vec<u16> = row
            .chunk_by(|a, b| a / 17 == b / 17)
            .map(|r| (r.len() as u16) << 4 | (r[0] / 17) as u16)
            .collect();
        let at = *seen.entry(runs).or_insert_with_key(|runs| {
            let at = self.runs.len() as u32;
            self.runs.extend_from_slice(runs);
            at
        });
        self.rows.push(at);
    }

    pub fn bytes(&self) -> usize {
        self.runs.len() * 2 + self.rows.len() * 4
    }

    /// The picture `pixels` (RGBA) of frame `index` of the sheet, cut out and in the light of `t`;
    /// `own`: how light it is drawn (0.6 asleep, 1 awake).
    pub fn lit(
        &self,
        index: u32,
        pixels: &[u8],
        plate: Rgb,
        own: f32,
        t: f32,
    ) -> SharedPixelBuffer<Rgba8Pixel> {
        let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(self.width, self.height);
        let w = self.width as usize;
        let first = (index * self.height) as usize;
        let Some(rows) = self.rows.get(first..first + self.height as usize) else {
            return buf;
        };
        // As light as by night at first; never darker than it is drawn (waking up, he brightens).
        let light = (0.6 + 0.4 * smooth(0.05, 0.95, t)).max(own) / own;
        const TINT_AT: [f32; 5] = [0.0, 0.2, 0.45, 0.75, 1.0];
        const TINT: [Colour; 5] = [
            [1.0, 1.0, 1.0],
            [0.92, 0.95, 1.08],
            [1.08, 0.94, 0.9],
            [1.05, 0.985, 0.93],
            [1.0, 1.0, 1.0],
        ];
        let tint = key(&TINT_AT, &TINT, t);
        let of = |plate: u8, tint: f32| -> [u8; 256] {
            let plate = plate as f32;
            std::array::from_fn(|c| {
                ((plate + (c as f32 - plate) * light) * tint).clamp(0.0, 255.0) as u8
            })
        };
        let (r, g, b) = (
            of(plate.0, tint[0]),
            of(plate.1, tint[1]),
            of(plate.2, tint[2]),
        );
        // The sun on the side towards it.
        let warm = key(&WARM_AT, &WARM, t);
        let side = 0.55 * glow(t) * (1.0 - 0.85 * t);
        let near = (w / 130).max(1);
        let mut cover = vec![0u8; w + near];
        let lines = buf.make_mut_slice().chunks_exact_mut(w);
        for ((out, src), at) in lines.zip(pixels.chunks_exact(w * 4)).zip(rows) {
            let mut x = 0;
            for run in &self.runs[*at as usize..] {
                let n = (run >> 4) as usize;
                cover[x..x + n].fill((run & 15) as u8 * 17);
                x += n;
                if x >= w {
                    break;
                }
            }
            for (x, (o, p)) in out.iter_mut().zip(src.chunks_exact(4)).enumerate() {
                let a = cover[x];
                if a == 0 {
                    continue;
                }
                let mut c = [r[p[0] as usize], g[p[1] as usize], b[p[2] as usize]];
                let edge = a.saturating_sub(cover[x + near]) as f32 / 255.0 * side;
                if edge > 0.0 {
                    c = mix(c.map(f32::from), warm, edge).map(|c| c as u8);
                }
                *o = Rgba8Pixel::new(c[0], c[1], c[2], a);
            }
        }
        buf
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLATE: Rgb = Rgb(3, 5, 13);

    fn place(width: u32, height: u32, scale: f32, sun: f32) -> Place {
        Place {
            width,
            height,
            scale,
            figure: 235.0,
            sun,
            plate: None,
        }
    }

    /// The relative luminance of WCAG 2.
    fn luminance(p: Rgb8Pixel) -> f32 {
        let f = |c: u8| {
            let c = c as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(p.r) + 0.7152 * f(p.g) + 0.0722 * f(p.b)
    }

    #[test]
    fn it_starts_from_the_night() {
        let l = Landscape::new(place(1280, 800, 1.0, 828.0), PLATE);
        assert!(
            l.paint(0.0)
                .as_slice()
                .iter()
                .all(|p| *p == Rgb8Pixel::new(3, 5, 13))
        );
        // A step of a quarter of an hour: no jump.
        let near = |a: &Rgb8Pixel, b: &Rgb8Pixel| {
            (a.r.abs_diff(b.r))
                .max(a.g.abs_diff(b.g))
                .max(a.b.abs_diff(b.b))
        };
        let step = |t: f32| {
            let (a, b) = (l.paint(t), l.paint(t + 1.0 / 180.0));
            let far = |(a, b)| near(a, b);
            a.as_slice()
                .iter()
                .zip(b.as_slice())
                .map(far)
                .max()
                .unwrap()
        };
        assert!(step(0.0) <= 3, "{}", step(0.0));
        for t in [0.1, 0.3, 0.6, 0.9] {
            // But where the sun's edge, a star or a hill is.
            assert!(step(t) < 120, "{t}: {}", step(t));
        }
    }

    /// Light words on the sky (from the hour they are light) and on the hills, at any hour.
    #[test]
    fn the_words_are_read() {
        for (p, right) in [
            (place(1280, 800, 1.0, 828.0), 1232.0),
            (place(960, 480, 0.6, 988.0), 1552.0),
        ] {
            let l = Landscape::new(p, PLATE);
            for i in 6..=20 {
                let t = i as f32 / 20.0;
                let b = l.paint(t);
                let worst = |x: (f32, f32), y: (f32, f32)| {
                    let mut most = 0f32;
                    for y in (y.0 * p.scale) as u32..(y.1 * p.scale) as u32 {
                        for x in (x.0 * p.scale) as u32..(x.1 * p.scale) as u32 {
                            most = most.max(luminance(b.as_slice()[(y * p.width + x) as usize]));
                        }
                    }
                    1.05 / (most + 0.05)
                };
                // The clock or the alarm and since when; a station's name; the buttons' labels.
                let clock = worst((p.sun - 230.0, p.sun + 230.0), (48.0, 290.0));
                let since = worst((p.sun - 160.0, p.sun + 160.0), (300.0, 352.0));
                let station = worst((p.sun - 250.0, p.sun + 250.0), (584.0, 610.0));
                let labels = worst((p.sun - 300.0, right), (736.0, 780.0));
                assert!(clock > 3.0, "{t}: the sky {clock}");
                assert!(since > 3.0, "{t}: over the sun {since}");
                assert!(station > 3.0, "{t}: the far hill {station}");
                assert!(labels > 4.5, "{t}: the near hill {labels}");
            }
        }
    }

    /// Without a cut-out the character's side keeps its plate.
    #[test]
    fn beside_a_plate() {
        let p = Place {
            plate: Some(440.0),
            ..place(1280, 800, 1.0, 828.0)
        };
        let b = Landscape::new(p, PLATE).paint(1.0);
        for (i, p) in b.as_slice().iter().enumerate() {
            assert!(i % 1280 > 440 || *p == Rgb8Pixel::new(3, 5, 13));
        }
        assert!(b.as_slice()[700].b > 100);
    }

    #[test]
    fn alfred_is_cut_out() {
        let c = character::load(&character::repo_characters().join("alfred")).unwrap();
        let a = c.animation("sleeping").unwrap();
        let (sheet, cut) = (
            character::Sheet::load(&a.file, a.size).unwrap(),
            a.cut.as_ref().unwrap(),
        );
        let whole = Cutout::load(cut, a.size, None).unwrap();
        assert_eq!(whole.rows.len(), sheet.frames.len() * a.size.1 as usize);
        assert!(whole.bytes() < 3_000_000, "{}", whole.bytes());
        let frame = sheet.frame(a.first as usize);
        let lit = whole.lit(a.first, &frame, c.background, 0.6, 0.0);
        let at = |x: usize, y: usize| lit.as_slice()[y * a.size.0 as usize + x];
        assert_eq!((at(5, 5).a, at(395, 600).a), (0, 0));
        // At the start of the sunrise he is as by night.
        let (x, y) = (170, 250);
        let i = (y * a.size.0 as usize + x) * 4;
        assert_eq!(at(x, y).a, 255);
        assert_eq!([at(x, y).r, at(x, y).g, at(x, y).b], frame[i..i + 3]);
        // On the Echo Show, as large as the frames there.
        let small = Cutout::load(cut, a.size, Some((274, 430))).unwrap();
        let there = small.rows.len() / 430;
        assert_eq!((small.width, there), (274, sheet.frames.len()));
    }
}
