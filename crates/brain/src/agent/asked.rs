// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! A yes from the user: what waits for it, how it is asked on the screen and by voice, how it is undone.

use super::*;

/// At most one question waits for an answer; answered ones run outside the lock.
#[derive(Default)]
pub(super) struct Questions {
    /// Open or Confirming.
    pub(super) live: Option<Question>,
    /// Executing: (question, started).
    run: Vec<(Question, bool)>,
    /// The last one closed (yes, no, expired): what the model sees when it calls again.
    closed: Option<Question>,
    /// Something changed since the questions' thread last looked.
    dirty: bool,
}

impl Questions {
    fn state_of(&self, id: i64) -> Option<&'static str> {
        self.live
            .iter()
            .chain(self.run.iter().map(|(q, _)| q))
            .chain(self.closed.iter())
            .find(|q| q.id == id)
            .map(|q| q.state.name())
    }

    /// `old`, no longer live, closes unanswered: another question takes its place, or the room
    /// lock changed under it. Its event.
    pub(super) fn replaced(&mut self, mut old: Question) -> Value {
        log::info!(event = "brain_gate", gate = "replaced"; "question {} replaced", old.id);
        old.state = State::Expired { via: Via::Replaced };
        let done = crate::events::confirm_done(old.id, None, Via::Replaced.name(), &[]);
        self.closed = Some(old);
        self.dirty = true;
        done
    }
}

/// `asked` of `home_control`'s result: the question, and `needs` when a yes is not enough.
fn asked_json(question: &str, id: i64, needs: Needs) -> Value {
    let mut v = json!({"question": question, "id": id});
    if let Some(n) = needs.name() {
        v["needs"] = json!(n);
    }
    v
}

/// The model's error for a question that was not asked ([`Brain::ask_then`]).
const ONE_AT_A_TIME: &str = "not asked and not done: the device is already asking the user something \
     else, and it asks one thing at a time. It tells the user itself to ask for this again: say \
     nothing";

/// The question just asked (or why it was not) in the result `r` of the tool that asked it.
pub(super) fn note_asked(r: &mut Value, asked: Result<(i64, String), String>, needs: Needs) {
    match asked {
        Ok((id, text)) => {
            r["asked"] = asked_json(&text, id, needs);
            r["say"] = json!(crate::question::SAY_NOTHING);
        }
        Err(e) => match r["failed"].as_array_mut() {
            Some(failed) => failed.push(json!(e)),
            None => r["failed"] = json!([e]),
        },
    }
}

/// A house command that went through and has a clear inverse.
#[derive(Debug, Clone)]
pub(super) struct DoneControl {
    id: i64,
    entity_id: String,
    undo_service: &'static str,
    /// The scene that holds the entity as it was before (Home Assistant's `scene.create` with
    /// `snapshot_entities`): an undo puts back brightness and colour too, not just on/off.
    /// None when the snapshot failed: the inverse service then.
    scene: Option<String>,
    at_ms: i64,
}

/// The scene of a snapshot: one of [`UNDO_KEPT`] slots, so at most that many scenes exist in Home
/// Assistant (scenes made by `scene.create` live in memory only, until it restarts). Every
/// companion of the house writes the same slots: with the room lock on they have the room's id in
/// their name, so the Undo of a locked device never plays the snapshot another device made of
/// another room.
fn undo_scene(id: i64, room: Option<&str>) -> String {
    let slot = id.rem_euclid(UNDO_KEPT as i64);
    match room {
        None => format!("{}{slot}", crate::ha::UNDO_SCENES),
        Some(r) => format!("{}{r}_{slot}", crate::ha::UNDO_SCENES),
    }
}

/// What lets a command of the house through [`Brain::run_control`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pass {
    /// Asked for (at once, or after a yes): with the room lock on only in the room; the screen
    /// gets an "Undo".
    Asked,
    /// The "Undo" itself: the same limits, and no "Undo" of its own.
    Undo,
    /// The PIN was typed for it: anywhere, without "Undo" (which needs no PIN).
    Pin,
}

/// A command's actions by what may be done with them ([`Brain::sort_out`]): the same for one
/// carried out now and one for later.
pub(super) struct Sorted {
    /// At once.
    pub(super) allow: Vec<Action>,
    /// Only after the answer `needs` (one question for all of them).
    pub(super) confirm: Vec<Action>,
    /// Never.
    pub(super) never: Vec<Action>,
    pub(super) needs: Needs,
}

/// What may be done with an entity when asked for: its gate and the room lock together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum May {
    Allow,
    Confirm,
    Pin,
    Never,
}

impl May {
    pub(super) fn name(self) -> &'static str {
        match self {
            May::Allow => "allow",
            May::Confirm => "confirm",
            May::Pin => "pin",
            May::Never => "never",
        }
    }
}

/// How long an "Undo" stays possible, and how many are kept.
const UNDO_MS: i64 = 120_000;

const UNDO_KEPT: usize = 16;

/// The service that undoes `service`, when there is a clear one.
/// The undo of a service with no inverse: only the snapshot scene can undo it.
const SNAPSHOT_ONLY: &str = "";

fn inverse(service: &str) -> Option<&'static str> {
    Some(match service {
        "turn_on" => "turn_off",
        "turn_off" => "turn_on",
        "open_cover" => "close_cover",
        "close_cover" => "open_cover",
        "toggle" => "toggle",
        _ => return None,
    })
}

/// The entity's state after `service`, when it follows from the service (`prior` = before).
fn state_after(service: &str, prior: &str) -> Option<&'static str> {
    match (service, prior) {
        ("turn_on", _) => Some("on"),
        ("turn_off", _) => Some("off"),
        ("open_cover", _) => Some("open"),
        ("close_cover", _) => Some("closed"),
        ("toggle", "on") => Some("off"),
        ("toggle", "off") => Some("on"),
        _ => None,
    }
}

impl Brain {
    pub(super) fn broadcast(&self, events: &[Value]) {
        if let Some(h) = self.hub.get() {
            h.broadcast(events);
        }
    }

    pub(super) fn next_id(&self) -> i64 {
        self.seq.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
    }

    /// The one door for answers to the question `id` (`confirm.answer`, a `turn` that answers
    /// it): it only changes the question's state and tells the body (`confirm_pending`, or
    /// `confirm_done` for a no); Home Assistant is called by [`Brain::poll_questions`], never
    /// here. The state after it ("open", "confirming", "executing", "yes", "no", "expired").
    pub fn answer(&self, id: i64, yes: bool, via: Via) -> Result<&'static str, String> {
        let now = self.now_ms();
        let mut events = Vec::new();
        let state = {
            let mut qs = lock(&self.questions);
            if let Some(q) = qs.live.as_mut().filter(|q| q.id == id) {
                let effect = q.answer(yes, via, now);
                log::info!(event = "brain_gate", gate = "answer", yes = yes, via = via.name(), effect = format!("{effect:?}").as_str(); "question {id}: answered");
                match effect {
                    Effect::Ignored => {}
                    Effect::Pending { until_ms } => {
                        events.push(crate::events::confirm_pending(id, until_ms));
                    }
                    Effect::Execute => {
                        if let Some(q) = qs.live.take() {
                            qs.run.push((q, false));
                        }
                    }
                    Effect::No => {
                        events.push(crate::events::confirm_done(
                            id,
                            Some(false),
                            via.name(),
                            &[],
                        ));
                        qs.closed = qs.live.take();
                    }
                }
                qs.dirty = true;
            }
            qs.state_of(id).ok_or("no such question")?
        };
        self.broadcast(&events);
        self.questions_cv.notify_all();
        Ok(state)
    }

    /// The questions' clock work, with the brain's clock: an open question unanswered for 30 s
    /// (45 s for an appointment, 60 s with the PIN) closes (`confirm_done`, timeout); a spoken yes whose second has passed,
    /// a yes on the screen, or the PIN, runs: each action on a fresh list of the exposed
    /// entities, only if still exposed and not "never" (`changed`, without Undo after the PIN),
    /// then one `confirm_done` with the devices that failed. No lock is held while Home Assistant
    /// works.
    pub fn poll_questions(&self) {
        let now = self.now_ms();
        let mut events = Vec::new();
        let todo: Vec<Question> = {
            let mut qs = lock(&self.questions);
            qs.dirty = false;
            if qs.live.as_ref().is_some_and(|q| q.expired(now))
                && let Some(mut q) = qs.live.take()
            {
                log::info!(event = "brain_gate", gate = "expired"; "question {} went unanswered", q.id);
                q.state = State::Expired { via: Via::Timeout };
                events.push(crate::events::confirm_done(
                    q.id,
                    None,
                    Via::Timeout.name(),
                    &[],
                ));
                qs.closed = Some(q);
            }
            if qs.live.as_mut().is_some_and(|q| q.confirm_due(now))
                && let Some(q) = qs.live.take()
            {
                qs.run.push((q, false));
            }
            qs.run
                .iter_mut()
                .filter(|(_, started)| !*started)
                .map(|(q, started)| {
                    *started = true;
                    q.clone()
                })
                .collect()
        };
        self.broadcast(&events);
        for q in todo {
            self.execute(q);
        }
    }

    /// Carries out a question answered yes (see [`Brain::poll_questions`]). Without the PIN,
    /// what needs it by now (the room lock turned on, a device moved to another room) fails.
    fn execute(&self, mut q: Question) {
        let pass = if q.unlocked() { Pass::Pin } else { Pass::Asked };
        let via = match q.state {
            State::Executing { via } => via,
            _ => Via::Screen,
        };
        let mut unsure = false;
        let failed = match (&q.then, self.ha()) {
            (Then::Do, _) => self.do_now(&q, pass),
            (Then::Schedule(timing), Some(ha)) => {
                let exposed = self.exposed(true);
                self.later_answered(ha, exposed, &q.actions, *timing, pass)
            }
            (Then::Schedule(_), None) => q.names.clone(),
            (Then::Cancel(commands), _) => self.cancel_answered(commands, &q.names, pass),
            (Then::Event(new), Some(ha)) => {
                let (failed, late) = self.event_answered(ha, new, pass);
                unsure = late;
                failed
            }
            (Then::Event(_), None) => q.names.clone(),
        };
        log::info!(event = "brain_gate", gate = "confirmed", via = via.name(), failed = failed.len(); "question {} carried out", q.id);
        let id = q.id;
        q.state = State::Yes {
            via,
            failed: failed.clone(),
        };
        q.unsure = unsure;
        {
            let mut qs = lock(&self.questions);
            qs.run.retain(|(x, _)| x.id != id);
            qs.closed = Some(q);
        }
        self.broadcast(&[if unsure {
            crate::events::confirm_unsure(id, via.name(), &failed)
        } else {
            crate::events::confirm_done(id, Some(true), via.name(), &failed)
        }]);
    }

    /// The commands of a question answered yes, now. The names of the devices that did not do it.
    fn do_now(&self, q: &Question, pass: Pass) -> Vec<String> {
        let mut failed = Vec::new();
        match (self.ha(), self.exposed(true)) {
            (Some(ha), Ok(exposed)) => {
                for a in &q.actions {
                    let name = a.entity.full_name();
                    let Some(e) = exposed.iter().find(|e| e.entity_id == a.entity.entity_id) else {
                        log::warn!(event = "brain_gate", gate = "gone"; "{} is not exposed any more", a.entity.entity_id);
                        failed.push(name);
                        continue;
                    };
                    if self.gate_of(e) == Gate::Never {
                        log::warn!(event = "brain_gate", gate = "never"; "{} became never", e.entity_id);
                        failed.push(name);
                        continue;
                    }
                    // Undo as for any house command: a yes is not a reason to lose it.
                    if let Err(err) = self.run_control(ha, e, &a.service, &a.data, pass) {
                        log::warn!(event = "brain_house", entity = e.entity_id.as_str(); "{}: {err}", a.service);
                        failed.push(name);
                    }
                }
            }
            (_, r) => {
                log::warn!(event = "brain_house"; "question {}: Home Assistant: {:?}", q.id, r.err());
                failed = q.names.clone();
            }
        }
        failed
    }

    /// When the questions next need [`Brain::poll_questions`] (ms on the brain's clock).
    pub fn next_question_deadline_ms(&self) -> Option<i64> {
        let qs = lock(&self.questions);
        if qs.run.iter().any(|(_, started)| !started) {
            return Some(self.now_ms());
        }
        qs.live.as_ref().and_then(Question::deadline)
    }

    /// Waits until a question changed (a new one, an answer) or `max` passed.
    pub fn wait_questions(&self, max: Duration) {
        let qs = lock(&self.questions);
        if qs.dirty {
            return;
        }
        let _ = self.questions_cv.wait_timeout(qs, max);
    }

    /// A new question for the actions that need a yes, or the PIN; the live one (if any) closes
    /// as replaced, never carried out. (id, text).
    pub(super) fn ask(&self, actions: Vec<Action>, needs: Needs) -> Result<(i64, String), String> {
        let lang = crate::house::Lang::of(&self.language());
        let text = match needs {
            Needs::Yes => crate::house::question_text(&actions, lang),
            Needs::Pin => crate::house::pin_text(&actions, lang),
        };
        self.ask_then(actions, needs, Then::Do, text, Vec::new())
    }

    /// [`Brain::ask`] with its words, for what the yes does; `names`: what it is about when it has
    /// no actions.
    ///
    /// Two questions of one request ("move the blind to nine": the new one, and the old one to
    /// take away) would take each other's place, and the first be lost without a word. When one
    /// of them is whether to cancel, the first stays; the second is an error to the model, and the
    /// body tells the user that it was not asked. The same while a yes waits out its seconds.
    pub(super) fn ask_then(
        &self,
        actions: Vec<Action>,
        needs: Needs,
        then: Then,
        text: String,
        names: Vec<String>,
    ) -> Result<(i64, String), String> {
        let id = self.next_id();
        let turn = self.open_turn().map(|t| t.seq);
        let mut q = Question::new(id, actions, text.clone(), self.now_ms(), turn, needs).then(then);
        q.names.extend(names);
        // What somebody has to do on a day stays out of the log.
        let logged = match q.then {
            Then::Event(_) => "an appointment".to_string(),
            _ => text.clone(),
        };
        let mut events = Vec::new();
        {
            let mut qs = lock(&self.questions);
            let in_the_way = qs.live.as_ref().is_some_and(|old| {
                (old.then.keeps_its_place() || q.then.keeps_its_place())
                    && (matches!(old.state, State::Confirming { .. })
                        || (old.turn.is_some() && old.turn == turn))
            });
            if in_the_way {
                drop(qs);
                log::info!(event = "brain_gate", gate = "not_asked"; "another question waits, not asked: {logged}");
                let question = text.trim_end_matches(['?', '.']);
                let told = crate::events::Change::NotAsked { question };
                self.broadcast(&[crate::events::later(told)]);
                return Err(ONE_AT_A_TIME.into());
            }
            if let Some(old) = qs.live.take() {
                events.push(qs.replaced(old));
            }
            events.push(crate::events::confirm(
                id,
                &q.text,
                &q.names,
                q.expires_at(),
                needs,
                &q.then,
            ));
            log::info!(event = "brain_gate", gate = needs.name().unwrap_or("confirm"), devices = q.names.len(); "question {id}: {logged}");
            qs.live = Some(q);
            qs.dirty = true;
        }
        self.broadcast(&events);
        self.questions_cv.notify_all();
        Ok((id, text))
    }

    /// The question that the open turn answered with a plain yes or no. What the model calls
    /// again in such a turn is what it had asked, also when "in half an hour" comes out a minute
    /// later than before: its clock went on.
    pub(super) fn answered(&self) -> Option<i64> {
        let id = self.open_turn()?.answers?;
        let qs = lock(&self.questions);
        qs.live
            .iter()
            .chain(qs.run.iter().map(|(q, _)| q))
            .chain(qs.closed.iter())
            .any(|q| q.id == id && !matches!(q.state, State::Open | State::Expired { .. }))
            .then_some(id)
    }

    /// The question these actions already have in this turn, as `home_control` reports it:
    /// None when there is none (a new one is asked).
    pub(super) fn known_question(
        &self,
        actions: &[Action],
        needs: Needs,
        then: &Then,
    ) -> Option<Value> {
        let key = crate::house::key_of(actions);
        let answered = self.answered();
        let same = |q: &Question| q.then == *then || (answered == Some(q.id) && q.then.near(then));
        self.known(|q, _| q.key == key && q.needs == needs && same(q))
    }

    /// The question of this turn, or that this turn answers, that is the `same` (given it and the
    /// turn's number).
    pub(super) fn known(&self, same: impl Fn(&Question, u64) -> bool) -> Option<Value> {
        let open = self.open_turn()?;
        let same_turn = |q: &Question| q.turn == Some(open.seq) || open.answers == Some(q.id);
        let qs = lock(&self.questions);
        let q = qs
            .live
            .iter()
            .chain(qs.run.iter().map(|(q, _)| q))
            .chain(qs.closed.iter())
            .find(|q| same_turn(q) && same(q, open.seq))?;
        // What a yes did: a command for later is not done, it is set.
        let (did, state) = match q.then {
            Then::Do => ("done", "done"),
            Then::Schedule(_) => ("scheduled", "set, not done: it runs at its time"),
            Then::Cancel(_) => match &q.state {
                State::Yes { failed, .. } if failed.len() == q.names.len() => {
                    ("cancelled", "not cancelled")
                }
                _ => ("cancelled", "cancelled"),
            },
            Then::Event(_) => match &q.state {
                State::Executing { .. } => ("added", "being written now"),
                State::Yes { .. } if q.unsure => ("added", "not known whether it was added"),
                State::Yes { failed, .. } if !failed.is_empty() => ("added", "not added"),
                _ => ("added", "added"),
            },
        };
        let mut r = json!({"state": match q.state.reported() {
            "done" => state,
            other => other,
        }});
        if matches!(q.state, State::Open) {
            r["asked"] = asked_json(&q.text, q.id, q.needs);
        }
        if let Some(say) = q.state.say() {
            r["say"] = json!(say);
        }
        match &q.state {
            State::Executing { .. } => r[did] = json!(q.names),
            State::Yes { failed, .. } => {
                r[did] = json!(
                    q.names
                        .iter()
                        .filter(|n| !failed.contains(n))
                        .collect::<Vec<_>>()
                );
                r["failed"] = json!(failed);
            }
            _ => {}
        }
        if let (Then::Event(new), true) = (&q.then, r.get(did).is_some()) {
            // One, true or false once it is known, and as it was written.
            match &q.state {
                State::Yes { failed, .. } if !q.unsure => r[did] = json!(failed.is_empty()),
                _ => r[did] = Value::Null,
            }
            if q.unsure {
                r["say"] = json!(
                    "Home Assistant did not answer, it may be there or not: the user should look \
                     at the agenda. Do not add it again"
                );
            }
            r["calendar"] = json!(new.calendar_name);
            r["start"] = json!(new.span.start_text());
        }
        // When it was set for: maybe not what this call says.
        if let (Then::Schedule(timing), true) = (&q.then, r.get(did).is_some()) {
            let lang = crate::house::Lang::of(&self.language());
            let now = self.now_ms() / 1000;
            r["in_words"] = json!(crate::house::when_text(timing, now, &planned::zone, lang));
        }
        log::info!(event = "brain_gate", gate = "known", state = q.state.name(); "question {} asked again", q.id);
        Some(r)
    }

    /// "Undo" on the screen for the `changed` event `id` (events.rs): the inverse service, for
    /// 2 minutes after the command, on a device that is not "never" (a confirmed blind too) and,
    /// with the room lock on, still in the room: a touch is not the PIN.
    pub fn undo_control(&self, id: i64) -> Result<(), String> {
        let d = {
            let mut v = self.done_controls.lock().unwrap_or_else(|e| e.into_inner());
            let at = self.now_ms();
            v.retain(|d| at - d.at_ms <= UNDO_MS);
            let i = v
                .iter()
                .position(|d| d.id == id)
                .ok_or("nothing to undo (too late?)")?;
            v.remove(i)
        };
        // With the room lock on, where the device is now, not up to a minute ago.
        let room = self.room_lock();
        let e = self
            .exposed(room.is_some())?
            .into_iter()
            .find(|e| e.entity_id == d.entity_id)
            .ok_or_else(|| format!("{} is not exposed any more", d.entity_id))?;
        // Undo is a touch on the screen, as deliberate as a touched Yes: fine for a device that
        // needs a yes (a blind just closed), never for one that is never controlled by voice.
        if self.gate_of(&e) == Gate::Never {
            return Err("not allowed: this device is never controlled from here".into());
        }
        // Before the snapshot's scene below, which does not go through `run_control`.
        if self.needs_pin(&e) {
            log::info!(event = "brain_gate", gate = "pin"; "undo refused: {} needs the PIN", e.entity_id);
            return Err(PIN_NOTE.into());
        }
        let ha = self.ha().ok_or("Home Assistant is not configured")?;
        // Only a snapshot of this lock's own slots (a command under way while it was turned on
        // took one of the common ones).
        let scene = d.scene.filter(|s| *s == undo_scene(d.id, room.as_deref()));
        if let Some(scene) = &scene {
            let scene_entity = format!("scene.{scene}");
            match ha.control(
                &scene_entity,
                "turn_on",
                &json!({}),
                Duration::from_secs(10),
            ) {
                Ok(()) => {
                    log::info!(event = "brain_undo", entity = d.entity_id.as_str(), how = "scene"; "undone: {} as it was", d.entity_id);
                    *self.entities.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    let id = self.next_id();
                    self.broadcast(&[crate::events::changed(
                        id,
                        &e.entity_id,
                        &e.full_name(),
                        d.undo_service,
                        state_after(d.undo_service, &e.state),
                        false,
                    )]);
                    return Ok(());
                }
                Err(err) => {
                    log::warn!(event = "brain_undo", how = "scene"; "{scene_entity}: {err}; the inverse service instead")
                }
            }
        }
        if d.undo_service == SNAPSHOT_ONLY {
            return Err("the device could not be put back as it was".into());
        }
        self.run_control(ha, &e, d.undo_service, &json!({}), Pass::Undo)
    }

    /// Runs a service on an exposed entity and tells the screen it is done (`changed`), with an
    /// "Undo" when it was asked for ([`Pass::Asked`]) and can be put back. Whatever needs the PIN
    /// runs only with it ([`Pass::Pin`]): the last check before Home Assistant.
    pub(super) fn run_control(
        &self,
        ha: &Ha,
        e: &crate::ha::Entity,
        service: &str,
        data: &Value,
        pass: Pass,
    ) -> Result<(), String> {
        if pass != Pass::Pin && self.needs_pin(e) {
            log::warn!(event = "brain_gate", gate = "pin"; "{} on {} needs the PIN", service, e.entity_id);
            return Err(PIN_NOTE.into());
        }
        let id = self.next_id();
        // A service with no inverse ("set_cover_position") is undone by the snapshot alone.
        let undo = inverse(service)
            .or(Some(SNAPSHOT_ONLY))
            .filter(|_| pass == Pass::Asked);
        // Before the command: a snapshot of the entity for the undo (brightness, colour…).
        let scene = undo.and_then(|_| {
            let scene = undo_scene(id, self.room_lock().as_deref());
            // A group: each member as it is (the group as one light would turn them all on).
            let snap = if e.members.is_empty() { vec![e.entity_id.clone()] } else { e.members.clone() };
            let data = json!({"scene_id": scene, "snapshot_entities": snap});
            let cmd = json!({"type": "call_service", "domain": "scene", "service": "create", "service_data": data});
            match ha.call(cmd, Duration::from_secs(10)) {
                Ok(_) => Some(scene),
                Err(err) => {
                    log::warn!(event = "brain_undo", how = "snapshot"; "scene.create for {}: {err}", e.entity_id);
                    None
                }
            }
        });
        // Without an inverse, no snapshot means no undo.
        let undo = undo.filter(|u| *u != SNAPSHOT_ONLY || scene.is_some());
        ha.control(&e.entity_id, service, data, Duration::from_secs(10))?;
        // The state changed: the cached list is stale.
        *self.entities.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if let Some(u) = undo {
            let mut v = self.done_controls.lock().unwrap_or_else(|e| e.into_inner());
            let at = self.now_ms();
            v.retain(|d| at - d.at_ms <= UNDO_MS);
            v.push(DoneControl {
                id,
                entity_id: e.entity_id.clone(),
                undo_service: u,
                scene,
                at_ms: at,
            });
            let extra = v.len().saturating_sub(UNDO_KEPT);
            v.drain(..extra);
        }
        self.broadcast(&[crate::events::changed(
            id,
            &e.entity_id,
            &e.full_name(),
            service,
            state_after(service, &e.state),
            undo.is_some(),
        )]);
        Ok(())
    }
}

/// Words of a request to put something on a list (Italian, English, Dutch and German, lower case;
/// a word's start is enough: "aggiung" for aggiungi, aggiungere).
pub(super) const ASK_ADD: &[&str] = &[
    "aggiung",
    "compra",
    "spesa",
    "lista",
    "metti",
    "mettere",
    "segna",
    "prend",
    "manca",
    "finit",
    "buy",
    "add",
    "list",
    "shopping",
    "put ",
    "need",
    "lijst",
    "boodschap",
    "voeg",
    "koop",
    "kopen",
    "nodig",
    "zet ",
    "liste",
    "einkauf",
    "hinzu",
    "kauf",
    "brauch",
    "setz",
];

/// … to take something off a list or tick it.
pub(super) const ASK_REMOVE: &[&str] = &[
    "togli",
    "rimuov",
    "cancell",
    "spunt",
    "comprat",
    "pres",
    "elimin",
    "lev",
    "remove",
    "delete",
    "tick",
    "bought",
    "got ",
    "off",
    "verwijder",
    "haal",
    "vink",
    "gekocht",
    "schrap",
    "streep",
    "entfern",
    "lösch",
    "streich",
    "gekauft",
    "abhak",
    "hake",
];

/// … to write on the board.
pub(super) const ASK_NOTE: &[&str] = &[
    "appunt",
    "bachec",
    "annota",
    "scrivi",
    "scrivere",
    "note",
    "board",
    "jot",
    "write down",
    "write on",
    "prikbord",
    "notitie",
    "briefje",
    "schrijf",
    "noteer",
    "pinnwand",
    "notiz",
    "zettel",
    "schreib",
    "notier",
];

/// … to be reminded of something.
pub(super) const ASK_REMIND: &[&str] = &[
    "ricord",
    "promemoria",
    "avvis",
    "rammenta",
    "dimentic",
    "remind",
    "forget",
    "alert",
    "notify",
    "tell me",
    "herinner",
    "geheugensteun",
    "seintje",
    "waarschuw",
    "laat me weten",
    "vergeten",
    "erinner",
    "vergess",
    "benachrichtig",
    "sag mir",
    "warn",
];

/// Whether `text` has one of `words` (lower case, ignoring accents' absence).
pub(super) fn asked_in(text: &str, words: &[&str]) -> bool {
    let t = text.to_lowercase();
    words.iter().any(|w| t.contains(w))
}
