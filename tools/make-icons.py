#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""Writes the body's icons as SVG files, one per (name, size), and icons.slint: a global of
`image` properties (`Icons.home-48`), into crates/home-companion/ui/design/.

Slint draws an SVG `Image` by rasterizing it with resvg at the item's size (femtovg and the
software renderer with embedded files: at run time), then `colorize` tints it. One file per size
keeps the name honest (`Icons.timer-32` is drawn 32 px) and lets either renderer draw the same
pixels.

Icon rule: filled Material Design Icons (no outline variants but More's, no brand
logos but Home Assistant's, for what opens or is Home Assistant), sized for the distance they are read from. The path data comes from @mdi/js
(Pictogrammers, Apache-2.0): `npm pack @mdi/js@7.4.47`, then pass its mdi.js.

usage: make-icons.py PATH/TO/mdi.js
"""
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
UI = os.path.join(ROOT, "crates/home-companion/ui/design")

# name -> sizes used. 48: the action band and tiles (seen across the room); 44: inside the gold
# disc; 40: the page header; 32: cards, weather, status; 28: rows, the HUD, in-card controls;
# 24: inside the timer ring, captions; 64: a notice.
USED = {
    # action band
    "view-dashboard": [48, 32, 28], "home-assistant": [48, 36, 32, 28], "view-grid-plus-outline": [48, 36], "home": [48, 44, 28],
    "message-plus": [48], "delete": [48], "close": [48, 36], "timer-plus": [48],
    "alarm-plus": [48], "skip-previous": [48, 36], "skip-next": [48, 36], "translate": [48, 28],
    "refresh": [48, 44], "download": [44], "pause": [44, 28, 24], "play": [44, 28], "plus": [48, 36],
    "minus": [36], "check": [44, 28],
    # tiles, headers, rows
    "forum": [48, 32], "music-note": [48, 32], "timer": [48, 32, 24], "cog": [48], "chevron-left": [40],
    "chevron-right": [28], "chevron-up": [48, 36], "brain": [48, 28], "account-voice": [48, 28],
    "volume-high": [28], "volume-medium": [28], "volume-low": [28], "volume-off": [28],
    "brightness-6": [28], "information": [28], "qrcode": [28], "cast-audio": [32, 24],
    "cast-connected": [32, 28],
    "power-sleep": [48, 28], "weather-night": [28], "wifi": [32, 28], "wifi-off": [32, 28],
    # the control center's tiles
    "bluetooth": [32], "bluetooth-off": [32], "microphone": [44, 32, 28],
    # unlinking Home Assistant (its own sign, not the X that closes)
    "link-variant-off": [48],
    # "falso allarme": the wake word heard by mistake
    "ear-hearing-off": [48],
    # cards, status, dialogs
    "bell": [32, 28], "bell-off": [32, 28], "help-circle": [48], "cloud-off": [32], "cloud": [20], "sync": [28, 12], "camera": [44, 32], "image-multiple": [48, 28], "microphone-off": [32], "alert-circle": [64, 32],
    "wifi-strength-1": [32, 28], "wifi-strength-2": [32, 28], "wifi-strength-3": [32, 28], "wifi-strength-4": [32, 28], "wifi-strength-off-outline": [32, 28], "check-circle": [48, 32], "undo": [36], "cart": [48, 32, 28], "calendar-clock": [48, 32, 28], "alarm": [40, 32, 28, 24], "cellphone": [28], "timer-sand-full": [48],
    # access from the browser (the panel): the dialog, the blocked card
    "monitor-cellphone": [48, 32, 28],
    # weather (the date line, the widget's columns; 28: the widget's header)
    "weather-sunny": [32], "weather-night-partly-cloudy": [32], "weather-partly-cloudy": [32, 28],
    "weather-cloudy": [32], "weather-rainy": [32], "weather-pouring": [32],
    "weather-snowy": [32], "weather-snowy-rainy": [32], "weather-fog": [32],
    "weather-hail": [32], "weather-lightning": [32], "weather-lightning-rainy": [32],
    "weather-windy": [32], "weather-windy-variant": [32],
}
USED["weather-night"] = [32, 28]
# the weather widget's big block: the sky (112 on the normal home, 144 on the compact one), the
# sunrise and the sunset
for _k in ["weather-sunny", "weather-night", "weather-partly-cloudy", "weather-cloudy",
           "weather-rainy", "weather-pouring", "weather-snowy", "weather-snowy-rainy", "weather-fog",
           "weather-hail", "weather-lightning", "weather-lightning-rainy", "weather-windy",
           "weather-windy-variant"]:
    USED[_k] = sorted(set(USED[_k]) | {112, 144}, reverse=True)
USED.update({"weather-sunset-up": [24], "weather-sunset-down": [24]})
# the widget's pages configured from the browser (markets, other cities, notes, Home Assistant's
# sensors, what to check, what plays, who is home): their headers and the one-row card
USED.update({"chart-line": [28], "earth": [28], "note-text": [28], "gauge": [28],
             "door-open": [28], "battery-alert": [28], "account-group": [28]})
USED["music-note"] = [48, 32, 28]
# the radio: the widget's header and the page's bar, the transport in the widget, the
# favourites' playing mark, the stations' heart (filled: kept; with a plus: not yet); More's
# Widgets tile and its row
USED.update({"radio": [32, 28], "equalizer": [28], "heart": [36], "heart-plus": [36],
             "widgets": [48, 28]})
# the Radio page's bar: the radio off
USED["stop"] = [36]
USED["pause"] = [44, 36, 28, 24]
USED["play"] = [44, 36, 28]
# the background sounds: each sound's glyph (the widget's pads, the page's tiles), the widget's
# header, the widget's sleep timer and its key that turns them all off
for _k in ["weather-pouring", "fireplace", "weather-lightning", "weather-windy", "waves", "water",
           "bird", "weather-night", "coffee", "train", "waveform", "sine-wave"]:
    USED[_k] = sorted(set(USED.get(_k, [])) | {36}, reverse=True)
USED["waveform"] = sorted(set(USED["waveform"]) | {28}, reverse=True)
USED["stop"] = [36, 28]
USED["timer"] = [48, 32, 28, 24]
# the news: the sources' row and the small layout's action
USED["newspaper"] = [48, 28]
# the radio's place for one more station
USED["plus"] = [48, 36, 28]
# the intercom's widget: its header, a room's call (its message: the microphone)
USED["phone"] = [28]
# Settings: the row Advanced; More: the tile Radio, or Sounds
USED["cog"] = [48, 28]
USED["radio"] = [48, 32, 28]
USED["waveform"] = [48, 36, 28]
# "Only its own room": its row in Settings, the PIN pad's delete key
USED.update({"lock": [28], "backspace": [36]})

# the recipe's page and card: the next step, the one before, the voice stopped
USED.update({"chef-hat": [48, 32, 28], "arrow-right": [44], "arrow-left": [48]})
USED["stop"] = [48, 36, 28]
USED["chevron-down"] = [28]


# Home Assistant's own mark, as its frontend draws it (Apache-2.0; a trademark of the Open Home
# Foundation, used for what it is: https://design.home-assistant.io/#brand/logo). Never in a disc or a
# coloured shape, one light colour on the dark.
# src/resources/home-assistant-logo-svg.ts of home-assistant/frontend at 0fbcd599
HOME_ASSISTANT = (
    "m12.151 1.5882c-.3262 0-.6523.1291-.8996.3867l-8.3848 8.7354c-.0619.0644-.1223.1368-.1807.2154-."
    "0588.0789-.1151.1638-.1688.2534-.2593.4325-.4552.9749-.5232 1.4555-.0026.018-.0076.0369-.0094.05"
    "48-.0121.0987-.0184.1944-.0184.2857v8.0124a1.2731 1.2731 0 001.2731 1.2731h7.8313l-3.4484-3.593a"
    "1.7399 1.7399 0 111.0803-1.125l2.6847 2.7972v-10.248a1.7399 1.7399 0 111.5276-0v7.187l2.6702-2.7"
    "82a1.7399 1.7399 0 111.0566 1.1505l-3.7269 3.8831v2.7299h8.174a1.2471 1.2471 0 001.2471-1.2471v-"
    "8.0375c0-.0912-.0059-.1868-.0184-.2855-.0603-.4935-.2636-1.0617-.5326-1.5105-.0537-.0896-.1101-."
    "1745-.1684-.253-.0588-.079-.1191-.1513-.181-.2158l-8.3848-8.7363c-.2473-.2577-.5735-.3866-.8995-"
    ".3864"
)


def main():
    js = open(sys.argv[1]).read()
    mdi = {re.sub(r"(?<!^)(?=[A-Z0-9])", "-", k[3:]).lower(): v
           for k, v in re.findall(r'export var (mdi\w+) = "([^"]+)";', js)}
    mdi["home-assistant"] = HOME_ASSISTANT
    lines = [
        "// SPDX-License-Identifier: GPL-3.0-or-later",
        "// SPDX-FileCopyrightText: 2026 Andrea Mattera",
        "",
        "// The body's icons: Material Design Icons 7.4.47 (Pictogrammers, Apache-2.0; the SVG files",
        "// in icons/ carry that licence, see icons/LICENSE), filled glyphs, one SVG per size in",
        "// icons/<size>/<name>.svg, and Home Assistant's own mark. Written by tools/make-icons.py: do not edit by hand. Draw them",
        "// with `Icon` (buttons.slint): an Image with `colorize`, at exactly the size in the name.",
        "",
        "export global Icons {",
    ]
    n = 0
    for name in sorted(USED):
        for size in sorted(USED[name], reverse=True):
            d = os.path.join(UI, "icons", str(size))
            os.makedirs(d, exist_ok=True)
            with open(os.path.join(d, f"{name}.svg"), "w") as f:
                f.write(f'<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}" '
                        f'viewBox="0 0 24 24"><path fill="#fff" d="{mdi[name]}"/></svg>\n')
            lines.append(f'    out property <image> {name}-{size}: '
                         f'@image-url("icons/{size}/{name}.svg");')
            n += 1
    lines.append("}")
    with open(os.path.join(UI, "icons.slint"), "w") as f:
        f.write("\n".join(lines) + "\n")
    print(n, "icon files")


if __name__ == "__main__":
    main()
