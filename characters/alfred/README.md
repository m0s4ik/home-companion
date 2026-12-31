<!-- SPDX-License-Identifier: CC0-1.0 -->
<!-- SPDX-FileCopyrightText: 2026 Andrea Mattera -->

# Alfred

A friendly elderly butler in a tailcoat, white gloves and bow tie; wake word "Okay Alfred". The first character
of home-companion.

- **Poses**: 1024x1024 RGB on a flat very dark navy background, drawn with OpenAI's image model (gpt-image-2)
  from one base picture (`idle.png`, hands behind the back), one pose per state derived from it. `offline` is
  Alfred in a deck chair under a parasol.
- **Licence**: CC0-1.0 (public domain), pictures and phrases.
- **Animations**: made from the previous Python screen's frames (440x760 RGB, 16 fps, ~60 MB of PNG) with
  `tools/make-animation.py`: frames cut to where the figure moves and kept at their own resolution (the body scales
  them), background noise snapped to the flat background, and only the pixels that change by more than 6 levels
  from one frame to the next stored: 9.7 MB in all. The loading clip (208 frames) contains the idle loop (frames
  0-63) and the wake-up, where he fixes his bow tie and glove (96-175), so the three share `animations/loading.png`.
- **Do not disturb**: `poses/dnd.png`, a hand bell asleep on a velvet cushion (gpt-image-2.5-flare from `idle.png`,
  background made transparent).
- **Music**: `poses/music.png`, a brass gramophone standing on the floor, drawn beside the character while AirPlay
  plays, notes rising from its horn (gpt-image-2.5-flare from `idle.png`, cut out of a grid of props, its background
  made transparent).
  A prop, not a pose: every pose and animation stays as it is.
- **Done**: `animations/done.png` (48 frames, 3 s), a courteous bow with the right hand on the chest after a house
  command: from `idle.png` to the bow (0-19), held (20-28), back to `idle.png` (29-47). The bow's pose was drawn with
  gpt-image-2.5-flare from `idle.png`, the two clips (idle to bow, bow to idle) with Wan 2.2 like the others.
- **Idle gestures**: `animations/idle_watch.png`, `idle_moustache.png`, `idle_sleeve.png`, `idle_waistcoat.png` (3.6 to
  5 s each): `idle_2`…`idle_5`, played in turn with the idle loop while the screen is awake. Each goes from `idle.png` to
  its pose and back without stopping there; the watch comes out of the waistcoat pocket and goes back, nothing stays on
  him, and his mouth stays closed. Poses drawn with gpt-image-2.5-flare from `idle.png`, clips with Wan 2.2 like the others.
- **Night**: `poses/sleeping.png` (drawn with gpt-image-2 from `idle.png`: eyes closed, a nightcap) at 60 % on the
  background, as the night clips are. `animations/night.png` (224 frames, made from 440x760 16 fps clips
  generated from the poses) holds `fall_asleep` (0-79, idle to sleeping, he puts on the cap while dimming to 60 %),
  the `sleeping` loop (80-143, 4 s, once a minute) and `wake_from_sleep` (144-223, he takes the cap off and
  brightens), in that order so each runs into the next; aligned on `idle.png`. `sleeping.png` matches the loop's
  first frame (mean difference 0.8/255). `animations/night-cut.png` is the figure cut out, for the landscape of the
  sunrise: `tools/make-cutout.py characters/alfred characters/alfred/animations/night-cut.png` (about four minutes; it lays
  the outline of `idle.png` over each frame where the coat is as dark as the background).
- **Settings**: `animations/settings.png` (176 frames, 436x605, 16 fps) holds `settings_in` (0-31: a toolbox comes out
  from behind his back), `settings_hold` (32-143, 7 s, every 12 s while a settings page is open, still on the
  toolbox in between: a spanner comes out from behind his back, he looks at it and puts it back) and `settings_out`
  (144-175: the toolbox put away, back to `idle.png`), aligned on `idle.png` and matched to its brightness. The pose with the tools (drawn with
  gpt-image-2.5-flare from `idle.png`) was the clips' key frame; there is no still pose for it: between two rounds
  the body keeps the loop's last frame.
- **More**: `animations/more.png` (96 frames, 220x605, 16 fps) holds `more_in` (0-15: he turns his head to the
  page's tiles), `more_hold` (16-79, 4 s, every 8 s while the More page is open: he looks at them, a blink) and
  `more_out` (80-95: he looks ahead again), aligned on `idle.png` and matched to its brightness; its key frame was a
  pose drawn with gpt-image-2.5-flare from `idle.png`. Going from More to the settings pages he looks ahead first,
  then takes out the toolbox (and the other way round).
- **The microphone's lamp**: a brass wall lamp, the crossed-out microphone on its globe, a cord with a knob hanging
  from its plate: over him, left of his head, while the microphone is off. Three layers of 178x184 RGBA:
  `poses/lamp.png` (the lamp), `poses/lamp-glow.png` (the light around the globe) and `poses/lamp-cord.png` (the cord
  and its knob); together they are the one picture, lit, drawn with gpt-image-2.5-flare on the dark background, then
  cut out with its glow as transparency (the glow, cut by the picture's right edge, completed from the left side).
- **Its cord**: `animations/cord.png` (64 frames, 288x606, 16 fps, 4 s), `cord`: his open hand goes up to the knob
  (0-21) and closes on it (22-24), pulls it down (28-32, the lamp changes at 32), holds it (33-34), lets it back up and
  opens (35-42) and goes back behind him, `idle.png` to `idle.png`; the same clip switches the lamp on and off. The
  cord is not in the frames: the body draws it, longer as the fist goes down (`[lamp.cord]` in `character.toml`,
  measured on the frames). Wan 2.2 I2V A14B on the DGX between key poses drawn with gpt-image-2.5-flare from
  `idle.png` (hand open at the knob, closed on it, pulled down); the way back is the same frames backwards. Colours
  matched to `idle.png`.
- **Home Assistant page**: `animations/ha.png` (220 frames, 370x607, 16 fps) holds `ha_in` (0-34: the laptop from
  behind his back, opened), `ha_hold` (35-98, a 4 s loop, breathing), `ha_type_in` (99-117: fingers to the keys,
  the screen's light rises on his face), `ha_type` (118-165, a 3 s loop), `ha_type_out` (166-184, `ha_type_in`
  backwards) and `ha_out` (185-219: closed and put back behind him), aligned on `idle.png`; 3 fading frames after
  `ha_in`, `ha_type_in` and `ha_out` into the clip that follows. The laptop pose is the `working` one.
- **The moment's poses**: `animations/link.png` (144 frames: `link_in` 0-38, the `link_hold` loop 39-102,
  `link_out` 103-143), `animations/satisfied.png` (71 frames: `satisfied_in` 0-19, the `satisfied_hold` loop 20-51,
  `satisfied_out` 52-70, `satisfied_in` backwards) and `animations/nod.png` (25 frames, idle to idle), made like the
  laptop (3 fading frames after `link_in`, before and after `link_out`).
- **How the animations were made**: Wan 2.2 I2V A14B (fp8, with the lightx2v 4-step LoRA; weights under
  Apache-2.0) in ComfyUI, from the poses, one clip per state.

## Improving Alfred

Redrawing him, a better animation, a pose that is missing: all welcome, even just the drawings. The sheets here
are a processed form and not a good starting point; the material they come from is in the
[Alfred source package](https://github.com/m0s4ik/home-companion/releases/tag/alfred-sources-v1): every clip's
final frames, the video model's original output, the ComfyUI workflows, the prompts of the poses and of the clips,
and the rules a new drawing must keep (canvas, feet in the same place, the flat `#03050D` background, loops that
close on their first frame). Rebuild a sheet with `tools/make-animation.py`, look at it with a headless screenshot of
its state, and open a pull request: contributions to the character are CC0 as well.

- **The moment's poses** (2026-11): `link.png` (a power plug held up, the cable over his arm: the Home Assistant
  link pages), `working.png` (typing on a laptop on his forearm: an update installs, the setup checks),
  `satisfied.png` (a hand on his chest, a thumbs-up: such a job went well), `nod.png` (a small nod: a reflex was
  done). Drawn as POSES.md says (gpt-image-2, `quality: high`, the image edit endpoint with `idle.png`, its style,
  "Same character…", the character, then the pose), then fitted to idle's figure (height, feet) on `#03050D`.
- **Offline animation** (2026-11): `animations/offline.png` (he sips his cocktail in the deck chair), Wan 2.2 I2V
  A14B with the source package's style block, seed 42,
  the pose as first and last frame (fal.ai's turbo variant, not the package's ComfyUI workflow), every second frame
  kept (16 fps), the last one dropped, `make-animation.py --threshold 12`.

Missing today: an animation for the `working` pose (it stands still).
