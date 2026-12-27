# 🎩 home-companion

A **lightweight voice companion for Home Assistant** that turns an old smart display into a desk assistant with
a face: a wake word heard on the device, an animated character on the screen, local timers and alarms, AirPlay
music, and your Home Assistant one tap away. The thinking is done by **the AI you
already set up in Home Assistant** (Google Gemini, OpenAI, Anthropic): no API key on the device,
no cloud of ours.

It runs on the **Lenovo ThinkSmart View** and, as a preview, on the **Amazon Echo Show 5**
([supported devices](#supported-devices)); the first character is **Alfred**, an elderly butler.

**The web page, a tour with pictures: [m0s4ik.github.io/home-companion](https://m0s4ik.github.io/home-companion/).**

<p align="center"><img src="docs/images/devices.jpg" width="900" alt="An Echo Show 5 and a ThinkSmart View side by side, each with Alfred's home screen: the Radio widget with a station on air on the first; a reminder, a timer and AirPlay music on the second"></p>

[<img src="https://img.shields.io/badge/Website-m0s4ik.github.io%2Fhome--companion-d4ab63">](https://m0s4ik.github.io/home-companion/)
[<img src="https://img.shields.io/github/v/release/m0s4ik/home-companion?include_prereleases&logo=github&label=Release">](https://github.com/m0s4ik/home-companion/releases)
[<img src="https://img.shields.io/badge/Home%20Assistant-2026.11-41BDF5?logo=homeassistant&logoColor=white">](https://www.home-assistant.io)
[<img src="https://img.shields.io/badge/arch-arm64-informational">](#install)
[<img src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue">](LICENSE)
[<img src="https://img.shields.io/badge/Buy%20me%20a%20coffee-m0s4ik-FFDD00?logo=buymeacoffee&logoColor=black">](https://buymeacoffee.com/m0s4ik)

If this project saved you some time, you can also
[buy me a coffee ☕](https://buymeacoffee.com/m0s4ik): it keeps the next one coming.

## What it does

Every part in detail, with its pictures: **[docs/features.md](docs/features.md)**.

- **Talk to it**: "Okay Alfred" is heard on the device; the question goes to Home Assistant's voice pipeline and the
  answer is spoken and written on the screen.
- **Reflexes**: the time, timers, alarms, the volume, the music, the radio and the sounds are understood on the
  device, at once, with the Wi-Fi down.
- **From room to room**, new in 0.6: "tell the kitchen dinner is ready" plays there in your own voice, "call the
  kitchen" opens a call, "tell everyone" speaks on every satellite in the house.
- **The house, with a safety net**: lights act at once with an Undo; blinds and valves ask first; locks, alarms,
  doors and gates are never moved by voice.
- **Home Assistant on the screen**: your dashboard full screen, kept loaded, or the **board**, pages of tiles drawn
  by the device and set up from a phone (on the Echo Show 5 the board only).
- **The home and its widgets**: cards for what matters now, and a widget for the weather, the shopping, markets,
  other cities, notes, Home Assistant's sensors.
- **Internet radio** and **background sounds**: favourite stations from a free directory, and twelve
  sounds that play without the internet, both as widgets and by voice.
- **AirPlay**: music with its cover, and screen mirroring (on the Echo Show 5 the music only).
- **Memories, reminders and lists**, kept on the device and lent to your agent as tools.
- **The browser panel**: settings, widgets, the board and the remote screen from a phone or a PC at home.
- **Set up from the screen**: language, Home Assistant found on the network, a QR code. Nothing to type.
- **Light**: Rust, for small devices. On the ThinkSmart View the body uses ~120 MB, the reflexes ~140 MB.

<p align="center">
<img src="docs/images/listening.png" width="400" alt="Alfred with a hand to his ear: I'm listening, with the Stop and False alarm buttons">
<img src="docs/images/speaking.png" width="400" alt="Alfred answering: the question heard, the answer as text, a Stop button">
</p>
<p align="center">
<img src="docs/images/house-ask.png" width="400" alt="Living room blind: close it? No and Yes">
<img src="docs/images/board.png" width="400" alt="The board: lights, a fan, a shutter, a scene, a temperature with its curve and a slider">
</p>
<p align="center">
<img src="docs/images/widget-radio.png" width="400" alt="The Radio widget on the home while a station plays: its name, the song, pause, stop, three favourites and the volume keys">
<img src="docs/images/sounds.png" width="400" alt="The Sounds page: twelve sounds with a level each, and the timer">
</p>
<p align="center">
<img src="docs/images/intercom-incoming.png" width="400" alt="Call from Kitchen: Decline and Answer">
<img src="docs/images/widget-intercom-two.png" width="400" alt="The Intercom widget: Kitchen and Living room, each with Message and Call, and Tell everyone">
</p>

## Supported devices

| Device | State | System under it |
|---|---|---|
| **Lenovo ThinkSmart View** (CD-18781Y), 2 GB, 8" 1280 x 800 | **Supported** | [thinksmart-view-debian](https://github.com/m0s4ik/thinksmart-view-debian) |
| **Amazon Echo Show 5, 1st generation** (2019, `checkers`), 1 GB, 5.5" 960 x 480 | **Preview** | [echo-show-debian](https://github.com/m0s4ik/echo-show-debian) |

**About the Echo Show 5.** home-companion runs on a real one, on its own Debian 13: the voice, the screen, the touch and
the buttons work. AirPlay plays music there, without screen mirroring. The camera, Bluetooth, the Home Assistant view,
the light sensor and the suspend do not work. Its Debian,
[echo-show-debian](https://github.com/m0s4ik/echo-show-debian), needs a bootloader unlocked by the owner first, which
erases the device and can leave it unusable if it goes wrong. The other Echo Show models are untested.

## From your automations

An automation can put a card on the home (with a pose of Alfred, quiet or not), take it away, and wake or darken
the screen. The device fires events back: when a card's OK is tapped, and when a conversation starts and ends, so
the house can make room for the voice. All with Home Assistant's built-in `event` action and triggers, nothing to
install:
**[docs/automations.md](docs/automations.md)**.

## How it works

```
 the device (home-companion)                       Home Assistant
 ┌──────────────────────────────────┐              ┌─────────────────────────────────┐
 │ wake word, reflexes, timers,     │   Wyoming    │ voice pipeline: STT → agent →   │
 │ screen, audio, AirPlay           │ ───────────▶ │ TTS (yours, e.g. Gemini)        │
 │                                  │              │                                 │
 │ home-companion-brain             │  MCP (HTTP)  │ the agent "Alfred" uses the     │
 │ memory, reminders, gates         │ ◀─────────── │ device's tools                  │
 └──────────────────────────────────┘              └─────────────────────────────────┘
```

Home Assistant does the thinking; the device is its body. Only what a normal Home Assistant installation has is
used: Wyoming, the MCP client, the WebSocket API with the token from the QR link, `ai_task`. No add-ons, no MQTT,
no second key.

Your scripts exposed to Assist work as tools. Your automations' sentence triggers still run first: Home Assistant
checks them before the AI agent whenever the request comes through the voice pipeline, even with "prefer local
intents" off. Only the answer to a follow-up question goes straight to the agent.

## Install

Two steps, from a Linux or macOS computer: the device's own Debian, then home-companion, which the device downloads by
itself.

| | Lenovo ThinkSmart View | Amazon Echo Show 5, 1st generation |
|---|---|---|
| Before you start | nothing: it is written as it comes from Lenovo | the **bootloader unlocked** by you, by hand |
| What happens to the device | everything on it is replaced, after a copy to the computer | the unlock erases it; Debian then goes beside what is on it |
| You need | its power supply, a USB-A to USB-C cable, about 11 GB free, Python 3.10 or later | a micro-USB cable that carries data, `adb` and `fastboot`, Python 3.9 or later |

**Already running its Debian?** Go to [one command on the device](#already-on-its-debian-one-command-on-the-device).

### ThinkSmart View

On the computer:

```sh
curl -fsSL https://raw.githubusercontent.com/m0s4ik/thinksmart-view-debian/main/image/tools/install.sh | sh -s -- --app home-companion
```

It puts [thinksmart-view-debian](https://github.com/m0s4ik/thinksmart-view-debian) on the device over USB (Qualcomm's
EDL mode), with home-companion chosen in its setup. It says which buttons to press and asks before writing. ⚠️ It
**replaces everything on the device**: it first copies all of it to the computer (8 GB), the only way back to Lenovo's
software, so keep that copy (the folder `thinksmart-backup`, where you ran the command). It talks to the device with
[edl](https://github.com/bkerler/edl), and offers to install it when it is missing: that takes `git`, and Homebrew on
macOS. Add `--dry-run` to go through the steps with nothing written to the device, `--demo` to try it without a device.
The details, and what Linux needs to reach the USB device, are in the system's
[flashing guide](https://github.com/m0s4ik/thinksmart-view-debian/blob/main/docs/flashing.md#in-one-command).

Then [finish from a phone](#then-on-both-from-a-phone).

### Echo Show 5

1. **Unlock it**, following
   [the guide of the people who made the unlock](https://xdaforums.com/t/unlock-root-twrp-unbrick-amazon-echo-show-5-1st-gen-2019-checkers.4762900/).
   ⚠️ It is not ours and no script of ours does it. It erases the device, can leave it dead for good if it is
   interrupted, and does not work with every version of Fire OS: read all of it first.
2. **Install [echo-show-debian](https://github.com/m0s4ik/echo-show-debian)**, on the computer:

   ```sh
   curl -fsSL https://raw.githubusercontent.com/m0s4ik/echo-show-debian/main/tools/install.sh | sh
   ```

   It asks before writing and first copies the partition `boot` to the computer; `--restore` puts it back. Every step:
   [its installation guide](https://github.com/m0s4ik/echo-show-debian/blob/main/docs/install.md).

Then [finish from a phone](#then-on-both-from-a-phone).

### Then, on both, from a phone

The device restarts and shows a QR code and a six-digit code: scan the first with a phone, type the second in the
page that opens, give it the Wi-Fi and a login. Alfred is already ticked: the device downloads and installs
home-companion by itself. Then follow the screen: language → Home Assistant (found on the network) → QR code.

### Already on its Debian: one command, on the device

The same on a ThinkSmart View with thinksmart-view-debian and on an Echo Show 5 with echo-show-debian, over ssh:

```sh
curl -fsSL https://raw.githubusercontent.com/m0s4ik/home-companion/main/packaging/get.sh | sh
```

It downloads the latest release, checks it against its `SHA256SUMS` and runs its installer, which finds out which of
the two devices it is on and stops on any other. Nothing is asked (but your password, for `sudo`, if you are not
root): it installs the programs and the services, downloads the speech models of every language and starts; on the
ThinkSmart View it never lets apt replace the image's Mesa. Then follow the screen, as above. The same command again
upgrades, and keeps the configuration; a release candidate newer than the latest release stays. To remove it:
`/opt/home-companion/install.sh --uninstall`, as root (`--uninstall --purge` for the configuration too).

Options go after `| sh -s --`: `--release <tag>` for another release than the latest (a release candidate, which may
need the script of its own branch in place of `main`), and the installer's (`--language`, `--ha-url`, `--no-airplay`,
`--dry-run`…). They, and how to do it without this command, are in
[packaging/README.md](packaging/README.md).

### Updating, and the Wi-Fi

**Updating**: Settings → Info says when a newer release is out, and **Install** installs it (the
device restarts by itself, its settings stay; if the new version does not start, the one before comes back). It
looks once a day at the releases of `[update] repo` in `/etc/home-companion/home-companion.toml`, this repository by
default: point it at your fork to get your own builds. Release candidates are offered too with **Release candidates too** on the same page. The
repository is read from that root-owned file only, never from the screen. Or run the command above again.

To change the Wi-Fi later: `nmcli device wifi connect "<ssid>" password "<password>"` on the device.

## Languages

Italian, English, Dutch and German, complete: the screen (`locales/`), the reflexes' grammar
(`characters/alfred/grammar/`) and the speech model the installer downloads (the radio's and the sounds' reflexes are in
English and Italian for now: in Dutch and German those requests go through Home Assistant's agent). With any other
language set in Home Assistant, the device still works (Home Assistant answers in its language) without the local
reflexes. The German and Dutch texts of the newer parts (the widgets, the browser panel, the board, the radio,
the sounds, the intercom) are machine translations for now: corrections welcome.

Adding a language: a `locales/<lang>.toml`, a `characters/alfred/grammar/<lang>.toml`, the number words in
`crates/reflex/src/slots.rs`, and the [Vosk model](https://alphacephei.com/vosk/models) in the installer's
`VOSK_MODELS` table (and `--language`). For the character and Home Assistant: `[phrases.<lang>]` and
`persona.<lang>.md` in `characters/alfred/`, `crates/home-companion/src/ha/agent-prompt.<lang>.md` with its line in
`agent_prompt()` and the OpenAI hints in `speech_hints()` (both in `ha/setup.rs`); the brain's own words (yes/no
questions, the morning summary's fallback) in `Lang` of `crates/brain/src/house.rs`.

## Build from source

The release bundle, on any arm64 machine with Docker, as GitHub builds the releases:

```sh
docker run --rm -v "$PWD:/src" debian:13 /src/tools/release/container.sh 0.6.0
```

Cross-compiled from an amd64 Debian 13 with the arm64 multiarch libraries:

```sh
cargo build --release --target aarch64-unknown-linux-gnu -p home-companion --no-default-features --features fbdev,gpu
cargo run -p home-companion -- --simulator          # the screen in a window on a laptop
tools/release/build-bundle.sh 0.6.0                 # the release bundle
```

There the bundle also needs the web helper built for arm64 (`WEB_HELPER=<file>`), and `npm` (Debian's package `npm`) to
fetch the board's icons, or `MDI_JS=<file>`, the `mdi.js` of `@mdi/js` 7.4.47, instead:
[packaging/README.md](packaging/README.md#the-release-bundle).

Contributing, with or without a coding assistant: [AGENTS.md](AGENTS.md).
The design: [docs/design.md](docs/design.md) and the screen: [docs/ui.md](docs/ui.md).

## Licences and credits

- **home-companion**: GPL-3.0-or-later ([LICENSE](LICENSE)). The character Alfred (pictures, phrases, sounds):
  CC0-1.0 ([characters/alfred](characters/alfred)).
- Third parties, all listed in the release bundle's `THIRD-PARTY.md`: [UxPlay](https://github.com/FDH2/UxPlay)
  (GPL-3.0, patched: `tools/airplay/`), [femtovg](https://github.com/femtovg/femtovg) (MIT/Apache-2.0, patched:
  `third_party/`), [Slint](https://slint.dev) (GPL-3.0), [Vosk](https://alphacephei.com/vosk) (Apache-2.0),
  TensorFlow Lite Micro (Apache-2.0), [Material Design Icons](https://pictogrammers.com/library/mdi/) by
  Pictogrammers (Apache-2.0: the screen's icons and the board's, `icons/mdi.json` in the bundle),
  [gridstack.js](https://gridstackjs.com/) (MIT: the browser panel's board editor, `crates/panel/web/vendor/`).
- Background sounds (`sounds/ambient/`, taken from [Blanket](https://github.com/rafaelmardojai/blanket), mono and
  re-encoded): birds by kvgarlic, wind by felix.blume, stream by gluckose (CC0 1.0, freesound.org); fireplace by
  ezwa, coffee shop by stephan, summer night by Lisa Redfern (public domain, soundbible.com); rain by alex36917,
  storm by digifishmusic, waves by Luftrum ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)) and train
  by SDLx ([CC BY 3.0](https://creativecommons.org/licenses/by/3.0/)), from freesound.org. Titles, links and the
  changes made: [sounds/ambient/CREDITS.md](sounds/ambient/CREDITS.md). White and pink noise are generated.
- Wake word "Okay Alfred": [Tater Totterson](https://github.com/TaterTotterson/Tater-Wake-Words) (MIT); "stop":
  ESPHome's (Apache-2.0).
- ⚠️ The stop words **"basta" and "stop_alfred"** were trained here on synthetic speech that includes some
  [Piper](https://github.com/rhasspy/piper) voices whose datasets allow **non-commercial use only**. Fine for a
  personal device; if you build something commercial, retrain them (see
  [characters/alfred/stopword/README.md](characters/alfred/stopword/README.md)).

An independent project, not affiliated with Home Assistant, Lenovo or Amazon; ThinkSmart, Echo and Echo Show are
trademarks of their owners.
