// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The tools offered to Home Assistant's AI over MCP, and a call to one of them.

use super::*;

impl Brain {
    /// The tools Home Assistant's conversation agent gets from Alfred (MCP): memory, reminders,
    /// the shopping list and the house with its gates. No web search: Home Assistant's agent
    /// has its own.
    pub fn mcp_tools(&self) -> Vec<ToolSpec> {
        let lists = self.ha().is_some();
        let obj = |props: Value, req: &[&str]| json!({"type": "object", "properties": props, "required": req});
        let mut v: Vec<ToolSpec> = tools()
            .into_iter()
            .filter(|t| !matches!(t.name, "home_assist" | "home_state" | "web_search"))
            .filter(|t| !self.memory_forbids(t.name))
            .filter(|t| {
                lists
                    || !matches!(
                        t.name,
                        "list_add" | "list_read" | "list_done" | "list_remove"
                    )
            })
            .collect();
        v.push(ToolSpec {
            name: "timer",
            description: "Start a countdown timer on the device for a duration from now: 'metti un timer \
                          di 10 minuti', 'tra 5 minuti', 'per un quarto d'ora'. It only rings: 'spegni la \
                          luce tra 5 minuti' is home_later. It rings on the device \
                          and shows with the other timers, by its name when it has one ('timer di 5 \
                          minuti per la pasta' → name 'pasta'). With room it runs and rings in that room instead. For a clock time or a date use schedule.",
            parameters: obj(
                json!({"seconds": {"type": "integer", "description": "the duration in seconds, 1 to 86400"},
                       "name": {"type": "string", "description": "what the timer is for, a word or two as the user said it ('pasta', 'uova'); omit when not said"},
                       "room": {"type": "string", "description": "the room to ring in, only when the user names another room ('un timer di 10 minuti in cucina' → 'cucina'); omit otherwise. When the answer says it is on this device instead, tell the user"}}),
                &["seconds"],
            ),
        });
        v.push(ToolSpec {
            name: "timer_cancel",
            description: "Stop and remove a countdown timer on the device (also one that is ringing): \
                          'togli il timer', 'interrompi il timer', 'basta timer'. Only when the user names a timer: a bare 'stop' is not this. all=false: the one \
                          set last (the only one, most of the time); all=true: every timer. Never \
                          home_control for timers.",
            parameters: obj(
                json!({"all": {"type": "boolean", "description": "every timer (default: the last one)"}}),
                &[],
            ),
        });
        if (self.hub.get()).is_some_and(|h| h.subscribers_of("timer_change") > 0) {
            v.push(ToolSpec {
                name: "timer_change",
                description: "Change a timer that is there on the device: action add ('aggiungi 5 minuti al \
                              timer della pasta', '5 more minutes') or take ('togli due minuti al timer') \
                              with seconds; pause; resume. name: as the user said it; omit it for the one \
                              that rings first. Say the result, with the time left. Never timer_cancel \
                              followed by a new timer for this.",
                parameters: obj(
                    json!({
                        "action": {"type": "string", "enum": crate::alarms::CHANGES},
                        "seconds": {"type": "integer", "minimum": 1, "maximum": 86400, "description": "with add and take"},
                        "name": {"type": "string", "description": "the timer's name, when the user said one"}
                    }),
                    &["action"],
                ),
            });
        }
        if (self.hub.get()).is_some_and(|h| h.subscribers_of("alarms") > 0) {
            v.push(ToolSpec {
                name: "alarms",
                description: "The alarms that are on the device (a new one: alarm). action list: which are \
                              on and when they ring next; cancel: the one at time ('togli la sveglia \
                              delle 7'; one that repeats only skips its next time); skip_next: the next \
                              one does not ring, once ('salta la prossima sveglia'); skip_tomorrow: all of tomorrow's do not ring \
                              ('domani non svegliarmi'); stop: what was ringing when the \
                              user began to talk is over ('sono sveglio', 'spegni la sveglia'); without \
                              it, or snooze, it rings again; snooze: what was \
                              ringing when the user began to talk rings again in minutes ('ancora 20 \
                              minuti', 'lasciami dormire un'altra mezz'ora'; without minutes, as long as \
                              usual). When two alarms may be meant, list and ask. Always say the result, \
                              with the time and the day.",
                parameters: obj(
                    json!({
                        "action": {"type": "string", "enum": crate::alarms::ACTIONS},
                        "time": {"type": "string", "description": "with cancel: HH:MM, 24 hours"},
                        "minutes": {"type": "integer", "minimum": 1, "maximum": crate::alarms::MAX_SNOOZE, "description": "with snooze"}
                    }),
                    &["action"],
                ),
            });
        }
        v.push(ToolSpec {
            name: "do_not_disturb",
            description: "Do not disturb on the device: no sounds, no announcements, a dim screen, the \
                          wake word still works. 'non disturbare', 'attiva il non disturbare per un'ora', \
                          'silenzio fino a domani', 'disattiva il non disturbare'. on=false turns it off. \
                          minutes: how long when said; omit it for the default (an hour by day, until \
                          the morning at night). Never home_control for this: it is the device's, not \
                          the house's.",
            parameters: obj(
                json!({"on": {"type": "boolean", "description": "true to turn it on, false to turn it off"},
                       "minutes": {"type": "integer", "description": "how long, when the user said it"}}),
                &["on"],
            ),
        });
        v.push(ToolSpec {
            name: "alarm",
            description: "Set an alarm clock on the device: 'svegliami alle 7', 'metti una sveglia alle \
                          14:15'. It rings on the device and shows on the home. days: '' (once, the next \
                          time that hour comes), 'weekdays', 'weekend' or 'every_day'. radio: true only when the \
                          user wants to wake with the radio ('svegliami alle 7 con la radio'). Not for reminders \
                          with a text (schedule) nor for durations (timer).",
            parameters: obj(
                json!({
                    "time": {"type": "string", "description": "HH:MM, 24 hours"},
                    "days": {"type": "string", "enum": ["once", "weekdays", "weekend", "every_day"]},
                    "radio": {"type": "boolean"}
                }),
                &["time"],
            ),
        });
        v.push(ToolSpec {
            name: "show_view",
            description: "Show something on the device's screen, in Home Assistant's view: \
                          'mostrami le telecamere', 'fammi vedere la dashboard dell'energia', \
                          'show me the front door camera'. Give path (a dashboard path starting \
                          with '/', like /lovelace/energy) or camera (a camera.* entity from \
                          home_entities). It only shows, it never changes anything.",
            parameters: obj(
                json!({
                    "path": {"type": "string", "description": "a dashboard path starting with /"},
                    "camera": {"type": "string", "description": "a camera.* entity exposed to the voice assistant"}
                }),
                &[],
            ),
        });
        v.push(ToolSpec {
            name: "take_photo",
            description: "Open the device's camera for a photo: 'fammi una foto', 'scatta una \
                          foto', 'take a picture of me'. Its screen shows the camera, then counts \
                          down 3 seconds once the conversation is over, and the user can cancel; the \
                          photo stays on the device. Say only that the camera is open (one short \
                          sentence), never that the photo was taken.",
            parameters: obj(json!({}), &[]),
        });
        v.push(ToolSpec {
            name: "recipe",
            description: "A recipe on the device's screen, one step at a time, read aloud by the \
                          device: 'dammi la ricetta del risotto', 'how do I make pancakes', 'guide me \
                          through a carbonara'. action show: write the whole recipe yourself, in the \
                          user's language, and call this once. Amounts as text ('320 g', 'a pinch'). \
                          Many short steps, each better under 150 characters, one thing to do in each, plain sentences without numbers \
                          in front. A step whose text says a time ('cook for 9-10 minutes') has them in \
                          minutes too: the device makes a timer of them. Then say only the sentence in `say`: never read out ingredients or steps. A new \
                          recipe takes the place of the one open. action next or back: the step after or \
                          before the one on the screen ('what now?', 'and then?', 'the step before'); \
                          never call show again to change step. action close: takes it off the \
                          screen. Over a limit it answers with an error: shorten and call again.",
            parameters: obj(
                json!({
                    "action": {"type": "string", "enum": ["show", "next", "back", "close"]},
                    "title": {"type": "string", "description": "with show: the dish, at most 60 characters"},
                    "servings": {"type": "string", "description": "for how many ('4 people'), at most 20 characters"},
                    "ingredients": {
                        "type": "array",
                        "description": "with show: from 1 to 30",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": {"type": "string", "description": "at most 60 characters"},
                                "amount": {"type": "string", "description": "at most 24 characters; omit when it does not matter"}
                            },
                            "required": ["name"]
                        }
                    },
                    "steps": {
                        "type": "array",
                        "description": "with show: from 1 to 24, in order",
                        "items": {
                            "type": "object",
                            "properties": {
                                "text": {"type": "string", "description": "at most 400 characters, better under 150"},
                                "minutes": {"type": "integer", "description": "for the step's timer: the minutes its text says (the lower number of a range), up to 600; 0 when it says none"}
                            },
                            "required": ["text", "minutes"]
                        }
                    }
                }),
                &["action"],
            ),
        });
        v.push(ToolSpec {
            name: "radio",
            description: "The device's internet radio. action play: a station by name ('metti Radio \
                          Example', 'play Jazz Example'): the user's favourite stations first, then \
                          the public station directory (not added to the favourites); without a name \
                          ('metti la radio', 'turn on the radio') the one heard last. action news: the latest \
                          news bulletin, spoken by a newsroom, for the news in general ('che notizie ci sono?', \
                          'the headlines'), not for a question about a subject in the news. action stop: the radio (the news too) off. action status: what is playing and the favourites, to \
                          answer 'cosa sta suonando?'. action timer: whatever music plays goes off in \
                          minutes ('spegni la radio fra 45 minuti'), 0 = it stays on. Only when the user asked for the radio, a \
                          station or the news; never home_control or media players for this. Say the result in \
                          a few words.",
            parameters: obj(
                json!({
                    "action": {"type": "string", "enum": ["play", "news", "stop", "status", "timer"]},
                    "minutes": {"type": "integer", "minimum": 0, "maximum": crate::radio::MAX_TIMER_MINUTES, "description": "with timer"},
                    "name": {"type": "string", "description": "the station's name as the user said it; omit for the last one heard"}
                }),
                &["action"],
            ),
        });
        // Only while the body's sounds listen (enabled on the device).
        if self
            .hub
            .get()
            .is_some_and(|h| h.subscribers_of("sounds") > 0)
        {
            v.push(ToolSpec {
                name: "sounds",
                description: "The device's background sounds (rain, fireplace, waves...), up to four \
                              at once: 'metti la pioggia', 'play ocean sounds', 'spegni i suoni fra \
                              mezz'ora'. action on/off: one sound; all_off; level: one sound's \
                              level 0-100; timer: all off in N minutes (0 cancels); list: what is on. \
                              Not the radio, not media players. Say the result in a few words.",
                parameters: obj(
                    json!({
                        "action": {"type": "string", "enum": ["list", "on", "off", "all_off", "level", "timer"]},
                        "sound": {"type": "string", "enum": crate::sounds::KEYS},
                        "level": {"type": "integer", "minimum": 0, "maximum": 100},
                        "minutes": {"type": "integer", "minimum": 0, "maximum": crate::sounds::MAX_TIMER_MINUTES}
                    }),
                    &["action"],
                ),
            });
        }
        if self.ha().is_some() {
            v.push(ToolSpec {
                name: "announce",
                description: "Say a short message aloud in the WHOLE house, in the assistant's voice: \
                              'avvisa casa che è pronto a tavola', 'tell everyone dinner is ready'. \
                              Plain text, one or two sentences, in the language of the house. It goes to \
                              every other satellite of the house (never this one: the user is here); \
                              rooms limits it when the user names several rooms. NOT for 'chiama il \
                              salone', 'call the kitchen' (intercom, action call) and NOT for 'di' al \
                              salone che…', 'tell the kitchen that…' (intercom, action message): never \
                              announce that you are calling. Not for reminders (schedule).",
                parameters: obj(
                    json!({
                        "message": {"type": "string", "description": "what to say, plain text, at most 200 characters"},
                        "rooms": {"type": "array", "items": {"type": "string"}, "description": "the rooms as the user said them (default: the whole house)"},
                        "as_asked": {"type": "boolean", "description": "true only when the tool asked whether to use intercom and the user does want an announcement"}
                    }),
                    &["message"],
                ),
            });
            {
                v.push(ToolSpec {
                    name: "intercom",
                    description: "Call another room, or send it the user's own voice. You CAN call: \
                                  'chiama il salone', 'chiama lo studio', 'call the kitchen' = action \
                                  call, at once, without asking what to say (the two rooms talk \
                                  directly). 'di' al salone che scendo', 'tell the office lunch is \
                                  ready' = action message: the recording of what the user just said is \
                                  sent, at once. 'manda un messaggio al salone' without its words = \
                                  action record: the microphone opens. 'rispondi' = reply: to the call \
                                  or the message that came. 'chiudi la chiamata', 'hang up' = hang_up. \
                                  Rooms of the house only, never phone numbers or people outside it.",
                    parameters: obj(
                        json!({
                            "action": {"type": "string", "enum": ["message", "record", "call", "reply", "hang_up"]},
                            "room": {"type": "string", "description": "the room as the user said it (message, record, call)"}
                        }),
                        &["action"],
                    ),
                });
            }
            v.push(ToolSpec {
                name: "home_entities",
                description: "The house: the devices and sensors the user exposed, one per line with \
                              area, state and what you may do ('allow' at once, 'confirm' only after \
                              the user says yes, 'never'). Filter by area or domain (light, cover, \
                              climate, sensor…); with many devices and no filter you get an overview \
                              by area first. Use it to answer about states and before home_control.",
                parameters: obj(
                    json!({"area": {"type": "string"}, "domain": {"type": "string"}}),
                    &[],
                ),
            });
            v.push(ToolSpec {
                name: "home_control",
                description: "Do something on a device NOW (later: home_later), at once (home_entities first is not needed): a service of its own \
                              domain (light: turn_on, turn_off, toggle with data brightness_pct; \
                              cover: open_cover, close_cover, stop_cover, set_cover_position; \
                              climate: set_temperature; media_player: media_pause, volume_set…). If \
                              the result has asked, say nothing: the device asks and \
                              hears the answer. Never locks, alarms, doors, gates or \
                              garage doors. A device they named ALWAYS goes in entity_id, its name as \
                              they said it, as well as in place_words: 'spegni la luce scrivania' = \
                              entity_id 'luce scrivania', place_words 'la luce scrivania'. A whole \
                              room or several devices: area (and domain) or entity_ids, in one call. \
                              place_words are the user's own words for the room or the device: 'spegni \
                              la luce in cucina' = area Cucina, place_words 'in cucina'. They named none ('accendi la luce') = place_words '' and \
                              domain, no area and no entity_id: this device's room is meant. 'All the \
                              lights' = area 'whole house'. Never guess a room.",
                parameters: obj(
                    json!({
                        "entity_id": {"type": "string", "description": ENTITY_ID},
                        "service": {"type": "string"},
                        "data": data_fields(),
                        "confirm_id": {"type": "integer", "description": "ignored"},
                        "place_words": {"type": "string", "description": PLACE_WORDS},
                        "area": {"type": "string", "description": AREA},
                        "except": {"type": "array", "items": {"type": "string"}, "description": EXCEPT},
                        "domain": {"type": "string", "description": "light, switch, cover… when no entity_id is given (default light)"},
                        "entity_ids": {"type": "array", "items": {"type": "string"}, "description": "several devices at once"}
                    }),
                    &["service", "place_words"],
                ),
            });
            v.push(planned::spec());
            v.push(calendars::spec());
            v.push(calendars::read_spec());
        }
        v
    }

    /// The body's subscriptions, for events the tools send it (a timer).
    pub fn set_hub(&self, hub: Arc<crate::control::Hub>) {
        let _ = self.hub.set(hub);
    }

    /// One MCP tool call: (result, is an error).
    pub fn mcp_call(&self, name: &str, args: &Value) -> (Value, bool) {
        if self.memory_forbids(name) {
            return (json!({"error": recall::MEMORY_OFF}), true);
        }
        let Some(spec) = self.mcp_tools().into_iter().find(|t| t.name == name) else {
            return (json!({"error": format!("unknown tool {name}")}), true);
        };
        // The open turn's tools: a conversation made only of commands is not worth the memory.
        if let Some(t) = lock(&self.turns).open.as_mut()
            && !t.tools.contains(&spec.name)
        {
            t.tools.push(spec.name);
        }
        // No conversation is opened for a memory that is off.
        let session = if self.memory_on() {
            self.mem()
                .session(self.cfg.memory.session_gap_minutes as i64 * 60, now())
                .unwrap_or(0)
        } else {
            0
        };
        let call = ToolCall {
            id: String::new(),
            name: name.to_string(),
            args: if args.is_object() {
                args.clone()
            } else {
                json!({})
            },
        };
        let v = self.tool(&call, Duration::from_secs(25), session);
        let err = v.get("error").is_some();
        log::info!(event = "brain_mcp", tool = name, error = err; "tool {name}");
        (v, err)
    }
}

impl Brain {
    /// FNV-1a of the tools as MCP lists them (names, descriptions, schemas).
    pub(super) fn tools_hash(&self) -> String {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for t in self.mcp_tools() {
            let one = json!([t.name, t.description, t.parameters]).to_string();
            for b in one.bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        format!("{h:016x}")
    }

    /// Home Assistant's agent has the tools: it read them, or it calls one. It reads them only when
    /// its MCP entry starts, which may have been long before this version of the brain did.
    /// Kept: the commands done without the model are for who lets its agent do them.
    pub(crate) fn tools_known(&self) {
        if self.mem().meta(direct::TOOLS_READ).is_none() {
            let _ = self.mem().set_meta(direct::TOOLS_READ, "1");
        }
    }

    /// Home Assistant read the tools (MCP `tools/list`).
    pub fn tools_listed(&self) {
        self.tools_known();
        self.tools_listed_at.store(
            crate::memory::now() as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
    }
}
