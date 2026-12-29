// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The tools for Home Assistant's AI (MCP) and the turns they come in.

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
                          minuti per la pasta' → name 'pasta'). For a clock time or a date use schedule.",
            parameters: obj(
                json!({"seconds": {"type": "integer", "description": "the duration in seconds, 1 to 86400"},
                       "name": {"type": "string", "description": "what the timer is for, a word or two as the user said it ('pasta', 'uova'); omit when not said"}}),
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
                          time that hour comes), 'weekdays', 'weekend' or 'every_day'. Not for reminders \
                          with a text (schedule) nor for durations (timer).",
            parameters: obj(
                json!({
                    "time": {"type": "string", "description": "HH:MM, 24 hours"},
                    "days": {"type": "string", "enum": ["once", "weekdays", "weekend", "every_day"]}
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
            name: "radio",
            description: "The device's internet radio. action play: a station by name ('metti Radio \
                          Example', 'play Jazz Example'): the user's favourite stations first, then \
                          the public station directory (not added to the favourites); without a name \
                          ('metti la radio', 'turn on the radio') the one heard last. action stop: \
                          the radio off. action status: what is playing and the favourites, to \
                          answer 'cosa sta suonando?'. Only when the user asked for the radio or a \
                          station; never home_control or media players for this. Say the result in \
                          a few words.",
            parameters: obj(
                json!({
                    "action": {"type": "string", "enum": ["play", "stop", "status"]},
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
        }
        v
    }

    /// The body's subscriptions, for events the tools send it (a timer).
    pub fn set_hub(&self, hub: Arc<crate::control::Hub>) {
        let _ = self.hub.set(hub);
    }

    /// One MCP tool call: (result, is an error).
    pub fn mcp_call(&self, name: &str, args: &Value) -> (Value, bool) {
        let Some(spec) = self.mcp_tools().into_iter().find(|t| t.name == name) else {
            return (json!({"error": format!("unknown tool {name}")}), true);
        };
        // The open turn's tools: a conversation made only of commands is not worth the memory.
        if let Some(t) = lock(&self.turns).open.as_mut()
            && !t.tools.contains(&spec.name)
        {
            t.tools.push(spec.name);
        }
        let session = self
            .mem()
            .session(self.cfg.memory.session_gap_minutes as i64 * 60, now())
            .unwrap_or(0);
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

    /// The turn going on (Home Assistant's transcript, until its answer).
    pub(super) fn open_turn(&self) -> Option<Turn> {
        lock(&self.turns).open.clone()
    }

    /// Whether the sentence the user just said (the open or last turn, within two minutes) has
    /// one of `words`: the writing tools run only then. Nothing heard (Home Assistant's text
    /// chat, a script): allowed, there is nothing to judge by.
    pub(super) fn asked(&self, words: &[&str]) -> bool {
        self.asked_by(|t| asked_in(t, words))
    }

    /// [`Self::asked`] with a test of its own on the user's sentence.
    pub(super) fn asked_by(&self, test: impl Fn(&str) -> bool) -> bool {
        self.asked_in_turn(|t| test(&t.text))
    }

    /// [`Self::asked`], or one of the sentences this one goes on from has them ("remind me to
    /// call Luca", "when?", "tomorrow at nine"). Only for what an answer completes: a reminder,
    /// a list, a note. What is remembered or forgotten is asked for in its own sentence.
    pub(super) fn asked_going_on(&self, words: &[&str]) -> bool {
        self.asked_in_turn(|t| {
            asked_in(&t.text, words) || t.before.iter().any(|s| asked_in(s, words))
        })
    }

    /// The turn is the one in which nobody said a thing ("…": the transcription wrote its own
    /// prompt back). No sentence names a room there, so that this one would be meant.
    pub(super) fn nobody_spoke(&self) -> bool {
        !self.asked_in_turn(|t| t.text.chars().any(char::is_alphanumeric))
    }

    pub(super) fn asked_in_turn(&self, test: impl Fn(&Turn) -> bool) -> bool {
        let t = {
            let t = lock(&self.turns);
            t.open.clone().or_else(|| t.last.clone())
        };
        match t {
            Some(t) if !t.text.is_empty() && self.now_ms() - t.at_ms < TURN_MS => test(&t),
            _ => true,
        }
    }

    /// Home Assistant's transcript of the body's conversation `id` (`turn`): it becomes the
    /// open turn, which the model's tool calls belong to. With `answers` = the id of a question
    /// still open, the whole sentence is weighed with the yes/no words of the grammar: a
    /// clear yes or no answers it (via voice_ha); anything else does not.
    pub fn turn(&self, id: u64, text: &str, answers: Option<i64>) {
        self.turn_on(id, text, answers, answers.is_some());
    }

    /// [`Self::turn`]; `follows`: the microphone opened by itself after the last answer (a
    /// question of his, conversation mode), so the user goes on from the turn before.
    pub fn turn_on(&self, id: u64, text: &str, answers: Option<i64>, follows: bool) {
        let text = sanitize(text, 500);
        let at_ms = self.now_ms();
        {
            let mut t = lock(&self.turns);
            t.seq += 1;
            let before = match &t.last {
                Some(l) if follows && at_ms - l.at_ms < TURN_MS => std::iter::once(&l.text)
                    .chain(&l.before)
                    .take(TURNS_BEFORE)
                    .cloned()
                    .collect(),
                _ => Vec::new(),
            };
            let talk = match &t.last {
                Some(l) if at_ms - l.at_ms < TURN_MS => [(true, &l.answer), (false, &l.text)]
                    .into_iter()
                    .filter(|(_, s)| !s.is_empty())
                    .map(|(his, s)| (his, s.clone()))
                    .chain(l.talk.iter().cloned())
                    .take(2 * TURNS_BEFORE)
                    .collect(),
                _ => Vec::new(),
            };
            let turn = Turn {
                seq: t.seq,
                id,
                text: text.clone(),
                before,
                talk,
                follows,
                answer: String::new(),
                answers,
                at_ms,
                tools: Vec::new(),
            };
            t.open = Some(turn.clone());
            t.last = Some(turn);
        }
        let Some(q) = answers else { return };
        let open = lock(&self.questions)
            .live
            .as_ref()
            .filter(|x| x.id == q && x.state.answerable())
            .map(|x| x.then.cancels());
        let Some(cancels) = open else { return };
        match self.answer_words(cancels).classify(&text) {
            Some(yes) => {
                let _ = self.answer(q, yes, Via::VoiceHa);
            }
            None => {
                log::info!(event = "brain_gate", gate = "not_an_answer"; "turn {id} does not answer question {q}")
            }
        }
    }

    /// Home Assistant's answer to the turn `id` (`turn.end`): the exchange is kept for the
    /// memory and the turn closes. Another turn's end changes nothing.
    pub fn turn_end(&self, id: u64, said: &str) {
        let turn = {
            let mut t = lock(&self.turns);
            if t.open.as_ref().is_some_and(|o| o.id == id) {
                t.open.take()
            } else {
                None
            }
        };
        let Some(turn) = turn else { return };
        let answer = sanitize(said, 1000);
        if let Some(last) = lock(&self.turns)
            .last
            .as_mut()
            .filter(|l| l.seq == turn.seq)
        {
            last.answer = answer.clone();
        }
        if answer.is_empty() || turn.text.is_empty() || self.now_ms() - turn.at_ms > TURN_MS {
            return;
        }
        let at = turn.at_ms / 1000;
        let gap = self.cfg.memory.session_gap_minutes as i64 * 60;
        let m = self.mem();
        let session = m.session(gap, at).unwrap_or(0);
        if let Err(e) = m.add_exchange(
            session,
            at,
            &turn.text,
            &answer,
            "home_assistant",
            &turn.tools.join(","),
            0,
            (0, 0),
        ) {
            log::warn!(event = "brain_memory"; "exchange not saved: {e}");
        }
        // "Remember that…" and the agent did not call remember: the end of the conversation
        // stores it.
        // Only when nothing else served the request: "ricordati di spegnere il forno" with
        // schedule is a reminder, not a fact.
        if collect::asks_to_remember(&turn.text)
            && !turn.tools.contains(&"remember")
            && !turn.tools.iter().any(|t| collect::is_action_tool(t))
        {
            let said: String = turn.text.chars().take(300).collect();
            let _ = m.set_meta(&format!("explicit_{session}"), &said);
        }
    }

    /// Deprecated (`heard`): a turn with an id of the brain's own that answers nothing.
    pub fn heard(&self, text: &str) {
        if sanitize(text, 500).trim().is_empty() {
            return;
        }
        let id = LEGACY_TURN | (self.now_ms() as u64 & !LEGACY_TURN);
        self.turn(id, text, None);
    }

    /// Deprecated (`said`): the end of the open turn.
    pub fn said(&self, text: &str) {
        if let Some(t) = self.open_turn() {
            self.turn_end(t.id, text);
        }
    }

    /// The yes/no words of the character's grammar in the language in use (read again when
    /// the language changes); a minimum of them when the file is missing. `cancels`: for the
    /// question whether to cancel something.
    pub(super) fn answer_words(&self, cancels: bool) -> Arc<AnswerWords> {
        let lang = self.language();
        let short = lang.split(['-', '_']).next().unwrap_or("it").to_string();
        let mut cache = lock(&self.answer_words);
        if let Some((l, w)) = cache.as_ref()
            && *l == short
        {
            return w[usize::from(cancels)].clone();
        }
        let path = Path::new(&self.cfg.character_dir).join(format!("grammar/{short}.toml"));
        let file = std::fs::read_to_string(&path).map_err(|e| e.to_string());
        let words = [false, true].map(|cancels| {
            let words = file
                .as_deref()
                .map_err(String::from)
                .and_then(|t| reflex::grammar::answer_words(t, cancels))
                .unwrap_or_else(|e| {
                    log::warn!(event = "brain_answer_words"; "{}: {e}; the built-in minimum", path.display());
                    AnswerWords::minimum()
                });
            Arc::new(words)
        });
        let w = words[usize::from(cancels)].clone();
        *cache = Some((short, words));
        w
    }

    pub(super) fn exposed(&self, fresh: bool) -> Result<Vec<crate::ha::Entity>, String> {
        self.home(fresh).map(|h| h.entities)
    }

    /// What the user just said, when it was heard (not in the text chat).
    pub(super) fn heard_now(&self) -> Option<crate::aim::Said> {
        let now = |t: &Turn| !t.text.trim().is_empty() && self.now_ms() - t.at_ms < TURN_MS;
        self.open_turn().filter(now).map(|t| crate::aim::Said {
            text: t.text,
            talk: t.talk,
            follows: t.follows,
        })
    }

    /// The actions of `home_control`'s arguments, checked with what the user said (aim.rs),
    /// before any gate.
    pub(super) fn aimed(
        &self,
        home: &crate::ha::Home,
        args: &Value,
    ) -> Result<Vec<Action>, String> {
        let own = self.satellite();
        let here = home.satellites.iter().find(|(id, _)| *id == own);
        let aim = crate::aim::Aim {
            exposed: &home.entities,
            rooms: &home.rooms,
            here: here.map_or("", |(_, area)| area),
            said: self.heard_now(),
        };
        crate::house::plan(&aim, args, &|e| self.gate_of(e) == Gate::Never)
    }

    /// The house as Home Assistant has it (up to a minute old, unless `fresh`), the rooms with
    /// brain.toml's nicknames too.
    pub(super) fn home(&self, fresh: bool) -> Result<crate::ha::Home, String> {
        let ha = self.ha().ok_or("Home Assistant is not configured")?;
        let mut cache = self.entities.lock().unwrap_or_else(|e| e.into_inner());
        if !fresh
            && let Some((at, v)) = cache.as_ref()
            && at.elapsed() < Duration::from_secs(60)
        {
            return Ok(v.clone());
        }
        let mut v = ha.home(Duration::from_secs(10))?;
        for r in &mut v.rooms {
            let nick = self.cfg.intercom.names.iter();
            let nick = nick.filter(|(room, _)| {
                r.names
                    .first()
                    .is_some_and(|n| crate::intercom::rank_same(room, n))
            });
            let more: Vec<String> = nick.flat_map(|(_, more)| more.clone()).collect();
            r.names.extend(more);
        }
        *cache = Some((Instant::now(), v.clone()));
        Ok(v)
    }

    /// What may be done with one entity: the user's choice for it, else the default gates.
    pub fn gate_of(&self, e: &crate::ha::Entity) -> Gate {
        let chosen = self
            .mem()
            .meta("gates")
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| {
                v.get(&e.entity_id)
                    .and_then(Value::as_str)
                    .and_then(gate_from)
            });
        chosen.unwrap_or_else(|| {
            self.cfg
                .safety
                .entity_gate(&e.entity_id, &e.device_class, &e.full_name())
        })
    }

    pub(super) fn home_entities(&self, area: &str, domain: &str) -> Result<Value, String> {
        let (area, domain) = (
            area.trim().to_lowercase(),
            domain.trim().trim_end_matches('.').to_lowercase(),
        );
        let all = self.exposed(false)?;
        if all.is_empty() {
            return Err("no devices are exposed to the voice assistant in Home Assistant".into());
        }
        let hits: Vec<&crate::ha::Entity> = all
            .iter()
            .filter(|e| domain.is_empty() || e.domain() == domain)
            .filter(|e| area.is_empty() || e.area.to_lowercase().contains(&area))
            .collect();
        if hits.is_empty() {
            return Err("nothing matches: try without the area or the domain".into());
        }
        // Many and no filter: an overview by area and domain first.
        if hits.len() > 60 && area.is_empty() && domain.is_empty() {
            let mut by: std::collections::BTreeMap<
                String,
                std::collections::BTreeMap<String, usize>,
            > = Default::default();
            for e in &hits {
                let a = if e.area.is_empty() {
                    "(no area)".to_string()
                } else {
                    e.area.clone()
                };
                *by.entry(a)
                    .or_default()
                    .entry(e.domain().to_string())
                    .or_default() += 1;
            }
            let lines: Vec<String> = by
                .iter()
                .map(|(a, d)| {
                    let d: Vec<String> = d.iter().map(|(k, n)| format!("{k} {n}")).collect();
                    format!("{a}: {}", d.join(", "))
                })
                .collect();
            return Ok(Value::from(external(
                &format!(
                    "{} devices. Call again with area and/or domain for the list. By area: {}",
                    hits.len(),
                    lines.join("; ")
                ),
                4000,
            )));
        }
        // One line each: id | name | area | state [attributes] | may
        let lines: Vec<String> = hits
            .iter()
            .take(120)
            .map(|e| {
                let attrs = e
                    .attributes
                    .as_object()
                    .filter(|m| !m.is_empty())
                    .map(|m| format!(" {}", Value::Object(m.clone())))
                    .unwrap_or_default();
                let class = if e.device_class.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", e.device_class)
                };
                let device = if e.device.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", e.device)
                };
                format!(
                    "{} | {}{device}{class} | {} | {}{attrs} | {}",
                    e.entity_id,
                    e.name,
                    e.area,
                    e.state,
                    self.may(e).name()
                )
            })
            .collect();
        let may = if self.room_lock().is_some() {
            "allow, confirm, pin = only with the PIN typed on the device's screen, never"
        } else {
            "allow, confirm, never"
        };
        Ok(Value::from(external(
            &format!(
                "entity_id | name [device] (class) | area | state | may ({may})\n{}",
                lines.join("\n")
            ),
            12000,
        )))
    }

    /// The one split of a command's actions by their gates ([`Brain::may`]).
    pub(super) fn sort_out(&self, actions: Vec<Action>) -> Sorted {
        let mut s = Sorted {
            allow: Vec::new(),
            confirm: Vec::new(),
            never: Vec::new(),
            needs: Needs::Yes,
        };
        for a in actions {
            match self.may(&a.entity) {
                May::Allow => s.allow.push(a),
                May::Confirm => s.confirm.push(a),
                May::Pin => {
                    s.needs = Needs::Pin;
                    s.confirm.push(a);
                }
                May::Never => s.never.push(a),
            }
        }
        s
    }

    /// `home_control`: plan → gate each action → the allowed ones at once (with Undo), the ones
    /// that need a yes in ONE question (or the state of the question they already have in this
    /// turn), the never ones named back. The result always has done, asked, refused, failed.
    /// One that needs the PIN ([`Brain::needs_pin`]) makes it a question with the PIN for all of
    /// them.
    pub(super) fn home_control(&self, args: &Value) -> Result<Value, String> {
        // With the room lock on, what is in the room now: a list a minute old may have a device
        // moved since, or a group that was not up yet and did not say what is in it.
        let home = self.home(self.room_lock().is_some())?;
        let actions = self.aimed(&home, args)?;
        let Sorted {
            allow,
            confirm,
            never,
            needs,
        } = self.sort_out(actions);
        let refused: Vec<String> = never.iter().map(|a| a.entity.full_name()).collect();
        let mut r = json!({"done": [], "asked": null, "refused": refused, "failed": []});
        if !refused.is_empty() {
            log::info!(event = "brain_gate", gate = "never", devices = refused.len(); "house command refused");
            r["note"] = json!(NEVER_NOTE);
        }
        if !confirm.is_empty()
            && let Some(known) = self.known_question(&confirm, needs, &Then::Do)
        {
            for (k, v) in known.as_object().into_iter().flatten() {
                r[k] = v.clone();
            }
            return Ok(r);
        }
        let ha = self.ha().ok_or("Home Assistant is not configured")?;
        let (mut done, mut failed) = (Vec::new(), Vec::new());
        for a in &allow {
            match self.run_control(ha, &a.entity, &a.service, &a.data, Pass::Asked) {
                Ok(()) => done.push(a.entity.full_name()),
                Err(e) => failed.push(format!("{}: {e}", a.entity.full_name())),
            }
        }
        log::info!(event = "brain_house", done = done.len(), failed = failed.len(), asked = confirm.len(), refused = never.len(); "house command");
        r["done"] = json!(done);
        r["failed"] = json!(failed);
        if !confirm.is_empty() {
            note_asked(&mut r, self.ask(confirm, needs), needs);
        }
        Ok(r)
    }
}
