# What home-companion does

Every part of home-companion, one section each, with its pictures. The short version is the
[README](../README.md); a tour with pictures is on the [web page](https://m0s4ik.github.io/home-companion/).
Cards, events and other things driven from Home Assistant's automations are in [automations.md](automations.md).

## 🏠 The home screen

Alfred on a third of the screen; next to him the clock, the date and Home Assistant's weather, and one card per
thing that matters now: a due reminder, the running timers, the next alarm, the next calendar event, what AirPlay is
playing, a mirrored screen to go back to. When somebody rings, an [automation](automations.md) puts the door's camera
on a card, and a touch shows it full page. Below: **HA**, **Talk** and **More**. A tap on the weather opens the
forecast. Settings → Screen → Home has a compact home, with room for a fourth card, and one **without the big
buttons**: touch Alfred to talk, and the cards take the room; a picture shows how it becomes before you leave the page.

**Cards from your automations** (buttons, doorbell and urgent in preview): a card can ask for an answer with up to three buttons ("Taken out", "In an hour"): the touch goes back to your automation. It can
ring like a doorbell, or be **urgent**: then it wakes the screen and is heard at night and with do not disturb on too, once a minute
at most. The card goes when Home Assistant has the touch; if it does not take it, the card says so and has an OK. The buttons
answer to fingers only, never to a voice, and a device kept to its room does not show them. Fields and examples:
[automations.md](automations.md).

At night Alfred sleeps: the clock stays, dimmed, with the next alarm, and a touch brings the home back for a few
seconds. By day the brightness follows the room's light. When Home Assistant does not answer, the home says so and
retries by itself; timers and alarms go on working.

Alfred takes a pose for the moment (linking, working, satisfied, a nod). On the settings pages he takes out his
toolbox, on More he looks at the tiles, and on the Home Assistant page he types on a laptop while it checks: each comes
and goes without a cut. With the microphone off a lamp is lit beside his head, on every page, a crossed-out microphone
on its globe: on the home he pulls its cord to light it, and again to put it out. While he waits on the home he does
not stand like a statue: every twenty seconds or so he looks at his pocket watch, smooths his moustache, brushes a
sleeve or straightens his waistcoat, in turn.

<p align="center">
<img src="images/night.png" width="400" alt="The night screen: Alfred asleep in his nightcap, the dimmed clock at 23:48 and the next alarm at 07:00"> <!-- state: night -->
<img src="images/offline.png" width="400" alt="Home Assistant is not answering: Alfred on a deckchair under a beach umbrella, the card says he retries by himself and that timers and alarms work"> <!-- state: offline -->
</p>

## 🧩 The widget: markets, other cities, notes, Home Assistant's numbers

Under the cards, one widget at a time turns through what is around the house, in the order you choose from the
browser panel (below): what comes next, the weather, the shopping, stocks, indices, currencies and coins with the
day's curve, the weather of other cities in their own time, a board of notes ("write on the board that…"), Home
Assistant's sensors with their last 24 hours, the doors and windows left open and the batteries running low, what a
media player plays, who is home. Markets, other cities and sensors can be there up to four times each, every one
with its own list and name ("Crypto"). The widget takes the full height, or one line when the cards leave little
room; the weather says what comes next in a sentence ("Cloudy, rainy from 17:00") with the day's range and the next
four hours. Swipe it to turn it, tap it to open the page behind it.

<p align="center">
<img src="images/widget-quotes.png" width="400" alt="The home with the Markets widget: four rows with a name, a small curve of the day, the price and the change in green or red"> <!-- state: widget-quotes -->
<img src="images/trends.png" width="400" alt="The Markets page: a card per quote with its price, change, the day's curve and its high and low"> <!-- state: trends -->
</p>
<p align="center">
<img src="images/widget-cities.png" width="400" alt="The Other cities widget: the time in Berlin, Tokyo and Springfield, the sky and the temperature"> <!-- state: widget-cities -->
<img src="images/city.png" width="400" alt="A city's page: chips with the cities, the weather now with the local time, the next days"> <!-- state: city -->
</p>
<p align="center">
<img src="images/widget-sensors.png" width="400" alt="The Sensors widget: outdoor temperature, living room, humidity and power, each with its curve of the last 24 hours"> <!-- state: widget-sensors -->
<img src="images/widget-notes.png" width="400" alt="The Notes widget: three short notes for whoever is home"> <!-- state: widget-notes -->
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

## 🖥️ The browser panel and the remote screen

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
always wins) and keeps that device out until the switch is turned off and on again. The camera, the photos, the page of a
camera of the house (its card is sent without the picture), the memories, the conversations, the agenda, Home Assistant's own view, the update and Home Assistant link pages, the codes that let
devices in, AirPlay mirroring, an intercom call or recording and every confirmation but a new timer or alarm are never
sent nor touched (every page is classified as shown or hidden, and a page added later is hidden until it is). The
intercom's Call, Message, Tell everyone and Reply do nothing from the browser: they open the microphone of the room, so
they are for someone in it; *Listen* and *Repeat*, which only play the last message, work. **Home** from the browser
waits while someone is touching the device and never leaves Access from the browser. Switch it on only on a home
network you trust. Frames are made only while someone watches.

## 🗣️ Talk to it

Say **"Okay Alfred"**, or tap Talk: the wake word is heard on the device, and no audio leaves it before that. Your
question goes to Home Assistant's own voice pipeline (your speech-to-text, your AI agent, your voice) and Alfred
answers on the screen and out loud. "Stop" or "basta" interrupts him, and **"Okay Alfred" over his answer**, or while
he thinks, interrupts him and listens to you again (not while he says his own name, or words very like it); "repeat" says the last answer again; after a
question of his, a "no thanks" closes it.

Go straight on after his name, or stop and wait: a short sound then says that he listens (Settings > Language and
voice > **Listening sound**:
always, automatic, never). The screen always shows it at once.

If he woke up by mistake, **False alarm** next to Stop ends it and keeps that recording on the device, to train
the wake word better. Stop pressed while he is still listening after his name counts the same way.

<p align="center">
<img src="images/listening.png" width="400" alt="Alfred with a hand to his ear: I'm listening, with the Stop and False alarm buttons"> <!-- state: listening -->
<img src="images/speaking.png" width="400" alt="Alfred answering: how long do I boil eggs for"> <!-- state: speaking -->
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

### Only the nearest one answers (preview)

With more than one device within earshot, only the one that heard "Okay Alfred" best can answer. It is off by
default. To switch it on, on **each** of them, in `/etc/home-companion/home-companion.toml`:

```toml
[wake_word]
nearest_only = true
```

then `sudo systemctl restart home-companion`. The devices tell each other through Home Assistant's event bus, so each
must be linked with an administrator's account; one that is not answers by itself, as before. What the messages say:
[design.md](design.md#11-privacy).

### "Okay Alfred" over a talk radio (preview)

The voices of a talk radio cover yours. With this on, the device takes what it is playing itself out of what its
microphone hears before looking for the wake word and before sending what you say to Home Assistant. It is off by default; in `/etc/home-companion/home-companion.toml`:

```toml
[audio]
echo_filter = true
```

then `sudo systemctl restart home-companion`.

## 🏠 From room to room: the intercom

With more than one voice satellite in the house, Alfred speaks to the other rooms. A room is called by the name of its
**area** in Home Assistant (or one of the area's aliases); more nicknames go in `brain.toml` (`[intercom.names]`).

- **Tell the house**: "tell everyone dinner is ready" is said, in Alfred's voice, on every other satellite; the one
  you are speaking to stays quiet.
- **Tell a room, in your own voice**: "tell the kitchen I'll be down in five minutes" plays **your recording** there,
  after two soft notes, and the screen there says where it comes from. **Repeat** plays it again for who was far away
  or missed a word (touched while it plays, it stops). **Reply** (the button, or "reply" by voice) opens the
  microphone for the answer, which goes back the same way. "Send a message to the kitchen" opens the microphone first,
  for what you have to say.
- **Call a room**: "call the kitchen" rings there, on the screen and aloud; **Answer** (touched, or "answer") opens
  the call. One room speaks at a time: speak after the sound, and when you stop your words are played there and it is
  their turn. **Over** passes the turn at once, **Hang up** or "hang up" closes the call; two silent turns in a row
  close it too.

A message is never refused because the other device is busy. While someone talks to Alfred there, a call is on, a timer
rings or another message plays, it **waits its turn** and plays by itself as soon as the voice is free, in the order the
messages came; the sender sees that it is queued, and then that it was heard. Music, the radio and the background sounds
do not hold it back: they go down, and come back after it. A message waits five minutes at most.

You always know how it went: sent and heard, queued, nobody answers, busy (a call only), do not disturb. With do not
disturb on a message is not played: its card stays on the screen for ten minutes, with *Repeat* to hear it, and the
sender is told. You can still call a room with do not disturb on,
and in a call you hear the other room. The microphone of the other room never opens until someone there answers.

The **Intercom widget**, among the home's widgets, has it all under a finger: the other rooms, each with *Message*
(the microphone opens for it) and *Call*, *Tell everyone*, and the last message received with *Listen* and *Reply*.
Where timers and other cards leave it a single line, a tap on the line opens the same as a page, which closes with its
arrow or by itself after a minute. A message that was not played when it came waits there, still to be heard. The last
message is kept in memory only, for twelve hours at most. The rooms appear by themselves, and go when their device is
removed from Home Assistant; with no other device in the house the widget says so. It is turned off, like the others,
in Settings → Widgets.

Everything goes through Home Assistant, so the two devices may be on different networks. Any voice satellite can
hear announcements and messages; replies and calls need home-companion at both ends.

<p align="center">
<img src="images/intercom-incoming.png" width="400" alt="Call from Kitchen: Decline and Answer"> <!-- state: intercom-incoming -->
<img src="images/widget-intercom-two.png" width="400" alt="The Intercom widget: Kitchen and Living room, each with Message and Call, and Tell everyone"> <!-- state: widget-intercom-two -->
</p>

## ⏱️ Timers, alarms and reminders, on the device

Timers and alarms live **on the device**: "set a pasta timer for 10 minutes", "wake me up at 7", "what timers do I
have", "how long is left for the pasta", "cancel the timer" are reflexes, understood locally and done at once, and
they ring even with the Wi-Fi or Home Assistant down. Several timers at a time, each with its name, pause and
resume, alarms on chosen days; the last ten seconds tick and a named timer says its name when it rings. Home
Assistant sees the timers as the satellite's.

Everything can be changed by voice too (in preview): "add five minutes to the timer", "pause the pasta timer", "what
alarms do I have", "cancel the alarm at seven", "skip the next alarm", "don't wake me up tomorrow" (the day after; before
four in the morning, the next 24 hours). An alarm that repeats only skips that time: its row says so, and a touch there,
or Undo, has it ring all the same. Said over the bell, after his name, "snooze" or "another ten minutes" has it ring
again.

If nothing is understood after his name (silence, an error, Home Assistant away) the alarm is snoozed, not lost: it rings
again after the snooze minutes, and the screen says when. An answer from your AI is not enough to stop it, for it may be
answering the television: a command he knows ("stop", "what time is it"), something done in the house, or your AI told
that you are awake ("I'm awake", "turn off the alarm") is. A touch on Stop always ends it.

An alarm can wake you with **a radio station** instead of the bell (in preview): choose one of your favourites under
"Wakes you with" when you make it, or say "wake me up at seven with the radio" for the one played last. The station rises
as the bell does, and says nothing over it; if it is not heard within eight seconds, or goes silent, the bell rings
in its place, at the alarm's volume. A touch on Stop ends it; "stop", said over a station, snoozes it, for somebody on the
radio may have said it, and it rings again with the bell.

An alarm rings for up to five minutes and can be snoozed, for 5, 10 or 15 minutes as you choose. Its bell
starts soft and rises for half a minute, and it is heard also with the volume at its lowest step; the volume keys, while it rings, change the alarm alone. If you
like, a landscape comes up behind Alfred in the 15 or 30 minutes before: the stars go, the sun rises over the hills, and when the alarm rings he wakes up and takes off his nightcap. It leaves a card if
nobody stopped it, or if its time came while the device was off; after a power cut no alarm rings by a clock that is not
right yet. That an alarm or a reminder wakes a **suspended** device (Settings → Advanced → Suspend) is in preview.

**The alarm and Home Assistant** (in preview): Home Assistant is told when an alarm rings, is snoozed, stopped, skipped or missed, and which one is next: the light on with the
bell, the coffee once it is stopped, the heating half an hour before. The alarm waits for nothing and rings the same without Home
Assistant. Events and examples: [automations.md](automations.md#the-alarm).

**Good morning after the alarm** (in preview, off by default, under the alarms; it needs Alfred's AI): stop an alarm
between 4 and noon and he tells you the time, the weather, today's appointments and reminders. It also stays on a card:
touch it to read it whole. Once a day, however many alarms you have. Snooze, and it waits for the alarm you really get up with; "stop" or a touch cuts it short. If the words are not
ready within six seconds, or Home Assistant's voice cannot be reached, only the card comes. "Good morning", said to him
at any hour, asks for it, with the setting off too.

**A timer in another room** (in preview; home-companion on both devices): "set a 10 minute timer in the kitchen" runs and
rings there, as "Pasta · from Living room". If that device does not take it within five seconds (it is off, or has an
older version) the timer is set where you are, and Alfred says so, and only one of the two rings. While a
timer rings every other device shows a silent card, "A timer in Kitchen", with **Stop**: touch it, or say "Okay Alfred,
stop" while nothing sounds where you are. The room that asked for the timer reads its name too, "Kitchen: Pasta is
ringing". Alarm clocks and reminders are not shown elsewhere and cannot be stopped from there. At night, or with the
screen put to sleep on purpose, only the room that asked for the timer has the card; do not disturb hides the cards, and
so does [only its own room](#-only-its-own-room). A room without such a device has its timer where you are, and Alfred
says so.

Reminders come from your AI ("remind me to call mum at five"): Alfred keeps them on the device and, when one is
due, shows it full screen with a chime until you tap OK, or say "stop", or put it off ten minutes. **In another room**
(in preview): "remind me in the kitchen at seven to turn off the oven" shows it there, with the same OK and ten minutes
more; if nobody takes it there when it is due, it comes up where you asked for it. To get there its words pass through
Home Assistant: its administrators can read them, and its recorder keeps them in the history, as the names of the timers
for another room. To keep them out of it, in Home Assistant's `configuration.yaml`:

```yaml
recorder:
  exclude:
    event_types:
      - home_companion_intercom
```

<p align="center">
<img src="images/timers.png" width="400" alt="Timers and alarms: two timers, one paused, and two alarms with their days"> <!-- state: timers -->
<img src="images/reminder-due.png" width="400" alt="A due reminder full screen: Call mum, at 14:25, with OK and In 10 minutes"> <!-- state: reminder-due -->
</p>
<p align="center">
<img src="images/alarm-settings.png" width="400" alt="Timers and alarms: two alarms and, under them, Snooze 10 min, The sound rises slowly, Light before the alarm, Good morning after the alarm"> <!-- state: alarm-settings -->
<img src="images/sunrise.png" width="400" alt="Before the alarm: the sun rises over the hills behind Alfred, who still sleeps, at 06:50 with the alarm at 07:00"> <!-- state: sunrise-middle -->
</p>
<p align="center">
<img src="images/new-alarm-radio.png" width="400" alt="New alarm: 07:00, Monday to Friday, and under Wakes you with the bell or one of the favourite stations"> <!-- state: new-alarm-radio -->
<img src="images/good-morning-read.png" width="400" alt="Good morning: the weather, the day's appointments and reminders, read whole on the screen"> <!-- state: good-morning-read -->
</p>

## 🍳 Recipes, one step at a time (preview)

Ask "give me the recipe for mushroom risotto" and your AI writes it on the screen instead of reading it all aloud: first
the ingredients with their amounts, then one step at a time, in letters as large as the page allows, to be read from the
stove. Your AI writes the recipe: a line on every page says so, and asks to check amounts and cooking times.
It needs an AI conversation agent and `home-companion-brain`.

- **Hands in the dough**: "Okay Alfred, next step", "go back", "repeat", "show the ingredients", "close the recipe". These are
  understood on the device, without the AI, while the recipe is on the screen and for two hours after you last used it;
  "next song" is still for the music. Say it another way ("and now?"), or in another language, and your AI turns the
  page. The same with the large buttons: Back, Next, Repeat. He reads every step he shows; Stop, or his name, interrupts
  him, and a timer or an alarm does not wait for him to finish.
- **The step's timer**: where there is something to wait for, a button (or "start the timer") starts a timer with the
  recipe's name and the step's number. It is an ordinary timer: it rings on the device, also without the network, and
  the recipe is there again after it.
- **The shopping list**: tap the ingredients you are missing and they go on your first shopping list in Home Assistant, with
  the amount (with more lists than one, the page says which). If Home Assistant is away they are sent when it comes back.
- **It waits for you**: ask anything in the middle ("how much is a cup in grams?") and the recipe is still at the same
  step. The page stays on, and bright, for two hours after the last step or touch. Leave it, or restart the device,
  and a card on the home opens it again where it was; after twelve hours it goes away by itself, or ten minutes after its last step.

One recipe at a time, up to 30 ingredients and 24 steps. It is kept only on the device and is deleted when you close it.

<p align="center">
<img src="images/recipe-step.png" width="400" alt="A recipe's step in large letters, with Back, Repeat and Next under it"> <!-- state: recipe-step -->
<img src="images/recipe-ingredients.png" width="400" alt="The ingredients of the recipe with their amounts"> <!-- state: recipe-ingredients -->
</p>

## 💡 The house, with a safety net

"Turn off the kitchen light", "close the living room blind to 30%": the AI uses the device's house tool, which
finds the device by its words and checks it first. Lights and switches act at once, with a card and **Undo** that puts
back what changed (a whole room at once). Covers and valves **ask first**, out loud and on the screen: answer yes
or no by voice or with a tap; after a spoken yes you have two seconds to take it back, and the same window then
says what was done, with Undo. Locks, alarms, doors and gates are never moved by voice:
a cover named so ("Garage", "Front gate") is one, even if Home Assistant calls it a shutter.

**Without a room, it is the one Alfred is in**: "turn on the light" in the kitchen is the kitchen's. For
another room, or a device by its name, the AI has to show Alfred the words you said for it: if you did not say them,
nothing happens there. A room answers to its name, its aliases in Home Assistant and its floor ("the lights upstairs"),
so if you call the living room "the lounge", add it there as an alias. "All the lights" is the whole house, and "all but
the kitchen" leaves the kitchen as it is.

<p align="center">
<img src="images/house-ask.png" width="400" alt="Living room blind: close it? No and Yes, and the time left to answer"> <!-- state: house-ask -->
<img src="images/house-done-asked.png" width="400" alt="The same window after the yes: Living room blind, Closed, with Undo and its time"> <!-- state: house-done-asked -->
</p>

## 📅 The house, later

"At eight set the bedroom blind to 20%", "turn the light off in half an hour", "every weekday at seven open the
blinds": the same commands, at a time. A light or a switch is set at once; a cover asks for its yes **now**, with the
day and the time in the question, and at eight nobody asks anything. Alfred tells you what he will do and when, and a
card with **Cancel** says it too. Repeating is every day, every week, from Monday to Friday or at the weekend.

**Home Assistant does it**, so it works with Alfred switched off, and the list is one for all the devices in the house.
"What is planned?" tells it, and **More → Scheduled** shows it above the device's reminders: what, when, how often, the
room it was asked in, and what went wrong if something did.

- **To cancel**: "cancel the blind at eight", "cancel everything but the lamp". Alfred always asks first, saying which
  one and when ("Remove Kitchen blind, every day at 8:00?"): "yes", "cancel it" or a touch removes it, "no" or "keep it"
  leaves it. At most seven at a time (three when it takes the PIN), all of them named. Or touch **Cancel** on its row, and once more to confirm. Not from Home Assistant's text chat. On a device kept
  to [its own room](#-only-its-own-room) everybody can read the list; cancelling what reaches outside the room takes the
  PIN.
- **In Home Assistant** they are automations named "Alfred: …", yours to change or delete
  ([more](automations.md#the-commands-for-later)). One you changed there stays on the list, and is cancelled there.
- **A single one goes away once it has run.** If Home Assistant was off at that time it is not done late: a card says so.
  (If you keep the automations out of Home Assistant's logbook, and it crashes right after running one, the card can be
  wrong: the logbook is where Alfred checks.)

What it takes: the device linked to Home Assistant as an **administrator** (only they can make automations; the page
says so when it is not), and the same time zone on both. If you write `automations.yaml` by hand, read
[what happens to it](automations.md#the-commands-for-later) first.

What it does not do: more than 20 at a time, a year ahead or more, "when I come home" or "if it rains" (an automation of
yours does that), a step up or down ("a bit brighter"), and never locks, alarms, doors and gates. An hour that does not
exist because the clocks go forward that night is refused, and you are asked for another.

<p align="center">
<img src="images/scheduled.png" width="400" alt="Scheduled: two house commands, each with when it runs and Cancel, and a reminder under them"> <!-- state: scheduled -->
<img src="images/later-set.png" width="400" alt="Living room blind to 20%, tomorrow at 08:00, Monday to Friday, with Cancel"> <!-- state: later-set -->
</p>

## 🔒 Only its own room

For a device in a child's room. **Settings → Advanced → Only its own room** keeps his voice commands to the room the device is in
(its area in Home Assistant):

- what is in that room works as always: lights at once, a blind after the yes;
- **anything else in the house waits for a 4-digit PIN** typed on the screen within a minute. A spoken "yes" does
  nothing, and the PIN is never taken by voice;
- a command for later is weighed the same when you ask for it, and cancelling one that reaches outside the room needs
  the PIN;
- scenes, scripts and buttons always need the PIN, even in the room: they can act anywhere. So does a group with a
  member elsewhere, and a device without a room;
- the settings, the memories, the conversations, the agenda, Home Assistant's pages and view, and letting in a new browser are
  behind the same PIN. They lock again as soon as you leave them, with the screen off, or after two minutes without a
  touch (ten while Home Assistant is being linked or repaired);
- locks, alarms, doors and gates stay out of reach, PIN or not.

The page shows the room, asks for the PIN twice and turns it on. Turning it off, or choosing another PIN, asks for the
PIN again. It needs an AI in Home Assistant that reaches the
house **only** through Alfred's tools: when something is in the way the page says what, and **Repair** puts right what
it can. If that changes later, or the brain has not confirmed the room, the device sends no more speech to Home Assistant and
says that it takes a grown-up; the timers, the music and the other reflexes go on. The room stays the one it was turned on with, even if the device moves
to another area: turn it off and on again.

<p align="center">
<img src="images/house-ask-pin.png" width="400" alt="To turn off the kitchen light the PIN is needed: a keypad, Cancel and the time left"> <!-- state: house-ask-pin -->
<img src="images/room-lock.png" width="400" alt="Only its own room: what it does, the room of the device and Turn on"> <!-- state: room-lock -->
</p>

**Forgotten PIN**: from a terminal on the device, `sudo rm /var/lib/home-companion/room-lock.json` turns it off within
a minute. After five wrong PINs each further one waits: 1, 5, 15, then 60 minutes.

What it does **not** stop:

- your own automations started by a sentence: Home Assistant runs them before the AI ever hears it
  ([how to keep one to some devices](automations.md#sentences-and-a-device-kept-to-its-room));
- questions: "is the front door open?" is still answered;
- the tiles on the board, which are the ones you put there, and the browsers already let in;
- what Home Assistant shows as something of that room but acts elsewhere: a group of lights made in the Zigbee bridge
  looks like one light, a helper (a switch, a number, a list) or a robot vacuum goes where it goes. Give those no
  room, and they need the PIN.

A change of the AI or of the voice assistant made in Home Assistant is noticed at the next check: at start, when Home
Assistant connects again, once a day, or when that page is opened.

## 🔊 His voice and the night (preview)

The volume keys and the slider set the volume of everything, as before. **Settings → Volume → Voice** then moves Alfred's voice
alone, up to three steps under or over the rest: lower than the radio, or clearer over it. "Try it" says a sentence at that volume, with do
not disturb on too.
At 100 % there is nothing left above the music, so over it the voice cannot be louder than that. Music, sounds, the timers' bell and
the alarm do not move.

**Night limit**: in the night hours (Settings → Screen) his voice goes no louder than the level chosen, 20 to 50 %. Turning the
volume up over it, with the keys, the bar or your voice, lifts the limit until morning, and so does stopping an alarm (snoozing it
does not). Off by default, and with night mode off there is no limit. Alarms, timers and urgent cards ring as always.

<p align="center">
<img src="images/settings-volume.png" width="400" alt="Settings, Volume: the volume of everything, the voice one step over it with Try it, and the night limit at 30 %"> <!-- state: settings-volume-night -->
<img src="images/home-card-buttons.png" width="400" alt="The home with a card from an automation and its buttons to answer it"> <!-- state: home-card-buttons -->
</p>

## 🔕 The control centre and do not disturb

A pull from the top edge opens the control centre: Wi-Fi, AirPlay, the microphone, night mode, do not disturb and
the link to Home Assistant, each a tile that says how it stands; under them the volume, the brightness (by hand or
automatic) and what is playing. On a device with a camera (thinksmart-view-debian with `CAMERA=1`) a **Camera**
tile opens the camera as a mirror, framed exactly as the photo will be: **Shoot** counts 3-2-1 (Cancel meanwhile)
and takes it, and **Photos** shows the ones kept on the device (the last 20; each can be deleted). "Okay Alfred, take
a photo" opens the camera and starts the countdown once he has answered. With the lens cover closed it says so.

**Do not disturb**, from its tile or by voice ("do not disturb for an hour", "good night"), silences the cards'
sounds and the announcements; timers and alarms still ring, and in a call between rooms the other one is heard. A
bell asleep on a cushion at Alfred's feet shows it is on.

The **microphone switch** on top of the ThinkSmart View cuts the microphones in hardware; the screen shows it with
a red "Microphone off" over the clock and Alfred's lamp, and the control centre's tile says who switched it off.

<p align="center">
<img src="images/control.png" width="400" alt="The control centre: tiles for Wi-Fi, Bluetooth, AirPlay, Microphone, Night, Do not disturb and HA, the volume and brightness bars, the song that is playing"> <!-- state: control-music -->
<img src="images/dnd.png" width="400" alt="The home with do not disturb on: Do not disturb until 07:00 over the clock and a bell on a red cushion at Alfred's feet"> <!-- state: dnd -->
</p>

## 🧠 Memories, reminders and lists

What you tell Alfred to remember ("remember that the boiler is in the cellar") is kept **on the device** and tidied
at night; "forget that…" or one tap on More → Memories forgets a memory, another tap forgets everything. Alfred keeps
only standing facts said by you (never what was done today, nor dates), and a name he heard only once waits under
"To confirm" until you tap Right. Conversations are kept on the screen too, if you want them (Settings → Language
and voice → Keep conversations).

**Settings → Language and voice → Memory** (preview; on at first) turns only this off: nothing new is learned, kept or
recalled, and Home Assistant no longer receives what he knows. What was said shortly before, and not yet learned, is
not learned later either. What is stored stays on the device and is used again
when you turn it back on; More → Memories says that it is off and can still forget everything. Reminders, timers,
lists and the house work as before.

Alfred listens again by himself when his answer is a question. With **Settings → Language and voice → Conversation mode** (off by default)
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

## 🗓️ The agenda (preview)

The page **Agenda** shows the appointments of today and the six days after, from Home Assistant's calendars: a title for
each day, then the hour (or "all day"), what it is and whose calendar. It is read only and holds 40
appointments at most; when there are more, a line at the end says so. One that lasts several days is on each of them, and one
whose title the calendar keeps to itself is shown as "Busy".
It opens with a touch on the home's card of the next appointment, or by voice, with no AI: "show the calendar", "open the
calendar", "show my agenda" (Italian: "apri l'agenda", "mostra l'agenda", "fammi vedere il calendario"). What there is on a
day ("what do I have tomorrow?", "am I free on Friday evening?") is a question for your assistant, which reads the calendars
with the tool `calendar_read` of `home-companion-brain`: from today on, at most 31 days at a time. The calendars need not be
exposed to Assist. It can open the page too, for a sentence said in other words.

The calendars are the ones chosen in *Lists and calendars* (none ticked: all of them), read every ten minutes. When Home
Assistant does not answer, the page keeps the last appointments it had and says since when it has not been answering; after a restart without
Home Assistant it says that it is not answering. Nothing of the calendars is written on the device. With *Only its own room*
the page, and the notice set on it, are behind the PIN, and the assistant does not read the appointments; the home's card of the next appointment stays. The page is never shown on
the remote screen.

### An appointment by voice (preview)

"Add the dentist on Thursday at three" is for your assistant (the AI), through the tool `calendar_add` of
`home-companion-brain`. It never writes by itself: Alfred always asks first, with the weekday, the date, the hour and the
calendar in the question (*Add "Dentist" on Thursday, January 7 at 15:00 to the calendar Family?*). Yes and No are on the
screen, or said; without an answer in 45 seconds nothing is written. Once it is being
written there is no Cancel: Alfred cannot take an appointment back. On a device held to its room the question takes the
PIN instead of a yes.

- It lasts an hour, or the whole day, unless you say when it ends. An appointment cannot be in the past, more than two years
  away or longer than two weeks.
- With several calendars that can be written, and none named, the assistant asks which one. A name that is not there is never
  replaced by another calendar, and of two with the same name neither is chosen: give one another name in Home Assistant.
- The device and Home Assistant must have the same time zone, or the appointment is refused.
- When Home Assistant takes too long to answer, Alfred looks in the calendar: if the appointment is there, it was added; if not,
  the card says that it is not known, and to look at the agenda. It is never sent twice.
- It adds and nothing else: changing and deleting an appointment is done in Home Assistant.

A calendar that Home Assistant can write in is needed: Google, CalDAV, or a **Local Calendar**, which needs no account. In Home
Assistant: *Settings → Devices & services → Add integration → Local Calendar*, give it a name ("Family"), and it is there.
Calendars that are read only (holidays, a subscribed address) show on the page, and an appointment is refused.

### A notice before an appointment (preview)

At the end of the page, **Notice before**: off (as it is at first), 5, 10, 15, 30 or 60 minutes; also in the browser panel, under
the lists and calendars. A card with the hour and the title comes on the home, with the reminders' sound, and goes away with
OK or five minutes after the start. Once for each appointment, never for the all-day ones. At night the card comes alone, the
screen stays dark; with do not disturb, while an alarm rings or during a conversation there is no sound. After a restart, an
appointment that is already near gets its card without a sound. One that is moved or cancelled takes its card away.

In `settings.toml`: `agenda_notice = 10` (minutes; 0 or missing: off).

<p align="center">
<img src="images/agenda.png" width="400" alt="The agenda: today, tomorrow and the days after, each appointment with its hour and its calendar"> <!-- state: agenda -->
</p>

## 📊 Home Assistant on the screen

Your Home Assistant dashboard full screen, kept loaded in the background so it opens at once. The gold button, or
a swipe from its edge, brings you back to Alfred; "Okay Alfred" still works over it. "Show me the front door
camera", or the name of a dashboard, opens it by voice (on a device without this view, the camera has a page of its own).
When the page is still catching up after a while hidden, a
gold arc turns around the home button; if the connection to Home Assistant is lost, the button shows a cloud and
the time of the last data.

<p align="center">
<img src="images/home-assistant-3d.png" width="400" alt="A 3D floor plan of a house in Home Assistant, with its lights, covers, speaker and thermostat, and the gold home button">
<img src="images/home-assistant.png" width="400" alt="Home Assistant's dashboard on the device: weather, lights, a cover, a thermostat, with the gold home button">
</p>
<p align="center"><sub>A test Home Assistant with its demo devices.</sub></p>

## 🎚️ The board: your Home Assistant tiles

A swipe in from the right edge of the home brings in the **board**: full-screen pages of Home Assistant tiles drawn by
the device itself (no browser), 6 × 4 cells under Alfred's portrait. A tile is 1 × 1, 2 × 1, 2 × 2 or 4 × 1:
**buttons** do what the device's kind suggests (a light or a plug toggles, a scene runs, a shutter opens or closes),
**values** show a sensor with its last 24 hours, **sliders** set a brightness, a volume, a shutter's position. Shutters
and valves ask first (Ask for confirmation, on by default, can be switched off per tile); locks, alarms, garage doors
and gates are never offered, nor is a group that holds one. A tile waits for Home Assistant's real state after a tap (a slider stays where you let
it go meanwhile), and turns red if the command fails; while Home Assistant is not reachable the tiles are dimmed,
say so and do nothing. Several pages follow the finger across; back home with the arrow beside Alfred's portrait,
the home button (Home Assistant's view's, at the same place) or a swipe to the right. Empty, it says how to set it up. The same tiles also make a **custom widget** that takes its turn
on the home.

**A long press on a tile opens its device's controls** (preview), from the board and from the custom widgets: a light's
brightness, warmth and colours (only what that light can do), a fan's speed, a player's volume, previous, play and
next, a number's value with − and +, a thermostat's target and its on and off, a cover's position with Open, Stop and Close, a valve's Open and Close. Covers and
valves ask as their tiles do, except Stop while they move. Scenes, switches, buttons and sensors have no controls: there a long press is
a tap; a thermostat's tile opens its controls with a tap too. A tap outside closes them, and so do 20 seconds left alone.

A button can call another service than its kind's: **Advanced** in the panel's editor takes a service and its data
by hand (`cover.set_cover_position` with `{"position": 30}`, `light.turn_on` with a colour). It is limited to a
service of the tile's own domain, or `homeassistant.turn_on`, `turn_off`, `toggle` and `update_entity`, always on
the tile's own entity: data that names other entities is refused, and so is a script other than the tile's. A tile
whose entity's name speaks of a door, a gate or a lock is never offered, scenes and automations included; that is
the safe side, so an automation called "Light on when the door opens" is left out too.

<p align="center">
<img src="images/board.png" width="400" alt="The board on the device: lights, a fan, a shutter, a scene, a temperature with its day's curve, the power drawn and a light's slider, under Alfred's portrait">
<img src="images/board-confirm.png" width="400" alt="A tap on a shutter: Close Shutter? with No and Yes over the board">
</p>
<p align="center">
<img src="images/widget-board.png" width="400" alt="A custom widget on the home: four buttons, a temperature and a volume slider">
<img src="images/panel-board.png" width="400" alt="The board in the browser panel: the page's grid as on the device and the chosen tile's settings beside it">
</p>
<p align="center"><sub>Sample devices.</sub></p>

The tiles are chosen in the browser panel's **Board**: the grid as on the device, a tap on an empty place searches
Home Assistant's devices and proposes the kind, icon, name and confirmation; drag to move, pull a corner to resize.
Every change shows on the device at once.

## 🎵 AirPlay: music and screen mirroring

Pick the device in the AirPlay menu of an iPhone, an iPad or a Mac. **Music** shows its cover, title and artist,
can be paused and skipped from the screen or by voice, and the phone's volume slider is the device's volume; the
music goes quiet while Alfred listens, and a gramophone plays at his feet. **Screen mirroring** uses the hardware
video decoder: upright, Alfred and the controls stay at the sides; sideways, the picture fills the screen and the
controls come with a tap. On the Echo Show 5 there is the music only.

<p align="center">
<img src="images/airplay.png" width="400" alt="A phone mirrored over AirPlay: the home button and Alfred on the left, the phone in the middle, the time, the controls and the volume on the right"> <!-- state: mirror-portrait -->
<img src="images/music.png" width="400" alt="AirPlay music: the cover, the title and the artist under it, the bar with previous, pause and next, the gramophone at Alfred's feet"> <!-- state: music -->
</p>

## 🎶 Music Assistant (preview)

Switched on in **Settings → Advanced → Music Assistant** (off by default, no restart), the device is one of
[Music Assistant](https://www.music-assistant.io)'s players, alone or in a group with others, in time with them.
Music Assistant finds it by itself. The first time a server wants to play, Alfred shows its name and asks: only a
Yes touched on the screen lets it in, no answer is a no, and a server that got a no does not ask again for an hour.
The ones let in are in the same page, each with **Forget**.

It plays through the music page like AirPlay: title and artist (no cover yet), pause and skip from the screen or
by voice, softer while Alfred listens. While it plays, Music Assistant's volume is the device's. Another music that
starts here takes the device out of the group, which goes on in the other rooms.

## 📻 Internet radio

Stations come from [Radio Browser](https://www.radio-browser.info), a free, community-run directory of internet
radio stations: search them by name, country or genre on the device or in the browser panel, and keep up to 24
favourites. A **Radio widget** is among the home's widgets (before the first favourite it invites to choose a
station; it stays on the radio while it plays, with its controls inside), and the **Radio page** shows the station
and the song it sends, like AirPlay's music page. Play/pause on its bar pauses; the **stop** key at the bar's left
turns the radio off, and a radio left paused (or a station that cannot be reached) turns itself off after five
minutes. A stream that is a file, not a live station, plays once and ends. Not wanted at all: `enabled = false`
in the `[radio]` section of `/etc/home-companion/home-companion.toml` takes the radio off the screen, the widgets
and the browser panel.

Radio or music can go off by itself (in preview): 30, 60 or 90 minutes on the Radio page, or by voice, for AirPlay's and Music
Assistant's music too: "turn off the radio in half an hour", "leave the radio on" ("spegni la musica fra un'ora",
"lascia accesa la radio"). The radio fades out; what is left is on the Radio and Music pages, with a cross to cancel it.

By voice: **"radio"** right after the wake word plays the station heard last (else the first favourite); "play the
radio", "change station", "turn off the radio" (in Italian "metti la radio", "cambia stazione", "spegni la radio")
are reflexes, on the device. Anything longer goes to Home Assistant's agent, whose `radio` tool plays a station by
name ("put on Radio Example": the favourites first, else the most voted match in the directory, played but not
added to the favourites), stops it, or tells what is on. A sentence that only mentions the radio ("what is on the
radio tonight") is not a command.

**The news** (in preview): "the news", "play the news" (in Italian "le notizie", "il giornale radio", "dimmi le notizie")
play the latest bulletin of a newsroom's podcast, then the station that was on comes back; "stop" ends them, and nothing
comes back. Longer requests, and the other languages, go to Home Assistant's agent. The source is the first of the
language until another is chosen, in **News bulletin** on the Stations page or in the browser panel's Radio editor, which
also takes the address of any podcast feed (RSS) with audio the device plays (MP3, Ogg, FLAC; not `.m4a`):

| Language | Sources |
|---|---|
| English | NPR News Now (5 min), RNZ News (6 min) |
| Italian | Sky TG24 (3 min), Giornale radio RDS (2 min) |
| German | Deutschlandfunk (5 min), tagesschau in 100 Sekunden (2 min) |
| Dutch | NU.nl (2 min) |
| Japanese | NHKラジオニュース (5 min) |

A bulletin more than six hours old plays with its time, said and shown; one more than a day old does not play, and the
device says that there is no recent bulletin. Other music goes on until the bulletin is there; with none within 15
seconds, the device says that it cannot get the news. "What's in the news?" plays the bulletin; a question about one
subject ("who won the election?") the agent answers like any other. With the radio off, these phrases go to Home
Assistant.

One music at a time: the last one started, of a station, AirPlay and Music Assistant, ends the other.

<p align="center">
<img src="images/widget-radio.png" width="400" alt="The Radio widget on the home while a station plays: its name, the song, pause, stop, three favourites and the volume keys"> <!-- state: widget-radio -->
<img src="images/radio.png" width="400" alt="The Radio page: the station, the song it sends and the bar with stop, play and the volume"> <!-- state: radio -->
</p>

**Privacy**: nothing is asked of anyone until the radio is used. Then the directory sees your searches and your home's
IP address, the station's server sees your IP address while it plays, and the directory counts a click for a station
when it starts (that is how its popularity list works). The news' source sees your IP address when the news is asked for,
and so do the services its feed sends the audio through; for the sources above, all of it goes over https and nothing is
asked of an address of your home network. An address added by hand (a station, or a podcast's feed and the audio
it names), or a station's redirect, makes the device open that address, also one inside your home network; only
devices let into the browser panel can add addresses.

**Formats**: MP3, AAC, Ogg Vorbis and FLAC streams play. AAC+ (HE-AAC), Opus and HLS streams (`.m3u8`) do not:
stations the directory lists in those formats are left out of the searches, and a stream that turns out to be one
of them stops with a message.

## 🌧️ Background sounds

Twelve sounds to keep in the background, in the manner of [Blanket](https://github.com/rafaelmardojai/blanket):
rain, a storm, wind, waves, a stream, birds, a summer night, a fireplace, a coffee shop, a train, white and pink
noise. Up to four play together, each at its own level, and they work without the internet: the recordings are in
the bundle, the two noises are generated. A **Sounds widget** among the home's widgets has six of them as large
keys, *All off* and the sleep timer; it stays on the sounds while one plays. A key you tap stays where it is; the
ones playing go first the next time the widget comes on screen. The **Sounds page** has all twelve with a level each
and a timer of 30, 60 or 90 minutes that fades them out. They play along with the radio and AirPlay, go quiet while
Alfred listens and speaks, go on at night with the screen dark, and after a restart there is silence. The browser
panel sets their order (the first six are the widget's) and the level each one starts at, and shows the recordings'
credits. Not wanted at all: `enabled = false` in the `[sounds]` section of
`/etc/home-companion/home-companion.toml`.

By voice, on the device: "play the rain", "add the fireplace", "stop the rain", "turn the sounds off", "turn the
sounds off in half an hour" (in Italian "metti la pioggia", "aggiungi il camino", "togli la pioggia", "spegni i
suoni", "spegni i suoni fra mezz'ora"). Home Assistant's agent has a `sounds` tool for anything longer.

<p align="center">
<img src="images/widget-sounds.png" width="400" alt="The Sounds widget on the home: six keys, two of them playing, the sleep timer and All off"> <!-- state: widget-sounds -->
<img src="images/sounds.png" width="400" alt="The Sounds page: twelve sounds with a level each, and the timer"> <!-- state: sounds -->
</p>

## 🔗 Set up from the screen

At the first start the screen asks the language, finds Home Assistant on the network and shows a QR code: open it
with a phone logged in to Home Assistant and the device sets itself up there: the Wyoming satellite, its tools
over MCP, Alfred's agent under your AI and his voice pipeline. Nothing to type, nothing to copy.

<p align="center">
<img src="images/setup-found.png" width="400" alt="Where is Home Assistant? Found on this network: two instances to tap, with Search again and Later"> <!-- state: first-ha-found -->
<img src="images/setup-qr.png" width="400" alt="Let's link Home Assistant: a QR code and three steps, scan, allow, done"> <!-- state: setup -->
</p>

## 🎛️ The Home Assistant page

Settings → Home Assistant is where the link is looked after. Choose the AI Alfred thinks with, the speech-to-text, the
text-to-speech and the voice among those your Home Assistant has. **Model** says which model of that AI he uses and
changes it: the list is the one Home Assistant offers, with the one it recommends first. An AI that gives no list
(OpenAI: there the model is typed in Home Assistant) shows the one in use and the recommended one. Instructions, tools,
limits and web search stay as they are. **Check and repair** looks at every step of the
setup again and redoes what is missing; **Unlink** takes away what the device added to Home Assistant. A device
installed again finds its old entries there: [what it does with them, and when to remove one by
hand](../packaging/INSTALL.md).

**Assistant** (preview) says who answers on the device: Alfred, made for it, or one of the assistants you already have
in Home Assistant. With one of yours Alfred keeps his look, his sounds and what he does without Home Assistant; the AI
and the voice are your assistant's, and what the voice may do in the house is decided in Home Assistant. If its agent
lacks this device's tools (reminders, lists, the intercom) the page says so, and when the agent belongs to an AI
integration **Repair** adds them, nothing else of it changed. From then on that assistant depends on this device,
wherever you use it: if the device cannot be reached when Home Assistant starts, its conversations fail on your phone
and on the other devices too, until the device is back. Choosing another assistant, or **Unlink**, takes the tools off
again (only if it was Repair that put them there). An assistant repaired from two devices has the tools of both and
cannot tell which one you speak to: better one assistant for each. Home Assistant's built-in agent cannot take them.
Alfred's own assistant stays as it was, and choosing it again brings it back. "Only its own room" needs Alfred's own.

**AI use** shows what the conversations cost: today, this month and the last 30 days. It is an estimate from
reference prices, or the real numbers if your AI in Home Assistant is the
[OpenAI with Token & Cost Tracking](https://github.com/m0s4ik/ha-openai-usage) integration.

<p align="center">
<img src="images/ha-page.png" width="400" alt="The Home Assistant page: Intelligence, Speech-to-text, Text-to-speech and Voice with what is in use, the AI's cost today, Check and repair, Unlink"> <!-- state: ha -->
<img src="images/ai-use.png" width="400" alt="AI use: today's cost, this month's, requests and tokens, and a bar chart of the last 30 days"> <!-- state: usage-precise -->
</p>

## 🪶 Light

Written in Rust for a 2 GB device. On the ThinkSmart View the body uses ~120 MB, the reflexes ~140 MB and the
preloaded dashboard ~450 MB, on a system that uses 190 MB by itself.
