<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- SPDX-FileCopyrightText: 2026 Andrea Mattera -->

# The body's screen: the quiet desk

The visual system of the companion screen and the specification of what is built:
`crates/home-companion/ui/companion.slint` (the window), `crates/home-companion/ui/pages/` (the pages and the dialogs, by
subject; `casa.slint` is Home Assistant's view), `crates/home-companion/ui/state/` (what Rust gives them),
`crates/home-companion/ui/design/` (tokens, components, icons) and `crates/home-companion/src/ui/` (the data). Golden
screenshots of every screen: `crates/home-companion/fixtures/golden/` (`home-companion --simulator --state <name>`,
the names are in `crates/home-companion/tools/shoot-golden.sh`). The rest of the design is in [design.md](design.md).

The words quoted below are the English locale's (`locales/en.toml`); every language has its own file.

## 1. Direction

1. **Quiet desk**: the character keeps his stage on the left (x 0-512) and nothing is ever drawn over him; everything
   else lives on his desk, one column on the right, in three fixed bands (top, middle, action band). The stage and the
   bands never move, so a button, a card or a title is always where the eye expects it (one exception: beside a scene
   wider than the stage that stays, the deck chair of Offline, the column starts 48 px further right).
2. The home is calm (a big light clock, one line "date · sky temperature", one gold round "Talk"); it scales because
   **living things arrive as cards** (at most three) and **everything else is one tap away in "More"**, a desk page,
   not a full-screen launcher.
3. **Every screen has the same action band**: three slots, the middle one is the only gold button (Talk, Stop,
   Retry); the dock is **HA · Talk · More** ("HA" on the dock and tight labels, "Home Assistant" in titles and
   sentences).
4. **Home Assistant is the only full-screen view**, with three ways back (nothing on top at rest; a tap shows the
   indicator and the home button for 4 s; the swipe in from the button's edge and Vol+ with Vol− always work).
5. **Icons are filled Material Design Icons drawn as SVG images**, never as vector paths, sized for the distance they
   are read from.

## 2. Layout

The panel is 1280 x 800 (landscape).

Another panel shows the same layout scaled (`ui/fit.rs`, software renderer): 800 logical pixels high, at least 1280
wide. A panel wider than 16:10 gives the extra width to the desk column and the board: 960 x 480 (the first Echo Show
5) is 1600 x 800 at 0.6. So nothing in the desk column may assume 808 px: place from `Grid.col-*` or the parent's
width, and give 1 px lines a height of `max(1px, 1phx)` (at 0.6 a plain `1px` comes and goes). To see a page at a size: `--renderer headless --size 960x480`.

**A small panel has a layout of its own** (preview): 960 x 480 logical pixels, drawn for 960 x 480 and not scaled. It is
chosen by the panel (`fit::choose`: at least twice as wide as high, and nearer to 960 x 480 than to 1280 x 800), or by hand with
`[ui] layout = "desk"` or `"small"` (`"auto"`). The pages people look at from afar are in `ui/layouts/small/`; every
other page is the desk's, scaled. The window changes its scale with the page (`Layout.small`; `small-wanted` in
`companion.slint`, `apply_layout` in `ui/bridge.rs`): the character, its lamp and its props are the same pixels in both.

- A file of `layouts/small/` has places and sizes only. A colour, a word, an icon or a destination chosen from the data
  is in `ui/parts/<subject>.slint`, for both layouts (`tools/check-layout-files.py` looks).
- Each has a global that says what of it is ready (`SmallHome.home`): until then the desk's page is drawn.
- Stage x 0-254; the contents x 256-800 (`Grid.col-*`; from 288 beside a wide scene), the **action rail** x 808-936:
  three slots of 128 x 160, slot n at y n x `Grid.slot-height` (`Grid.rail-x`, `slot-width`), where the desk has its
  action band.
- A length that is a whole number of pixels stays what is written (`Fit.resample` is false on the small layout).
- **Conversation, what rings, timers** on it: the same pieces (`ui/parts/`), "Stop" always the middle action. The answer
  is 28 px (seven lines, then "…"). What rings stops at a touch anywhere but on the character (x 254-960) and on its
  first action, "later"; it closes the control center, in both layouts. "New timer" and "New alarm" are sheets of 664 x 464 over the contents and the actions; what is being
  chosen is in `TimersState`, so a change of layout under them loses nothing. In a column under 640 px the rows of
  `design/lines.slint` have their buttons closer, the time left beside the name and the days on two lines.

- **Stage** x 0-424 (a third of the screen, `Grid.stage-width`): the character's own, nothing is drawn over it. A
  tap wakes the screen; a double tap on the mouth opens the settings.
- **Desk column** x 424-1232: 808 px, centre 828 (`Grid.col-x`, `col-width`, `col-cx`); 48 px from the right edge.
  Beside a wide scene (`Grid.wide-stage`, set by Rust with the pose) x 472-1232: 760 px, centre 852, the same right
  edge; every page follows, so nothing may count on 808.
- **Bands** (y): page header 32-96 (back chevron + title, the time small at the right); home time band 48-290 (clock
  at 48, date line at 240); **middle band 312-600** (home: three 88 px cards, 12 px apart; pages: 112-608, their
  content **scrolls inside the band**, the header and the action band never move); **action band 640-776**: three
  160 x 136 slots centred at x 628, 828, 1028. The compact home (Settings → Screen) moves the clock up and the
  middle band to 228-616 (four cards), the action band to 656-792.
- Screen-level actions only in the action band; actions on an item inside its card or row. A slot without a job
  stays empty. 8 px grid, whole-pixel positions (icons are drawn 1:1). Dialogs sit on the desk, or in the middle of
  the screen over Home Assistant's view.
- **Every target is at least 64 x 64** (bare actions: the whole 160 x 136 slot; the switch: 96 x 64 around its
  72 x 40 track; the home button over Home Assistant: 96 px).

## 3. Tokens (`design/tokens.slint`)

| Token | Value | Use |
|---|---|---|
| `bg` | `#03050d` | the character's background (poses are opaque pictures on it; their plates are flattened to it at load) |
| `surface` / `surface-2` | `#111318` / `#1b1c22` | cards, tiles, groups, dialogs, the HUD / pressed, the user's chat bubbles |
| `line` | `#2a2824` | 1 px borders, separators, tracks |
| `text` | `#efe9df` | clock, titles, body (16.9:1) |
| `text-2` | `#a39b8f` | date, second lines, values, bare icons, action labels (7.4:1) |
| `text-3` | `#8a8479` | hints, captions, section titles, disabled (5.5:1 on bg, 5.0:1 on surface) |
| `accent` / `accent-deep` / `on-accent` | `#d4ab63` / `#35281a` / `#1f170c` | the one primary per screen, the marks of living things |
| `danger` | `#e07a5f` | the body's own problems (no connection, a view that cannot open) |
| `ok` / `warn` | `#8cc084` / `#e6c15a` | the setup's checks (Settings → Home Assistant) |
| `night` | `#5c5750` | the night clock and its line |
| `scrim` | `#000000b3` | behind a dialog |

The conversation colours (listening, thinking, speaking, error) stay **the character's** (`character.toml`); the body
uses them for the wave and the Stop ring only.

**Type** (Inter; eight sizes): 160 Light (the clock, Inter Tnum), 96 Light (a finished timer's name, the start-up
name), 48 (state phrases, dialog digits), 40 (notice and music titles; countdowns and alarm times in Inter Tnum), 34
(page titles, the answer, the date line), 28 (card titles, rows, tiles), 24 (chat, hints, second lines, action
labels, Medium for labels), 20 Medium tracked (section titles, timestamps). Light only at 160 and 96: thinner stems
go grey from across the room. **Inter Tnum** is Inter with the digits' cmap pointed at Inter's own tabular figures
(Slint has no font-feature API; without it the clock would shift every minute).

## 4. Icons

Filled MDI glyphs as SVG files, one per size (`design/icons/<size>/<name>.svg`, made by `tools/make-icons.py`, listed
in `design/icons.slint` as `Icons.<name>-<size>`), drawn as `Image { colorize }`. femtovg fills MDI paths badly at
these sizes (thin holes covered by anti-alias fringes); resvg rasterizes them cleanly, once per size, and the GPU
draws a textured quad. Sizes: 48 the action band and tiles, 44 inside the gold disc, 40 the page header, 32 cards and
weather, 28 rows and the HUD, 24 inside the timer ring. Glyphs: dock `home-assistant` (HA: its own mark, never in a disc), `microphone`,
`view-grid-plus-outline` (More); `home` only means "back to the character" (the button over Home Assistant);
`timer-sand-full` for a heavy view, `plus` for "+1 minute", `timer-plus`/`alarm-plus` for new timers and alarms,
`radio` for the radio, `equalizer` for the station on air, `heart` (gold) and `heart-plus` (`text-3`) for a
favourite and a station to keep (filled glyphs only: no outline heart), `widgets` for Settings' row Widgets, `stop` for the radio off.
`Path` stays only for shapes that are data (the timer ring, the curves) and for the board's tiles, whose icons are
the user's choice among the whole set (§7): drawn from their path data at their size.

## 5. Components (`design/`)

`Icon`, `BareButton`, `PrimaryButton` (96 px disc; `stop` draws the square; Stop takes the state colour),
`PillButton` (64 px; gold only in dialogs), `RingButton`, `GlyphButton`, `Toggle`, `TimerRing` (empties clockwise from
12 o'clock, one short path a second), cards (`Card`, `InfoCard`, `TimerCard`, `NowPlayingCard`), `PageHeader`,
`Tile`, `SectionTitle`, `Group` + `Row` (chevron, check, switch, or a switch whose row opens a page: `toggle-page`, the
chevron left of the switch), `Stepper`, `Chip`, `StationTile` (a station's initials in gold on a rounded tile, the
radio's icon when the fonts cannot draw them; nothing is fetched), `TimerLine` (24 px between
pause and cancel), `AlarmLine`, `ChatUser` / `ChatCharacter` (as tall as their text) / `ChatSeparator`, `Step`,
`Dialog` (scrim, icon or an icon's path data, title, text, content, Cancel ring + gold action), `VolumeHud`,
`ControlTile` and `LevelBar` (the control centre), `BoardTile`, `BoardGrid` and `TileControlView` (the board and its controls, §7). No shadows, no blur, no gradients over content (one 48 px fade at the top of the chat list).

The **intercom** is a `Dialog` without a veil (`IntercomState`, texts in `ui/views.rs` `IntercomWindow`): Alfred
listening and speaking stays in sight. Cross on the ones that only tell, a running line while something is awaited.
A message's window has **Repeat** left of the gold Reply, narrower and plain (`cancel-small`), only while the core keeps
its voice and is free to play it: it plays the message again, or stops it, and the window stays; the cross and a tap
around it close it.
The same window tells what **rings in another room** (a bell, "A timer in Kitchen"; "Kitchen: Pasta is ringing" where
it was asked for) with Stop, which takes the width, and the cross, which closes only the card; after Stop a running line
until that room is silent. It makes no sound, and is not shown over a bell of this device, nor in the night or on a
screen put to sleep on purpose unless the timer was asked for there (then without waking that screen). Stop works from the remote screen too.
While it rings, listens or is in a call the remote screen is hidden; a window that only tells stays there, but its
Reply, and the widget's Call, Message, Tell everyone and Reply, do nothing from the browser (they open the room's
microphone); Repeat and the widget's Listen, which only play, work from there too.

The **PIN pad** (`design/pin.slint`: `PinEntry`, and `PinDialog` around it) is one for its four places: under a question
about something outside the device's room, over the page where something behind the PIN was touched, under a browser's
request (with its code), on the page that chooses the PIN. Four dots, a line (a hint, or in `danger` "Wrong PIN. Tries
left: 3"), keys 180 x 84 with a gap of 10: 1-9, then Cancel · 0 · delete. During a wait the keys give way to the time
left (96, `accent`) and why; with a file that cannot be read, to how to reset it. The keys tell Rust which was touched
and Rust says only how many digits are in. A pad that opened by itself takes nothing for its first 700 ms; one opened
by a touch closes after a minute alone. A pad that closes, however, leaves no digit to the next one. Under a question
about more than three devices the first two are named, then "and 5 more": the keys need the room.

The house **Yes/No question** (a cover, a valve) is a `Dialog` the brain owns: it opens on the brain's `confirm`
and closes on its `confirm_done` only (a tap marks it and waits; safety nets: its expiry, 3 s after a tap). A spoken
yes is taken back for one second: meanwhile the gold Yes button pulses (`confirm-blink`, about three pulses between
its ring and the gold fill) and No stays a target that wins.

## 6. Screens

- **Home**: clock; "Wednesday 4 November · ⛅ 14°" (date in the locale's case, temperature rounded, no unit, in
  `text`; the glyph and the temperature disappear together without data from Home Assistant). Nothing alive: the
  character's idle phrase (Say "Okay Alfred") in `text-3`. **Cards**, at most three, most urgent first
  (`crates/home-companion/src/ui/cards.rs`): (1) the body's status ("Home Assistant is not answering · I retry by
  myself · timers and alarms work", or "Home Assistant cannot find Alfred · tap to fix"; a tap opens the Home
  Assistant page and repairs at once), then the setup in Home Assistant when it needs the user, (2) due reminders that
  need an OK ("1 of 3" when more wait), then a screen mirroring left for the home, then the recipe left open ("Recipe: Mushroom risotto · Step 3 of 8"), (3) timers, soonest first, at most
  two (more become one "+N timers" card that opens the timers page), (4) the next alarm within a day, (5) the next
  reminder, (6) the shopping list, (7) what plays, (8) the last long answer for a few minutes (opens Conversations).
  A tap on a card opens what it belongs to. A card of Home Assistant with a `camera` (automations.md) is two cards and
  their gap high (`HouseCameraCard`): the picture whole in a 292 x 164 frame on the left, title and text beside it,
  **OK** bottom right; one at a time, first among Home Assistant's, an ordinary card where one place is left.
- **A camera of the house** (`page == "house-camera"`, `ui/pages/house-camera.slint`, `--state camera-page`): that card
  touched, or a camera asked by voice where there is no Home Assistant view. Header with the card's title (cut before the
  clock), the picture whole in a 16:9 frame, **OK** in the middle
  of the band when there is a card. No picture yet: the camera's sign and "One moment…", then "The camera is not
  answering." A picture older than five seconds goes: what is on the screen is always of now.
- **Widget** (`crates/home-companion/src/ui/widgets.rs`, `WidgetPanel`): one panel under the cards (their own gap: cards and
  widget are one column from the date down, what is left stays free above the action band) that turns
  through what is around the house, up to eight pages in the user's order: **Coming up** (reminders and calendar
  events of today and tomorrow: the time in gold on the left, "tomorrow" with the time on the right), **Markets**
  (stocks, indices, currencies, coins chosen from the browser: name, the day's curve, value, change), **Weather**
  (no header: a big block, the sky 112 px on the left (144 on the compact home), a dotted text-3 divider, then
  "Now · Cloudy" in caption, the temperature in Light (96, 160 on the compact home) with high and low beside it,
  and a line with sunrise, sunset and the wind's arrow (where it blows to) with its speed; after today's sunset
  (`sun.sun`; 18:00 without it, or in polar day and night) it shows tomorrow: its sky, its high as the number,
  its low and wind. Under it, with three slots or more, the next hours in one small line (hour, sky,
  temperature; without an hourly forecast the next days with their high). Two slots: the block alone; one slot:
  sky, temperature, what it is, the range), **Other cities** (the time there in gold, the name, the sky, the temperature), **Shopping** ("4 to buy" in
  the header, one item a row), **Notes** (the board, a note a row), **Sensors** (Home Assistant's numbers chosen from
  the browser: name, the last 24 hours' curve, value, change against 24 hours ago), **To check** (doors and windows
  open, then batteries under 20 % from the emptiest; only when there is something), **Now playing** (a chosen media
  player, only while it plays; never Alfred's own AirPlay, which has its card), **At home** (who is home, away or
  in a zone; off by default: anyone in the room reads it) and **Radio** (below). Markets, Other cities and Sensors can be in the turn
  **more than once** (up to 4 each: "Markets", "Markets 2", or a name given in the browser), each page with its own
  list and its own place; the feeds fetch every page's items once. It comes in **two sizes only**, the same for every
  page (`widgets::size`): **full** when the cards leave 3 slots free or more (4 on the compact home with no card:
  still 3) = the three slots' height (288 px) whatever the page shows, its content from the top: a header (icon 28,
  the name in 20 Medium `text-3`, at the right a count, the rows shown or the time of old data) and up to 4 rows of
  52 px, the dots inside; **one line** with 1 or 2 free = one row as tall as a card without header (a page's own
  summary: the first quote without its curve, "Doors and windows open: 1 · Low batteries: 2" (one thing alone by its name), the first note and "+2"); 0 = no widget. Never a
  height in between, so the pages of the turn never change size. Rows that do not fit are cut, never
  shrunk; text never under 20 px, rows in 28. **More rows than fit** (Markets, Sensors, Notes, To check, Cities, At
  home): the page shows a window that moves on each time the page comes back ("5-8 of 8" in the header), or every
  interval when it is the only page. **A row with a number**: the curve (a `Path` whose commands Rust computes, 160 x
  32, stroke 2 px `text-2`, no fill), the value in a right-aligned column of 176 px (so the curves stand in a
  column), the change ("▲ 1.2%", "▼ 0.5"). **Colour only on the markets** (`ok` up, `danger` down): for a
  temperature or a power, up is neither good nor bad. **Old data** says when it is from ("data from 14:02") after
  two intervals and leaves the page after a day (the markets: two). **Cards and widget**: with its page on, the
  next reminder and the shopping list are pages of the widget, not cards; everything that asks for attention or a
  gesture stays a card and wins its slot. A page with nothing to say is not in the turn (no "No events today"); one
  page: no dots, no turn. The invitation shows only with neither a card nor a widget.
  **The turn**: every 20 s (Settings → Widgets: 20 s, 30 s, 1 min or by hand), driven by the body's
  one-second tick, never by an animation of the screen; it stands still while the home is not what is on screen
  (another page, Home Assistant's view, a mirrored screen, a conversation, a ring, a reminder full screen, the
  night, the screen off, the control centre, a dialog) and the page stays a whole interval when the home is back.
  The page on screen is a photograph: new data shows when it comes back, or at the minute (no thread ever writes a
  property: the feeds and Home Assistant's data wait in the screen until then). A swipe across turns it: the page follows the
  finger with the next one beside it (`HomeWidget`, parts/home.slint), goes on past a quarter of the way or with a
  flick, else comes back (the turn by itself fades); over its keys too, which are not touched. A tap opens
  its own page (Scheduled, Weather, Shopping, the trends, the city, Notes, To check); Now playing and At home
  have none (the widget's window already goes through every row) and do not even press. After either the turn waits a minute. Dots of 6 px, 16 apart, in the band's last 16
  px (the current one `accent`, the others `line`). Not at night.
  **Radio** (`Kind::Radio`, `ui/radio_view.rs`; always in the turn when on: with no favourite and nothing on it
  invites, the radio's tile, "Choose a station" and "Tap here" in `text-3`, a chevron, full
  or on one line, and a tap opens the Stations page, back to the home): the
  turn **holds on it while it plays or connects** (`Band::pin`; a swipe still turns away, and after the minute's
  hold it comes back), and what plays is drawn as it changes (the one page that is not a photograph). Its controls
  take their taps in the widget (a drag across still turns it); a tap elsewhere opens the Radio page. **Full, on
  air**: the header (radio icon, "Radio", at the right "On air" after a gold dot, or "Paused", "Connecting…", "Not
  reachable" in `danger`), the station's tile 104 px, its name 34, the StreamTitle 24 `text-2` (or what goes on),
  previous · the gold disc 72 · next, and the first three favourites as chips (52 px, the one on air gold; a tap
  plays it) left of the volume keys; with fewer, wider chips and a last one, outlined, with a plus ("Add a station",
  the plus alone where the words do not fit). **Full, silent**: the favourites as tiles (`StationCell`), two a row,
  windowed as the other lists ("1-4 of 6"); a tap plays one. The rows share the whole room under the header, so few
  favourites get taller tiles and nothing stays empty below: from 170 px high everything is stacked (the initials
  larger, a play glyph in the corner, the name at the bottom). An odd tile has beside it the outlined place for one
  more station ("Add a station": the Stations page, on a list to choose from: the country's, or the genre it was
  left on). **One line**: the station's tile 56, its name and title, the disc 56
  (pause, or play the first favourite) and next. There is no two-slot shape: `widgets::size` gives only full or one
  line. While the radio is what plays and its page is on, it is the widget, not the music's card.
  **Sounds** (`ui/sounds_view.rs`): six pads, which **never move while they are seen**: a tap lights or puts out a pad
  where it is. The sounds on go first, then the others, both in the user's order, only once the pads are off the
  screen (another page of the turn or of the screen, a conversation, the night, the screen off; not the control centre
  or a dialog over the home), so they are in place when they come back. While seen, they are chosen again only for a
  new order from the browser or a sound turned on that has no pad.
  **Intercom** (`ui/intercom_view.rs`, `IntercomPage`): in the header "Tell everyone" as an outlined key; the last
  message on a row of its own (whose, when, "not heard yet" in gold; Listen, gold until it is heard, and Reply); the
  rooms on `surface-2` tiles, two a row (the only one takes the whole width), each with Message (the microphone) and
  Call (the phone, gold). Where a tile is tall enough (126 px) the keys stand under the name with their words, else
  beside it as icons; six rooms (four under a message), then windows ("1-4 of 7"). Nobody else in the house: a
  sentence says so. **One line**: the last message with its two keys, else the only room with its own, else "Tell
  everyone"; a tap elsewhere on it opens the Intercom page. On the full size, which has it all, a tap elsewhere does
  nothing. A drag across, also from a key, turns the page.
  Settings → Widgets: the interval, then a switch per page in the turn's order (scrolls),
  with a line in `text-3` under the pages whose content is chosen from the browser ("3 chosen · in Settings > Access
  from the browser"); Radio's line names the favourites ("Jazz Lane and 5 more", or the widget's invitation without any) and a tap on its row (not the switch, a
  chevron left of it) opens the Stations page; back goes to Settings. The
  default order (`Kind::ALL`) goes by how little a page needs to have something to say: Coming up, Weather, Radio,
  Sounds, Intercom, Shopping, Notes, To check, Now playing, Sensors, Markets, Other cities, At home, the custom ones; it is only
  for pages without a saved place, a saved order never changes. The
  order (a page new to settings.toml and on by default, as the radio after 0.4.0, comes right after the last page
  on, not at the end), the markets, the cities, Home Assistant's entities are chosen only from the browser panel (no keyboard
  here); saved as `[widgets]` in settings.toml (`order`, `on`, `seen`, `quotes`, `cities`, `currency`, `sensors`,
  `player`, `people`, `check_openings`, `check_batteries`; a second page's list under its key, `[[widgets.quotes-2]]`,
  `sensors-2 = [...]`, its name in `names`).
- **The browser panel** (`crates/panel/web/`, not this screen, same tokens): four sections (Home, Screen,
  Shopping, Settings, with Access as the last group of Settings; a tab bar at the bottom on a phone, a rail on the
  left on a desk). Home draws the device's screen whole with the chosen widget in its slot, the rotation as a
  numbered strip under it and the chosen widget's editor beside it (on a desk one screen with no scrolling: the
  device as large as the height left by the strip, the strip's tiles one line each, only the editor scrolls; the Radio's editor: what plays now with Stop, a search by name whose hits have Listen and
  Add, the favourites with a handle, Listen or Stop and remove with Undo, an address by hand; Listen plays on the device,
  never in the browser); Screen is the remote screen (off unless switched
  on on the device; each start asked on the device first, dialog `remote-ask` with Deny · Allow, 30 s then refused,
  unless Ask on the screen first is switched off there after the warning `remote-confirm-off`; one controller at a
  time, the device's sign with Stop; every page classified shown or hidden in `remote_ui.rs` `REMOTE_PAGES`, hidden
  ones and Home Assistant's own view never sent). The widget's pages are drawn
  by the panel from the body's own page model (`widgets::panel_pages` → `panel/widget_ops.rs` `model`: the same
  words, numbers and cuts as here, with three free slots), in the screen's Inter subsets and with `WidgetPanel`'s
  sizes in `em` of 16 px at 808 px (`.wc` in panel.css): what changes there shows in its preview at once. A chosen
  item without data yet shows "…"; what to check and now playing show an example ("(example)"). Removing is a bin
  and an Undo for 7 s (the body keeps the last removal of each device for 15 s); only Revoke asks twice.
  The page fills the window (gutters grow with it; forms and lists keep 880 px). The turn is a miniature of
  this home screen in the device's frame (Alfred, the browser's clock, the widget where the screen puts it, the
  three keys), as wide as there is room and never past 1:1; the widgets in columns of at least 440 px. Alfred's
  portrait and poses (tools/make-art.py, ~110 KB of WebP and PNG) give the header, the pairing pages (the
  screen's access dialog drawn on the device) and a few empty states their face; the icon is his face.
- **The widget's pages** (opened by a tap; the radio's is the Radio page above): **trends** (the markets or the sensors: a card each, read only: name,
  symbol or "data from…", value 40 Tnum, change, the day's curve 520 x 96, high and low; the sources' credit under
  them), **city** (the weather page with another city's data in its own time zone: "local time 15:02" in the
  condition's line; the cities as chips above; "Weather data by Open-Meteo.com (CC BY 4.0)" under the forecast),
  **Notes** (a row per note with its date, ✕ asks "Delete?" and Undo stays 5 s; "To write one: by voice or from the
  browser"; the chips "Scheduled · Notes" join it to the Scheduled page, which has the same chips (`ScheduledTabs`):
  they share one tile of More), **To check** (`page == "to-check"`: "Doors and windows open" and "Low batteries", a group each with
  a row per thing, the batteries from the emptiest with their percent; read only),
  **Intercom** (`page == "intercom"`, from the widget's one line only): the widget's full size, the same `IntercomPage`,
  with every room and no windows (it scrolls past six); "Tell everyone" takes the row the title has on the widget.
- **Offline** (Home Assistant does not answer the body either): the offline pose, the card; Talk still works for the
  local reflexes. The HA button is never dimmed: a tap opens the Home Assistant page, which checks and repairs at
  once, and Home Assistant's view opens if all is fine. On a device without that view (no WebKit, or a body built
  without the GPU) the button opens the board instead, Home Assistant's tiles. When only Home Assistant's own connection to the satellite is
  missing (it answers, but looks for the character at an old address, or muted him) the home stays as it is with
  the card "Home Assistant cannot find Alfred" (`ui/screen/ha_ui.rs`).
- **The stage** (`ui/stage.rs`): every pose is drawn as tall as the character. A scene wider than the stage that stays
  on screen (the deck chair) keeps that size: it starts 8 px from the left edge and the desk column makes room for it
  (§2); its outline ends 8 px before the column down to the end of the middle band, while under it, where only the
  actions stand, it may go on to 16 px before the first one (else it is drawn smaller until it does). The other
  pages use the column down to the bottom: beside them the scene is as much smaller (87 %) as to stay clear of it all the
  way. On the compact home it stands 16 px lower, as the bands end. One that lasts a moment (open arms, in a
  conversation) does not move the desk: it is drawn smaller, whole, 8 px from the stage's edges and on the same floor.
- **Audio down** (`--state audio-down`, the audio did not start also after the reboot for it, `audio_down.rs`):
  home with a status card «The sound is not answering» in place of the offline one, for a minute before the next try.
- **Conversation**: the wave (72 bars, the state colour), the phrase 48, the heard sentence while thinking and small
  above the answer while speaking, the answer 34 up to five lines (the whole text is in Conversations). Stop takes
  Talk's place; in **error** ("I didn't understand", "Say it again? Just say «Okay Alfred»") the gold Talk stays, to
  try again; home after 6 s. A conversation is drawn over any page and leaves it as it was.
- **Timer or alarm finished**: takes over everything (Home Assistant's view too, which comes back afterwards):
  "Timer finished" (or "Alarm") in gold, the name 96 Light, the time since it ended counting up, "Touch anywhere to
  stop"; band "+1 minute" (each timer that rings again for a minute, with its own name; for an alarm "Snooze 10 min", as long as
  chosen) and Stop, with a ring that breathes.
  Under it the station of an alarm that wakes with one, or "Jazz Lane cannot be heard: the bell".
  After a sunrise its landscape stays behind the page as long as it rings: all in `text`, the station on the hill under the
  sun, no "Touch anywhere to stop" (a touch still does), and the character wakes up (`wake_from_sleep`) and waits.
  The character uses `timer_finished`, falling back to `speaking`. An alarm nobody stops in five minutes leaves a
  card with an OK on the home.
- **Good morning** (in preview; `core/morning.rs`): after an alarm stopped between 4 and 12, or asked by voice, the
  conversation view with "Good morning. It's 7:32." and the brain's words, said as an answer is; Stop, "stop" and the wake
  word end it. On the home it leaves a card like a reminder's ("Good morning", a sun, the words on one line, OK; a touch opens them whole in a pop-up with a cross), in the place
  of the brain's own summary of the day. Words not ready within 6 s of Stop, or no voice: only the card, with the chime.
- **More**: what is used, **eight tiles at most, never a scroll**, in the order of use: Timers and alarms, Scheduled (when
  the brain answers; "3 coming", reminders and house commands together), Recipe (only while one is open: "Step 3 of 8 ·
  Mushroom risotto"), Radio (always, while the radio is enabled: "6
  favourites", or the station on; it is **Music** while something else plays, and opens the Music page; with the radio
  off and the background sounds enabled it is **Sounds**), Shopping (when a
  list is configured), Memories (when the brain answers; "2 to confirm" when something waits), Conversations, and
  Settings last in the bottom right corner (the whole last row when the tiles are odd); each says what is going on
  there, and Settings says it when Home Assistant is not fine ("HA · Not answering"; a device that never had Home
  Assistant is fine without). A new function gets a tile only while it is alive, or a tab on the
  page of a tile it belongs to (Scheduled · Notes, Radio · Sounds), or none; what is set up goes to Settings. With more
  than four tiles they become compact (two columns, the icon left of the words), with more than six dense (four rows on
  the page). HA stays in the left slot, Talk in the middle.
- **Conversations**: sessions separated by "Today · 14:02 · Home Assistant", the user's lines in bubbles on the right,
  the answers on the left with a gold rule, newest at the bottom, scrolling. Band: **Start over** (the next exchange
  starts a new session), Talk, **Clear** (asks first). The history (`crates/home-companion/src/history.rs`): text only,
  on the device (`<state_dir>/conversations.json`, mode 600), the last 7 days or 50 exchanges; Settings → Language and voice → "Keep
  conversations" off keeps nothing and deletes the file. Never audio.
- **Timers and alarms**: TIMERS rows (ring, name, "Ends at 14:33" or "Paused", countdown, pause/resume, cancel),
  ALARMS rows (time, days and the station it wakes with ("Monday – Friday · Jazz Lane"), switch, delete; first the snoozed ones, "Snoozed until 07:10", with delete only; one that
  skips its next time says "Skipped Friday" under its days, and a touch there makes it ring) and under them how alarms ring (Snooze: 5, 10 or 15 minutes; The sound rises slowly, on by default; Light before
  the alarm: off, 15 or 30 minutes; Good morning after the alarm, off by default, only when the brain answers); a cancel or a delete hides the row and shows a 5 s chip with "Undo"
  before it really happens (no question); after an alarm cancelled or skipped by voice the chip stays 15 s and takes it
  back. Band: **New timer** (a dialog: preset chips 1, 3, 5, 10, 15, 30 min and a
  stepper, gold "Start"), Talk, **New alarm** (hour and minute steppers, day chips, gold "Save"; no day = once;
  with favourite stations, "Wakes you with" and a row of chips that scrolls sideways: Bell, then the favourites).
  Timers set by touch are the body's own (`local-N`); pausing or cancelling one of Home Assistant's timers is local
  only (Wyoming cannot tell Home Assistant). Alarms are the body's (`crates/home-companion/src/alarms.rs`,
  `<state_dir>/alarms.json`) and ring on the same screen as a timer, for up to five minutes.
- **Settings** (`pages/settings.slint`; reached from More, or a double tap on the mouth): **one screen, eight rows at
  most, never a scroll**, each with what it is set to: Language and voice ("English · answers: normal"), Volume, Screen,
  Widgets ("5 on the home · Radio on air"), Access from the browser, Home Assistant ("Connected", or what is wrong),
  Advanced, and About, with the version, always the last. A new setting goes inside one of these pages, not among the
  rows; how a function behaves is at the end of the function's own page (the alarms' snooze under Timers and alarms),
  since Settings is about Alfred and the device.
- **Language and voice** (`page == "voice"`): Language → its page; "Answers to his name" with − and +: Less often · Normal
  · More often, a step around the wake word's cutoff — the configuration's `wake_word.cutoff`, else the model's — of
  +0.02 or −0.04, applied at once and kept in settings.toml; the log's near misses tell which one a voice needs;
  "Listening sound" with − and +: Always · Automatic · Never, `listen_sound` in settings.toml, Automatic at first, on the
  browser panel too; Conversation mode, a switch, off by default: after every spoken answer of Home Assistant (not a
  reflex's, nor with the microphone off) the microphone opens again without the wake word for
  `[conversation] follow_up_seconds`, and a window nobody speaks in closes quietly; "Times in a row", a row shown only
  while the switch is on, with − and +, 1 to 10, 3 at first: how many such windows (a question of his within them counts
  as one) before the wake word is needed again; `conversation_mode` and `conversation_max` in settings.toml, both on the
  browser panel too; Keep conversations; Memory, a switch, on at first, with what off means under the group (`memory` in
  settings.toml, on the screen only).
- **Volume** (`page == "volume"`, `pages/volume.slint`): the device's volume on the control centre's bar; no volume HUD
  over it.
- **Screen**: night mode on/off, from, to; **Home** opens its own page (`home-look`): without the big buttons
  (`home_bare`, off by default) and the compact home, and under them the home in small as it becomes (`HomePicture`).
  Without the big buttons a touch on the character talks (and its mouth no longer opens the settings), Home Assistant
  and More are two small buttons at the sides of the clock, and the cards have the room: one more on the desk, wider ones on a
  small panel.
- **Advanced** (`page == "advanced"`): what is set once: Music Assistant; Only its own room, with the room or Off; Poses;
  **Suspend {name}** → "Suspend {name}?" / "{name} won't listen or play until you press Vol+ or Vol–. A timer, an alarm or
  a reminder wakes him." Cancel · **Suspend**, only on a device that can be suspended. Their pages go back here.
- **Only its own room** (Settings → Advanced, `pages/room-lock.slint`; [design.md](design.md#only-its-own-room)): what it does, the room the
  device is in, what keeps it from being turned on (no room yet, the brain not answering or not able to tell) with "Try again", or
  "Repair"; **Turn on** asks for the PIN twice. On: Turn off · Change the PIN (each asks for the PIN first), and a notice while the brain has not
  taken it, turned on or off. Only on the screen, not in the browser panel nor sent to the remote screen.
- **Home Assistant** (its row in Settings, the setup card, the control centre): linked, one row per check of the setup
  in Home Assistant (link, listening and voice, the brain's tools, the AI, the character's agent, speech and voice,
  who answers, the pause at the end of a sentence, the nightly tidy-up), each green, yellow or red with one line.
  Over them, where it stands: what the setup will do (before the first one), checking, "All set", "Something is not as
  I set it up", "2 things need fixing", or what a repair could not fix and what to do; the rows it speaks of come
  right under it. Under the rows, what may be chosen, each on its own page with a check on the one in use: the room (Home
  Assistant's areas; asked once by itself before the first setup, when the body starts again with the room in its name),
  the AI, its model (`ha/setup/model.rs`: the options of the agent's own form in Home Assistant, the recommended one
  first; without a list, the one in use and the recommended one, and a line that says why; not changed while an MCP
  server of Home Assistant is not loaded, or the agent would lose its tools; newer instructions wait likewise, and are
  tried again by themselves), speech-to-text, voice. The assistant comes after the room: the character's own or another
  pipeline of Home Assistant's, and with another the AI, model, speech-to-text and voice rows are not shown; with "Only
  its own room" on its row opens nothing. Band: "Set up", "Check and repair" while something needs it, else "OK"; and Unlink. Not linked: the QR page below.
- **Music** (AirPlay; its tile, card and page show only while something plays): cover 304 px, source, title, artist,
  album; transport in the action band. Without a title from the sender: "Audio playing". The radio has its own
  page instead (one page for it): while the radio is what plays, More's tile, the home's card and the widget
  open **Radio**, and the Music page (still reachable) shows "Radio · <station>" with the radio's icon in its bar.
  While the music has a timer (set by voice, or on the Radio page), "Off in 24 min ×" is in the header's middle.
  Music Assistant's music is on this page too, without the previous and next keys its server does not take.
- **Music Assistant** (`page == "player"`, `ui/screen/player_ui.rs`, from Settings → Advanced): the switch, a line in
  `text-3` (off: what it does; on: whether a server can find it, and under which name), "Who may play here" with a
  Forget each (two touches, 3 s, as Revoke). The question about a new server is the dialog `player-ask` (its name in
  `accent` on one line, elided; No · Yes, which answer after 0.7 s), the PIN pad when held to its room. It opens only
  over a quiet screen and leaves it to anything that rings, speaks or calls, to come back after.
- **Radio** (`page == "radio"`, `ui/screen/radio_ui.rs`): the station on (or the last one, or the first favourite,
  ready to play) as a 176 px tile, its name 48, the StreamTitle 28 `text-2` (or what goes on, `danger` when it
  failed), a small line "Jazz · MP3 128 kbps" in `text-3`; while it is on, the music's timer under them: 30, 60 and 90
  minutes (the one lit cancels it) and "Off in 24 min ×" (`MusicOffPill`), which takes away one set by voice too; then "Favourites" with "All stations ›" on the right and
  up to six favourites in two columns of tiles (the one on air `accent-deep` with a gold line and the
  `equalizer` glyph; a tap plays it) that share the 276 px down to the bar (84 px each with three rows, 132 with
  two, the whole with one: `StationCell`, the name on two lines from 110 px), "Add a station" beside an odd one or
  alone in the row without any; the Music page's bar at the bottom ("Radio · <station>", previous ·
  play/pause · next), with a **stop** key (`stop`, 36) before previous while the radio is on: play/pause only
  pauses, stop turns the radio off. In that bar the device volume (the control centre's `LevelBar`, 72 px, the same
  volume as the Vol± keys) stands in for "Radio · <station>", which the page already shows above. A radio paused or failed for five minutes turns itself off; a stream that is a
  file ends after playing once. With `[radio] enabled = false` there is no Radio page, no Stations page, no Radio in
  the widget's turn or in Widgets, and the browser panel's Radio editor says the radio is off. The gramophone stands at the character's feet as with AirPlay. Without any station: "No
  station yet · Choose some in All stations", and "Add a station" below.
- **Stations** (`page == "stations"`, from the Radio page and from Settings → Widgets → Radio; no keyboard): chips
  scrolled sideways to the screen's edge (Favourites, the device's country, the genres), the list under them in
  rows of 92 px (the initials' tile 52, the name 28, "Jazz, lounge · 192 kbps" in `text-3`, the heart: gold for a
  favourite, a tap adds or removes it). A tap on a row plays it. Between the chips and the list, a row **News bulletin** with
  its source opens the News page. The country comes from the time zone's country in
  tzdata's `zone.tab`, else the locale's region; the chip says "Your country" (no table of country names), and
  without a country it is "Popular" (the most voted everywhere). Lists come from Radio Browser through the core
  (`Command::Search`, at most 40), each with its request number: an answer to an older one is dropped; a list is
  kept 10 minutes. States: looking (a line), empty, the favourites' chip empty ("No favourites yet…"), offline or
  failed with **Try again**. 24 favourites at most: the heart then says so in a short line for 4 s.
  Radio and Stations stay while the radio plays (as the Music page with music on); else, left alone, they go home
  after a minute.
- **News bulletin** (`page == "news"`, from Stations, in preview): a line that says how to ask, the sources as check rows (a feed typed in
  the browser panel first, then the language's, then the others with their language; "about 3 min"), and at the bottom
  **Listen**, or **Stop** with the bulletin's title while it is on (after it "from 14:06 yesterday", for one more than six
  hours old). It stays as Radio and Stations do.
- **The radio's pages on a small panel** (`layouts/small/radio.slint`, in preview). Radio: the tile 120, the name 40,
  what it plays 24, the music's timer (while it is set, what is left takes the place of the choices: there is no room
  for both), the first three favourites and "All stations" in cells of 72 px, the volume bar and stop; previous,
  play/pause and next are the action rail. Without any station the gold action is Talk. Stations: the lists in a line,
  the stations in two columns of boxes with the heart (no second line; the name goes from 24 to 20, then over the
  initials, before a word would break: `longest_word`); News bulletin and Talk in the rail. News bulletin: a column of 68 px rows, Listen or
  Stop in the rail, and while it is on its title where the hint was. The tab Sounds opens the desk's page, scaled.
- **Screen mirroring** (AirPlay from a phone or a tablet, `page == "mirror"`, `crates/home-companion/src/ui/mirror.rs`):
  opens by itself when a session starts (over any page; Home Assistant's view and the control centre close) and
  closes back to that page when it ends. The sender's video centred on the character's background, as large as it
  fits without distortion (it re-lays out when the sender rotates). **Wide side bands** (a portrait sender: an
  upright phone leaves 456 px each side, a tablet 340): the left band is the character's stage (his pose 480 px
  tall, the idle phrase under it; in a conversation a small wave in the state colour, the phrase or the answer in two
  lines, and Stop), the right band the time (96 Light), the sender (`cast-connected`, gold, and its name), the
  sender's transport (previous · gold play/pause · next), the volume bar and **home** (`home`, the character's name).
  **A landscape sender** fills the screen: nothing on top at rest; a tap shows a 760 x 88 bar at the bottom for 4 s
  (home, the sender, previous · play/pause · next; a tap on the picture hides it); a conversation comes as Home
  Assistant's bar from the top. Home leaves the mirroring running: the home gets a card "Screen mirroring · <sender>
  · Tap to go back" that reopens it, with a close button that stops it. Before the first picture: the sender's name,
  a waiting line and the sliding line. A page left alone does not go home; the backlight stays up as over Home
  Assistant's view.
- **Link Home Assistant** (the QR page; at the first start on the device when no token is configured, until
  "Later"): a QR code (dark modules on ivory, whole pixels per module) with Home Assistant's authorisation page for
  this body ([design.md](design.md) section 8, `crates/home-companion/src/ha/link.rs`), three steps (scan, confirm
  in Home Assistant, done), a status line under them (gold when linked, or what went wrong in `danger`), the Wi-Fi
  and Home Assistant lines; band: the language, "Search again" (back to the search below, when the address was picked
  there and not configured; not once linked) and "Later" ("Close" once linked). Linked, the steps turn gold and the
  code dims; after the first setup the home shows a "Setup complete" card.
- **First start** (the device; the installer asks nothing): **Welcome** (`page == "welcome"`, when neither the
  configuration nor the settings have a language): the character on his stage, each locale's `first_welcome` side by
  side ("Welcome · Benvenuto"), one 88 px button (a card, the cards' gap) per locale file named in itself ("English", "Italiano"); a tap
  applies it at once as Settings → Language and voice → Language does (the reflexes' model and the brain included) and goes on. Then
  **Where is Home Assistant?** (`page == "find-ha"`, when the configuration has no `[home_assistant] url` and none
  was picked): `avahi-browse -rpt _home-assistant._tcp` (`crates/home-companion/src/ha/discover.rs`) while a sliding
  line runs, then one row per instance (its name 28, its address 24 in `text-2`; one that answers https only is dimmed, cannot be picked, and a line under the rows says
  why), or why nothing was found (not on
  the same network or zeroconf off; avahi-utils missing; the address by hand: the installer's `--ha-url` or the
  configuration). Band: the language · gold **Search again** · **Later**. A tap on a row saves it (`ha_url` in
  `settings.toml`; the configuration's address wins when set) and the body starts again (exit 5 for systemd's
  `Restart=`, or it executes itself) to wire Home Assistant; the QR page follows. Without an address, the Home
  Assistant tile and the HA button land here too. The name is the character's, never asked.
- **Restarting** (`ui/restart.rs`, `RestartNotice`, `--state ha-restart`): before every restart that comes from a
  choice on the screen, the same pop-up over everything, Home Assistant's view included: a turning icon, "Restarting
  in a moment", why ("Now called "Alfred Kitchen". Restarting to take the new name…", the Home Assistant picked, the
  version installed), five seconds counted down (64 Tnum, gold, with the pop-up's line), and that the screen goes dark
  and comes back to go on from here. Nothing to touch. The first two restarts are the body's own (at 0); an update's is
  the installer's, which writes `left=5` in its status and waits that long. Back from the room's, the start-up says
  "Restarted: going on from where we were…" and gives way to the Home Assistant page at once.
  Back from an update's, the Updates page opens by itself with the steps still under way; on a device held to its room it
  is `updating` (`--state updating`): the same steps with no button, so no PIN, and at the end it
  goes home by itself with how it went over it. Without an install going on (as below) it is not there.
  While the new version is put in and checked to stay up (`installing`, `waiting`), neither page has its arrow, nor do
  the control center's camera and Home Assistant tiles, the browser's Home or a mirrored phone's lead away from it; the
  voice, timers, the intercom and what comes over the page do as ever. Downloading and checking keep the arrow. It is
  back as soon as the install is over, or when the service has said nothing for ten minutes (two while
  `waiting`, which it writes every two seconds).
- **Start-up**: the loading animation on the stage, the character's name, "Starting…", a gold segment sliding on a
  hairline; no clock (the time may not be set yet).
- **Night** (Settings → Screen, 23-07 by default): only the clock, `night` grey, where it is by day, and one line under
  it (the next alarm within 12 hours, or a running timer); no cards, no actions, no gold. The character uses its
  `sleeping` pose, or its idle pose dimmed on the background when it has none, and stays still: with the night
  animations ([characters/README.md](../characters/README.md)) it falls asleep (`fall_asleep`), then breathes once a
  minute (`sleeping`, nothing redraws in between), and a touch or the morning plays `wake_from_sleep` before the
  home. A touch shows the normal home for the awake time; the backlight never goes above the night levels.
- **Light before the alarm** (off by default): the night's layout, by day too, and a landscape behind everything,
  the stage included (`AppState.dawn`, painted by `ui/dawn.rs`): from the night's ground, without a jump, stars, a red
  sky over three hills, the sun rising in the middle of the desk column, a blue morning at the alarm. The character
  sleeps on, cut out, from the night's 60 % to full light, a warm edge on the side of the sun. The clock and its line go
  from `night` to `text`: light ink at any hour, so the sky stays deep behind the words, the clouds under them, and
  a test keeps the contrast (3:1 the large words, 4.5:1 the buttons' labels). One step every five seconds; between two of them only the
  character's box is drawn. A character without a cut-out keeps its own ground, and the landscape begins beside it.
- **Screen off**: Vol+ with Vol− (outside Home Assistant's view) puts the backlight to 0 until a touch, a key, the
  wake word or a finished timer; a key press that only wakes the screen is not a volume step.
- **Volume**: a 360 x 56 HUD **top right**, next to the keys (on the ThinkSmart View, mounted at 270 degrees, they are
  on the top edge near the right corner): speaker glyph by level, gold fill, "40%"; 2 s after the last press. It never
  covers the action band or the stage.
- **Control centre**: pulled down from the top edge of the desk (never over the stage). One tile per thing that can be
  on or off, each with one short status line (`crates/home-companion/src/ui/control.rs`): Wi-Fi (it only tells:
  switching it off here would cut Home Assistant), Bluetooth (greyed while the device has no adapter), AirPlay
  ("Music only" while it waits, where there is no screen mirroring), Microphone (off: no wake word, Talk still works), Night, Home Assistant; under them the volume and brightness bars
  (brightness "Auto" while it follows the light sensor).
- **The microphone off**: "Microphone off" over the clock (its icon on the compact home), and on every page with the
  character its lamp (`[lamp]` in character.toml), always at the same place over the figure: `CharacterLamp` in
  `design/lamp.slint`. On the home the character pulls the cord and the lamp changes at the pull; elsewhere it
  changes by itself (`Sequencer::set_lamp`, `ui/anim.rs`). Either way its light comes in 6 frames and goes in 5, the
  glow later and sooner; out, nothing of it is drawn. `ui/lamp.rs` puts its layers together (lamp, glow, cord) into one
  small picture, only when the light or the hand on the cord changes.
- **Memories** (home-companion-brain; its tile in More, shown only when the brain answers: the only way in, since the
  page is used, not set): the status line (memories, model, last nightly tidy-up), TO CONFIRM (what Alfred heard once,
  such as a name: Right makes it known, Wrong drops it for good), WHAT I KNOW (what reaches the assistant in every
  conversation, newest first, with their date; the ones over the budget dimmed, found only when asked). Each fact: the
  cross asks "Delete?" in the row itself, a second tap deletes.
  Action band: Talk, **Forget all** (a dialog: everything the brain knows goes, reminders stay).
  With Settings → Language and voice → Memory off: "Memory is off" and what that means in place of the lists (the
  tile says it too); Forget all stays.
- **Agenda** (`page == "agenda"`; `ui/agenda.rs` the model, `ui/screen/agenda_ui.rs`, `pages/agenda.slint`): the appointments of
  today and the six days after, a title for each day, one of several days on each of them, 40 at most (then a line says that there
  are more), "Busy" for one without a title, read by the brain in Home Assistant's calendars. With calendars
  it takes Scheduled's tile in More ("2 today · 1 scheduled") and the first of the chips (Agenda · Scheduled · Notes); without,
  both stay as they were. With "Only its own room" it is behind the PIN, and the tile stays Scheduled's. Never on the remote screen.
  A cloud line says since when Home Assistant does not answer, or the brain, which reads the calendars; "nothing" is said only of
  calendars that were read. At the end: the notice before an appointment (off at first) and the way to "Lists and calendars". The
  home's card of the next appointment opens it, and a voice (`UiCommand::Page`); writing one is the brain's (`calendar_add`), after a yes (its question waits 45 s).
  What a yes cannot put back (an appointment, a cancellation, a command that took the PIN) has no Cancel once it is being carried out.
- **Scheduled** (`page == "reminders"`; `ui/later.rs` the model, `ui/screen/later_ui.rs`, `design/later.slint`): what is still
  to come, in one column that scrolls. HOUSE COMMANDS first, the ones for later of the whole house as the brain reads
  them in Home Assistant: a row of 96 px or more (the house in gold, `danger` when something is wrong; the name 24 on
  three lines at most; when, how often and the room it was asked in, 20 `text-3`; what went wrong, 20 in `danger`) with
  a 176 px pill. **Cancel** turns gold and asks "Cancel it?" for 5 s, a second touch does it, a `Spinner` takes its
  place until Home Assistant answers; a cancellation that fails says why in the row. No pill on one changed by hand in
  Home Assistant. When there is no list, one row in its place says it is being read, or why it cannot be: Home
  Assistant does not answer (with Retry), the user is not an administrator, the brain is off. The list is read when the
  page opens, after any change and when the next command was due: the rows of the last one stay meanwhile, and give way
  to the reason if it cannot be read. Then REMINDERS, this device's (the cross asks "Delete?"), and the calendar's
  events. Held to its room the page is free, and a row that reaches outside the room goes straight to the PIN pad,
  which names it: the pad is the second touch, and opens nothing else.
- **A command for later, on the home**: just made, the done card and its pop-up with a calendar in place of the check,
  what and when, and **Cancel** in place of Undo. One that did not run, or could not be made (or cancelled) after a yes, is a card with
  an OK (a touch opens Scheduled); only the second makes a sound and is said aloud, because the yes had promised it.
- **Reminders due**: the home's message card (bell, gold, OK); OK = done (no voice after it); at night only the card
  (no wake-up of the screen). Late ones say so; missed ones are one card.
- **Shopping** (`[lists] shopping`, any to-do list of Home Assistant): a home card (cart, "Shopping list · 4 items", the
  first items; tap = the page), a tile in More and a page of open items (a circle and the text; a tap ticks it in
  Home Assistant and it goes).
- **A recipe** (`page == "recipe"`, `pages/recipe.slint`, `ui/recipe.rs`, `ui/screen/recipe_ui.rs`; `--state recipe-…`):
  read from the stove, so one thing at a time and as large as it fits. **Ingredients**: the servings, "Written by the AI:
  check amounts and cooking times" (`warn`, above the list: it never scrolls away), a 68 px row each with the amount in
  gold; a tap puts it on the first shopping list (named, when there are more), and then the row says "on the list" and is
  not a button any more (without lists none is). **Step**: "Step 3 of 8" with the AI's line, short, on its right, and a
  thin bar; the text at the largest of 80, 64, 48, 40 and 34 that fits whole (at 34 a longer one scrolls, and a round
  arrow over its end says so: a tap shows the rest); under it three keys, 80 px tall and 88 on a small panel:
  Ingredients, the step's timer (gold, a clock and the time left while it runs; then a tap opens the timers) and Close;
  in the band Back, **Next** (the gold one), Repeat, which is Stop while the character reads. He reads every step from
  his place and the page stays (`AppState.reading`), once it has been still for 0.6 s; a timer or an alarm cuts him short,
  another page too. A conversation takes the desk as anywhere and gives back the same step. The page does not go home by
  itself and stays bright, at night too, for two hours after the last touch or step. **Finished**: a page as the others,
  and ten minutes later the recipe goes. The header's back only leaves the page: the recipe is on the home as a card,
  also after a restart, for twelve hours; its spoken words ("next step") are its own for two hours after the last use, or
  while the page is shown. Close has an Undo.

## 7. The board

Tiles of Home Assistant's entities (`crates/home-companion/src/ui/board.rs`, the model; `ui/board/draw.rs`, what
`BoardTile` draws; `ui/screen/board_ui.rs`, the screen's side), saved in `<state_dir>/board.json` and chosen from the
browser panel. Named "Board" ("Plancia" in Italian).

- **The page** (`page == "board"`) is **full screen**, as Home Assistant's view: the character's stage is not drawn
  under it (the home steps back as under that view, §8). The header: Alfred's face in a 56 px circle at x 24, y 20
  (the idle pose's crop around the mouth, `face`; a tap goes home), the page's name (34 Light, `text`) at x 100, the
  Wi-Fi and the time (28 Tnum, `text-2`) right-aligned at x 1255. A grid of **6 x 4 cells of 195 x 157 px, 12
  apart, at x 25, y 96** (1230 x 664, to y 760); the pages' dots at y 776 (6 px, 16 apart). Up to six pages of 24
  tiles; a page without tiles is not shown; pages laid out for the earlier 4 x 4 grid stay as they are. With nothing
  on the board yet: one row of dashed places with a plus (`#24262d`, the plus `#33353d`); under
  it (26 in `text-2`, 980 wide) what the board is, why it is put together from a phone or a computer, and the steps:
  turn on Access from the browser, scan the code or type the address, "Board" → "Page" on the page. With the access on
  already the steps start from its address. The gold button opens Access from the browser (the QR code stays there: it
  lets a device in, and the board can be seen from the remote screen).
- **A conversation over it** ("Okay Alfred" with the board open): the face gets a 3 px ring in the state's colour
  (`state-color`), and the words come in the bar of Home Assistant's view (§8), here at x 96, y 8 beside the face
  and over the page's name, without a face of its own. An answer too long for the bar (over 70 characters,
  `answer-long`) takes Alfred's layout while he says it, and the board comes back afterwards; a ringing timer, a due
  reminder and the start-up do the same. The questions (house, tiles) and the done pop-up come over it, centred on
  the screen.
- **Following the finger**: from the home's right edge (a 40 px strip at x ≥ 1240, from y 48 so the control
  centre's pull keeps the top) the page comes in under the finger as it drags, the home stepping back under it;
  let go past a quarter of the screen (320 px) or with a flick (80 px in 250 ms) it goes on to its place, else it
  springs back (400 ms, Home Assistant's view's curve). Every touch there is logged as `edge_swipe` with its outcome.
  On the page, a drag across (12 px of slop, from a tile, a gap or the header) moves the pages with the finger, the
  neighbour coming in a screen's width beside it; let go by the same rule it slides on (260 ms) and the next page is
  drawn in place, else back; past the last page it gives a quarter of the drag. To the right on the first page the
  whole page goes out with the finger towards the home, by the same rule. Only x offsets move (the layer and the
  pages' row, whole pixels): no relayout of the tiles, nothing animated at rest. A drag never taps a tile; a drag
  along a level's bar sets the level. A thin handle (4 x 48 px, `#3a3832`, at x 1262, y 376) shows on the home only
  while a page has tiles. Back: the face, the home button or a swipe to the right on the first page; never by itself (like Home Assistant's view, it stays open). The home button is the view's: same look, same place (one saved place for both), shown 4 s after each touch, dragged to any edge.
- **A tile** is 1 x 1, 2 x 1, 2 x 2 or 4 x 1 cells (a level 2 x 1 or 4 x 1): `surface`, a 1 px `line` border,
  radius 24, padding 18 x 20 (14 x 18 in the widget's smaller cells). **Button**: the icon (40 px; 36 in the widget)
  at the top left, the name (24 Medium; 22) and the state (20; 18, "On · 60%" for a dimmed light, "Scene" for a
  scene) at the bottom; 2 x 2 centred with a 96 px icon. **Sensor**: 1 x 1 the icon 28 in `text-2`, the value 40
  Tnum, the name 20 `text-3`; wider a header (icon 28, the name 22 `text-2`), the value 48 Tnum at the bottom left and
  the day's curve (150 x 44 at 2 x 1, 440 x 44 at 4 x 1, stroke 2 px `text-2`); 2 x 2 the value 96 Light, the curve as
  wide as the tile, 84 tall, in `accent`, and "min 8.1° · max 14.9°" under it. **Level**: the name and its state on
  the top line, a 72 px bar (56 in the widget) on `surface-2` filled in `accent-deep`, the icon 32 in gold at its
  left end, the value 24 Tnum at its right end; a drag sets it, a tap on its icon's end switches it.
- **States**: off (`surface`, the icon `text-2`); **on** (`accent-deep`, a border of `accent` at 35 %, the icon and
  the state in gold; a level shows it with its bar); **waiting** after a tap until Home Assistant's new state (at
  most 4 s: the icon dims to 55 % once, in 180 ms, and stays so); **unavailable** (the icon `#4a4740`, the name
  `text-3`, no touch; an "unknown" state is so only for a sensor: a scene or a button never used yet, a cover or a
  switch that tells no state are off, without a state in words, and work); **failed** (a `danger` border and "Didn't work" for 3 s, with the error sound); **stale**
  while the hub has lost Home Assistant (`HubMsg::Link`): the last state known, the whole tile at 45 %, a button's
  or a level's state "Not answering", no touch. Nothing moves
  at rest; a tile is redrawn only when its data changes, and only while it is seen (the page on screen, or the
  custom widget on the home, the screen on): what changed meanwhile is drawn when it comes back.
- **Icons** are MDI glyphs drawn from their path data (`Path`, 24 x 24 view box), the defaults by domain and device
  class built into the binary, any other read from the bundle's `icons/mdi.json` beside `locales/` (only the ones in
  use stay in memory).
- **A level** is sent when the finger lifts and at most every 300 ms while it drags. Let go, the bar stays where the
  finger left it (the tile waiting) until the entity's level is there or the 4 s are over, then shows the state; a
  touch taken away ends the drag where it was sent last.
- **The controls** (`TileDialog`, dialog `"tile"`; preview): a tile held for 500 ms without moving (12 px; 8 along a
  level's bar) opens them, and that press taps and sets nothing when it lifts. Only a tile that has some waits for the
  hold (`BoardTileData.holds`); on the others it is the tap it is. `ui/board/controls.rs` says which (`offers`: by the
  domain and what the entity says it can do), where (`controls`) and what each calls (`control_call`). A `Dialog`
  without a veil, 864 px wide, centred as the questions: the tile's icon, name and state (gold), then rows of 88 px, 16
  apart (a light or a fan that only goes on and off has none: its tap does it): **bars** (`surface-2` filled in `accent-deep`, the icon, the name, the value Tnum at the right end), **keys**
  (ringed, an icon, a word where the icon is not enough), eight **colours** (64 px in cells of 96, the light's own
  ringed), a thermostat's target (64 Light, its name under it, between − and +, 120 px), and on/off as the dialog's gold
  button. A thermostat (`climate`, a button's domain) says its reading and mode on the tile ("20.5° · Heat"); a tap opens
  the controls. What was just sent shows as done until Home Assistant tells (4 s at
  most), so two touches of + are two steps. They close with the ✕, a tap outside, 20 s without an act, another page, a
  conversation, a bell, and while Home Assistant is away. A cover's and a valve's ask first as their tile
  does (the question takes their place, then they come back), a bar once, for where the finger lifted; **Stop asks
  nothing while the cover moves**, and asks on a still one, which some motors would move). A touch that begins in their
  first 400 ms does nothing. A cover's position goes only when the finger lifts. Under another dialog or a question they do
  not open. The remote screen sees and touches them, but not those of a tile that asks first, which a hold from there
  does not open.
- **The question**: a cover, a valve (or a tile with "Ask first") asks before its call, in the house question's
  window (§5): the tile's icon in gold instead of the question mark, "Close Shutter?" (the verb from what the call
  does to the state it finds: open/close, turn on/off, play/pause, run, "Set … to 40%?" for a level), the page's
  name under it, No · **Yes**, the 30 s line; 30 s without an answer is a No. The screen has **one** question: the
  brain's if it has one, else the tile's. A tap that would ask while the brain's question is open is refused (the
  error sound, nothing sent); a brain's question that comes while a tile's is open closes the tile's as a No.
  Neither is ever sent to nor answered by the remote screen. Locks, alarms, garage doors and gates are never on the
  board.
- **The custom widgets** (`widgets::Kind::Custom`): each of the board's widget canvases (`w1`…`w4`) is a page of
  the widget's turn of its own ("custom", "custom-2"…), with its place, its switch and its name (the canvas's) in
  Settings → Widgets and the browser's Home; added and removed with its canvas in the browser's Board; one without
  tiles has nothing to show. **4 x 2 cells of
  193 x 130** drawn in the slot itself (no panel around them; 272 px, the dots in the last 16). With one free slot:
  row 0 only, in one 88 px line, each tile its icon (32), name (20 Medium) and value or state (18). Its tiles take
  taps and drags as on the page; a swipe across still turns the widget.

- **The editor** is the browser panel's Board section (`crates/panel/web/panel.js`, ops in
  `panel/board_ops.rs`): the canvases on top, the grid at the device's proportions with the tiles the body draws
  (`board.get`: the same model as `BoardTile`; a page under its header, 6 columns as on the device) and the
  inspector beside it. On a desk it is one screen with no scrolling: the grid as large as the window lets it be (its
  width from the height left too, at the device's proportions), the inspector holding the chosen tile's form, the
  search when adding, or, with no tile chosen, the canvas itself (name, order, removing it); only the inspector
  scrolls, when its content is long (the icons, Advanced). On a phone the inspector goes under the grid. Drag and
  resize snap to the sizes a tile may have (gridstack.js, `crates/panel/web/vendor/`); without a pointer, the size
  buttons and Move. Every change saves the whole canvas; the body keeps what `board::validate` allows.
- **Advanced** (closed by default under a button's form): a service and its data (JSON) typed by hand instead of the
  kind's action. `board::advanced_problem` allows only a service of the tile's own domain (for `script`, turning the
  tile's own script on, off or over) or `homeassistant.turn_on`/`turn_off`/`toggle`/`update_entity`; the data may not
  name another entity (`entity_id`, `area_id`, `device_id`, `entities`…). The call always targets the tile's entity,
  and its gate is looked at again when it is sent (`hub.rs`). A tile that breaks these is left out, with its reason.
  The gates read scenes and automations by name as they read switches: a door, gate or lock word in the name keeps
  the tile off the board (on the safe side).

## 8. Home Assistant's view

- At rest nothing is on top of the page. A tap anywhere (it still reaches the page) and the first 4 s after opening
  show the **home indicator** (160 x 6 ivory pill with a dark rim) and the **home button** (96 px, as big as Talk:
  `accent-deep` fill, gold ring, a white `home` glyph); they fade in in 150 ms and out in 300 ms, 4 s after the last
  touch (`[web] home_button_seconds`, 0 = always shown). The button takes a tap only after it has been shown for
  250 ms (a second quick tap on the page stays the page's).
- The button can be **dragged to any edge** (a touch that moves more than 12 px; it snaps 16 px in, 24 px above the
  bottom so it never covers the swipe strip); the place is kept in `<state_dir>/settings.toml`. The **indicator and
  the swipe follow it to its edge** (bottom by default; vertical on the left and right). Swiping in from that edge
  (a touch that starts in the 20 px strip) moves the page with the finger; armed, a gold chip with the character's
  face says "Release to go back to {name}".
- **Vol+ and Vol−** together go home at once, even with a hung page.
- **Heavy view**: a dialog in the middle (hourglass, "This view is heavy", "It takes about 10 seconds to open and uses
  a lot of memory.", Cancel · **Open** gold: the user just asked for it); asked once per view, then a 2 s note
  "Heavy view: it takes a while".
- **The page's `<select>`**: a 640 px sheet, group headers 20 Medium tracked, options 28 in 80 px rows, the chosen one
  on `surface-2` with a gold check, disabled ones in `text-3`, "Cancel"; a tap outside cancels.
- **"Okay Alfred" with the view open**: a bar over the top of the page (720 px, the character's face, the phrase or
  the answer in two lines at most, a small wave in the state colour, Stop). A longer answer, or a ringing timer,
  switches to the character's layout and the view comes back when it is over. While listening and thinking the
  page's frames are imported at most every 100 ms (the CPU is for the speech).
- **The view cannot open** (no helper, Home Assistant down): not a full-screen error but the character's layout with
  his error pose: "Home Assistant's view is not available", what happens next, band Close · **Retry**. The first
  load without a frame: the same layout with "Loading Home Assistant…" and the sliding line.

## 9. Navigation

```
                 ┌───────────── More ─────────────┐
 Home ──tap───▶  │ Timers  Scheduled  Radio  …     │ ──tap──▶ page ──back / 60 s alone (a recipe: 2 h)──▶ home
  │  │           │ Conversations  Settings         │   (Settings ──▶ its eight pages ──▶ theirs)
  │  ├─card──▶ the page of that card                └──────────────────────────────┘
  │  └─the widget ──tap──▶ its page (the radio's: Radio ──All stations──▶ Stations)
  ├─pull from the top──▶ control centre
  ├─swipe in from the right edge──▶ the board ──back / swipe right──▶ home (never alone)
  ├─HA──▶ Home Assistant's view ──swipe in / home button / Vol+ Vol−──▶ Home
  │      (not linked yet: the HA button opens Link Home Assistant, the QR code)
  └─Talk or «Okay Alfred» (anywhere) ──▶ conversation ──▶ back where it started
 Timer or alarm finished ──▶ takes over everything ──Stop / tap──▶ back
 A phone mirrors its screen ──▶ Screen mirroring ──home──▶ Home (card ──tap──▶ back to it)
                                       └──the session ends──▶ the page it opened over
```

With the device held to its room, a way to a page behind the PIN (Settings and all under it, Conversations, Memories,
Widgets, Home Assistant and its view) goes through the pad and comes back here with Cancel.

## 10. Motion and cost

Allowed: the wave (25-30 fps, 72 small rectangles), the toggle's knob (120 ms), Stop's ring colour (160 ms), the
HUD, the home button's fades (150 / 300 ms), the swipe (translate only), Home Assistant's view coming in and going
out (translate, 400 ms, a strongly decelerating curve, along the swipe of the home button's edge: it comes in the way
the swipe pushes it out, backwards; the character's own screen steps back under it, scaled to 94 % under a 35 % dark
veil, and is not drawn while the view covers it; after a swipe it goes on from where the finger left it), the
mirrored screen coming in and going out (the same 400 ms curve, up from the bottom edge, the home stepping back under
it, the video growing its last tenth), the "Okay Alfred" bar over it (down from the top, 180 ms), the timer ring
(1 Hz), the ringing ring (alpha, 1.6 s), the start-up line, the widget's new page fading in (180 ms, once a
turn: about ten frames every 20 s; nothing moves between two turns), the board's page coming in (translate,
180 ms), a tile's icon dimming once after a tap (180 ms) and the sign of something under way (`Spinner`: the two sync
arrows, a turn in 1.4 s, its angle from the clock so that a row made anew goes on from where it was; every frame with
the GPU, every 33 ms with the software renderer, where a step is about a pixel and draws only the sign's box, 17 x 18
pixels in a row of the Echo Show 5). Not allowed: blur, shadows, full-screen alpha animations
(a static scrim behind a dialog is fine; the sunrise before an alarm is one opaque picture, a new one every five seconds), animated font sizes, anything moving on the idle home but the character
(and the widget's fade, once a turn).
The night pose is dimmed once in Rust (no opacity layer).

Build: the screen is compiled once for both renderers with fonts and icons embedded as files; the software renderer
(fallback, simulator, screenshots) rasterizes glyphs at run time from the embedded fonts, so there are no
pre-rendered glyph tables (with this type scale they would make the generated code and the release build huge; the
stripped binary on the device is about 17 MB).
