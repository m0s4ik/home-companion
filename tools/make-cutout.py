#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Cuts the figure of a character's night sheet out of its dark ground (characters/README.md,
"The cut-out"): one grey PNG, the frames stacked as in the sheet, white where the figure is.

usage: make-cutout.py CHARACTER_DIR OUT_PNG [--check DIR]

The sheet's plate is as dark as the shadows of a tail coat, and by night most of the coat is exactly
the plate's colour: the figure cannot be told from the frames alone. So each frame takes the union of
- what can be seen in it (closed, holes filled): head, hat, hands, the moving arms;
- the body of the idle pose (bright enough to have a clean outline), laid over the frame where legs,
  shoes and waistcoat match best;
- each arm of the idle pose that is still behind the back, laid over the frame on its own.
--check DIR writes every frame on a light sky, 28 to a table, to be looked at.

Needs Pillow, numpy and scipy (a tool for the build machine, not for the device).
"""
import argparse
import os
import tomllib

import numpy as np
from PIL import Image
from scipy import ndimage as nd
from scipy.optimize import minimize

# The arms of the idle pose (pose pixels) and the frames of the sheet in which each is behind the back.
ARMS = [
    ([(400, 262), (330, 262), (330, 520), (424, 520), (424, 330)], [(0, 163), (213, 224)]),
    ([(618, 262), (690, 262), (690, 505), (617, 505), (612, 330)], [(0, 17), (67, 152), (213, 224)]),
]
# What the body is laid over by (sheet pixels): under the hands.
BODY = 300
# Above this row (sheet pixels) a dark hole is the plate seen between head, hat and arm.
SHOULDERS = 150
# The frames with a stray stroke beside the shin, and the row (sheet pixels) under which there are only
# the legs.
STRAY, SHINS = range(158, 172), 460
# The frames with the cap in the hands: its inside is as dark as the plate, and is no hole.
CAP = range(172, 193)
# How far (sheet pixels) an arm may be from where the body has it.
ARM_MOVES = 7
# The raised sleeve where the shadow has eaten its edge too: drawn by hand (sheet pixels).
SLEEVES = {
    27: [(250, 148), (300, 165), (330, 205), (310, 206), (252, 204)],
    28: [(250, 150), (300, 160), (336, 165), (333, 187), (310, 198), (250, 200)],
    29: [(243, 148), (300, 146), (332, 152), (336, 170), (325, 182), (252, 200)],
    30: [(245, 150), (290, 143), (293, 120), (325, 132), (332, 160), (310, 180), (252, 197)],
    56: [(243, 146), (283, 172), (290, 152), (330, 190), (331, 203), (315, 214), (252, 206)],
    57: [(243, 150), (284, 178), (300, 172), (330, 190), (332, 215), (310, 222), (252, 215)],
    58: [(250, 153), (272, 172), (312, 190), (327, 204), (325, 228), (300, 232), (252, 222)],
}


def disk(r):
    y, x = np.ogrid[-r:r + 1, -r:r + 1]
    return x * x + y * y <= r * r


def frames(path, w, h, bg):
    """The whole frames of a sheet: transparent = as in the frame before."""
    sheet = np.asarray(Image.open(path).convert("RGBA")).reshape(-1, h, w, 4)
    now = np.full((h, w, 3), bg, np.uint8)
    for f in sheet:
        now = np.where(f[..., 3:] > 0, f[..., :3], now)
        yield now


def far(rgb, bg):
    return np.abs(rgb.astype(np.float32) - bg).max(-1)


def polygon(points, shape):
    from PIL import ImageDraw
    i = Image.new("L", shape[::-1])
    ImageDraw.Draw(i).polygon(points, fill=255)
    return np.asarray(i) > 0


def shut(m, d, r, smallest=40):
    """`m` with its slits and holes closed, but those that are plate between head, hat and arm."""
    p = np.pad(m, 20)
    p = nd.binary_closing(p, disk(r))
    holes, n = nd.label(nd.binary_fill_holes(p) & ~p)
    for k, (rows, cols) in enumerate(nd.find_objects(holes), 1):
        hole = holes[rows, cols] == k
        plate = np.pad(d, 20)[rows, cols][hole].mean() < 2
        if not (plate and hole.sum() > smallest and (rows.start + rows.stop) / 2 < SHOULDERS + 20):
            p[rows, cols] |= hole
    return p[20:-20, 20:-20]


def seen(d, smallest):
    """What a frame shows of the figure by itself."""
    m = nd.binary_opening(d > 6, disk(1)) | (d > 30)
    p = nd.binary_opening(shut(m, d, 6, smallest), disk(2))
    labels, n = nd.label(p)
    if n > 1:
        size = nd.sum(p, labels, range(1, n + 1))
        p = np.isin(labels, [k + 1 for k in range(n) if size[k] > 60])
    return p


class Laid:
    """A part of the idle pose laid over the frames: scale and place found frame by frame."""

    def __init__(self, light, cut, window, start):
        self.light, self.cut, self.window, self.at = light, cut, window, np.array(start, float)
        self.start = self.at.copy()

    def warp(self, img, p, shape, order=1):
        sx, sy, tx, ty = p
        return nd.affine_transform(img, np.array([[1 / sy, 0], [0, 1 / sx]]), [-ty / sy, -tx / sx], shape, order=order)

    def fit(self, d, free):
        """`d`: how far the frame is from the plate; `free`: which numbers may move."""
        soft = nd.gaussian_filter(np.minimum(d, 40), 1.2)
        rows, cols = self.window
        unit = np.array([.004, .004, 1.5, 1.5])
        first = self.at.copy()

        def off(q):
            p = first.copy()
            p[free] += q * unit[free]
            a = self.warp(self.light, p, soft.shape)[rows, cols]
            b = soft[rows, cols]
            gain = (a * b).sum() / max((a * a).sum(), 1e-6)
            moved = (p - self.start) / np.array([.06, .06, 25, 25])
            return ((a * gain - b) ** 2).mean() + .5 * (moved ** 2).sum()

        n = len(free)
        simplex = np.vstack([np.zeros(n), np.eye(n) * 2])
        self.at[free] += minimize(off, np.zeros(n), method="Nelder-Mead", options={
            "initial_simplex": simplex, "xatol": .05, "fatol": .001, "maxiter": 160}).x * unit[free]
        return self.at.copy()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("character")
    ap.add_argument("out")
    ap.add_argument("--check")
    a = ap.parse_args()
    with open(os.path.join(a.character, "character.toml"), "rb") as f:
        toml = tomllib.load(f)
    night = toml["animations"]["sleeping"]
    (w, h), rect = night["size"], night["rect"]
    c = toml["colors"]["background"].lstrip("#")
    bg = np.array([int(c[i:i + 2], 16) for i in (0, 2, 4)], np.uint8)
    idle = np.asarray(Image.open(os.path.join(a.character, "poses/idle.png")).convert("RGB"))
    d = far(idle, bg)
    whole = nd.binary_fill_holes(nd.binary_closing(nd.binary_opening(d > 5, disk(1)), disk(5)))
    whole = nd.binary_opening(whole, disk(3))
    labels, n = nd.label(whole)
    whole = labels == 1 + np.argmax(nd.sum(whole, labels, range(1, n + 1)))
    arms = [polygon(p, whole.shape) for p, _ in ARMS]
    body = whole & ~arms[0] & ~arms[1]
    body[:290] = False  # the head and the shoulders are always seen
    # The tails come out from under the waistcoat without a step.
    body &= ~polygon([(612, 440), (700, 440), (700, 580), (627, 580)], whole.shape)
    body &= ~polygon([(424, 440), (330, 440), (330, 580), (401, 580)], whole.shape)
    light = nd.gaussian_filter(np.minimum(d, 40), 1.6)
    k = w / (rect[2] - rect[0]), h / (rect[3] - rect[1])
    start = [k[0], k[1], -rect[0] * k[0], -rect[1] * k[1]]
    soft = lambda m: nd.gaussian_filter(m.astype(np.float32), 1.0)
    everywhere = slice(0, w)
    # Of the arms only what the night hides, the undersides: the shoulders are seen, and move.
    under = whole & (np.arange(len(whole))[:, None] > 365)
    trunk = Laid(light, soft(body), (slice(BODY, h), everywhere), start)
    sides = [Laid(light * arm, soft(under & arm), (slice(150, 330), cols), start)
             for arm, cols in zip(arms, (slice(55, 125), slice(238, 295)))]

    all_frames = list(frames(os.path.join(a.character, night["file"]), w, h, bg))
    ds = [far(f, bg) for f in all_frames]

    def track(part, order, free):
        got = {}
        part.at = part.start.copy()
        for i in order:
            got[i] = part.fit(ds[i], free)
        return got

    # From the idle ends of the sheet towards the sleep in the middle.
    n = len(ds)
    path = {}
    path.update(track(trunk, range(0, n // 2), [0, 1, 2, 3]))
    path.update(track(trunk, range(n - 1, n // 2 - 1, -1), [0, 1, 2, 3]))
    place = nd.gaussian_filter1d(np.array([path[i] for i in range(n)]), 1.5, axis=0)
    armed = []
    for side, (_, ranges) in zip(sides, ARMS):
        got = np.full((n, 4), np.nan)
        for lo, hi in ranges:
            span = range(lo, hi) if lo == 0 else range(hi - 1, lo - 1, -1)
            for i in span:
                # With the body's scale, a little to the side.
                side.at = place[i].copy()
                side.start = place[i].copy()
                if i > lo and lo == 0 and not np.isnan(got[i - 1]).any():
                    side.at[2:] += got[i - 1][2:] - place[i - 1][2:]
                got[i] = side.fit(ds[i], [2, 3])
            got[lo:hi] = nd.gaussian_filter1d(got[lo:hi], 1.5, axis=0, mode="nearest")
            got[lo:hi, 2:] = place[lo:hi, 2:] + np.clip((got - place)[lo:hi, 2:], -ARM_MOVES, ARM_MOVES)
        armed.append(got)

    out = np.zeros((n, h, w), np.uint8)
    for i in range(n):
        legs = trunk.warp(trunk.cut, place[i], (h, w))
        smallest = 1200 if i in CAP else 40
        own = seen(ds[i], smallest)
        if i in STRAY:
            own[SHINS:] &= nd.binary_dilation(legs > .5, disk(1))[SHINS:]
        if i in SLEEVES:
            own |= polygon(SLEEVES[i], own.shape)
        alpha = np.maximum(soft_edge(own), legs)
        for side, got in zip(sides, armed):
            if not np.isnan(got[i]).any():
                alpha = np.maximum(alpha, side.warp(side.cut, got[i], (h, w)))
        # No slits between the parts, and a clean edge.
        alpha = np.maximum(alpha, soft_edge(shut(alpha > .5, ds[i], 5, smallest)))
        alpha = np.clip((nd.gaussian_filter(alpha, .6) - .3) / .5, 0, 1)
        out[i] = np.round(alpha * 15).astype(np.uint8) * 17
    Image.fromarray(out.reshape(n * h, w)).save(a.out, optimize=True)
    print(a.out, os.path.getsize(a.out), "bytes; body", place[0].round(3), place[n // 2].round(3), place[-1].round(3))
    if a.check:
        os.makedirs(a.check, exist_ok=True)
        sky = np.array([190, 215, 235], np.float32)
        for t in range(0, n, 28):
            tiles = []
            for i in range(t, min(t + 28, n)):
                m = out[i][..., None] / 255
                f = np.clip(bg + (all_frames[i].astype(np.float32) - bg) / .6, 0, 255)
                tiles.append((f * m + sky * (1 - m)).astype(np.uint8))
            tiles += [np.zeros_like(tiles[0])] * (-len(tiles) % 7)
            rows = [np.hstack(tiles[r:r + 7]) for r in range(0, len(tiles), 7)]
            Image.fromarray(np.vstack(rows)).save(os.path.join(a.check, f"{t:03}.png"))


def soft_edge(m):
    return nd.gaussian_filter(m.astype(np.float32), .8)


if __name__ == "__main__":
    main()
