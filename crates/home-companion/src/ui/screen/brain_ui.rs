// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The brain on the screen: the memories, the reminders, the questions, the house's events, the undo.

use super::*;

/// The brain's `memory.list` as the "Ricordi" page shows it: what Alfred knows (in the order the
/// assistant reads it; past `shown` dimmed), what is to confirm, and how many known facts the
/// assistant finds only when asked.
pub(super) fn memory_lines(
    a: &serde_json::Value,
    date: impl Fn(i64) -> String,
) -> (Vec<MemoryLine>, Vec<MemoryLine>, usize) {
    let shown = a["shown"].as_u64().map_or(usize::MAX, |n| n as usize);
    let (mut facts, mut confirm) = (Vec::new(), Vec::new());
    for f in a["facts"].as_array().into_iter().flatten() {
        let line = MemoryLine {
            id: f["id"].as_i64().unwrap_or(0),
            text: f["text"].as_str().unwrap_or("").to_string(),
            date: date(f["updated"].as_i64().unwrap_or(0)),
            dim: false,
        };
        if f["status"] == "candidate" {
            confirm.push(line);
        } else {
            facts.push(MemoryLine {
                dim: facts.len() >= shown,
                ..line
            });
        }
    }
    let over = facts.len().saturating_sub(shown);
    (facts, confirm, over)
}

/// The note under the known facts: how many the assistant finds only when asked ("" = none).
pub(super) fn more_line(l: &Locale, over: usize) -> String {
    match over {
        0 => String::new(),
        1 => l.text("memories_more_one").to_string(),
        n => l.text("memories_more").replace("{n}", &n.to_string()),
    }
}

/// "Right" (`yes`) or "Wrong"/delete on a fact of the "Ricordi" page, for the brain.
pub(super) fn memory_answer(id: i64, yes: bool) -> serde_json::Value {
    if yes {
        json!({"cmd": "memory.confirm", "id": id})
    } else {
        json!({"cmd": "memory.delete", "id": id})
    }
}

impl<S: Screen> Ui<S> {
    /// What a touch on the memories, the notes, the questions and what was done does.
    pub(super) fn wire_brain(self: &Rc<Self>) {
        let ui = Rc::downgrade(self);
        self.screen.on_memory_delete(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.brain_do(memory_answer(id, false));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_memory_confirm(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.brain_do(memory_answer(id, true));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_memories_forget(move || {
            if let Some(ui) = ui.upgrade() {
                ui.brain_do(json!({"cmd": "memory.forget_all", "confirm": true}));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_job_cancel(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.desk.borrow_mut().reminders.retain(|r| r.0 != id);
                ui.brain_do(json!({"cmd": "jobs.cancel", "id": id}));
                ui.refresh_home();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_done_undo(move || {
            if let Some(ui) = ui.upgrade() {
                ui.undo_done();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_ask_cancel(move || {
            if let Some(ui) = ui.upgrade() {
                let now_ms = (ui.now() * 1000.0) as i64;
                let c = ui.house.borrow_mut().cancel(now_ms);
                match c {
                    house::Cancel::No(id) => {
                        log::info!(event = "house_answer", id = id, yes = false; "house: cancel = no to {id}");
                        ui.send(UiEvent::QuestionAnswer { id, yes: false });
                    }
                    house::Cancel::Later => {
                        log::info!(event = "house_cancel"; "house: cancel, undone when done");
                    }
                    house::Cancel::Undo => ui.undo_done(),
                    house::Cancel::Nothing => {}
                }
                ui.render_house();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_done_ok(move || {
            if let Some(ui) = ui.upgrade() {
                if ui.house.borrow_mut().close_popup() {
                    ui.render_house();
                }
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_ask_answered(move |yes| {
            if let Some(ui) = ui.upgrade() {
                // A tile's question (no brain's open): the body's own answer.
                if ui.house.borrow().ask.is_none() {
                    ui.board_answer(yes, "screen");
                    return;
                }
                ui.house_answered(yes);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_note_delete(move |id| {
            if let Some(ui) = ui.upgrade() {
                log::info!(event = "notes", id = id; "note {id} removed on the screen");
                ui.remove_later(Undo::Note(id));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_notice_ok(move || {
            if let Some(ui) = ui.upgrade() {
                ui.notice_done(false);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_notice_snooze(move || {
            if let Some(ui) = ui.upgrade() {
                ui.notice_done(true);
            }
        });
    }

    /// A change on the page, then the page again.
    pub(super) fn brain_do(&self, req: serde_json::Value) {
        if let Some(b) = &self.brain {
            b.send(req);
            b.ask("status");
            b.ask("memory.list");
            b.ask("jobs.list");
        }
    }

    /// The memories' page and tile; with the memory off they say that, in place of what is stored.
    pub(super) fn show_memories(&self) {
        let mut mv = self.desk.borrow().memories.clone();
        if !self.memory.get() {
            mv.off = self.locale.borrow().text("memories_off").to_string();
            if mv.present {
                mv.tile = mv.off.clone();
            }
        }
        self.screen.set_memories(&mv);
    }

    pub(super) fn refresh_memories(&self) {
        if let Some(b) = &self.brain {
            b.ask("status");
            b.ask("memory.list");
            b.ask("jobs.list");
        }
    }

    /// "Good morning": a card until its OK, in the place of the brain's own summary of today. With
    /// a sound if he does not say it.
    pub(super) fn morning_card(&self, text: String, said: bool) {
        {
            let title = self.locale.borrow().text("briefing_title").to_string();
            let mut d = self.desk.borrow_mut();
            d.reminders.retain(|r| r.1 != title);
            // Below zero: nothing to tell the brain at the OK.
            let id = d.reminders.iter().map(|r| r.0).fold(0, i64::min) - 1;
            d.reminders.push((id, title, text));
        }
        if !said && !self.desk.borrow().night_now {
            self.wake(WakeSource::Conversation);
            self.send(UiEvent::Reminder);
        }
        self.refresh_notice();
        self.refresh_home();
    }

    /// The OK on the first reminder card: acknowledged (no voice after it). False: no reminder.
    pub(super) fn ack_reminder(&self) -> bool {
        let first = self.desk.borrow_mut().reminders.first().cloned();
        let Some((id, _, _)) = first else {
            return false;
        };
        {
            let mut d = self.desk.borrow_mut();
            d.reminders.remove(0);
            if d.notice.as_ref().is_some_and(|n| n.id == id) {
                d.notice = None;
            }
        }
        self.far_reminder_done(id, false);
        if id > 0
            && let Some(b) = &self.brain
        {
            b.send(json!({"cmd": "job.ack", "id": id}));
        }
        self.refresh_notice();
        self.refresh_home();
        true
    }

    /// The full-screen reminder answered: OK (done) or "in 10 min" (the brain brings it back).
    pub(super) fn notice_done(&self, snooze: bool) {
        let Some(n) = self.desk.borrow_mut().notice.take() else {
            return;
        };
        self.desk.borrow_mut().reminders.retain(|r| r.0 != n.id);
        self.far_reminder_done(n.id, snooze);
        if n.id > 0
            && let Some(b) = &self.brain
        {
            if snooze {
                b.send(json!({"cmd": "job.snooze", "id": n.id, "minutes": NOTICE_SNOOZE_MIN}));
            } else {
                b.send(json!({"cmd": "job.ack", "id": n.id}));
            }
        }
        log::info!(event = "reminder_notice", id = n.id, snooze = snooze, shown_s = n.since.elapsed().as_secs(); "reminder: {}", if snooze { "again in 10 minutes" } else { "OK" });
        self.wake(WakeSource::Touch);
        self.refresh_notice();
        self.refresh_home();
    }

    /// A reminder full screen now (Home Assistant's view gives way to it, webview/mod.rs).
    pub fn noticing(&self) -> bool {
        self.desk.borrow().notice.is_some()
    }

    pub(super) fn refresh_notice(&self) {
        let d = self.desk.borrow();
        let l = self.locale.borrow();
        let shown = d
            .notice
            .as_ref()
            .and_then(|n| d.reminders.iter().find(|r| r.0 == n.id).map(|r| (n, r)));
        let on = shown.is_some();
        if self.notice_told.replace(on) != on {
            self.send(UiEvent::Notice(on));
        }
        match shown {
            Some((n, (_, title, text))) => {
                let when = if n.when.is_empty() {
                    String::new()
                } else {
                    l.text("notice_when").replace("{t}", &n.when)
                };
                self.screen
                    .set_notice(true, title, text, &when, l.text("notice_later"));
            }
            None => self
                .screen
                .set_notice(false, "", "", "", l.text("notice_later")),
        }
    }

    /// Settings → Advanced → Suspend: the core sets the alarm that wakes the device, and only the screen knows
    /// the reminders.
    pub(super) fn suspend(&self) {
        let now = self.now() as i64;
        let next = (self.desk.borrow().upcoming.iter())
            .map(|(at, _)| *at)
            .filter(|at| *at > now)
            .min();
        self.send(UiEvent::NextReminder(next));
        self.send(UiEvent::Suspend);
    }

    pub(super) fn poll_brain(&self) {
        let Some(b) = &self.brain else { return };
        let mut changed = false;
        let mut home = false;
        let mut events_seen = false;
        let mut notes_seen = false;
        let mut upcoming_seen: Option<Vec<(i64, String)>> = None;
        let mut agenda = None;
        let mut timers: Vec<(u64, Option<String>)> = Vec::new();
        let mut cancels: Vec<String> = Vec::new();
        let mut dnd: Option<Option<u64>> = None;
        let mut alarms: Vec<(u8, u8, u8)> = Vec::new();
        let mut house_cards: Vec<HouseEvent> = Vec::new();
        let mut elsewhere: Vec<crate::intercom::Cmd> = Vec::new();
        let mut lock_present: Option<bool> = None;
        let mut lock_replies: Vec<(String, Option<serde_json::Value>)> = Vec::new();
        let mut later_replies: Vec<(serde_json::Value, Option<serde_json::Value>)> = Vec::new();
        while let Some(m) = b.try_recv() {
            let l = self.locale.borrow();
            let name = self.character.name.clone();
            let mut d = self.desk.borrow_mut();
            let mv = &mut d.memories;
            match m {
                BrainMsg::Present(p) => {
                    house_cards.push(if p {
                        HouseEvent::Resubscribed
                    } else {
                        HouseEvent::BrainGone
                    });
                    lock_present = Some(p);
                    mv.present = p;
                    if !p {
                        mv.status = word(&l, "brain_off", &name);
                        mv.tile = mv.status.clone();
                    }
                    changed = true;
                    if p {
                        b.ask("status");
                    }
                }
                BrainMsg::Reply { cmd, answer } if cmd.starts_with("room_lock.") => {
                    lock_replies.push((cmd, answer));
                }
                BrainMsg::Reply { answer: None, .. } => {
                    mv.status = word(&l, "brain_off", &name);
                    changed = true;
                }
                BrainMsg::Reply {
                    cmd,
                    answer: Some(a),
                } => {
                    changed = true;
                    match cmd.as_str() {
                        "status" => {
                            mv.present = true;
                            let facts = a["facts"].as_i64().unwrap_or(0);
                            mv.tile_known = memories_count(&l, facts);
                            mv.tile = memories_tile(&l, &mv.tile_known, mv.confirm.len());
                            let mut lines = Vec::new();
                            if a["key"] != true {
                                lines.push(word(&l, "brain_no_key", &name));
                            } else {
                                lines.push(
                                    l.text("brain_status")
                                        .replace("{facts}", &memories_count(&l, facts))
                                        .replace("{model}", a["model"].as_str().unwrap_or("")),
                                );
                            }
                            lines.push(tidy_line(&l, &a["tidy"]));
                            mv.status = lines.join(" · ");
                        }
                        "memory.list" => {
                            let (facts, confirm, over) = memory_lines(&a, |ts| short_date(&l, ts));
                            mv.sent = if facts.is_empty() {
                                String::new()
                            } else {
                                word(&l, "memories_sent", &name)
                            };
                            mv.more = more_line(&l, over);
                            mv.facts = facts;
                            mv.confirm = confirm;
                            mv.tile = memories_tile(&l, &mv.tile_known, mv.confirm.len());
                        }
                        "jobs.list" => {
                            let mut up: Vec<(i64, String)> = a["jobs"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .map(|j| {
                                    (
                                        j["due_at"].as_i64().unwrap_or(0),
                                        j["text"].as_str().unwrap_or("").to_string(),
                                    )
                                })
                                .collect();
                            up.sort_by_key(|(at, _)| *at);
                            upcoming_seen = Some(up);
                            mv.reminders_tile = scheduled_tile(
                                &l,
                                a["jobs"].as_array().map_or(0, Vec::len)
                                    + self.scheduled.borrow().coming(),
                            );
                            mv.jobs = a["jobs"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .map(|j| {
                                    let at = j["due_at"].as_i64().unwrap_or(0);
                                    let (hm, _) = local_hm(at);
                                    (
                                        j["id"].as_i64().unwrap_or(0),
                                        format!("{} {hm}", short_date(&l, at)),
                                        j["text"].as_str().unwrap_or("").to_string(),
                                    )
                                })
                                .collect();
                        }
                        _ => {}
                    }
                }
                BrainMsg::Timer(secs, name) => {
                    log::info!(event = "brain_timer", seconds = secs, name = name.as_deref().unwrap_or(""); "timer from the brain: {secs} s");
                    timers.push((secs, name));
                }
                BrainMsg::TimerCancel(all) => {
                    // The one set last: local timers count up ("local-3" after "local-2").
                    let n = |id: &str| {
                        id.rsplit('-')
                            .next()
                            .and_then(|x| x.parse::<u64>().ok())
                            .unwrap_or(0)
                    };
                    let mut ids: Vec<String> = d.timers.iter().map(|t| t.id.clone()).collect();
                    ids.sort_by_key(|id| n(id));
                    if !all {
                        ids = ids.pop().into_iter().collect();
                    }
                    log::info!(event = "brain_timer_cancel", all = all; "timer cancel from the brain: {ids:?}");
                    cancels.extend(ids);
                }
                BrainMsg::Dnd(on) => {
                    // As the reflex: a length when said, else an hour by day or the morning.
                    let now = now_unix() as i64;
                    let until = on.map(|minutes| match minutes {
                        Some(m) => now as u64 + m.min(24 * 60) * 60,
                        None => crate::core::dnd_default_until(
                            now,
                            crate::core::local_seconds_of_day(now),
                        ),
                    });
                    log::info!(event = "brain_dnd", on = until.is_some(); "do not disturb from the brain");
                    dnd = Some(until);
                }
                BrainMsg::Alarm(h, m, days) => {
                    log::info!(event = "brain_alarm"; "alarm from the brain: {h:02}:{m:02}");
                    alarms.push((h, m, days));
                }
                BrainMsg::Changed(c) => {
                    let word = |k: &str| {
                        let w = l.text(k);
                        (w != k).then(|| w.to_string())
                    };
                    let line = house::done_line(&c.name, c.state.as_deref(), &c.service, &word);
                    // What somebody has to do on a day stays out of the log.
                    let logged = match c.service.as_str() {
                        "create_event" => "an appointment written",
                        _ => line.as_str(),
                    };
                    log::info!(event = "house_done", id = c.id, entity = c.entity_id.as_str(), undo = c.undo; "house: {logged}");
                    house_cards.push(HouseEvent::Done(c.id, line, c.undo));
                }
                BrainMsg::SentenceDone(conv) => house_cards.push(HouseEvent::SentenceDone(conv)),
                BrainMsg::Confirm {
                    id,
                    text,
                    names,
                    expires_at,
                    needs_pin,
                    later,
                    cancels,
                    undo,
                } => {
                    // Its words are in the brain's log, but for an appointment's.
                    log::info!(event = "house_confirm", id = id, needs_pin = needs_pin; "house: asks question {id}");
                    house_cards.push(HouseEvent::Ask(
                        id, text, names, expires_at, needs_pin, later, cancels, undo,
                    ));
                }
                BrainMsg::ConfirmPending { id, until_ms } => {
                    log::info!(event = "house_confirm_pending", id = id; "house: yes to {id} received");
                    house_cards.push(HouseEvent::Pending(id, until_ms));
                }
                BrainMsg::ConfirmDone {
                    id,
                    yes,
                    via,
                    failed,
                    unsure,
                } => {
                    log::info!(event = "house_confirm_done", id = id, answered = yes.is_some(), via = via.as_str(); "house: question {id} over");
                    // Without its name: a long one would leave no room for what to do.
                    let failed = if unsure {
                        vec![l.text("agenda_unsure").to_string()]
                    } else {
                        failed
                            .iter()
                            .map(|n| l.text("house_failed").replace("{name}", n))
                            .collect()
                    };
                    house_cards.push(HouseEvent::AskOver(id, yes, via, failed));
                }
                BrainMsg::Later(e) => house_cards.push(HouseEvent::Later(e)),
                BrainMsg::LaterReply { req, answer } => later_replies.push((req, answer)),
                BrainMsg::ShowView(v) => house_cards.push(HouseEvent::View(v)),
                BrainMsg::ShowAgenda => house_cards.push(HouseEvent::Agenda),
                BrainMsg::TakePhoto => house_cards.push(HouseEvent::Photo),
                BrainMsg::Recipe(r) => house_cards.push(HouseEvent::Recipe(r)),
                BrainMsg::Notes(notes) => {
                    *self.board.borrow_mut() = notes;
                    notes_seen = true;
                    changed = true;
                }
                BrainMsg::Upcoming(items) => {
                    d.memories.events = event_rows(&items, &l, now_unix() as i64);
                    d.events = items;
                    changed = true;
                    events_seen = true;
                }
                BrainMsg::Agenda { items, more } => agenda = Some((items, more)),
                // For another room: the core has it shown there, or the brain sends it again.
                BrainMsg::Notify(v) if v["to"].is_array() => {
                    elsewhere.extend(crate::intercom::parse_reminder(&v));
                }
                BrainMsg::Notify(v) => {
                    let id = v["id"].as_i64().unwrap_or(0);
                    let kind = v["kind"].as_str().unwrap_or("reminder");
                    let title = match kind {
                        "briefing" => l.text("briefing_title").to_string(),
                        "missed" => l.text("reminders_missed").to_string(),
                        _ if v["late"] == true => l.text("reminder_late").to_string(),
                        _ => l.text("reminder_title").to_string(),
                    };
                    let text = v["text"].as_str().unwrap_or("").to_string();
                    if id == 0 || !d.reminders.iter().any(|r| r.0 == id) {
                        log::info!(event = "reminder_card", id = id, kind = kind; "reminder card");
                        d.reminders.push((id, title, text));
                        home = true;
                        // A reminder due now (not the morning summary, not a replay of an old
                        // one): full screen, by day only.
                        let due = v["due_at"].as_i64().unwrap_or(0);
                        let fresh = (now_unix() as i64 - due).abs() < 15 * 60;
                        if kind == "reminder"
                            && id > 0
                            && fresh
                            && !d.night_now
                            && d.notice.is_none()
                        {
                            d.notice = Some(Notice {
                                id,
                                since: Instant::now(),
                                when: local_hm(due).0,
                                sounded: Instant::now(),
                            });
                        }
                    }
                }
            }
        }
        if changed {
            self.show_memories();
        }
        for (cmd, answer) in lock_replies {
            self.room_lock_reply(&cmd, answer.as_ref());
        }
        if let Some(p) = lock_present {
            self.room_lock_brain(p);
            self.later_brain(p);
            self.agenda_brain(p);
        }
        for c in elsewhere {
            self.send(UiEvent::Intercom(c));
        }
        for (secs, name) in timers {
            self.send(UiEvent::TimerStart(secs, name));
        }
        for id in cancels {
            self.send(UiEvent::TimerCancel(id));
        }
        if let Some(until) = dnd {
            self.send(UiEvent::DoNotDisturb(until));
        }
        for (h, m, days) in alarms {
            self.send(UiEvent::AlarmSave(
                h,
                m,
                days,
                crate::core::AlarmSound::Bell,
            ));
        }
        if events_seen && !home {
            self.refresh_home();
        }
        if let Some((items, more)) = agenda {
            self.agenda_read(items, more);
        }
        if notes_seen {
            self.refresh_notes();
            if !home {
                self.refresh_home();
            }
        }
        for e in house_cards {
            self.house_event(e);
        }
        for (req, answer) in later_replies {
            self.later_reply(&req, answer.as_ref());
        }
        if let Some(up) = upcoming_seen {
            let differs = self.desk.borrow().upcoming != up;
            if differs {
                self.desk.borrow_mut().upcoming = up;
                if !home {
                    self.refresh_home();
                }
            }
        }
        if home {
            // The card shows with a soft wake (never the bell); at night only the card.
            if !self.desk.borrow().night_now {
                self.wake(WakeSource::Conversation);
                self.send(UiEvent::Reminder);
            }
            self.refresh_notice();
            self.refresh_home();
        }
    }

    /// A house event of the brain on the screen.
    fn house_event(&self, e: HouseEvent) {
        let now = Instant::now();
        match e {
            HouseEvent::Done(id, line, undo) => {
                // One sound and one bow for a group (one command per light).
                if !self.house.borrow_mut().changed(id, line, undo, now) {
                    self.send(UiEvent::HouseDone);
                    self.motion.borrow_mut().seq.done(now);
                }
                // Cancel was touched while it was being carried out: put it back now.
                if self.house.borrow_mut().take_undo_now() {
                    self.undo_done();
                    return;
                }
                // The card is seen: a soft wake (not the screen asleep by "spegni lo schermo"
                // just before, nor the night's, that the touch is for).
                self.wake(WakeSource::Conversation);
            }
            HouseEvent::SentenceDone(conv) => self.send(UiEvent::SentenceDone(conv)),
            HouseEvent::Ask(id, text, names, expires_at, needs_pin, later, cancels, undo) => {
                if !self.house.borrow_mut().confirm(
                    id,
                    text,
                    names,
                    expires_at,
                    needs_pin,
                    self.now(),
                ) {
                    log::info!(event = "house_confirm", id = id; "house: question {id} over already");
                    return;
                }
                if later {
                    self.house.borrow_mut().takes_long(id);
                }
                if cancels {
                    self.house.borrow_mut().cancels(id);
                }
                if !undo {
                    self.house.borrow_mut().for_good(id);
                }
                // The question needs the screen, whatever it was doing.
                self.motion.borrow_mut().awake.end_sleep();
                self.wake(WakeSource::Conversation);
                self.screen.set_control_open(false);
            }
            HouseEvent::Pending(id, until_ms) => {
                if self.house.borrow_mut().pending(id, until_ms) {
                    self.send(UiEvent::QuestionPending(id, until_ms.max(0) as u64));
                }
            }
            HouseEvent::AskOver(id, yes, via, failed) => {
                self.house
                    .borrow_mut()
                    .confirm_done(id, yes, &via, failed, now);
            }
            HouseEvent::Later(e) => {
                self.later_event(e);
                return;
            }
            HouseEvent::Resubscribed => self.house.borrow_mut().clear_question(),
            HouseEvent::BrainGone => self.house.borrow_mut().brain_gone(),
            HouseEvent::View(v) => {
                self.show_view(v);
                return;
            }
            HouseEvent::Recipe(r) => {
                self.recipe_event(r);
                return;
            }
            HouseEvent::Agenda => {
                if let Some(me) = self.this.borrow().upgrade() {
                    me.open_page("agenda");
                }
                return;
            }
            HouseEvent::Photo => {
                if let Some(me) = self.this.borrow().upgrade() {
                    me.open_camera(true);
                }
                return;
            }
        }
        self.render_house();
    }

    /// Home Assistant's view at what the brain asked (a dashboard, a camera). Without a view a
    /// camera has its own page (house_camera_ui.rs).
    pub(super) fn show_view(&self, v: brain_link::View) {
        if !self.ha_linked.get() {
            log::info!(event = "show_view", shown = false; "brain: {v:?} not shown: not linked to Home Assistant");
            return;
        }
        if !super::super::webview::present() && matches!(v, brain_link::View::Path(_)) {
            log::info!(event = "show_view", shown = false; "brain: {v:?} not shown: no Home Assistant view here");
            return;
        }
        log::info!(event = "show_view", shown = true; "brain: open the view {v:?}");
        self.wake(WakeSource::Conversation);
        self.screen.set_control_open(false);
        self.view_by_voice(v);
    }

    /// The cards' time (every poll): the done card goes, the question expires, the countdown
    /// moves; do not disturb ends at its time.
    pub(super) fn poll_house(&self) {
        if self.opts.demo.is_some() {
            return;
        }
        let now_unix = now_unix();
        if self.house.borrow_mut().tick(Instant::now(), now_unix) {
            self.render_house();
        }
        if self.house.borrow().popup() {
            let left = self.house.borrow().popup_left(Instant::now());
            self.screen.set_done_popup(true, left);
        }
        let mut left = self.house.borrow().ask_left(now_unix);
        if self.house.borrow().ask.is_none() {
            // A tile's question: its 30 s, then a No.
            if self.board_question_tick(Instant::now()) {
                return;
            }
            if let Some((_, _, _, l)) = self.board_question(Instant::now()) {
                left = l;
            }
        }
        if (left - self.ask_left.get()).abs() >= 0.004 {
            self.ask_left.set(left);
            self.screen.set_ask_left(left);
        }
        let mut dnd = self.dnd.get();
        if dnd.expire(now_unix as u64) {
            self.dnd.set(dnd);
            log::info!(event = "dnd", on = false, by = "time"; "do not disturb: over");
            self.render_dnd();
        }
    }

    /// Both cards as they are now.
    pub(super) fn render_house(&self) {
        // The core hears of every question that comes and goes (it listens for a spoken yes
        // or no as soon as one opens).
        let closed = self.house.borrow_mut().take_closed();
        let h = self.house.borrow().clone();
        if let Some(c) = closed.filter(|c| self.asking.get() == Some(c.id)) {
            self.asking.set(None);
            self.send(UiEvent::QuestionClosed {
                id: c.id,
                yes: c.yes,
                via: c.via,
            });
        }
        let open = h.ask.as_ref().map(|a| a.id);
        if open != self.asking.get() {
            if let Some(old) = self.asking.get() {
                self.send(UiEvent::QuestionClosed {
                    id: old,
                    yes: None,
                    via: "screen".into(),
                });
            }
            self.asking.set(open);
            if let Some(a) = h.ask.as_ref() {
                self.send(if a.cancels {
                    UiEvent::CancelQuestion {
                        id: a.id,
                        text: a.text.clone(),
                        pin: a.needs_pin,
                    }
                } else if a.needs_pin {
                    UiEvent::PinQuestion(a.id, a.text.clone())
                } else {
                    UiEvent::Question(a.id, a.text.clone())
                });
            }
        }
        match &h.done {
            Some(d) => {
                let (line, name, state) = {
                    let l = self.locale.borrow();
                    d.texts(l.text("house_and_more"), l.text("house_others"))
                };
                self.screen.set_done(true, &line, d.undo);
                self.screen.set_done_later(d.for_later());
                self.screen.set_done_parts(&name, &state);
            }
            None => self.screen.set_done(false, "", false),
        }
        self.screen
            .set_done_popup(h.popup(), h.popup_left(Instant::now()));
        // On the home the card is one of the context band's (cards.rs).
        self.refresh_home();
        let left = h.ask_left(self.now());
        self.ask_left.set(left);
        // One question on screen: the brain's, else a tile's (board_ui.rs); a tile's open when
        // the brain asks is a No.
        if h.ask.is_some() {
            self.board_question_yields();
        }
        self.screen
            .set_ask_needs_pin(h.ask.as_ref().is_some_and(|a| a.needs_pin));
        match (&h.ask, self.board_question(Instant::now())) {
            (Some(a), _) => {
                self.screen.set_ask_icon("");
                let l = self.locale.borrow();
                let others = l.text("house_others");
                let names = if a.cancels {
                    a.names_rest(others)
                } else if a.needs_pin {
                    a.names_short(others)
                } else {
                    a.names_line()
                };
                self.screen.set_ask(true, &a.text, &names, left);
                let title = a.working_title(others);
                let cancel = a.can_cancel((self.now() * 1000.0) as i64);
                self.screen.set_ask_working(a.working(), &title, !cancel);
            }
            (None, Some((title, line, icon, left))) => {
                self.screen.set_ask_icon(&icon);
                self.screen.set_ask(true, &title, &line, left);
                self.screen.set_ask_working(false, "", false);
            }
            (None, None) => {
                self.screen.set_ask_icon("");
                self.screen.set_ask(false, "", "", 0.0);
                self.screen.set_ask_working(false, "", false);
            }
        }
        self.screen.set_done_from_ask(h.popup_from_ask());
        self.render_pin();
    }

    /// Yes or No touched on the brain's question: the core sends it to the brain; the card stays
    /// until the brain closes it.
    pub(super) fn house_answered(&self, yes: bool) {
        let id = self.house.borrow_mut().answer(self.now(), yes);
        if let Some(id) = id {
            log::info!(event = "house_answer", id = id, yes = yes; "house: {} to {id}", if yes { "yes" } else { "no" });
            self.send(UiEvent::QuestionAnswer { id, yes });
            self.render_house();
        }
    }

    /// The done card's Undo (or Cancel in the question's window once it is done): newest first,
    /// as an undo goes: a later snapshot (a group's, taken after its lights went off) must not
    /// be put back over the earlier ones.
    pub(super) fn undo_done(&self) {
        let card = self.house.borrow().done.clone();
        if let Some(card) = card.filter(|d| d.undo && d.for_later()) {
            self.cancel_card(&card);
            return;
        }
        let commands = self.house.borrow_mut().undo();
        for c in commands.unwrap_or_default().into_iter().rev() {
            if let house::Command::Ran(id) = c {
                log::info!(event = "house_undo", id = id; "house: undo {id}");
                self.brain_do(brain_link::undo(id));
            }
        }
        self.render_house();
    }

    /// A touch at (x, y) is for a window over Home Assistant's view: the house's Yes/No
    /// question, its done pop-up, the intercom's window, [`OVER_THE_VIEW`] and the notice of a
    /// restart take every touch (a tap around one that only tells closes it); the done strip its own.
    pub fn house_overlay(&self, x: f32, y: f32) -> bool {
        let h = self.house.borrow();
        if self.restart.borrow().is_some()
            || h.ask.is_some()
            || h.popup()
            || self.intercom_window.get()
            || OVER_THE_VIEW.contains(&self.screen.get_dialog().as_str())
        {
            return true;
        }
        // The card: 672 x 88 centred at the top, at the bottom during a conversation (its bar
        // is at the top): DoneCard, ui/pages/ask.slint, over a full view.
        let y0 = if self.view.get().in_conversation() {
            688.0
        } else {
            24.0
        };
        let x0 = (super::super::fit::layout_width() - 672.0) / 2.0;
        h.done.is_some() && (x0..x0 + 672.0).contains(&x) && (y0..y0 + 88.0).contains(&y)
    }

    /// "What to say", in the language on screen.
    pub(super) fn refresh_what(&self) {
        let l = self.locale.borrow();
        let rows = house::what_rows(&|k: &str| l.text(k).to_string(), &self.character.name);
        self.screen.set_what(&rows);
    }

    /// The end of a conversation: a sentence heard without an answer is kept too.
    pub(super) fn end_exchange(&self) {
        let heard = std::mem::take(&mut self.desk.borrow_mut().heard);
        if !heard.trim().is_empty() {
            self.history
                .borrow_mut()
                .push(now_unix() as i64, BRAIN, &heard, "");
            self.refresh_chat();
        }
    }

    /// A timer cancelled or an alarm deleted by touch: hidden at once, really gone after
    /// [`UNDO`] unless "Annulla" is pressed.
    pub(super) fn remove_later(&self, what: Undo) {
        self.offer_undo(what, UNDO);
    }

    /// The chip with "Annulla", for so long.
    pub(super) fn offer_undo(&self, what: Undo, long: Duration) {
        self.commit_undo();
        self.desk.borrow_mut().undo = Some(what);
        self.refresh_home();
        self.refresh_timers();
        self.refresh_notes();
        let ui = self.this.borrow().clone();
        self.undo_timer.start(TimerMode::SingleShot, long, move || {
            if let Some(ui) = ui.upgrade() {
                ui.commit_undo();
            }
        });
    }

    fn commit_undo(&self) {
        let Some(what) = self.desk.borrow_mut().undo.take() else {
            return;
        };
        match what {
            Undo::Timer(id) => self.send(UiEvent::TimerCancel(id)),
            Undo::Alarm(id) => self.send(UiEvent::AlarmDelete(id)),
            Undo::Note(id) => self.brain_do(brain_link::note_delete(id)),
            Undo::Recipe(_) | Undo::Quiet(_) => {}
        }
        self.screen.set_undo("");
    }
}

/// The memories tile in Altro: what waits to be confirmed comes first (the page is where it is
/// done), else how many memories there are.
/// "1 memory", "6 memories".
pub(super) fn memories_count(l: &Locale, n: i64) -> String {
    let key = match n {
        1 => "tile_memories_one",
        _ => "tile_memories",
    };
    l.text(key).replace("{n}", &n.to_string())
}

pub(super) fn memories_tile(l: &Locale, known: &str, to_confirm: usize) -> String {
    match to_confirm {
        0 => known.to_string(),
        n => l
            .text("tile_memories_confirm")
            .replace("{n}", &n.to_string()),
    }
}

/// A house event of the brain, gathered while its messages are read (BrainMsg).
enum HouseEvent {
    Done(i64, String, bool),
    /// All that the sentence of this conversation asked for is done.
    SentenceDone(u64),
    /// A question: id, text, the devices' names, expires_at (unix s), whether only the PIN is
    /// a yes, whether it is about a command for later, whether to cancel it, whether what its yes
    /// does can be put back.
    Ask(i64, String, Vec<String>, i64, bool, bool, bool, bool),
    /// A spoken yes received: id, until_ms.
    Pending(i64, i64),
    /// The question is over: id, answered (yes/no) or not, via, the devices that failed.
    AskOver(i64, Option<bool>, String, Vec<String>),
    /// Something about a command for later (later_ui.rs).
    Later(brain_link::Later),
    /// A new subscription: the question on screen is forgotten (the brain replays it).
    Resubscribed,
    /// The brain went away: what it was carrying out will not be heard of.
    BrainGone,
    View(brain_link::View),
    Agenda,
    Photo,
    /// A recipe, or something of the one open.
    Recipe(super::super::recipe::Asked),
}

/// The nightly tidy-up's line on the "Ricordi" page.
pub(super) fn tidy_line(l: &Locale, tidy: &serde_json::Value) -> String {
    match tidy.get("at").and_then(serde_json::Value::as_i64) {
        Some(at) if tidy["skipped"].as_str().unwrap_or("").is_empty() => {
            let n = |k: &str| tidy[k].as_u64().unwrap_or(0).to_string();
            l.text("tidy_line")
                .replace("{t}", &local_hm(at).0)
                .replace("{merged}", &n("merged"))
                .replace("{updated}", &n("updated"))
                .replace("{retired}", &n("invalidated"))
        }
        _ => l.text("tidy_none").to_string(),
    }
}

/// The dialogs companion.slint draws over Home Assistant's view and the board, not under them.
const OVER_THE_VIEW: [&str; 3] = ["pin", "panel-ask", "remote-ask"];

/// The "Annulla" chip after a timer or an alarm is removed.
pub const UNDO: Duration = Duration::from_secs(5);
/// The same after a command by voice, whose answer is on the screen first.
pub const UNDO_SAID: Duration = Duration::from_secs(15);

/// "In 10 min".
pub const NOTICE_SNOOZE_MIN: i64 = 10;
