# Working on home-companion

Read this first; it is written for coding assistants (Claude Code, Codex, Gemini CLI…) and for people. The
maintainer's time is the scarce resource: work from these files, do not ask what they already answer.

## What this is

A light voice companion "body" for small Linux devices with a microphone, a speaker and a screen (first
device: Lenovo ThinkSmart View with [thinksmart-view-debian](https://github.com/m0s4ik/thinksmart-view-debian);
first character: Alfred). The body hears its wake word on the device, shows an animated character, runs
timers and simple commands ("reflexes") by itself, and is a Wyoming satellite for Home Assistant. The
thinking is Home Assistant's: its pipeline (speech-to-text, conversation agent, voice) as the user set it up;
`home-companion-brain` lends that agent tools over MCP (memory, reminders, shopping list, the house with safety gates).
**Lightness first**: RAM, CPU and dependencies are measured on a 2 GB arm64 device.

How it is built and why: [docs/design.md](docs/design.md); the screen: [docs/ui.md](docs/ui.md). A ready task for a
contributor or a coding assistant: [docs/android-port.md](docs/android-port.md).

## Map

| Crate | What |
|---|---|
| `crates/home-companion` | the body; see "Inside the body" below |
| `crates/audio` | one owner of speaker and microphone (ALSA on Linux, `cpal` elsewhere) |
| `crates/wakeword` | microWakeWord models on TensorFlow Lite Micro |
| `crates/reflex` | the closed Vosk grammar (`characters/*/grammar/<lang>.toml`) and the `home-companion-reflex` helper |
| `crates/wyoming` | Wyoming protocol, the satellite server and a fake Home Assistant for tests |
| `crates/sendspin` | Music Assistant's player protocol (Sendspin), no socket, sound or thread in it; the body runs it in `src/sendspin/` (off by default) |
| `crates/brain` | `home-companion-brain`: MCP tools for Home Assistant's agent, memory (SQLite FTS5), reminders, gates |
| `crates/safety` | which Home Assistant entities may be controlled, and which only after a yes: one table for the brain (voice) and the board (tiles) |
| `crates/panel` | `home-companion-panel`: the browser panel's pages (`web/`) on the home network; keeps nothing, every request goes to the body (`crates/home-companion/src/panel/`) over a Unix socket |
| `crates/httpd` | the small HTTP/1.1 server pieces (request limits, answers) of the QR link, the brain's MCP server and the panel |
| `crates/character`, `crates/locale` | character packages (`characters/`), the body's words (`locales/`) |
| `crates/webview-*` | the protocol and test tools of the Home Assistant view helper (`web/`, C) |

## Inside the body

`crates/home-companion/src/`:

| Where | What |
|---|---|
| `main.rs`, `start.rs` | the order things start in; one function per part started |
| `core.rs`, `core/` | the state machine: wake word, conversation, reflexes, ringing, media, the brain's questions, what the screen asks (`from_screen.rs`) |
| `ha/` | Home Assistant: the setup after the QR link (`setup/`), the WebSocket hub (`hub.rs`), weather, voice, usage |
| `ui/screen.rs`, `ui/screen/` | the screen's controller, one `*_ui.rs` per subject (`radio_ui.rs`, `board_ui.rs`…): its callbacks (`wire_*`) and what it shows |
| `ui/*.rs` | what the screen shows, computed without a screen (`cards.rs`, `board.rs`, `widgets.rs`, `radio_view.rs`…), and the renderers |
| `ui/screen_trait.rs`, `ui/bridge.rs`, `ui/bridge/` | the only door between Rust and Slint: the `Screen` trait and its implementation, one file per state group |
| `ui/webview/` | the Home Assistant view |
| `panel/` | the browser panel's requests (`*_ops.rs`), the remote screen |
| `nearest.rs`, `nearest/` | which of several devices that heard the wake word answers: the score, the messages, the state machine, the link over Home Assistant's bus (off unless `[wake_word] nearest_only = true`; `core/nearest.rs` drives it) |
| `radio/`, `sounds/`, `sendspin/`, `intercom/`, `feeds/`, `settings/` | one subject each |

`crates/home-companion/ui/` (the screen, Slint):

| Where | What |
|---|---|
| `companion.slint` | the window only: what is drawn over what, and the movements between pages |
| `pages/<subject>.slint` | the pages and dialogs of a subject |
| `layouts/small/<subject>.slint` | the same pages on a small panel (960x480): places and sizes only; docs/ui.md §2 |
| `parts/<subject>.slint` | what the two layouts of a page share: the pieces, the colours and the words chosen from the data |
| `state/<subject>.slint` | what Rust gives a subject's pages and what they ask of it: one `global` (`RadioState`…) and its structs; `app.slint` has what every page uses |
| `design/` | tokens, icons and the components pages are made of, one file per family |

A subject has the same name everywhere: `pages/radio.slint`, `state/radio.slint`, `ui/bridge/state/radio.rs`,
`ui/screen/radio_ui.rs`, `ui/screen/tests/radio.rs`. The exceptions: the timers, the alarms, the conversations and Undo
are in `ui/screen/desk_ui.rs`; the questions (`ask`), the notes and the reminders in `ui/screen/brain_ui.rs`; the page
More is `pages/more.slint` (`"altro"`), and `later_ui.rs` has the scheduled commands that `pages/brain.slint` draws.

**To add a page**: its state in `state/`, exported by `companion.slint`; the page in `pages/`; one
`if AppState.desk && AppState.desk-page == "name": NamePage { }` in `companion.slint`; its methods in
`ui/screen_trait.rs` and `ui/bridge/state/`; its behaviour in `ui/screen/<name>_ui.rs`, its `wire_*` called from
`ui/screen/wire.rs`. Two tests then ask whether it may be seen from the browser (`REMOTE_PAGES`) and without the PIN
(`LOCK_PAGES`).

**To draw a page for a small panel**: its component in `layouts/small/`, its name `true` in the global at the top of that
file; what it shares with `pages/` goes in `parts/`; a `<state>-960x480` in `tools/shoot-golden.sh`.

**To add a word to the screen**: the field in `ui/state/words.slint`, its name in `set_words`
(`ui/bridge/state/app.rs`), the text in `locales/*.toml` (English and Italian; the others fall back to English).

## Inside the brain

`crates/brain/src/`: `agent.rs` holds the brain, the first list of tools (`tools()`) and the call of one of them
(`Brain::tool`). What the tools do is in `agent/`: the devices (`house_tools.rs`; the plain commands done without
waiting for the model: `direct.rs`), commands for later (`planned.rs`), calendars (`calendars.rs`), lists, views, radio,
photos (`ha_tools.rs`), other rooms (`intercom_tools.rs`), memory (`recall.rs`), reminders (`upkeep.rs`), what waits for a
yes (`asked.rs`), what the body asks (`control_ops.rs`). The files beside `agent.rs` do not know the tools: Home
Assistant's API (`ha.rs`), the database (`memory.rs`), which devices a sentence means (`aim.rs`), what may never be
done (`safety.rs`).

**To add a tool**: its description in `mcp_tools` (`agent/mcp.rs`), its name in the match of `Brain::tool`
(`agent.rs`), what it does in a file of `agent/`; if it acts, its name in `ACTION_TOOLS` (`collect.rs`); a word about it
in `crates/home-companion/src/ha/agent-prompt.*.md` when the model does not find it by itself.

A file has one subject. Past 1,000 lines or so, look for the second one and split it; tests longer than 300 lines live in
the module's own `tests.rs`.

## Commands

```sh
PATH=$HOME/.cargo/bin:$PATH
cargo test -p home-companion --lib            # the body (~540 tests, ~10 s)
cargo test -p brain                           # the brain
cargo test -p home-companion --tests          # against the fake Home Assistant
cargo test -p safety -p panel -p httpd        # the gates, the browser panel's server, HTTP
crates/home-companion/tools/shoot-golden.sh && python3 -I crates/home-companion/tools/check-golden.py \
    crates/home-companion/fixtures/golden crates/home-companion/out/golden   # golden screenshots (release build, Xvfb)
cargo run -p home-companion -- --simulator    # the screen in a window with the laptop's microphone (default features)
cargo run -p home-companion -- --renderer headless --state home --exit-after 3 --screenshot /tmp/home.png
```

Device build (arm64, from an amd64 Debian with the arm64 multiarch libraries): `cargo build --release --target aarch64-unknown-linux-gnu -p home-companion
--no-default-features --features fbdev,gpu`. `git checkout Cargo.lock` afterwards if a local patch changed it.

## Releasing

GitHub builds and tries every release, up to a **draft**; publishing is the maintainer's, by hand. Never publish one,
and never move or delete a tag of a published one.

1. Commit the version: `version` in `Cargo.toml` and in `crates/home-companion/Cargo.toml`, the same (`Cargo.lock` follows).
2. Start [release.yml](.github/workflows/release.yml), in one of two ways: push the tag `v<version>`, or by hand
   `gh workflow run release.yml --ref <branch> -f version=0.6.0`, which takes the branch's head (the tag is then made by
   GitHub when the draft is published). It refuses a version that is not the one in Cargo.toml
   at that commit, one already published (also when its tag is moved), and a tag that is on another commit.
3. It runs the whole CI on that commit, builds the bundle in Debian 13 arm64 containers
   ([tools/release/container.sh](tools/release/container.sh): the programs on three machines at once, then the bundle), tries it
   ([check-bundle.sh](tools/release/check-bundle.sh), [packaging/tests/install.sh](packaging/tests/install.sh)) and
   leaves a draft with `home-companion-<version>-arm64.tar.gz` and `SHA256SUMS`, a pre-release when the version has
   `-rc`. Run again before publishing, it replaces the draft's files and keeps its notes.
4. The maintainer writes the notes over the draft's skeleton and tries the bundle on a device.
5. A release (not a release candidate) is in `main` before it is published: the README's install command takes
   `get.sh` from there. The draft can be built first, from the version's branch; then merge that branch with a merge
   commit, not squashed or rebased, so that the draft's commit is in `main` as it is and nothing is built again. Until
   it is, the workflow warns and the skeleton of the notes says so.
6. The maintainer publishes.

What the bundle takes from outside, with fixed sums: [packaging/README.md](packaging/README.md#the-release-bundle).

## Rules

- Code, comments, commit messages and docs in **English**; every new source file starts with
  `// SPDX-License-Identifier: GPL-3.0-or-later` and `// SPDX-FileCopyrightText: 2026 Andrea Mattera`
  (character assets: CC0). No new dependency without saying why and what it costs in size.
- **No private data** anywhere: no IP addresses of a real network, host or room names, tokens, Wi-Fi names.
  Examples use `ha.example`, `192.0.2.x`.
- Every change comes with tests where the logic is testable (pure functions are preferred for that reason);
  `cargo test` green before a commit. UI changes come with a headless screenshot.
- Home Assistant is used only through what a normal installation has (WebSocket/REST with the user's token,
  Wyoming, its built-in MCP client, `ai_task`): no add-ons, no MQTT, no second API key on the device.
- Never control locks, alarms, doors, gates or garage doors by voice; covers and valves only after a yes.
- Commits small and described (what and why). Do not change the design, the licenses or the public repos'
  history; open a question instead.
