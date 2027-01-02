<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- SPDX-FileCopyrightText: 2026 Andrea Mattera -->

# home-companion: design

home-companion turns a small Linux device with a microphone, a speaker and a screen into a voice companion
with a face. The first device is the Lenovo ThinkSmart View running
[thinksmart-view-debian](https://github.com/m0s4ik/thinksmart-view-debian); the first character is Alfred.
The screen itself is specified in [ui.md](ui.md).

## 1. Principles

1. **Light first.** One main process, no stutter. The screen never freezes while audio runs and the other way round.
   It should leave most of the device's 2 GB free.
2. **Body, brain, character.** The device is the *body*. Understanding and answering is Home Assistant's: its voice
   pipeline and the AI the user set up there. The *character* (look, phrases, sounds, personality) is a package
   that can be swapped.
3. **Reflexes stay local.** Wake word, end of speech, "stop", a few fixed commands, **timers and alarms** work without
   the network and answer at once.
4. **Secrets stay out of the repository.** The device holds the Home Assistant tokens, readable only by the body's
   user; they never go into the repository, logs or command lines.
5. **Develop on a laptop.** The same program runs in a window on a laptop (the simulator, section 7). A real device
   is needed for audio and the final check.
6. **Never leave a black screen.** If the GPU path cannot start, the software renderer takes over.

Non-goals: a skill system, a general app platform, a general-purpose browser (the body only embeds a web view for
Home Assistant, section 7), running a language model on the device.

## 2. Overview

```
                 ┌──────────────────────────── body (on the device) ──────────────────────────────────────┐
 microphone ──▶  │ audio in (16 kHz) ─▶ (AGC) ─▶ wake word + stop words ─▶ end of speech ─▶ utterance       │
                 │                                                    │               └▶ reflexes (Vosk)   │
                 │                                                    ▼                     │ match: act   │
                 │                                              state machine ◀── no match: to Home ───────┼──▶ Home Assistant
 speaker   ◀──   │ audio out: single owner of the pcm, resamples and mixes cues, bell, answers, AirPlay    │   (Wyoming)
 screen    ◀──   │ UI (Slint: GPU or software renderer) ◀── character (poses, animations, phrases)         │
 touch, keys ──▶ │ input, accelerometer, light sensor                                                      │
                 │ timers and alarms (the only place that rings)                                           │
                 │ Home Assistant link: Wyoming satellite, WebSocket (weather, lists, setup), web view      │
                 └─────────────────────────────────────────────────────────────────────────────────────────┘
                   platform layer: ALSA + fbdev/KMS + evdev + sysfs + iio on the device; a window and cpal on a laptop

 home-companion-brain (its own process and user on the device): tools for Home Assistant's agent over MCP
```

### Audio

The device's sound card has hard limits (see thinksmart-view-debian's docs): one player at a time (no software
mixing in the system), **S16_LE/S24_LE only**, and an amplifier that goes to standby after a stream, after which
the next sound would lose about half a second. So (`crates/audio`, its README has the details and the numbers):

- **One owner of the speaker**: the audio crate opens the pcm once and mixes everything itself (cues, timer bell,
  answers, announcements, AirPlay). No `aplay` processes.
- **The pcm stays open**, writing silence when idle (about 0.5 % of a core), so no sound is ever cut.
- **Resampling**: microphone 16 kHz, answers and sounds at their own rate; everything is resampled to one output
  rate (crate `rubato`) before mixing.
- **Microphone processing**: optional WebRTC AGC2 (automatic gain), off by default. Echo cancellation and noise
  suppression cost too much CPU on the device and are not used.
- **Volume**: a percentage put on the card's amplifier control (on the ThinkSmart View 'Speaker Amp Master', 2 dB
  per 5 % step, 100 % = 0 dB, the ceiling), or on the software gain of the mix where there is no such control
  (`crates/home-companion/src/volume.rs`). Kept in `<state_dir>/settings.toml`.
- **Microphone switch**: in the control centre; off, the wake word is not listened for and nothing opens the microphone
  by itself, not even a question of the brain's (Talk on the screen still works). Switched off, or with Stop, while a
  detection is being checked (section 5), that detection is dropped.

## 3. Home Assistant does the thinking

The body is a **Wyoming satellite** (section 8). After the wake word the utterance goes to Home Assistant's own voice
pipeline: the user's speech-to-text, conversation agent and voice. Reflex transcripts are never sent: a closed
grammar forces its output and is not a real transcript.

**The body is agnostic of the AI.** The conversation agent is an agent of whatever AI integration the user
installed in Home Assistant; there is no API key on the device. Only what a normal Home Assistant installation has
is used: Wyoming, its built-in MCP client, the WebSocket and REST APIs with the token from the QR link, and
`ai_task`. No add-ons, no MQTT, no custom integration.

**Setup after the QR link** (`crates/home-companion/src/ha/setup.rs`): with the user's consent and each step shown on
the screen, the body adds the Wyoming integration for itself, the MCP integration for the brain's tools, the
"Alfred" agent under the AI integration it finds, the "Alfred" pipeline (speech-to-text and voice copied from the
preferred pipeline, local intents off so the gates cannot be bypassed) on its satellite, and the end-of-speech
sensitivity. Nothing that exists is changed; unlinking removes what it added. Settings → Home Assistant shows one
row per check and repairs what drifted. An MCP entry does not tell its address: one left by an earlier installation
under another name is recognised because, reloaded, it reads this device's tools (`setup/address.rs`), and, where Home
Assistant tells (its diagnostics, 2026.11 and later), because its server has this device's name; when none is, the row
names the ones it may be and asks the user to remove the old one.

**Another assistant may answer** (`setup/other.rs`; `[assistant] pipeline` in `settings.toml`, empty = the body's own):
the user chooses one of Home Assistant's pipelines and the setup puts the satellite's select on it, once. The body's
agent and pipeline are neither made nor touched meanwhile, and the other one is the user's: only "Repair" on the
agent's row writes there, adding the body's tools to those it has (when it is an AI integration's subentry; any other
cannot have them, and the row says so without asking for anything). Home Assistant fails every conversation of an
agent that names tools it does not have, on any device: so the state keeps which agents were given them
(`tools_given`, never one that had them already), and they are taken off when the choice changes and before "Unlink"
removes the MCP entry, or changed when that entry is made again. While another MCP server of the agent's is not loaded
nothing can be written without losing its tools: it is tried again, and "Unlink" then leaves the MCP entry where it
is and says so. The brain's own plain commands (`direct.rs`) stop too (`own_agent` of `ha.token`). Two pipelines of one name are not offered, since the select tells them by name.
Deleted in Home Assistant it is a red row, and nothing is put in its place. The brain's gates cover only what goes
through the brain's tools: an agent that also has Home Assistant's own controls whatever is exposed to it, which the
page says, and "Only its own room" does not go with it (its repair chooses the body's own again).

**"Only its own room" needs the brain in the way** (`crates/home-companion/src/ha/setup/seal.rs`): the commands on other
rooms are stopped in the brain, and an agent with Home Assistant's own tools, another pipeline on the satellite or Home
Assistant's local commands would go round it. So the setup's check also says whether the voice reaches the house *only*
through the brain (the agent has the body's tools and no others, its pipeline and its satellite are on it). With the
mode on and that not so, or not known, the body sends no speech to Home Assistant: it says that it takes a grown-up,
the reflexes stay, and Settings → Home Assistant shows the reason in red. The same while the brain itself has not said
that it holds the device to its room ([Only its own room](#only-its-own-room)). There a repair puts all of it back, the user's
own choices included. A change made in Home Assistant is seen at the next check: at start, once a day, when Home
Assistant connects again, when the page is opened.

### home-companion-brain

A small Rust process on the device (`crates/brain`, its own user and systemd unit) that lends Home Assistant's agent
**Alfred's tools over MCP** (HTTP, `http://<device>:10701/mcp`): memory, reminders, timers and alarms on the device,
the shopping list, and the house **with safety gates** (locks, alarms, door, gate and garage covers never by voice;
other covers and valves only after a spoken yes the satellite heard).

- **Which devices** (`crates/brain/src/aim.rs`): models sometimes make up a room nobody said. The model understands the
  sentence, the brain only checks facts. With the target the model quotes the user's own words for it (`place_words`),
  and they must be in the sentence Home Assistant transcribed, or, in a follow-up ("and in the kitchen?", "yes, that
  one"), in the last two minutes of talk. No words, or words that name nothing (the verb, a courtesy, a time, "the
  light", "here"): this device's room, and a call for any other place is refused, unless it is for the only fan, heating
  or TV of the house. Words that were said: the call is done **as it is**, unless they are the very name of another room
  or device; a name that devices of several rooms share, their room's own name left out ("Kitchen chandelier"), is this
  room's, or it is asked. Words that were said and no target with them (models forget `entity_id`): only when they are,
  but for articles and prepositions, exactly the whole name of one device of the kind, or of a room, that is the target.
  The rest of the sentence may only be the command: its verb, courtesies, an hour, a value. Any word the brain does not
  know there ("the big desk lamp", "apart from", "next to"), a number by itself ("desk lamp two") or "all" may mean
  another device, or all but this one. All the rest is refused with the names they
  may be, also a name cut short ("the blind" of "close the test blind"): the model calls again by itself, so a refusal
  costs little and the wrong lamp a lot.
  The brain never swaps one target for another: it does what it was given, or refuses with what
  to do instead. The whole house needs words that say all of it ("all the lights"), or something left out in the
  sentence, which is a parameter (`except`), and no room, nor "here", in the same command. A repeat has its own words
  (`repeat_words`), which must say how often (the Italian "alle otto di sera" is an hour, "alle Tage" is every day),
  and `daily` is refused when they were "every weekday", "on Mondays" or "every morning from Monday to Friday".
  Without `place_words` (older instructions) the name of the room or of the device must be in the sentence. Without a
  sentence (Home Assistant's text chat) the model is taken at its word. There the whole name of one device in
  `place_words` stands for its `entity_id`, and nothing else is guessed. All of it comes **before** the gates, which
  judge the devices chosen.
- **"Turn on the light" does not wait for the model** (`agent/direct.rs`), which takes two to three seconds to call
  `home_control`. The brain has the transcript as soon as the body: a sentence that is only "turn on" or "turn off"
  and a light, a switch or a fan (Italian and English, `aim/plain.rs`) is carried out at once, by the same rules as a
  call with nothing but the user's words, and only what may be done without a yes or the PIN. Any doubt is left to the
  model: another word, a question, a sentence cut short or that goes on from another, two things with that name, a
  remembered fact that speaks of it. The model still answers the turn; its own call for the same devices waits, finds
  them done and does nothing twice. With all of it done the body is told so (`sentence_done`) and goes home at
  once: the model's answer is not waited for, shown nor spoken, whatever it says. It needs an agent that has read the brain's tools
  or called one (Home Assistant reads them only when its MCP entry starts). The brain reads the house while the user is
  still talking (`listening`): that takes over a second on the device, and the command does not wait for it.
- **The room lock** keeps a device to its room (a child's): the brain does at once, or after the usual yes, only what
  is wholly in that Home Assistant area (a group with all its members); anything else, what is in no area, and every
  scene, script and button (their effect may be anywhere) becomes a question that only the **PIN** answers. The body
  owns the lock and the PIN, typed on its screen and checked there; the brain is told the area (`room_lock.set`) and
  "the PIN was right" (`confirm.answer`, `via` `pin`), never the PIN. A yes by voice or a touch is ignored, a no closes
  the question. One rule decides (`Brain::needs_pin`), when a command is asked for, again right before it runs and at
  its Undo. The area is kept in the brain's database, so a brain that restarts is limited before the body connects;
  what cannot be told (no area, the registry not read) needs the PIN. Never stays never, also with it.
- **Commands for later** ("at eight set the blind to 20%", also daily, weekly, on weekdays or at the weekend) are
  **automations of Home Assistant**, made by the brain (`home_later`; `crates/brain/src/later.rs` what they look like,
  `agent/planned.rs` making and reading them). Home Assistant runs them because it is on when a device is not, knows
  its own clock and leaves a trace, and because the list is then one for all the devices in the house.
  - *Everything is decided when it is asked*, by the gates above with the real entity and service: what is never moved
    by voice is refused, a cover asks for its yes and what is outside a locked room for its PIN **before** the
    automation is made, in a question that says the day and the time. Nothing is asked at that time. A permission
    given holds if the room lock comes later. Only absolute results (no toggle, no "30% more"), and only what
    `home_control` could do now.
  - *What is made*: one automation for each kind of command, `home_companion_later_<ms>_<random>` (an id is never
    used twice: Home Assistant remembers the state of a deleted one), named "Alfred: Kitchen blind to 20%", with a
    `time` trigger, a condition on the date and its offset from UTC (or the days of the week) and the action; a single
    one then turns itself off. It is an ordinary automation: the user sees it, changes it, deletes it. One changed into
    something the brain would not have made is listed by name and never touched. Home Assistant does not expose new
    automations to its voice assistant, and the brain never does.
  - *What it takes*: the device's Home Assistant user must be an **administrator** (only they may make automations,
    `POST`/`DELETE /api/config/automation/config/<id>`), `configuration.yaml` must load `automations.yaml` as a normal
    installation does, and the two clocks must be in the same time zone. Each is checked when a command is asked for and
    said in words. The first over the WebSocket, since Home Assistant counts every REST request refused as a failed
    login; the second by looking, after the "ok", for an automation that is on (none: it is deleted again, and looked
    for every minute until it is gone); the third with a template, for a repeating command also half a year on. The
    price: Home Assistant writes the **whole** `automations.yaml` again each time one is made or deleted, by itself
    too once it has run, so that comments and a layout of the user's own in that file are lost (as when an automation
    is saved from its pages).
  - *Times*: "eight" is eight on the wall. Already past today, it is tomorrow (just past: asked again); a day in the
    past, one a year away and an hour that the change of the clocks skips are refused. A repeating one does not run on
    the day its hour is skipped. At most 20 wait in the whole house, counted again after a yes, and the same command
    asked for twice is one. The clock that counts is Home Assistant's: when it does not answer nothing is made,
    deleted or said to be missed.
  - *Only what was asked*: a command for later wants a time in the user's sentence and cancelling one wants a word for
    it (that sentence or the ones it goes on from, in the four languages). They are brakes on the model, loose on
    purpose, not guarantees.
  - *Cancelling always asks* (`cancel_job`): the model picks the commands, and for "the blind at ten" it once took the
    one at seven, the only one there was. Nothing compares its choice with the sentence (words, times and names are said
    in too many ways): one question of the device says which they are and when ("Remove Kitchen blind to 20%, every day
    at 7:00?"), all of them up to three, else how many and the first two, with the others on the screen (at most seven
    in all, three when the PIN's keys take the screen: of more nothing is asked, the model says so); only a yes
    removes them, and only those still as the question said. To that question alone "cancel it" and "remove it" are a
    yes (`cancel_yes`, `cancel_no` in the character's grammar), said or touched. An answer with a word for cancelling
    (`cancel_words`) is judged on Home Assistant's transcript, whole, never by the reflexes: Vosk may stop at "cancel" of
    "cancel the other one". They take a no, and a plain yes when nothing else was said. With the room lock on, one that
    is not wholly in the room makes it the question with the PIN. A question is never replaced by, nor replaces, one of
    the same request ("move it to nine"): the second is not asked, the model gets an error and the user is told once
    the first is answered. Home Assistant's text chat has nobody to ask: nothing is cancelled there. A reminder goes at
    once, and is said with its time; the page on the screen cancels as ever, touching twice.
  - *After*: a single one that ran is deleted by the first device that sees it: the one that made it looks a minute
    after its time, all of them hourly and whenever the list is read; nothing is polled in between. One that did not
    run (Home Assistant was off, or refused it) is never made up for: a card without a sound on the device that made
    it, and a week in the list. Before saying so the brain reads Home Assistant's logbook, since after a crash its
    states are up to a quarter of an hour old. In a logbook that leaves the automations out there is nothing to read,
    as when it did not run: that one is told as missed.
- **Memory is kept on the device, one store of facts**: SQLite with FTS5 (no embeddings) in the brain's state
  directory. A fact is *active* (the agent knows it), a *candidate* (heard once: shown on the screen under "To
  confirm", not told to the agent) or *rejected* (deleted by the user, kept a while so it is not learned again).
  What may be kept is decided in code (`crates/brain/src/collect.rs`): a short standing sentence, no dates, resting
  on the user's own words, not a chronicle of commands; a person's name stays a candidate unless the user said
  "remember that…", confirmed it on the screen, said it again on another day, or it is a person registered in Home
  Assistant. Conversations made only of commands never reach a model. Extraction at the end of a conversation and a
  nightly tidy-up think through Home Assistant's `ai_task`; without one they are skipped. "Forget all" on the screen
  deletes what the brain knows and keeps the reminders.
- **What the agent always knows**: the active facts as a short list (at most `[memory] context_max_chars`, 1500
  characters), which the body writes into Home Assistant as the state `sensor.<name>_memory` (attribute `text`); the
  agent's instructions read it as a template at every conversation, with the names of the people registered in Home
  Assistant. The rest, and past conversations, the agent finds with `recall`.
- **The memory can be off** (`memory` in `settings.toml`, on by default; the body tells the brain with every
  `ha.token`, and at once when it changes; the brain keeps it in its database; a settings file that cannot be read says
  nothing, so it never switches it on). Off: the memory's tools are not listed and are refused if called, no exchange
  is stored, the open conversations are closed unread, no extraction nor nightly tidy-up runs, and the state
  `sensor.<name>_memory` is written again at once with no fact, only that the memory is off (the instructions still
  name its tools). Facts stay; raw exchanges still go at the end of their days. The body has Home Assistant read the
  tools again (a reload of its MCP entry) once the brain has changed them, and tries again if it could not.
  What was just said can still be answered for a few minutes: Home Assistant keeps the conversation that is going on,
  and nothing here can close it.
- **Reminders**: a card on the screen first, then Home Assistant speaks it on the device if nobody touched it;
  never by voice in the quiet hours. Late ones say so; missed ones become one card.
- The body talks to the brain over a Unix control socket (`crates/home-companion/src/brain_link.rs`): what the
  satellite heard and what Home Assistant said (the yes for the gates, the exchanges for memory), and the reminder
  cards back.

**Cancelling**: a Home Assistant pipeline that already understood a command cannot be cancelled from the satellite;
only the spoken answer can be dropped. That is why reflexes are decided before the audio is sent (section 5).

### Conversation mode

Off by default (Settings → Language and voice → Conversation mode, also on the browser panel). After a question of Alfred's the body
always listens again; with conversation mode on it also does after any other answer of Home Assistant it speaks
(never after a reflex), for `[conversation] follow_up_seconds` (6 s) and without the wake word (`core.rs`,
`AfterAnswer`). A window nobody speaks in closes without a sound; noise Home Assistant finds no words in closes it the
same way. "Times in a row" (1-10, 3 at first) bounds how many windows follow one another, a question of Alfred's
among them, before the wake word is needed again: the count starts over only with the wake word or a touch, so a
television cannot keep it going. No window opens over a ringing timer, a reminder on the screen, playing music or
with the microphone off.

### Only its own room

For a device in a child's room. Settings → Advanced → Only its own room holds the voice to the Home Assistant area the device is
in; anything else asks for a 4-digit PIN **typed on the screen**, never taken by voice nor from a browser. Off, nothing
changes. This is the body's half; which command is outside the room is the brain's.

- **State** (`crates/home-companion/src/room_lock.rs`): `<state_dir>/room-lock.json`, readable only by the body: the
  area, a salted SHA-256 of the PIN, the wrong tries. The mode is on if and only if the file is there. A file that
  cannot be read is the mode on with no PIN that opens; removing the file from a terminal is the way back in.
- **Wrong PINs**: after the fifth in a row a wait of 1 minute, then 5, 15 and 60, 60 again for each further one. The
  count is on disk before the answer, and a clock set back shortens nothing, nor does a disk that cannot be written:
  the body goes on from its own count, until it starts again.
- **A question that needs the PIN** (the brain's `confirm` with `"needs":"pin"`): Alfred says it and the microphone does
  not open. The PIN sends `confirm.answer` with `"via":"pin"`; Cancel, the stop word (it is listened for as long as the
  question waits on the screen) or a "no" after the wake word is a No.
- **Pages** (`ui/screen/room_lock_ui.rs`): `LOCK_PAGES` says of every page whether it is free, and a page missing from it
  asks for the PIN and fails a test. The layout draws nothing of a page behind the PIN, and the page starts nothing,
  until it is typed. The pages lock again as soon as a free one is on screen (the home, More), when Home Assistant's
  view closes, with the screen off, when a phone mirrors its screen, and after two minutes without a touch (ten while the
  work is elsewhere: Home Assistant linked from a phone, the setup repairing it, its outcome left to read). Home
  Assistant's view, "Repair" on the home and a browser's request to be let in are behind the same PIN. Turning the mode
  off and changing the PIN ask for it once more, on their own page: whoever finds that open does neither. A page the
  device would open by itself stays shut.
- **Turning it on** also needs the voice to reach the house only through the brain, which the setup's check says
  (`seal_from_setup`, the one place where the page asks it): with something missing the page says what and offers
  "Repair", and an answer that never comes counts as missing.
- **The brain** is told the area (`room_lock.set`) at every connection and at every change, and again each minute until
  it takes it. The body is the source, the brain keeps the last one across its restarts. The voice waits for its answer
  (`Presence::held`): on every new connection, with a brain that refuses it or does not know the mode, and with a file
  that cannot be read (which room it was is not known then), no speech goes to Home Assistant.

What it is not: a way to keep out someone with a terminal, Home Assistant's own app or the network. Four digits hold a
curious finger because of the waits, not because of the hash.

### The intercom

Messages in the user's own voice and calls between the rooms (`crates/brain/src/intercom.rs`,
`crates/home-companion/src/intercom.rs`, `core/intercom.rs`).

- **Everything goes through Home Assistant**, which both devices already reach: they may be on networks that do not
  see each other, and no port is opened between them. The **signals** (who sends, ringing, accepted, over) are
  `home_companion_intercom` events on its bus, fired by the brain and followed by the body's connection
  (`ha/hub.rs`). The **voice** is an `assist_satellite.announce` with a `media_id`: a WAV the sender's brain serves on
  the port of its tools (10701, open to Home Assistant only) under a random 128-bit name, kept two minutes at most and
  in memory only. The service returns once the other satellite has played it: that is how the sender knows.
- **The rooms** are the areas of Home Assistant's `assist_satellite` entities, read when needed. The widget's list is
  read again when Home Assistant's registries say that a satellite came, went or moved (`intercom.rs`, `moves_rooms`),
  when Home Assistant is back, once more a minute after either (the other devices may come back later), when the page
  opens and every ten minutes (a device switched off changes no registry). It waits until the brain knows which
  satellite is this device's own: before, it would be one of the other rooms. Renamed in Home Assistant, the setup
  finds its new name by the Wyoming entry (`ha/setup/check.rs`, `follow_satellite`). A room nobody has, two that fit, or
  this device's own: the agent gets the reason and the names, and asks.
- **Who does what**: Home Assistant's agent understands the sentence and calls the tool `intercom` (message, record,
  call, reply, hang_up); the brain finds the room and hands it to the body, which has the microphone, the speaker and
  the last utterance. "Answer" and "hang up" are reflexes too. `announce` is for the whole house; asked for a room the
  user named, it answers that the intercom is the way, because models reach for it all the same.
- **One speaks at a time.** Full duplex would need the echo of the speaker cancelled from the microphone, on each
  device; and an announcement is a whole file, so a stream would need another transport. A turn ends about a second
  after the words do and is heard there a moment later.
- **A message waits, it is not refused** (`core/intercom.rs`, `queue_sync`): with the voice of the device in use (a
  conversation, a call, a recording, a bell, another message) it is kept as it comes, acknowledged to Home Assistant
  with `played` so that nothing waits there, and played when the voice is free, by the device itself; `queued` and
  `played` tell the sender. Six at most, five minutes at most, in memory only: a device that starts again loses them, and
  the sender is told "not played there" after eight minutes. Do not disturb turns the ones that wait into missed ones.
  Home Assistant cancels the run it is in to announce something, without a word to the satellite: a question not
  understood yet goes to it again from its start, one understood already ends there (`run_cancelled`: its command may
  have been carried out, not twice). And it refuses an announcement while it plays another one: the sender's brain asks
  again for three minutes, only the satellites that refused.
- **A message is told by its chime** (`begins_with_chime`): Home Assistant sends its answer and a message in the same
  way, the answer's audio even before its words, so an order of events cannot tell them apart. Every message begins with
  the same two notes, and the body looks for them in the first 60 to 260 ms of the audio before it does anything with it
  (an answer goes on after 60 ms, less than the player waits for anyway). When several messages wait for their voice, its
  length, which is in the signal, says whose it is.
- **The last message is kept** (its voice too, as it came, twelve hours at most, in memory only): Listen on the widget
  and Repeat on the message's window play it, and stop it while it plays. Someone here asks for it, so it sounds with do
  not disturb on too. A message that was not played counts as heard from then on; its sender, told that it was not, is
  not told again.
- **Timers for another room, and what rings there** (`intercom/bells.rs`, `core/bells.rs`) go by the same signals. The
  brain finds the room and hands the timer to the body, which asks the other one (`timer`) and has five seconds for
  its `timer_set`, asking three times in all; without it the timer is set here, and the tool says so. So that one rings
  whatever was lost or late, the other room's timer is unsure until it hears `kept` or `timer_cancel`, and asks again
  (after 3, 10 and 30 seconds, then every minute, also after a restart); who asked never changes its mind. Cut off from
  each other for good, both ring: better than none. The calls of the timers set here are in a file (`timers-here.json`),
  for an answer that comes after that timer has rung. A room without a device, or a house with this one only (then Home
  Assistant is not even asked), has its timers and reminders here, and the tool says so. A timer that rings is told to
  all the rooms (`rings`, `ring_over`), its name only to the one that asked for it; a `stop` from one of them silences
  only a bell that was told so and still rings, so it cannot cancel a timer that runs, and opens no microphone. Alarms
  and reminders are not told: a reminder chimes once, and a stop from elsewhere would mark it as read. The card
  does not show at night or on a screen put to sleep on purpose, but for the room that asked for that timer, and even
  that one leaves a screen put to sleep dark. Signals count only from satellites of known rooms, at most eight timers
  of others at a time and a new one every two seconds. A device kept to its own room takes timers, but shows no cards
  and asks for none.
- **A reminder for another room** (`intercom/reminders.rs`) stays in the brain of the device where it was asked for, its
  owner. When it is due the owner's body sends `remind`, with its words (three times at most), and has five seconds for `remind_shown`;
  without it the brain is told (`job.here`) and shows it here. OK there, or ten minutes more, goes back as `stop`. The
  owner asks again every minute, then every five, until it is done, without the words: a room that started again says
  `remind_what`, gets them and shows it again. One that showed it may miss five rounds, a minute apart, before the owner
  takes it back; an OK that comes later still counts, and the copy there is closed when that room is next heard. If
  nobody touches it, its voice is that room's satellite's too. The words go over Home Assistant's event bus: §11.
- **The state machine is pure** (`Intercom`, `Bells`, `Reminders`: requests, signals, buttons, recordings and the time in; signals,
  recordings, words and sounds out), so every way a call can go is a unit test. Each state has a deadline: a device
  switched off in the middle of a call leaves nobody waiting.
- **Privacy**: the microphone of the room that is called opens only when someone there accepts, always with the sound
  and the screen of listening; a request from another device can only make it ring.

## 4. Characters

```
characters/alfred/
  character.toml      name, languages, wake word as shown, colours, which pose for which state,
                      phrases per language, animations
  persona.<lang>.md   the personality given to the "Alfred" agent in Home Assistant
  poses/*.png         one picture per state (idle, listening, thinking, speaking, error, offline, sleeping…), the microphone's lamp (its layers: lamp, glow, cord)
  animations/*.png    sheets of frames for loading, wake-up, idle, the states and the night (section 7)
  sounds/*.wav        the body's cues (wake, done, bell, timer set…)
  grammar/<lang>.toml the reflex phrases for Vosk
  wakeword/, stopword/ the microWakeWord models
```

**Every character lives in this repository**, under `characters/<id>/`, and a new one comes as a pull request. The
format is versioned (`format = 1` in `character.toml`); [characters/README.md](../characters/README.md) is its
specification and `cargo test -p character` checks every character against it. Optional items have a fallback
(a missing pose falls back to another, a missing sound to a synthesized tone). Alfred is CC0.

**A character is data, not code.** The `.slint` screens are compiled into the body, so layout, fonts, icons and the
interface's own words (`locales/<lang>.toml`, English by default) are the same for every character, which gives
poses, colours, phrases and sounds at run time.

## 5. Local reflexes

- **The wake word** ("Okay Alfred") is a microWakeWord model run by TensorFlow Lite Micro inside the body's process
  (`crates/wakeword`, with ESPHome's front end and detection rules). It also fires on ordinary speech, so the helper
  decodes the 2 s before a detection against the phrase alone and drops one without the name (`wake_check.rs`).
  - **Once more, louder**: said softly or from afar, the name often decodes to nothing at all. So an audio without it is
    decoded again with its loudest 0.1 s brought to -15 dBFS, and stands only with the whole phrase in it. This takes one
    more decoding (about 0.4 s on the ThinkSmart View), only for a detection that would be dropped. Measured on
    28/12/2026 with the wake word model and `home-companion-reflex --verify`, on conditions not used to choose the rule:

    | Detections | How many | Kept before | Kept now |
    |---|---|---|---|
    | "Okay Alfred", 12 recordings of one person, varied in speed, level, noise and room | 784 | 570 | 706 |
    | the same with the three synthetic voices of `crates/wakeword/fixtures` | 288 | 258 | 267 |
    | false ones, in read Italian speech (Multilingual LibriSpeech) | 926 | 105 | 105 |
    | the same, softer or from afar | 926 | 46 | 52 |

    The 706 holds for the levels tried (3 to 21 dB down, in equal parts), not for a house: the louder check helps the soft
    calls, and of those dropped in an earlier test it recovered 55 of 71 below -35 dBFS but 1 of 33 above -25 dBFS.

    Checking the audio up to 0.4 s after the detection was tried instead: it recovered fewer of that person's calls
    (32 of 187 dropped ones, the louder check 90) but more of the synthetic voices' (21 of 44, against 3), and let
    through 1 to 4 % of the false ones dropped.
  - **Called again**: a second detection within 8 s of a dropped one stands (`WAKE_RETRY`): who is not heard calls again
    at once. What limits this is those 8 s. Other words heard by the check (`[unk]`) exclude it too, but often there are
    none in a false detection: two of them within 8 s can open the listening.
  - **While he thinks or speaks** it stops him, as the stop word does, and he listens (`Core::interruptible`). The old
    answer is neither heard nor shown, and Home Assistant gets the new request once the old run is over. Only the user's
    own request and its answer are stopped: not an announcement, a call, or an answer said with a question that waits for
    a yes on the screen; the stop word is for those. A false detection would throw the answer away, so the check has to
    hear the name: no answer from it in time, music over it or a second call are not enough. While he thinks, a device
    without the helper does without the check. Over a bell it stops the bell and he listens.
  - **The old answer is not taken for the new one** (`core/late.rs`): for a new run Home Assistant cancels the old one,
    but not the voice it is already sending, which goes on to its `audio-stop` among the new run's messages, and nothing
    says whose a message is. When a run is given up (its end is waited for 3 s) no answer counts before the new
    transcript, and an old voice is swallowed to its end, known by its timestamps, with `played` sent for it. One that
    never ends holds nothing up. Not told apart: an old voice that begins only after the new transcript, with nothing
    before it to announce it.
  - **He must not wake himself**: there is no echo cancellation, so his own voice is in the microphone. While he speaks
    a detection is ignored when his name, or its beginning, is in what he says, also one letter away or across two words
    ("al freddo", "al fresco"), or two words that begin as the phrase ("ok, alle tre"), or when his words are not known
    yet (`says_name`): in the whole answer, because the moment a word is said is only estimated. Else it needs the
    check, with the whole phrase heard in it and not the name alone, and without the helper is ignored. The model hears
    almost his name in ordinary words: of 1348 readings of 670 Italian sentences in the voice he has (122 minutes),
    detections 42, kept for the name alone 5, for the phrase 0. Of 160 readings of 40 sentences written to sound like it
    ("ok, al prezzo di"), 26 with the name, 1 with both rules ("poche altre domande"). Heard straight from the voice,
    not through a speaker and a microphone, and only in Italian. While the check runs (0.4 to 0.8 s) his voice is
    silent, and the stop words are listened for as before (the wake word's model rests meanwhile): a detection that is
    dropped leaves a hole that long in the answer. The detector already ran while he spoke, so only the check is new,
    once per detection.
  - **His voice before the new sentence**: who goes straight on ("Okay Alfred, turn off the light") must not lose a
    word, so what is heard from 0.1 s before the detection is kept (it comes at most 0.1 s after the name, in the
    synthetic voices measured) and the rest is left out. What remains of him is about 0.2 s, until the silence comes out
    of the speaker, and the room's echo: less sound than begins a command for Home Assistant (0.3 s), and for the
    reflexes it is in the end of the name (`WAKE_TAIL_S`).
- **"Stop" is a wake word too, not a Vosk command**: dedicated microWakeWord models ("basta", Italian for "enough",
  "stop", and "stop_alfred"), listened for while the character thinks, speaks or rings. They stop the answer, the
  bell or an announcement, and are the OK of a due reminder.
- **Vosk with a closed grammar for the rest** (`crates/reflex`, `characters/alfred/grammar/`): the time, timers,
  alarms, the volume and the music, with numbers and durations in the grammar and a small parser on the word sequence.
- **A grammar forces everything into it**, so a reflex fires only if the whole result is one of the grammar's
  phrases, every word's confidence is above a threshold (`[reflexes] threshold`, 0.80) and the words **cover the
  speech** the body's own energy-based end-of-speech detector heard (Vosk drops out-of-grammar words around a phrase).
  The decision waits for that detector, not for Vosk.
- **Order and latency**: the utterance is buffered while Vosk decodes it as a stream. At end of speech: match → act
  locally (an answer on the screen and a cue); no match → the buffered audio goes to Home Assistant in one burst
  followed by `audio-stop`, so Home Assistant does not wait for its own end-of-speech detection.
- **The listening sound** (`wake.wav`, 0.72 s; Settings → Language and voice, `listen_sound`): *Always* plays it as soon as he listens;
  *Never* leaves it to the screen; *Automatic*, the default, plays it after the wake word only to who stops there
  (`core/listen_sound.rs`). There it plays after 0.7 s of silence counted from the end of the name, about 1 s after the
  detection: as long a pause as the one that ends a sentence, so somebody who goes on is not talked over and the sound is
  not in the recording, while who waits for a sign still gets it. After a sound too short to be somebody who goes on it
  waits until the reflexes have said whether it was a word. When he opens the microphone himself, and for Talk, it
  plays at once: nobody has spoken yet. So it does with the device's own music on, which even lowered leaves no pause to
  hear. A television or people talking nearby are taken for somebody who goes on: no sound, only the screen; *Always* is
  for such a room. In all three the listening page and pose appear when the wake check has kept the
  detection, as before, also on a dark screen (its light goes on) and at night (dimmed): that is why night has no rule
  of its own. The verdict knows where in the audio the sound began, or that there was none (`Ctx::cue_s`): with none, no
  short sound is taken for its echo.
- **"I heard you"**: the answer to what goes to Home Assistant takes seconds, so a short soft note (`heard.wav`) says
  at once that the sentence was taken. Without words found by Vosk, only the transcript tells a sentence from a
  noise, and the note waits for it. None for a reflex, for the answer to a question of the brain's, or for a noise.
- **Sound without words**: a "sì" may be too short for Vosk, which then gives an empty text, as a cough does. After a
  question of Alfred's (the brain's Yes/No one included) the listening goes on here: what is said next is judged on its
  own, so "sì", "no", "annulla" or "basta" after a noise are reflexes as without it. Only when nothing has followed the
  last sound for 3 s does the audio go to Home Assistant (`Limits::asked_silence_s`: an answer said 2.2 s after a noise
  still finds the listening open, and a short "sì" does not wait longer than that). A noise that goes on and on, with
  never such a silence, is not sent. If the helper dies meanwhile, nobody can say any more that there were no words:
  the audio goes at once and live, as any request without the reflexes, and none of what follows applies. Otherwise:
  - **Not the cue's echo**: a sound that starts with the listening cue and ends within 1.2 s (`CUE_ECHO_S`; the cue
    lasts 0.72 s) is nobody speaking, and nothing is sent. A short "sì" said over the cue is lost with it.
  - **Never an error**: whatever Home Assistant answers, or if it does not, the listening closes without a sound.
  - **To the brain's Yes/No question** the pipeline ends at speech-to-text (`run-pipeline` asr → asr), so no model
    hears what a transcription makes up for a noise. Only one plain word is a yes: "sì", "yes" or "ja", however written
    (`plain_yes`); it goes to the brain as the reflex would have. Anything else, a "no" too, answers nothing: the
    question stays on the screen with its buttons. One that needs the PIN is not touched by any of this.
  - **Once in a row**: if the next listening has no words either, nothing is sent and the wake word is needed again,
    so that noise and made-up words cannot keep a conversation going. The brain's Yes/No question is not counted: two
    short "sì", to Alfred's question and then to the brain's, both arrive. It cannot go round either, as only the
    transcript comes back: the model asks nothing more and the microphone does not open again.

  After the wake word, and in a conversation mode window, nobody was asked anything: a short sound is waited on, and
  dropped if nothing follows.
- **Words after a pause**: who waits for the listening cue and then speaks leaves the end of the name, the cue and a
  pause before the words. Home Assistant gets it all in one burst and ends a command by its own rule (0.3 s of sound,
  then 0.7 s of silence), so it would close there, before the words. Two things are left out of what is sent
  (`GateState::said`):
  - **The cue**, up to 0.3 s before the pause's end: the first sound, if it is 0.3 s or longer, the helper found nothing in it and it was
    over within 0.9 s of the cue's start (`CUE_ALONE_S`; the body knows where in the audio the cue began). Measured on a
    device, the cue was over 0.56 to 0.74 s after it began, and quick answers to a question 0.8 to 1.15 s after it.
    Whether the helper finds words in what follows does not matter: it gives an empty text for whole sentences too.
  - **The middle of every pause** between two other sounds that is longer than 0.7 s: 0.3 s of it are kept. A sound that
    is not the cue may be words the helper did not get ("non", a pause, the rest): it goes with what follows, as one
    command.
  - **If it finds no words** all the same, what followed the first of those pauses is sent once more, alone
    (`pipeline_after_pause` in the journal). Home Assistant adds up the silences of a command, those between its words
    too, and starts again only after a whole second of sound: with a sound that is not known to be the cue in front, no
    pause is short enough to be sure of the rest. Not when it wrote some words for that sound.

  Lost with the cue is only a word said over it that the helper does not get. After the wake word, a sound without words
  over later than 3 s into the audio is sent at once, live: there Home Assistant ends the command by itself, as ever.
  With a sound that waited for the pause (*Automatic*) it is 2.5 s after that sound began, if later; a reflex said up to
  2 s after it began counts, with the end of the name and the sound in front of it. The end of the name alone, with no
  sound over it, is no words whatever the helper makes of it: it neither ends the listening nor goes anywhere.
- **The transcription's own prompt**: for a noise OpenAI's transcription may write back the prompt it was given, or its
  last sentence. For
  the body nobody spoke: nothing is shown, said or kept. But Home Assistant's agent has those words and may call tools,
  so the brain gets a turn in which nobody asked for anything ("…", `nobodys_turn`), open as long as the run is: its
  check that the user asked refuses to write, whatever was asked for a moment before, and the house does not move
  (`home_control`, `home_later`).
- **Isolation**: Vosk runs in a **helper process** (`home-companion-reflex`) started by the body, so a crash in its
  C++ code cannot take the screen down; the body restarts it with a growing pause and never waits for it. About
  140 MB with a language model loaded.

### Timers and alarms are local

Timers and alarms always ring from the body, even with the Wi-Fi or Home Assistant down
(`crates/home-companion/src/timers.rs`, `alarms.rs`):

- Set by a **reflex** or **by touch** (Timers and alarms page): created and kept in the body.
- Set through **Home Assistant**: the body **mirrors** each timer from the Wyoming timer events and rings at the end
  by its own clock, whether or not `timer-finished` arrives; when it does, it is matched by id and not rung twice.
  Pausing or cancelling one of Home Assistant's timers on the screen is local only (Wyoming cannot tell Home
  Assistant).
- **Alarms** (hour, minute, days) belong to the body only; they ring on the same screen as a timer, for longer (below).
- Saved in `<state_dir>/timers.json` and `alarms.json`, so they survive a restart; an alarm that was ringing goes on
  for the time it had left, or leaves its card if there was none.
- **Snooze**: 5, 10 or 15 minutes (`[alarms] snooze` of settings.toml, under the list of the alarms), said on the button
  of the ringing page. The alarm waits as a local timer that knows it is an alarm (`Timers::snooze_alarm`): it survives a
  restart, wakes a suspended device and rings as an alarm, but is no timer to the page, the ticking or the reflexes. It
  goes with its alarm when that is deleted or switched off.
- **The sound of an alarm** (its bell and its words) starts from 50 % of the volume at least, 20 dB under the highest: at
  the lowest step, 38 dB under it, nobody would wake. Nothing else gets louder: the output goes up for the alarm, and the
  mixer holds back a call or the music by as much, a moment earlier (`Volume::alarm_begins`, `Player::for_alarm`). Gains
  only ever lower, so the bell is not cut. While it rings Vol+ and Vol− change the alarm alone, down to the lowest step, and the
  bar shows its volume; the volume chosen stays as it is, and is back after. The bell starts 18 dB softer, so never under the lowest step, and rises to the volume in half a minute, one ring
  at a time (`[alarms] rising`, on by default); then come the words with the time, and the bell as it is. Timers sound at the volume
  of the device and do not rise.
- **Light before the alarm** (`[alarms] sunrise`: 0, 15 or 30 minutes; off by default, since it lights a bedroom where
  somebody else may sleep; `ui/screen/sunrise_ui.rs`): behind the night's layout the sun rises over a landscape while the
  backlight goes from dim to full, over the ceilings of the night and of do not disturb. It is worked out every second
  from the list of the alarms and drawn every five seconds, so an alarm deleted or moved takes it along. A touch, a
  volume key or the screen put to sleep ends it for the alarms it was for; a conversation or a page only hides it; over
  Home Assistant's view, the board or a mirrored screen there is none. It stays while the alarm rings, and no longer: every
  other page and the conversation have the plain ground the character is painted on. A suspended device wakes for its start.
- **The landscape is painted by the body** (`ui/dawn.rs`), one opaque picture the size of the panel every five seconds: the
  same with both renderers, no gradient in bands, 3 MB at 1280x800 that go with it. The poses and sheets have the
  background painted in, and by night much of a dark coat is exactly its colour, so the character is cut out with a
  sheet of its own (`cut` in character.toml), read in a thread when a sunrise begins and kept as runs. The light on
  the character is a table per colour, worked out with each frame. Landscape and figure change in the same picture.
- **An alarm is judged by the time that passed, not by the minute seen** (`Alarms::due`): each remembers up to when it
  was looked after, so one whose time came while the device was off, asleep or slow still rings if that was less than
  `alarm_ring_seconds` ago, and otherwise leaves a card once ("It did not ring: the device was off, or did not know the
  time"). A file of a version that did not write this counts from when it was last written, so an update over the minute
  of an alarm does not silence it, and none rings for a time before it was made. The hour the clocks skip in spring counts as long after midnight as on any other day (02:30 rings at 03:30);
  the one they show twice in autumn rings the first time.
- **A clock not to be believed** (`clock.rs`): a device without a battery for its clock starts with the time it was
  switched off. Until the kernel (or timesyncd) says that the clock was set from the network, at most four minutes after the
  start of the device, no alarm rings or is missed; then they are judged as above. Without a network the clock it has is
  used from then on: an alarm late is better than none. What was judged by such a clock is judged again when the network
  sets it (`Alarms::clock_is`), so the days it jumps over are no missed alarms. Reminders need no such wait: a clock that is behind makes them
  late, and the brain delivers or tells the late ones when it is set right.
- Stopped by the stop words, by touching the screen, or by Home Assistant. Left alone, a timer rings its bell
  `[timers] bell_repeats` times (6, about 14 s); an alarm goes on for `alarm_ring_seconds` (300, five minutes), then
  leaves a card on the home ("The 07:00 alarm · It rang, but nobody stopped it") until its OK.

## 6. Language and native parts

Rust for everything on the device; Python for the tools (animation sheets, icons, sounds, trimming the speech
models, training the stop words).

- **Native libraries**: Vosk (`libvosk.so`, in the helper process only), TensorFlow Lite Micro (static, in the body),
  optionally WebRTC audio processing (AGC2). The body is one main binary plus helpers, not a single static file.
- **Measured on the ThinkSmart View**: the body uses about 120 MB, the reflexes about 140 MB and the preloaded Home
  Assistant view about 450 MB.

## 7. Screen, UI and the simulator

- **UI toolkit: Slint** (`.slint` markup, GPL-3.0). Screens are `.slint` files in the body
  (`crates/home-companion/ui/`: the window, `pages/`, `state/`, `design/`); Rust provides the data (time, transcript, timers, states) and the dynamic parts (the
  sound wave, the volume HUD). **The visual system is [ui.md](ui.md)**.
- **Rendering: GPU first, software as fallback.** On a device with a GPU supported by Mesa the body uses Slint's
  linuxkms backend with the femtovg renderer (OpenGL ES through EGL/GBM, page flipping on vsync, feature `gpu`);
  femtovg is patched so text and icons stay sharp on the rotated panel (`third_party/`). The system provides Mesa (on
  the ThinkSmart View a reduced freedreno-only Mesa from thinksmart-view-debian). If EGL/GBM cannot start, the body
  uses the software renderer on its own fbdev platform (feature `fbdev`): it renders into RAM and copies the dirty
  rows. The same software renderer draws the simulator and the headless screenshots.
- **Animation frames**: `tools/make-animation.py` makes one **sheet** per animation, an RGBA PNG with the frames
  stacked, frame 0 complete and every other frame holding only the pixels that changed, cut to the box where the
  figure moves. Alfred's frames change in 1-6 % of the pixels, so the sheets are small in git and in memory: the body
  decodes them once in a thread, keeps the changes plus one key frame, and hands Slint one new image of the frame's
  box per frame.
- **Automatic brightness**: the backlight follows the light sensor on a log curve, smoothed, with hysteresis and a
  1.5 s fade; on the ThinkSmart View the body reads the sensor's light part directly over I²C so the proximity IR
  LED stays off (packaging/README.md). **Night mode** (Settings → Screen, 23-07 by default) caps the levels and shows
  the bedside clock (ui.md).
- **Backlight and awake time**: the home screen is dim with the character still; a touch, a volume key, a movement
  of the accelerometer or the end of a conversation makes it bright for 60 s (`[screen] awake_seconds`), while the
  character plays its wake-up animation and then the idle one; every other screen is bright. The panel is never
  switched off through DRM (it does not come back on the ThinkSmart View). **Vol+ and Vol− together** outside the
  Home Assistant view put the screen to sleep: backlight 0 until the next touch, key, movement, wake word or ringing
  timer; the body keeps running and listening.
- **Suspend** (Settings → Advanced → Suspend {name}, `crates/home-companion/src/suspend.rs`): after a question, the whole device
  sleeps (s2idle, under 0.5 W). Vol+ or Vol− wakes it (touch does not); if a timer or a reminder is pending or an alarm
  is on, an RTC alarm wakes it shortly before the first of them (the brain looks at its reminders once a minute, so one
  may come up to a minute late). The body writes `/sys/power/state` and the RTC's `wakealarm` itself, as its own user
  (group write access given by the unit at start); `HOME_COMPANION_SUSPEND_DRY_RUN=1` only checks and logs. Where the
  body may not write `/sys/power/state` (the Echo Show 5, whose microphones do not come back from a suspend) the row is
  not in Settings.
- **Volume keys and bar**: Vol+/Vol− step the volume by 5 %, repeated in software while held (the kernel does not
  repeat these keys); a press counts on release or after 300 ms held, since it may be half of Vol+ with Vol−
  (`ui/keycombo.rs`). A HUD at the top right (next to the keys) for 2 s and a short cue at the new level unless the
  speaker is busy.
- **Platform layer**: display, audio in/out, input and device controls (backlight, rotation, accelerometer, light
  sensor). On the device: fbdev/KMS, ALSA, evdev, sysfs, iio. In the **simulator** (`cargo run -p home-companion --
  --simulator`): a window of the panel's size, mouse = touch, keys for Vol+/Vol−, the laptop's microphone and
  speaker through `cpal`, a real Home Assistant.
- **Screenshots**: `--state <name> --screenshot FILE.png` renders any screen with fixed data (the golden screenshots
  and the docs).
- **Home Assistant's dashboards** are Home Assistant's **own frontend in an embedded WPE WebKit view**, not redrawn
  natively. The view lives in a helper process (`home-companion-web`, `web/`, C) that renders off screen on the GPU
  and hands each frame to the body as a dma-buf over a Unix socket (`web/PROTOCOL.md`); the body imports it as a
  texture inside its own UI and forwards touch. So the body stays the only owner of the screen and can draw over the
  page (the conversation bar, the home button), WebKit's libraries and crashes stay out of the body, and the view is
  **started at boot and kept loaded**, so it opens at once. The helper logs in with the body's Home Assistant tokens.
- **The view is full screen, so it has three ways back home**, all handled by the body (they work when the page or
  the helper hangs): the round home button, the swipe in from the button's edge, and Vol+ with Vol−. The details are
  in ui.md section 7.

## 8. Home Assistant

- **Finding Home Assistant**: at the first start the body looks for `_home-assistant._tcp` over mDNS (avahi) and lists
  what it finds (`crates/home-companion/src/ha/discover.rs`); the installer's `--ha-url` or the configuration's
  `[home_assistant] url` win. Only an http address can be picked, the body does not speak TLS: a Home Assistant that
  announces an https one is reached at its address and port, if it answers http there (with a certificate of its own
  it does not: it is listed as https, not to be picked, with the reason). The one picked is kept in the settings, and the QR
  page's "Search again" picks another (a wrong pick, a Home Assistant that moved); linked, "Unlink" comes first.
- **Linking with a QR code** (`crates/home-companion/src/ha/{auth,link}.rs`): the body shows a QR code; the phone opens
  Home Assistant's own authorisation page (`/auth/authorize`, the standard flow its app and integrations use), where
  the user is usually logged in already, and confirms. Home Assistant redirects the phone to a small page served by
  the body only while the code is shown (`[home_assistant] link_port`, 8124; `client_id` and `redirect_uri` on the
  body's own address); the body exchanges the one-time code at `/auth/token` for an access token and a refresh token,
  stores them in `<state_dir>/ha-auth.json` readable only by its user, and refreshes them before they expire. No key
  to create, copy or paste; the device appears among the user's sessions in Home Assistant's profile and is revoked
  there. A long-lived token file stays possible as a fallback. The same tokens serve the setup, the weather, the lists
  and the web view.
- **Wyoming satellite** (`crates/wyoming`, protocol version 1.11.0): answers `describe` with `info` declaring only the
  features implemented, handles ping/pong, audio streams, timer events and **announcements** (audio outside a
  pipeline, answered with `played`).
- **Only Home Assistant may connect**: the satellite accepts connections only from the configured addresses and the
  ones learned from Home Assistant after the QR link (`[satellite] allowed`); the installer's firewall rules open the
  body's ports to the local network only.
- **WebSocket** (`crates/home-companion/src/ha/ws.rs`, a minimal client over plain TCP, no TLS): the weather of the
  home screen (`[weather] entity`, shown only with real data), the shopping list (`[lists] shopping`) and the setup.
  One connection (`ha/hub.rs`) follows what the screen shows: the widget's sensors, the board's tiles (their states
  and the calls of a tap or of a tile's controls, each service on its own domain only, through `safety`'s gates again
  before they are sent), Home Assistant's cards. When it is lost the screen says so (the home button's sign, the board's
  tiles dimmed and not tappable) and it reconnects by itself.

## 8a. Outside services: the widget's feeds

The widget's markets, coins and other cities (`crates/home-companion/src/feeds/`) are the only data the body asks of
the internet itself, never Home Assistant: Yahoo Finance (unofficial), CoinGecko and Open-Meteo, a constant host per
source, no key. The body has no TLS of its own: it runs **`curl`** as a child process (`feeds/http.rs`; Debian keeps
curl and the certificates up to date, as for updates), one request at a time, from one thread started the first time
something is chosen, only while that page is in the widget's turn, the screen on and not at night. What the user
typed only travels as a percent-encoded query value, no shell, no redirects. The last data is kept in `feeds.json`
next to `settings.toml`, so it is on screen at once after a restart; the screen's thread never waits for the network.

## 8b. The browser panel

Settings → Access from the browser turns on a page for a phone or a computer on the home network. Three parts:

- **`home-companion-panel`** (`crates/panel`, its own user, started by systemd's socket on port 8125, plain HTTP on
  private addresses only): serves the pages (`crates/panel/web/`, no framework; gridstack.js for the board's editor)
  and keeps nothing and knows no secret. It guards the edges: request size and rate, `Host` (DNS rebinding),
  `Origin` and `Content-Type` on writes (CSRF), the session only in an `HttpOnly; SameSite=Strict` cookie, a strict
  Content-Security-Policy. HTTP parsing is the small `crates/httpd` (also used by the QR link's callback and the
  brain's MCP server).
- **The body** decides (`crates/home-companion/src/panel/`): every request becomes one line on its Unix socket
  (`panel.sock`), from a closed list (`protocol.rs`). A new browser is let in only after comparing a code on the
  device's screen (`sessions.rs`, at most five, each revocable there; with the PIN, where the device is held to its
  room); what the panel shows (the widget's preview,
  the board's tiles) is drawn from the body's own models, so the preview is what the device shows.
- **The remote screen** (`panel/remote.rs`, `ui/remote_input.rs`): off unless switched on on the device; JPEG frames
  made only while someone watches, taps and drags turned into touches, one controller at a time with a sign and Stop
  on the device; private pages (a camera of the house on a card gives its picture up while a session is on, so that
  the home can be used), confirmations and an intercom call or recording are never sent nor answered
  from it, and no button of the intercom that opens the room's microphone works from there.

## 9. AirPlay

The body runs **UxPlay** as a child process (patched, `tools/airplay/`) and stays the only owner of the speaker
(`crates/home-companion/src/airplay.rs`):

- **Music**: UxPlay's audio comes out as raw PCM on a pipe into a mixer stream, ducked while the character listens,
  thinks, speaks or rings. Our patch adds the sender's name, its volume slider (which becomes the body's own volume),
  the title, artist, album and cover. Pause, next and previous go back to the sender over DACP (found through avahi).
- **Screen mirroring** (`ui/mirror_video.rs`): UxPlay decodes the video with the hardware decoder and hands each frame
  over GStreamer's `unixfdsink` as a dma-buf; the body imports it into Slint's GL context, converts the colours on the
  GPU and gives the frame back at once. The layout is in ui.md.
- **On the Echo Show 5** the music only (`[airplay] video = false`): there is no hardware decoder and no GPU, and
  UxPlay runs without its video half, which spares the device GStreamer's largest packages.
- Optional: the installer's `--no-airplay` leaves it out.

## 9a. Music Assistant (preview)

The device is a player of Music Assistant's **Sendspin** protocol, off unless switched on in Settings → Advanced →
Music Assistant. `crates/sendspin` is the protocol alone (messages, encryption, clock, admission); the body runs it on one
thread (`src/sendspin/`), which is not there until the switch is first on.

- **The server calls the device**, on TCP 8928, on the address that leads to Home Assistant and only from private
  networks. `avahi-publish-service` announces it. Off, the port is closed and nothing is announced; the firewall's
  rule stays, for a port nobody listens on (opening it only then would take a new privileged helper).
- **Consent**: a server without a yes is not heard. The question is on the screen for a minute, when the screen is
  free, and only a finger there answers: not a voice, not the remote screen; held to its room, it takes the PIN. No
  answer is a no, and after a no, or Forget, a server is refused for an hour without asking.
- **In time**: each block has a time on the server's clock; it is played at that frame of the output, a sample left
  out or doubled now and then to follow the two clocks (`TimedStream` in `crates/audio`).
- **Among the others** (`core/sendspin.rs`): the last music started wins; a pause asked here is silence at once,
  whatever the server does. The server sets the volume only while its music plays here: it is the whole device's, the
  alarms' too.
- **Its state**: the switch is `music_assistant` in `settings.toml`, which a version without it ignores; the servers
  and the keys are in `<state_dir>/sendspin.json` (0600). `[sendspin]` in home-companion.toml is only for the port,
  the name and the output's delay: a version before 0.8 refuses that section, so nothing writes it.

## 10. Running on the device

- **Not as root**: dedicated users per service (`home-companion`, `home-companion-brain`, `home-companion-web`,
  `home-companion-panel`) with only the groups they need, a udev rule for the backlight, real-time priority for the
  audio thread through systemd (`LimitRTPRIO`), `Restart=on-failure`: when the core stops on an audio error it exits
  2, and the screen closes with it (`ui/renderer.rs`), so the whole process ends and systemd starts it again.
- **Audio that does not start** (`audio_down.rs`): the body exits 6, and the service reboots the device for it once
  (`ExecStopPost`, as root; not within 5 minutes of booting, nor while an update runs: its rollback must not be cut). The mark `<state_dir>/audio-reboot` keeps it to one
  reboot until the audio has worked for 10 minutes; while it is there, a start without audio shows a minute of
  home with an «audio not answering» card, then exits 6 again for the next try.
- **Installation**: `packaging/install.sh` from the release bundle; it asks nothing, never lets apt replace the
  image's Mesa, downloads the speech models and keeps a replaced configuration as `*.prev`
  ([packaging/README.md](../packaging/README.md)).
- **Logs**: structured logs to the journal (`journalctl -u home-companion`); every conversation ends with one log line
  carrying its latencies.
- **Language**: on-screen text, phrases and the reflex grammar per language (English, the default, Italian, Dutch and German),
  chosen on the first start's screen or in Settings → Language and voice → Language. The body's own words are in `locales/<code>.toml`
  (checked by `cargo test -p locale`), the character's phrases in its `character.toml`.

## 11. Privacy

- Audio leaves the device **only after the wake word** (or a touch, or an accepted call), only to Home Assistant, and
  is never saved on the device. The intercom's recordings pass through Home Assistant to the other room and are gone
  after two minutes; the device that receives a message keeps the last one in memory, for twelve hours at most, for
  its widget.
- With `[wake_word] nearest_only` on (off by default), the devices that hear the same wake word tell each other over
  Home Assistant's event bus (`home_companion_wake`), and only the one that heard it best answers. The message has a
  score, an id made up at every start, a count, the wake word model's name and a few flags; no device or room name, no
  audio, no words. It leaves **before** the wake check, so ordinary speech that sounds like the wake word sends one too:
  who follows the bus learns that something was heard, and when. Only Home Assistant's administrators can follow it, and
  what they add to it (an automation, an integration) can store it. The linked user must be an **administrator** too:
  if not, the journal says so once and the device answers by itself, as with the setting off.
- The screen always shows when the microphone is streaming; the microphone switch stops the wake word.
- **The news** (`radio/news.rs`, in preview): nothing is asked of a source until someone asks for the news, by voice or by touch. Then `curl`
  reads the chosen podcast feed (http or https only, five redirects, 10 s, 1 MiB at most, killed as soon as the newest
  bulletin is in) and plays that bulletin, once. A built-in source is asked over https alone, redirects included, and its
  bulletin is refused at an address of the home network: a redirect or a name that leads there finds nobody with the
  certificate for it, so the device connects but asks nothing. A feed typed by hand may be at home, and over http. The
  publisher, and the services its feed sends the audio through, see the home's IP address and `home-companion` as the client, nothing else. A feed is data: its titles are cleaned and shown, and only
  its first audio address is opened.
- Reflexes, timers and alarms never leave the device, except as timer state the satellite reports to Home Assistant,
  and what has to do with **another room**. That goes over Home Assistant's event bus (`home_companion_intercom`): which
  room calls or rings, a timer's name between the room that asks for it and the one that has it, and the **words of a
  reminder** for another room, when it is due (up to three times, if that device does not answer) and again if it has started again. Administrators can read
  them there, and so can integrations; Home Assistant's recorder **keeps them** with its history unless the event is
  left out of it:

  ```yaml
  recorder:
    exclude:
      event_types:
        - home_companion_intercom
  ```

  A reminder said aloud, in this room or another, is an announcement of Home Assistant's with the same words in it.
- Music Assistant's player (off by default) announces the device's name on the home network and opens a port there
  while it is on; a server hears nothing from it but its state (volume, whether it plays), never the microphone.
- The Conversations page keeps the **text** of the exchanges on the device (`<state_dir>/conversations.json`,
  readable by the `home-companion` user only, the last 7 days or 50 exchanges, can be switched off and cleared); it
  never leaves the device and audio is never kept.
- The brain's memory is kept on the device. The stable facts (active, at most 1500 characters) go to Home Assistant as
  a state, and from there to the agent's model at every conversation: every Home Assistant user and integration can
  read that state, and Home Assistant's history keeps it for its purge period (`recorder: exclude:` the entity to
  avoid that). Candidates and past conversations stay on the device: past conversations reach the agent only
  through its `recall` tool; candidates never reach the agent, but the end-of-conversation prompt lists them to the
  `ai_task` model (so that it can tell when one is said again).

## 12. Testing

- **Unit tests** on the pure parts (the state machine in `core.rs`, cards, timers, reflexes, the brain).
- **End to end**: `crates/wyoming`'s fake Home Assistant plays scripted Wyoming conversations against the body
  (`cargo test -p home-companion --tests`, `crates/home-companion/tools/run-e2e.sh`).
- **Golden screenshots**: each screen rendered headless with fixed data and compared with a reference PNG
  (`crates/home-companion/fixtures/golden/`, `crates/home-companion/tools/shoot-golden.sh`, `crates/home-companion/tools/check-golden.py`).
- **Characters and locales**: `cargo test -p character` and `cargo test -p locale` check every package.
- On the device: audio, the wake word and the final check.
