#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Compares screenshots with the golden references, pixel by pixel (PNG decoded with the
standard library only: 8-bit RGB/RGBA, not interlaced, as home-companion and Slint write them).

usage: check-golden.py GOLDEN_DIR NEW_DIR [STATE...]

Every GOLDEN_DIR/<state>.png must exist in NEW_DIR with identical pixels. On a difference it
prints how many pixels differ and their bounding box. Regenerate the references with
tools/update-golden.sh when the screen (ui/), a character or a locale changes on purpose.
"""
import os
import struct
import sys
import zlib

STATES = ["home", "cards", "home-bare", "cards-bare", "home-look", "home-look-bare", "listening", "thinking", "speaking", "error", "offline", "audio-down", "ringing", "volume", "altro", "chat", "timers", "settings", "language", "screen", "music", "setup", "night", "starting", "suspend", "new-timer", "new-alarm", "widget", "widget-medium", "widget-line", "widget-compact", "widget-weather", "widget-weather-compact", "widget-weather-tomorrow", "widget-weather-line", "widget-quotes", "widget-quotes-line", "widget-cities", "trends", "city", "widget-notes", "notes", "scheduled", "scheduled-all", "scheduled-end", "scheduled-sure", "scheduled-empty", "scheduled-offline", "scheduled-not-admin", "widget-sensors", "widget-check", "widget-playing", "widget-home", "trends-sensors", "widgets", "widget-radio", "widget-radio-idle", "widget-radio-line", "widget-radio-empty", "widget-radio-empty-line", "radio", "stations", "news", "news-on", "more-full", "widget-sounds", "sounds", "widget-intercom", "widget-intercom-two", "widget-intercom-many", "widget-intercom-alone", "widget-intercom-line", "intercom", "intercom-many", "intercom-incoming", "intercom-call", "intercom-message", "intercom-record", "far-bell", "far-bell-asked", "timers-from-room", "ringing-from-room", "settings-panel", "panel-ask", "panel-ask-pin", "panel-blocked", "settings-panel-remote", "remote-sign", "remote-ask", "settings-player-off", "settings-player", "settings-player-servers", "player-ask", "player-ask-pin", "music-assistant", "music-timer", "radio-timer", "poses", "board", "board-confirm", "board-empty", "board-intro", "widget-custom", "widget-custom-line", "cards-quiet", "camera-card", "camera-card-long", "camera-page-away", "camera-page-long", "later-set", "later-set-card", "later-missed", "widget-shopping", "widget-weather-medium", "widget-weather-tomorrow-compact", "board-away", "board-light", "board-light-960x480", "board-cover", "board-media", "board-climate", "card-pose", "settings-conversation", "settings-radio", "settings-voice", "memories-off", "settings-volume", "settings-advanced", "settings-advanced-no-suspend", "settings-ha-check", "house-ask-pin", "pin-page", "pin-wait", "pin-broken", "pin-scheduled", "room-lock", "room-lock-no-room", "room-lock-repair", "room-lock-on", "room-lock-new", "to-check", "home-lost", "mic-off", "mic-off-compact", "mic-off-settings", "mic-off-night", "cord-out-20", "cord-out-24", "cord-out-30", "cord-out-33", "cord-lit-33", "cord-lit-38", "ha", "ha-pick-assistant", "ha-assistant", "ha-pick-model", "ha-pick-model-free", "ha-restart", "ha-done", "ha-fix", "ha-left", "first-language", "updating", "ringing-alarm", "ringing-alarm-radio", "alarm-radio", "new-alarm-radio", "alarm-snoozed", "alarm-skipped", "alarm-settings", "good-morning", "good-morning-read", "sunrise-start", "sunrise-early", "sunrise-middle", "sunrise-end", "sunrise-ringing", "sunrise-ringing-radio", "camera-card-buttons", "home-card-buttons", "home-card-urgent", "home-card-buttons-locked", "home-card-asked", "home-card-failed", "settings-volume-night", "agenda", "agenda-end", "agenda-empty", "agenda-offline", "agenda-confirm", "agenda-confirm-960x480", "home-agenda-notice", "recipe-ingredients", "recipe-step", "recipe-step-timer", "recipe-step-long", "recipe-last", "recipe-step-scroll", "recipe-finished", "home-recipe-card", "altro-recipe"]


def paeth(a, b, c):
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    return b if pb <= pc else c


def decode(path):
    with open(path, "rb") as f:
        data = f.read()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError(f"{path}: not a PNG")
    pos, idat = 8, b""
    width = height = bpp = None
    while pos < len(data):
        (length,) = struct.unpack(">I", data[pos:pos + 4])
        kind = data[pos + 4:pos + 8]
        body = data[pos + 8:pos + 8 + length]
        pos += 12 + length
        if kind == b"IHDR":
            width, height, depth, color, _, _, interlace = struct.unpack(">IIBBBBB", body)
            if depth != 8 or color not in (2, 6) or interlace:
                raise ValueError(f"{path}: only 8-bit RGB/RGBA non-interlaced PNGs")
            bpp = 3 if color == 2 else 4
        elif kind == b"IDAT":
            idat += body
        elif kind == b"IEND":
            break
    raw = zlib.decompress(idat)
    stride = width * bpp
    out = bytearray(height * stride)
    prev = bytearray(stride)
    p = 0
    for y in range(height):
        ft = raw[p]
        line = bytearray(raw[p + 1:p + 1 + stride])
        p += 1 + stride
        if ft == 1:
            for i in range(bpp, stride):
                line[i] = (line[i] + line[i - bpp]) & 0xFF
        elif ft == 2:
            for i in range(stride):
                line[i] = (line[i] + prev[i]) & 0xFF
        elif ft == 3:
            for i in range(stride):
                left = line[i - bpp] if i >= bpp else 0
                line[i] = (line[i] + ((left + prev[i]) >> 1)) & 0xFF
        elif ft == 4:
            for i in range(stride):
                left = line[i - bpp] if i >= bpp else 0
                upleft = prev[i - bpp] if i >= bpp else 0
                line[i] = (line[i] + paeth(left, prev[i], upleft)) & 0xFF
        out[y * stride:(y + 1) * stride] = line
        prev = line
    if bpp == 3:  # to RGBA
        rgba = bytearray(width * height * 4)
        rgba[0::4], rgba[1::4], rgba[2::4] = out[0::3], out[1::3], out[2::3]
        rgba[3::4] = b"\xff" * (width * height)
        out = rgba
    return width, height, bytes(out)


def compare(golden, new):
    with open(golden, "rb") as g, open(new, "rb") as n:
        if g.read() == n.read():  # the same file has the same pixels: no need to decode it (one second each)
            return None
    gw, gh, gp = decode(golden)
    nw, nh, np = decode(new)
    if (gw, gh) != (nw, nh):
        return f"size {nw}x{nh}, golden {gw}x{gh}"
    if gp == np:
        return None
    n, x0, y0, x1, y1 = 0, gw, gh, -1, -1
    for i in range(0, len(gp), 4):
        if gp[i:i + 4] != np[i:i + 4]:
            n += 1
            x, y = (i // 4) % gw, (i // 4) // gw
            x0, y0, x1, y1 = min(x0, x), min(y0, y), max(x1, x), max(y1, y)
    return f"{n} pixels differ in x {x0}-{x1}, y {y0}-{y1}"


def small_states(golden_dir):
    """The references at the small layout's size: a page's are there once it is drawn with it."""
    found = (f[:-len(".png")] for f in os.listdir(golden_dir) if f.endswith("-960x480.png"))
    return [s for s in found if s not in STATES]


def main():
    if len(sys.argv) < 3:
        print(__doc__)
        sys.exit(2)
    golden_dir, new_dir = sys.argv[1], sys.argv[2]
    states = sys.argv[3:] or STATES + sorted(small_states(golden_dir))
    bad = 0
    for s in states:
        g, n = os.path.join(golden_dir, f"{s}.png"), os.path.join(new_dir, f"{s}.png")
        if not os.path.exists(g) or not os.path.exists(n):
            print(f"FAIL {s}: missing {g if not os.path.exists(g) else n}")
            bad += 1
            continue
        diff = compare(g, n)
        print(f"{'ok  ' if diff is None else 'FAIL'} {s}{'' if diff is None else ': ' + diff}")
        bad += diff is not None
    print("PASS" if not bad else f"FAIL ({bad})")
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
