<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- SPDX-FileCopyrightText: 2026 Andrea Mattera -->

# Characters

A character is the face and the words of the companion: poses, colours, phrases. The body (screens, layout,
fonts, icons, audio, brains) is the same for every character. Every character lives in this directory, one
directory each; a new one is added with a pull request.

```
characters/<id>/
  character.toml      metadata, colours, pose crop, phrases (format below)
  poses/<state>.png   one picture per state
  animations/*.png    optional: animation sheets (below)
  README.md           who made it, how (tools, prompts), anything a maintainer should know
```

Later formats add `sounds/` and `phrases/<lang>/*.wav` (design section 4); like the animations they are optional
and a character without them still works.

## States and poses

| State | File | Required | Shown when |
|---|---|---|---|
| `idle` | `poses/idle.png` | yes | waiting for the wake word (home screen) |
| `listening` | `poses/listening.png` | yes | after the wake word, while the user speaks |
| `thinking` | `poses/thinking.png` | yes | waiting for the brain's answer |
| `speaking` | `poses/speaking.png` | yes | the answer is spoken |
| `error` | `poses/error.png` | yes | not understood, or the brain failed |
| `offline` | `poses/offline.png` | no (falls back to `idle`) | no brain is reachable |
| `timer_finished` | `poses/timer_finished.png` | no (falls back to `speaking`) | a timer or alarm is ringing |
| `sleeping` | `poses/sleeping.png` | no (falls back to `idle`, drawn dimmed) | night mode: the body's night hours, the home at rest. Drawn as it is: make it as dark as it should be at night |
| `link` | `poses/link.png` | no (falls back to `idle`) | the pages that link Home Assistant (finding it, the QR code): "plug it in" |
| `working` | `poses/working.png` | no (falls back to `idle`) | something longer under way: an update installs, the Home Assistant setup checks and repairs |
| `satisfied` | `poses/satisfied.png` | no (falls back to `idle`) | 10 s after such a job went well (after the bow when the setup is done) |
| `nod` | `poses/nod.png` | no (falls back to `idle`) | 3 s on the home after a reflex was done (a timer set, the volume, …) |

Optional prop: `poses/dnd.png`, drawn on the floor at the figure's right foot while do not disturb is on (the home,
day and night; at night at 55 %). Any size (shown 150 px wide), RGBA with a transparent background, or RGB on the
character's background. Without it do not disturb shows only its line over the clock.

Any pose can be asked for by a card of Home Assistant (`pose: <name>` on `home_companion_card`, README, "From your
automations"): it is shown instead of the home's pose while the card shows, by day only. The name is a pose downloaded
from Settings → Advanced → Poses, else one of the character's own poses by its state name (`working`, `nod`, ...), with that
state's animation if it loops.

Extra poses to download need not be in this repository: a release tagged `poses-…` with
[tools/make-pose-catalogue.py](../tools/make-pose-catalogue.py)'s files (`poses.json` and the files of each pose)
offers them in Settings → Advanced → Poses; they go to `<state_dir>/poses/<character id>/` (on the device
`/var/lib/home-companion/poses/alfred/`, kept by updates). Such a pose is `<name>.png`, a pose picture like the others:
the same size, the flat background, drawn with the character's `crop`, the figure's feet on the same line as in `idle`
and the picture as tall as the figure where the crop's width allows. Names of lowercase letters, digits, `-` and `_`.

It may move: `<name>.toml` is its animation, a table as in character.toml (`file`, `size`, `frames`, `fps`, optional
`pause`, `rect`) without the `[animations.…]` header, its `file` a sheet in the same directory (`<name>-anim.png`) made
with [tools/make-animation.py](../tools/make-animation.py) from `<name>.png`. It loops over the pose while the card
shows (also while an announcement is said over it; with a `pause`, still on its last frame for that many seconds
between two rounds) and its sheet is decoded when the pose comes and freed when it goes.
A clip whose last frame is its first loops without a jump.

Rules for the pictures:

- PNG, 8 bits per channel (RGB or RGBA), **all the same size** within a character (Alfred: 1024x1024).
- The figure stands in the same place and at the same scale in every pose, so it does not jump between states:
  compared with `idle`, the figure's height (head to feet) within 2%, the feet at the same height and centred on the
  same x within 1.5% of the picture height. Poses with their own crop (`[crop_override]`, a different scene such as
  Alfred's deck chair) are not compared, nor is `sleeping` when the `fall_asleep` animation carries the figure there.
- The background is one flat colour, equal to `background` in `character.toml` (the screen fills the rest with
  it). With RGBA, transparent pixels show that colour.
- `crop` in `character.toml` is the part of the picture that holds the figure; the body draws it as tall as the
  character area of the screen (740 px in landscape), keeping the scale the same for every pose. A pose that needs
  more room (Alfred's deck chair) gets its own crop in `[crop_override]`, with the same height;
  if its figure is wider than the stage (424 px) the body moves the desk 48 px to the right for a scene that stays
  (`offline`), or draws it smaller, whole, on the same floor (`error`, and what would still not fit).
- No text in the pictures (the body writes in the user's language).

## The microphone's lamp

Optional: a lamp that is lit while the microphone is off, the sign that he does not hear. It is not a pose: the body
draws it over the character, in front of every pose and animation and always at the same place, on every page where he
stands (at night at 55 %), and he goes on doing what he does. While the microphone is on nothing of it is drawn.

```toml
[lamp]
file = "poses/lamp.png"             # in poses/: RGBA, transparent background; any size
glow = "poses/lamp-glow.png"        # optional: the light around it, a picture of the same size and place
rect = [250.0, 14.0, 428.2, 197.6]  # x0, y0, x1, y1 in the pose pictures, over idle: inside `crop`, clear of the head
pull = 32                           # the frame of the `cord` animation at which it goes on or off

[lamp.cord]                         # optional: its cord, which follows the hand
file = "poses/lamp-cord.png"        # the same size and place again: the cord and, under it, its knob
knob = 162.0                        # the y (in the pose pictures) where the knob begins: over it the cord stretches
first = 24                          # the frame of `cord` in which the hand closes on the knob
pull = [[0, 0], [2.5, 6.2], ...]    # one a frame while it holds it: how far the knob has moved, x and y
swing = 4.3                         # optional: how far the knob swings once let go
```

It never comes or goes at once: from the frame it changes in, the lamp takes 6 frames (at 16 fps) to its full light
and 5 to go out, the glow coming after it and going before it. The body has the steps (`LIGHT_ON`, `LIGHT_OFF` in
`ui/anim.rs`).

With a `cord` animation (below) he switches it himself: when the microphone goes off or on while the home is on
screen, `cord` plays once and the lamp changes from its frame `pull` on. Switching it on, he pulls a cord that is not
there to see yet; switching it off, the cord hangs from the lamp, goes behind his hand where the hand is light (a
glove), and in the frames of `pull` everything under the top of the closed hand is hidden. Without that animation, and
anywhere else (another page, a conversation, the night), the light just comes or goes. A character without `[lamp]`
shows only the body's own line, "Microphone off".

## Animations

All optional; without one the still pose is shown.

| Name | Plays | Starts from |
|---|---|---|
| `loading` | in a loop while the body starts, until Home Assistant connects | `idle` |
| `wake` | once when the home screen wakes up (touch, volume key, movement, end of a conversation) | `idle` |
| `idle` | after `wake`, again and again while the screen is awake, still on its last frame for `pause` seconds in between | `idle` |
| `idle_2` … `idle_5` | more idle gestures, optional: played in turn with `idle` (never the same twice in a row), with `idle`'s `pause` in between; each starts and ends on the idle pose | `idle` |
| `listening`, `thinking`, `speaking`, `error` | in a loop while the state lasts, still on its last frame for `pause` seconds between two rounds when it has one (`speaking` also while a timer rings, unless the character has `timer_finished`) | that state's pose |
| `offline` | in a loop while the state lasts, still on its last frame for `pause` seconds between two rounds when it has one | that state's pose |
| `done` | once on the home after a house command went through (if it came during the conversation, when the home comes back, within 15 s); its last frame is the `idle` pose | `idle` |
| `fall_asleep` | once when the night layout comes (night hours, the home at rest), after the home clip under way | `idle` |
| `sleeping` | once every `pause` seconds while asleep, the still `sleeping` pose in between (nothing redraws) | `sleeping` |
| `wake_from_sleep` | once when the screen wakes up at night, or the night ends; then the home as by day, without `wake` | `sleeping` |
| `settings_in` | once when a settings page opens (Settings and the pages under it), after the home clip under way | `idle` |
| `settings_hold` | once every `pause` seconds while a settings page is open and the screen is awake, still on its last frame in between (nothing redraws) | `settings_in`'s last frame |
| `settings_out` | once when the settings pages are left for the home, after the settings clip under way; then the home as by day | `settings_hold`'s last frame |
| `more_in`, `more_hold`, `more_out` | as the settings' ones, for the More page | `idle` |
| `cord` | once when the microphone is switched off, and once when it is switched on again (on the home), after the home clip under way: he pulls the cord of the microphone's lamp (above), which changes at `[lamp]`'s `pull`. Switched back before the pull, he pulls and the lamp stays as it was; after it, he pulls again. Needs `[lamp]` | `idle` (and ends on it) |
| `ha_in`, `ha_hold`, `ha_out` | as the settings' ones, for the Home Assistant page; `ha_hold` with no `pause` is a loop | `idle` |
| `ha_type_in`, `ha_type`, `ha_type_out` | while a job of the Home Assistant page runs (its check, "Check and repair"): into the keys at once (fading in over the `ha_hold` frame on screen), `ha_type` in a loop, at least one whole round even for a short job, back to `ha_hold` when it ends (`ha_type_out` is `ha_type_in` backwards) | `ha_hold`'s last frame |
| `link_in`, `link_hold`, `link_out` | the `link` pose of the Home Assistant link pages: in, a loop while they are open, out (needs all three, else the still pose) | `idle` |
| `satisfied_in`, `satisfied_hold`, `satisfied_out` | the `satisfied` pose after a job went well, the same way (`satisfied_out` is `satisfied_in` backwards) | `idle` |
| `nod` | once on the home when a reflex was done, idle to idle, after the home clip under way (else the still `nod` pose for 3 s) | `idle` |

`fall_asleep`, `wake_from_sleep`, `settings_in` and `settings_out` are **transitions**: they start on one pose and
end on another (their last frame left out, so the next picture follows without a repeat). They are decoration: a
conversation cuts them at once. Opening and leaving the settings pages quickly never cuts a clip in the middle: the
one under way plays to its end, then the next. The settings sheet is decoded only while a settings page is open (and
until `settings_out` has played), like the night's only around the night. Without `settings_in` the settings pages
show the normal pose; without `settings_out` leaving them goes back to it at once. Between the pages and states with
their own things (settings, More, the Home Assistant page) the clip under way ends, what is held and no longer wanted
is put away (`_out`), then what is wanted comes out (`_in`): never a cut. The settings', the Home Assistant page's, the
lamp's (`cord`), the link pages' and satisfied's sheets are decoded only while needed. A loop that hardly moves (`satisfied_hold`) is left at once from any frame;
a breathing one (`ha_hold`, `ha_type`, `link_hold`) too, the next clip fading in over its frame on screen for 4
frames; the settings' and More's rounds (a gesture) play to their end.

An animation is a **sheet**: one PNG, 8-bit RGBA, the frames stacked from top to bottom, all the same size.
**Frame 0 is opaque** (the whole picture); in every following frame a pixel is **opaque where it changes** from
the previous frame and **transparent (alpha 0) where it stays the same**; no other alpha values. The body keeps
only the changed pixels in memory and redraws only what moves. Several animations may share a sheet (each takes a
range of its frames). Frames show the figure and its flat background (the `background` colour) only, cut to the
box where the figure moves.

```toml
[animations.idle]
file = "animations/loading.png"  # in animations/
size = [288, 604]                 # one frame's width and height in the sheet
frames = [0, 64]                  # frames first..end-1 of the sheet
fps = 16
pause = 5                         # optional, seconds still on the last frame before playing again
cut = "loading-cut.png"           # optional, next to the sheet: the figure cut out (below)
rect = [292.4, 40.2, 742.7, 985.1] # x0, y0, x1, y1 in the pose pictures: where the frames are drawn
```

`rect` puts the frames over the pose they start from, so the figure does not jump when the body switches between
the pose and the animation. [tools/make-animation.py](../tools/make-animation.py) makes the sheet from a directory
of frames (`frame_000.png`, …), finds `rect` by matching frame 0 with the pose and prints the table.

### The cut-out

Before an alarm a landscape can come up behind the character (the sunrise). For that the figure has to be told from its
background: `cut` names a second PNG, 8-bit **grey**, as large as the sheet and with the same frames, white where the
figure is and black elsewhere (the body keeps 16 levels). It is used for `sleeping`, `fall_asleep` and `wake_from_sleep`,
which share one sheet and one cut-out, and read only for a sunrise. Without it (or without `sleeping`) the character stays
on its own ground and the landscape begins beside it. [tools/make-cutout.py](../tools/make-cutout.py) makes Alfred's, and with `--check DIR`
puts every frame on a light sky to be looked at.

## Text

Phrases and names use only the characters the screen's fonts carry: Latin-1 (U+0020-U+00FF, which covers
Italian, French, German, Spanish…) plus `…` `–` `—` `•`; `[phrases.ja]` may use the Japanese signs too. For quotes use `«»` or `"`.

## Sounds

`sounds/<name>.wav`: the body's sounds (wake, error, the reflexes' own sounds, the bell, the tap under the finger…),
listed in `alfred/sounds/README.md`. Optional one by one: a missing file is a plain tone.

## Stop word

`stopword/<name>.json` (+ its `.tflite`): an optional microWakeWord model ("basta", "stop") the body listens to only
while the character thinks, speaks or rings; it works as the Stop button. The first `*.json` alphabetically is used.

## Voice

`[voice] prefer` in character.toml (optional): the voices that suit the character, best first, as the voice ids of
Home Assistant's text-to-speech engines (`tts/engine/voices`: OpenAI's `cedar`, `onyx`…, Google Gemini's `charon`…).
When the body puts a voice engine into its pipeline (the pipeline is made, or another engine is chosen on the Home
Assistant page) and the user has not picked a voice ("Voice" on that page), the first id the engine offers is used;
none offered = the engine's default voice.

## Reflexes

`grammar/<lang>.toml` (optional): the phrases the body does by itself without Home Assistant: `time`, `timer_start`, `timer_cancel`, `timer_left`, `alarm_set`, `alarm_cancel`, `volume_up`, `volume_down`,
`volume_set`, `volume_max`, `volume_min`, `silence`, each a list of phrases; `timer_start` needs `{duration}`,
`alarm_set` `{time}`, `volume_set` `{percent}` (their spoken forms per language are in `crates/reflex/src/slots.rs`).
Lower case, as Vosk writes it; every word must be in the language model's vocabulary (Vosk logs the missing ones). A
phrase that could mean two commands is an error. `yes` and `no` answer a question; `cancel_yes` and `cancel_no` (optional)
are more answers to one question only, whether to cancel a house command for later, where "cancel it" is a yes; they judge
Home Assistant's transcript too, so a form that Vosk does not know may be there. `cancel_words` (with them) says how the
words for cancelling begin: an answer with one of those is never decided on the device, which may have heard only
"cancel" of "cancel the other one", but on the whole transcript. Without the file the character has no reflexes in that
language.
See [alfred/grammar/it.toml](alfred/grammar/it.toml).

## character.toml

```toml
format = 1                       # version of this format
id = "alfred"                    # = directory name: lowercase letters, digits, '-'
name = "Alfred"
license = "CC0-1.0"              # SPDX id of the pictures and phrases: CC0-1.0, CC-BY-4.0 or CC-BY-SA-4.0
authors = ["Andrea Mattera"]
languages = ["en", "it"]         # every language listed needs a [phrases.<lang>] table; English first
                                 # (the default), then the others; a missing language uses the first
wake_word = "Okay Alfred"        # as shown on screen

crop = [212, 0, 812, 1024]       # x0, y0, x1, y1 in the pose pictures
mouth = [470, 150, 570, 210]     # the mouth in poses/idle.png, inside crop: a double tap there opens the
                                 # settings panel (make it a bit larger than the drawing, for a finger)

[crop_override]                  # optional, per state
offline = [128, 0, 888, 1024]

[colors]                         # "#rrggbb"
background = "#03050d"
idle = "#5a6e8c"
listening = "#28c8e6"
thinking = "#966ef0"
speaking = "#f5aa3c"
error = "#eb4646"

[phrases.en]                     # all keys required
idle = "Say \"Okay Alfred\""
listening = "I'm listening…"
thinking = "Let me think…"
error = "I didn't understand"
offline = "I'm on a break: I can't reach home"

[phrases.it]
idle = "Dica «Okay Alfred»"
# …

[voice]                          # optional (see "Voice")
prefer = ["cedar", "onyx", "ash", "echo", "charon", "orus"]
```

## Checking a character

```sh
cargo test -p character
```

loads every directory here and checks the rules above (required poses present, same size, figure aligned, crop
inside the picture, colours, phrases for every language, animation sheets). A pull request with a new character must pass it.

## Licence

The code of this repository is GPL-3.0-or-later; a character's pictures and phrases carry the licence in its
`character.toml` (Alfred: CC0-1.0, public domain).
