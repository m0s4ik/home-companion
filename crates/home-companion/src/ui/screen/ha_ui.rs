// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The screen's side of Home Assistant's connection: what the home says when it is missing
//! ([`Link`]), and the "Home Assistant" page (Settings and Altro; crate::ha::setup does the work).
//!
//! There are two connections. The body's to Home Assistant (the hub: the page's checks, the
//! board, the lists) and Home Assistant's to the body (the satellite: listening and voice). The
//! first missing is a Home Assistant that is away: "not answering", with its scene. Only the
//! second missing is a Home Assistant that looks for the body elsewhere: "cannot find Alfred",
//! which the repair fixes.
//!
//! The page always says where it stands ([`Summary`]), and its button does what that line says:
//! set up, repair, or OK. The home's cards and the Home Assistant button open it repairing already
//! ([`Ui::fix_home_assistant`]).

use std::rc::Rc;
use std::time::{Duration, Instant};

use super::*;
use crate::ha::setup::model::{LISTED, Line, Model};
use crate::ha::setup::{Level, ROWS, Row, SetupCmd, SetupEvent};

/// After its own start Home Assistant takes a while to set its integrations up (the hub's
/// connection comes first): the satellite is not lost before.
const HUB_SETTLE: Duration = Duration::from_secs(45);

/// The page waits for the user (a run at work, something left to fix) this long before it goes
/// home by itself like the others: the home's card is the way back.
pub(super) const PAGE_HOLD: Duration = Duration::from_secs(600);

/// Home Assistant as the home shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Link {
    Fine,
    /// Up, the satellite not connected yet: a restart, nothing to say.
    Settling,
    /// Up, and not connected to the satellite: it does not find it.
    Lost,
    /// Not answering.
    Away,
}

/// `offline`: the core has no satellite connection. `hub`: how long the body's own connection
/// has been up (None: it is not). `lost`: the satellite has been away longer than a restart.
fn link_of(offline: bool, hub: Option<Duration>, lost: bool) -> Link {
    match hub {
        _ if !offline => Link::Fine,
        None => Link::Away,
        Some(up) if lost && up >= HUB_SETTLE => Link::Lost,
        Some(_) => Link::Settling,
    }
}

/// What the page says over its rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Summary {
    /// Not set up yet: what the setup will do.
    Intro,
    Checking,
    Fine,
    /// All works, a row differs by a choice made in Home Assistant: its own "Repair".
    Differs,
    ToFix,
    /// Still to fix after a repair: the rows say why.
    Left,
}

/// A row the user has to know about (the others are fine, or a choice).
fn needs(r: &Row) -> bool {
    r.level == Level::Bad || r.key == "ha_agent_missing"
}

fn summary(configured: bool, busy: bool, rows: &[Row], tried: bool) -> Summary {
    let known = rows.iter().any(|r| r.level != Level::Unknown);
    if known && tried && rows.iter().any(needs) {
        Summary::Left
    } else if !configured {
        Summary::Intro
    } else if !known || (busy && !rows.iter().any(needs)) {
        Summary::Checking
    } else if rows.iter().any(needs) {
        Summary::ToFix
    } else if rows.iter().any(|r| r.level == Level::Warn) {
        Summary::Differs
    } else {
        Summary::Fine
    }
}

/// Settings → Home Assistant, as the setup thread last told it.
#[derive(Default)]
pub(super) struct HaPage {
    pub rows: Vec<crate::ha::setup::Row>,
    pub status: String,
    pub busy: bool,
    /// The page opened right after the QR link: "All set" opens Home Assistant's view.
    pub after_link: bool,
    /// "All set" is on screen, waiting for its OK (then, after the link, the view opens).
    pub done: bool,
    /// The last run asked by the user (to say "All set" only after one).
    pub asked: bool,
    /// Something needs the user (checked by itself): a line on Settings.
    pub attention: bool,
    /// What may be chosen (the AI, speech-to-text, voice) and the choice open on screen.
    pub choices: crate::ha::setup::Choices,
    pub picking: String,
    /// The room was asked before the first setup (once; it can be left out).
    pub room_asked: bool,
    /// What the setup is doing right now, for the pop-up while it works ("Passo a ChatGPT…",
    /// then each row as it is done).
    pub step: String,
    /// The view the user wanted when this page opened instead: opened once all is fine.
    pub wanted: bool,
    /// A run asked by the user left something to fix: the page says it tried, and the Home
    /// Assistant button opens the view again.
    pub tried: bool,
    /// The run asked by the user, and the one at work now (a check by itself may come before).
    pub run: Option<SetupCmd>,
    pub at_work: Option<SetupCmd>,
    /// The list of the models was asked for and did not come.
    pub list_failed: bool,
    /// Asked while the check by itself was running: next.
    pub queued: Option<SetupCmd>,
    /// `--state ha`: set up already (no state file).
    pub demo_configured: bool,
}

/// The page of the agent's model: the line over the list and the list (id, name, in use).
/// `failed`: the list did not come.
fn model_pick(
    m: &Model,
    failed: bool,
    text: impl Fn(&str) -> String,
) -> (String, Vec<(String, String, bool)>) {
    let mut hint = text(match (m.unread, m.offered.is_empty()) {
        (true, _) if failed => "ha_choice_model_unread",
        (true, _) => "ha_choice_model_reading",
        (_, true) => "ha_choice_model_free",
        _ => "ha_choice_model_hint",
    });
    if m.more {
        let more = text("ha_choice_model_more").replace("{n}", &LISTED.to_string());
        hint = format!("{hint} {more}");
    }
    let name = |l: &Line| match (l.recommended, l.name.is_empty()) {
        (false, _) => l.name.clone(),
        (true, true) => text("ha_choice_model_recommended"),
        (true, false) => format!("{} ({})", text("ha_choice_model_recommended"), l.name),
    };
    let rows = m
        .lines()
        .into_iter()
        .map(|l| (l.id.clone(), name(&l), l.on));
    (hint, rows.collect())
}

impl<S: Screen> Ui<S> {
    /// Home Assistant's connections now.
    pub(super) fn link_now(&self, now: Instant) -> Link {
        if let Some(d) = &self.opts.demo {
            return match d.phase {
                _ if d.lost => Link::Lost,
                Phase::Offline => Link::Away,
                _ => Link::Fine,
            };
        }
        let loading = self.motion.borrow().loading_until.is_some();
        link_of(
            self.phase.get() == Phase::Offline && !loading,
            self.hub_up.get().map(|t| now.duration_since(t)),
            self.presence.borrow().is_lost(),
        )
    }

    /// Once a second, and when the hub's connection changes: the home follows.
    pub(super) fn tick_link(&self, now: Instant) {
        let link = self.link_now(now);
        let before = self.link_state.get();
        if link == before || self.opts.demo.is_some() {
            return;
        }
        log::info!(event = "ha_link"; "Home Assistant: {before:?} -> {link:?}");
        self.ha_page.borrow_mut().tried = false;
        self.show(self.phase.get());
        self.refresh_settings();
        if link == Link::Lost && self.ha_configured() {
            // Why (its address, its mute switch): for the card and the page.
            self.ha_send(SetupCmd::Check, false);
        }
    }

    pub(super) fn hub_link(&self, up: bool) {
        match (up, self.hub_up.get()) {
            (true, None) => self.hub_up.set(Some(Instant::now())),
            (false, _) => self.hub_up.set(None),
            _ => {}
        }
        self.tick_link(Instant::now());
        // The page said Home Assistant did not answer: it does now, the same again.
        let again = {
            let p = self.ha_page.borrow();
            !p.busy && p.rows.iter().any(|r| r.key == "ha_link_unreachable")
        };
        if up && again && self.screen.get_page() == "ha" {
            let wanted = self.ha_page.borrow().wanted;
            self.ha_send(
                if wanted {
                    SetupCmd::Repair
                } else {
                    SetupCmd::Check
                },
                wanted,
            );
        }
    }

    /// The home's card while Home Assistant does not find the satellite.
    pub(super) fn lost_words(&self, l: &Locale) -> (String, String) {
        let muted = self
            .ha_page
            .borrow()
            .rows
            .iter()
            .any(|r| r.key == "ha_wyoming_muted");
        let k = if muted { "muted" } else { "lost" };
        let w = |what: &str| word(l, &format!("{k}_{what}"), &self.character.name);
        (w("title"), w("text"))
    }

    /// Its page, repairing already (no second tap); `view`: Home Assistant's view opens when all
    /// is fine. Not linked: the QR code.
    pub(super) fn fix_home_assistant(&self, view: bool) {
        if self.opts.demo.is_some() {
            return;
        }
        // The repair starts before its page opens: the PIN comes before both.
        if !self.page_allowed("ha") {
            self.ask_pin(super::room_lock_ui::Wanted::FixHa(view));
            return;
        }
        if !self.ha_linked.get() || self.ha_setup.borrow().is_none() {
            self.screen.set_page("setup");
            return;
        }
        self.ha_page.borrow_mut().wanted = view;
        self.ha_send(SetupCmd::Repair, true);
        self.screen.set_page_back("home");
        self.screen.set_page("ha");
    }

    pub(super) fn ha_page_opened(&self) {
        // A run asked by the user is on already, or is the next one: its rows are coming.
        let asked = {
            let p = self.ha_page.borrow();
            p.asked || p.queued.is_some()
        };
        if !asked {
            self.ha_send(SetupCmd::Check, false);
        }
    }

    /// The page does not go home by itself: the setup is at work, or something is left to read.
    pub(super) fn ha_page_waits(&self, touched: Option<Instant>, now: Instant) -> bool {
        let p = self.ha_page.borrow();
        (p.busy || p.after_link || p.tried)
            && touched.is_none_or(|t| now.duration_since(t) < PAGE_HOLD)
    }

    pub(super) fn bind_ha(self: &Rc<Self>) {
        // The home's card about Home Assistant: its page, repairing at once.
        let ui = Rc::downgrade(self);
        self.screen.on_ha_fix(move || {
            if let Some(ui) = ui.upgrade() {
                ui.fix_home_assistant(false);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_ha_check(move || {
            if let Some(ui) = ui.upgrade()
                && !ui.ask_room()
            {
                if let Some(s) = ui.settings.as_ref().filter(|_| !ui.ha_configured()) {
                    s.save_room_left_out(ui.ha_page.borrow().room_asked);
                }
                ui.ha_send(SetupCmd::Repair, true);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_ha_repair(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.ha_send(SetupCmd::RepairRow(id), true);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_ha_pick(move |kind| {
            if let Some(ui) = ui.upgrade() {
                // "Only its own room" holds only with the character's own assistant.
                if kind == "assistant" && ui.room_locked() {
                    return;
                }
                let unread = {
                    let mut p = ui.ha_page.borrow_mut();
                    p.picking = kind;
                    p.list_failed = false;
                    p.picking == "model" && p.choices.model.as_ref().is_some_and(|m| m.unread)
                };
                // Its list comes while the page is open.
                if unread {
                    ui.ha_send(SetupCmd::Models, false);
                }
                ui.render_ha();
                ui.screen.set_page("ha-pick");
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_ha_picked(move |id| {
            if let Some(ui) = ui.upgrade() {
                let kind = std::mem::take(&mut ui.ha_page.borrow_mut().picking);
                let same = {
                    let c = &ui.ha_page.borrow().choices;
                    match c.model.as_ref().filter(|_| kind == "model") {
                        Some(m) => m.lines().iter().any(|l| l.on && l.id == id),
                        None => c.current_of(&kind) == id,
                    }
                };
                if !kind.is_empty() && !same {
                    log::info!(event = "ha_setup"; "{kind} chosen on the screen: {id}");
                    {
                        let l = ui.locale.borrow();
                        let own = |k: &str| word(&l, k, &ui.character.name);
                        let mut p = ui.ha_page.borrow_mut();
                        let models = p.choices.model.iter().filter(|_| kind == "model");
                        let name = models
                            .flat_map(|m| m.lines())
                            .map(|l| (l.id, l.name))
                            .chain(
                                (p.choices.of(&kind).iter())
                                    .map(|o| (o.id.clone(), option_name(o, own))),
                            )
                            .find(|(o, _)| *o == id)
                            .map(|(_, name)| name)
                            .unwrap_or_default();
                        p.step = own("ha_step_switch").replace("{what}", &name);
                    }
                    // The room is no run of the setup: no pop-up, no "all set". Not kept (Home
                    // Assistant away just then): asked again.
                    // Nor is the assistant before the setup, which will find it.
                    let run = kind != "room" && (kind != "assistant" || ui.ha_configured());
                    if kind == "room" {
                        ui.ha_page.borrow_mut().room_asked = false;
                    }
                    ui.ha_send(SetupCmd::Choose(kind, id), run);
                }
            }
        });
        let ui = Rc::downgrade(self);
        let ui2 = Rc::downgrade(self);
        self.screen.on_ha_dismiss(move || {
            if let Some(ui) = ui2.upgrade() {
                ui.ha_page.borrow_mut().status.clear();
                ui.render_ha();
            }
        });
        self.screen.on_ha_ok(move || {
            if let Some(ui) = ui.upgrade() {
                let after_link = {
                    let mut p = ui.ha_page.borrow_mut();
                    p.done = false;
                    p.wanted = false;
                    p.status.clear();
                    std::mem::take(&mut p.after_link)
                };
                ui.render_ha();
                // Right after the QR link: back to the home, where a card says it is done and
                // opens Home Assistant's view.
                if after_link {
                    ui.desk.borrow_mut().setup_ready = true;
                    ui.screen.set_page("home");
                    ui.refresh_home();
                }
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_ha_unlink(move || {
            if let Some(ui) = ui.upgrade() {
                log::info!(event = "ha_setup"; "unlink asked on the screen");
                ui.ha_send(SetupCmd::Unlink, true);
            }
        });
    }

    /// The Home Assistant button while Home Assistant is not linked (no token of either kind):
    /// the link page with its QR code instead of a view that cannot log in. True = handled.
    pub fn link_instead_of_home_assistant(&self) -> bool {
        if self.opts.demo.is_some() {
            return false;
        }
        if !self.ha_linked.get() {
            log::info!("Home Assistant button while not linked: the link page");
            self.screen.set_page("setup");
            return true;
        }
        // Away, or something to repair: its page repairs at once, then the view opens. What a
        // repair could not fix does not keep the user from a view that works.
        let state = self.link_state.get();
        let (attention, tried) = {
            let p = self.ha_page.borrow();
            (p.attention, p.tried)
        };
        if state == Link::Away || (!tried && (state == Link::Lost || attention)) {
            log::info!("Home Assistant button with something to fix: its page, repairing");
            self.fix_home_assistant(true);
            return true;
        }
        // No view on this device (an image without WPE WebKit, `[web] enabled = false`, a body
        // built without the GPU): the board, Home Assistant's tiles drawn by the body itself.
        if !crate::ui::webview::present() {
            log::info!("Home Assistant button without the view: the board");
            self.screen.set_page("board");
            return true;
        }
        false
    }

    // ---- Settings → Home Assistant ----------------------------------------------------------

    /// Whether Home Assistant is connected to the satellite (the core tells it).
    pub fn set_presence(&self, p: crate::ha::presence::Presence) {
        *self.presence.borrow_mut() = p;
        self.tell_core();
    }

    pub fn set_ha_setup(&self, s: crate::ha::setup::Setup) {
        *self.ha_setup.borrow_mut() = Some(s);
        self.refresh_settings();
    }

    /// The room asked by itself and left without an answer: asked again at the next "Set up".
    pub(super) fn room_left(&self) {
        let mut p = self.ha_page.borrow_mut();
        if p.picking == "room" {
            p.room_asked = false;
        }
    }

    /// Before the first setup, once: which room the device is in (its name in Home Assistant takes
    /// it). True = asked now, the page with Home Assistant's areas is open.
    fn ask_room(&self) -> bool {
        {
            let mut p = self.ha_page.borrow_mut();
            if p.room_asked
                || p.demo_configured
                || p.choices.room.is_empty()
                || !p.choices.current.room.is_empty()
                || self.ha_configured()
            {
                return false;
            }
            p.room_asked = true;
            p.picking = "room".into();
        }
        self.render_ha();
        self.screen.set_page("ha-pick");
        true
    }

    /// Back after the start that gave the device its name: the first setup goes on.
    pub(super) fn resume_ha(&self) {
        let Some(s) = self.settings.as_ref().filter(|s| s.ha_resume()) else {
            return;
        };
        s.save_ha_resume(false);
        if self.room_locked() {
            // Nobody touched anything: no page behind the PIN, and no pad for it.
            return;
        }
        if self.ha_linked.get() && self.ha_setup.borrow().is_some() && !self.ha_configured() {
            // Home Assistant does not come to a satellite it does not have yet: the start-up
            // animation would only hide the page.
            self.end_loading();
            self.ha_page.borrow_mut().after_link = true;
            self.screen.set_page("ha");
        }
    }

    pub(super) fn ha_configured(&self) -> bool {
        self.opts.state_dir.as_ref().is_some_and(|d| {
            crate::ha::setup::State::load(&d.join(crate::ha::setup::STATE_FILE)).configured
        })
    }

    /// A run of the setup thread; `asked` = by the user ("Set up", "Check and repair", "Repair").
    pub(super) fn ha_send(&self, cmd: SetupCmd, asked: bool) {
        // One run at a time: taps while one runs are ignored (the button is off too).
        // (A check by itself is not the user's: what they asked comes after it.)
        if asked && self.ha_page.borrow().busy {
            let mut p = self.ha_page.borrow_mut();
            if !p.asked {
                p.queued = Some(cmd);
            }
            return;
        }
        if let Some(s) = self.ha_setup.borrow().as_ref() {
            if asked {
                // Busy at once, before the thread says so: a second tap finds it busy.
                self.ha_page.borrow_mut().busy = true;
                let mut p = self.ha_page.borrow_mut();
                p.asked = true;
                p.run = Some(cmd.clone());
                p.done = false;
                p.status.clear();
            }
            let _ = s.tx.send(cmd);
        }
        self.render_ha();
    }

    pub(super) fn render_ha(&self) {
        let l = self.locale.borrow();
        let name = &self.character.name;
        let p = self.ha_page.borrow();
        let rows = if p.rows.is_empty() {
            ROWS.iter()
                .map(|id| Row {
                    id: id.to_string(),
                    level: Level::Unknown,
                    key: format!("ha_{id}_unknown"),
                    args: Vec::new(),
                    repair: false,
                })
                .collect()
        } else {
            p.rows.clone()
        };
        let line = |r: &Row| crate::ui::HaLine {
            id: r.id.clone(),
            label: word(&l, &format!("ha_row_{}", r.id), name),
            detail: r.detail(|k| word(&l, k, name)),
            level: match r.level {
                Level::Ok => 0,
                Level::Warn => 1,
                Level::Bad => 2,
                Level::Skipped => 3,
                Level::Unknown => 4,
            },
            repair: r.repair,
        };
        // What needs the user (or is not as set up) first, right under the line that says so (from a first setup on).
        let first = p.tried || p.demo_configured || self.ha_configured();
        let (urgent, rows): (Vec<_>, Vec<_>) = rows
            .iter()
            .partition(|r| first && (needs(r) || r.level == Level::Warn));
        let urgent = urgent.into_iter().map(line).collect();
        let lines = rows
            .into_iter()
            .filter(|r| r.id != "link" || r.level != Level::Ok)
            .map(line)
            .collect();
        // The line is only a failure now (the pop-up says what it is doing).
        let status = if p.busy {
            String::new()
        } else {
            p.status.clone()
        };
        let picks = ha_picks(&p.choices, |k| word(&l, k, name));
        if let ("model", Some(m)) = (p.picking.as_str(), &p.choices.model) {
            let (hint, rows) = model_pick(m, p.list_failed, |k| word(&l, k, name));
            self.screen
                .set_ha_pick(&word(&l, "ha_choice_model", name), &hint, &rows);
        } else if !p.picking.is_empty() {
            let rows: Vec<(String, String, bool)> = p
                .choices
                .of(&p.picking)
                .iter()
                .map(|o| {
                    let on = o.id == p.choices.current_of(&p.picking);
                    (o.id.clone(), option_name(o, |k| word(&l, k, name)), on)
                })
                .collect();
            self.screen.set_ha_pick(
                &word(&l, &format!("ha_choice_{}", p.picking), name),
                &word(&l, &format!("ha_choice_{}_hint", p.picking), name),
                &rows,
            );
        }
        let configured = p.demo_configured || self.ha_configured();
        let sum = summary(configured, p.busy, &p.rows, p.tried);
        let n = p.rows.iter().filter(|r| needs(r)).count().max(1);
        let w = |k: &str| word(&l, k, name).replace("{n}", &n.to_string());
        let (level, title, text) = match sum {
            Summary::Intro => (4, String::new(), w("ha_intro")),
            Summary::Checking => (4, w("ha_checking"), String::new()),
            Summary::Fine => (0, w("ha_fine_title"), w("ha_fine_text")),
            Summary::Differs => (1, w("ha_differs_title"), w("ha_differs_text")),
            Summary::ToFix | Summary::Left => (
                2,
                w(if n == 1 {
                    "ha_todo_one"
                } else {
                    "ha_todo_many"
                }),
                w(if sum == Summary::Left {
                    "ha_left_text"
                } else {
                    "ha_todo_text"
                }),
            ),
        };
        self.screen.set_ha_page(&crate::ui::HaPageView {
            urgent,
            rows: lines,
            summary_level: level,
            summary_title: title,
            summary_text: text,
            to_repair: matches!(sum, Summary::ToFix | Summary::Left),
            status,
            busy: p.busy,
            configured,
            done: p.done && !p.busy,
            picks,
            assistant_fixed: self.room_locked(),
            step: p.step.clone(),
            // The pop-up only for what the user asked (a check when the page opens is silent).
            // Not under the notice of a restart.
            popup: p.busy && p.asked && self.restart.borrow().is_none(),
        });
    }

    pub(super) fn poll_ha(&self) {
        let mut got = Vec::new();
        if let Some(s) = self.ha_setup.borrow().as_ref() {
            got.extend(s.rx.try_iter());
        }
        self.tick_usage(false);
        // The precise use is quiet: no wake, no page to redraw.
        got.retain(|ev| {
            let SetupEvent::Usage(p) = ev else {
                return true;
            };
            *self.usage_precise.borrow_mut() = p.clone();
            self.render_usage();
            false
        });
        if got.is_empty() {
            return;
        }
        // A step of the setup moved the page on: bright again.
        if self.ha_page.borrow().asked || self.screen.get_page() == "ha" {
            self.wake(WakeSource::Setup);
        }
        let mut settings = false;
        let mut view = false;
        let mut ask_room = false;
        let mut renamed = None;
        for ev in got {
            if renamed.is_some() {
                break;
            }
            let mut p = self.ha_page.borrow_mut();
            match ev {
                SetupEvent::Started(cmd) => p.at_work = Some(cmd),
                SetupEvent::Busy(b) => {
                    let was = p.busy;
                    p.busy = b;
                    let ended = if b { None } else { p.at_work.take() };
                    // A list that did not come is not awaited any more.
                    if ended == Some(SetupCmd::Models) {
                        p.list_failed = p.choices.model.as_ref().is_some_and(|m| m.unread);
                    }
                    // Another run that was before the one the user asked for: that one is next.
                    if p.asked && ended.is_some() && ended != p.run {
                        p.busy = true;
                        p.status.clear();
                        continue;
                    }
                    if !b {
                        p.step.clear();
                    }
                    if was && !b && p.asked {
                        p.asked = false;
                        let run = p.run.take();
                        let model = matches!(run, Some(SetupCmd::Choose(k, _)) if k == "model");
                        let fine = !p.rows.iter().any(needs);
                        // Refused: why is in its own pop-up, and the rows are what they were
                        // before. Changed, with something else to fix as before: said.
                        if model && !p.status.is_empty() {
                            continue;
                        }
                        if model && !fine {
                            drop(p);
                            let l = self.locale.borrow();
                            let said = word(&l, "ha_model_left_say", &self.character.name);
                            self.send(UiEvent::Say(said));
                            continue;
                        }
                        p.tried = !fine || !p.status.is_empty();
                        if p.tried {
                            // Never the end without a word: the page stays, its rows say why.
                            drop(p);
                            let said =
                                word(&self.locale.borrow(), "ha_left_say", &self.character.name);
                            self.send(UiEvent::Say(said));
                        } else {
                            // No line over the rows (it moved them): the character bows and
                            // says it.
                            p.done = true;
                            view = std::mem::take(&mut p.wanted);
                            drop(p);
                            // On the page the hands leave the keys (the laptop's clips); left
                            // already: the bow, then the satisfied pose on the home.
                            if self.screen.get_page() != "ha" {
                                let now = Instant::now();
                                self.motion.borrow_mut().seq.done(now);
                                // After the bow (anim's `done`, 3 s).
                                self.satisfied
                                    .set(Some((now + BOW, now + BOW + SATISFIED_FOR)));
                            }
                            let said =
                                word(&self.locale.borrow(), "ha_ready_say", &self.character.name);
                            self.send(UiEvent::Say(said));
                        }
                    }
                }
                SetupEvent::Rows(rows) => {
                    // While it works: the row that just changed says what it did.
                    if p.busy {
                        if let Some(r) = rows.iter().find(|r| !p.rows.contains(r)) {
                            let l = self.locale.borrow();
                            let name = &self.character.name;
                            p.step = format!(
                                "{} · {}",
                                word(&l, &format!("ha_row_{}", r.id), name),
                                r.detail(|k| word(&l, k, name))
                            );
                        }
                    }
                    p.rows = rows;
                }
                SetupEvent::Choices(c) => {
                    let before = std::mem::replace(&mut p.choices, *c);
                    let same_ai = before.current.ai == p.choices.current.ai;
                    // The list asked once stays while the agent is still on the recommended one.
                    if let (Some(old), Some(m)) = (before.model, &mut p.choices.model)
                        && (same_ai && m.unread && !old.offered.is_empty())
                        && old.recommended.as_ref() == Some(&old.now)
                    {
                        *m = old;
                    }
                    ask_room |= p.after_link;
                }
                SetupEvent::AskRoom => {
                    p.asked = false;
                    p.room_asked = false;
                    p.status.clear();
                    ask_room = true;
                }
                SetupEvent::Renamed(name) => {
                    // Busy until the body starts again: nothing more with the old name.
                    p.busy = true;
                    p.asked = true;
                    p.status.clear();
                    drop(p);
                    renamed = Some(name);
                }
                SetupEvent::Failed(why) => {
                    let (key, err) = why.split_once('\u{1f}').unwrap_or((why.as_str(), ""));
                    p.status = word(&self.locale.borrow(), key, &self.character.name)
                        .replace("{error}", err);
                }
                SetupEvent::Attention(a) => {
                    p.tried &= a;
                    p.attention = a;
                    settings = true;
                }
                // Taken above.
                SetupEvent::Usage(_) => {}
                SetupEvent::Unlinked => {
                    if let Some(s) = &self.settings {
                        s.save_room_left_out(false);
                    }
                    *p = HaPage::default();
                    drop(p);
                    *self.usage_precise.borrow_mut() = None;
                    self.render_usage();
                    log::info!(event = "ha_setup"; "unlinked: what the body made is removed, the link too");
                    self.ha_linked.set(false);
                    settings = true;
                    // Back to Settings: the Home Assistant row says "not linked" and opens the QR code.
                    if self.screen.get_page() == "ha" {
                        self.screen.set_page("settings");
                    }
                }
            }
        }
        if let Some(name) = renamed {
            if let Some(s) = &self.settings {
                s.save_ha_resume(true);
            }
            self.restart_soon(Why::Room(name), RESTART_IN);
            self.render_ha();
            return;
        }
        if ask_room && self.screen.get_page() == "ha" {
            self.ask_room();
        }
        self.render_ha();
        let next = {
            let mut p = self.ha_page.borrow_mut();
            if p.busy { None } else { p.queued.take() }
        };
        if let Some(cmd) = next {
            self.ha_send(cmd, true);
        } else if view && self.screen.get_page() == "ha" && crate::ui::webview::present() {
            // All fine: the view the user had asked for.
            log::info!(event = "ha_setup"; "all fine: opening the Home Assistant view");
            self.pass_view();
            self.screen.set_page("home");
            crate::ui::webview::request_open();
        } else if view && self.screen.get_page() == "ha" {
            log::info!(event = "ha_setup"; "all fine, no view on this device: the board");
            self.screen.set_page("board");
        }
        // A job started or ended on the page: the laptop's keys.
        if self.screen.get_page() == "ha" {
            self.page_motion();
        }
        if settings {
            self.refresh_settings();
            self.refresh_tiles();
            // The home's "to fix" card follows the attention at once.
            self.refresh_home();
        }
    }
}

/// An option's name on the choice page (the character's own assistant has none of its own).
fn option_name(o: &crate::ha::setup::Pick, text: impl Fn(&str) -> String) -> String {
    if o.id.is_empty() && o.name.is_empty() {
        text("ha_choice_assistant_own")
    } else {
        o.name.clone()
    }
}

/// The choice rows of the Home Assistant page: (kind, label, the one in use) for each kind with
/// something to choose between (two options or more; the model always); "—" when none is in use (the voice: the
/// engine's own default).
pub(super) fn ha_picks(
    c: &crate::ha::setup::Choices,
    text: impl Fn(&str) -> String,
) -> Vec<(String, String, String)> {
    let other = !c.current.assistant.is_empty();
    crate::ha::setup::CHOICES
        .iter()
        .filter(|k| match **k {
            "assistant" => other || c.of(k).len() >= 2,
            // Of the character's own assistant, which is not in use.
            "ai" | "model" | "stt" | "tts" | "voice" if other => false,
            // Also with nothing to choose: which one is in use.
            "model" => c.model.is_some(),
            "room" => !c.of(k).is_empty(),
            _ => c.of(k).len() >= 2,
        })
        .map(|k| {
            let now = c.current_name(k);
            (
                k.to_string(),
                text(&format!("ha_choice_{k}")),
                match (now.is_empty(), *k) {
                    (true, "voice") => text("ha_choice_voice_default"),
                    (true, "model") => text("ha_choice_model_recommended"),
                    (true, "assistant") => text("ha_choice_assistant_own"),
                    (true, _) => "—".into(),
                    _ => now,
                },
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(level: Level, key: &str) -> Row {
        Row {
            id: "x".into(),
            level,
            key: key.into(),
            args: Vec::new(),
            repair: false,
        }
    }

    #[test]
    fn the_two_connections() {
        let up = |s| Some(Duration::from_secs(s));
        // The satellite is connected: whatever the hub does.
        assert_eq!(link_of(false, None, false), Link::Fine);
        // Neither: Home Assistant is away.
        assert_eq!(link_of(true, None, true), Link::Away);
        // It just came back: its integrations take their time.
        assert_eq!(link_of(true, up(5), true), Link::Settling);
        // A reload of its integration.
        assert_eq!(link_of(true, up(3600), false), Link::Settling);
        assert_eq!(link_of(true, up(3600), true), Link::Lost);
    }

    #[test]
    fn the_page_of_the_model() {
        let pick = |id: &str| crate::ha::setup::Pick {
            id: id.into(),
            name: id.to_uppercase(),
        };
        let mut m = Model {
            now: "a".into(),
            recommended: Some("b".into()),
            offered: vec![pick("a"), pick("b")],
            ..Default::default()
        };
        let page = |m: &Model| {
            model_pick(m, false, |k| {
                k.trim_start_matches("ha_choice_model_").into()
            })
        };
        let (hint, rows) = page(&m);
        assert_eq!(hint, "hint");
        let names: Vec<_> = rows.iter().map(|r| (r.1.as_str(), r.2)).collect();
        assert_eq!(names, [("recommended (B)", false), ("A", true)]);
        // No list: the two known, and why.
        m.offered.clear();
        let (hint, rows) = page(&m);
        assert_eq!((hint.as_str(), rows.len()), ("free", 2));
        // The recommended one, whichever it is; its list not asked yet.
        let m = Model {
            recommended: Some(String::new()),
            unread: true,
            ..Default::default()
        };
        let (hint, rows) = page(&m);
        assert_eq!(hint, "reading");
        assert_eq!((rows[0].1.as_str(), rows[0].2), ("recommended", true));
        let dir = locale::repo_locales();
        for lang in ["it", "en", "nl", "de"] {
            let l = locale::load(&dir, lang).unwrap();
            for k in ["free", "more", "reading", "recommended", "unread"] {
                let k = format!("ha_choice_model_{k}");
                assert_ne!(l.text(&k), k, "{lang}");
            }
            for k in ["", "_download", "_gone", "_tools"] {
                let k = format!("ha_failed_model{k}");
                assert_ne!(l.text(&k), k, "{lang}");
            }
        }
    }

    #[test]
    fn the_page_says_where_it_stands() {
        let ok = || row(Level::Ok, "ha_mcp_ok");
        let bad = || row(Level::Bad, "ha_wyoming_elsewhere");
        let warn = || row(Level::Warn, "ha_vad_changed");
        let ai = || row(Level::Warn, "ha_agent_missing");
        let sum = |rows: &[Row]| summary(true, false, rows, false);
        assert_eq!(summary(false, false, &[bad()], false), Summary::Intro);
        assert_eq!(sum(&[]), Summary::Checking);
        assert_eq!(sum(&[row(Level::Unknown, "u")]), Summary::Checking);
        assert_eq!(sum(&[ok()]), Summary::Fine);
        assert_eq!(sum(&[ok(), warn()]), Summary::Differs);
        assert_eq!(sum(&[bad(), warn()]), Summary::ToFix);
        assert_eq!(sum(&[ok(), ai()]), Summary::ToFix);
        // After a repair, also the very first one.
        assert_eq!(summary(true, false, &[bad()], true), Summary::Left);
        assert_eq!(summary(false, false, &[bad()], true), Summary::Left);
    }
}
