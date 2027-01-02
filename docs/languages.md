<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- SPDX-FileCopyrightText: 2026 Andrea Mattera -->

# Languages

Italian, English, Dutch and German, complete: the screen (`locales/`), the reflexes' grammar
(`characters/alfred/grammar/`) and the speech model the installer downloads (the radio's and the sounds' reflexes are in
English and Italian for now: in Dutch and German those requests go through Home Assistant's agent). With any other
language set in Home Assistant, the device still works (Home Assistant answers in its language) without the local
reflexes. The German and Dutch texts of the newer parts (the widgets, the browser panel, the board, the radio,
the sounds, the intercom) are machine translations for now: corrections welcome.

Japanese: the screen, translated by [yoshem0n](https://github.com/yoshem0n) (the newest texts are ours, for them to look over). It
has no reflexes yet: what is said goes through Home Assistant.

Adding a language: a `locales/<lang>.toml`, a `characters/alfred/grammar/<lang>.toml`, the number words in
`crates/reflex/src/slots.rs`, and the [Vosk model](https://alphacephei.com/vosk/models) in the installer's
`VOSK_MODELS` table (and `--language`). For the character and Home Assistant: `[phrases.<lang>]` and
`persona.<lang>.md` in `characters/alfred/`, `crates/home-companion/src/ha/agent-prompt.<lang>.md` with its line in
`agent_prompt()` and the OpenAI hints in `speech_hints()` (both in `ha/setup/agent.rs`); the brain's own words (yes/no
questions, the morning summary's fallback) in `Lang` of `crates/brain/src/house.rs`.
