# From your automations

What Home Assistant's automations and scripts can do with the device, and what the device tells them.

**More than one at home**: choose each device's **Room** on its Home Assistant page before "Set up" (the rooms are Home
Assistant's areas). The room is then in the device's name, "Alfred Kitchen": that is its `device` in the events below, and
the name of its satellite, agent and pipeline (a second one in the same room is "Alfred Kitchen 2"). A device already set up keeps its name when its room changes; only its area
in Home Assistant follows.
The features themselves are in [features.md](features.md).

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
  camera: camera.front_door   # optional: that camera's picture on the card
  quiet: true          # optional: no sound and no waking the screen
  sound: doorbell      # optional: default | doorbell | none
  urgent: true         # optional: heard, and seen, at night and with do not disturb too
  buttons:             # optional, with an id: up to three, in place of the OK
    - {id: later, label: In an hour}
```

The card plays the soft reminder sound by day and goes away with its OK. `home_companion_card_dismiss` with an `id`
takes a card away. **Without an `id` every event is a new card**: give one to what may be sent again. Words are plain and on one
line: line breaks become spaces, and `*`, `#`, `_` and backticks are left out.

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

With `camera`, somebody at the door is on the screen, also on a device without Home Assistant's view (the Echo Show):

```yaml
automation:
  - alias: Somebody rang
    triggers:
      - trigger: state
        entity_id: event.front_door_bell
        not_from: unavailable
        not_to: unavailable
    actions:
      - event: home_companion_card
        event_data:
          id: door
          title: Front door
          text: Somebody rang the bell
          icon: mdi:doorbell
          camera: camera.front_door
          seconds: 180
```

<p align="center">
<img src="images/house-camera.png" width="400" alt="The home with a card: Front door, someone rang the bell, with the door camera's picture and OK"> <!-- state: camera-card -->
<img src="images/house-camera-page.png" width="400" alt="The same camera full page, with OK"> <!-- state: camera-page -->
</p>

The newest card with a camera comes before the other cards of Home Assistant, as high as two of them, with the picture
beside its words; where the more urgent cards leave it one place it is an ordinary card. A touch opens the picture full
page, where **OK** closes the card; nothing on that page opens or unlocks anything. The picture is Home Assistant's still
(`/api/camera_proxy`), asked with the device's own link about once a second and only while it is seen: not with the
screen off, under another page, or once the card is gone. A card nobody touches stops asking after five minutes when the
screen dims, and starts again at a touch, so give it `seconds` when the camera runs on a battery. A camera that does not
answer leaves the card with its words. Pictures up to full HD, JPEG or PNG: Home Assistant is asked for one of the size on
the screen, and a larger one is not shown. They are never saved, and never sent to the browser: while the remote screen is
on, the card has its words and OK only, and the full page is covered. The same page opens by voice ("show me the front
door camera") on a device without Home Assistant's view.

With `pose`, the character takes that pose on the home for as long as the card shows, with its animation if it has a
looping one (the deck chair of `offline`), also while an announcement is said over it; not at night, and the
conversation's poses stay as they are. The settings and More pages keep their own animation. The name is either a pose
you downloaded (below), looked for first, or one of the character's own by its state name (`working`, `satisfied`,
`link`, `nod`, `offline`, `thinking`, ...: the poses in its `character.toml`). Lowercase letters, digits, `-`
and `_`; any other name, and the card shows alone.

**Settings → Advanced → Poses** downloads extra poses of the character (taking the washing out, at the barbecue): the newest
release of `[update] repo` (the updates' repository, from the root-owned configuration only) whose tag starts with
`poses-` lists them in its `poses.json` (drafts and pre-releases are skipped); a switch per pose of the character
downloads it (every file checked against its size and SHA-256) into `/var/lib/home-companion/poses/<character>/`, or
takes it away. A card then asks for it by its name. Making such a release:
[tools/make-pose-catalogue.py](../tools/make-pose-catalogue.py). The updates never take a `poses-` release for a version,
but publish it with `--latest=false` so the repository's "Latest" stays the newest home-companion, and keep it among
the newest 500 releases (the device looks through them page by page).

**`urgent: true`** is for what cannot wait (water on the floor, a freezer left open): the card comes before the others with
the alert icon, wakes the screen and plays its own three notes also at night and with do not disturb on, at the device's
volume. It calls once: sent again with the same `id` it is an update, and two urgent cards call at least a minute apart,
whoever sends them (the second one shows without a sound). While an alarm rings it only shows.
**`sound: doorbell`** plays a ding-dong instead of the reminder's sound; `none` wakes the screen without a sound. Both keep
quiet at night and with do not disturb, unless the card is `urgent`.

**`buttons`** ask for an answer. Each has an `id` (lowercase letters, digits, `-` and `_`, 40 at most) and a `label` of up to
16 characters. A touch fires `home_companion_card_action` with the card's `id` and the button's as `action`, and the card goes
once Home Assistant has it; what happens then is your automation's. For example, the washing machine that asks to be told again:

```yaml
automation:
  - alias: The laundry is done
    triggers:
      - trigger: state
        entity_id: sensor.washing_machine
        to: "done"
      - trigger: event
        event_type: home_companion_card_action
        event_data: {id: washing, action: later}
        id: later
    actions:
      - if: "{{ trigger.id == 'later' }}"
        then:
          - delay: {hours: 1}
      - event: home_companion_card
        event_data:
          id: washing
          title: Laundry
          text: The washing machine is done
          icon: mdi:washing-machine
          buttons:
            - {id: taken, label: Taken out}
            - {id: later, label: In an hour}
```

The buttons are for fingers only: no sentence touches them, and a "yes" said to Alfred is not for them. A card with
buttons has no OK, and `seconds` and `home_companion_card_dismiss` take it away as any other. If Home Assistant is away,
does not answer within five seconds or refuses (events are for administrators: the user of the QR link must be one), the
card stays, says so, and has an OK that takes it away from the screen without telling anybody; the touch is not sent
later. The buttons are back once Home Assistant is, or when the card is sent again. With `camera` they are beside the
picture: keep the labels short, one word each if there are three. Where other cards leave it one place only, a card with
buttons shows its words alone, and the buttons when there is room. On a device [kept to its
room](features.md#-only-its-own-room) the card shows without its buttons, with the OK. **Do not tie a button to a lock, an
alarm, a gate or a garage door**: whoever stands in front of the screen can touch it, and nothing asks who they are.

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
Touching the screen or moving the device (its accelerometer feels it) still wakes it, and the screen's own idle timeout still applies.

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
  device: Alfred          # the character's name; with a room, "Alfred Kitchen" (see the top of this page)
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

## The alarm

The body says what becomes of its alarms (only the alarms, not the timers) with `home_companion_alarm`:

```yaml
event_type: home_companion_alarm
event_data:
  device: Alfred          # the character's name; with a room, "Alfred Kitchen" (see the top of this page)
  state: ringing          # ringing | snoozed | stopped | skipped | missed
  time: "07:00"           # the alarm's time
  at: 1793689200          # when this happened, in seconds since 1970
  sound: bell             # only on "ringing": bell | radio
  until: 1793689800       # only on "snoozed": when it rings again
  by: touch               # only on "snoozed" and "stopped": touch | voice | stop_word | not_understood
  why: "off"              # only on "missed": off (the device was off or suspended) | unanswered (it rang to its end)
```

`stopped` comes also when a snoozed alarm is called off before it rings again. `not_understood` goes with `snoozed`:
somebody called over the bell and nothing was understood, so it rings again. `skipped` comes when the one time an alarm
was told not to ring goes by. An alarm whose device or Home Assistant is away rings the same: the events only tell.
`ringing`, `snoozed`, `stopped` and `skipped` are thrown away if Home Assistant does not come back within two minutes;
`missed` waits for it. As above, firing an event needs an administrator user.

The bedroom light with the alarm, and the coffee once it is stopped, in the morning only:

```yaml
automation:
  - alias: Light with the alarm
    triggers:
      - trigger: event
        event_type: home_companion_alarm
        event_data: {state: ringing, device: Alfred Bedroom}
    actions:
      - action: light.turn_on
        target: {entity_id: light.bedroom}
        data: {brightness_pct: 30, transition: 60}

  - alias: Coffee after the alarm
    triggers:
      - trigger: event
        event_type: home_companion_alarm
        event_data: {state: stopped, device: Alfred Bedroom}
    conditions:
      - condition: time
        after: "05:00:00"
        before: "10:00:00"
    actions:
      - action: switch.turn_on
        target: {entity_id: switch.coffee_machine}
```

`home_companion_next_alarm` says which alarm rings next: `time` and `at`, both empty (`null`) when there is none. It comes
each time the next one is another (a new alarm, one switched off, skipped, snoozed or rung) and each time the device
connects to Home Assistant. A template sensor keeps it (in `configuration.yaml`):

```yaml
template:
  - triggers:
      - trigger: event
        event_type: home_companion_next_alarm
        event_data: {device: Alfred Bedroom}
    sensor:
      - name: Next alarm
        unique_id: alfred_bedroom_next_alarm
        device_class: timestamp
        state: >-
          {{ trigger.event.data.at | as_datetime if trigger.event.data.at else none }}
```

and an automation can start before it, here the heating half an hour earlier:

```yaml
automation:
  - alias: Warm bathroom for the alarm
    triggers:
      - trigger: time
        at:
          entity_id: sensor.next_alarm
          offset: "-00:30:00"
    actions:
      - action: climate.set_temperature
        target: {entity_id: climate.bathroom}
        data: {temperature: 22}
```

## Sentences, and a device kept to its room

A sentence that starts an automation (`trigger: conversation`) is run by Home Assistant itself, before the AI and the
device's tools: [Only its own room](features.md#-only-its-own-room) never sees it, whatever it moves. Keep such an
automation away from a child's device with a condition on where the sentence was said:

```yaml
triggers:
  - trigger: conversation
    command: open the garage
conditions:
  # Not from this satellite; one that was typed (no device) passes.
  - "{{ trigger.device_id != device_id('assist_satellite.alfred_kids_room') }}"
```

## The commands for later

"At eight set the blind to 20%" becomes an automation of yours: named "Alfred: …", with an id that begins with
`home_companion_later_`. Under Settings → Automations you can rename it, move its time or delete it, and Alfred's list
follows. Change what it does and Alfred only shows its name, as one changed in Home Assistant: from then on it is yours,
and he neither cancels it nor deletes it once it has run. **More → Scheduled** on the device lists them all
([the house, later](features.md#-the-house-later)). If making one fails with "automations.yaml", this line is
missing in `configuration.yaml`:

```yaml
automation: !include automations.yaml
```

Each time Alfred makes one or deletes one, also by itself once it has run, Home Assistant writes the whole
`automations.yaml` again, as it does when you save an automation from its pages: your automations stay, the **comments
and the layout you gave that file by hand do not**. If you care about them, keep your own automations in another file
beside it:

```yaml
automation: !include automations.yaml
automation mine: !include my_automations.yaml
```

## The intercom's signals

Two companions tell each other about their messages and calls with the event `home_companion_intercom` on Home
Assistant's bus ("From room to room" in [features](features.md)). It is theirs, but an automation may listen to it, for
example to turn the music down when a room is called:

```yaml
event_type: home_companion_intercom
event_data:
  kind: ring                        # see below
  from: assist_satellite.kitchen    # the satellite that says it
  from_name: Kitchen                # its room
  to: [assist_satellite.office]     # who it is for: the others ignore it
  call: 19b1c2d3e4f-12              # the call's own id ("" for messages)
  why: ""                           # with busy and missed: dnd | busy | late
  length_ms: 4200                   # with message and talk: how long the voice is
```

`message` comes just before a recorded message is played. When it cannot be played at once `queued` tells its sender so,
and `played` when it was heard there; `missed` says that it was not (`why`: do not disturb, `late` when it waited too
long, `busy` when too many wait). A call goes `ring`, `ringing` (the other device shows it), then
`accept`, `decline` or `busy`; in it `talk` comes before each recording, `pass` is a turn in which nobody spoke,
`hangup` ends it. The recordings themselves are never in the event.

Timers use it too (in preview): `timer` asks a room for one (`seconds`, and `text`, its name), `timer_set` says it was
taken, `kept` and `timer_cancel` say whose it is. `rings` tells every room that a timer rings in `from` (`why: asked`, and its
name in `text`, only to the room that asked for it: two events then), `ring_over` that it is over, and `stop` stops it
from another room. `remind` has a room show a reminder (at first, and in the two tries that follow within seconds, `text` is its words; `remind_what` asks for them
again) and `remind_shown` says that it does. Home Assistant's recorder keeps these events: to leave them out see [Privacy](design.md#11-privacy). So "the oven timer rings" can also flash a light:

```yaml
triggers:
  - trigger: event
    event_type: home_companion_intercom
    event_data:
      kind: rings
```

To say something in a room from an automation use Home Assistant's own `assist_satellite.announce`: Alfred is a
satellite like the others.
