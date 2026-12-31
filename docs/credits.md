<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- SPDX-FileCopyrightText: 2026 Andrea Mattera -->

# Licences and credits

- **home-companion**: GPL-3.0-or-later ([LICENSE](../LICENSE)). The character Alfred (pictures, phrases, sounds):
  CC0-1.0 ([characters/alfred](../characters/alfred)).
- Third parties, all listed in the release bundle's `THIRD-PARTY.md`: [UxPlay](https://github.com/FDH2/UxPlay)
  (GPL-3.0, patched: `tools/airplay/`), [femtovg](https://github.com/femtovg/femtovg) (MIT/Apache-2.0, patched:
  `third_party/`), [Slint](https://slint.dev) (GPL-3.0, its core patched: `third_party/`),
  [Vosk](https://alphacephei.com/vosk) (Apache-2.0), TensorFlow Lite Micro (Apache-2.0),
  [Material Design Icons](https://pictogrammers.com/library/mdi/) by Pictogrammers (Apache-2.0: the screen's icons and
  the board's, `icons/mdi.json` in the bundle),
  [gridstack.js](https://gridstackjs.com/) (MIT: the browser panel's board editor, `crates/panel/web/vendor/`).
- Background sounds (`sounds/ambient/`, taken from [Blanket](https://github.com/rafaelmardojai/blanket), mono and
  re-encoded): birds by kvgarlic, wind by felix.blume, stream by gluckose (CC0 1.0, freesound.org); fireplace by
  ezwa, coffee shop by stephan, summer night by Lisa Redfern (public domain, soundbible.com); rain by alex36917,
  storm by digifishmusic, waves by Luftrum ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)) and train
  by SDLx ([CC BY 3.0](https://creativecommons.org/licenses/by/3.0/)), from freesound.org. Titles, links and the
  changes made: [sounds/ambient/CREDITS.md](../sounds/ambient/CREDITS.md). White and pink noise are generated.
- Wake word "Okay Alfred": [Tater Totterson](https://github.com/TaterTotterson/Tater-Wake-Words) (MIT); "stop":
  ESPHome's (Apache-2.0).
- The house commands for later: the time of grace and the states of a command follow the idea of
  [ha-at](https://github.com/wonderslug/ha-at) by Brian Towles (MIT); no code of it is used.
- A camera's picture on the card of who rings follows the idea of
  [TECHO5](https://github.com/HuskerMinion/techo5) (MIT; `echod/internal/lib/hass/camera_proxy.go` and
  `feature/home/camera.go` at `13e3457`); no code of it is used.
- The listening sound only after a pause: the idea of
  [echo-dot-assist](https://github.com/Gamer92000/echo-dot-assist/blob/fb6c5bf3680ce77fa89607c0c92740adce5eeeca/src/hassmic/wakeauto.c)
  by Gamer92000 (MIT); no code of it is used.
- The light before the alarm follows the idea of the sunrise of
  [TECHO5](https://github.com/HuskerMinion/techo5/blob/13e345780cae9db08d0eb565796656e3adbd39d6/echod/internal/feature/alarm/sunrise.go)
  (MIT); no code of it is used.
- ⚠️ The stop words **"basta" and "stop_alfred"** were trained here on synthetic speech that includes some
  [Piper](https://github.com/rhasspy/piper) voices whose datasets allow **non-commercial use only**. Fine for a
  personal device; if you build something commercial, retrain them (see
  [characters/alfred/stopword/README.md](../characters/alfred/stopword/README.md)).
- The Home Assistant logo in the README's diagram is a trademark and the property of the
  [Open Home Foundation](https://www.openhomefoundation.org/), shown as it is to say which part runs there.

An independent project, not affiliated with Home Assistant, Lenovo or Amazon; ThinkSmart, Echo and Echo Show are
trademarks of their owners.
