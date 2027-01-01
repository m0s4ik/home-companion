<h1 align="center">🎩 home-companion</h1>

<h3 align="center">An old smart display becomes Home Assistant's butler.</h3>

<p align="center">
<a href="https://github.com/m0s4ik/home-companion/releases/latest"><img src="https://img.shields.io/github/v/release/m0s4ik/home-companion?logo=github&label=Release" alt="Latest release"></a>
<a href="https://www.home-assistant.io"><img src="https://img.shields.io/badge/Home%20Assistant-voice%20satellite-41BDF5?logo=homeassistant&logoColor=white" alt="A voice satellite for Home Assistant"></a>
<a href="https://m0s4ik.github.io/home-companion/"><img src="https://img.shields.io/badge/Website-a%20tour%20with%20pictures-d4ab63" alt="The web page"></a>
<a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue" alt="GPL-3.0-or-later"></a>
<a href="https://buymeacoffee.com/m0s4ik"><img src="https://img.shields.io/badge/Buy%20me%20a%20coffee-m0s4ik-FFDD00?logo=buymeacoffee&logoColor=black" alt="Buy me a coffee"></a>
</p>

<p align="center">
<a href="#what-it-does">What it does</a> ·
<a href="#supported-devices">Devices</a> ·
<a href="#install">Install</a> ·
<a href="#new-in-09">New in 0.9</a> ·
<a href="#on-the-screen">On the screen</a> ·
<a href="#how-it-works">How it works</a> ·
<a href="#read-more">Read more</a>
</p>

<p align="center"><img src="docs/images/devices-hero.webp" width="900" alt="A white Echo Show 5 in front of a larger, black ThinkSmart View, each with Alfred's home screen: the Radio widget with a station on air on the first; a reminder, a timer and AirPlay music on the second"></p>

**home-companion** is a light voice companion with a face: **Alfred**, an elderly butler who hears "Okay Alfred" on the
device, answers aloud and keeps the timers, the music and the house at hand. The thinking is done by **the AI you
already set up in Home Assistant** (Google Gemini, OpenAI, Anthropic): no API key on the device, no cloud of ours.

## What it does

- **Talk to it.** The wake word is heard on the device; Home Assistant's voice pipeline does the rest, and the answer is
  spoken and written. "Okay Alfred" over an answer interrupts it.
- **Quick things, at once.** The time, timers, alarms, the volume, music, radio and sounds work with the Wi-Fi down.
- **[From room to room](docs/features.md#-from-room-to-room-the-intercom).** "Tell the kitchen dinner is ready" plays
  there in your own voice; "call the kitchen" rings there.
- **[The house, with a safety net](docs/features.md#-the-house-with-a-safety-net).** Lights act with an Undo, blinds ask
  first, locks, alarms, doors and gates are never moved by voice.
- **[The house, later](docs/features.md#-the-house-later).** "At eight set the blind to 20%", "every weekday at seven":
  Home Assistant does it, also with the device off, and one list on every screen says what is to come.
- **[Only its own room](docs/features.md#-only-its-own-room).** In a child's room: the voice moves what is there, the rest
  of the house and the settings wait for a PIN on the screen.
- **[Home Assistant on the screen](docs/features.md#-home-assistant-on-the-screen).** Your dashboard, or the
  [board](docs/features.md#%EF%B8%8F-the-board-your-home-assistant-tiles): tiles drawn by the device, set up from a phone.
- **[Music](docs/features.md#-airplay-music-and-screen-mirroring).** AirPlay,
  [internet radio](docs/features.md#-internet-radio) and twelve [background sounds](docs/features.md#%EF%B8%8F-background-sounds);
  a player for [Music Assistant](docs/features.md#-music-assistant-preview), in preview.
- **[Memories, reminders and lists](docs/features.md#-memories-reminders-and-lists)**, kept on the device.
- **[A home with widgets](docs/features.md#-the-home-screen)**: weather, shopping, markets, cities, notes, sensors.
- **[A panel in the browser](docs/features.md#%EF%B8%8F-the-browser-panel-and-the-remote-screen)** for the settings, from a
  phone or a PC at home.

Every part, with its pictures: **[docs/features.md](docs/features.md)**.

## Supported devices

| Device | State | Its Debian | Install |
|---|---|---|---|
| **Lenovo ThinkSmart View** (CD-18781Y), 2 GB, 8" 1280 x 800 | Supported | [thinksmart-view-debian](https://github.com/m0s4ik/thinksmart-view-debian) | [Guide](docs/install.md#thinksmart-view) |
| **Amazon Echo Show 5, 1st generation** (2019, `checkers`), 1 GB, 5.5" 960 x 480 | Supported | [echo-show-debian](https://github.com/m0s4ik/echo-show-debian) | [Guide](docs/install.md#echo-show-5), after an unlock |

What each of them does:

| | ThinkSmart View | Echo Show 5 |
|---|:---:|:---:|
| Voice, timers, widgets, board, intercom, radio, sounds | ✅ | ✅ |
| AirPlay music | ✅ | ✅ |
| AirPlay screen mirroring | ✅ | no |
| Home Assistant's dashboard on the screen | ✅ | no: the board |
| Suspend, light sensor | ✅ | no |
| Bluetooth | ✅ | no |
| Photos with its camera | ✅ | no |

The other Echo Show models are untested.

## Install

From a Linux or macOS computer. The device's own Debian goes on first; then you finish from a phone, and the device
downloads home-companion by itself.

**ThinkSmart View**, as it comes from Lenovo:

```sh
curl -fsSL https://raw.githubusercontent.com/m0s4ik/thinksmart-view-debian/main/image/tools/install.sh | sh -s -- --app home-companion
```

**Echo Show 5**, once you have [unlocked it](docs/install.md#echo-show-5):

```sh
curl -fsSL https://raw.githubusercontent.com/m0s4ik/echo-show-debian/main/tools/install.sh | sh
```

> [!WARNING]
> On the ThinkSmart View everything on the device is replaced: the copy the script makes first is the only way back to
> Lenovo's software, keep it. The unlock of an Echo Show 5 is done by hand, erases it and can leave it dead for good.

**Already on its Debian?** On the device, over ssh, the same on both; again to upgrade:

```sh
curl -fsSL https://raw.githubusercontent.com/m0s4ik/home-companion/main/packaging/get.sh | sh
```

What you need, every step and the options: **[docs/install.md](docs/install.md)**. Later versions install from the
screen: Settings → About.

## New in 0.9

All of it in preview:

- **[Wake up to the radio](docs/features.md#%EF%B8%8F-timers-alarms-and-reminders-on-the-device)**: one of your stations instead of the bell. If it does not play, the bell rings.
- **[Good morning](docs/features.md#%EF%B8%8F-timers-alarms-and-reminders-on-the-device)**: stop the alarm, and he tells you the time, the weather and your day.
- **[Timers and alarms by voice](docs/features.md#%EF%B8%8F-timers-alarms-and-reminders-on-the-device)**: "add five minutes to the timer", "skip the next alarm", "don't wake me up tomorrow".
- **[Music that goes off by itself](docs/features.md#-internet-radio)**: "turn off the radio in half an hour".
- **[The agenda](docs/features.md#%EF%B8%8F-the-agenda-preview)**: the week from Home Assistant's calendars, "what do I have on Monday?", and "add the dentist on Thursday at three", which he always asks you to confirm.
- **[His own volume](docs/features.md#-his-voice-and-the-night-preview)**: his voice lower or louder than the music, and a limit for the night.
- **[Cards with buttons](docs/automations.md)**: your automation asks, you answer with a touch; and the alarm tells Home Assistant when it rings.
- **[Recipes, one step at a time](docs/features.md#-recipes-one-step-at-a-time-preview)**: your AI writes the recipe on the screen, "next step" turns the page, and a touch sets the step's timer.
- **Settings on one page**: eight rows, each saying how it stands.

<p align="center">
<img src="docs/images/new-alarm-radio.png" width="400" alt="New alarm: 07:00, Monday to Friday, and under Wakes you with the bell or one of the favourite stations">
<img src="docs/images/good-morning-read.png" width="400" alt="Good morning: the weather, the day's appointments and reminders, read whole on the screen">
</p>

Everything, version by version: [Releases](https://github.com/m0s4ik/home-companion/releases).

## On the screen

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

## How it works

<p align="center"><picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/images/architecture-dark.webp">
<img src="docs/images/architecture-light.webp" width="640" alt="On the device, the body (wake word, timers, screen) and the brain (memory, reminders, lists and a safety gate). In Home Assistant, speech to text, your AI, the voice, and the house. One request in six steps: 1, your voice goes to Home Assistant over Wyoming; 2, its words go to your AI; 3, the AI uses the brain's tools over MCP; 4, through the safety gate, a command reaches the house over the WebSocket API: lights at once, blinds ask first, locks never; 5, the answer becomes a voice; 6, the device plays it">
</picture></p>

Home Assistant does the thinking; the device is its body. Only what a normal Home Assistant installation has is
used: Wyoming, the MCP client, the WebSocket API with the token from the QR link, `ai_task`. No add-ons, no MQTT,
no second key.

Your scripts exposed to Assist work as tools. Your automations' sentence triggers still run first: Home Assistant
checks them before the AI agent whenever the request comes through the voice pipeline, even with "prefer local
intents" off. Only the answer to a follow-up question goes straight to the agent.

An automation can put a card on the home or wake the screen, and hears when a card is tapped or a conversation starts:
[docs/automations.md](docs/automations.md).

## Read more

| | |
|---|---|
| **Using it** | [Features](docs/features.md) · [Automations](docs/automations.md) · [Languages](docs/languages.md): Italian, English, Dutch, German |
| **Installing it** | [Install](docs/install.md) · [The installer in detail](packaging/README.md) |
| **Working on it** | [Build from source](docs/building.md) · [Contributing](AGENTS.md) · [Design](docs/design.md) · [The screen](docs/ui.md) |
| **Licences** | [Licences and credits](docs/credits.md) |

If it saved you some time, you can [buy me a coffee ☕](https://buymeacoffee.com/m0s4ik): it keeps the next one coming.

## Licence

GPL-3.0-or-later ([LICENSE](LICENSE)); the character Alfred is CC0-1.0. It stands on other people's work, all named in
[docs/credits.md](docs/credits.md). ⚠️ Two of the stop words were trained on voices for **non-commercial use only**:
[what that means](docs/credits.md).

An independent project, not affiliated with Home Assistant, Lenovo or Amazon; ThinkSmart, Echo and Echo Show are
trademarks of their owners.
