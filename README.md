# 🎩 home-companion

A **lightweight voice companion for Home Assistant** that turns an old smart display into a desk assistant with
a face: a wake word heard on the device, an animated character on the screen, local timers and alarms, AirPlay
music and screen mirroring, and your Home Assistant dashboard one tap away. The thinking is done by **the AI you
already set up in Home Assistant** (Google Gemini, OpenAI, Anthropic): no API key on the device,
no cloud of ours.

The first device is the Lenovo ThinkSmart View (2 GB, a phone-class Snapdragon) running
[thinksmart-view-debian](https://github.com/m0s4ik/thinksmart-view-debian); the first character is **Alfred**, an
elderly butler.

A short tour with pictures: **[m0s4ik.github.io/home-companion](https://m0s4ik.github.io/home-companion/)**.

<p align="center"><img src="docs/images/device-home.png" width="760" alt="A ThinkSmart View showing Alfred's home screen: the clock, the date and the weather, a reminder, a timer and AirPlay music, the gramophone at Alfred's feet, the HA, Talk and More buttons"></p>

[<img src="https://img.shields.io/github/v/release/m0s4ik/home-companion?include_prereleases&logo=github&label=Release">](https://github.com/m0s4ik/home-companion/releases)
[<img src="https://img.shields.io/badge/Home%20Assistant-2026.11-41BDF5?logo=homeassistant&logoColor=white">](https://www.home-assistant.io)
[<img src="https://img.shields.io/badge/arch-arm64-informational">](#install)
[<img src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue">](LICENSE)
[<img src="https://img.shields.io/badge/Buy%20me%20a%20coffee-m0s4ik-FFDD00?logo=buymeacoffee&logoColor=black">](https://buymeacoffee.com/m0s4ik)

If this project saved you some time, you can also
[buy me a coffee ☕](https://buymeacoffee.com/m0s4ik): it keeps the next one coming.

## What it does

### 🏠 The home screen

Alfred on a third of the screen; next to him the clock, the date and Home Assistant's weather, and one card per
thing that matters now: a due reminder, the running timers, the next alarm, the next calendar event, what AirPlay is
playing, a mirrored screen to go back to. Below: **HA**, **Talk** and **More**. A tap on the weather opens the
forecast. Settings → Screen has a compact home, with room for a fourth card.

At night Alfred sleeps: the clock stays, dimmed, with the next alarm, and a touch brings the home back for a few
seconds. By day the brightness follows the room's light. When Home Assistant does not answer, the home says so and
retries by itself; timers and alarms go on working.

Alfred takes a pose for the moment (linking, working, satisfied, a nod). On the settings pages he takes out his
toolbox, on More he looks at the tiles, with the microphone off he wears earmuffs, and on the Home Assistant page he
types on a laptop while it checks: each comes and goes without a cut. While he waits on the home he does not stand
like a statue: every twenty seconds or so he looks at his pocket watch, smooths his moustache, brushes a sleeve or
straightens his waistcoat, in turn.

<p align="center">
<img src="docs/images/night.png" width="400" alt="The night screen: Alfred asleep in his nightcap, the dimmed clock at 23:48 and the next alarm at 07:00"> <!-- state: night -->
<img src="docs/images/offline.png" width="400" alt="Home Assistant is not answering: Alfred on a deckchair under a beach umbrella, the card says he retries by himself and that timers and alarms work"> <!-- state: offline -->
</p>

### 🧩 The widget: markets, other cities, notes, Home Assistant's numbers

Under the cards, one widget at a time turns through what is around the house, in the order you choose from the
browser panel (below): what comes next, the weather, the shopping, stocks, indices, currencies and coins with the
day's curve, the weather of other cities in their own time, a board of notes ("write on the board that…"), Home
Assistant's sensors with their last 24 hours, the doors and windows left open and the batteries running low, what a
media player plays, who is home. Markets, other cities and sensors can be there up to four times each, every one
with its own list and name ("Crypto"). The widget takes the full height, or one line when the cards leave little
room; the weather says what comes next in a sentence ("Cloudy, rainy from 17:00") with the day's range and the next
four hours. Swipe it to turn it, tap it to open the page behind it.

<p align="center">
<img src="docs/images/widget-quotes.png" width="400" alt="The home with the Markets widget: four rows with a name, a small curve of the day, the price and the change in green or red"> <!-- state: widget-quotes -->
<img src="docs/images/trends.png" width="400" alt="The Markets page: a card per quote with its price, change, the day's curve and its high and low"> <!-- state: trends -->
</p>
<p align="center">
<img src="docs/images/widget-cities.png" width="400" alt="The Other cities widget: the time in Berlin, Tokyo and Springfield, the sky and the temperature"> <!-- state: widget-cities -->
<img src="docs/images/city.png" width="400" alt="A city's page: chips with the cities, the weather now with the local time, the next days"> <!-- state: city -->
</p>
<p align="center">
<img src="docs/images/widget-sensors.png" width="400" alt="The Sensors widget: outdoor temperature, living room, humidity and power, each with its curve of the last 24 hours"> <!-- state: widget-sensors -->
<img src="docs/images/widget-notes.png" width="400" alt="The Notes widget: three short notes for whoever is home"> <!-- state: widget-notes -->
</p>

Where the data comes from, and what leaves your home network:

- **Markets**: [Yahoo Finance](https://finance.yahoo.com) (an **unofficial API**, it may change or stop working;
  quotes are delayed, for information only) and [CoinGecko](https://www.coingecko.com) ("Crypto data by
  CoinGecko"). **Other cities**: [Open-Meteo](https://open-meteo.com) ("Weather data by Open-Meteo.com", CC BY 4.0;
  its free API is for non-commercial use). No keys. The device asks these services directly, with `curl`, only for
  what you chose and only while that page is on, by day, with the screen on (a market every 15 minutes while it is
  open, the coins every 10, the cities every 30): they see the symbols and cities and your home's internet address.
  Nothing is asked until you add something. The last data is kept in `feeds.json` next to the settings.
- **Notes** live in `home-companion-brain` (not in the memory, never in the assistant's instructions).
- **Home Assistant's pages** use the token of the QR link and nothing else: one `get_states` for the list of
  sensors, players and people, one subscription for the chosen ones, the sensors' statistics for the curves.
  Anyone who looks at the screen sees them: "At home" is off until you turn it on.

### 🖥️ The browser panel and the remote screen

Settings → Access from the browser turns on a page for a phone or a computer on the home network: its address and a
QR code are on that screen, and every new device must be allowed there first, after comparing a code (up to five;
each can be revoked). **Home** draws the device's screen with the widget in place, the rotation as a strip to drag
into order, and each widget's editor: its markets, cities or sensors, its name, on the home or not. The Radio's editor searches stations by name and keeps the favourites in order;
its Listen plays a station on the device, never in the browser. **Board** sets the
board's pages and custom widgets (above). **Shopping**
ticks and deletes items of Home Assistant's lists; **Settings** has the device's settings. In English, Italian,
German and Dutch.

**Screen** shows the device's screen live and turns taps and drags in the browser into real touches. It is off until
switched on **on the device** (Settings → Access from the browser → Remote screen). Each start is then asked **on the
device** first: «Chrome on macOS wants to control the screen», **Deny** or **Allow**, and nothing is shown or touched
until someone there allows it; Deny keeps that device out, and nobody answering refuses it after 30 seconds. The
browser says which happened. *Ask on the screen first* can be switched off on the device, after a warning (any device
let in could then watch and control the screen with nobody there agreeing); never from the browser. One device
controls it at a time, a sign above Alfred says which, and **Stop** on it ends the session at once (a real finger
always wins) and keeps that device out until the switch is turned off and on again. The camera, the photos, the
memories, the conversations, Home Assistant's own view, the update and Home Assistant link pages, the codes that let
devices in, AirPlay mirroring and every confirmation but a new timer or alarm are never sent nor touched (every page
is classified as shown or hidden, and a page added later is hidden until it is). **Home** from the browser waits
while someone is touching the device and never leaves Access from the browser. Switch it on only on a home network
you trust. Frames are made only while someone watches.

### 🗣️ Talk to it

Say **"Okay Alfred"**, or tap Talk: the wake word is heard on the device, and no audio leaves it before that. Your
question goes to Home Assistant's own voice pipeline (your speech-to-text, your AI agent, your voice) and Alfred
answers on the screen and out loud. "Stop" or "basta" interrupts him; "repeat" says the last answer again; after a
question of his, a "no thanks" closes it.

If he woke up by mistake, **False alarm** next to Stop ends it and keeps that recording on the device, to train
the wake word better. Stop pressed while he is still listening after his name counts the same way.

<p align="center">
<img src="docs/images/listening.png" width="400" alt="Alfred with a hand to his ear: I'm listening, with the Stop and False alarm buttons"> <!-- state: listening -->
<img src="docs/images/speaking.png" width="400" alt="Alfred answering: how long do I boil eggs for"> <!-- state: speaking -->
</p>

**Reflexes**: the time, timers, alarms, the volume, the music, the radio, the background sounds and the screen
("what time is it", "set a timer for 10 minutes", "next song", "radio", "play the rain", "turn off the screen") are
understood **on the device** (Vosk with a closed grammar): instant, and they work with the Wi-Fi down (the radio
itself needs the internet). Their answers are spoken in Home Assistant's voice, kept on the device once heard.
Anything else goes to Home Assistant.

**Tools for your AI**: the device lends Home Assistant's agent its own tools over HA's built-in MCP client:
memories, reminders, lists, timers and alarms, do not disturb, the radio, the background sounds, and the house
**with safety gates**.

More → **What to say** lists examples of each kind on the screen.

### ⏱️ Timers, alarms and reminders, on the device

Timers and alarms live **on the device**: "set a pasta timer for 10 minutes", "wake me up at 7", "what timers do I
have", "how long is left for the pasta", "cancel the timer" are reflexes, understood locally and done at once, and
they ring even with the Wi-Fi or Home Assistant down. Several timers at a time, each with its name, pause and
resume, alarms on chosen days; the last ten seconds tick and a named timer says its name when it rings. Home
Assistant sees them as the satellite's timers.

Reminders come from your AI ("remind me to call mum at five"): Alfred keeps them on the device and, when one is
due, shows it full screen with a chime until you tap OK, or say "stop", or put it off ten minutes.

<p align="center">
<img src="docs/images/timers.png" width="400" alt="Timers and alarms: two timers, one paused, and two alarms with their days"> <!-- state: timers -->
<img src="docs/images/reminder-due.png" width="400" alt="A due reminder full screen: Call mum, at 14:25, with OK and In 10 minutes"> <!-- state: reminder-due -->
</p>

### 💡 The house, with a safety net

"Turn off the kitchen light", "close the living room blind to 30%": the AI uses the device's house tool, which
finds the device by its words and checks it first. Lights and switches act at once, with a card and **Undo** that puts
back what changed (a whole room at once). Covers and valves **ask first**, out loud and on the screen: answer yes
or no by voice or with a tap; after a spoken yes you have two seconds to take it back, and the same window then
says what was done, with Undo. Locks, alarms, doors and gates are never moved by voice.

<p align="center">
<img src="docs/images/house-ask.png" width="400" alt="Living room blind: close it? No and Yes, and the time left to answer"> <!-- state: house-ask -->
<img src="docs/images/house-done-asked.png" width="400" alt="The same window after the yes: Living room blind, Closed, with Undo and its time"> <!-- state: house-done-asked -->
</p>

### 🔕 The control centre and do not disturb

A pull from the top edge opens the control centre: Wi-Fi, AirPlay, the microphone, night mode, do not disturb and
the link to Home Assistant, each a tile that says how it stands; under them the volume, the brightness (by hand or
automatic) and what is playing. On a device with a camera (thinksmart-view-debian with `CAMERA=1`) a **Camera**
tile opens the camera as a mirror, framed exactly as the photo will be: **Shoot** counts 3-2-1 (Cancel meanwhile)
and takes it, and **Photos** shows the ones kept on the device (the last 20; each can be deleted). "Okay Alfred, take
a photo" opens the camera and starts the countdown once he has answered. With the lens cover closed it says so.

**Do not disturb**, from its tile or by voice ("do not disturb for an hour", "good night"), silences the cards'
sounds and the announcements; timers and alarms still ring. A bell asleep on a cushion at Alfred's feet shows it
is on.

The **microphone switch** on top of the ThinkSmart View cuts the microphones in hardware; the screen shows it with
a red "Microphone off" over the clock, and the control centre's tile says who switched it off.

<p align="center">
<img src="docs/images/control.png" width="400" alt="The control centre: tiles for Wi-Fi, Bluetooth, AirPlay, Microphone, Night, Do not disturb and HA, the volume and brightness bars, the song that is playing"> <!-- state: control-music -->
<img src="docs/images/dnd.png" width="400" alt="The home with do not disturb on: Do not disturb until 07:00 over the clock and a bell on a red cushion at Alfred's feet"> <!-- state: dnd -->
</p>

### 🧠 Memories, reminders and lists

What you tell Alfred to remember ("remember that the boiler is in the cellar") is kept **on the device** and tidied
at night; "forget that…" or one tap on More → Memories forgets a memory, another tap forgets everything. Alfred keeps
only standing facts said by you (never what was done today, nor dates), and a name he heard only once waits under
"To confirm" until you tap Right. Conversations are kept on the screen too, if you want them (Settings → Keep
conversations).

Alfred listens again by himself when his answer is a question. With **Settings → Conversation mode** (off by default)
he also does after any other answer of Home Assistant he speaks (not after a reflex, which he answers by himself),
for a few seconds and without the wake word, so you can go on talking; a
window nobody speaks in closes without a sound. "Times in a row", shown under it while it is on (1 to 10, 3 at
first), is how often he does so before the wake word is needed again, a question of his among them: a television must
not keep him talking. Both are on the browser panel too. The window's length is the configuration's
`[conversation] follow_up_seconds` (6).

So that the assistant knows these facts at every conversation, Alfred writes them (at most 1500 characters) into Home
Assistant as the state `sensor.alfred_memory`, which his agent's instructions read. Like any state, every Home
Assistant user can see it and its history is kept for the recorder's purge period (add it to `recorder: exclude:` to
avoid that). Two devices with the same character name would share one state: give them different names. If you
edited the agent's instructions yourself, add these lines at the end:

```
What you know about this home and the people in it:
{{ state_attr('sensor.alfred_memory', 'text') or 'Nothing yet.' }}
People registered in Home Assistant: {{ states.person | map(attribute='name') | join(', ') or 'none' }}
```

Lists and calendars are Home Assistant's: "add milk to the shopping list" writes to a `todo.*` list (Home
Assistant's own, Bring!, ...), and the home's next card reads your `calendar.*` calendars. Home Assistant page →
"Lists and calendars" has a switch for each; all of them are used until you switch some off, and several lists make
a section each on the Shopping page.

### 📊 Home Assistant on the screen

Your Home Assistant dashboard full screen, kept loaded in the background so it opens at once. The gold button, or
a swipe from its edge, brings you back to Alfred; "Okay Alfred" still works over it. "Show me the front door
camera", or the name of a dashboard, opens it by voice. When the page is still catching up after a while hidden, a
gold arc turns around the home button; if the connection to Home Assistant is lost, the button shows a cloud and
the time of the last data.

<p align="center">
<img src="docs/images/home-assistant-3d.png" width="400" alt="A 3D floor plan of a house in Home Assistant, with its lights, covers, speaker and thermostat, and the gold home button">
<img src="docs/images/home-assistant.png" width="400" alt="Home Assistant's dashboard on the device: weather, lights, a cover, a thermostat, with the gold home button">
</p>
<p align="center"><sub>A test Home Assistant with its demo devices.</sub></p>

### 🎚️ The board: your Home Assistant tiles

A swipe in from the right edge of the home brings in the **board**: full-screen pages of Home Assistant tiles drawn by
the device itself (no browser), 6 × 4 cells under Alfred's portrait. A tile is 1 × 1, 2 × 1, 2 × 2 or 4 × 1:
**buttons** do what the device's kind suggests (a light or a plug toggles, a scene runs, a shutter opens or closes),
**values** show a sensor with its last 24 hours, **sliders** set a brightness, a volume, a shutter's position. Shutters
and valves ask first (Ask for confirmation, on by default, can be switched off per tile); locks, alarms, garage doors
and gates are never offered. A tile waits for Home Assistant's real state after a tap (a slider stays where you let
it go meanwhile), and turns red if the command fails; while Home Assistant is not reachable the tiles are dimmed,
say so and do nothing. Several pages follow the finger across; back home with Alfred's portrait, the home button (Home Assistant's
view's, at the same place) or a swipe to the right. The same tiles also make a **custom widget** that takes its turn
on the home.

A button can call another service than its kind's: **Advanced** in the panel's editor takes a service and its data
by hand (`cover.set_cover_position` with `{"position": 30}`, `light.turn_on` with a colour). It is limited to a
service of the tile's own domain, or `homeassistant.turn_on`, `turn_off`, `toggle` and `update_entity`, always on
the tile's own entity: data that names other entities is refused, and so is a script other than the tile's. A tile
whose entity's name speaks of a door, a gate or a lock is never offered, scenes and automations included; that is
the safe side, so an automation called "Light on when the door opens" is left out too.

<p align="center">
<img src="docs/images/board.png" width="400" alt="The board on the device: lights, a fan, a shutter, a scene, a temperature with its day's curve, the power drawn and a light's slider, under Alfred's portrait">
<img src="docs/images/board-confirm.png" width="400" alt="A tap on a shutter: Close Shutter? with No and Yes over the board">
</p>
<p align="center">
<img src="docs/images/widget-board.png" width="400" alt="A custom widget on the home: four buttons, a temperature and a volume slider">
<img src="docs/images/panel-board.png" width="400" alt="The board in the browser panel: the page's grid as on the device and the chosen tile's settings beside it">
</p>
<p align="center"><sub>Sample devices.</sub></p>

The tiles are chosen in the browser panel's **Board**: the grid as on the device, a tap on an empty place searches
Home Assistant's devices and proposes the kind, icon, name and confirmation; drag to move, pull a corner to resize.
Every change shows on the device at once.

### 🎵 AirPlay: music and screen mirroring

Pick the device in the AirPlay menu of an iPhone, an iPad or a Mac. **Music** shows its cover, title and artist,
can be paused and skipped from the screen or by voice, and the phone's volume slider is the device's volume; the
music goes quiet while Alfred listens, and a gramophone plays at his feet. **Screen mirroring** uses the hardware
video decoder: upright, Alfred and the controls stay at the sides; sideways, the picture fills the screen and the
controls come with a tap.

<p align="center">
<img src="docs/images/airplay.png" width="400" alt="A phone mirrored over AirPlay: the home button and Alfred on the left, the phone in the middle, the time, the controls and the volume on the right"> <!-- state: mirror-portrait -->
<img src="docs/images/music.png" width="400" alt="AirPlay music: the cover, the title and the artist under it, the bar with previous, pause and next, the gramophone at Alfred's feet"> <!-- state: music -->
</p>

### 📻 Internet radio

Stations come from [Radio Browser](https://www.radio-browser.info), a free, community-run directory of internet
radio stations: search them by name, country or genre on the device or in the browser panel, and keep up to 24
favourites. A **Radio widget** is among the home's widgets (before the first favourite it invites to choose a
station; it stays on the radio while it plays, with its controls inside), and the **Radio page** shows the station
and the song it sends, like AirPlay's music page. Play/pause on its bar pauses; the **stop** key at the bar's left
turns the radio off, and a radio left paused (or a station that cannot be reached) turns itself off after five
minutes. A stream that is a file, not a live station, plays once and ends. Not wanted at all: `enabled = false`
in the `[radio]` section of `/etc/home-companion/home-companion.toml` takes the radio off the screen, the widgets
and the browser panel.

By voice: **"radio"** right after the wake word plays the station heard last (else the first favourite); "play the
radio", "change station", "turn off the radio" (in Italian "metti la radio", "cambia stazione", "spegni la radio")
are reflexes, on the device. Anything longer goes to Home Assistant's agent, whose `radio` tool plays a station by
name ("put on Radio Example": the favourites first, else the most voted match in the directory, played but not
added to the favourites), stops it, or tells what is on. A sentence that only mentions the radio ("what is on the
radio tonight") is not a command.

One music at a time: a station stops when AirPlay starts, and starting a station ends AirPlay's music.

<p align="center">
<img src="docs/images/widget-radio.png" width="400" alt="The Radio widget on the home while a station plays: its name, the song, pause, stop, three favourites and the volume keys"> <!-- state: widget-radio -->
<img src="docs/images/radio.png" width="400" alt="The Radio page: the station, the song it sends and the bar with stop, play and the volume"> <!-- state: radio -->
</p>

**Privacy**: nothing is asked of anyone until the radio is used. Then the directory sees your searches and your home's
IP address, the station's server sees your IP address while it plays, and the directory counts a click for a station
when it starts (that is how its popularity list works). An address added by hand, or a station's redirect, makes the
device open that address, also one inside your home network; only devices let into the browser panel can add
addresses.

**Formats**: MP3, AAC, Ogg Vorbis and FLAC streams play. AAC+ (HE-AAC), Opus and HLS streams (`.m3u8`) do not:
stations the directory lists in those formats are left out of the searches, and a stream that turns out to be one
of them stops with a message.

### 🌧️ Background sounds

Twelve sounds to keep in the background, in the manner of [Blanket](https://github.com/rafaelmardojai/blanket):
rain, a storm, wind, waves, a stream, birds, a summer night, a fireplace, a coffee shop, a train, white and pink
noise. Up to four play together, each at its own level, and they work without the internet: the recordings are in
the bundle, the two noises are generated. A **Sounds widget** among the home's widgets has six of them as large
keys (the ones playing first), *All off* and the sleep timer; it stays on the sounds while one plays. The **Sounds
page** has all twelve with a level each and a timer of 30, 60 or 90 minutes that fades them out. They play along
with the radio and AirPlay, go quiet while Alfred listens and speaks, go on at night with the screen dark, and
after a restart there is silence. The browser panel sets their order (the first six are the widget's) and the
level each one starts at, and shows the recordings' credits. Not wanted at all: `enabled = false` in the `[sounds]`
section of `/etc/home-companion/home-companion.toml`.

By voice, on the device: "play the rain", "add the fireplace", "stop the rain", "turn the sounds off", "turn the
sounds off in half an hour" (in Italian "metti la pioggia", "aggiungi il camino", "togli la pioggia", "spegni i
suoni", "spegni i suoni fra mezz'ora"). Home Assistant's agent has a `sounds` tool for anything longer.

<p align="center">
<img src="docs/images/widget-sounds.png" width="400" alt="The Sounds widget on the home: six keys, two of them playing, the sleep timer and All off"> <!-- state: widget-sounds -->
<img src="docs/images/sounds.png" width="400" alt="The Sounds page: twelve sounds with a level each, and the timer"> <!-- state: sounds -->
</p>

### 🔗 Set up from the screen

At the first start the screen asks the language, finds Home Assistant on the network and shows a QR code: open it
with a phone logged in to Home Assistant and the device sets itself up there: the Wyoming satellite, its tools
over MCP, Alfred's agent under your AI and his voice pipeline. Nothing to type, nothing to copy.

<p align="center">
<img src="docs/images/setup-found.png" width="400" alt="Where is Home Assistant? Found on this network: two instances to tap, with Search again and Later"> <!-- state: first-ha-found -->
<img src="docs/images/setup-qr.png" width="400" alt="Let's link Home Assistant: a QR code and three steps, scan, allow, done"> <!-- state: setup -->
</p>

### 🎛️ The Home Assistant page

More → Home Assistant is where the link is looked after. Choose the AI Alfred thinks with, the speech-to-text, the
text-to-speech and the voice among those your Home Assistant has; **Check and repair** looks at every step of the
setup again and redoes what is missing; **Unlink** takes away what the device added to Home Assistant.

**AI use** shows what the conversations cost: today, this month and the last 30 days. It is an estimate from
reference prices, or the real numbers if your AI in Home Assistant is the
[OpenAI with Token & Cost Tracking](https://github.com/m0s4ik/ha-openai-usage) integration.

<p align="center">
<img src="docs/images/ha-page.png" width="400" alt="The Home Assistant page: Intelligence, Speech-to-text, Text-to-speech and Voice with what is in use, the AI's cost today, Check and repair, Unlink"> <!-- state: ha -->
<img src="docs/images/ai-use.png" width="400" alt="AI use: today's cost, this month's, requests and tokens, and a bar chart of the last 30 days"> <!-- state: usage-precise -->
</p>

### 🪶 Light

Written in Rust for a 2 GB device. On the ThinkSmart View the body uses ~120 MB, the reflexes ~140 MB and the
preloaded dashboard ~450 MB, on a system that uses 190 MB by itself.

## From your automations

An automation or a script can put a card on the home screen with Home Assistant's built-in `event` action, nothing
to install:

```yaml
action: event
event: home_companion_card
event_data:
  id: washing          # optional: a card with the same id replaces the old one
  title: Laundry       # optional
  text: The washing machine is done
  icon: mdi:washing-machine   # optional
  seconds: 600         # optional: the card goes away by itself
  device: Alfred       # optional: only the device with this name (default: every device)
  pose: working        # optional: a pose of the character instead of its home pose while the card shows
  quiet: true          # optional: no sound and no waking the screen
```

The card plays the soft reminder sound by day and goes away with its OK. `home_companion_card_dismiss` with an `id`
takes a card away.

A card that is sent again and again with fresh values under the same `id` (the barbecue's probes every minute, the hot
tub warming up) takes `quiet: true`: it replaces the card in its place without the sound and without waking the screen.
Send the first one without it, so the card is noticed once:

```yaml
- event: home_companion_card
  event_data: {id: barbecue, title: Barbecue, text: Heating up, icon: mdi:grill}
- repeat:
    while: [{condition: state, entity_id: input_boolean.barbecue, state: "on"}]
    sequence:
      - event: home_companion_card
        event_data:
          id: barbecue
          title: Barbecue
          text: "Probe {{ states('sensor.probe_1_temperature') }} °C"
          icon: mdi:grill
          quiet: true
      - delay: {minutes: 1}
```

With `pose`, the character takes that pose on the home for as long as the card shows, with its animation if it has a
looping one (the deck chair of `offline`), also while an announcement is said over it; not at night, and the
conversation's poses stay as they are. The settings and More pages keep their own animation. The name is either a pose
you downloaded (below), looked for first, or one of the character's own by its state name (`working`, `satisfied`,
`link`, `nod`, `muted`, `offline`, `thinking`, ...: the poses in its `character.toml`). Lowercase letters, digits, `-`
and `_`; any other name, and the card shows alone.

**Settings → Poses** downloads extra poses of the character (taking the washing out, at the barbecue): the newest
release of `[update] repo` (the updates' repository, from the root-owned configuration only) whose tag starts with
`poses-` lists them in its `poses.json` (drafts and pre-releases are skipped); a switch per pose of the character
downloads it (every file checked against its size and SHA-256) into `/var/lib/home-companion/poses/<character>/`, or
takes it away. A card then asks for it by its name. Making such a release:
[tools/make-pose-catalogue.py](tools/make-pose-catalogue.py). The updates never take a `poses-` release for a version,
but publish it with `--latest=false` so the repository's "Latest" stays the newest home-companion, and keep it among
the newest 500 releases (the device looks through them page by page).

The screen can be put to sleep and woken the same way, for example from a presence sensor:

```yaml
automation:
  - alias: Kitchen display follows the room
    triggers:
      - trigger: state
        entity_id: binary_sensor.kitchen_presence
        to: "off"
        for: "00:05:00"
        id: empty
      - trigger: state
        entity_id: binary_sensor.kitchen_presence
        to: "on"
        id: present
    actions:
      - action: event
        event: home_companion_screen
        event_data:
          state: "{{ \"off\" if trigger.id == \"empty\" else \"on\" }}"
          device: Alfred   # optional, as for cards
```

`state: "off"` does what "screen off" does by voice (the backlight goes dark); `state: "on"` wakes it like a touch.
Touching the screen or moving in front of it still wakes it, and the screen's own idle timeout still applies.

Tapping **OK** on a card tells Home Assistant: the body fires `home_companion_card_ok` with the `id` the card was
sent with (a card without an `id`, one that expires by itself, and one taken away with `home_companion_card_dismiss`
fire nothing). An automation can then act on it. For example, one card per overdue to-do item, and the OK ticks
the item off (the card's `id` is the item's uid, with a prefix so that the second automation can tell these cards
from others):

```yaml
automation:
  - alias: Overdue chores as cards
    triggers:
      - trigger: time_pattern
        minutes: "/30"
      - trigger: state
        entity_id: todo.household
    actions:
      - action: todo.get_items
        target: {entity_id: todo.household}
        data: {status: needs_action}
        response_variable: chores
      - repeat:
          for_each: >-
            {{ (chores['todo.household']['items']
                | selectattr('due', 'defined') | selectattr('due', 'string')
                | selectattr('due', 'lt', (now() + timedelta(days=1)).date().isoformat())
                | sort(attribute='due') | list)[:3] }}
          sequence:
            - action: event
              event: home_companion_card
              event_data:
                id: "todo-{{ repeat.item.uid }}"
                title: "{{ repeat.item.summary }}"
                text: Overdue
                seconds: 2700   # gone by itself if the item is done elsewhere
                device: Alfred

  - alias: OK on a chore card ticks it off
    triggers:
      - trigger: event
        event_type: home_companion_card_ok
        event_data: {device: Alfred}
    conditions:
      - "{{ trigger.event.data.id.startswith('todo-') }}"
    actions:
      - action: todo.update_item
        target: {entity_id: todo.household}
        data:
          item: "{{ trigger.event.data.id[5:] }}"
          status: completed
```

The body fires an event too, `home_companion_conversation`, when a conversation starts and when it ends, so an
automation can make room for the voice (lower a speaker, dim a light, pause a TV):

```yaml
event_type: home_companion_conversation
event_data:
  device: Alfred          # the character's name
  state: started          # started | ended
  trigger: wake           # wake | talk (a touch) | follow_up (Alfred asked a question, or conversation mode)
  handled_by: reflex      # only on "ended": reflex | home_assistant | none
```

`started` comes as soon as the wake word (or the touch) opens the microphone, before anything is sent to Home Assistant,
so it is there for reflexes too. Announcements do not fire it. Firing an event needs an administrator user (the one of
the QR link normally is); if Home Assistant refuses, one line in the log says so and the conversation goes on.

```yaml
automation:
  - alias: Lower the kitchen speaker while Alfred listens
    mode: single
    triggers:
      - trigger: event
        event_type: home_companion_conversation
        event_data: {state: started, device: Alfred}
    conditions:
      - condition: state
        entity_id: media_player.kitchen
        state: "playing"
    actions:
      - variables:
          before: "{{ state_attr('media_player.kitchen', 'volume_level') }}"
      - action: media_player.volume_set
        target: {entity_id: media_player.kitchen}
        data: {volume_level: 0.15}
      - wait_for_trigger:
          - trigger: event
            event_type: home_companion_conversation
            event_data: {state: ended, device: Alfred}
        timeout: "00:01:00"
        continue_on_timeout: true
      - action: media_player.volume_set
        target: {entity_id: media_player.kitchen}
        data: {volume_level: "{{ before }}"}
```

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

You need a **Lenovo ThinkSmart View with [thinksmart-view-debian](https://github.com/m0s4ik/thinksmart-view-debian)
v0.5** (v0.3-rc3 or later works), built with `WEB=1` (the Home Assistant view), `AIRPLAY=1` (AirPlay) and `CAMERA=1` (the camera) if you want them. The
system image is where the Wi-Fi and your ssh key are set. Then, on the device:

```sh
curl -LO https://github.com/m0s4ik/home-companion/releases/download/v0.5.0/home-companion-0.5.0-arm64.tar.gz
tar xzf home-companion-0.5.0-arm64.tar.gz
cd home-companion-0.5.0-arm64 && ./install.sh
```

The installer asks nothing: it checks the system (it never lets apt replace the image's Mesa), installs the
programs and the services, downloads the speech models of every language and starts. Then follow the screen:
language → Home Assistant (found on the network) → QR code. Options (`--language`, `--ha-url`, `--no-airplay`,
`--uninstall`, `--dry-run`…) and the manual steps are in [packaging/README.md](packaging/README.md).

**Updating**, from 0.3.0 on: Settings → Info says when a newer release is out, and **Install** installs it (the
device restarts by itself, its settings stay; if the new version does not start, the one before comes back). It
looks once a day at the releases of `[update] repo` in `/etc/home-companion/home-companion.toml`, this repository by
default: point it at your fork to get your own builds. Release candidates are offered too with **Release candidates too** on the same page. The
repository is read from that root-owned file only, never from the screen. By hand it is the same three lines with
the new version.

To change the Wi-Fi later: `nmcli device wifi connect "<ssid>" password "<password>"` on the device.

## Languages

Italian, English, Dutch and German, complete: the screen (`locales/`), the reflexes' grammar
(`characters/alfred/grammar/`) and the speech model the installer downloads (the radio's reflexes are in English and
Italian for now: in Dutch and German the radio by voice goes through Home Assistant's agent). With any other
language set in Home Assistant, the device still works (Home Assistant answers in its language) without the local reflexes. The German
and Dutch texts of 0.4's new parts (the widgets, the browser panel, the poses, the board) are machine translations for now:
corrections welcome. The texts of 0.5's new parts (the radio, the background sounds) are in English and Italian: in
German and Dutch they show in English.

Adding a language: a `locales/<lang>.toml`, a `characters/alfred/grammar/<lang>.toml`, the number words in
`crates/reflex/src/slots.rs`, and the [Vosk model](https://alphacephei.com/vosk/models) in the installer's
`VOSK_MODELS` table (and `--language`). For the character and Home Assistant: `[phrases.<lang>]` and
`persona.<lang>.md` in `characters/alfred/`, `crates/home-companion/src/ha/agent-prompt.<lang>.md` with its line in
`agent_prompt()` and the OpenAI hints in `speech_hints()` (both in `ha/setup.rs`); the brain's own words (yes/no
questions, the morning summary's fallback) in `Lang` of `crates/brain/src/house.rs`.

## Build from source

Cross-compiled from an amd64 Debian 13 with the arm64 multiarch libraries:

```sh
cargo build --release --target aarch64-unknown-linux-gnu -p home-companion --no-default-features --features fbdev,gpu
cargo run -p home-companion -- --simulator          # the screen in a window on a laptop
tools/release/build-bundle.sh 0.5.0                 # the release bundle
```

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

An independent project, not affiliated with Home Assistant or Lenovo; ThinkSmart is a trademark of its owner.
