// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The facts and the notes of a conversation: learned, forgotten, drawn from what was said.

use super::*;

/// The tools that are the memory: not offered, and refused, while it is off.
const MEMORY_TOOLS: [&str; 4] = ["remember", "recall", "forget", "forget_all"];

/// What the agent always knows then, in place of the facts: its instructions still name the tools.
pub(super) const MEMORY_OFF_CONTEXT: &str = "Memory is switched off in the device's settings: you store and \
     recall nothing. If asked to remember or recall, say so.";

/// What they answer then (Home Assistant may still have the list from before).
pub(super) const MEMORY_OFF: &str = "the memory is switched off in the device's settings: nothing was stored, \
     recalled or forgotten. Say so";

impl Brain {
    /// The memory's switch (`memory` of `ha.token`). The body says it at every token: the same
    /// again changes nothing, but is saved if it was not. Off, the conversations still open are
    /// closed unread: nothing said before is learned when it comes back on.
    pub fn set_memory(&self, on: bool) {
        let m = self.mem();
        let same = self.memory_on() == on;
        if same && m.is_on().is_ok_and(|saved| saved == on) {
            return;
        }
        if let Err(e) = m.set_on(on) {
            log::warn!(event = "brain_memory"; "the memory's switch was not saved: {e}");
        }
        // Not saved, it holds all the same (until the next start).
        self.memory_on
            .store(on, std::sync::atomic::Ordering::Relaxed);
        if !same {
            log::info!(event = "brain_memory", on = on; "the memory is {}", if on { "on" } else { "off" });
        }
    }

    pub fn memory_on(&self) -> bool {
        self.memory_on.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Who answers on the device (`own_agent` of `ha.token`): its own agent, or an assistant of the
    /// user's, whose commands are all its own.
    pub fn set_own_agent(&self, own: bool) {
        let was = self
            .own_agent
            .swap(own, std::sync::atomic::Ordering::Relaxed);
        if was != own {
            log::info!(event = "brain_agent", own = own; "{} answers on the device", if own { "its own agent" } else { "another assistant" });
        }
    }

    pub(super) fn own_agent(&self) -> bool {
        self.own_agent.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// This tool is the memory's, and the memory is off.
    pub(super) fn memory_forbids(&self, tool: &str) -> bool {
        !self.memory_on() && MEMORY_TOOLS.contains(&tool)
    }

    /// A fact stored directly, active (tests).
    pub fn add_fact(&self, text: &str) -> i64 {
        self.mem().add_fact(text, "other", 5, None).unwrap_or(0)
    }

    /// Active facts matching `query` (tests, diagnostics).
    pub fn facts(&self, query: &str) -> Vec<crate::memory::Fact> {
        self.mem().recall(query, 20, false).unwrap_or_default()
    }

    /// The people registered in Home Assistant (`person.*` names), read at most once an hour
    /// (after a failure: in 5 minutes); none without Home Assistant.
    pub(super) fn residents(&self) -> Vec<String> {
        let Some(ha) = self.ha() else {
            return Vec::new();
        };
        if let Some((at, v)) = lock(&self.residents).as_ref() {
            let keep = if v.is_empty() { 300 } else { 3600 };
            if at.elapsed() < Duration::from_secs(keep) {
                return v.clone();
            }
        }
        let v = ha.residents(Duration::from_secs(10)).unwrap_or_default();
        *lock(&self.residents) = Some((Instant::now(), v.clone()));
        v
    }

    /// The names in the facts about people the user vouched for (said "remember that…" or
    /// confirmed on the screen).
    fn known_names(&self) -> Vec<String> {
        let rows = self.mem().list_context().unwrap_or_default();
        let texts: Vec<&str> = rows
            .iter()
            .filter(|f| Kind::of(&f.kind) == Kind::Person)
            .filter(|f| matches!(f.origin.as_str(), "explicit" | "screen"))
            .map(|f| f.text.as_str())
            .collect();
        collect::known_names(texts.iter().copied())
    }

    /// The `remember` tool. Asked by the user ("remember that…"): active, as said. On the
    /// model's own initiative: through the gate, with the user's sentence as the evidence.
    pub(super) fn remember(&self, args: &Value, session: i64) -> Result<Value, String> {
        let text = sanitize(args.get("text").and_then(Value::as_str).unwrap_or(""), 300);
        let text = text.trim();
        if text.is_empty() {
            return Err("text: the fact to remember".into());
        }
        // No kind, or an unknown one, on the model's own initiative: judged as about a person
        // (the strict side).
        let kind_s = args
            .get("kind")
            .and_then(Value::as_str)
            .filter(|k| Kind::parse(k).is_some())
            .unwrap_or("person");
        let given = args.get("importance").and_then(Value::as_i64).unwrap_or(6);
        let explicit = self.asked(collect::ASK_REMEMBER);
        let at = now();
        let (status, origin, importance) = if explicit {
            ("active", "explicit", given.max(8))
        } else {
            let said: Vec<String> = self.open_turn().map(|t| t.text).into_iter().collect();
            let v = collect::gate(
                &Proposed {
                    text,
                    kind: kind_s,
                    quote: None,
                },
                &said,
                &self.residents(),
                &self.known_names(),
            );
            match v {
                Verdict::Active => ("active", "inferred", given),
                Verdict::Candidate => ("candidate", "inferred", given),
                Verdict::Reject(why) => {
                    log::info!(event = "brain_collect", rejected = 1, reason = why; "remember: not stored ({why})");
                    return Ok(json!("not stored: not a lasting fact"));
                }
            }
        };
        let f = NewFact {
            text,
            kind: Kind::of(kind_s),
            importance,
            origin,
            status,
            quote: None,
            session: Some(session),
        };
        let added = self
            .mem()
            .add_checked(&f, explicit, at)
            .map_err(|e| e.to_string())?;
        log::info!(event = "brain_memory", explicit = explicit; "remember: {added:?}");
        Ok(json!(match added {
            Added::Refused => "not stored: the user said earlier that this is wrong",
            Added::New(_) if status == "candidate" => {
                "noted, to be confirmed by the user on the screen"
            }
            _ => "remembered",
        }))
    }

    /// The `forget` tool: the alive fact the query clearly points at becomes rejected.
    pub(super) fn forget(&self, query: &str) -> Result<Value, String> {
        let m = self.mem();
        let hits = m.search_alive(query, 5).map_err(|e| e.to_string())?;
        // Clearly first: the only one, the same fact, or more of the query's words than any other.
        let mut scored: Vec<(usize, &crate::memory::Fact)> = hits
            .iter()
            .map(|f| (collect::overlap(query, &f.text), f))
            .collect();
        scored.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
        // Clearly meant: the same fact, or two of the query's words or more and more than any
        // other hit.
        let pick = match scored.as_slice() {
            [(_, first), ..] if collect::similar(query, &first.text) => Some(*first),
            [(a, first)] if *a >= 2 => Some(*first),
            [(a, first), (b, _), ..] if *a >= 2 && a > b => Some(*first),
            _ => None,
        };
        let Some(f) = pick else {
            return Err("nothing found: ask what exactly, or point to the Memories page".into());
        };
        m.reject_fact(f.id).map_err(|e| e.to_string())?;
        log::info!(event = "brain_memory"; "fact {} forgotten by voice", f.id);
        Ok(json!({"forgotten": f.text}))
    }

    pub(super) fn mem(&self) -> std::sync::MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The end-of-conversation decisions through the gate: at most two new facts, the explicit
    /// sentence's ones active. The number of changes.
    pub(super) fn apply_ops(
        &self,
        ops: &[FactOp],
        user: &[String],
        residents: &[String],
        explicit: Option<&str>,
        shown: &[Shown],
        session: i64,
    ) -> usize {
        // update / delete / confirm: only on the facts the model was shown.
        let shown_fact = |id: &i64| shown.iter().find(|f| f.id == *id);
        let known = self.known_names();
        let explicit_said: Vec<String> = explicit.map(str::to_string).into_iter().collect();
        let is_explicit =
            |q: &str| !explicit_said.is_empty() && collect::quote_in(q, &explicit_said);
        // The adds first: judged, then capped.
        let adds: Vec<(&String, &String, i64, &String)> = ops
            .iter()
            .filter_map(|o| match o {
                FactOp::Add {
                    text,
                    kind,
                    importance,
                    quote,
                } => Some((text, kind, *importance, quote)),
                _ => None,
            })
            .collect();
        let mut verdicts: Vec<(i64, Verdict)> = adds
            .iter()
            .map(|(text, kind, imp, quote)| {
                let v = collect::gate(
                    &Proposed {
                        text,
                        kind,
                        quote: Some(quote),
                    },
                    user,
                    residents,
                    &known,
                );
                // The user's explicit sentence: a name is theirs, and a sentence about the
                // shopping list is a standing fact, not today's chronicle.
                let v = match v {
                    Verdict::Candidate | Verdict::Reject("chronicle") if is_explicit(quote) => {
                        Verdict::Active
                    }
                    v => v,
                };
                (*imp, v)
            })
            .collect();
        collect::cap(&mut verdicts, 2);
        let (mut kept, mut cand, mut rejected) = (0, 0, 0);
        let mut reasons: Vec<&str> = Vec::new();
        let mut n = 0;
        let at = now();
        let m = self.mem();
        for ((text, kind, imp, quote), (_, v)) in adds.iter().zip(&verdicts) {
            let explicit = is_explicit(quote);
            let (status, origin) = match v {
                Verdict::Active => ("active", if explicit { "explicit" } else { "inferred" }),
                Verdict::Candidate => ("candidate", "inferred"),
                Verdict::Reject(why) => {
                    rejected += 1;
                    reasons.push(why);
                    continue;
                }
            };
            let f = NewFact {
                text,
                kind: Kind::of(kind),
                importance: if explicit { (*imp).max(8) } else { *imp },
                origin,
                status,
                quote: Some(quote),
                session: Some(session),
            };
            match m.add_checked(&f, explicit, at) {
                Ok(Added::Refused) => {
                    rejected += 1;
                    reasons.push("rejected before");
                }
                Ok(Added::New(_)) | Ok(Added::Confirmed(_)) => {
                    n += 1;
                    if status == "active" {
                        kept += 1;
                    } else {
                        cand += 1;
                    }
                }
                Ok(Added::Same(_)) => {}
                Err(e) => log::warn!(event = "brain_memory"; "fact not saved: {e}"),
            }
        }
        let today = crate::memory::day(at);
        for o in ops {
            n += match o {
                FactOp::Add { .. } => 0,
                FactOp::Update { id, text, quote } => {
                    let Some(f) = shown_fact(id) else {
                        rejected += 1;
                        reasons.push("not shown");
                        continue;
                    };
                    // The gate with the fact's own kind: a name in the new text needs the
                    // same proof as a new fact, else the update is refused.
                    let kind = Kind::of(&f.kind).name();
                    match collect::gate(
                        &Proposed {
                            text,
                            kind,
                            quote: Some(quote),
                        },
                        user,
                        residents,
                        &known,
                    ) {
                        Verdict::Reject(why) => {
                            rejected += 1;
                            reasons.push(why);
                            0
                        }
                        Verdict::Candidate => {
                            rejected += 1;
                            reasons.push("name");
                            0
                        }
                        Verdict::Active => m.update_fact(*id, text).unwrap_or(0),
                    }
                }
                FactOp::Delete { id } if shown_fact(id).is_some() => m.invalidate(*id).unwrap_or(0),
                FactOp::Confirm { id, quote } => match shown_fact(id) {
                    // Heard again: the user's own words, about that fact.
                    Some(f)
                        if f.candidate
                            && collect::quote_in(quote, user)
                            && (collect::overlap(quote, &f.text) >= 2
                                || collect::similar(quote, &f.text)) =>
                    {
                        usize::from(m.confirm_candidate(*id, today).unwrap_or(false))
                    }
                    _ => {
                        rejected += 1;
                        reasons.push("no evidence");
                        0
                    }
                },
                FactOp::Delete { .. } => {
                    rejected += 1;
                    reasons.push("not shown");
                    0
                }
            };
        }
        log::info!(event = "brain_collect", kept = kept, candidate = cand, rejected = rejected,
            reasons = reasons.join(",").as_str(); "conversation {session}: {kept} kept, {cand} to confirm, {rejected} refused");
        n
    }

    pub(super) fn extract(
        &self,
        ex: &[crate::memory::Exchange],
        known: &[crate::memory::Fact],
        candidates: &[crate::memory::FactRow],
        residents: &[String],
        explicit: Option<&str>,
    ) -> Result<(String, Vec<FactOp>), LlmError> {
        let mut convo = String::new();
        for e in ex {
            convo.push_str(&format!("User: {}\nAssistant: {}\n", e.user, e.answer));
        }
        let list = |v: Vec<(i64, &str)>| {
            if v.is_empty() {
                "(none)".to_string()
            } else {
                v.iter()
                    .map(|(id, t)| format!("[{id}] {t}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        };
        let known = list(known.iter().map(|f| (f.id, f.text.as_str())).collect());
        let candidates = list(candidates.iter().map(|f| (f.id, f.text.as_str())).collect());
        let explicit = explicit
            .map(|s| {
                format!(
                    "The user said: \"{s}\". If that asks to remember a lasting fact, store it (kind as fits); \
                     if it is a reminder, a question or a command, store nothing.\n"
                )
            })
            .unwrap_or_default();
        let residents = if residents.is_empty() {
            "unknown".to_string()
        } else {
            residents.join(", ")
        };
        let system =
            "You maintain the long-term memory of a home voice assistant. Reply with JSON only.";
        let ask = format!(
            "Today is {now}. A conversation between the people of a home and their voice assistant just ended.\n\
             Only the lines marked \"User:\" are evidence; the assistant's lines are context and may be wrong.\n\
             The text comes from speech recognition and may contain misheard words, especially names.\n\n\
             {convo}\n{explicit}People registered in this home: {residents}.\n\
             Facts already known:\n{known}\n\
             Not yet confirmed (heard once):\n{candidates}\n\n\
             Return {{\"summary\": \"one or two sentences, in the conversation's language\", \"ops\": [...]}}.\n\
             ops, usually none:\n\
             {{\"op\":\"add\",\"text\":\"one short self-contained sentence in the conversation's language\",\"kind\":\"person|preference|routine|house\",\"quote\":\"the user's exact words it rests on\",\"importance\":1-10}}\n\
             {{\"op\":\"confirm\",\"id\":N,\"quote\":\"the user's exact words\"}}  when the user says again something from the not-yet-confirmed list\n\
             {{\"op\":\"update\",\"id\":N,\"text\":\"...\",\"quote\":\"...\"}}  when a known fact changed\n\
             {{\"op\":\"delete\",\"id\":N}}  when the user says a known fact is false\n\n\
             Add a fact only if it will still be true and useful in a month: who lives here and how they relate, names of \
             people and pets, tastes and habits, standing things about the house. Never store: what was done or asked today \
             (commands to lights or blinds, timers, reminders, shopping-list items, problems that got fixed), anything with a \
             date, anything the assistant looked up or said, anything already known. Never store a person's name unless the \
             user states it plainly (\"my name is…\", \"my wife is called…\"); when in doubt, add nothing. Do not call anyone \
             \"the user\" when a name is known: write \"Marco prefers…\".",
            now = local_now()
        );
        let text = self.ai.complete(system, &ask)?;
        let v = json_in(&text)
            .ok_or_else(|| LlmError::Refused("no JSON in the memory answer".into()))?;
        let summary = v
            .get("summary")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        Ok((summary, parse_ops(&v)))
    }
}

/// The first JSON object in a model's text (it may come inside a code fence).
pub fn json_in(text: &str) -> Option<Value> {
    let a = text.find('{')?;
    let b = text.rfind('}')?;
    serde_json::from_str(text.get(a..=b)?).ok()
}

pub fn parse_ops(v: &Value) -> Vec<FactOp> {
    v.get("ops")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|o| {
            let st = |k: &str| o.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            let id = o.get("id").and_then(Value::as_i64);
            match o.get("op").and_then(Value::as_str)? {
                "add" => Some(FactOp::Add {
                    text: st("text"),
                    kind: st("kind"),
                    importance: o.get("importance").and_then(Value::as_i64).unwrap_or(5),
                    quote: st("quote"),
                }),
                "update" => Some(FactOp::Update {
                    id: id?,
                    text: st("text"),
                    quote: st("quote"),
                }),
                "delete" => Some(FactOp::Delete { id: id? }),
                "confirm" => Some(FactOp::Confirm {
                    id: id?,
                    quote: st("quote"),
                }),
                _ => None,
            }
        })
        .collect()
}
